//! `MET-WP4-02` and `MET-WP4-03B` protected Metrics read-service evidence at
//! the API boundary.
//!
//! These tests exercise the real production schema and the real resolvers
//! against a disposable database: the three approved read operations, their
//! exact `METRICS_READ_SERVICE` authorization and complete negative matrix,
//! the fact that denial precedes every Metrics read, the separate
//! `METRICS_DASHBOARD` entitlement of every selected publisher, the protected
//! registry lists and their bound, the frozen error classifications and the
//! one `MET-WP4-03B` addition, `BigInt` transport, the country and
//! institution sections, the strictly additive SDL and unchanged unrelated
//! behaviour; and, for `MET-WP4-03C-B2`, the optional `startDate`, the `YEAR`
//! grain, the three echoed output fields, the 100-publisher bound, the date
//! domain classifications and `METRIC_READ_BUSY`.
//!
//! Coverage, freshness, snapshot, bounds and additivity semantics are proven
//! with the read itself, in `crate::model::metric_dashboard::tests`.

#![cfg(all(test, feature = "backend"))]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::model::Uuid;
use diesel::connection::SimpleConnection;
use diesel::{Connection, PgConnection};
use serde_json::{json, Value as JsonValue};
use zitadel::actix::introspection::IntrospectedUser;

use super::sdl_support::sdl_block;
use super::{create_schema, Context, GraphQLRequest, Schema};
use crate::db::PgPool;
use crate::model::metric_dashboard::tests::{
    apply_all, capturing_pool, commit, commit_dims, complete_month, cover, d, day_n, exec,
    insert_institution, insert_measure, projection_sql, publisher_sql, quarantine, setup,
    statement_names, statement_text, works_sql, Dims, Fixture,
};
use crate::model::metric_dashboard::{MetricDashboardInput, MetricReadError};
use crate::model::metric_platform::tests::{insert_platform_row, scalar_i64, setup_registry_db};
use crate::model::tests::db as test_db;
use crate::policy::Role;

// --------------------------------------------------------------------------
// Execution helpers
// --------------------------------------------------------------------------

async fn run(schema: &Schema, context: &Context, query: &str, variables: JsonValue) -> JsonValue {
    let request: GraphQLRequest =
        serde_json::from_value(json!({ "query": query, "variables": variables }))
            .expect("build GraphQL request");
    serde_json::to_value(request.execute(schema, context).await)
        .expect("serialize GraphQL response")
}

fn data<'a>(response: &'a JsonValue, field: &str) -> &'a JsonValue {
    assert!(
        response.get("errors").is_none()
            || response["errors"].as_array().is_some_and(Vec::is_empty),
        "unexpected GraphQL errors: {response}"
    );
    &response["data"][field]
}

fn only_error(response: &JsonValue) -> (String, String) {
    let errors = response["errors"].as_array().expect("errors array");
    assert_eq!(errors.len(), 1, "expected exactly one error: {response}");
    (
        errors[0]["message"].as_str().expect("message").to_string(),
        errors[0]["extensions"]["type"]
            .as_str()
            .expect("extensions.type")
            .to_string(),
    )
}

fn assert_unauthorized(response: &JsonValue) {
    let (message, kind) = only_error(response);
    assert_eq!(
        kind, "NO_ACCESS",
        "expected a fail-closed denial: {response}"
    );
    assert_eq!(message, "Unauthorized");
    assert!(
        response["data"].is_null(),
        "a denial must carry no Metrics data, not an empty or zero result: {response}"
    );
}

fn assert_classified(response: &JsonValue, expected: &str) -> String {
    let (message, kind) = only_error(response);
    assert_eq!(kind, expected, "unexpected classification: {response}");
    assert!(
        response["data"].is_null(),
        "an error must carry no data: {response}"
    );
    let rendered = response.to_string();
    for leaked in [
        "SELECT",
        "FROM ",
        "public.",
        "metric_",
        "postgres",
        "DETAIL",
        "violates",
        "uuid[]",
        "Database error",
    ] {
        assert!(
            !rendered.contains(leaked),
            "the error leaked `{leaked}`: {rendered}"
        );
    }
    message
}

fn user_with(user_id: &str, roles: &[(Role, &str)]) -> IntrospectedUser {
    let mut project_roles: HashMap<String, HashMap<String, String>> = HashMap::new();
    for (role, org_id) in roles {
        project_roles
            .entry(role.as_ref().to_string())
            .or_default()
            .insert((*org_id).to_string(), "role".to_string());
    }
    IntrospectedUser {
        user_id: user_id.to_string(),
        username: None,
        name: None,
        given_name: None,
        family_name: None,
        preferred_username: None,
        email: None,
        email_verified: None,
        locale: None,
        project_roles: Some(project_roles),
        metadata: None,
    }
}

fn context_for(pool: &Arc<PgPool>, user: Option<IntrospectedUser>) -> Context {
    match user {
        Some(user) => test_db::test_context_with_user(Arc::clone(pool), user),
        None => test_db::test_context_anonymous(Arc::clone(pool)),
    }
}

fn reader() -> IntrospectedUser {
    user_with(
        "metrics-read-service-1",
        &[(Role::MetricsReadService, "org-1")],
    )
}

// --------------------------------------------------------------------------
// Operation documents
// --------------------------------------------------------------------------

const DASHBOARD: &str = "query Dashboard($input: MetricDashboardInput!) { \
    metricDashboard(input: $input) { \
      totals { platformId measureId value } \
      timeline { platformId measureId startDate endDate value } \
      countries { platformId measureId countryCode value } \
      institutions { platformId measureId institutionId institutionName ror value } \
      coverage { status items { platformId measureId status dataThrough \
                                countryCoverage institutionCoverage } } \
      asOf dataThrough rollupWatermark warnings { code message } isPartial \
      startDate endDate timelineGrain } }";

const MEASURES: &str = "{ metricMeasures { measureId code enabled additiveAcrossTime \
                            additiveAcrossWorks } }";

const PLATFORMS: &str = "{ metricPlatforms { platformId code enabled } }";

const DATA_VERSION: &str = "{ metricDataVersion { version rollupWatermark } }";

fn dashboard_variables(fx: &Fixture, publishers: JsonValue) -> JsonValue {
    json!({
        "input": {
            "selector": { "publisherIds": publishers },
            "startDate": day_n(1).to_string(),
            "endDate": day_n(5).to_string(),
            "platforms": [fx.platform_id],
            "measures": [fx.sessions],
        }
    })
}

/// Every operation as `(field, document, variables)`.
fn operations(fx: &Fixture) -> Vec<(&'static str, &'static str, JsonValue)> {
    vec![
        (
            "metricDashboard",
            DASHBOARD,
            dashboard_variables(fx, json!([fx.publisher_id])),
        ),
        ("metricMeasures", MEASURES, json!({})),
        ("metricPlatforms", PLATFORMS, json!({})),
        ("metricDataVersion", DATA_VERSION, json!({})),
    ]
}

/// Every caller of the approved matrix, as `(label, user, allowed)`.
fn matrix(org: &str) -> Vec<(&'static str, Option<IntrospectedUser>, bool)> {
    vec![
        ("anonymous", None, false),
        (
            "authenticated, no role",
            Some(user_with("no-roles", &[])),
            false,
        ),
        (
            "PUBLISHER_USER",
            Some(user_with("user", &[(Role::PublisherUser, org)])),
            false,
        ),
        (
            "PUBLISHER_ADMIN",
            Some(user_with("admin", &[(Role::PublisherAdmin, org)])),
            false,
        ),
        (
            "WORK_LIFECYCLE",
            Some(user_with("lifecycle", &[(Role::WorkLifecycle, org)])),
            false,
        ),
        (
            "CDN_WRITE",
            Some(user_with("cdn", &[(Role::CdnWrite, org)])),
            false,
        ),
        (
            "SUPERUSER",
            Some(user_with("root", &[(Role::Superuser, org)])),
            false,
        ),
        (
            "DISSEMINATION_WORKER",
            Some(user_with("worker", &[(Role::DisseminationWorker, org)])),
            false,
        ),
        (
            "METRICS_INGEST_SERVICE",
            Some(user_with("ingest", &[(Role::MetricsIngestService, org)])),
            false,
        ),
        (
            "every other role together, without METRICS_READ_SERVICE",
            Some(user_with(
                "everything-else",
                &[
                    (Role::Superuser, org),
                    (Role::PublisherAdmin, org),
                    (Role::PublisherUser, org),
                    (Role::WorkLifecycle, org),
                    (Role::CdnWrite, org),
                    (Role::DisseminationWorker, org),
                    (Role::MetricsIngestService, org),
                ],
            )),
            false,
        ),
        ("METRICS_READ_SERVICE", Some(reader()), true),
        (
            "METRICS_READ_SERVICE alongside unrelated roles",
            Some(user_with(
                "reader-plus",
                &[
                    (Role::MetricsReadService, org),
                    (Role::Superuser, org),
                    (Role::PublisherUser, "org-elsewhere"),
                    (Role::MetricsIngestService, org),
                ],
            )),
            true,
        ),
    ]
}

// ==========================================================================
// Authorization
// ==========================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_row_of_the_read_service_matrix_holds_for_every_operation() {
    let (_guard, fx) = setup();
    commit(&fx, fx.works[0], fx.platform_id, fx.sessions, day_n(1), 7);
    apply_all(&fx.pool);
    let schema = create_schema();

    for (label, user, allowed) in matrix("org-1") {
        let context = context_for(&fx.pool, user);
        for (field, document, variables) in operations(&fx) {
            let response = run(&schema, &context, document, variables).await;
            if allowed {
                let served = data(&response, field);
                assert!(
                    served.is_object() || served.as_array().is_some_and(|rows| !rows.is_empty()),
                    "{label} must be served {field}: {response}"
                );
            } else {
                assert_unauthorized(&response);
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_data_version_is_stable_until_the_rollup_frontier_moves() {
    let (_guard, fx) = setup();
    let schema = create_schema();
    let context = context_for(&fx.pool, Some(reader()));

    let first = run(&schema, &context, DATA_VERSION, json!({})).await;
    let first = data(&first, "metricDataVersion").clone();
    let again = run(&schema, &context, DATA_VERSION, json!({})).await;
    assert_eq!(
        &first,
        data(&again, "metricDataVersion"),
        "two reads with no rollup work between them are equal"
    );
    assert!(first["version"].as_str().is_some_and(|v| !v.is_empty()));
    assert!(first["rollupWatermark"].is_string());

    commit(&fx, fx.works[0], fx.platform_id, fx.sessions, day_n(1), 7);
    apply_all(&fx.pool);
    let moved = run(&schema, &context, DATA_VERSION, json!({})).await;
    assert_ne!(
        first["version"],
        data(&moved, "metricDataVersion")["version"],
        "applying rollup work changes the version"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn denial_is_decided_before_any_metrics_database_access() {
    // The pool is unreachable. A denied caller that reached any Metrics read
    // would see an internal error instead of the fail-closed denial.
    let unreachable = Arc::new(test_db::failing_pool());
    let schema = create_schema();
    let fx_variables = json!({
        "input": {
            "selector": { "publisherIds": [Uuid::new_v4()] },
            "startDate": "2026-03-01",
            "endDate": "2026-03-05",
        }
    });

    for (label, user, allowed) in matrix("org-1") {
        let context = context_for(&unreachable, user);
        for (field, document, variables) in [
            ("metricDashboard", DASHBOARD, fx_variables.clone()),
            ("metricMeasures", MEASURES, json!({})),
            ("metricPlatforms", PLATFORMS, json!({})),
            ("metricDataVersion", DATA_VERSION, json!({})),
        ] {
            let response = run(&schema, &context, document, variables).await;
            if allowed {
                // The authorized caller does reach the database, which fails
                // closed with a sanitized error and no data.
                let message = assert_classified(&response, "INTERNAL_ERROR");
                assert_eq!(
                    message, "The Metrics read could not be completed.",
                    "{field}"
                );
            } else {
                assert_unauthorized(&response);
                assert!(response["data"].is_null(), "{label}: {field}");
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_read_role_confers_no_other_authority() {
    let (_guard, fx) = setup();
    let schema = create_schema();
    let context = context_for(&fx.pool, Some(reader()));

    for document in [
        "{ metricPlatformByCode(code: \"dashboard_platform_a\") { platformId } }",
        "{ metricMeasureByCode(code: \"title_sessions\") { measureId } }",
        "{ metricSourceByCode(code: \"any\") { sourceId } }",
        "{ metricSourceAccountByCode(code: \"any\") { sourceAccountId } }",
        "mutation { createMetricPlatform(data: { code: \"x\", displayName: \"X\", \
           ownershipClass: EXTERNAL, enabled: true }) { platformId } }",
        "mutation { claimMetricRollupDeltas(limit: 1) { deltaId } }",
    ] {
        assert_unauthorized(&run(&schema, &context, document, json!({})).await);
    }
}

// ==========================================================================
// Publisher entitlement and the MOM-1 selector
// ==========================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_dashboard_requires_publisher_entitlement_that_no_role_supplies() {
    let (_guard, fx) = setup();
    commit(&fx, fx.works[0], fx.platform_id, fx.sessions, day_n(1), 7);
    apply_all(&fx.pool);
    let schema = create_schema();
    let variables = dashboard_variables(&fx, json!([fx.publisher_id]));

    let served = run(
        &schema,
        &context_for(&fx.pool, Some(reader())),
        DASHBOARD,
        variables.clone(),
    )
    .await;
    assert_eq!(
        data(&served, "metricDashboard")["totals"][0]["value"],
        json!("7")
    );

    exec(
        &fx.pool,
        &format!(
            "UPDATE publisher SET subscription_package = 'OBELISK' WHERE publisher_id = '{}';",
            fx.publisher_id
        ),
    );
    for (label, user) in [
        ("read service", reader()),
        (
            "read service with every other role",
            user_with(
                "reader-plus",
                &[
                    (Role::MetricsReadService, "org-1"),
                    (Role::Superuser, "org-1"),
                    (Role::PublisherAdmin, "org-1"),
                    (Role::MetricsIngestService, "org-1"),
                ],
            ),
        ),
    ] {
        let response = run(
            &schema,
            &context_for(&fx.pool, Some(user)),
            DASHBOARD,
            variables.clone(),
        )
        .await;
        assert_unauthorized(&response);
        assert!(response["data"].is_null(), "{label}");
    }

    // Registry discovery needs no publisher and no entitlement.
    let context = context_for(&fx.pool, Some(reader()));
    assert!(data(
        &run(&schema, &context, MEASURES, json!({})).await,
        "metricMeasures"
    )
    .is_array());
    assert!(data(
        &run(&schema, &context, PLATFORMS, json!({})).await,
        "metricPlatforms"
    )
    .is_array());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_selector_accepts_one_to_100_entitled_publishers() {
    let (_guard, fx) = setup();
    let third = Uuid::new_v4();
    let third_work = Uuid::new_v4();
    exec(
        &fx.pool,
        &format!(
            "{}{}",
            publisher_sql(third, "SPHINX"),
            works_sql(third, &[third_work])
        ),
    );
    commit(&fx, fx.works[0], fx.platform_id, fx.sessions, day_n(1), 1);
    commit(
        &fx,
        fx.other_work,
        fx.platform_id,
        fx.sessions,
        day_n(1),
        20,
    );
    commit(&fx, third_work, fx.platform_id, fx.sessions, day_n(1), 300);
    // 97 more entitled publishers, one work and one title session each: 100
    // in all (A1 section 8).
    let mut hundred = vec![fx.publisher_id, fx.other_publisher_id, third];
    let mut more = String::new();
    let mut more_works = Vec::new();
    for _ in 0..97 {
        let (publisher, work) = (Uuid::new_v4(), Uuid::new_v4());
        more.push_str(&publisher_sql(publisher, "SPHINX"));
        more.push_str(&works_sql(publisher, &[work]));
        hundred.push(publisher);
        more_works.push(work);
    }
    exec(&fx.pool, &more);
    for work in more_works {
        commit(&fx, work, fx.platform_id, fx.sessions, day_n(1), 1);
    }
    apply_all(&fx.pool);
    let schema = create_schema();
    let context = context_for(&fx.pool, Some(reader()));

    for (publishers, expected) in [
        (json!([fx.publisher_id]), "1"),
        (json!([fx.publisher_id, fx.other_publisher_id]), "21"),
        (
            json!([fx.publisher_id, fx.other_publisher_id, third]),
            "321",
        ),
        (json!(hundred), "418"),
    ] {
        let served = run(
            &schema,
            &context,
            DASHBOARD,
            dashboard_variables(&fx, publishers),
        )
        .await;
        assert_eq!(
            data(&served, "metricDashboard")["totals"][0]["value"],
            json!(expected)
        );
    }

    // None, a duplicate and an unknown publisher are all refused with a
    // query-validation error, and 101 publishers exceed a limit: never
    // truncated, deduplicated or emptied.
    let mut too_many = hundred.clone();
    too_many.push(Uuid::new_v4());
    for (label, publishers, expected) in [
        ("omitted", JsonValue::Null, "METRIC_QUERY_INVALID"),
        ("empty", json!([]), "METRIC_QUERY_INVALID"),
        (
            "duplicate",
            json!([fx.publisher_id, fx.publisher_id]),
            "METRIC_QUERY_INVALID",
        ),
        (
            "unknown",
            json!([fx.publisher_id, Uuid::new_v4()]),
            "METRIC_QUERY_INVALID",
        ),
        ("101", json!(too_many), "METRIC_QUERY_LIMIT_EXCEEDED"),
    ] {
        let response = run(
            &schema,
            &context,
            DASHBOARD,
            dashboard_variables(&fx, publishers),
        )
        .await;
        let message = assert_classified(&response, expected);
        assert!(message.contains("publisher"), "{label}: {message}");
    }

    // One unentitled publisher refuses the whole request, whatever the
    // others hold.
    exec(
        &fx.pool,
        &format!(
            "UPDATE publisher SET subscription_package = 'OBELISK' WHERE publisher_id = '{third}';"
        ),
    );
    assert_unauthorized(
        &run(
            &schema,
            &context,
            DASHBOARD,
            dashboard_variables(&fx, json!([fx.publisher_id, fx.other_publisher_id, third])),
        )
        .await,
    );
}

// ==========================================================================
// Error classifications
// ==========================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_bounded_failure_carries_its_frozen_classification() {
    let (_guard, fx) = setup();
    let non_additive = insert_measure(&fx.pool, "non_additive", false, true);
    let schema = create_schema();
    let context = context_for(&fx.pool, Some(reader()));
    let with = |changes: JsonValue| {
        let mut variables = dashboard_variables(&fx, json!([fx.publisher_id]));
        for (key, value) in changes.as_object().expect("an object") {
            variables["input"][key] = value.clone();
        }
        variables
    };

    for (label, variables, expected) in [
        (
            "reversed dates",
            with(json!({ "endDate": day_n(1).to_string(), "startDate": day_n(2).to_string() })),
            "METRIC_QUERY_INVALID",
        ),
        (
            "duplicate measures",
            with(json!({ "measures": [fx.sessions, fx.sessions] })),
            "METRIC_QUERY_INVALID",
        ),
        (
            "duplicate platforms",
            with(json!({ "platforms": [fx.platform_id, fx.platform_id] })),
            "METRIC_QUERY_INVALID",
        ),
        (
            "unknown measure",
            with(json!({ "measures": [Uuid::new_v4()] })),
            "METRIC_QUERY_INVALID",
        ),
        (
            "unknown platform",
            with(json!({ "platforms": [Uuid::new_v4()] })),
            "METRIC_QUERY_INVALID",
        ),
        (
            "non-additive measure",
            with(json!({ "measures": [non_additive] })),
            "METRIC_QUERY_INVALID",
        ),
        (
            "367 DAY days",
            with(json!({
                "endDate": (day_n(1) + chrono::Duration::days(367)).to_string(),
                "timelineGrain": "DAY",
            })),
            "METRIC_QUERY_LIMIT_EXCEEDED",
        ),
        (
            "a DAY timeline without a startDate",
            with(json!({ "startDate": null, "timelineGrain": "DAY" })),
            "METRIC_QUERY_INVALID",
        ),
        (
            "a 367-day MONTH range from 1999-12-31",
            with(json!({
                "startDate": "1999-12-31",
                "endDate": "2001-01-01",
                "timelineGrain": "MONTH",
            })),
            "METRIC_QUERY_LIMIT_EXCEEDED",
        ),
        (
            "an omitted startDate with endDate 2000-01-01",
            with(json!({ "startDate": null, "endDate": "2000-01-01" })),
            "METRIC_QUERY_LIMIT_EXCEEDED",
        ),
        (
            // Far enough beyond today + 366 that no change of UTC date while
            // the test runs can move it inside the domain.
            "an omitted startDate with endDate past today + 366",
            with(json!({
                "startDate": null,
                "endDate": (chrono::Utc::now().date_naive() + chrono::Duration::days(400))
                    .to_string(),
            })),
            "METRIC_QUERY_LIMIT_EXCEEDED",
        ),
        (
            "101 publishers",
            with(json!({ "selector": {
                "publisherIds": (0..101).map(|_| Uuid::new_v4()).collect::<Vec<_>>(),
            } })),
            "METRIC_QUERY_LIMIT_EXCEEDED",
        ),
        (
            "21 measures",
            with(json!({ "measures": (0..21).map(|_| Uuid::new_v4()).collect::<Vec<_>>() })),
            "METRIC_QUERY_LIMIT_EXCEEDED",
        ),
        (
            "501 work IDs",
            with(json!({ "selector": {
                "publisherIds": [fx.publisher_id],
                "workIds": (0..501).map(|_| Uuid::new_v4()).collect::<Vec<_>>(),
            } })),
            "METRIC_QUERY_LIMIT_EXCEEDED",
        ),
        (
            "51 imprint IDs",
            with(json!({ "selector": {
                "publisherIds": [fx.publisher_id],
                "imprintIds": (0..51).map(|_| Uuid::new_v4()).collect::<Vec<_>>(),
            } })),
            "METRIC_QUERY_LIMIT_EXCEEDED",
        ),
        (
            "duplicate languages",
            with(json!({ "selector": {
                "publisherIds": [fx.publisher_id],
                "languages": ["ENG", "ENG"],
            } })),
            "METRIC_QUERY_INVALID",
        ),
        (
            "unknown series",
            with(json!({ "selector": {
                "publisherIds": [fx.publisher_id],
                "seriesIds": [Uuid::new_v4()],
            } })),
            "METRIC_QUERY_INVALID",
        ),
        (
            "unknown affiliation institution",
            with(json!({ "selector": {
                "publisherIds": [fx.publisher_id],
                "affiliationInstitutionIds": [Uuid::new_v4()],
            } })),
            "METRIC_QUERY_INVALID",
        ),
    ] {
        let response = run(&schema, &context, DASHBOARD, variables).await;
        let message = assert_classified(&response, expected);
        assert!(!message.is_empty(), "{label}");
        if label.contains("2000-01-01") || label.contains("1999-12-31") || label.contains("today") {
            assert!(
                message.contains("2000-01-01") || message.contains("today"),
                "{label}"
            );
        }
    }

    // A second eligible managed account for the same publisher and platform
    // is no longer refused (MET-WP4-MULTI-ACCOUNT-01): with the fixture
    // account asserting COMPLETE the read is COMPLETE...
    cover(
        &fx,
        fx.sessions,
        day_n(1),
        day_n(5),
        "COMPLETE",
        "COMPLETED",
        "'2026-03-10T00:00:00Z'",
    );
    let response = run(
        &schema,
        &context,
        DASHBOARD,
        dashboard_variables(&fx, json!([fx.publisher_id])),
    )
    .await;
    assert_eq!(
        data(&response, "metricDashboard")["coverage"]["status"],
        json!("COMPLETE")
    );
    let source_id = Uuid::new_v4();
    let account_id = Uuid::new_v4();
    exec(
        &fx.pool,
        &format!(
            "INSERT INTO metric_source (source_id, code, acquisition_type, driver_key, enabled) \
             VALUES ('{source_id}', 'second-driver', 'DRIVER', 'second_driver', TRUE); \
             INSERT INTO metric_source_account \
                 (source_account_id, code, source_id, platform_id, external_key, \
                  expected_publisher_id, enabled) \
             VALUES ('{account_id}', 'second-account', '{source_id}', '{platform}', 'k2', \
                     '{publisher}', TRUE);",
            platform = fx.platform_id,
            publisher = fx.publisher_id,
        ),
    );
    let response = run(
        &schema,
        &context,
        DASHBOARD,
        dashboard_variables(&fx, json!([fx.publisher_id])),
    )
    .await;
    // ...and with the new account the response has data and no error, and
    // its coverage is UNKNOWN while the new account has no runs.
    let dashboard = data(&response, "metricDashboard");
    assert_eq!(dashboard["coverage"]["status"], json!("UNKNOWN"));
    assert_eq!(
        dashboard["coverage"]["items"][0]["status"],
        json!("UNKNOWN")
    );
    assert!(!response.to_string().contains("MOM1_SOURCE_SCOPE_AMBIGUOUS"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mixed_dimensional_breakdowns_are_classified_through_the_api() {
    let (_guard, fx) = setup();
    let institution_id = insert_institution(&fx.pool);
    commit_dims(
        &fx,
        fx.works[0],
        fx.platform_id,
        fx.sessions,
        day_n(2),
        Dims {
            country: Some("GB"),
            ..Dims::default()
        },
        3,
    );
    commit_dims(
        &fx,
        fx.works[0],
        fx.platform_id,
        fx.sessions,
        day_n(2),
        Dims {
            institution: Some(institution_id),
            ..Dims::default()
        },
        3,
    );
    apply_all(&fx.pool);
    let schema = create_schema();
    let context = context_for(&fx.pool, Some(reader()));
    let response = run(
        &schema,
        &context,
        DASHBOARD,
        dashboard_variables(&fx, json!([fx.publisher_id])),
    )
    .await;
    let message = assert_classified(&response, "MOM1_DIMENSION_SCOPE_AMBIGUOUS");
    assert!(message.contains("dimensional"), "{message}");
}

// ==========================================================================
// The response through GraphQL
// ==========================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_response_carries_bigint_strings_real_zeros_and_nulls() {
    let (_guard, fx) = setup();
    cover(
        &fx,
        fx.units,
        day_n(1),
        day_n(3),
        "COMPLETE",
        "COMPLETED",
        "'2026-03-10T00:00:00Z'",
    );
    commit(&fx, fx.works[0], fx.platform_id, fx.units, day_n(1), -9);
    apply_all(&fx.pool);
    exec(
        &fx.pool,
        &format!(
            "{}{}",
            projection_sql(
                fx.works[0],
                fx.platform_id,
                fx.units,
                day_n(3),
                None,
                i64::MAX
            ),
            projection_sql(
                fx.works[1],
                fx.platform_id,
                fx.units,
                day_n(3),
                None,
                i64::MAX
            ),
        ),
    );
    let schema = create_schema();
    let context = context_for(&fx.pool, Some(reader()));
    let mut variables = dashboard_variables(&fx, json!([fx.publisher_id]));
    variables["input"]["measures"] = json!([fx.units]);

    let response = run(&schema, &context, DASHBOARD, variables).await;
    let dashboard = data(&response, "metricDashboard");
    let values: Vec<&JsonValue> = dashboard["timeline"]
        .as_array()
        .expect("timeline")
        .iter()
        .map(|bucket| &bucket["value"])
        .collect();
    assert_eq!(
        values,
        vec![
            &json!("-9"),
            &json!("0"),
            &json!("18446744073709551614"),
            &JsonValue::Null
        ],
        "exact signed strings, a justified zero, and null where zero is not justified"
    );
    assert_eq!(
        dashboard["totals"][0]["value"],
        json!("18446744073709551605")
    );
    assert_eq!(dashboard["timeline"][0]["startDate"], json!("2026-03-01"));
    assert_eq!(dashboard["timeline"][0]["endDate"], json!("2026-03-02"));
    assert_eq!(dashboard["coverage"]["status"], json!("UNKNOWN"));
    assert_eq!(
        dashboard["coverage"]["items"][0]["dataThrough"],
        json!("2026-03-02")
    );
    assert_eq!(dashboard["dataThrough"], json!("2026-03-02"));
    assert_eq!(dashboard["warnings"][0]["code"], json!("UNKNOWN_COVERAGE"));
    assert_eq!(dashboard["isPartial"], json!(true));
    assert!(dashboard["asOf"].is_string());
    assert!(dashboard["rollupWatermark"].is_string());
}

// ==========================================================================
// Registry lists
// ==========================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn registry_lists_return_every_identity_in_exact_code_order() {
    let (_guard, pool) = setup_registry_db();
    let schema = create_schema();
    let context = context_for(&pool, Some(reader()));
    for code in ["b_platform", "B_platform", "a_platform"] {
        insert_platform_row(&pool, Uuid::new_v4(), code);
    }
    exec(
        &pool,
        "UPDATE metric_platform SET enabled = FALSE WHERE code = 'b_platform';",
    );
    let non_additive = insert_measure(&pool, "Z_non_additive", false, false);
    exec(
        &pool,
        "UPDATE metric_measure SET enabled = FALSE WHERE code = 'net_units';",
    );

    let platforms = run(&schema, &context, PLATFORMS, json!({})).await;
    let platforms = data(&platforms, "metricPlatforms")
        .as_array()
        .expect("a list")
        .clone();
    let codes: Vec<&str> = platforms
        .iter()
        .map(|row| row["code"].as_str().expect("code"))
        .collect();
    assert_eq!(
        codes,
        vec!["B_platform", "a_platform", "b_platform"],
        "byte-wise code order"
    );
    assert_eq!(
        platforms[2]["enabled"],
        json!(false),
        "disabled identities stay discoverable"
    );

    let measures = run(&schema, &context, MEASURES, json!({})).await;
    let measures = data(&measures, "metricMeasures")
        .as_array()
        .expect("a list")
        .clone();
    let codes: Vec<&str> = measures
        .iter()
        .map(|row| row["code"].as_str().expect("code"))
        .collect();
    assert_eq!(codes, vec!["Z_non_additive", "net_units", "title_sessions"]);
    assert_eq!(measures[0]["measureId"], json!(non_additive));
    assert_eq!(
        measures[0]["additiveAcrossTime"],
        json!(false),
        "discovery is broader than serving"
    );
    assert_eq!(measures[1]["enabled"], json!(false));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn registry_lists_are_bounded_to_500_and_refuse_rather_than_truncate() {
    let (_guard, pool) = setup_registry_db();
    let schema = create_schema();
    let context = context_for(&pool, Some(reader()));

    // 500 platforms, and 498 measures on top of the two seeds.
    exec(
        &pool,
        "INSERT INTO metric_platform (code, display_name, ownership_class, enabled) \
         SELECT format('bulk_%s', lpad(n::text, 3, '0')), 'Bulk', 'EXTERNAL', TRUE \
         FROM generate_series(1, 500) n; \
         INSERT INTO metric_measure (code, display_name, category, unit, allow_negative, \
             additive_across_time, additive_across_works, definition, enabled) \
         SELECT format('bulk_%s', lpad(n::text, 3, '0')), 'Bulk', 'USAGE', 'COUNT', FALSE, \
             TRUE, TRUE, 'Bulk.', TRUE \
         FROM generate_series(1, 498) n;",
    );
    let platforms = run(&schema, &context, PLATFORMS, json!({})).await;
    assert_eq!(
        data(&platforms, "metricPlatforms").as_array().map(Vec::len),
        Some(500)
    );
    let measures = run(&schema, &context, MEASURES, json!({})).await;
    assert_eq!(
        data(&measures, "metricMeasures").as_array().map(Vec::len),
        Some(500)
    );

    exec(
        &pool,
        "INSERT INTO metric_platform (code, display_name, ownership_class, enabled) \
         VALUES ('bulk_501', 'Bulk', 'EXTERNAL', FALSE); \
         INSERT INTO metric_measure (code, display_name, category, unit, allow_negative, \
             additive_across_time, additive_across_works, definition, enabled) \
         VALUES ('bulk_499', 'Bulk', 'USAGE', 'COUNT', FALSE, TRUE, TRUE, 'Bulk.', FALSE);",
    );
    for (field, document) in [("metricPlatforms", PLATFORMS), ("metricMeasures", MEASURES)] {
        let response = run(&schema, &context, document, json!({})).await;
        let message = assert_classified(&response, "METRIC_REGISTRY_LIMIT_EXCEEDED");
        assert!(message.contains("500"), "{field}: {message}");
    }
}

// ==========================================================================
// Identifier-quality transport (MET-WP7-PREREQ-04)
// ==========================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unresolved_identifier_quality_is_exposed_only_as_the_fixed_warning_and_null_value() {
    let (_guard, fx) = setup();
    cover(
        &fx,
        fx.sessions,
        day_n(1),
        day_n(5),
        "COMPLETE",
        "COMPLETED",
        "'2026-03-10T00:00:00Z'",
    );
    quarantine(
        &fx,
        fx.publisher_id,
        fx.platform_id,
        fx.sessions,
        day_n(2),
        day_n(3),
        "DAY",
    );

    let schema = create_schema();
    let context = context_for(&fx.pool, Some(reader()));
    let response = run(
        &schema,
        &context,
        DASHBOARD,
        dashboard_variables(&fx, json!([fx.publisher_id])),
    )
    .await;
    let dashboard = data(&response, "metricDashboard");

    assert_eq!(dashboard["totals"][0]["value"], JsonValue::Null);
    assert_eq!(
        dashboard["timeline"]
            .as_array()
            .expect("timeline")
            .iter()
            .map(|bucket| bucket["value"].clone())
            .collect::<Vec<_>>(),
        vec![json!("0"), JsonValue::Null, json!("0"), json!("0")]
    );
    assert_eq!(dashboard["coverage"]["status"], json!("COMPLETE"));
    assert_eq!(dashboard["isPartial"], json!(true));
    assert_eq!(
        dashboard["warnings"],
        json!([{
            "code": "UNRESOLVED_IDENTIFIERS",
            "message": "Some source evidence in this request still has unresolved work identifiers, so values may be incomplete and an otherwise empty cell is not a zero."
        }])
    );

    let rendered = response.to_string();
    for forbidden in [
        "10.12345",
        "UNKNOWN_DOI",
        "identifier_quarantine_id",
        "attempt_count",
        "source_account_id",
    ] {
        assert!(
            !rendered.contains(forbidden),
            "identifier-quality response leaked {forbidden}: {rendered}"
        );
    }
}

// ==========================================================================
// Generated schema
// ==========================================================================

/// One SDL block with descriptions removed and whitespace collapsed.
fn signatures(block: &str) -> String {
    let mut out = String::new();
    let mut in_string = false;
    let mut escaped = false;
    for character in block.chars() {
        match character {
            _ if escaped => escaped = false,
            '\\' if in_string => escaped = true,
            '"' => in_string = !in_string,
            _ if in_string => {}
            _ if character.is_whitespace() => {}
            _ => out.push(character),
        }
    }
    out
}

fn enum_values(sdl: &str, declaration: &str) -> Vec<String> {
    sdl_block(sdl, declaration)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            line.rsplit(' ')
                .next()
                .expect("enum value token")
                .to_string()
        })
        .collect()
}

#[test]
fn the_sdl_declares_exactly_the_approved_read_contract() {
    let sdl = create_schema().as_sdl();
    let query = signatures(sdl_block(&sdl, "type QueryRoot {"));
    for operation in [
        "metricDashboard(input:MetricDashboardInput!):MetricDashboard!",
        "metricMeasures:[MetricMeasure!]!",
        "metricPlatforms:[MetricPlatform!]!",
    ] {
        assert!(
            query.contains(operation),
            "`{operation}` is missing from QueryRoot"
        );
    }
    let read_fields = sdl_block(&sdl, "type QueryRoot {")
        .lines()
        .map(str::trim_start)
        .filter(|line| {
            [
                "metricDashboard",
                "metricMeasures",
                "metricPlatforms",
                "metricWidget",
                "metricWork",
            ]
            .iter()
            .any(|name| line.starts_with(name))
        })
        .count();
    assert_eq!(
        read_fields, 4,
        "exactly the three MOM-1 read operations and the public metricWidget read"
    );

    for (declaration, expected) in [
        (
            "input MetricDashboardInput {",
            "selector:MetricSelectorInput!startDate:DateendDate:Date!measures:[Uuid!]platforms:[Uuid!]timelineGrain:MetricTimelineGrain=includeCountries:Boolean=trueincludeInstitutions:Boolean=true",
        ),
        (
            "input MetricSelectorInput {",
            "publisherIds:[Uuid!]imprintIds:[Uuid!]seriesIds:[Uuid!]workIds:[Uuid!]workTypes:[WorkType!]languages:[LanguageCode!]fundingInstitutionIds:[Uuid!]affiliationInstitutionIds:[Uuid!]includeChapters:Boolean",
        ),
        (
            "type MetricDashboard {",
            "totals:[MetricTotal!]!timeline:[MetricTimeBucket!]!countries:[MetricCountryTotal!]!institutions:[MetricInstitutionTotal!]!coverage:MetricCoverage!asOf:Timestamp!dataThrough:DaterollupWatermark:Timestamp!warnings:[MetricWarning!]!isPartial:Boolean!startDate:Date!endDate:Date!timelineGrain:MetricTimelineGrain!",
        ),
        (
            "type MetricCountryTotal {",
            "platformId:Uuid!measureId:Uuid!countryCode:String!value:BigInt!",
        ),
        (
            "type MetricInstitutionTotal {",
            "platformId:Uuid!measureId:Uuid!institutionId:Uuid!institutionName:String!ror:Rorvalue:BigInt!",
        ),
        ("type MetricTotal {", "platformId:Uuid!measureId:Uuid!value:BigInt"),
        (
            "type MetricTimeBucket {",
            "platformId:Uuid!measureId:Uuid!startDate:Date!endDate:Date!value:BigInt",
        ),
        ("type MetricCoverage {", "status:MetricCoverageStatus!items:[MetricCoverageItem!]!"),
        (
            "type MetricCoverageItem {",
            "platformId:Uuid!measureId:Uuid!status:MetricCoverageStatus!dataThrough:DatecountryCoverage:Boolean!institutionCoverage:Boolean!",
        ),
        ("type MetricWarning {", "code:MetricWarningCode!message:String!"),
    ] {
        assert_eq!(signatures(sdl_block(&sdl, declaration)), expected, "{declaration}");
    }
    // Juniper renders an enum input default quoted, exactly as the existing
    // `markupFormat: MarkupFormat = "JATS_XML"` arguments are rendered.
    assert!(sdl_block(&sdl, "input MetricDashboardInput {")
        .contains("timelineGrain: MetricTimelineGrain = \"AUTO\""));
    for section in ["includeCountries", "includeInstitutions"] {
        assert!(
            sdl_block(&sdl, "input MetricDashboardInput {")
                .contains(&format!("{section}: Boolean = true")),
            "{section} defaults to true"
        );
    }
    assert_eq!(
        enum_values(&sdl, "enum MetricCoverageStatus {"),
        ["COMPLETE", "PARTIAL", "UNKNOWN"]
    );
    assert_eq!(
        enum_values(&sdl, "enum MetricWarningCode {"),
        [
            "PARTIAL_COVERAGE",
            "UNKNOWN_COVERAGE",
            "UNRESOLVED_IDENTIFIERS",
            "ROLLUP_LAG",
        ]
    );
    assert_eq!(
        enum_values(&sdl, "enum MetricTimelineGrain {"),
        ["AUTO", "DAY", "MONTH", "QUARTER", "YEAR"]
    );

    // Repository scalar spellings, and exactly one new scalar.
    assert_eq!(sdl.matches("scalar BigInt").count(), 1);
    for absent in [
        "scalar UUID",
        "scalar DateTime",
        "scalar Long",
        "scalar BigInteger",
    ] {
        assert!(!sdl.contains(absent), "`{absent}` must not be declared");
    }
    // The plural selector is the public contract; there is no singular one.
    assert!(!signatures(sdl_block(&sdl, "input MetricSelectorInput {")).contains("publisherId:"));
    // Numeric Metrics values are never 32-bit Ints or floats.
    for block in [
        "type MetricTotal {",
        "type MetricTimeBucket {",
        "type MetricCountryTotal {",
        "type MetricInstitutionTotal {",
    ] {
        let body = sdl_block(&sdl, block);
        assert!(
            !body.contains(": Int") && !body.contains(": Float"),
            "{block}"
        );
    }
}

/// The description Juniper renders for `member` of `declaration` (a field,
/// an argument or an enum value), or for the declaration itself when `member`
/// is `None`: the quoted string that precedes the declaring line or begins
/// it, unescaped.
fn rendered_description(sdl: &str, declaration: &str, member: Option<&str>) -> String {
    let lines: Vec<&str> = match member {
        None => sdl.lines().collect(),
        Some(_) => sdl_block(sdl, declaration).lines().collect(),
    };
    let mut pending: Option<String> = None;
    for line in &lines {
        let mut rest = line.trim();
        if rest.starts_with('"') && !rest.starts_with("\"\"\"") {
            let mut text = String::new();
            let mut escaped = false;
            let mut closed_at = None;
            for (index, character) in rest.char_indices().skip(1) {
                match character {
                    _ if escaped => {
                        text.push(character);
                        escaped = false;
                    }
                    '\\' => escaped = true,
                    '"' => {
                        closed_at = Some(index);
                        break;
                    }
                    _ => text.push(character),
                }
            }
            let closed_at = closed_at.unwrap_or_else(|| panic!("an unterminated string: {line}"));
            pending = Some(text);
            rest = rest[closed_at + 1..].trim();
            if rest.is_empty() {
                continue;
            }
        }
        let declares = match member {
            None => rest == declaration,
            Some(member) => {
                rest == member
                    || rest.starts_with(&format!("{member}:"))
                    || rest.starts_with(&format!("{member}("))
            }
        };
        if declares {
            return pending
                .unwrap_or_else(|| panic!("`{declaration}` `{member:?}` carries no description"));
        }
        if !rest.is_empty() {
            pending = None;
        }
    }
    panic!("`{declaration}` must declare `{member:?}`: {lines:#?}")
}

#[test]
fn every_changed_dashboard_description_is_rendered_exactly() {
    let sdl = create_schema().as_sdl();
    for (declaration, member, expected) in [
        (
            "input MetricDashboardInput {",
            Some("startDate"),
            "First calendar day of the range, inclusive. Omitted or null means all time: the \
             range then starts on the day of the earliest Metrics evidence for the selected \
             works, platforms and measures before endDate, which must not be before \
             2000-01-01, or on the first day of the month containing the day before endDate \
             when there is none. An omitted startDate cannot be combined with a DAY timeline",
        ),
        (
            "input MetricDashboardInput {",
            Some("endDate"),
            "Calendar day after the range, exclusive. It must be later than startDate. A DAY \
             timeline may cover at most 366 days; MONTH, QUARTER and YEAR timelines have no \
             maximum range. When startDate is omitted or the range is longer than 366 days, startDate \
             must be on or after 2000-01-01, endDate must be later than 2000-01-01 and endDate \
             may be at most 366 days after the current UTC date",
        ),
        (
            "enum MetricTimelineGrain {",
            Some("AUTO"),
            "Let Thoth choose the bucket size once the served platforms, measures and \
             startDate are known: DAY when the served range is at most 366 days and its \
             timeline fits, otherwise MONTH when its timeline fits, otherwise YEAR",
        ),
        (
            "enum MetricTimelineGrain {",
            Some("YEAR"),
            "One bucket per calendar year, clipped to the served range. Each bucket is the \
             exact sum of the daily values it contains",
        ),
        (
            "type MetricDashboard {",
            Some("startDate"),
            "The first day served. When startDate was omitted, the day of the earliest \
             Metrics evidence for this scope, or the first day of the month containing the \
             day before endDate when there is none",
        ),
        (
            "type MetricDashboard {",
            Some("endDate"),
            "The day after the last day served, exclusive: the requested endDate",
        ),
        (
            "type MetricDashboard {",
            Some("timelineGrain"),
            "The timeline grain actually served: DAY, MONTH, QUARTER or YEAR, never AUTO",
        ),
        (
            "type MetricCoverageItem {",
            Some("dataThrough"),
            "The last day of the unbroken run from the served startDate in which every day is \
             completely covered and untouched by outstanding rollup work, or null when the \
             first day is not. With startDate omitted on a server that serves monthly Metrics, \
             each platform and measure is judged from its own first evidence, not from the \
             served startDate",
        ),
        (
            "type MetricCoverageItem {",
            None,
            "Coverage of one platform and measure over the served range. With startDate \
             omitted on a server that serves monthly Metrics, each platform and measure is \
             judged from its own first evidence, not from the served startDate",
        ),
        (
            "input MetricSelectorInput {",
            Some("publisherIds"),
            "Thoth IDs of one to 100 publishers whose works to describe. Every selected \
             publisher must exist and be entitled to the Metrics dashboard; otherwise the \
             whole request is refused, never served for a subset",
        ),
        (
            "type MetricDashboard {",
            Some("institutions"),
            "Known per-institution totals over the range, ordered by platform ID, measure ID \
             and institution ID, at most 100000. Empty when includeInstitutions is false. An \
             institution without a row is not a zero; coverage says how far absence can be \
             relied on",
        ),
    ] {
        assert_eq!(
            rendered_description(&sdl, declaration, member),
            expected,
            "{declaration} {member:?}"
        );
    }
    // The top-level dataThrough never said "from startDate", so it is
    // unchanged.
    assert_eq!(
        rendered_description(&sdl, "type MetricDashboard {", Some("dataThrough")),
        "The earliest per-item dataThrough date, or null unless every served item has one"
    );
}

#[test]
fn the_busy_classification_is_a_fixed_retryable_resolver_error() {
    // A saturated guard fails the read as a resolver error: a GraphQL error
    // entry whose extensions.type is METRIC_READ_BUSY, with fixed text and no
    // data (A3 section 9). The model tests prove when the guard refuses.
    let error = juniper::IntoFieldError::<juniper::DefaultScalarValue>::into_field_error(
        MetricReadError::Busy,
    );
    assert_eq!(
        error.message(),
        "The Metrics service is busy. Try again shortly."
    );
    assert_eq!(
        error.extensions(),
        &juniper::graphql_value!({ "type": "METRIC_READ_BUSY" })
    );
    assert_eq!(MetricReadError::Busy.code(), "METRIC_READ_BUSY");
}

#[test]
fn deferred_dashboard_surface_is_absent() {
    let sdl = create_schema().as_sdl();
    let dashboard = signatures(sdl_block(&sdl, "type MetricDashboard {"));
    for deferred in ["works:", "workPage", "pageInfo"] {
        assert!(
            !dashboard.contains(deferred),
            "`{deferred}` is deferred beyond MET-WP4-03B"
        );
    }
    let selector = signatures(sdl_block(&sdl, "input MetricSelectorInput {"));
    for deferred in ["dois", "includeDescendants", "publisherId:"] {
        assert!(
            !selector.contains(deferred),
            "`{deferred}` is deferred beyond MET-WP4-03B"
        );
    }
    let input = signatures(sdl_block(&sdl, "input MetricDashboardInput {"));
    for deferred in ["includeWorks", "workPage"] {
        assert!(
            !input.contains(deferred),
            "`{deferred}` is deferred beyond MET-WP4-03B"
        );
    }
    let absent = "type MetricRollupWorkDay ";
    assert!(!sdl.contains(absent), "`{absent}` must not be exposed");
    // No public type navigates into Metrics data.
    for public_type in [
        "type Work {",
        "type Publisher {",
        "type Imprint {",
        "type Publication {",
        "type Series {",
    ] {
        assert!(
            !sdl_block(&sdl, public_type).contains("Metric"),
            "`{public_type}` must not expose a Metrics field"
        );
    }
}

#[test]
fn every_read_resolver_authorizes_through_the_read_service_guard_first() {
    let query_source = include_str!("query.rs");
    let guarded: String = query_source
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for read in [
        "read_metric_dashboard(&context.db, &input, context.metric_month_serving)",
        "list_metric_measures(&context.db)",
        "list_metric_platforms(&context.db)",
        "read_metric_data_version(&context.db)",
        "read_citations(&context.db, context.metric_citations_serving, &input)",
        "read_cited_works(&context.db, context.metric_citations_serving, &input)",
    ] {
        let expected = format!(
            "context .require_metrics_read_service() .map_err(MetricReadError::from) .and_then(|_| {read})"
        );
        assert_eq!(
            guarded.matches(&expected).count(),
            1,
            "`{read}` must be guarded"
        );
        assert_eq!(
            guarded.matches(read).count(),
            1,
            "`{read}` must have one call site"
        );
    }
    assert_eq!(
        query_source
            .matches("require_metrics_read_service()")
            .count(),
        6
    );
}

// ==========================================================================
// Compatibility
// ==========================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unrelated_public_queries_are_unchanged() {
    let (_guard, fx) = setup();
    let schema = create_schema();
    // Anonymous callers still read public bibliographic data exactly as before.
    let anonymous = context_for(&fx.pool, None);
    let response = run(
        &schema,
        &anonymous,
        &format!(
            "{{ publisher(publisherId: \"{}\") {{ publisherId publisherName }} }}",
            fx.publisher_id
        ),
        json!({}),
    )
    .await;
    assert_eq!(
        data(&response, "publisher")["publisherId"],
        json!(fx.publisher_id)
    );
    let response = run(&schema, &anonymous, "{ publisherCount }", json!({})).await;
    assert_eq!(data(&response, "publisherCount"), &json!(2));
    // A superuser still administers the registry, and still cannot read the
    // Metrics service surface.
    let superuser =
        test_db::test_context_with_user(Arc::clone(&fx.pool), test_db::test_superuser("root"));
    let response = run(
        &schema,
        &superuser,
        "{ metricMeasureByCode(code: \"net_units\") { code } }",
        json!({}),
    )
    .await;
    assert_eq!(
        data(&response, "metricMeasureByCode")["code"],
        json!("net_units")
    );
    assert_unauthorized(&run(&schema, &superuser, MEASURES, json!({})).await);
}

// ==========================================================================
// MET-WP4-03B additions through the API
// ==========================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn country_and_institution_sections_are_served_by_default_as_bigint_strings() {
    let (_guard, fx) = setup();
    let institution_id = Uuid::new_v4();
    exec(
        &fx.pool,
        &format!(
            "INSERT INTO institution (institution_id, institution_name, ror) \
             VALUES ('{institution_id}', 'Sample University', 'https://ror.org/0abcdef12');"
        ),
    );
    commit_dims(
        &fx,
        fx.works[0],
        fx.platform_id,
        fx.sessions,
        day_n(1),
        Dims {
            country: Some("GB"),
            ..Dims::default()
        },
        i64::MAX,
    );
    commit_dims(
        &fx,
        fx.works[1],
        fx.platform_id,
        fx.sessions,
        day_n(1),
        Dims {
            country: Some("GB"),
            ..Dims::default()
        },
        i64::MAX,
    );
    // Another measure, so no projected monthly total of a work exceeds the
    // signed 64-bit range the MET-WP4-03A projection stores.
    commit_dims(
        &fx,
        fx.works[0],
        fx.platform_id,
        fx.units,
        day_n(2),
        Dims {
            institution: Some(institution_id),
            ..Dims::default()
        },
        7,
    );
    apply_all(&fx.pool);
    let schema = create_schema();
    let context = context_for(&fx.pool, Some(reader()));
    let both_measures = || {
        let mut variables = dashboard_variables(&fx, json!([fx.publisher_id]));
        variables["input"]["measures"] = json!([fx.sessions, fx.units]);
        variables
    };

    let response = run(&schema, &context, DASHBOARD, both_measures()).await;
    let dashboard = data(&response, "metricDashboard");
    assert_eq!(
        dashboard["countries"],
        json!([{
            "platformId": fx.platform_id,
            "measureId": fx.sessions,
            "countryCode": "GB",
            "value": "18446744073709551614",
        }])
    );
    assert_eq!(
        dashboard["institutions"],
        json!([{
            "platformId": fx.platform_id,
            "measureId": fx.units,
            "institutionId": institution_id,
            "institutionName": "Sample University",
            "ror": "https://ror.org/0abcdef12",
            "value": "7",
        }])
    );
    assert_eq!(dashboard["institutions"][0]["measureId"], json!(fx.units));

    let mut variables = both_measures();
    variables["input"]["includeCountries"] = json!(false);
    variables["input"]["includeInstitutions"] = json!(false);
    let omitted = run(&schema, &context, DASHBOARD, variables).await;
    let omitted = data(&omitted, "metricDashboard");
    assert_eq!(omitted["countries"], json!([]));
    assert_eq!(omitted["institutions"], json!([]));
    assert_eq!(omitted["totals"], dashboard["totals"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_active_native_grain_record_is_classified_without_detail() {
    let (_guard, fx) = setup();
    let record_id = Uuid::new_v4();
    let revision_id = Uuid::new_v4();
    exec(
        &fx.pool,
        &format!(
            "INSERT INTO metric_record \
                 (record_id, identity_hash, work_id, platform_id, measure_id, period_start, \
                  period_end, reporting_grain, winning_source_account_id) \
             VALUES ('{record_id}', 'native-{record_id}', '{work}', '{platform}', '{measure}', \
                     '2026-03-01', '2026-04-01', 'MONTH', '{account}'); \
             INSERT INTO metric_record_revision \
                 (record_revision_id, record_id, revision_number, import_id, value, \
                  content_hash, status) \
             VALUES ('{revision_id}', '{record_id}', 1, '{import}', 5, 'content-{revision_id}', \
                     'CURRENT'); \
             UPDATE metric_record SET current_revision_id = '{revision_id}' \
              WHERE record_id = '{record_id}';",
            work = fx.works[0],
            platform = fx.platform_id,
            measure = fx.sessions,
            account = fx.account_id,
            import = fx.canonical_import,
        ),
    );
    let schema = create_schema();
    let context = context_for(&fx.pool, Some(reader()));
    let response = run(
        &schema,
        &context,
        DASHBOARD,
        dashboard_variables(&fx, json!([fx.publisher_id])),
    )
    .await;
    let message = assert_classified(&response, "METRIC_QUERY_UNSUPPORTED_SOURCE_GRAIN");
    assert!(!message.contains(&record_id.to_string()));
    assert!(!message.contains("MONTH"), "{message}");
    // Another platform is outside the record's scope and is served.
    let mut variables = dashboard_variables(&fx, json!([fx.publisher_id]));
    variables["input"]["platforms"] = json!([fx.other_platform_id]);
    assert!(data(
        &run(&schema, &context, DASHBOARD, variables).await,
        "metricDashboard"
    )
    .is_object());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unknown_enum_selector_values_are_refused_before_the_resolver() {
    let (_guard, fx) = setup();
    let schema = create_schema();
    let context = context_for(&fx.pool, Some(reader()));
    for (field, value) in [("workTypes", "PAMPHLET"), ("languages", "XXX")] {
        let mut variables = dashboard_variables(&fx, json!([fx.publisher_id]));
        variables["input"]["selector"][field] = json!([value]);
        let response = run(&schema, &context, DASHBOARD, variables).await;
        let errors = response["errors"].as_array().expect("errors array");
        assert!(!errors.is_empty(), "{field}: {response}");
        assert!(
            errors
                .iter()
                .all(|error| error["extensions"]["type"].is_null()),
            "{field}: GraphQL input coercion, not a Metrics classification: {response}"
        );
        assert!(response["data"].is_null(), "{field}");
    }
    // Known values reach the resolver.
    let mut variables = dashboard_variables(&fx, json!([fx.publisher_id]));
    variables["input"]["selector"]["workTypes"] = json!(["MONOGRAPH", "BOOK_CHAPTER"]);
    variables["input"]["selector"]["languages"] = json!(["ENG"]);
    assert!(data(
        &run(&schema, &context, DASHBOARD, variables).await,
        "metricDashboard"
    )
    .is_object());
}

// ==========================================================================
// MET-WP11-B-CORR-H1: snapshot protection through the API
// ==========================================================================

/// The complete-month request of `complete_month`, as GraphQL variables.
fn complete_month_variables(fx: &Fixture, input: &MetricDashboardInput) -> JsonValue {
    json!({
        "input": {
            "selector": { "publisherIds": [fx.publisher_id] },
            "startDate": input.start_date.map(|start| start.to_string()),
            "endDate": input.end_date.to_string(),
            "platforms": [fx.platform_id],
            "measures": [fx.sessions],
            "timelineGrain": "MONTH",
        }
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_api_read_locks_the_projections_before_its_first_query_within_the_ceiling() {
    let (_guard, fx) = setup();
    let input = complete_month(&fx);
    let variables = complete_month_variables(&fx, &input);
    let (pool, log) = capturing_pool();
    let context = context_for(&Arc::new(pool), Some(reader()));
    let schema = create_schema();

    let response = run(&schema, &context, DASHBOARD, variables).await;
    let dashboard = data(&response, "metricDashboard");
    assert_eq!(dashboard["totals"].as_array().map(Vec::len), Some(1));
    assert_eq!(dashboard["totals"][0]["value"], json!("12"));
    assert_eq!(dashboard["timeline"].as_array().map(Vec::len), Some(1));
    assert_eq!(dashboard["timeline"][0]["value"], json!("12"));
    assert_eq!(dashboard["coverage"]["status"], json!("COMPLETE"));

    // Through the resolver too, the planner setting, the statement timeout
    // and the six-table lock precede the first query, and the whole read stays
    // within the current reader's ceiling of eighteen statements including
    // the pool's checkout check.
    let statements = log.lock().expect("the statement log").clone();
    let names = statement_names(&statements);
    assert_eq!(
        &names[..6],
        [
            "CHECKOUT_CHECK",
            "BEGIN",
            "CUSTOM_PLANS_SQL",
            "STATEMENT_TIMEOUT_SQL",
            "PROJECTION_LOCK_SQL",
            "PUBLISHERS_SQL",
        ]
    );
    assert_eq!(names.last(), Some(&"COMMIT"));
    assert!(names.len() <= 18, "{names:?}");
    assert_eq!(
        statement_text(&statements[3]),
        "SET LOCAL statement_timeout = '30s'"
    );
    let lock = statement_text(&statements[4]);
    assert!(lock.starts_with("LOCK TABLE public.metric_rollup_work_month, "));
    assert!(lock.ends_with(" IN ACCESS SHARE MODE"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_api_read_waits_for_an_exclusive_projection_holder_before_its_snapshot() {
    let (_guard, fx) = setup();
    let input = complete_month(&fx);
    let variables = complete_month_variables(&fx, &input);

    // Another transaction holds one projection table exclusively, as a
    // rebuild's TRUNCATE would.
    let mut holder =
        PgConnection::establish(&test_db::test_db_url()).expect("the holder connection");
    holder
        .batch_execute(
            "BEGIN; LOCK TABLE public.metric_rollup_work_month IN ACCESS EXCLUSIVE MODE;",
        )
        .expect("hold the monthly table exclusively");

    // Release it only once the API read is observed waiting at its
    // pre-snapshot lock.
    let observer_pool = Arc::clone(&fx.pool);
    let observer = tokio::task::spawn_blocking(move || {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let waiting = scalar_i64(
                &observer_pool,
                "(SELECT COUNT(*) FROM pg_stat_activity \
                  WHERE datname = current_database() \
                    AND wait_event_type = 'Lock' \
                    AND query LIKE 'LOCK TABLE public.metric_rollup_work_month, %')",
            );
            if waiting == 1 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the API read never waited at its projection lock"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        holder.batch_execute("COMMIT;").expect("release the holder");
    });

    let context = context_for(&fx.pool, Some(reader()));
    let schema = create_schema();
    let response = run(&schema, &context, DASHBOARD, variables).await;
    observer.await.expect("the observer");

    let dashboard = data(&response, "metricDashboard");
    assert_eq!(dashboard["totals"][0]["value"], json!("12"));
    assert_eq!(dashboard["timeline"][0]["value"], json!("12"));
    assert_eq!(dashboard["coverage"]["status"], json!("COMPLETE"));
    assert!(dashboard["warnings"].as_array().is_some_and(Vec::is_empty));
}

// ==========================================================================
// MET-WP4-03C-B2: the all-time range through the API
// ==========================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_absent_and_a_null_start_date_serve_the_same_all_time_response() {
    let (_guard, fx) = setup();
    commit(
        &fx,
        fx.works[0],
        fx.platform_id,
        fx.sessions,
        d(2019, 5, 17),
        4,
    );
    commit(
        &fx,
        fx.works[1],
        fx.platform_id,
        fx.sessions,
        d(2025, 2, 3),
        6,
    );
    apply_all(&fx.pool);
    let schema = create_schema();
    let context = context_for(&fx.pool, Some(reader()));

    // The variable without a startDate key, and with startDate: null.
    let mut absent = dashboard_variables(&fx, json!([fx.publisher_id]));
    absent["input"]
        .as_object_mut()
        .expect("the input object")
        .remove("startDate");
    let mut null = dashboard_variables(&fx, json!([fx.publisher_id]));
    null["input"]["startDate"] = JsonValue::Null;
    // An inline input literal with startDate: null.
    let literal = DASHBOARD
        .replace("query Dashboard($input: MetricDashboardInput!) ", "")
        .replace(
            "metricDashboard(input: $input)",
            &format!(
                "metricDashboard(input: {{ selector: {{ publisherIds: [\"{}\"] }}, \
                 startDate: null, endDate: \"{}\", platforms: [\"{}\"], measures: [\"{}\"] }})",
                fx.publisher_id,
                day_n(5),
                fx.platform_id,
                fx.sessions
            ),
        );
    assert!(!literal.contains('$'), "{literal}");

    let mut served = Vec::new();
    for (document, variables) in [
        (DASHBOARD, absent),
        (DASHBOARD, null),
        (literal.as_str(), json!({})),
    ] {
        let response = run(&schema, &context, document, variables).await;
        let mut dashboard = data(&response, "metricDashboard").clone();
        assert!(dashboard["asOf"].is_string());
        dashboard["asOf"] = JsonValue::Null;
        served.push(dashboard);
    }
    assert_eq!(served[0], served[1]);
    assert_eq!(served[0], served[2]);

    // All time before endDate: from the earliest evidence, at the grain AUTO
    // chooses once that start is known.
    let dashboard = &served[0];
    assert_eq!(dashboard["startDate"], json!("2019-05-17"));
    assert_eq!(dashboard["endDate"], json!(day_n(5).to_string()));
    assert_eq!(dashboard["timelineGrain"], json!("MONTH"));
    assert_eq!(dashboard["timeline"][0]["startDate"], json!("2019-05-17"));
    assert_eq!(dashboard["timeline"][0]["endDate"], json!("2019-06-01"));
    assert_eq!(dashboard["timeline"][0]["value"], json!("4"));
    assert_eq!(dashboard["totals"][0]["value"], json!("10"));
}
