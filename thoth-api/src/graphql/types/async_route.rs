//! GraphQL inputs of the Release R route commands (R2, spec section 12). Reasons and authorities
//! are audit text: the access log omits any request body that names these fields
//! (`executor::ASYNC_ROUTE_FIELD_MARKERS`).

use juniper::GraphQLInputObject;

use crate::model::Uuid;

#[derive(GraphQLInputObject, Debug, Clone)]
#[graphql(description = "Register a route: a consumer of one event kind, owned by a domain")]
pub struct RegisterAsyncRouteInput {
    #[graphql(description = "Idempotency key; the same id with different input is refused")]
    pub request_id: Uuid,
    pub route_key: String,
    pub owning_domain: String,
    pub consumer_identity: String,
    pub authority: String,
    pub reason: String,
}

#[derive(GraphQLInputObject, Debug, Clone)]
#[graphql(description = "Create a revision of a route")]
pub struct CreateAsyncRouteRevisionInput {
    pub request_id: Uuid,
    pub route_key: String,
    pub consumed_event_kind: String,
    #[graphql(description = "Accepted payload versions of the consumed event kind")]
    pub accepted_versions: Vec<i32>,
    pub job_kind: String,
    pub materializer_contract_version: i32,
    #[graphql(description = "Compatibility policy identity, with its version")]
    pub compat_policy_id: Option<String>,
    pub compat_policy_version: Option<i32>,
    pub authority: String,
    pub reason: String,
}

#[derive(GraphQLInputObject, Debug, Clone)]
#[graphql(description = "Open or transition the epoch of a route to a revision")]
pub struct AsyncRouteEpochInput {
    pub request_id: Uuid,
    pub route_key: String,
    pub revision_id: Uuid,
    pub deployment_ref: String,
    pub authority: String,
    pub reason: String,
}

#[derive(GraphQLInputObject, Debug, Clone)]
#[graphql(description = "Close the open epoch of a route, or retire a route")]
pub struct AsyncRouteBoundaryInput {
    pub request_id: Uuid,
    pub route_key: String,
    pub authority: String,
    pub reason: String,
}

#[derive(GraphQLInputObject, Debug, Clone)]
#[graphql(description = "Withdraw a revision, with the plan that covers its anomalies")]
pub struct WithdrawAsyncRouteRevisionInput {
    pub request_id: Uuid,
    pub route_key: String,
    pub revision_id: Uuid,
    #[graphql(
        description = "A JSON array of {event_id, type, authority, reason} entries, one per event the plan covers"
    )]
    pub plan: String,
    pub authority: String,
    pub reason: String,
}
