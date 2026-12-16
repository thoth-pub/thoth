pub mod model;
pub mod types;

#[cfg(test)]
mod async_job_tests;
mod dataloader;
#[cfg(test)]
mod distribution_platform_tests;
pub mod document_limits;
#[cfg(test)]
mod identity_tests;
#[cfg(all(test, feature = "backend"))]
mod metric_citation_read_tests;
#[cfg(all(test, feature = "backend"))]
mod metric_citation_write_tests;
#[cfg(test)]
mod metric_coverage_run_tests;
#[cfg(test)]
mod metric_dashboard_tests;
#[cfg(test)]
mod metric_identifier_quarantine_reconciliation_tests;
#[cfg(test)]
mod metric_ingestion_lifecycle_tests;
#[cfg(test)]
mod metric_registry_tests;
#[cfg(test)]
mod metric_rollup_tests;
#[cfg(test)]
mod metric_source_registry_tests;
#[cfg(test)]
mod metric_widget_tests;
mod mutation;
mod mutation_guard;
#[cfg(test)]
mod mutation_guard_tests;
mod query;
pub mod scalars;
#[cfg(all(test, feature = "backend"))]
pub(crate) mod sdl_support;
#[cfg(test)]
mod service_configuration_tests;
#[cfg(test)]
mod work_filter_options_tests;

pub use juniper::http::GraphQLRequest;

pub use model::Context;
pub use mutation::MutationRoot;
pub use mutation_guard::MutationGuardMode;
pub use query::QueryRoot;

use juniper::{http::GraphQLResponse, EmptySubscription, RootNode};

pub type Schema = RootNode<QueryRoot, MutationRoot, EmptySubscription<Context>>;

pub fn create_schema() -> Schema {
    Schema::new(QueryRoot {}, MutationRoot {}, EmptySubscription::new())
}

/// Run the central mutation request guard for one GraphQL request.
///
/// The guard is an independent request-acceptance concern. DataLoader
/// availability is request-local and does not depend on `OFF`, `OBSERVE`, or
/// `ENFORCE` (`ADR-0007` invariant 13).
///
/// Call this at the GraphQL request boundary, **before** ordinary
/// `GraphQLRequest::execute`. It does not replace `execute`, and it makes no
/// authorization decision.
pub fn run_mutation_guard(
    mode: MutationGuardMode,
    request: &GraphQLRequest,
    schema: &Schema,
) -> Option<GraphQLResponse<juniper::DefaultScalarValue>> {
    let decision = mutation_guard::evaluate(mode, request, schema);

    if let Some(event) = &decision.event {
        mutation_guard::emit_event(event);
    }

    match decision.outcome {
        mutation_guard::GuardOutcome::Proceed => None,
        mutation_guard::GuardOutcome::Reject { collisions } => {
            let positions = mutation_guard::collision_positions(request, schema, &collisions);
            Some(mutation_guard::rejection_response(&collisions, positions))
        }
    }
}

/// Check one GraphQL request against the document size limits.
///
/// Call this at the GraphQL request boundary, **before** anything parses the
/// document: the mutation guard and `GraphQLRequest::execute` both do. It
/// returns the response for a document over a limit, and `None` otherwise.
pub fn check_document_limits(
    request: &GraphQLRequest,
) -> Option<GraphQLResponse<juniper::DefaultScalarValue>> {
    let (limit, position) = document_limits::check_document(&request.query)?;
    log::warn!("GraphQL document refused: over the {limit:?} limit");
    Some(document_limits::rejection_response(limit, position))
}

#[cfg(test)]
mod tests;
