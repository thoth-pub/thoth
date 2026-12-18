//! R1 rows of the Part 2 test matrix under their binding names, on the real schema (spec 5.1 to 5.4
//! and section 4.3). Rows that need PostgreSQL 17 (`transaction_timeout`) live in `rows17`.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use diesel::connection::SimpleConnection;
use diesel::PgConnection;

use super::tests::{connect, count, deadlocks, emission, events, lines};
use crate::db::PgPool;
use crate::model::tests::db::{
    create_imprint, create_publisher, create_work, reset_db, setup_test_db,
};

/// One row per table that carries a work-bump trigger (the inventory of spec 5.3): the statement
/// that changes a row of it, and how many events the unrelated second work receives.
const TOUCHES: [(&str, &str, i64); 26] = [
    (
        "abstract",
        "UPDATE abstract SET content = content || 'x'",
        0,
    ),
    (
        "additional_resource",
        "UPDATE additional_resource SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "affiliation",
        "UPDATE affiliation SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "award",
        "UPDATE award SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "biography",
        "UPDATE biography SET content = content || 'x'",
        0,
    ),
    (
        "book_review",
        "UPDATE book_review SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "contribution",
        "UPDATE contribution SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "contributor",
        "UPDATE contributor SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "endorsement",
        "UPDATE endorsement SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "file",
        "UPDATE file SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "file_upload",
        "UPDATE file_upload SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "funding",
        "UPDATE funding SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "imprint",
        "UPDATE imprint SET updated_at = updated_at + interval '1 second'",
        1,
    ),
    (
        "institution",
        "UPDATE institution SET institution_name = institution_name || 'x'",
        0,
    ),
    (
        "issue",
        "UPDATE issue SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "language",
        "UPDATE language SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "location",
        "UPDATE location SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "price",
        "UPDATE price SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "publication",
        "UPDATE publication SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "publisher",
        "UPDATE publisher SET updated_at = updated_at + interval '1 second'",
        1,
    ),
    (
        "reference",
        "UPDATE reference SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "series",
        "UPDATE series SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "subject",
        "UPDATE subject SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "title",
        "UPDATE title SET full_title = full_title || 'x'",
        0,
    ),
    (
        "work_featured_video",
        "UPDATE work_featured_video SET updated_at = updated_at + interval '1 second'",
        0,
    ),
    (
        "work_relation",
        "UPDATE work_relation SET updated_at = updated_at + interval '1 second'",
        2,
    ),
];

/// A child row in each of the 26 tables for work `{w}` (and the related work `{v}`).
const FIXTURE: &str = include_str!("fixture.sql");

struct World {
    a: String,
    b: String,
    imprint: String,
    publisher: String,
}

/// Two works of one imprint, with the fixture's rows hanging off the first, written while emission
/// is on, so every fixture insert is itself an emitting write.
fn world(pool: &PgPool, connection: &mut PgConnection) -> World {
    let publisher = create_publisher(pool);
    let imprint = create_imprint(pool, &publisher);
    let a = create_work(pool, &imprint);
    let b = create_work(pool, &imprint);
    let world = World {
        a: a.work_id.to_string(),
        b: b.work_id.to_string(),
        imprint: imprint.imprint_id.to_string(),
        publisher: publisher.publisher_id.to_string(),
    };
    emission(connection, true);
    connection
        .batch_execute(
            &FIXTURE
                .replace("{w}", &world.a)
                .replace("{v}", &world.b)
                .replace("{i}", &world.imprint),
        )
        .expect("the fixture");
    world
}

fn work_events(connection: &mut PgConnection, work: &str) -> i64 {
    count(
        connection,
        &format!("SELECT count(*) AS n FROM async_event WHERE payload->>'work_id' = '{work}'"),
    )
}

fn touch(connection: &mut PgConnection, world: &World, table: &str) -> (i64, i64) {
    let sql = TOUCHES
        .iter()
        .find(|(name, _, _)| *name == table)
        .unwrap_or_else(|| panic!("no touch statement for {table}"))
        .1;
    let (a0, b0) = (
        work_events(connection, &world.a),
        work_events(connection, &world.b),
    );
    connection
        .batch_execute(sql)
        .unwrap_or_else(|error| panic!("{table}: {error}"));
    (
        work_events(connection, &world.a) - a0,
        work_events(connection, &world.b) - b0,
    )
}

#[test]
fn m_inventory_every_trigger_table_emits_for_its_work() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    // the inventory is read from the catalog, so a new child table without a row here fails
    let found: BTreeSet<String> = lines(
        &mut connection,
        "SELECT DISTINCT c.relname::text AS line FROM pg_trigger t
           JOIN pg_class c ON c.oid = t.tgrelid
           JOIN pg_proc p ON p.oid = t.tgfoid
          WHERE NOT t.tgisinternal AND p.proname LIKE '%updated_at_with_relations'
            AND c.relnamespace = 'public'::regnamespace",
    )
    .into_iter()
    .collect();
    let listed: BTreeSet<String> = TOUCHES
        .iter()
        .map(|(name, _, _)| name.to_string())
        .collect();
    assert_eq!(
        found, listed,
        "a table with a work-bump trigger needs an inventory row"
    );
    let world = world(&pool, &mut connection);
    assert!(
        work_events(&mut connection, &world.a) >= 20,
        "each fixture insert on a section 5.3 table emitted for the work: {}",
        work_events(&mut connection, &world.a)
    );
    for (table, _, expected_b) in TOUCHES {
        let (on_a, on_b) = touch(&mut connection, &world, table);
        assert!(on_a >= 1, "{table}: a change emitted nothing for its work");
        assert_eq!(on_b, expected_b, "{table}: events of the unrelated work");
    }
}

#[test]
fn m_inventory_fan_out_contributor_imprint_publisher_series_institution() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let world = world(&pool, &mut connection);
    for (table, on_b) in [
        ("contributor", 0),
        ("imprint", 1),
        ("publisher", 1),
        ("series", 0),
        ("institution", 0),
    ] {
        let (a, b) = touch(&mut connection, &world, table);
        assert!(a >= 1, "{table}: the work it is attached to");
        assert_eq!(b, on_b, "{table}: the work it is not attached to");
    }
}

#[test]
fn m_inventory_cascade_deletes_publisher_imprint_series_contributor_institution() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    for parent in [
        "publisher",
        "imprint",
        "series",
        "contributor",
        "institution",
    ] {
        reset_db(&pool).expect("reset");
        let world = world(&pool, &mut connection);
        let (deleted0, changed0) = (
            events(&mut connection, "WORK_DELETED"),
            events(&mut connection, "WORK_CHANGED"),
        );
        let statement = match parent {
            "publisher" => format!(
                "DELETE FROM publisher WHERE publisher_id = '{}'",
                world.publisher
            ),
            "imprint" => format!("DELETE FROM imprint WHERE imprint_id = '{}'", world.imprint),
            other => format!("DELETE FROM {other}"),
        };
        connection.batch_execute(&statement).expect(parent);
        let deleted = events(&mut connection, "WORK_DELETED") - deleted0;
        let changed = events(&mut connection, "WORK_CHANGED") - changed0;
        match parent {
            "publisher" | "imprint" => {
                assert_eq!(deleted, 2, "{parent}: one WORK_DELETED per work");
                assert_eq!(
                    count(
                        &mut connection,
                        &format!(
                            "SELECT count(*) AS n FROM async_event WHERE event_kind = 'WORK_DELETED' \
                             AND payload->>'work_id' IN ('{}','{}')",
                            world.a, world.b
                        )
                    ),
                    2,
                    "{parent}: each work exactly once"
                );
            }
            _ => {
                assert_eq!(deleted, 0, "{parent}: no work is deleted");
                assert!(changed >= 1, "{parent}: the attached work changed");
            }
        }
    }
}

#[test]
fn m_inventory_non_inputs_emit_nothing() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let world = world(&pool, &mut connection);
    connection
        .batch_execute(
            "UPDATE institution SET ror = 'https://ror.org/02mhbdp94', ror_status = 'active'",
        )
        .expect("a ror, which is an input");
    let before = count(&mut connection, "SELECT count(*) AS n FROM async_event");
    connection
        .batch_execute(&format!(
            "UPDATE institution SET ror_status = 'inactive', ror_successor = 'https://ror.org/05gq02987';
             INSERT INTO contact (publisher_id, email) VALUES ('{p}', 'a@example.org');
             UPDATE contact SET email = 'b@example.org';
             INSERT INTO publisher_distribution_platform (publisher_id, platform, enabled, activation_id, enabled_at)
                  VALUES ('{p}', 'OAPEN', true, uuid_generate_v4(), now());
             UPDATE publisher_distribution_platform SET enabled = false, disabled_at = now();",
            p = world.publisher
        ))
        .expect("the non-input writes");
    assert_eq!(
        count(&mut connection, "SELECT count(*) AS n FROM async_event"),
        before,
        "ror_status, ror_successor, contact and publisher_distribution_platform are not work inputs"
    );
}

#[test]
fn m_metrics_writers_emit_nothing() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let _world = world(&pool, &mut connection);
    // no Metrics table carries a trigger that reaches a work, and the only triggers calling the
    // emitter are the two on `work` itself
    assert_eq!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid
               JOIN pg_proc p ON p.oid = t.tgfoid
              WHERE NOT t.tgisinternal AND c.relname LIKE 'metric%'
                AND (p.prosrc ILIKE '%update work%' OR p.prosrc ILIKE '%async_event%')"
        ),
        0,
        "a Metrics table must not bump or emit for a work"
    );
    assert_eq!(
        lines(
            &mut connection,
            "SELECT c.relname::text AS line FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid
               JOIN pg_proc p ON p.oid = t.tgfoid
              WHERE NOT t.tgisinternal AND p.proname IN ('async_work_emit', 'async_work_truncate_guard')
              ORDER BY 1"
        ),
        vec!["work".to_string(), "work".to_string()]
    );
    // a real write path of a Metrics table, with emission on, emits nothing
    let before = count(&mut connection, "SELECT count(*) AS n FROM async_event");
    connection
        .batch_execute(
            "INSERT INTO metric_platform (code, display_name, ownership_class, enabled)
                  VALUES ('r1-probe', 'R1 probe', 'THOTH_MANAGED', true);
             UPDATE metric_platform SET display_name = 'R1 probe 2' WHERE code = 'r1-probe';
             DELETE FROM metric_platform WHERE code = 'r1-probe'",
        )
        .expect("a Metrics registry write");
    assert_eq!(
        count(&mut connection, "SELECT count(*) AS n FROM async_event"),
        before
    );
}

#[test]
fn m_emit_disabled_inserts_nothing_and_takes_no_key() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let deadlocks_before = deadlocks(&mut connection);
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    // another session holds the exclusive routing key of WORK_CHANGED while emission is off
    let mut holder = connect();
    holder
        .batch_execute("BEGIN; SELECT pg_advisory_xact_lock(1095981393, hashtext('WORK_CHANGED'))")
        .expect("the holder");
    let started = Instant::now();
    let _work = create_work(&pool, &imprint);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "a disabled writer must not wait for the key"
    );
    holder.batch_execute("ROLLBACK").ok();
    assert_eq!(
        count(&mut connection, "SELECT count(*) AS n FROM async_event"),
        0
    );
    thread::sleep(Duration::from_millis(1200));
    assert_eq!(deadlocks(&mut connection), deadlocks_before, "no deadlock");
}

#[test]
fn m_emit_shared_key_does_not_serialize_writers() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let deadlocks_before = deadlocks(&mut connection);
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    emission(&mut connection, true);
    let insert = |tag: &str| {
        format!(
            "INSERT INTO work (work_type, work_status, imprint_id, edition) \
             VALUES ('monograph', 'forthcoming', '{}', 1) /* {tag} */",
            imprint.imprint_id
        )
    };
    let mut first = connect();
    let mut second = connect();
    first.batch_execute("BEGIN").unwrap();
    first.batch_execute(&insert("one")).unwrap();
    second.batch_execute("BEGIN").unwrap();
    // the second writer takes the same shared key while the first still holds it
    let started = Instant::now();
    second.batch_execute(&insert("two")).unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "no waiting between writers"
    );
    // commit in the opposite order of the starts, then in the same order in a second round
    second.batch_execute("COMMIT").unwrap();
    first.batch_execute("COMMIT").unwrap();
    assert_eq!(events(&mut connection, "WORK_CHANGED"), 2);
    first.batch_execute("BEGIN").unwrap();
    first.batch_execute(&insert("three")).unwrap();
    second.batch_execute("BEGIN").unwrap();
    second.batch_execute(&insert("four")).unwrap();
    first.batch_execute("COMMIT").unwrap();
    second.batch_execute("COMMIT").unwrap();
    assert_eq!(events(&mut connection, "WORK_CHANGED"), 4);
    thread::sleep(Duration::from_millis(1200));
    assert_eq!(deadlocks(&mut connection), deadlocks_before, "no deadlock");
}

#[test]
fn m_emit_before_insert_overrides_generation_xact_created_at() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    emission(&mut connection, true);
    let _work = create_work(&pool, &imprint);
    // a caller cannot choose the generation, the writing transaction or the time of its event:
    // the BEFORE INSERT trigger overwrites all three
    connection
        .batch_execute(
            "INSERT INTO async_event (event_kind, payload_version, payload, routing_generation, created_at, emitted_xact)
                  VALUES ('WORK_CHANGED', 1, '{}', 999999, '2001-01-01', '1'::xid8)",
        )
        .expect("the insert is accepted and its values are overridden");
    let rows = lines(
        &mut connection,
        "SELECT ((routing_generation = (SELECT routing_generation FROM async_routing_state))
                AND created_at > now() - interval '1 hour'
                AND emitted_xact::text <> '1')::text AS line
           FROM async_event ORDER BY event_id",
    );
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row == "true"), "{rows:?}");
}

#[test]
fn m_emission_functions_refused_after_a_write_in_the_transaction() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let _imprint = create_imprint(&pool, &publisher);
    for call in [
        "SELECT async_event_emission_arm(array['WORK_CHANGED'], 't', 'a', 'r')",
        "SELECT async_event_emission_switch(array['WORK_CHANGED'], true, 't', 'a', 'r')",
    ] {
        let error = connection
            .batch_execute(&format!(
                "BEGIN; UPDATE publisher SET publisher_name = publisher_name || 'x'; {call}"
            ))
            .expect_err("refused after a write")
            .to_string();
        assert!(
            error.contains("ASYNC_ROUTE_FIRST_WRITER"),
            "{call}: {error}"
        );
        connection.batch_execute("ROLLBACK").ok();
    }
}

#[test]
fn m_emission_function_refused_when_caller_holds_a_lock() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let _imprint = create_imprint(&pool, &publisher);
    for prelude in [
        "LOCK TABLE title IN ACCESS SHARE MODE",
        "SELECT pg_advisory_xact_lock(7)",
        "SELECT count(*) FROM publisher",
        "SELECT count(*) FROM async_event_kind",
    ] {
        let error = connection
            .batch_execute(&format!(
                "BEGIN; {prelude}; \
                 SELECT async_event_emission_arm(array['WORK_CHANGED'], 't', 'a', 'r')"
            ))
            .expect_err(prelude)
            .to_string();
        assert!(
            error.contains("ASYNC_ROUTE_FIRST_WRITER"),
            "{prelude}: {error}"
        );
        connection.batch_execute("ROLLBACK").ok();
    }
}

#[test]
fn r8_23_savepoint_rollback_retakes_key() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    emission(&mut connection, true);
    let insert = format!(
        "INSERT INTO work (work_type, work_status, imprint_id, edition) \
         VALUES ('monograph', 'forthcoming', '{}', 1)",
        imprint.imprint_id
    );
    let mut writer = connect();
    writer
        .batch_execute(&format!(
            "BEGIN; SAVEPOINT s; {insert}; ROLLBACK TO s; {insert}"
        ))
        .expect("two inserts around a savepoint rollback");
    // the key taken in the rolled-back part is held again by the second insert: an exclusive
    // request from another session waits behind this transaction
    let mut other = connect();
    other.batch_execute("SET lock_timeout = '300ms'").unwrap();
    let error = other
        .batch_execute("SELECT pg_advisory_xact_lock(1095981393, hashtext('WORK_CHANGED'))")
        .expect_err("the key is held")
        .to_string();
    assert!(error.contains("lock timeout"), "{error}");
    writer.batch_execute("COMMIT").unwrap();
    assert_eq!(
        events(&mut connection, "WORK_CHANGED"),
        1,
        "only the surviving insert emitted"
    );
}

#[test]
fn m_truncate_work_refused_while_enabled() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    let _work = create_work(&pool, &imprint);
    emission(&mut connection, true);
    let error = connection
        .batch_execute("TRUNCATE work CASCADE")
        .expect_err("refused while enabled")
        .to_string();
    assert!(error.contains("ASYNC_TRUNCATE_WORK_REFUSED"), "{error}");
    // outside READ COMMITTED the guard raises before it reads the flags, enabled or not
    for enabled in [false, true] {
        emission(&mut connection, enabled);
        for level in ["REPEATABLE READ", "SERIALIZABLE"] {
            let error = connection
                .batch_execute(&format!(
                    "BEGIN ISOLATION LEVEL {level}; TRUNCATE work CASCADE"
                ))
                .expect_err("refused")
                .to_string();
            assert!(
                error.contains("ASYNC_ROUTE_ISOLATION"),
                "{level} {enabled}: {error}"
            );
            connection.batch_execute("ROLLBACK").ok();
        }
    }
    // the guard holds a transaction id before it reads the flags: after it raises, the flags it
    // read are the committed ones of that moment
    emission(&mut connection, false);
    connection
        .batch_execute("BEGIN; TRUNCATE work CASCADE; ROLLBACK")
        .expect("allowed while disabled");
}

#[test]
fn m_truncate_of_routing_tables_refused_while_an_event_or_route_exists() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let _world = world(&pool, &mut connection);
    for table in [
        "async_event",
        "async_event_inbox",
        "async_route_command",
        "async_emission_gap",
        "async_event_kind",
        "async_routing_state",
    ] {
        let error = connection
            .batch_execute(&format!("TRUNCATE {table} CASCADE"))
            .expect_err(table)
            .to_string();
        assert!(
            error.contains("ASYNC_TRUNCATE_REFUSED") || error.contains("cannot truncate"),
            "{table}: {error}"
        );
        for level in ["REPEATABLE READ", "SERIALIZABLE"] {
            let error = connection
                .batch_execute(&format!(
                    "BEGIN ISOLATION LEVEL {level}; TRUNCATE {table} CASCADE"
                ))
                .expect_err(table)
                .to_string();
            assert!(
                error.contains("ASYNC_ROUTE_ISOLATION") || error.contains("ASYNC_TRUNCATE_REFUSED"),
                "{table} {level}: {error}"
            );
            connection.batch_execute("ROLLBACK").ok();
        }
    }
}

#[test]
fn m_truncate_of_routing_tables_refused_when_an_event_commits_while_it_waits() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    let mut holder = connect();
    holder
        .batch_execute("BEGIN; LOCK TABLE async_route_command IN ACCESS SHARE MODE")
        .unwrap();
    let truncating = thread::spawn(move || {
        let mut session = connect();
        session
            .batch_execute("TRUNCATE async_route_command, async_emission_gap CASCADE")
            .map_err(|error| error.to_string())
    });
    // barrier: the TRUNCATE is waiting for its table lock
    wait_until(
        &mut connection,
        "SELECT count(*) AS n FROM pg_locks WHERE NOT granted AND locktype = 'relation'",
        1,
    );
    emission(&mut connection, true);
    let _work = create_work(&pool, &imprint);
    assert!(
        events(&mut connection, "WORK_CHANGED") >= 1,
        "an event committed during the wait"
    );
    holder.batch_execute("COMMIT").unwrap();
    let outcome = truncating.join().expect("the thread");
    let error = outcome.expect_err("the guard sees the event committed during the wait");
    assert!(error.contains("ASYNC_TRUNCATE_REFUSED"), "{error}");
}

/// Polls until the count query reaches `at_least` (a barrier, never a sleep of fixed length).
fn wait_until(connection: &mut PgConnection, sql: &str, at_least: i64) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while count(connection, sql) < at_least {
        assert!(Instant::now() < deadline, "barrier not reached: {sql}");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn m_new_image_reset_passes_after_an_emitting_test() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let _world = world(&pool, &mut connection);
    assert!(events(&mut connection, "WORK_CHANGED") > 0);
    // the shared reset, then the two copies of it, each under the replica role in one statement
    for copy in [
        include_str!("../tests.rs"),
        include_str!("../../../tests/support/mod.rs"),
        include_str!("../institution/ror_merge_tests.rs"),
    ] {
        assert!(
            copy.contains("SET LOCAL session_replication_role = replica;")
                && copy.contains("async_routing_seed()"),
            "every reset copy truncates under the replica role and re-seeds"
        );
    }
    reset_db(&pool).expect("the shared reset passes after an emitting test");
    assert_eq!(
        count(&mut connection, "SELECT count(*) AS n FROM async_event"),
        0
    );
    assert_eq!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM async_event_kind"
        ),
        2
    );
    assert_eq!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM async_event_kind WHERE emission_enabled"
        ),
        0
    );
    assert_eq!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM async_routing_state"
        ),
        1
    );
}

#[test]
fn m_previous_release_reset_passes_and_leaves_seeds() {
    let (_guard, _pool) = setup_test_db();
    let mut connection = connect();
    // what the previous release's reset does: TRUNCATE of the business tables in one statement,
    // with no knowledge of the routing tables, and nothing else
    connection
        .batch_execute(
            "TRUNCATE publisher, imprint, work, contributor, institution, series CASCADE",
        )
        .expect("the previous reset passes while emission is off");
    assert_eq!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM async_event_kind"
        ),
        2
    );
    // a kind row cannot be deleted, and TRUNCATE re-inserts the seeds
    let error = connection
        .batch_execute("DELETE FROM async_event_kind")
        .expect_err("a delete of a kind row is refused")
        .to_string();
    assert!(error.contains("ASYNC_EVENT_KIND_DELETE_REFUSED"), "{error}");
    connection
        .batch_execute("BEGIN; SET LOCAL session_replication_role = replica; DELETE FROM async_event_kind; COMMIT")
        .expect("the replica role bypasses the row guard, as the harness reset does");
    assert_eq!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM async_event_kind"
        ),
        0
    );
    connection
        .batch_execute("BEGIN; SELECT async_routing_seed(); COMMIT")
        .expect("the seed function restores them");
    assert_eq!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM async_event_kind"
        ),
        2
    );
}

#[test]
fn s11_3842_non_emitting_writes_recorded_as_gap() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let world = world(&pool, &mut connection);
    let before = count(&mut connection, "SELECT count(*) AS n FROM async_event");
    // a write under the replica role, one under a disabled trigger and a TRUNCATE of a relation
    // table each emit nothing
    connection
        .batch_execute(&format!(
            "BEGIN; SET LOCAL session_replication_role = replica;
             UPDATE work SET edition = 9 WHERE work_id = '{}'; COMMIT",
            world.a
        ))
        .expect("replica write");
    connection
        .batch_execute(&format!(
            "BEGIN; ALTER TABLE work DISABLE TRIGGER async_work_emit;
             UPDATE work SET edition = 10 WHERE work_id = '{}';
             ALTER TABLE work ENABLE TRIGGER async_work_emit; COMMIT",
            world.a
        ))
        .expect("disabled-trigger write");
    connection
        .batch_execute(
            "BEGIN; SET LOCAL session_replication_role = replica; TRUNCATE book_review CASCADE; COMMIT",
        )
        .expect("relation-table truncate");
    assert_eq!(
        count(&mut connection, "SELECT count(*) AS n FROM async_event"),
        before,
        "none of the three writes emitted"
    );
    // the emitter reports itself uninstalled while its trigger is disabled
    connection
        .batch_execute("ALTER TABLE work DISABLE TRIGGER async_work_emit")
        .unwrap();
    let installed = count(
        &mut connection,
        "SELECT (NOT async_event_emitter_installed('WORK_CHANGED'))::int::bigint AS n",
    );
    connection
        .batch_execute("ALTER TABLE work ENABLE TRIGGER async_work_emit")
        .unwrap();
    assert_eq!(installed, 1);
    // the operator records the three gaps; each is a stored, audited row that stays open
    let recorded = lines(
        &mut connection,
        "SELECT (async_event_record_emission_gap(array['WORK_CHANGED'], c, now(), 'staff', 'cto', 'rows ' || c))->>'outcome' AS line
           FROM unnest(array['REPLICA_ROLE','TRIGGER_DISABLED','TRUNCATE']) c",
    );
    assert_eq!(recorded, vec!["APPLIED"; 3]);
    assert_eq!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM async_emission_gap WHERE event_kind = 'WORK_CHANGED' AND covered_at IS NULL AND to_at IS NULL"
        ),
        3
    );
}

fn insert_work_sql(imprint: &str) -> String {
    format!(
        "INSERT INTO work (work_type, work_status, imprint_id, edition) \
         VALUES ('monograph', 'forthcoming', '{imprint}', 1)"
    )
}

const ADVISORY_WAITERS: &str =
    "SELECT count(*) AS n FROM pg_locks WHERE locktype = 'advisory' AND NOT granted";

#[test]
fn m_event_insert_skipped_when_disabled_after_grant() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let deadlocks_before = deadlocks(&mut connection);
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    emission(&mut connection, true);
    // a stop in progress: it holds the exclusive key and has not yet committed the flag
    let mut holder = connect();
    holder
        .batch_execute("BEGIN; SELECT pg_advisory_xact_lock(1095981393, hashtext('WORK_CHANGED'))")
        .expect("the holder");
    let sql = insert_work_sql(&imprint.imprint_id.to_string());
    let writer = thread::spawn(move || connect().batch_execute(&sql).map_err(|e| e.to_string()));
    // barrier: the writer read "enabled" in the work trigger and now waits for the key
    wait_until(&mut connection, ADVISORY_WAITERS, 1);
    holder
        .batch_execute(
            "UPDATE async_event_kind SET emission_enabled = false WHERE event_kind = 'WORK_CHANGED'; COMMIT",
        )
        .expect("the stop commits");
    writer
        .join()
        .expect("thread")
        .expect("the work insert succeeds");
    assert_eq!(count(&mut connection, "SELECT count(*) AS n FROM work"), 1);
    assert_eq!(
        events(&mut connection, "WORK_CHANGED"),
        0,
        "the writer read the flag after its grant and found it disabled"
    );
    thread::sleep(Duration::from_millis(1200));
    assert_eq!(deadlocks(&mut connection), deadlocks_before, "no deadlock");
}

#[test]
fn m_break_glass_disable_trigger_lock_and_effect() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let deadlocks_before = deadlocks(&mut connection);
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    emission(&mut connection, true);
    let sql = insert_work_sql(&imprint.imprint_id.to_string());
    let mut writer = connect();
    writer.batch_execute("BEGIN").unwrap();
    writer.batch_execute(&sql).unwrap();
    let disabling = thread::spawn(|| {
        connect()
            .batch_execute("ALTER TABLE work DISABLE TRIGGER async_work_emit")
            .map_err(|e| e.to_string())
    });
    // the lock: DISABLE TRIGGER waits for the open writer of `work`
    wait_until(
        &mut connection,
        "SELECT count(*) AS n FROM pg_locks WHERE locktype = 'relation' AND NOT granted",
        1,
    );
    assert!(
        !disabling.is_finished(),
        "the disable waits while a writer is open"
    );
    writer.batch_execute("COMMIT").unwrap();
    disabling
        .join()
        .expect("thread")
        .expect("the disable completes");
    let after_open_writer = events(&mut connection, "WORK_CHANGED");
    connection.batch_execute(&sql).unwrap();
    let after_disabled_write = events(&mut connection, "WORK_CHANGED");
    connection
        .batch_execute("ALTER TABLE work ENABLE TRIGGER async_work_emit")
        .unwrap();
    assert_eq!(after_open_writer, 1, "the writer that was open emitted");
    assert_eq!(
        after_disabled_write, 1,
        "the effect: nothing emits once it is disabled"
    );
    connection.batch_execute(&sql).unwrap();
    assert_eq!(
        events(&mut connection, "WORK_CHANGED"),
        2,
        "enabling restores emission"
    );
    thread::sleep(Duration::from_millis(1200));
    assert_eq!(deadlocks(&mut connection), deadlocks_before, "no deadlock");
}

#[test]
fn m_migration_work_lock_times_out_instead_of_queueing() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    let _work = create_work(&pool, &imprint);
    let up = include_str!("../../../migrations/20261215_release_r_events/up.sql");
    let down = include_str!("../../../migrations/20261215_release_r_events/down.sql");
    connection.batch_execute(down).expect("the down migration");
    let mut writer = connect();
    writer
        .batch_execute("BEGIN; UPDATE work SET edition = edition")
        .unwrap();
    let started = Instant::now();
    let outcome = thread::spawn(move || connect().batch_execute(up).map_err(|e| e.to_string()))
        .join()
        .expect("thread");
    let waited = started.elapsed();
    writer.batch_execute("ROLLBACK").unwrap();
    // restore the schema before any assertion, so a failure does not leave the database down
    if outcome.is_err() {
        connection
            .batch_execute(up)
            .expect("the migration applies once the writer is gone");
    }
    let error = outcome.expect_err("the migration did not queue behind an open writer");
    assert!(error.contains("lock timeout"), "{error}");
    assert!(
        waited < Duration::from_secs(15),
        "it gave up instead of queueing: {waited:?}"
    );
    assert!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM pg_class WHERE relname = 'async_event'"
        ) >= 1
    );
}

#[test]
fn m_emit_event_and_inbox_row_in_writer_transaction() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    emission(&mut connection, true);
    let sql = insert_work_sql(&imprint.imprint_id.to_string());
    connection.batch_execute("BEGIN").unwrap();
    connection.batch_execute(&sql).unwrap();
    let inside = (
        count(&mut connection, "SELECT count(*) AS n FROM async_event"),
        count(
            &mut connection,
            "SELECT count(*) AS n FROM async_event_inbox",
        ),
    );
    connection.batch_execute("ROLLBACK").unwrap();
    assert_eq!(
        inside,
        (1, 1),
        "both rows are written in the writer's transaction"
    );
    assert_eq!(
        (
            count(&mut connection, "SELECT count(*) AS n FROM async_event"),
            count(
                &mut connection,
                "SELECT count(*) AS n FROM async_event_inbox"
            ),
            count(&mut connection, "SELECT count(*) AS n FROM work"),
        ),
        (0, 0, 0),
        "a rollback leaves neither the event nor its inbox row"
    );
    connection.batch_execute(&sql).unwrap();
    assert_eq!(
        (
            count(&mut connection, "SELECT count(*) AS n FROM async_event"),
            count(
                &mut connection,
                "SELECT count(*) AS n FROM async_event_inbox"
            ),
        ),
        (1, 1)
    );
}

#[test]
fn m_emit_payload_work_changed_and_previous_values() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    let other = create_imprint(&pool, &publisher);
    emission(&mut connection, true);
    let work = create_work(&pool, &imprint);
    let id = work.work_id.to_string();
    let payloads = |connection: &mut PgConnection| {
        lines(
            connection,
            "SELECT event_kind || ' ' || payload::text AS line FROM async_event ORDER BY created_at",
        )
    };
    let first = payloads(&mut connection);
    assert_eq!(
        first,
        vec![format!(
            "WORK_CHANGED {{\"work_id\": \"{id}\", \"imprint_id\": \"{}\"}}",
            imprint.imprint_id
        )]
    );
    connection
        .batch_execute(&format!(
            "UPDATE work SET doi = 'https://doi.org/10.1234/a' WHERE work_id = '{id}';
             UPDATE work SET doi = 'https://doi.org/10.1234/b' WHERE work_id = '{id}';
             UPDATE work SET imprint_id = '{}' WHERE work_id = '{id}'",
            other.imprint_id
        ))
        .unwrap();
    let all = payloads(&mut connection);
    assert!(all[1].contains("\"previous_doi\": null"), "{}", all[1]);
    assert!(
        all[2].contains("\"previous_doi\": \"https://doi.org/10.1234/a\""),
        "{}",
        all[2]
    );
    assert!(
        all[3].contains(&format!(
            "\"previous_imprint_id\": \"{}\"",
            imprint.imprint_id
        )),
        "{}",
        all[3]
    );
    connection
        .batch_execute(&format!("DELETE FROM work WHERE work_id = '{id}'"))
        .unwrap();
    let deleted = payloads(&mut connection).pop().unwrap();
    assert!(deleted.starts_with("WORK_DELETED "), "{deleted}");
    for expected in [
        format!("\"work_id\": \"{id}\""),
        format!("\"imprint_id\": \"{}\"", other.imprint_id),
        "\"doi\": \"https://doi.org/10.1234/b\"".to_string(),
        "\"work_type\": \"monograph\"".to_string(),
    ] {
        assert!(deleted.contains(&expected), "{deleted} lacks {expected}");
    }
}

#[test]
fn m_emit_work_deleted_once_children_cascade_silently() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let world = world(&pool, &mut connection);
    let changed0 = count(
        &mut connection,
        &format!(
            "SELECT count(*) AS n FROM async_event WHERE event_kind = 'WORK_CHANGED' AND payload->>'work_id' = '{}'",
            world.a
        ),
    );
    connection
        .batch_execute(&format!("DELETE FROM work WHERE work_id = '{}'", world.a))
        .expect("the delete cascades through every child table");
    assert_eq!(
        count(
            &mut connection,
            &format!(
                "SELECT count(*) AS n FROM async_event WHERE event_kind = 'WORK_DELETED' AND payload->>'work_id' = '{}'",
                world.a
            )
        ),
        1,
        "one WORK_DELETED for the work"
    );
    assert_eq!(
        count(
            &mut connection,
            &format!(
                "SELECT count(*) AS n FROM async_event WHERE event_kind = 'WORK_CHANGED' AND payload->>'work_id' = '{}'",
                world.a
            )
        ),
        changed0,
        "the children's cascade bumps add no WORK_CHANGED for the deleted work"
    );
}

#[test]
fn m_emission_versions_changed_only_through_function() {
    let (_guard, _pool) = setup_test_db();
    let mut connection = connect();
    let error = connection
        .batch_execute("UPDATE async_event_kind SET emission_versions = '{1,2}'")
        .expect_err("a direct update of the versions is refused")
        .to_string();
    assert!(
        error.contains("ASYNC_EMISSION_VERSIONS_FUNCTION_ONLY"),
        "{error}"
    );
    for guarded in [
        "UPDATE async_event_kind SET event_kind = 'X'",
        "UPDATE async_event_kind SET versions_locked = NOT versions_locked",
        "DELETE FROM async_event_kind",
        "UPDATE async_routing_state SET routing_generation = routing_generation + 1",
        "DELETE FROM async_routing_state",
    ] {
        assert!(connection.batch_execute(guarded).is_err(), "{guarded}");
    }
}

#[test]
fn m_init_and_data_migrations_emit_or_are_recorded() {
    // 5.3: every migration that writes `work` is listed with why it does not need an emission
    // step. Both of these only define the work-bump trigger functions (the writes are inside
    // function bodies that run per row change, which the `work` trigger then sees).
    let recorded = BTreeSet::from([
        "20250000_v1.0.0".to_string(),
        "20261113_v1.10.0".to_string(),
    ]);
    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let writer = regex_lite_free_match;
    let mut found = BTreeSet::new();
    for entry in fs::read_dir(&migrations).expect("the migrations") {
        let dir = entry.expect("an entry").path();
        let name = dir.file_name().unwrap().to_string_lossy().to_string();
        let up = fs::read_to_string(dir.join("up.sql")).unwrap_or_default();
        if name != "20261215_release_r_events" && writer(&up) {
            found.insert(name);
        }
    }
    assert_eq!(
        found, recorded,
        "a migration that writes `work` must be recorded here with its emission treatment"
    );
}

/// True when a statement of the text starts `INSERT INTO work`, `UPDATE work` or `DELETE FROM work`.
fn regex_lite_free_match(sql: &str) -> bool {
    sql.lines().any(|line| {
        let line = line.trim_start().to_ascii_lowercase();
        [
            "insert into work ",
            "insert into work(",
            "update work",
            "delete from work",
        ]
        .iter()
        .any(|start| line.starts_with(start) || line.contains(&format!(" {start}")))
            && !line.starts_with("--")
    })
}
