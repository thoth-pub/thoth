mod parameters;
// GraphQLQuery derive macro breaks this linting rule - ignore while awaiting fix
#[allow(clippy::derive_partial_eq_without_eq)]
mod queries;

pub use crate::parameters::QueryParameters;
use crate::parameters::{WorkQueryVariables, WorksQueryVariables};
pub use crate::queries::work_query::*;
use crate::queries::{
    oai_book_count_query, oai_books_query, oai_earliest_works_updated_query,
    oai_latest_works_updated_query, oai_pmh_publishers_query, oai_work_count_query,
    oai_work_scope_query, oai_works_query, work_count_query, work_last_updated_query, work_query,
    works_last_updated_query, works_query, OaiBookCountQuery, OaiBooksQuery,
    OaiEarliestWorksUpdatedQuery, OaiLatestWorksUpdatedQuery, OaiPmhPublishersQuery,
    OaiWorkCountQuery, OaiWorkScopeQuery, OaiWorksQuery, WorkCountQuery, WorkLastUpdatedQuery,
    WorkQuery, WorksLastUpdatedQuery, WorksQuery,
};
pub use chrono::NaiveDate;
use graphql_client::GraphQLQuery;
use graphql_client::Response;
use reqwest_middleware::{ClientBuilder, ClientWithMiddleware};
use reqwest_retry::{policies::ExponentialBackoff, RetryTransientMiddleware};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use std::future::Future;
use thoth_api::model::Timestamp;
use thoth_errors::{ThothError, ThothResult};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publisher {
    pub publisher_id: Uuid,
    pub publisher_name: String,
}

/// How the OAI-PMH repository treats a work, by its status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OaiWorkStatus {
    /// `ACTIVE` or `SUPERSEDED`: served as a record (a replaced edition is
    /// still published and citable).
    Live,
    /// `WITHDRAWN`: announced as a deleted record.
    Withdrawn,
    /// Any other status: not in the repository.
    NotServed,
}

/// What the OAI-PMH repository needs to decide whether one work is exposed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OaiWorkScope {
    pub publisher_id: Uuid,
    pub status: OaiWorkStatus,
    /// Whether Thoth recognises the work's licence as open (`licenseIsOpen`).
    pub license_is_open: bool,
    pub updated_at_with_relations: Timestamp,
}

/// The position of one work in the OAI-PMH lists, which are ordered by
/// `updatedAtWithRelations` and then `workId`, both ascending.
///
/// Positions compare in that order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct OaiWorkCursor {
    pub updated_at_with_relations: Timestamp,
    pub work_id: Uuid,
}

impl OaiWorkCursor {
    /// The position before every work.
    pub fn start() -> Self {
        Self {
            updated_at_with_relations: Timestamp::default(),
            work_id: Uuid::nil(),
        }
    }
}

/// Maximum number of allowed request retries attempts.
const MAX_REQUEST_RETRIES: u32 = 5;

type HttpFuture = Result<reqwest::Response, reqwest_middleware::Error>;

/// A GraphQL `ThothClient` to query metadata
pub struct ThothClient {
    graphql_endpoint: String,
    http_client: ClientWithMiddleware,
}

impl ThothClient {
    /// Constructs a new `ThothClient`
    pub fn new(graphql_endpoint: String) -> Self {
        let retry_policy =
            ExponentialBackoff::builder().build_with_max_retries(MAX_REQUEST_RETRIES);
        let http_client = ClientBuilder::new(reqwest::Client::new())
            .with(RetryTransientMiddleware::new_with_policy(retry_policy))
            .build();
        ThothClient {
            graphql_endpoint,
            http_client,
        }
    }

    async fn post_request<T: Serialize + ?Sized>(
        &self,
        request_body: &T,
    ) -> impl Future<Output = HttpFuture> {
        self.http_client
            .post(&self.graphql_endpoint)
            .json(&request_body)
            .send()
    }

    async fn parse_graphql_response<T: DeserializeOwned>(
        &self,
        res: reqwest::Response,
    ) -> ThothResult<Response<T>> {
        let status = res.status();
        let bytes = res.bytes().await?;
        if !status.is_success() {
            return Err(ThothError::RequestError(format!(
                "GraphQL {}: {}",
                status.as_u16(),
                String::from_utf8_lossy(&bytes)
            )));
        }
        let value: Value = serde_json::from_slice(&bytes)?;

        if let Some(errors) = value.get("errors") {
            return Err(ThothError::RequestError(format!(
                "GraphQL errors: {errors}"
            )));
        }

        match value.get("data") {
            None => Err(ThothError::RequestError(
                "GraphQL response missing data field".to_string(),
            )),
            Some(data) if data.is_null() => Err(ThothError::RequestError(
                "GraphQL response data is null".to_string(),
            )),
            _ => serde_json::from_value(value).map_err(Into::into),
        }
    }

    /// Get a `Work` from Thoth given its `work_id`
    ///
    /// # Errors
    ///
    /// This method fails if the `work_id` was not found
    /// or if there was an error while sending the request
    ///
    /// # Example
    ///
    /// ```no_run
    /// # use thoth_errors::ThothResult;
    /// # use thoth_client::{QueryParameters, ThothClient, Work};
    /// # use uuid::Uuid;
    ///
    /// # async fn run() -> ThothResult<Work> {
    /// let thoth_client = ThothClient::new("https://api.thoth.pub/graphql".to_string());
    /// let work_id = Uuid::parse_str("00000000-0000-0000-AAAA-000000000001")?;
    /// let work = thoth_client.get_work(work_id, QueryParameters::new()).await?;
    /// # Ok(work)
    /// # }
    /// ```
    pub async fn get_work(&self, work_id: Uuid, parameters: QueryParameters) -> ThothResult<Work> {
        let variables: work_query::Variables = WorkQueryVariables::new(work_id, parameters).into();
        let request_body = WorkQuery::build_query(variables);
        let res = self.post_request(&request_body).await.await?;
        let response_body: Response<work_query::ResponseData> =
            self.parse_graphql_response(res).await?;
        match response_body.data {
            Some(data) => Ok(data.work),
            None => Err(ThothError::EntityNotFound),
        }
    }

    /// Get a list of `Work`s from Thoth
    ///
    /// # Errors
    ///
    /// This method fails if there was an error while sending the request
    ///
    /// # Example
    ///
    /// ```no_run
    /// # use thoth_errors::ThothResult;
    /// # use thoth_client::{QueryParameters, ThothClient, Work};
    /// # use uuid::Uuid;
    ///
    /// # async fn run() -> ThothResult<Vec<Work>> {
    /// let thoth_client = ThothClient::new("https://api.thoth.pub/graphql".to_string());
    /// let publisher_id = Uuid::parse_str("00000000-0000-0000-AAAA-000000000001")?;
    /// let works = thoth_client.get_works(Some(vec![publisher_id]), 100, 0, QueryParameters::new()).await?;
    /// # Ok(works)
    /// # }
    /// ```
    pub async fn get_works(
        &self,
        publishers: Option<Vec<Uuid>>,
        limit: i64,
        offset: i64,
        parameters: QueryParameters,
    ) -> ThothResult<Vec<Work>> {
        let variables: works_query::Variables =
            WorksQueryVariables::new(publishers, limit, offset, parameters).into();
        let request_body = WorksQuery::build_query(variables);
        let res = self.post_request(&request_body).await.await?;
        let response_body: Response<works_query::ResponseData> =
            self.parse_graphql_response(res).await?;
        match response_body.data {
            Some(data) => Ok(data.works.iter().map(|w| w.clone().into()).collect()), // convert works_query::Work into work_query::Work
            None => Err(ThothError::EntityNotFound),
        }
    }

    /// Get the number of `Work`s in Thoth
    ///
    /// # Errors
    ///
    /// This method fails if there was an error while sending the request
    ///
    /// # Example
    ///
    /// ```no_run
    /// # use thoth_errors::ThothResult;
    /// # use thoth_client::ThothClient;
    /// # use uuid::Uuid;
    ///
    /// # async fn run() -> ThothResult<i64> {
    /// let thoth_client = ThothClient::new("https://api.thoth.pub/graphql".to_string());
    /// let publisher_id = Uuid::parse_str("00000000-0000-0000-AAAA-000000000001")?;
    /// let work_count = thoth_client.get_work_count(Some(vec![publisher_id])).await?;
    /// # Ok(work_count)
    /// # }
    /// ```
    pub async fn get_work_count(&self, publishers: Option<Vec<Uuid>>) -> ThothResult<i64> {
        let variables = work_count_query::Variables { publishers };
        let request_body = WorkCountQuery::build_query(variables);
        let res = self.post_request(&request_body).await.await?;
        let response_body: Response<work_count_query::ResponseData> =
            self.parse_graphql_response(res).await?;
        match response_body.data {
            Some(data) => Ok(data.work_count),
            None => Err(ThothError::EntityNotFound),
        }
    }

    /// Get the `updated_at_with_relations` date of a `Work` in Thoth
    ///
    /// # Errors
    ///
    /// This method fails if there was an error while sending the request
    ///
    /// # Example
    ///
    /// ```no_run
    /// # use thoth_api::model::Timestamp;
    /// # use thoth_errors::ThothResult;
    /// # use thoth_client::{ThothClient, NaiveDate};
    /// # use uuid::Uuid;
    ///
    /// # async fn run() -> ThothResult<Timestamp> {
    /// let thoth_client = ThothClient::new("https://api.thoth.pub/graphql".to_string());
    /// let work_id = Uuid::parse_str("00000000-0000-0000-AAAA-000000000001")?;
    /// let work_last_updated = thoth_client.get_work_last_updated(work_id).await?;
    /// # Ok(work_last_updated)
    /// # }
    /// ```
    pub async fn get_work_last_updated(&self, work_id: Uuid) -> ThothResult<Timestamp> {
        let variables = work_last_updated_query::Variables { work_id };
        let request_body = WorkLastUpdatedQuery::build_query(variables);
        let res = self.post_request(&request_body).await.await?;
        let response_body: Response<work_last_updated_query::ResponseData> =
            self.parse_graphql_response(res).await?;
        match response_body.data {
            Some(data) => Ok(data.work.updated_at_with_relations),
            None => Err(ThothError::EntityNotFound),
        }
    }

    /// Get the last `updated_at_with_relations` date of published `Work`s in Thoth
    ///
    /// # Errors
    ///
    /// This method fails if there was an error while sending the request
    ///
    /// # Example
    ///
    /// ```no_run
    /// # use thoth_api::model::Timestamp;
    /// # use thoth_errors::ThothResult;
    /// # use thoth_client::{ThothClient, NaiveDate};
    /// # use uuid::Uuid;
    ///
    /// # async fn run() -> ThothResult<Timestamp> {
    /// let thoth_client = ThothClient::new("https://api.thoth.pub/graphql".to_string());
    /// let publisher_id = Uuid::parse_str("00000000-0000-0000-AAAA-000000000001")?;
    /// let work_last_updated = thoth_client.get_works_last_updated(Some(vec![publisher_id])).await?;
    /// # Ok(work_last_updated)
    /// # }
    /// ```
    pub async fn get_works_last_updated(
        &self,
        publishers: Option<Vec<Uuid>>,
    ) -> ThothResult<Timestamp> {
        let variables = works_last_updated_query::Variables { publishers };
        let request_body = WorksLastUpdatedQuery::build_query(variables);
        let res = self.post_request(&request_body).await.await?;
        let response_body: Response<works_last_updated_query::ResponseData> =
            self.parse_graphql_response(res).await?;
        match response_body.data {
            Some(data) => {
                if let Some(work) = data.works.first() {
                    Ok(work.updated_at_with_relations)
                } else {
                    Err(ThothError::EntityNotFound)
                }
            }
            None => Err(ThothError::EntityNotFound),
        }
    }

    /// One page of the works that come after `after`, oldest change first.
    /// `updated_before` leaves out works updated at or after that time.
    ///
    /// Pages follow one another by passing the position of the last work
    /// returned, so no unchanged work is skipped when others are updated
    /// between two pages.
    pub async fn get_oai_works(
        &self,
        publishers: Option<Vec<Uuid>>,
        limit: i64,
        parameters: QueryParameters,
        after: OaiWorkCursor,
        updated_before: Option<Timestamp>,
    ) -> ThothResult<Vec<Work>> {
        let mut variables: oai_works_query::Variables =
            WorksQueryVariables::new(publishers, limit, 0, parameters).into();
        variables.after = oai_works_query::WorkListPositionInput {
            updated_at_with_relations: after.updated_at_with_relations,
            work_id: after.work_id,
        };
        variables.updated_at_with_relations =
            updated_before.map(|timestamp| oai_works_query::TimeExpression {
                timestamp,
                expression: oai_works_query::Expression::LESS_THAN,
            });
        let request_body = OaiWorksQuery::build_query(variables);
        let res = self.post_request(&request_body).await.await?;
        let response_body: Response<oai_works_query::ResponseData> =
            self.parse_graphql_response(res).await?;
        match response_body.data {
            Some(data) => Ok(data.works.into_iter().map(Into::into).collect()),
            None => Err(ThothError::EntityNotFound),
        }
    }

    /// One page of the books that come after `after`, oldest change first.
    /// `updated_before` leaves out books updated at or after that time.
    ///
    /// Pages follow one another by passing the position of the last work
    /// returned, so no unchanged work is skipped when others are updated
    /// between two pages.
    pub async fn get_oai_books(
        &self,
        publishers: Option<Vec<Uuid>>,
        limit: i64,
        parameters: QueryParameters,
        after: OaiWorkCursor,
        updated_before: Option<Timestamp>,
    ) -> ThothResult<Vec<Work>> {
        let mut variables: oai_books_query::Variables =
            WorksQueryVariables::new(publishers, limit, 0, parameters).into();
        variables.after = oai_books_query::WorkListPositionInput {
            updated_at_with_relations: after.updated_at_with_relations,
            work_id: after.work_id,
        };
        variables.updated_at_with_relations =
            updated_before.map(|timestamp| oai_books_query::TimeExpression {
                timestamp,
                expression: oai_books_query::Expression::LESS_THAN,
            });
        let request_body = OaiBooksQuery::build_query(variables);
        let res = self.post_request(&request_body).await.await?;
        let response_body: Response<oai_books_query::ResponseData> =
            self.parse_graphql_response(res).await?;
        match response_body.data {
            Some(data) => Ok(data.books.into_iter().map(Into::into).collect()),
            None => Err(ThothError::EntityNotFound),
        }
    }

    pub async fn get_oai_work_count(&self, publishers: Option<Vec<Uuid>>) -> ThothResult<i64> {
        let variables = oai_work_count_query::Variables { publishers };
        let request_body = OaiWorkCountQuery::build_query(variables);
        let res = self.post_request(&request_body).await.await?;
        let response_body: Response<oai_work_count_query::ResponseData> =
            self.parse_graphql_response(res).await?;
        match response_body.data {
            Some(data) => Ok(data.work_count),
            None => Err(ThothError::EntityNotFound),
        }
    }

    pub async fn get_oai_book_count(&self, publishers: Option<Vec<Uuid>>) -> ThothResult<i64> {
        let variables = oai_book_count_query::Variables { publishers };
        let request_body = OaiBookCountQuery::build_query(variables);
        let res = self.post_request(&request_body).await.await?;
        let response_body: Response<oai_book_count_query::ResponseData> =
            self.parse_graphql_response(res).await?;
        match response_body.data {
            Some(data) => Ok(data.book_count),
            None => Err(ThothError::EntityNotFound),
        }
    }

    /// The newest `updatedAtWithRelations` of the publishers' active works,
    /// or `None` when they have none.
    pub async fn get_oai_latest_works_updated(
        &self,
        publishers: Vec<Uuid>,
    ) -> ThothResult<Option<Timestamp>> {
        // The API reads an empty publisher list as every publisher.
        if publishers.is_empty() {
            return Ok(None);
        }
        let request_body =
            OaiLatestWorksUpdatedQuery::build_query(oai_latest_works_updated_query::Variables {
                publishers: Some(publishers),
            });
        let res = self.post_request(&request_body).await.await?;
        let response_body: Response<oai_latest_works_updated_query::ResponseData> =
            self.parse_graphql_response(res).await?;
        match response_body.data {
            Some(data) => Ok(data
                .works
                .first()
                .map(|work| work.updated_at_with_relations)),
            None => Err(ThothError::EntityNotFound),
        }
    }

    /// The oldest `updatedAtWithRelations` of the publishers' active works,
    /// or `None` when they have none.
    pub async fn get_oai_earliest_works_updated(
        &self,
        publishers: Vec<Uuid>,
    ) -> ThothResult<Option<Timestamp>> {
        // The API reads an empty publisher list as every publisher.
        if publishers.is_empty() {
            return Ok(None);
        }
        let request_body = OaiEarliestWorksUpdatedQuery::build_query(
            oai_earliest_works_updated_query::Variables {
                publishers: Some(publishers),
            },
        );
        let res = self.post_request(&request_body).await.await?;
        let response_body: Response<oai_earliest_works_updated_query::ResponseData> =
            self.parse_graphql_response(res).await?;
        match response_body.data {
            Some(data) => Ok(data
                .works
                .first()
                .map(|work| work.updated_at_with_relations)),
            None => Err(ThothError::EntityNotFound),
        }
    }

    /// The publishers whose works the OAI-PMH repository exposes (package
    /// grants `OAI_PMH` and the `OAI_PMH` platform is enabled).
    pub async fn get_oai_pmh_publishers(&self) -> ThothResult<Vec<Publisher>> {
        let request_body =
            OaiPmhPublishersQuery::build_query(oai_pmh_publishers_query::Variables {});
        let res = self.post_request(&request_body).await.await?;
        let response_body: Response<oai_pmh_publishers_query::ResponseData> =
            self.parse_graphql_response(res).await?;
        match response_body.data {
            Some(data) => Ok(data
                .oai_pmh_publishers
                .into_iter()
                .map(|publisher| Publisher {
                    publisher_id: publisher.publisher_id,
                    publisher_name: publisher.publisher_name,
                })
                .collect()),
            None => Err(ThothError::EntityNotFound),
        }
    }

    /// The publisher, status, licence openness and datestamp of one work.
    pub async fn get_oai_work_scope(&self, work_id: Uuid) -> ThothResult<OaiWorkScope> {
        let request_body =
            OaiWorkScopeQuery::build_query(oai_work_scope_query::Variables { work_id });
        let res = self.post_request(&request_body).await.await?;
        let response_body: Response<oai_work_scope_query::ResponseData> =
            self.parse_graphql_response(res).await?;
        match response_body.data {
            Some(data) => Ok(OaiWorkScope {
                publisher_id: data.work.imprint.publisher.publisher_id,
                status: match data.work.work_status {
                    oai_work_scope_query::WorkStatus::ACTIVE
                    | oai_work_scope_query::WorkStatus::SUPERSEDED => OaiWorkStatus::Live,
                    oai_work_scope_query::WorkStatus::WITHDRAWN => OaiWorkStatus::Withdrawn,
                    _ => OaiWorkStatus::NotServed,
                },
                license_is_open: data.work.license_is_open,
                updated_at_with_relations: data.work.updated_at_with_relations,
            }),
            None => Err(ThothError::EntityNotFound),
        }
    }
}
