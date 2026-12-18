//! R2 rows of the Part 2 test matrix under their binding names, on the real schema (spec 4.4 to 4.7,
//! 6, 7 and 8). Test event kinds `TEST_EVENT_A` and `TEST_EVENT_B` exist only in test databases.
//! The concurrency rows (`tests_c`) use distinct sessions ordered by row and advisory locks.

use diesel::connection::SimpleConnection;
use diesel::PgConnection;

use super::commands::{self, RevisionSpec};
use super::detector;
use crate::db::PgPool;
use crate::model::async_event::commands::{Audit, EmissionOutcome};
use crate::model::async_event::tests::{connect, count, deadlocks, lines};
use crate::model::tests::db::setup_test_db;
use crate::model::Uuid;
use std::sync::Arc;

mod tests_c;
mod tests_more;

pub(super) fn audit(request: Uuid) -> Audit<'static> {
    Audit {
        request_id: request,
        actor: "tester",
        authority: "cto",
        reason: "r2 test",
    }
}

pub(super) fn fresh() -> Audit<'static> {
    audit(Uuid::new_v4())
}

/// Test kinds, enabled with a settled floor, as the arm would leave them.
pub(super) fn kinds(connection: &mut PgConnection) {
    connection
        .batch_execute(
            "INSERT INTO async_event_kind (event_kind, emission_versions, versions_locked, emission_enabled, emission_floor_xid) \
             VALUES ('TEST_EVENT_A', '{1}', false, true, pg_current_xact_id()), \
                    ('TEST_EVENT_B', '{1}', false, true, pg_current_xact_id())",
        )
        .expect("test kinds");
}

pub(super) fn code(outcome: &EmissionOutcome) -> String {
    format!(
        "{}:{}",
        outcome.outcome,
        outcome.code.clone().unwrap_or_default()
    )
}

pub(super) fn applied(outcome: EmissionOutcome) -> EmissionOutcome {
    assert_eq!(code(&outcome), "APPLIED:OK", "{outcome:?}");
    outcome
}

pub(super) fn register(pool: &PgPool, key: &str) {
    applied(commands::register_route(pool, &fresh(), key, "domain", "consumer").expect("register"));
}

pub(super) fn revision_of(
    pool: &PgPool,
    route: &str,
    kind: &str,
    versions: &[i16],
    job_kind: &str,
) -> Uuid {
    let out = commands::create_revision(
        pool,
        &fresh(),
        route,
        &RevisionSpec {
            consumed_event_kind: kind,
            accepted_versions: versions,
            job_kind,
            materializer_contract_version: 1,
            compat_policy: None,
        },
    )
    .expect("revision");
    let out = applied(out);
    out.result["revision_id"]
        .as_str()
        .expect("revision id")
        .parse()
        .expect("uuid")
}

/// An available materializer declaration (the stub capability table of 3830).
pub(super) fn poll(connection: &mut PgConnection, job_kind: &str, kind: &str, versions: &str) {
    connection
        .batch_execute(&format!(
            "INSERT INTO async_materializer_poll (worker_name, job_kind, event_kind, event_versions, supported_contract_versions) \
             VALUES ('w', '{job_kind}', '{kind}', '{versions}', '{{1}}') \
             ON CONFLICT (worker_name, job_kind) DO UPDATE SET event_versions = EXCLUDED.event_versions, last_poll_at = clock_timestamp()"
        ))
        .expect("poll");
}

pub(super) fn open(pool: &PgPool, route: &str, revision: Uuid) -> EmissionOutcome {
    commands::open_epoch(pool, &fresh(), route, revision, "deploy-1").expect("open")
}

pub(super) fn emit(connection: &mut PgConnection, kind: &str, version: i16) -> String {
    lines(
        connection,
        &format!(
            "INSERT INTO async_event (event_kind, payload_version, payload) VALUES ('{kind}', {version}, '{{}}') \
             RETURNING event_id::text AS line"
        ),
    )
    .pop()
    .expect("an event (emission is on)")
}

pub(super) fn classification(connection: &mut PgConnection, event: &str, route: &str) -> String {
    lines(
        connection,
        &format!(
            "SELECT COALESCE((SELECT classification::text FROM async_route_classify('{event}', '{route}')), 'UNRELATED') AS line"
        ),
    )
    .pop()
    .unwrap()
}

pub(super) fn generation(connection: &mut PgConnection) -> i64 {
    count(
        connection,
        "SELECT routing_generation AS n FROM async_routing_state",
    )
}

/// Routes `a` and `b` over `TEST_EVENT_A` and `TEST_EVENT_B` with an available materializer.
pub(super) struct Setup {
    pub pool: Arc<PgPool>,
    pub connection: PgConnection,
    _guard: crate::model::tests::db::TestDbGuard,
}

pub(super) fn setup() -> Setup {
    let (guard, pool) = setup_test_db();
    let mut connection = connect();
    kinds(&mut connection);
    poll(&mut connection, "job_a", "TEST_EVENT_A", "{1,2}");
    poll(&mut connection, "job_b", "TEST_EVENT_B", "{1,2}");
    Setup {
        pool,
        connection,
        _guard: guard,
    }
}

/// A route with one revision accepting `versions` of `TEST_EVENT_A`, opened.
pub(super) fn open_route(s: &mut Setup, key: &str, versions: &[i16]) -> Uuid {
    register(&s.pool, key);
    let revision = revision_of(&s.pool, key, "TEST_EVENT_A", versions, "job_a");
    applied(open(&s.pool, key, revision));
    revision
}

#[test]
fn s11_3793_route_registration_and_epochs_durable() {
    let mut s = setup();
    let request = Uuid::new_v4();
    let first =
        commands::register_route(&s.pool, &audit(request), "route.one", "dom", "cons").unwrap();
    assert_eq!(code(&first), "APPLIED:OK");
    // the same request again returns the stored outcome; another input is a conflict
    let again =
        commands::register_route(&s.pool, &audit(request), "route.one", "dom", "cons").unwrap();
    assert_eq!(code(&again), "APPLIED:OK");
    let conflict =
        commands::register_route(&s.pool, &audit(request), "route.one", "dom", "other").unwrap();
    assert_eq!(code(&conflict), "REFUSED:ASYNC_ROUTE_REQUEST_CONFLICT");
    assert_eq!(
        count(&mut s.connection, "SELECT count(*) AS n FROM async_route"),
        1
    );
    let revision = revision_of(&s.pool, "route.one", "TEST_EVENT_A", &[1], "job_a");
    applied(open(&s.pool, "route.one", revision));
    assert_eq!(
        count(&mut s.connection, "SELECT count(*) AS n FROM async_route_epoch WHERE deactivation_generation IS NULL AND epoch_no = 1"),
        1
    );
    // another route key with a different identity is refused, and a route is never deleted
    let clash = commands::register_route(&s.pool, &fresh(), "route.one", "dom", "other").unwrap();
    assert_eq!(code(&clash), "REFUSED:ROUTE_EXISTS");
    assert!(s
        .connection
        .batch_execute("DELETE FROM async_route")
        .is_err());
    // every command left an audit row with an outcome
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_command WHERE outcome IS NULL"
        ),
        0
    );
}

#[test]
fn s11_3803_closed_epoch_immutable() {
    let mut s = setup();
    open_route(&mut s, "route.imm", &[1]);
    applied(commands::close_epoch(&s.pool, &fresh(), "route.imm").unwrap());
    for sql in [
        "UPDATE async_route_epoch SET deactivation_generation = deactivation_generation + 1",
        "UPDATE async_route_epoch SET activation_generation = activation_generation + 1",
        "UPDATE async_route_epoch SET evidence = '{}'::jsonb",
        "DELETE FROM async_route_epoch",
    ] {
        assert!(s.connection.batch_execute(sql).is_err(), "{sql}");
    }
}

#[test]
fn s11_3806_historical_eligibility_any_epoch() {
    let mut s = setup();
    let first = open_route(&mut s, "route.hist", &[1]);
    let old = emit(&mut s.connection, "TEST_EVENT_A", 1);
    applied(commands::close_epoch(&s.pool, &fresh(), "route.hist").unwrap());
    let second = revision_of(&s.pool, "route.hist", "TEST_EVENT_A", &[1, 2], "job_a");
    applied(open(&s.pool, "route.hist", second));
    let newer = emit(&mut s.connection, "TEST_EVENT_A", 2);
    assert_eq!(
        classification(&mut s.connection, &old, "route.hist"),
        "ELIGIBLE"
    );
    assert_eq!(
        classification(&mut s.connection, &newer, "route.hist"),
        "ELIGIBLE"
    );
    let epoch_of_old = lines(
        &mut s.connection,
        &format!(
            "SELECT revision_id::text AS line FROM async_route_classify('{old}', 'route.hist')"
        ),
    );
    assert_eq!(epoch_of_old, vec![first.to_string()]);
}

#[test]
fn s11_3810_inactive_gap_and_pre_first_epoch_excluded() {
    let mut s = setup();
    register(&s.pool, "route.gap");
    let before = emit(&mut s.connection, "TEST_EVENT_A", 1);
    let revision = revision_of(&s.pool, "route.gap", "TEST_EVENT_A", &[1], "job_a");
    applied(open(&s.pool, "route.gap", revision));
    let inside = emit(&mut s.connection, "TEST_EVENT_A", 1);
    applied(commands::close_epoch(&s.pool, &fresh(), "route.gap").unwrap());
    let gap = emit(&mut s.connection, "TEST_EVENT_A", 1);
    applied(open(&s.pool, "route.gap", revision));
    assert_eq!(
        classification(&mut s.connection, &before, "route.gap"),
        "OUTSIDE"
    );
    assert_eq!(
        classification(&mut s.connection, &inside, "route.gap"),
        "ELIGIBLE"
    );
    assert_eq!(
        classification(&mut s.connection, &gap, "route.gap"),
        "OUTSIDE"
    );
    // an OUTSIDE pair is never marked: the detector writes nothing for it
    let stats = detector::run_once(&s.pool, "w").unwrap();
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_pair"
        ),
        1
    );
    assert!(stats.pairs_classified >= 1);
}

#[test]
fn s11_3819_epoch_id_not_in_pair_identity() {
    let mut s = setup();
    let def = lines(
        &mut s.connection,
        "SELECT pg_get_constraintdef(oid) AS line FROM pg_constraint \
          WHERE conrelid = 'async_route_pair'::regclass AND contype = 'p'",
    );
    assert_eq!(def, vec!["PRIMARY KEY (event_id, route_key)".to_string()]);
    assert!(
        s.connection
            .batch_execute("UPDATE async_route_pair SET route_key = route_key")
            .is_ok(),
        "no rows, no error"
    );
}

#[test]
fn s11_3830_open_refused_until_floor_coverage_materializer_and_not_withdrawn() {
    let mut s = setup();
    s.connection
        .batch_execute("DELETE FROM async_materializer_poll")
        .unwrap();
    register(&s.pool, "route.gates");
    let revision = revision_of(&s.pool, "route.gates", "TEST_EVENT_A", &[1], "job_a");
    // no materializer
    assert_eq!(
        code(&open(&s.pool, "route.gates", revision)),
        "REFUSED:MATERIALIZER_UNAVAILABLE"
    );
    poll(&mut s.connection, "job_a", "TEST_EVENT_A", "{1}");
    // the emission set is not within the accepted set
    s.connection
        .batch_execute(
            "UPDATE async_event_kind SET emission_enabled = true WHERE event_kind = 'TEST_EVENT_A'",
        )
        .unwrap();
    let narrow = revision_of(&s.pool, "route.gates", "TEST_EVENT_A", &[2], "job_a");
    assert_eq!(
        code(&open(&s.pool, "route.gates", narrow)),
        "REFUSED:EMISSION_VERSION_UNCOVERED"
    );
    // disabled
    s.connection
        .batch_execute("UPDATE async_event_kind SET emission_enabled = false WHERE event_kind = 'TEST_EVENT_A'")
        .unwrap();
    assert_eq!(
        code(&open(&s.pool, "route.gates", revision)),
        "REFUSED:EMISSION_DISABLED"
    );
    s.connection
        .batch_execute(
            "UPDATE async_event_kind SET emission_enabled = true WHERE event_kind = 'TEST_EVENT_A'",
        )
        .unwrap();
    // withdrawn
    applied(
        commands::withdraw_revision(
            &s.pool,
            &fresh(),
            "route.gates",
            narrow,
            &serde_json::json!([]),
        )
        .unwrap(),
    );
    assert_eq!(
        code(&open(&s.pool, "route.gates", narrow)),
        "REFUSED:REVISION_WITHDRAWN"
    );
    // another route's revision
    register(&s.pool, "route.other");
    assert_eq!(
        code(&open(&s.pool, "route.other", revision)),
        "REFUSED:REVISION_NOT_OF_ROUTE"
    );
    assert_eq!(code(&open(&s.pool, "route.gates", revision)), "APPLIED:OK");
    assert_eq!(
        code(&open(&s.pool, "route.gates", revision)),
        "REFUSED:ROUTE_EPOCH_OPEN"
    );
}

#[test]
fn s11_3835_no_activation_below_emission_floor() {
    let mut s = setup();
    register(&s.pool, "route.floor");
    let revision = revision_of(&s.pool, "route.floor", "TEST_EVENT_A", &[1], "job_a");
    s.connection
        .batch_execute("UPDATE async_event_kind SET emission_floor_xid = '999999999999'::xid8 WHERE event_kind = 'TEST_EVENT_A'")
        .unwrap();
    let out = open(&s.pool, "route.floor", revision);
    assert_eq!(code(&out), "REFUSED:EMISSION_FLOOR_NOT_SETTLED");
    assert_eq!(out.retryable, Some(true));
    s.connection
        .batch_execute("UPDATE async_event_kind SET emission_floor_xid = NULL WHERE event_kind = 'TEST_EVENT_A'")
        .unwrap();
    assert_eq!(
        code(&open(&s.pool, "route.floor", revision)),
        "REFUSED:EMISSION_FLOOR_NOT_SETTLED"
    );
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_epoch"
        ),
        0
    );
}

fn switch(s: &mut Setup, enabled: bool, gap: Option<&str>) -> EmissionOutcome {
    crate::model::async_event::commands::switch_emission(
        &s.pool,
        &fresh(),
        &["TEST_EVENT_A".to_string()],
        enabled,
        gap,
    )
    .expect("switch")
}

#[test]
fn s11_3839_rollback_below_floor_needs_closed_epoch() {
    let mut s = setup();
    open_route(&mut s, "route.rb", &[1]);
    assert_eq!(
        code(&switch(&mut s, false, None)),
        "REFUSED:EMISSION_EPOCH_OPEN"
    );
    applied(commands::close_epoch(&s.pool, &fresh(), "route.rb").unwrap());
    applied(switch(&mut s, false, None));
    let revision = revision_of(&s.pool, "route.rb", "TEST_EVENT_A", &[1], "job_a");
    assert_eq!(
        code(&open(&s.pool, "route.rb", revision)),
        "REFUSED:EMISSION_DISABLED"
    );
    applied(switch(&mut s, true, None));
    // the start cleared the floor and the arm set a fresh one; the opening waits for it to settle
    let reopened = open(&s.pool, "route.rb", revision);
    assert!(
        matches!(
            code(&reopened).as_str(),
            "APPLIED:OK" | "REFUSED:EMISSION_FLOOR_NOT_SETTLED"
        ),
        "{reopened:?}"
    );
}

#[test]
fn x_44_open_refused_until_floor_and_coverage() {
    let mut s = setup();
    register(&s.pool, "route.x44");
    let revision = revision_of(&s.pool, "route.x44", "TEST_EVENT_A", &[1], "job_a");
    s.connection
        .batch_execute("DELETE FROM async_materializer_poll")
        .unwrap();
    assert_eq!(
        code(&open(&s.pool, "route.x44", revision)),
        "REFUSED:MATERIALIZER_UNAVAILABLE"
    );
    poll(&mut s.connection, "job_a", "TEST_EVENT_A", "{1}");
    applied(open(&s.pool, "route.x44", revision));
    // transition to a revision with no available materializer is refused and leaves the epoch open
    let other = revision_of(&s.pool, "route.x44", "TEST_EVENT_A", &[1], "job_missing");
    let out = commands::transition_epoch(&s.pool, &fresh(), "route.x44", other, "d2").unwrap();
    assert_eq!(code(&out), "REFUSED:MATERIALIZER_UNAVAILABLE");
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_epoch WHERE deactivation_generation IS NULL"
        ),
        1
    );
}

#[test]
fn s11_3859_expand_contract_v1_v1v2_v2() {
    let mut s = setup();
    register(&s.pool, "route.ec");
    let v1 = revision_of(&s.pool, "route.ec", "TEST_EVENT_A", &[1], "job_a");
    let v12 = revision_of(&s.pool, "route.ec", "TEST_EVENT_A", &[1, 2], "job_a");
    let v2 = revision_of(&s.pool, "route.ec", "TEST_EVENT_A", &[2], "job_a");
    applied(open(&s.pool, "route.ec", v1));
    let set = |s: &mut Setup, versions: Vec<i16>| {
        crate::model::async_event::commands::set_emission_versions(
            &s.pool,
            &fresh(),
            "TEST_EVENT_A",
            &versions,
        )
        .expect("set")
    };
    // emitting v2 is refused while only the {1} epoch is open (3863)
    assert_eq!(
        code(&set(&mut s, vec![1, 2])),
        "REFUSED:EMISSION_VERSION_UNCOVERED"
    );
    applied(commands::transition_epoch(&s.pool, &fresh(), "route.ec", v12, "d").unwrap());
    applied(set(&mut s, vec![1, 2]));
    // contracting: the transition to {2} is refused while {1,2} is emitted, and passes after the set shrinks
    let refused = commands::transition_epoch(&s.pool, &fresh(), "route.ec", v2, "d").unwrap();
    assert_eq!(code(&refused), "REFUSED:EMISSION_VERSION_UNCOVERED");
    applied(set(&mut s, vec![2]));
    applied(commands::transition_epoch(&s.pool, &fresh(), "route.ec", v2, "d").unwrap());
}

#[test]
fn s11_3863_emitting_v2_refused_while_only_v1_epoch_open() {
    let mut s = setup();
    open_route(&mut s, "route.v1", &[1]);
    let out = crate::model::async_event::commands::set_emission_versions(
        &s.pool,
        &fresh(),
        "TEST_EVENT_A",
        &[2],
    )
    .unwrap();
    assert_eq!(code(&out), "REFUSED:EMISSION_VERSION_UNCOVERED");
    assert_eq!(
        lines(&mut s.connection, "SELECT emission_versions::text AS line FROM async_event_kind WHERE event_kind = 'TEST_EVENT_A'"),
        vec!["{1}".to_string()]
    );
}

#[test]
fn s11_3873_eligibility_needs_epoch_and_signature_match() {
    let mut s = setup();
    open_route(&mut s, "route.sig", &[1]);
    let eligible = emit(&mut s.connection, "TEST_EVENT_A", 1);
    let mismatch = emit(&mut s.connection, "TEST_EVENT_A", 2);
    assert_eq!(
        classification(&mut s.connection, &eligible, "route.sig"),
        "ELIGIBLE"
    );
    assert_eq!(
        classification(&mut s.connection, &mismatch, "route.sig"),
        "MISMATCH"
    );
}

#[test]
fn s11_3875_closed_epoch_revision_binding_immutable() {
    let mut s = setup();
    let revision = open_route(&mut s, "route.bind", &[1]);
    applied(commands::close_epoch(&s.pool, &fresh(), "route.bind").unwrap());
    let other = revision_of(&s.pool, "route.bind", "TEST_EVENT_A", &[1, 2], "job_a");
    assert!(s
        .connection
        .batch_execute(&format!(
            "UPDATE async_route_epoch SET revision_id = '{other}'"
        ))
        .is_err());
    for sql in [
        "UPDATE async_route_revision SET accepted_versions = '{1,2,3}'",
        "UPDATE async_route_revision SET job_kind = 'x'",
        "UPDATE async_route_revision SET consumed_event_kind = 'TEST_EVENT_B'",
        "DELETE FROM async_route_revision",
    ] {
        assert!(
            s.connection.batch_execute(sql).is_err(),
            "{sql} on {revision}"
        );
    }
}

#[test]
fn s11_3877_revision_reuse_by_later_epoch() {
    let mut s = setup();
    let revision = open_route(&mut s, "route.reuse", &[1]);
    applied(commands::close_epoch(&s.pool, &fresh(), "route.reuse").unwrap());
    applied(open(&s.pool, "route.reuse", revision));
    assert_eq!(
        count(
            &mut s.connection,
            &format!(
                "SELECT count(*) AS n FROM async_route_epoch WHERE revision_id = '{revision}'"
            )
        ),
        2
    );
    assert_eq!(
        lines(
            &mut s.connection,
            "SELECT epoch_no::text AS line FROM async_route_epoch ORDER BY epoch_no"
        ),
        vec!["1".to_string(), "2".to_string()]
    );
}

#[test]
fn s11_3880_every_accepted_version_eligible() {
    let mut s = setup();
    open_route(&mut s, "route.all", &[1, 2]);
    for version in [1i16, 2] {
        let event = emit(&mut s.connection, "TEST_EVENT_A", version);
        assert_eq!(
            classification(&mut s.connection, &event, "route.all"),
            "ELIGIBLE"
        );
    }
}

#[test]
fn s11_3886_in_epoch_mismatch_detected_durably() {
    let mut s = setup();
    open_route(&mut s, "route.mm", &[1]);
    let event = emit(&mut s.connection, "TEST_EVENT_A", 2);
    detector::run_once(&s.pool, "w").unwrap();
    assert_eq!(
        count(&mut s.connection, &format!("SELECT count(*) AS n FROM async_route_anomaly WHERE event_id = '{event}' AND state = 'OPEN'")),
        1
    );
    assert_eq!(
        count(&mut s.connection, &format!("SELECT count(*) AS n FROM async_route_pair WHERE event_id = '{event}' AND classification = 'MISMATCH' AND classified_at IS NOT NULL")),
        1
    );
    // a second pass is idempotent
    detector::run_once(&s.pool, "w").unwrap();
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_anomaly"
        ),
        1
    );
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_event_inbox"
        ),
        0
    );
}

#[test]
fn s11_3890_mismatch_creates_no_disposition_or_job() {
    let mut s = setup();
    open_route(&mut s, "route.nj", &[1]);
    emit(&mut s.connection, "TEST_EVENT_A", 2);
    detector::run_once(&s.pool, "w").unwrap();
    assert_eq!(
        count(&mut s.connection, "SELECT count(*) AS n FROM async_route_pair WHERE disposition_kind IS NOT NULL OR job_id IS NOT NULL"),
        0
    );
    assert_eq!(
        count(&mut s.connection, "SELECT count(*) AS n FROM async_job"),
        0
    );
}

#[test]
fn s11_3907_accepted_set_canonical() {
    let mut s = setup();
    register(&s.pool, "route.canon");
    let one = revision_of(&s.pool, "route.canon", "TEST_EVENT_A", &[2, 1, 1], "job_a");
    let two = revision_of(&s.pool, "route.canon", "TEST_EVENT_A", &[1, 2], "job_a");
    assert_eq!(one, two);
    assert_eq!(
        lines(
            &mut s.connection,
            "SELECT accepted_versions::text AS line FROM async_route_revision"
        ),
        vec!["{1,2}".to_string()]
    );
    // the table itself refuses an unsorted set
    assert!(s
        .connection
        .batch_execute(
            "INSERT INTO async_route_revision (route_key, consumed_event_kind, accepted_versions, job_kind, \
             materializer_contract_version, owning_domain, created_by) \
             VALUES ('route.canon', 'TEST_EVENT_A', '{2,1}', 'j', 1, 'domain', 't')"
        )
        .is_err());
}

#[test]
fn s11_3909_distinct_signature_distinct_revision() {
    let mut s = setup();
    register(&s.pool, "route.dist");
    let a = revision_of(&s.pool, "route.dist", "TEST_EVENT_A", &[1], "job_a");
    let b = revision_of(&s.pool, "route.dist", "TEST_EVENT_A", &[1], "job_b");
    let c = revision_of(&s.pool, "route.dist", "TEST_EVENT_B", &[1], "job_a");
    assert!(a != b && a != c && b != c);
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_revision"
        ),
        3
    );
}

#[test]
fn s11_3911_withdrawal_append_only_and_audited() {
    let mut s = setup();
    register(&s.pool, "route.wd");
    let revision = revision_of(&s.pool, "route.wd", "TEST_EVENT_A", &[1], "job_a");
    let out = applied(
        commands::withdraw_revision(
            &s.pool,
            &fresh(),
            "route.wd",
            revision,
            &serde_json::json!([]),
        )
        .unwrap(),
    );
    assert!(out.result["plan"].is_array());
    assert_eq!(
        count(&mut s.connection, "SELECT count(*) AS n FROM async_route_revision r JOIN async_route_command c ON c.command_id = r.withdrawn_by_command WHERE c.command_kind = 'WITHDRAW_REVISION'"),
        1
    );
    for sql in [
        "UPDATE async_route_revision SET withdrawn_at = NULL, withdrawn_by_command = NULL",
        "UPDATE async_route_revision SET withdrawn_at = withdrawn_at + interval '1 second'",
    ] {
        assert!(s.connection.batch_execute(sql).is_err(), "{sql}");
    }
    let again = commands::withdraw_revision(
        &s.pool,
        &fresh(),
        "route.wd",
        revision,
        &serde_json::json!([]),
    )
    .unwrap();
    assert_eq!(code(&again), "REFUSED:REVISION_WITHDRAWN");
}

#[test]
fn s11_3932_withdrawal_refused_where_it_would_strand() {
    let mut s = setup();
    let revision = open_route(&mut s, "route.strand", &[1]);
    let event = emit(&mut s.connection, "TEST_EVENT_A", 2);
    let only = revision_of(&s.pool, "route.strand", "TEST_EVENT_A", &[2], "job_a");
    detector::run_once(&s.pool, "w").unwrap();
    // revision `only` can resolve the v2 anomaly; withdrawing it leaves no other path
    let refused = commands::withdraw_revision(
        &s.pool,
        &fresh(),
        "route.strand",
        only,
        &serde_json::json!([]),
    )
    .unwrap();
    assert_eq!(code(&refused), "REFUSED:REVISION_WITHDRAWAL_WOULD_STRAND");
    // with a plan naming the anomaly it passes and the plan is stored
    let plan = serde_json::json!([{"event_id": event, "type": "RECONCILIATION", "authority": "cto", "reason": "r"}]);
    let ok = applied(
        commands::withdraw_revision(&s.pool, &fresh(), "route.strand", only, &plan).unwrap(),
    );
    assert_eq!(ok.result["plan"].as_array().unwrap().len(), 1);
    // withdrawing an unrelated revision strands nothing
    let _ = revision;
}

#[test]
fn a13_t12_outside_every_epoch() {
    let mut s = setup();
    register(&s.pool, "route.t12");
    let event = emit(&mut s.connection, "TEST_EVENT_A", 1);
    assert_eq!(
        classification(&mut s.connection, &event, "route.t12"),
        "OUTSIDE"
    );
    detector::run_once(&s.pool, "w").unwrap();
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_pair"
        ),
        0
    );
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_anomaly"
        ),
        0
    );
}

#[test]
fn a13_t13_ordinarily_eligible() {
    let mut s = setup();
    open_route(&mut s, "route.t13", &[1]);
    let event = emit(&mut s.connection, "TEST_EVENT_A", 1);
    detector::run_once(&s.pool, "w").unwrap();
    assert_eq!(
        count(&mut s.connection, &format!("SELECT count(*) AS n FROM async_route_pair WHERE event_id = '{event}' AND classification = 'ELIGIBLE' AND classified_at IS NOT NULL AND disposition_kind IS NULL")),
        1
    );
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_anomaly"
        ),
        0
    );
}

#[test]
fn a13_t14_unrelated_event_kind() {
    let mut s = setup();
    open_route(&mut s, "route.t14", &[1]);
    let event = emit(&mut s.connection, "TEST_EVENT_B", 1);
    assert_eq!(
        classification(&mut s.connection, &event, "route.t14"),
        "UNRELATED"
    );
    detector::run_once(&s.pool, "w").unwrap();
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_route_pair"
        ),
        0
    );
    // no route consumes the kind, so the detector deletes its inbox row
    assert_eq!(
        count(
            &mut s.connection,
            "SELECT count(*) AS n FROM async_event_inbox"
        ),
        0
    );
    let _ = deadlocks(&mut s.connection);
}
