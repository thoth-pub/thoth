//! GraphQL types of the Release R emission commands (R1, spec section 12).
//! Reasons, authorities and outcomes are audit text: the API server's access log omits any request
//! body that names these fields (`async_event::commands`, `executor::access_log_omits_body`).

use juniper::{GraphQLInputObject, GraphQLObject};

use crate::model::async_event::commands::{EmissionKindState, EmissionOutcome};
use crate::model::Uuid;

#[derive(GraphQLInputObject, Debug, Clone)]
#[graphql(
    description = "Switch emission of the named event kinds on or off. A start is followed by the arm in a second command"
)]
pub struct SwitchAsyncEmissionInput {
    #[graphql(description = "Idempotency key; the same id with different input is refused")]
    pub request_id: Uuid,
    #[graphql(description = "Event kinds, for example WORK_CHANGED and WORK_DELETED")]
    pub kinds: Vec<String>,
    #[graphql(description = "True to start emission, false to stop it")]
    pub enabled: bool,
    #[graphql(description = "Who authorises this change; non-blank")]
    pub authority: String,
    #[graphql(description = "Why; non-blank, at most 2000 characters")]
    pub reason: String,
    #[graphql(
        description = "Required to stop a kind while an open epoch consumes it; records the gap"
    )]
    pub gap_authority: Option<String>,
}

#[derive(GraphQLInputObject, Debug, Clone)]
#[graphql(
    description = "Record a period in which writes of a kind may have committed without events"
)]
pub struct RecordAsyncEmissionGapInput {
    pub request_id: Uuid,
    pub kinds: Vec<String>,
    #[graphql(
        description = "SWITCH_STOP, TRIGGER_DISABLED, REPLICA_ROLE, TRUNCATE, RESTORE or OTHER"
    )]
    pub cause: String,
    #[graphql(description = "When the gap began, an ISO 8601 timestamp")]
    pub from_at: String,
    pub authority: String,
    pub reason: String,
}

#[derive(GraphQLInputObject, Debug, Clone)]
#[graphql(description = "Close a recorded emission gap")]
pub struct CloseAsyncEmissionGapInput {
    pub request_id: Uuid,
    pub gap_id: Uuid,
    #[graphql(
        description = "The authority's assertion that every administrative session of the gap has ended; required to close gaps other than SWITCH_STOP and TRIGGER_DISABLED"
    )]
    pub assertion: bool,
    pub authority: String,
    pub reason: String,
}

#[derive(GraphQLInputObject, Debug, Clone)]
#[graphql(
    description = "Re-emit WORK_CHANGED for the named works, at most 1000, to cover an emission gap"
)]
pub struct ReemitAsyncWorkEventsInput {
    pub request_id: Uuid,
    pub work_ids: Vec<Uuid>,
    pub authority: String,
    pub reason: String,
}

#[derive(GraphQLObject, Debug, Clone)]
#[graphql(description = "The stored outcome of an emission command")]
pub struct AsyncEmissionCommandResult {
    #[graphql(description = "APPLIED or REFUSED")]
    pub outcome: String,
    #[graphql(description = "A stable code such as OK or EMISSION_FLOOR_NOT_SETTLED")]
    pub code: Option<String>,
    #[graphql(description = "Whether the same command may succeed later with a new request id")]
    pub retryable: bool,
    #[graphql(description = "Command-specific result as a JSON string")]
    pub result: String,
}

impl From<EmissionOutcome> for AsyncEmissionCommandResult {
    fn from(outcome: EmissionOutcome) -> Self {
        Self {
            outcome: outcome.outcome,
            code: outcome.code,
            retryable: outcome.retryable.unwrap_or(false),
            result: outcome.result.to_string(),
        }
    }
}

#[derive(GraphQLObject, Debug, Clone)]
#[graphql(description = "Emission state of one event kind")]
pub struct AsyncEmissionKindState {
    pub event_kind: String,
    pub emission_enabled: bool,
    #[graphql(description = "Whether the arm has stored a floor")]
    pub floor_set: bool,
    #[graphql(description = "Whether every writer older than the floor has ended")]
    pub floor_settled: bool,
    #[graphql(description = "Whether every trigger of the emitter is installed and enabled")]
    pub emitter_installed: bool,
    #[graphql(description = "Recorded gaps not yet covered")]
    pub uncovered_gaps: i32,
    #[graphql(description = "Inbox events of this kind, counted up to 10000")]
    pub inbox_depth: i32,
    #[graphql(description = "Seconds since the oldest unclassified event of this kind arrived")]
    pub oldest_inbox_age_seconds: Option<f64>,
}

impl From<EmissionKindState> for AsyncEmissionKindState {
    fn from(state: EmissionKindState) -> Self {
        Self {
            event_kind: state.event_kind,
            emission_enabled: state.emission_enabled,
            floor_set: state.floor_set,
            floor_settled: state.floor_settled,
            emitter_installed: state.emitter_installed,
            uncovered_gaps: i32::try_from(state.uncovered_gaps).unwrap_or(i32::MAX),
            inbox_depth: i32::try_from(state.inbox_depth_capped).unwrap_or(i32::MAX),
            oldest_inbox_age_seconds: state.oldest_inbox_age_seconds,
        }
    }
}
