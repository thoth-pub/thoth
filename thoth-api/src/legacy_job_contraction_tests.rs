//! THOTH-ASYNC-01-CONTRACT-01 (B4, thoth-pub/thoth#1118) section 6: tests of
//! the migration that drops the legacy BE-04 distribution-job storage.
//!
//! Every test here runs in its own throwaway database, created from
//! `TEST_DATABASE_URL`'s server and dropped by `TempDb`'s `Drop`, never in the
//! shared test database: a killed run can leave rows, a renamed table, a
//! scratch dependent or a half-applied state only in a database nobody else
//! migrates. The statements under test are the shipped files, loaded with
//! `include_str!`; tests that need to stop between steps cut the shipped
//! `up.sql` at its `-- step N:` markers. Tests that assert on the recorded
//! version apply B4 through the embedded migrations with Diesel's runner,
//! exactly as `thoth init` does.
//!
//! The object names are held in one audit region below, so that the legacy
//! source audit keeps flagging any other mention.

#![cfg(all(test, feature = "backend"))]

use std::collections::{BTreeMap, BTreeSet};
use std::thread;
use std::time::{Duration, Instant};

use diesel::connection::SimpleConnection;
use diesel::migration::MigrationSource;
use diesel::sql_types::{BigInt, Bool, Text};
use diesel::{sql_query, Connection, PgConnection, QueryableByName, RunQueryDsl};
use diesel_migrations::MigrationHarness;

use crate::db::{run_migrations, MIGRATIONS};
use crate::model::tests::db::test_db_url;
use crate::model::Uuid;

/// The shipped migration. Its directory carries a provisional date until
/// just before merge (spec section 8.1); a re-date changes these three lines.
const B4_VERSION: &str = "20261204";
const B4_UP: &str = include_str!("../migrations/20261204_v1.19.0/up.sql");
const B4_DOWN: &str = include_str!("../migrations/20261204_v1.19.0/down.sql");

/// The migration that created the legacy storage.
const V1_7_0_VERSION: &str = "20260814";

/// Every lock wait of B4 is bounded by its `lock_timeout` of 5 s.
const LOCK_TIMEOUT: Duration = Duration::from_secs(5);

// legacy-job-audit: allow-begin
const TABLES: [&str; 3] = [
    "distribution_job",
    "distribution_job_target",
    "distribution_job_attempt",
];

const INDEXES: [&str; 9] = [
    "distribution_job_claimable_idx",
    "distribution_job_lease_idx",
    "distribution_job_publisher_latest_idx",
    "distribution_job_pkey",
    "distribution_job_deduplication_key_key",
    "distribution_job_target_pkey",
    "distribution_job_attempt_pkey",
    "distribution_job_attempt_number_key",
    "distribution_job_attempt_claim_token_key",
];

const ENUMS: [&str; 4] = [
    "distribution_job_cancellation_reason",
    "distribution_job_attempt_result",
    "distribution_job_status",
    "distribution_job_kind",
];

/// The error text of B4's step 3 and step 5.
const MISSING_ERROR: &str = "legacy job objects missing or not as expected";
const ROWS_ERROR: &str = "legacy job tables are not empty";
const ONE_JOB: &str = "public.distribution_job=1";
const ONE_TARGET: &str = "public.distribution_job_target=1";
const ONE_ATTEMPT: &str = "public.distribution_job_attempt=1";
const MISSING_TARGET: &str = "table public.distribution_job_target";

/// One job row for the publisher bound as `$1`, returning its id.
const INSERT_JOB_SQL: &str = "INSERT INTO public.distribution_job \
     (kind, publisher_id, activation_id, deduplication_key) \
     SELECT 'PUBLISHER_BACK_CATALOGUE', p.id, a.id, \
            'PUBLISHER_BACK_CATALOGUE:' || p.id::text || ':' || a.id::text \
     FROM (SELECT $1::uuid AS id) p, (SELECT public.uuid_generate_v4() AS id) a \
     RETURNING distribution_job_id::text AS value";
const INSERT_TARGET_SQL: &str = "INSERT INTO public.distribution_job_target \
     (distribution_job_id, platform) VALUES ($1::uuid, 'ZENODO')";
const INSERT_ATTEMPT_SQL: &str = "INSERT INTO public.distribution_job_attempt \
     (distribution_job_id, attempt_number, claim_token, claimed_by) \
     VALUES ($1::uuid, 1, public.uuid_generate_v4(), 'b4-test')";
const EMPTY_LEGACY_TABLES_SQL: &str = "DELETE FROM public.distribution_job";
const COUNT_JOBS_SQL: &str = "SELECT count(*) AS n FROM public.distribution_job";
const COUNT_TARGETS_SQL: &str = "SELECT count(*) AS n FROM public.distribution_job_target";
const COUNT_ATTEMPTS_SQL: &str = "SELECT count(*) AS n FROM public.distribution_job_attempt";

const RENAME_TARGET_AWAY_SQL: &str =
    "ALTER TABLE public.distribution_job_target RENAME TO b4_renamed_target";
const RENAME_TARGET_BACK_SQL: &str =
    "ALTER TABLE public.b4_renamed_target RENAME TO distribution_job_target";
const SCRATCH_ENUM_TABLE_SQL: &str =
    "CREATE TABLE public.b4_scratch (status public.distribution_job_status)";
const SCRATCH_VIEW_SQL: &str =
    "CREATE VIEW public.b4_scratch_view AS SELECT distribution_job_id FROM public.distribution_job";
const HOLD_LEGACY_READ_SQL: &str = "BEGIN; SELECT count(*) FROM public.distribution_job_target";

/// Orphans the drop must not leave: a foreign key or constraint of the
/// dropped tables, or an internal trigger whose constraint is gone.
const LEFTOVER_REFERENCES_SQL: &str = "SELECT \
     (SELECT count(*) FROM pg_catalog.pg_constraint \
        WHERE conname LIKE 'distribution\\_job%') \
     + (SELECT count(*) FROM pg_catalog.pg_trigger t WHERE t.tgisinternal \
        AND t.tgconstraint <> 0 \
        AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_constraint c WHERE c.oid = t.tgconstraint)) \
     AS n";

/// The relations B4 may lock besides `publisher` and `work`: the three
/// tables, their indexes, their TOAST tables and the TOAST indexes. Read
/// before the drop, because the OIDs are gone from the catalogue after it.
const LEGACY_RELATION_OIDS_SQL: &str = "WITH t AS ( \
       SELECT oid, reltoastrelid FROM pg_catalog.pg_class \
       WHERE relnamespace = 'public'::regnamespace AND relkind = 'r' \
         AND relname IN ('distribution_job', 'distribution_job_target', \
                         'distribution_job_attempt')), \
     r AS ( \
       SELECT oid FROM t \
       UNION SELECT indexrelid FROM pg_catalog.pg_index WHERE indrelid IN (SELECT oid FROM t) \
       UNION SELECT reltoastrelid FROM t WHERE reltoastrelid <> 0 \
       UNION SELECT indexrelid FROM pg_catalog.pg_index \
             WHERE indrelid IN (SELECT reltoastrelid FROM t WHERE reltoastrelid <> 0)) \
     SELECT c.oid::bigint AS oid, c.relname::text AS name \
     FROM pg_catalog.pg_class c JOIN r ON r.oid = c.oid";

/// The fingerprint of the seven objects (spec sections 6 T6 and 7): columns
/// with type, nullability and default; every constraint (PostgreSQL 18's
/// catalogued NOT NULL constraints left out, so the text does not depend on
/// the server's major version); every index; the non-internal triggers; the
/// enum labels in order. The live preflight runs the same statement after
/// `FINGERPRINT_SEARCH_PATH_SQL`, because the printed default expressions and
/// type names depend on `search_path`.
pub(crate) const FINGERPRINT_SEARCH_PATH_SQL: &str = "SET search_path TO pg_catalog";
pub(crate) const FINGERPRINT_SQL: &str = "WITH tables(name) AS (VALUES \
       ('distribution_job'), ('distribution_job_target'), ('distribution_job_attempt')), \
     enums(name) AS (VALUES \
       ('distribution_job_cancellation_reason'), ('distribution_job_attempt_result'), \
       ('distribution_job_status'), ('distribution_job_kind')), \
     rels AS ( \
       SELECT c.oid, c.relname FROM pg_class c JOIN tables t ON t.name = c.relname \
       WHERE c.relnamespace = 'public'::regnamespace AND c.relkind = 'r') \
     SELECT line FROM ( \
       SELECT 'column ' || r.relname || ' ' || lpad(a.attnum::text, 2, '0') || ' ' \
              || a.attname || ' ' || format_type(a.atttypid, a.atttypmod) \
              || CASE WHEN a.attnotnull THEN ' NOT NULL' ELSE ' NULL' END \
              || COALESCE(' DEFAULT ' || pg_get_expr(d.adbin, d.adrelid), '') AS line \
       FROM rels r \
       JOIN pg_attribute a ON a.attrelid = r.oid AND a.attnum > 0 AND NOT a.attisdropped \
       LEFT JOIN pg_attrdef d ON d.adrelid = r.oid AND d.adnum = a.attnum \
       UNION ALL \
       SELECT 'constraint ' || r.relname || ' ' || con.conname || ' ' \
              || pg_get_constraintdef(con.oid) \
       FROM rels r JOIN pg_constraint con ON con.conrelid = r.oid AND con.contype <> 'n' \
       UNION ALL \
       SELECT 'index ' || r.relname || ' ' || pg_get_indexdef(i.indexrelid) \
       FROM rels r JOIN pg_index i ON i.indrelid = r.oid \
       UNION ALL \
       SELECT 'trigger ' || r.relname || ' ' || pg_get_triggerdef(tg.oid) \
       FROM rels r JOIN pg_trigger tg ON tg.tgrelid = r.oid AND NOT tg.tgisinternal \
       UNION ALL \
       SELECT 'enum ' || ty.typname || ' ' \
              || string_agg(e.enumlabel::text, ',' ORDER BY e.enumsortorder) \
       FROM enums en \
       JOIN pg_type ty ON ty.typname = en.name \
         AND ty.typnamespace = 'public'::regnamespace AND ty.typtype = 'e' \
       JOIN pg_enum e ON e.enumtypid = ty.oid \
       GROUP BY ty.typname \
     ) f ORDER BY line";
// legacy-job-audit: allow-end

// --------------------------------------------------------------------------
// Throwaway databases
// --------------------------------------------------------------------------

struct TempDb {
    admin_url: String,
    name: String,
}

impl TempDb {
    /// An empty database on the test server.
    fn empty() -> Self {
        let admin_url = test_db_url();
        let name = format!("thoth_b4_{}", Uuid::new_v4().simple());
        PgConnection::establish(&admin_url)
            .expect("connect to the test server")
            .batch_execute(&format!("CREATE DATABASE \"{name}\""))
            .expect("create a throwaway database");
        TempDb { admin_url, name }
    }

    /// Every migration applied, then reverted down to and including B4, so
    /// the database is exactly where `thoth init` meets B4 (later migrations
    /// included).
    fn before_b4() -> Self {
        let db = Self::empty();
        let mut connection = db.conn();
        connection
            .run_pending_migrations(MIGRATIONS)
            .expect("apply every migration");
        revert_through_b4(&mut connection);
        assert_legacy_present(&mut connection);
        db
    }

    fn url(&self) -> String {
        let (prefix, _) = self.admin_url.rsplit_once('/').expect("db url has a path");
        format!("{prefix}/{}", self.name)
    }

    fn conn(&self) -> PgConnection {
        PgConnection::establish(&self.url()).expect("connect to the throwaway database")
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        if let Ok(mut admin) = PgConnection::establish(&self.admin_url) {
            let _ = admin.batch_execute(&format!(
                "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
                 WHERE datname = '{}' AND pid <> pg_backend_pid()",
                self.name
            ));
            let _ = admin.batch_execute(&format!("DROP DATABASE IF EXISTS \"{}\"", self.name));
        }
    }
}

// --------------------------------------------------------------------------
// Helpers
// --------------------------------------------------------------------------

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    n: i64,
}

#[derive(QueryableByName)]
struct Flag {
    #[diesel(sql_type = Bool)]
    present: bool,
}

#[derive(QueryableByName)]
struct Value {
    #[diesel(sql_type = Text)]
    value: String,
}

#[derive(QueryableByName)]
struct Line {
    #[diesel(sql_type = Text)]
    line: String,
}

#[derive(QueryableByName)]
struct NamedOid {
    #[diesel(sql_type = BigInt)]
    oid: i64,
    #[diesel(sql_type = Text)]
    name: String,
}

#[derive(QueryableByName)]
struct HeldLock {
    #[diesel(sql_type = BigInt)]
    oid: i64,
    #[diesel(sql_type = Text)]
    mode: String,
    #[diesel(sql_type = Bool)]
    granted: bool,
}

fn count(connection: &mut PgConnection, sql: &str) -> i64 {
    sql_query(sql)
        .get_result::<Count>(connection)
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .n
}

fn relation_exists(connection: &mut PgConnection, name: &str) -> bool {
    sql_query("SELECT to_regclass('public.' || $1) IS NOT NULL AS present")
        .bind::<Text, _>(name)
        .get_result::<Flag>(connection)
        .expect("read the catalogue")
        .present
}

fn enum_exists(connection: &mut PgConnection, name: &str) -> bool {
    sql_query(
        "SELECT EXISTS (SELECT 1 FROM pg_catalog.pg_type WHERE typname = $1 \
         AND typnamespace = 'public'::regnamespace AND typtype = 'e') AS present",
    )
    .bind::<Text, _>(name)
    .get_result::<Flag>(connection)
    .expect("read the catalogue")
    .present
}

fn function_exists(connection: &mut PgConnection, name: &str) -> bool {
    sql_query(
        "SELECT EXISTS (SELECT 1 FROM pg_catalog.pg_proc WHERE proname = $1 \
         AND pronamespace = 'public'::regnamespace) AS present",
    )
    .bind::<Text, _>(name)
    .get_result::<Flag>(connection)
    .expect("read the catalogue")
    .present
}

fn b4_recorded(connection: &mut PgConnection) -> bool {
    sql_query(
        "SELECT EXISTS (SELECT 1 FROM __diesel_schema_migrations WHERE version = $1) \
         AS present",
    )
    .bind::<Text, _>(B4_VERSION)
    .get_result::<Flag>(connection)
    .expect("read the recorded migrations")
    .present
}

fn assert_legacy_present(connection: &mut PgConnection) {
    for name in TABLES.iter().chain(INDEXES.iter()) {
        assert!(relation_exists(connection, name), "{name} must exist");
    }
    for name in ENUMS {
        assert!(enum_exists(connection, name), "{name} must exist");
    }
}

fn assert_legacy_absent(connection: &mut PgConnection) {
    for name in TABLES.iter().chain(INDEXES.iter()) {
        assert!(!relation_exists(connection, name), "{name} must be gone");
    }
    for name in ENUMS {
        assert!(!enum_exists(connection, name), "{name} must be gone");
    }
}

/// Apply every pending migration, B4 among them, as `thoth init` does.
fn apply(connection: &mut PgConnection) -> Result<usize, String> {
    connection
        .run_pending_migrations(MIGRATIONS)
        .map(|versions| versions.len())
        .map_err(|error| error.to_string())
}

/// Revert migrations until B4 itself has been reverted, whatever landed after
/// it.
fn revert_through_b4(connection: &mut PgConnection) {
    loop {
        let reverted = connection
            .revert_last_migration(MIGRATIONS)
            .expect("revert a migration")
            .to_string();
        if reverted == B4_VERSION {
            return;
        }
    }
}

/// The shipped `up.sql` from its `-- step <from>:` marker up to (not
/// including) the `-- step <through + 1>:` marker.
fn steps(from: u8, through: u8) -> &'static str {
    let marker = |step: u8| format!("\n-- step {step}:");
    let start = B4_UP
        .find(&marker(from))
        .unwrap_or_else(|| panic!("up.sql has no step {from} marker"));
    let end = if through >= 6 {
        B4_UP.len()
    } else {
        B4_UP
            .find(&marker(through + 1))
            .unwrap_or_else(|| panic!("up.sql has no step {} marker", through + 1))
    };
    &B4_UP[start..end]
}

/// Seed a publisher, an imprint and a work by raw SQL (independent of the
/// model, which follows the head schema), returning the ids.
fn seed(connection: &mut PgConnection) -> (String, String) {
    let publisher_id = sql_query(
        "INSERT INTO publisher (publisher_name) VALUES ('B4 publisher ' || gen_random_uuid()) \
         RETURNING publisher_id::text AS value",
    )
    .get_result::<Value>(connection)
    .expect("seed a publisher")
    .value;
    let imprint_id = sql_query(
        "INSERT INTO imprint (publisher_id, imprint_name) \
         VALUES ($1::uuid, 'B4 imprint ' || gen_random_uuid()) \
         RETURNING imprint_id::text AS value",
    )
    .bind::<Text, _>(&publisher_id)
    .get_result::<Value>(connection)
    .expect("seed an imprint")
    .value;
    let work_id = sql_query(
        "INSERT INTO work (work_type, work_status, edition, imprint_id) \
         VALUES ('monograph', 'forthcoming', 1, $1::uuid) \
         RETURNING work_id::text AS value",
    )
    .bind::<Text, _>(&imprint_id)
    .get_result::<Value>(connection)
    .expect("seed a work")
    .value;
    (publisher_id, work_id)
}

fn insert_job(connection: &mut PgConnection, publisher_id: &str) -> String {
    sql_query(INSERT_JOB_SQL)
        .bind::<Text, _>(publisher_id)
        .get_result::<Value>(connection)
        .expect("insert a job row")
        .value
}

fn insert_child(connection: &mut PgConnection, sql: &str, job_id: &str) {
    sql_query(sql)
        .bind::<Text, _>(job_id)
        .execute(connection)
        .expect("insert a child row");
}

fn legacy_counts(connection: &mut PgConnection) -> [i64; 3] {
    [
        count(connection, COUNT_JOBS_SQL),
        count(connection, COUNT_TARGETS_SQL),
        count(connection, COUNT_ATTEMPTS_SQL),
    ]
}

/// A digest of every row of a table, to show the drop changed none.
fn digest(connection: &mut PgConnection, table: &str) -> String {
    sql_query(format!(
        "SELECT COALESCE(md5(string_agg(t::text, '|' ORDER BY t::text)), '') AS value \
         FROM public.{table} t"
    ))
    .get_result::<Value>(connection)
    .expect("digest a table")
    .value
}

fn fingerprint(connection: &mut PgConnection) -> Vec<String> {
    connection
        .batch_execute(FINGERPRINT_SEARCH_PATH_SQL)
        .expect("pin search_path");
    let lines = sql_query(FINGERPRINT_SQL)
        .load::<Line>(connection)
        .expect("read the fingerprint")
        .into_iter()
        .map(|line| line.line)
        .collect();
    connection
        .batch_execute("RESET search_path")
        .expect("reset search_path");
    lines
}

/// Wait until `waiters` lock requests in the throwaway database are not
/// granted.
fn wait_for_lock_waiters(observer: &mut PgConnection, waiters: i64) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let waiting = count(
            observer,
            "SELECT count(*) AS n FROM pg_catalog.pg_locks WHERE NOT granted \
             AND database = (SELECT oid FROM pg_catalog.pg_database \
                             WHERE datname = current_database())",
        );
        if waiting >= waiters {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "expected {waiters} lock waiters, saw {waiting}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// Apply B4 on a new connection in another thread, returning the result,
/// whether the version is then recorded, and the elapsed time.
fn apply_in_thread(url: String) -> thread::JoinHandle<(Result<usize, String>, Duration)> {
    thread::spawn(move || {
        let mut connection = PgConnection::establish(&url).expect("connect");
        let started = Instant::now();
        let result = apply(&mut connection);
        (result, started.elapsed())
    })
}

// --------------------------------------------------------------------------
// T1 to T9
// --------------------------------------------------------------------------

/// T1. Zero rows on seeded data: B4 applies and drops exactly the legacy
/// storage, and nothing else changes.
#[test]
fn t1_b4_drops_the_empty_legacy_storage_and_keeps_everything_else() {
    let db = TempDb::before_b4();
    let mut connection = db.conn();
    let (publisher_id, work_id) = seed(&mut connection);
    let kept_tables = ["publisher", "imprint", "work"];
    let before: Vec<String> = kept_tables
        .iter()
        .map(|table| digest(&mut connection, table))
        .collect();

    apply(&mut connection).expect("B4 applies on an empty legacy schema");

    assert!(b4_recorded(&mut connection));
    assert_legacy_absent(&mut connection);
    assert_eq!(count(&mut connection, LEFTOVER_REFERENCES_SQL), 0);
    assert!(sql_query(
        "SELECT EXISTS (SELECT 1 FROM pg_catalog.pg_type WHERE typname = 'distribution_platform' \
         AND typnamespace = 'public'::regnamespace AND typtype = 'e') AS present"
    )
    .get_result::<Flag>(&mut connection)
    .expect("read the catalogue")
    .present);
    for name in [
        "publisher",
        "work",
        "async_job",
        "async_job_target",
        "async_job_attempt",
        "async_job_transition",
    ] {
        assert!(relation_exists(&mut connection, name), "{name} kept");
    }
    assert!(function_exists(&mut connection, "diesel_manage_updated_at"));
    assert!(function_exists(&mut connection, "diesel_set_updated_at"));
    let after: Vec<String> = kept_tables
        .iter()
        .map(|table| digest(&mut connection, table))
        .collect();
    assert_eq!(before, after, "seeded rows unchanged");

    // The populated parents no longer reach the dropped tables.
    connection
        .batch_execute(&format!(
            "DELETE FROM work WHERE work_id = '{work_id}'; \
             DELETE FROM imprint WHERE publisher_id = '{publisher_id}'; \
             DELETE FROM publisher WHERE publisher_id = '{publisher_id}'"
        ))
        .expect("a work delete and a publisher delete succeed after B4");
}

/// T2. Any legacy row aborts B4, which names the tables and counts and
/// changes nothing.
#[test]
fn t2_b4_aborts_on_any_legacy_row() {
    let db = TempDb::before_b4();
    let mut connection = db.conn();
    let (publisher_id, _) = seed(&mut connection);

    type Case = (
        &'static str,
        Option<&'static str>,
        [i64; 3],
        &'static [&'static str],
    );
    let cases: [Case; 3] = [
        ("a job only", None, [1, 0, 0], &[ONE_JOB]),
        (
            "a job and a target",
            Some(INSERT_TARGET_SQL),
            [1, 1, 0],
            &[ONE_JOB, ONE_TARGET],
        ),
        (
            "a job and an attempt",
            Some(INSERT_ATTEMPT_SQL),
            [1, 0, 1],
            &[ONE_JOB, ONE_ATTEMPT],
        ),
    ];
    for (label, child, expected, named) in cases {
        let job_id = insert_job(&mut connection, &publisher_id);
        if let Some(sql) = child {
            insert_child(&mut connection, sql, &job_id);
        }
        let error = apply(&mut connection).expect_err(label);
        assert!(error.contains(ROWS_ERROR), "{label}: {error}");
        for name in named {
            assert!(error.contains(name), "{label}: {error}");
        }
        for (name, n) in TABLES.iter().zip(expected) {
            if n == 0 {
                assert!(
                    !error.contains(&format!("public.{name}=")),
                    "{label}: {error}"
                );
            }
        }
        assert!(!b4_recorded(&mut connection), "{label}");
        assert_legacy_present(&mut connection);
        assert_eq!(legacy_counts(&mut connection), expected, "{label}");
        sql_query(EMPTY_LEGACY_TABLES_SQL)
            .execute(&mut connection)
            .expect("empty the legacy tables (cascade to the children)");
    }
    assert_eq!(legacy_counts(&mut connection), [0, 0, 0]);
}

/// T2, repeatable read. A job row committed by another connection while B4
/// waits for `publisher` is seen by the count, because the parent locks are
/// taken before any statement that takes a snapshot.
#[test]
fn t2_b4_aborts_on_a_row_committed_during_its_lock_wait_under_repeatable_read() {
    let db = TempDb::before_b4();
    let mut setup = db.conn();
    let (publisher_id, _) = seed(&mut setup);
    setup
        .batch_execute(&format!(
            "ALTER DATABASE \"{}\" SET default_transaction_isolation = 'repeatable read'",
            db.name
        ))
        .expect("set the database default isolation");

    let mut writer = db.conn();
    writer.batch_execute("BEGIN").expect("begin");
    insert_job(&mut writer, &publisher_id);

    let url = db.url();
    let migrator = thread::spawn(move || {
        let mut connection = PgConnection::establish(&url).expect("connect");
        let isolation = sql_query("SHOW default_transaction_isolation")
            .get_result::<IsolationRow>(&mut connection)
            .expect("read the isolation")
            .default_transaction_isolation;
        assert_eq!(isolation, "repeatable read");
        apply(&mut connection)
    });

    let mut observer = db.conn();
    wait_for_lock_waiters(&mut observer, 1);
    writer.batch_execute("COMMIT").expect("commit the job row");

    let error = migrator
        .join()
        .expect("migrator thread")
        .expect_err("B4 must see the committed row");
    assert!(error.contains(ROWS_ERROR), "{error}");
    assert!(error.contains(ONE_JOB), "{error}");
    assert!(!b4_recorded(&mut observer));
    assert_legacy_present(&mut observer);
    assert_eq!(legacy_counts(&mut observer), [1, 0, 0]);
}

#[derive(QueryableByName)]
struct IsolationRow {
    #[diesel(sql_type = Text)]
    default_transaction_isolation: String,
}

/// T3. A missing table, an enum-typed dependent column or a view aborts B4,
/// and nothing is dropped.
#[test]
fn t3_b4_aborts_on_unexpected_state() {
    let db = TempDb::before_b4();
    let mut connection = db.conn();

    // One table renamed away: the existence check names it.
    connection
        .batch_execute(RENAME_TARGET_AWAY_SQL)
        .expect("rename a legacy table away");
    let error = apply(&mut connection).expect_err("a missing table aborts B4");
    assert!(error.contains(MISSING_ERROR), "{error}");
    assert!(error.contains(MISSING_TARGET), "{error}");
    assert!(!b4_recorded(&mut connection));
    connection
        .batch_execute(RENAME_TARGET_BACK_SQL)
        .expect("rename it back");
    assert_legacy_present(&mut connection);

    // A scratch table with a column of a legacy enum: `RESTRICT` fails.
    connection
        .batch_execute(SCRATCH_ENUM_TABLE_SQL)
        .expect("create the scratch table");
    let error = apply(&mut connection).expect_err("an enum dependent aborts B4");
    assert!(error.contains("depend"), "{error}");
    assert!(!b4_recorded(&mut connection));
    assert_legacy_present(&mut connection);
    connection
        .batch_execute("DROP TABLE public.b4_scratch")
        .expect("drop the scratch table");

    // A view on the job table: `RESTRICT` fails.
    connection
        .batch_execute(SCRATCH_VIEW_SQL)
        .expect("create the scratch view");
    let error = apply(&mut connection).expect_err("a view aborts B4");
    assert!(error.contains("depend"), "{error}");
    assert!(!b4_recorded(&mut connection));
    assert_legacy_present(&mut connection);
    connection
        .batch_execute("DROP VIEW public.b4_scratch_view")
        .expect("drop the scratch view");

    // With the scratch objects gone, B4 applies.
    apply(&mut connection).expect("B4 applies once the state is clean");
    assert_legacy_absent(&mut connection);
}

/// T4. Locks fail closed within their bounds.
#[test]
fn t4_b4_locks_fail_closed() {
    let db = TempDb::before_b4();
    let mut setup = db.conn();
    let (publisher_id, _) = seed(&mut setup);

    // (a) A row lock on one publisher: B4 times out on `publisher` within the
    // bound, nothing is dropped, and B4 succeeds once the holder commits.
    let mut holder = db.conn();
    holder
        .batch_execute(&format!(
            "BEGIN; SELECT publisher_id FROM publisher \
             WHERE publisher_id = '{publisher_id}' FOR SHARE"
        ))
        .expect("hold a publisher row lock");
    let (result, elapsed) = apply_in_thread(db.url()).join().expect("migrator");
    let error = result.expect_err("B4 must time out on publisher");
    assert!(error.contains("lock timeout"), "{error}");
    assert!(
        elapsed >= LOCK_TIMEOUT - Duration::from_millis(500)
            && elapsed < LOCK_TIMEOUT + Duration::from_secs(5),
        "timed out after {elapsed:?}"
    );
    assert!(!b4_recorded(&mut setup));
    assert_legacy_present(&mut setup);

    // (b) An open read of a legacy table: B4 fails at once at step 4, and a
    // reader of `publisher` running throughout the attempt is not delayed.
    holder
        .batch_execute("COMMIT")
        .expect("release the row lock");
    holder
        .batch_execute(HOLD_LEGACY_READ_SQL)
        .expect("hold a legacy read");
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let reader = {
        let stop = std::sync::Arc::clone(&stop);
        let url = db.url();
        thread::spawn(move || {
            let mut reader = PgConnection::establish(&url).expect("connect");
            reader
                .batch_execute("SET statement_timeout = '2s'")
                .expect("bound the reader");
            let mut slowest = Duration::ZERO;
            let mut reads = 0u32;
            while !stop.load(std::sync::atomic::Ordering::SeqCst) || reads == 0 {
                let started = Instant::now();
                count(&mut reader, "SELECT count(*) AS n FROM publisher");
                slowest = slowest.max(started.elapsed());
                reads += 1;
            }
            (reads, slowest)
        })
    };
    let (result, elapsed) = apply_in_thread(db.url()).join().expect("migrator");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let (reads, slowest) = reader.join().expect("reader");
    let error = result.expect_err("B4 must fail NOWAIT on the legacy table");
    assert!(error.contains("could not obtain lock"), "{error}");
    assert!(elapsed < Duration::from_secs(2), "failed after {elapsed:?}");
    assert!(reads > 0);
    assert!(
        slowest < Duration::from_secs(1),
        "a publisher read waited {slowest:?}"
    );
    assert!(!b4_recorded(&mut setup));
    assert_legacy_present(&mut setup);
    holder.batch_execute("ROLLBACK").expect("release the read");

    // (c) While B4's transaction is open after step 4, a legacy insert
    // blocks (here: times out after its own short bound).
    let mut migrator = db.conn();
    migrator.batch_execute("BEGIN").expect("begin");
    migrator
        .batch_execute(steps(1, 4))
        .expect("steps 1 to 4 of the shipped up.sql");
    let mut writer = db.conn();
    writer
        .batch_execute("SET lock_timeout = '500ms'")
        .expect("bound the writer");
    let blocked = sql_query(INSERT_JOB_SQL)
        .bind::<Text, _>(&publisher_id)
        .get_result::<Value>(&mut writer)
        .map(|_| ())
        .expect_err("a legacy insert blocks behind B4's locks");
    assert!(blocked.to_string().contains("lock timeout"), "{blocked}");
    migrator.batch_execute("ROLLBACK").expect("roll back");

    // Afterwards B4 applies.
    drop(holder);
    apply(&mut setup).expect("B4 applies once nothing holds a lock");
    assert_legacy_absent(&mut setup);
}

/// T5. The lock inventory: every non-catalogue relation B4 locks is
/// `publisher`, `work` or one of the dropped relations recorded beforehand.
#[test]
fn t5_b4_locks_only_publisher_work_and_the_dropped_relations() {
    let db = TempDb::before_b4();
    let mut connection = db.conn();

    let mut names: BTreeMap<i64, String> = sql_query(LEGACY_RELATION_OIDS_SQL)
        .load::<NamedOid>(&mut connection)
        .expect("record the legacy relation oids")
        .into_iter()
        .map(|row| (row.oid, row.name))
        .collect();
    // 3 tables, 9 indexes, and the TOAST table and TOAST index of the two
    // tables with a `text` column (the target table has none).
    let toast = names
        .values()
        .filter(|name| name.starts_with("pg_toast"))
        .count();
    assert_eq!(toast, 4, "{names:?}");
    assert_eq!(names.len(), 16, "{names:?}");
    let parents: Vec<NamedOid> = sql_query(
        "SELECT oid::bigint AS oid, relname::text AS name FROM pg_catalog.pg_class \
         WHERE relnamespace = 'public'::regnamespace AND relname IN ('publisher', 'work')",
    )
    .load(&mut connection)
    .expect("read the parent oids");
    assert_eq!(parents.len(), 2);
    for parent in parents {
        names.insert(parent.oid, parent.name);
    }

    let read_locks = |connection: &mut PgConnection| -> Vec<HeldLock> {
        sql_query(
            "SELECT relation::bigint AS oid, mode::text AS mode, granted \
             FROM pg_catalog.pg_locks \
             WHERE pid = pg_backend_pid() AND locktype = 'relation' \
               AND database = (SELECT oid FROM pg_catalog.pg_database \
                               WHERE datname = current_database()) \
               AND relation::bigint >= 16384",
        )
        .load(connection)
        .expect("read pg_locks")
    };
    let describe = |locks: &[HeldLock]| -> BTreeSet<String> {
        locks
            .iter()
            .map(|lock| {
                let name = names
                    .get(&lock.oid)
                    .cloned()
                    .unwrap_or_else(|| format!("UNEXPECTED oid {}", lock.oid));
                format!(
                    "{name} {}{}",
                    lock.mode,
                    if lock.granted { "" } else { " (waiting)" }
                )
            })
            .collect()
    };

    connection.batch_execute("BEGIN").expect("begin");
    connection
        .batch_execute(steps(1, 4))
        .expect("steps 1 to 4 of the shipped up.sql");
    let after_step_4 = read_locks(&mut connection);
    connection
        .batch_execute(steps(5, 6))
        .expect("steps 5 and 6 of the shipped up.sql");
    let after_step_6 = read_locks(&mut connection);
    connection.batch_execute("ROLLBACK").expect("roll back");

    let inventory_4 = describe(&after_step_4);
    let inventory_6 = describe(&after_step_6);
    println!("T5 lock inventory after step 4:");
    for line in &inventory_4 {
        println!("  {line}");
    }
    println!("T5 lock inventory after step 6:");
    for line in &inventory_6 {
        println!("  {line}");
    }

    for lock in after_step_4.iter().chain(after_step_6.iter()) {
        assert!(
            names.contains_key(&lock.oid),
            "lock on a relation the spec does not name: {inventory_4:?} {inventory_6:?}"
        );
        assert!(lock.granted);
    }
    for name in ["publisher", "work"].iter().chain(TABLES.iter()) {
        let line = format!("{name} AccessExclusiveLock");
        assert!(
            inventory_4.contains(&line),
            "after step 4: {line} in {inventory_4:?}"
        );
    }
    for name in ["publisher", "work"] {
        let line = format!("{name} AccessExclusiveLock");
        assert!(
            inventory_6.contains(&line),
            "after step 6: {line} in {inventory_6:?}"
        );
    }
    assert_legacy_present(&mut connection);
}

/// T6. Up then down restores the v1.7.0 catalogue of the seven objects. F0,
/// printed here, is the reference for the live preflight.
#[test]
fn t6_down_restores_the_v1_7_0_catalogue() {
    // F0 comes from a database that only ever ran forward, up to the
    // migration just before B4, so it is the v1.7.0 DDL as applied and not
    // `down.sql`'s output: a wrong edit to `down.sql` fails F0 == F1.
    let db = TempDb::empty();
    let mut connection = db.conn();
    let predecessor = MigrationSource::<diesel::pg::Pg>::migrations(&MIGRATIONS)
        .expect("list the embedded migrations")
        .iter()
        .map(|migration| migration.name().version().to_string())
        .filter(|version| version.as_str() < B4_VERSION)
        .max()
        .expect("a migration before B4");
    loop {
        let applied = connection
            .run_next_migration(MIGRATIONS)
            .expect("apply the next migration")
            .to_string();
        if applied == predecessor {
            break;
        }
    }
    assert!(!b4_recorded(&mut connection));
    let f0 = fingerprint(&mut connection);
    println!("T6 F0 ({} lines):", f0.len());
    for line in &f0 {
        println!("{line}");
    }
    assert_eq!(
        f0.iter().filter(|line| line.starts_with("enum ")).count(),
        4
    );
    assert_eq!(
        f0.iter().filter(|line| line.starts_with("index ")).count(),
        9
    );
    assert_eq!(
        f0.iter()
            .filter(|line| line.starts_with("trigger "))
            .count(),
        1
    );

    apply(&mut connection).expect("apply B4");
    assert!(fingerprint(&mut connection).is_empty());
    revert_through_b4(&mut connection);
    let f1 = fingerprint(&mut connection);
    assert_eq!(f0, f1);
}

/// T7. Two `init` runs at once: one applies B4, the other fails its
/// existence check after waiting on the first one's locks, and a third run
/// finds the version recorded and does nothing.
#[test]
fn t7_a_second_concurrent_copy_fails_its_existence_check() {
    let db = TempDb::before_b4();
    let mut gate = db.conn();
    gate.batch_execute("BEGIN; LOCK TABLE publisher IN ACCESS SHARE MODE")
        .expect("hold publisher so both copies queue");

    let first = apply_in_thread(db.url());
    let second = apply_in_thread(db.url());
    let mut observer = db.conn();
    wait_for_lock_waiters(&mut observer, 2);
    gate.batch_execute("COMMIT").expect("let both copies go");

    let results = [
        first.join().expect("first copy").0,
        second.join().expect("second copy").0,
    ];
    let applied = results.iter().filter(|result| result.is_ok()).count();
    assert_eq!(applied, 1, "{results:?}");
    let failed = results
        .iter()
        .find_map(|result| result.as_ref().err())
        .expect("one copy fails");
    assert!(failed.contains(MISSING_ERROR), "{failed}");
    assert!(b4_recorded(&mut observer));
    assert_legacy_absent(&mut observer);

    assert_eq!(apply(&mut observer), Ok(0), "a third run is a no-op");
    assert_eq!(
        count(
            &mut observer,
            &format!(
                "SELECT count(*) AS n FROM __diesel_schema_migrations WHERE version = '{B4_VERSION}'"
            )
        ),
        1
    );
}

/// T8. Reverting B4 is not a rollback: it recreates empty tables, and the
/// down's header says so.
#[test]
fn t8_revert_recreates_empty_tables_and_says_it_is_not_a_rollback() {
    let db = TempDb::before_b4();
    let mut connection = db.conn();
    apply(&mut connection).expect("apply B4");
    revert_through_b4(&mut connection);
    assert_legacy_present(&mut connection);
    assert_eq!(legacy_counts(&mut connection), [0, 0, 0]);

    let header: String = B4_DOWN
        .lines()
        .take_while(|line| line.starts_with("--"))
        .collect::<Vec<_>>()
        .join("\n");
    for statement in [
        "for disposable databases and the test harness only",
        "NOT an\n-- application rollback",
        "never run against a deployed environment",
    ] {
        assert!(header.contains(statement), "down.sql header: {statement}");
    }
}

/// T9. The chain: empty database up, down, up; an upgrade from the v1.7.0
/// state; and a database ahead of the binary.
#[test]
fn t9_the_full_chain_runs_up_down_up() {
    let db = TempDb::empty();
    let mut connection = db.conn();
    connection
        .run_pending_migrations(MIGRATIONS)
        .expect("full chain up");
    assert_legacy_absent(&mut connection);
    connection
        .revert_all_migrations(MIGRATIONS)
        .expect("full revert");
    connection
        .run_pending_migrations(MIGRATIONS)
        .expect("full chain up again");
    assert_legacy_absent(&mut connection);
    assert!(b4_recorded(&mut connection));
}

#[test]
fn t9_a_v1_7_0_database_upgrades_through_b4() {
    let db = TempDb::empty();
    let mut connection = db.conn();
    loop {
        let applied = connection
            .run_next_migration(MIGRATIONS)
            .expect("apply the next migration")
            .to_string();
        if applied == V1_7_0_VERSION {
            break;
        }
    }
    assert_legacy_present(&mut connection);
    assert!(!b4_recorded(&mut connection));
    apply(&mut connection).expect("upgrade from v1.7.0 through B4");
    assert!(b4_recorded(&mut connection));
    assert_legacy_absent(&mut connection);
}

#[test]
fn t9_a_database_ahead_of_the_binary_still_migrates() {
    let db = TempDb::empty();
    let mut connection = db.conn();
    connection
        .run_pending_migrations(MIGRATIONS)
        .expect("full chain up");
    let embedded: BTreeSet<String> = MigrationSource::<diesel::pg::Pg>::migrations(&MIGRATIONS)
        .expect("list the embedded migrations")
        .iter()
        .map(|migration| migration.name().version().to_string())
        .collect();
    assert!(embedded.contains(B4_VERSION), "B4 is embedded");
    let foreign = "99991231";
    assert!(!embedded.contains(foreign));
    connection
        .batch_execute(&format!(
            "INSERT INTO __diesel_schema_migrations (version) VALUES ('{foreign}')"
        ))
        .expect("record a version the binary does not embed");
    assert_eq!(apply(&mut connection), Ok(0));
    run_migrations(&db.url()).expect("`thoth init`'s migration step passes");
}
