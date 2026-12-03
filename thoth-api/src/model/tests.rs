use super::*;

#[cfg(feature = "backend")]
use crate::db::PgPool;

#[cfg(feature = "backend")]
pub(crate) mod db {
    use std::collections::HashMap;
    use std::env;
    use std::fs::OpenOptions;
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::Duration;

    use crate::model::Uuid;
    use diesel::pg::PgConnection;
    use diesel::r2d2::ConnectionManager;
    use diesel::sql_types::{BigInt, Text};
    use diesel::{Connection, QueryableByName, RunQueryDsl};
    use diesel_migrations::MigrationHarness;
    use fs2::FileExt;
    use zitadel::actix::introspection::IntrospectedUser;

    use crate::db::{init_pool, run_migrations, PgPool, MIGRATIONS as EMBEDDED_MIGRATIONS};
    use crate::graphql::Context;
    use crate::model::contribution::{Contribution, ContributionType, NewContribution};
    use crate::model::contributor::{Contributor, NewContributor};
    use crate::model::imprint::{Imprint, NewImprint};
    use crate::model::institution::{Institution, NewInstitution};
    use crate::model::publication::{NewPublication, Publication, PublicationType};
    use crate::model::publisher::{NewPublisher, Publisher};
    use crate::model::series::{NewSeries, Series, SeriesType};
    use crate::model::work::{NewWork, Work, WorkStatus, WorkType};
    use crate::model::{CountryCode, Crud};
    use crate::policy::Role;
    use crate::storage::{create_cloudfront_client, create_s3_client, CloudFrontClient, S3Client};

    static MIGRATIONS: OnceLock<Result<(), String>> = OnceLock::new();
    /// The shared pool, with the enum-type fingerprint it was created under.
    static POOL: Mutex<Option<(String, Arc<PgPool>)>> = Mutex::new(None);
    static CLIENTS: OnceLock<(Arc<S3Client>, Arc<CloudFrontClient>)> = OnceLock::new();

    pub(crate) struct TestDbGuard {
        _file: std::fs::File,
    }

    pub(crate) fn test_lock() -> TestDbGuard {
        let mut path = env::temp_dir();
        path.push("thoth_test_db.lock");
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .unwrap_or_else(|err| panic!("Failed to open lock file {path:?}: {err}"));
        file.lock_exclusive()
            .unwrap_or_else(|err| panic!("Failed to lock test DB file {path:?}: {err}"));
        TestDbGuard { _file: file }
    }

    pub(crate) fn test_db_url() -> String {
        dotenv::dotenv().ok();
        env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL must be set for backend tests")
    }

    #[derive(QueryableByName)]
    struct SchemaFingerprint {
        #[diesel(sql_type = Text)]
        fingerprint: String,
    }

    /// The OIDs of every enum type in `public`, and the shape of its tables
    /// (their OIDs and column numbers, dropped columns included), in one
    /// string. Re-applying a migration changes it whether the migration
    /// recreates an enum, a table or only a column.
    const SCHEMA_FINGERPRINT_SQL: &str =
        "SELECT (SELECT COALESCE(string_agg(oid::text, ',' ORDER BY oid), '') \
                 FROM pg_catalog.pg_type \
                 WHERE typtype = 'e' AND typnamespace = 'public'::regnamespace) \
             || '/' || \
             (SELECT count(*)::text || ':' || COALESCE(sum(a.attnum), 0)::text \
                     || ':' || COALESCE(sum(DISTINCT c.oid::bigint), 0)::text \
              FROM pg_catalog.pg_attribute a \
              JOIN pg_catalog.pg_class c ON c.oid = a.attrelid \
              WHERE c.relnamespace = 'public'::regnamespace \
                AND c.relkind IN ('r', 'p') AND a.attnum > 0) AS fingerprint";

    fn schema_fingerprint(connection: &mut PgConnection) -> String {
        diesel::sql_query(SCHEMA_FINGERPRINT_SQL)
            .get_result::<SchemaFingerprint>(connection)
            .expect("Failed to read the schema fingerprint")
            .fingerprint
    }

    #[derive(QueryableByName)]
    struct HighestColumnNumber {
        #[diesel(sql_type = BigInt)]
        highest: i64,
    }

    /// The highest column number of any table in `public`, dropped columns
    /// included.
    const HIGHEST_COLUMN_NUMBER_SQL: &str = "SELECT COALESCE(max(a.attnum), 0)::bigint AS highest \
         FROM pg_catalog.pg_attribute a \
         JOIN pg_catalog.pg_class c ON c.oid = a.attrelid \
         WHERE c.relnamespace = 'public'::regnamespace AND c.relkind IN ('r', 'p')";

    /// Rebuild the schema when a table nears PostgreSQL's 1600-column limit.
    const COLUMN_NUMBER_REBUILD_THRESHOLD: i64 = 1400;

    /// PostgreSQL never reuses the number of a dropped column, and a table may
    /// hold at most 1600 columns, dropped ones included. Each revert-and-reapply
    /// cycle of a migration that adds columns to an existing table uses up
    /// numbers on that table: every test that reverts through an older
    /// migration also cycles every newer one, such as ROR-SYNC-01C's two
    /// columns on `institution`. One run uses well under the limit, but a
    /// reused local test database reaches it after enough runs. Near the
    /// limit, this rebuilds the schema.
    fn rebuild_schema_near_the_column_limit(connection: &mut PgConnection) {
        let highest = diesel::sql_query(HIGHEST_COLUMN_NUMBER_SQL)
            .get_result::<HighestColumnNumber>(connection)
            .expect("Failed to read the highest column number")
            .highest;
        if highest > COLUMN_NUMBER_REBUILD_THRESHOLD {
            rebuild_schema(connection);
        }
    }

    /// The three legacy job tables, which the THOTH-ASYNC-01-RETIRE-01 proof
    /// test renames to `legacy_<name>` for its duration.
    pub(crate) const LEGACY_JOB_TABLES: [&str; 3] = [
        "distribution_job",
        "distribution_job_target",
        "distribution_job_attempt",
    ];

    /// Rename back any legacy job table a killed proof-test run left under its
    /// `legacy_` name.
    ///
    /// The proof test restores the names from an RAII guard, but a killed
    /// process runs no `Drop`. Migration down/up cycles drop these tables by
    /// name, so this runs before any revert and before migrations, and is a
    /// no-op when nothing is renamed.
    pub(crate) fn heal_renamed_legacy_tables(connection: &mut PgConnection) {
        for name in LEGACY_JOB_TABLES {
            diesel::sql_query(format!(
                "DO $$ BEGIN \
                   IF to_regclass('public.legacy_{name}') IS NOT NULL \
                      AND to_regclass('public.{name}') IS NULL THEN \
                     ALTER TABLE public.legacy_{name} RENAME TO {name}; \
                   END IF; \
                 END $$"
            ))
            .execute(connection)
            .expect("Failed to restore a renamed legacy job table");
        }
    }

    /// Empty every table, revert every migration and run them again, which
    /// recreates every table with fresh column numbers. Emptying first means
    /// no `down.sql` meets rows a previous test left behind.
    pub(crate) fn rebuild_schema(connection: &mut PgConnection) {
        heal_renamed_legacy_tables(connection);
        diesel::sql_query(RESET_SQL)
            .execute(connection)
            .expect("Failed to empty the test database before the rebuild");
        connection
            .revert_all_migrations(EMBEDDED_MIGRATIONS)
            .expect("Failed to revert every migration of the test database");
        connection
            .run_pending_migrations(EMBEDDED_MIGRATIONS)
            .expect("Failed to rebuild the test database");
    }

    /// The shared test pool.
    ///
    /// Tests that revert migrations and re-apply them recreate the enum types,
    /// tables and columns of every reverted migration, with new OIDs and
    /// column numbers. A pooled connection that cached a statement or a type
    /// OID from before would then fail with "cached plan must not change
    /// result type" or a stale-OID lookup, in whichever later test reuses it.
    /// So the pool is replaced whenever the schema fingerprint differs from
    /// the one it was created under, which also covers [`rebuild_schema`].
    /// Callers hold the test database lock, so no revert runs while this
    /// reads.
    pub(crate) fn db_pool() -> Arc<PgPool> {
        let url = test_db_url();
        let mut connection =
            PgConnection::establish(&url).expect("Failed to connect to the test database");
        heal_renamed_legacy_tables(&mut connection);
        rebuild_schema_near_the_column_limit(&mut connection);
        let migrations = MIGRATIONS
            .get_or_init(|| run_migrations(&url).map_err(|err| err.to_string()))
            .clone();
        migrations.expect("Failed to run migrations for test DB");

        let mut slot = POOL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let fingerprint = schema_fingerprint(&mut connection);
        drop(connection);
        match slot.as_ref() {
            Some((created_under, pool)) if *created_under == fingerprint => pool.clone(),
            _ => {
                let pool = Arc::new(init_pool(&url));
                *slot = Some((fingerprint, pool.clone()));
                pool
            }
        }
    }

    pub(crate) fn failing_pool() -> PgPool {
        let manager = ConnectionManager::<PgConnection>::new(
            "postgres://invalid:invalid@localhost:1/invalid",
        );
        diesel::r2d2::Pool::builder()
            .max_size(1)
            .connection_timeout(Duration::from_millis(100))
            .build_unchecked(manager)
    }

    fn test_clients() -> (Arc<S3Client>, Arc<CloudFrontClient>) {
        let (s3_client, cloudfront_client) = CLIENTS.get_or_init(|| {
            std::thread::spawn(|| {
                let runtime =
                    tokio::runtime::Runtime::new().expect("Failed to build Tokio runtime");
                runtime.block_on(async {
                    let s3 =
                        create_s3_client("test-access-key", "test-secret-key", "us-east-1").await;
                    let cloudfront =
                        create_cloudfront_client("test-access-key", "test-secret-key", "us-east-1")
                            .await;
                    (Arc::new(s3), Arc::new(cloudfront))
                })
            })
            .join()
            .expect("Failed to initialize AWS clients")
        });
        (Arc::clone(s3_client), Arc::clone(cloudfront_client))
    }

    /// Empty every table but the migration versions.
    const RESET_SQL: &str = r#"
DO $$
DECLARE
    tbls TEXT;
BEGIN
    SELECT string_agg(format('%I.%I', schemaname, tablename), ', ')
    INTO tbls
    FROM pg_tables
    WHERE schemaname = 'public'
      AND tablename != '__diesel_schema_migrations';

    IF tbls IS NOT NULL THEN
        EXECUTE 'TRUNCATE TABLE ' || tbls || ' RESTART IDENTITY CASCADE';
    END IF;
END $$;
"#;

    pub(crate) fn reset_db(pool: &PgPool) -> Result<(), diesel::result::Error> {
        let mut connection = pool.get().expect("Failed to get DB connection");
        diesel::sql_query(RESET_SQL)
            .execute(&mut connection)
            .map(|_| ())
    }

    pub(crate) fn setup_test_db() -> (TestDbGuard, Arc<PgPool>) {
        let guard = test_lock();
        let pool = db_pool();
        reset_db(&pool).expect("Failed to reset DB");
        (guard, pool)
    }

    fn test_user(user_id: &str) -> IntrospectedUser {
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
            project_roles: None,
            metadata: None,
        }
    }

    pub(crate) fn test_context(pool: Arc<PgPool>, user_id: &str) -> Context {
        let (s3_client, cloudfront_client) = test_clients();
        Context::new(pool, Some(test_user(user_id)), s3_client, cloudfront_client)
    }

    pub(crate) fn test_user_with_role(user_id: &str, role: Role, org_id: &str) -> IntrospectedUser {
        let mut scoped = HashMap::new();
        scoped.insert(org_id.to_string(), "role".to_string());
        let mut project_roles = HashMap::new();
        project_roles.insert(role.as_ref().to_string(), scoped);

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

    pub(crate) fn test_superuser(user_id: &str) -> IntrospectedUser {
        let mut project_roles = HashMap::new();
        project_roles.insert(Role::Superuser.as_ref().to_string(), HashMap::new());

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

    pub(crate) fn test_context_with_user(pool: Arc<PgPool>, user: IntrospectedUser) -> Context {
        test_context_for(pool, Some(user))
    }

    pub(crate) fn test_context_anonymous(pool: Arc<PgPool>) -> Context {
        test_context_for(pool, None)
    }

    /// A context for an optional user.
    pub(crate) fn test_context_for(pool: Arc<PgPool>, user: Option<IntrospectedUser>) -> Context {
        let (s3_client, cloudfront_client) = test_clients();
        Context::new(pool, user, s3_client, cloudfront_client)
    }

    pub(crate) fn create_publisher(pool: &PgPool) -> Publisher {
        let org_id = format!("org-{}", Uuid::new_v4());
        let new_publisher = NewPublisher {
            publisher_name: format!("DB Publisher {}", Uuid::new_v4()),
            publisher_shortname: None,
            publisher_url: None,
            zitadel_id: Some(org_id),
            accessibility_statement: None,
            accessibility_report_url: None,
        };

        create_publisher_row(pool, new_publisher)
    }

    /// Create the publisher through the model, or, while a test has reverted
    /// the schema below the migration that added a `publisher` column the
    /// model selects, through raw SQL that names only the old columns. The
    /// returned value carries the identity fields; the rest are defaults.
    fn create_publisher_row(pool: &PgPool, new_publisher: NewPublisher) -> Publisher {
        use diesel::sql_types::{Nullable, Uuid as SqlUuid};

        #[derive(QueryableByName)]
        struct Inserted {
            #[diesel(sql_type = SqlUuid)]
            publisher_id: Uuid,
        }

        let mut connection = pool.get().expect("Failed to get DB connection");
        let model_columns_exist: bool = diesel::sql_query(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name = 'publisher' \
             AND column_name = 'metrics_dashboard_url') AS present",
        )
        .get_result::<Present>(&mut connection)
        .expect("Failed to read the publisher columns")
        .present;
        drop(connection);

        if model_columns_exist {
            return Publisher::create(pool, &new_publisher)
                .expect("Failed to create publisher in DB");
        }

        let mut connection = pool.get().expect("Failed to get DB connection");
        let inserted = diesel::sql_query(
            "INSERT INTO publisher (publisher_name, zitadel_id) VALUES ($1, $2) \
             RETURNING publisher_id",
        )
        .bind::<Text, _>(new_publisher.publisher_name.clone())
        .bind::<Nullable<Text>, _>(new_publisher.zitadel_id.clone())
        .get_result::<Inserted>(&mut connection)
        .expect("Failed to create publisher in a reverted schema");
        Publisher {
            publisher_id: inserted.publisher_id,
            publisher_name: new_publisher.publisher_name,
            zitadel_id: new_publisher.zitadel_id,
            ..Default::default()
        }
    }

    #[derive(QueryableByName)]
    struct Present {
        #[diesel(sql_type = diesel::sql_types::Bool)]
        present: bool,
    }

    pub(crate) fn create_imprint(pool: &PgPool, publisher: &Publisher) -> Imprint {
        let new_imprint = NewImprint {
            publisher_id: publisher.publisher_id,
            imprint_name: format!("DB Imprint {}", Uuid::new_v4()),
            imprint_url: None,
            crossmark_doi: None,
            s3_bucket: None,
            cdn_domain: None,
            cloudfront_dist_id: None,
            default_currency: None,
            default_place: None,
            default_locale: None,
        };

        Imprint::create(pool, &new_imprint).expect("Failed to create imprint in DB")
    }

    pub(crate) fn create_contributor(pool: &PgPool) -> Contributor {
        let suffix = Uuid::new_v4();
        let new_contributor = NewContributor {
            first_name: Some("Test".to_string()),
            last_name: format!("Contributor {suffix}"),
            full_name: format!("Test Contributor {suffix}"),
            orcid: None,
            website: None,
        };

        Contributor::create(pool, &new_contributor).expect("Failed to create contributor in DB")
    }

    pub(crate) fn create_institution(pool: &PgPool) -> Institution {
        let new_institution = NewInstitution {
            institution_name: format!("Institution {}", Uuid::new_v4()),
            institution_doi: None,
            ror: None,
            country_code: Some(CountryCode::Gbr),
        };

        Institution::create(pool, &new_institution).expect("Failed to create institution in DB")
    }

    pub(crate) fn create_series(pool: &PgPool, imprint: &Imprint) -> Series {
        let new_series = NewSeries {
            series_type: SeriesType::Journal,
            series_name: format!("Series {}", Uuid::new_v4()),
            issn_print: None,
            issn_digital: None,
            series_url: None,
            series_description: None,
            series_cfp_url: None,
            imprint_id: imprint.imprint_id,
        };

        Series::create(pool, &new_series).expect("Failed to create series in DB")
    }

    pub(crate) fn create_work(pool: &PgPool, imprint: &Imprint) -> Work {
        let new_work = NewWork {
            work_type: WorkType::Monograph,
            work_status: WorkStatus::Forthcoming,
            reference: None,
            edition: Some(1),
            imprint_id: imprint.imprint_id,
            doi: None,
            publication_date: None,
            withdrawn_date: None,
            place: None,
            page_count: None,
            page_breakdown: None,
            image_count: None,
            table_count: None,
            audio_count: None,
            video_count: None,
            license: None,
            copyright_holder: None,
            landing_page: None,
            lccn: None,
            oclc: None,
            general_note: None,
            bibliography_note: None,
            toc: None,
            resources_description: None,
            cover_url: None,
            cover_caption: None,
            first_page: None,
            last_page: None,
            page_interval: None,
        };

        Work::create(pool, &new_work).expect("Failed to create work in DB")
    }

    pub(crate) fn create_contribution(
        pool: &PgPool,
        work: &Work,
        contributor: &Contributor,
    ) -> Contribution {
        let new_contribution = NewContribution {
            work_id: work.work_id,
            contributor_id: contributor.contributor_id,
            contribution_type: ContributionType::Author,
            main_contribution: true,
            first_name: contributor.first_name.clone(),
            last_name: contributor.last_name.clone(),
            full_name: contributor.full_name.clone(),
            contribution_ordinal: 1,
        };

        Contribution::create(pool, &new_contribution).expect("Failed to create contribution in DB")
    }

    pub(crate) fn create_publication(pool: &PgPool, work: &Work) -> Publication {
        let new_publication = NewPublication {
            publication_type: PublicationType::Paperback,
            work_id: work.work_id,
            isbn: None,
            width_mm: None,
            width_in: None,
            height_mm: None,
            height_in: None,
            depth_mm: None,
            depth_in: None,
            weight_g: None,
            weight_oz: None,
            accessibility_standard: None,
            accessibility_additional_standard: None,
            accessibility_exception: None,
            accessibility_report_url: None,
        };

        Publication::create(pool, &new_publication).expect("Failed to create publication in DB")
    }
}

#[cfg(feature = "backend")]
pub(crate) fn assert_graphql_enum_roundtrip<E>(value: E)
where
    E: juniper::FromInputValue<juniper::DefaultScalarValue>
        + juniper::ToInputValue<juniper::DefaultScalarValue>
        + juniper::GraphQLType<juniper::DefaultScalarValue>
        + juniper::GraphQLValue<juniper::DefaultScalarValue, Context = (), TypeInfo = ()>
        + PartialEq
        + std::fmt::Debug
        + Clone,
    <E as juniper::FromInputValue<juniper::DefaultScalarValue>>::Error: std::fmt::Debug,
{
    let _ = <E as juniper::GraphQLType<juniper::DefaultScalarValue>>::name(&());
    let mut registry = juniper::Registry::new(Default::default());
    let _ = <E as juniper::GraphQLType<juniper::DefaultScalarValue>>::meta(&(), &mut registry);
    let _ = <E as juniper::GraphQLValue<juniper::DefaultScalarValue>>::type_name(&value, &());

    let input = value.to_input_value();
    let parsed = E::from_input_value(&input).expect("GraphQL enum should parse");
    assert_eq!(parsed, value);
}

#[cfg(feature = "backend")]
pub(crate) fn assert_db_enum_to_sql<E, ST>(pool: &PgPool, value: &E)
where
    E: diesel::serialize::ToSql<ST, diesel::pg::Pg>
        + diesel::serialize::ToSql<diesel::sql_types::Nullable<ST>, diesel::pg::Pg>
        + std::fmt::Debug,
    ST: diesel::sql_types::SingleValue + diesel::sql_types::SqlType,
    diesel::pg::Pg: diesel::sql_types::HasSqlType<ST>
        + diesel::sql_types::HasSqlType<diesel::sql_types::Nullable<ST>>,
{
    use diesel::pg::PgMetadataLookup;
    use diesel::query_builder::bind_collector::RawBytesBindCollector;
    use diesel::query_builder::BindCollector;

    let mut connection = pool.get().expect("Failed to get DB connection");
    let mut collector = RawBytesBindCollector::<diesel::pg::Pg>::new();
    let metadata_lookup: &mut dyn PgMetadataLookup = &mut *connection;
    collector
        .push_bound_value::<ST, _>(value, metadata_lookup)
        .expect("Failed to serialize DB enum");
    collector
        .push_bound_value::<diesel::sql_types::Nullable<ST>, _>(value, metadata_lookup)
        .expect("Failed to serialize DB enum (nullable)");
}

#[cfg(feature = "backend")]
pub(crate) fn assert_db_enum_as_expression<E, ST>(value: E)
where
    E: diesel::expression::AsExpression<ST>
        + diesel::expression::AsExpression<diesel::sql_types::Nullable<ST>>
        + Copy,
    for<'a> &'a E: diesel::expression::AsExpression<ST>
        + diesel::expression::AsExpression<diesel::sql_types::Nullable<ST>>,
    for<'a> &'a &'a E: diesel::expression::AsExpression<ST>
        + diesel::expression::AsExpression<diesel::sql_types::Nullable<ST>>,
    ST: diesel::sql_types::SqlType
        + diesel::expression::TypedExpressionType
        + diesel::sql_types::SingleValue,
{
    let _ = <E as diesel::expression::AsExpression<ST>>::as_expression(value);
    let _ = <E as diesel::expression::AsExpression<diesel::sql_types::Nullable<ST>>>::as_expression(
        value,
    );
    let value_ref = &value;
    let _ = <&E as diesel::expression::AsExpression<ST>>::as_expression(value_ref);
    let _ =
        <&E as diesel::expression::AsExpression<diesel::sql_types::Nullable<ST>>>::as_expression(
            value_ref,
        );
    let value_ref_ref = &value_ref;
    let _ = <&&E as diesel::expression::AsExpression<ST>>::as_expression(value_ref_ref);
    let _ =
        <&&E as diesel::expression::AsExpression<diesel::sql_types::Nullable<ST>>>::as_expression(
            value_ref_ref,
        );
}

#[cfg(feature = "backend")]
pub(crate) fn assert_db_enum_queryable<E, ST>(value: E)
where
    E: diesel::Queryable<ST, diesel::pg::Pg, Row = E> + Copy,
{
    let _ = <E as diesel::Queryable<ST, diesel::pg::Pg>>::build(value)
        .expect("Failed to build DB enum via Queryable");
}

#[cfg(feature = "backend")]
pub(crate) fn assert_db_enum_roundtrip<E, ST>(pool: &PgPool, literal: &str, expected: E)
where
    E: diesel::deserialize::FromSqlRow<ST, diesel::pg::Pg>
        + diesel::serialize::ToSql<ST, diesel::pg::Pg>
        + diesel::serialize::ToSql<diesel::sql_types::Nullable<ST>, diesel::pg::Pg>
        + diesel::expression::AsExpression<ST>
        + diesel::expression::AsExpression<diesel::sql_types::Nullable<ST>>
        + diesel::Queryable<ST, diesel::pg::Pg, Row = E>
        + Copy
        + PartialEq
        + std::fmt::Debug
        + 'static,
    for<'a> &'a E: diesel::expression::AsExpression<ST>
        + diesel::expression::AsExpression<diesel::sql_types::Nullable<ST>>,
    for<'a> &'a &'a E: diesel::expression::AsExpression<ST>
        + diesel::expression::AsExpression<diesel::sql_types::Nullable<ST>>,
    ST: diesel::sql_types::SingleValue
        + diesel::sql_types::SqlType
        + diesel::expression::TypedExpressionType,
    diesel::pg::Pg: diesel::sql_types::HasSqlType<ST>,
{
    use diesel::dsl::sql;
    use diesel::prelude::*;

    assert_db_enum_as_expression::<E, ST>(expected);
    assert_db_enum_queryable::<E, ST>(expected);
    assert_db_enum_to_sql::<E, ST>(pool, &expected);

    let mut connection = pool.get().expect("Failed to get DB connection");
    let fetched: E = diesel::select(sql::<ST>(literal))
        .get_result(&mut connection)
        .expect("Failed to roundtrip DB enum");

    assert_eq!(fetched, expected);
}

mod schema_rebuild {
    use diesel::connection::SimpleConnection;
    use diesel::pg::PgConnection;
    use diesel::sql_types::BigInt;
    use diesel::{Connection, QueryableByName, RunQueryDsl};

    use crate::model::tests::db::{
        create_publisher, db_pool, rebuild_schema, setup_test_db, test_db_url,
    };

    #[derive(QueryableByName)]
    struct ColumnNumbers {
        #[diesel(sql_type = BigInt)]
        highest: i64,
        #[diesel(sql_type = BigInt)]
        live: i64,
    }

    fn institution_column_numbers(connection: &mut PgConnection) -> (i64, i64) {
        let numbers = diesel::sql_query(
            "SELECT max(attnum)::bigint AS highest, \
                    count(*) FILTER (WHERE NOT attisdropped)::bigint AS live \
             FROM pg_catalog.pg_attribute \
             WHERE attrelid = 'public.institution'::regclass AND attnum > 0",
        )
        .get_result::<ColumnNumbers>(connection)
        .expect("Failed to read institution's column numbers");
        (numbers.highest, numbers.live)
    }

    #[test]
    fn the_schema_rebuild_recreates_the_tables_over_existing_rows_and_a_fresh_pool_works() {
        let (_guard, pool) = setup_test_db();
        create_publisher(pool.as_ref());
        let mut connection = PgConnection::establish(&test_db_url())
            .expect("Failed to connect to the test database");
        connection
            .batch_execute(
                "ALTER TABLE institution ADD COLUMN schema_rebuild_probe integer; \
                 ALTER TABLE institution DROP COLUMN schema_rebuild_probe;",
            )
            .expect("Failed to use up a column number on institution");
        let (highest, live) = institution_column_numbers(&mut connection);
        assert!(highest > live, "a dropped column keeps its number");

        rebuild_schema(&mut connection);

        let (highest, live) = institution_column_numbers(&mut connection);
        assert_eq!(highest, live, "the rebuilt table has no dropped column");
        drop(connection);
        let pool = db_pool();
        create_publisher(pool.as_ref());
    }
}

mod publisher_ids {
    use crate::model::tests::db::{create_imprint, create_publisher, create_work, setup_test_db};
    use crate::model::work_relation::{NewWorkRelation, RelationType, WorkRelation};
    use crate::model::{Crud, PublisherId, PublisherIds};

    #[test]
    fn publisher_id_zitadel_id_resolves_from_related_publisher() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);

        let zitadel_id = work
            .zitadel_id(pool.as_ref())
            .expect("Failed to resolve publisher zitadel id");
        assert_eq!(zitadel_id, publisher.zitadel_id.clone().unwrap());
    }

    #[test]
    fn publisher_ids_zitadel_ids_returns_sorted_unique_ids() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let other_publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let other_imprint = create_imprint(pool.as_ref(), &other_publisher);
        let relator = create_work(pool.as_ref(), &imprint);
        let related = create_work(pool.as_ref(), &other_imprint);

        let new_relation = NewWorkRelation {
            relator_work_id: relator.work_id,
            related_work_id: related.work_id,
            relation_type: RelationType::HasPart,
            relation_ordinal: 1,
        };
        let relation =
            WorkRelation::create(pool.as_ref(), &new_relation).expect("Failed to create relation");

        let mut expected = vec![
            publisher.zitadel_id.clone().unwrap(),
            other_publisher.zitadel_id.clone().unwrap(),
        ];
        expected.sort();

        let ids = relation
            .zitadel_ids(pool.as_ref())
            .expect("Failed to resolve publisher zitadel ids");
        assert_eq!(ids, expected);
    }
}

#[cfg(feature = "backend")]
mod db_errors {
    use crate::model::publisher::Publisher;
    use crate::model::tests::db::failing_pool;
    use crate::model::Crud;
    use crate::model::Uuid;

    #[test]
    fn failing_pool_returns_error() {
        let pool = failing_pool();
        let result = Publisher::from_id(&pool, &Uuid::new_v4());
        assert!(result.is_err());
    }
}

#[test]
fn test_doi_default() {
    let doi: Doi = Default::default();
    assert_eq!(doi, Doi("".to_string()));
}

#[test]
fn test_isbn_default() {
    let isbn: Isbn = Default::default();
    assert_eq!(isbn, Isbn("".to_string()));
}

#[test]
fn test_orcid_default() {
    let orcid: Orcid = Default::default();
    assert_eq!(orcid, Orcid("".to_string()));
}

#[test]
fn test_ror_default() {
    let ror: Ror = Default::default();
    assert_eq!(ror, Ror("".to_string()));
}

#[test]
fn test_timestamp_default() {
    let stamp: Timestamp = Default::default();
    assert_eq!(
        stamp,
        Timestamp(TimeZone::timestamp_opt(&Utc, 0, 0).unwrap())
    );
}

#[test]
fn test_doi_display() {
    let doi = Doi("https://doi.org/10.12345/Test-Suffix.01".to_string());
    assert_eq!(format!("{doi}"), "10.12345/Test-Suffix.01");
}

#[test]
fn test_isbn_display() {
    let isbn = Isbn("978-3-16-148410-0".to_string());
    assert_eq!(format!("{isbn}"), "978-3-16-148410-0");
}

#[test]
fn test_orcid_display() {
    let orcid = Orcid("https://orcid.org/0000-0002-1234-5678".to_string());
    assert_eq!(format!("{orcid}"), "0000-0002-1234-5678");
}

#[test]
fn test_ror_display() {
    let ror = Ror("https://ror.org/0abcdef12".to_string());
    assert_eq!(format!("{ror}"), "0abcdef12");
}

#[test]
fn test_timestamp_display() {
    let stamp: Timestamp = Default::default();
    assert_eq!(format!("{stamp}"), "1970-01-01 00:00:00");
}

#[test]
fn test_doi_fromstr() {
    let standardised = Doi("https://doi.org/10.12345/Test-Suffix.01".to_string());
    assert_eq!(
        Doi::from_str("https://doi.org/10.12345/Test-Suffix.01").unwrap(),
        standardised
    );
    assert_eq!(
        Doi::from_str("http://doi.org/10.12345/Test-Suffix.01").unwrap(),
        standardised
    );
    assert_eq!(
        Doi::from_str("doi.org/10.12345/Test-Suffix.01").unwrap(),
        standardised
    );
    assert_eq!(
        Doi::from_str("10.12345/Test-Suffix.01").unwrap(),
        standardised
    );
    assert_eq!(
        Doi::from_str("HTTPS://DOI.ORG/10.12345/Test-Suffix.01").unwrap(),
        standardised
    );
    assert_eq!(
        Doi::from_str("Https://DOI.org/10.12345/Test-Suffix.01").unwrap(),
        standardised
    );
    assert_eq!(
        Doi::from_str("https://www.doi.org/10.12345/Test-Suffix.01").unwrap(),
        standardised
    );
    assert_eq!(
        Doi::from_str("http://www.doi.org/10.12345/Test-Suffix.01").unwrap(),
        standardised
    );
    assert_eq!(
        Doi::from_str("www.doi.org/10.12345/Test-Suffix.01").unwrap(),
        standardised
    );
    assert_eq!(
        Doi::from_str("https://dx.doi.org/10.12345/Test-Suffix.01").unwrap(),
        standardised
    );
    assert_eq!(
        Doi::from_str("http://dx.doi.org/10.12345/Test-Suffix.01").unwrap(),
        standardised
    );
    assert_eq!(
        Doi::from_str("dx.doi.org/10.12345/Test-Suffix.01").unwrap(),
        standardised
    );
    assert_eq!(
        Doi::from_str("https://www.dx.doi.org/10.12345/Test-Suffix.01").unwrap(),
        standardised
    );
    assert_eq!(
        Doi::from_str("http://www.dx.doi.org/10.12345/Test-Suffix.01").unwrap(),
        standardised
    );
    assert_eq!(
        Doi::from_str("www.dx.doi.org/10.12345/Test-Suffix.01").unwrap(),
        standardised
    );
    assert!(Doi::from_str("htts://doi.org/10.12345/Test-Suffix.01").is_err());
    assert!(Doi::from_str("https://10.12345/Test-Suffix.01").is_err());
    assert!(Doi::from_str("https://test.org/10.12345/Test-Suffix.01").is_err());
    assert!(Doi::from_str("http://test.org/10.12345/Test-Suffix.01").is_err());
    assert!(Doi::from_str("test.org/10.12345/Test-Suffix.01").is_err());
    assert!(Doi::from_str("//doi.org/10.12345/Test-Suffix.01").is_err());
    assert!(Doi::from_str("https://doi-org/10.12345/Test-Suffix.01").is_err());
    assert!(Doi::from_str("10.https://doi.org/12345/Test-Suffix.01").is_err());
    assert!(Doi::from_str("http://dx.doi.org/10.2990/1471-5457(2005)24[2:tmpwac]2.0.co;2").is_ok());
    assert!(Doi::from_str(
        "https://doi.org/10.1002/(SICI)1098-2736(199908)36:6<637::AID-TEA4>3.0.CO;2-9"
    )
    .is_ok());
    assert!(Doi::from_str(
        "https://doi.org/10.1002/(sici)1096-8644(1996)23+<91::aid-ajpa4>3.0.co;2-c"
    )
    .is_ok());
}

#[test]
fn doi_fromstr_rejects_empty_input() {
    assert!(matches!(Doi::from_str(""), Err(ThothError::DoiEmptyError)));
}

#[test]
fn doi_fromstr_rejects_invalid_input() {
    let result = Doi::from_str("not-a-doi");
    assert!(matches!(result, Err(ThothError::DoiParseError(_))));
}

#[test]
fn test_isbn_fromstr() {
    // Note the `isbn2` crate contains tests of valid/invalid ISBN values -
    // this focuses on testing that a valid ISBN in any format is standardised
    let standardised = Isbn("978-3-16-148410-0".to_string());
    assert_eq!(Isbn::from_str("978-3-16-148410-0").unwrap(), standardised);
    assert_eq!(Isbn::from_str("9783161484100").unwrap(), standardised);
    assert_eq!(Isbn::from_str("978 3 16 148410 0").unwrap(), standardised);
    assert_eq!(Isbn::from_str("978 3 16-148410-0").unwrap(), standardised);
    assert_eq!(Isbn::from_str("9-7-831614-8-4-100").unwrap(), standardised);
    assert_eq!(
        Isbn::from_str("   97831    614 84  100    ").unwrap(),
        standardised
    );
    assert_eq!(
        Isbn::from_str("---97--831614----8-4100--").unwrap(),
        standardised
    );
    assert!(Isbn::from_str("978-3-16-148410-1").is_err());
    assert!(Isbn::from_str("1234567890123").is_err());
    assert!(Isbn::from_str("0-684-84328-5").is_err());
    assert!(Isbn::from_str("abcdef").is_err());
}

#[test]
fn isbn_fromstr_rejects_empty_input() {
    assert!(matches!(
        Isbn::from_str(""),
        Err(ThothError::IsbnEmptyError)
    ));
}

#[test]
fn isbn_fromstr_rejects_garbage_input() {
    let result = Isbn::from_str("not-an-isbn");
    assert!(matches!(result, Err(ThothError::IsbnParseError(_))));
}

#[test]
fn test_orcid_fromstr() {
    let standardised = Orcid("https://orcid.org/0000-0002-1234-5678".to_string());
    assert_eq!(
        Orcid::from_str("https://orcid.org/0000-0002-1234-5678").unwrap(),
        standardised
    );
    assert_eq!(
        Orcid::from_str("http://orcid.org/0000-0002-1234-5678").unwrap(),
        standardised
    );
    assert_eq!(
        Orcid::from_str("orcid.org/0000-0002-1234-5678").unwrap(),
        standardised
    );
    assert_eq!(
        Orcid::from_str("0000-0002-1234-5678").unwrap(),
        standardised
    );
    assert_eq!(
        Orcid::from_str("HTTPS://ORCID.ORG/0000-0002-1234-5678").unwrap(),
        standardised
    );
    assert_eq!(
        Orcid::from_str("Https://ORCiD.org/0000-0002-1234-5678").unwrap(),
        standardised
    );
    assert_eq!(
        Orcid::from_str("https://www.orcid.org/0000-0002-1234-5678").unwrap(),
        standardised
    );
    assert_eq!(
        Orcid::from_str("http://www.orcid.org/0000-0002-1234-5678").unwrap(),
        standardised
    );
    assert_eq!(
        Orcid::from_str("www.orcid.org/0000-0002-1234-5678").unwrap(),
        standardised
    );
    assert!(Orcid::from_str("htts://orcid.org/0000-0002-1234-5678").is_err());
    assert!(Orcid::from_str("https://0000-0002-1234-5678").is_err());
    assert!(Orcid::from_str("https://test.org/0000-0002-1234-5678").is_err());
    assert!(Orcid::from_str("http://test.org/0000-0002-1234-5678").is_err());
    assert!(Orcid::from_str("test.org/0000-0002-1234-5678").is_err());
    assert!(Orcid::from_str("//orcid.org/0000-0002-1234-5678").is_err());
    assert!(Orcid::from_str("https://orcid-org/0000-0002-1234-5678").is_err());
    assert!(Orcid::from_str("0000-0002-1234-5678https://orcid.org/").is_err());
    assert!(Orcid::from_str("0009-0002-1234-567X").is_ok());
}

#[test]
fn orcid_fromstr_rejects_empty_input() {
    assert!(matches!(
        Orcid::from_str(""),
        Err(ThothError::OrcidEmptyError)
    ));
}

#[test]
fn orcid_fromstr_rejects_invalid_input() {
    let result = Orcid::from_str("0000-0002-1234-567");
    assert!(matches!(result, Err(ThothError::OrcidParseError(_))));
}

#[test]
fn test_ror_fromstr() {
    let standardised = Ror("https://ror.org/0abcdef12".to_string());
    assert_eq!(
        Ror::from_str("https://ror.org/0abcdef12").unwrap(),
        standardised
    );
    assert_eq!(
        Ror::from_str("http://ror.org/0abcdef12").unwrap(),
        standardised
    );
    assert_eq!(Ror::from_str("ror.org/0abcdef12").unwrap(), standardised);
    assert_eq!(Ror::from_str("0abcdef12").unwrap(), standardised);
    assert_eq!(
        Ror::from_str("HTTPS://ROR.ORG/0abcdef12").unwrap(),
        standardised
    );
    assert_eq!(
        Ror::from_str("Https://Ror.org/0abcdef12").unwrap(),
        standardised
    );
    assert_eq!(
        Ror::from_str("https://www.ror.org/0abcdef12").unwrap(),
        standardised
    );
    // Testing shows that while leading http://ror and https://www.ror
    // resolve successfully, leading www.ror and http://www.ror do not.
    assert!(Ror::from_str("http://www.ror.org/0abcdef12").is_err());
    assert!(Ror::from_str("www.ror.org/0abcdef12").is_err());
    assert!(Ror::from_str("htts://ror.org/0abcdef12").is_err());
    assert!(Ror::from_str("https://0abcdef12").is_err());
    assert!(Ror::from_str("https://test.org/0abcdef12").is_err());
    assert!(Ror::from_str("http://test.org/0abcdef12").is_err());
    assert!(Ror::from_str("test.org/0abcdef12").is_err());
    assert!(Ror::from_str("//ror.org/0abcdef12").is_err());
    assert!(Ror::from_str("https://ror-org/0abcdef12").is_err());
    assert!(Ror::from_str("0abcdef12https://ror.org/").is_err());
}

#[test]
fn ror_fromstr_rejects_empty_input() {
    assert!(matches!(Ror::from_str(""), Err(ThothError::RorEmptyError)));
}

#[test]
fn ror_fromstr_rejects_invalid_input() {
    let result = Ror::from_str("not-a-ror");
    assert!(matches!(result, Err(ThothError::RorParseError(_))));
}

#[test]
fn test_isbn_to_hyphenless_string() {
    let hyphenless_isbn = Isbn("978-3-16-148410-0".to_string()).to_hyphenless_string();
    assert_eq!(hyphenless_isbn, "9783161484100");
}

#[test]
fn test_orcid_to_hyphenless_string() {
    let hyphenless_orcid =
        Orcid("https://orcid.org/0000-0002-1234-5678".to_string()).to_hyphenless_string();
    assert_eq!(hyphenless_orcid, "0000000212345678");
}

#[test]
fn test_doi_with_domain() {
    let doi = "https://doi.org/10.12345/Test-Suffix.01";
    assert_eq!(Doi(doi.to_string()).with_domain().to_string(), doi);
}

#[test]
fn test_orcid_with_domain() {
    let orcid = "https://orcid.org/0000-0002-1234-5678";
    assert_eq!(Orcid(orcid.to_string()).with_domain().to_string(), orcid);
}

#[test]
fn test_ror_with_domain() {
    let ror = "https://ror.org/0abcdef12";
    assert_eq!(Ror(ror.to_string()).with_domain().to_string(), ror);
}

#[test]
fn test_timestamp_parse_from_rfc3339_valid() {
    let input = "1999-12-31T23:59:00Z";
    let timestamp = Timestamp::parse_from_rfc3339(input);
    assert!(timestamp.is_ok());

    let expected = Timestamp(Utc.with_ymd_and_hms(1999, 12, 31, 23, 59, 0).unwrap());
    assert_eq!(timestamp.unwrap(), expected);
}

#[test]
fn test_timestamp_parse_from_rfc3339_invalid_format() {
    let input = "1999-12-31 23:59:00"; // Missing 'T' and 'Z'
    let timestamp = Timestamp::parse_from_rfc3339(input);
    assert!(timestamp.is_err());
}

#[test]
fn test_timestamp_parse_from_rfc3339_invalid_date() {
    let input = "1999-02-30T23:59:00Z"; // Invalid date
    let timestamp = Timestamp::parse_from_rfc3339(input);
    assert!(timestamp.is_err());
}

#[test]
fn test_timestamp_to_rfc3339() {
    let timestamp = Timestamp(Utc.with_ymd_and_hms(1999, 12, 31, 23, 59, 0).unwrap());
    assert_eq!(timestamp.to_rfc3339(), "1999-12-31T23:59:00+00:00");
}

#[test]
fn test_timestamp_round_trip_rfc3339_conversion() {
    let original_string = "2023-11-13T12:34:56Z";
    let timestamp = Timestamp::parse_from_rfc3339(original_string).unwrap();
    let converted_string = timestamp.to_rfc3339();

    let round_trip_timestamp = Timestamp::parse_from_rfc3339(&converted_string).unwrap();
    assert_eq!(timestamp, round_trip_timestamp);
}
