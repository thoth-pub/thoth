//! THOTH-ASYNC-01-RETIRE-01 (B3) section 7 layer 2: the zero-application-access
//! database proof, and the section 4 contract pin.
//!
//! The repository harness has one shared `TEST_DATABASE_URL` database,
//! serialised by a file lock and reset by `TRUNCATE`, so there is no fresh
//! database to drop. The proof therefore holds the harness lock, renames the
//! three legacy job tables to `legacy_*` in a committed transaction held by an
//! RAII guard whose `Drop` renames them back (even on panic), and then drives
//! every flow that used to touch them. Any application statement naming a
//! legacy table would now fail with "relation does not exist". A killed run
//! runs no `Drop`; the harness self-heal (`heal_renamed_legacy_tables` in
//! `model/tests.rs` and `tests/support/mod.rs`) restores the names before the
//! next migration or revert.
//!
//! Accepted residual (spec section 7): the `ON DELETE CASCADE` foreign keys
//! from the legacy tables to `publisher` and `work` resolve by object id, so a
//! publisher or work delete still touches the renamed relation at the database
//! level. No application statement is involved, and B4 removes it. The claim
//! is "zero application queries or writes", not zero relation touches.

#![cfg(all(test, feature = "backend"))]

use std::sync::Arc;

use crate::model::Uuid;
use diesel::pg::PgConnection;
use diesel::sql_types::{Bool, Text};
use diesel::{Connection, QueryableByName, RunQueryDsl};
use serde_json::{json, Value as JsonValue};

use crate::db::PgPool;
use crate::graphql::{create_schema, Context, GraphQLRequest, Schema};
use crate::model::publisher::{Publisher, ThothPackage};
use crate::model::publisher_distribution_platform::{
    DistributionPlatform, PublisherDistributionPlatform,
};
use crate::model::publisher_service_configuration::migration_backfill::{
    apply, dry_run, sha256_hex, ApplyExecutionMode, ApplyRequest, DryRunRequest,
};
use crate::model::tests::db as test_db;
use crate::model::{Crud, Timestamp};

/// The released wire contract kept by option A: type string and message.
const WIRE_TYPE: &str = "DISTRIBUTION_JOB_CREATION_DISABLED";
const WIRE_MESSAGE: &str =
    "Automatic distribution job creation is disabled, so this platform activation cannot be saved.";

// --------------------------------------------------------------------------
// The rename guard
// --------------------------------------------------------------------------

#[derive(QueryableByName)]
struct Present {
    #[diesel(sql_type = Bool)]
    present: bool,
}

fn relation_present(connection: &mut PgConnection, name: &str) -> bool {
    diesel::sql_query("SELECT to_regclass($1) IS NOT NULL AS present")
        .bind::<Text, _>(format!("public.{name}"))
        .get_result::<Present>(connection)
        .expect("read the catalogue")
        .present
}

/// Holds the three legacy tables under their `legacy_` names; renames them
/// back on drop, including during a panic unwind.
struct LegacyTablesRenamed;

impl LegacyTablesRenamed {
    fn rename() -> Self {
        let mut connection =
            PgConnection::establish(&test_db::test_db_url()).expect("connect to the test database");
        connection
            .transaction::<_, diesel::result::Error, _>(|connection| {
                for name in test_db::LEGACY_JOB_TABLES {
                    diesel::sql_query(format!("ALTER TABLE public.{name} RENAME TO legacy_{name}"))
                        .execute(connection)?;
                }
                Ok(())
            })
            .expect("rename the legacy job tables");
        for name in test_db::LEGACY_JOB_TABLES {
            assert!(!relation_present(&mut connection, name), "{name}");
            assert!(
                relation_present(&mut connection, &format!("legacy_{name}")),
                "{name}"
            );
        }
        LegacyTablesRenamed
    }
}

impl Drop for LegacyTablesRenamed {
    fn drop(&mut self) {
        let mut connection =
            PgConnection::establish(&test_db::test_db_url()).expect("connect to the test database");
        test_db::heal_renamed_legacy_tables(&mut connection);
    }
}

// --------------------------------------------------------------------------
// GraphQL helpers
// --------------------------------------------------------------------------

async fn run(schema: &Schema, context: &Context, query: &str) -> JsonValue {
    let request: GraphQLRequest =
        serde_json::from_value(json!({ "query": query })).expect("build GraphQL request");
    serde_json::to_value(request.execute(schema, context).await).expect("serialize response")
}

fn data<'a>(response: &'a JsonValue, field: &str) -> &'a JsonValue {
    assert!(
        response.get("errors").is_none()
            || response["errors"].as_array().is_some_and(Vec::is_empty),
        "unexpected GraphQL errors: {response}"
    );
    &response["data"][field]
}

fn replace(publisher_id: Uuid, package: &str, platforms: &[&str], token: &Timestamp) -> String {
    format!(
        "mutation {{ replacePublisherServiceConfiguration(data: {{ \
           publisherId: \"{publisher_id}\", subscriptionPackage: {package}, \
           enabledDistributionPlatforms: [{}], expectedUpdatedAt: \"{}\" }}) \
           {{ subscriptionPackage updatedAt enabledDistributionPlatforms {{ platform }} }} }}",
        platforms.join(", "),
        token.to_rfc3339()
    )
}

fn token(pool: &PgPool, publisher_id: Uuid) -> Timestamp {
    Publisher::from_id(pool, &publisher_id)
        .expect("publisher")
        .service_configuration_updated_at
}

fn enabled(pool: &PgPool, publisher_id: Uuid) -> Vec<DistributionPlatform> {
    PublisherDistributionPlatform::enabled_assignments(pool, publisher_id)
        .expect("assignments")
        .into_iter()
        .map(|assignment| assignment.platform)
        .collect()
}

fn tmp_path(suffix: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("b3-proof-{}-{suffix}", Uuid::new_v4()))
}

// --------------------------------------------------------------------------
// The proof
// --------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_former_legacy_job_flow_runs_with_the_legacy_tables_renamed() {
    let (_guard, pool) = test_db::setup_test_db();
    let publisher = test_db::create_publisher(&pool);
    let publisher_id = publisher.publisher_id;
    let schema = create_schema();

    let renamed = LegacyTablesRenamed::rename();

    // Context construction.
    let superuser =
        test_db::test_context_with_user(Arc::clone(&pool), test_db::test_superuser("su-b3"));

    // MIG-01 dry-run, then a production-style apply bound to its reviewed
    // report. MIGRATION_BACKFILL activates AUTOMATIC_PUSH ZENODO job-free.
    let manifest = tmp_path("manifest.json");
    std::fs::write(
        &manifest,
        serde_json::to_vec(&json!({
            "manifestVersion": 1,
            "publishers": [{
                "publisherId": publisher_id.to_string(),
                "subscriptionPackage": "OBELISK",
                "enabledDistributionPlatforms": ["ZENODO"],
            }],
        }))
        .expect("manifest bytes"),
    )
    .expect("write manifest");
    let plan_out = tmp_path("plan.json");
    let report_out = tmp_path("report.json");
    let outcome = dry_run(
        &pool,
        &DryRunRequest {
            manifest_path: &manifest,
            plan_out_path: &plan_out,
            report_out_path: &report_out,
        },
    )
    .expect("MIG-01 dry run");
    let report_sha = sha256_hex(&std::fs::read(&report_out).expect("report bytes"));
    let applied = apply(
        &pool,
        &ApplyRequest {
            manifest_path: &manifest,
            plan_path: &plan_out,
            expected_plan_sha256: &outcome.plan_sha256,
            report_out_path: &tmp_path("apply-report.json"),
            mode: ApplyExecutionMode::Production {
                max_works_per_publisher: 10,
                reviewed_report_path: &report_out,
                expected_reviewed_report_sha256: &report_sha,
            },
        },
    )
    .expect("MIG-01 production-style apply");
    assert_eq!(applied.written, 1);
    assert_eq!(enabled(&pool, publisher_id), [DistributionPlatform::Zenodo]);

    // A no-op re-submit of the already-active AUTOMATIC_PUSH platform succeeds
    // and moves nothing: the guard fires only on a new activation.
    let before = token(&pool, publisher_id);
    let response = run(
        &schema,
        &superuser,
        &replace(publisher_id, "OBELISK", &["ZENODO"], &before),
    )
    .await;
    data(&response, "replacePublisherServiceConfiguration");
    assert_eq!(token(&pool, publisher_id), before);

    // PULL_FEED and MANUAL activations are unaffected.
    let response = run(
        &schema,
        &superuser,
        &replace(publisher_id, "OBELISK", &["ZENODO", "OCLC_KB"], &before),
    )
    .await;
    data(&response, "replacePublisherServiceConfiguration");
    let response = run(
        &schema,
        &superuser,
        &replace(
            publisher_id,
            "OBELISK",
            &["ZENODO", "OCLC_KB", "SCIENCE_OPEN"],
            &token(&pool, publisher_id),
        ),
    )
    .await;
    data(&response, "replacePublisherServiceConfiguration");
    let settled = enabled(&pool, publisher_id);
    assert_eq!(settled.len(), 3);

    // A new AUTOMATIC_PUSH activation by SUPERUSER_API fails closed with the
    // released wire contract, and the package change riding with it rolls
    // back too.
    let current = token(&pool, publisher_id);
    let response = run(
        &schema,
        &superuser,
        &replace(
            publisher_id,
            "SPHINX",
            &["ZENODO", "OCLC_KB", "SCIENCE_OPEN", "JSTOR"],
            &current,
        ),
    )
    .await;
    let errors = response["errors"].as_array().expect("errors array");
    assert_eq!(errors.len(), 1, "{response}");
    assert_eq!(errors[0]["message"], WIRE_MESSAGE);
    assert_eq!(errors[0]["extensions"]["type"], WIRE_TYPE);
    assert_eq!(token(&pool, publisher_id), current);
    assert_eq!(enabled(&pool, publisher_id), settled);
    assert_eq!(
        Publisher::from_id(&pool, &publisher_id)
            .expect("publisher")
            .subscription_package,
        ThothPackage::Obelisk
    );

    // Disabling a group performs no cancellation and reads no legacy table.
    let response = run(
        &schema,
        &superuser,
        &replace(
            publisher_id,
            "OBELISK",
            &["OCLC_KB", "SCIENCE_OPEN"],
            &current,
        ),
    )
    .await;
    data(&response, "replacePublisherServiceConfiguration");
    assert!(!enabled(&pool, publisher_id).contains(&DistributionPlatform::Zenodo));

    // The report and its count with every remaining argument.
    let filters = format!(
        "publishers: [\"{publisher_id}\"], packages: [OBELISK], \
         enabledPlatforms: [OCLC_KB, SCIENCE_OPEN]"
    );
    let report = format!(
        "{{ publisherServiceConfigurations({filters}, limit: 10, offset: 0, \
           order: {{ field: PUBLISHER_ID, direction: ASC }}) \
           {{ configuration {{ subscriptionPackage enabledDistributionPlatforms {{ platform }} }} \
              lastChange {{ source }} }} }}"
    );
    let response = run(&schema, &superuser, &report).await;
    let rows = data(&response, "publisherServiceConfigurations")
        .as_array()
        .expect("report rows");
    assert_eq!(rows.len(), 1, "{response}");
    assert_eq!(rows[0]["lastChange"]["source"], "SUPERUSER_API");
    let count = format!("{{ publisherServiceConfigurationCount({filters}) }}");
    let response = run(&schema, &superuser, &count).await;
    assert_eq!(data(&response, "publisherServiceConfigurationCount"), 1);

    // Every flow above ran while no relation had a legacy name.
    let mut connection = PgConnection::establish(&test_db::test_db_url()).expect("connect");
    for name in test_db::LEGACY_JOB_TABLES {
        assert!(!relation_present(&mut connection, name), "{name}");
    }

    drop(renamed);
    for name in test_db::LEGACY_JOB_TABLES {
        assert!(relation_present(&mut connection, name), "{name} restored");
        assert!(!relation_present(
            &mut connection,
            &format!("legacy_{name}")
        ));
    }
}

#[test]
fn the_harness_self_heal_restores_a_rename_left_by_a_killed_run() {
    let (_guard, _pool) = test_db::setup_test_db();
    let mut connection = PgConnection::establish(&test_db::test_db_url()).expect("connect");
    // Simulate a killed run: rename and never drop the guard.
    std::mem::forget(LegacyTablesRenamed::rename());
    test_db::heal_renamed_legacy_tables(&mut connection);
    for name in test_db::LEGACY_JOB_TABLES {
        assert!(relation_present(&mut connection, name), "{name} restored");
    }
    // A second heal is a no-op.
    test_db::heal_renamed_legacy_tables(&mut connection);
}

// --------------------------------------------------------------------------
// Section 4 contract pin
// --------------------------------------------------------------------------

#[test]
fn the_released_activation_error_contract_is_byte_identical() {
    use juniper::IntoFieldError;
    let error = thoth_errors::ThothError::AutomaticPushActivationUnavailable;
    assert_eq!(error.to_string(), WIRE_MESSAGE);
    let field_error: juniper::FieldError = error.into_field_error();
    assert_eq!(field_error.message(), WIRE_MESSAGE);
    assert_eq!(
        serde_json::to_value(field_error.extensions()).expect("extensions"),
        json!({ "type": WIRE_TYPE })
    );
}
