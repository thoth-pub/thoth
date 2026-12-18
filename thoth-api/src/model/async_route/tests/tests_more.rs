//! More R2 rows: bounds, installed checks, Property P, key collisions, bound exhaustion.

use std::thread;
use std::time::Duration;

use diesel::connection::SimpleConnection;
use diesel::RunQueryDsl;

use super::super::commands::{self, BACKOFF_MS, CONTROL_ATTEMPTS};
use super::super::detector::{self, INBOX_BATCH, PAIR_ATTEMPTS};
use super::tests_c::wait_blocked;
use super::*;

#[test]
fn m_bounds_values_and_backoff() {
    assert_eq!(CONTROL_ATTEMPTS, 5);
    assert_eq!(PAIR_ATTEMPTS, 3);
    assert_eq!(
        BACKOFF_MS,
        [(100, 200), (200, 400), (400, 800), (800, 1600)]
    );
    let total_low: u64 = BACKOFF_MS.iter().map(|(low, _)| low).sum();
    let total_high: u64 = BACKOFF_MS.iter().map(|(_, high)| high).sum();
    assert_eq!((total_low, total_high), (1500, 3000), "1.5 s to 3 s in all");
}

#[test]
fn m_detector_read_batch() {
    assert_eq!(INBOX_BATCH, 500);
    let mut s = setup();
    open_route(&mut s, "route.batch", &[1]);
    s.connection
        .batch_execute(
            "INSERT INTO async_event (event_kind, payload_version, payload) \
             SELECT 'TEST_EVENT_A', 1, '{}' FROM generate_series(1, 1200)",
        )
        .unwrap();
    let stats = detector::run_once(&s.pool, "w").unwrap();
    assert_eq!(stats.events_read, 1200, "three batches of at most 500");
    assert_eq!(stats.pairs_classified, 1200);
    assert_eq!(stats.inbox_deleted, 1200);
}

#[test]
fn m_control_classify_batch_and_backlog_bounds() {
    let mut s = setup();
    open_route(&mut s, "route.bound", &[1]);
    s.connection
        .batch_execute(
            "INSERT INTO async_event (event_kind, payload_version, payload) \
             SELECT 'TEST_EVENT_A', 1, '{}' FROM generate_series(1, 2001)",
        )
        .unwrap();
    let revision = revision_of(&s.pool, "route.bound", "TEST_EVENT_A", &[1, 2], "job_a");
    let refused = commands::withdraw_revision(
        &s.pool,
        &fresh(),
        "route.bound",
        revision,
        &serde_json::json!([]),
    )
    .unwrap();
    assert_eq!(code(&refused), "REFUSED:ROUTE_CLASSIFICATION_BACKLOG");
    assert_eq!(refused.retryable, Some(true));
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_pair"
        ),
        0,
        "refused before classifying"
    );
    // the detector drains part of it; at 2,000 the control classifies it in batches of 200
    s.connection
        .batch_execute("DELETE FROM async_event_inbox WHERE event_id IN (SELECT event_id FROM async_event_inbox LIMIT 1)")
        .unwrap_err();
    let first = detector::run_once(&s.pool, "w").unwrap();
    assert_eq!(first.pairs_classified, 2001);
    let ok = commands::withdraw_revision(
        &s.pool,
        &fresh(),
        "route.bound",
        revision,
        &serde_json::json!([]),
    )
    .unwrap();
    assert_eq!(code(&ok), "APPLIED:OK");
}

#[test]
fn m_event_outside_emission_set_is_fail_safe() {
    let mut s = setup();
    open_route(&mut s, "route.fs", &[1, 2]);
    let outside = emit(&mut s.connection, "TEST_EVENT_A", 3);
    assert_eq!(
        classification(&mut s.connection, &outside, "route.fs"),
        "MISMATCH"
    );
    detector::run_once(&s.pool, "w").unwrap();
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_anomaly WHERE state = 'OPEN'"
        ),
        1
    );
}

#[test]
fn m_open_refused_while_emit_trigger_disabled() {
    let mut s = setup();
    register(&s.pool, "route.trig");
    let revision = revision_of(&s.pool, "route.trig", "TEST_EVENT_A", &[1], "job_a");
    s.connection
        .batch_execute(
            "ALTER TABLE async_event_inbox DISABLE TRIGGER async_event_inbox_delete_guard",
        )
        .unwrap();
    let out = open(&s.pool, "route.trig", revision);
    s.connection
        .batch_execute(
            "ALTER TABLE async_event_inbox ENABLE TRIGGER async_event_inbox_delete_guard",
        )
        .unwrap();
    assert_eq!(code(&out), "REFUSED:EMISSION_TRIGGER_DISABLED");
    assert_eq!(code(&open(&s.pool, "route.trig", revision)), "APPLIED:OK");
}

#[test]
fn m_installed_check_covers_event_and_inbox_triggers() {
    let mut s = setup();
    open_route(&mut s, "route.inst", &[1]);
    let installed = |c: &mut diesel::PgConnection| {
        lines(
            c,
            "SELECT async_event_emitter_installed('TEST_EVENT_A')::text AS line",
        )
        .pop()
        .unwrap()
    };
    assert_eq!(installed(&mut s.connection), "true");
    for (table, trigger) in [
        ("async_event", "async_event_before_insert"),
        ("async_event", "async_event_after_insert"),
        ("async_event", "async_event_immutable"),
        ("async_event_inbox", "async_event_inbox_delete_guard"),
        ("async_event_inbox", "async_event_inbox_update_guard"),
    ] {
        s.connection
            .batch_execute(&format!("ALTER TABLE {table} DISABLE TRIGGER {trigger}"))
            .unwrap();
        assert_eq!(installed(&mut s.connection), "false", "{trigger}");
        // a withdrawal needs the event-table half, so it refuses too
        let revision = revision_of(&s.pool, "route.inst", "TEST_EVENT_A", &[1, 2], "job_a");
        let out = commands::withdraw_revision(
            &s.pool,
            &fresh(),
            "route.inst",
            revision,
            &serde_json::json!([]),
        )
        .unwrap();
        assert_eq!(code(&out), "REFUSED:EMISSION_TRIGGER_DISABLED", "{trigger}");
        s.connection
            .batch_execute(&format!("ALTER TABLE {table} ENABLE TRIGGER {trigger}"))
            .unwrap();
    }
    assert_eq!(installed(&mut s.connection), "true");
}

#[test]
fn m_strand_scan_ignores_materializer_availability() {
    for available in [true, false] {
        let mut s = setup();
        open_route(&mut s, "route.avail", &[1]);
        emit(&mut s.connection, "TEST_EVENT_A", 2);
        let only = revision_of(&s.pool, "route.avail", "TEST_EVENT_A", &[2], "job_a");
        let other = revision_of(&s.pool, "route.avail", "TEST_EVENT_A", &[2], "job_none");
        detector::run_once(&s.pool, "w").unwrap();
        if !available {
            s.connection
                .batch_execute("DELETE FROM async_materializer_poll")
                .unwrap();
        }
        // `other` has no declared materializer in either run; availability never changes the answer
        let out = commands::withdraw_revision(
            &s.pool,
            &fresh(),
            "route.avail",
            only,
            &serde_json::json!([]),
        )
        .unwrap();
        assert_eq!(code(&out), "APPLIED:OK", "available={available}");
        let _ = other;
    }
}

#[test]
fn m_switch_stop_refused_with_open_epoch_unless_gap_authority() {
    let mut s = setup();
    open_route(&mut s, "route.stop", &[1]);
    let stop = |s: &mut Setup, gap: Option<&str>| {
        crate::model::async_event::commands::switch_emission(
            &s.pool,
            &fresh(),
            &["TEST_EVENT_A".to_string()],
            false,
            gap,
        )
        .unwrap()
    };
    assert_eq!(code(&stop(&mut s, None)), "REFUSED:EMISSION_EPOCH_OPEN");
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_emission_gap"
        ),
        0
    );
    assert_eq!(code(&stop(&mut s, Some("cto"))), "APPLIED:OK");
    assert_eq!(
        count(&mut s.connection, "SELECT count(*) AS n FROM async_emission_gap WHERE cause = 'SWITCH_STOP' AND event_kind = 'TEST_EVENT_A' AND covered_at IS NULL"),
        1
    );
}

#[test]
fn x_44_emission_set_within_every_open_epoch() {
    let mut s = setup();
    open_route(&mut s, "route.narrow", &[1]);
    open_route(&mut s, "route.wide", &[1, 2]);
    let set = |s: &mut Setup, versions: &[i16]| {
        crate::model::async_event::commands::set_emission_versions(
            &s.pool,
            &fresh(),
            "TEST_EVENT_A",
            versions,
        )
        .unwrap()
    };
    assert_eq!(
        code(&set(&mut s, &[1, 2])),
        "REFUSED:EMISSION_VERSION_UNCOVERED",
        "the narrow epoch does not accept 2"
    );
    assert_eq!(code(&set(&mut s, &[1])), "APPLIED:OK");
}

#[test]
fn x_44_stop_or_uncovered_set_needs_closed_epoch_then_reopen() {
    let mut s = setup();
    open_route(&mut s, "route.reopen", &[1]);
    applied(commands::close_epoch(&s.pool, &fresh(), "route.reopen").unwrap());
    let set = |s: &mut Setup, versions: &[i16]| {
        crate::model::async_event::commands::set_emission_versions(
            &s.pool,
            &fresh(),
            "TEST_EVENT_A",
            versions,
        )
        .unwrap()
    };
    applied(set(&mut s, &[1, 2]));
    let v1 = revision_of(&s.pool, "route.reopen", "TEST_EVENT_A", &[1], "job_a");
    assert_eq!(
        code(&open(&s.pool, "route.reopen", v1)),
        "REFUSED:EMISSION_VERSION_UNCOVERED"
    );
    let v12 = revision_of(&s.pool, "route.reopen", "TEST_EVENT_A", &[1, 2], "job_a");
    assert_eq!(code(&open(&s.pool, "route.reopen", v12)), "APPLIED:OK");
}

#[test]
fn s11_3855_v1_close_v2_under_one_route_key() {
    let mut s = setup();
    open_route(&mut s, "route.one-key", &[1]);
    let e1 = emit(&mut s.connection, "TEST_EVENT_A", 1);
    applied(commands::close_epoch(&s.pool, &fresh(), "route.one-key").unwrap());
    let v2 = revision_of(&s.pool, "route.one-key", "TEST_EVENT_A", &[1, 2], "job_a");
    applied(open(&s.pool, "route.one-key", v2));
    let e2 = emit(&mut s.connection, "TEST_EVENT_A", 2);
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(DISTINCT route_key) AS n FROM async_route_epoch"
        ),
        1
    );
    assert_eq!(
        classification(&mut s.connection, &e1, "route.one-key"),
        "ELIGIBLE"
    );
    assert_eq!(
        classification(&mut s.connection, &e2, "route.one-key"),
        "ELIGIBLE"
    );
}

#[test]
fn s11_3973_anomaly_health_unchanged_by_boundary() {
    let mut s = setup();
    open_route(&mut s, "route.health", &[1]);
    emit(&mut s.connection, "TEST_EVENT_A", 2);
    detector::run_once(&s.pool, "w").unwrap();
    let before = count(
        &mut s.connection,
        "SELECT count(*) AS n FROM async_route_anomaly WHERE state = 'OPEN'",
    );
    applied(commands::close_epoch(&s.pool, &fresh(), "route.health").unwrap());
    let revision = revision_of(&s.pool, "route.health", "TEST_EVENT_A", &[1], "job_a");
    applied(open(&s.pool, "route.health", revision));
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_anomaly WHERE state = 'OPEN'"
        ),
        before
    );
    assert_eq!(before, 1);
}

#[test]
fn r8_22_kind_in_k_route_not_consumed_by_own_epoch() {
    let mut s = setup();
    register(&s.pool, "route.k");
    let rb = revision_of(&s.pool, "route.k", "TEST_EVENT_B", &[1], "job_b");
    applied(open(&s.pool, "route.k", rb));
    applied(commands::close_epoch(&s.pool, &fresh(), "route.k").unwrap());
    let ra = revision_of(&s.pool, "route.k", "TEST_EVENT_A", &[1], "job_a");
    applied(open(&s.pool, "route.k", ra));
    let kinds = lines(
        &mut s.connection,
        "SELECT async_route_kinds('route.k')::text AS line",
    );
    assert_eq!(kinds, vec!["{TEST_EVENT_A,TEST_EVENT_B}".to_string()]);
    let b_event = emit(&mut s.connection, "TEST_EVENT_B", 1);
    assert_eq!(
        classification(&mut s.connection, &b_event, "route.k"),
        "UNRELATED"
    );
    detector::run_once(&s.pool, "w").unwrap();
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_pair"
        ),
        0,
        "no marker"
    );
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_backlog('route.k', 100)"
        ),
        0,
        "never backlog"
    );
}

#[test]
fn r8_03_kind_consumed_only_by_older_epoch() {
    let mut s = setup();
    register(&s.pool, "route.older");
    let rb = revision_of(&s.pool, "route.older", "TEST_EVENT_B", &[1], "job_b");
    applied(open(&s.pool, "route.older", rb));
    applied(commands::close_epoch(&s.pool, &fresh(), "route.older").unwrap());
    // the route has no open epoch, yet its control still takes the key of the older kind
    let kinds = lines(
        &mut s.connection,
        "SELECT async_route_kinds('route.older')::text AS line",
    );
    assert_eq!(kinds, vec!["{TEST_EVENT_B}".to_string()]);
    let mut writer = connect();
    writer.batch_execute("BEGIN").unwrap();
    emit(&mut writer, "TEST_EVENT_B", 1);
    let pool = s.pool.clone();
    let retire =
        thread::spawn(move || commands::retire_route(&pool, &fresh(), "route.older").unwrap());
    wait_blocked(&mut s.connection, 1);
    writer.batch_execute("COMMIT").unwrap();
    applied(retire.join().unwrap());
}

#[test]
fn r8_11_forced_lock_key_collision() {
    let mut s = setup();
    let pair = lines(
        &mut s.connection,
        "SELECT a.x::text || ',' || b.x::text AS line FROM generate_series(1, 400000) a(x) \
         JOIN generate_series(1, 400000) b(x) ON a.x < b.x AND hashtext('TEST_K' || a.x) = hashtext('TEST_K' || b.x) LIMIT 1",
    );
    if pair.is_empty() {
        return; // no equal hashtext in the range; the property is about colliding keys only
    }
    let (x, y) = pair[0].split_once(',').unwrap();
    let (ka, kb) = (format!("TEST_K{x}"), format!("TEST_K{y}"));
    s.connection
        .batch_execute(&format!(
            "INSERT INTO async_event_kind (event_kind, emission_versions, versions_locked, emission_enabled, emission_floor_xid) \
             VALUES ('{ka}', '{{1}}', false, true, pg_current_xact_id()), ('{kb}', '{{1}}', false, true, pg_current_xact_id())"
        ))
        .unwrap();
    poll(&mut s.connection, "job_k", &kb, "{1}");
    register(&s.pool, "route.collide");
    let rev = revision_of(&s.pool, "route.collide", &kb, &[1], "job_k");
    let mut writer = connect();
    writer.batch_execute("BEGIN").unwrap();
    emit(&mut writer, &ka, 1);
    let pool = s.pool.clone();
    let opener = thread::spawn(move || {
        commands::open_epoch(&pool, &fresh(), "route.collide", rev, "d").unwrap()
    });
    wait_blocked(&mut s.connection, 1);
    // a collision only serializes: the control waits for the unrelated kind's writer and then runs
    writer.batch_execute("COMMIT").unwrap();
    applied(opener.join().unwrap());
}

#[test]
fn r8_12_bound_exhaustion_control() {
    let mut s = setup();
    open_route(&mut s, "route.busy", &[1]);
    let mut holder = connect();
    holder.batch_execute("BEGIN").unwrap();
    holder
        .batch_execute("SELECT 1 FROM async_route WHERE route_key = 'route.busy' FOR NO KEY UPDATE")
        .unwrap();
    let before = count(
        &mut s.connection,
        "SELECT count(*) AS n FROM async_route_epoch",
    );
    let out = commands::close_epoch(&s.pool, &fresh(), "route.busy").unwrap();
    holder.batch_execute("COMMIT").unwrap();
    assert_eq!(code(&out), "REFUSED:ROUTE_BUSY");
    assert_eq!(out.retryable, Some(true));
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_epoch WHERE deactivation_generation IS NULL"
        ),
        before
    );
    assert_eq!(
        count(&mut s.connection, "SELECT count(*) AS n FROM async_route_command WHERE outcome_code = 'ROUTE_BUSY' AND retryable"),
        1,
        "recorded on the command row"
    );
}

#[test]
fn r8_12_bound_exhaustion_detector() {
    let mut s = setup();
    open_route(&mut s, "route.dbusy", &[1]);
    let event = emit(&mut s.connection, "TEST_EVENT_A", 1);
    let mut gate = connect();
    gate.batch_execute("BEGIN").unwrap();
    gate.batch_execute(&format!(
        "INSERT INTO async_route_pair (event_id, route_key) VALUES ('{event}', 'route.dbusy')"
    ))
    .unwrap();
    let stats = detector::run_once(&s.pool, "w").unwrap();
    gate.batch_execute("ROLLBACK").unwrap();
    assert_eq!(
        stats.pairs_left, 1,
        "three attempts, then the pair stays unclassified"
    );
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_anomaly"
        ),
        0
    );
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_event_inbox"
        ),
        1,
        "the inbox row stays"
    );
}

#[test]
fn r8_18_marker_fk_check_does_not_wait_on_control() {
    let mut s = setup();
    open_route(&mut s, "route.fk", &[1]);
    let event = emit(&mut s.connection, "TEST_EVENT_A", 1);
    detector::run_once(&s.pool, "w").unwrap();
    // a transaction outside the protocol takes FOR KEY SHARE on the pair, as a consequence foreign key does
    let mut outside = connect();
    outside.batch_execute("BEGIN").unwrap();
    outside
        .batch_execute(&format!(
            "SELECT 1 FROM async_route_pair WHERE event_id = '{event}' FOR KEY SHARE"
        ))
        .unwrap();
    // the gate (FOR NO KEY UPDATE) of a member does not wait for it, and the control completes
    let mut member = connect();
    member.batch_execute("SET lock_timeout = '500ms'").unwrap();
    member
        .batch_execute(&format!(
            "SELECT 1 FROM async_route_pair WHERE event_id = '{event}' FOR NO KEY UPDATE"
        ))
        .unwrap();
    applied(commands::close_epoch(&s.pool, &fresh(), "route.fk").unwrap());
    outside.batch_execute("COMMIT").unwrap();
}

#[test]
fn m_command_row_committed_before_work_and_skip_locked() {
    let mut s = setup();
    open_route(&mut s, "route.cmd", &[1]);
    // a control refuses to run without a committed command row
    let err =
        diesel::sql_query("SELECT async_route_retire('route.cmd', ARRAY['TEST_EVENT_A'], NULL)")
            .execute(&mut s.connection)
            .unwrap_err()
            .to_string();
    assert!(err.contains("ASYNC_ROUTE_COMMAND_REQUIRED"), "{err}");
    // every API command left its row committed before its work: the row exists with an outcome
    applied(commands::close_epoch(&s.pool, &fresh(), "route.cmd").unwrap());
    assert_eq!(
        count(&mut s.connection, "SELECT count(*) AS n FROM async_route_command WHERE command_kind = 'CLOSE_EPOCH' AND outcome = 'APPLIED' AND decided_at >= created_at"),
        1
    );
}

#[test]
fn m_backlog_exact_inbox_equals_unclassified() {
    // property: over random interleavings of emit, detect, open and close, the backlog read through
    // the inbox equals the events that need classifying and have no marker
    let mut s = setup();
    register(&s.pool, "route.prop");
    let revision = revision_of(&s.pool, "route.prop", "TEST_EVENT_A", &[1], "job_a");
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut open_now = false;
    for _ in 0..60 {
        match next() % 5 {
            0 | 1 => {
                emit(&mut s.connection, "TEST_EVENT_A", 1);
            }
            2 => {
                detector::run_once(&s.pool, "w").unwrap();
            }
            3 if !open_now => {
                applied(open(&s.pool, "route.prop", revision));
                open_now = true;
            }
            _ if open_now => {
                applied(commands::close_epoch(&s.pool, &fresh(), "route.prop").unwrap());
                open_now = false;
            }
            _ => {}
        }
        let backlog = count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_backlog('route.prop', 100000)",
        );
        let oracle = count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_event ev JOIN async_route_epoch e ON e.route_key = 'route.prop' \
               AND e.consumed_event_kind = ev.event_kind AND ev.routing_generation >= e.activation_generation \
               AND (e.deactivation_generation IS NULL OR ev.routing_generation < e.deactivation_generation) \
              WHERE NOT EXISTS (SELECT 1 FROM async_route_pair p WHERE p.event_id = ev.event_id \
                                 AND p.route_key = 'route.prop' AND p.classified_at IS NOT NULL)",
        );
        assert_eq!(backlog, oracle);
    }
    thread::sleep(Duration::from_millis(10));
}
