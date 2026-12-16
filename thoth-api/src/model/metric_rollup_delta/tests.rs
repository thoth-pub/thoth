//! Focused database tests for the rollup delta, its MOM-1 work-day progress
//! ordering, the claim/lease protocol, the `metric_rollup_work_day`
//! projection and the durable watermark.
//!
//! The `MET-WP1-07` half asserts the persistence contract: the approved
//! field/default shape, signed positive/zero/negative delta values, nullable
//! `applied_at`, same-record/revision composite referential integrity,
//! one-delta-per-revision uniqueness, restricted (non-cascading) deletion and
//! the exact index inventory.
//!
//! The `MET-WP4-01` half asserts the application contract: transactional
//! gap-free sequence allocation, the closed `PENDING`/`CLAIMED`/`APPLIED`
//! lifecycle, strict-frontier claiming under two workers, lease expiry and
//! reclaim, whole-batch atomic application, checked signed-i64 arithmetic,
//! failure-injection rollback, idempotent replay, watermark monotonicity,
//! deterministic rebuild equivalence, and the populated-database migration
//! and guarded rollback behaviour.
//!
//! The canonical record/revision fixtures are the existing `pub(crate)`
//! helpers defined by `metric_record/tests.rs` and
//! `metric_record_revision/tests.rs`, consumed as-is: no other model's test
//! module is widened, because this task's write budget contains only this
//! file. Those helpers create `MONTH`-grain records, so the work-day tests
//! below insert their own one-day `DAY` records through raw SQL over the same
//! fixture entities rather than changing a helper another module owns.
//!
//! The `MET-WP4-03A` half asserts the derived monthly serving layer beneath
//! the same completion: the four-table schema, day-first resolution (the
//! Amendment 6 total rule and the unique-least country/institution rule),
//! additive publication identity, OR-ed dependency flags, sparse ambiguity,
//! exact row watermarks, the fixed nine-statement set-wise maintenance,
//! atomic rollback, read-only replay, monthly overflow, a fixed-seed
//! differential against an independent per-day oracle, incremental/rebuild
//! equality and the populated migration round trip.
//!
//! The `MET-WP4-03A-OPS-02` half, at the end of this file, asserts the
//! protected monthly verification and rebuild contract: the read-only
//! repeatable-read verification snapshot that writes nothing, the
//! independent set-based expected-state derivation against the same per-day
//! oracle, detection of empty, missing, extra, corrupted, mis-identified,
//! mis-flagged and mis-watermarked monthly rows, the pinned-frontier rebuild
//! that is a no-op when the monthly state is already exact, its input,
//! frontier, key-count, timeout and elapsed-ceiling rejections before any
//! monthly mutation, failure-injection rollback at every stage, the state it
//! leaves untouched, its serialization through the singleton state row, and
//! the production-shaped performance evidence.
//!
//! GraphQL authorization, resolver wiring and SDL evidence live in
//! `crate::graphql::metric_rollup_tests`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::model::Uuid;
use chrono::{Datelike, NaiveDate};
use diesel::connection::InstrumentationEvent;
use diesel::pg::PgConnection;
use diesel::r2d2::{ConnectionManager, CustomizeConnection, Pool};
use diesel::result::{DatabaseErrorKind, Error as DieselError};
use diesel::{sql_query, Connection, ExpressionMethods, QueryDsl, RunQueryDsl};
use diesel_migrations::MigrationHarness;
use thoth_errors::{ThothError, ThothResult};

use super::crud::{
    affected_year_keys, claim_metric_rollup_deltas, complete_metric_rollup_deltas,
    rebuild_metric_rollup_months, rebuild_metric_rollup_months_within, rebuild_month_projections,
    recompute_month_projections, recompute_year_projections, MonthKey, YearKey,
    MONTH_MAINTENANCE_STATEMENTS, MONTH_MAINTENANCE_STATEMENT_COUNT, REBUILD_ELAPSED_CEILING,
    REBUILD_LOCK_TIMEOUT_SQL, REBUILD_MONTH_KEYS_SQL, REBUILD_STATEMENT_TIMEOUT_SQL,
    REBUILD_TRUNCATE_SQL, REBUILD_YEAR_STATEMENTS, YEAR_MAINTENANCE_STATEMENTS,
    YEAR_MAINTENANCE_STATEMENT_COUNT,
};
use super::verification::{
    verify_metric_rollup_months, FRONTIER_SQL, TRANSACTION_MODE_SQL, VERIFICATION_LOCK_SQL,
    VERIFICATION_SQL, VERIFICATION_STATEMENT_TIMEOUT_SQL, WORK_DAY_STATS_SQL,
};
use super::{
    MetricRollupDelta, MetricRollupMonthProjectionVerification, MetricRollupMonthRebuildResult,
    MetricRollupMonthVerification, MetricRollupWorkCountryMonth, MetricRollupWorkCountryYear,
    MetricRollupWorkDay, MetricRollupWorkDayState, MetricRollupWorkInstitutionMonth,
    MetricRollupWorkInstitutionYear, MetricRollupWorkMonth, MetricRollupWorkMonthAmbiguity,
    METRIC_ROLLUP_CLAIM_MAX_BATCH, METRIC_ROLLUP_LEASE_SECONDS,
    METRIC_ROLLUP_MAINTENANCE_STATEMENT_TIMEOUT_SECONDS, METRIC_ROLLUP_REBUILD_CHUNK_KEYS,
    METRIC_ROLLUP_REBUILD_ELAPSED_CEILING_SECONDS, METRIC_ROLLUP_REBUILD_LOCK_TIMEOUT_SECONDS,
    METRIC_ROLLUP_REBUILD_MAX_MONTH_KEYS,
};
use crate::db::{PgPool, MIGRATIONS};
use crate::model::metric_import::tests::check_constraint_names;
use crate::model::metric_platform::tests::{scalar_i64, setup_registry_db};
use crate::model::metric_record::tests::{
    delete_row, foreign_keys, index_definition, index_names, RecordFixture,
};
use crate::model::metric_record_revision::tests::{
    fixture_record, insert_revision_row, insert_second_record,
};
use crate::model::tests::db::test_db_url;
use crate::model::Timestamp;
use crate::schema::{
    metric_rollup_delta, metric_rollup_work_country_month, metric_rollup_work_country_year,
    metric_rollup_work_day, metric_rollup_work_day_state, metric_rollup_work_institution_month,
    metric_rollup_work_institution_year, metric_rollup_work_month,
    metric_rollup_work_month_ambiguity,
};

/// The Diesel migration version of `thoth-api/migrations/20260903_v1.9.0`.
const MET_WP1_07_MIGRATION_VERSION: &str = "20260903";

/// The four derived monthly serving tables `MET-WP4-03A` delivers beneath
/// the MOM-1 work-day projection, in name order.
const MONTH_TABLES: [&str; 4] = [
    "metric_rollup_work_country_month",
    "metric_rollup_work_institution_month",
    "metric_rollup_work_month",
    "metric_rollup_work_month_ambiguity",
];

/// The two derived yearly section tables `MET-WP4-03C` delivers beneath the
/// monthly ones, in name order.
const YEAR_TABLES: [&str; 2] = [
    "metric_rollup_work_country_year",
    "metric_rollup_work_institution_year",
];

/// Every derived serving table: the four monthly and the two yearly, in
/// name order.
pub(crate) const DERIVED_TABLES: [&str; 6] = [
    "metric_rollup_work_country_month",
    "metric_rollup_work_country_year",
    "metric_rollup_work_institution_month",
    "metric_rollup_work_institution_year",
    "metric_rollup_work_month",
    "metric_rollup_work_month_ambiguity",
];

/// Serving objects the accepted `MET-WP4-03-BENCH-01` evidence rejected and
/// the approved `MET-WP4-03A` specification prohibits. None may exist.
const REJECTED_SERVING_OBJECTS: [&str; 2] =
    ["metric_rollup_work_month_state", "metric_work_dimension"];

/// Column names that would betray a retry/backoff, failure-detail or
/// rebuild-generation protocol having been smuggled into the delta table.
///
/// `MET-WP4-01` deliberately adds none of them. A poison frontier blocks and
/// waits for separately authorized repair, so there is nothing to count
/// attempts of or to schedule a next attempt for, and rebuild generations
/// belong to a rebuild surface that stays deferred.
const DEFERRED_CLAIM_COLUMNS: [&str; 6] = [
    "attempt_count",
    "error_detail",
    "generation",
    "next_attempt_at",
    "retry_count",
    "updated_at",
];

/// Revert migrations until the `MET-WP1-07` rollup-delta migration itself has
/// been reverted.
///
/// The same durable pattern as `revert_through_record_schema_migration` and
/// its predecessors: a bare `revert_last_migration` would only mean "the
/// rollup-delta migration" while it happens to be the newest applied
/// migration. Reverting down to and including the target keeps the meaning
/// under any later migration order, and no future migration name is assumed
/// or hard-coded.
fn revert_through_rollup_delta_migration(connection: &mut PgConnection) {
    let rollup_delta_migration_applied = connection
        .applied_migrations()
        .expect("Failed to read applied migrations")
        .iter()
        .any(|version| version.to_string() == MET_WP1_07_MIGRATION_VERSION);
    assert!(
        rollup_delta_migration_applied,
        "the MET-WP1-07 rollup-delta migration must be applied before reverting through it"
    );
    loop {
        let reverted = connection
            .revert_last_migration(MIGRATIONS)
            .expect("Failed to revert migration");
        if reverted.to_string() == MET_WP1_07_MIGRATION_VERSION {
            return;
        }
    }
}

/// Insert one canonical record plus one canonical revision of it, and return
/// the fixture, the record id and the revision id.
fn fixture_record_revision(pool: &PgPool, identity_hash: &str) -> (RecordFixture, Uuid, Uuid) {
    let (fixture, record_id) = fixture_record(pool, identity_hash);
    let revision_id = Uuid::new_v4();
    insert_revision_row(
        pool,
        Some(revision_id),
        record_id,
        1,
        fixture.import_id,
        100,
        &format!("content-{identity_hash}"),
        "CURRENT",
        None,
    )
    .expect("Failed to insert the fixture revision row");
    (fixture, record_id, revision_id)
}

/// Insert one rollup delta through raw SQL so the database defaults are
/// exercised rather than restated by a Diesel fixture.
fn insert_delta_row(
    pool: &PgPool,
    delta_id: Option<Uuid>,
    record_id: Uuid,
    revision_id: Uuid,
    delta_value: i64,
    status: &str,
) -> Result<usize, DieselError> {
    let mut connection = pool.get().expect("Failed to get DB connection");
    match delta_id {
        Some(delta_id) => sql_query(
            "INSERT INTO metric_rollup_delta \
                 (delta_id, record_id, revision_id, delta_value, status) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind::<diesel::sql_types::Uuid, _>(delta_id)
        .bind::<diesel::sql_types::Uuid, _>(record_id)
        .bind::<diesel::sql_types::Uuid, _>(revision_id)
        .bind::<diesel::sql_types::BigInt, _>(delta_value)
        .bind::<diesel::sql_types::Text, _>(status)
        .execute(&mut connection),
        None => sql_query(
            "INSERT INTO metric_rollup_delta \
                 (record_id, revision_id, delta_value, status) \
             VALUES ($1, $2, $3, $4)",
        )
        .bind::<diesel::sql_types::Uuid, _>(record_id)
        .bind::<diesel::sql_types::Uuid, _>(revision_id)
        .bind::<diesel::sql_types::BigInt, _>(delta_value)
        .bind::<diesel::sql_types::Text, _>(status)
        .execute(&mut connection),
    }
}

/// One additional canonical revision of an existing record.
fn insert_extra_revision(
    pool: &PgPool,
    fixture: &RecordFixture,
    record_id: Uuid,
    revision_number: i32,
) -> Uuid {
    let revision_id = Uuid::new_v4();
    insert_revision_row(
        pool,
        Some(revision_id),
        record_id,
        revision_number,
        fixture.import_id,
        i64::from(revision_number),
        &format!("content-extra-{revision_number}-{record_id}"),
        "SUPERSEDED",
        None,
    )
    .expect("Failed to insert the extra revision row");
    revision_id
}

#[test]
fn migration_seeds_no_rollup_delta_row() {
    let (_guard, pool) = setup_registry_db();
    assert_eq!(
        scalar_i64(&pool, "(SELECT COUNT(*) FROM metric_rollup_delta)"),
        0,
        "MET-WP1-07 must not seed any metric_rollup_delta row"
    );
}

#[test]
fn a_rollup_delta_round_trips_through_diesel_with_a_null_applied_at() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, record_id, revision_id) = fixture_record_revision(&pool, "identity-a");
    let mut connection = pool.get().expect("Failed to get DB connection");

    let delta_id: Uuid = diesel::insert_into(metric_rollup_delta::table)
        .values((
            metric_rollup_delta::record_id.eq(record_id),
            metric_rollup_delta::revision_id.eq(revision_id),
            metric_rollup_delta::delta_value.eq(1_200_i64),
            metric_rollup_delta::status.eq("PENDING"),
        ))
        .returning(metric_rollup_delta::delta_id)
        .get_result(&mut connection)
        .expect("Failed to insert the unapplied rollup delta");

    let loaded: MetricRollupDelta = metric_rollup_delta::table
        .filter(metric_rollup_delta::delta_id.eq(delta_id))
        .first(&mut connection)
        .expect("Failed to load the unapplied rollup delta");
    assert_eq!(loaded.delta_id, delta_id);
    assert_eq!(loaded.record_id, record_id);
    assert_eq!(loaded.revision_id, revision_id);
    assert_eq!(loaded.delta_value, 1_200);
    assert_eq!(loaded.status, "PENDING");
    assert!(
        loaded.created_at > Timestamp::default(),
        "the repository-standard current-time default must populate created_at"
    );
    assert_eq!(
        loaded.applied_at, None,
        "applied_at must stay NULL until the delta is applied"
    );
    // The fixture record is MONTH grain, so it is outside the MOM-1 work-day
    // progress stream and must receive no position at all.
    assert_eq!(
        loaded.work_day_sequence, None,
        "a non-day delta must receive no work-day sequence"
    );
    assert_eq!(loaded.claim_token, None);
    assert_eq!(loaded.claimed_by, None);
    assert_eq!(loaded.claimed_at, None);
    assert_eq!(loaded.lease_expires_at, None);
}

#[test]
fn an_applied_rollup_delta_round_trips_with_its_terminal_claim_evidence() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, record_id, revision_id) = day_record_revision(&pool, "identity-a", DAY_ONE);
    insert_delta_row(&pool, None, record_id, revision_id, -7, "PENDING")
        .expect("Failed to insert the pending rollup delta");
    let claimed_at = Timestamp::parse_from_rfc3339("2026-09-13T11:22:33Z")
        .expect("Failed to parse the fixture claimed_at timestamp");
    let applied_at = Timestamp::parse_from_rfc3339("2026-09-13T11:24:33Z")
        .expect("Failed to parse the fixture applied_at timestamp");
    let claim_token = Uuid::new_v4();

    let mut connection = pool.get().expect("Failed to get DB connection");
    let delta_id: Uuid = diesel::update(metric_rollup_delta::table)
        .set((
            metric_rollup_delta::status.eq("APPLIED"),
            metric_rollup_delta::claim_token.eq(claim_token),
            metric_rollup_delta::claimed_by.eq("metrics-ingest-1"),
            metric_rollup_delta::claimed_at.eq(claimed_at),
            metric_rollup_delta::lease_expires_at.eq(None::<Timestamp>),
            metric_rollup_delta::applied_at.eq(applied_at),
        ))
        .returning(metric_rollup_delta::delta_id)
        .get_result(&mut connection)
        .expect("Failed to terminalize the rollup delta");

    let loaded: MetricRollupDelta = metric_rollup_delta::table
        .filter(metric_rollup_delta::delta_id.eq(delta_id))
        .first(&mut connection)
        .expect("Failed to load the applied rollup delta");
    assert_eq!(loaded.delta_value, -7);
    assert_eq!(loaded.status, "APPLIED");
    assert_eq!(loaded.applied_at, Some(applied_at));
    // The terminal row keeps who applied it and under which batch: the lease
    // is closed by nulling its expiry, not by erasing the evidence, and that
    // retained token is what makes an identical replay recognisable.
    assert_eq!(loaded.claim_token, Some(claim_token));
    assert_eq!(loaded.claimed_by.as_deref(), Some("metrics-ingest-1"));
    assert_eq!(loaded.claimed_at, Some(claimed_at));
    assert_eq!(loaded.lease_expires_at, None);
    assert_eq!(loaded.work_day_sequence, Some(1));
}

#[test]
fn rollup_delta_database_defaults_are_applied_without_explicit_values() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, record_id, revision_id) = fixture_record_revision(&pool, "identity-a");
    insert_delta_row(&pool, None, record_id, revision_id, 0, "PENDING")
        .expect("Failed to insert the defaulted rollup delta");

    let mut connection = pool.get().expect("Failed to get DB connection");
    let loaded: MetricRollupDelta = metric_rollup_delta::table
        .first(&mut connection)
        .expect("Failed to load the defaulted rollup delta");
    assert_ne!(
        loaded.delta_id,
        Uuid::nil(),
        "the repository-standard UUID default must generate a delta_id"
    );
    assert!(
        loaded.created_at > Timestamp::default(),
        "the repository-standard current-time default must populate created_at"
    );
    assert_eq!(
        loaded.applied_at, None,
        "applied_at must have no invented default"
    );
}

#[test]
fn positive_zero_and_negative_delta_values_are_all_accepted() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, record_id, first_revision_id) = fixture_record_revision(&pool, "identity-a");

    // A revision contributes the signed difference `new - old` and a
    // retraction subtracts the previously applied value, so there is
    // deliberately no blanket delta_value >= 0 constraint. The extremes prove
    // the column is a full signed BIGINT.
    let values = [1_200_i64, 0, -45, i64::MIN, i64::MAX];
    let mut revision_ids = vec![first_revision_id];
    for number in 2..=(values.len() as i32) {
        revision_ids.push(insert_extra_revision(&pool, &fixture, record_id, number));
    }
    for (revision_id, value) in revision_ids.iter().zip(values) {
        insert_delta_row(&pool, None, record_id, *revision_id, value, "PENDING").unwrap_or_else(
            |error| panic!("a signed BIGINT delta_value {value} must be accepted: {error:?}"),
        );
    }

    let mut connection = pool.get().expect("Failed to get DB connection");
    let mut stored: Vec<i64> = metric_rollup_delta::table
        .select(metric_rollup_delta::delta_value)
        .load(&mut connection)
        .expect("Failed to load the stored delta values");
    stored.sort_unstable();
    let mut expected = values.to_vec();
    expected.sort_unstable();
    assert_eq!(stored, expected);
}

#[test]
fn the_status_vocabulary_is_closed_to_the_three_approved_states() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, record_id, first_revision_id) = fixture_record_revision(&pool, "identity-a");

    // MET-WP1-07 deliberately left `status` as open TEXT because the
    // claim/application state machine was undecided. MET-WP4-01 decides it,
    // so anything outside the three approved states is now a database error
    // rather than a silently stored string.
    let rejected = [
        "anything at all",
        "  padded  ",
        "état-appliqué",
        "pending",
        "APPLYING",
        "",
    ];
    let mut revision_ids = vec![first_revision_id];
    for number in 2..=(rejected.len() as i32 + 1) {
        revision_ids.push(insert_extra_revision(&pool, &fixture, record_id, number));
    }
    for (revision_id, status) in revision_ids.iter().zip(rejected) {
        let result = insert_delta_row(&pool, None, record_id, *revision_id, 1, status);
        assert!(
            matches!(
                result,
                Err(DieselError::DatabaseError(
                    DatabaseErrorKind::CheckViolation,
                    _
                ))
            ),
            "status {status:?} must be rejected by the closed lifecycle \
             constraint, got {result:?}"
        );
    }

    // Only PENDING is directly insertable: CLAIMED and APPLIED additionally
    // require claim evidence that only the protocol can produce, which is
    // asserted by the lifecycle-shape test below.
    insert_delta_row(&pool, None, record_id, first_revision_id, 1, "PENDING")
        .expect("PENDING must be accepted");
    let mut connection = pool.get().expect("Failed to get DB connection");
    let stored: Vec<String> = metric_rollup_delta::table
        .select(metric_rollup_delta::status)
        .load(&mut connection)
        .expect("Failed to load the stored statuses");
    assert_eq!(stored, vec!["PENDING".to_string()]);
}

#[test]
fn an_unknown_record_or_revision_reference_is_rejected() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, record_id, revision_id) = fixture_record_revision(&pool, "identity-a");

    for (label, delta_record_id, delta_revision_id) in [
        ("an unknown record", Uuid::new_v4(), revision_id),
        ("an unknown revision", record_id, Uuid::new_v4()),
        ("both unknown", Uuid::new_v4(), Uuid::new_v4()),
    ] {
        let result = insert_delta_row(
            &pool,
            None,
            delta_record_id,
            delta_revision_id,
            10,
            "PENDING",
        );
        assert!(
            matches!(
                result,
                Err(DieselError::DatabaseError(
                    DatabaseErrorKind::ForeignKeyViolation,
                    _
                ))
            ),
            "{label} must be rejected by the composite foreign key, got {result:?}"
        );
    }
}

#[test]
fn a_revision_belonging_to_another_record_is_rejected() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, record_id, revision_id) = fixture_record_revision(&pool, "identity-a");
    let other_record_id = insert_second_record(&pool, &fixture, "identity-b");
    let foreign_revision_id = insert_extra_revision(&pool, &fixture, other_record_id, 1);

    // Both ids exist and both are individually valid, but they do not name the
    // same canonical pair. Only the composite key catches this.
    let result = insert_delta_row(&pool, None, record_id, foreign_revision_id, 10, "PENDING");
    assert!(
        matches!(
            result,
            Err(DieselError::DatabaseError(
                DatabaseErrorKind::ForeignKeyViolation,
                _
            ))
        ),
        "a delta must not pair a record with a revision owned by another \
         record, got {result:?}"
    );

    // The same-record pairings remain valid.
    insert_delta_row(&pool, None, record_id, revision_id, 10, "PENDING")
        .expect("a delta naming its own record's revision must be accepted");
    insert_delta_row(
        &pool,
        None,
        other_record_id,
        foreign_revision_id,
        20,
        "PENDING",
    )
    .expect("the other record's own delta must be accepted");
}

#[test]
fn at_most_one_delta_is_permitted_per_canonical_revision() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, record_id, revision_id) = fixture_record_revision(&pool, "identity-a");

    insert_delta_row(&pool, None, record_id, revision_id, 10, "PENDING")
        .expect("the first delta for a revision must be accepted");

    let duplicate = insert_delta_row(&pool, None, record_id, revision_id, -10, "PENDING");
    assert!(
        matches!(
            duplicate,
            Err(DieselError::DatabaseError(
                DatabaseErrorKind::UniqueViolation,
                _
            ))
        ),
        "a second delta for the same canonical revision must be rejected so \
         later rollup application cannot double count, got {duplicate:?}"
    );

    // Uniqueness is per revision, not per record: a second revision of the
    // same record gets its own delta.
    let second_revision_id = insert_extra_revision(&pool, &fixture, record_id, 2);
    insert_delta_row(&pool, None, record_id, second_revision_id, 5, "PENDING")
        .expect("a delta for a different revision of the same record must be accepted");
    assert_eq!(
        scalar_i64(&pool, "(SELECT COUNT(*) FROM metric_rollup_delta)"),
        2,
    );
}

#[test]
fn deleting_a_referenced_revision_or_record_is_restricted_and_does_not_cascade() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, record_id, revision_id) = fixture_record_revision(&pool, "identity-a");
    insert_delta_row(&pool, None, record_id, revision_id, 10, "PENDING")
        .expect("the referencing delta must be accepted");

    for (table, id_column, id) in [
        ("metric_record_revision", "record_revision_id", revision_id),
        ("metric_record", "record_id", record_id),
    ] {
        let result = delete_row(&pool, table, id_column, id);
        assert!(
            matches!(
                result,
                Err(DieselError::DatabaseError(
                    DatabaseErrorKind::ForeignKeyViolation,
                    _
                ))
            ),
            "deleting a referenced {table} must be restricted, not cascade away \
             durable delta evidence, got {result:?}"
        );
    }
    assert_eq!(
        scalar_i64(&pool, "(SELECT COUNT(*) FROM metric_rollup_delta)"),
        1,
        "the delta row must survive the restricted deletions"
    );
    assert_eq!(
        scalar_i64(&pool, "(SELECT COUNT(*) FROM metric_record_revision)"),
        1,
        "the referenced revision must survive the restricted deletion"
    );
}

#[test]
fn rollup_delta_not_null_columns_are_enforced() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, record_id, revision_id) = fixture_record_revision(&pool, "identity-a");
    let mut connection = pool.get().expect("Failed to get DB connection");

    // delta_value and status carry no default, so omitting either must fail
    // rather than silently resolve to zero or an invented state.
    for (label, statement) in [
        (
            "delta_value",
            "INSERT INTO metric_rollup_delta (record_id, revision_id, status) \
             VALUES ($1, $2, 'PENDING')",
        ),
        (
            "status",
            "INSERT INTO metric_rollup_delta (record_id, revision_id, delta_value) \
             VALUES ($1, $2, 10)",
        ),
    ] {
        let result = sql_query(statement)
            .bind::<diesel::sql_types::Uuid, _>(record_id)
            .bind::<diesel::sql_types::Uuid, _>(revision_id)
            .execute(&mut connection);
        assert!(
            matches!(
                result,
                Err(DieselError::DatabaseError(
                    DatabaseErrorKind::NotNullViolation,
                    _
                ))
            ),
            "{label} must be NOT NULL with no default, got {result:?}"
        );
    }
}

#[test]
fn metric_rollup_delta_carries_exactly_the_two_approved_check_constraints() {
    let (_guard, pool) = setup_registry_db();
    // The set is exact and closed. In particular there is still no
    // `delta_value >= 0` rule, because retraction and correction deltas are
    // negative; what MET-WP4-01 adds is the positive-sequence rule and the
    // closed per-status shape, and nothing else.
    assert_eq!(
        check_constraint_names(&pool, "metric_rollup_delta"),
        vec![
            "metric_rollup_delta_claim_state_check".to_string(),
            "metric_rollup_delta_work_day_sequence_check".to_string(),
        ],
        "metric_rollup_delta must carry exactly the two approved CHECK constraints"
    );
}

#[test]
fn metric_rollup_delta_has_exactly_the_authorized_non_cascading_foreign_key() {
    let (_guard, pool) = setup_registry_db();
    let keys = foreign_keys(&pool, "metric_rollup_delta");
    assert_eq!(
        keys.iter().map(|key| key.0.as_str()).collect::<Vec<_>>(),
        vec!["metric_rollup_delta_record_id_revision_id_fkey"],
        "metric_rollup_delta must carry exactly one foreign key"
    );
    let (name, definition) = &keys[0];
    assert!(
        definition.contains("(record_id, revision_id)")
            && definition.contains("metric_record_revision(record_id, record_revision_id)"),
        "the delta key must be the same-record composite shape: {definition}"
    );
    assert!(
        !definition.contains("ON DELETE"),
        "{name} must stay non-cascading and use the default restricting \
         behaviour: {definition}"
    );
}

#[test]
fn metric_rollup_delta_has_exactly_the_required_indexes() {
    let (_guard, pool) = setup_registry_db();
    assert_eq!(
        index_names(&pool, "metric_rollup_delta"),
        vec![
            "metric_rollup_delta_claim_token_idx",
            "metric_rollup_delta_frontier_idx",
            "metric_rollup_delta_pkey",
            "metric_rollup_delta_revision_id_key",
            "metric_rollup_delta_work_day_sequence_idx",
        ],
        "metric_rollup_delta must carry exactly its primary key, the \
         one-delta-per-revision uniqueness index and the three approved \
         MET-WP4-01 claim indexes; no speculative access path may be added \
         without query-plan evidence"
    );
    assert!(
        index_definition(&pool, "metric_rollup_delta", "metric_rollup_delta_pkey")
            .contains("(delta_id)"),
        "the primary key must be on delta_id"
    );
    let unique = index_definition(
        &pool,
        "metric_rollup_delta",
        "metric_rollup_delta_revision_id_key",
    );
    assert!(
        unique.contains("UNIQUE") && unique.contains("(revision_id)"),
        "the uniqueness index must be unique on revision_id alone: {unique}"
    );

    // The work-day position index is what makes a position unrepeatable. It
    // is partial because every non-day delta shares a NULL sequence, and an
    // ordinary unique index would then be satisfied trivially by all of them
    // while still admitting a duplicate real position.
    let sequence = index_definition(
        &pool,
        "metric_rollup_delta",
        "metric_rollup_delta_work_day_sequence_idx",
    );
    assert!(
        sequence.contains("UNIQUE")
            && sequence.contains("(work_day_sequence)")
            && sequence.contains("WHERE (work_day_sequence IS NOT NULL)"),
        "the sequence index must be partially unique on work_day_sequence: {sequence}"
    );

    let frontier = index_definition(
        &pool,
        "metric_rollup_delta",
        "metric_rollup_delta_frontier_idx",
    );
    assert!(
        frontier.contains("(work_day_sequence)") && frontier.contains("status <> 'APPLIED'"),
        "the frontier index must cover only non-applied work-day rows: {frontier}"
    );

    let token = index_definition(
        &pool,
        "metric_rollup_delta",
        "metric_rollup_delta_claim_token_idx",
    );
    assert!(
        !token.contains("UNIQUE")
            && token.contains("(claim_token)")
            && token.contains("WHERE (claim_token IS NOT NULL)"),
        "the claim-token index must be partial and non-unique, because one \
         token addresses a whole batch: {token}"
    );
}

#[test]
fn metric_rollup_delta_has_exactly_the_approved_columns() {
    let (_guard, pool) = setup_registry_db();
    #[derive(diesel::QueryableByName)]
    struct Column {
        #[diesel(sql_type = diesel::sql_types::Text)]
        column_name: String,
        #[diesel(sql_type = diesel::sql_types::Text)]
        data_type: String,
        #[diesel(sql_type = diesel::sql_types::Text)]
        is_nullable: String,
    }
    let mut connection = pool.get().expect("Failed to get DB connection");
    let columns: Vec<(String, String, String)> = sql_query(
        "SELECT column_name::text, data_type::text, is_nullable::text \
         FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'metric_rollup_delta' \
         ORDER BY ordinal_position",
    )
    .load::<Column>(&mut connection)
    .expect("Failed to read the metric_rollup_delta columns")
    .into_iter()
    .map(|column| (column.column_name, column.data_type, column.is_nullable))
    .collect();
    let observed: Vec<(&str, &str, &str)> = columns
        .iter()
        .map(|(name, data_type, nullable)| (name.as_str(), data_type.as_str(), nullable.as_str()))
        .collect();
    assert_eq!(
        observed,
        vec![
            ("delta_id", "uuid", "NO"),
            ("record_id", "uuid", "NO"),
            ("revision_id", "uuid", "NO"),
            ("delta_value", "bigint", "NO"),
            ("status", "text", "NO"),
            ("created_at", "timestamp with time zone", "NO"),
            ("applied_at", "timestamp with time zone", "YES"),
            ("work_day_sequence", "bigint", "YES"),
            ("claim_token", "uuid", "YES"),
            ("claimed_by", "text", "YES"),
            ("claimed_at", "timestamp with time zone", "YES"),
            ("lease_expires_at", "timestamp with time zone", "YES"),
        ],
        "metric_rollup_delta must carry exactly the twelve approved columns. \
         All five MET-WP4-01 additions are nullable because a PENDING \
         non-day delta legitimately carries none of them; the per-status \
         shape is enforced by the closed lifecycle CHECK, which NOT NULL \
         could not express"
    );
}

#[test]
fn no_deferred_rebuild_retry_or_projection_object_was_introduced() {
    let (_guard, pool) = setup_registry_db();

    // The four monthly serving tables are delivered by MET-WP4-03A; the
    // serving objects its benchmark rejected must not exist.
    for table in MONTH_TABLES {
        assert_eq!(
            scalar_i64(
                &pool,
                &format!(
                    "(SELECT COUNT(*) FROM pg_class \
                      WHERE relnamespace = 'public'::regnamespace \
                        AND relkind = 'r' AND relname = '{table}')"
                ),
            ),
            1,
            "MET-WP4-03A must create the derived monthly table {table}"
        );
    }
    for table in YEAR_TABLES {
        assert_eq!(
            scalar_i64(
                &pool,
                &format!(
                    "(SELECT COUNT(*) FROM pg_class \
                      WHERE relnamespace = 'public'::regnamespace \
                        AND relkind = 'r' AND relname = '{table}')"
                ),
            ),
            1,
            "MET-WP4-03C must create the derived yearly table {table}"
        );
    }
    for object in REJECTED_SERVING_OBJECTS {
        assert_eq!(
            scalar_i64(
                &pool,
                &format!(
                    "(SELECT COUNT(*) FROM pg_class \
                      WHERE relnamespace = 'public'::regnamespace \
                        AND relname = '{object}')"
                ),
            ),
            0,
            "the rejected serving object {object} must not exist"
        );
    }

    // No retry/backoff/rebuild-generation column was smuggled in.
    for column in DEFERRED_CLAIM_COLUMNS {
        assert_eq!(
            scalar_i64(
                &pool,
                &format!(
                    "(SELECT COUNT(*) FROM information_schema.columns \
                      WHERE table_schema = 'public' \
                        AND table_name = 'metric_rollup_delta' \
                        AND column_name = '{column}')"
                ),
            ),
            0,
            "MET-WP4-01 must not add the deferred retry/rebuild column {column}"
        );
    }

    // The closed vocabulary is carried by a CHECK, not by a PostgreSQL enum:
    // an enum type would make a later vocabulary change a type migration
    // across every dependent object. `typtype = 'e'` restricts the count to
    // enums, because PostgreSQL always creates an implicit composite type
    // named after the table itself.
    assert_eq!(
        scalar_i64(
            &pool,
            "(SELECT COUNT(*) FROM pg_type \
              WHERE typnamespace = 'public'::regnamespace \
                AND typtype = 'e' \
                AND typname LIKE 'metric_rollup%')",
        ),
        0,
        "MOM-1 must create no rollup enum type"
    );

    // Exactly one trigger exists on the delta table, and it allocates the
    // work-day position and nothing else. No trigger or stored procedure
    // moves a delta between statuses: every transition is an explicit,
    // authorized statement in the coordinator's own transaction.
    let triggers = trigger_names(&pool, "metric_rollup_delta");
    assert_eq!(
        triggers,
        vec!["metric_rollup_delta_assign_work_day_sequence".to_string()],
        "metric_rollup_delta must carry exactly the work-day allocation trigger"
    );
    for table in [
        "metric_rollup_work_day",
        "metric_rollup_work_day_state",
        "metric_rollup_work_month",
        "metric_rollup_work_country_month",
        "metric_rollup_work_institution_month",
        "metric_rollup_work_month_ambiguity",
        "metric_rollup_work_country_year",
        "metric_rollup_work_institution_year",
        "metric_rollup_month_rebuild_run",
    ] {
        assert_eq!(
            trigger_names(&pool, table),
            Vec::<String>::new(),
            "{table} must carry no trigger: its timestamps and values are \
             written explicitly by the completion transaction"
        );
    }

    // MET-WP4-03A-OPS-03 adds exactly one coordination table, for
    // caller-driven runs, and no other rollup table, queue, lease or flag.
    let mut connection = pool.get().expect("Failed to get DB connection");
    #[derive(diesel::QueryableByName)]
    struct RelationName {
        #[diesel(sql_type = diesel::sql_types::Text)]
        relname: String,
    }
    let tables: Vec<String> = sql_query(
        "SELECT relname::text AS relname FROM pg_class \
         WHERE relnamespace = 'public'::regnamespace AND relkind IN ('r', 'p', 'v', 'm') \
           AND relname LIKE 'metric_rollup%' ORDER BY relname",
    )
    .load::<RelationName>(&mut connection)
    .expect("Failed to list the rollup relations")
    .into_iter()
    .map(|row| row.relname)
    .collect();
    assert_eq!(
        tables,
        [
            "metric_rollup_delta",
            "metric_rollup_month_rebuild_run",
            "metric_rollup_work_country_month",
            "metric_rollup_work_country_year",
            "metric_rollup_work_day",
            "metric_rollup_work_day_state",
            "metric_rollup_work_institution_month",
            "metric_rollup_work_institution_year",
            "metric_rollup_work_month",
            "metric_rollup_work_month_ambiguity",
        ],
        "the rollup relations are exactly the approved tables"
    );
}

#[test]
fn reverting_through_the_rollup_delta_migration_removes_it_and_reapplication_restores_it() {
    let (_guard, _pool) = setup_registry_db();
    let database_url = test_db_url();
    let mut connection =
        PgConnection::establish(&database_url).expect("Failed to connect to the test database");

    let count_objects = |connection: &mut PgConnection, query: &str| -> i64 {
        diesel::select(diesel::dsl::sql::<diesel::sql_types::BigInt>(query))
            .get_result(connection)
            .expect("Failed to count schema objects")
    };

    assert_eq!(
        count_objects(
            &mut connection,
            "(SELECT COUNT(*) FROM pg_class \
              WHERE relnamespace = 'public'::regnamespace \
                AND relname = 'metric_rollup_delta')",
        ),
        1,
        "the rollup-delta table must exist before reverting"
    );

    revert_through_rollup_delta_migration(&mut connection);

    assert_eq!(
        count_objects(
            &mut connection,
            "(SELECT COUNT(*) FROM pg_class \
              WHERE relnamespace = 'public'::regnamespace \
                AND relname = 'metric_rollup_delta')",
        ),
        0,
        "the downgrade must drop the MET-WP1-07 table"
    );

    // Every predecessor Metrics slice survives, including the MET-WP1-04
    // record/revision schema this table references and the supporting
    // same-record unique key the composite foreign key depends on.
    assert_eq!(
        count_objects(
            &mut connection,
            "(SELECT COUNT(*) FROM pg_class \
              WHERE relnamespace = 'public'::regnamespace \
                AND relname IN ('metric_platform', 'metric_measure', \
                                'metric_platform_measure', 'metric_source', \
                                'metric_source_account', 'metric_source_checkpoint', \
                                'metric_import', 'metric_import_error', \
                                'metric_record', 'metric_record_revision', \
                                'metric_record_provenance', 'metric_coverage', \
                                'metric_publisher_platform_approval'))",
        ),
        13,
        "the downgrade must leave the MET-WP1-01..06 schema in place"
    );
    assert_eq!(
        count_objects(
            &mut connection,
            "(SELECT COUNT(*) FROM pg_constraint \
              WHERE conname = 'metric_record_revision_record_id_record_revision_id_key')",
        ),
        1,
        "the downgrade must not drop the MET-WP1-04 supporting unique key"
    );
    assert_eq!(
        count_objects(
            &mut connection,
            "(SELECT COUNT(*) FROM pg_class \
              WHERE relnamespace = 'public'::regnamespace \
                AND relname IN ('work', 'publication', 'institution', 'publisher'))",
        ),
        4,
        "the downgrade must not touch the bibliographic schema"
    );
    assert_eq!(
        count_objects(
            &mut connection,
            "(SELECT COUNT(*) FROM metric_measure WHERE code IN ('title_sessions', 'net_units'))",
        ),
        2,
        "the downgrade must leave the MET-WP1-01 measure seeds in place"
    );

    // Reapplication recreates the empty table with exactly its two indexes.
    connection
        .run_pending_migrations(MIGRATIONS)
        .expect("Failed to reapply migrations from the rollup-delta migration onward");
    assert_eq!(
        count_objects(
            &mut connection,
            "(SELECT COUNT(*) FROM metric_rollup_delta)"
        ),
        0,
        "reapplication must seed no rollup-delta row"
    );
    assert_eq!(
        count_objects(
            &mut connection,
            "(SELECT COUNT(*) FROM pg_indexes \
              WHERE schemaname = 'public' AND tablename = 'metric_rollup_delta')",
        ),
        5,
        "reapplication must restore exactly the five required indexes"
    );
    assert_eq!(
        count_objects(
            &mut connection,
            "(SELECT COUNT(*) FROM pg_constraint \
              WHERE conname = 'metric_rollup_delta_record_id_revision_id_fkey')",
        ),
        1,
        "reapplication must restore the composite foreign key"
    );
}

// ===========================================================================
// MET-WP4-01: work-day ordering, claim/lease protocol, application, watermark
// ===========================================================================

/// The Diesel migration version of `thoth-api/migrations/20260913_v1.9.0`.
const MET_WP4_01_MIGRATION_VERSION: &str = "20260913";

/// The authenticated machine principal these tests act as.
const CLAIMANT: &str = "metrics-ingest-service-1";
/// A different authenticated machine principal.
const OTHER_CLAIMANT: &str = "metrics-ingest-service-2";

/// One calendar day inside the fixture window.
pub(crate) const DAY_ONE: (i32, u32, u32) = (2026, 3, 1);
/// The next calendar day.
pub(crate) const DAY_TWO: (i32, u32, u32) = (2026, 3, 2);

pub(crate) fn day(parts: (i32, u32, u32)) -> NaiveDate {
    NaiveDate::from_ymd_opt(parts.0, parts.1, parts.2).expect("a valid fixture date")
}

/// The optional dimensions of one canonical work-day record.
#[derive(Clone, Copy, Default)]
pub(crate) struct DayDimensions {
    pub(crate) publication: bool,
    pub(crate) country_code: Option<&'static str>,
    pub(crate) institution: bool,
}

/// Revert migrations until the `MET-WP4-01` rollup-application migration
/// itself has been reverted.
///
/// The same durable pattern as [`revert_through_rollup_delta_migration`]: a
/// bare `revert_last_migration` would only mean "the rollup-application
/// migration" while it happens to be the newest applied one.
fn revert_through_rollup_application_migration(
    connection: &mut PgConnection,
) -> Result<(), String> {
    loop {
        let reverted = connection
            .revert_last_migration(MIGRATIONS)
            .map_err(|error| error.to_string())?;
        if reverted.to_string() == MET_WP4_01_MIGRATION_VERSION {
            return Ok(());
        }
    }
}

/// The non-internal trigger names on one table, in name order.
fn trigger_names(pool: &PgPool, table: &str) -> Vec<String> {
    #[derive(diesel::QueryableByName)]
    struct Row {
        #[diesel(sql_type = diesel::sql_types::Text)]
        tgname: String,
    }
    let mut connection = pool.get().expect("Failed to get DB connection");
    sql_query(format!(
        "SELECT t.tgname::text AS tgname FROM pg_trigger t \
         JOIN pg_class c ON c.oid = t.tgrelid \
         WHERE NOT t.tgisinternal AND c.relname = '{table}' \
         ORDER BY t.tgname"
    ))
    .load::<Row>(&mut connection)
    .expect("Failed to read triggers")
    .into_iter()
    .map(|row| row.tgname)
    .collect()
}

/// Insert one canonical one-day `DAY` record over the shared fixture
/// entities.
///
/// The record/revision helpers this module already consumes create
/// `MONTH`-grain records, and they belong to other modules' test budgets, so
/// the work-day shape is written here through raw SQL instead of by widening
/// a helper this task does not own.
fn insert_day_record(
    pool: &PgPool,
    fixture: &RecordFixture,
    identity_hash: &str,
    on: NaiveDate,
    dimensions: DayDimensions,
) -> Uuid {
    let record_id = Uuid::new_v4();
    let mut connection = pool.get().expect("Failed to get DB connection");
    sql_query(
        "INSERT INTO metric_record \
             (record_id, identity_hash, work_id, publication_id, platform_id, measure_id, \
              period_start, period_end, reporting_grain, country_code, institution_id, \
              winning_source_account_id) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $7 + 1, 'DAY', $8, $9, $10)",
    )
    .bind::<diesel::sql_types::Uuid, _>(record_id)
    .bind::<diesel::sql_types::Text, _>(identity_hash)
    .bind::<diesel::sql_types::Uuid, _>(fixture.work_id)
    .bind::<diesel::sql_types::Nullable<diesel::sql_types::Uuid>, _>(
        dimensions.publication.then_some(fixture.publication_id),
    )
    .bind::<diesel::sql_types::Uuid, _>(fixture.platform_id)
    .bind::<diesel::sql_types::Uuid, _>(fixture.measure_id)
    .bind::<diesel::sql_types::Date, _>(on)
    .bind::<diesel::sql_types::Nullable<diesel::sql_types::Text>, _>(dimensions.country_code)
    .bind::<diesel::sql_types::Nullable<diesel::sql_types::Uuid>, _>(
        dimensions.institution.then_some(fixture.institution_id),
    )
    .bind::<diesel::sql_types::Uuid, _>(fixture.source_account_id)
    .execute(&mut connection)
    .expect("Failed to insert the fixture work-day record");
    record_id
}

/// Insert one canonical revision, supersede its predecessor and point the
/// record's `current_revision_id` at it, so a rebuild can be derived from
/// current canonical state alone.
///
/// Superseding first is what the merged ingestion coordinator does inside its
/// own transaction, and it is required here too: MET-WP1-04 enforces at most
/// one `CURRENT` revision per record.
fn insert_current_revision(
    pool: &PgPool,
    fixture: &RecordFixture,
    record_id: Uuid,
    revision_number: i32,
    value: i64,
) -> Uuid {
    exec(
        pool,
        &format!(
            "UPDATE metric_record_revision SET status = 'SUPERSEDED' \
             WHERE record_id = '{record_id}' AND status = 'CURRENT'"
        ),
    );
    let revision_id = Uuid::new_v4();
    insert_revision_row(
        pool,
        Some(revision_id),
        record_id,
        revision_number,
        fixture.import_id,
        value,
        &format!("content-{record_id}-{revision_number}"),
        "CURRENT",
        None,
    )
    .expect("Failed to insert the fixture revision row");
    let mut connection = pool.get().expect("Failed to get DB connection");
    sql_query("UPDATE metric_record SET current_revision_id = $1 WHERE record_id = $2")
        .bind::<diesel::sql_types::Uuid, _>(revision_id)
        .bind::<diesel::sql_types::Uuid, _>(record_id)
        .execute(&mut connection)
        .expect("Failed to point the record at its current revision");
    revision_id
}

/// One canonical one-day `DAY` record with one current revision.
fn day_record_revision(
    pool: &PgPool,
    identity_hash: &str,
    on: (i32, u32, u32),
) -> (RecordFixture, Uuid, Uuid) {
    let (fixture, _month_record_id) = fixture_record(pool, &format!("{identity_hash}-month"));
    let record_id = insert_day_record(
        pool,
        &fixture,
        identity_hash,
        day(on),
        DayDimensions::default(),
    );
    let revision_id = insert_current_revision(pool, &fixture, record_id, 1, 100);
    (fixture, record_id, revision_id)
}

/// Commit one `PENDING` work-day delta of `value` over the shared fixture,
/// and return its canonical record id.
pub(crate) fn commit_work_day_delta(
    pool: &PgPool,
    fixture: &RecordFixture,
    identity_hash: &str,
    on: (i32, u32, u32),
    dimensions: DayDimensions,
    value: i64,
) -> Uuid {
    let record_id = insert_day_record(pool, fixture, identity_hash, day(on), dimensions);
    let revision_id = insert_current_revision(pool, fixture, record_id, 1, value);
    insert_delta_row(pool, None, record_id, revision_id, value, "PENDING")
        .expect("Failed to insert the fixture work-day delta");
    record_id
}

/// Commit one further revision of an existing record, with its signed
/// difference delta, exactly as canonical ingestion would.
fn commit_revision_delta(
    pool: &PgPool,
    fixture: &RecordFixture,
    record_id: Uuid,
    revision_number: i32,
    new_value: i64,
    previous_value: i64,
) {
    let revision_id = insert_current_revision(pool, fixture, record_id, revision_number, new_value);
    insert_delta_row(
        pool,
        None,
        record_id,
        revision_id,
        new_value - previous_value,
        "PENDING",
    )
    .expect("Failed to insert the fixture revision delta");
}

/// The singleton progress row.
pub(crate) fn state(pool: &PgPool) -> MetricRollupWorkDayState {
    let mut connection = pool.get().expect("Failed to get DB connection");
    metric_rollup_work_day_state::table
        .first(&mut connection)
        .expect("Failed to load the rollup progress state")
}

/// Every projection row, in a deterministic order.
pub(crate) fn projection(pool: &PgPool) -> Vec<MetricRollupWorkDay> {
    let mut connection = pool.get().expect("Failed to get DB connection");
    let mut rows: Vec<MetricRollupWorkDay> = metric_rollup_work_day::table
        .load(&mut connection)
        .expect("Failed to load the work-day projection");
    rows.sort_by_key(|row| (row.day, row.value, row.watermark));
    rows
}

/// Every delta, ordered by work-day position with non-day deltas last.
pub(crate) fn deltas(pool: &PgPool) -> Vec<MetricRollupDelta> {
    let mut connection = pool.get().expect("Failed to get DB connection");
    let mut rows: Vec<MetricRollupDelta> = metric_rollup_delta::table
        .load(&mut connection)
        .expect("Failed to load the rollup deltas");
    rows.sort_by_key(|row| (row.work_day_sequence.unwrap_or(i64::MAX), row.delta_id));
    rows
}

/// Run a statement that is expected to succeed.
pub(crate) fn exec(pool: &PgPool, statement: &str) {
    let mut connection = pool.get().expect("Failed to get DB connection");
    sql_query(statement)
        .execute(&mut connection)
        .unwrap_or_else(|error| panic!("statement failed: {statement}: {error:?}"));
}

/// Age one batch's lease so the expiry predicate treats it as expired.
///
/// The alternative would be waiting 900 seconds. This writes the same durable
/// column the protocol reads, so the real expiry predicate is exercised
/// rather than simulated.
fn expire_lease(pool: &PgPool, claim_token: Uuid) {
    exec(
        pool,
        &format!(
            "UPDATE metric_rollup_delta \
             SET lease_expires_at = transaction_timestamp() - interval '1 second' \
             WHERE claim_token = '{claim_token}'"
        ),
    );
}

/// A trigger that raises, so the statement it guards fails.
///
/// Dropped on scope exit, so an injected failure cannot leak into another
/// test even when the assertion in between panics.
struct FailingTrigger {
    pool: Arc<PgPool>,
    name: String,
    table: String,
}

impl FailingTrigger {
    fn install(
        pool: &Arc<PgPool>,
        timing_and_event: &str,
        table: &str,
        when: Option<&str>,
    ) -> Self {
        let name = format!("thoth_wp4_test_{}", Uuid::new_v4().simple());
        exec(
            pool,
            &format!(
                "CREATE FUNCTION {name}() RETURNS trigger LANGUAGE plpgsql AS \
                 $$ BEGIN RAISE EXCEPTION 'thoth test failure injection'; RETURN NULL; END $$"
            ),
        );
        let when = when.map(|w| format!(" WHEN ({w})")).unwrap_or_default();
        exec(
            pool,
            &format!(
                "CREATE TRIGGER {name} {timing_and_event} ON {table} \
                 FOR EACH ROW{when} EXECUTE FUNCTION {name}()"
            ),
        );
        FailingTrigger {
            pool: Arc::clone(pool),
            name,
            table: table.to_string(),
        }
    }
}

impl Drop for FailingTrigger {
    fn drop(&mut self) {
        let Ok(mut connection) = self.pool.get() else {
            return;
        };
        let _ = sql_query(format!(
            "DROP TRIGGER IF EXISTS {} ON {}",
            self.name, self.table
        ))
        .execute(&mut connection);
        let _ =
            sql_query(format!("DROP FUNCTION IF EXISTS {}()", self.name)).execute(&mut connection);
    }
}

/// Run two closures at the same time, released together by a barrier.
fn run_concurrently<F1, F2, R1, R2>(first: F1, second: F2) -> (R1, R2)
where
    F1: FnOnce() -> R1 + Send + 'static,
    F2: FnOnce() -> R2 + Send + 'static,
    R1: Send + 'static,
    R2: Send + 'static,
{
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let barrier_one = Arc::clone(&barrier);
    let one: JoinHandle<R1> = thread::spawn(move || {
        barrier_one.wait();
        first()
    });
    let two: JoinHandle<R2> = thread::spawn(move || {
        barrier.wait();
        second()
    });
    (one.join().unwrap(), two.join().unwrap())
}

/// The message of a rejected rollup operation.
fn rejection(error: &ThothError) -> String {
    match error {
        ThothError::DatabaseConstraintError(message) => message.to_string(),
        other => panic!("expected a bounded rollup rejection, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Work-day progress ordering
// ---------------------------------------------------------------------------

#[test]
fn only_valid_one_day_deltas_join_the_work_day_ordering() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, month_record_id) = fixture_record(&pool, "identity-month");
    let month_revision_id = insert_current_revision(&pool, &fixture, month_record_id, 1, 5);

    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );
    // A MONTH-grain delta is durable and PENDING, but outside the MOM-1
    // work-day stream: it gets no position and must never be able to hold up
    // the work-day frontier.
    insert_delta_row(
        &pool,
        None,
        month_record_id,
        month_revision_id,
        5,
        "PENDING",
    )
    .expect("a non-day delta must still be accepted");
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-2",
        DAY_TWO,
        DayDimensions::default(),
        20,
    );

    let rows = deltas(&pool);
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows.iter()
            .map(|row| row.work_day_sequence)
            .collect::<Vec<_>>(),
        vec![Some(1), Some(2), None],
        "positions are contiguous from 1 across work-day deltas only"
    );
    assert_eq!(state(&pool).next_sequence, 3);

    // The frontier claim reaches both work-day deltas: the interleaved
    // non-day delta is not a hole in the ordering, because it was never in it.
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 10).expect("claim");
    assert_eq!(
        claims
            .iter()
            .map(|claim| claim.work_day_sequence)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
}

#[test]
fn a_rolled_back_delta_insertion_leaves_no_gap_in_the_ordering() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );
    assert_eq!(state(&pool).next_sequence, 2);

    // A PostgreSQL sequence would have burned a position here and left a
    // permanent hole the contiguous frontier could never close. The counter
    // row is updated inside the caller's own transaction, so the rollback
    // takes the allocation with it.
    let record_id = insert_day_record(
        &pool,
        &fixture,
        "identity-day-doomed",
        day(DAY_TWO),
        DayDimensions::default(),
    );
    let revision_id = insert_current_revision(&pool, &fixture, record_id, 1, 7);
    let mut connection = pool.get().expect("Failed to get DB connection");
    let outcome: Result<(), DieselError> = connection.transaction(|connection| {
        sql_query(
            "INSERT INTO metric_rollup_delta (record_id, revision_id, delta_value, status) \
             VALUES ($1, $2, 7, 'PENDING')",
        )
        .bind::<diesel::sql_types::Uuid, _>(record_id)
        .bind::<diesel::sql_types::Uuid, _>(revision_id)
        .execute(connection)?;
        Err(DieselError::RollbackTransaction)
    });
    assert!(matches!(outcome, Err(DieselError::RollbackTransaction)));
    drop(connection);

    assert_eq!(
        state(&pool).next_sequence,
        2,
        "a rolled-back ingestion must roll back its allocation too"
    );
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-2",
        DAY_TWO,
        DayDimensions::default(),
        20,
    );
    assert_eq!(
        deltas(&pool)
            .iter()
            .filter_map(|row| row.work_day_sequence)
            .collect::<Vec<_>>(),
        vec![1, 2],
        "committed positions stay contiguous from 1"
    );
}

#[test]
fn a_caller_supplied_work_day_sequence_is_refused() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, record_id, revision_id) = day_record_revision(&pool, "identity-a", DAY_ONE);

    let mut connection = pool.get().expect("Failed to get DB connection");
    let result = sql_query(
        "INSERT INTO metric_rollup_delta \
             (record_id, revision_id, delta_value, status, work_day_sequence) \
         VALUES ($1, $2, 10, 'PENDING', 99)",
    )
    .bind::<diesel::sql_types::Uuid, _>(record_id)
    .bind::<diesel::sql_types::Uuid, _>(revision_id)
    .execute(&mut connection);
    assert!(
        result.is_err(),
        "a writer must not be able to choose its own position in the ordering \
         the exactly-once frontier depends on, got {result:?}"
    );
    assert_eq!(state(&pool).next_sequence, 1, "and no position is burned");
}

#[test]
fn concurrent_first_insertions_receive_distinct_contiguous_positions() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    let first = insert_day_record(
        &pool,
        &fixture,
        "identity-day-1",
        day(DAY_ONE),
        DayDimensions::default(),
    );
    let first_revision = insert_current_revision(&pool, &fixture, first, 1, 10);
    let second = insert_day_record(
        &pool,
        &fixture,
        "identity-day-2",
        day(DAY_TWO),
        DayDimensions::default(),
    );
    let second_revision = insert_current_revision(&pool, &fixture, second, 1, 20);

    let one = Arc::clone(&pool);
    let two = Arc::clone(&pool);
    let (a, b) = run_concurrently(
        move || insert_delta_row(&one, None, first, first_revision, 10, "PENDING"),
        move || insert_delta_row(&two, None, second, second_revision, 20, "PENDING"),
    );
    a.expect("the first concurrent delta must commit");
    b.expect("the second concurrent delta must commit");

    let mut positions: Vec<i64> = deltas(&pool)
        .iter()
        .filter_map(|row| row.work_day_sequence)
        .collect();
    positions.sort_unstable();
    assert_eq!(
        positions,
        vec![1, 2],
        "two concurrent allocations must take distinct contiguous positions"
    );
    assert_eq!(state(&pool).next_sequence, 3);
}

// ---------------------------------------------------------------------------
// Claim protocol
// ---------------------------------------------------------------------------

#[test]
fn a_fresh_claim_takes_the_contiguous_run_from_the_frontier() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    for index in 0..4 {
        commit_work_day_delta(
            &pool,
            &fixture,
            &format!("identity-day-{index}"),
            DAY_ONE,
            DayDimensions::default(),
            10,
        );
    }

    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 3).expect("claim");
    assert_eq!(
        claims
            .iter()
            .map(|claim| claim.work_day_sequence)
            .collect::<Vec<_>>(),
        vec![1, 2, 3],
        "a claim starts at applied_through_sequence + 1 and is contiguous"
    );
    // One token and one lease identify the whole batch.
    let token = claims[0].claim_token;
    assert!(claims.iter().all(|claim| claim.claim_token == token));
    let lease = claims[0].lease_expires_at;
    assert!(claims.iter().all(|claim| claim.lease_expires_at == lease));

    let rows = deltas(&pool);
    assert_eq!(
        rows.iter()
            .map(|row| row.status.as_str())
            .collect::<Vec<_>>(),
        vec!["CLAIMED", "CLAIMED", "CLAIMED", "PENDING"]
    );
    assert!(rows[..3]
        .iter()
        .all(|row| row.claimed_by.as_deref() == Some(CLAIMANT)));
    assert_eq!(
        state(&pool).applied_through_sequence,
        0,
        "claiming alone must not move the durable watermark"
    );
}

#[test]
fn a_claim_limit_outside_the_approved_bounds_is_rejected_and_claims_nothing() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );

    for limit in [i32::MIN, -1, 0, METRIC_ROLLUP_CLAIM_MAX_BATCH + 1, i32::MAX] {
        let error = claim_metric_rollup_deltas(&pool, CLAIMANT, limit)
            .expect_err("an out-of-range limit must be rejected, not clamped");
        assert_eq!(
            rejection(&error),
            "A rollup delta claim limit must be between 1 and 50 inclusive."
        );
    }
    assert_eq!(
        deltas(&pool)[0].status,
        "PENDING",
        "a rejected limit must perform no database work at all"
    );

    // The bounds themselves are inclusive.
    assert_eq!(
        claim_metric_rollup_deltas(&pool, CLAIMANT, 1)
            .expect("limit 1 is accepted")
            .len(),
        1
    );
}

#[test]
fn two_concurrent_workers_never_hold_the_same_frontier_work() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    for index in 0..4 {
        commit_work_day_delta(
            &pool,
            &fixture,
            &format!("identity-day-{index}"),
            DAY_ONE,
            DayDimensions::default(),
            10,
        );
    }

    let one = Arc::clone(&pool);
    let two = Arc::clone(&pool);
    let (first, second) = run_concurrently(
        move || claim_metric_rollup_deltas(&one, CLAIMANT, 2),
        move || claim_metric_rollup_deltas(&two, OTHER_CLAIMANT, 2),
    );
    let first = first.expect("the first claim must succeed");
    let second = second.expect("the second claim must succeed");

    // Exactly one worker holds the frontier; the other correctly learns there
    // is nothing it may take. An empty result is the right answer, not an
    // error, and specifically not "skip ahead to sequence 3".
    let (held, empty) = if first.is_empty() {
        (second, first)
    } else {
        (first, second)
    };
    assert!(
        empty.is_empty(),
        "two workers must not both hold frontier work: {held:?} and {empty:?}"
    );
    assert_eq!(
        held.iter()
            .map(|claim| claim.work_day_sequence)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
    let rows = deltas(&pool);
    assert_eq!(
        rows.iter()
            .map(|row| row.status.as_str())
            .collect::<Vec<_>>(),
        vec!["CLAIMED", "CLAIMED", "PENDING", "PENDING"],
        "no delta beyond the held run may be claimed"
    );
}

#[test]
fn an_unexpired_frontier_claim_is_never_skipped() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    for index in 0..3 {
        commit_work_day_delta(
            &pool,
            &fixture,
            &format!("identity-day-{index}"),
            DAY_ONE,
            DayDimensions::default(),
            10,
        );
    }
    let held = claim_metric_rollup_deltas(&pool, CLAIMANT, 1).expect("claim");
    assert_eq!(held[0].work_day_sequence, 1);

    // Sequences 2 and 3 are PENDING and would be claimable in any
    // skip-locked queue. They are not claimable here: applying a difference
    // out of order would leave the projection wrong until 1 caught up, and
    // the contiguous watermark could not describe the result.
    let blocked = claim_metric_rollup_deltas(&pool, OTHER_CLAIMANT, 50).expect("claim");
    assert!(
        blocked.is_empty(),
        "a live claim at the frontier must block later work, got {blocked:?}"
    );
    assert_eq!(
        deltas(&pool)
            .iter()
            .map(|row| row.status.as_str())
            .collect::<Vec<_>>(),
        vec!["CLAIMED", "PENDING", "PENDING"]
    );
}

#[test]
fn an_expired_frontier_claim_is_reclaimable_with_a_fresh_token() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    for index in 0..2 {
        commit_work_day_delta(
            &pool,
            &fixture,
            &format!("identity-day-{index}"),
            DAY_ONE,
            DayDimensions::default(),
            10,
        );
    }
    let abandoned = claim_metric_rollup_deltas(&pool, CLAIMANT, 1).expect("claim");
    let stale_token = abandoned[0].claim_token;
    // A worker that crashed holding the frontier: the lease is what makes
    // that recoverable without an operator.
    expire_lease(&pool, stale_token);

    let reclaimed = claim_metric_rollup_deltas(&pool, OTHER_CLAIMANT, 2).expect("claim");
    assert_eq!(
        reclaimed
            .iter()
            .map(|claim| claim.work_day_sequence)
            .collect::<Vec<_>>(),
        vec![1, 2],
        "the expired frontier row is reclaimed, together with the run behind it"
    );
    assert_ne!(
        reclaimed[0].claim_token, stale_token,
        "a reclaim must issue a fresh token"
    );
    let rows = deltas(&pool);
    assert!(rows
        .iter()
        .all(|row| row.claimed_by.as_deref() == Some(OTHER_CLAIMANT)));
}

// ---------------------------------------------------------------------------
// Token rejection
// ---------------------------------------------------------------------------

#[test]
fn a_stale_token_cannot_complete_after_a_reclaim() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );

    let abandoned = claim_metric_rollup_deltas(&pool, CLAIMANT, 1).expect("claim");
    let stale_token = abandoned[0].claim_token;
    expire_lease(&pool, stale_token);
    let reclaimed = claim_metric_rollup_deltas(&pool, OTHER_CLAIMANT, 1).expect("claim");

    let error = complete_metric_rollup_deltas(&pool, CLAIMANT, stale_token)
        .expect_err("a superseded token must not apply anything");
    assert!(
        rejection(&error).starts_with("This rollup claim token names no claimed delta."),
        "unexpected rejection: {error:?}"
    );
    assert!(projection(&pool).is_empty(), "and it must write nothing");
    assert_eq!(state(&pool).applied_through_sequence, 0);

    // The live claimant is unaffected and still completes normally.
    let watermark = complete_metric_rollup_deltas(&pool, OTHER_CLAIMANT, reclaimed[0].claim_token)
        .expect("the live claim completes");
    assert_eq!(watermark.applied_through_sequence, 1);
}

#[test]
fn a_foreign_claimant_cannot_complete_another_workers_batch() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 1).expect("claim");

    // Holding the role is not holding the claim: `claimed_by` is derived from
    // the authenticated principal, so a second ingest-service identity that
    // somehow learned the token still cannot apply it.
    let error = complete_metric_rollup_deltas(&pool, OTHER_CLAIMANT, claims[0].claim_token)
        .expect_err("a foreign claimant must be rejected");
    assert_eq!(
        rejection(&error),
        "This rollup claim token belongs to a different claimant."
    );
    assert!(projection(&pool).is_empty());
    assert_eq!(state(&pool).applied_through_sequence, 0);
    assert_eq!(deltas(&pool)[0].status, "CLAIMED");
}

#[test]
fn an_unknown_token_and_an_expired_lease_both_fail_without_mutation() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );

    let error = complete_metric_rollup_deltas(&pool, CLAIMANT, Uuid::new_v4())
        .expect_err("a token that was never issued must be rejected");
    assert!(rejection(&error).starts_with("This rollup claim token names no claimed delta."));

    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 1).expect("claim");
    expire_lease(&pool, claims[0].claim_token);
    let error = complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token)
        .expect_err("an expired lease must be rejected");
    assert!(
        rejection(&error).starts_with("This rollup claim lease has expired."),
        "unexpected rejection: {error:?}"
    );
    assert!(projection(&pool).is_empty());
    assert_eq!(state(&pool).applied_through_sequence, 0);
}

// ---------------------------------------------------------------------------
// Application
// ---------------------------------------------------------------------------

#[test]
fn a_whole_batch_completion_applies_every_delta_and_advances_the_watermark() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-2",
        DAY_TWO,
        DayDimensions::default(),
        20,
    );
    let before = state(&pool);

    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 50).expect("claim");
    let watermark =
        complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token).expect("completion");

    assert_eq!(watermark.applied_through_sequence, 2);
    assert!(watermark.watermark_at >= before.watermark_at);
    let rows = projection(&pool);
    assert_eq!(
        rows.iter()
            .map(|row| (row.day, row.value, row.watermark))
            .collect::<Vec<_>>(),
        vec![(day(DAY_ONE), 10, 1), (day(DAY_TWO), 20, 2)]
    );
    // Terminal rows keep their claim evidence and close only the lease.
    let deltas = deltas(&pool);
    assert!(deltas.iter().all(|row| row.status == "APPLIED"
        && row.applied_at.is_some()
        && row.lease_expires_at.is_none()
        && row.claim_token == Some(claims[0].claim_token)
        && row.claimed_by.as_deref() == Some(CLAIMANT)
        && row.claimed_at.is_some()));
    assert_eq!(state(&pool).applied_through_sequence, 2);
}

#[test]
fn a_first_arrival_and_its_later_revisions_net_out_in_one_projection_row() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    let record_id = commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        100,
    );
    // A source corrects the figure upwards, then downwards. The second
    // correction is a negative delta, which is exactly why the projection
    // value has no non-negative rule.
    commit_revision_delta(&pool, &fixture, record_id, 2, 130, 100);
    commit_revision_delta(&pool, &fixture, record_id, 3, 70, 130);

    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 50).expect("claim");
    assert_eq!(claims.len(), 3);
    complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token).expect("completion");

    let rows = projection(&pool);
    assert_eq!(rows.len(), 1, "every delta targets one logical aggregate");
    assert_eq!(
        rows[0].value, 70,
        "100 + 30 - 60 is the current canonical value"
    );
    assert_eq!(
        rows[0].watermark, 3,
        "the row records the latest position that changed it"
    );
}

#[test]
fn absent_optional_dimensions_share_one_logical_aggregate_row() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    // Two canonical records on the same day with no publication, no country
    // and no institution. Ordinary SQL uniqueness treats each NULL as
    // distinct, so without NULLS NOT DISTINCT these would silently become two
    // projection rows and split the total.
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-a",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-b",
        DAY_ONE,
        DayDimensions::default(),
        5,
    );
    // A country-scoped record on the same day is a genuinely different
    // aggregate and must not be merged into it.
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-c",
        DAY_ONE,
        DayDimensions {
            country_code: Some("GB"),
            ..DayDimensions::default()
        },
        7,
    );

    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 50).expect("claim");
    complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token).expect("completion");

    let rows = projection(&pool);
    assert_eq!(rows.len(), 2, "exactly two logical aggregates: {rows:?}");
    let unscoped = rows
        .iter()
        .find(|row| row.country_code.is_none())
        .expect("the unscoped aggregate");
    assert_eq!(
        unscoped.value, 15,
        "both absent-dimension deltas landed on one row"
    );
    let scoped = rows
        .iter()
        .find(|row| row.country_code.as_deref() == Some("GB"))
        .expect("the country aggregate");
    assert_eq!(scoped.value, 7);
}

#[test]
fn signed_i64_overflow_and_underflow_fail_closed_and_change_nothing() {
    for (extreme, nudge) in [(i64::MAX, 1_i64), (i64::MIN, -1_i64)] {
        let (_guard, pool) = setup_registry_db();
        let (fixture, _record_id) = fixture_record(&pool, "identity-base");
        let record_id = commit_work_day_delta(
            &pool,
            &fixture,
            "identity-day-1",
            DAY_ONE,
            DayDimensions::default(),
            extreme,
        );
        let first = claim_metric_rollup_deltas(&pool, CLAIMANT, 1).expect("claim");
        complete_metric_rollup_deltas(&pool, CLAIMANT, first[0].claim_token).expect("completion");
        assert_eq!(projection(&pool)[0].value, extreme);

        // One more unit in the same direction cannot be represented. It must
        // abort the whole batch rather than wrap into the opposite sign.
        commit_revision_delta(&pool, &fixture, record_id, 2, 0, -nudge);
        let second = claim_metric_rollup_deltas(&pool, CLAIMANT, 1).expect("claim");
        let error = complete_metric_rollup_deltas(&pool, CLAIMANT, second[0].claim_token)
            .expect_err("an overflowing application must fail closed");
        assert!(
            rejection(&error).starts_with("Applying this rollup delta would overflow"),
            "unexpected rejection: {error:?}"
        );

        assert_eq!(
            projection(&pool)[0].value,
            extreme,
            "the projected total must be unchanged"
        );
        assert_eq!(
            state(&pool).applied_through_sequence,
            1,
            "and the frontier must stay blocked at the last safe position"
        );
        assert_eq!(
            deltas(&pool)[1].status,
            "CLAIMED",
            "the poison delta is not applied"
        );
    }
}

// ---------------------------------------------------------------------------
// Failure atomicity
// ---------------------------------------------------------------------------

#[test]
fn a_projection_failure_rolls_back_the_whole_batch() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-2",
        DAY_TWO,
        DayDimensions::default(),
        20,
    );
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 50).expect("claim");

    {
        let _injected =
            FailingTrigger::install(&pool, "BEFORE INSERT", "metric_rollup_work_day", None);
        complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token)
            .expect_err("a failing projection write must fail the completion");
    }

    assert!(
        projection(&pool).is_empty(),
        "no projection row may survive a rolled-back batch"
    );
    assert_eq!(
        state(&pool).applied_through_sequence,
        0,
        "the watermark must not advance"
    );
    let rows = deltas(&pool);
    assert!(
        rows.iter()
            .all(|row| row.status == "CLAIMED" && row.applied_at.is_none()),
        "and every delta stays claimed and retryable: {rows:?}"
    );

    // With the injection removed, the same token still applies the batch: the
    // failure left it live rather than consuming it.
    let watermark = complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token)
        .expect("the retry succeeds");
    assert_eq!(watermark.applied_through_sequence, 2);
    assert_eq!(projection(&pool).len(), 2);
}

#[test]
fn a_terminalization_failure_rolls_back_the_projection_and_the_watermark() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 1).expect("claim");

    {
        let _injected = FailingTrigger::install(
            &pool,
            "BEFORE UPDATE",
            "metric_rollup_delta",
            Some("NEW.status = 'APPLIED'"),
        );
        complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token)
            .expect_err("a failing terminalization must fail the completion");
    }

    // The forbidden outcome this guards: a projection changed while its delta
    // remains safely retryable, which would double count on the retry.
    assert!(projection(&pool).is_empty());
    assert_eq!(state(&pool).applied_through_sequence, 0);
    assert_eq!(deltas(&pool)[0].status, "CLAIMED");
}

#[test]
fn a_watermark_failure_rolls_back_the_projection_and_the_terminalization() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 1).expect("claim");

    {
        let _injected = FailingTrigger::install(
            &pool,
            "BEFORE UPDATE",
            "metric_rollup_work_day_state",
            Some("NEW.applied_through_sequence <> OLD.applied_through_sequence"),
        );
        complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token)
            .expect_err("a failing watermark advance must fail the completion");
    }

    // The other forbidden outcome: a delta marked APPLIED whose effect the
    // watermark does not account for.
    assert!(projection(&pool).is_empty());
    assert_eq!(state(&pool).applied_through_sequence, 0);
    assert_eq!(deltas(&pool)[0].status, "CLAIMED");
}

// ---------------------------------------------------------------------------
// Idempotency and watermark safety
// ---------------------------------------------------------------------------

#[test]
fn a_timeout_after_commit_replay_is_read_only_and_returns_the_same_watermark() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 1).expect("claim");
    let token = claims[0].claim_token;

    let first = complete_metric_rollup_deltas(&pool, CLAIMANT, token).expect("completion");
    let applied_at = deltas(&pool)[0].applied_at;

    // The completion committed but its response never arrived, so the
    // claimant retried with the same token. Twice, to prove the answer is
    // stable rather than merely tolerated once.
    for _ in 0..2 {
        let replay = complete_metric_rollup_deltas(&pool, CLAIMANT, token).expect("replay");
        assert_eq!(
            replay, first,
            "a replay must return the same durable watermark"
        );
    }
    assert_eq!(
        projection(&pool)[0].value,
        10,
        "a replay must not apply the delta a second time"
    );
    assert_eq!(
        deltas(&pool)[0].applied_at,
        applied_at,
        "and must not rewrite the terminal row"
    );

    // A foreign principal replaying the same applied token is still refused:
    // the ownership check precedes the replay decision.
    let error = complete_metric_rollup_deltas(&pool, OTHER_CLAIMANT, token)
        .expect_err("a foreign replay must be rejected");
    assert_eq!(
        rejection(&error),
        "This rollup claim token belongs to a different claimant."
    );
}

#[test]
fn the_watermark_never_advances_across_a_gap() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    for index in 0..3 {
        commit_work_day_delta(
            &pool,
            &fixture,
            &format!("identity-day-{index}"),
            DAY_ONE,
            DayDimensions::default(),
            10,
        );
    }
    // Damage the ordering the way only an out-of-band operation could: remove
    // the delta at position 2. Positions 1 and 3 remain, so a queue that
    // simply took "the oldest unapplied rows" would apply 3 and report a
    // watermark that silently skipped 2.
    exec(
        &pool,
        "DELETE FROM metric_rollup_delta WHERE work_day_sequence = 2",
    );

    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 50).expect("claim");
    assert_eq!(
        claims
            .iter()
            .map(|claim| claim.work_day_sequence)
            .collect::<Vec<_>>(),
        vec![1],
        "the claim must stop at the hole, not reach across it"
    );
    let watermark =
        complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token).expect("completion");
    assert_eq!(watermark.applied_through_sequence, 1);

    // And the frontier stays blocked: position 3 is never claimable while 2
    // is missing, so no read path can be told that its data is applied.
    assert!(claim_metric_rollup_deltas(&pool, CLAIMANT, 50)
        .expect("claim")
        .is_empty());
    assert_eq!(state(&pool).applied_through_sequence, 1);
    assert_eq!(projection(&pool).len(), 1);
}

#[test]
fn deterministic_rebuild_from_canonical_state_matches_the_forward_applied_projection() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    let corrected = commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        100,
    );
    commit_revision_delta(&pool, &fixture, corrected, 2, 130, 100);
    commit_revision_delta(&pool, &fixture, corrected, 3, 45, 130);
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-2",
        DAY_TWO,
        DayDimensions {
            country_code: Some("GB"),
            ..DayDimensions::default()
        },
        20,
    );

    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 50).expect("claim");
    complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token).expect("completion");
    let snapshot = state(&pool).applied_through_sequence;

    // The rebuild: the totals implied by the canonical current revisions
    // alone, with no reference to any delta or projection row.
    #[derive(diesel::QueryableByName, Debug, PartialEq, Eq)]
    struct Rebuilt {
        #[diesel(sql_type = diesel::sql_types::Date)]
        day: NaiveDate,
        #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::Text>)]
        country_code: Option<String>,
        #[diesel(sql_type = diesel::sql_types::BigInt)]
        value: i64,
    }
    let mut connection = pool.get().expect("Failed to get DB connection");
    let mut rebuilt: Vec<Rebuilt> = sql_query(
        "SELECT r.period_start AS day, r.country_code::text AS country_code, \
                SUM(rev.value)::bigint AS value \
         FROM metric_record r \
         JOIN metric_record_revision rev ON rev.record_revision_id = r.current_revision_id \
         WHERE r.reporting_grain = 'DAY' AND r.period_end = r.period_start + 1 \
         GROUP BY r.work_id, r.publication_id, r.platform_id, r.measure_id, \
                  r.period_start, r.country_code, r.institution_id \
         ORDER BY r.period_start",
    )
    .load(&mut connection)
    .expect("Failed to rebuild from canonical state");
    rebuilt.sort_by_key(|row| (row.day, row.value));
    drop(connection);

    let forward: Vec<Rebuilt> = projection(&pool)
        .into_iter()
        .map(|row| Rebuilt {
            day: row.day,
            country_code: row.country_code,
            value: row.value,
        })
        .collect();
    assert_eq!(
        forward, rebuilt,
        "the forward-applied projection must equal a clean rebuild from canonical state"
    );

    // An ingestion that commits after the snapshot takes a position beyond it
    // and stays outside it: it is neither silently treated as rebuilt nor
    // silently counted as applied.
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-3",
        DAY_TWO,
        DayDimensions::default(),
        9,
    );
    let latest = deltas(&pool);
    let newest = latest.last().expect("the newest delta");
    assert!(newest.work_day_sequence.unwrap() > snapshot);
    assert_eq!(newest.status, "PENDING");
    assert_eq!(
        state(&pool).applied_through_sequence,
        snapshot,
        "the durable watermark is not advanced by a rebuild comparison"
    );
    assert_eq!(
        projection(&pool).len(),
        forward.len(),
        "and the new canonical row is not yet projected"
    );
}

// ---------------------------------------------------------------------------
// Lifecycle shape
// ---------------------------------------------------------------------------

#[test]
fn the_durable_claim_state_shapes_are_closed() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, record_id, revision_id) = day_record_revision(&pool, "identity-a", DAY_ONE);
    insert_delta_row(&pool, None, record_id, revision_id, 10, "PENDING").expect("pending delta");
    let delta_id = deltas(&pool)[0].delta_id;

    // Each of these is one field away from a legal shape, and each is a way
    // the exactly-once protocol could be undermined: a claim without an
    // owner, a claim without a lease, a claim that is already applied, an
    // applied row whose lease is still open, an applied row with no applied
    // time, and an applied row whose claim evidence has been erased.
    let invalid = [
        (
            "CLAIMED without an owner",
            "status = 'CLAIMED', claim_token = gen_random_uuid(), claimed_at = now(), \
             lease_expires_at = now() + interval '900 seconds'",
        ),
        (
            "CLAIMED without a lease",
            "status = 'CLAIMED', claim_token = gen_random_uuid(), claimed_by = 'w', \
             claimed_at = now()",
        ),
        (
            "CLAIMED with a blank owner",
            "status = 'CLAIMED', claim_token = gen_random_uuid(), claimed_by = '   ', \
             claimed_at = now(), lease_expires_at = now() + interval '900 seconds'",
        ),
        (
            "CLAIMED and already applied",
            "status = 'CLAIMED', claim_token = gen_random_uuid(), claimed_by = 'w', \
             claimed_at = now(), lease_expires_at = now() + interval '900 seconds', \
             applied_at = now()",
        ),
        (
            "APPLIED with an open lease",
            "status = 'APPLIED', claim_token = gen_random_uuid(), claimed_by = 'w', \
             claimed_at = now(), lease_expires_at = now() + interval '900 seconds', \
             applied_at = now()",
        ),
        (
            "APPLIED without an applied time",
            "status = 'APPLIED', claim_token = gen_random_uuid(), claimed_by = 'w', \
             claimed_at = now()",
        ),
        (
            "APPLIED without its terminal claim evidence",
            "status = 'APPLIED', applied_at = now()",
        ),
        (
            "PENDING carrying claim evidence",
            "claim_token = gen_random_uuid()",
        ),
        ("a non-positive position", "work_day_sequence = 0"),
    ];
    for (label, assignment) in invalid {
        let mut connection = pool.get().expect("Failed to get DB connection");
        let result = sql_query(format!(
            "UPDATE metric_rollup_delta SET {assignment} WHERE delta_id = '{delta_id}'"
        ))
        .execute(&mut connection);
        assert!(
            matches!(
                result,
                Err(DieselError::DatabaseError(
                    DatabaseErrorKind::CheckViolation,
                    _
                ))
            ),
            "{label} must be rejected by the closed lifecycle constraint, got {result:?}"
        );
    }
    assert_eq!(deltas(&pool)[0].status, "PENDING");
}

#[test]
fn the_singleton_progress_row_is_singular_and_ordered() {
    let (_guard, pool) = setup_registry_db();
    let mut connection = pool.get().expect("Failed to get DB connection");

    for (label, statement) in [
        (
            "a second state row",
            "INSERT INTO metric_rollup_work_day_state \
                 (state_id, next_sequence, applied_through_sequence, watermark_at, updated_at) \
             VALUES (2, 1, 0, now(), now())",
        ),
        (
            "a frontier past the allocated end",
            "UPDATE metric_rollup_work_day_state SET applied_through_sequence = next_sequence",
        ),
        (
            "a negative frontier",
            "UPDATE metric_rollup_work_day_state SET applied_through_sequence = -1",
        ),
        (
            "a zero next position",
            "UPDATE metric_rollup_work_day_state SET next_sequence = 0",
        ),
    ] {
        let result = sql_query(statement).execute(&mut connection);
        assert!(result.is_err(), "{label} must be rejected, got {result:?}");
    }
    assert_eq!(
        scalar_i64(&pool, "(SELECT COUNT(*) FROM metric_rollup_work_day_state)"),
        1
    );
}

#[test]
fn the_lease_duration_and_batch_bound_are_the_approved_values() {
    // The two numbers the protocol is specified in terms of. They are asserted
    // rather than left implicit because a silent change to either would
    // change how long a crashed claimant blocks the single global frontier,
    // and how far one completion can advance it.
    assert_eq!(METRIC_ROLLUP_LEASE_SECONDS, 900);
    assert_eq!(METRIC_ROLLUP_CLAIM_MAX_BATCH, 50);
}

#[test]
fn a_claim_lease_expires_fifteen_minutes_after_it_is_granted() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );

    let granted = Instant::now();
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 1).expect("claim");
    let remaining = scalar_i64(
        &pool,
        &format!(
            "(SELECT EXTRACT(EPOCH FROM (lease_expires_at - transaction_timestamp()))::bigint \
              FROM metric_rollup_delta WHERE claim_token = '{}')",
            claims[0].claim_token
        ),
    );
    let elapsed = granted.elapsed();
    assert!(
        remaining > i64::from(METRIC_ROLLUP_LEASE_SECONDS) - 60 - elapsed.as_secs() as i64
            && remaining <= i64::from(METRIC_ROLLUP_LEASE_SECONDS),
        "the server-fixed lease must be about {METRIC_ROLLUP_LEASE_SECONDS} seconds, got {remaining}"
    );
}

// ---------------------------------------------------------------------------
// Migration: populated data, fail-closed guards and guarded rollback
// ---------------------------------------------------------------------------

/// Revert the rollup-application migration, run `work` against the pre-WP4
/// schema, then reapply it and return the reapplication result.
fn with_pre_wp4_schema<F>(pool: &PgPool, work: F) -> Result<(), String>
where
    F: FnOnce(&PgPool),
{
    let database_url = test_db_url();
    let mut connection =
        PgConnection::establish(&database_url).expect("Failed to connect to the test database");
    revert_through_rollup_application_migration(&mut connection)
        .expect("the rollup-application migration must revert on clean state");
    assert_eq!(
        scalar_i64(
            pool,
            "(SELECT COUNT(*) FROM information_schema.columns \
              WHERE table_schema = 'public' AND table_name = 'metric_rollup_delta' \
                AND column_name = 'work_day_sequence')"
        ),
        0,
        "the revert must remove the MET-WP4-01 columns"
    );

    work(pool);

    connection
        .run_pending_migrations(MIGRATIONS)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[test]
fn the_migration_backfills_existing_pending_deltas_deterministically() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");

    with_pre_wp4_schema(&pool, |pool| {
        // Three work-day deltas and one MONTH-grain delta, committed under the
        // pre-WP4 schema exactly as the merged ingestion coordinator writes
        // them. `created_at` is set explicitly so the deterministic ordering
        // is being asserted rather than accidentally matching insertion order.
        for (index, minute) in [(0, 30), (1, 10), (2, 20)] {
            let record_id = insert_day_record(
                pool,
                &fixture,
                &format!("identity-day-{index}"),
                day(DAY_ONE),
                DayDimensions::default(),
            );
            let revision_id = insert_current_revision(pool, &fixture, record_id, 1, 10);
            insert_delta_row(pool, None, record_id, revision_id, 10, "PENDING")
                .expect("pre-WP4 delta");
            exec(
                pool,
                &format!(
                    "UPDATE metric_rollup_delta \
                     SET created_at = TIMESTAMPTZ '2026-09-01T10:{minute}:00Z' \
                     WHERE record_id = '{record_id}'"
                ),
            );
        }
        // A MONTH-grain record under the same fixture entities: a second
        // `fixture_record` would collide on the shared registry codes.
        let month_record_id = insert_second_record(pool, &fixture, "identity-month");
        let month_revision_id = insert_current_revision(pool, &fixture, month_record_id, 1, 5);
        insert_delta_row(pool, None, month_record_id, month_revision_id, 5, "PENDING")
            .expect("pre-WP4 non-day delta");
    })
    .expect("the migration must apply over populated pre-WP4 data");

    // Positions follow `(created_at, delta_id)`, so the middle-inserted delta
    // with the earliest timestamp is position 1.
    let rows = deltas(&pool);
    let ordered: Vec<(Option<i64>, Timestamp)> = rows
        .iter()
        .map(|row| (row.work_day_sequence, row.created_at))
        .collect();
    let positions: Vec<Option<i64>> = ordered.iter().map(|(position, _)| *position).collect();
    assert_eq!(
        positions,
        vec![Some(1), Some(2), Some(3), None],
        "exactly the three work-day deltas are numbered, in created_at order"
    );
    let mut timestamps: Vec<Timestamp> = ordered[..3].iter().map(|(_, at)| *at).collect();
    let sorted = {
        let mut copy = timestamps.clone();
        copy.sort();
        copy
    };
    timestamps.sort();
    assert_eq!(timestamps, sorted);

    let state = state(&pool);
    assert_eq!(
        state.next_sequence, 4,
        "allocation continues after the backfill"
    );
    assert_eq!(
        state.applied_through_sequence, 0,
        "the migration applies nothing, so the frontier starts at zero"
    );
    assert!(
        rows.iter()
            .all(|row| row.status == "PENDING" && row.applied_at.is_none()),
        "and no delta is marked applied by the migration"
    );
    assert!(
        projection(&pool).is_empty(),
        "and the projection is not populated by the migration"
    );
}

#[test]
fn the_migration_refuses_unexpected_pre_wp4_applied_state() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");

    let outcome = with_pre_wp4_schema(&pool, |pool| {
        let record_id = insert_day_record(
            pool,
            &fixture,
            "identity-day-1",
            day(DAY_ONE),
            DayDimensions::default(),
        );
        let revision_id = insert_current_revision(pool, &fixture, record_id, 1, 10);
        // No approved pre-WP4 runtime can produce this. It is evidence of
        // something unreviewed having written the table, so the migration
        // must refuse rather than guess what it meant.
        insert_delta_row(pool, None, record_id, revision_id, 10, "APPLIED").expect("pre-WP4 delta");
        exec(
            pool,
            "UPDATE metric_rollup_delta SET applied_at = now() WHERE status = 'APPLIED'",
        );
    });
    let message = outcome.expect_err("the migration must fail closed");
    assert!(
        message.contains("already non-PENDING or carry applied_at"),
        "unexpected migration failure: {message}"
    );
    assert_eq!(
        scalar_i64(
            &pool,
            "(SELECT COUNT(*) FROM information_schema.columns \
              WHERE table_schema = 'public' AND table_name = 'metric_rollup_delta' \
                AND column_name = 'work_day_sequence')"
        ),
        0,
        "a refused migration must leave the schema exactly as it was"
    );

    // Resolve the unexpected state and prove the same migration then applies.
    exec(
        &pool,
        "UPDATE metric_rollup_delta SET status = 'PENDING', applied_at = NULL",
    );
    let database_url = test_db_url();
    let mut connection =
        PgConnection::establish(&database_url).expect("Failed to connect to the test database");
    connection
        .run_pending_migrations(MIGRATIONS)
        .expect("the migration applies once the state is resolved");
    assert_eq!(deltas(&pool)[0].work_day_sequence, Some(1));
}

#[test]
fn the_migration_refuses_a_day_record_that_is_not_exactly_one_day() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");

    let outcome = with_pre_wp4_schema(&pool, |pool| {
        let record_id = insert_day_record(
            pool,
            &fixture,
            "identity-day-1",
            day(DAY_ONE),
            DayDimensions::default(),
        );
        let revision_id = insert_current_revision(pool, &fixture, record_id, 1, 10);
        insert_delta_row(pool, None, record_id, revision_id, 10, "PENDING").expect("pre-WP4 delta");
        // The projection keys on `day = period_start`, so silently accepting
        // this would attribute a three-day total to a single day.
        exec(
            pool,
            &format!(
                "UPDATE metric_record SET period_end = period_start + 3 \
                 WHERE record_id = '{record_id}'"
            ),
        );
    });
    let message = outcome.expect_err("the migration must fail closed");
    assert!(
        message.contains("not exactly one calendar day"),
        "unexpected migration failure: {message}"
    );

    exec(
        &pool,
        "UPDATE metric_record SET period_end = period_start + 1 WHERE reporting_grain = 'DAY'",
    );
    let database_url = test_db_url();
    let mut connection =
        PgConnection::establish(&database_url).expect("Failed to connect to the test database");
    connection
        .run_pending_migrations(MIGRATIONS)
        .expect("the migration applies once the canonical shape is resolved");
}

#[test]
fn the_down_migration_and_reapplication_round_trip_before_activation() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );
    let delta_value_before = deltas(&pool)[0].delta_value;

    let reapplied = with_pre_wp4_schema(&pool, |pool| {
        // The durable PENDING row survives the rollback in its original
        // MET-WP1-07 shape: discarding an unapplied position is safe
        // precisely because nothing depends on it yet.
        assert_eq!(
            scalar_i64(pool, "(SELECT COUNT(*) FROM metric_rollup_delta)"),
            1
        );
        for gone in ["metric_rollup_work_day", "metric_rollup_work_day_state"] {
            assert_eq!(
                scalar_i64(
                    pool,
                    &format!(
                        "(SELECT COUNT(*) FROM pg_class \
                          WHERE relnamespace = 'public'::regnamespace \
                            AND relkind = 'r' AND relname = '{gone}')"
                    )
                ),
                0,
                "{gone} must be dropped by the rollback"
            );
        }
        assert_eq!(
            scalar_i64(
                pool,
                "(SELECT COUNT(*) FROM pg_trigger \
                  WHERE tgrelid = 'public.metric_rollup_delta'::regclass \
                    AND NOT tgisinternal)"
            ),
            0,
            "the allocation trigger must be dropped by the rollback"
        );
    });
    reapplied.expect("the migration must reapply after a clean rollback");

    let rows = deltas(&pool);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].delta_value, delta_value_before);
    assert_eq!(
        rows[0].work_day_sequence,
        Some(1),
        "reapplication renumbers the surviving PENDING row deterministically"
    );
    assert_eq!(state(&pool).next_sequence, 2);
    assert_eq!(trigger_names(&pool, "metric_rollup_delta").len(), 1);
}

#[test]
fn the_down_migration_refuses_to_erase_claim_or_application_evidence() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-2",
        DAY_TWO,
        DayDimensions::default(),
        20,
    );
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 1).expect("claim");

    let database_url = test_db_url();
    let mut connection =
        PgConnection::establish(&database_url).expect("Failed to connect to the test database");

    // An outstanding claim alone is enough: dropping the columns would erase
    // who holds the frontier while leaving the delta looking untouched.
    let refused = revert_through_rollup_application_migration(&mut connection)
        .expect_err("a rollback over an outstanding claim must be refused");
    assert!(
        refused.contains("carry claim or application evidence"),
        "unexpected rollback failure: {refused}"
    );
    // Reverting through MET-WP4-01 peels off the newer additive MET-WP4-03A
    // monthly migration first; it is restored here so the completion below
    // can maintain the monthly projections it now owns.
    connection
        .run_pending_migrations(MIGRATIONS)
        .expect("the newer additive migrations reapply after the refusal");

    // Once applied, the refusal is about the watermark and the projection:
    // dropping them would not undo the projection, only the record of it.
    complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token).expect("completion");
    assert_eq!(projection(&pool).len(), 1);
    let refused = revert_through_rollup_application_migration(&mut connection)
        .expect_err("a rollback over applied progress must be refused");
    assert!(
        refused.contains("durable watermark has advanced"),
        "unexpected rollback failure: {refused}"
    );
    connection
        .run_pending_migrations(MIGRATIONS)
        .expect("the newer additive migrations reapply after the refusal");

    // The schema, the applied progress and the projection all survive the
    // refusal untouched: a refused rollback is a no-op, not a partial one.
    assert_eq!(state(&pool).applied_through_sequence, 1);
    assert_eq!(projection(&pool).len(), 1);
    assert_eq!(deltas(&pool)[0].status, "APPLIED");
    assert_eq!(trigger_names(&pool, "metric_rollup_delta").len(), 1);
}

/// A held transaction that keeps its statements' locks until released.
pub(crate) struct HeldTransaction {
    release: Sender<()>,
    handle: JoinHandle<()>,
}

impl HeldTransaction {
    pub(crate) fn start(statement: String) -> Self {
        let (release, wait): (Sender<()>, Receiver<()>) = channel();
        let (ready_tx, ready_rx) = channel();
        let handle = thread::spawn(move || {
            let mut connection = PgConnection::establish(&test_db_url())
                .expect("Failed to connect to the test database");
            connection
                .transaction::<_, DieselError, _>(|connection| {
                    sql_query(&statement).execute(connection)?;
                    ready_tx.send(()).expect("ready signal");
                    wait.recv().expect("release signal");
                    Ok(())
                })
                .expect("the held transaction must commit");
        });
        ready_rx.recv().expect("the held transaction must start");
        HeldTransaction { release, handle }
    }

    pub(crate) fn commit(self) {
        self.release.send(()).expect("release");
        self.handle.join().expect("join");
    }
}

#[test]
fn an_allocating_ingestion_waits_behind_an_in_flight_claim() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    commit_work_day_delta(
        &pool,
        &fixture,
        "identity-day-1",
        DAY_ONE,
        DayDimensions::default(),
        10,
    );

    // Hold the singleton progress row exactly as a claim or completion does.
    let held = HeldTransaction::start(
        "SELECT 1 FROM metric_rollup_work_day_state WHERE state_id = 1 FOR UPDATE".to_string(),
    );

    let record_id = insert_day_record(
        &pool,
        &fixture,
        "identity-day-2",
        day(DAY_TWO),
        DayDimensions::default(),
    );
    let revision_id = insert_current_revision(&pool, &fixture, record_id, 1, 20);
    let ingest_pool = Arc::clone(&pool);
    let ingestion = thread::spawn(move || {
        insert_delta_row(&ingest_pool, None, record_id, revision_id, 20, "PENDING")
    });

    // The allocation is blocked on the row lock, not spinning or failing.
    thread::sleep(Duration::from_millis(250));
    assert!(
        !ingestion.is_finished(),
        "the allocation must wait for the lock"
    );
    assert_eq!(
        scalar_i64(&pool, "(SELECT COUNT(*) FROM metric_rollup_delta)"),
        1
    );

    held.commit();
    ingestion
        .join()
        .expect("join")
        .expect("the allocation completes once the lock is released");
    assert_eq!(
        deltas(&pool)
            .iter()
            .filter_map(|row| row.work_day_sequence)
            .collect::<Vec<_>>(),
        vec![1, 2],
        "and it takes the next contiguous position"
    );
}

// ===========================================================================
// MET-WP4-03A: derived monthly serving projections
// ===========================================================================

/// The Diesel migration version of `thoth-api/migrations/20260923_v1.9.0`.
const MET_WP4_03A_MIGRATION_VERSION: &str = "20260923";

/// The fixed seed of the differential fixture, and the cardinality it
/// generates. Both are pinned so a change to either the generator or the
/// seed is a visible change to the evidence.
const DIFFERENTIAL_SEED: u64 = 20_260_923;

/// The third calendar day of the fixture month.
const DAY_THREE: (i32, u32, u32) = (2026, 3, 3);
/// The first day of the month after the fixture month.
const APRIL_ONE: (i32, u32, u32) = (2026, 4, 1);

fn month(year: i32, month: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, 1).expect("a valid fixture month")
}

fn first_of_month(day: NaiveDate) -> NaiveDate {
    day.with_day(1).expect("the first day of a month")
}

/// The first day of the `n`th month from January 2021, for keys that must
/// fall in distinct months.
fn distinct_month(n: u32) -> NaiveDate {
    month(2021 + (n / 12) as i32, n % 12 + 1)
}

fn ymd(day: NaiveDate) -> (i32, u32, u32) {
    (day.year(), day.month(), day.day())
}

// ---------------------------------------------------------------------------
// Dimension shorthands over the shared fixture
// ---------------------------------------------------------------------------

const AGG: DayDimensions = DayDimensions {
    publication: false,
    country_code: None,
    institution: false,
};
const GB: DayDimensions = DayDimensions {
    publication: false,
    country_code: Some("GB"),
    institution: false,
};
const US: DayDimensions = DayDimensions {
    publication: false,
    country_code: Some("US"),
    institution: false,
};
const INST: DayDimensions = DayDimensions {
    publication: false,
    country_code: None,
    institution: true,
};
const PUB: DayDimensions = DayDimensions {
    publication: true,
    country_code: None,
    institution: false,
};
const GB_INST: DayDimensions = DayDimensions {
    publication: false,
    country_code: Some("GB"),
    institution: true,
};
const PUB_GB: DayDimensions = DayDimensions {
    publication: true,
    country_code: Some("GB"),
    institution: false,
};
const PUB_INST: DayDimensions = DayDimensions {
    publication: true,
    country_code: None,
    institution: true,
};
const PUB_GB_INST: DayDimensions = DayDimensions {
    publication: true,
    country_code: Some("GB"),
    institution: true,
};

/// Commit one `PENDING` work-day delta over the shared fixture under a
/// fresh identity, and return its canonical record id.
fn day_delta(
    pool: &PgPool,
    fixture: &RecordFixture,
    on: (i32, u32, u32),
    dimensions: DayDimensions,
    value: i64,
) -> Uuid {
    commit_work_day_delta(
        pool,
        fixture,
        &format!("identity-{}", Uuid::new_v4().simple()),
        on,
        dimensions,
        value,
    )
}

/// Claim and complete until the frontier is exhausted, in batches of the
/// maximum size, and return the durable watermark.
pub(crate) fn apply_everything(pool: &PgPool) -> i64 {
    loop {
        let claims = claim_metric_rollup_deltas(pool, CLAIMANT, METRIC_ROLLUP_CLAIM_MAX_BATCH)
            .expect("claim");
        let Some(first) = claims.first() else {
            return state(pool).applied_through_sequence;
        };
        complete_metric_rollup_deltas(pool, CLAIMANT, first.claim_token).expect("completion");
    }
}

// ---------------------------------------------------------------------------
// Monthly row readers
// ---------------------------------------------------------------------------

/// Every resolved monthly total, in a deterministic order.
pub(crate) fn month_rows(pool: &PgPool) -> Vec<MetricRollupWorkMonth> {
    let mut connection = pool.get().expect("Failed to get DB connection");
    let mut rows: Vec<MetricRollupWorkMonth> = metric_rollup_work_month::table
        .load(&mut connection)
        .expect("Failed to load the monthly projection");
    rows.sort_by_key(|row| (row.month_start, row.work_id, row.publication_id, row.value));
    rows
}

fn country_rows(pool: &PgPool) -> Vec<MetricRollupWorkCountryMonth> {
    let mut connection = pool.get().expect("Failed to get DB connection");
    let mut rows: Vec<MetricRollupWorkCountryMonth> = metric_rollup_work_country_month::table
        .load(&mut connection)
        .expect("Failed to load the monthly country projection");
    rows.sort_by_key(|row| {
        (
            row.month_start,
            row.work_id,
            row.publication_id,
            row.country_code.clone(),
            row.value,
        )
    });
    rows
}

fn institution_rows(pool: &PgPool) -> Vec<MetricRollupWorkInstitutionMonth> {
    let mut connection = pool.get().expect("Failed to get DB connection");
    let mut rows: Vec<MetricRollupWorkInstitutionMonth> =
        metric_rollup_work_institution_month::table
            .load(&mut connection)
            .expect("Failed to load the monthly institution projection");
    rows.sort_by_key(|row| {
        (
            row.month_start,
            row.work_id,
            row.publication_id,
            row.institution_id,
            row.value,
        )
    });
    rows
}

fn ambiguity_rows(pool: &PgPool) -> Vec<MetricRollupWorkMonthAmbiguity> {
    let mut connection = pool.get().expect("Failed to get DB connection");
    let mut rows: Vec<MetricRollupWorkMonthAmbiguity> = metric_rollup_work_month_ambiguity::table
        .load(&mut connection)
        .expect("Failed to load the monthly ambiguity state");
    rows.sort_by_key(|row| (row.month_start, row.work_id));
    rows
}

/// `(month_start, publication_id, value, requires_country, requires_institution, watermark)`.
type TotalFact = (NaiveDate, Option<Uuid>, i64, bool, bool, i64);
/// `(month_start, publication_id, country_code, value, requires_institution, watermark)`.
type CountryFact = (NaiveDate, Option<Uuid>, String, i64, bool, i64);
/// `(month_start, publication_id, institution_id, value, requires_country, watermark)`.
type InstitutionFact = (NaiveDate, Option<Uuid>, Uuid, i64, bool, i64);
/// `(month_start, total_ambiguous, country_ambiguous, institution_ambiguous, watermark)`.
type AmbiguityFact = (NaiveDate, bool, bool, bool, i64);

fn totals(pool: &PgPool) -> Vec<TotalFact> {
    month_rows(pool)
        .into_iter()
        .map(|row| {
            (
                row.month_start,
                row.publication_id,
                row.value,
                row.requires_country_coverage,
                row.requires_institution_coverage,
                row.watermark,
            )
        })
        .collect()
}

fn countries(pool: &PgPool) -> Vec<CountryFact> {
    country_rows(pool)
        .into_iter()
        .map(|row| {
            (
                row.month_start,
                row.publication_id,
                row.country_code,
                row.value,
                row.requires_institution_coverage,
                row.watermark,
            )
        })
        .collect()
}

fn institutions(pool: &PgPool) -> Vec<InstitutionFact> {
    institution_rows(pool)
        .into_iter()
        .map(|row| {
            (
                row.month_start,
                row.publication_id,
                row.institution_id,
                row.value,
                row.requires_country_coverage,
                row.watermark,
            )
        })
        .collect()
}

fn ambiguities(pool: &PgPool) -> Vec<AmbiguityFact> {
    ambiguity_rows(pool)
        .into_iter()
        .map(|row| {
            (
                row.month_start,
                row.total_ambiguous,
                row.country_ambiguous,
                row.institution_ambiguous,
                row.watermark,
            )
        })
        .collect()
}

fn country(code: &str) -> String {
    code.to_string()
}

// ---------------------------------------------------------------------------
// Logical monthly state and the independent per-day oracle
// ---------------------------------------------------------------------------

/// `(work_id, publication_id, platform_id, measure_id, month_start)`.
type TotalIdentity = (Uuid, Option<Uuid>, Uuid, Uuid, NaiveDate);
/// `(value, requires_country_coverage, requires_institution_coverage, watermark)`.
type TotalValue = (i64, bool, bool, i64);
/// The total identity plus `country_code`.
type CountryIdentity = (Uuid, Option<Uuid>, Uuid, Uuid, NaiveDate, String);
/// The total identity plus `institution_id`.
type InstitutionIdentity = (Uuid, Option<Uuid>, Uuid, Uuid, NaiveDate, Uuid);
/// `(value, requires_<other dimension>_coverage, watermark)`.
type DimensionValue = (i64, bool, i64);
/// `(work_id, platform_id, measure_id, month_start)`.
type AmbiguityIdentity = (Uuid, Uuid, Uuid, NaiveDate);
/// `(total_ambiguous, country_ambiguous, institution_ambiguous, watermark)`.
type AmbiguityValue = (bool, bool, bool, i64);

/// The four monthly datasets by logical identity, without surrogate ids, so
/// incrementally maintained state, rebuilt state and the oracle compare
/// exactly on values, dependency flags, ambiguity flags and watermarks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MonthState {
    totals: BTreeMap<TotalIdentity, TotalValue>,
    countries: BTreeMap<CountryIdentity, DimensionValue>,
    institutions: BTreeMap<InstitutionIdentity, DimensionValue>,
    ambiguity: BTreeMap<AmbiguityIdentity, AmbiguityValue>,
}

/// The persisted monthly state.
pub(crate) fn month_state(pool: &PgPool) -> MonthState {
    MonthState {
        totals: month_rows(pool)
            .into_iter()
            .map(|row| {
                (
                    (
                        row.work_id,
                        row.publication_id,
                        row.platform_id,
                        row.measure_id,
                        row.month_start,
                    ),
                    (
                        row.value,
                        row.requires_country_coverage,
                        row.requires_institution_coverage,
                        row.watermark,
                    ),
                )
            })
            .collect(),
        countries: country_rows(pool)
            .into_iter()
            .map(|row| {
                (
                    (
                        row.work_id,
                        row.publication_id,
                        row.platform_id,
                        row.measure_id,
                        row.month_start,
                        row.country_code,
                    ),
                    (row.value, row.requires_institution_coverage, row.watermark),
                )
            })
            .collect(),
        institutions: institution_rows(pool)
            .into_iter()
            .map(|row| {
                (
                    (
                        row.work_id,
                        row.publication_id,
                        row.platform_id,
                        row.measure_id,
                        row.month_start,
                        row.institution_id,
                    ),
                    (row.value, row.requires_country_coverage, row.watermark),
                )
            })
            .collect(),
        ambiguity: ambiguity_rows(pool)
            .into_iter()
            .map(|row| {
                (
                    (
                        row.work_id,
                        row.platform_id,
                        row.measure_id,
                        row.month_start,
                    ),
                    (
                        row.total_ambiguous,
                        row.country_ambiguous,
                        row.institution_ambiguous,
                        row.watermark,
                    ),
                )
            })
            .collect(),
    }
}

/// The `MET-WP4-02` presence mask: publication = 4, country = 2,
/// institution = 1.
fn presence_mask(row: &MetricRollupWorkDay) -> u8 {
    (u8::from(row.publication_id.is_some()) << 2)
        | (u8::from(row.country_code.is_some()) << 1)
        | u8::from(row.institution_id.is_some())
}

/// The unique least represented mask containing `target` under set
/// inclusion: `Ok(None)` when no represented mask contains the target,
/// `Ok(Some(mask))` when exactly one minimal mask exists, and `Err(minimal)`
/// naming the incomparable minimal masks otherwise.
///
/// This is the generic rule, computed by minimality over the represented
/// set, rather than the fixed case table the SQL uses; that is what makes it
/// an independent oracle.
fn least_representation(represented: &BTreeSet<u8>, target: u8) -> Result<Option<u8>, Vec<u8>> {
    let candidates: Vec<u8> = represented
        .iter()
        .copied()
        .filter(|mask| mask & target != 0)
        .collect();
    let minimal: Vec<u8> = candidates
        .iter()
        .copied()
        .filter(|mask| {
            !candidates
                .iter()
                .any(|other| other != mask && other & mask == *other)
        })
        .collect();
    match minimal.as_slice() {
        [] => Ok(None),
        [only] => Ok(Some(*only)),
        _ => Err(minimal),
    }
}

/// The monthly state the approved semantics imply for the given work-day
/// rows, derived per base cell in Rust and independently of the SQL.
pub(crate) fn oracle_month_state(days: &[MetricRollupWorkDay]) -> MonthState {
    let mut cells: BTreeMap<(Uuid, Uuid, Uuid, NaiveDate), Vec<&MetricRollupWorkDay>> =
        BTreeMap::new();
    for row in days {
        cells
            .entry((row.work_id, row.platform_id, row.measure_id, row.day))
            .or_default()
            .push(row);
    }

    let mut state = MonthState::default();
    for ((work_id, platform_id, measure_id, day), rows) in cells {
        let month_start = first_of_month(day);
        let represented: BTreeSet<u8> = rows.iter().map(|row| presence_mask(row)).collect();
        let mut flags = (false, false, false);
        let mut ambiguity_watermark = 0_i64;

        // Totals: Amendment 6 exactly.
        let total = if represented.contains(&0) {
            Some(0)
        } else if represented.len() == 1 {
            represented.first().copied()
        } else {
            None
        };
        match total {
            Some(mask) => {
                for row in rows.iter().filter(|row| presence_mask(row) == mask) {
                    let entry = state
                        .totals
                        .entry((
                            work_id,
                            row.publication_id,
                            platform_id,
                            measure_id,
                            month_start,
                        ))
                        .or_insert((0, false, false, 0));
                    entry.0 = entry.0.checked_add(row.value).expect("oracle overflow");
                    entry.1 |= mask & 2 != 0;
                    entry.2 |= mask & 1 != 0;
                    entry.3 = entry.3.max(row.watermark);
                }
            }
            None => {
                flags.0 = true;
                ambiguity_watermark = rows.iter().map(|row| row.watermark).max().unwrap_or(0);
            }
        }

        // Countries: unique least mask containing country.
        match least_representation(&represented, 2) {
            Ok(Some(mask)) => {
                for row in rows.iter().filter(|row| presence_mask(row) == mask) {
                    let entry = state
                        .countries
                        .entry((
                            work_id,
                            row.publication_id,
                            platform_id,
                            measure_id,
                            month_start,
                            row.country_code.clone().expect("a country row"),
                        ))
                        .or_insert((0, false, 0));
                    entry.0 = entry.0.checked_add(row.value).expect("oracle overflow");
                    entry.1 |= mask & 1 != 0;
                    entry.2 = entry.2.max(row.watermark);
                }
            }
            Ok(None) => {}
            Err(minimal) => {
                flags.1 = true;
                ambiguity_watermark = ambiguity_watermark.max(
                    rows.iter()
                        .filter(|row| minimal.contains(&presence_mask(row)))
                        .map(|row| row.watermark)
                        .max()
                        .unwrap_or(0),
                );
            }
        }

        // Institutions: unique least mask containing institution.
        match least_representation(&represented, 1) {
            Ok(Some(mask)) => {
                for row in rows.iter().filter(|row| presence_mask(row) == mask) {
                    let entry = state
                        .institutions
                        .entry((
                            work_id,
                            row.publication_id,
                            platform_id,
                            measure_id,
                            month_start,
                            row.institution_id.expect("an institution row"),
                        ))
                        .or_insert((0, false, 0));
                    entry.0 = entry.0.checked_add(row.value).expect("oracle overflow");
                    entry.1 |= mask & 2 != 0;
                    entry.2 = entry.2.max(row.watermark);
                }
            }
            Ok(None) => {}
            Err(minimal) => {
                flags.2 = true;
                ambiguity_watermark = ambiguity_watermark.max(
                    rows.iter()
                        .filter(|row| minimal.contains(&presence_mask(row)))
                        .map(|row| row.watermark)
                        .max()
                        .unwrap_or(0),
                );
            }
        }

        if flags.0 || flags.1 || flags.2 {
            let entry = state
                .ambiguity
                .entry((work_id, platform_id, measure_id, month_start))
                .or_insert((false, false, false, 0));
            entry.0 |= flags.0;
            entry.1 |= flags.1;
            entry.2 |= flags.2;
            entry.3 = entry.3.max(ambiguity_watermark);
        }
    }
    state
}

/// Every monthly watermark must sit at or below the durable frontier.
fn assert_watermarks_within(state: &MonthState, frontier: i64) {
    let watermarks = state
        .totals
        .values()
        .map(|value| value.3)
        .chain(state.countries.values().map(|value| value.2))
        .chain(state.institutions.values().map(|value| value.2))
        .chain(state.ambiguity.values().map(|value| value.3));
    for watermark in watermarks {
        assert!(
            watermark > 0 && watermark <= frontier,
            "a monthly watermark {watermark} must be positive and at most the frontier {frontier}"
        );
    }
}

// ---------------------------------------------------------------------------
// Extra fixture entities and explicit-dimension records
// ---------------------------------------------------------------------------

/// A second work under the fixture imprint.
pub(crate) fn insert_extra_work(pool: &PgPool, fixture: &RecordFixture) -> Uuid {
    let work_id = Uuid::new_v4();
    let mut connection = pool.get().expect("Failed to get DB connection");
    sql_query(
        "INSERT INTO work (work_id, work_type, work_status, imprint_id, edition) \
         SELECT $1, 'monograph', 'forthcoming', imprint_id, 1 FROM work WHERE work_id = $2",
    )
    .bind::<diesel::sql_types::Uuid, _>(work_id)
    .bind::<diesel::sql_types::Uuid, _>(fixture.work_id)
    .execute(&mut connection)
    .expect("Failed to insert the extra work");
    work_id
}

/// A further publication of `work_id`, of a type the work does not have yet.
pub(crate) fn insert_extra_publication(
    pool: &PgPool,
    work_id: Uuid,
    publication_type: &str,
) -> Uuid {
    let publication_id = Uuid::new_v4();
    let mut connection = pool.get().expect("Failed to get DB connection");
    sql_query(format!(
        "INSERT INTO publication (publication_id, publication_type, work_id) \
         VALUES ($1, '{publication_type}', $2)"
    ))
    .bind::<diesel::sql_types::Uuid, _>(publication_id)
    .bind::<diesel::sql_types::Uuid, _>(work_id)
    .execute(&mut connection)
    .expect("Failed to insert the extra publication");
    publication_id
}

pub(crate) fn insert_extra_institution(pool: &PgPool) -> Uuid {
    let institution_id = Uuid::new_v4();
    let mut connection = pool.get().expect("Failed to get DB connection");
    sql_query("INSERT INTO institution (institution_id, institution_name) VALUES ($1, 'Other')")
        .bind::<diesel::sql_types::Uuid, _>(institution_id)
        .execute(&mut connection)
        .expect("Failed to insert the extra institution");
    institution_id
}

/// The optional dimensions of one generated record, with explicit entity
/// ids so several publications and institutions can be represented.
#[derive(Clone, Copy)]
pub(crate) struct CellDimensions {
    pub(crate) publication_id: Option<Uuid>,
    pub(crate) country_code: Option<&'static str>,
    pub(crate) institution_id: Option<Uuid>,
}

/// Commit one `PENDING` work-day delta of `value` for `work_id` with
/// explicit dimensions, and return its canonical record id.
pub(crate) fn commit_cell_delta(
    pool: &PgPool,
    fixture: &RecordFixture,
    work_id: Uuid,
    on: NaiveDate,
    dimensions: CellDimensions,
    value: i64,
) -> Uuid {
    let record_id = Uuid::new_v4();
    {
        let mut connection = pool.get().expect("Failed to get DB connection");
        sql_query(
            "INSERT INTO metric_record \
                 (record_id, identity_hash, work_id, publication_id, platform_id, measure_id, \
                  period_start, period_end, reporting_grain, country_code, institution_id, \
                  winning_source_account_id) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $7 + 1, 'DAY', $8, $9, $10)",
        )
        .bind::<diesel::sql_types::Uuid, _>(record_id)
        .bind::<diesel::sql_types::Text, _>(format!("identity-{}", record_id.simple()))
        .bind::<diesel::sql_types::Uuid, _>(work_id)
        .bind::<diesel::sql_types::Nullable<diesel::sql_types::Uuid>, _>(dimensions.publication_id)
        .bind::<diesel::sql_types::Uuid, _>(fixture.platform_id)
        .bind::<diesel::sql_types::Uuid, _>(fixture.measure_id)
        .bind::<diesel::sql_types::Date, _>(on)
        .bind::<diesel::sql_types::Nullable<diesel::sql_types::Text>, _>(dimensions.country_code)
        .bind::<diesel::sql_types::Nullable<diesel::sql_types::Uuid>, _>(dimensions.institution_id)
        .bind::<diesel::sql_types::Uuid, _>(fixture.source_account_id)
        .execute(&mut connection)
        .expect("Failed to insert the generated work-day record");
    }
    let revision_id = insert_current_revision(pool, fixture, record_id, 1, value);
    insert_delta_row(pool, None, record_id, revision_id, value, "PENDING")
        .expect("Failed to insert the generated work-day delta");
    record_id
}

/// A small deterministic generator (xorshift64*), so the differential
/// fixture is reproducible from its seed alone.
struct Generator(u64);

impl Generator {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}

// ---------------------------------------------------------------------------
// Statement capture through Diesel instrumentation
// ---------------------------------------------------------------------------

/// Records the text of every statement a pooled connection starts.
#[derive(Debug)]
struct StatementLog(Arc<Mutex<Vec<String>>>);

impl CustomizeConnection<PgConnection, diesel::r2d2::Error> for StatementLog {
    fn on_acquire(&self, connection: &mut PgConnection) -> Result<(), diesel::r2d2::Error> {
        let log = Arc::clone(&self.0);
        connection.set_instrumentation(move |event: InstrumentationEvent<'_>| {
            if let InstrumentationEvent::StartQuery { query, .. } = event {
                log.lock().expect("statement log").push(query.to_string());
            }
        });
        Ok(())
    }
}

/// A one-connection pool whose statements are captured.
pub(crate) fn logging_pool() -> (Arc<PgPool>, Arc<Mutex<Vec<String>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let pool = Pool::builder()
        .max_size(1)
        .connection_customizer(Box::new(StatementLog(Arc::clone(&log))))
        .build(ConnectionManager::<PgConnection>::new(test_db_url()))
        .expect("Failed to create the logging pool");
    (Arc::new(pool), log)
}

/// The positions, within the fixed monthly statement list, of the monthly
/// statements captured so far, in execution order.
fn captured_month_statements(log: &Mutex<Vec<String>>) -> Vec<usize> {
    log.lock()
        .expect("statement log")
        .iter()
        .filter_map(|text| {
            MONTH_MAINTENANCE_STATEMENTS
                .iter()
                .position(|statement| text.starts_with(statement))
        })
        .collect()
}

/// The number of captured statements that touch the work-day projection
/// row by row: the per-delta `SELECT ... FOR UPDATE` and upsert pairs.
fn captured_day_statements(log: &Mutex<Vec<String>>) -> usize {
    log.lock()
        .expect("statement log")
        .iter()
        .filter(|text| {
            text.starts_with("SELECT value \\n         FROM public.metric_rollup_work_day")
                || text.starts_with("SELECT value FROM public.metric_rollup_work_day")
                || text.starts_with("INSERT INTO public.metric_rollup_work_day ")
        })
        .count()
}

// ---------------------------------------------------------------------------
// Resolve day first: total, country and institution representation
// ---------------------------------------------------------------------------

#[test]
fn an_undimensioned_day_row_is_authoritative_over_country_alternatives_for_the_total() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, AGG, 10);
    day_delta(&pool, &fixture, DAY_ONE, GB, 6);
    day_delta(&pool, &fixture, DAY_ONE, US, 4);
    apply_everything(&pool);

    // The aggregate is the total; the country rows are not added to it.
    // The total's watermark is the aggregate row's own position, 1, even
    // though positions 2 and 3 touched the same month: ignored
    // representations do not advance a row they do not feed.
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 10, false, false, 1)]
    );
    assert_eq!(
        countries(&pool),
        vec![
            (month(2026, 3), None, country("GB"), 6, false, 2),
            (month(2026, 3), None, country("US"), 4, false, 3),
        ]
    );
    assert!(institutions(&pool).is_empty());
    assert!(ambiguities(&pool).is_empty());
}

#[test]
fn one_consistent_dimensioned_mask_sums_into_the_total_and_marks_its_dependency() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, GB, 6);
    day_delta(&pool, &fixture, DAY_ONE, US, 4);
    apply_everything(&pool);

    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 10, true, false, 2)],
        "one consistent country mask sums, and the total depends on country coverage"
    );
    assert_eq!(
        countries(&pool),
        vec![
            (month(2026, 3), None, country("GB"), 6, false, 1),
            (month(2026, 3), None, country("US"), 4, false, 2),
        ]
    );
    assert!(ambiguities(&pool).is_empty());
}

#[test]
fn incompatible_total_masks_are_recorded_as_total_ambiguous_without_blocking_progress() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, GB, 6);
    day_delta(&pool, &fixture, DAY_ONE, INST, 4);
    let frontier = apply_everything(&pool);

    assert_eq!(frontier, 2, "ambiguity never stops the frontier");
    assert!(
        totals(&pool).is_empty(),
        "nothing is guessed or summed across masks"
    );
    assert_eq!(
        ambiguities(&pool),
        vec![(month(2026, 3), true, false, false, 2)],
        "the ambiguity watermark spans every row of the ambiguous cell"
    );
    // Each target still resolves on its own: country from the one country
    // mask, institution from the one institution mask.
    assert_eq!(
        countries(&pool),
        vec![(month(2026, 3), None, country("GB"), 6, false, 1)]
    );
    assert_eq!(
        institutions(&pool),
        vec![(month(2026, 3), None, fixture.institution_id, 4, false, 2)]
    );
}

#[test]
fn the_country_projection_selects_the_unique_least_country_representation() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    // March: {C,I}, {P,C,I} and {C} are all represented. {C} is the unique
    // least country mask, so only it contributes and it depends on nothing.
    day_delta(&pool, &fixture, DAY_ONE, GB_INST, 3);
    day_delta(&pool, &fixture, DAY_ONE, PUB_GB_INST, 2);
    day_delta(&pool, &fixture, DAY_ONE, GB, 5);
    // April: only {C,I} and {P,C,I}. {C,I} is least: institutions are summed
    // away, the publication is not retained, and institution coverage is
    // now a dependency.
    day_delta(&pool, &fixture, APRIL_ONE, GB_INST, 3);
    day_delta(&pool, &fixture, APRIL_ONE, PUB_GB_INST, 2);
    apply_everything(&pool);

    assert_eq!(
        countries(&pool),
        vec![
            (month(2026, 3), None, country("GB"), 5, false, 3),
            (month(2026, 4), None, country("GB"), 3, true, 4),
        ]
    );
    // Institution: {C,I} is the least institution mask in both months.
    assert_eq!(
        institutions(&pool),
        vec![
            (month(2026, 3), None, fixture.institution_id, 3, true, 1),
            (month(2026, 4), None, fixture.institution_id, 3, true, 4),
        ]
    );
    // Neither month has an undimensioned row or a single mask, so both
    // totals are ambiguous; nothing else is.
    assert!(totals(&pool).is_empty());
    assert_eq!(
        ambiguities(&pool),
        vec![
            (month(2026, 3), true, false, false, 3),
            (month(2026, 4), true, false, false, 5),
        ]
    );
}

#[test]
fn the_institution_projection_selects_the_unique_least_institution_representation() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    // March: {P,I}, {P,C,I} and {I}. {I} is least.
    day_delta(&pool, &fixture, DAY_ONE, PUB_INST, 3);
    day_delta(&pool, &fixture, DAY_ONE, PUB_GB_INST, 2);
    day_delta(&pool, &fixture, DAY_ONE, INST, 5);
    // April: {C,I} and {P,C,I}. {C,I} is least.
    day_delta(&pool, &fixture, APRIL_ONE, GB_INST, 3);
    day_delta(&pool, &fixture, APRIL_ONE, PUB_GB_INST, 2);
    apply_everything(&pool);

    assert_eq!(
        institutions(&pool),
        vec![
            (month(2026, 3), None, fixture.institution_id, 5, false, 3),
            (month(2026, 4), None, fixture.institution_id, 3, true, 4),
        ]
    );
    // Country in March: only {P,C,I} carries a country, so it is the least
    // and the publication is retained.
    assert_eq!(
        countries(&pool),
        vec![
            (
                month(2026, 3),
                Some(fixture.publication_id),
                country("GB"),
                2,
                true,
                2
            ),
            (month(2026, 4), None, country("GB"), 3, true, 4),
        ]
    );
    assert!(totals(&pool).is_empty());
    assert_eq!(
        ambiguities(&pool),
        vec![
            (month(2026, 3), true, false, false, 3),
            (month(2026, 4), true, false, false, 5),
        ]
    );
}

#[test]
fn incomparable_country_masks_are_country_ambiguous_while_the_total_stays_valid() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, AGG, 10);
    day_delta(&pool, &fixture, DAY_ONE, GB_INST, 3);
    day_delta(&pool, &fixture, DAY_ONE, PUB_GB, 2);
    apply_everything(&pool);

    // The aggregate keeps the total valid and independent of any dimension.
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 10, false, false, 1)]
    );
    // {C,I} and {P,C} are incomparable minima: no country row, and the
    // ambiguity watermark spans exactly those two rows.
    assert!(countries(&pool).is_empty());
    assert_eq!(
        ambiguities(&pool),
        vec![(month(2026, 3), false, true, false, 3)]
    );
    // Institution is unaffected: {C,I} is the only institution mask.
    assert_eq!(
        institutions(&pool),
        vec![(month(2026, 3), None, fixture.institution_id, 3, true, 2)]
    );
}

#[test]
fn incomparable_institution_masks_are_institution_ambiguous_while_the_total_stays_valid() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, AGG, 10);
    day_delta(&pool, &fixture, DAY_ONE, GB_INST, 3);
    day_delta(&pool, &fixture, DAY_ONE, PUB_INST, 2);
    apply_everything(&pool);

    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 10, false, false, 1)]
    );
    assert!(institutions(&pool).is_empty());
    assert_eq!(
        ambiguities(&pool),
        vec![(month(2026, 3), false, false, true, 3)]
    );
    assert_eq!(
        countries(&pool),
        vec![(month(2026, 3), None, country("GB"), 3, true, 2)]
    );
}

#[test]
fn a_month_can_carry_ambiguity_with_no_value_row_in_any_section() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    // {C,I}, {P,C} and {P,I}: no aggregate and three masks (total
    // ambiguous), incomparable country minima {C,I}/{P,C}, incomparable
    // institution minima {C,I}/{P,I}.
    day_delta(&pool, &fixture, DAY_ONE, GB_INST, 3);
    day_delta(&pool, &fixture, DAY_ONE, PUB_GB, 2);
    day_delta(&pool, &fixture, DAY_ONE, PUB_INST, 1);
    let frontier = apply_everything(&pool);

    assert_eq!(frontier, 3);
    assert!(totals(&pool).is_empty());
    assert!(countries(&pool).is_empty());
    assert!(institutions(&pool).is_empty());
    assert_eq!(
        ambiguities(&pool),
        vec![(month(2026, 3), true, true, true, 3)],
        "sparse ambiguity state exists on its own, for the later reader to honour"
    );
}

#[test]
fn different_daily_masks_in_one_month_are_resolved_per_day_and_then_summed() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    // The raw-month design was falsified on exactly this shape: day one is
    // an aggregate 10, day two is country-only 6 + 4. Raw compaction would
    // give 10; the resolved month is 20.
    day_delta(&pool, &fixture, DAY_ONE, AGG, 10);
    day_delta(&pool, &fixture, DAY_TWO, GB, 6);
    day_delta(&pool, &fixture, DAY_TWO, US, 4);
    apply_everything(&pool);

    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 20, true, false, 3)],
        "day two's country representation is a dependency of the whole monthly row"
    );
    assert_eq!(
        countries(&pool),
        vec![
            (month(2026, 3), None, country("GB"), 6, false, 2),
            (month(2026, 3), None, country("US"), 4, false, 3),
        ],
        "day one has no country representation and contributes no country value"
    );
    assert!(ambiguities(&pool).is_empty());
}

#[test]
fn null_and_publication_specific_monthly_contributions_coexist_and_are_additive() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, AGG, 10);
    day_delta(&pool, &fixture, DAY_TWO, PUB, 7);
    day_delta(&pool, &fixture, DAY_THREE, PUB, 3);
    apply_everything(&pool);

    // Two monthly rows, one per resolved publication identity. No
    // month-level precedence is re-run between them, and the
    // publication-specific row sums its two days.
    assert_eq!(
        totals(&pool),
        vec![
            (month(2026, 3), None, 10, false, false, 1),
            (
                month(2026, 3),
                Some(fixture.publication_id),
                10,
                false,
                false,
                3
            ),
        ]
    );
    assert!(countries(&pool).is_empty());
    assert!(ambiguities(&pool).is_empty());
}

// ---------------------------------------------------------------------------
// Transitions, revisions and retractions
// ---------------------------------------------------------------------------

#[test]
fn a_country_only_day_later_gains_an_aggregate_and_the_total_switches_to_it() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, GB, 6);
    apply_everything(&pool);
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 6, true, false, 1)]
    );
    assert_eq!(
        countries(&pool),
        vec![(month(2026, 3), None, country("GB"), 6, false, 1)]
    );

    day_delta(&pool, &fixture, DAY_ONE, AGG, 10);
    apply_everything(&pool);

    // The aggregate now feeds the total, so its value, dependency and
    // watermark all move; the country row is fed by the same row as before,
    // so its watermark stays at 1.
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 10, false, false, 2)]
    );
    assert_eq!(
        countries(&pool),
        vec![(month(2026, 3), None, country("GB"), 6, false, 1)]
    );
}

#[test]
fn an_aggregate_revision_and_retraction_flow_through_to_the_month() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    let record_id = day_delta(&pool, &fixture, DAY_ONE, AGG, 100);
    apply_everything(&pool);
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 100, false, false, 1)]
    );

    commit_revision_delta(&pool, &fixture, record_id, 2, 130, 100);
    apply_everything(&pool);
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 130, false, false, 2)]
    );

    // A retraction subtracts the whole applied value. The day row and the
    // monthly row are both retained at zero, because "counted, and zero" is
    // different from "never counted".
    commit_revision_delta(&pool, &fixture, record_id, 3, 0, 130);
    apply_everything(&pool);
    assert_eq!(projection(&pool)[0].value, 0);
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 0, false, false, 3)]
    );
}

#[test]
fn a_country_day_gaining_a_country_institution_row_becomes_ambiguous_until_an_aggregate_arrives() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, GB, 6);
    apply_everything(&pool);
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 6, true, false, 1)]
    );

    // {C} and {C,I} without an aggregate: the total is ambiguous; the
    // country row stays on {C} (least) and its watermark stays at 1; the
    // institution projection appears from {C,I}.
    day_delta(&pool, &fixture, DAY_ONE, GB_INST, 3);
    apply_everything(&pool);
    assert!(totals(&pool).is_empty());
    assert_eq!(
        ambiguities(&pool),
        vec![(month(2026, 3), true, false, false, 2)]
    );
    assert_eq!(
        countries(&pool),
        vec![(month(2026, 3), None, country("GB"), 6, false, 1)]
    );
    assert_eq!(
        institutions(&pool),
        vec![(month(2026, 3), None, fixture.institution_id, 3, true, 2)]
    );

    // An aggregate resolves the total, and a cleared ambiguity row is
    // removed rather than kept for its old watermark.
    day_delta(&pool, &fixture, DAY_ONE, AGG, 10);
    apply_everything(&pool);
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 10, false, false, 3)]
    );
    assert!(ambiguities(&pool).is_empty());
    assert_eq!(
        countries(&pool),
        vec![(month(2026, 3), None, country("GB"), 6, false, 1)]
    );
}

#[test]
fn a_publication_specific_revision_moves_only_its_own_monthly_row() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, AGG, 10);
    let record_id = day_delta(&pool, &fixture, DAY_TWO, PUB, 7);
    apply_everything(&pool);

    commit_revision_delta(&pool, &fixture, record_id, 2, 9, 7);
    apply_everything(&pool);
    assert_eq!(
        totals(&pool),
        vec![
            (month(2026, 3), None, 10, false, false, 1),
            (
                month(2026, 3),
                Some(fixture.publication_id),
                9,
                false,
                false,
                3
            ),
        ]
    );
}

#[test]
fn a_signed_downward_revision_reduces_the_month_without_wrapping() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    let record_id = day_delta(&pool, &fixture, DAY_ONE, AGG, 100);
    day_delta(&pool, &fixture, DAY_TWO, AGG, 5);
    apply_everything(&pool);
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 105, false, false, 2)]
    );

    commit_revision_delta(&pool, &fixture, record_id, 2, 70, 100);
    apply_everything(&pool);
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 75, false, false, 3)]
    );
}

#[test]
fn a_zero_valued_resolved_day_still_contributes_its_representation_and_watermark() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_TWO, GB, 4);
    let record_id = day_delta(&pool, &fixture, DAY_ONE, AGG, 5);
    commit_revision_delta(&pool, &fixture, record_id, 2, 0, 5);
    apply_everything(&pool);

    // Day one nets to zero within the batch and is retained. It still
    // resolves (aggregate), still contributes to the month, and its position
    // 3 is the monthly watermark: dropping zero rows would report 1.
    assert_eq!(
        projection(&pool)
            .iter()
            .map(|row| (row.day, row.value))
            .collect::<Vec<_>>(),
        vec![(day(DAY_ONE), 0), (day(DAY_TWO), 4)]
    );
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 4, true, false, 3)]
    );
}

#[test]
fn several_deltas_on_one_base_cell_in_one_batch_resolve_once() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    let record_id = day_delta(&pool, &fixture, DAY_ONE, AGG, 10);
    commit_revision_delta(&pool, &fixture, record_id, 2, 15, 10);
    day_delta(&pool, &fixture, DAY_ONE, AGG, 3);

    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 50).expect("claim");
    assert_eq!(claims.len(), 3);
    complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token).expect("completion");

    assert_eq!(projection(&pool).len(), 1);
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 18, false, false, 3)]
    );
}

// ---------------------------------------------------------------------------
// Row watermarks never exceed the frontier
// ---------------------------------------------------------------------------

#[test]
fn a_day_row_watermarked_above_the_frontier_fails_the_completion_closed() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, AGG, 10);
    apply_everything(&pool);
    let before = month_state(&pool);

    // Out-of-band damage: a day row claims a position that was never
    // applied. Deriving a monthly watermark from it would put derived
    // evidence above the frontier, so the completion refuses.
    exec(&pool, "UPDATE metric_rollup_work_day SET watermark = 999");
    day_delta(&pool, &fixture, DAY_TWO, AGG, 1);
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 1).expect("claim");
    let error = complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token)
        .expect_err("a day row above the frontier must block the completion");
    assert!(
        matches!(&error, ThothError::InternalError(message)
            if message.contains("watermarked above the frontier")),
        "unexpected failure: {error:?}"
    );
    assert_eq!(state(&pool).applied_through_sequence, 1);
    assert_eq!(deltas(&pool)[1].status, "CLAIMED");
    assert_eq!(projection(&pool).len(), 1, "the day update rolled back");
    assert_eq!(
        month_state(&pool),
        before,
        "and so did the monthly recomputation"
    );

    // Repairing the damage lets the same token complete.
    exec(&pool, "UPDATE metric_rollup_work_day SET watermark = 1");
    complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token).expect("completion");
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 11, false, false, 2)]
    );
}

// ---------------------------------------------------------------------------
// Fixed-statement set-wise maintenance
// ---------------------------------------------------------------------------

#[test]
fn the_maintenance_issues_the_same_nine_monthly_and_four_yearly_statements_for_1_10_and_50_keys() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    let (logged, log) = logging_pool();
    assert_eq!(MONTH_MAINTENANCE_STATEMENT_COUNT, 9);
    assert_eq!(MONTH_MAINTENANCE_STATEMENTS.len(), 9);
    assert_eq!(YEAR_MAINTENANCE_STATEMENT_COUNT, 4);
    assert_eq!(YEAR_MAINTENANCE_STATEMENTS.len(), 4);

    let mut next_month = 0;
    for keys in [1_u32, 10, 50] {
        for _ in 0..keys {
            day_delta(
                &pool,
                &fixture,
                ymd(distinct_month(next_month)),
                AGG,
                i64::from(next_month) + 1,
            );
            next_month += 1;
        }
        log.lock().expect("statement log").clear();
        let claims = claim_metric_rollup_deltas(&logged, CLAIMANT, 50).expect("claim");
        assert_eq!(claims.len(), keys as usize);
        complete_metric_rollup_deltas(&logged, CLAIMANT, claims[0].claim_token)
            .expect("completion");

        // Exactly the nine fixed statements, once each, in order, whatever
        // the number of distinct affected month keys; the day layer's
        // per-delta pair grows with the batch as approved.
        assert_eq!(
            captured_month_statements(&log),
            (0..MONTH_MAINTENANCE_STATEMENT_COUNT).collect::<Vec<_>>(),
            "{keys} affected keys must issue exactly the nine monthly statements"
        );
        // And the four fixed yearly statements, once each, in order, after
        // the monthly ones, whatever the number of distinct years touched.
        assert_eq!(
            captured_year_statements(&log),
            (0..YEAR_MAINTENANCE_STATEMENT_COUNT).collect::<Vec<_>>(),
            "{keys} affected keys must issue exactly the four yearly statements"
        );
        let statements = captured(&log);
        let last_month = statements
            .iter()
            .rposition(|text| {
                MONTH_MAINTENANCE_STATEMENTS
                    .iter()
                    .any(|statement| text.starts_with(statement))
            })
            .expect("a monthly statement");
        let first_year = statements
            .iter()
            .position(|text| {
                YEAR_MAINTENANCE_STATEMENTS
                    .iter()
                    .any(|statement| text.starts_with(statement))
            })
            .expect("a yearly statement");
        assert!(last_month < first_year, "{keys} keys: yearly after monthly");
        assert_eq!(captured_day_statements(&log), 2 * keys as usize);
    }
    assert_eq!(month_rows(&pool).len(), 61);
    assert_eq!(state(&pool).applied_through_sequence, 61);
    assert_eq!(year_state(&pool), oracle_year_state(&projection(&pool)));
}

#[test]
fn fifty_deltas_into_one_month_key_recompute_it_once() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    let (logged, log) = logging_pool();
    for index in 0..50 {
        day_delta(
            &pool,
            &fixture,
            (2026, 3, index % 25 + 1),
            if index % 2 == 0 { AGG } else { GB },
            i64::from(index) + 1,
        );
    }

    let claims = claim_metric_rollup_deltas(&logged, CLAIMANT, 50).expect("claim");
    assert_eq!(claims.len(), 50);
    complete_metric_rollup_deltas(&logged, CLAIMANT, claims[0].claim_token).expect("completion");

    assert_eq!(
        captured_month_statements(&log),
        (0..MONTH_MAINTENANCE_STATEMENT_COUNT).collect::<Vec<_>>()
    );
    assert_eq!(
        captured_year_statements(&log),
        (0..YEAR_MAINTENANCE_STATEMENT_COUNT).collect::<Vec<_>>()
    );
    // Every day holds an aggregate and a country row, so the aggregate is
    // authoritative on each: the month is the sum of the odd positions'
    // values, 1 + 3 + ... + 49 = 625, and the country rows sum the rest.
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, 625, false, false, 49)]
    );
    assert_eq!(
        countries(&pool),
        vec![(month(2026, 3), None, country("GB"), 650, false, 50)]
    );
    // The one year key regroups the one monthly country row.
    assert_eq!(
        country_years(&pool),
        vec![(month(2026, 1), None, country("GB"), 650, false, 50)]
    );
    assert_eq!(institution_years(&pool), Vec::new());
    assert_eq!(state(&pool).applied_through_sequence, 50);
}

// ---------------------------------------------------------------------------
// Atomicity, replay and overflow
// ---------------------------------------------------------------------------

#[test]
fn a_monthly_recomputation_failure_rolls_back_day_month_delta_and_frontier_state() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    // One batch that feeds all four monthly tables: a country day, an
    // institution day, and a day whose two masks are total-ambiguous.
    day_delta(&pool, &fixture, DAY_ONE, GB, 6);
    day_delta(&pool, &fixture, DAY_TWO, INST, 4);
    day_delta(&pool, &fixture, DAY_THREE, GB, 1);
    day_delta(&pool, &fixture, DAY_THREE, INST, 1);
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 50).expect("claim");
    let token = claims[0].claim_token;

    for table in DERIVED_TABLES {
        {
            let _injected = FailingTrigger::install(&pool, "BEFORE INSERT", table, None);
            complete_metric_rollup_deltas(&pool, CLAIMANT, token)
                .expect_err("a failing monthly or yearly write must fail the completion");
        }
        assert!(
            projection(&pool).is_empty(),
            "{table}: the day updates must roll back with the derived-state failure"
        );
        assert_eq!(month_state(&pool), MonthState::default(), "{table}");
        assert_eq!(year_state(&pool), YearState::default(), "{table}");
        assert_eq!(state(&pool).applied_through_sequence, 0, "{table}");
        assert!(
            deltas(&pool)
                .iter()
                .all(|row| row.status == "CLAIMED" && row.applied_at.is_none()),
            "{table}: every delta stays claimed and retryable"
        );
    }

    // With the injections removed, the same token applies the batch.
    complete_metric_rollup_deltas(&pool, CLAIMANT, token).expect("the retry succeeds");
    assert_eq!(projection(&pool).len(), 4);
    let settled = month_state(&pool);
    assert_eq!(settled.totals.len(), 1);
    assert_eq!(settled.countries.len(), 1);
    assert_eq!(settled.institutions.len(), 1);
    assert_eq!(settled.ambiguity.len(), 1);
    let settled_years = year_state(&pool);
    assert_eq!(settled_years, oracle_year_state(&projection(&pool)));
    assert_eq!(settled_years.countries.len(), 1);
    assert_eq!(settled_years.institutions.len(), 1);
    assert_eq!(state(&pool).applied_through_sequence, 4);

    // A later batch failing in a keyed monthly or yearly delete leaves the
    // earlier monthly and yearly state, the day rows and the frontier
    // exactly as they were.
    let day_rows = projection(&pool);
    day_delta(&pool, &fixture, DAY_ONE, AGG, 20);
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 50).expect("claim");
    for table in [
        "metric_rollup_work_month",
        "metric_rollup_work_country_year",
        "metric_rollup_work_institution_year",
    ] {
        {
            let _injected = FailingTrigger::install(&pool, "BEFORE DELETE", table, None);
            complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token)
                .expect_err("a failing derived-state delete must fail the completion");
        }
        assert_eq!(projection(&pool), day_rows, "{table}");
        assert_eq!(month_state(&pool), settled, "{table}");
        assert_eq!(year_state(&pool), settled_years, "{table}");
        assert_eq!(state(&pool).applied_through_sequence, 4, "{table}");
        assert_eq!(deltas(&pool)[4].status, "CLAIMED", "{table}");
    }
}

#[test]
fn a_timeout_after_commit_replay_rewrites_no_monthly_row() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, AGG, 10);
    day_delta(&pool, &fixture, DAY_ONE, GB, 6);
    day_delta(&pool, &fixture, DAY_TWO, GB_INST, 3);
    day_delta(&pool, &fixture, DAY_TWO, PUB_GB, 2);
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 50).expect("claim");
    let token = claims[0].claim_token;
    let first = complete_metric_rollup_deltas(&pool, CLAIMANT, token).expect("completion");

    // The surrogate ids are part of the snapshot: a replay that deleted and
    // reinserted the same logical rows would change them.
    let days = projection(&pool);
    let months = month_rows(&pool);
    let countries_before = country_rows(&pool);
    let institutions_before = institution_rows(&pool);
    let ambiguity_before = ambiguity_rows(&pool);
    let country_years_before = country_year_rows(&pool);
    let institution_years_before = institution_year_rows(&pool);
    assert_eq!(months.len(), 1);
    assert_eq!(ambiguity_before.len(), 1);
    assert!(!country_years_before.is_empty() && !institution_years_before.is_empty());

    for _ in 0..2 {
        let replay = complete_metric_rollup_deltas(&pool, CLAIMANT, token).expect("replay");
        assert_eq!(replay, first);
    }
    assert_eq!(projection(&pool), days);
    assert_eq!(month_rows(&pool), months);
    assert_eq!(country_rows(&pool), countries_before);
    assert_eq!(institution_rows(&pool), institutions_before);
    assert_eq!(ambiguity_rows(&pool), ambiguity_before);
    assert_eq!(country_year_rows(&pool), country_years_before);
    assert_eq!(institution_year_rows(&pool), institution_years_before);
    assert_eq!(state(&pool).applied_through_sequence, 4);
}

#[test]
fn a_monthly_sum_that_overflows_a_bigint_fails_closed_and_changes_nothing() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, AGG, i64::MAX);
    apply_everything(&pool);
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, i64::MAX, false, false, 1)]
    );

    // A second day of the same month is fine for the day layer, whose
    // checked arithmetic only sees its own row, and overflows only when the
    // month is summed. That overflow surfaces from PostgreSQL's own cast
    // and aborts the whole batch.
    day_delta(&pool, &fixture, DAY_TWO, AGG, 1);
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 1).expect("claim");
    let error = complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token)
        .expect_err("an overflowing monthly sum must fail closed");
    assert!(
        rejection(&error)
            .starts_with("Recomputing the monthly projections for this batch would overflow"),
        "unexpected rejection: {error:?}"
    );
    assert_eq!(projection(&pool).len(), 1, "the day row is not applied");
    assert_eq!(
        totals(&pool),
        vec![(month(2026, 3), None, i64::MAX, false, false, 1)]
    );
    assert_eq!(state(&pool).applied_through_sequence, 1);
    assert_eq!(deltas(&pool)[1].status, "CLAIMED");
}

// ---------------------------------------------------------------------------
// Fixed-seed differential and incremental/rebuild equality
// ---------------------------------------------------------------------------

/// Seed the fixed-seed differential fixture over the shared fixture: two
/// works, three months, fourteen days each, zero to three rows per base cell
/// over every one of the eight masks, then a revision (possibly to zero) on
/// about a quarter of the records. Returns the pinned cardinality label.
fn seed_differential_fixture(pool: &PgPool, fixture: &RecordFixture) -> String {
    let other_work = insert_extra_work(pool, fixture);
    let works = [
        (
            fixture.work_id,
            [
                fixture.publication_id,
                insert_extra_publication(pool, fixture.work_id, "Paperback"),
            ],
        ),
        (
            other_work,
            [
                insert_extra_publication(pool, other_work, "PDF"),
                insert_extra_publication(pool, other_work, "Paperback"),
            ],
        ),
    ];
    let countries = ["GB", "US", "DE"];
    let institutions = [fixture.institution_id, insert_extra_institution(pool)];

    let mut generator = Generator(DIFFERENTIAL_SEED);
    let mut records: Vec<(Uuid, i64)> = Vec::new();
    for (work_id, publications) in works {
        for month_index in 1..=3 {
            for day_of_month in 1..=14 {
                let on = NaiveDate::from_ymd_opt(2026, month_index, day_of_month).expect("a day");
                let rows = match generator.below(20) {
                    0..=4 => 0,
                    5..=12 => 1,
                    13..=17 => 2,
                    _ => 3,
                };
                for _ in 0..rows {
                    let mask = generator.below(8) as u8;
                    let dimensions = CellDimensions {
                        publication_id: (mask & 4 != 0)
                            .then(|| publications[generator.below(2) as usize]),
                        country_code: (mask & 2 != 0)
                            .then(|| countries[generator.below(3) as usize]),
                        institution_id: (mask & 1 != 0)
                            .then(|| institutions[generator.below(2) as usize]),
                    };
                    let value = 1 + generator.below(100) as i64;
                    let record_id =
                        commit_cell_delta(pool, fixture, work_id, on, dimensions, value);
                    records.push((record_id, value));
                }
            }
        }
    }
    let mut revisions = 0;
    for (record_id, value) in records.clone() {
        if generator.below(4) == 0 {
            let new_value = generator.below(121) as i64;
            commit_revision_delta(pool, fixture, record_id, 2, new_value, value);
            revisions += 1;
        }
    }
    let delta_count = deltas(pool).len();
    let cardinality = format!(
        "seed {DIFFERENTIAL_SEED}: {} records, {revisions} revisions, {delta_count} deltas",
        records.len()
    );
    // Pinned so a change to the generator or the seed is visible.
    assert_eq!(
        (records.len(), revisions, delta_count),
        (120, 33, 153),
        "{cardinality}"
    );
    cardinality
}

#[test]
fn a_fixed_seed_differential_matches_the_per_day_oracle_and_a_fresh_rebuild() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    let cardinality = seed_differential_fixture(&pool, &fixture);
    let delta_count = deltas(&pool).len();

    let frontier = apply_everything(&pool);
    assert_eq!(frontier, delta_count as i64);
    let days = projection(&pool);
    let expected = oracle_month_state(&days);
    let incremental = month_state(&pool);
    assert_eq!(
        incremental, expected,
        "{cardinality}: incremental state vs oracle"
    );
    assert_watermarks_within(&incremental, frontier);
    assert!(
        !incremental.ambiguity.is_empty() && !incremental.countries.is_empty(),
        "{cardinality}: the fixture must exercise ambiguity and country rows"
    );
    // The yearly state maintained by the same completions equals the
    // per-day oracle regrouped by calendar year, with publication-bearing
    // rows, true dependency flags and distinct watermarks all exercised.
    let expected_years = oracle_year_state(&days);
    let incremental_years = year_state(&pool);
    assert_eq!(
        incremental_years, expected_years,
        "{cardinality}: incremental yearly state vs oracle"
    );
    assert_year_watermarks_within(&incremental_years, frontier);
    assert!(
        expected_years
            .countries
            .keys()
            .any(|identity| identity.1.is_some())
            && expected_years.countries.values().any(|value| value.1)
            && expected_years
                .countries
                .values()
                .map(|value| value.2)
                .collect::<BTreeSet<_>>()
                .len()
                > 1,
        "{cardinality}: the fixture must exercise publication identity, flags and watermarks"
    );

    // A fresh rebuild from the work-day projection alone reproduces the
    // incrementally maintained state exactly, watermarks included, and
    // returns the frontier it corresponds to.
    let rebuilt_frontier = rebuild_month_projections(&pool).expect("rebuild");
    assert_eq!(rebuilt_frontier, frontier);
    let rebuilt = month_state(&pool);
    assert_eq!(
        rebuilt, incremental,
        "{cardinality}: rebuild vs incremental"
    );
    assert_eq!(rebuilt, expected, "{cardinality}: rebuild vs oracle");
    assert_eq!(
        year_state(&pool),
        incremental_years,
        "{cardinality}: yearly rebuild vs incremental"
    );
    assert_eq!(
        projection(&pool),
        days,
        "the rebuild reads and never writes day rows"
    );
    assert_eq!(state(&pool).applied_through_sequence, frontier);
}

#[test]
fn a_rebuild_refuses_a_day_row_watermarked_above_the_durable_frontier() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, AGG, 10);
    apply_everything(&pool);
    let before = month_state(&pool);

    let years_before = year_state(&pool);

    exec(&pool, "UPDATE metric_rollup_work_day SET watermark = 5");
    let error = rebuild_month_projections(&pool).expect_err("the rebuild must refuse");
    assert!(
        matches!(&error, ThothError::InternalError(message)
            if message.contains("watermarked above the durable frontier")),
        "unexpected failure: {error:?}"
    );
    assert_eq!(month_state(&pool), before, "a refused rebuild is a no-op");
    assert_eq!(year_state(&pool), years_before);
}

// ---------------------------------------------------------------------------
// Migration: schema, constraints, populated forward, revert and reapply
// ---------------------------------------------------------------------------

/// Revert migrations until the `MET-WP4-03A` monthly migration itself has
/// been reverted.
fn revert_through_month_migration(connection: &mut PgConnection) -> Result<(), String> {
    loop {
        let reverted = connection
            .revert_last_migration(MIGRATIONS)
            .map_err(|error| error.to_string())?;
        if reverted.to_string() == MET_WP4_03A_MIGRATION_VERSION {
            return Ok(());
        }
    }
}

fn table_exists(pool: &PgPool, table: &str) -> bool {
    scalar_i64(
        pool,
        &format!(
            "(SELECT COUNT(*) FROM pg_class \
              WHERE relnamespace = 'public'::regnamespace \
                AND relkind = 'r' AND relname = '{table}')"
        ),
    ) == 1
}

/// Revert the monthly migration, run `work` against the pre-03A schema,
/// then reapply it and return the reapplication result.
fn with_pre_03a_schema<F>(pool: &PgPool, work: F) -> Result<(), String>
where
    F: FnOnce(&PgPool),
{
    let mut connection =
        PgConnection::establish(&test_db_url()).expect("Failed to connect to the test database");
    revert_through_month_migration(&mut connection)
        .expect("the monthly migration must revert on derived-only state");
    for table in MONTH_TABLES {
        assert!(
            !table_exists(pool, table),
            "{table} must be dropped by the revert"
        );
    }
    work(pool);
    connection
        .run_pending_migrations(MIGRATIONS)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn columns(pool: &PgPool, table: &str) -> Vec<(String, String, String)> {
    #[derive(diesel::QueryableByName)]
    struct Column {
        #[diesel(sql_type = diesel::sql_types::Text)]
        column_name: String,
        #[diesel(sql_type = diesel::sql_types::Text)]
        data_type: String,
        #[diesel(sql_type = diesel::sql_types::Text)]
        is_nullable: String,
    }
    let mut connection = pool.get().expect("Failed to get DB connection");
    sql_query(
        "SELECT column_name::text, data_type::text, is_nullable::text \
         FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = $1 \
         ORDER BY ordinal_position",
    )
    .bind::<diesel::sql_types::Text, _>(table)
    .load::<Column>(&mut connection)
    .expect("Failed to read the columns")
    .into_iter()
    .map(|column| (column.column_name, column.data_type, column.is_nullable))
    .collect()
}

fn owned(shape: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
    shape
        .iter()
        .map(|(name, data_type, nullable)| {
            (
                name.to_string(),
                data_type.to_string(),
                nullable.to_string(),
            )
        })
        .collect()
}

#[test]
fn the_month_migration_creates_exactly_the_four_empty_tables_with_the_approved_columns() {
    let (_guard, pool) = setup_registry_db();
    for table in MONTH_TABLES {
        assert!(table_exists(&pool, table));
        assert_eq!(
            scalar_i64(&pool, &format!("(SELECT COUNT(*) FROM {table})")),
            0,
            "the migration must populate nothing in {table}"
        );
    }
    assert_eq!(
        columns(&pool, "metric_rollup_work_month"),
        owned(&[
            ("rollup_work_month_id", "uuid", "NO"),
            ("work_id", "uuid", "NO"),
            ("publication_id", "uuid", "YES"),
            ("platform_id", "uuid", "NO"),
            ("measure_id", "uuid", "NO"),
            ("month_start", "date", "NO"),
            ("value", "bigint", "NO"),
            ("requires_country_coverage", "boolean", "NO"),
            ("requires_institution_coverage", "boolean", "NO"),
            ("watermark", "bigint", "NO"),
        ])
    );
    assert_eq!(
        columns(&pool, "metric_rollup_work_country_month"),
        owned(&[
            ("rollup_work_country_month_id", "uuid", "NO"),
            ("work_id", "uuid", "NO"),
            ("publication_id", "uuid", "YES"),
            ("platform_id", "uuid", "NO"),
            ("measure_id", "uuid", "NO"),
            ("month_start", "date", "NO"),
            ("country_code", "character", "NO"),
            ("value", "bigint", "NO"),
            ("requires_institution_coverage", "boolean", "NO"),
            ("watermark", "bigint", "NO"),
        ])
    );
    assert_eq!(
        columns(&pool, "metric_rollup_work_institution_month"),
        owned(&[
            ("rollup_work_institution_month_id", "uuid", "NO"),
            ("work_id", "uuid", "NO"),
            ("publication_id", "uuid", "YES"),
            ("platform_id", "uuid", "NO"),
            ("measure_id", "uuid", "NO"),
            ("month_start", "date", "NO"),
            ("institution_id", "uuid", "NO"),
            ("value", "bigint", "NO"),
            ("requires_country_coverage", "boolean", "NO"),
            ("watermark", "bigint", "NO"),
        ])
    );
    assert_eq!(
        columns(&pool, "metric_rollup_work_month_ambiguity"),
        owned(&[
            ("rollup_work_month_ambiguity_id", "uuid", "NO"),
            ("work_id", "uuid", "NO"),
            ("platform_id", "uuid", "NO"),
            ("measure_id", "uuid", "NO"),
            ("month_start", "date", "NO"),
            ("total_ambiguous", "boolean", "NO"),
            ("country_ambiguous", "boolean", "NO"),
            ("institution_ambiguous", "boolean", "NO"),
            ("watermark", "bigint", "NO"),
        ])
    );
}

#[test]
fn the_month_tables_carry_exactly_the_approved_constraints_and_no_secondary_index() {
    let (_guard, pool) = setup_registry_db();

    assert_eq!(
        check_constraint_names(&pool, "metric_rollup_work_month"),
        vec![
            "metric_rollup_work_month_month_start_check".to_string(),
            "metric_rollup_work_month_watermark_check".to_string(),
        ]
    );
    assert_eq!(
        check_constraint_names(&pool, "metric_rollup_work_country_month"),
        vec![
            "metric_rollup_work_country_month_country_code_check".to_string(),
            "metric_rollup_work_country_month_month_start_check".to_string(),
            "metric_rollup_work_country_month_watermark_check".to_string(),
        ]
    );
    assert_eq!(
        check_constraint_names(&pool, "metric_rollup_work_institution_month"),
        vec![
            "metric_rollup_work_institution_month_month_start_check".to_string(),
            "metric_rollup_work_institution_month_watermark_check".to_string(),
        ]
    );
    assert_eq!(
        check_constraint_names(&pool, "metric_rollup_work_month_ambiguity"),
        vec![
            "metric_rollup_work_month_ambiguity_flags_check".to_string(),
            "metric_rollup_work_month_ambiguity_month_start_check".to_string(),
            "metric_rollup_work_month_ambiguity_watermark_check".to_string(),
        ]
    );

    // Non-cascading foreign keys to exactly the represented entities.
    for (table, parents) in [
        (
            "metric_rollup_work_month",
            vec!["metric_measure", "metric_platform", "publication", "work"],
        ),
        (
            "metric_rollup_work_country_month",
            vec!["metric_measure", "metric_platform", "publication", "work"],
        ),
        (
            "metric_rollup_work_institution_month",
            vec![
                "institution",
                "metric_measure",
                "metric_platform",
                "publication",
                "work",
            ],
        ),
        (
            "metric_rollup_work_month_ambiguity",
            vec!["metric_measure", "metric_platform", "work"],
        ),
    ] {
        let keys = foreign_keys(&pool, table);
        let mut referenced: Vec<String> = keys
            .iter()
            .map(|(_, definition)| {
                definition
                    .split("REFERENCES ")
                    .nth(1)
                    .and_then(|rest| rest.split('(').next())
                    .expect("a referenced table")
                    .to_string()
            })
            .collect();
        referenced.sort();
        assert_eq!(referenced, parents, "{table} foreign keys: {keys:?}");
        for (name, definition) in &keys {
            assert!(
                !definition.contains("ON DELETE"),
                "{name} must stay non-cascading: {definition}"
            );
        }
    }

    // Exactly the primary-key index and the logical identity index; no
    // secondary performance index, per the accepted benchmark.
    for (table, identity) in [
        (
            "metric_rollup_work_month",
            "metric_rollup_work_month_identity_key",
        ),
        (
            "metric_rollup_work_country_month",
            "metric_rollup_work_country_month_identity_key",
        ),
        (
            "metric_rollup_work_institution_month",
            "metric_rollup_work_institution_month_identity_key",
        ),
        (
            "metric_rollup_work_month_ambiguity",
            "metric_rollup_work_month_ambiguity_identity_key",
        ),
    ] {
        assert_eq!(
            index_names(&pool, table),
            vec![identity.to_string(), format!("{table}_pkey")],
            "{table} must carry exactly its primary-key and identity indexes"
        );
        let definition = index_definition(&pool, table, identity);
        assert!(definition.contains("UNIQUE"), "{identity}: {definition}");
        if table != "metric_rollup_work_month_ambiguity" {
            assert!(
                definition.contains("NULLS NOT DISTINCT"),
                "{identity} must treat an absent publication as a value: {definition}"
            );
        }
    }
}

#[test]
fn the_month_identities_and_constraints_reject_malformed_and_duplicate_rows() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    let (work, platform, measure, institution) = (
        fixture.work_id,
        fixture.platform_id,
        fixture.measure_id,
        fixture.institution_id,
    );

    let attempt = |statement: String| -> Result<usize, DieselError> {
        let mut connection = pool.get().expect("Failed to get DB connection");
        sql_query(statement).execute(&mut connection)
    };
    let total = |month_start: &str, value: i64, watermark: i64| {
        format!(
            "INSERT INTO metric_rollup_work_month (work_id, publication_id, platform_id, \
                 measure_id, month_start, value, requires_country_coverage, \
                 requires_institution_coverage, watermark) \
             VALUES ('{work}', NULL, '{platform}', '{measure}', '{month_start}', {value}, \
                     false, false, {watermark})"
        )
    };
    let country_row = |code: &str| {
        format!(
            "INSERT INTO metric_rollup_work_country_month (work_id, publication_id, \
                 platform_id, measure_id, month_start, country_code, value, \
                 requires_institution_coverage, watermark) \
             VALUES ('{work}', NULL, '{platform}', '{measure}', '2026-03-01', '{code}', 1, \
                     false, 1)"
        )
    };
    let institution_row = format!(
        "INSERT INTO metric_rollup_work_institution_month (work_id, publication_id, \
             platform_id, measure_id, month_start, institution_id, value, \
             requires_country_coverage, watermark) \
         VALUES ('{work}', NULL, '{platform}', '{measure}', '2026-03-01', '{institution}', 1, \
                 false, 1)"
    );
    let ambiguity_row = |flags: &str| {
        format!(
            "INSERT INTO metric_rollup_work_month_ambiguity (work_id, platform_id, measure_id, \
                 month_start, total_ambiguous, country_ambiguous, institution_ambiguous, \
                 watermark) \
             VALUES ('{work}', '{platform}', '{measure}', '2026-03-01', {flags}, 1)"
        )
    };

    attempt(total("2026-03-01", 1, 1)).expect("a well-formed total row");
    attempt(country_row("GB")).expect("a well-formed country row");
    attempt(institution_row.clone()).expect("a well-formed institution row");
    attempt(ambiguity_row("true, false, false")).expect("a well-formed ambiguity row");

    // Logical identities, with an absent publication treated as a value.
    for (label, statement) in [
        (
            "a duplicate NULL-publication total",
            total("2026-03-01", 2, 2),
        ),
        ("a duplicate country row", country_row("GB")),
        ("a duplicate institution row", institution_row.clone()),
        (
            "a duplicate ambiguity row",
            ambiguity_row("false, true, false"),
        ),
    ] {
        let result = attempt(statement);
        assert!(
            matches!(
                result,
                Err(DieselError::DatabaseError(
                    DatabaseErrorKind::UniqueViolation,
                    _
                ))
            ),
            "{label} must be rejected, got {result:?}"
        );
    }
    // CHECK constraints.
    for (label, statement) in [
        (
            "a month_start that is not the first of its month",
            total("2026-04-02", 1, 1),
        ),
        ("a zero watermark", total("2026-04-01", 1, 0)),
        ("a negative watermark", total("2026-05-01", 1, -1)),
        ("a lowercase country code", country_row("gb")),
        ("a one-letter country code", country_row("G")),
        ("a digit in a country code", country_row("G1")),
        ("an ambiguity row with no true flag", {
            let mut statement = ambiguity_row("false, false, false");
            statement = statement.replace("'2026-03-01'", "'2026-04-01'");
            statement
        }),
    ] {
        let result = attempt(statement);
        assert!(
            matches!(
                result,
                Err(DieselError::DatabaseError(
                    DatabaseErrorKind::CheckViolation,
                    _
                ))
            ),
            "{label} must be rejected, got {result:?}"
        );
    }
    // A three-letter code never reaches the CHECK: the `character(2)` column
    // itself refuses it.
    let result = attempt(country_row("GBR"));
    assert!(
        matches!(&result, Err(DieselError::DatabaseError(_, info))
            if info.message().contains("too long for type character(2)")),
        "a three-letter country code must be rejected, got {result:?}"
    );
    // A signed value is accepted; a NULL publication and a specific one are
    // distinct identities.
    attempt(total("2026-06-01", -5, 3)).expect("a negative monthly value");
    attempt(format!(
        "INSERT INTO metric_rollup_work_month (work_id, publication_id, platform_id, \
             measure_id, month_start, value, requires_country_coverage, \
             requires_institution_coverage, watermark) \
         VALUES ('{work}', '{}', '{platform}', '{measure}', '2026-03-01', 1, false, false, 1)",
        fixture.publication_id
    ))
    .expect("a publication-specific row beside the NULL-publication row");

    // Foreign keys: unknown parents are rejected, and a parent still
    // referenced cannot be deleted.
    let result = attempt(format!(
        "INSERT INTO metric_rollup_work_month (work_id, publication_id, platform_id, \
             measure_id, month_start, value, requires_country_coverage, \
             requires_institution_coverage, watermark) \
         VALUES ('{}', NULL, '{platform}', '{measure}', '2026-07-01', 1, false, false, 1)",
        Uuid::new_v4()
    ));
    assert!(
        matches!(
            result,
            Err(DieselError::DatabaseError(
                DatabaseErrorKind::ForeignKeyViolation,
                _
            ))
        ),
        "an unknown work must be rejected, got {result:?}"
    );
    let result = delete_row(&pool, "institution", "institution_id", institution);
    assert!(
        matches!(
            result,
            Err(DieselError::DatabaseError(
                DatabaseErrorKind::ForeignKeyViolation,
                _
            ))
        ),
        "deleting a referenced institution must be restricted, got {result:?}"
    );
}

#[test]
fn the_month_migration_applies_over_populated_pre_03a_state_and_a_rebuild_populates_it() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");

    // Applied work-day history as it would exist before MET-WP4-03A: day
    // rows and an advanced frontier, written directly as derived state.
    let seeded = |pool: &PgPool| {
        let (work, publication, platform, measure, institution) = (
            fixture.work_id,
            fixture.publication_id,
            fixture.platform_id,
            fixture.measure_id,
            fixture.institution_id,
        );
        for (day_of_month, publication_id, country_code, institution_id, value, watermark) in [
            (
                1,
                "NULL".to_string(),
                "NULL".to_string(),
                "NULL".to_string(),
                10,
                1,
            ),
            (
                1,
                "NULL".to_string(),
                "'GB'".to_string(),
                "NULL".to_string(),
                6,
                2,
            ),
            (
                2,
                format!("'{publication}'"),
                "'US'".to_string(),
                "NULL".to_string(),
                4,
                3,
            ),
            (
                3,
                "NULL".to_string(),
                "'GB'".to_string(),
                format!("'{institution}'"),
                2,
                4,
            ),
            (
                3,
                "NULL".to_string(),
                "NULL".to_string(),
                format!("'{institution}'"),
                1,
                5,
            ),
        ] {
            exec(
                pool,
                &format!(
                    "INSERT INTO metric_rollup_work_day (work_id, publication_id, platform_id, \
                         measure_id, day, country_code, institution_id, value, watermark) \
                     VALUES ('{work}', {publication_id}, '{platform}', '{measure}', \
                             '2026-03-0{day_of_month}', {country_code}, {institution_id}, \
                             {value}, {watermark})"
                ),
            );
        }
        exec(
            pool,
            "UPDATE metric_rollup_work_day_state \
             SET next_sequence = 6, applied_through_sequence = 5",
        );
    };
    with_pre_03a_schema(&pool, seeded).expect("the migration must apply over populated state");

    // The forward migration touched no day row, no state and created empty
    // monthly tables.
    let days = projection(&pool);
    assert_eq!(days.len(), 5);
    assert_eq!(state(&pool).applied_through_sequence, 5);
    assert_eq!(state(&pool).next_sequence, 6);
    assert_eq!(month_state(&pool), MonthState::default());

    // The separately authorized historical rebuild is what populates them,
    // from the work-day projection alone, to exactly the oracle's state.
    let frontier = rebuild_month_projections(&pool).expect("rebuild");
    assert_eq!(frontier, 5);
    let rebuilt = month_state(&pool);
    assert_eq!(rebuilt, oracle_month_state(&days));
    // Day one: the aggregate is the total. Day two: one {P,C} mask, so a
    // publication-specific total that depends on country coverage. Day
    // three: {C,I} beside {I} is total-ambiguous.
    assert_eq!(
        totals(&pool),
        vec![
            (month(2026, 3), None, 10, false, false, 1),
            (
                month(2026, 3),
                Some(fixture.publication_id),
                4,
                true,
                false,
                3
            ),
        ]
    );
    // Country: day one's {C} row and day three's {C,I} row (its least
    // country mask) are additive into one GB row that depends on
    // institution coverage; day two's {P,C} row keeps its publication.
    assert_eq!(
        countries(&pool),
        vec![
            (month(2026, 3), None, country("GB"), 8, true, 4),
            (
                month(2026, 3),
                Some(fixture.publication_id),
                country("US"),
                4,
                false,
                3
            ),
        ]
    );
    assert_eq!(
        institutions(&pool),
        vec![(month(2026, 3), None, fixture.institution_id, 1, false, 5)],
        "day three's {{I}} row is the least institution mask"
    );
    assert_eq!(
        ambiguities(&pool),
        vec![(month(2026, 3), true, false, false, 5)]
    );
    assert_eq!(projection(&pool), days);
}

#[test]
fn the_month_migration_reverts_only_the_derived_tables_and_reapplies_empty() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, AGG, 10);
    day_delta(&pool, &fixture, DAY_TWO, GB, 6);
    day_delta(&pool, &fixture, DAY_TWO, INST, 4);
    apply_everything(&pool);
    let days = projection(&pool);
    let rollup_deltas = deltas(&pool);
    let frontier = state(&pool);
    let incremental = month_state(&pool);
    assert!(!incremental.totals.is_empty() && !incremental.ambiguity.is_empty());

    // apply -> revert -> apply, then once more, with derived monthly rows
    // present: the downgrade drops only the four derived tables, leaves the
    // work-day projection, the deltas and the frontier untouched, and the
    // reapplication recreates the tables empty.
    for _ in 0..2 {
        with_pre_03a_schema(&pool, |pool| {
            assert_eq!(projection(pool), days);
            assert_eq!(deltas(pool), rollup_deltas);
            assert_eq!(state(pool), frontier);
            assert!(table_exists(pool, "metric_rollup_work_day"));
            assert!(table_exists(pool, "metric_rollup_work_day_state"));
            assert_eq!(
                scalar_i64(
                    pool,
                    "(SELECT COUNT(*) FROM pg_trigger \
                      WHERE tgrelid = 'public.metric_rollup_delta'::regclass \
                        AND NOT tgisinternal)"
                ),
                1,
                "the MET-WP4-01 allocation trigger survives the revert"
            );
        })
        .expect("the monthly migration must reapply");
        for table in MONTH_TABLES {
            assert!(table_exists(&pool, table));
        }
        assert_eq!(month_state(&pool), MonthState::default());
        assert_eq!(projection(&pool), days);
        assert_eq!(state(&pool), frontier);
    }

    // And a rebuild restores exactly the state incremental maintenance had
    // produced before the round trip.
    rebuild_month_projections(&pool).expect("rebuild");
    assert_eq!(month_state(&pool), incremental);
}

// ---------------------------------------------------------------------------
// Performance, query-plan and locking evidence (run explicitly)
// ---------------------------------------------------------------------------

/// The recorded duration percentiles of one sample set, in microseconds.
pub(crate) fn percentiles(samples: &mut [Duration]) -> (u128, u128, u128) {
    samples.sort();
    let at = |fraction: f64| {
        let index = ((samples.len() - 1) as f64 * fraction).round() as usize;
        samples[index].as_micros()
    };
    (at(0.5), at(0.95), samples[samples.len() - 1].as_micros())
}

/// Production-shaped synthetic work-day rows for evidence: `works` works
/// under the fixture imprint, one year of days each, and a random mix of
/// masks per day. Values, country choices and mask draws come from a seeded
/// `random()`; institution choices hash generated UUIDs, so the institution
/// row count varies slightly between runs while the shape does not.
pub(crate) fn seed_production_shaped_days(
    pool: &PgPool,
    fixture: &RecordFixture,
    works: i64,
) -> i64 {
    exec(pool, "SELECT setseed(0.20260923)");
    exec(
        pool,
        &format!(
            "INSERT INTO work (work_id, work_type, work_status, imprint_id, edition) \
             SELECT gen_random_uuid(), 'monograph', 'forthcoming', imprint_id, 1 \
             FROM work, generate_series(1, {works}) \
             WHERE work_id = '{}'",
            fixture.work_id
        ),
    );
    exec(
        pool,
        "INSERT INTO institution (institution_id, institution_name) \
         SELECT gen_random_uuid(), 'Institution ' || g FROM generate_series(1, 20) g",
    );
    // Every work-day gets an aggregate row; 40% also get a country row and
    // 15% an institution row, drawn from 12 countries and 20 institutions,
    // with a monotone watermark so the frontier can be set above them.
    exec(
        pool,
        &format!(
            "WITH days AS (SELECT generate_series(DATE '2025-01-01', DATE '2025-12-31', \
                                                  interval '1 day')::date AS day), \
                  cells AS (SELECT w.work_id, d.day, random() AS r1, random() AS r2, \
                                   random() AS r3, random() AS r4 \
                            FROM work w CROSS JOIN days d \
                            WHERE w.work_id <> '{}'), \
                  rows AS ( \
                      SELECT work_id, day, NULL::char(2) AS country_code, \
                             NULL::uuid AS institution_id, (1 + r3 * 50)::bigint AS value \
                      FROM cells \
                      UNION ALL \
                      SELECT work_id, day, \
                             (ARRAY['GB','US','DE','FR','ES','IT','NL','SE','CA','AU','JP','BR']) \
                                 [1 + (r2 * 11)::int], \
                             NULL, (1 + r4 * 20)::bigint \
                      FROM cells WHERE r1 < 0.40 \
                      UNION ALL \
                      SELECT work_id, day, NULL, \
                             (SELECT institution_id FROM institution \
                              ORDER BY md5(institution_id::text || c.day::text || c.work_id::text) \
                              LIMIT 1), \
                             (1 + r4 * 10)::bigint \
                      FROM cells c WHERE r1 >= 0.85) \
             INSERT INTO metric_rollup_work_day (work_id, publication_id, platform_id, \
                 measure_id, day, country_code, institution_id, value, watermark) \
             SELECT work_id, NULL, '{}', '{}', day, country_code, institution_id, value, \
                    row_number() OVER (ORDER BY day, work_id) \
             FROM rows",
            fixture.work_id, fixture.platform_id, fixture.measure_id
        ),
    );
    let rows = scalar_i64(pool, "(SELECT COUNT(*) FROM metric_rollup_work_day)");
    exec(
        pool,
        &format!(
            "UPDATE metric_rollup_work_day_state \
             SET next_sequence = {}, applied_through_sequence = {rows}",
            rows + 1
        ),
    );
    exec(pool, "ANALYZE metric_rollup_work_day");
    rows
}

/// Bounded local evidence for the implementation report: the monthly
/// maintenance's cost for 1, 10 and 50 affected keys over a
/// production-shaped work-day table, the full rebuild, the query plans of
/// the nine statements with fifty keys, and the relation locks the
/// completion critical section holds. Run explicitly with `--ignored
/// --nocapture`; the numbers are host-dependent and are reported, not
/// asserted.
#[test]
#[ignore = "bounded local performance evidence; run explicitly"]
fn evidence_month_maintenance_cost_plans_and_locks() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    let works: i64 = std::env::var("THOTH_EVIDENCE_WORKS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(2_000);
    let started = Instant::now();
    let rows = seed_production_shaped_days(&pool, &fixture, works);
    println!(
        "seeded {rows} work-day rows over {works} works x 365 days in {:?}",
        started.elapsed()
    );

    // Full rebuild, twice: fresh state, then over the truncated state.
    for round in 1..=2 {
        let started = Instant::now();
        let frontier = rebuild_month_projections(&pool).expect("rebuild");
        println!(
            "rebuild {round}: {:?} at frontier {frontier}; totals {} country {} institution {} ambiguity {}",
            started.elapsed(),
            scalar_i64(&pool, "(SELECT COUNT(*) FROM metric_rollup_work_month)"),
            scalar_i64(&pool, "(SELECT COUNT(*) FROM metric_rollup_work_country_month)"),
            scalar_i64(&pool, "(SELECT COUNT(*) FROM metric_rollup_work_institution_month)"),
            scalar_i64(&pool, "(SELECT COUNT(*) FROM metric_rollup_work_month_ambiguity)"),
        );
    }
    let frontier = state(&pool).applied_through_sequence;

    // Month keys drawn deterministically from the seeded works.
    #[derive(diesel::QueryableByName)]
    struct KeyRow {
        #[diesel(sql_type = diesel::sql_types::Uuid)]
        work_id: Uuid,
    }
    let mut connection = pool.get().expect("Failed to get DB connection");
    let work_ids: Vec<Uuid> =
        sql_query("SELECT work_id FROM work WHERE work_id <> $1 ORDER BY work_id LIMIT 50")
            .bind::<diesel::sql_types::Uuid, _>(fixture.work_id)
            .load::<KeyRow>(&mut connection)
            .expect("seeded works")
            .into_iter()
            .map(|row| row.work_id)
            .collect();
    let keys_of = |count: usize| -> BTreeSet<MonthKey> {
        work_ids[..count]
            .iter()
            .enumerate()
            .map(|(index, work_id)| {
                (
                    *work_id,
                    fixture.platform_id,
                    fixture.measure_id,
                    month(2025, (index % 12) as u32 + 1),
                )
            })
            .collect()
    };

    // The monthly portion alone, under the same state-row lock a completion
    // holds: warm-up, then repeated samples. Each sample deletes and
    // reinserts the keys' rows exactly as a completion does.
    for count in [1_usize, 10, 50] {
        let keys = keys_of(count);
        let mut samples = Vec::with_capacity(40);
        for sample in 0..45 {
            let started = Instant::now();
            connection
                .transaction::<_, ThothError, _>(|connection| {
                    sql_query(
                        "SELECT 1 FROM metric_rollup_work_day_state WHERE state_id = 1 FOR UPDATE",
                    )
                    .execute(connection)?;
                    recompute_month_projections(connection, &keys, frontier)
                })
                .expect("recompute");
            if sample >= 5 {
                samples.push(started.elapsed());
            }
        }
        let (p50, p95, max) = percentiles(&mut samples);
        println!(
            "monthly maintenance, {count} affected keys: p50 {p50} us, p95 {p95} us, max {max} us over {} samples",
            samples.len()
        );
        // The yearly portion alone, over the years those keys belong to.
        let year_keys: BTreeSet<YearKey> = affected_year_keys(&keys);
        let mut samples = Vec::with_capacity(40);
        for sample in 0..45 {
            let started = Instant::now();
            connection
                .transaction::<_, ThothError, _>(|connection| {
                    sql_query(
                        "SELECT 1 FROM metric_rollup_work_day_state WHERE state_id = 1 FOR UPDATE",
                    )
                    .execute(connection)?;
                    recompute_year_projections(connection, &year_keys)
                })
                .expect("recompute years");
            if sample >= 5 {
                samples.push(started.elapsed());
            }
        }
        let (p50, p95, max) = percentiles(&mut samples);
        println!(
            "yearly maintenance, {count} affected month keys ({} year keys): p50 {p50} us, p95 {p95} us, max {max} us over {} samples",
            year_keys.len(),
            samples.len()
        );
    }

    // Query plans of the nine statements with fifty keys.
    #[derive(diesel::QueryableByName)]
    struct PlanLine {
        #[diesel(sql_type = diesel::sql_types::Text, column_name = "QUERY PLAN")]
        line: String,
    }
    let keys = keys_of(50);
    let work_ids: Vec<Uuid> = keys.iter().map(|key| key.0).collect();
    let platform_ids: Vec<Uuid> = keys.iter().map(|key| key.1).collect();
    let measure_ids: Vec<Uuid> = keys.iter().map(|key| key.2).collect();
    let month_starts: Vec<NaiveDate> = keys.iter().map(|key| key.3).collect();
    connection
        .transaction::<(), ThothError, _>(|connection| {
            sql_query("SELECT 1 FROM metric_rollup_work_day_state WHERE state_id = 1 FOR UPDATE")
                .execute(connection)?;
            for (index, statement) in MONTH_MAINTENANCE_STATEMENTS.iter().enumerate() {
                let plan: Vec<PlanLine> =
                    sql_query(format!("EXPLAIN (ANALYZE, BUFFERS, COSTS OFF) {statement}"))
                        .bind::<diesel::sql_types::Array<diesel::sql_types::Uuid>, _>(&work_ids)
                        .bind::<diesel::sql_types::Array<diesel::sql_types::Uuid>, _>(&platform_ids)
                        .bind::<diesel::sql_types::Array<diesel::sql_types::Uuid>, _>(&measure_ids)
                        .bind::<diesel::sql_types::Array<diesel::sql_types::Date>, _>(&month_starts)
                        .load(connection)?;
                println!("--- plan of monthly statement {} (50 keys):", index + 1);
                for line in plan {
                    println!("{}", line.line);
                }
            }
            let year_keys = affected_year_keys(&keys);
            let year_work_ids: Vec<Uuid> = year_keys.iter().map(|key| key.0).collect();
            let year_platform_ids: Vec<Uuid> = year_keys.iter().map(|key| key.1).collect();
            let year_measure_ids: Vec<Uuid> = year_keys.iter().map(|key| key.2).collect();
            let year_starts: Vec<NaiveDate> = year_keys.iter().map(|key| key.3).collect();
            for (index, statement) in YEAR_MAINTENANCE_STATEMENTS.iter().enumerate() {
                let plan: Vec<PlanLine> =
                    sql_query(format!("EXPLAIN (ANALYZE, BUFFERS, COSTS OFF) {statement}"))
                        .bind::<diesel::sql_types::Array<diesel::sql_types::Uuid>, _>(
                            &year_work_ids,
                        )
                        .bind::<diesel::sql_types::Array<diesel::sql_types::Uuid>, _>(
                            &year_platform_ids,
                        )
                        .bind::<diesel::sql_types::Array<diesel::sql_types::Uuid>, _>(
                            &year_measure_ids,
                        )
                        .bind::<diesel::sql_types::Array<diesel::sql_types::Date>, _>(&year_starts)
                        .load(connection)?;
                println!(
                    "--- plan of yearly statement {} ({} year keys):",
                    index + 1,
                    year_keys.len()
                );
                for line in plan {
                    println!("{}", line.line);
                }
            }
            // The relation locks this critical section holds after the
            // monthly maintenance ran.
            #[derive(diesel::QueryableByName)]
            struct LockRow {
                #[diesel(sql_type = diesel::sql_types::Text)]
                relation: String,
                #[diesel(sql_type = diesel::sql_types::Text)]
                mode: String,
            }
            let locks: Vec<LockRow> = sql_query(
                "SELECT relation::regclass::text AS relation, mode::text AS mode \
                 FROM pg_locks \
                 WHERE pid = pg_backend_pid() AND locktype = 'relation' \
                   AND relation::regclass::text NOT LIKE 'pg_%' \
                 ORDER BY 1, 2",
            )
            .load(connection)?;
            println!("--- relation locks held by the completion critical section:");
            for lock in locks {
                println!("{} {}", lock.relation, lock.mode);
            }
            Err(ThothError::InternalError("evidence only; roll back".into()))
        })
        .expect_err("evidence transaction rolls back");
    drop(connection);

    // The whole completion, end to end, for 1, 10 and 50 keys with one delta
    // per key, and for 50 deltas into one key, with real claims.
    for (label, keys, deltas_per_key) in [
        ("1 key, 1 delta", 1_u32, 1_u32),
        ("10 keys, 10 deltas", 10, 1),
        ("50 keys, 50 deltas", 50, 1),
        ("1 key, 50 deltas", 1, 50),
    ] {
        let mut samples = Vec::new();
        for sample in 0..12 {
            for key in 0..keys {
                for delta in 0..deltas_per_key {
                    day_delta(
                        &pool,
                        &fixture,
                        (2026, key % 12 + 1, delta % 28 + 1),
                        if delta % 3 == 0 { GB } else { AGG },
                        i64::from(delta) + 1,
                    );
                }
            }
            let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 50).expect("claim");
            let started = Instant::now();
            complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token)
                .expect("completion");
            if sample >= 2 {
                samples.push(started.elapsed());
            }
        }
        let (p50, p95, max) = percentiles(&mut samples);
        println!(
            "whole completion, {label}: p50 {p50} us, p95 {p95} us, max {max} us over {} samples",
            samples.len()
        );
    }
}

// ===========================================================================
// MET-WP4-03A-OPS-02: protected monthly verification and rebuild
// ===========================================================================

/// The eight rollup tables a verification may read and must never write.
const ROLLUP_TABLES: [&str; 8] = [
    "metric_rollup_work_day",
    "metric_rollup_work_day_state",
    "metric_rollup_work_month",
    "metric_rollup_work_country_month",
    "metric_rollup_work_institution_month",
    "metric_rollup_work_month_ambiguity",
    "metric_rollup_work_country_year",
    "metric_rollup_work_institution_year",
];

/// The generic WP9 reconciliation ledgers this contract must never touch.
const RECONCILIATION_LEDGERS: [&str; 2] =
    ["metric_reconciliation_run", "metric_reconciliation_issue"];

pub(crate) fn verification(pool: &PgPool) -> MetricRollupMonthVerification {
    verify_metric_rollup_months(pool).expect("verification")
}

pub(crate) fn rebuild(pool: &PgPool, frontier: i64) -> ThothResult<MetricRollupMonthRebuildResult> {
    rebuild_metric_rollup_months(pool, &frontier.to_string())
}

/// Run a statement and return how many rows it affected.
pub(crate) fn exec_count(pool: &PgPool, statement: &str) -> usize {
    let mut connection = pool.get().expect("Failed to get DB connection");
    sql_query(statement)
        .execute(&mut connection)
        .unwrap_or_else(|error| panic!("statement failed: {statement}: {error:?}"))
}

/// Run a statement that must affect exactly one row.
pub(crate) fn exec_one(pool: &PgPool, statement: &str) {
    assert_eq!(exec_count(pool, statement), 1, "{statement}");
}

/// An order-independent digest of every row of one table, or `None` when
/// the table is empty.
pub(crate) fn table_digest(pool: &PgPool, table: &str) -> Option<String> {
    #[derive(diesel::QueryableByName)]
    struct Digest {
        #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::Text>)]
        digest: Option<String>,
    }
    let mut connection = pool.get().expect("Failed to get DB connection");
    sql_query(format!(
        "SELECT md5(string_agg(t::text, '|' ORDER BY t::text)) AS digest FROM {table} t"
    ))
    .load::<Digest>(&mut connection)
    .expect("Failed to digest the table")
    .pop()
    .and_then(|row| row.digest)
}

/// The surrogate ids of every row of the four monthly and the two yearly
/// tables, sorted, so a delete-and-reinsert of the same logical rows is
/// visible.
fn month_surrogates(pool: &PgPool) -> Vec<Uuid> {
    let mut ids: Vec<Uuid> = month_rows(pool)
        .into_iter()
        .map(|row| row.rollup_work_month_id)
        .chain(
            country_rows(pool)
                .into_iter()
                .map(|row| row.rollup_work_country_month_id),
        )
        .chain(
            institution_rows(pool)
                .into_iter()
                .map(|row| row.rollup_work_institution_month_id),
        )
        .chain(
            ambiguity_rows(pool)
                .into_iter()
                .map(|row| row.rollup_work_month_ambiguity_id),
        )
        .chain(
            country_year_rows(pool)
                .into_iter()
                .map(|row| row.rollup_work_country_year_id),
        )
        .chain(
            institution_year_rows(pool)
                .into_iter()
                .map(|row| row.rollup_work_institution_year_id),
        )
        .collect();
    ids.sort();
    ids
}

/// Everything a rebuild must leave untouched, captured for comparison.
#[derive(Debug, PartialEq, Eq)]
struct UntouchedState {
    projection: Vec<MetricRollupWorkDay>,
    deltas: Vec<MetricRollupDelta>,
    state: MetricRollupWorkDayState,
    records: Option<String>,
    revisions: Option<String>,
    reconciliation_rows: i64,
}

impl UntouchedState {
    fn capture(pool: &PgPool) -> Self {
        UntouchedState {
            projection: projection(pool),
            deltas: deltas(pool),
            state: state(pool),
            records: table_digest(pool, "metric_record"),
            revisions: table_digest(pool, "metric_record_revision"),
            reconciliation_rows: RECONCILIATION_LEDGERS
                .iter()
                .map(|ledger| scalar_i64(pool, &format!("(SELECT COUNT(*) FROM {ledger})")))
                .sum(),
        }
    }
}

/// The distinct `(work, platform, measure, month)` keys of the given rows.
fn represented_month_keys(days: &[MetricRollupWorkDay]) -> i64 {
    days.iter()
        .map(|row| {
            (
                row.work_id,
                row.platform_id,
                row.measure_id,
                first_of_month(row.day),
            )
        })
        .collect::<BTreeSet<_>>()
        .len() as i64
}

fn family(
    expected_rows: i64,
    actual_rows: i64,
    missing_rows: i64,
    extra_rows: i64,
    mismatched_rows: i64,
) -> MetricRollupMonthProjectionVerification {
    MetricRollupMonthProjectionVerification {
        expected_rows,
        actual_rows,
        missing_rows,
        extra_rows,
        mismatched_rows,
    }
}

fn exact_family(rows: i64) -> MetricRollupMonthProjectionVerification {
    family(rows, rows, 0, 0, 0)
}

/// Assert a verification is exact and agrees with the oracle's
/// cardinalities and the current frontier and work-day facts.
pub(crate) fn assert_exact_verification(
    pool: &PgPool,
    verification: &MetricRollupMonthVerification,
) {
    let days = projection(pool);
    let oracle = oracle_month_state(&days);
    let state = state(pool);
    assert!(verification.matches, "{verification:?}");
    assert_eq!(
        verification.total,
        exact_family(oracle.totals.len() as i64),
        "totals"
    );
    assert_eq!(
        verification.country,
        exact_family(oracle.countries.len() as i64),
        "countries"
    );
    assert_eq!(
        verification.institution,
        exact_family(oracle.institutions.len() as i64),
        "institutions"
    );
    assert_eq!(
        verification.ambiguity,
        exact_family(oracle.ambiguity.len() as i64),
        "ambiguity"
    );
    let years = oracle_year_state(&days);
    assert_eq!(
        verification.country_year,
        exact_family(years.countries.len() as i64),
        "yearly countries"
    );
    assert_eq!(
        verification.institution_year,
        exact_family(years.institutions.len() as i64),
        "yearly institutions"
    );
    assert_eq!(
        verification.applied_through_sequence,
        state.applied_through_sequence
    );
    assert_eq!(verification.next_sequence, state.next_sequence);
    assert_eq!(verification.watermark_at, state.watermark_at);
    assert_eq!(
        verification.max_work_day_watermark,
        days.iter().map(|row| row.watermark).max()
    );
    assert_eq!(verification.work_day_row_count, days.len() as i64);
    assert_eq!(
        verification.represented_month_key_count,
        represented_month_keys(&days)
    );
}

/// The differential fixture, applied through the frontier, with every
/// monthly family populated.
pub(crate) fn settled_differential_fixture(pool: &PgPool) -> (RecordFixture, i64) {
    let (fixture, _record_id) = fixture_record(pool, "identity-base");
    seed_differential_fixture(pool, &fixture);
    let frontier = apply_everything(pool);
    let settled = month_state(pool);
    assert!(
        !settled.totals.is_empty()
            && !settled.countries.is_empty()
            && !settled.institutions.is_empty()
            && !settled.ambiguity.is_empty(),
        "the fixture must populate every monthly family"
    );
    (fixture, frontier)
}

/// A trigger with an arbitrary plpgsql body, dropped on scope exit.
///
/// The failure-injection, pause and corruption triggers of this section are
/// all instances: a body that raises, a body that sleeps, and a body that
/// alters the row being written.
pub(crate) struct InjectedTrigger {
    pool: Arc<PgPool>,
    name: String,
    table: String,
}

impl InjectedTrigger {
    pub(crate) fn install(
        pool: &Arc<PgPool>,
        timing_and_event: &str,
        table: &str,
        level: &str,
        when: Option<&str>,
        body: &str,
    ) -> Self {
        let name = format!("thoth_ops02_test_{}", Uuid::new_v4().simple());
        exec(
            pool,
            &format!(
                "CREATE FUNCTION {name}() RETURNS trigger LANGUAGE plpgsql AS \
                 $$ BEGIN {body} END $$"
            ),
        );
        let when = when.map(|w| format!(" WHEN ({w})")).unwrap_or_default();
        exec(
            pool,
            &format!(
                "CREATE TRIGGER {name} {timing_and_event} ON {table} \
                 FOR EACH {level}{when} EXECUTE FUNCTION {name}()"
            ),
        );
        InjectedTrigger {
            pool: Arc::clone(pool),
            name,
            table: table.to_string(),
        }
    }

    pub(crate) fn failing(pool: &Arc<PgPool>, timing_and_event: &str, table: &str) -> Self {
        Self::install(
            pool,
            timing_and_event,
            table,
            "ROW",
            None,
            "RAISE EXCEPTION 'thoth test failure injection'; RETURN NULL;",
        )
    }
}

impl Drop for InjectedTrigger {
    fn drop(&mut self) {
        let Ok(mut connection) = self.pool.get() else {
            return;
        };
        let _ = sql_query(format!(
            "DROP TRIGGER IF EXISTS {} ON {}",
            self.name, self.table
        ))
        .execute(&mut connection);
        let _ =
            sql_query(format!("DROP FUNCTION IF EXISTS {}()", self.name)).execute(&mut connection);
    }
}

/// Every statement captured so far, in execution order, without the bind
/// suffix Diesel's instrumentation appends to a query's text.
pub(crate) fn captured(log: &Mutex<Vec<String>>) -> Vec<String> {
    log.lock()
        .expect("statement log")
        .iter()
        .map(|statement| {
            statement
                .split_once(" -- binds:")
                .map_or(statement.as_str(), |(text, _)| text)
                .to_string()
        })
        .collect()
}

/// The message of a database-level failure surfaced through the rollup
/// operations: an injected trigger, a lock timeout, a statement timeout.
fn database_failure(error: &ThothError) -> String {
    match error {
        ThothError::DatabaseError(message) => message.to_string(),
        other => panic!("expected a database failure, got {other:?}"),
    }
}

/// How many backends of this database are currently waiting on a lock.
pub(crate) fn backends_waiting_on_a_lock(pool: &PgPool) -> i64 {
    scalar_i64(
        pool,
        "(SELECT COUNT(*) FROM pg_stat_activity \
          WHERE datname = current_database() AND wait_event_type = 'Lock')",
    )
}

/// A pool wide enough for several concurrent rollup operations at once.
pub(crate) fn wide_pool() -> Arc<PgPool> {
    Arc::new(
        Pool::builder()
            .max_size(6)
            .build(ConnectionManager::<PgConnection>::new(test_db_url()))
            .expect("Failed to create the wide pool"),
    )
}

// ---------------------------------------------------------------------------
// Approved constants and structural independence
// ---------------------------------------------------------------------------

#[test]
fn the_verification_and_rebuild_envelope_is_the_approved_one() {
    assert_eq!(METRIC_ROLLUP_REBUILD_MAX_MONTH_KEYS, 100_000);
    assert_eq!(METRIC_ROLLUP_REBUILD_CHUNK_KEYS, 50);
    assert_eq!(
        METRIC_ROLLUP_REBUILD_CHUNK_KEYS,
        METRIC_ROLLUP_CLAIM_MAX_BATCH as usize
    );
    assert_eq!(METRIC_ROLLUP_REBUILD_ELAPSED_CEILING_SECONDS, 120);
    assert_eq!(REBUILD_ELAPSED_CEILING, Duration::from_secs(120));
    assert_eq!(METRIC_ROLLUP_REBUILD_LOCK_TIMEOUT_SECONDS, 5);
    assert_eq!(METRIC_ROLLUP_MAINTENANCE_STATEMENT_TIMEOUT_SECONDS, 30);
    assert_eq!(REBUILD_LOCK_TIMEOUT_SQL, "SET LOCAL lock_timeout = '5s'");
    assert_eq!(
        REBUILD_STATEMENT_TIMEOUT_SQL,
        "SET LOCAL statement_timeout = '30s'"
    );
    assert_eq!(
        VERIFICATION_STATEMENT_TIMEOUT_SQL,
        "SET LOCAL statement_timeout = '30s'"
    );
    assert!(REBUILD_TRUNCATE_SQL.starts_with("TRUNCATE TABLE"));
    for table in DERIVED_TABLES {
        assert!(REBUILD_TRUNCATE_SQL.contains(&format!("public.{table}")));
    }
    assert!(REBUILD_MONTH_KEYS_SQL.ends_with("ORDER BY 1, 2, 3, 4"));
    // The yearly derivation of a rebuild reads only the monthly section
    // tables and writes only the yearly ones, one statement per family.
    for (statement, source, target) in [
        (
            REBUILD_YEAR_STATEMENTS[0],
            "metric_rollup_work_country_month",
            "metric_rollup_work_country_year",
        ),
        (
            REBUILD_YEAR_STATEMENTS[1],
            "metric_rollup_work_institution_month",
            "metric_rollup_work_institution_year",
        ),
    ] {
        assert!(statement.starts_with(&format!("INSERT INTO public.{target}")));
        assert!(statement.contains(&format!("FROM public.{source} ")));
        assert!(!statement.contains("metric_rollup_work_day"));
        assert!(statement.contains("date_trunc('year'"));
    }
}

#[test]
fn the_verifier_shares_no_sql_with_the_monthly_writer_and_only_reads() {
    // The verification statements are reads, take no row lock, and contain
    // no writer statement, writer resolution text or writer key input.
    for statement in [
        VERIFICATION_SQL,
        WORK_DAY_STATS_SQL,
        FRONTIER_SQL,
        TRANSACTION_MODE_SQL,
    ] {
        let upper = statement.to_uppercase();
        assert!(
            upper.starts_with("SELECT") || upper.starts_with("WITH"),
            "{statement}"
        );
        for forbidden in [
            "INSERT ",
            "UPDATE ",
            "DELETE ",
            "TRUNCATE",
            "FOR UPDATE",
            "FOR SHARE",
            "UNNEST(",
        ] {
            assert!(
                !upper.contains(forbidden),
                "verification SQL must not contain `{forbidden}`: {statement}"
            );
        }
        for writer in MONTH_MAINTENANCE_STATEMENTS
            .iter()
            .chain(YEAR_MAINTENANCE_STATEMENTS.iter())
            .chain(REBUILD_YEAR_STATEMENTS.iter())
        {
            assert!(
                !statement.contains(writer),
                "verification SQL must not embed a writer statement"
            );
        }
    }
    // The expected yearly families are derived from the work-day rows in
    // the same statement, never from the monthly tables the yearly writer
    // reads: no monthly table is named except as an actual side of its own
    // comparison, and the yearly expected sets group `resolved` by year.
    assert!(VERIFICATION_SQL.contains("expected_country_year AS"));
    assert!(VERIFICATION_SQL.contains("expected_institution_year AS"));
    assert!(VERIFICATION_SQL.contains("date_trunc('year', r.day)::date AS year_start"));
    for monthly in [
        "metric_rollup_work_country_month",
        "metric_rollup_work_institution_month",
    ] {
        assert_eq!(
            VERIFICATION_SQL.matches(monthly).count(),
            1,
            "{monthly} is read exactly once, as the actual side of its comparison"
        );
    }
    // The one non-query statement is a table-level ACCESS SHARE lock on
    // exactly the four monthly and the two yearly projection tables: no row
    // lock, no stronger mode, no other table.
    let lock: String = VERIFICATION_LOCK_SQL
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(lock.starts_with("LOCK TABLE "), "{lock}");
    assert!(lock.ends_with(" IN ACCESS SHARE MODE"), "{lock}");
    let mut locked: Vec<&str> = lock
        .trim_start_matches("LOCK TABLE ")
        .trim_end_matches(" IN ACCESS SHARE MODE")
        .split(',')
        .map(str::trim)
        .collect();
    locked.sort_unstable();
    let mut expected: Vec<String> = DERIVED_TABLES
        .iter()
        .map(|table| format!("public.{table}"))
        .collect();
    expected.sort();
    assert_eq!(
        locked, expected,
        "the lock names exactly the four monthly and the two yearly tables"
    );
    for forbidden in [
        "FOR UPDATE",
        "FOR SHARE",
        "EXCLUSIVE",
        "ROW ",
        "NOWAIT",
        "work_day",
    ] {
        assert!(
            !lock.contains(forbidden),
            "the lock must not use `{forbidden}`: {lock}"
        );
    }

    // The writer resolves each cell through a fixed, hand-written case table
    // over its represented bitmap; the verifier derives the resolution of
    // every one of the 256 possible represented sets from the minimality
    // definition itself, by an inclusion anti-join, and looks each cell up.
    // Neither text appears in the other.
    assert!(VERIFICATION_SQL.contains("generate_series(0, 255)"));
    assert!(VERIFICATION_SQL.contains("NOT EXISTS"));
    assert!(VERIFICATION_SQL.contains("(o.m & c.m) = o.m"));
    for case_table in [
        "WHEN represented & 1 <> 0 THEN 0",
        "WHEN represented = 128 THEN 7",
        "WHEN represented & 8 <> 0 AND represented & 64 <> 0 THEN NULL",
        "WHEN represented & 8 <> 0 AND represented & 32 <> 0 THEN NULL",
        "r.mask IN (3, 6)",
        "r.mask IN (3, 5)",
    ] {
        assert!(
            !VERIFICATION_SQL.contains(case_table),
            "the verifier must not carry the writer's case table: `{case_table}`"
        );
    }
    for writer in MONTH_MAINTENANCE_STATEMENTS {
        assert!(!writer.contains("NOT EXISTS"));
        assert!(!writer.contains("generate_series"));
    }

    // The verifier's source calls no writer function and names no writer
    // constant outside its documentation, and opens exactly one read-only
    // repeatable-read transaction on exactly one connection.
    let source = include_str!("verification.rs");
    let code: String = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    for forbidden in [
        "recompute_month_projections",
        "recompute_year_projections",
        "MONTH_",
        "YEAR_",
        "rebuild_month_projections",
        "replace_projections",
        "TRUNCATE",
    ] {
        assert!(
            !code.contains(forbidden),
            "verification.rs must not reference `{forbidden}` in code"
        );
    }
    let chain: String = code.split_whitespace().collect();
    assert!(chain.contains(".build_transaction().read_only().repeatable_read().run(|connection|{"));
    assert_eq!(
        code.matches("db.get()").count(),
        1,
        "exactly one connection"
    );
}

// ---------------------------------------------------------------------------
// Verification
// ---------------------------------------------------------------------------

#[test]
fn a_healthy_incremental_state_verifies_exact_against_the_independent_expected_state() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, frontier) = settled_differential_fixture(&pool);

    // Incremental state equals the per-day oracle (proven by the
    // differential test) and the verifier finds it exact, so the verifier's
    // expected state equals the oracle on every identity, value, flag and
    // watermark of every family.
    let verified = verification(&pool);
    assert_exact_verification(&pool, &verified);
    assert_eq!(verified.applied_through_sequence, frontier);
    assert_eq!(verified.next_sequence, frontier + 1);
    assert_eq!(verified.max_work_day_watermark, Some(frontier));
    let oracle = oracle_month_state(&projection(&pool));
    assert_eq!(month_state(&pool), oracle);
}

#[test]
fn an_empty_work_day_projection_verifies_exact_and_empty() {
    let (_guard, pool) = setup_registry_db();
    let verified = verification(&pool);
    assert!(verified.matches);
    assert_eq!(verified.applied_through_sequence, 0);
    assert_eq!(verified.next_sequence, 1);
    assert_eq!(verified.max_work_day_watermark, None);
    assert_eq!(verified.work_day_row_count, 0);
    assert_eq!(verified.represented_month_key_count, 0);
    for family in [
        &verified.total,
        &verified.country,
        &verified.institution,
        &verified.ambiguity,
        &verified.country_year,
        &verified.institution_year,
    ] {
        assert_eq!(*family, exact_family(0));
    }
}

#[test]
fn initially_empty_monthly_tables_are_detected_as_entirely_missing() {
    let (_guard, pool) = setup_registry_db();
    settled_differential_fixture(&pool);
    let oracle = oracle_month_state(&projection(&pool));
    exec(&pool, REBUILD_TRUNCATE_SQL);

    let years = oracle_year_state(&projection(&pool));

    let verified = verification(&pool);
    assert!(!verified.matches);
    let expected = |rows: usize| family(rows as i64, 0, rows as i64, 0, 0);
    assert_eq!(verified.total, expected(oracle.totals.len()));
    assert_eq!(verified.country, expected(oracle.countries.len()));
    assert_eq!(verified.institution, expected(oracle.institutions.len()));
    assert_eq!(verified.ambiguity, expected(oracle.ambiguity.len()));
    assert_eq!(verified.country_year, expected(years.countries.len()));
    assert_eq!(
        verified.institution_year,
        expected(years.institutions.len())
    );
}

#[test]
fn a_one_field_corruption_in_each_projection_family_is_a_single_mismatch() {
    let (_guard, pool) = setup_registry_db();
    settled_differential_fixture(&pool);
    let healthy = verification(&pool);

    /// The mismatch counts of the corrupted family first, then the other
    /// five.
    type Mismatches = fn(&MetricRollupMonthVerification) -> [i64; 6];
    let corruptions: [(&str, &str, Mismatches); 6] = [
        (
            "total value",
            "UPDATE metric_rollup_work_month SET value = value + 1 \
             WHERE rollup_work_month_id = \
                 (SELECT rollup_work_month_id FROM metric_rollup_work_month \
                  ORDER BY rollup_work_month_id LIMIT 1)",
            |v| {
                [
                    v.total.mismatched_rows,
                    v.country.mismatched_rows,
                    v.institution.mismatched_rows,
                    v.ambiguity.mismatched_rows,
                    v.country_year.mismatched_rows,
                    v.institution_year.mismatched_rows,
                ]
            },
        ),
        (
            "country value",
            "UPDATE metric_rollup_work_country_month SET value = value - 1 \
             WHERE rollup_work_country_month_id = \
                 (SELECT rollup_work_country_month_id FROM metric_rollup_work_country_month \
                  ORDER BY rollup_work_country_month_id LIMIT 1)",
            |v| {
                [
                    v.country.mismatched_rows,
                    v.total.mismatched_rows,
                    v.institution.mismatched_rows,
                    v.ambiguity.mismatched_rows,
                    v.country_year.mismatched_rows,
                    v.institution_year.mismatched_rows,
                ]
            },
        ),
        (
            "institution value",
            "UPDATE metric_rollup_work_institution_month SET value = value * 2 + 1 \
             WHERE rollup_work_institution_month_id = \
                 (SELECT rollup_work_institution_month_id \
                  FROM metric_rollup_work_institution_month \
                  ORDER BY rollup_work_institution_month_id LIMIT 1)",
            |v| {
                [
                    v.institution.mismatched_rows,
                    v.total.mismatched_rows,
                    v.country.mismatched_rows,
                    v.ambiguity.mismatched_rows,
                    v.country_year.mismatched_rows,
                    v.institution_year.mismatched_rows,
                ]
            },
        ),
        (
            "ambiguity flags",
            "UPDATE metric_rollup_work_month_ambiguity \
             SET total_ambiguous = TRUE, country_ambiguous = TRUE, institution_ambiguous = TRUE \
             WHERE rollup_work_month_ambiguity_id = \
                 (SELECT rollup_work_month_ambiguity_id FROM metric_rollup_work_month_ambiguity \
                  WHERE NOT (total_ambiguous AND country_ambiguous AND institution_ambiguous) \
                  ORDER BY rollup_work_month_ambiguity_id LIMIT 1)",
            |v| {
                [
                    v.ambiguity.mismatched_rows,
                    v.total.mismatched_rows,
                    v.country.mismatched_rows,
                    v.institution.mismatched_rows,
                    v.country_year.mismatched_rows,
                    v.institution_year.mismatched_rows,
                ]
            },
        ),
        (
            "yearly country value",
            "UPDATE metric_rollup_work_country_year SET value = value + 1 \
             WHERE rollup_work_country_year_id = \
                 (SELECT rollup_work_country_year_id FROM metric_rollup_work_country_year \
                  ORDER BY rollup_work_country_year_id LIMIT 1)",
            |v| {
                [
                    v.country_year.mismatched_rows,
                    v.total.mismatched_rows,
                    v.country.mismatched_rows,
                    v.institution.mismatched_rows,
                    v.ambiguity.mismatched_rows,
                    v.institution_year.mismatched_rows,
                ]
            },
        ),
        (
            "yearly institution value",
            "UPDATE metric_rollup_work_institution_year SET value = value - 1 \
             WHERE rollup_work_institution_year_id = \
                 (SELECT rollup_work_institution_year_id \
                  FROM metric_rollup_work_institution_year \
                  ORDER BY rollup_work_institution_year_id LIMIT 1)",
            |v| {
                [
                    v.institution_year.mismatched_rows,
                    v.total.mismatched_rows,
                    v.country.mismatched_rows,
                    v.institution.mismatched_rows,
                    v.ambiguity.mismatched_rows,
                    v.country_year.mismatched_rows,
                ]
            },
        ),
    ];
    for (label, corruption, mismatches) in corruptions {
        let before = month_state(&pool);
        let years_before = year_state(&pool);
        exec_one(&pool, corruption);
        let verified = verification(&pool);
        assert!(!verified.matches, "{label}");
        assert_eq!(
            mismatches(&verified),
            [1, 0, 0, 0, 0, 0],
            "{label}: {verified:?}"
        );
        // Counts, not row contents: expected and actual cardinalities are
        // unchanged, and nothing is missing or extra.
        for family in [
            (&verified.total, &healthy.total),
            (&verified.country, &healthy.country),
            (&verified.institution, &healthy.institution),
            (&verified.ambiguity, &healthy.ambiguity),
            (&verified.country_year, &healthy.country_year),
            (&verified.institution_year, &healthy.institution_year),
        ] {
            assert_eq!(family.0.expected_rows, family.1.expected_rows, "{label}");
            assert_eq!(family.0.actual_rows, family.1.actual_rows, "{label}");
            assert_eq!(family.0.missing_rows, 0, "{label}");
            assert_eq!(family.0.extra_rows, 0, "{label}");
        }
        // Repair by rebuild, then continue with the next family.
        assert!(
            rebuild(&pool, verified.applied_through_sequence)
                .expect("rebuild")
                .rebuilt
        );
        assert_eq!(
            month_state(&pool),
            before,
            "{label}: the rebuild restores the state"
        );
        assert_eq!(year_state(&pool), years_before, "{label}");
    }
}

#[test]
fn a_missing_row_and_an_extra_row_are_counted_as_such() {
    let (_guard, pool) = setup_registry_db();
    settled_differential_fixture(&pool);
    let healthy = verification(&pool);

    exec_one(
        &pool,
        "DELETE FROM metric_rollup_work_month WHERE rollup_work_month_id = \
             (SELECT rollup_work_month_id FROM metric_rollup_work_month \
              ORDER BY rollup_work_month_id LIMIT 1)",
    );
    let verified = verification(&pool);
    assert!(!verified.matches);
    assert_eq!(
        verified.total,
        family(
            healthy.total.expected_rows,
            healthy.total.actual_rows - 1,
            1,
            0,
            0
        )
    );
    assert_eq!(verified.country, healthy.country);
    assert_eq!(verified.institution, healthy.institution);
    assert_eq!(verified.ambiguity, healthy.ambiguity);

    // An extra row under an identity the work-day projection does not imply:
    // a copy of a real row moved to a month with no day rows at all.
    exec_one(
        &pool,
        "INSERT INTO metric_rollup_work_country_month \
             (work_id, publication_id, platform_id, measure_id, month_start, country_code, \
              value, requires_institution_coverage, watermark) \
         SELECT work_id, publication_id, platform_id, measure_id, DATE '2030-01-01', \
                country_code, value, requires_institution_coverage, watermark \
         FROM metric_rollup_work_country_month \
         ORDER BY rollup_work_country_month_id LIMIT 1",
    );
    let verified = verification(&pool);
    assert_eq!(
        verified.country,
        family(
            healthy.country.expected_rows,
            healthy.country.actual_rows + 1,
            0,
            1,
            0
        )
    );
    assert!(!verified.matches);
}

#[test]
fn a_wrong_publication_country_or_institution_identity_is_missing_plus_extra() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _frontier) = settled_differential_fixture(&pool);
    let healthy = verification(&pool);

    // A total row re-attributed to a publication no day row carries.
    let other_publication = insert_extra_publication(&pool, fixture.work_id, "Epub");
    exec_one(
        &pool,
        &format!(
            "UPDATE metric_rollup_work_month SET publication_id = '{other_publication}' \
             WHERE rollup_work_month_id = \
                 (SELECT rollup_work_month_id FROM metric_rollup_work_month \
                  WHERE work_id = '{}' AND publication_id IS NULL \
                  ORDER BY rollup_work_month_id LIMIT 1)",
            fixture.work_id
        ),
    );
    let verified = verification(&pool);
    assert_eq!(
        verified.total,
        family(
            healthy.total.expected_rows,
            healthy.total.actual_rows,
            1,
            1,
            0
        ),
        "publication identity"
    );
    assert!(!verified.matches);
    assert!(
        rebuild(&pool, verified.applied_through_sequence)
            .expect("rebuild")
            .rebuilt
    );

    // A country row re-attributed to a country no day row carries.
    exec_one(
        &pool,
        "UPDATE metric_rollup_work_country_month SET country_code = 'ZZ' \
         WHERE rollup_work_country_month_id = \
             (SELECT rollup_work_country_month_id FROM metric_rollup_work_country_month \
              ORDER BY rollup_work_country_month_id LIMIT 1)",
    );
    let verified = verification(&pool);
    assert_eq!(
        verified.country,
        family(
            healthy.country.expected_rows,
            healthy.country.actual_rows,
            1,
            1,
            0
        ),
        "country identity"
    );
    assert!(!verified.matches);
    assert!(
        rebuild(&pool, verified.applied_through_sequence)
            .expect("rebuild")
            .rebuilt
    );

    // An institution row re-attributed to an institution no day row carries.
    let other_institution = insert_extra_institution(&pool);
    exec_one(
        &pool,
        &format!(
            "UPDATE metric_rollup_work_institution_month SET institution_id = '{other_institution}' \
             WHERE rollup_work_institution_month_id = \
                 (SELECT rollup_work_institution_month_id \
                  FROM metric_rollup_work_institution_month \
                  ORDER BY rollup_work_institution_month_id LIMIT 1)"
        ),
    );
    let verified = verification(&pool);
    assert_eq!(
        verified.institution,
        family(
            healthy.institution.expected_rows,
            healthy.institution.actual_rows,
            1,
            1,
            0
        ),
        "institution identity"
    );
    assert!(!verified.matches);
}

#[test]
fn a_wrong_dependency_flag_ambiguity_flag_or_watermark_is_a_mismatch() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, frontier) = settled_differential_fixture(&pool);
    let healthy = verification(&pool);

    // Dependency flag on a total row.
    exec_one(
        &pool,
        "UPDATE metric_rollup_work_month \
         SET requires_country_coverage = NOT requires_country_coverage \
         WHERE rollup_work_month_id = \
             (SELECT rollup_work_month_id FROM metric_rollup_work_month \
              ORDER BY rollup_work_month_id LIMIT 1)",
    );
    let verified = verification(&pool);
    assert_eq!(verified.total.mismatched_rows, 1, "dependency flag");
    assert_eq!(verified.total.expected_rows, healthy.total.expected_rows);
    assert!(!verified.matches);
    assert!(rebuild(&pool, frontier).expect("rebuild").rebuilt);

    // Dependency flag on an institution row.
    exec_one(
        &pool,
        "UPDATE metric_rollup_work_institution_month \
         SET requires_country_coverage = NOT requires_country_coverage \
         WHERE rollup_work_institution_month_id = \
             (SELECT rollup_work_institution_month_id \
              FROM metric_rollup_work_institution_month \
              ORDER BY rollup_work_institution_month_id LIMIT 1)",
    );
    let verified = verification(&pool);
    assert_eq!(
        verified.institution.mismatched_rows, 1,
        "institution dependency"
    );
    assert!(!verified.matches);
    assert!(rebuild(&pool, frontier).expect("rebuild").rebuilt);

    // One ambiguity flag flipped on a row where another flag keeps the row
    // representable.
    exec_one(
        &pool,
        "UPDATE metric_rollup_work_month_ambiguity \
         SET country_ambiguous = NOT country_ambiguous \
         WHERE rollup_work_month_ambiguity_id = \
             (SELECT rollup_work_month_ambiguity_id FROM metric_rollup_work_month_ambiguity \
              WHERE total_ambiguous OR institution_ambiguous \
              ORDER BY rollup_work_month_ambiguity_id LIMIT 1)",
    );
    let verified = verification(&pool);
    assert_eq!(verified.ambiguity.mismatched_rows, 1, "ambiguity flag");
    assert!(!verified.matches);
    assert!(rebuild(&pool, frontier).expect("rebuild").rebuilt);

    // A watermark that is wrong but still at or below the frontier.
    exec_one(
        &pool,
        "UPDATE metric_rollup_work_country_month SET watermark = watermark - 1 \
         WHERE rollup_work_country_month_id = \
             (SELECT rollup_work_country_month_id FROM metric_rollup_work_country_month \
              WHERE watermark > 1 ORDER BY rollup_work_country_month_id LIMIT 1)",
    );
    let verified = verification(&pool);
    assert_eq!(verified.country.mismatched_rows, 1, "watermark");
    assert!(!verified.matches);
    assert!(rebuild(&pool, frontier).expect("rebuild").rebuilt);

    // A monthly watermark above the frontier: a mismatch, and an invariant
    // failure that alone makes the verification inexact.
    exec_one(
        &pool,
        &format!(
            "UPDATE metric_rollup_work_month_ambiguity SET watermark = {} \
             WHERE rollup_work_month_ambiguity_id = \
                 (SELECT rollup_work_month_ambiguity_id FROM metric_rollup_work_month_ambiguity \
                  ORDER BY rollup_work_month_ambiguity_id LIMIT 1)",
            frontier + 7
        ),
    );
    let verified = verification(&pool);
    assert_eq!(verified.ambiguity.mismatched_rows, 1, "watermark above W");
    assert!(!verified.matches);
    assert_eq!(verified.applied_through_sequence, frontier);
    assert!(rebuild(&pool, frontier).expect("rebuild").rebuilt);
    assert_exact_verification(&pool, &verification(&pool));
}

#[test]
fn a_work_day_row_watermarked_above_the_frontier_fails_verification_closed() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, frontier) = settled_differential_fixture(&pool);
    exec(
        &pool,
        &format!(
            "UPDATE metric_rollup_work_day SET watermark = {} \
             WHERE rollup_work_day_id = \
                 (SELECT rollup_work_day_id FROM metric_rollup_work_day \
                  ORDER BY rollup_work_day_id LIMIT 1)",
            frontier + 1
        ),
    );
    let error = verify_metric_rollup_months(&pool).expect_err("must fail closed");
    assert!(
        matches!(&error, ThothError::InternalError(message)
            if message.contains("watermarked above the durable frontier")),
        "unexpected failure: {error:?}"
    );
    // The rebuild refuses for the same reason, before touching anything.
    let surrogates = month_surrogates(&pool);
    let error = rebuild(&pool, frontier).expect_err("must refuse");
    assert!(
        matches!(&error, ThothError::InternalError(message)
            if message.contains("watermarked above the durable frontier")),
        "unexpected failure: {error:?}"
    );
    assert_eq!(month_surrogates(&pool), surrogates);
}

#[test]
fn pending_rollup_lag_is_not_reported_as_monthly_corruption() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, frontier) = settled_differential_fixture(&pool);

    // Three committed, unapplied deltas: allocated positions above W.
    for on in [DAY_ONE, DAY_TWO, DAY_THREE] {
        day_delta(&pool, &fixture, on, GB, 5);
    }
    let verified = verification(&pool);
    assert_exact_verification(&pool, &verified);
    assert_eq!(verified.applied_through_sequence, frontier);
    assert_eq!(verified.next_sequence, frontier + 4);
    assert!(verified.next_sequence - 1 > verified.applied_through_sequence);
    assert_eq!(verified.max_work_day_watermark, Some(frontier));

    // And a rebuild pinned to W is a no-op under the same lag.
    let result = rebuild(&pool, frontier).expect("rebuild");
    assert!(!result.rebuilt);
    assert_eq!(result.verification, verified);
    assert_eq!(state(&pool).applied_through_sequence, frontier);
}

#[test]
fn verification_runs_in_one_read_only_repeatable_read_transaction_and_writes_nothing() {
    let (_guard, pool) = setup_registry_db();
    settled_differential_fixture(&pool);
    let (logged, log) = logging_pool();

    // Every kind of write to every rollup table would raise; the
    // verification still succeeds, so it attempted none.
    let _guards: Vec<InjectedTrigger> = ROLLUP_TABLES
        .iter()
        .flat_map(|table| {
            [
                InjectedTrigger::failing(&pool, "BEFORE INSERT OR UPDATE OR DELETE", table),
                InjectedTrigger::install(
                    &pool,
                    "BEFORE TRUNCATE",
                    table,
                    "STATEMENT",
                    None,
                    "RAISE EXCEPTION 'thoth test failure injection'; RETURN NULL;",
                ),
            ]
        })
        .collect();
    let before_ids = month_surrogates(&pool);
    let before = UntouchedState::capture(&pool);
    let before_months = (
        month_rows(&pool),
        country_rows(&pool),
        institution_rows(&pool),
        ambiguity_rows(&pool),
    );

    log.lock().expect("statement log").clear();
    let verified = verify_metric_rollup_months(&logged).expect("verification");
    assert_exact_verification(&pool, &verified);

    let statements = captured(&log);
    let begin = statements
        .iter()
        .find(|statement| statement.to_uppercase().starts_with("BEGIN"))
        .expect("a transaction begins");
    assert!(begin.contains("READ ONLY"), "{begin}");
    assert!(begin.contains("REPEATABLE READ"), "{begin}");
    let after_begin: Vec<&String> = statements
        .iter()
        .skip_while(|statement| !statement.to_uppercase().starts_with("BEGIN"))
        .skip(1)
        .collect();
    // The lock is the only statement between the timeout and the first
    // query, so it is held before the snapshot is frozen.
    assert_eq!(after_begin[0].as_str(), VERIFICATION_STATEMENT_TIMEOUT_SQL);
    assert_eq!(after_begin[1].as_str(), VERIFICATION_LOCK_SQL);
    assert_eq!(after_begin[2].as_str(), TRANSACTION_MODE_SQL);
    assert_eq!(after_begin[3].as_str(), FRONTIER_SQL);
    assert_eq!(after_begin[4].as_str(), WORK_DAY_STATS_SQL);
    assert_eq!(after_begin[5].as_str(), VERIFICATION_SQL);
    assert!(after_begin[6].to_uppercase().starts_with("COMMIT"));
    assert_eq!(after_begin.len(), 7, "{after_begin:?}");
    let first_select = after_begin
        .iter()
        .position(|statement| {
            let upper = statement.to_uppercase();
            upper.starts_with("SELECT") || upper.starts_with("WITH")
        })
        .expect("a query");
    let lock = after_begin
        .iter()
        .position(|statement| statement.starts_with("LOCK TABLE"))
        .expect("the lock");
    assert!(lock < first_select, "the lock must precede every query");
    assert_eq!(
        after_begin
            .iter()
            .filter(|statement| statement.starts_with("LOCK"))
            .count(),
        1
    );
    assert_eq!(
        statements
            .iter()
            .filter(|statement| statement.to_uppercase().starts_with("BEGIN"))
            .count(),
        1,
        "exactly one transaction"
    );
    for statement in &statements {
        let upper = statement.to_uppercase();
        assert!(!upper.contains("FOR UPDATE"), "{statement}");
        for write in ["INSERT ", "UPDATE ", "DELETE ", "TRUNCATE"] {
            assert!(
                !upper.starts_with(write) && !upper.contains(&format!(" {write}")),
                "verification must not write: {statement}"
            );
        }
    }

    assert_eq!(month_surrogates(&pool), before_ids);
    assert_eq!(UntouchedState::capture(&pool), before);
    assert_eq!(
        (
            month_rows(&pool),
            country_rows(&pool),
            institution_rows(&pool),
            ambiguity_rows(&pool),
        ),
        before_months
    );
}

#[test]
fn an_expected_monthly_sum_that_overflows_fails_verification_and_rebuild_closed() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, AGG, i64::MAX);
    let frontier = apply_everything(&pool);
    assert_eq!(frontier, 1);

    // Out-of-band: a second day row of the same month that the completion
    // path would have refused. The expected monthly sum no longer fits.
    exec(
        &pool,
        &format!(
            "INSERT INTO metric_rollup_work_day (work_id, publication_id, platform_id, \
                 measure_id, day, country_code, institution_id, value, watermark) \
             VALUES ('{}', NULL, '{}', '{}', DATE '2026-03-02', NULL, NULL, 1, 1)",
            fixture.work_id, fixture.platform_id, fixture.measure_id
        ),
    );
    let error = verify_metric_rollup_months(&pool).expect_err("must fail closed");
    assert!(
        rejection(&error)
            .starts_with("Deriving the expected monthly or yearly projections would overflow"),
        "unexpected failure: {error:?}"
    );
    let surrogates = month_surrogates(&pool);
    let error = rebuild(&pool, frontier).expect_err("must fail closed");
    assert!(
        rejection(&error)
            .starts_with("Deriving the expected monthly or yearly projections would overflow"),
        "unexpected failure: {error:?}"
    );
    assert_eq!(month_surrogates(&pool), surrogates, "nothing was rebuilt");
}

// ---------------------------------------------------------------------------
// Rebuild: input, frontier and envelope rejections before any mutation
// ---------------------------------------------------------------------------

#[test]
fn an_invalid_expected_frontier_is_rejected_before_any_database_access() {
    let (_guard, pool) = setup_registry_db();
    let (logged, log) = logging_pool();
    // Warm the pool so a later checkout issues no connection statement.
    verification(&logged);
    log.lock().expect("statement log").clear();

    for invalid in [
        "",
        " ",
        "abc",
        "-1",
        "+1",
        " 1",
        "1 ",
        "1.0",
        "1e3",
        "0x1",
        "٣",
        "9223372036854775808",
        "99999999999999999999",
    ] {
        let error = rebuild_metric_rollup_months(&logged, invalid).expect_err(invalid);
        assert_eq!(
            rejection(&error),
            "The expected applied-through sequence must be a decimal string holding a \
             non-negative 64-bit integer. Nothing was rebuilt.",
            "{invalid:?}"
        );
    }
    assert!(
        captured(&log).is_empty(),
        "an invalid frontier must reach no statement: {:?}",
        captured(&log)
    );

    // The boundary values parse.
    assert!(
        !rebuild_metric_rollup_months(&pool, "0")
            .expect("zero is the empty frontier")
            .rebuilt
    );
    let error = rebuild_metric_rollup_months(&pool, "9223372036854775807").expect_err("stale");
    assert!(rejection(&error).starts_with("The expected applied-through sequence does not match"));
}

#[test]
fn a_stale_expected_frontier_is_rejected_before_any_monthly_mutation() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, frontier) = settled_differential_fixture(&pool);
    let (logged, log) = logging_pool();

    // Stale against healthy state, and stale against empty state: both are
    // rejected without a truncate, a delete or an insert, so the caller
    // learns nothing about the monthly state and changes nothing.
    for empty in [false, true] {
        if empty {
            exec(&pool, REBUILD_TRUNCATE_SQL);
        }
        let surrogates = month_surrogates(&pool);
        let untouched = UntouchedState::capture(&pool);
        for stale in [frontier - 1, frontier + 1, 0] {
            log.lock().expect("statement log").clear();
            let error = rebuild(&logged, stale).expect_err("stale frontier");
            assert_eq!(
                rejection(&error),
                "The expected applied-through sequence does not match the current durable \
                 rollup frontier. Nothing was rebuilt; verify again and pin the current \
                 frontier."
            );
            let statements = captured(&log);
            assert!(statements.iter().any(|s| s.contains("FOR UPDATE")));
            for statement in &statements {
                let upper = statement.to_uppercase();
                assert!(!upper.contains("TRUNCATE"), "{statement}");
                assert!(!upper.starts_with("DELETE"), "{statement}");
                assert!(!upper.starts_with("INSERT"), "{statement}");
            }
            // Rejected before the work-day facts or the comparison were read.
            assert!(!statements.iter().any(|s| s == WORK_DAY_STATS_SQL));
            assert!(!statements.iter().any(|s| s == VERIFICATION_SQL));
            assert!(statements
                .last()
                .expect("a statement")
                .starts_with("ROLLBACK"));
        }
        assert_eq!(month_surrogates(&pool), surrogates, "empty = {empty}");
        assert_eq!(UntouchedState::capture(&pool), untouched, "empty = {empty}");
    }
}

#[test]
fn more_than_the_supported_month_keys_are_rejected_before_any_monthly_mutation() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    // 100,001 represented month keys for one work, straight into the
    // work-day projection: every month from 1000-01 to 9333-05 inclusive.
    exec(
        &pool,
        &format!(
            "INSERT INTO metric_rollup_work_day (work_id, publication_id, platform_id, \
                 measure_id, day, country_code, institution_id, value, watermark) \
             SELECT '{}', NULL, '{}', '{}', m::date, NULL, NULL, 1, 1 \
             FROM generate_series(DATE '1000-01-01', DATE '9333-05-01', interval '1 month') m",
            fixture.work_id, fixture.platform_id, fixture.measure_id
        ),
    );
    exec(
        &pool,
        "UPDATE metric_rollup_work_day_state SET next_sequence = 2, applied_through_sequence = 1",
    );
    assert_eq!(
        scalar_i64(&pool, "(SELECT COUNT(*) FROM metric_rollup_work_day)"),
        METRIC_ROLLUP_REBUILD_MAX_MONTH_KEYS + 1
    );
    // A marker row that a rebuild would have truncated.
    exec(
        &pool,
        &format!(
            "INSERT INTO metric_rollup_work_month (work_id, publication_id, platform_id, \
                 measure_id, month_start, value, requires_country_coverage, \
                 requires_institution_coverage, watermark) \
             VALUES ('{}', NULL, '{}', '{}', DATE '1000-01-01', 999, FALSE, FALSE, 1)",
            fixture.work_id, fixture.platform_id, fixture.measure_id
        ),
    );
    let marker = month_rows(&pool);
    assert_eq!(marker.len(), 1);

    let (logged, log) = logging_pool();
    let error = rebuild(&logged, 1).expect_err("too many keys");
    assert_eq!(
        rejection(&error),
        "The work-day projection represents more month keys than one full monthly \
         rebuild supports. Nothing was rebuilt."
    );
    let statements = captured(&log);
    assert!(statements.iter().any(|s| s == WORK_DAY_STATS_SQL));
    assert!(!statements.iter().any(|s| s == VERIFICATION_SQL));
    assert!(!statements
        .iter()
        .any(|s| s.to_uppercase().contains("TRUNCATE")));
    assert_eq!(
        month_rows(&pool),
        marker,
        "the marker row survives untouched"
    );

    // The verification itself still runs and reports the envelope facts.
    let verified = verification(&pool);
    assert_eq!(
        verified.represented_month_key_count,
        METRIC_ROLLUP_REBUILD_MAX_MONTH_KEYS + 1
    );
    assert!(!verified.matches);
}

// ---------------------------------------------------------------------------
// Rebuild: healthy no-op, real rebuilds, and what they leave untouched
// ---------------------------------------------------------------------------

#[test]
fn a_healthy_rebuild_call_is_a_read_only_no_op_with_rebuilt_false() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, frontier) = settled_differential_fixture(&pool);
    let (logged, log) = logging_pool();
    let surrogates = month_surrogates(&pool);
    let rows_before = derived_tables(&pool);
    let untouched = UntouchedState::capture(&pool);
    // Any monthly or yearly write would raise; the healthy path performs
    // none.
    let _guards: Vec<InjectedTrigger> = DERIVED_TABLES
        .iter()
        .flat_map(|table| {
            [
                InjectedTrigger::failing(&pool, "BEFORE INSERT OR UPDATE OR DELETE", table),
                InjectedTrigger::install(
                    &pool,
                    "BEFORE TRUNCATE",
                    table,
                    "STATEMENT",
                    None,
                    "RAISE EXCEPTION 'thoth test failure injection'; RETURN NULL;",
                ),
            ]
        })
        .collect();

    for _ in 0..3 {
        log.lock().expect("statement log").clear();
        let result = rebuild(&logged, frontier).expect("healthy rebuild");
        assert!(!result.rebuilt);
        assert_exact_verification(&pool, &result.verification);

        // Timeouts first, then the state-row lock, then the facts and the
        // one verification, then commit: no truncate, delete or insert.
        let statements = captured(&log);
        let after_begin: Vec<&String> = statements
            .iter()
            .skip_while(|statement| !statement.to_uppercase().starts_with("BEGIN"))
            .skip(1)
            .collect();
        assert_eq!(after_begin[0].as_str(), REBUILD_LOCK_TIMEOUT_SQL);
        assert_eq!(after_begin[1].as_str(), REBUILD_STATEMENT_TIMEOUT_SQL);
        assert!(after_begin[2].contains("metric_rollup_work_day_state"));
        assert!(after_begin[2].ends_with("FOR UPDATE"));
        assert_eq!(after_begin[3].as_str(), WORK_DAY_STATS_SQL);
        assert_eq!(after_begin[4].as_str(), VERIFICATION_SQL);
        assert!(after_begin[5].to_uppercase().starts_with("COMMIT"));
        assert_eq!(after_begin.len(), 6, "{after_begin:?}");
    }
    assert_eq!(month_surrogates(&pool), surrogates);
    assert_eq!(derived_tables(&pool), rows_before);
    assert_eq!(UntouchedState::capture(&pool), untouched);
}

#[test]
fn an_empty_monthly_state_is_rebuilt_to_the_independent_expected_state_and_nothing_else_moves() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, frontier) = settled_differential_fixture(&pool);
    let incremental = month_state(&pool);
    let incremental_years = year_state(&pool);
    let oracle = oracle_month_state(&projection(&pool));
    let untouched = UntouchedState::capture(&pool);
    exec(&pool, REBUILD_TRUNCATE_SQL);
    assert_eq!(month_state(&pool), MonthState::default());
    assert_eq!(year_state(&pool), YearState::default());
    let (logged, log) = logging_pool();

    let result = rebuild(&logged, frontier).expect("rebuild");
    assert!(result.rebuilt);
    assert_exact_verification(&pool, &result.verification);
    assert_eq!(month_state(&pool), incremental, "rebuild vs incremental");
    assert_eq!(month_state(&pool), oracle, "rebuild vs oracle");
    assert_watermarks_within(&month_state(&pool), frontier);
    assert_eq!(
        year_state(&pool),
        incremental_years,
        "yearly rebuild vs incremental"
    );
    assert_year_watermarks_within(&year_state(&pool), frontier);

    // The receipt is the same verification a fresh read-only snapshot gives.
    assert_eq!(verification(&pool), result.verification);

    // Truncate, then the keyed recomputation in chunks, then the two
    // whole-table yearly derivations, then one more verification before
    // commit.
    let statements = captured(&log);
    let truncate = statements
        .iter()
        .position(|s| s == REBUILD_TRUNCATE_SQL)
        .expect("one truncate");
    let verifications: Vec<usize> = statements
        .iter()
        .enumerate()
        .filter(|(_, s)| *s == VERIFICATION_SQL)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(verifications.len(), 2);
    assert!(verifications[0] < truncate && truncate < verifications[1]);
    let last_month_statement = statements
        .iter()
        .rposition(|s| {
            MONTH_MAINTENANCE_STATEMENTS
                .iter()
                .any(|statement| s.starts_with(statement))
        })
        .expect("a monthly statement");
    let yearly: Vec<usize> = REBUILD_YEAR_STATEMENTS
        .iter()
        .map(|statement| {
            let positions: Vec<usize> = statements
                .iter()
                .enumerate()
                .filter(|(_, s)| *s == statement)
                .map(|(index, _)| index)
                .collect();
            assert_eq!(positions.len(), 1, "each yearly derivation runs once");
            positions[0]
        })
        .collect();
    assert!(last_month_statement < yearly[0] && yearly[0] < yearly[1]);
    assert!(yearly[1] < verifications[1]);
    assert!(
        !statements
            .iter()
            .any(|s| YEAR_MAINTENANCE_STATEMENTS.iter().any(|w| s.starts_with(w))),
        "a rebuild derives the yearly tables whole, never per key"
    );
    assert_eq!(
        statements
            .iter()
            .filter(|s| *s == REBUILD_TRUNCATE_SQL)
            .count(),
        1
    );
    let keys = represented_month_keys(&projection(&pool)) as usize;
    let chunks = keys.div_ceil(METRIC_ROLLUP_REBUILD_CHUNK_KEYS);
    assert_eq!(
        captured_month_statements(&log).len(),
        chunks * MONTH_MAINTENANCE_STATEMENT_COUNT,
        "one nine-statement recomputation per chunk"
    );
    assert!(statements
        .last()
        .expect("a statement")
        .starts_with("COMMIT"));

    // Work-day rows, deltas, the frontier row (including its timestamps),
    // canonical records and revisions, and the generic reconciliation
    // ledgers are byte-for-byte what they were.
    assert_eq!(UntouchedState::capture(&pool), untouched);
    assert_eq!(untouched.reconciliation_rows, 0);
}

#[test]
fn a_corrupted_monthly_state_is_replaced_whole_by_the_rebuild() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, frontier) = settled_differential_fixture(&pool);
    let incremental = month_state(&pool);
    let incremental_years = year_state(&pool);
    let surrogates = month_surrogates(&pool);
    let untouched = UntouchedState::capture(&pool);

    // Corruption in every family at once: a value, an identity, a flag, a
    // watermark, a missing row, an extra row, and a yearly value and flag.
    exec_one(
        &pool,
        "UPDATE metric_rollup_work_month SET value = value + 10 \
         WHERE rollup_work_month_id = (SELECT rollup_work_month_id \
             FROM metric_rollup_work_month ORDER BY rollup_work_month_id LIMIT 1)",
    );
    exec_one(
        &pool,
        "UPDATE metric_rollup_work_country_month SET country_code = 'ZZ' \
         WHERE rollup_work_country_month_id = (SELECT rollup_work_country_month_id \
             FROM metric_rollup_work_country_month ORDER BY rollup_work_country_month_id LIMIT 1)",
    );
    exec_one(
        &pool,
        "UPDATE metric_rollup_work_institution_month \
         SET requires_country_coverage = NOT requires_country_coverage \
         WHERE rollup_work_institution_month_id = (SELECT rollup_work_institution_month_id \
             FROM metric_rollup_work_institution_month \
             ORDER BY rollup_work_institution_month_id LIMIT 1)",
    );
    exec_one(
        &pool,
        "UPDATE metric_rollup_work_month_ambiguity SET watermark = 1 \
         WHERE rollup_work_month_ambiguity_id = (SELECT rollup_work_month_ambiguity_id \
             FROM metric_rollup_work_month_ambiguity WHERE watermark > 1 \
             ORDER BY rollup_work_month_ambiguity_id LIMIT 1)",
    );
    exec_one(
        &pool,
        "DELETE FROM metric_rollup_work_month WHERE rollup_work_month_id = \
             (SELECT rollup_work_month_id FROM metric_rollup_work_month \
              ORDER BY rollup_work_month_id DESC LIMIT 1)",
    );
    exec(
        &pool,
        &format!(
            "INSERT INTO metric_rollup_work_month (work_id, publication_id, platform_id, \
                 measure_id, month_start, value, requires_country_coverage, \
                 requires_institution_coverage, watermark) \
             VALUES ('{}', NULL, '{}', '{}', DATE '2031-06-01', 1, FALSE, FALSE, 1)",
            fixture.work_id, fixture.platform_id, fixture.measure_id
        ),
    );
    exec_one(
        &pool,
        "UPDATE metric_rollup_work_country_year SET value = value + 3 \
         WHERE rollup_work_country_year_id = (SELECT rollup_work_country_year_id \
             FROM metric_rollup_work_country_year ORDER BY rollup_work_country_year_id LIMIT 1)",
    );
    exec_one(
        &pool,
        "UPDATE metric_rollup_work_institution_year \
         SET requires_country_coverage = NOT requires_country_coverage \
         WHERE rollup_work_institution_year_id = (SELECT rollup_work_institution_year_id \
             FROM metric_rollup_work_institution_year \
             ORDER BY rollup_work_institution_year_id LIMIT 1)",
    );
    let corrupted = verification(&pool);
    assert!(!corrupted.matches);
    assert_eq!(corrupted.total.mismatched_rows, 1);
    assert_eq!(corrupted.total.missing_rows, 1);
    assert_eq!(corrupted.total.extra_rows, 1);
    assert_eq!(corrupted.country.missing_rows, 1);
    assert_eq!(corrupted.country.extra_rows, 1);
    assert_eq!(corrupted.institution.mismatched_rows, 1);
    assert_eq!(corrupted.ambiguity.mismatched_rows, 1);
    assert_eq!(corrupted.country_year.mismatched_rows, 1);
    assert_eq!(corrupted.institution_year.mismatched_rows, 1);

    let result = rebuild(&pool, frontier).expect("rebuild");
    assert!(result.rebuilt);
    assert_exact_verification(&pool, &result.verification);
    assert_eq!(month_state(&pool), incremental);
    assert_eq!(year_state(&pool), incremental_years);
    let rebuilt = month_surrogates(&pool);
    assert_eq!(rebuilt.len(), surrogates.len());
    assert!(
        rebuilt.iter().all(|id| !surrogates.contains(id)),
        "a real rebuild replaces every monthly and yearly row"
    );
    assert_eq!(UntouchedState::capture(&pool), untouched);
}

// ---------------------------------------------------------------------------
// Rebuild: rollback under injected failure, mismatch and the elapsed ceiling
// ---------------------------------------------------------------------------

/// Everything in the four monthly and the two yearly tables, surrogate ids
/// included.
type DerivedTables = (
    Vec<MetricRollupWorkMonth>,
    Vec<MetricRollupWorkCountryMonth>,
    Vec<MetricRollupWorkInstitutionMonth>,
    Vec<MetricRollupWorkMonthAmbiguity>,
    Vec<MetricRollupWorkCountryYear>,
    Vec<MetricRollupWorkInstitutionYear>,
);

fn derived_tables(pool: &PgPool) -> DerivedTables {
    (
        month_rows(pool),
        country_rows(pool),
        institution_rows(pool),
        ambiguity_rows(pool),
        country_year_rows(pool),
        institution_year_rows(pool),
    )
}

#[test]
fn an_injected_failure_after_the_truncate_rolls_back_all_six_projections() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, frontier) = settled_differential_fixture(&pool);
    // Corrupt one row so the rebuild takes the real path.
    exec_one(
        &pool,
        "UPDATE metric_rollup_work_month SET value = value + 1 \
         WHERE rollup_work_month_id = (SELECT rollup_work_month_id \
             FROM metric_rollup_work_month ORDER BY rollup_work_month_id LIMIT 1)",
    );
    let before = derived_tables(&pool);
    let untouched = UntouchedState::capture(&pool);

    for table in DERIVED_TABLES {
        let (logged, log) = logging_pool();
        {
            let _injected = InjectedTrigger::failing(&pool, "BEFORE INSERT", table);
            let error = rebuild(&logged, frontier).expect_err("the injected failure must fail");
            assert!(
                database_failure(&error).contains("thoth test failure injection"),
                "{table}: {error:?}"
            );
        }
        let statements = captured(&log);
        assert!(
            statements.iter().any(|s| s == REBUILD_TRUNCATE_SQL),
            "{table}: the failure happened after the truncate"
        );
        assert!(statements
            .last()
            .expect("a statement")
            .starts_with("ROLLBACK"));
        assert_eq!(
            derived_tables(&pool),
            before,
            "{table}: everything rolled back"
        );
        assert_eq!(UntouchedState::capture(&pool), untouched, "{table}");
    }

    // Without the injection the same call rebuilds.
    assert!(rebuild(&pool, frontier).expect("rebuild").rebuilt);
    assert_exact_verification(&pool, &verification(&pool));
}

#[test]
fn an_injected_failure_in_a_later_chunk_rolls_back_the_earlier_chunks_too() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    // 51 represented month keys of one work: the last one, in deterministic
    // key order, is alone in the second chunk.
    for index in 0..51_u32 {
        day_delta(
            &pool,
            &fixture,
            ymd(distinct_month(index)),
            AGG,
            i64::from(index) + 1,
        );
    }
    let frontier = apply_everything(&pool);
    assert_eq!(month_rows(&pool).len(), 51);
    exec_one(
        &pool,
        "UPDATE metric_rollup_work_month SET value = value + 1 \
         WHERE rollup_work_month_id = (SELECT rollup_work_month_id \
             FROM metric_rollup_work_month ORDER BY rollup_work_month_id LIMIT 1)",
    );
    let before = derived_tables(&pool);
    let last_month = distinct_month(50);

    let (logged, log) = logging_pool();
    {
        let _injected = InjectedTrigger::install(
            &pool,
            "BEFORE INSERT",
            "metric_rollup_work_month",
            "ROW",
            Some(&format!("NEW.month_start = DATE '{last_month}'")),
            "RAISE EXCEPTION 'thoth test failure injection'; RETURN NULL;",
        );
        rebuild(&logged, frontier).expect_err("the second chunk must fail");
    }
    // The first chunk's nine statements ran to completion and the second
    // chunk had begun; all of it rolled back.
    let month_statements = captured_month_statements(&log);
    assert!(
        month_statements.len() > MONTH_MAINTENANCE_STATEMENT_COUNT,
        "{month_statements:?}"
    );
    assert_eq!(
        &month_statements[..MONTH_MAINTENANCE_STATEMENT_COUNT],
        (0..MONTH_MAINTENANCE_STATEMENT_COUNT).collect::<Vec<_>>()
    );
    assert!(captured(&log)
        .last()
        .expect("a statement")
        .starts_with("ROLLBACK"));
    assert_eq!(derived_tables(&pool), before);

    let result = rebuild(&pool, frontier).expect("rebuild");
    assert!(result.rebuilt);
    assert_eq!(result.verification.total, exact_family(51));
    assert_eq!(result.verification.represented_month_key_count, 51);
}

#[test]
fn a_post_rebuild_verification_mismatch_rolls_back_the_whole_rebuild() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, frontier) = settled_differential_fixture(&pool);
    let untouched = UntouchedState::capture(&pool);

    // From empty, and from corrupted state: a monthly writer, or a yearly
    // writer, that silently produces a wrong row is caught by the
    // post-rebuild verification and nothing commits.
    for (start, corrupted_table) in [
        ("empty", "metric_rollup_work_institution_month"),
        ("corrupted", "metric_rollup_work_institution_month"),
        ("empty", "metric_rollup_work_country_year"),
        ("corrupted", "metric_rollup_work_institution_year"),
    ] {
        if start == "empty" {
            exec(&pool, REBUILD_TRUNCATE_SQL);
        } else {
            assert!(rebuild(&pool, frontier).expect("restore").rebuilt);
            exec_one(
                &pool,
                "UPDATE metric_rollup_work_country_month SET value = value + 1 \
                 WHERE rollup_work_country_month_id = (SELECT rollup_work_country_month_id \
                     FROM metric_rollup_work_country_month \
                     ORDER BY rollup_work_country_month_id LIMIT 1)",
            );
        }
        let before = derived_tables(&pool);
        let (logged, log) = logging_pool();
        {
            let _corrupting = InjectedTrigger::install(
                &pool,
                "BEFORE INSERT",
                corrupted_table,
                "ROW",
                None,
                "NEW.value := NEW.value + 1; RETURN NEW;",
            );
            let error = rebuild(&logged, frontier).expect_err("the mismatch must fail");
            assert!(
                matches!(&error, ThothError::InternalError(message)
                    if message.contains("do not match their independently derived expected state")),
                "{start} / {corrupted_table}: {error:?}"
            );
        }
        let statements = captured(&log);
        assert_eq!(
            statements.iter().filter(|s| *s == VERIFICATION_SQL).count(),
            2,
            "{start} / {corrupted_table}: both verifications ran"
        );
        assert!(statements
            .last()
            .expect("a statement")
            .starts_with("ROLLBACK"));
        assert_eq!(
            derived_tables(&pool),
            before,
            "{start} / {corrupted_table}: nothing committed"
        );
        assert_eq!(
            UntouchedState::capture(&pool),
            untouched,
            "{start} / {corrupted_table}"
        );
    }
    assert!(rebuild(&pool, frontier).expect("restore").rebuilt);
    assert_exact_verification(&pool, &verification(&pool));
}

#[test]
fn exceeding_the_elapsed_ceiling_fails_and_rolls_back_at_every_checkpoint() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, frontier) = settled_differential_fixture(&pool);
    let untouched = UntouchedState::capture(&pool);
    let message = "The monthly rebuild exceeded its server-side elapsed ceiling and was rolled \
                   back. Nothing was rebuilt.";

    // Healthy state: the checkpoint immediately after the initial
    // verification fires, before the no-op return.
    let before = derived_tables(&pool);
    let (logged, log) = logging_pool();
    let error = rebuild_metric_rollup_months_within(&logged, &frontier.to_string(), Duration::ZERO)
        .expect_err("ceiling");
    assert_eq!(rejection(&error), message);
    assert!(captured(&log)
        .last()
        .expect("a statement")
        .starts_with("ROLLBACK"));
    assert_eq!(derived_tables(&pool), before);

    // Empty state: the same checkpoint fires before the truncate.
    exec(&pool, REBUILD_TRUNCATE_SQL);
    let (logged, log) = logging_pool();
    let error = rebuild_metric_rollup_months_within(&logged, &frontier.to_string(), Duration::ZERO)
        .expect_err("ceiling");
    assert_eq!(rejection(&error), message);
    assert!(!captured(&log).iter().any(|s| s == REBUILD_TRUNCATE_SQL));
    assert_eq!(month_state(&pool), MonthState::default());
    assert_eq!(year_state(&pool), YearState::default());

    // A ceiling that admits the initial verification but not the first
    // chunk: the truncate and the first chunk ran and were rolled back.
    let started = Instant::now();
    let initial = verification(&pool);
    let initial_cost = started.elapsed();
    assert!(!initial.matches);
    let (logged, log) = logging_pool();
    let _pause = InjectedTrigger::install(
        &pool,
        "AFTER INSERT",
        "metric_rollup_work_month_ambiguity",
        "STATEMENT",
        None,
        "PERFORM pg_sleep(1.5); RETURN NULL;",
    );
    let error = rebuild_metric_rollup_months_within(
        &logged,
        &frontier.to_string(),
        initial_cost + Duration::from_millis(500),
    )
    .expect_err("ceiling between chunks");
    assert_eq!(rejection(&error), message);
    let statements = captured(&log);
    assert!(statements.iter().any(|s| s == REBUILD_TRUNCATE_SQL));
    assert!(!captured_month_statements(&log).is_empty());
    assert!(statements
        .last()
        .expect("a statement")
        .starts_with("ROLLBACK"));
    assert_eq!(
        month_state(&pool),
        MonthState::default(),
        "nothing committed"
    );
    assert_eq!(year_state(&pool), YearState::default());
    assert_eq!(UntouchedState::capture(&pool), untouched);
    drop(_pause);

    // A ceiling that admits the whole monthly replay but not the yearly
    // derivation: the truncate, every chunk and the first yearly statement
    // ran and were rolled back.
    let (logged, log) = logging_pool();
    let _pause = InjectedTrigger::install(
        &pool,
        "BEFORE INSERT",
        "metric_rollup_work_country_year",
        "STATEMENT",
        None,
        "PERFORM pg_sleep(1.5); RETURN NULL;",
    );
    let started = Instant::now();
    let error = rebuild_metric_rollup_months_within(
        &logged,
        &frontier.to_string(),
        started.elapsed() + initial_cost + Duration::from_millis(1200),
    )
    .expect_err("ceiling after the yearly derivation");
    assert_eq!(rejection(&error), message);
    let statements = captured(&log);
    assert!(statements.iter().any(|s| s == REBUILD_YEAR_STATEMENTS[0]));
    assert!(statements
        .last()
        .expect("a statement")
        .starts_with("ROLLBACK"));
    assert_eq!(month_state(&pool), MonthState::default());
    assert_eq!(year_state(&pool), YearState::default());
    drop(_pause);

    // The production ceiling admits the whole rebuild.
    assert!(rebuild(&pool, frontier).expect("rebuild").rebuilt);
    assert_exact_verification(&pool, &verification(&pool));
}

#[test]
fn a_lock_timeout_behind_a_held_state_row_fails_the_rebuild_without_mutation() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, frontier) = settled_differential_fixture(&pool);
    exec(&pool, REBUILD_TRUNCATE_SQL);

    let held = HeldTransaction::start(
        "SELECT 1 FROM metric_rollup_work_day_state WHERE state_id = 1 FOR UPDATE".to_string(),
    );
    let started = Instant::now();
    let error = rebuild(&pool, frontier).expect_err("the lock timeout must fire");
    let waited = started.elapsed();
    held.commit();
    assert!(
        database_failure(&error).contains("lock timeout"),
        "unexpected failure: {error:?}"
    );
    assert!(
        waited >= Duration::from_secs(5) && waited < Duration::from_secs(20),
        "waited {waited:?}"
    );
    assert_eq!(
        month_state(&pool),
        MonthState::default(),
        "nothing was rebuilt"
    );
    assert_eq!(state(&pool).applied_through_sequence, frontier);

    // Once the row is free the same call rebuilds.
    assert!(rebuild(&pool, frontier).expect("rebuild").rebuilt);
}

// ---------------------------------------------------------------------------
// Rebuild: serialization through the singleton state row
// ---------------------------------------------------------------------------

#[test]
fn a_rebuild_waits_behind_a_held_state_row_and_then_proceeds() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, frontier) = settled_differential_fixture(&pool);
    let held = HeldTransaction::start(
        "SELECT 1 FROM metric_rollup_work_day_state WHERE state_id = 1 FOR UPDATE".to_string(),
    );
    let waiting_before = backends_waiting_on_a_lock(&pool);

    let rebuild_pool = Arc::clone(&pool);
    let rebuilding = thread::spawn(move || rebuild(&rebuild_pool, frontier));
    thread::sleep(Duration::from_millis(400));
    assert!(
        !rebuilding.is_finished(),
        "the rebuild must wait for the row"
    );
    assert_eq!(backends_waiting_on_a_lock(&pool), waiting_before + 1);

    held.commit();
    let result = rebuilding.join().expect("join").expect("rebuild");
    assert!(!result.rebuilt);
    assert_exact_verification(&pool, &result.verification);
}

#[test]
fn normal_completion_and_allocation_wait_behind_a_rebuild_and_then_resume_correctly() {
    let (_guard, _registry_pool) = setup_registry_db();
    let pool = wide_pool();
    let (fixture, frontier) = settled_differential_fixture(&pool);

    // A live claimed batch to complete, and a fresh delta to allocate, both
    // prepared before the rebuild starts.
    for on in [DAY_ONE, DAY_TWO] {
        day_delta(&pool, &fixture, on, GB, 3);
    }
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 50).expect("claim");
    assert_eq!(claims.len(), 2);
    let token = claims[0].claim_token;
    let record_id = insert_day_record(&pool, &fixture, "identity-late", day(DAY_THREE), AGG);
    let revision_id = insert_current_revision(&pool, &fixture, record_id, 1, 4);

    // A real rebuild that pauses for two seconds while holding the state row.
    exec(&pool, REBUILD_TRUNCATE_SQL);
    let _pause = InjectedTrigger::install(
        &pool,
        "BEFORE TRUNCATE",
        "metric_rollup_work_month",
        "STATEMENT",
        None,
        "PERFORM pg_sleep(2); RETURN NULL;",
    );
    let waiting_before = backends_waiting_on_a_lock(&pool);
    let rebuild_pool = Arc::clone(&pool);
    // The rebuild holds the state row through the injected two-second pause,
    // so neither waiter can finish before this bound. (Its own return is no
    // bound: the row is released at COMMIT, before the rebuild's client has
    // its reply, so a woken waiter may return first.)
    let rebuild_started = Instant::now();
    let rebuilding = thread::spawn(move || rebuild(&rebuild_pool, frontier));
    thread::sleep(Duration::from_millis(500));

    let completion_pool = Arc::clone(&pool);
    let completing = thread::spawn(move || {
        let result = complete_metric_rollup_deltas(&completion_pool, CLAIMANT, token);
        (result, Instant::now())
    });
    let ingest_pool = Arc::clone(&pool);
    let allocating = thread::spawn(move || {
        let result = insert_delta_row(&ingest_pool, None, record_id, revision_id, 4, "PENDING");
        (result, Instant::now())
    });
    thread::sleep(Duration::from_millis(500));

    assert!(
        !rebuilding.is_finished(),
        "the rebuild is still holding the row"
    );
    assert!(!completing.is_finished(), "the completion must wait");
    assert!(!allocating.is_finished(), "the allocation must wait");
    assert_eq!(
        backends_waiting_on_a_lock(&pool),
        waiting_before + 2,
        "both wait on a lock"
    );
    assert_eq!(state(&pool).applied_through_sequence, frontier);

    let result = rebuilding.join().expect("join").expect("rebuild");
    assert!(result.rebuilt);
    assert_eq!(result.verification.applied_through_sequence, frontier);

    let held_until = rebuild_started + Duration::from_secs(2);
    let (completion_result, completion_done) = completing.join().expect("join");
    let watermark = completion_result.expect("the completion resumes");
    assert_eq!(watermark.applied_through_sequence, frontier + 2);
    assert!(completion_done >= held_until);
    let (allocation_result, allocation_done) = allocating.join().expect("join");
    allocation_result.expect("the allocation resumes");
    assert!(allocation_done >= held_until);

    // The completion maintained its months incrementally on top of the
    // rebuilt state, the new delta took the next position, and the whole
    // monthly state is exact against the independent verifier.
    let latest = deltas(&pool);
    assert_eq!(
        latest.last().expect("the newest delta").work_day_sequence,
        Some(frontier + 3)
    );
    assert_eq!(state(&pool).applied_through_sequence, frontier + 2);
    assert_eq!(month_state(&pool), oracle_month_state(&projection(&pool)));
    assert_eq!(year_state(&pool), oracle_year_state(&projection(&pool)));
    let verified = verification(&pool);
    assert_exact_verification(&pool, &verified);
    assert_eq!(verified.applied_through_sequence, frontier + 2);
    assert_eq!(verified.next_sequence, frontier + 4);
}

// ---------------------------------------------------------------------------
// Verification versus rebuild: the TRUNCATE MVCC anomaly is closed
// ---------------------------------------------------------------------------

/// A pause point inside a pooled connection's own thread.
///
/// The instrumentation hook runs synchronously before a statement is sent,
/// so blocking in it holds the connection's transaction open — locks held,
/// snapshot frozen or not yet frozen, exactly as it stands — with the next
/// statement not yet issued. That is what lets a test freeze the production
/// verifier or the production rebuild at a chosen statement, deterministic
/// and without sleeping, and release it when the other side has produced
/// its lock evidence. It fires once, for the first statement whose text
/// starts with `prefix`.
#[derive(Debug)]
struct PausePoint {
    prefix: &'static str,
    armed: AtomicBool,
    reached: Sender<()>,
    release: Mutex<Receiver<()>>,
    log: Arc<Mutex<Vec<String>>>,
}

/// The pool customizer that installs a [`PausePoint`] on every connection.
#[derive(Debug)]
struct PauseCustomizer(Arc<PausePoint>);

impl CustomizeConnection<PgConnection, diesel::r2d2::Error> for PauseCustomizer {
    fn on_acquire(&self, connection: &mut PgConnection) -> Result<(), diesel::r2d2::Error> {
        let pause = Arc::clone(&self.0);
        connection.set_instrumentation(move |event: InstrumentationEvent<'_>| {
            if let InstrumentationEvent::StartQuery { query, .. } = event {
                let text = query.to_string();
                if text.starts_with(pause.prefix) && pause.armed.swap(false, Ordering::SeqCst) {
                    // If the test has already failed and dropped its handle,
                    // both calls just return, so the paused connection continues
                    // and releases its locks instead of hanging.
                    let _ = pause.reached.send(());
                    let _ = pause.release.lock().expect("release channel").recv();
                }
                pause.log.lock().expect("statement log").push(text);
            }
        });
        Ok(())
    }
}

/// The test's handle on a [`PausePoint`].
pub(crate) struct PauseHandle {
    reached: Receiver<()>,
    release: Sender<()>,
}

impl PauseHandle {
    /// Wait until the paused connection has reached its statement.
    pub(crate) fn wait_reached(&self) {
        match self.reached.recv_timeout(Duration::from_secs(30)) {
            Ok(()) => {}
            Err(RecvTimeoutError::Timeout) => panic!("the pause point was not reached"),
            Err(RecvTimeoutError::Disconnected) => panic!("the paused connection went away"),
        }
    }

    pub(crate) fn release(&self) {
        self.release
            .send(())
            .expect("the paused connection is waiting");
    }
}

impl Drop for PauseHandle {
    /// A test that fails before releasing still lets the paused connection
    /// run to completion, so its transaction and locks end promptly.
    fn drop(&mut self) {
        let _ = self.release.send(());
    }
}

/// A one-connection pool that pauses before the first statement starting
/// with `prefix`, and captures every statement.
pub(crate) fn pausing_pool(
    prefix: &'static str,
) -> (Arc<PgPool>, PauseHandle, Arc<Mutex<Vec<String>>>) {
    let (reached_tx, reached_rx) = channel();
    let (release_tx, release_rx) = channel();
    let log = Arc::new(Mutex::new(Vec::new()));
    let pause = Arc::new(PausePoint {
        prefix,
        armed: AtomicBool::new(true),
        reached: reached_tx,
        release: Mutex::new(release_rx),
        log: Arc::clone(&log),
    });
    let pool = Pool::builder()
        .max_size(1)
        .connection_customizer(Box::new(PauseCustomizer(pause)))
        .build(ConnectionManager::<PgConnection>::new(test_db_url()))
        .expect("Failed to create the pausing pool");
    (
        Arc::new(pool),
        PauseHandle {
            reached: reached_rx,
            release: release_tx,
        },
        log,
    )
}

/// `(pid, granted)` of every relation lock of `mode` on `table`, from the
/// server's own lock table.
pub(crate) fn relation_locks(pool: &PgPool, table: &str, mode: &str) -> Vec<(i32, bool)> {
    #[derive(diesel::QueryableByName)]
    struct LockRow {
        #[diesel(sql_type = diesel::sql_types::Integer)]
        pid: i32,
        #[diesel(sql_type = diesel::sql_types::Bool)]
        granted: bool,
    }
    let mut connection = pool.get().expect("Failed to get DB connection");
    sql_query(
        "SELECT l.pid, l.granted FROM pg_locks l \
         JOIN pg_class c ON c.oid = l.relation \
         WHERE l.locktype = 'relation' AND c.relnamespace = 'public'::regnamespace \
           AND c.relname = $1 AND l.mode = $2 \
         ORDER BY l.pid",
    )
    .bind::<diesel::sql_types::Text, _>(table)
    .bind::<diesel::sql_types::Text, _>(mode)
    .load::<LockRow>(&mut connection)
    .expect("Failed to read pg_locks")
    .into_iter()
    .map(|row| (row.pid, row.granted))
    .collect()
}

/// `(wait_event_type, current query)` of one backend.
pub(crate) fn backend(pool: &PgPool, pid: i32) -> (Option<String>, String) {
    #[derive(diesel::QueryableByName)]
    struct ActivityRow {
        #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::Text>)]
        wait_event_type: Option<String>,
        #[diesel(sql_type = diesel::sql_types::Text)]
        query: String,
    }
    let mut connection = pool.get().expect("Failed to get DB connection");
    let row = sql_query("SELECT wait_event_type, query FROM pg_stat_activity WHERE pid = $1")
        .bind::<diesel::sql_types::Integer, _>(pid)
        .load::<ActivityRow>(&mut connection)
        .expect("Failed to read pg_stat_activity")
        .pop()
        .expect("the backend exists");
    (row.wait_event_type, row.query)
}

/// Poll the server's lock table until `condition` holds, or fail after
/// thirty seconds. Waiting on evidence, not on elapsed time.
pub(crate) fn wait_for_lock_evidence(label: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !condition() {
        assert!(
            Instant::now() < deadline,
            "{label}: lock evidence never appeared"
        );
        thread::sleep(Duration::from_millis(25));
    }
}

/// The pids holding a granted lock of `mode` on all six derived tables.
pub(crate) fn holders_on_all_derived_tables(pool: &PgPool, mode: &str) -> Vec<i32> {
    let mut holders: Option<BTreeSet<i32>> = None;
    for table in DERIVED_TABLES {
        let pids: BTreeSet<i32> = relation_locks(pool, table, mode)
            .into_iter()
            .filter(|(_, granted)| *granted)
            .map(|(pid, _)| pid)
            .collect();
        holders = Some(match holders {
            None => pids,
            Some(so_far) => so_far.intersection(&pids).copied().collect(),
        });
    }
    holders.unwrap_or_default().into_iter().collect()
}

#[test]
fn a_verifier_holding_its_monthly_locks_blocks_a_real_rebuild_until_it_commits() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, frontier) = settled_differential_fixture(&pool);
    let oracle = oracle_month_state(&projection(&pool));
    let years = oracle_year_state(&projection(&pool));
    // Empty monthly and yearly state, so the rebuild must take the real
    // TRUNCATE path and the verifier's snapshot has an unmistakable
    // identity: every expected row missing, nothing actual.
    exec(&pool, REBUILD_TRUNCATE_SQL);

    // The production verifier, paused just before its comparison: its lock
    // is held, its snapshot is frozen, and its transaction is open.
    let (paused, pause, verifier_log) = pausing_pool(VERIFICATION_SQL);
    let verifying = thread::spawn(move || verify_metric_rollup_months(&paused));
    pause.wait_reached();
    let holders = holders_on_all_derived_tables(&pool, "AccessShareLock");
    assert_eq!(
        holders.len(),
        1,
        "the verifier holds ACCESS SHARE on all six: {holders:?}"
    );
    let verifier_pid = holders[0];

    // A real rebuild now runs its whole pre-truncate path and must stop at
    // the TRUNCATE, queued for ACCESS EXCLUSIVE behind the verifier's lock.
    let rebuild_pool = Arc::clone(&pool);
    let rebuilding = thread::spawn(move || rebuild(&rebuild_pool, frontier));
    let mut rebuild_pid = 0;
    wait_for_lock_evidence("rebuild queued behind the verifier", || {
        relation_locks(&pool, "metric_rollup_work_month", "AccessExclusiveLock")
            .into_iter()
            .any(|(pid, granted)| {
                rebuild_pid = pid;
                !granted
            })
    });
    assert_ne!(rebuild_pid, verifier_pid);
    let (wait_event_type, query) = backend(&pool, rebuild_pid);
    assert_eq!(wait_event_type.as_deref(), Some("Lock"), "{query}");
    assert!(query.starts_with("TRUNCATE TABLE"), "{query}");
    for table in DERIVED_TABLES {
        assert!(
            relation_locks(&pool, table, "AccessExclusiveLock")
                .iter()
                .all(|(pid, granted)| *pid != rebuild_pid || !*granted),
            "{table}: the rebuild holds no exclusive lock while the verifier is open"
        );
    }
    assert!(!rebuilding.is_finished());
    assert!(!verifying.is_finished());

    // Release the verifier: it completes under its own snapshot and commits,
    // and only then can the rebuild truncate. The ordering is established by
    // the lock evidence above and by the content each side returns, never by
    // comparing clocks across threads.
    pause.release();
    let verified = verifying.join().expect("join").expect("verification");
    let rebuilt = rebuilding.join().expect("join").expect("rebuild");

    // One coherent pre-rebuild snapshot: the empty monthly state it locked,
    // not a partially or fully rebuilt one.
    assert!(!verified.matches);
    let missing = |rows: usize| family(rows as i64, 0, rows as i64, 0, 0);
    assert_eq!(verified.total, missing(oracle.totals.len()));
    assert_eq!(verified.country, missing(oracle.countries.len()));
    assert_eq!(verified.institution, missing(oracle.institutions.len()));
    assert_eq!(verified.ambiguity, missing(oracle.ambiguity.len()));
    assert_eq!(verified.country_year, missing(years.countries.len()));
    assert_eq!(verified.institution_year, missing(years.institutions.len()));
    assert_eq!(verified.applied_through_sequence, frontier);
    let statements = captured(&verifier_log);
    let lock = statements
        .iter()
        .position(|s| s == VERIFICATION_LOCK_SQL)
        .expect("the lock");
    let first_query = statements
        .iter()
        .position(|s| s == TRANSACTION_MODE_SQL)
        .expect("the first query");
    assert!(lock < first_query);

    // The rebuild then succeeded whole, and the final state verifies exact.
    assert!(rebuilt.rebuilt);
    assert!(rebuilt.verification.matches);
    assert_eq!(month_state(&pool), oracle);
    assert_eq!(year_state(&pool), years);
    let after = verification(&pool);
    assert_exact_verification(&pool, &after);
    assert_eq!(after, rebuilt.verification);
}

#[test]
fn a_verifier_waits_before_its_snapshot_while_a_real_rebuild_holds_the_monthly_tables() {
    let (_guard, pool) = setup_registry_db();
    let (_fixture, frontier) = settled_differential_fixture(&pool);
    let oracle = oracle_month_state(&projection(&pool));
    exec(&pool, REBUILD_TRUNCATE_SQL);

    // The production rebuild, paused just after its TRUNCATE executed: it
    // holds ACCESS EXCLUSIVE on all six derived tables and has not
    // repopulated them yet.
    let (paused, pause, rebuild_log) = pausing_pool(REBUILD_MONTH_KEYS_SQL);
    let rebuilding = thread::spawn(move || rebuild(&paused, frontier));
    pause.wait_reached();
    let holders = holders_on_all_derived_tables(&pool, "AccessExclusiveLock");
    assert_eq!(
        holders.len(),
        1,
        "the rebuild holds ACCESS EXCLUSIVE on all six: {holders:?}"
    );
    let rebuild_pid = holders[0];
    assert!(captured(&rebuild_log)
        .iter()
        .any(|s| s == REBUILD_TRUNCATE_SQL));

    // The production verifier must now wait at its LOCK, before any query
    // and therefore before it has a snapshot at all.
    let (logged, verifier_log) = logging_pool();
    let verifying = thread::spawn(move || verify_metric_rollup_months(&logged));
    let mut verifier_pid = 0;
    wait_for_lock_evidence("verifier queued behind the rebuild", || {
        relation_locks(&pool, "metric_rollup_work_month", "AccessShareLock")
            .into_iter()
            .any(|(pid, granted)| {
                verifier_pid = pid;
                !granted
            })
    });
    assert_ne!(verifier_pid, rebuild_pid);
    let (wait_event_type, query) = backend(&pool, verifier_pid);
    assert_eq!(wait_event_type.as_deref(), Some("Lock"), "{query}");
    assert!(query.starts_with("LOCK TABLE"), "{query}");
    assert!(!verifying.is_finished());
    // Inside its transaction the verifier has issued the timeout and the
    // lock and nothing else: no query, so no snapshot. (The pool's own
    // connection check on checkout precedes BEGIN and is not part of it.)
    let in_transaction: Vec<String> = captured(&verifier_log)
        .into_iter()
        .skip_while(|s| !s.to_uppercase().starts_with("BEGIN"))
        .skip(1)
        .collect();
    assert_eq!(
        in_transaction,
        vec![
            VERIFICATION_STATEMENT_TIMEOUT_SQL.to_string(),
            VERIFICATION_LOCK_SQL.to_string()
        ],
        "no query has been issued yet"
    );

    // Release the rebuild: it repopulates, verifies and commits; the
    // verifier then obtains its lock, freezes its snapshot, and sees exactly
    // the committed rebuilt state. Had its snapshot been frozen before the
    // rebuild's TRUNCATE committed, the non-MVCC-safe truncate would have
    // shown it four empty tables and every expected row as missing.
    pause.release();
    let rebuilt = rebuilding.join().expect("join").expect("rebuild");
    assert!(rebuilt.rebuilt);
    let verified = verifying.join().expect("join").expect("verification");
    assert!(verified.matches, "{verified:?}");
    assert_eq!(verified, rebuilt.verification);
    assert_exact_verification(&pool, &verified);
    assert_eq!(month_state(&pool), oracle);
    assert_eq!(year_state(&pool), oracle_year_state(&projection(&pool)));
}

// ---------------------------------------------------------------------------
// Performance evidence (MET-WP4-03A-OPS-02, Amendments 1 and 2)
// ---------------------------------------------------------------------------

/// Bounded local evidence for the implementation report: on the
/// production-shaped `MET-WP4-03A` fixture, the read-only verification
/// (2 warm-ups, 10 measured), five real rebuilds from empty or corrupted
/// monthly state, and ten healthy no-op rebuild calls. Durations are
/// printed raw with p50/p95/max and the approved bounds are asserted. Run
/// explicitly with `--ignored --nocapture`.
#[test]
#[ignore = "bounded local performance evidence; run explicitly"]
fn evidence_month_verification_and_rebuild_envelope() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    let works: i64 = std::env::var("THOTH_EVIDENCE_WORKS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(2_000);
    let started = Instant::now();
    let rows = seed_production_shaped_days(&pool, &fixture, works);
    let frontier = state(&pool).applied_through_sequence;
    let keys = scalar_i64(
        &pool,
        "(SELECT COUNT(*) FROM (SELECT DISTINCT work_id, platform_id, measure_id, \
             date_trunc('month', day) FROM metric_rollup_work_day) k)",
    );
    println!(
        "fixture: {rows} work-day rows over {works} works x 365 days, {keys} represented month keys, \
         frontier {frontier}, seeded in {:?}",
        started.elapsed()
    );
    let report = |label: &str, samples: &mut Vec<Duration>| {
        let raw: Vec<String> = samples
            .iter()
            .map(|d| format!("{:.3}s", d.as_secs_f64()))
            .collect();
        let (p50, p95, max) = percentiles(samples);
        println!(
            "{label}: raw [{}]; p50 {:.3}s p95 {:.3}s max {:.3}s",
            raw.join(", "),
            p50 as f64 / 1e6,
            p95 as f64 / 1e6,
            max as f64 / 1e6
        );
        (p50, p95, max)
    };

    // Initial population from empty monthly state (real rebuild 1 of 5).
    let mut rebuilds = Vec::new();
    for run in 1..=5 {
        if run % 2 == 1 {
            exec(&pool, REBUILD_TRUNCATE_SQL);
        } else {
            exec_one(
                &pool,
                "UPDATE metric_rollup_work_month SET value = value + 1 \
                 WHERE rollup_work_month_id = (SELECT rollup_work_month_id \
                     FROM metric_rollup_work_month ORDER BY rollup_work_month_id LIMIT 1)",
            );
        }
        let started = Instant::now();
        let result = rebuild(&pool, frontier).expect("rebuild");
        let elapsed = started.elapsed();
        assert!(result.rebuilt, "run {run} must take the real rebuild path");
        assert!(result.verification.matches);
        println!(
            "real rebuild {run} ({}): {:.3}s; totals {} country {} institution {} ambiguity {} \
             country_year {} institution_year {}",
            if run % 2 == 1 {
                "from empty"
            } else {
                "from corrupted"
            },
            elapsed.as_secs_f64(),
            result.verification.total.actual_rows,
            result.verification.country.actual_rows,
            result.verification.institution.actual_rows,
            result.verification.ambiguity.actual_rows,
            result.verification.country_year.actual_rows,
            result.verification.institution_year.actual_rows,
        );
        rebuilds.push(elapsed);
    }
    let (_p50, _p95, rebuild_max) = report("real rebuild (5 measured)", &mut rebuilds);

    // Verification: two warm-ups, ten measured, over the healthy state.
    let mut verifications = Vec::new();
    for run in 0..12 {
        let started = Instant::now();
        let verified = verification(&pool);
        let elapsed = started.elapsed();
        assert!(verified.matches);
        assert_eq!(verified.represented_month_key_count, keys);
        if run < 2 {
            println!(
                "verification warm-up {}: {:.3}s",
                run + 1,
                elapsed.as_secs_f64()
            );
        } else {
            verifications.push(elapsed);
        }
    }
    let (_p50, verification_p95, _max) = report("verification (10 measured)", &mut verifications);

    // Healthy no-op rebuild: ten measured.
    let mut noops = Vec::new();
    for _ in 0..10 {
        let started = Instant::now();
        let result = rebuild(&pool, frontier).expect("healthy rebuild");
        let elapsed = started.elapsed();
        assert!(!result.rebuilt);
        assert!(result.verification.matches);
        noops.push(elapsed);
    }
    let (_p50, noop_p95, _max) = report("healthy no-op rebuild (10 measured)", &mut noops);

    println!(
        "historical MET-WP4-03A full-rebuild observations for diagnostic comparison only: \
         11.3s, 11.4s (two runs, not a p95)"
    );
    assert!(
        rows >= 1_100_000 && keys >= 24_000,
        "fixture too small: {rows} rows, {keys} keys"
    );
    assert!(verification_p95 < 30_000_000, "verification p95 >= 30s");
    assert!(rebuild_max < 120_000_000, "real rebuild max >= 120s");
    assert!(noop_p95 < 30_000_000, "healthy no-op p95 >= 30s");
}

// ===========================================================================
// MET-WP4-03C: derived yearly section projections
// ===========================================================================

/// The Diesel migration version of `thoth-api/migrations/20260928_v1.9.0`.
const MET_WP4_03C_MIGRATION_VERSION: &str = "20260928";

// ---------------------------------------------------------------------------
// Yearly row readers, logical yearly state and the independent oracle
// ---------------------------------------------------------------------------

pub(crate) fn country_year_rows(pool: &PgPool) -> Vec<MetricRollupWorkCountryYear> {
    let mut connection = pool.get().expect("Failed to get DB connection");
    let mut rows: Vec<MetricRollupWorkCountryYear> = metric_rollup_work_country_year::table
        .load(&mut connection)
        .expect("Failed to load the yearly country projection");
    rows.sort_by_key(|row| {
        (
            row.year_start,
            row.work_id,
            row.publication_id,
            row.country_code.clone(),
            row.value,
        )
    });
    rows
}

fn institution_year_rows(pool: &PgPool) -> Vec<MetricRollupWorkInstitutionYear> {
    let mut connection = pool.get().expect("Failed to get DB connection");
    let mut rows: Vec<MetricRollupWorkInstitutionYear> = metric_rollup_work_institution_year::table
        .load(&mut connection)
        .expect("Failed to load the yearly institution projection");
    rows.sort_by_key(|row| {
        (
            row.year_start,
            row.work_id,
            row.publication_id,
            row.institution_id,
            row.value,
        )
    });
    rows
}

/// `(year_start, publication_id, country_code, value, requires_institution, watermark)`.
type CountryYearFact = (NaiveDate, Option<Uuid>, String, i64, bool, i64);
/// `(year_start, publication_id, institution_id, value, requires_country, watermark)`.
type InstitutionYearFact = (NaiveDate, Option<Uuid>, Uuid, i64, bool, i64);

fn country_years(pool: &PgPool) -> Vec<CountryYearFact> {
    country_year_rows(pool)
        .into_iter()
        .map(|row| {
            (
                row.year_start,
                row.publication_id,
                row.country_code,
                row.value,
                row.requires_institution_coverage,
                row.watermark,
            )
        })
        .collect()
}

fn institution_years(pool: &PgPool) -> Vec<InstitutionYearFact> {
    institution_year_rows(pool)
        .into_iter()
        .map(|row| {
            (
                row.year_start,
                row.publication_id,
                row.institution_id,
                row.value,
                row.requires_country_coverage,
                row.watermark,
            )
        })
        .collect()
}

/// The country identity with `year_start` in place of `month_start`.
type CountryYearIdentity = (Uuid, Option<Uuid>, Uuid, Uuid, NaiveDate, String);
/// The institution identity with `year_start` in place of `month_start`.
type InstitutionYearIdentity = (Uuid, Option<Uuid>, Uuid, Uuid, NaiveDate, Uuid);

/// The two yearly datasets by logical identity, without surrogate ids.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct YearState {
    countries: BTreeMap<CountryYearIdentity, DimensionValue>,
    institutions: BTreeMap<InstitutionYearIdentity, DimensionValue>,
}

/// The persisted yearly state.
pub(crate) fn year_state(pool: &PgPool) -> YearState {
    YearState {
        countries: country_year_rows(pool)
            .into_iter()
            .map(|row| {
                (
                    (
                        row.work_id,
                        row.publication_id,
                        row.platform_id,
                        row.measure_id,
                        row.year_start,
                        row.country_code,
                    ),
                    (row.value, row.requires_institution_coverage, row.watermark),
                )
            })
            .collect(),
        institutions: institution_year_rows(pool)
            .into_iter()
            .map(|row| {
                (
                    (
                        row.work_id,
                        row.publication_id,
                        row.platform_id,
                        row.measure_id,
                        row.year_start,
                        row.institution_id,
                    ),
                    (row.value, row.requires_country_coverage, row.watermark),
                )
            })
            .collect(),
    }
}

fn year_of(month_start: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(month_start.year(), 1, 1).expect("a calendar year")
}

/// The yearly state the approved semantics imply: the per-day generic-rule
/// oracle of the monthly section, regrouped by calendar year with checked
/// sums, OR-ed flags and the greatest watermark. It never reads a monthly or
/// yearly table and shares nothing with the SQL writers.
pub(crate) fn oracle_year_state(days: &[MetricRollupWorkDay]) -> YearState {
    let months = oracle_month_state(days);
    let mut state = YearState::default();
    for ((work, publication, platform, measure, month_start, code), (value, flag, watermark)) in
        months.countries
    {
        let entry = state
            .countries
            .entry((
                work,
                publication,
                platform,
                measure,
                year_of(month_start),
                code,
            ))
            .or_insert((0, false, 0));
        entry.0 = entry.0.checked_add(value).expect("oracle overflow");
        entry.1 |= flag;
        entry.2 = entry.2.max(watermark);
    }
    for (
        (work, publication, platform, measure, month_start, institution),
        (value, flag, watermark),
    ) in months.institutions
    {
        let entry = state
            .institutions
            .entry((
                work,
                publication,
                platform,
                measure,
                year_of(month_start),
                institution,
            ))
            .or_insert((0, false, 0));
        entry.0 = entry.0.checked_add(value).expect("oracle overflow");
        entry.1 |= flag;
        entry.2 = entry.2.max(watermark);
    }
    state
}

/// Every yearly watermark must sit at or below the durable frontier.
fn assert_year_watermarks_within(state: &YearState, frontier: i64) {
    for watermark in state
        .countries
        .values()
        .chain(state.institutions.values())
        .map(|value| value.2)
    {
        assert!(
            watermark > 0 && watermark <= frontier,
            "a yearly watermark {watermark} must be positive and at most the frontier {frontier}"
        );
    }
}

/// The positions, within the fixed yearly statement list, of the yearly
/// statements captured so far, in execution order.
fn captured_year_statements(log: &Mutex<Vec<String>>) -> Vec<usize> {
    log.lock()
        .expect("statement log")
        .iter()
        .filter_map(|text| {
            YEAR_MAINTENANCE_STATEMENTS
                .iter()
                .position(|statement| text.starts_with(statement))
        })
        .collect()
}

/// Assert the persisted yearly state equals the oracle, and that the
/// independent verifier reports both yearly families exact with the oracle's
/// cardinalities.
fn assert_year_exact(pool: &PgPool, label: &str) -> MetricRollupMonthVerification {
    let days = projection(pool);
    let oracle = oracle_year_state(&days);
    assert_eq!(year_state(pool), oracle, "{label}: yearly state vs oracle");
    assert_year_watermarks_within(&oracle, state(pool).applied_through_sequence);
    let verified = verification(pool);
    assert!(verified.matches, "{label}: {verified:?}");
    assert_eq!(
        verified.country_year,
        exact_family(oracle.countries.len() as i64),
        "{label}"
    );
    assert_eq!(
        verified.institution_year,
        exact_family(oracle.institutions.len() as i64),
        "{label}"
    );
    verified
}

/// Digests of everything a failed completion or rebuild must leave intact:
/// the six derived tables, the work-day projection, the deltas and the state
/// row.
pub(crate) fn derived_digests(pool: &PgPool) -> Vec<(String, Option<String>)> {
    let mut digests: Vec<(String, Option<String>)> = DERIVED_TABLES
        .iter()
        .chain(
            [
                "metric_rollup_work_day",
                "metric_rollup_delta",
                "metric_rollup_work_day_state",
            ]
            .iter(),
        )
        .map(|table| (table.to_string(), table_digest(pool, table)))
        .collect();
    digests.push(("state".to_string(), Some(format!("{:?}", state(pool)))));
    digests
}

fn cell(
    publication_id: Option<Uuid>,
    country_code: Option<&'static str>,
    institution_id: Option<Uuid>,
) -> CellDimensions {
    CellDimensions {
        publication_id,
        country_code,
        institution_id,
    }
}

fn ymd_(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).expect("a valid fixture date")
}

// ---------------------------------------------------------------------------
// Yearly key derivation and statement shape
// ---------------------------------------------------------------------------

#[test]
fn the_yearly_maintenance_is_keyed_by_calendar_year_and_reads_only_the_monthly_sections() {
    let work = Uuid::new_v4();
    let platform = Uuid::new_v4();
    let measure = Uuid::new_v4();
    // Three months of one year name one year key; December and January
    // name two; two works name two.
    let keys: BTreeSet<MonthKey> = [
        (work, platform, measure, month(2026, 3)),
        (work, platform, measure, month(2026, 7)),
        (work, platform, measure, month(2026, 12)),
        (work, platform, measure, month(2027, 1)),
        (Uuid::nil(), platform, measure, month(2026, 1)),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        affected_year_keys(&keys),
        [
            (Uuid::nil(), platform, measure, month(2026, 1)),
            (work, platform, measure, month(2026, 1)),
            (work, platform, measure, month(2027, 1)),
        ]
        .into_iter()
        .collect::<BTreeSet<YearKey>>()
    );

    // The four statements read only the two monthly section tables, write
    // only the two yearly tables, take the keys as four parallel arrays and
    // regroup by the yearly identity.
    for statement in YEAR_MAINTENANCE_STATEMENTS {
        assert!(!statement.contains("metric_rollup_work_day"));
        assert!(!statement.contains("metric_rollup_work_month "));
        assert!(!statement.contains("metric_rollup_work_month_ambiguity"));
        assert!(statement.contains("unnest($1::uuid[], $2::uuid[], $3::uuid[], $4::date[])"));
    }
    // The specification's order: country delete, country insert,
    // institution delete, institution insert.
    assert!(YEAR_MAINTENANCE_STATEMENTS[0]
        .starts_with("DELETE FROM public.metric_rollup_work_country_year"));
    assert!(YEAR_MAINTENANCE_STATEMENTS[1]
        .contains("INSERT INTO public.metric_rollup_work_country_year"));
    assert!(YEAR_MAINTENANCE_STATEMENTS[1]
        .contains("FROM affected a JOIN public.metric_rollup_work_country_month c"));
    assert!(YEAR_MAINTENANCE_STATEMENTS[2]
        .starts_with("DELETE FROM public.metric_rollup_work_institution_year"));
    assert!(YEAR_MAINTENANCE_STATEMENTS[3]
        .contains("INSERT INTO public.metric_rollup_work_institution_year"));
    assert!(YEAR_MAINTENANCE_STATEMENTS[3]
        .contains("FROM affected a JOIN public.metric_rollup_work_institution_month i"));
    for statement in [
        YEAR_MAINTENANCE_STATEMENTS[1],
        YEAR_MAINTENANCE_STATEMENTS[3],
    ] {
        assert!(statement.contains("SUM("));
        assert!(statement.contains("bool_or("));
        assert!(statement.contains("MAX("));
        assert!(statement.contains("month_start < (a.year_start + interval '1 year')::date"));
    }
}

// ---------------------------------------------------------------------------
// Incremental maintenance
// ---------------------------------------------------------------------------

#[test]
fn yearly_state_follows_every_completion_shape_exactly() {
    let (_guard, _registry) = setup_registry_db();
    let (pool, log) = logging_pool();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    let other_work = insert_extra_work(&pool, &fixture);
    let other_publication = insert_extra_publication(&pool, fixture.work_id, "Paperback");
    let other_institution = insert_extra_institution(&pool);
    let work = fixture.work_id;
    let publication = Some(fixture.publication_id);
    let institution = Some(fixture.institution_id);

    type Case = (&'static str, Vec<(Uuid, NaiveDate, CellDimensions, i64)>);
    let cases: Vec<Case> = vec![
        (
            "single-row aggregate delta",
            vec![(work, ymd_(2026, 3, 5), cell(None, None, None), 7)],
        ),
        (
            "multi-key batch over two works, four months and two years",
            vec![
                (work, ymd_(2026, 1, 3), cell(None, Some("GB"), None), 5),
                (work, ymd_(2026, 2, 3), cell(None, Some("US"), None), 6),
                (
                    other_work,
                    ymd_(2025, 11, 9),
                    cell(None, Some("GB"), None),
                    8,
                ),
                (
                    other_work,
                    ymd_(2026, 4, 9),
                    cell(None, None, institution),
                    9,
                ),
            ],
        ),
        (
            "multi-month same-year batch",
            vec![
                (work, ymd_(2026, 5, 1), cell(None, Some("DE"), None), 1),
                (work, ymd_(2026, 6, 1), cell(None, Some("DE"), None), 2),
                (work, ymd_(2026, 7, 1), cell(None, Some("DE"), None), 3),
            ],
        ),
        (
            "cross-year batch",
            vec![
                (work, ymd_(2025, 12, 31), cell(None, Some("FR"), None), 4),
                (work, ymd_(2026, 1, 1), cell(None, Some("FR"), None), 5),
            ],
        ),
        (
            "country-, institution- and publication-bearing rows",
            vec![
                (
                    work,
                    ymd_(2026, 8, 2),
                    cell(None, Some("GB"), institution),
                    11,
                ),
                (work, ymd_(2026, 8, 2), cell(None, Some("GB"), None), 12),
                (work, ymd_(2026, 8, 2), cell(None, None, institution), 13),
                (
                    work,
                    ymd_(2026, 8, 3),
                    cell(publication, Some("US"), None),
                    14,
                ),
                (
                    work,
                    ymd_(2026, 8, 3),
                    cell(publication, None, Some(other_institution)),
                    15,
                ),
                (
                    work,
                    ymd_(2026, 8, 4),
                    cell(Some(other_publication), None, institution),
                    16,
                ),
                (
                    other_work,
                    ymd_(2026, 8, 4),
                    cell(None, Some("US"), Some(other_institution)),
                    17,
                ),
            ],
        ),
    ];
    let mut first_record: Option<(Uuid, i64)> = None;
    for (label, deltas) in cases {
        let batch = deltas.len();
        for (work_id, on, dimensions, value) in deltas {
            let record_id = commit_cell_delta(&pool, &fixture, work_id, on, dimensions, value);
            first_record.get_or_insert((record_id, value));
        }
        let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 50).expect("claim");
        assert_eq!(claims.len(), batch, "{label}");
        log.lock().expect("statement log").clear();
        complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token).expect("completion");
        assert_eq!(
            captured_year_statements(&log),
            (0..YEAR_MAINTENANCE_STATEMENT_COUNT).collect::<Vec<_>>(),
            "{label}: exactly the four yearly statements"
        );
        assert_year_exact(&pool, label);
    }
    // The yearly rows of the two years regroup the monthly rows exactly:
    // three DE months of 2026 are one DE row, and the cross-year FR batch is
    // one row per year.
    let years = year_state(&pool);
    let de: Vec<_> = years
        .countries
        .iter()
        .filter(|(identity, _)| identity.5 == "DE")
        .collect();
    assert_eq!(de.len(), 1);
    assert_eq!(de[0].1 .0, 6);
    let fr: Vec<NaiveDate> = years
        .countries
        .keys()
        .filter(|identity| identity.5 == "FR")
        .map(|identity| identity.4)
        .collect();
    assert_eq!(fr, vec![month(2025, 1), month(2026, 1)]);
    assert!(years.countries.keys().any(|identity| identity.1.is_some()));
    assert!(years
        .institutions
        .keys()
        .any(|identity| identity.1.is_some()));
    assert!(years.countries.values().any(|value| value.1));

    // A negative correction and then a correction to zero flow through to
    // the year: the resolved day row still contributes its representation.
    let (record_id, value) = first_record.expect("a record");
    commit_revision_delta(&pool, &fixture, record_id, 2, 3, value);
    apply_everything(&pool);
    assert_year_exact(&pool, "negative correction");
    commit_revision_delta(&pool, &fixture, record_id, 3, 0, 3);
    apply_everything(&pool);
    assert_year_exact(&pool, "correction to zero");

    // A fresh rebuild reproduces the incrementally maintained yearly state
    // exactly, surrogate ids apart.
    let incremental = year_state(&pool);
    rebuild_month_projections(&pool).expect("rebuild");
    assert_eq!(year_state(&pool), incremental);
}

#[test]
fn a_yearly_recomputation_failure_rolls_back_the_whole_completion() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, frontier) = settled_differential_fixture(&pool);
    assert_year_exact(&pool, "settled fixture");
    // A batch touching country and institution rows of the fixture year.
    day_delta(&pool, &fixture, (2026, 2, 5), GB, 9);
    day_delta(&pool, &fixture, (2026, 2, 6), INST, 9);
    day_delta(&pool, &fixture, (2026, 3, 6), GB_INST, 9);
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 50).expect("claim");
    let token = claims[0].claim_token;

    let injections: [(&str, &str, &str, &str, Option<&str>); 4] = [
        (
            "after the monthly maintenance, before the yearly (statement trigger on the first yearly delete)",
            "BEFORE DELETE",
            "metric_rollup_work_country_year",
            "STATEMENT",
            None,
        ),
        (
            "during the yearly institution delete",
            "BEFORE DELETE",
            "metric_rollup_work_institution_year",
            "ROW",
            None,
        ),
        (
            "during the yearly country insert",
            "BEFORE INSERT",
            "metric_rollup_work_country_year",
            "ROW",
            Some("NEW.value > 0"),
        ),
        (
            "during the yearly institution insert",
            "BEFORE INSERT",
            "metric_rollup_work_institution_year",
            "ROW",
            None,
        ),
    ];
    for (label, timing, table, level, when) in injections {
        let before = derived_digests(&pool);
        let error = {
            let _trigger = InjectedTrigger::install(
                &pool,
                timing,
                table,
                level,
                when,
                "RAISE EXCEPTION 'thoth test failure injection'; RETURN NULL;",
            );
            complete_metric_rollup_deltas(&pool, CLAIMANT, token).expect_err("must fail")
        };
        assert!(
            database_failure(&error).contains("thoth test failure injection"),
            "{label}: {error:?}"
        );
        assert_eq!(
            derived_digests(&pool),
            before,
            "{label}: work-day, monthly, yearly, delta and frontier state rolled back"
        );
        assert_eq!(state(&pool).applied_through_sequence, frontier, "{label}");
        assert!(
            deltas(&pool)
                .iter()
                .filter(|delta| delta.claim_token == Some(token))
                .all(|delta| delta.status == "CLAIMED" && delta.applied_at.is_none()),
            "{label}: the batch stays claimed and retryable"
        );
    }

    // With the triggers gone the same token completes and everything is
    // exact.
    let watermark = complete_metric_rollup_deltas(&pool, CLAIMANT, token).expect("completion");
    assert_eq!(watermark.applied_through_sequence, frontier + 3);
    assert_year_exact(&pool, "after the injected failures");
    assert_eq!(month_state(&pool), oracle_month_state(&projection(&pool)));
}

#[test]
fn a_yearly_sum_that_overflows_while_its_months_fit_fails_closed_and_changes_nothing() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    // Two months of one year that each fit a bigint but whose year does not.
    day_delta(
        &pool,
        &fixture,
        (2026, 1, 10),
        GB,
        6_000_000_000_000_000_000,
    );
    apply_everything(&pool);
    assert_year_exact(&pool, "one month");
    day_delta(
        &pool,
        &fixture,
        (2026, 2, 10),
        GB,
        6_000_000_000_000_000_000,
    );
    let claims = claim_metric_rollup_deltas(&pool, CLAIMANT, 1).expect("claim");
    let before = derived_digests(&pool);
    let error = complete_metric_rollup_deltas(&pool, CLAIMANT, claims[0].claim_token)
        .expect_err("an overflowing yearly sum must fail closed");
    assert!(
        rejection(&error)
            .starts_with("Recomputing the yearly projections for this batch would overflow"),
        "unexpected rejection: {error:?}"
    );
    assert_eq!(
        derived_digests(&pool),
        before,
        "the day row, the monthly rows, the yearly rows and the frontier are unchanged"
    );
    assert_eq!(state(&pool).applied_through_sequence, 1);
    assert_eq!(deltas(&pool)[1].status, "CLAIMED");
    assert_eq!(
        country_years(&pool),
        vec![(
            month(2026, 1),
            None,
            country("GB"),
            6_000_000_000_000_000_000,
            false,
            1
        )]
    );
}

#[test]
fn yearly_watermarks_are_the_greatest_contributing_monthly_watermark_within_the_frontier() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, frontier) = settled_differential_fixture(&pool);
    assert_year_exact(&pool, "settled");
    // Frozen rule: yearly watermark = MAX of the watermarks of its
    // contributing monthly rows, positive and at most the frontier.
    let violations = scalar_i64(
        &pool,
        "(SELECT COUNT(*) FROM ( \
             SELECT y.watermark, \
                    (SELECT MAX(m.watermark) FROM metric_rollup_work_country_month m \
                      WHERE m.work_id = y.work_id \
                        AND m.publication_id IS NOT DISTINCT FROM y.publication_id \
                        AND m.platform_id = y.platform_id AND m.measure_id = y.measure_id \
                        AND m.country_code = y.country_code \
                        AND m.month_start >= y.year_start \
                        AND m.month_start < y.year_start + interval '1 year') AS expected, \
                    (SELECT applied_through_sequence FROM metric_rollup_work_day_state) \
                        AS frontier \
             FROM metric_rollup_work_country_year y \
             UNION ALL \
             SELECT y.watermark, \
                    (SELECT MAX(m.watermark) FROM metric_rollup_work_institution_month m \
                      WHERE m.work_id = y.work_id \
                        AND m.publication_id IS NOT DISTINCT FROM y.publication_id \
                        AND m.platform_id = y.platform_id AND m.measure_id = y.measure_id \
                        AND m.institution_id = y.institution_id \
                        AND m.month_start >= y.year_start \
                        AND m.month_start < y.year_start + interval '1 year'), \
                    (SELECT applied_through_sequence FROM metric_rollup_work_day_state) \
             FROM metric_rollup_work_institution_year y) t \
          WHERE watermark <> expected OR watermark > frontier OR watermark <= 0)",
    );
    assert_eq!(violations, 0);
    let years = year_state(&pool);
    assert!(
        years
            .countries
            .values()
            .map(|value| value.2)
            .collect::<BTreeSet<_>>()
            .len()
            > 1,
        "the fixture exercises distinct yearly watermarks"
    );

    // Pending lag: an allocated, unapplied delta is reported as lag, never
    // as yearly corruption.
    day_delta(&pool, &fixture, (2026, 3, 9), GB, 2);
    let verified = verification(&pool);
    assert!(verified.matches);
    assert!(verified.next_sequence - 1 > verified.applied_through_sequence);
    assert_eq!(verified.applied_through_sequence, frontier);

    // Repair never advances the frontier: after a yearly watermark
    // corruption the rebuild repairs at the pinned frontier, the state row
    // is byte-identical, and the pending delta is still pending.
    exec_one(
        &pool,
        "UPDATE metric_rollup_work_country_year SET watermark = 1 \
         WHERE rollup_work_country_year_id = (SELECT rollup_work_country_year_id \
             FROM metric_rollup_work_country_year WHERE watermark > 1 \
             ORDER BY rollup_work_country_year_id LIMIT 1)",
    );
    let before = state(&pool);
    let deltas_before = deltas(&pool);
    assert!(!verification(&pool).matches);
    let result = rebuild(&pool, frontier).expect("rebuild");
    assert!(result.rebuilt && result.verification.matches);
    assert_eq!(
        state(&pool),
        before,
        "the rebuild leaves the state row untouched"
    );
    assert_eq!(deltas(&pool), deltas_before);
    assert_year_exact(&pool, "after the repair");
    apply_everything(&pool);
    assert_year_exact(&pool, "after applying the lagging delta");
}

// ---------------------------------------------------------------------------
// Independent verification of the yearly families
// ---------------------------------------------------------------------------

/// `(label, corruption, country (missing, extra, mismatched), institution
/// (missing, extra, mismatched))`.
type YearCorruption = (&'static str, String, (i64, i64, i64), (i64, i64, i64));

#[test]
fn every_yearly_corruption_is_detected_by_the_verifier_and_repaired_by_the_rebuild() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, frontier) = settled_differential_fixture(&pool);
    let baseline = assert_year_exact(&pool, "settled");
    let other_publication = insert_extra_publication(&pool, fixture.work_id, "Hardback");
    let other_institution = insert_extra_institution(&pool);
    let first_country = "(SELECT rollup_work_country_year_id FROM metric_rollup_work_country_year \
         WHERE publication_id IS NULL ORDER BY work_id, year_start, country_code LIMIT 1)";
    let first_institution = "(SELECT rollup_work_institution_year_id \
         FROM metric_rollup_work_institution_year \
         WHERE publication_id IS NULL ORDER BY work_id, year_start LIMIT 1)";

    let corruptions: Vec<YearCorruption> = vec![
        (
            "missing yearly country row",
            format!(
                "DELETE FROM metric_rollup_work_country_year \
                 WHERE rollup_work_country_year_id = {first_country}"
            ),
            (1, 0, 0),
            (0, 0, 0),
        ),
        (
            "extra yearly institution row in a year with no data",
            "INSERT INTO metric_rollup_work_institution_year (work_id, publication_id, \
                 platform_id, measure_id, year_start, institution_id, value, \
                 requires_country_coverage, watermark) \
             SELECT work_id, publication_id, platform_id, measure_id, DATE '2030-01-01', \
                    institution_id, 1, false, 1 \
             FROM metric_rollup_work_institution_year \
             ORDER BY rollup_work_institution_year_id LIMIT 1"
                .to_string(),
            (0, 0, 0),
            (0, 1, 0),
        ),
        (
            "wrong yearly country value",
            format!(
                "UPDATE metric_rollup_work_country_year SET value = value + 1 \
                 WHERE rollup_work_country_year_id = {first_country}"
            ),
            (0, 0, 1),
            (0, 0, 0),
        ),
        (
            "wrong publication identity",
            format!(
                "UPDATE metric_rollup_work_country_year SET publication_id = '{other_publication}' \
                 WHERE rollup_work_country_year_id = {first_country}"
            ),
            (1, 1, 0),
            (0, 0, 0),
        ),
        (
            "wrong country",
            format!(
                "UPDATE metric_rollup_work_country_year SET country_code = 'ZZ' \
                 WHERE rollup_work_country_year_id = {first_country}"
            ),
            (1, 1, 0),
            (0, 0, 0),
        ),
        (
            "wrong institution",
            format!(
                "UPDATE metric_rollup_work_institution_year \
                 SET institution_id = '{other_institution}' \
                 WHERE rollup_work_institution_year_id = {first_institution}"
            ),
            (0, 0, 0),
            (1, 1, 0),
        ),
        (
            "wrong dependency flag",
            format!(
                "UPDATE metric_rollup_work_institution_year \
                 SET requires_country_coverage = NOT requires_country_coverage \
                 WHERE rollup_work_institution_year_id = {first_institution}"
            ),
            (0, 0, 0),
            (0, 0, 1),
        ),
        (
            "wrong watermark within the frontier",
            "UPDATE metric_rollup_work_country_year SET watermark = 1 \
                 WHERE rollup_work_country_year_id = \
                     (SELECT rollup_work_country_year_id FROM metric_rollup_work_country_year \
                      WHERE watermark > 1 ORDER BY rollup_work_country_year_id LIMIT 1)"
                .to_string(),
            (0, 0, 1),
            (0, 0, 0),
        ),
        (
            "yearly row watermarked above the frontier",
            format!(
                "UPDATE metric_rollup_work_institution_year SET watermark = {} \
                 WHERE rollup_work_institution_year_id = {first_institution}",
                frontier + 1
            ),
            (0, 0, 0),
            (0, 0, 1),
        ),
    ];
    for (label, statement, country, institution) in corruptions {
        exec_one(&pool, &statement);
        let verified = verification(&pool);
        assert!(!verified.matches, "{label}: {verified:?}");
        // The monthly families are untouched by a yearly corruption.
        for (family, healthy) in [
            (&verified.total, &baseline.total),
            (&verified.country, &baseline.country),
            (&verified.institution, &baseline.institution),
            (&verified.ambiguity, &baseline.ambiguity),
        ] {
            assert_eq!(family, healthy, "{label}: a monthly family moved");
        }
        assert_eq!(
            (
                verified.country_year.missing_rows,
                verified.country_year.extra_rows,
                verified.country_year.mismatched_rows
            ),
            country,
            "{label}: {verified:?}"
        );
        assert_eq!(
            (
                verified.institution_year.missing_rows,
                verified.institution_year.extra_rows,
                verified.institution_year.mismatched_rows
            ),
            institution,
            "{label}: {verified:?}"
        );
        assert_eq!(
            verified.country_year.expected_rows,
            baseline.country_year.expected_rows
        );
        assert_eq!(
            verified.institution_year.expected_rows,
            baseline.institution_year.expected_rows
        );
        // The rebuild repairs: a yearly-only corruption is enough to make
        // it replace the six datasets.
        let result = rebuild(&pool, frontier).expect("repair rebuild");
        assert!(result.rebuilt, "{label}: the rebuild must repair");
        assert_year_exact(&pool, label);
    }

    // Monthly corruption with exact yearly state: the yearly families stay
    // exact (the verifier derives them from the work-day rows, not from the
    // corrupted monthly rows), and the rebuild still fires.
    exec_one(
        &pool,
        "UPDATE metric_rollup_work_month SET value = value + 1 \
         WHERE rollup_work_month_id = (SELECT rollup_work_month_id \
             FROM metric_rollup_work_month ORDER BY rollup_work_month_id LIMIT 1)",
    );
    let verified = verification(&pool);
    assert!(!verified.matches);
    assert_eq!(verified.total.mismatched_rows, 1);
    assert_eq!(verified.country_year, baseline.country_year);
    assert_eq!(verified.institution_year, baseline.institution_year);
    assert!(rebuild(&pool, frontier).expect("rebuild").rebuilt);
    assert_year_exact(&pool, "after the monthly repair");
}

#[test]
fn an_expected_yearly_sum_that_overflows_fails_verification_and_rebuild_closed() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    // Two GB-only day rows of one work in two months of one year, written
    // out of band at values whose monthly sums fit a bigint and whose
    // yearly sum does not: every monthly expected total is derivable, the
    // yearly one overflows, and both operations fail closed on it.
    for (day, watermark) in [("2026-01-10", 1), ("2026-02-10", 2)] {
        exec(
            &pool,
            &format!(
                "INSERT INTO metric_rollup_work_day (work_id, publication_id, platform_id, \
                     measure_id, day, country_code, institution_id, value, watermark) \
                 VALUES ('{}', NULL, '{}', '{}', DATE '{day}', 'GB', NULL, \
                         6000000000000000000, {watermark})",
                fixture.work_id, fixture.platform_id, fixture.measure_id
            ),
        );
    }
    exec(
        &pool,
        "UPDATE metric_rollup_work_day_state SET next_sequence = 3, applied_through_sequence = 2",
    );
    let error = verify_metric_rollup_months(&pool).expect_err("must fail closed");
    assert!(
        rejection(&error)
            .starts_with("Deriving the expected monthly or yearly projections would overflow"),
        "unexpected failure: {error:?}"
    );
    let surrogates = month_surrogates(&pool);
    let error = rebuild(&pool, 2).expect_err("must fail closed");
    assert!(
        rejection(&error)
            .starts_with("Deriving the expected monthly or yearly projections would overflow"),
        "unexpected failure: {error:?}"
    );
    assert_eq!(month_surrogates(&pool), surrogates, "nothing was rebuilt");
    assert_eq!(year_state(&pool), YearState::default());
}

// ---------------------------------------------------------------------------
// Migration: schema, constraints, populated forward, revert and reapply
// ---------------------------------------------------------------------------

/// Revert migrations until the `MET-WP4-03C` yearly migration itself has
/// been reverted.
fn revert_through_year_migration(connection: &mut PgConnection) -> Result<(), String> {
    loop {
        let reverted = connection
            .revert_last_migration(MIGRATIONS)
            .map_err(|error| error.to_string())?;
        if reverted.to_string() == MET_WP4_03C_MIGRATION_VERSION {
            return Ok(());
        }
    }
}

/// Revert the yearly migration, run `work` against the pre-03C schema (the
/// four monthly tables present, the two yearly ones absent), then reapply it
/// and return the reapplication result.
fn with_pre_03c_schema<F>(pool: &PgPool, work: F) -> Result<(), String>
where
    F: FnOnce(&PgPool),
{
    let mut connection =
        PgConnection::establish(&test_db_url()).expect("Failed to connect to the test database");
    revert_through_year_migration(&mut connection)
        .expect("the yearly migration must revert on derived-only state");
    for table in YEAR_TABLES {
        assert!(
            !table_exists(pool, table),
            "{table} must be dropped by the revert"
        );
    }
    for table in MONTH_TABLES {
        assert!(
            table_exists(pool, table),
            "{table} must survive the yearly revert"
        );
    }
    work(pool);
    connection
        .run_pending_migrations(MIGRATIONS)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[test]
fn the_year_migration_creates_exactly_the_two_empty_tables_with_the_approved_columns() {
    let (_guard, pool) = setup_registry_db();
    for table in YEAR_TABLES {
        assert!(table_exists(&pool, table));
        assert_eq!(
            scalar_i64(&pool, &format!("(SELECT COUNT(*) FROM {table})")),
            0,
            "the migration must populate nothing in {table}"
        );
    }
    assert_eq!(
        columns(&pool, "metric_rollup_work_country_year"),
        owned(&[
            ("rollup_work_country_year_id", "uuid", "NO"),
            ("work_id", "uuid", "NO"),
            ("publication_id", "uuid", "YES"),
            ("platform_id", "uuid", "NO"),
            ("measure_id", "uuid", "NO"),
            ("year_start", "date", "NO"),
            ("country_code", "character", "NO"),
            ("value", "bigint", "NO"),
            ("requires_institution_coverage", "boolean", "NO"),
            ("watermark", "bigint", "NO"),
        ])
    );
    assert_eq!(
        columns(&pool, "metric_rollup_work_institution_year"),
        owned(&[
            ("rollup_work_institution_year_id", "uuid", "NO"),
            ("work_id", "uuid", "NO"),
            ("publication_id", "uuid", "YES"),
            ("platform_id", "uuid", "NO"),
            ("measure_id", "uuid", "NO"),
            ("year_start", "date", "NO"),
            ("institution_id", "uuid", "NO"),
            ("value", "bigint", "NO"),
            ("requires_country_coverage", "boolean", "NO"),
            ("watermark", "bigint", "NO"),
        ])
    );
    // No yearly total table and no yearly ambiguity table.
    for absent in [
        "metric_rollup_work_year",
        "metric_rollup_work_year_ambiguity",
        "metric_rollup_work_year_state",
    ] {
        assert!(!table_exists(&pool, absent), "{absent} must not exist");
    }
    for table in YEAR_TABLES {
        assert_eq!(trigger_names(&pool, table), Vec::<String>::new());
    }
}

#[test]
fn the_year_tables_carry_exactly_the_approved_constraints_and_no_secondary_index() {
    let (_guard, pool) = setup_registry_db();
    assert_eq!(
        check_constraint_names(&pool, "metric_rollup_work_country_year"),
        vec![
            "metric_rollup_work_country_year_country_code_check".to_string(),
            "metric_rollup_work_country_year_watermark_check".to_string(),
            "metric_rollup_work_country_year_year_start_check".to_string(),
        ]
    );
    assert_eq!(
        check_constraint_names(&pool, "metric_rollup_work_institution_year"),
        vec![
            "metric_rollup_work_institution_year_watermark_check".to_string(),
            "metric_rollup_work_institution_year_year_start_check".to_string(),
        ]
    );
    for (table, parents) in [
        (
            "metric_rollup_work_country_year",
            vec!["metric_measure", "metric_platform", "publication", "work"],
        ),
        (
            "metric_rollup_work_institution_year",
            vec![
                "institution",
                "metric_measure",
                "metric_platform",
                "publication",
                "work",
            ],
        ),
    ] {
        let keys = foreign_keys(&pool, table);
        let mut referenced: Vec<String> = keys
            .iter()
            .map(|(_, definition)| {
                definition
                    .split("REFERENCES ")
                    .nth(1)
                    .and_then(|rest| rest.split('(').next())
                    .expect("a referenced table")
                    .to_string()
            })
            .collect();
        referenced.sort();
        assert_eq!(referenced, parents, "{table} foreign keys: {keys:?}");
        for (name, definition) in &keys {
            assert!(
                !definition.contains("ON DELETE"),
                "{name} must stay non-cascading: {definition}"
            );
        }
    }
    for (table, identity) in [
        (
            "metric_rollup_work_country_year",
            "metric_rollup_work_country_year_identity_key",
        ),
        (
            "metric_rollup_work_institution_year",
            "metric_rollup_work_institution_year_identity_key",
        ),
    ] {
        assert_eq!(
            index_names(&pool, table),
            vec![identity.to_string(), format!("{table}_pkey")],
            "{table} must carry exactly its primary-key and identity indexes"
        );
        let definition = index_definition(&pool, table, identity);
        assert!(definition.contains("UNIQUE"), "{identity}: {definition}");
        assert!(
            definition.contains("NULLS NOT DISTINCT"),
            "{identity} must treat an absent publication as a value: {definition}"
        );
        assert!(definition.contains("year_start"), "{definition}");
    }
}

#[test]
fn the_year_identities_and_constraints_reject_malformed_and_duplicate_rows() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    let (work, platform, measure, institution) = (
        fixture.work_id,
        fixture.platform_id,
        fixture.measure_id,
        fixture.institution_id,
    );
    let attempt = |statement: String| -> Result<usize, DieselError> {
        let mut connection = pool.get().expect("Failed to get DB connection");
        sql_query(statement).execute(&mut connection)
    };
    let country_row = |year_start: &str, code: &str, value: i64, watermark: i64| {
        format!(
            "INSERT INTO metric_rollup_work_country_year (work_id, publication_id, \
                 platform_id, measure_id, year_start, country_code, value, \
                 requires_institution_coverage, watermark) \
             VALUES ('{work}', NULL, '{platform}', '{measure}', '{year_start}', '{code}', \
                     {value}, false, {watermark})"
        )
    };
    let institution_row = |year_start: &str, watermark: i64| {
        format!(
            "INSERT INTO metric_rollup_work_institution_year (work_id, publication_id, \
                 platform_id, measure_id, year_start, institution_id, value, \
                 requires_country_coverage, watermark) \
             VALUES ('{work}', NULL, '{platform}', '{measure}', '{year_start}', \
                     '{institution}', 1, false, {watermark})"
        )
    };
    attempt(country_row("2026-01-01", "GB", 1, 1)).expect("a well-formed country row");
    attempt(institution_row("2026-01-01", 1)).expect("a well-formed institution row");

    for (label, statement) in [
        (
            "a duplicate NULL-publication country row",
            country_row("2026-01-01", "GB", 2, 2),
        ),
        (
            "a duplicate NULL-publication institution row",
            institution_row("2026-01-01", 2),
        ),
    ] {
        let result = attempt(statement);
        assert!(
            matches!(
                result,
                Err(DieselError::DatabaseError(
                    DatabaseErrorKind::UniqueViolation,
                    _
                ))
            ),
            "{label} must be rejected, got {result:?}"
        );
    }
    for (label, statement) in [
        (
            "a year_start that is not 1 January (a month start)",
            country_row("2026-02-01", "US", 1, 1),
        ),
        (
            "a year_start that is not the first of a month",
            institution_row("2026-01-02", 1),
        ),
        ("a zero watermark", country_row("2027-01-01", "US", 1, 0)),
        ("a negative watermark", institution_row("2027-01-01", -1)),
        (
            "a lowercase country code",
            country_row("2028-01-01", "gb", 1, 1),
        ),
        (
            "a one-letter country code",
            country_row("2028-01-01", "G", 1, 1),
        ),
    ] {
        let result = attempt(statement);
        assert!(
            matches!(
                result,
                Err(DieselError::DatabaseError(
                    DatabaseErrorKind::CheckViolation,
                    _
                ))
            ),
            "{label} must be rejected, got {result:?}"
        );
    }
    let result = attempt(country_row("2029-01-01", "GBR", 1, 1));
    assert!(
        matches!(&result, Err(DieselError::DatabaseError(_, info))
            if info.message().contains("too long for type character(2)")),
        "a three-letter country code must be rejected, got {result:?}"
    );
    // A signed value is accepted; a NULL publication and a specific one are
    // distinct identities.
    attempt(country_row("2030-01-01", "GB", -5, 3)).expect("a negative yearly value");
    attempt(format!(
        "INSERT INTO metric_rollup_work_country_year (work_id, publication_id, platform_id, \
             measure_id, year_start, country_code, value, requires_institution_coverage, \
             watermark) \
         VALUES ('{work}', '{}', '{platform}', '{measure}', '2026-01-01', 'GB', 1, false, 1)",
        fixture.publication_id
    ))
    .expect("a publication-specific row beside the NULL-publication row");
    // Foreign keys: unknown parents are rejected, and a parent still
    // referenced cannot be deleted.
    let result = attempt(format!(
        "INSERT INTO metric_rollup_work_institution_year (work_id, publication_id, \
             platform_id, measure_id, year_start, institution_id, value, \
             requires_country_coverage, watermark) \
         VALUES ('{work}', NULL, '{platform}', '{measure}', '2031-01-01', '{}', 1, false, 1)",
        Uuid::new_v4()
    ));
    assert!(
        matches!(
            result,
            Err(DieselError::DatabaseError(
                DatabaseErrorKind::ForeignKeyViolation,
                _
            ))
        ),
        "an unknown institution must be rejected, got {result:?}"
    );
    let result = delete_row(&pool, "institution", "institution_id", institution);
    assert!(
        matches!(
            result,
            Err(DieselError::DatabaseError(
                DatabaseErrorKind::ForeignKeyViolation,
                _
            ))
        ),
        "deleting a referenced institution must be restricted, got {result:?}"
    );
}

#[test]
fn the_year_migration_applies_over_populated_pre_03c_state_and_a_rebuild_populates_it() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");

    // Applied work-day and monthly history as it would exist before
    // MET-WP4-03C: day rows, an advanced frontier, and monthly rows derived
    // by the monthly maintenance alone.
    let seeded = |pool: &PgPool| {
        let (work, publication, platform, measure, institution) = (
            fixture.work_id,
            fixture.publication_id,
            fixture.platform_id,
            fixture.measure_id,
            fixture.institution_id,
        );
        for (day, publication_id, country_code, institution_id, value, watermark) in [
            (
                "2025-11-01",
                "NULL".to_string(),
                "'GB'".to_string(),
                "NULL".to_string(),
                6,
                1,
            ),
            (
                "2026-01-02",
                format!("'{publication}'"),
                "'US'".to_string(),
                "NULL".to_string(),
                4,
                2,
            ),
            (
                "2026-03-03",
                "NULL".to_string(),
                "'GB'".to_string(),
                format!("'{institution}'"),
                2,
                3,
            ),
            (
                "2026-03-04",
                "NULL".to_string(),
                "'GB'".to_string(),
                "NULL".to_string(),
                1,
                4,
            ),
        ] {
            exec(
                pool,
                &format!(
                    "INSERT INTO metric_rollup_work_day (work_id, publication_id, platform_id, \
                         measure_id, day, country_code, institution_id, value, watermark) \
                     VALUES ('{work}', {publication_id}, '{platform}', '{measure}', \
                             '{day}', {country_code}, {institution_id}, {value}, {watermark})"
                ),
            );
        }
        exec(
            pool,
            "UPDATE metric_rollup_work_day_state \
             SET next_sequence = 5, applied_through_sequence = 4",
        );
        let keys: BTreeSet<MonthKey> = [month(2025, 11), month(2026, 1), month(2026, 3)]
            .into_iter()
            .map(|month_start| (work, platform, measure, month_start))
            .collect();
        let mut connection = pool.get().expect("Failed to get DB connection");
        connection
            .transaction::<_, ThothError, _>(|connection| {
                sql_query(
                    "SELECT 1 FROM metric_rollup_work_day_state WHERE state_id = 1 FOR UPDATE",
                )
                .execute(connection)?;
                recompute_month_projections(connection, &keys, 4)
            })
            .expect("the monthly maintenance alone");
    };
    with_pre_03c_schema(&pool, seeded).expect("the migration must apply over populated state");

    // The forward migration touched no day row, no monthly row, no state,
    // and created empty yearly tables; the independent verification names
    // exactly the missing yearly rows and nothing else.
    let days = projection(&pool);
    assert_eq!(days.len(), 4);
    assert_eq!(state(&pool).applied_through_sequence, 4);
    let months = month_state(&pool);
    assert_eq!(months, oracle_month_state(&days));
    assert_eq!(year_state(&pool), YearState::default());
    let expected_years = oracle_year_state(&days);
    let verified = verification(&pool);
    assert!(!verified.matches);
    assert!(verified.total.missing_rows == 0 && verified.country.missing_rows == 0);
    assert_eq!(
        verified.country_year,
        family(
            expected_years.countries.len() as i64,
            0,
            expected_years.countries.len() as i64,
            0,
            0
        )
    );
    assert_eq!(
        verified.institution_year,
        family(
            expected_years.institutions.len() as i64,
            0,
            expected_years.institutions.len() as i64,
            0,
            0
        )
    );

    // The separately authorized rebuild populates them, to exactly the
    // oracle's state, leaving the monthly state logically unchanged.
    let result = rebuild(&pool, 4).expect("rebuild");
    assert!(result.rebuilt);
    assert_exact_verification(&pool, &result.verification);
    assert_eq!(month_state(&pool), months);
    assert_eq!(year_state(&pool), expected_years);
    // 2025: the GB day. 2026: day one's {P,C} row keeps its publication;
    // day three's {C,I} row (its least country mask, depending on
    // institution coverage) and day four's {C} row are one GB row.
    assert_eq!(
        country_years(&pool),
        vec![
            (month(2025, 1), None, country("GB"), 6, false, 1),
            (month(2026, 1), None, country("GB"), 3, true, 4),
            (
                month(2026, 1),
                Some(fixture.publication_id),
                country("US"),
                4,
                false,
                2
            ),
        ]
    );
    assert_eq!(
        institution_years(&pool),
        vec![(month(2026, 1), None, fixture.institution_id, 2, true, 3)]
    );
    assert_eq!(projection(&pool), days);
}

#[test]
fn the_year_migration_reverts_only_the_yearly_tables_and_reapplies_empty() {
    let (_guard, pool) = setup_registry_db();
    let (fixture, _record_id) = fixture_record(&pool, "identity-base");
    day_delta(&pool, &fixture, DAY_ONE, AGG, 10);
    day_delta(&pool, &fixture, DAY_TWO, GB, 6);
    day_delta(&pool, &fixture, DAY_TWO, INST, 4);
    apply_everything(&pool);
    let days = projection(&pool);
    let rollup_deltas = deltas(&pool);
    let frontier = state(&pool);
    let months = month_state(&pool);
    let incremental_years = year_state(&pool);
    assert!(!incremental_years.countries.is_empty() && !incremental_years.institutions.is_empty());

    // apply -> revert -> apply, then once more, with derived yearly rows
    // present: the downgrade drops only the two yearly tables, leaves the
    // monthly tables, the work-day projection, the deltas and the frontier
    // untouched, and the reapplication recreates the yearly tables empty.
    for _ in 0..2 {
        with_pre_03c_schema(&pool, |pool| {
            assert_eq!(projection(pool), days);
            assert_eq!(deltas(pool), rollup_deltas);
            assert_eq!(state(pool), frontier);
            assert_eq!(month_state(pool), months);
        })
        .expect("the yearly migration must reapply");
        for table in YEAR_TABLES {
            assert!(table_exists(&pool, table));
        }
        assert_eq!(year_state(&pool), YearState::default());
        assert_eq!(month_state(&pool), months);
        assert_eq!(projection(&pool), days);
        assert_eq!(state(&pool), frontier);
    }

    // And a rebuild restores exactly the yearly state incremental
    // maintenance had produced before the round trip.
    assert!(
        rebuild(&pool, frontier.applied_through_sequence)
            .expect("rebuild")
            .rebuilt
    );
    assert_eq!(year_state(&pool), incremental_years);
    assert_eq!(month_state(&pool), months);
}

/// The verifier's `ACCESS SHARE` lock and the rebuild's `TRUNCATE` name the
/// six derived tables in the same, fixed order (`DERIVED_TABLES`): the two
/// operations therefore acquire their table locks in one deterministic
/// order, and the completion's row-exclusive writes follow the same table
/// order, so no lock-order cycle exists between them (Amendment 4 §14).
#[test]
fn the_verifier_lock_and_the_rebuild_truncate_name_the_six_tables_in_one_fixed_order() {
    let tables = |statement: &str, prefix: &str, suffix: &str| -> Vec<String> {
        let text = statement.split_whitespace().collect::<Vec<_>>().join(" ");
        text.strip_prefix(prefix)
            .expect(prefix)
            .strip_suffix(suffix)
            .expect(suffix)
            .split(',')
            .map(|table| table.trim().trim_start_matches("public.").to_string())
            .collect()
    };
    let locked = tables(
        VERIFICATION_LOCK_SQL,
        "LOCK TABLE ",
        " IN ACCESS SHARE MODE",
    );
    let truncated = tables(REBUILD_TRUNCATE_SQL, "TRUNCATE TABLE ", "");
    assert_eq!(
        locked, truncated,
        "the verifier locks and the rebuild truncates the six tables in one fixed order"
    );
    assert_eq!(
        locked,
        [
            "metric_rollup_work_month",
            "metric_rollup_work_country_month",
            "metric_rollup_work_institution_month",
            "metric_rollup_work_month_ambiguity",
            "metric_rollup_work_country_year",
            "metric_rollup_work_institution_year",
        ],
        "the pinned order: the four monthly tables, then the two yearly ones"
    );
    let mut as_set = locked.clone();
    as_set.sort();
    let mut derived: Vec<String> = DERIVED_TABLES
        .iter()
        .map(|table| table.to_string())
        .collect();
    derived.sort();
    assert_eq!(as_set, derived, "exactly the six derived tables, no other");
    // The yearly layer is never locked or truncated ahead of its monthly
    // source, and the completion writes the tables in the same order.
    assert!(locked[..4]
        .iter()
        .all(|table| table.ends_with("_month") || table.ends_with("_ambiguity")));
    assert!(locked[4..].iter().all(|table| table.ends_with("_year")));
}
