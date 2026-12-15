//! R1 tests on the real schema (spec Part 2, `m_*` rows). The concurrency, fact and
//! stand-alone function tests run in the `async-r1-pg-facts` workflow on PostgreSQL 17.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use diesel::connection::SimpleConnection;
use diesel::sql_types::{BigInt, Text};
use diesel::{Connection, PgConnection, QueryableByName, RunQueryDsl};

use crate::model::tests::db::{
    create_imprint, create_publisher, create_work, reset_db, setup_test_db, test_db_url,
};

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    n: i64,
}

#[derive(QueryableByName)]
struct Line {
    #[diesel(sql_type = Text)]
    line: String,
}

fn connect() -> PgConnection {
    PgConnection::establish(&test_db_url()).expect("a connection")
}

fn count(connection: &mut PgConnection, sql: &str) -> i64 {
    diesel::sql_query(sql)
        .get_result::<Count>(connection)
        .expect("a count")
        .n
}

fn lines(connection: &mut PgConnection, sql: &str) -> Vec<String> {
    diesel::sql_query(sql)
        .load::<Line>(connection)
        .expect("lines")
        .into_iter()
        .map(|row| row.line)
        .collect()
}

fn emission(connection: &mut PgConnection, enabled: bool) {
    connection
        .batch_execute(&format!(
            "UPDATE async_event_kind SET emission_enabled = {enabled}"
        ))
        .expect("the flag");
}

fn events(connection: &mut PgConnection, kind: &str) -> i64 {
    count(
        connection,
        &format!("SELECT count(*) AS n FROM async_event WHERE event_kind = '{kind}'"),
    )
}

#[test]
fn m_emission_is_off_after_the_migration_and_work_writes_emit_nothing() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    let _work = create_work(&pool, &imprint);
    assert_eq!(
        count(&mut connection, "SELECT count(*) AS n FROM async_event"),
        0
    );
    assert_eq!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM async_event_kind WHERE emission_enabled"
        ),
        0
    );
}

#[test]
fn m_emit_on_work_insert_update_delete_with_previous_values() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    let other = create_imprint(&pool, &publisher);
    emission(&mut connection, true);
    let work = create_work(&pool, &imprint);
    assert_eq!(events(&mut connection, "WORK_CHANGED"), 1);
    connection
        .batch_execute(&format!(
            "UPDATE work SET doi = 'https://doi.org/10.1234/r1' WHERE work_id = '{0}';
             UPDATE work SET imprint_id = '{1}' WHERE work_id = '{0}'",
            work.work_id, other.imprint_id
        ))
        .unwrap();
    assert_eq!(events(&mut connection, "WORK_CHANGED"), 3);
    assert_eq!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM async_event WHERE payload ? 'previous_imprint_id'"
        ),
        1
    );
    assert_eq!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM async_event WHERE payload ? 'previous_doi' AND payload->'previous_doi' = 'null'::jsonb"
        ),
        1,
        "a first doi reports the old value as JSON null"
    );
    connection
        .batch_execute(&format!(
            "DELETE FROM work WHERE work_id = '{}'",
            work.work_id
        ))
        .unwrap();
    assert_eq!(events(&mut connection, "WORK_DELETED"), 1);
    assert_eq!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM async_event e JOIN async_event_inbox i USING (event_id)"
        ),
        count(&mut connection, "SELECT count(*) AS n FROM async_event"),
        "every event has its inbox row"
    );
}

#[test]
fn m_inventory_every_trigger_table_is_in_the_inventory() {
    let (_guard, _pool) = setup_test_db();
    let mut connection = connect();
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
    let expected: BTreeSet<String> = [
        "abstract",
        "additional_resource",
        "affiliation",
        "award",
        "biography",
        "book_review",
        "contribution",
        "contributor",
        "endorsement",
        "file",
        "file_upload",
        "funding",
        "imprint",
        "institution",
        "issue",
        "language",
        "location",
        "price",
        "publication",
        "publisher",
        "reference",
        "series",
        "subject",
        "title",
        "work_featured_video",
        "work_relation",
    ]
    .iter()
    .map(|name| name.to_string())
    .collect();
    assert_eq!(
        found, expected,
        "a table with a work-bump trigger must be added to the emission inventory (spec 5.3)"
    );
}

#[test]
fn m_inventory_fan_out_imprint_and_publisher_updates_emit_per_work() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    let _a = create_work(&pool, &imprint);
    let _b = create_work(&pool, &imprint);
    emission(&mut connection, true);
    connection
        .batch_execute(&format!(
            "UPDATE imprint SET imprint_name = imprint_name || ' x' WHERE imprint_id = '{}'",
            imprint.imprint_id
        ))
        .unwrap();
    assert_eq!(events(&mut connection, "WORK_CHANGED"), 2);
    connection
        .batch_execute(&format!(
            "UPDATE publisher SET publisher_name = publisher_name || ' x' WHERE publisher_id = '{}'",
            publisher.publisher_id
        ))
        .unwrap();
    assert_eq!(events(&mut connection, "WORK_CHANGED"), 4);
}

#[test]
fn m_inventory_cascade_delete_of_a_publisher_emits_work_deleted_per_work() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    let _a = create_work(&pool, &imprint);
    let _b = create_work(&pool, &imprint);
    emission(&mut connection, true);
    connection
        .batch_execute(&format!(
            "DELETE FROM publisher WHERE publisher_id = '{}'",
            publisher.publisher_id
        ))
        .unwrap();
    assert_eq!(events(&mut connection, "WORK_DELETED"), 2);
    assert_eq!(events(&mut connection, "WORK_CHANGED"), 0);
}

#[test]
fn m_inventory_non_inputs_emit_nothing() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    emission(&mut connection, true);
    let publisher = create_publisher(&pool);
    let _imprint = create_imprint(&pool, &publisher);
    assert_eq!(
        count(&mut connection, "SELECT count(*) AS n FROM async_event"),
        0,
        "a new publisher or imprint is not a work input"
    );
}

#[test]
fn m_work_writer_outside_read_committed_fails_closed_emission_on_and_off() {
    let (_guard, pool) = setup_test_db();
    let mut connection = connect();
    let publisher = create_publisher(&pool);
    let imprint = create_imprint(&pool, &publisher);
    let work = create_work(&pool, &imprint);
    for enabled in [false, true] {
        emission(&mut connection, enabled);
        for level in ["REPEATABLE READ", "SERIALIZABLE"] {
            let attempt = connection.batch_execute(&format!(
                "BEGIN ISOLATION LEVEL {level};
                 UPDATE work SET edition = 2 WHERE work_id = '{}';
                 COMMIT",
                work.work_id
            ));
            let error = attempt.expect_err("the write is refused").to_string();
            assert!(
                error.contains("ASYNC_ROUTE_ISOLATION"),
                "{level} {enabled}: {error}"
            );
            connection.batch_execute("ROLLBACK").ok();
        }
    }
}

#[test]
fn m_truncate_work_refused_while_enabled_and_the_new_image_reset_passes_after_emitting() {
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
    connection
        .batch_execute("UPDATE work SET edition = 3")
        .unwrap();
    assert!(events(&mut connection, "WORK_CHANGED") > 0);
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
        2,
        "the seed rows are back"
    );
    assert_eq!(
        count(
            &mut connection,
            "SELECT count(*) AS n FROM async_event_kind WHERE emission_enabled"
        ),
        0
    );
}

fn visit(dir: &Path, found: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(dir).expect("a directory") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            visit(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            if !name.contains("test") {
                found.push((
                    path.display().to_string(),
                    fs::read_to_string(&path).expect("a source file"),
                ));
            }
        }
    }
}

#[test]
fn m_metrics_modules_do_not_write_work() {
    let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/model");
    let mut metric_sources = Vec::new();
    for entry in fs::read_dir(&model).expect("the model directory") {
        let path = entry.expect("an entry").path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if path.is_dir() && name.starts_with("metric_") {
            visit(&path, &mut metric_sources);
        }
    }
    assert!(!metric_sources.is_empty());
    for (path, source) in metric_sources {
        for pattern in [
            "update(work::table",
            "update(work_dsl::work",
            "insert_into(work::table",
            "insert_into(work_dsl::work",
            "delete(work::table",
            "delete(work_dsl::work",
            "UPDATE work ",
            "INSERT INTO work ",
            "DELETE FROM work ",
        ] {
            assert!(
                !source.contains(pattern),
                "{path} writes work ({pattern}): Metrics must not emit (invariant 6 of #1137)"
            );
        }
    }
}

#[test]
fn m_no_migration_sets_another_isolation_level() {
    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    for entry in fs::read_dir(&migrations).expect("the migrations") {
        let dir = entry.expect("an entry").path();
        for file in ["up.sql", "down.sql"] {
            let path = dir.join(file);
            if let Ok(text) = fs::read_to_string(&path) {
                // A statement that sets a level, not a comment that mentions one.
                let lower: String = text
                    .lines()
                    .filter(|line| !line.trim_start().starts_with("--"))
                    .collect::<Vec<_>>()
                    .join("\n")
                    .to_lowercase();
                for setter in [
                    "set transaction isolation",
                    "set session characteristics",
                    "start transaction isolation",
                    "begin isolation",
                    "default_transaction_isolation",
                ] {
                    assert!(
                        !lower.contains(setter),
                        "{} sets an isolation level, which fail-closes work writers (C7)",
                        path.display()
                    );
                }
            }
        }
    }
}

mod commands {
    use super::*;
    use crate::model::async_event::commands::{
        close_gap, emission_state, record_gap, reemit_work, switch_emission, Audit,
    };
    use crate::model::Uuid;

    fn kinds() -> Vec<String> {
        ["WORK_CHANGED", "WORK_DELETED"]
            .iter()
            .map(|kind| kind.to_string())
            .collect()
    }

    fn audit(request_id: Uuid, authority: &'static str, reason: &'static str) -> Audit<'static> {
        Audit {
            request_id,
            actor: "staff",
            authority,
            reason,
        }
    }

    #[test]
    fn m_switch_command_starts_arms_and_is_idempotent() {
        let (_guard, pool) = setup_test_db();
        let request = Uuid::new_v4();
        let start = audit(request, "cto", "start");
        let started =
            switch_emission(&pool, &start, &kinds(), true, None).expect("the command runs");
        assert_eq!(started.outcome, "APPLIED", "{started:?}");
        let state = emission_state(&pool).expect("the state");
        assert!(state
            .iter()
            .all(|kind| kind.emission_enabled && kind.floor_set && kind.emitter_installed));
        let again = switch_emission(&pool, &start, &kinds(), true, None).expect("the retry runs");
        assert_eq!(again, started, "the stored outcome is returned");
        let conflict =
            switch_emission(&pool, &start, &kinds(), false, None).expect("the conflicting retry");
        assert_eq!(
            conflict.code.as_deref(),
            Some("ASYNC_ROUTE_REQUEST_CONFLICT")
        );
        let stop = audit(Uuid::new_v4(), "cto", "stop");
        let stopped = switch_emission(&pool, &stop, &kinds(), false, None).expect("the stop runs");
        assert_eq!(stopped.outcome, "APPLIED");
        let blank = audit(Uuid::new_v4(), " ", "stop");
        let refused = switch_emission(&pool, &blank, &kinds(), false, None)
            .expect("a blank authority is refused, not raised");
        assert_eq!(refused.code.as_deref(), Some("ASYNC_ROUTE_REASON_INVALID"));
    }

    #[test]
    fn m_gap_and_reemit_commands_write_audit_rows() {
        let (_guard, pool) = setup_test_db();
        let mut connection = connect();
        let publisher = create_publisher(&pool);
        let imprint = create_imprint(&pool, &publisher);
        let work = create_work(&pool, &imprint);
        let start = switch_emission(
            &pool,
            &audit(Uuid::new_v4(), "cto", "start"),
            &kinds(),
            true,
            None,
        )
        .expect("start");
        assert_eq!(start.outcome, "APPLIED");
        let recorded = record_gap(
            &pool,
            &audit(Uuid::new_v4(), "cto", "trigger off"),
            &["WORK_CHANGED".to_string()],
            "TRIGGER_DISABLED",
            "2026-12-15T00:00:00Z",
        )
        .expect("record");
        assert_eq!(recorded.outcome, "APPLIED", "{recorded:?}");
        let gap = lines(
            &mut connection,
            "SELECT gap_id::text AS line FROM async_emission_gap",
        )
        .pop()
        .expect("a gap");
        // The refusal while the arm floor is unsettled is retryable by design.
        let mut closed = None;
        for _ in 0..40 {
            match close_gap(
                &pool,
                &audit(Uuid::new_v4(), "cto", "close"),
                gap.parse().unwrap(),
                false,
            ) {
                Ok(done) => {
                    closed = Some(done);
                    break;
                }
                Err(error) if format!("{error:?}").contains("EMISSION_FLOOR_NOT_SETTLED") => {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
                Err(error) => panic!("close: {error:?}"),
            }
        }
        let closed = closed.expect("the floor settles");
        assert_eq!(closed.outcome, "APPLIED", "{closed:?}");
        let reemitted = reemit_work(
            &pool,
            &audit(Uuid::new_v4(), "cto", "cover"),
            &[work.work_id],
        )
        .expect("reemit");
        assert_eq!(reemitted.outcome, "APPLIED", "{reemitted:?}");
        assert_eq!(
            count(
                &mut connection,
                "SELECT count(*) AS n FROM async_event WHERE (payload->>'reemitted') = 'true'"
            ),
            1
        );
        assert_eq!(
            count(
                &mut connection,
                "SELECT count(*) AS n FROM async_route_command WHERE outcome = 'APPLIED'"
            ),
            5,
            "switch, arm, record, close and re-emit each left a decided command row"
        );
    }
}
