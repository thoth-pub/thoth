//! R1 rows that call the emission functions, which set `transaction_timeout` and so need
//! PostgreSQL 17 (spec 5.4, 6.5). They run in CI (`async_r1_rust.yml` and the full suite).

use std::thread;
use std::time::{Duration, Instant};

use diesel::connection::SimpleConnection;
use diesel::PgConnection;
use uuid::Uuid as RawUuid;

use super::commands::{switch_emission, Audit};
use super::tests::{connect, count, events, lines};
use crate::model::tests::db::{create_imprint, create_publisher, setup_test_db};
use crate::model::Uuid;

const ADVISORY_WAITERS: &str =
    "SELECT count(*) AS n FROM pg_locks WHERE locktype = 'advisory' AND NOT granted";

fn kinds() -> Vec<String> {
    vec!["WORK_CHANGED".to_string(), "WORK_DELETED".to_string()]
}

fn audit(reason: &'static str) -> Audit<'static> {
    Audit {
        request_id: Uuid::from(RawUuid::new_v4()),
        actor: "staff",
        authority: "cto",
        reason,
    }
}

fn wait_until(connection: &mut PgConnection, sql: &str, at_least: i64) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while count(connection, sql) < at_least {
        assert!(Instant::now() < deadline, "barrier not reached: {sql}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn answer(connection: &mut PgConnection, call: &str) -> String {
    lines(connection, &format!("SELECT ({call})::text AS line"))
        .pop()
        .expect("an answer")
}

#[test]
fn m_switch_runs_as_application_role_from_sql() {
    let (_guard, _pool) = setup_test_db();
    let mut connection = connect();
    connection
        .batch_execute(
            "CREATE ROLE r1_app NOLOGIN;
             GRANT USAGE ON SCHEMA public TO r1_app;
             GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO r1_app;
             GRANT EXECUTE ON ALL FUNCTIONS IN SCHEMA public TO r1_app;
             SET ROLE r1_app",
        )
        .expect("the application role");
    let switched = answer(
        &mut connection,
        "async_event_emission_switch(array['WORK_CHANGED','WORK_DELETED'], true, 'app', 'cto', 'start')",
    );
    let armed = answer(
        &mut connection,
        "async_event_emission_arm(array['WORK_CHANGED','WORK_DELETED'], 'app', 'cto', 'arm')",
    );
    connection.batch_execute("RESET ROLE").ok();
    let enabled = count(
        &mut connection,
        "SELECT count(*) AS n FROM async_event_kind WHERE emission_enabled AND emission_floor_xid IS NOT NULL",
    );
    connection
        .batch_execute("DROP OWNED BY r1_app; DROP ROLE r1_app")
        .ok();
    assert!(switched.contains("APPLIED"), "{switched}");
    assert!(armed.contains("APPLIED"), "{armed}");
    assert_eq!(enabled, 2, "both kinds are on and armed");
}

#[test]
fn m_switch_stop_is_a_clean_cut() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    let start = switch_emission(&pool, &audit("start"), &kinds(), true, None).expect("start");
    assert_eq!(start.outcome, "APPLIED", "{start:?}");
    let insert = format!(
        "INSERT INTO work (work_type, work_status, imprint_id, edition) \
         VALUES ('monograph', 'forthcoming', '{}', 1)",
        imprint.imprint_id
    );
    // a writer holds the shared key with its event uncommitted
    let mut first = connect();
    first.batch_execute("BEGIN").unwrap();
    first.batch_execute(&insert).unwrap();
    // the stop requests the exclusive key and waits for it
    let stop_pool = pool.clone();
    let stopping =
        thread::spawn(move || switch_emission(&stop_pool, &audit("stop"), &kinds(), false, None));
    wait_until(&mut connection, ADVISORY_WAITERS, 1);
    assert!(
        !stopping.is_finished(),
        "the stop waits for the open writer"
    );
    // a second writer asks for the shared key behind the waiting stop
    let sql = insert.clone();
    let second = thread::spawn(move || connect().batch_execute(&sql).map_err(|e| e.to_string()));
    wait_until(&mut connection, ADVISORY_WAITERS, 2);
    first.batch_execute("COMMIT").unwrap();
    let stop = stopping.join().expect("thread").expect("the stop answers");
    assert_eq!(stop.outcome, "APPLIED", "{stop:?}");
    second
        .join()
        .expect("thread")
        .expect("the second insert succeeds");
    assert_eq!(
        events(&mut connection, "WORK_CHANGED"),
        1,
        "the first writer's event committed before the stop; the second writer, behind the stop, emitted none"
    );
    connection.batch_execute(&insert).unwrap();
    assert_eq!(
        events(&mut connection, "WORK_CHANGED"),
        1,
        "nothing emits after the stop"
    );
}

#[test]
fn m_arm_holds_keys_against_stop_and_start() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let start = switch_emission(&pool, &audit("start"), &kinds(), true, None).expect("start");
    assert_eq!(start.outcome, "APPLIED", "{start:?}");
    // an arm in progress: its transaction holds both exclusive keys until it commits
    let mut arming = connect();
    arming.batch_execute("BEGIN").unwrap();
    let armed = answer(
        &mut arming,
        "async_event_emission_arm(array['WORK_CHANGED','WORK_DELETED'], 'staff', 'cto', 'arm again')",
    );
    assert!(
        armed.contains("APPLIED") || armed.contains("REFUSED"),
        "{armed}"
    );
    let stop_pool = pool.clone();
    let stopping =
        thread::spawn(move || switch_emission(&stop_pool, &audit("stop"), &kinds(), false, None));
    wait_until(&mut connection, ADVISORY_WAITERS, 1);
    assert!(
        !stopping.is_finished(),
        "a stop requested during the arm waits for it"
    );
    arming.batch_execute("COMMIT").unwrap();
    let stop = stopping.join().expect("thread").expect("answer");
    assert_eq!(stop.outcome, "APPLIED", "{stop:?}");
    assert_eq!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM async_event_kind WHERE emission_enabled"
        ),
        0
    );
}

/// One session that opens a transaction, calls an emission function and then goes quiet. It must
/// be ended by `idle_in_transaction_session_timeout` (1 s) and its timeouts must read back non-zero.
fn stalled(call: &str, release: Option<&str>) {
    let mut watcher = connect();
    let mut session = connect();
    let pid = count(&mut session, "SELECT pg_backend_pid()::bigint AS n");
    assert_eq!(
        lines(
            &mut session,
            "SELECT current_setting('transaction_timeout') AS line"
        ),
        vec!["0".to_string()],
        "transaction_timeout is 0 before the member's own SET"
    );
    session.batch_execute("BEGIN").unwrap();
    let result = answer(&mut session, call);
    assert!(!result.is_empty(), "{call}");
    for setting in [
        "idle_in_transaction_session_timeout",
        "statement_timeout",
        "tcp_user_timeout",
        "transaction_timeout",
    ] {
        let value = lines(
            &mut session,
            &format!("SELECT current_setting('{setting}') AS line"),
        );
        assert!(
            !value[0].starts_with('0'),
            "{setting} must not be 0 after {call}: {value:?}"
        );
    }
    let went_quiet = Instant::now();
    if let Some(sql) = release {
        // a queued writer behind the holder proceeds once the holder is ended
        let queued = sql.to_string();
        let writer =
            thread::spawn(move || connect().batch_execute(&queued).map_err(|e| e.to_string()));
        wait_until(&mut watcher, ADVISORY_WAITERS, 1);
        writer
            .join()
            .expect("thread")
            .expect("the queued writer proceeds");
        assert!(went_quiet.elapsed() < Duration::from_secs(9) + Duration::from_millis(250));
    }
    while count(
        &mut watcher,
        &format!("SELECT count(*) AS n FROM pg_stat_activity WHERE pid = {pid}"),
    ) > 0
    {
        assert!(
            went_quiet.elapsed() < Duration::from_millis(1250) + Duration::from_millis(750),
            "{call}: the stalled session was not ended in time"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn m_key_holder_with_stalled_client_ended_within_bound() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    let start = switch_emission(&pool, &audit("start"), &kinds(), true, None).expect("start");
    assert_eq!(start.outcome, "APPLIED", "{start:?}");
    let insert = format!(
        "INSERT INTO work (work_type, work_status, imprint_id, edition) \
         VALUES ('monograph', 'forthcoming', '{}', 1)",
        imprint.imprint_id
    );
    // (i) applied, and a queued writer proceeds after the holder is ended
    stalled(
        "async_event_emission_arm(array['WORK_CHANGED','WORK_DELETED'], 't', 'cto', 'applied')",
        Some(&insert),
    );
    // a stored outcome and an in-progress answer
    let command: String = lines(
        &mut connection,
        "INSERT INTO async_route_command (request_id, command_kind, actor, authority, reason, input_digest)
              VALUES (uuid_generate_v4(), 'ARM_EMISSION', 't', 'a', 'r', 'd') RETURNING command_id::text AS line",
    )
    .pop()
    .unwrap();
    let decided = answer(
        &mut connection,
        &format!("async_event_emission_arm(array['WORK_CHANGED','WORK_DELETED'], 't', 'cto', 'r', '{command}')"),
    );
    assert!(decided.contains("outcome"), "{decided}");
    stalled(
        &format!("async_event_emission_arm(array['WORK_CHANGED','WORK_DELETED'], 't', 'cto', 'r', '{command}')"),
        None,
    );
    let pending: String = lines(
        &mut connection,
        "INSERT INTO async_route_command (request_id, command_kind, actor, authority, reason, input_digest)
              VALUES (uuid_generate_v4(), 'ARM_EMISSION', 't', 'a', 'r', 'd2') RETURNING command_id::text AS line",
    )
    .pop()
    .unwrap();
    let mut locker = connect();
    locker
        .batch_execute(&format!(
            "BEGIN; SELECT 1 FROM async_route_command WHERE command_id = '{pending}' FOR UPDATE"
        ))
        .unwrap();
    stalled(
        &format!("async_event_emission_arm(array['WORK_CHANGED','WORK_DELETED'], 't', 'cto', 'r', '{pending}')"),
        None,
    );
    locker.batch_execute("ROLLBACK").unwrap();
    // a refusal returned as an outcome, and set_emission_versions
    stalled(
        "async_event_emission_switch(array['NO_SUCH_KIND'], true, 't', 'cto', 'refused')",
        None,
    );
    stalled(
        "async_event_set_emission_versions('WORK_CHANGED', array[1,2]::smallint[], 't', 'cto', 'versions')",
        None,
    );
}

#[test]
fn m_switch_refused_busy_as_stored_retryable_outcome() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    // a holder with the exclusive key: the switch waits lock_timeout (2 s) and records ROUTE_BUSY
    let mut holder = connect();
    holder
        .batch_execute("BEGIN; SELECT pg_advisory_xact_lock(1095981393, hashtext('WORK_CHANGED'))")
        .expect("the holder");
    let request = audit("busy");
    let started = Instant::now();
    let busy = switch_emission(&pool, &request, &kinds(), true, None).expect("an outcome");
    assert!(started.elapsed() < Duration::from_secs(6), "bounded wait");
    assert_eq!(busy.outcome, "REFUSED", "{busy:?}");
    assert_eq!(busy.code.as_deref(), Some("ROUTE_BUSY"), "{busy:?}");
    assert_eq!(busy.retryable, Some(true));
    holder.batch_execute("ROLLBACK").unwrap();
    assert_eq!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM async_event_kind WHERE emission_enabled"
        ),
        0,
        "the refused switch changed nothing"
    );
    // the same request id returns the stored outcome without running again
    let again = switch_emission(&pool, &request, &kinds(), true, None).expect("stored");
    assert_eq!(again.code.as_deref(), Some("ROUTE_BUSY"), "{again:?}");
}

#[test]
fn m_emission_versions_locked_for_work_kinds() {
    let (_guard, _pool) = setup_test_db();
    let mut connection = connect();
    let answer = answer(
        &mut connection,
        "async_event_set_emission_versions('WORK_CHANGED', array[1,2]::smallint[], 'staff', 'cto', 'locked')",
    );
    assert!(answer.contains("EMISSION_VERSIONS_LOCKED"), "{answer}");
    assert_eq!(
        lines(
            &mut connection,
            "SELECT emission_versions::text AS line FROM async_event_kind WHERE event_kind = 'WORK_CHANGED'"
        ),
        vec!["{1}".to_string()]
    );
}

#[test]
fn m_deadlock_counter_does_not_move_during_key_contention() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let before = count(
        &mut connection,
        "SELECT deadlocks::bigint AS n FROM pg_stat_database WHERE datname = current_database()",
    );
    let start = switch_emission(&pool, &audit("start"), &kinds(), true, None).expect("start");
    assert_eq!(start.outcome, "APPLIED", "{start:?}");
    let stop = switch_emission(&pool, &audit("stop"), &kinds(), false, None).expect("stop");
    assert_eq!(stop.outcome, "APPLIED", "{stop:?}");
    let after = count(
        &mut connection,
        "SELECT deadlocks::bigint AS n FROM pg_stat_database WHERE datname = current_database()",
    );
    assert_eq!(after, before, "no deadlock between switch, arm and writers");
}
