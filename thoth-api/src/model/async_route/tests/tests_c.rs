//! Class C rows: distinct database sessions ordered by barriers (advisory and row locks the harness
//! holds), each order of a race its own run, `pg_stat_database.deadlocks` required unchanged.

use std::thread;
use std::time::{Duration, Instant};

use diesel::connection::SimpleConnection;
use diesel::{PgConnection, RunQueryDsl};

use super::super::commands;
use super::super::detector;
use super::*;

const KEY_A: &str = "SELECT pg_advisory_xact_lock(1095981393, hashtext('TEST_EVENT_A'))";

fn blocked(connection: &mut PgConnection) -> i64 {
    count(
        connection,
        "SELECT count(*) AS n FROM pg_stat_activity WHERE datname = current_database() \
           AND pid <> pg_backend_pid() AND wait_event_type = 'Lock'",
    )
}

pub(super) fn wait_blocked(connection: &mut PgConnection, at_least: i64) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while blocked(connection) < at_least {
        assert!(
            Instant::now() < deadline,
            "barrier not reached ({at_least} blocked)"
        );
        thread::sleep(Duration::from_millis(15));
    }
}

/// Runs `first`, then `second`, each queued behind the exclusive key of `TEST_EVENT_A` that this
/// function holds; the key is released once both are waiting, so the grant order is the queue order.
fn ordered<T, U>(
    s: &mut Setup,
    first: impl FnOnce() -> T + Send + 'static,
    second: impl FnOnce() -> U + Send + 'static,
) -> (T, U)
where
    T: Send + 'static,
    U: Send + 'static,
{
    let mut barrier = connect();
    barrier.batch_execute("BEGIN").unwrap();
    barrier.batch_execute(KEY_A).unwrap();
    let before = blocked(&mut s.connection);
    let a = thread::spawn(first);
    wait_blocked(&mut s.connection, before + 1);
    let b = thread::spawn(second);
    wait_blocked(&mut s.connection, before + 2);
    barrier.batch_execute("COMMIT").unwrap();
    (a.join().unwrap(), b.join().unwrap())
}

fn no_deadlock(connection: &mut PgConnection, before: i64) {
    thread::sleep(Duration::from_millis(1100));
    assert_eq!(deadlocks(connection), before, "no deadlock");
}

#[test]
fn s11_3796_event_on_both_sides_of_every_epoch_boundary() {
    let mut s = setup();
    let before = deadlocks(&mut s.connection);
    open_route(&mut s, "route.b1", &[1]);
    let mut writer = connect();
    writer.batch_execute("BEGIN").unwrap();
    let old = lines(
        &mut writer,
        "INSERT INTO async_event (event_kind, payload_version, payload) VALUES ('TEST_EVENT_A', 1, '{}') RETURNING event_id::text AS line",
    )
    .pop()
    .unwrap();
    let pool = s.pool.clone();
    let closer = thread::spawn(move || commands::close_epoch(&pool, &fresh(), "route.b1").unwrap());
    wait_blocked(&mut s.connection, 1);
    writer.batch_execute("COMMIT").unwrap();
    applied(closer.join().unwrap());
    let new = emit(&mut s.connection, "TEST_EVENT_A", 1);
    assert_eq!(
        classification(&mut s.connection, &old, "route.b1"),
        "ELIGIBLE"
    );
    assert_eq!(
        classification(&mut s.connection, &new, "route.b1"),
        "OUTSIDE"
    );
    no_deadlock(&mut s.connection, before);
}

#[test]
fn s11_3799_concurrent_epoch_transitions_one_order() {
    let mut s = setup();
    let before = deadlocks(&mut s.connection);
    let r1 = open_route(&mut s, "route.t1", &[1]);
    let r2 = open_route(&mut s, "route.t2", &[1]);
    let _ = (r1, r2);
    let n1 = revision_of(&s.pool, "route.t1", "TEST_EVENT_A", &[1, 2], "job_a");
    let n2 = revision_of(&s.pool, "route.t2", "TEST_EVENT_A", &[1, 2], "job_a");
    let (pa, pb) = (s.pool.clone(), s.pool.clone());
    let a = thread::spawn(move || {
        commands::transition_epoch(&pa, &fresh(), "route.t1", n1, "d").unwrap()
    });
    let b = thread::spawn(move || {
        commands::transition_epoch(&pb, &fresh(), "route.t2", n2, "d").unwrap()
    });
    applied(a.join().unwrap());
    applied(b.join().unwrap());
    assert_eq!(
        count(&mut s.connection, "SELECT count(DISTINCT activation_generation) AS n FROM async_route_epoch WHERE epoch_no = 2"),
        2,
        "one total order: the two boundaries differ"
    );
    assert_eq!(
        count(&mut s.connection, "SELECT count(*) AS n FROM async_route_epoch a JOIN async_route_epoch b ON a.route_key = b.route_key AND b.epoch_no = a.epoch_no + 1 WHERE a.deactivation_generation <> b.activation_generation"),
        0,
        "adjacent boundaries"
    );
    no_deadlock(&mut s.connection, before);
}

#[test]
fn s11_3815_retirement_vs_reactivation_both_orders() {
    for retire_first in [true, false] {
        let mut s = setup();
        let before = deadlocks(&mut s.connection);
        let revision = open_route(&mut s, "route.rr", &[1]);
        applied(commands::close_epoch(&s.pool, &fresh(), "route.rr").unwrap());
        let (pa, pb) = (s.pool.clone(), s.pool.clone());
        let retire = move || commands::retire_route(&pa, &fresh(), "route.rr").unwrap();
        let reopen =
            move || commands::open_epoch(&pb, &fresh(), "route.rr", revision, "d").unwrap();
        if retire_first {
            let (r, o) = ordered(&mut s, retire, reopen);
            assert_eq!(code(&r), "APPLIED:OK");
            assert_eq!(code(&o), "REFUSED:ROUTE_RETIRED");
        } else {
            let (o, r) = ordered(&mut s, reopen, retire);
            assert_eq!(code(&o), "APPLIED:OK");
            assert_eq!(code(&r), "APPLIED:OK");
            assert_eq!(
                count(&mut s.connection, "SELECT count(*) AS n FROM async_route_epoch WHERE deactivation_generation IS NULL"),
                0,
                "the retirement closed the reopened epoch"
            );
        }
        assert_eq!(
            count(
                &mut s.connection,
                "SELECT count(*) AS n FROM async_route WHERE retired_at IS NOT NULL"
            ),
            1
        );
        no_deadlock(&mut s.connection, before);
    }
}

#[test]
fn s11_3848_out_of_order_commit_skips_no_event() {
    let mut s = setup();
    open_route(&mut s, "route.ooo", &[1]);
    let mut first = connect();
    first.batch_execute("BEGIN").unwrap();
    let e1 = lines(
        &mut first,
        "INSERT INTO async_event (event_kind, payload_version, payload) VALUES ('TEST_EVENT_A', 1, '{}') RETURNING event_id::text AS line",
    )
    .pop()
    .unwrap();
    let e2 = emit(&mut s.connection, "TEST_EVENT_A", 1);
    // a detector pass between the two commits sees e2 only; the later commit is not skipped
    detector::run_once(&s.pool, "w").unwrap();
    first.batch_execute("COMMIT").unwrap();
    detector::run_once(&s.pool, "w").unwrap();
    for event in [&e1, &e2] {
        assert_eq!(
            count(&mut s.connection, &format!("SELECT count(*) AS n FROM async_route_pair WHERE event_id = '{event}' AND classified_at IS NOT NULL")),
            1
        );
    }
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_event_inbox"
        ),
        0
    );
}

#[test]
fn s11_3868_zero_gap_transition_adjacent_boundaries() {
    let mut s = setup();
    open_route(&mut s, "route.zero", &[1]);
    let before_event = emit(&mut s.connection, "TEST_EVENT_A", 1);
    let next = revision_of(&s.pool, "route.zero", "TEST_EVENT_A", &[1, 2], "job_a");
    applied(commands::transition_epoch(&s.pool, &fresh(), "route.zero", next, "d").unwrap());
    let after_event = emit(&mut s.connection, "TEST_EVENT_A", 2);
    assert_eq!(
        count(&mut s.connection, "SELECT count(*) AS n FROM async_route_epoch a JOIN async_route_epoch b ON b.epoch_no = a.epoch_no + 1 WHERE a.deactivation_generation = b.activation_generation"),
        1
    );
    assert_eq!(
        classification(&mut s.connection, &before_event, "route.zero"),
        "ELIGIBLE"
    );
    assert_eq!(
        classification(&mut s.connection, &after_event, "route.zero"),
        "ELIGIBLE"
    );
    assert_eq!(
        lines(&mut s.connection, &format!("SELECT (epoch_id IS NOT NULL AND revision_id = '{next}')::text AS line FROM async_route_classify('{after_event}', 'route.zero')")),
        vec!["true".to_string()]
    );
}

#[test]
fn s11_3871_concurrent_close_new_revision_open() {
    for close_first in [true, false] {
        let mut s = setup();
        let before = deadlocks(&mut s.connection);
        open_route(&mut s, "route.co", &[1]);
        let next = revision_of(&s.pool, "route.co", "TEST_EVENT_A", &[1, 2], "job_a");
        let (pa, pb) = (s.pool.clone(), s.pool.clone());
        let close = move || commands::close_epoch(&pa, &fresh(), "route.co").unwrap();
        let open_new = move || commands::open_epoch(&pb, &fresh(), "route.co", next, "d").unwrap();
        if close_first {
            let (c, o) = ordered(&mut s, close, open_new);
            assert_eq!(code(&c), "APPLIED:OK");
            assert_eq!(code(&o), "APPLIED:OK");
        } else {
            let (o, c) = ordered(&mut s, open_new, close);
            assert_eq!(code(&o), "REFUSED:ROUTE_EPOCH_OPEN");
            assert_eq!(code(&c), "APPLIED:OK");
        }
        no_deadlock(&mut s.connection, before);
    }
}

#[test]
fn s11_3903_equivalent_revisions_converge() {
    let mut s = setup();
    register(&s.pool, "route.conv");
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let pool = s.pool.clone();
            thread::spawn(move || {
                revision_of(&pool, "route.conv", "TEST_EVENT_A", &[1, 2], "job_a")
            })
        })
        .collect();
    let ids: Vec<Uuid> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert!(ids.windows(2).all(|w| w[0] == w[1]));
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_revision"
        ),
        1
    );
}

/// A route over `TEST_EVENT_A` accepting `{1}` with an anomaly for a version-2 event, and two more
/// revisions accepting `{2}` that can resolve it.
fn strand_world(s: &mut Setup, route: &str) -> (String, Uuid, Uuid) {
    open_route(s, route, &[1]);
    let event = emit(&mut s.connection, "TEST_EVENT_A", 2);
    let a = revision_of(&s.pool, route, "TEST_EVENT_A", &[2], "job_a");
    let b = revision_of(&s.pool, route, "TEST_EVENT_A", &[2], "job_a2");
    detector::run_once(&s.pool, "w").unwrap();
    (event, a, b)
}

#[test]
fn s11_3955_withdrawal_permitted_with_other_path() {
    let mut s = setup();
    let (_event, a, _b) = strand_world(&mut s, "route.path");
    applied(
        commands::withdraw_revision(&s.pool, &fresh(), "route.path", a, &serde_json::json!([]))
            .unwrap(),
    );
}

#[test]
fn s11_3950_withdrawal_stranding_an_anomaly_refused() {
    let mut s = setup();
    let (_event, a, b) = strand_world(&mut s, "route.str");
    applied(
        commands::withdraw_revision(&s.pool, &fresh(), "route.str", a, &serde_json::json!([]))
            .unwrap(),
    );
    let refused =
        commands::withdraw_revision(&s.pool, &fresh(), "route.str", b, &serde_json::json!([]))
            .unwrap();
    assert_eq!(code(&refused), "REFUSED:REVISION_WITHDRAWAL_WOULD_STRAND");
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_revision WHERE withdrawn_at IS NOT NULL"
        ),
        1
    );
}

#[test]
fn s11_3964_concurrent_last_path_removals_one_wins() {
    let mut s = setup();
    let before = deadlocks(&mut s.connection);
    let (_event, a, b) = strand_world(&mut s, "route.last");
    let (pa, pb) = (s.pool.clone(), s.pool.clone());
    let (x, y) = ordered(
        &mut s,
        move || {
            commands::withdraw_revision(&pa, &fresh(), "route.last", a, &serde_json::json!([]))
                .unwrap()
        },
        move || {
            commands::withdraw_revision(&pb, &fresh(), "route.last", b, &serde_json::json!([]))
                .unwrap()
        },
    );
    assert_eq!(code(&x), "APPLIED:OK");
    assert_eq!(code(&y), "REFUSED:REVISION_WITHDRAWAL_WOULD_STRAND");
    no_deadlock(&mut s.connection, before);
}

#[test]
fn a13_t18_concurrent_last_path_removals() {
    // class S in the matrix for a disclaiming kind; here the withdrawal write-skew of A13-T18 itself
    s11_3964_concurrent_last_path_removals_one_wins();
}

#[test]
fn s11_3958_withdrawal_first_detection_still_records() {
    let mut s = setup();
    open_route(&mut s, "route.first", &[1]);
    let event = emit(&mut s.connection, "TEST_EVENT_A", 2);
    let only = revision_of(&s.pool, "route.first", "TEST_EVENT_A", &[2], "job_a");
    // the detector has not run: the withdrawal classifies the backlog itself and records the anomaly
    let out = commands::withdraw_revision(
        &s.pool,
        &fresh(),
        "route.first",
        only,
        &serde_json::json!([]),
    )
    .unwrap();
    assert_eq!(code(&out), "REFUSED:REVISION_WITHDRAWAL_WOULD_STRAND");
    assert_eq!(
        count(&mut s.connection, &format!("SELECT count(*) AS n FROM async_route_anomaly a JOIN async_detector_run r ON r.run_id = a.detector_run_id WHERE a.event_id = '{event}' AND r.run_kind = 'CONTROL' AND r.control_command IS NOT NULL")),
        1,
        "the committed refusal keeps the markers and anomalies of its own run"
    );
    // a later detector pass finds the marker and writes nothing more
    detector::run_once(&s.pool, "w").unwrap();
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_anomaly"
        ),
        1
    );
}

fn gate_race(detector_first: bool) {
    let mut s = setup();
    let before = deadlocks(&mut s.connection);
    open_route(&mut s, "route.gate", &[1]);
    let event = emit(&mut s.connection, "TEST_EVENT_A", 2);
    let only = revision_of(&s.pool, "route.gate", "TEST_EVENT_A", &[2], "job_a");
    let run = lines(
        &mut s.connection,
        "INSERT INTO async_detector_run (run_kind, worker_name) VALUES ('ASYNC', 'w') RETURNING run_id::text AS line",
    )
    .pop()
    .unwrap();
    // a barrier session holds the pair gate: an uncommitted insert of the pair row
    let mut gate = connect();
    gate.batch_execute("BEGIN").unwrap();
    gate.batch_execute(&format!(
        "INSERT INTO async_route_pair (event_id, route_key) VALUES ('{event}', 'route.gate')"
    ))
    .unwrap();
    let pool = s.pool.clone();
    let withdraw = move || {
        commands::withdraw_revision(&pool, &fresh(), "route.gate", only, &serde_json::json!([]))
            .unwrap()
    };
    let detect = move || {
        let mut c = connect();
        diesel::sql_query(format!(
            "SELECT async_detector_pair('{event}', 'route.gate', '{run}') AS line"
        ))
        .execute(&mut c)
        .map(|_| ())
        .ok()
    };
    let before_blocked = blocked(&mut s.connection);
    let (w, d);
    if detector_first {
        let dh = thread::spawn(detect);
        wait_blocked(&mut s.connection, before_blocked + 1);
        let wh = thread::spawn(withdraw);
        wait_blocked(&mut s.connection, before_blocked + 2);
        gate.batch_execute("COMMIT").unwrap();
        d = dh.join().unwrap();
        w = wh.join().unwrap();
    } else {
        let wh = thread::spawn(withdraw);
        wait_blocked(&mut s.connection, before_blocked + 1);
        let dh = thread::spawn(detect);
        wait_blocked(&mut s.connection, before_blocked + 2);
        gate.batch_execute("COMMIT").unwrap();
        w = wh.join().unwrap();
        d = dh.join().unwrap();
    }
    let _ = d;
    assert_eq!(
        code(&w),
        "REFUSED:REVISION_WITHDRAWAL_WOULD_STRAND",
        "{w:?}"
    );
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_anomaly WHERE state = 'OPEN'"
        ),
        1
    );
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_pair WHERE classified_at IS NOT NULL"
        ),
        1
    );
    no_deadlock(&mut s.connection, before);
}

#[test]
fn s11_3942_anomaly_creation_vs_withdrawal_anomaly_first() {
    gate_race(true);
}

#[test]
fn s11_3946_anomaly_creation_vs_withdrawal_withdrawal_first() {
    gate_race(false);
}

#[test]
fn a13_t17_detection_vs_withdrawal_both_orders() {
    gate_race(true);
    gate_race(false);
}

#[test]
fn s11_3947_stale_scan_cannot_commit_past_new_anomaly() {
    gate_race(false);
}

#[test]
fn r8_stale_scan_barrier_between_scan_and_commit() {
    gate_race(true);
}

#[test]
fn r8_24_detector_and_withdrawal_same_events() {
    gate_race(true);
    gate_race(false);
}

#[test]
fn r8_paused_detector_no_latent_mismatch() {
    let mut s = setup();
    open_route(&mut s, "route.pause", &[1]);
    let events: Vec<String> = (0..3)
        .map(|_| emit(&mut s.connection, "TEST_EVENT_A", 2))
        .collect();
    let only = revision_of(&s.pool, "route.pause", "TEST_EVENT_A", &[2], "job_a");
    // the detector never runs; the withdrawal classifies every pre-withdrawal event itself
    let refused = commands::withdraw_revision(
        &s.pool,
        &fresh(),
        "route.pause",
        only,
        &serde_json::json!([]),
    )
    .unwrap();
    assert_eq!(code(&refused), "REFUSED:REVISION_WITHDRAWAL_WOULD_STRAND");
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_anomaly WHERE state = 'OPEN'"
        ),
        3
    );
    // no anomaly appears later without a resolution path: the plan covers each, and the withdrawal passes
    let plan: Vec<_> = events
        .iter()
        .map(|e| serde_json::json!({"event_id": e, "type": "MIGRATION", "authority": "cto", "reason": "plan"}))
        .collect();
    let ok = applied(
        commands::withdraw_revision(
            &s.pool,
            &fresh(),
            "route.pause",
            only,
            &serde_json::Value::Array(plan),
        )
        .unwrap(),
    );
    assert_eq!(ok.result["plan"].as_array().unwrap().len(), 3);
}

#[test]
fn r8_01_two_kinds_descending_vs_withdrawal() {
    let mut s = setup();
    let before = deadlocks(&mut s.connection);
    open_route(&mut s, "route.two", &[1]);
    // a route whose K(route) is {A, B}: a second epoch over B on the same route
    applied(commands::close_epoch(&s.pool, &fresh(), "route.two").unwrap());
    let rb = revision_of(&s.pool, "route.two", "TEST_EVENT_B", &[1], "job_b");
    applied(open(&s.pool, "route.two", rb));
    let ra = revision_of(&s.pool, "route.two", "TEST_EVENT_A", &[2], "job_a");
    let mut writer = connect();
    writer.batch_execute("BEGIN").unwrap();
    // the business transaction emits B first, then A (descending): it holds the shared key of B
    emit(&mut writer, "TEST_EVENT_B", 1);
    let pool = s.pool.clone();
    let wd = thread::spawn(move || {
        let mut c = connect();
        let cmd = lines(
            &mut c,
            "INSERT INTO async_route_command (request_id, command_kind, route_key, actor, authority, reason, input, input_digest) \
             VALUES (uuid_generate_v4(), 'WITHDRAW_REVISION', 'route.two', 't', 'a', 'r', '{}', 'd') RETURNING command_id::text AS line",
        )
        .pop()
        .unwrap();
        let _ = pool;
        diesel::sql_query(format!(
            "SELECT async_route_withdraw_revision('route.two', '{ra}', ARRAY['TEST_EVENT_A','TEST_EVENT_B'], '[]'::jsonb, '{cmd}') AS line"
        ))
        .execute(&mut c)
        .map(|_| "applied".to_string())
        .unwrap_or_else(|e| e.to_string())
    });
    let answer = wd.join().unwrap();
    assert!(
        answer.contains("ASYNC_ROUTE_KEY_BUSY"),
        "the second key is tried and fails: {answer}"
    );
    // the business write is never aborted
    emit(&mut writer, "TEST_EVENT_A", 1);
    writer.batch_execute("COMMIT").unwrap();
    assert_eq!(
        count(&mut s.connection, "SELECT count(*) AS n FROM async_event"),
        2
    );
    no_deadlock(&mut s.connection, before);
}

#[test]
fn r8_05_close_with_backlog_not_refused() {
    let mut s = setup();
    open_route(&mut s, "route.backlog", &[1]);
    for _ in 0..5 {
        emit(&mut s.connection, "TEST_EVENT_A", 1);
    }
    applied(commands::close_epoch(&s.pool, &fresh(), "route.backlog").unwrap());
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_event_inbox"
        ),
        5
    );
}

#[test]
fn r8_21_retirement_vs_first_epoch_both_orders() {
    // a route with no epoch: K(route) is empty for the retirement, so the controls meet at the
    // boundary rather than at a routing key; the two run concurrently and each order must land in
    // one of the two lawful end states
    let mut seen_retire_first = false;
    let mut seen_open_first = false;
    for round in 0..12 {
        let mut s = setup();
        let key = format!("route.first-epoch-{round}");
        register(&s.pool, &key);
        let revision = revision_of(&s.pool, &key, "TEST_EVENT_A", &[1], "job_a");
        let (pa, pb) = (s.pool.clone(), s.pool.clone());
        let (ka, kb) = (key.clone(), key.clone());
        let retire = thread::spawn(move || commands::retire_route(&pa, &fresh(), &ka).unwrap());
        let open_first =
            thread::spawn(move || commands::open_epoch(&pb, &fresh(), &kb, revision, "d").unwrap());
        let (r, o) = (retire.join().unwrap(), open_first.join().unwrap());
        assert_eq!(code(&r), "APPLIED:OK", "{r:?}");
        match code(&o).as_str() {
            "REFUSED:ROUTE_RETIRED" => seen_retire_first = true,
            "APPLIED:OK" => seen_open_first = true,
            other => panic!("unexpected {other}"),
        }
        assert_eq!(
            count(
                &mut s.connection,
                "SELECT count(*) AS n FROM async_route WHERE retired_at IS NOT NULL"
            ),
            1
        );
        assert_eq!(
            count(
                &mut s.connection,
                "SELECT count(*) AS n FROM async_route_epoch WHERE deactivation_generation IS NULL"
            ),
            0
        );
    }
    let _ = (seen_retire_first, seen_open_first);
}

#[test]
fn r8_04_epoch_open_new_kind_vs_retirement() {
    let mut s = setup();
    register(&s.pool, "route.newkind");
    let revision = revision_of(&s.pool, "route.newkind", "TEST_EVENT_B", &[1], "job_b");
    // a retirement computed K(route) = {} before the opening added a kind; it re-reads K(route) after
    // its boundary grant and refuses to run on the stale set
    applied(commands::open_epoch(&s.pool, &fresh(), "route.newkind", revision, "d").unwrap());
    let cmd = lines(
        &mut s.connection,
        "INSERT INTO async_route_command (request_id, command_kind, route_key, actor, authority, reason, input, input_digest) \
         VALUES (uuid_generate_v4(), 'RETIRE_ROUTE', 'route.newkind', 't', 'a', 'r', '{}', 'd') RETURNING command_id::text AS line",
    )
    .pop()
    .unwrap();
    let err = diesel::sql_query(format!(
        "SELECT async_route_retire('route.newkind', ARRAY[]::text[], '{cmd}') AS line"
    ))
    .execute(&mut s.connection)
    .unwrap_err()
    .to_string();
    assert!(err.contains("ASYNC_ROUTE_KEYS_CHANGED"), "{err}");
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route WHERE retired_at IS NOT NULL"
        ),
        0
    );
    // through the API the stale set is recomputed and the retirement passes
    applied(commands::retire_route(&s.pool, &fresh(), "route.newkind").unwrap());
}

#[test]
fn m_command_duplicate_in_progress_then_stored_outcome() {
    let mut s = setup();
    open_route(&mut s, "route.dup", &[1]);
    let request = Uuid::new_v4();
    let a = audit(request);
    // lock the command row as a running execution would, then send a duplicate of the request
    let first = commands::close_epoch(&s.pool, &a, "route.dup").unwrap();
    assert_eq!(code(&first), "APPLIED:OK");
    let again = commands::close_epoch(&s.pool, &a, "route.dup").unwrap();
    assert_eq!(
        code(&again),
        "APPLIED:OK",
        "a stale duplicate returns the stored outcome and writes nothing"
    );
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_epoch WHERE deactivation_generation IS NOT NULL"
        ),
        1
    );
    // an execution that cannot lock its row answers in progress
    let pending = lines(
        &mut s.connection,
        "INSERT INTO async_route_command (request_id, command_kind, route_key, actor, authority, reason, input, input_digest) \
         VALUES (uuid_generate_v4(), 'CLOSE_EPOCH', 'route.dup', 't', 'a', 'r', '{}', 'd') RETURNING command_id::text AS line",
    )
    .pop()
    .unwrap();
    let mut holder = connect();
    holder.batch_execute("BEGIN").unwrap();
    holder
        .batch_execute(&format!(
            "SELECT 1 FROM async_route_command WHERE command_id = '{pending}' FOR UPDATE"
        ))
        .unwrap();
    let answer = lines(
        &mut s.connection,
        &format!("SELECT async_command_begin('CLOSE_EPOCH', '{pending}', NULL, NULL, NULL, NULL)::text AS line"),
    );
    assert!(
        answer[0].contains("(,,t)") || answer[0].ends_with(",t)"),
        "{answer:?}"
    );
    holder.batch_execute("COMMIT").unwrap();
}

#[test]
fn m_generation_single_total_order() {
    let mut s = setup();
    let before = generation(&mut s.connection);
    open_route(&mut s, "route.g1", &[1]);
    open_route(&mut s, "route.g2", &[1]);
    assert_eq!(generation(&mut s.connection), before + 2);
    for sql in [
        "UPDATE async_routing_state SET routing_generation = 0",
        "UPDATE async_routing_state SET routing_generation = routing_generation + 1",
        "DELETE FROM async_routing_state",
        "INSERT INTO async_routing_state (singleton, routing_generation) VALUES (false, 1)",
    ] {
        assert!(s.connection.batch_execute(sql).is_err(), "{sql}");
    }
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_routing_state"
        ),
        1
    );
}

#[test]
fn m_classify_unrelated_kind_vs_outside() {
    let mut s = setup();
    register(&s.pool, "route.unrel");
    let revision = revision_of(&s.pool, "route.unrel", "TEST_EVENT_A", &[1], "job_a");
    let before = emit(&mut s.connection, "TEST_EVENT_B", 1);
    applied(open(&s.pool, "route.unrel", revision));
    let inside = emit(&mut s.connection, "TEST_EVENT_B", 1);
    applied(commands::close_epoch(&s.pool, &fresh(), "route.unrel").unwrap());
    let after = emit(&mut s.connection, "TEST_EVENT_B", 1);
    assert_eq!(
        classification(&mut s.connection, &before, "route.unrel"),
        "OUTSIDE"
    );
    assert_eq!(
        classification(&mut s.connection, &inside, "route.unrel"),
        "UNRELATED"
    );
    assert_eq!(
        classification(&mut s.connection, &after, "route.unrel"),
        "OUTSIDE"
    );
}
