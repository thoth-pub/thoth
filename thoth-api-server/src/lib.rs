mod graphiql;
mod logger;

use std::{io, sync::Arc, time::Duration};

use actix_cors::Cors;
use actix_web::{
    get,
    http::header,
    middleware::Compress,
    post,
    web::{Data, Json},
    App, Error, HttpResponse, HttpServer, Result,
};
use base64::{engine::general_purpose, Engine as _};
use serde::Serialize;
use thoth_api::{
    db::{init_ingest_pool, init_pool, IngestPool, PgPool},
    graphql::{
        check_document_limits, create_schema, run_mutation_guard, Context, GraphQLRequest,
        MutationGuardMode, Schema,
    },
    identity::IdentityRuntime,
    model::{
        metric_citation::MetricCitationsServing, metric_dashboard::MetricMonthServing,
        metric_widget::MetricWidgetSwitch, metric_widget_citations::MetricWidgetCitationsSwitch,
    },
    storage::{create_cloudfront_client, create_s3_client, CloudFrontClient, S3Client},
};
use zitadel::{
    actix::introspection::{IntrospectedUser, IntrospectionConfigBuilder},
    credentials::Application,
};

use crate::graphiql::graphiql_source;
use crate::logger::{BodyLogger, Logger};

#[derive(Serialize)]
struct ApiConfig {
    api_name: String,
    api_version: String,
    api_schema: String,
    public_url: String,
    schema_explorer_url: String,
}

impl ApiConfig {
    pub fn new(public_url: String) -> Self {
        Self {
            public_url: format!("{public_url}/graphql"),
            schema_explorer_url: format!("{public_url}/graphiql"),
            ..Default::default()
        }
    }
}

impl Default for ApiConfig {
    fn default() -> Self {
        Self {
            api_name: "Thoth Metadata GraphQL API".to_string(),
            api_version: env!("CARGO_PKG_VERSION").parse().unwrap(),
            api_schema: "".to_string(),
            public_url: "".to_string(),
            schema_explorer_url: "".to_string(),
        }
    }
}

#[get("/")]
async fn index(config: Data<ApiConfig>) -> HttpResponse {
    HttpResponse::Ok().json(config.get_ref())
}

#[get("/graphiql")]
async fn graphiql_interface(config: Data<ApiConfig>) -> HttpResponse {
    let html = graphiql_source(&config.public_url);
    HttpResponse::Ok()
        .content_type("text/html; charset=utf-8")
        .body(html)
}

#[get("/graphql")]
async fn graphql_index(config: Data<ApiConfig>) -> HttpResponse {
    HttpResponse::MethodNotAllowed().json(format!(
        "GraphQL API must be queried making a POST request to {}",
        config.public_url
    ))
}

#[get("/schema.graphql")]
async fn graphql_schema(st: Data<Arc<Schema>>) -> HttpResponse {
    HttpResponse::Ok().body(st.as_sdl())
}

#[post("/graphql")]
// Every parameter is an Actix extractor the handler genuinely needs: the schema,
// the pool, the two storage clients, the three request-scoped control values and
// the request body. Grouping them would only hide the extraction.
#[allow(clippy::too_many_arguments)]
async fn graphql(
    st: Data<Arc<Schema>>,
    pool: Data<PgPool>,
    s3_client: Data<S3Client>,
    cloudfront_client: Data<CloudFrontClient>,
    guard_mode: Data<MutationGuardMode>,
    metric_widget: Data<MetricWidgetSwitch>,
    metric_month_serving: Data<MetricMonthServing>,
    metric_citations_serving: Data<MetricCitationsServing>,
    metric_widget_citations: Data<MetricWidgetCitationsSwitch>,
    identity: Data<IdentityRuntime>,
    ingest_pool: Data<IngestPool>,
    user: Option<IntrospectedUser>,
    data: Json<GraphQLRequest>,
) -> Result<HttpResponse, Error> {
    let mode = *guard_mode.into_inner().as_ref();
    // Unlike the guard mode, the public widget read's switch
    // (`MET-WP4-WIDGET-01`) reaches the resolver, through the request context;
    // it is read once at start.
    let metric_widget = *metric_widget.into_inner().as_ref();
    // Whether both Metrics reads serve `MONTH` records (`MET-WP4-MONTH-01`),
    // read once at start like the widget switch.
    let metric_month_serving = *metric_month_serving.into_inner().as_ref();
    // Whether `metricCitations` serves links (`CITATIONS-01`), read once at
    // start like the month switch.
    let metric_citations_serving = *metric_citations_serving.into_inner().as_ref();
    // Whether `metricWidgetCitations` serves (`WIDGET-CITATIONS-01`), read once
    // at start.
    let metric_widget_citations = *metric_widget_citations.into_inner().as_ref();

    // Both paths produce ONE `GraphQLResponse`, which then flows through the
    // single existing status branch below. A guard rejection is an ordinary
    // validation-style GraphQL response — `is_ok()` is `false` — so it needs no
    // handler branch, no bespoke status and no one-off protocol of its own.
    // Document size limits come first: they are checked without parsing, and
    // both the mutation guard and ordinary execution parse the document.
    let result = match check_document_limits(&data).or_else(|| run_mutation_guard(mode, &data, &st))
    {
        // Central mutation request guard, evaluated at the GraphQL HTTP
        // request boundary **before** ordinary Juniper execution, so a
        // rejected operation runs zero resolvers and performs zero writes.
        //
        // In `OFF` — the default and the merged production state — the guard
        // returns before any parsing, so it adds no request-path work of any
        // kind. It never replaces `GraphQLRequest::execute`, and it makes no
        // authorization decision.
        Some(rejection) => rejection,
        None => {
            // The request context owns its request-local DataLoader bundle
            // directly; loader availability is deliberately independent of
            // mutation guard mode (`ADR-0007` invariant 13).
            let ctx = Context::new(
                pool.into_inner(),
                user,
                s3_client.into_inner(),
                cloudfront_client.into_inner(),
            )
            .with_metric_widget(metric_widget)
            .with_metric_month_serving(metric_month_serving)
            .with_metric_citations_serving(metric_citations_serving)
            .with_metric_widget_citations(metric_widget_citations)
            .with_identity(identity.get_ref().clone())
            .with_ingest_pool(Arc::clone(&ingest_pool.0));
            data.execute(&st, &ctx).await
        }
    };

    // The single, pre-existing response-status mapping, shared by ordinary
    // Juniper execution and by guard rejection alike.
    match result.is_ok() {
        true => Ok(HttpResponse::Ok().json(result)),
        false => Ok(HttpResponse::BadRequest().json(result)),
    }
}

#[allow(clippy::too_many_arguments)]
#[actix_web::main]
pub async fn start_server(
    database_url: String,
    host: String,
    port: String,
    threads: usize,
    keep_alive: u64,
    public_url: String,
    private_key: String,
    zitadel_url: String,
    mutation_guard_mode: MutationGuardMode,
    metric_widget: MetricWidgetSwitch,
    metric_month_serving: MetricMonthServing,
    metric_citations_serving: MetricCitationsServing,
    metric_widget_citations: MetricWidgetCitationsSwitch,
    identity: IdentityRuntime,
    ingest_pool_size: u32,
    aws_access_key_id: String,
    aws_secret_access_key: String,
    aws_region: String,
) -> io::Result<()> {
    env_logger::init_from_env(env_logger::Env::new().default_filter_or("info"));

    let decoded_private_key = general_purpose::STANDARD
        .decode(&private_key)
        .expect("Failed to base64-decode private key");
    let decoded_str =
        std::str::from_utf8(&decoded_private_key).expect("Decoded key is not valid UTF-8");
    let auth = IntrospectionConfigBuilder::new(&zitadel_url)
        .with_jwt_profile(Application::load_from_json(decoded_str).unwrap())
        .build()
        .await
        .unwrap();

    let s3_client = create_s3_client(&aws_access_key_id, &aws_secret_access_key, &aws_region).await;
    let cloudfront_client =
        create_cloudfront_client(&aws_access_key_id, &aws_secret_access_key, &aws_region).await;
    let pool = Data::new(init_pool(&database_url));
    // Metric ingestion runs on its own small pool, so read bursts cannot
    // starve it and it cannot starve reads (`INGEST-POOL-01`).
    let ingest_pool = Data::new(init_ingest_pool(&database_url, ingest_pool_size));

    HttpServer::new(move || {
        App::new()
            .wrap(Compress::default())
            .wrap(Logger::default())
            .wrap(BodyLogger)
            .wrap(
                Cors::default()
                    .allowed_methods(vec!["GET", "POST", "OPTIONS"])
                    .allow_any_origin()
                    .allowed_headers(vec![header::AUTHORIZATION, header::ACCEPT])
                    .allowed_header(header::CONTENT_TYPE)
                    .supports_credentials(),
            )
            .app_data(auth.clone())
            .app_data(Data::new(ApiConfig::new(public_url.clone())))
            .app_data(pool.clone())
            .app_data(ingest_pool.clone())
            .app_data(Data::new(s3_client.clone()))
            .app_data(Data::new(cloudfront_client.clone()))
            .app_data(Data::new(Arc::new(create_schema())))
            .app_data(Data::new(mutation_guard_mode))
            .app_data(Data::new(metric_widget))
            .app_data(Data::new(metric_month_serving))
            .app_data(Data::new(metric_citations_serving))
            .app_data(Data::new(metric_widget_citations))
            .app_data(Data::new(identity.clone()))
            .service(index)
            .service(graphql_index)
            .service(graphql)
            .service(graphiql_interface)
            .service(graphql_schema)
    })
    .workers(threads)
    .keep_alive(Duration::from_secs(keep_alive))
    // Keep both servers HTTP/1.x only, as before actix-web 4.19, which would
    // otherwise accept cleartext HTTP/2 on a plain `bind()`.
    .auto_h2c(false)
    .bind(format!("{host}:{port}"))?
    .run()
    .await
}

#[cfg(test)]
mod tests {
    //! Handler-level proof that a guard rejection carries **no** HTTP protocol
    //! of its own.
    //!
    //! THOTH-GQL-BATCH-01 requires a guard rejection to become a
    //! validation-style `GraphQLResponse` that flows through the *existing*
    //! `result.is_ok()` status mapping — "existing handler branch produces
    //! HTTP 400; no new handler branch; no one-off HTTP protocol". These tests
    //! drive the **real** `graphql` handler through `actix_web::test` and
    //! compare a guard rejection against an ordinary Juniper validation failure
    //! on the same route.
    //!
    //! No new dependency is used: `actix_web::test` and the storage-client
    //! constructors are already available to this crate. This crate does not
    //! depend on `serde_json`, so these assertions are made against the raw
    //! serialized body rather than a parsed value; the precise structural
    //! comparison of the two bodies (top-level key sets and per-error key sets)
    //! lives in `thoth-api`, where `serde_json` is available.

    use super::*;
    use actix_web::{http::StatusCode, test, App};

    /// A real pool, built the way the repository's other database-backed tests
    /// build theirs.
    ///
    /// Neither case under test reaches the database — a guard rejection runs no
    /// resolver at all, and Juniper rejects an invalid document during
    /// validation, before any resolver executes — but `Data<PgPool>` is still
    /// extracted, so a value must exist. `TEST_DATABASE_URL` is the same
    /// variable the existing `thoth-api` database tests require, and it is set
    /// in the CI workflow environment.
    fn test_pool() -> PgPool {
        let url = std::env::var("TEST_DATABASE_URL")
            .expect("TEST_DATABASE_URL must be set for thoth-api-server handler tests");
        init_pool(&url)
    }

    /// Build the real application route under test, in the given guard mode.
    async fn service(
        mode: MutationGuardMode,
    ) -> impl actix_web::dev::Service<
        actix_http::Request,
        Response = actix_web::dev::ServiceResponse,
        Error = Error,
    > {
        let s3_client = create_s3_client("test-access-key", "test-secret-key", "us-east-1").await;
        let cloudfront_client =
            create_cloudfront_client("test-access-key", "test-secret-key", "us-east-1").await;

        test::init_service(
            App::new()
                .app_data(Data::new(test_pool()))
                .app_data(Data::new(IngestPool(Arc::new(test_pool()))))
                .app_data(Data::new(s3_client))
                .app_data(Data::new(cloudfront_client))
                .app_data(Data::new(Arc::new(create_schema())))
                .app_data(Data::new(mode))
                // `MET-WP4-WIDGET-01`: the public widget read's switch, at its
                // default `OFF`, so no widget request here reaches the database.
                .app_data(Data::new(MetricWidgetSwitch::default()))
                // `MET-WP4-MONTH-01`: the monthly serving switch, at its
                // default `OFF`.
                .app_data(Data::new(MetricMonthServing::default()))
                // `CITATIONS-01`: the citations serving switch, at its
                // default `OFF`.
                .app_data(Data::new(MetricCitationsServing::default()))
                .app_data(Data::new(MetricWidgetCitationsSwitch::default()))
                // `IDENTITY-02`: identity administration, at its default `OFF`.
                .app_data(Data::new(IdentityRuntime::default()))
                .service(graphql),
        )
        .await
    }

    /// POST a GraphQL document to the real handler; return (status, raw body).
    async fn post(mode: MutationGuardMode, query: &str) -> (StatusCode, String) {
        let app = service(mode).await;
        // Built as a raw JSON string so this crate needs no JSON dependency.
        let payload = format!(r#"{{"query":{}}}"#, escape_json_string(query));
        let request = test::TestRequest::post()
            .uri("/graphql")
            .insert_header(("content-type", "application/json"))
            .set_payload(payload)
            .to_request();
        let response = test::call_service(&app, request).await;
        let status = response.status();
        let body = String::from_utf8(test::read_body(response).await.to_vec())
            .expect("response body was not valid UTF-8");
        (status, body)
    }

    /// Minimal JSON string escaping, sufficient for the fixed documents below.
    fn escape_json_string(value: &str) -> String {
        let mut out = String::with_capacity(value.len() + 2);
        out.push('"');
        for character in value.chars() {
            match character {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                other => out.push(other),
            }
        }
        out.push('"');
        out
    }

    /// A baseline-valid mutation whose single top-level response key `x` occurs
    /// twice with **identical** arguments — the compatible duplicate the pinned
    /// executor would otherwise run as two writes.
    const DUPLICATE_MUTATION: &str = concat!(
        "mutation { ",
        r#"x: createPublisher(data: {publisherName: "Guard HTTP Convention"}) { publisherId } "#,
        r#"x: createPublisher(data: {publisherName: "Guard HTTP Convention"}) { publisherId } "#,
        "}"
    );

    /// An ordinary Juniper document-validation failure: an unknown field.
    const INVALID_DOCUMENT: &str = "{ thisFieldDoesNotExist }";

    /// Assert the repository's GraphQL request-validation failure convention.
    fn assert_validation_failure_convention(status: StatusCode, body: &str, label: &str) {
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "[{label}] must return HTTP 400 through the common status branch; body: {body}"
        );
        assert!(
            body.starts_with(r#"{"errors":["#),
            "[{label}] body must be the ordinary errors-array shape; got: {body}"
        );
        assert!(
            !body.contains(r#""data""#),
            "[{label}] a validation-style failure carries no `data` key; got: {body}"
        );
        assert!(
            body.contains(r#""message""#),
            "[{label}] each error carries a message; got: {body}"
        );
        assert!(
            body.contains(r#""locations""#),
            "[{label}] each error carries locations; got: {body}"
        );
    }

    #[actix_web::test]
    async fn guard_rejection_and_juniper_validation_failure_share_the_http_convention() {
        // A guard rejection, in ENFORCE.
        let (guard_status, guard_body) = post(MutationGuardMode::Enforce, DUPLICATE_MUTATION).await;
        assert_validation_failure_convention(guard_status, &guard_body, "guard rejection");
        assert!(
            guard_body.contains("selected more than once"),
            "expected the guard's own rejection message; got: {guard_body}"
        );

        // An ordinary Juniper validation failure, on the same route and handler.
        let (juniper_status, juniper_body) = post(MutationGuardMode::Off, INVALID_DOCUMENT).await;
        assert_validation_failure_convention(
            juniper_status,
            &juniper_body,
            "juniper validation failure",
        );

        // Same status, reached through the same single branch.
        assert_eq!(
            guard_status, juniper_status,
            "a guard rejection must not use a status of its own"
        );
    }

    #[actix_web::test]
    async fn the_merged_off_mode_never_produces_a_guard_rejection() {
        // In `OFF` the guard evaluates nothing, so the same duplicate document
        // is not rejected by the guard and proceeds to ordinary execution.
        let (_status, body) = post(MutationGuardMode::Off, DUPLICATE_MUTATION).await;
        assert!(
            !body.contains("selected more than once"),
            "OFF must never produce a guard rejection; got: {body}"
        );
        // These requests carry no credentials, so `PublisherPolicy::can_create`
        // declines before `Publisher::create` runs. Asserting that pins two
        // things down: the request really did reach ordinary execution rather
        // than being turned away by the guard, and this test performs **no
        // write** to the shared test database. If a future change let it write,
        // this assertion fails rather than silently mutating fixture data.
        assert!(
            body.contains("Invalid credentials."),
            "expected the anonymous request to stop at the authorization check, \
             so no row is written; got: {body}"
        );
    }

    #[actix_web::test]
    async fn a_successful_response_uses_the_ok_arm_of_the_same_branch() {
        // `__typename` resolves without touching the database, so this exercises
        // the `is_ok() == true` arm of the one shared status branch, proving the
        // branch is genuinely common rather than failure-only.
        let (status, body) = post(MutationGuardMode::Enforce, "{ __typename }").await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            body.contains(r#""data""#),
            "a successful response carries a `data` key; got: {body}"
        );
    }

    #[actix_web::test]
    async fn a_document_over_a_limit_is_refused_before_it_is_parsed() {
        // Nested far deeper than the pinned parser survives: were the document
        // parsed at all, by the mutation guard or for execution, the stack
        // would overflow and abort this test process.
        let depth = 20_000;
        let query = format!("{}{}", "{a".repeat(depth), "}".repeat(depth));
        let mutation = format!("mutation {query}");
        for mode in [
            MutationGuardMode::Off,
            MutationGuardMode::Observe,
            MutationGuardMode::Enforce,
        ] {
            for document in [&query, &mutation] {
                let (status, body) = post(mode, document).await;
                assert_validation_failure_convention(status, &body, "document limit");
                assert!(
                    body.contains("nested more than 64 levels deep"),
                    "expected the depth refusal; got: {body}"
                );
            }
        }
    }

    #[actix_web::test]
    async fn fragment_cycles_and_repeated_fragments_are_refused_at_the_handler() {
        let (status, body) = post(
            MutationGuardMode::Enforce,
            "{ ...a } fragment a on QueryRoot { ...b } fragment b on QueryRoot { ...a }",
        )
        .await;
        assert_validation_failure_convention(status, &body, "fragment cycle");
        assert!(body.contains("in a cycle"), "got: {body}");

        let (status, body) = post(
            MutationGuardMode::Enforce,
            "{ ...a } fragment a on QueryRoot { __typename } fragment a on QueryRoot { __typename }",
        )
        .await;
        assert_validation_failure_convention(status, &body, "repeated fragment");
        assert!(body.contains("more than once"), "got: {body}");
    }

    /// A `metricWidget` selection with valid coercible arguments.
    const WIDGET_QUERY: &str = concat!(
        "{ metricWidget(input: {doi: \"10.1234/widget-http\", ",
        "startDate: \"2026-01-01\", endDate: \"2026-02-01\"}) { excludedChildCount } }"
    );

    /// The same selection with a `Date` that does not coerce.
    const WIDGET_INVALID_DATE_QUERY: &str = concat!(
        "{ metricWidget(input: {doi: \"10.1234/widget-http\", ",
        "startDate: \"not-a-date\", endDate: \"2026-02-01\"}) { excludedChildCount } }"
    );

    #[actix_web::test]
    async fn a_widget_refusal_is_http_200_with_an_errors_entry() {
        // `MET-WP4-WIDGET-01` section 3: a widget error is a resolver error.
        // With the switch at its default `OFF` the resolver refuses before any
        // slot, connection or statement, so no database is reached.
        let (status, body) = post(MutationGuardMode::Off, WIDGET_QUERY).await;
        assert_eq!(status, StatusCode::OK, "body: {body}");
        assert!(
            body.contains(r#""errors":["#),
            "a widget refusal is an errors entry; got: {body}"
        );
        assert!(
            body.contains(r#""type":"METRIC_WIDGET_UNAVAILABLE""#),
            "expected the uniform unavailable refusal; got: {body}"
        );
        assert!(
            body.contains("Metrics are not available for this work."),
            "expected the fixed widget message; got: {body}"
        );
    }

    #[actix_web::test]
    async fn an_invalid_widget_date_is_http_400() {
        // Coercion fails before the resolver runs (section 4.1 step 1).
        let (status, body) = post(MutationGuardMode::Off, WIDGET_INVALID_DATE_QUERY).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
        assert!(
            body.starts_with(r#"{"errors":["#),
            "an invalid Date is an ordinary request-level error; got: {body}"
        );
        assert!(
            !body.contains("METRIC_WIDGET"),
            "the resolver never ran; got: {body}"
        );
    }
}
