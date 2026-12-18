use clap::{value_parser, Arg, ArgAction};

pub fn database() -> Arg {
    Arg::new("db")
        .short('D')
        .long("database-url")
        .value_name("DATABASE_URL")
        .env("DATABASE_URL")
        .help("Full postgres database url, e.g. postgres://thoth:thoth@localhost/thoth")
        .num_args(1)
}

pub fn redis() -> Arg {
    Arg::new("redis")
        .short('R')
        .long("redis-url")
        .value_name("REDIS_URL")
        .env("REDIS_URL")
        .help("Full redis url, e.g. redis://localhost:6379")
        .num_args(1)
}

pub fn host(env_value: &'static str) -> Arg {
    Arg::new("host")
        .short('H')
        .long("host")
        .value_name("HOST")
        .env(env_value)
        .default_value("0.0.0.0")
        .help("host to bind")
        .num_args(1)
}

pub fn port(default_value: &'static str, env_value: &'static str) -> Arg {
    Arg::new("port")
        .short('p')
        .long("port")
        .value_name("PORT")
        .env(env_value)
        .default_value(default_value)
        .help("Port to bind")
        .num_args(1)
}

/// Guard mode for the central GraphQL mutation request guard
/// (`ADR-0006` section 4.12.6).
///
/// Exactly three values are exposed, and the default is `OFF`:
///
/// ```text
/// OFF      evaluate nothing, reject nothing, emit nothing; loader store unavailable
/// OBSERVE  evaluate as ENFORCE would but never reject;     loader store unavailable
/// ENFORCE  reject a baseline-valid mutation whose executable top-level
///          response key occurs more than once;             loader store may be used
/// ```
///
/// Loader store availability is **derived** from this single value, so there is
/// deliberately no separate store-enable argument: `OFF + store enabled` and
/// `OBSERVE + store enabled` are unrepresentable.
///
/// Changing this away from `OFF` in production is a separately authorized
/// activation, not a deployment detail.
pub fn mutation_guard_mode() -> Arg {
    Arg::new("mutation-guard-mode")
        .long("mutation-guard-mode")
        .value_name("THOTH_GRAPHQL_MUTATION_GUARD_MODE")
        .env("THOTH_GRAPHQL_MUTATION_GUARD_MODE")
        .default_value("OFF")
        .value_parser(["OFF", "OBSERVE", "ENFORCE"])
        .help("GraphQL mutation request guard mode: OFF, OBSERVE or ENFORCE")
        .num_args(1)
}

/// Whether the public `metricWidget` read is served (`MET-WP4-WIDGET-01`).
///
/// ```text
/// OFF  every metricWidget selection is refused with METRIC_WIDGET_UNAVAILABLE
///      before any slot, connection or statement (the default)
/// ON   the public, read-only widget read is served to anonymous callers for
///      works whose publisher's package grants METRICS_WIDGET
/// ```
///
/// The value is read once at process start; there is no reload path. Turning
/// it on in a deployed environment is a separately authorized activation, not
/// a deployment detail.
pub fn metric_widget() -> Arg {
    Arg::new("metric-widget")
        .long("metric-widget")
        .value_name("THOTH_METRIC_WIDGET")
        .env("THOTH_METRIC_WIDGET")
        .default_value("OFF")
        .value_parser(["OFF", "ON"])
        .help("Public metricWidget read: OFF or ON")
        .num_args(1)
}

/// Whether `metricDashboard` and `metricWidget` serve `MONTH` records
/// (`MET-WP4-MONTH-01`).
///
/// ```text
/// OFF  a request that a MONTH record overlaps is refused as today, and every
///      other response is unchanged apart from asOf (the default)
/// ON   MONTH records are served from the native-month projection, and an
///      all-time read judges each platform and measure from its own start
/// ```
///
/// The value is read once at process start; there is no reload path. The
/// projection is maintained whatever the value. Turning it on in a deployed
/// environment is a separately authorized activation, not a deployment
/// detail.
pub fn metric_month_serving() -> Arg {
    Arg::new("metric-month-serving")
        .long("metric-month-serving")
        .value_name("THOTH_METRIC_MONTH_SERVING")
        .env("THOTH_METRIC_MONTH_SERVING")
        .default_value("OFF")
        .value_parser(["OFF", "ON"])
        .help("Monthly Metrics serving in metricDashboard and metricWidget: OFF or ON")
        .num_args(1)
}

/// The citations serving switch (`CITATIONS-01`, thoth#1074), read once at
/// process start.
///
/// ```text
/// OFF  metricCitations is refused as METRIC_CITATIONS_NOT_SERVED (the default)
/// ON   metricCitations serves the stored citation links
/// ```
///
/// The tables and the write path are maintained whatever the value.
pub fn metric_citations_serving() -> Arg {
    Arg::new("metric-citations-serving")
        .long("metric-citations-serving")
        .value_name("THOTH_METRIC_CITATIONS_SERVING")
        .env("THOTH_METRIC_CITATIONS_SERVING")
        .default_value("OFF")
        .value_parser(["OFF", "ON"])
        .help("Citation link serving in metricCitations: OFF or ON")
        .num_args(1)
}

/// The public widget citations switch (ADR-0021, `WIDGET-CITATIONS-01`), read
/// once at process start.
///
/// ```text
/// OFF  metricWidgetCitations is refused as METRIC_WIDGET_UNAVAILABLE (the default)
/// ON   metricWidgetCitations serves, while THOTH_METRIC_WIDGET is also ON
/// ```
pub fn metric_widget_citations() -> Arg {
    Arg::new("metric-widget-citations")
        .long("metric-widget-citations")
        .value_name("THOTH_METRIC_WIDGET_CITATIONS")
        .env("THOTH_METRIC_WIDGET_CITATIONS")
        .default_value("OFF")
        .value_parser(["OFF", "ON"])
        .help("Public widget citations read (metricWidgetCitations): OFF or ON")
        .num_args(1)
}

/// The identity administration mode (ADR-0018 section 4.9, `IDENTITY-02`),
/// read once at process start.
///
/// ```text
/// OFF   no identity operation is served and no ZITADEL call is made (default)
/// READ  superuser directory reads are served from ZITADEL
/// ```
///
/// `WRITE` is not available in this release and is refused at startup. A
/// deployment without a project ID and a service key behaves as `OFF`.
pub fn identity_mode() -> Arg {
    Arg::new("identity-mode")
        .long("identity-mode")
        .value_name("THOTH_IDENTITY_MODE")
        .env("THOTH_IDENTITY_MODE")
        .default_value("OFF")
        .help("Identity administration: OFF or READ")
        .num_args(1)
}

/// The ZITADEL project the identity module manages (ADR-0018 section 4.2).
pub fn identity_project_id() -> Arg {
    Arg::new("identity-project-id")
        .long("identity-project-id")
        .value_name("THOTH_IDENTITY_PROJECT_ID")
        .env("THOTH_IDENTITY_PROJECT_ID")
        .help("ZITADEL project ID that identity administration manages")
        .num_args(1)
}

/// The identity service account's key (ADR-0018 section 4.3): the base64
/// encoding of its ZITADEL JSON key. Its value is hidden from `--help`.
pub fn identity_service_key() -> Arg {
    Arg::new("identity-service-key")
        .long("identity-service-key")
        .value_name("THOTH_IDENTITY_SERVICE_KEY")
        .env("THOTH_IDENTITY_SERVICE_KEY")
        .hide_env_values(true)
        .help("Identity service account key (base64-encoded JSON key)")
        .num_args(1)
}

/// The package rule (ADR-0018 section 4.7 item 3, section 4.9 item 4), read
/// once at process start.
///
/// ```text
/// OFF  a publisher-scoped role counts whenever ZITADEL grants it (default)
/// ON   CDN_WRITE counts only while the publisher's package allows it
/// ```
pub fn identity_package_rule() -> Arg {
    Arg::new("identity-package-rule")
        .long("identity-package-rule")
        .value_name("THOTH_IDENTITY_PACKAGE_RULE")
        .env("THOTH_IDENTITY_PACKAGE_RULE")
        .default_value("OFF")
        .value_parser(["OFF", "ON"])
        .help("Package rule for publisher roles: OFF or ON")
        .num_args(1)
}

/// Size of the dedicated metric-ingestion database pool (`INGEST-POOL-01`).
pub fn ingest_pool_size() -> Arg {
    Arg::new("ingest-pool-size")
        .long("ingest-pool-size")
        .value_name("THOTH_INGEST_POOL_SIZE")
        .env("THOTH_INGEST_POOL_SIZE")
        .default_value("4")
        .value_parser(clap::value_parser!(u32).range(2..=64))
        .help("Maximum connections of the metric-ingestion pool, separate from the API's ordinary pool")
        .num_args(1)
}

pub fn key() -> Arg {
    Arg::new("key")
        .short('k')
        .long("private-key")
        .value_name("PRIVATE_KEY")
        .env("PRIVATE_KEY")
        .help("Thoth's GraphQL API zitadel private key (base64-encoded JSON key)")
        .num_args(1)
}

pub fn gql_url() -> Arg {
    Arg::new("gql-url")
        .short('u')
        .long("gql-url")
        .value_name("THOTH_GRAPHQL_API")
        .env("THOTH_GRAPHQL_API")
        .default_value("http://localhost:8000")
        .help("Thoth GraphQL's, public facing, root URL.")
        .num_args(1)
}

pub fn gql_endpoint() -> Arg {
    Arg::new("gql-endpoint")
        .short('g')
        .long("gql-endpoint")
        .value_name("THOTH_GRAPHQL_ENDPOINT")
        .env("THOTH_GRAPHQL_ENDPOINT")
        .default_value("http://localhost:8000/graphql")
        .help("Thoth GraphQL's endpoint")
        .num_args(1)
}

pub fn export_url() -> Arg {
    Arg::new("export-url")
        .short('u')
        .long("export-url")
        .value_name("THOTH_EXPORT_API")
        .env("THOTH_EXPORT_API")
        .default_value("http://localhost:8181")
        .help("Thoth Export API's, public facing, root URL.")
        .num_args(1)
}

pub fn oai_url() -> Arg {
    Arg::new("oai-url")
        .short('o')
        .long("oai-url")
        .value_name("THOTH_OAI_API")
        .env("THOTH_OAI_API")
        .default_value("http://localhost:8383")
        .help("Thoth OAI-PMH API's, public facing, root URL.")
        .num_args(1)
}

pub fn oai_retry_after_seconds() -> Arg {
    Arg::new("oai-retry-after-seconds")
        .long("oai-retry-after-seconds")
        .value_name("OAI_API_RETRY_AFTER_SECONDS")
        .env("OAI_API_RETRY_AFTER_SECONDS")
        .default_value("30")
        .help("Retry-After value in seconds used for transient upstream OAI failures")
        .num_args(1)
        .value_parser(value_parser!(u64))
}

pub fn zitadel_url() -> Arg {
    Arg::new("zitadel-url")
        .short('z')
        .long("zitadel-url")
        .value_name("ZITADEL_URL")
        .env("ZITADEL_URL")
        .default_value("http://localhost:8282")
        .help("Zitadel's, public facing, root URL.")
        .num_args(1)
}

pub fn thoth_pat() -> Arg {
    Arg::new("thoth-pat")
        .short('P')
        .long("thoth-pat")
        .value_name("THOTH_PAT")
        .env("THOTH_PAT")
        .help("Thoth service account Personal Access Token (PAT)")
        .num_args(1)
}

pub fn threads(env_value: &'static str) -> Arg {
    Arg::new("threads")
        .short('t')
        .long("threads")
        .value_name("THREADS")
        .env(env_value)
        .default_value("5")
        .help("Number of HTTP workers to start")
        .num_args(1)
        .value_parser(value_parser!(usize))
}

pub fn keep_alive(env_value: &'static str) -> Arg {
    Arg::new("keep-alive")
        .short('K')
        .long("keep-alive")
        .value_name("THREADS")
        .env(env_value)
        .default_value("5")
        .help("Number of seconds to wait for subsequent requests")
        .num_args(1)
        .value_parser(value_parser!(u64))
}

pub fn revert() -> Arg {
    Arg::new("revert")
        .long("revert")
        .help("Revert all database migrations")
        .action(ArgAction::SetTrue)
}

pub fn aws_access_key_id() -> Arg {
    Arg::new("aws-access-key-id")
        .long("aws-access-key-id")
        .value_name("AWS_ACCESS_KEY_ID")
        .env("AWS_ACCESS_KEY_ID")
        .help("AWS access key id")
        .num_args(1)
}

pub fn aws_secret_access_key() -> Arg {
    Arg::new("aws-secret-access-key")
        .long("aws-secret-access-key")
        .value_name("AWS_SECRET_ACCESS_KEY")
        .env("AWS_SECRET_ACCESS_KEY")
        .help("AWS secret access key")
        .num_args(1)
}

pub fn aws_region() -> Arg {
    Arg::new("aws-region")
        .long("aws-region")
        .value_name("AWS_REGION")
        .env("AWS_REGION")
        .help("AWS region for S3/CloudFront")
        .num_args(1)
}

// The `thoth start worker` and `thoth worker health` arguments
// (THOTH-ASYNC-01-WORKER-01, section 4). Each is a plain string; the worker
// validates every value itself and reports every problem at once.

pub fn worker_name() -> Arg {
    Arg::new("worker-name")
        .long("worker-name")
        .value_name("ASYNC_WORKER_NAME")
        .env("ASYNC_WORKER_NAME")
        .default_value(thoth::api::async_worker::config::DEFAULT_WORKER_NAME)
        .help("Executor name recorded on claimed jobs; tasks of one service share it")
        .num_args(1)
}

pub fn worker_kinds() -> Arg {
    Arg::new("kinds")
        .long("kinds")
        .value_name("ASYNC_WORKER_KINDS")
        .env("ASYNC_WORKER_KINDS")
        .default_value("")
        .help("Comma-separated job kinds this worker may claim; empty means idle")
        .num_args(1)
}

pub fn worker_capabilities() -> Arg {
    Arg::new("capabilities")
        .long("capabilities")
        .value_name("ASYNC_WORKER_CAPABILITIES")
        .env("ASYNC_WORKER_CAPABILITIES")
        .default_value("")
        .help("Comma-separated runtime capabilities this deployment provides")
        .num_args(1)
}

pub fn worker_slots() -> Arg {
    Arg::new("slots")
        .long("slots")
        .value_name("ASYNC_WORKER_SLOTS")
        .env("ASYNC_WORKER_SLOTS")
        .default_value(thoth::api::async_worker::config::DEFAULT_SLOTS)
        .help("Handler calls in flight at once (1 to 16)")
        .num_args(1)
}

pub fn worker_poll_seconds() -> Arg {
    Arg::new("poll-seconds")
        .long("poll-seconds")
        .value_name("ASYNC_WORKER_POLL_SECONDS")
        .env("ASYNC_WORKER_POLL_SECONDS")
        .default_value(thoth::api::async_worker::config::DEFAULT_POLL_SECONDS)
        .help("Idle poll interval in seconds (1 to 60)")
        .num_args(1)
}

pub fn worker_shutdown_grace_seconds() -> Arg {
    Arg::new("shutdown-grace-seconds")
        .long("shutdown-grace-seconds")
        .value_name("ASYNC_WORKER_SHUTDOWN_GRACE_SECONDS")
        .env("ASYNC_WORKER_SHUTDOWN_GRACE_SECONDS")
        .default_value(thoth::api::async_worker::config::DEFAULT_SHUTDOWN_GRACE_SECONDS)
        .help("Handler time in seconds after a stop signal (1 to 80)")
        .num_args(1)
}

pub fn worker_liveness_file() -> Arg {
    Arg::new("liveness-file")
        .long("liveness-file")
        .value_name("ASYNC_WORKER_LIVENESS_FILE")
        .env("ASYNC_WORKER_LIVENESS_FILE")
        .default_value(thoth::api::async_worker::config::DEFAULT_LIVENESS_FILE)
        .help("Absolute path of the worker's liveness file")
        .num_args(1)
}

pub fn worker_health_max_age_seconds() -> Arg {
    Arg::new("max-age-seconds")
        .long("max-age-seconds")
        .value_name("ASYNC_WORKER_HEALTH_MAX_AGE_SECONDS")
        .env("ASYNC_WORKER_HEALTH_MAX_AGE_SECONDS")
        .default_value(thoth::api::async_worker::config::DEFAULT_HEALTH_MAX_AGE_SECONDS)
        .help("Largest liveness file age in seconds that counts as healthy (15 to 600)")
        .num_args(1)
}
