#![recursion_limit = "512"]

mod service;

use std::{io, time::Duration};

use actix_cors::Cors;
use actix_web::{middleware::Logger, web, App, HttpRequest, HttpResponse, HttpServer};
use async_trait::async_trait;
use oai_pmh::{
    core::{
        DatestampWindow, IdentifyData, InternalErrorClass, MetadataPrefix, OaiProvider,
        ProtocolError as CoreProtocolError, ProviderError, RecordHeader, SetRecord,
        DELETED_RECORD_TRANSIENT,
    },
    transport::actix as oai_actix,
};
use quick_xml::escape::escape;
use service::{
    OaiService, ADMIN_EMAIL, EMPTY_REPOSITORY_DATESTAMP, RECORD_PREFIX, REPOSITORY_NAME, SAMPLE_ID,
};
use thoth_client::{Work, WorkStatus};
use thoth_errors::ThothError;
use uuid::Uuid;

const LOG_FORMAT: &str = r#"%{r}a %a "%r" %s %b "%{Referer}i" "%{User-Agent}i" %T"#;
const XSL_STYLESHEET: &str = include_str!("../assets/oai2.xsl");
const METADATA_RIGHTS_STATEMENT: &str = "Metadata is licensed under the terms of Creative Commons CC0 1.0 Universal: https://creativecommons.org/publicdomain/zero/1.0/.";
const METADATA_RIGHTS_URI: &str = "https://creativecommons.org/publicdomain/zero/1.0/";
#[cfg(test)]
const DEFAULT_RETRY_AFTER_SECONDS: u64 = 30;

#[derive(Clone)]
struct AppState {
    service: OaiService,
    retry_after_seconds: u64,
}

async fn stylesheet() -> HttpResponse {
    HttpResponse::Ok()
        .content_type("text/xsl; charset=utf-8")
        .body(XSL_STYLESHEET)
}

async fn oai_get(request: HttpRequest, state: web::Data<AppState>) -> HttpResponse {
    let state = web::Data::new(oai_actix::AppState {
        provider: state.service.clone(),
        retry_after_seconds: state.retry_after_seconds,
    });
    oai_actix::oai_get(request, state).await
}

async fn oai_post(
    request: HttpRequest,
    body: web::Bytes,
    state: web::Data<AppState>,
) -> HttpResponse {
    let state = web::Data::new(oai_actix::AppState {
        provider: state.service.clone(),
        retry_after_seconds: state.retry_after_seconds,
    });
    oai_actix::oai_post(request, body, state).await
}

fn is_transient_upstream_error(error: &ThothError) -> bool {
    let message = match error {
        ThothError::RequestError(message) | ThothError::GraphqlError(message) => {
            message.to_ascii_lowercase()
        }
        _ => return false,
    };

    let has_transient_status = [500, 502, 503, 504, 429].iter().any(|status| {
        message.contains(&format!("graphql {status}"))
            || message.contains(&format!("export {status}"))
    });
    let has_network_failure = [
        "timed out",
        "timeout",
        "connection refused",
        "connection reset",
        "error sending request",
        "temporary failure",
        "dns error",
        "failed to lookup address",
    ]
    .iter()
    .any(|needle| message.contains(needle));

    has_transient_status || has_network_failure
}

fn parse_identifier_for_lookup_core(identifier: &str) -> Result<Uuid, CoreProtocolError> {
    OaiService::parse_oai_identifier(identifier).map_err(|_| CoreProtocolError {
        code: "idDoesNotExist",
        message: "The requested identifier does not exist".to_string(),
    })
}

fn map_get_record_provider_error(
    metadata_prefix: MetadataPrefix,
    error: ThothError,
) -> ProviderError<ThothError> {
    match error {
        ThothError::EntityNotFound => ProviderError::Protocol(CoreProtocolError {
            code: "idDoesNotExist",
            message: "The requested identifier does not exist".to_string(),
        }),
        ThothError::IncompleteMetadataRecord(_, _)
        | ThothError::InvalidMetadataSpecification(_) => {
            ProviderError::Protocol(CoreProtocolError {
                code: "cannotDisseminateFormat",
                message: format!(
                    "Record cannot be disseminated as {}",
                    metadata_prefix.as_str()
                ),
            })
        }
        other => ProviderError::Internal(other),
    }
}

fn map_export_metadata_provider_error(
    metadata_prefix: MetadataPrefix,
    error: ThothError,
) -> ProviderError<ThothError> {
    match error {
        ThothError::RequestError(_) if is_transient_upstream_error(&error) => {
            ProviderError::Internal(error)
        }
        _ => ProviderError::Protocol(CoreProtocolError {
            code: "cannotDisseminateFormat",
            message: format!(
                "Record cannot be disseminated as {}",
                metadata_prefix.as_str()
            ),
        }),
    }
}

fn map_list_source_provider_error(error: ThothError) -> ProviderError<ThothError> {
    match error {
        ThothError::EntityNotFound => ProviderError::Protocol(CoreProtocolError {
            code: "noRecordsMatch",
            message: "The request matched no records".to_string(),
        }),
        other => ProviderError::Internal(other),
    }
}

fn header_from_work(work: &Work) -> RecordHeader {
    let set_spec = OaiService::set_spec(&work.imprint.publisher.publisher_name);
    RecordHeader {
        identifier: OaiService::oai_identifier(work.work_id),
        datestamp: OaiService::timestamp_xml(work.updated_at_with_relations),
        set_spec,
        about_xml: Vec::new(),
        // A withdrawn work is announced as a deleted record.
        deleted: matches!(work.work_status, WorkStatus::WITHDRAWN),
    }
}

#[async_trait]
impl OaiProvider for OaiService {
    type Error = ThothError;
    type ListEntry = Work;

    fn repository_url(&self) -> String {
        self.repository_url()
    }

    async fn identify(&self) -> Result<IdentifyData, ProviderError<Self::Error>> {
        // A repository that exposes no record yet still identifies itself.
        let datestamp = |timestamp: Option<thoth_api::model::Timestamp>| {
            timestamp.map_or_else(
                || EMPTY_REPOSITORY_DATESTAMP.to_string(),
                OaiService::timestamp_xml,
            )
        };
        let earliest = datestamp(self.earliest().await.map_err(ProviderError::Internal)?);
        let latest = datestamp(self.latest().await.map_err(ProviderError::Internal)?);
        Ok(IdentifyData {
            repository_name: REPOSITORY_NAME.to_string(),
            base_url: self.repository_url(),
            admin_email: ADMIN_EMAIL.to_string(),
            earliest_datestamp: earliest,
            // Withdrawn works are announced as deleted records. The
            // repository keeps no memory of a work that was removed from
            // Thoth altogether, or whose publisher is no longer exposed, so
            // it cannot promise `persistent`.
            deleted_record: DELETED_RECORD_TRANSIENT.to_string(),
            granularity: "YYYY-MM-DDThh:mm:ssZ".to_string(),
            compressions: vec!["gzip".to_string()],
            identifier_scheme: "oai".to_string(),
            repository_identifier: "thoth.pub".to_string(),
            identifier_delimiter: ":".to_string(),
            sample_identifier: format!("{RECORD_PREFIX}:{SAMPLE_ID}"),
            descriptions: vec![format!(
                "<thoth:repository xmlns:thoth=\"https://thoth.pub/oai/\"><thoth:latestDatestamp>{}</thoth:latestDatestamp><thoth:rightsStatement>{}</thoth:rightsStatement><thoth:rightsUri>{}</thoth:rightsUri></thoth:repository>",
                escape(latest),
                escape(METADATA_RIGHTS_STATEMENT),
                escape(METADATA_RIGHTS_URI),
            )],
        })
    }

    async fn list_metadata_formats(
        &self,
        identifier: Option<&str>,
    ) -> Result<Vec<MetadataPrefix>, ProviderError<Self::Error>> {
        let mut prefixes = vec![
            MetadataPrefix::OaiDc,
            MetadataPrefix::OaiOpenaire,
            MetadataPrefix::MarcXml,
        ];
        if let Some(identifier) = identifier {
            let work_id = parse_identifier_for_lookup_core(identifier)?;
            let work = self
                .get_record(work_id)
                .await
                .map_err(|error| map_get_record_provider_error(MetadataPrefix::OaiDc, error))?;
            // A deleted record has no metadata to check: it is reported for
            // every format, as the list verbs do.
            if work.deleted {
                return Ok(prefixes);
            }
            prefixes.clear();
            for prefix in [
                MetadataPrefix::OaiDc,
                MetadataPrefix::OaiOpenaire,
                MetadataPrefix::MarcXml,
            ] {
                match self
                    .has_metadata_dissemination(work_id, work.datestamp, prefix)
                    .await
                {
                    Ok(true) => prefixes.push(prefix),
                    Ok(false) => {}
                    Err(error) if is_transient_upstream_error(&error) => {
                        return Err(ProviderError::Internal(error));
                    }
                    Err(_) => {}
                }
            }
        }
        Ok(prefixes)
    }

    async fn list_sets(&self) -> Result<Vec<SetRecord>, ProviderError<Self::Error>> {
        let sets = OaiService::list_sets(self)
            .await
            .map_err(ProviderError::Internal)?;
        // An empty `ListSets` element is not schema-valid; the protocol's
        // answer for a repository with no set is `noSetHierarchy`.
        if sets.is_empty() {
            return Err(ProviderError::Protocol(CoreProtocolError {
                code: "noSetHierarchy",
                message: "This repository exposes no sets".to_string(),
            }));
        }
        Ok(sets
            .into_iter()
            .map(|set| SetRecord {
                spec: set.spec,
                name: set.name,
                description_xml: None,
            })
            .collect())
    }

    async fn get_record_header(
        &self,
        identifier: &str,
        metadata_prefix: MetadataPrefix,
    ) -> Result<RecordHeader, ProviderError<Self::Error>> {
        let work_id = parse_identifier_for_lookup_core(identifier)?;
        let work = self
            .get_record(work_id)
            .await
            .map_err(|error| map_get_record_provider_error(metadata_prefix, error))?;
        Ok(RecordHeader {
            identifier: OaiService::oai_identifier(work_id),
            datestamp: OaiService::timestamp_xml(work.datestamp),
            set_spec: work.set_spec,
            about_xml: Vec::new(),
            deleted: work.deleted,
        })
    }

    async fn get_record_metadata(
        &self,
        identifier: &str,
        metadata_prefix: MetadataPrefix,
    ) -> Result<String, ProviderError<Self::Error>> {
        let work_id = parse_identifier_for_lookup_core(identifier)?;
        OaiService::get_record_metadata(self, work_id, metadata_prefix)
            .await
            .map_err(|error| match error {
                ThothError::EntityNotFound => map_get_record_provider_error(metadata_prefix, error),
                error => map_export_metadata_provider_error(metadata_prefix, error),
            })
    }

    async fn list_source_count(
        &self,
        metadata_prefix: MetadataPrefix,
        set: Option<&str>,
        // Only asked for `completeListSize`, which this repository omits
        // for `marcxml` and whenever a datestamp window is given.
        _window: Option<&DatestampWindow>,
    ) -> Result<i64, ProviderError<Self::Error>> {
        self.list_source_count(metadata_prefix, set)
            .await
            .map_err(map_list_source_provider_error)
    }

    async fn list_source_batch(
        &self,
        metadata_prefix: MetadataPrefix,
        set: Option<&str>,
        window: Option<&DatestampWindow>,
        after: Option<&str>,
        limit: i64,
    ) -> Result<Vec<Self::ListEntry>, ProviderError<Self::Error>> {
        let after = after
            .map(|after| {
                OaiService::parse_work_cursor(after).ok_or_else(|| {
                    ProviderError::Protocol(CoreProtocolError {
                        code: "badResumptionToken",
                        message: "Invalid resumptionToken".to_string(),
                    })
                })
            })
            .transpose()?;
        self.list_source_batch(metadata_prefix, set, window, after, limit)
            .await
            .map_err(map_list_source_provider_error)
    }

    fn list_entry_cursor(&self, entry: &Self::ListEntry) -> String {
        OaiService::work_cursor(entry)
    }

    fn list_entry_header(&self, entry: &Self::ListEntry) -> RecordHeader {
        header_from_work(entry)
    }

    async fn list_entry_disseminatable(
        &self,
        entry: &Self::ListEntry,
        metadata_prefix: MetadataPrefix,
    ) -> Result<bool, ProviderError<Self::Error>> {
        self.has_metadata_dissemination(
            entry.work_id,
            entry.updated_at_with_relations,
            metadata_prefix,
        )
        .await
        .map_err(ProviderError::Internal)
    }

    fn include_complete_list_size(
        &self,
        metadata_prefix: MetadataPrefix,
        date_filter_active: bool,
    ) -> bool {
        metadata_prefix != MetadataPrefix::MarcXml && !date_filter_active
    }

    fn classify_internal_error(&self, error: &Self::Error) -> InternalErrorClass {
        if is_transient_upstream_error(error) {
            InternalErrorClass::Transient
        } else {
            InternalErrorClass::Fatal
        }
    }
}

async fn not_found() -> HttpResponse {
    HttpResponse::NotFound()
        .content_type("text/html; charset=utf-8")
        .body(
            r##"<!DOCTYPE html>
<html>
<head>
  <title>404 - Page Not Found</title>
  <link rel="shortcut icon" href="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/favicon.ico" />
  <link rel="apple-touch-icon" sizes="57x57" href="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/apple-icon-57x57.png">
  <link rel="apple-touch-icon" sizes="60x60" href="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/apple-icon-60x60.png">
  <link rel="apple-touch-icon" sizes="72x72" href="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/apple-icon-72x72.png">
  <link rel="apple-touch-icon" sizes="76x76" href="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/apple-icon-76x76.png">
  <link rel="apple-touch-icon" sizes="114x114" href="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/apple-icon-114x114.png">
  <link rel="apple-touch-icon" sizes="120x120" href="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/apple-icon-120x120.png">
  <link rel="apple-touch-icon" sizes="144x144" href="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/apple-icon-144x144.png">
  <link rel="apple-touch-icon" sizes="152x152" href="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/apple-icon-152x152.png">
  <link rel="apple-touch-icon" sizes="180x180" href="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/apple-icon-180x180.png">
  <link rel="icon" type="image/png" sizes="192x192" href="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/android-icon-192x192.png">
  <link rel="icon" type="image/png" sizes="32x32" href="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/favicon-32x32.png">
  <link rel="icon" type="image/png" sizes="96x96" href="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/favicon-96x96.png">
  <link rel="icon" type="image/png" sizes="16x16" href="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/favicon-16x16.png">
  <link rel="manifest" href="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/manifest.json">
  <meta name="msapplication-TileColor" content="#FFDD57">
  <meta name="msapplication-TileImage" content="https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/ms-icon-144x144.png">
  <meta name="theme-color" content="#FFDD57">
  <style>
    body { font-family: Arial, sans-serif; margin: 40px; text-align: center; }
    h1 { color: #666; }
  </style>
</head>
<body>
  <h1>404 - Page Not Found</h1>
  <p>The requested page was not found.</p>
  <p><a href="/">OAI-PMH Interface</a></p>
</body>
</html>"##,
        )
}

#[actix_web::main]
#[allow(clippy::too_many_arguments)]
pub async fn start_server(
    host: String,
    port: String,
    threads: usize,
    keep_alive: u64,
    public_url: String,
    gql_endpoint: String,
    export_url: String,
    retry_after_seconds: u64,
) -> io::Result<()> {
    env_logger::init_from_env(env_logger::Env::new().default_filter_or("info"));
    let state = AppState {
        service: OaiService::new(public_url, gql_endpoint, export_url),
        retry_after_seconds,
    };

    HttpServer::new(move || {
        App::new()
            .wrap(Logger::new(LOG_FORMAT))
            .wrap(Cors::default().allowed_methods(vec!["GET", "POST", "OPTIONS"]))
            .app_data(web::Data::new(state.clone()))
            .service(
                web::resource("/")
                    .route(web::get().to(oai_get))
                    .route(web::post().to(oai_post)),
            )
            .service(web::resource("/oai2.xsl").route(web::get().to(stylesheet)))
            .default_service(web::route().to(not_found))
    })
    .workers(threads)
    .keep_alive(Duration::from_secs(keep_alive))
    .bind(format!("{host}:{port}"))?
    .run()
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::PAGE_LIMIT;
    use actix_web::{dev::ServerHandle, http::header, test, App, HttpResponse, HttpServer};
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    use chrono::{Duration, NaiveDate};
    use flate2::read::GzDecoder;
    use oai_pmh::core::{
        decode_resumption_token, encode_resumption_token, DatestampGranularity, ResumptionToken,
    };
    use serde_json::{json, Value};
    use std::{collections::HashSet, io::Read, net::TcpListener};

    const PUBLISHER_ID: &str = "00000000-0000-0000-1111-000000000001";
    const PUBLISHER_NAME: &str = "Open Access Press";

    #[derive(Clone)]
    struct MockGraphqlState {
        works: Vec<Value>,
        /// The publishers the API reports as exposed over OAI-PMH.
        publishers: Vec<Value>,
        /// Every publisher, exposed or not: resolves a work's publisher.
        directory: Vec<Value>,
        /// The variables of every list and count query received.
        list_requests: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
        /// Works edited while the mock runs: work ID to its new update time.
        updated_overrides:
            std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>,
        /// An API that does not apply `licenseIsOpen: true`: it returns
        /// works whatever their licence.
        api_ignores_licence_filter: bool,
        /// Every works, books and count operation received, with whether
        /// its query asked for `licenseIsOpen: true`.
        licence_filter_asked: std::sync::Arc<std::sync::Mutex<Vec<(String, bool)>>>,
    }

    #[derive(Clone, Default)]
    struct MockExportState {
        failing_work_ids: HashSet<Uuid>,
        non_disseminatable_work_ids: HashSet<Uuid>,
        marc_non_disseminatable_work_ids: HashSet<Uuid>,
        malformed_work_ids: HashSet<Uuid>,
    }

    struct RunningMockServer {
        base_url: String,
        handle: ServerHandle,
    }

    impl RunningMockServer {
        async fn stop(self) {
            self.handle.stop(true).await;
        }
    }

    async fn spawn_graphql_server(state: MockGraphqlState) -> RunningMockServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind graphql mock server");
        let address = listener.local_addr().expect("graphql local address");
        let state = web::Data::new(state);

        let server = HttpServer::new(move || {
            App::new()
                .app_data(state.clone())
                .route("/graphql", web::post().to(graphql_mock_handler))
        })
        .listen(listener)
        .expect("listen graphql mock server")
        .run();
        let handle = server.handle();
        actix_web::rt::spawn(server);

        RunningMockServer {
            base_url: format!("http://{address}"),
            handle,
        }
    }

    async fn spawn_graphql_error_server(status: actix_web::http::StatusCode) -> RunningMockServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind graphql error server");
        let address = listener.local_addr().expect("graphql error local address");

        let server = HttpServer::new(move || {
            App::new().route(
                "/graphql",
                web::post().to(move || async move {
                    HttpResponse::build(status)
                        .content_type("application/json; charset=utf-8")
                        .body(r#"{"errors":[{"message":"upstream failure"}]}"#)
                }),
            )
        })
        .listen(listener)
        .expect("listen graphql error server")
        .run();
        let handle = server.handle();
        actix_web::rt::spawn(server);

        RunningMockServer {
            base_url: format!("http://{address}"),
            handle,
        }
    }

    async fn spawn_export_server(state: MockExportState) -> RunningMockServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind export mock server");
        let address = listener.local_addr().expect("export local address");
        let state = web::Data::new(state);

        let server = HttpServer::new(move || {
            App::new().app_data(state.clone()).route(
                "/specifications/{specification_id}/work/{work_id}",
                web::get().to(export_mock_handler),
            )
        })
        .listen(listener)
        .expect("listen export mock server")
        .run();
        let handle = server.handle();
        actix_web::rt::spawn(server);

        RunningMockServer {
            base_url: format!("http://{address}"),
            handle,
        }
    }

    async fn graphql_mock_handler(
        state: web::Data<MockGraphqlState>,
        payload: web::Json<Value>,
    ) -> HttpResponse {
        let payload = payload.into_inner();
        let variables = payload
            .get("variables")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let operation_name = request_operation_name(&payload);
        // The client sends the whole query document with every request, so
        // only the text of the operation that was named counts.
        let asks_open_licence = operation_name.as_deref().is_some_and(|name| {
            let document = payload.get("query").and_then(Value::as_str).unwrap_or("");
            operation_text(document, name).contains("licenseIsOpen: true")
        });
        if let Some(operation) = operation_name.as_deref().filter(|name| {
            name.starts_with("Oai")
                && (name.contains("Work") || name.contains("Book"))
                && *name != "OaiWorkScopeQuery"
        }) {
            state
                .licence_filter_asked
                .lock()
                .expect("licence filter log")
                .push((operation.to_string(), asks_open_licence));
        }
        let mut variables = variables;
        variables["__licenseIsOpen"] =
            json!(asks_open_licence && !state.api_ignores_licence_filter);

        let response = match operation_name.as_deref() {
            Some("OaiLatestWorksUpdatedQuery") => {
                let works = filter_works_by_publishers(&state, &variables);
                let newest: Vec<Value> = works
                    .first()
                    .map(|work| json!({ "updatedAtWithRelations": work["updatedAtWithRelations"] }))
                    .into_iter()
                    .collect();
                json!({ "data": { "works": newest } })
            }
            Some("OaiEarliestWorksUpdatedQuery") => {
                let works = filter_works_by_publishers(&state, &variables);
                let oldest: Vec<Value> = works
                    .last()
                    .map(|work| json!({ "updatedAtWithRelations": work["updatedAtWithRelations"] }))
                    .into_iter()
                    .collect();
                json!({ "data": { "works": oldest } })
            }
            Some("OaiPmhPublishersQuery") => {
                json!({ "data": { "oaiPmhPublishers": state.publishers.clone() } })
            }
            Some("OaiWorkScopeQuery") => {
                let work_id = variables
                    .get("workId")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                match work_id.and_then(|work_id| find_work_by_id(&state, &work_id)) {
                    Some(work) => {
                        let publisher_name = work["imprint"]["publisher"]["publisherName"].clone();
                        let publisher_id = state
                            .directory
                            .iter()
                            .find(|publisher| publisher["publisherName"] == publisher_name)
                            .map(|publisher| publisher["publisherId"].clone())
                            .expect("work publisher in the mock directory");
                        json!({ "data": { "work": {
                            "workStatus": work["workStatus"],
                            "licenseIsOpen": thoth_api::model::work::license_is_open(
                                work["license"].as_str()
                            ),
                            "updatedAtWithRelations": work["updatedAtWithRelations"],
                            "imprint": { "publisher": { "publisherId": publisher_id } }
                        } } })
                    }
                    // As Thoth's API answers a missing work.
                    None => json!({
                        "data": null,
                        "errors": [{ "message": "No record was found for the given ID." }]
                    }),
                }
            }
            Some("OaiWorkCountQuery") => {
                record_list_request(&state, &variables);
                let works = filter_works_by_publishers(&state, &variables);
                json!({ "data": { "workCount": works.len() as i64 } })
            }
            Some("OaiBookCountQuery") => {
                record_list_request(&state, &variables);
                let works = filter_works_by_publishers(&state, &variables);
                json!({ "data": { "bookCount": works.len() as i64 } })
            }
            Some("OaiWorksQuery") => {
                record_list_request(&state, &variables);
                let works =
                    paginate_works(filter_works_by_publishers(&state, &variables), &variables);
                json!({ "data": { "works": works } })
            }
            Some("OaiBooksQuery") => {
                record_list_request(&state, &variables);
                let works =
                    paginate_works(filter_works_by_publishers(&state, &variables), &variables);
                json!({ "data": { "books": works } })
            }
            _ => json!({ "errors": [{ "message": "unsupported operation" }] }),
        };

        HttpResponse::Ok().json(response)
    }

    async fn export_mock_handler(
        state: web::Data<MockExportState>,
        path: web::Path<(String, Uuid)>,
    ) -> HttpResponse {
        let (specification_id, work_id) = path.into_inner();
        let is_marc = specification_id == "marc21xml::thoth";
        if state.failing_work_ids.contains(&work_id) {
            return HttpResponse::InternalServerError()
                .content_type("text/plain; charset=utf-8")
                .body("export failed");
        }
        if state.non_disseminatable_work_ids.contains(&work_id)
            || (is_marc && state.marc_non_disseminatable_work_ids.contains(&work_id))
        {
            return HttpResponse::NotFound()
                .content_type("text/plain; charset=utf-8")
                .body("record not available");
        }
        if is_marc && state.malformed_work_ids.contains(&work_id) {
            return HttpResponse::Ok()
                .content_type("application/xml; charset=utf-8")
                .body("<collection xmlns=\"http://www.loc.gov/MARC21/slim\"></collection>");
        }
        if specification_id == "dublin_core::thoth" {
            return HttpResponse::Ok()
                .content_type("application/xml; charset=utf-8")
                .body(format!(
                    r#"<oai_dc:dc xmlns:oai_dc="http://www.openarchives.org/OAI/2.0/oai_dc/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:schemaLocation="http://www.openarchives.org/OAI/2.0/oai_dc/ http://www.openarchives.org/OAI/2.0/oai_dc.xsd"><dc:identifier>{work_id}</dc:identifier><dc:title>Export delegated OAI DC</dc:title></oai_dc:dc>"#
                ));
        }
        if specification_id == "openaire::thoth" {
            return HttpResponse::Ok()
                .content_type("application/xml; charset=utf-8")
                .body(format!(
                    r#"<oaire:resource xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:datacite="http://datacite.org/schema/kernel-4" xmlns:oaire="http://namespace.openaire.eu/schema/oaire/" xsi:schemaLocation="http://namespace.openaire.eu/schema/oaire/ https://www.openaire.eu/schema/repo-lit/4.0/openaire.xsd"><datacite:identifier identifierType="URL">{work_id}</datacite:identifier><datacite:title>Export delegated OpenAIRE</datacite:title></oaire:resource>"#
                ));
        }
        HttpResponse::Ok()
            .content_type("application/xml; charset=utf-8")
            .body(format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<collection xmlns="http://www.loc.gov/MARC21/slim">
  <record>
    <leader>00000nam a2200000 i 4500</leader>
    <controlfield tag="001">{work_id}</controlfield>
  </record>
</collection>"#
            ))
    }

    fn request_operation_name(payload: &Value) -> Option<String> {
        payload
            .get("operationName")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .or_else(|| {
                let query = payload.get("query").and_then(Value::as_str)?;
                [
                    "OaiLatestWorksUpdatedQuery",
                    "OaiEarliestWorksUpdatedQuery",
                    "OaiPmhPublishersQuery",
                    "OaiWorkScopeQuery",
                    "OaiWorkCountQuery",
                    "OaiBookCountQuery",
                    "OaiWorksQuery",
                    "OaiBooksQuery",
                ]
                .iter()
                .find(|name| query.contains(**name))
                .map(|name| (*name).to_string())
            })
    }

    fn find_work_by_id(state: &MockGraphqlState, work_id: &str) -> Option<Value> {
        state
            .works
            .iter()
            .find(|work| work.get("workId").and_then(Value::as_str) == Some(work_id))
            .cloned()
    }

    /// The text of one named query in a GraphQL document, up to the next
    /// top-level definition; empty when the document does not hold it.
    fn operation_text<'a>(document: &'a str, name: &str) -> &'a str {
        let Some(start) = document.find(&format!("query {name}(")) else {
            return "";
        };
        let text = &document[start..];
        let end = ["\nquery ", "\nfragment ", "\nmutation "]
            .iter()
            .filter_map(|next| text.find(next))
            .min()
            .unwrap_or(text.len());
        &text[..end]
    }

    fn record_list_request(state: &MockGraphqlState, variables: &Value) {
        state
            .list_requests
            .lock()
            .expect("list requests")
            .push(variables.clone());
    }

    /// Whether a work passes the query's `updatedAtWithRelations` filter,
    /// which is one strict bound, as in Thoth's API.
    fn matches_updated_filter(work: &Value, variables: &Value) -> bool {
        let Some(filter) = variables
            .get("updatedAtWithRelations")
            .filter(|filter| !filter.is_null())
        else {
            return true;
        };
        let parse = |value: &Value| {
            chrono::DateTime::parse_from_rfc3339(value.as_str().expect("timestamp"))
                .expect("RFC 3339 timestamp")
        };
        let updated = parse(&work["updatedAtWithRelations"]);
        let bound = parse(&filter["timestamp"]);
        match filter["expression"].as_str() {
            Some("GREATER_THAN") => updated > bound,
            Some("LESS_THAN") => updated < bound,
            other => panic!("unexpected expression {other:?}"),
        }
    }

    /// The active, superseded and withdrawn works of the listed publishers,
    /// newest first. As in Thoth's API, an
    /// absent, null or empty publisher list selects every publisher, so a
    /// request that forgets the gate leaks in these tests too.
    fn filter_works_by_publishers(state: &MockGraphqlState, variables: &Value) -> Vec<Value> {
        let overrides = state.updated_overrides.lock().expect("overrides").clone();
        let mut works = state.works.clone();
        for work in &mut works {
            if let Some(updated) = work["workId"].as_str().and_then(|id| overrides.get(id)) {
                work["updatedAtWithRelations"] = json!(updated);
            }
        }
        let active = works
            .iter()
            .filter(|work| {
                ["ACTIVE", "SUPERSEDED", "WITHDRAWN"]
                    .iter()
                    .any(|status| work["workStatus"] == *status)
            })
            .filter(|work| matches_updated_filter(work, variables))
            .filter(|work| {
                variables["__licenseIsOpen"] != json!(true)
                    || thoth_api::model::work::license_is_open(work["license"].as_str())
            })
            .cloned()
            .collect::<Vec<_>>();
        let ids = variables
            .get("publishers")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if ids.is_empty() {
            return active;
        }
        let allowed_names = ids
            .iter()
            .filter_map(Value::as_str)
            .filter_map(|publisher_id| {
                state
                    .directory
                    .iter()
                    .find(|publisher| {
                        publisher.get("publisherId").and_then(Value::as_str) == Some(publisher_id)
                    })
                    .and_then(|publisher| publisher.get("publisherName").and_then(Value::as_str))
                    .map(ToOwned::to_owned)
            })
            .collect::<HashSet<_>>();
        active
            .into_iter()
            .filter(|work| {
                work.get("imprint")
                    .and_then(|imprint| imprint.get("publisher"))
                    .and_then(|publisher| publisher.get("publisherName"))
                    .and_then(Value::as_str)
                    .is_some_and(|publisher_name| allowed_names.contains(publisher_name))
            })
            .collect()
    }

    /// A work's place in the API's cursor order: update time, then ID.
    fn work_position(updated: &Value, work_id: &Value) -> (chrono::DateTime<chrono::Utc>, Uuid) {
        (
            chrono::DateTime::parse_from_rfc3339(updated.as_str().expect("timestamp"))
                .expect("RFC 3339 timestamp")
                .to_utc(),
            Uuid::parse_str(work_id.as_str().expect("work ID")).expect("UUID"),
        )
    }

    /// As Thoth's API pages with `after`: the works strictly after the
    /// cursor, ordered by update time and then ID, both ascending.
    fn paginate_works(mut works: Vec<Value>, variables: &Value) -> Vec<Value> {
        let after = &variables["after"];
        let after = work_position(&after["updatedAtWithRelations"], &after["workId"]);
        let position =
            |work: &Value| work_position(&work["updatedAtWithRelations"], &work["workId"]);
        works.retain(|work| position(work) > after);
        works.sort_by_key(position);
        let offset = variables.get("offset").and_then(Value::as_i64).unwrap_or(0);
        let limit = variables
            .get("limit")
            .and_then(Value::as_i64)
            .unwrap_or(PAGE_LIMIT);
        works
            .into_iter()
            .skip(offset.max(0) as usize)
            .take(limit.max(0) as usize)
            .collect()
    }

    fn mock_graphql_state(mut works: Vec<Value>) -> MockGraphqlState {
        works.sort_by(|left, right| {
            let left = left
                .get("updatedAtWithRelations")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let right = right
                .get("updatedAtWithRelations")
                .and_then(Value::as_str)
                .unwrap_or_default();
            right.cmp(left)
        });
        let publishers = vec![json!({
            "publisherId": PUBLISHER_ID,
            "publisherName": PUBLISHER_NAME,
        })];
        MockGraphqlState {
            works,
            directory: publishers.clone(),
            publishers,
            list_requests: Default::default(),
            updated_overrides: Default::default(),
            api_ignores_licence_filter: false,
            licence_filter_asked: Default::default(),
        }
    }

    fn make_work(
        work_id: Uuid,
        updated_at_with_relations: &str,
        publisher_name: &str,
        marc_eligible: bool,
        include_xml_publication: bool,
    ) -> Value {
        let contributions = if marc_eligible {
            vec![json!({
                "contributionType": "AUTHOR",
                "firstName": "Ada",
                "lastName": "Lovelace",
                "fullName": "Ada Lovelace",
                "mainContribution": true,
                "biographies": [],
                "contributionOrdinal": 1,
                "contributor": {
                    "orcid": "https://orcid.org/0000-0002-0000-0001",
                    "website": null
                },
                "affiliations": []
            })]
        } else {
            Vec::new()
        };
        let languages = if marc_eligible {
            vec![json!({
                "languageCode": "ENG",
                "languageRelation": "ORIGINAL"
            })]
        } else {
            Vec::new()
        };
        let mut publications = vec![json!({
            "publicationId": Uuid::from_u128(work_id.as_u128() + 10),
            "publicationType": "PDF",
            "isbn": if marc_eligible { Value::String("978-1-4028-9462-6".to_string()) } else { Value::Null },
            "weightG": null,
            "weightOz": null,
            "widthMm": null,
            "widthCm": null,
            "widthIn": null,
            "heightMm": null,
            "heightCm": null,
            "heightIn": null,
            "depthMm": null,
            "depthCm": null,
            "depthIn": null,
            "accessibilityStandard": null,
            "accessibilityAdditionalStandard": null,
            "accessibilityException": null,
            "accessibilityReportUrl": null,
            "prices": [],
            "locations": [
                {
                    "landingPage": "https://example.org/book",
                    "fullTextUrl": "https://example.org/book.pdf",
                    "locationPlatform": "OTHER",
                    "canonical": true
                }
            ]
        })];
        if include_xml_publication {
            publications.push(json!({
                "publicationId": Uuid::from_u128(work_id.as_u128() + 11),
                "publicationType": "XML",
                "isbn": "978-92-95055-02-5",
                "weightG": null,
                "weightOz": null,
                "widthMm": null,
                "widthCm": null,
                "widthIn": null,
                "heightMm": null,
                "heightCm": null,
                "heightIn": null,
                "depthMm": null,
                "depthCm": null,
                "depthIn": null,
                "accessibilityStandard": null,
                "accessibilityAdditionalStandard": null,
                "accessibilityException": null,
                "accessibilityReportUrl": null,
                "prices": [],
                "locations": []
            }));
        }

        let mut work = serde_json::Map::new();
        work.insert("workId".to_string(), json!(work_id));
        work.insert(
            "updatedAtWithRelations".to_string(),
            json!(updated_at_with_relations),
        );
        work.insert("workStatus".to_string(), json!("ACTIVE"));
        work.insert("workType".to_string(), json!("MONOGRAPH"));
        work.insert("reference".to_string(), Value::Null);
        work.insert("edition".to_string(), json!(1));
        work.insert(
            "doi".to_string(),
            json!(format!("https://doi.org/10.00001/{work_id}")),
        );
        work.insert("publicationDate".to_string(), json!("2024-01-01"));
        work.insert("withdrawnDate".to_string(), Value::Null);
        work.insert(
            "license".to_string(),
            json!("http://creativecommons.org/licenses/by/4.0/"),
        );
        work.insert("copyrightHolder".to_string(), json!("Author"));
        work.insert("generalNote".to_string(), Value::Null);
        work.insert("bibliographyNote".to_string(), Value::Null);
        work.insert("place".to_string(), json!("London"));
        work.insert("pageCount".to_string(), json!(100));
        work.insert("pageBreakdown".to_string(), Value::Null);
        work.insert("firstPage".to_string(), Value::Null);
        work.insert("lastPage".to_string(), Value::Null);
        work.insert("pageInterval".to_string(), Value::Null);
        work.insert("imageCount".to_string(), Value::Null);
        work.insert("tableCount".to_string(), Value::Null);
        work.insert("audioCount".to_string(), Value::Null);
        work.insert("videoCount".to_string(), Value::Null);
        work.insert("landingPage".to_string(), json!("https://example.org/book"));
        work.insert("toc".to_string(), Value::Null);
        work.insert("lccn".to_string(), Value::Null);
        work.insert("oclc".to_string(), Value::Null);
        work.insert("coverUrl".to_string(), Value::Null);
        work.insert("coverCaption".to_string(), Value::Null);
        work.insert(
            "titles".to_string(),
            json!([{
                "titleId": Uuid::from_u128(work_id.as_u128() + 1),
                "localeCode": "EN",
                "fullTitle": "Sample Title",
                "title": "Sample Title",
                "subtitle": null,
                "canonical": true
            }]),
        );
        work.insert("abstracts".to_string(), json!([]));
        work.insert(
            "imprint".to_string(),
            json!({
                "imprintName": "Imprint",
                "imprintUrl": null,
                "crossmarkDoi": null,
                "defaultCurrency": "EUR",
                "defaultPlace": "London",
                "defaultLocale": "EN",
                "publisher": {
                    "publisherName": publisher_name,
                    "publisherShortname": "OAP",
                    "publisherUrl": null,
                    "accessibilityStatement": null,
                    "contacts": []
                }
            }),
        );
        work.insert("issues".to_string(), json!([]));
        work.insert("contributions".to_string(), json!(contributions));
        work.insert("languages".to_string(), json!(languages));
        work.insert("publications".to_string(), json!(publications));
        work.insert("subjects".to_string(), json!([]));
        work.insert("fundings".to_string(), json!([]));
        work.insert("relations".to_string(), json!([]));
        work.insert("references".to_string(), json!([]));
        Value::Object(work)
    }

    fn make_descending_work_series(count: usize) -> Vec<Value> {
        let base_date = NaiveDate::from_ymd_opt(2024, 12, 31).expect("valid base date");
        (0..count)
            .map(|index| {
                let updated_at = (base_date - Duration::days(index as i64))
                    .format("%Y-%m-%dT12:00:00Z")
                    .to_string();
                let work_id =
                    Uuid::from_u128(0x1000_0000_0000_0000_0000_0000_0000_0000 + index as u128);
                make_work(work_id, &updated_at, PUBLISHER_NAME, true, true)
            })
            .collect()
    }

    fn normalize_response_date(xml: &str) -> String {
        let open = "<responseDate>";
        let close = "</responseDate>";
        let Some(start) = xml.find(open) else {
            return xml.to_string();
        };
        let value_start = start + open.len();
        let Some(value_end_rel) = xml[value_start..].find(close) else {
            return xml.to_string();
        };
        let value_end = value_start + value_end_rel;
        let mut normalized = String::new();
        normalized.push_str(&xml[..value_start]);
        normalized.push_str("RESPONSE_DATE");
        normalized.push_str(&xml[value_end..]);
        normalized
    }

    fn request_opening_tag(xml: &str) -> String {
        let start = xml.find("<request").expect("request element exists");
        let end = xml[start..]
            .find('>')
            .map(|offset| start + offset)
            .expect("request closing bracket");
        xml[start..=end].to_string()
    }

    fn extract_resumption_token(xml: &str) -> Option<String> {
        let token_start = xml.find("<resumptionToken")?;
        let content_start = token_start + xml[token_start..].find('>')? + 1;
        let content_end = content_start + xml[content_start..].find("</resumptionToken>")?;
        let value = xml[content_start..content_end].trim();
        if value.is_empty() {
            None
        } else {
            Some(value.to_string())
        }
    }

    fn count_occurrences(haystack: &str, needle: &str) -> usize {
        haystack.matches(needle).count()
    }

    #[actix_web::test]
    async fn get_and_post_are_equivalent_for_all_oai_verbs_on_root_endpoint() {
        let work_id = Uuid::from_u128(1);
        let works = vec![make_work(
            work_id,
            "2024-12-30T12:00:00Z",
            PUBLISHER_NAME,
            true,
            true,
        )];

        let graphql_server = spawn_graphql_server(mock_graphql_state(works)).await;
        let export_server = spawn_export_server(MockExportState::default()).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(
                    web::resource("/")
                        .route(web::get().to(oai_get))
                        .route(web::post().to(oai_post)),
                ),
        )
        .await;

        let identifier = OaiService::oai_identifier(work_id);
        let cases = vec![
            "verb=Identify".to_string(),
            "verb=ListMetadataFormats".to_string(),
            "verb=ListSets".to_string(),
            format!("verb=GetRecord&identifier={identifier}&metadataPrefix=oai_dc"),
            "verb=ListIdentifiers&metadataPrefix=oai_dc".to_string(),
            "verb=ListRecords&metadataPrefix=oai_dc".to_string(),
        ];

        for case in cases {
            let get_req = test::TestRequest::get()
                .uri(&format!("/?{case}"))
                .to_request();
            let get_response = test::call_service(&app, get_req).await;
            assert_eq!(get_response.status(), actix_web::http::StatusCode::OK);
            assert_eq!(
                get_response
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok())
                    .expect("GET content type"),
                "text/xml; charset=utf-8"
            );
            assert!(get_response
                .headers()
                .get(header::CONTENT_ENCODING)
                .is_none());
            let get_body = String::from_utf8(test::read_body(get_response).await.to_vec())
                .expect("GET body UTF-8");

            let post_req = test::TestRequest::post()
                .uri("/")
                .insert_header((header::CONTENT_TYPE, "application/x-www-form-urlencoded"))
                .set_payload(case.clone())
                .to_request();
            let post_response = test::call_service(&app, post_req).await;
            assert_eq!(post_response.status(), actix_web::http::StatusCode::OK);
            assert_eq!(
                post_response
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok())
                    .expect("POST content type"),
                "text/xml; charset=utf-8"
            );
            assert!(post_response
                .headers()
                .get(header::CONTENT_ENCODING)
                .is_none());
            let post_body = String::from_utf8(test::read_body(post_response).await.to_vec())
                .expect("POST body UTF-8");

            if case == "verb=Identify" {
                assert!(get_body.contains("<compression>gzip</compression>"));
                assert!(post_body.contains("<compression>gzip</compression>"));
                assert!(get_body.contains(
                    "<thoth:rightsStatement>Metadata is licensed under the terms of Creative Commons CC0 1.0 Universal: https://creativecommons.org/publicdomain/zero/1.0/.</thoth:rightsStatement>"
                ));
                assert!(post_body.contains(
                    "<thoth:rightsUri>https://creativecommons.org/publicdomain/zero/1.0/</thoth:rightsUri>"
                ));
            }

            assert_eq!(
                normalize_response_date(&get_body),
                normalize_response_date(&post_body)
            );
        }

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn stylesheet_contains_branding_and_oai_rendering_support() {
        let app = test::init_service(
            App::new().service(web::resource("/oai2.xsl").route(web::get().to(stylesheet))),
        )
        .await;

        let req = test::TestRequest::get().uri("/oai2.xsl").to_request();
        let response = test::call_service(&app, req).await;
        assert_eq!(response.status(), actix_web::http::StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("text/xsl; charset=utf-8")
        );

        let body = String::from_utf8(test::read_body(response).await.to_vec())
            .expect("stylesheet body UTF-8");
        assert!(body.contains("https://cdn.thoth.pub/THOTH_ColourPos.png"));
        assert!(body.contains(
            "https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/favicon.ico"
        ));
        assert!(body.contains(
            "https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/manifest.json"
        ));
        assert!(body.contains("Rights Management"));
        assert!(body.contains("match=\"oai:setDescription\""));
        assert!(body.contains("match=\"oai:about\""));
        assert!(body.contains("End of list. This empty token marks a terminal page."));
    }

    #[actix_web::test]
    async fn not_found_page_contains_favicon_and_oai_link() {
        let app = test::init_service(App::new().default_service(web::route().to(not_found))).await;

        let req = test::TestRequest::get().uri("/missing").to_request();
        let response = test::call_service(&app, req).await;
        assert_eq!(response.status(), actix_web::http::StatusCode::NOT_FOUND);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("text/html; charset=utf-8")
        );

        let body =
            String::from_utf8(test::read_body(response).await.to_vec()).expect("404 body UTF-8");
        assert!(body.contains(
            "https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/favicon.ico"
        ));
        assert!(body.contains(
            "https://cdn.thoth.pub/favicons/thoth-head-20260331/transparent/manifest.json"
        ));
        assert!(body.contains("<a href=\"/\">OAI-PMH Interface</a>"));
    }

    #[actix_web::test]
    async fn repeated_arguments_return_bad_argument() {
        let graphql_server =
            spawn_graphql_server(mock_graphql_state(make_descending_work_series(1))).await;
        let export_server = spawn_export_server(MockExportState::default()).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(
                    web::resource("/oai")
                        .route(web::get().to(oai_get))
                        .route(web::post().to(oai_post)),
                ),
        )
        .await;

        let get_req = test::TestRequest::get()
            .uri("/oai?verb=Identify&verb=ListSets")
            .to_request();
        let get_response = test::call_service(&app, get_req).await;
        let get_body = String::from_utf8(test::read_body(get_response).await.to_vec())
            .expect("GET body UTF-8");
        assert!(get_body.contains("<error code=\"badArgument\">"));

        let post_req = test::TestRequest::post()
            .uri("/oai?verb=Identify")
            .insert_header((header::CONTENT_TYPE, "application/x-www-form-urlencoded"))
            .set_payload("verb=ListSets")
            .to_request();
        let post_response = test::call_service(&app, post_req).await;
        let post_body = String::from_utf8(test::read_body(post_response).await.to_vec())
            .expect("POST body UTF-8");
        assert!(post_body.contains("<error code=\"badArgument\">"));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn request_attributes_are_omitted_for_bad_verb_and_bad_argument() {
        let graphql_server =
            spawn_graphql_server(mock_graphql_state(make_descending_work_series(1))).await;
        let export_server = spawn_export_server(MockExportState::default()).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let bad_verb_req = test::TestRequest::get()
            .uri("/oai?verb=UnknownVerb")
            .to_request();
        let bad_verb_response = test::call_service(&app, bad_verb_req).await;
        let bad_verb_body = String::from_utf8(test::read_body(bad_verb_response).await.to_vec())
            .expect("badVerb body UTF-8");
        assert!(bad_verb_body.contains("<error code=\"badVerb\">"));
        assert_eq!(request_opening_tag(&bad_verb_body), "<request>");

        let bad_argument_req = test::TestRequest::get()
            .uri("/oai?verb=Identify&foo=bar")
            .to_request();
        let bad_argument_response = test::call_service(&app, bad_argument_req).await;
        let bad_argument_body =
            String::from_utf8(test::read_body(bad_argument_response).await.to_vec())
                .expect("badArgument body UTF-8");
        assert!(bad_argument_body.contains("<error code=\"badArgument\">"));
        assert_eq!(request_opening_tag(&bad_argument_body), "<request>");

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn list_sets_rejects_resumption_tokens() {
        let graphql_server =
            spawn_graphql_server(mock_graphql_state(make_descending_work_series(1))).await;
        let export_server = spawn_export_server(MockExportState::default()).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let req = test::TestRequest::get()
            .uri("/oai?verb=ListSets&resumptionToken=abc")
            .to_request();
        let response = test::call_service(&app, req).await;
        let body = String::from_utf8(test::read_body(response).await.to_vec()).expect("body UTF-8");

        assert!(body.contains("<error code=\"badResumptionToken\">"));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn list_metadata_formats_is_identifier_aware() {
        let marc_eligible_id = Uuid::from_u128(10);
        let marc_ineligible_id = Uuid::from_u128(11);
        let works = vec![
            make_work(
                marc_eligible_id,
                "2024-12-31T12:00:00Z",
                PUBLISHER_NAME,
                true,
                true,
            ),
            make_work(
                marc_ineligible_id,
                "2024-12-30T12:00:00Z",
                PUBLISHER_NAME,
                false,
                true,
            ),
        ];
        let graphql_server = spawn_graphql_server(mock_graphql_state(works)).await;
        let mut export_state = MockExportState::default();
        export_state
            .marc_non_disseminatable_work_ids
            .insert(marc_ineligible_id);
        let export_server = spawn_export_server(export_state).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let eligible_req = test::TestRequest::get()
            .uri(&format!(
                "/oai?verb=ListMetadataFormats&identifier={}",
                OaiService::oai_identifier(marc_eligible_id)
            ))
            .to_request();
        let eligible_response = test::call_service(&app, eligible_req).await;
        let eligible_body = String::from_utf8(test::read_body(eligible_response).await.to_vec())
            .expect("eligible body UTF-8");
        assert!(eligible_body.contains("<metadataPrefix>oai_dc</metadataPrefix>"));
        assert!(eligible_body.contains("<metadataPrefix>oai_openaire</metadataPrefix>"));
        assert!(eligible_body.contains("<metadataPrefix>marcxml</metadataPrefix>"));

        let ineligible_req = test::TestRequest::get()
            .uri(&format!(
                "/oai?verb=ListMetadataFormats&identifier={}",
                OaiService::oai_identifier(marc_ineligible_id)
            ))
            .to_request();
        let ineligible_response = test::call_service(&app, ineligible_req).await;
        let ineligible_body =
            String::from_utf8(test::read_body(ineligible_response).await.to_vec())
                .expect("ineligible body UTF-8");
        assert!(ineligible_body.contains("<metadataPrefix>oai_dc</metadataPrefix>"));
        assert!(ineligible_body.contains("<metadataPrefix>oai_openaire</metadataPrefix>"));
        assert!(!ineligible_body.contains("<metadataPrefix>marcxml</metadataPrefix>"));

        let invalid_identifier_req = test::TestRequest::get()
            .uri(
                "/oai?verb=ListMetadataFormats&identifier=oai:example.org:00000000-0000-0000-0000-000000000001",
            )
            .to_request();
        let invalid_identifier_response = test::call_service(&app, invalid_identifier_req).await;
        let invalid_identifier_body =
            String::from_utf8(test::read_body(invalid_identifier_response).await.to_vec())
                .expect("invalid identifier body UTF-8");
        assert!(invalid_identifier_body.contains("<error code=\"idDoesNotExist\">"));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn list_metadata_formats_uses_export_dissemination_for_oai_prefixes() {
        let work_id = Uuid::from_u128(12);
        let works = vec![make_work(
            work_id,
            "2024-12-31T12:00:00Z",
            PUBLISHER_NAME,
            true,
            true,
        )];
        let graphql_server = spawn_graphql_server(mock_graphql_state(works)).await;
        let mut export_state = MockExportState::default();
        export_state.non_disseminatable_work_ids.insert(work_id);
        let export_server = spawn_export_server(export_state).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let req = test::TestRequest::get()
            .uri(&format!(
                "/oai?verb=ListMetadataFormats&identifier={}",
                OaiService::oai_identifier(work_id)
            ))
            .to_request();
        let response = test::call_service(&app, req).await;
        let body = String::from_utf8(test::read_body(response).await.to_vec()).expect("body UTF-8");
        assert!(body.contains("<error code=\"noMetadataFormats\">"));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn marc_export_parse_failures_are_mapped_to_cannot_disseminate_format() {
        let work_id = Uuid::from_u128(20);
        let works = vec![make_work(
            work_id,
            "2024-12-31T12:00:00Z",
            PUBLISHER_NAME,
            true,
            true,
        )];
        let graphql_server = spawn_graphql_server(mock_graphql_state(works)).await;

        let mut export_state = MockExportState::default();
        export_state.malformed_work_ids.insert(work_id);
        let export_server = spawn_export_server(export_state).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let req = test::TestRequest::get()
            .uri(&format!(
                "/oai?verb=GetRecord&identifier={}&metadataPrefix=marcxml",
                OaiService::oai_identifier(work_id)
            ))
            .to_request();
        let response = test::call_service(&app, req).await;
        let body = String::from_utf8(test::read_body(response).await.to_vec()).expect("body UTF-8");
        assert!(body.contains("<error code=\"cannotDisseminateFormat\">"));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn oai_dc_export_failures_are_mapped_to_cannot_disseminate_format() {
        let work_id = Uuid::from_u128(22);
        let works = vec![make_work(
            work_id,
            "2024-12-31T12:00:00Z",
            PUBLISHER_NAME,
            true,
            true,
        )];
        let graphql_server = spawn_graphql_server(mock_graphql_state(works)).await;

        let mut export_state = MockExportState::default();
        export_state.non_disseminatable_work_ids.insert(work_id);
        let export_server = spawn_export_server(export_state).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let req = test::TestRequest::get()
            .uri(&format!(
                "/oai?verb=GetRecord&identifier={}&metadataPrefix=oai_dc",
                OaiService::oai_identifier(work_id)
            ))
            .to_request();
        let response = test::call_service(&app, req).await;
        let body = String::from_utf8(test::read_body(response).await.to_vec()).expect("body UTF-8");
        assert!(body.contains("<error code=\"cannotDisseminateFormat\">"));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn list_identifiers_validates_datestamp_arguments() {
        let graphql_server =
            spawn_graphql_server(mock_graphql_state(make_descending_work_series(3))).await;
        let export_server = spawn_export_server(MockExportState::default()).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let mismatch_req = test::TestRequest::get()
            .uri(
                "/oai?verb=ListIdentifiers&metadataPrefix=oai_dc&from=2024-01-01&until=2024-01-01T00:00:00Z",
            )
            .to_request();
        let mismatch_response = test::call_service(&app, mismatch_req).await;
        let mismatch_body = String::from_utf8(test::read_body(mismatch_response).await.to_vec())
            .expect("mismatch body UTF-8");
        assert!(mismatch_body.contains("<error code=\"badArgument\">"));

        let invalid_req = test::TestRequest::get()
            .uri("/oai?verb=ListIdentifiers&metadataPrefix=oai_dc&from=20240101")
            .to_request();
        let invalid_response = test::call_service(&app, invalid_req).await;
        let invalid_body = String::from_utf8(test::read_body(invalid_response).await.to_vec())
            .expect("invalid body UTF-8");
        assert!(invalid_body.contains("<error code=\"badArgument\">"));

        let reversed_req = test::TestRequest::get()
            .uri("/oai?verb=ListIdentifiers&metadataPrefix=oai_dc&from=2024-12-31&until=2024-01-01")
            .to_request();
        let reversed_response = test::call_service(&app, reversed_req).await;
        let reversed_body = String::from_utf8(test::read_body(reversed_response).await.to_vec())
            .expect("reversed body UTF-8");
        assert!(reversed_body.contains("<error code=\"badArgument\">"));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn list_identifiers_applies_date_filters_and_reports_no_records_match() {
        let works = vec![
            make_work(
                Uuid::from_u128(30),
                "2024-03-01T12:00:00Z",
                PUBLISHER_NAME,
                true,
                true,
            ),
            make_work(
                Uuid::from_u128(31),
                "2024-02-01T12:00:00Z",
                PUBLISHER_NAME,
                true,
                true,
            ),
            make_work(
                Uuid::from_u128(32),
                "2023-12-31T12:00:00Z",
                PUBLISHER_NAME,
                true,
                true,
            ),
        ];
        let graphql_server = spawn_graphql_server(mock_graphql_state(works)).await;
        let export_server = spawn_export_server(MockExportState::default()).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let from_req = test::TestRequest::get()
            .uri("/oai?verb=ListIdentifiers&metadataPrefix=oai_dc&from=2024-01-01")
            .to_request();
        let from_response = test::call_service(&app, from_req).await;
        let from_body = String::from_utf8(test::read_body(from_response).await.to_vec())
            .expect("from body UTF-8");
        assert_eq!(count_occurrences(&from_body, "<header>"), 2);

        let until_req = test::TestRequest::get()
            .uri("/oai?verb=ListIdentifiers&metadataPrefix=oai_dc&until=2024-01-31")
            .to_request();
        let until_response = test::call_service(&app, until_req).await;
        let until_body = String::from_utf8(test::read_body(until_response).await.to_vec())
            .expect("until body UTF-8");
        assert_eq!(count_occurrences(&until_body, "<header>"), 1);

        let range_req = test::TestRequest::get()
            .uri("/oai?verb=ListIdentifiers&metadataPrefix=oai_dc&from=2024-01-01&until=2024-02-15")
            .to_request();
        let range_response = test::call_service(&app, range_req).await;
        let range_body = String::from_utf8(test::read_body(range_response).await.to_vec())
            .expect("range body UTF-8");
        assert_eq!(count_occurrences(&range_body, "<header>"), 1);

        let no_match_req = test::TestRequest::get()
            .uri("/oai?verb=ListIdentifiers&metadataPrefix=oai_dc&from=2030-01-01")
            .to_request();
        let no_match_response = test::call_service(&app, no_match_req).await;
        let no_match_body = String::from_utf8(test::read_body(no_match_response).await.to_vec())
            .expect("no match body UTF-8");
        assert!(no_match_body.contains("<error code=\"noRecordsMatch\">"));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn resumption_tokens_support_filters_backward_compatibility_and_terminal_token() {
        let works = make_descending_work_series(60);
        let graphql_server = spawn_graphql_server(mock_graphql_state(works)).await;
        let export_server = spawn_export_server(MockExportState::default()).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let filtered_first_req = test::TestRequest::get()
            .uri("/oai?verb=ListIdentifiers&metadataPrefix=oai_dc&from=2024-11-10&until=2024-12-31")
            .to_request();
        let filtered_first_response = test::call_service(&app, filtered_first_req).await;
        let filtered_first_body =
            String::from_utf8(test::read_body(filtered_first_response).await.to_vec())
                .expect("first filtered body UTF-8");
        assert_eq!(count_occurrences(&filtered_first_body, "<header>"), 50);
        assert!(filtered_first_body.contains("<resumptionToken cursor=\"0\">"));
        assert!(!filtered_first_body.contains("completeListSize=\""));

        let filtered_token =
            extract_resumption_token(&filtered_first_body).expect("filtered resumption token");
        let decoded_filtered =
            decode_resumption_token(&filtered_token).expect("decode filtered resumption token");
        assert_eq!(decoded_filtered.from.as_deref(), Some("2024-11-10"));
        assert_eq!(decoded_filtered.until.as_deref(), Some("2024-12-31"));
        assert_eq!(
            decoded_filtered.granularity,
            Some(DatestampGranularity::Day)
        );
        // The token names the last work read, never a row number.
        let position = decoded_filtered
            .after
            .as_deref()
            .and_then(OaiService::parse_work_cursor)
            .expect("work cursor");
        assert_eq!(
            position.updated_at_with_relations.to_rfc3339(),
            "2024-12-29T12:00:00+00:00"
        );
        assert_eq!(decoded_filtered.returned_count, 50);

        let filtered_second_req = test::TestRequest::get()
            .uri(&format!(
                "/oai?verb=ListIdentifiers&resumptionToken={filtered_token}"
            ))
            .to_request();
        let filtered_second_response = test::call_service(&app, filtered_second_req).await;
        let filtered_second_body =
            String::from_utf8(test::read_body(filtered_second_response).await.to_vec())
                .expect("second filtered body UTF-8");
        assert_eq!(count_occurrences(&filtered_second_body, "<header>"), 2);
        assert!(filtered_second_body.contains("<resumptionToken/>"));

        let unfiltered_req = test::TestRequest::get()
            .uri("/oai?verb=ListIdentifiers&metadataPrefix=oai_dc")
            .to_request();
        let unfiltered_response = test::call_service(&app, unfiltered_req).await;
        let unfiltered_body =
            String::from_utf8(test::read_body(unfiltered_response).await.to_vec())
                .expect("unfiltered body UTF-8");
        assert!(unfiltered_body.contains("completeListSize=\"60\""));

        let legacy_token = URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&json!({
                "offset": 0,
                "metadata_prefix": "OaiDc",
                "set": null,
                "identifiers_only": true
            }))
            .expect("legacy token serialize"),
        );
        let legacy_req = test::TestRequest::get()
            .uri(&format!(
                "/oai?verb=ListIdentifiers&resumptionToken={legacy_token}"
            ))
            .to_request();
        let legacy_response = test::call_service(&app, legacy_req).await;
        let legacy_body = String::from_utf8(test::read_body(legacy_response).await.to_vec())
            .expect("legacy response body UTF-8");
        // A token that counted rows is refused, not restarted from the top.
        assert!(legacy_body.contains("<error code=\"badResumptionToken\">"));

        let forged_token = encode_resumption_token(ResumptionToken {
            after: Some("50".to_string()),
            metadata_prefix: MetadataPrefix::OaiDc,
            set: None,
            identifiers_only: true,
            from: None,
            until: None,
            granularity: None,
            returned_count: 50,
        });
        let forged_req = test::TestRequest::get()
            .uri(&format!(
                "/oai?verb=ListIdentifiers&resumptionToken={forged_token}"
            ))
            .to_request();
        let forged_response = test::call_service(&app, forged_req).await;
        let forged_body = String::from_utf8(test::read_body(forged_response).await.to_vec())
            .expect("forged response body UTF-8");
        assert!(forged_body.contains("<error code=\"badResumptionToken\">"));

        let malformed_req = test::TestRequest::get()
            .uri("/oai?verb=ListIdentifiers&resumptionToken=not-a-token")
            .to_request();
        let malformed_response = test::call_service(&app, malformed_req).await;
        let malformed_body = String::from_utf8(test::read_body(malformed_response).await.to_vec())
            .expect("malformed response body UTF-8");
        assert!(malformed_body.contains("<error code=\"badResumptionToken\">"));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn filtered_resumption_cursor_tracks_returned_records() {
        let works = make_descending_work_series(120);
        let graphql_server = spawn_graphql_server(mock_graphql_state(works)).await;
        let export_server = spawn_export_server(MockExportState::default()).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let first_req = test::TestRequest::get()
            .uri("/oai?verb=ListIdentifiers&metadataPrefix=oai_dc&from=2024-09-13&until=2024-12-31")
            .to_request();
        let first_response = test::call_service(&app, first_req).await;
        let first_body = String::from_utf8(test::read_body(first_response).await.to_vec())
            .expect("first page UTF-8");
        assert!(first_body.contains("<resumptionToken cursor=\"0\">"));
        let first_token = extract_resumption_token(&first_body).expect("first token");

        let second_req = test::TestRequest::get()
            .uri(&format!(
                "/oai?verb=ListIdentifiers&resumptionToken={first_token}"
            ))
            .to_request();
        let second_response = test::call_service(&app, second_req).await;
        let second_body = String::from_utf8(test::read_body(second_response).await.to_vec())
            .expect("second page UTF-8");
        assert_eq!(count_occurrences(&second_body, "<header>"), 50);
        assert!(second_body.contains("<resumptionToken cursor=\"50\">"));
        let second_token = extract_resumption_token(&second_body).expect("second token");
        let decoded_second = decode_resumption_token(&second_token).unwrap();
        assert_eq!(decoded_second.returned_count, 100);

        let third_req = test::TestRequest::get()
            .uri(&format!(
                "/oai?verb=ListIdentifiers&resumptionToken={second_token}"
            ))
            .to_request();
        let third_response = test::call_service(&app, third_req).await;
        let third_body = String::from_utf8(test::read_body(third_response).await.to_vec())
            .expect("third page UTF-8");
        assert_eq!(count_occurrences(&third_body, "<header>"), 10);
        assert!(third_body.contains("<resumptionToken/>"));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn continuation_end_returns_terminal_token_without_no_records_match() {
        let works = make_descending_work_series(120);
        let graphql_server = spawn_graphql_server(mock_graphql_state(works)).await;
        let export_server = spawn_export_server(MockExportState::default()).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let first_req = test::TestRequest::get()
            .uri("/oai?verb=ListIdentifiers&metadataPrefix=oai_dc&from=2024-11-12&until=2024-12-31")
            .to_request();
        let first_response = test::call_service(&app, first_req).await;
        let first_body = String::from_utf8(test::read_body(first_response).await.to_vec())
            .expect("first page UTF-8");
        assert_eq!(count_occurrences(&first_body, "<header>"), 50);
        assert!(!first_body.contains("<resumptionToken"));

        // A token that points at the last work of the range.
        let stale_token = encode_resumption_token(ResumptionToken {
            after: Some(format!(
                "2024-12-31T12:00:00+00:00|{}",
                Uuid::from_u128(0x1000_0000_0000_0000_0000_0000_0000_0000)
            )),
            metadata_prefix: MetadataPrefix::OaiDc,
            set: None,
            identifiers_only: true,
            from: Some("2024-11-12".to_string()),
            until: Some("2024-12-31".to_string()),
            granularity: Some(DatestampGranularity::Day),
            returned_count: 50,
        });
        let continuation_req = test::TestRequest::get()
            .uri(&format!(
                "/oai?verb=ListIdentifiers&resumptionToken={stale_token}"
            ))
            .to_request();
        let continuation_response = test::call_service(&app, continuation_req).await;
        let continuation_body =
            String::from_utf8(test::read_body(continuation_response).await.to_vec())
                .expect("continuation body UTF-8");
        assert!(continuation_body.contains("<ListIdentifiers>"));
        assert!(continuation_body.contains("<resumptionToken/>"));
        assert!(!continuation_body.contains("<error code=\"noRecordsMatch\">"));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn gzip_accept_encoding_returns_compressed_oai_xml() {
        let works = make_descending_work_series(1);
        let graphql_server = spawn_graphql_server(mock_graphql_state(works)).await;
        let export_server = spawn_export_server(MockExportState::default()).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let req = test::TestRequest::get()
            .uri("/oai?verb=Identify")
            .insert_header((header::ACCEPT_ENCODING, "gzip"))
            .to_request();
        let response = test::call_service(&app, req).await;
        assert_eq!(response.status(), actix_web::http::StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_ENCODING)
                .and_then(|value| value.to_str().ok()),
            Some("gzip")
        );

        let compressed = test::read_body(response).await;
        let mut decoder = GzDecoder::new(compressed.as_ref());
        let mut xml = String::new();
        decoder
            .read_to_string(&mut xml)
            .expect("gzip decode response");
        assert!(xml.contains("<Identify>"));
        assert!(xml.contains("<compression>gzip</compression>"));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn transient_graphql_failures_return_503_with_retry_after() {
        let graphql_server =
            spawn_graphql_error_server(actix_web::http::StatusCode::SERVICE_UNAVAILABLE).await;
        let export_server = spawn_export_server(MockExportState::default()).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: 45,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let req = test::TestRequest::get()
            .uri("/oai?verb=Identify")
            .to_request();
        let response = test::call_service(&app, req).await;
        assert_eq!(
            response.status(),
            actix_web::http::StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            response
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok()),
            Some("45")
        );

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn non_transient_graphql_failures_remain_http_500() {
        let graphql_server =
            spawn_graphql_error_server(actix_web::http::StatusCode::BAD_REQUEST).await;
        let export_server = spawn_export_server(MockExportState::default()).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let req = test::TestRequest::get()
            .uri("/oai?verb=Identify")
            .to_request();
        let response = test::call_service(&app, req).await;
        assert_eq!(
            response.status(),
            actix_web::http::StatusCode::INTERNAL_SERVER_ERROR
        );
        assert!(response.headers().get(header::RETRY_AFTER).is_none());

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn transient_export_failures_return_503_with_retry_after() {
        let work_id = Uuid::from_u128(21);
        let works = vec![make_work(
            work_id,
            "2024-12-31T12:00:00Z",
            PUBLISHER_NAME,
            true,
            true,
        )];
        let graphql_server = spawn_graphql_server(mock_graphql_state(works)).await;

        let mut export_state = MockExportState::default();
        export_state.failing_work_ids.insert(work_id);
        let export_server = spawn_export_server(export_state).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let req = test::TestRequest::get()
            .uri(&format!(
                "/oai?verb=GetRecord&identifier={}&metadataPrefix=marcxml",
                OaiService::oai_identifier(work_id)
            ))
            .to_request();
        let response = test::call_service(&app, req).await;
        assert_eq!(
            response.status(),
            actix_web::http::StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            response
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok()),
            Some("30")
        );

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn marcxml_list_filters_use_export_dissemination_truth() {
        let disseminatable_work_id = Uuid::from_u128(31);
        let non_disseminatable_work_id = Uuid::from_u128(32);
        let second_disseminatable_work_id = Uuid::from_u128(33);
        let works = vec![
            make_work(
                disseminatable_work_id,
                "2024-12-31T12:00:00Z",
                PUBLISHER_NAME,
                true,
                true,
            ),
            make_work(
                non_disseminatable_work_id,
                "2024-12-30T12:00:00Z",
                PUBLISHER_NAME,
                true,
                true,
            ),
            make_work(
                second_disseminatable_work_id,
                "2024-12-29T12:00:00Z",
                PUBLISHER_NAME,
                true,
                true,
            ),
        ];
        let graphql_server = spawn_graphql_server(mock_graphql_state(works)).await;

        let mut export_state = MockExportState::default();
        export_state
            .marc_non_disseminatable_work_ids
            .insert(non_disseminatable_work_id);
        let export_server = spawn_export_server(export_state).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let req = test::TestRequest::get()
            .uri("/oai?verb=ListIdentifiers&metadataPrefix=marcxml")
            .to_request();
        let response = test::call_service(&app, req).await;
        assert_eq!(response.status(), actix_web::http::StatusCode::OK);
        let body = String::from_utf8(test::read_body(response).await.to_vec()).expect("body UTF-8");

        assert_eq!(count_occurrences(&body, "<header>"), 2);
        assert!(body.contains(&OaiService::oai_identifier(disseminatable_work_id)));
        assert!(body.contains(&OaiService::oai_identifier(second_disseminatable_work_id)));
        assert!(!body.contains(&OaiService::oai_identifier(non_disseminatable_work_id)));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn oai_dc_list_filters_use_export_dissemination_truth() {
        let visible_work_id = Uuid::from_u128(37);
        let hidden_work_id = Uuid::from_u128(38);
        let works = vec![
            make_work(
                visible_work_id,
                "2024-12-31T12:00:00Z",
                PUBLISHER_NAME,
                true,
                true,
            ),
            make_work(
                hidden_work_id,
                "2024-12-30T12:00:00Z",
                PUBLISHER_NAME,
                true,
                true,
            ),
        ];
        let graphql_server = spawn_graphql_server(mock_graphql_state(works)).await;

        let mut export_state = MockExportState::default();
        export_state
            .non_disseminatable_work_ids
            .insert(hidden_work_id);
        let export_server = spawn_export_server(export_state).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let req = test::TestRequest::get()
            .uri("/oai?verb=ListIdentifiers&metadataPrefix=oai_dc")
            .to_request();
        let response = test::call_service(&app, req).await;
        let body = String::from_utf8(test::read_body(response).await.to_vec()).expect("body UTF-8");

        assert_eq!(count_occurrences(&body, "<header>"), 1);
        assert!(body.contains(&OaiService::oai_identifier(visible_work_id)));
        assert!(!body.contains(&OaiService::oai_identifier(hidden_work_id)));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn marcxml_list_records_excludes_non_disseminatable_records() {
        let visible_work_id = Uuid::from_u128(35);
        let hidden_work_id = Uuid::from_u128(36);
        let works = vec![
            make_work(
                visible_work_id,
                "2024-12-31T12:00:00Z",
                PUBLISHER_NAME,
                true,
                true,
            ),
            make_work(
                hidden_work_id,
                "2024-12-30T12:00:00Z",
                PUBLISHER_NAME,
                true,
                true,
            ),
        ];
        let graphql_server = spawn_graphql_server(mock_graphql_state(works)).await;

        let mut export_state = MockExportState::default();
        export_state
            .marc_non_disseminatable_work_ids
            .insert(hidden_work_id);
        let export_server = spawn_export_server(export_state).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let req = test::TestRequest::get()
            .uri("/oai?verb=ListRecords&metadataPrefix=marcxml")
            .to_request();
        let response = test::call_service(&app, req).await;
        let body = String::from_utf8(test::read_body(response).await.to_vec()).expect("body UTF-8");

        assert_eq!(count_occurrences(&body, "<header>"), 1);
        assert!(body.contains(&OaiService::oai_identifier(visible_work_id)));
        assert!(!body.contains(&OaiService::oai_identifier(hidden_work_id)));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn marcxml_list_resumption_respects_export_dissemination_filtering() {
        let works = make_descending_work_series(80);
        let graphql_server = spawn_graphql_server(mock_graphql_state(works.clone())).await;

        let mut export_state = MockExportState::default();
        for (index, work) in works.iter().enumerate() {
            let work_id = work
                .get("workId")
                .and_then(Value::as_str)
                .and_then(|value| Uuid::parse_str(value).ok())
                .expect("work id");
            if index % 4 == 0 {
                export_state
                    .marc_non_disseminatable_work_ids
                    .insert(work_id);
            }
        }
        let export_server = spawn_export_server(export_state).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let first_req = test::TestRequest::get()
            .uri("/oai?verb=ListIdentifiers&metadataPrefix=marcxml")
            .to_request();
        let first_response = test::call_service(&app, first_req).await;
        let first_body = String::from_utf8(test::read_body(first_response).await.to_vec())
            .expect("first page UTF-8");
        assert_eq!(count_occurrences(&first_body, "<header>"), 50);
        assert!(first_body.contains("<resumptionToken cursor=\"0\">"));
        let first_token = extract_resumption_token(&first_body).expect("resumption token");

        let second_req = test::TestRequest::get()
            .uri(&format!(
                "/oai?verb=ListIdentifiers&resumptionToken={first_token}"
            ))
            .to_request();
        let second_response = test::call_service(&app, second_req).await;
        let second_body = String::from_utf8(test::read_body(second_response).await.to_vec())
            .expect("second page UTF-8");
        assert_eq!(count_occurrences(&second_body, "<header>"), 10);
        assert!(second_body.contains("<resumptionToken/>"));

        export_server.stop().await;
        graphql_server.stop().await;
    }

    #[actix_web::test]
    async fn transient_export_failures_in_marcxml_lists_return_503_with_retry_after() {
        let work_id = Uuid::from_u128(34);
        let works = vec![make_work(
            work_id,
            "2024-12-31T12:00:00Z",
            PUBLISHER_NAME,
            true,
            true,
        )];
        let graphql_server = spawn_graphql_server(mock_graphql_state(works)).await;

        let mut export_state = MockExportState::default();
        export_state.failing_work_ids.insert(work_id);
        let export_server = spawn_export_server(export_state).await;

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let req = test::TestRequest::get()
            .uri("/oai?verb=ListIdentifiers&metadataPrefix=marcxml")
            .to_request();
        let response = test::call_service(&app, req).await;
        assert_eq!(
            response.status(),
            actix_web::http::StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            response
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok()),
            Some("30")
        );

        export_server.stop().await;
        graphql_server.stop().await;
    }

    // ----------------------------------------------------------------------
    // Exposure gate: only publishers whose package grants OAI_PMH and that
    // have the OAI_PMH platform enabled (as Thoth's API reports them) are
    // served, on every verb.
    // ----------------------------------------------------------------------

    const HIDDEN_PUBLISHER_ID: &str = "00000000-0000-0000-1111-000000000002";
    const HIDDEN_PUBLISHER_NAME: &str = "Hidden House";

    fn exposed_work_id() -> Uuid {
        Uuid::from_u128(0x1000)
    }

    fn hidden_work_id() -> Uuid {
        Uuid::from_u128(0x2000)
    }

    fn inactive_work_id() -> Uuid {
        Uuid::from_u128(0x3000)
    }

    /// One exposed publisher with one active and one forthcoming work, and
    /// one publisher that is not exposed with one active, newer work.
    fn gated_graphql_state(exposed: bool) -> MockGraphqlState {
        let mut inactive = make_work(
            inactive_work_id(),
            "2024-03-01T00:00:00Z",
            PUBLISHER_NAME,
            true,
            true,
        );
        inactive["workStatus"] = json!("FORTHCOMING");
        let mut state = mock_graphql_state(vec![
            make_work(
                exposed_work_id(),
                "2024-02-01T00:00:00Z",
                PUBLISHER_NAME,
                true,
                true,
            ),
            make_work(
                hidden_work_id(),
                "2024-06-01T00:00:00Z",
                HIDDEN_PUBLISHER_NAME,
                true,
                true,
            ),
            inactive,
        ]);
        state.directory.push(json!({
            "publisherId": HIDDEN_PUBLISHER_ID,
            "publisherName": HIDDEN_PUBLISHER_NAME,
        }));
        if !exposed {
            state.publishers.clear();
        }
        state
    }

    /// Answer each OAI query string against one mocked Thoth.
    async fn oai_bodies(state: MockGraphqlState, queries: &[&str]) -> Vec<String> {
        let graphql_server = spawn_graphql_server(state).await;
        let export_server = spawn_export_server(MockExportState::default()).await;
        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(AppState {
                    service: OaiService::new(
                        "https://example.org".to_string(),
                        format!("{}/graphql", graphql_server.base_url),
                        export_server.base_url.clone(),
                    ),
                    retry_after_seconds: DEFAULT_RETRY_AFTER_SECONDS,
                }))
                .service(web::resource("/oai").route(web::get().to(oai_get))),
        )
        .await;

        let mut bodies = Vec::new();
        for query in queries {
            let req = test::TestRequest::get()
                .uri(&format!("/oai?{query}"))
                .to_request();
            let response = test::call_service(&app, req).await;
            assert_eq!(
                response.status(),
                actix_web::http::StatusCode::OK,
                "{query}"
            );
            bodies.push(
                String::from_utf8(test::read_body(response).await.to_vec()).expect("body UTF-8"),
            );
        }

        export_server.stop().await;
        graphql_server.stop().await;
        bodies
    }

    #[actix_web::test]
    async fn lists_serve_only_exposed_publishers_active_works() {
        let exposed = OaiService::oai_identifier(exposed_work_id());
        let hidden = OaiService::oai_identifier(hidden_work_id());
        let inactive = OaiService::oai_identifier(inactive_work_id());

        for prefix in ["oai_dc", "oai_openaire", "marcxml"] {
            let identifiers = format!("verb=ListIdentifiers&metadataPrefix={prefix}");
            let records = format!("verb=ListRecords&metadataPrefix={prefix}");
            let bodies = oai_bodies(gated_graphql_state(true), &[&identifiers, &records]).await;
            for body in &bodies {
                assert!(body.contains(&exposed), "{prefix}: {body}");
                assert!(!body.contains(&hidden), "{prefix}: {body}");
                assert!(!body.contains(&inactive), "{prefix}: {body}");
                assert_eq!(count_occurrences(body, "<identifier>"), 1, "{prefix}");
            }
            // The list size counts the exposed records only.
            if prefix != "marcxml" {
                assert!(!bodies[0].contains("resumptionToken"), "{prefix}");
            }
        }
    }

    #[actix_web::test]
    async fn sets_and_identify_cover_only_exposed_publishers() {
        let hidden_set = format!(
            "verb=ListIdentifiers&metadataPrefix=oai_dc&set={}",
            OaiService::set_spec(HIDDEN_PUBLISHER_NAME)
        );
        let bodies = oai_bodies(
            gated_graphql_state(true),
            &["verb=ListSets", "verb=Identify", &hidden_set],
        )
        .await;

        assert!(bodies[0].contains("<setSpec>open-access-press</setSpec>"));
        assert!(!bodies[0].contains("hidden-house"));
        assert!(!bodies[0].contains(HIDDEN_PUBLISHER_NAME));

        // Both datestamps are the exposed publisher's one active work, not
        // the newer work of the publisher that is not exposed.
        assert!(bodies[1].contains("<earliestDatestamp>2024-02-01T00:00:00Z</earliestDatestamp>"));
        assert!(bodies[1]
            .contains("<thoth:latestDatestamp>2024-02-01T00:00:00Z</thoth:latestDatestamp>"));

        assert!(bodies[2].contains("<error code=\"noRecordsMatch\">"));
        assert!(!bodies[2].contains("<identifier>"));
    }

    #[actix_web::test]
    async fn single_record_verbs_refuse_records_that_are_not_exposed() {
        let unknown = OaiService::oai_identifier(Uuid::from_u128(0x9999));
        for work_id in [
            OaiService::oai_identifier(hidden_work_id()),
            OaiService::oai_identifier(inactive_work_id()),
            unknown,
        ] {
            let mut queries = vec![format!("verb=ListMetadataFormats&identifier={work_id}")];
            for prefix in ["oai_dc", "oai_openaire", "marcxml"] {
                queries.push(format!(
                    "verb=GetRecord&metadataPrefix={prefix}&identifier={work_id}"
                ));
            }
            let queries: Vec<&str> = queries.iter().map(String::as_str).collect();
            for body in oai_bodies(gated_graphql_state(true), &queries).await {
                assert!(
                    body.contains("<error code=\"idDoesNotExist\">"),
                    "{work_id}: {body}"
                );
                assert!(!body.contains("<metadata>"), "{work_id}: {body}");
            }
        }

        // The exposed, active work is served.
        let exposed = OaiService::oai_identifier(exposed_work_id());
        let query = format!("verb=GetRecord&metadataPrefix=oai_dc&identifier={exposed}");
        let bodies = oai_bodies(gated_graphql_state(true), &[&query]).await;
        assert!(bodies[0].contains("<metadata>"), "{}", bodies[0]);
        assert!(bodies[0].contains("<datestamp>2024-02-01T00:00:00Z</datestamp>"));
        assert!(bodies[0].contains("<setSpec>open-access-press</setSpec>"));
    }

    #[actix_web::test]
    async fn each_work_status_is_served_deleted_or_absent() {
        // (status, in the repository, served with metadata)
        let statuses = [
            ("ACTIVE", true, true),
            ("SUPERSEDED", true, true),
            ("WITHDRAWN", true, false),
            ("FORTHCOMING", false, false),
            ("POSTPONED_INDEFINITELY", false, false),
            ("CANCELLED", false, false),
        ];
        let work_id = |index: usize| Uuid::from_u128(0x5000 + index as u128);
        let state = || {
            mock_graphql_state(
                statuses
                    .iter()
                    .enumerate()
                    .map(|(index, (status, _, _))| {
                        let mut work = make_work(
                            work_id(index),
                            "2024-02-01T00:00:00Z",
                            PUBLISHER_NAME,
                            true,
                            true,
                        );
                        work["workStatus"] = json!(status);
                        work
                    })
                    .collect(),
            )
        };

        let lists = oai_bodies(
            state(),
            &[
                "verb=ListIdentifiers&metadataPrefix=oai_dc",
                "verb=ListRecords&metadataPrefix=oai_dc",
            ],
        )
        .await;
        for (index, (status, present, served)) in statuses.iter().enumerate() {
            let identifier = OaiService::oai_identifier(work_id(index));
            let deleted_header =
                format!("<header status=\"deleted\"><identifier>{identifier}</identifier>");
            for body in &lists {
                assert_eq!(body.contains(&identifier), *present, "{status}: {body}");
                assert_eq!(
                    body.contains(&deleted_header),
                    *present && !*served,
                    "{status}: {body}"
                );
            }
            let query = format!("verb=GetRecord&metadataPrefix=oai_dc&identifier={identifier}");
            let body = oai_bodies(state(), &[&query]).await.remove(0);
            assert_eq!(body.contains("<metadata>"), *served, "{status}: {body}");
            assert_eq!(
                body.contains(&deleted_header),
                *present && !*served,
                "{status}: {body}"
            );
            assert_eq!(
                body.contains("<error code=\"idDoesNotExist\">"),
                !*present,
                "{status}: {body}"
            );
        }
        // Two live records carry metadata; the withdrawn one carries none.
        assert_eq!(
            count_occurrences(&lists[1], "<metadata>"),
            2,
            "{}",
            lists[1]
        );
        assert_eq!(count_occurrences(&lists[1], "<record>"), 3, "{}", lists[1]);
    }

    #[actix_web::test]
    async fn only_openly_licensed_works_are_in_the_repository() {
        // (licence, status, in the repository)
        let works = [
            (
                json!("https://creativecommons.org/licenses/by/4.0/"),
                "ACTIVE",
                true,
            ),
            (
                json!("https://creativecommons.org/licenses/by-nc-nd/4.0/"),
                "ACTIVE",
                true,
            ),
            (
                json!("https://creativecommons.org/publicdomain/zero/1.0/"),
                "ACTIVE",
                true,
            ),
            (
                json!("https://creativecommons.org/licenses/by/4.0/"),
                "WITHDRAWN",
                true,
            ),
            (Value::Null, "ACTIVE", false),
            (json!(""), "ACTIVE", false),
            (
                json!("https://example.org/all-rights-reserved"),
                "ACTIVE",
                false,
            ),
            (Value::Null, "SUPERSEDED", false),
            // Never announced as deleted either: it was never a record.
            (Value::Null, "WITHDRAWN", false),
        ];
        let work_id = |index: usize| Uuid::from_u128(0x5800 + index as u128);
        let state = || {
            mock_graphql_state(
                works
                    .iter()
                    .enumerate()
                    .map(|(index, (license, status, _))| {
                        let mut work = make_work(
                            work_id(index),
                            "2024-02-01T00:00:00Z",
                            PUBLISHER_NAME,
                            true,
                            true,
                        );
                        work["license"] = license.clone();
                        work["workStatus"] = json!(status);
                        work
                    })
                    .collect(),
            )
        };

        for prefix in ["oai_dc", "oai_openaire", "marcxml"] {
            let identifiers = format!("verb=ListIdentifiers&metadataPrefix={prefix}");
            let records = format!("verb=ListRecords&metadataPrefix={prefix}");
            let lists = oai_bodies(state(), &[&identifiers, &records]).await;
            for (index, (license, status, present)) in works.iter().enumerate() {
                let identifier = OaiService::oai_identifier(work_id(index));
                for body in &lists {
                    assert_eq!(
                        body.contains(&identifier),
                        *present,
                        "{prefix} {license} {status}: {body}"
                    );
                }
                let get_record =
                    format!("verb=GetRecord&metadataPrefix={prefix}&identifier={identifier}");
                let formats = format!("verb=ListMetadataFormats&identifier={identifier}");
                for body in oai_bodies(state(), &[&get_record, &formats]).await {
                    assert_eq!(
                        body.contains("<error code=\"idDoesNotExist\">"),
                        !*present,
                        "{prefix} {license} {status}: {body}"
                    );
                }
            }
        }
    }

    #[actix_web::test]
    async fn every_oai_query_over_works_asks_for_open_licences_only() {
        // Checked in the document itself: the book count is never requested
        // while `marcxml` lists report no size.
        let document = include_str!("../../thoth-client/assets/queries.graphql");
        for operation in [
            "OaiWorksQuery",
            "OaiBooksQuery",
            "OaiWorkCountQuery",
            "OaiBookCountQuery",
            "OaiLatestWorksUpdatedQuery",
            "OaiEarliestWorksUpdatedQuery",
        ] {
            let text = operation_text(document, operation);
            assert!(!text.is_empty(), "{operation} not found");
            assert!(text.contains("licenseIsOpen: true"), "{operation}: {text}");
            assert_eq!(text.matches("\nquery ").count(), 0, "{operation}: {text}");
        }
    }

    #[actix_web::test]
    async fn every_read_of_works_asks_thoths_api_for_open_licences_only() {
        let open_id = Uuid::from_u128(0x5a00);
        let closed_id = Uuid::from_u128(0x5a01);
        let state = || {
            let open = make_work(open_id, "2024-02-01T00:00:00Z", PUBLISHER_NAME, true, true);
            let mut closed = make_work(
                closed_id,
                "2024-02-02T00:00:00Z",
                PUBLISHER_NAME,
                true,
                true,
            );
            closed["license"] = Value::Null;
            mock_graphql_state(vec![open, closed])
        };
        let state_for_log = state();
        let log = state_for_log.licence_filter_asked.clone();
        let bodies = oai_bodies(
            state_for_log,
            &[
                "verb=Identify",
                "verb=ListIdentifiers&metadataPrefix=oai_dc",
                "verb=ListRecords&metadataPrefix=oai_openaire",
                "verb=ListRecords&metadataPrefix=marcxml",
            ],
        )
        .await;
        let log = log.lock().expect("licence filter log").clone();
        for operation in [
            "OaiWorksQuery",
            "OaiBooksQuery",
            "OaiWorkCountQuery",
            "OaiEarliestWorksUpdatedQuery",
            "OaiLatestWorksUpdatedQuery",
        ] {
            assert!(
                log.iter().any(|(name, _)| name == operation),
                "{operation} not sent: {log:?}"
            );
        }
        assert!(log.iter().all(|(_, asked)| *asked), "{log:?}");
        // The earliest datestamp is the open work's, not the closed work's.
        assert!(
            bodies[0].contains("<earliestDatestamp>2024-02-01T00:00:00Z</earliestDatestamp>"),
            "{}",
            bodies[0]
        );
        for body in &bodies[1..] {
            assert!(
                body.contains(&OaiService::oai_identifier(open_id)),
                "{body}"
            );
            assert!(
                !body.contains(&OaiService::oai_identifier(closed_id)),
                "{body}"
            );
        }
    }

    #[actix_web::test]
    async fn a_list_reads_past_works_without_an_open_licence() {
        // More closed works than one page holds, in front of, between and
        // after the open ones: every open work is still listed, once, and
        // the list ends.
        let total = (PAGE_LIMIT as usize) * 3 + 7;
        let is_open = |index: usize| index % 40 == 39 || index >= total - 3;
        let work_id = |index: usize| Uuid::from_u128(0x5900 + index as u128);
        let works = (0..total)
            .map(|index| {
                let mut work = make_work(
                    work_id(index),
                    &format!("2024-03-01T00:{:02}:{:02}Z", index / 60, index % 60),
                    PUBLISHER_NAME,
                    true,
                    true,
                );
                if !is_open(index) {
                    work["license"] = Value::Null;
                }
                work
            })
            .collect();
        // An API that ignores the licence argument: the repository's own
        // check is then the only one.
        let mut state = mock_graphql_state(works);
        state.api_ignores_licence_filter = true;
        let body = oai_bodies(state, &["verb=ListIdentifiers&metadataPrefix=oai_dc"])
            .await
            .remove(0);
        for index in 0..total {
            assert_eq!(
                count_occurrences(&body, &OaiService::oai_identifier(work_id(index))),
                usize::from(is_open(index)),
                "work {index}: {body}"
            );
        }
        assert!(!body.contains("<resumptionToken"), "{body}");
    }

    #[actix_web::test]
    async fn a_withdrawn_work_is_announced_as_a_deleted_record() {
        let withdrawn_id = Uuid::from_u128(0x6000);
        let hidden_withdrawn_id = Uuid::from_u128(0x6001);
        let state = || {
            let mut withdrawn = make_work(
                withdrawn_id,
                "2024-05-01T08:30:00.250Z",
                PUBLISHER_NAME,
                true,
                true,
            );
            withdrawn["workStatus"] = json!("WITHDRAWN");
            let mut hidden = make_work(
                hidden_withdrawn_id,
                "2024-05-02T00:00:00Z",
                HIDDEN_PUBLISHER_NAME,
                true,
                true,
            );
            hidden["workStatus"] = json!("WITHDRAWN");
            let mut state = mock_graphql_state(vec![withdrawn, hidden]);
            state.directory.push(json!({
                "publisherId": HIDDEN_PUBLISHER_ID,
                "publisherName": HIDDEN_PUBLISHER_NAME,
            }));
            state
        };
        let identifier = OaiService::oai_identifier(withdrawn_id);
        let hidden = OaiService::oai_identifier(hidden_withdrawn_id);
        // The deletion is dated by the work's last change, in whole seconds.
        let header = format!(
            "<header status=\"deleted\"><identifier>{identifier}</identifier><datestamp>2024-05-01T08:30:00Z</datestamp><setSpec>open-access-press</setSpec></header>"
        );

        for prefix in ["oai_dc", "oai_openaire", "marcxml"] {
            let identifiers = format!("verb=ListIdentifiers&metadataPrefix={prefix}");
            let records = format!("verb=ListRecords&metadataPrefix={prefix}");
            let get_record =
                format!("verb=GetRecord&metadataPrefix={prefix}&identifier={identifier}");
            let get_hidden = format!("verb=GetRecord&metadataPrefix={prefix}&identifier={hidden}");
            let bodies =
                oai_bodies(state(), &[&identifiers, &records, &get_record, &get_hidden]).await;
            for body in &bodies[..3] {
                assert!(body.contains(&header), "{prefix}: {body}");
                assert!(!body.contains("<metadata>"), "{prefix}: {body}");
                assert!(!body.contains(&hidden), "{prefix}: {body}");
            }
            // A withdrawn work of a publisher that is not exposed is not
            // announced at all.
            assert!(
                bodies[3].contains("<error code=\"idDoesNotExist\">"),
                "{prefix}: {}",
                bodies[3]
            );
        }

        let formats = format!("verb=ListMetadataFormats&identifier={identifier}");
        let bodies = oai_bodies(state(), &[&formats, "verb=Identify"]).await;
        assert_eq!(
            count_occurrences(&bodies[0], "<metadataPrefix>"),
            3,
            "{}",
            bodies[0]
        );
        assert!(
            bodies[1].contains("<deletedRecord>transient</deletedRecord>"),
            "{}",
            bodies[1]
        );
        // The earliest datestamp covers deleted records too.
        assert!(
            bodies[1].contains("<earliestDatestamp>2024-05-01T08:30:00Z</earliestDatestamp>"),
            "{}",
            bodies[1]
        );
    }

    #[actix_web::test]
    async fn a_datestamp_window_is_filtered_by_thoths_api() {
        let work_id = |day: u32| Uuid::from_u128(0x7000 + day as u128);
        let state = || {
            mock_graphql_state(
                (1..=9)
                    .map(|day| {
                        make_work(
                            work_id(day),
                            &format!("2024-03-0{day}T12:00:00.500Z"),
                            PUBLISHER_NAME,
                            true,
                            true,
                        )
                    })
                    .collect(),
            )
        };
        let start =
            json!({"updatedAtWithRelations": "1970-01-01T00:00:00Z", "workId": Uuid::nil()});
        // (query, days listed, position sent, upper bound sent)
        let cases = [
            (
                "from=2024-03-07",
                7..=9,
                json!({"updatedAtWithRelations": "2024-03-07T00:00:00Z", "workId": Uuid::nil()}),
                Value::Null,
            ),
            (
                "until=2024-03-02",
                1..=2,
                start.clone(),
                json!({"timestamp": "2024-03-03T00:00:00Z", "expression": "LESS_THAN"}),
            ),
            (
                "from=2024-03-03T12:00:00Z&until=2024-03-05T12:00:00Z",
                3..=5,
                json!({"updatedAtWithRelations": "2024-03-03T12:00:00Z", "workId": Uuid::nil()}),
                json!({"timestamp": "2024-03-05T12:00:01Z", "expression": "LESS_THAN"}),
            ),
        ];
        for prefix in ["oai_dc", "marcxml"] {
            for (arguments, days, after, before) in &cases {
                let state = state();
                let requests = state.list_requests.clone();
                let query = format!("verb=ListIdentifiers&metadataPrefix={prefix}&{arguments}");
                let body = oai_bodies(state, &[&query]).await.remove(0);
                for day in 1..=9 {
                    assert_eq!(
                        body.contains(&OaiService::oai_identifier(work_id(day))),
                        days.contains(&day),
                        "{prefix} {arguments}, day {day}: {body}"
                    );
                }

                // One read, of the window alone, and no count: the list size
                // is not reported for a window.
                let requests = requests.lock().expect("list requests").clone();
                assert_eq!(requests.len(), 1, "{prefix} {arguments}: {requests:?}");
                assert_eq!(requests[0]["after"], *after, "{prefix} {arguments}");
                assert_eq!(
                    requests[0]["updatedAtWithRelations"], *before,
                    "{prefix} {arguments}"
                );
                assert_eq!(
                    requests[0]["publishers"],
                    json!([PUBLISHER_ID]),
                    "{prefix} {arguments}"
                );
            }
        }

        // With no window the list starts at the beginning, oldest first,
        // and its size is counted once.
        let state = state();
        let requests = state.list_requests.clone();
        let body = oai_bodies(state, &["verb=ListIdentifiers&metadataPrefix=oai_dc"])
            .await
            .remove(0);
        let first = body.find(&OaiService::oai_identifier(work_id(1))).unwrap();
        let last = body.find(&OaiService::oai_identifier(work_id(9))).unwrap();
        assert!(first < last, "{body}");
        let requests = requests.lock().expect("list requests").clone();
        let (lists, counts): (Vec<&Value>, Vec<&Value>) = requests
            .iter()
            .partition(|variables| variables.get("limit").is_some());
        assert_eq!((lists.len(), counts.len()), (1, 1), "{requests:?}");
        assert_eq!(lists[0]["after"], start);
        assert!(lists[0]["updatedAtWithRelations"].is_null());
    }

    #[actix_web::test]
    async fn a_harvest_skips_nothing_when_a_delivered_work_is_edited_between_pages() {
        // 120 works in March. Works share their update time in threes, as
        // after a publisher-wide change, so a page boundary falls inside a tie.
        let work_id = |index: usize| Uuid::from_u128(0x8000 + index as u128);
        let state = || {
            mock_graphql_state(
                (1..=120)
                    .map(|index| {
                        let minute = index / 3;
                        make_work(
                            work_id(index),
                            &format!("2024-03-10T{:02}:{:02}:00.250Z", minute / 60, minute % 60),
                            PUBLISHER_NAME,
                            true,
                            true,
                        )
                    })
                    .collect(),
            )
        };
        let identifiers = |body: &str| -> Vec<usize> {
            body.split("<identifier>oai:thoth.pub:")
                .skip(1)
                .map(|rest| {
                    let id = Uuid::parse_str(rest.split('<').next().unwrap()).unwrap();
                    (id.as_u128() - 0x8000) as usize
                })
                .collect()
        };
        // (list arguments, whether the edited work comes again at the end)
        let cases = [
            (
                "metadataPrefix=oai_dc&from=2024-03-01&until=2024-03-31",
                false,
            ),
            ("metadataPrefix=oai_dc&until=2024-03-31", false),
            (
                "metadataPrefix=marcxml&from=2024-03-01&until=2024-03-31",
                false,
            ),
            ("metadataPrefix=oai_dc&from=2024-03-01", true),
            ("metadataPrefix=oai_dc", true),
        ];
        for (arguments, comes_again) in cases {
            let state = state();
            let mut seen = Vec::new();
            let mut query = format!("verb=ListIdentifiers&{arguments}");
            let mut pages = 0;
            loop {
                let body = oai_bodies(state.clone(), &[&query]).await.remove(0);
                seen.extend(identifiers(&body));
                pages += 1;
                if pages == 1 {
                    // Work 10 was on the first page. Editing it moves it to
                    // April: out of an `until` range, and to the end of the
                    // list otherwise.
                    assert!(seen.contains(&10), "{arguments}");
                    state
                        .updated_overrides
                        .lock()
                        .expect("overrides")
                        .insert(work_id(10).to_string(), "2024-04-15T09:00:00Z".to_string());
                }
                let Some(token) = extract_resumption_token(&body) else {
                    break;
                };
                query = format!("verb=ListIdentifiers&resumptionToken={token}");
                assert!(pages < 10, "{arguments}: the harvest does not end");
            }

            // Counting rows, the second page would have begun at work 52.
            let mut expected: Vec<usize> = (1..=120).collect();
            if comes_again {
                expected.push(10);
            }
            assert_eq!(seen, expected, "{arguments}");
            assert_eq!(pages, 3, "{arguments}");
        }
    }

    #[actix_web::test]
    async fn a_repository_with_no_exposed_publisher_serves_nothing() {
        let exposed = OaiService::oai_identifier(exposed_work_id());
        let get_record = format!("verb=GetRecord&metadataPrefix=oai_dc&identifier={exposed}");
        let bodies = oai_bodies(
            gated_graphql_state(false),
            &[
                "verb=ListIdentifiers&metadataPrefix=oai_dc",
                "verb=ListRecords&metadataPrefix=oai_dc",
                "verb=ListRecords&metadataPrefix=marcxml",
                "verb=ListSets",
                &get_record,
                "verb=Identify",
            ],
        )
        .await;

        // Thoth's API reads an empty publisher list as every publisher, so
        // these would list all three works if the gate sent one.
        for body in &bodies[..3] {
            assert!(body.contains("<error code=\"noRecordsMatch\">"), "{body}");
            assert!(!body.contains("<identifier>"), "{body}");
        }
        assert!(bodies[3].contains("<error code=\"noSetHierarchy\">"));
        assert!(bodies[4].contains("<error code=\"idDoesNotExist\">"));
        assert!(bodies[5].contains(&format!(
            "<earliestDatestamp>{EMPTY_REPOSITORY_DATESTAMP}</earliestDatestamp>"
        )));
    }

    #[::core::prelude::v1::test]
    fn a_status_code_inside_other_text_is_not_a_transient_failure() {
        // A UUID or a count that happens to contain "503" is not a status.
        let error = ThothError::RequestError(
            "GraphQL errors: [{\"message\":\"bad id 00000000-0000-0000-0000-000000000503\"}]"
                .to_string(),
        );
        assert!(!is_transient_upstream_error(&error));
        assert!(is_transient_upstream_error(&ThothError::RequestError(
            "GraphQL 503: unavailable".to_string()
        )));
        assert!(is_transient_upstream_error(&ThothError::RequestError(
            "Export 502: bad gateway".to_string()
        )));
    }
}
