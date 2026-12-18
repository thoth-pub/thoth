use crate::model::Date;
use crate::model::Uuid;
use juniper::{FieldError, FieldResult};

use crate::graphql::types::async_event::{
    AsyncEmissionCommandResult, CloseAsyncEmissionGapInput, RecordAsyncEmissionGapInput,
    ReemitAsyncWorkEventsInput, SwitchAsyncEmissionInput,
};
use crate::graphql::types::async_job::{
    AsyncJob, AsyncJobClaimField, AsyncJobClaimInput, AsyncJobClaimResult, AsyncJobCommandInput,
    AsyncJobCommandResult, AsyncJobLeaseRenewal, ClaimAsyncJobsInput, CompleteAsyncJobInput,
    FailAsyncJobInput, MarkAsyncJobEffectConfirmedInput, RenewAsyncJobLeaseInput,
    ResolveAsyncJobReconciliationAsStaffInput, ResolveAsyncJobReconciliationInput,
    WaitAsyncJobInput,
};
use crate::graphql::types::async_route::{
    AsyncRouteBoundaryInput, AsyncRouteEpochInput, CreateAsyncRouteRevisionInput,
    RegisterAsyncRouteInput, WithdrawAsyncRouteRevisionInput,
};
use crate::graphql::Context;
use crate::markup::{convert_to_jats, ConversionLimit, MarkupFormat};
use crate::model::{
    additional_resource::{
        AdditionalResource, AdditionalResourcePolicy, NewAdditionalResource,
        PatchAdditionalResource, ResourceType,
    },
    affiliation::{Affiliation, AffiliationPolicy, NewAffiliation, PatchAffiliation},
    async_job::{
        cancel_job_command_on, claim_on, claim_reconciliation_on, complete_on,
        executor::authorize_executor, fail_on, mark_effect_confirmed_on, mark_effect_started_on,
        redact_job_diagnostics_command_on, release_on, renew_on, resolve_reconciliation_command_on,
        resolve_reconciliation_on, retry_job_command_on, wait_on, with_engine_transaction,
        StaffActor,
    },
    award::{Award, AwardPolicy, NewAward, PatchAward},
    biography::{Biography, BiographyPolicy, NewBiography, PatchBiography},
    book_review::{BookReview, BookReviewPolicy, NewBookReview, PatchBookReview},
    contact::{Contact, ContactPolicy, NewContact, PatchContact},
    contribution::{Contribution, ContributionPolicy, NewContribution, PatchContribution},
    contributor::{Contributor, ContributorPolicy, NewContributor, PatchContributor},
    endorsement::{Endorsement, EndorsementPolicy, NewEndorsement, PatchEndorsement},
    file::{
        CompleteFileUpload, File, FilePolicy, FileUpload, FileUploadResponse,
        NewAdditionalResourceFileUpload, NewFileUpload, NewFrontcoverFileUpload,
        NewPublicationFileUpload, NewWorkFeaturedVideoFileUpload,
    },
    funding::{Funding, FundingPolicy, NewFunding, PatchFunding},
    imprint::{Imprint, ImprintPolicy, NewImprint, PatchImprint},
    institution::{Institution, InstitutionPolicy, NewInstitution, PatchInstitution},
    issue::{Issue, IssuePolicy, NewIssue, PatchIssue},
    language::{Language, LanguagePolicy, NewLanguage, PatchLanguage},
    location::{Location, LocationPolicy, NewLocation, PatchLocation},
    metric_citation::write::{
        begin_citation_refresh, complete_citation_refresh, submit_citation_batch,
        BeginCitationRefreshInput, CitationBatchResult, CitationRefresh,
        CompleteCitationRefreshInput, SubmitCitationBatchInput,
    },
    metric_coverage_run::{
        crud::rebuild_metric_coverage_runs, verification::verify_metric_coverage_runs,
        MetricCoverageRunRebuildResult, MetricCoverageRunVerificationPage,
    },
    metric_identifier_quarantine_reconciliation::{
        reconcile_metric_identifier_quarantine, MetricIdentifierQuarantineReconciliationBatch,
    },
    metric_import::MetricImport,
    metric_ingestion_lifecycle::{
        begin_metric_import, claim_metric_source_units, complete_metric_import,
        ingest_metric_batch_under_claim, update_metric_source_checkpoint, BeginMetricImportInput,
        ClaimMetricSourceUnitsInput, CompleteMetricImportInput, IngestMetricBatchInput,
        MetricBatchResult, MetricSourceUnitClaim, UpdateMetricSourceCheckpointInput,
    },
    metric_measure::{
        crud::{create_metric_measure, update_metric_measure},
        MetricMeasure, NewMetricMeasure, PatchMetricMeasure,
    },
    metric_native_month::{recompute_metric_native_months, MetricNativeMonthRecomputeResult},
    metric_platform::{
        crud::{create_metric_platform, update_metric_platform},
        MetricPlatform, NewMetricPlatform, PatchMetricPlatform,
    },
    metric_platform_measure::{
        crud::{create_metric_platform_measure, update_metric_platform_measure},
        MetricPlatformMeasure, NewMetricPlatformMeasure, PatchMetricPlatformMeasure,
    },
    metric_rollup_delta::{
        crud::{
            claim_metric_rollup_deltas, complete_metric_rollup_deltas, rebuild_metric_rollup_months,
        },
        rebuild_run::{
            abandon_metric_rollup_month_rebuild, advance_metric_rollup_month_rebuild,
            metric_rollup_month_rebuild_run, start_metric_rollup_month_rebuild,
        },
        verification::verify_metric_rollup_months,
        AbandonMetricRollupMonthRebuildInput, AdvanceMetricRollupMonthRebuildInput,
        CompleteMetricRollupDeltasInput, MetricRollupDeltaClaim, MetricRollupMonthRebuildAdvance,
        MetricRollupMonthRebuildResult, MetricRollupMonthRebuildRun, MetricRollupMonthVerification,
        MetricRollupWatermark, RebuildMetricRollupMonthsInput, StartMetricRollupMonthRebuildInput,
    },
    metric_source::{
        crud::{create_metric_source, update_metric_source},
        MetricSource, NewMetricSource, PatchMetricSource,
    },
    metric_source_account::{
        crud::{
            create_metric_source_account, update_metric_source_account,
            update_metric_source_account_window,
        },
        MetricSourceAccount, MetricSourceAccountWindow, NewMetricSourceAccount,
        PatchMetricSourceAccount,
    },
    metric_source_checkpoint::MetricSourceCheckpoint,
    price::{NewPrice, PatchPrice, Price, PricePolicy},
    publication::{
        NewPublication, PatchPublication, Publication, PublicationPolicy, PublicationProperties,
    },
    publisher::{NewPublisher, PatchPublisher, Publisher, PublisherPolicy},
    publisher_service_configuration::{
        crud::replace_publisher_service_configuration, PublisherServiceConfiguration,
        PublisherServiceConfigurationSource, ReplacePublisherServiceConfigurationInput,
        ServiceConfigurationWriteContext,
    },
    r#abstract::{Abstract, AbstractPolicy, NewAbstract, PatchAbstract},
    reference::{NewReference, PatchReference, Reference, ReferencePolicy},
    series::{NewSeries, PatchSeries, Series, SeriesPolicy},
    subject::{NewSubject, PatchSubject, Subject, SubjectPolicy},
    title::{convert_title_to_jats, NewTitle, PatchTitle, Title, TitlePolicy},
    work::{NewWork, PatchWork, Work, WorkPolicy},
    work_featured_video::{
        NewWorkFeaturedVideo, PatchWorkFeaturedVideo, WorkFeaturedVideo, WorkFeaturedVideoPolicy,
    },
    work_relation::{NewWorkRelation, PatchWorkRelation, WorkRelation, WorkRelationPolicy},
    Crud, Reorder,
};
use crate::policy::{
    CreatePolicy, DeletePolicy, MovePolicy, PolicyContext, UpdatePolicy, UserAccess,
};
use crate::storage::{
    additional_resource_cleanup_plan, build_cdn_url, copy_temp_object_to_final, delete_object,
    head_object, probe_video_dimensions, publication_cleanup_plan, reconcile_replaced_object,
    run_cleanup_plan_sync, temp_key, work_cleanup_plan, work_featured_video_cleanup_plan,
    StorageConfig,
};
use juniper::IntoFieldError;
use thoth_errors::{ThothError, ThothResult};

pub struct MutationRoot;

/// Authorize a service-configuration replacement, build its write context and
/// delegate to the canonical coordinator.
///
/// The resolver's responsibilities are exactly these: authorize, build the write
/// context, call the coordinator and map the result. Every read, validation,
/// lock, write, version bump and audit insert belongs to the coordinator's
/// single transaction.
fn replace_service_configuration(
    context: &Context,
    data: &ReplacePublisherServiceConfigurationInput,
) -> ThothResult<PublisherServiceConfiguration> {
    // Superuser only, denied before the database is touched. There is no
    // self-service configuration path in BE-03: every non-superuser is denied
    // whatever publisher-scoped roles it holds for the target publisher.
    context.require_superuser()?;
    let write_context = ServiceConfigurationWriteContext {
        source: PublisherServiceConfigurationSource::SuperuserApi,
        actor: context.user_id()?,
    };
    replace_publisher_service_configuration(&context.db, &write_context, data)
}

/// Authorize one Metrics registry administration mutation and return the audit
/// actor.
///
/// `MET-WP1-12`'s six registry mutations and three administrative lookups are
/// SUPERUSER only. The check runs **before** the coordinator is called and
/// therefore before any mutation-specific database read, row lock or write, so
/// a denied request leaves both the canonical registry and the audit history
/// untouched and writes nothing to roll back.
///
/// `SUPERUSER` is used here as the existing human/global administration
/// boundary. Publisher users and admins are denied whatever roles they hold for
/// whatever publisher, and machine roles — including `DISSEMINATION_WORKER` —
/// are denied too: package capabilities do not substitute for global
/// administration authority, and no Metrics machine role is introduced by this
/// slice.
///
/// The returned actor is the authenticated principal's repository-authoritative
/// user identity. It is derived, never accepted from the request, so the audit
/// trail cannot be spoofed by a caller.
fn authorize_metric_registry_admin(context: &Context) -> ThothResult<&str> {
    context.require_superuser()?;
    context.user_id()
}

/// Authorize one Metrics rollup application operation and return the claimant.
///
/// `MET-WP4-01`'s two operations require exactly `METRICS_INGEST_SERVICE`.
/// The check runs **before** the coordinator is called, and therefore before
/// any rollup-specific database read, row lock, claim or write, so a denied
/// request leaves the deltas, the projection and the watermark untouched and
/// writes nothing to roll back.
///
/// Nothing else satisfies it. `SUPERUSER` is not a machine-service shortcut,
/// `METRICS_READ_SERVICE` reads and does not ingest, `DISSEMINATION_WORKER`
/// belongs to Publisher Services, and publisher-scoped human roles and
/// anonymous callers hold no Metrics authority at all — under `ADR-0008` none
/// of them acquires this authority by implication, and no third Metrics
/// service role is introduced.
///
/// The returned claimant is the authenticated principal's repository
/// identity. It is derived, never accepted from the request, which is what
/// makes `claimed_by` trustworthy enough to reject a foreign completion.
fn authorize_metric_rollup_service(context: &Context) -> ThothResult<&str> {
    context.require_metrics_ingest_service()?;
    context.user_id()
}

/// Authorize one managed-DRIVER ingestion lifecycle operation.
///
/// `MET-WP2-02`'s five operations require exactly `METRICS_INGEST_SERVICE`,
/// checked here **before** the lifecycle coordinator is called and therefore
/// before any checkpoint, source, import, batch or coverage read, lock, claim
/// or write. `SUPERUSER`, `METRICS_READ_SERVICE`, `DISSEMINATION_WORKER`,
/// publisher-scoped human roles and anonymous callers do not satisfy it. The
/// role authorizes the machine caller only: managed collection additionally
/// requires the pinned publisher's `METRICS_COLLECT` capability, which the
/// coordinator decides from canonical state.
///
/// The returned identity is the authenticated principal, recorded as an
/// import's `created_by`; it is never accepted from the request.
fn authorize_metric_ingestion_lifecycle(context: &Context) -> ThothResult<&str> {
    context.require_metrics_ingest_service()?;
    context.user_id()
}

/// Authorize and run one bounded identifier-quarantine reconciliation sweep.
fn reconcile_identifier_quarantine(
    context: &Context,
    limit: i32,
) -> ThothResult<MetricIdentifierQuarantineReconciliationBatch> {
    let actor = authorize_metric_ingestion_lifecycle(context)?;
    reconcile_metric_identifier_quarantine(&context.db, actor, limit)
}

/// Authorize a rollup claim and delegate to the frontier protocol.
fn claim_rollup_deltas(context: &Context, limit: i32) -> ThothResult<Vec<MetricRollupDeltaClaim>> {
    let claimant = authorize_metric_rollup_service(context)?;
    claim_metric_rollup_deltas(&context.db, claimant, limit)
}

/// Authorize a rollup completion and delegate to the application transaction.
///
/// The resolver's whole responsibility is to authorize, derive the claimant
/// and pass the token through. Every value, dimension, status transition and
/// watermark advance is derived inside the coordinator's single transaction
/// from durable state.
fn complete_rollup_deltas(
    context: &Context,
    data: &CompleteMetricRollupDeltasInput,
) -> ThothResult<MetricRollupWatermark> {
    let claimant = authorize_metric_rollup_service(context)?;
    complete_metric_rollup_deltas(&context.db, claimant, data.claim_token)
}

/// Authorize a monthly verification and delegate to the read-only snapshot.
///
/// `MET-WP4-03A-OPS-02` reuses exactly the rollup service boundary above:
/// the check runs before the verifier is called, and therefore before any
/// rollup-specific database read, so a denied request opens no transaction
/// and reads no rollup state at all.
fn verify_rollup_months(context: &Context) -> ThothResult<MetricRollupMonthVerification> {
    authorize_metric_rollup_service(context)?;
    verify_metric_rollup_months(&context.db)
}

/// Authorize a monthly rebuild and delegate to the self-verifying
/// transaction.
///
/// The resolver authorizes and passes the caller's pinned frontier string
/// through, nothing more. Its validation, the frontier comparison, the
/// state-row lock, every derived row and both independent verifications
/// happen inside the coordinator's single transaction.
fn rebuild_rollup_months(
    context: &Context,
    data: &RebuildMetricRollupMonthsInput,
) -> ThothResult<MetricRollupMonthRebuildResult> {
    authorize_metric_rollup_service(context)?;
    rebuild_metric_rollup_months(&context.db, &data.expected_applied_through_sequence)
}

/// Authorize one coverage-run maintenance operation.
///
/// `MET-WP4-03C-B1`'s two operations require exactly `METRICS_INGEST_SERVICE`,
/// checked here **before** the H1 model is called and therefore before any
/// coverage-run, coverage, import or account read, snapshot, lock or write.
/// `SUPERUSER`, `METRICS_READ_SERVICE`, `DISSEMINATION_WORKER`,
/// publisher-scoped human roles and anonymous callers do not satisfy it, and
/// the denial is rendered by the repository's existing `NO_ACCESS` path, not
/// by the H1-local error boundary.
fn authorize_metric_coverage_run_maintenance(context: &Context) -> Result<(), FieldError> {
    context
        .require_metrics_ingest_service()
        .map(|_| ())
        .map_err(IntoFieldError::into_field_error)
}

/// Authorize a coverage-run verification page and delegate to the read-only
/// snapshot. Every H1-local failure is mapped to its approved public
/// classification by the model's own error boundary.
fn verify_coverage_runs(
    context: &Context,
    after_source_account_id: Option<Uuid>,
    limit: Option<i32>,
) -> FieldResult<MetricCoverageRunVerificationPage> {
    authorize_metric_coverage_run_maintenance(context)?;
    verify_metric_coverage_runs(&context.db, after_source_account_id, limit)
        .map_err(IntoFieldError::into_field_error)
}

/// Authorize a coverage-run rebuild and delegate to the self-verifying
/// transaction. The resolver authorizes and passes the account identity
/// through, nothing more.
fn rebuild_coverage_runs(
    context: &Context,
    source_account_id: Uuid,
) -> FieldResult<MetricCoverageRunRebuildResult> {
    authorize_metric_coverage_run_maintenance(context)?;
    rebuild_metric_coverage_runs(&context.db, source_account_id)
        .map_err(IntoFieldError::into_field_error)
}

/// Authorize and run one async job claim (`THOTH-ASYNC-01-ENGINE-01B`
/// specification section 14.1).
///
/// Authorization comes first, so a refused caller reaches neither the claim
/// memo nor the engine. The executor's domain, risk class, capabilities and
/// revision modes come from the executor map and its principal from the
/// token; the request names only the executor, the kinds, their payload
/// versions and the bounds. The claim then runs through the request's claim
/// memo: the first claim field the executor runs claims, and every later
/// claim field of the request answers from what it stored.
fn run_async_job_claim(
    context: &Context,
    field: AsyncJobClaimField,
    data: &ClaimAsyncJobsInput,
) -> FieldResult<AsyncJobClaimResult> {
    let (profile, principal) = authorize_executor(context)
        .and_then(|profile| Ok((profile, context.user_id()?)))
        .map_err(IntoFieldError::into_field_error)?;
    context.async_job_claims.claim_once(field, data, || {
        let executor = profile.executor(&data.claimed_by, principal);
        data.claim_request()
            .and_then(|request| {
                with_engine_transaction(&context.db, |conn| match field {
                    AsyncJobClaimField::Execution => {
                        claim_on(conn, context.async_registry, &executor, request)
                    }
                    AsyncJobClaimField::Reconciliation => {
                        claim_reconciliation_on(conn, context.async_registry, &executor, request)
                    }
                })
            })
            .map(AsyncJobClaimResult::from)
            .map_err(IntoFieldError::into_field_error)
    })
}

/// Authorize an async job operator command (`THOTH-ASYNC-01-ENGINE-01B`
/// specification section 14.2) and build its staff actor.
///
/// Superuser only, refused before the engine runs: `DISSEMINATION_WORKER`,
/// the Metrics machine roles and every publisher-scoped role are refused.
/// The actor's principal is the authenticated user, never input, and the
/// request ID is always present, so every command is idempotent.
fn authorize_async_command(
    context: &Context,
    reason: &str,
    request_id: Uuid,
) -> ThothResult<StaffActor> {
    context.require_superuser()?;
    Ok(StaffActor {
        principal: context.user_id()?.to_string(),
        reason: reason.to_string(),
        request_id: Some(request_id),
    })
}

#[juniper::graphql_object(Context = Context)]
impl MutationRoot {
    #[graphql(description = "Create a new work with the specified values")]
    fn create_work(
        context: &Context,
        #[graphql(description = "Values for work to be created")] data: NewWork,
    ) -> FieldResult<Work> {
        WorkPolicy::can_create(context, &data, ())?;
        Work::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new publisher with the specified values")]
    fn create_publisher(
        context: &Context,
        #[graphql(description = "Values for publisher to be created")] data: NewPublisher,
    ) -> FieldResult<Publisher> {
        PublisherPolicy::can_create(context, &data, ())?;
        Publisher::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(
        description = "Replace a publisher's complete desired service configuration under optimistic concurrency control. Superuser only. Newly activating an AUTOMATIC_PUSH destination is rejected and rolls back in full, because automatic distribution is not available yet. No change creates a job, and this mutation performs no dissemination."
    )]
    fn replace_publisher_service_configuration(
        context: &Context,
        #[graphql(description = "Complete desired service configuration to store")]
        data: ReplacePublisherServiceConfigurationInput,
    ) -> FieldResult<PublisherServiceConfiguration> {
        replace_service_configuration(context, &data).map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Reconcile up to 50 due unresolved-DOI quarantine rows from current Thoth metadata. Requires exactly METRICS_INGEST_SERVICE. The caller supplies only a bounded limit; all row selection, retry state, authority, canonical identity and outcomes are server-owned."
    )]
    fn reconcile_metric_identifier_quarantine(
        context: &Context,
        #[graphql(description = "Maximum due quarantine rows to attempt, from 1 to 50 inclusive")]
        limit: i32,
    ) -> FieldResult<MetricIdentifierQuarantineReconciliationBatch> {
        reconcile_identifier_quarantine(context, limit).map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Claim the contiguous run of work-day rollup deltas that begins at the durable applied-through frontier, for up to 900 seconds. Requires the METRICS_INGEST_SERVICE role. The limit must be between 1 and 50 inclusive. Every returned row carries the same batch claim token. An empty result means the frontier is exhausted or is currently held by another live claim; the protocol never skips a held or missing position."
    )]
    fn claim_metric_rollup_deltas(
        context: &Context,
        #[graphql(
            description = "How many consecutive work-day deltas to claim, from 1 to 50 inclusive. A value outside that range is rejected and claims nothing"
        )]
        limit: i32,
    ) -> FieldResult<Vec<MetricRollupDeltaClaim>> {
        claim_rollup_deltas(context, limit).map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Apply one claimed rollup delta batch to the work-day projection and advance the durable watermark, in one transaction. Requires the METRICS_INGEST_SERVICE role. The batch is applied whole or not at all: any failure leaves the projection, every delta and the watermark unchanged. Repeating an already-applied token returns the current watermark without writing, so a completion that timed out after committing is safe to retry. A stale, foreign or reclaimed token changes nothing."
    )]
    fn complete_metric_rollup_deltas(
        context: &Context,
        #[graphql(description = "Which claimed rollup delta batch to apply")]
        input: CompleteMetricRollupDeltasInput,
    ) -> FieldResult<MetricRollupWatermark> {
        complete_rollup_deltas(context, &input).map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Verify the six derived rollup projection families (monthly total, monthly country, monthly institution, monthly ambiguity, yearly country, yearly institution) against the state independently derived from metric_rollup_work_day, in one read-only REPEATABLE READ snapshot. Requires the METRICS_INGEST_SERVICE role. Writes nothing and takes no row lock. Returns bounded counts per family and the frontier facts of the coherent snapshot; pending rollup lag above the frontier is reported as such and is not projection corruption. A mismatch never triggers a rebuild automatically."
    )]
    fn verify_metric_rollup_months(
        context: &Context,
    ) -> FieldResult<MetricRollupMonthVerification> {
        verify_rollup_months(context).map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Verify and, when required, rebuild all six derived rollup projection families from the work-day projection at the caller-pinned durable frontier, in one all-or-nothing transaction beneath the rollup state-row lock. Requires the METRICS_INGEST_SERVICE role. A frontier that no longer matches, a work-day row above the frontier, or more than 100000 represented month keys is rejected before any projection row is touched. State whose six families already verify exact is left untouched and returns rebuilt: false without projection writes. Otherwise exactly the four monthly and the two yearly tables are truncated, the monthly projections are replayed in chunks of at most 50 month keys, the yearly country and institution tables are then derived set-wise from the rebuilt monthly state, and all six families are independently verified again before commit; anything short of an exact match, any failure, and more than 120 seconds of server-side elapsed time roll the whole rebuild back. The frontier, the work-day projection, rollup deltas and canonical records are never modified. This is exceptional initial-population or repair maintenance, not a scheduled operation."
    )]
    fn rebuild_metric_rollup_months(
        context: &Context,
        #[graphql(description = "Which durable rollup frontier the rebuild is pinned to")]
        input: RebuildMetricRollupMonthsInput,
    ) -> FieldResult<MetricRollupMonthRebuildResult> {
        rebuild_rollup_months(context, &input).map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Start one resumable monthly rebuild run: REBUILD builds the six derived rollup projection families range by range and then verifies them page by page, VERIFY only verifies them and never writes a projection row. Requires the METRICS_INGEST_SERVICE role. The run records the durable rollup frontier at its start and its durable position. At most one run is open: starting while one is open fails METRIC_REBUILD_RUN_OPEN. The caller drives every step with advanceMetricRollupMonthRebuild; Thoth never advances a run on its own."
    )]
    fn start_metric_rollup_month_rebuild(
        context: &Context,
        #[graphql(description = "Which kind of run to start")]
        input: StartMetricRollupMonthRebuildInput,
    ) -> FieldResult<MetricRollupMonthRebuildRun> {
        let started_by =
            authorize_metric_rollup_service(context).map_err(IntoFieldError::into_field_error)?;
        start_metric_rollup_month_rebuild(&context.db, &input, started_by)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Advance a resumable monthly rebuild run by one bounded step or page that commits on its own. Requires the METRICS_INGEST_SERVICE role. While BUILDING, a step verifies its range of units and, only if the range is not exact, replaces exactly that range with the rollup completion's own recomputation and verifies it again before commit; while VERIFYING, a page verifies its range in one snapshot and writes only the run. A step or page commits only while the run still has exactly expectedStepCount; a terminal or stale request returns advanced: false with the run unchanged, so a retry after a lost response is safe. METRIC_REBUILD_RETRYABLE means nothing was committed and the same request may be retried after a back-off; METRIC_REBUILD_BLOCKED means nothing was committed and the refusal will repeat until a separately authorized repair."
    )]
    fn advance_metric_rollup_month_rebuild(
        context: &Context,
        #[graphql(description = "Which run to advance, and the step count the caller last saw")]
        input: AdvanceMetricRollupMonthRebuildInput,
    ) -> FieldResult<MetricRollupMonthRebuildAdvance> {
        authorize_metric_rollup_service(context).map_err(IntoFieldError::into_field_error)?;
        advance_metric_rollup_month_rebuild(&context.db, &input)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Abandon an open resumable monthly rebuild run. Requires the METRICS_INGEST_SERVICE role. The run becomes ABANDONED and keeps its position, counters and frontiers; a terminal run is returned unchanged. The projection tables stay exactly as the committed steps left them, each committed range exact."
    )]
    fn abandon_metric_rollup_month_rebuild(
        context: &Context,
        #[graphql(description = "Which run to abandon")]
        input: AbandonMetricRollupMonthRebuildInput,
    ) -> FieldResult<MetricRollupMonthRebuildRun> {
        authorize_metric_rollup_service(context).map_err(IntoFieldError::into_field_error)?;
        abandon_metric_rollup_month_rebuild(&context.db, &input)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Read one resumable monthly rebuild run, read-only. Requires the METRICS_INGEST_SERVICE role. With a runId it returns that run, or null. Without one it returns the open run when one exists, otherwise the run with the greatest startedAt (set when the run was started), or null."
    )]
    fn metric_rollup_month_rebuild_run(
        context: &Context,
        #[graphql(
            description = "The run to read; omit to read the open run, otherwise the latest run"
        )]
        run_id: Option<Uuid>,
    ) -> FieldResult<Option<MetricRollupMonthRebuildRun>> {
        authorize_metric_rollup_service(context).map_err(IntoFieldError::into_field_error)?;
        metric_rollup_month_rebuild_run(&context.db, run_id)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Verify one strictly ascending page of source accounts' derived coverage runs against the runs independently derived from raw coverage and terminal import evidence, in one read-only repeatable-read snapshot. Requires the METRICS_INGEST_SERVICE role. Writes nothing and takes no row lock. afterSourceAccountId is an exclusive ordering boundary that need not name an existing account; omitting it starts at the beginning of the domain. The limit must be between 1 and 10 inclusive and is never clamped. Every page reports the complete source-account domain's count and fingerprint from its own snapshot, so one coherent full traversal sees the same two values on every page. Returns bounded counts only; a mismatch never triggers a rebuild by itself."
    )]
    fn verify_metric_coverage_runs(
        context: &Context,
        #[graphql(
            description = "Return only source accounts whose ID is strictly greater than this one, in ascending order; omit to start at the beginning of the domain"
        )]
        after_source_account_id: Option<Uuid>,
        #[graphql(
            default = 10,
            description = "How many source accounts to verify in this page, from 1 to 10 inclusive"
        )]
        limit: Option<i32>,
    ) -> FieldResult<MetricCoverageRunVerificationPage> {
        verify_coverage_runs(context, after_source_account_id, limit)
    }

    #[graphql(
        description = "Verify and, only if not already exact, rebuild one source account's derived coverage runs from raw coverage and terminal import evidence, in one all-or-nothing read-committed transaction beneath the source account row lock that every import terminalization of that account also takes. Requires the METRICS_INGEST_SERVICE role. An unknown source account is rejected before anything is read. An account whose runs independently verify exact is left untouched and returns rebuilt: false. Otherwise its runs are replaced and independently verified again; anything short of an exact match and any failure roll the whole rebuild back. Raw coverage, import, checkpoint and account rows are never modified. This is exceptional initial-population or repair maintenance, not a scheduled operation."
    )]
    fn rebuild_metric_coverage_runs(
        context: &Context,
        #[graphql(description = "Which source account's coverage runs to verify and rebuild")]
        source_account_id: Uuid,
    ) -> FieldResult<MetricCoverageRunRebuildResult> {
        rebuild_coverage_runs(context, source_account_id)
    }

    #[graphql(
        description = "Claim up to 50 units of one managed DRIVER metric source, each leased under a fresh token. Requires the METRICS_INGEST_SERVICE role. A unit is one enabled, correctly configured source account whose publisher holds the METRICS_COLLECT capability; its default checkpoint is created on first claim. A unit already leased by a live claim is skipped. An empty result means nothing is claimable now."
    )]
    fn claim_metric_source_units(
        context: &Context,
        #[graphql(description = "Which source to claim units of, how many and for how long")]
        input: ClaimMetricSourceUnitsInput,
    ) -> FieldResult<Vec<MetricSourceUnitClaim>> {
        authorize_metric_ingestion_lifecycle(context).map_err(IntoFieldError::into_field_error)?;
        claim_metric_source_units(&context.ingest_db, &input)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Record a terminal metric import on its claimed source account checkpoint and release the claim. Requires the METRICS_INGEST_SERVICE role. Successful period progress advances only for a COMPLETED import with at least one coverage assertion, all of which cover exactly the import period completely; it never moves backwards. Repeating the call after the claim was released returns the recorded checkpoint without writing."
    )]
    fn update_metric_source_checkpoint(
        context: &Context,
        #[graphql(description = "Which terminal import to record, and under which claim")]
        input: UpdateMetricSourceCheckpointInput,
    ) -> FieldResult<MetricSourceCheckpoint> {
        authorize_metric_ingestion_lifecycle(context).map_err(IntoFieldError::into_field_error)?;
        update_metric_source_checkpoint(&context.ingest_db, &input)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Create, or return the existing, managed DRIVER metric import for one upstream report of a claimed source account. Requires the METRICS_INGEST_SERVICE role. The source account, publisher and platform come from canonical Thoth configuration, never from the caller. Repeating the same request returns the same import in its current state; a request for the same upstream report with different values changes nothing and is refused."
    )]
    fn begin_metric_import(
        context: &Context,
        #[graphql(description = "The import envelope, and the claim it is begun under")]
        input: BeginMetricImportInput,
    ) -> FieldResult<MetricImport> {
        let actor = authorize_metric_ingestion_lifecycle(context)
            .map_err(IntoFieldError::into_field_error)?;
        begin_metric_import(&context.ingest_db, actor, &input)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Ingest one expected thoth-normalized-metrics/1 batch of a claimed metric import through the canonical ingestion coordinator. Requires the METRICS_INGEST_SERVICE role. Repeating a committed batch returns its committed outcome without writing again; reusing a batch key with a different payload is refused."
    )]
    fn ingest_metric_batch(
        context: &Context,
        #[graphql(description = "The batch, its import and the claim it is ingested under")]
        input: IngestMetricBatchInput,
    ) -> FieldResult<MetricBatchResult> {
        authorize_metric_ingestion_lifecycle(context).map_err(IntoFieldError::into_field_error)?;
        ingest_metric_batch_under_claim(&context.ingest_db, &input)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Complete a claimed metric import once every expected batch is committed. Requires the METRICS_INGEST_SERVICE role. The terminal status is derived from the committed batch outcomes: COMPLETED when no observation was rejected or conflicting, otherwise COMPLETED_WITH_ERRORS. Repeating the call returns the terminal import unchanged."
    )]
    fn complete_metric_import(
        context: &Context,
        #[graphql(description = "Which import to complete, and under which claim")]
        input: CompleteMetricImportInput,
    ) -> FieldResult<MetricImport> {
        authorize_metric_ingestion_lifecycle(context).map_err(IntoFieldError::into_field_error)?;
        complete_metric_import(&context.ingest_db, &input).map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Begin, or return the running, citation refresh of a claimed citation source account. Requires the METRICS_INGEST_SERVICE role. A refresh still running under an earlier, expired claim is set FAILED first. Repeating the call under the same claim returns the same refresh."
    )]
    fn begin_citation_refresh(
        context: &Context,
        #[graphql(description = "The claimed source account and its lease token")]
        input: BeginCitationRefreshInput,
    ) -> FieldResult<CitationRefresh> {
        authorize_metric_ingestion_lifecycle(context).map_err(IntoFieldError::into_field_error)?;
        begin_citation_refresh(&context.db, &input).map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Commit one batch of a running citation refresh: at most 50 works, 2000 links and 1 MiB. Requires the METRICS_INGEST_SERVICE role. A batch only adds or updates links and never withdraws one. Repeating a committed batch returns its outcome; reusing a batch key with a different payload is refused."
    )]
    fn submit_citation_batch(
        context: &Context,
        #[graphql(description = "The batch, its refresh and the claim it is submitted under")]
        input: SubmitCitationBatchInput,
    ) -> FieldResult<CitationBatchResult> {
        authorize_metric_ingestion_lifecycle(context).map_err(IntoFieldError::into_field_error)?;
        submit_citation_batch(&context.db, &input).map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Complete a running citation refresh. Requires the METRICS_INGEST_SERVICE role. All withdrawal happens here: for each work that was matched, fully enumerated and passes the server guard, active links not seen in this refresh are withdrawn. Releases the claim. A repeated call is refused as a stale claim."
    )]
    fn complete_citation_refresh(
        context: &Context,
        #[graphql(description = "Which refresh to complete, and under which claim")]
        input: CompleteCitationRefreshInput,
    ) -> FieldResult<CitationRefresh> {
        authorize_metric_ingestion_lifecycle(context).map_err(IntoFieldError::into_field_error)?;
        complete_citation_refresh(&context.db, &input).map_err(IntoFieldError::into_field_error)
    }

    #[graphql(description = "Create a new imprint with the specified values")]
    fn create_imprint(
        context: &Context,
        #[graphql(description = "Values for imprint to be created")] data: NewImprint,
    ) -> FieldResult<Imprint> {
        ImprintPolicy::can_create(context, &data, ())?;
        Imprint::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new contributor with the specified values")]
    fn create_contributor(
        context: &Context,
        #[graphql(description = "Values for contributor to be created")] data: NewContributor,
    ) -> FieldResult<Contributor> {
        ContributorPolicy::can_create(context, &data, ())?;
        Contributor::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new contribution with the specified values")]
    fn create_contribution(
        context: &Context,
        #[graphql(description = "Values for contribution to be created")] data: NewContribution,
    ) -> FieldResult<Contribution> {
        ContributionPolicy::can_create(context, &data, ())?;
        Contribution::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new publication with the specified values")]
    fn create_publication(
        context: &Context,
        #[graphql(description = "Values for publication to be created")] data: NewPublication,
    ) -> FieldResult<Publication> {
        let data = data.into_normalised()?;
        PublicationPolicy::can_create(context, &data, ())?;
        Publication::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new series with the specified values")]
    fn create_series(
        context: &Context,
        #[graphql(description = "The markup format of the series description")]
        markup_format: Option<MarkupFormat>,
        #[graphql(description = "Values for series to be created")] mut data: NewSeries,
    ) -> FieldResult<Series> {
        SeriesPolicy::can_create(context, &data, ())?;

        let markup = markup_format.unwrap_or(MarkupFormat::JatsXml);
        data.series_description = data
            .series_description
            .map(|series_description| {
                convert_to_jats(series_description, markup, ConversionLimit::Abstract)
            })
            .transpose()?;

        Series::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new issue with the specified values")]
    fn create_issue(
        context: &Context,
        #[graphql(description = "Values for issue to be created")] data: NewIssue,
    ) -> FieldResult<Issue> {
        IssuePolicy::can_create(context, &data, ())?;
        Issue::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new language with the specified values")]
    fn create_language(
        context: &Context,
        #[graphql(description = "Values for language to be created")] data: NewLanguage,
    ) -> FieldResult<Language> {
        LanguagePolicy::can_create(context, &data, ())?;
        Language::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new title with the specified values")]
    fn create_title(
        context: &Context,
        #[graphql(description = "The markup format of the title")] markup_format: Option<
            MarkupFormat,
        >,
        #[graphql(description = "Values for title to be created")] mut data: NewTitle,
    ) -> FieldResult<Title> {
        TitlePolicy::can_create(context, &data, markup_format)?;

        let markup = markup_format.expect("Validated by policy");
        convert_title_to_jats(&mut data, markup)?;

        Title::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new abstract with the specified values")]
    fn create_abstract(
        context: &Context,
        #[graphql(description = "The markup format of the abstract")] markup_format: Option<
            MarkupFormat,
        >,
        #[graphql(description = "Values for abstract to be created")] mut data: NewAbstract,
    ) -> FieldResult<Abstract> {
        AbstractPolicy::can_create(context, &data, markup_format)?;

        let markup = markup_format.expect("Validated by policy");
        data.content = convert_to_jats(data.content, markup, ConversionLimit::Abstract)?;

        Abstract::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new biography with the specified values")]
    fn create_biography(
        context: &Context,
        #[graphql(description = "The markup format of the biography")] markup_format: Option<
            MarkupFormat,
        >,
        #[graphql(description = "Values for biography to be created")] mut data: NewBiography,
    ) -> FieldResult<Biography> {
        BiographyPolicy::can_create(context, &data, markup_format)?;

        let markup = markup_format.expect("Validated by policy");
        data.content = convert_to_jats(data.content, markup, ConversionLimit::Biography)?;

        Biography::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new institution with the specified values")]
    fn create_institution(
        context: &Context,
        #[graphql(description = "Values for institution to be created")] data: NewInstitution,
    ) -> FieldResult<Institution> {
        InstitutionPolicy::can_create(context, &data, ())?;
        Institution::create_with_history(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new funding with the specified values")]
    fn create_funding(
        context: &Context,
        #[graphql(description = "Values for funding to be created")] data: NewFunding,
    ) -> FieldResult<Funding> {
        FundingPolicy::can_create(context, &data, ())?;
        Funding::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new location with the specified values")]
    fn create_location(
        context: &Context,
        #[graphql(description = "Values for location to be created")] data: NewLocation,
    ) -> FieldResult<Location> {
        LocationPolicy::can_create(context, &data, ())?;
        Location::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new price with the specified values")]
    fn create_price(
        context: &Context,
        #[graphql(description = "Values for price to be created")] data: NewPrice,
    ) -> FieldResult<Price> {
        PricePolicy::can_create(context, &data, ())?;
        Price::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new subject with the specified values")]
    fn create_subject(
        context: &Context,
        #[graphql(description = "Values for subject to be created")] data: NewSubject,
    ) -> FieldResult<Subject> {
        SubjectPolicy::can_create(context, &data, ())?;
        Subject::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new affiliation with the specified values")]
    fn create_affiliation(
        context: &Context,
        #[graphql(description = "Values for affiliation to be created")] data: NewAffiliation,
    ) -> FieldResult<Affiliation> {
        AffiliationPolicy::can_create(context, &data, ())?;
        Affiliation::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new work relation with the specified values")]
    fn create_work_relation(
        context: &Context,
        #[graphql(description = "Values for work relation to be created")] data: NewWorkRelation,
    ) -> FieldResult<WorkRelation> {
        WorkRelationPolicy::can_create(context, &data, ())?;
        WorkRelation::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new reference with the specified values")]
    fn create_reference(
        context: &Context,
        #[graphql(description = "Values for reference to be created")] data: NewReference,
    ) -> FieldResult<Reference> {
        ReferencePolicy::can_create(context, &data, ())?;
        Reference::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new additional resource with the specified values")]
    fn create_additional_resource(
        context: &Context,
        #[graphql(description = "The markup format of the additional resource text fields")]
        markup_format: Option<MarkupFormat>,
        #[graphql(description = "Values for additional resource to be created")]
        mut data: NewAdditionalResource,
    ) -> FieldResult<AdditionalResource> {
        AdditionalResourcePolicy::can_create(context, &data, ())?;

        let markup = markup_format.unwrap_or(MarkupFormat::JatsXml);
        data.title = convert_to_jats(data.title, markup, ConversionLimit::Title)?;
        data.description = data
            .description
            .map(|description| convert_to_jats(description, markup, ConversionLimit::Abstract))
            .transpose()?;

        AdditionalResource::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new award with the specified values")]
    fn create_award(
        context: &Context,
        #[graphql(description = "The markup format of the award text fields")]
        markup_format: Option<MarkupFormat>,
        #[graphql(description = "Values for award to be created")] mut data: NewAward,
    ) -> FieldResult<Award> {
        AwardPolicy::can_create(context, &data, ())?;

        let markup = markup_format.unwrap_or(MarkupFormat::JatsXml);
        data.title = convert_to_jats(data.title, markup, ConversionLimit::Title)?;
        data.prize_statement = data
            .prize_statement
            .map(|prize_statement| {
                convert_to_jats(prize_statement, markup, ConversionLimit::Abstract)
            })
            .transpose()?;

        Award::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new endorsement with the specified values")]
    fn create_endorsement(
        context: &Context,
        #[graphql(description = "The markup format of the endorsement rich-text fields")]
        markup_format: Option<MarkupFormat>,
        #[graphql(description = "Values for endorsement to be created")] mut data: NewEndorsement,
    ) -> FieldResult<Endorsement> {
        EndorsementPolicy::can_create(context, &data, ())?;

        let markup = markup_format.unwrap_or(MarkupFormat::JatsXml);
        data.author_role = data
            .author_role
            .map(|author_role| convert_to_jats(author_role, markup, ConversionLimit::Abstract))
            .transpose()?;
        data.text = data
            .text
            .map(|text| convert_to_jats(text, markup, ConversionLimit::Abstract))
            .transpose()?;

        Endorsement::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new book review with the specified values")]
    fn create_book_review(
        context: &Context,
        #[graphql(description = "The markup format of the book review text field")]
        markup_format: Option<MarkupFormat>,
        #[graphql(description = "Values for book review to be created")] mut data: NewBookReview,
    ) -> FieldResult<BookReview> {
        BookReviewPolicy::can_create(context, &data, ())?;

        let markup = markup_format.unwrap_or(MarkupFormat::JatsXml);
        data.title = data
            .title
            .map(|title| convert_to_jats(title, markup, ConversionLimit::Title))
            .transpose()?;
        data.text = data
            .text
            .map(|text| convert_to_jats(text, markup, ConversionLimit::Abstract))
            .transpose()?;

        BookReview::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new featured video with the specified values")]
    fn create_work_featured_video(
        context: &Context,
        #[graphql(description = "Values for featured video to be created")]
        data: NewWorkFeaturedVideo,
    ) -> FieldResult<WorkFeaturedVideo> {
        WorkFeaturedVideoPolicy::can_create(context, &data, ())?;
        WorkFeaturedVideo::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Create a new contact with the specified values")]
    fn create_contact(
        context: &Context,
        #[graphql(description = "Values for contact to be created")] data: NewContact,
    ) -> FieldResult<Contact> {
        ContactPolicy::can_create(context, &data, ())?;
        Contact::create(&context.db, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing work with the specified values")]
    fn update_work(
        context: &Context,
        #[graphql(description = "Values to apply to existing work")] data: PatchWork,
    ) -> FieldResult<Work> {
        let work = context.load_current(&data.work_id)?;
        WorkPolicy::can_update(context, &work, &data, ())?;

        // update the work and, if it succeeds, synchronise its children statuses and pub. date
        let w = work.update(context, &data)?;
        for child in work.children(&context.db)? {
            if child.publication_date != w.publication_date
                || child.work_status != w.work_status
                || child.withdrawn_date != w.withdrawn_date
            {
                let mut data: PatchWork = child.clone().into();
                data.publication_date = w.publication_date.map(Into::into);
                data.withdrawn_date = w.withdrawn_date.map(Into::into);
                data.work_status = w.work_status;
                child.update(context, &data)?;
            }
        }
        Ok(w)
    }

    #[graphql(description = "Update an existing publisher with the specified values")]
    fn update_publisher(
        context: &Context,
        #[graphql(description = "Values to apply to existing publisher")] data: PatchPublisher,
    ) -> FieldResult<Publisher> {
        let publisher = context.load_current(&data.publisher_id)?;
        PublisherPolicy::can_update(context, &publisher, &data, ())?;

        publisher.update(context, &data).map_err(Into::into)
    }

    #[graphql(
        description = "Set or clear the public URL of a publisher's metrics dashboard. Superuser only. Pass null to clear; leaving the argument out is the same as null. The URL must be an https URL with a host, no user information, no whitespace or control characters, and at most 2048 characters; it is stored exactly as given. Setting it does not grant the METRICS_DASHBOARD capability, which comes from the subscription package alone."
    )]
    fn set_publisher_metrics_dashboard_url(
        context: &Context,
        #[graphql(description = "Thoth ID of the publisher")] publisher_id: Uuid,
        #[graphql(description = "The dashboard URL, or null to clear it")]
        metrics_dashboard_url: Option<String>,
    ) -> FieldResult<Publisher> {
        PublisherPolicy::can_set_metrics_dashboard_url(context)?;
        let publisher: Publisher = context.load_current(&publisher_id)?;

        publisher
            .set_metrics_dashboard_url(context, metrics_dashboard_url.as_deref())
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Set or clear the URL of a publisher's CMS. Superuser only. Pass null to clear; leaving the argument out is the same as null. The URL must be an https URL with a host, no user information, no whitespace or control characters, and at most 2048 characters; it is stored exactly as given. Setting it does not depend on, or change, the subscription package."
    )]
    fn set_publisher_cms_url(
        context: &Context,
        #[graphql(description = "Thoth ID of the publisher")] publisher_id: Uuid,
        #[graphql(description = "The CMS URL, or null to clear it")] cms_url: Option<String>,
    ) -> FieldResult<Publisher> {
        PublisherPolicy::can_set_cms_url(context)?;
        let publisher: Publisher = context.load_current(&publisher_id)?;

        publisher
            .set_cms_url(context, cms_url.as_deref())
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(description = "Update an existing imprint with the specified values")]
    fn update_imprint(
        context: &Context,
        #[graphql(description = "Values to apply to existing imprint")] data: PatchImprint,
    ) -> FieldResult<Imprint> {
        let imprint: Imprint = context.load_current(&data.imprint_id)?;
        let mut data = data;

        if !context.user().is_some_and(|user| user.is_superuser()) {
            // Non-superusers cannot modify storage fields. If these fields are omitted in the
            // GraphQL payload, Juniper deserializes them as `None`, so preserve existing values.
            if data.s3_bucket.is_none() {
                data.s3_bucket = imprint.s3_bucket.clone();
            }
            if data.cdn_domain.is_none() {
                data.cdn_domain = imprint.cdn_domain.clone();
            }
            if data.cloudfront_dist_id.is_none() {
                data.cloudfront_dist_id = imprint.cloudfront_dist_id.clone();
            }
        }

        ImprintPolicy::can_update(context, &imprint, &data, ())?;

        imprint.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing contributor with the specified values")]
    fn update_contributor(
        context: &Context,
        #[graphql(description = "Values to apply to existing contributor")] data: PatchContributor,
    ) -> FieldResult<Contributor> {
        let contributor = context.load_current(&data.contributor_id)?;
        ContributorPolicy::can_update(context, &contributor, &data, ())?;

        contributor.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing contribution with the specified values")]
    fn update_contribution(
        context: &Context,
        #[graphql(description = "Values to apply to existing contribution")]
        data: PatchContribution,
    ) -> FieldResult<Contribution> {
        let contribution = context.load_current(&data.contribution_id)?;
        ContributionPolicy::can_update(context, &contribution, &data, ())?;

        contribution.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing publication with the specified values")]
    fn update_publication(
        context: &Context,
        #[graphql(description = "Values to apply to existing publication")] data: PatchPublication,
    ) -> FieldResult<Publication> {
        let data = data.into_normalised()?;
        let publication = context.load_current(&data.publication_id)?;
        PublicationPolicy::can_update(context, &publication, &data, ())?;

        publication.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing series with the specified values")]
    fn update_series(
        context: &Context,
        #[graphql(description = "The markup format of the series description")]
        markup_format: Option<MarkupFormat>,
        #[graphql(description = "Values to apply to existing series")] mut data: PatchSeries,
    ) -> FieldResult<Series> {
        let series = context.load_current(&data.series_id)?;
        SeriesPolicy::can_update(context, &series, &data, ())?;

        let markup = markup_format.unwrap_or(MarkupFormat::JatsXml);
        data.series_description = data
            .series_description
            .map(|series_description| {
                convert_to_jats(series_description, markup, ConversionLimit::Abstract)
            })
            .transpose()?;

        series.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing issue with the specified values")]
    fn update_issue(
        context: &Context,
        #[graphql(description = "Values to apply to existing issue")] data: PatchIssue,
    ) -> FieldResult<Issue> {
        let issue = context.load_current(&data.issue_id)?;
        IssuePolicy::can_update(context, &issue, &data, ())?;

        issue.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing language with the specified values")]
    fn update_language(
        context: &Context,
        #[graphql(description = "Values to apply to existing language")] data: PatchLanguage,
    ) -> FieldResult<Language> {
        let language = context.load_current(&data.language_id)?;
        LanguagePolicy::can_update(context, &language, &data, ())?;

        language.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing institution with the specified values")]
    fn update_institution(
        context: &Context,
        #[graphql(description = "Values to apply to existing institution")] data: PatchInstitution,
    ) -> FieldResult<Institution> {
        let institution = context.load_current(&data.institution_id)?;
        InstitutionPolicy::can_update(context, &institution, &data, ())?;

        institution.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing funding with the specified values")]
    fn update_funding(
        context: &Context,
        #[graphql(description = "Values to apply to existing funding")] data: PatchFunding,
    ) -> FieldResult<Funding> {
        let funding = context.load_current(&data.funding_id)?;
        FundingPolicy::can_update(context, &funding, &data, ())?;

        funding.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing location with the specified values")]
    fn update_location(
        context: &Context,
        #[graphql(description = "Values to apply to existing location")] data: PatchLocation,
    ) -> FieldResult<Location> {
        let current_location = context.load_current(&data.location_id)?;
        LocationPolicy::can_update(context, &current_location, &data, ())?;

        current_location.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing price with the specified values")]
    fn update_price(
        context: &Context,
        #[graphql(description = "Values to apply to existing price")] data: PatchPrice,
    ) -> FieldResult<Price> {
        let price = context.load_current(&data.price_id)?;
        PricePolicy::can_update(context, &price, &data, ())?;

        price.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing subject with the specified values")]
    fn update_subject(
        context: &Context,
        #[graphql(description = "Values to apply to existing subject")] data: PatchSubject,
    ) -> FieldResult<Subject> {
        let subject = context.load_current(&data.subject_id)?;
        SubjectPolicy::can_update(context, &subject, &data, ())?;

        subject.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing affiliation with the specified values")]
    fn update_affiliation(
        context: &Context,
        #[graphql(description = "Values to apply to existing affiliation")] data: PatchAffiliation,
    ) -> FieldResult<Affiliation> {
        let affiliation = context.load_current(&data.affiliation_id)?;
        AffiliationPolicy::can_update(context, &affiliation, &data, ())?;

        affiliation.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing work relation with the specified values")]
    fn update_work_relation(
        context: &Context,
        #[graphql(description = "Values to apply to existing work relation")]
        data: PatchWorkRelation,
    ) -> FieldResult<WorkRelation> {
        let work_relation = context.load_current(&data.work_relation_id)?;
        WorkRelationPolicy::can_update(context, &work_relation, &data, ())?;

        work_relation.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing reference with the specified values")]
    fn update_reference(
        context: &Context,
        #[graphql(description = "Values to apply to existing reference")] data: PatchReference,
    ) -> FieldResult<Reference> {
        let reference = context.load_current(&data.reference_id)?;
        ReferencePolicy::can_update(context, &reference, &data, ())?;

        reference.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing additional resource with the specified values")]
    fn update_additional_resource(
        context: &Context,
        #[graphql(description = "The markup format of the additional resource text fields")]
        markup_format: Option<MarkupFormat>,
        #[graphql(description = "Values to apply to existing additional resource")]
        mut data: PatchAdditionalResource,
    ) -> FieldResult<AdditionalResource> {
        let additional_resource = context.load_current(&data.additional_resource_id)?;
        AdditionalResourcePolicy::can_update(context, &additional_resource, &data, ())?;

        let markup = markup_format.unwrap_or(MarkupFormat::JatsXml);
        data.title = convert_to_jats(data.title, markup, ConversionLimit::Title)?;
        data.description = data
            .description
            .map(|description| convert_to_jats(description, markup, ConversionLimit::Abstract))
            .transpose()?;

        additional_resource
            .update(context, &data)
            .map_err(Into::into)
    }

    #[graphql(description = "Update an existing award with the specified values")]
    fn update_award(
        context: &Context,
        #[graphql(description = "The markup format of the award text fields")]
        markup_format: Option<MarkupFormat>,
        #[graphql(description = "Values to apply to existing award")] mut data: PatchAward,
    ) -> FieldResult<Award> {
        let award = context.load_current(&data.award_id)?;
        AwardPolicy::can_update(context, &award, &data, ())?;

        let markup = markup_format.unwrap_or(MarkupFormat::JatsXml);
        data.title = convert_to_jats(data.title, markup, ConversionLimit::Title)?;
        data.prize_statement = data
            .prize_statement
            .map(|prize_statement| {
                convert_to_jats(prize_statement, markup, ConversionLimit::Abstract)
            })
            .transpose()?;

        award.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing endorsement with the specified values")]
    fn update_endorsement(
        context: &Context,
        #[graphql(description = "The markup format of the endorsement rich-text fields")]
        markup_format: Option<MarkupFormat>,
        #[graphql(description = "Values to apply to existing endorsement")]
        mut data: PatchEndorsement,
    ) -> FieldResult<Endorsement> {
        let endorsement = context.load_current(&data.endorsement_id)?;
        EndorsementPolicy::can_update(context, &endorsement, &data, ())?;

        let markup = markup_format.unwrap_or(MarkupFormat::JatsXml);
        data.author_role = data
            .author_role
            .map(|author_role| convert_to_jats(author_role, markup, ConversionLimit::Abstract))
            .transpose()?;
        data.text = data
            .text
            .map(|text| convert_to_jats(text, markup, ConversionLimit::Abstract))
            .transpose()?;

        endorsement.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing book review with the specified values")]
    fn update_book_review(
        context: &Context,
        #[graphql(description = "The markup format of the book review text field")]
        markup_format: Option<MarkupFormat>,
        #[graphql(description = "Values to apply to existing book review")]
        mut data: PatchBookReview,
    ) -> FieldResult<BookReview> {
        let book_review = context.load_current(&data.book_review_id)?;
        BookReviewPolicy::can_update(context, &book_review, &data, ())?;

        let markup = markup_format.unwrap_or(MarkupFormat::JatsXml);
        data.title = data
            .title
            .map(|title| convert_to_jats(title, markup, ConversionLimit::Title))
            .transpose()?;
        data.text = data
            .text
            .map(|text| convert_to_jats(text, markup, ConversionLimit::Abstract))
            .transpose()?;

        book_review.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing featured video with the specified values")]
    fn update_work_featured_video(
        context: &Context,
        #[graphql(description = "Values to apply to existing featured video")]
        data: PatchWorkFeaturedVideo,
    ) -> FieldResult<WorkFeaturedVideo> {
        let work_featured_video = context.load_current(&data.work_featured_video_id)?;
        WorkFeaturedVideoPolicy::can_update(context, &work_featured_video, &data, ())?;

        work_featured_video
            .update(context, &data)
            .map_err(Into::into)
    }

    #[graphql(description = "Update an existing contact with the specified values")]
    fn update_contact(
        context: &Context,
        #[graphql(description = "Values to apply to existing contact")] data: PatchContact,
    ) -> FieldResult<Contact> {
        let contact = context.load_current(&data.contact_id)?;
        ContactPolicy::can_update(context, &contact, &data, ())?;

        contact.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing title with the specified values")]
    fn update_title(
        context: &Context,
        #[graphql(description = "The markup format of the title")] markup_format: Option<
            MarkupFormat,
        >,
        #[graphql(description = "Values to apply to existing title")] mut data: PatchTitle,
    ) -> FieldResult<Title> {
        let title = context.load_current(&data.title_id)?;
        TitlePolicy::can_update(context, &title, &data, markup_format)?;

        let markup = markup_format.expect("Validated by policy");
        convert_title_to_jats(&mut data, markup)?;

        title.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing abstract with the specified values")]
    fn update_abstract(
        context: &Context,
        #[graphql(description = "The markup format of the abstract")] markup_format: Option<
            MarkupFormat,
        >,
        #[graphql(description = "Values to apply to existing abstract")] mut data: PatchAbstract,
    ) -> FieldResult<Abstract> {
        let r#abstract = context.load_current(&data.abstract_id)?;
        AbstractPolicy::can_update(context, &r#abstract, &data, markup_format)?;

        let markup = markup_format.expect("Validated by policy");
        data.content = convert_to_jats(data.content, markup, ConversionLimit::Abstract)?;

        r#abstract.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Update an existing biography with the specified values")]
    fn update_biography(
        context: &Context,
        #[graphql(description = "The markup format of the biography")] markup_format: Option<
            MarkupFormat,
        >,
        #[graphql(description = "Values to apply to existing biography")] mut data: PatchBiography,
    ) -> FieldResult<Biography> {
        let biography = context.load_current(&data.biography_id)?;
        BiographyPolicy::can_update(context, &biography, &data, markup_format)?;

        let markup = markup_format.expect("Validated by policy");
        data.content = convert_to_jats(data.content, markup, ConversionLimit::Biography)?;

        biography.update(context, &data).map_err(Into::into)
    }

    #[graphql(description = "Delete a single work using its ID")]
    fn delete_work(
        context: &Context,
        #[graphql(description = "Thoth ID of work to be deleted")] work_id: Uuid,
    ) -> FieldResult<Work> {
        let work = context.load_current(&work_id)?;
        WorkPolicy::can_delete(context, &work)?;
        let cleanup_plan = work_cleanup_plan(context.db(), &work)?;

        let deleted_work = work.delete(&context.db)?;
        if let Some(plan) = cleanup_plan {
            run_cleanup_plan_sync(context.s3_client(), context.cloudfront_client(), plan);
        }

        Ok(deleted_work)
    }

    #[graphql(description = "Delete a single publisher using its ID")]
    fn delete_publisher(
        context: &Context,
        #[graphql(description = "Thoth ID of publisher to be deleted")] publisher_id: Uuid,
    ) -> FieldResult<Publisher> {
        let publisher = context.load_current(&publisher_id)?;
        PublisherPolicy::can_delete(context, &publisher)?;

        publisher.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single imprint using its ID")]
    fn delete_imprint(
        context: &Context,
        #[graphql(description = "Thoth ID of imprint to be deleted")] imprint_id: Uuid,
    ) -> FieldResult<Imprint> {
        let imprint = context.load_current(&imprint_id)?;
        ImprintPolicy::can_delete(context, &imprint)?;

        imprint.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single contributor using its ID")]
    fn delete_contributor(
        context: &Context,
        #[graphql(description = "Thoth ID of contributor to be deleted")] contributor_id: Uuid,
    ) -> FieldResult<Contributor> {
        let contributor = context.load_current(&contributor_id)?;
        ContributorPolicy::can_delete(context, &contributor)?;

        contributor.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single contribution using its ID")]
    fn delete_contribution(
        context: &Context,
        #[graphql(description = "Thoth ID of contribution to be deleted")] contribution_id: Uuid,
    ) -> FieldResult<Contribution> {
        let contribution = context.load_current(&contribution_id)?;
        ContributionPolicy::can_delete(context, &contribution)?;

        contribution.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single publication using its ID")]
    fn delete_publication(
        context: &Context,
        #[graphql(description = "Thoth ID of publication to be deleted")] publication_id: Uuid,
    ) -> FieldResult<Publication> {
        let publication = context.load_current(&publication_id)?;
        PublicationPolicy::can_delete(context, &publication)?;
        let cleanup_plan = publication_cleanup_plan(context.db(), &publication)?;

        let deleted_publication = publication.delete(&context.db)?;
        if let Some(plan) = cleanup_plan {
            run_cleanup_plan_sync(context.s3_client(), context.cloudfront_client(), plan);
        }

        Ok(deleted_publication)
    }

    #[graphql(description = "Delete a single series using its ID")]
    fn delete_series(
        context: &Context,
        #[graphql(description = "Thoth ID of series to be deleted")] series_id: Uuid,
    ) -> FieldResult<Series> {
        let series = context.load_current(&series_id)?;
        SeriesPolicy::can_delete(context, &series)?;

        series.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single issue using its ID")]
    fn delete_issue(
        context: &Context,
        #[graphql(description = "Thoth ID of issue to be deleted")] issue_id: Uuid,
    ) -> FieldResult<Issue> {
        let issue = context.load_current(&issue_id)?;
        IssuePolicy::can_delete(context, &issue)?;

        issue.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single language using its ID")]
    fn delete_language(
        context: &Context,
        #[graphql(description = "Thoth ID of language to be deleted")] language_id: Uuid,
    ) -> FieldResult<Language> {
        let language = context.load_current(&language_id)?;
        LanguagePolicy::can_delete(context, &language)?;

        language.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single title using its ID")]
    fn delete_title(
        context: &Context,
        #[graphql(description = "Thoth ID of title to be deleted")] title_id: Uuid,
    ) -> FieldResult<Title> {
        let title = context.load_current(&title_id)?;
        TitlePolicy::can_delete(context, &title)?;

        title.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single institution using its ID")]
    fn delete_institution(
        context: &Context,
        #[graphql(description = "Thoth ID of institution to be deleted")] institution_id: Uuid,
    ) -> FieldResult<Institution> {
        let institution = context.load_current(&institution_id)?;
        InstitutionPolicy::can_delete(context, &institution)?;

        institution.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single funding using its ID")]
    fn delete_funding(
        context: &Context,
        #[graphql(description = "Thoth ID of funding to be deleted")] funding_id: Uuid,
    ) -> FieldResult<Funding> {
        let funding = context.load_current(&funding_id)?;
        FundingPolicy::can_delete(context, &funding)?;

        funding.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single location using its ID")]
    fn delete_location(
        context: &Context,
        #[graphql(description = "Thoth ID of location to be deleted")] location_id: Uuid,
    ) -> FieldResult<Location> {
        let location = context.load_current(&location_id)?;
        LocationPolicy::can_delete(context, &location)?;

        location.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single price using its ID")]
    fn delete_price(
        context: &Context,
        #[graphql(description = "Thoth ID of price to be deleted")] price_id: Uuid,
    ) -> FieldResult<Price> {
        let price = context.load_current(&price_id)?;
        PricePolicy::can_delete(context, &price)?;

        price.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single subject using its ID")]
    fn delete_subject(
        context: &Context,
        #[graphql(description = "Thoth ID of subject to be deleted")] subject_id: Uuid,
    ) -> FieldResult<Subject> {
        let subject = context.load_current(&subject_id)?;
        SubjectPolicy::can_delete(context, &subject)?;

        subject.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single affiliation using its ID")]
    fn delete_affiliation(
        context: &Context,
        #[graphql(description = "Thoth ID of affiliation to be deleted")] affiliation_id: Uuid,
    ) -> FieldResult<Affiliation> {
        let affiliation = context.load_current(&affiliation_id)?;
        AffiliationPolicy::can_delete(context, &affiliation)?;

        affiliation.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single work relation using its ID")]
    fn delete_work_relation(
        context: &Context,
        #[graphql(description = "Thoth ID of work relation to be deleted")] work_relation_id: Uuid,
    ) -> FieldResult<WorkRelation> {
        let work_relation = context.load_current(&work_relation_id)?;
        WorkRelationPolicy::can_delete(context, &work_relation)?;

        work_relation.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single reference using its ID")]
    fn delete_reference(
        context: &Context,
        #[graphql(description = "Thoth ID of reference to be deleted")] reference_id: Uuid,
    ) -> FieldResult<Reference> {
        let reference = context.load_current(&reference_id)?;
        ReferencePolicy::can_delete(context, &reference)?;

        reference.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single additional resource using its ID")]
    fn delete_additional_resource(
        context: &Context,
        #[graphql(description = "Thoth ID of additional resource to be deleted")]
        additional_resource_id: Uuid,
    ) -> FieldResult<AdditionalResource> {
        let additional_resource = context.load_current(&additional_resource_id)?;
        AdditionalResourcePolicy::can_delete(context, &additional_resource)?;

        let cleanup_plan = additional_resource_cleanup_plan(context.db(), &additional_resource)?;
        let deleted_additional_resource = additional_resource.delete(&context.db)?;
        if let Some(plan) = cleanup_plan {
            run_cleanup_plan_sync(context.s3_client(), context.cloudfront_client(), plan);
        }

        Ok(deleted_additional_resource)
    }

    #[graphql(description = "Delete a single award using its ID")]
    fn delete_award(
        context: &Context,
        #[graphql(description = "Thoth ID of award to be deleted")] award_id: Uuid,
    ) -> FieldResult<Award> {
        let award = context.load_current(&award_id)?;
        AwardPolicy::can_delete(context, &award)?;

        award.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single endorsement using its ID")]
    fn delete_endorsement(
        context: &Context,
        #[graphql(description = "Thoth ID of endorsement to be deleted")] endorsement_id: Uuid,
    ) -> FieldResult<Endorsement> {
        let endorsement = context.load_current(&endorsement_id)?;
        EndorsementPolicy::can_delete(context, &endorsement)?;

        endorsement.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single book review using its ID")]
    fn delete_book_review(
        context: &Context,
        #[graphql(description = "Thoth ID of book review to be deleted")] book_review_id: Uuid,
    ) -> FieldResult<BookReview> {
        let book_review = context.load_current(&book_review_id)?;
        BookReviewPolicy::can_delete(context, &book_review)?;

        book_review.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single featured video using its ID")]
    fn delete_work_featured_video(
        context: &Context,
        #[graphql(description = "Thoth ID of featured video to be deleted")] work_featured_video_id: Uuid,
    ) -> FieldResult<WorkFeaturedVideo> {
        let work_featured_video = context.load_current(&work_featured_video_id)?;
        WorkFeaturedVideoPolicy::can_delete(context, &work_featured_video)?;

        let cleanup_plan = work_featured_video_cleanup_plan(context.db(), &work_featured_video)?;
        let deleted_work_featured_video = work_featured_video.delete(&context.db)?;
        if let Some(plan) = cleanup_plan {
            run_cleanup_plan_sync(context.s3_client(), context.cloudfront_client(), plan);
        }

        Ok(deleted_work_featured_video)
    }

    #[graphql(description = "Delete a single abstract using its ID")]
    fn delete_abstract(
        context: &Context,
        #[graphql(description = "Thoth ID of abstract to be deleted")] abstract_id: Uuid,
    ) -> FieldResult<Abstract> {
        let r#abstract = context.load_current(&abstract_id)?;
        AbstractPolicy::can_delete(context, &r#abstract)?;

        r#abstract.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Delete a single biography using its ID")]
    fn delete_biography(
        context: &Context,
        #[graphql(description = "Thoth ID of biography to be deleted")] biography_id: Uuid,
    ) -> FieldResult<Biography> {
        let biography = context.load_current(&biography_id)?;
        BiographyPolicy::can_delete(context, &biography)?;

        biography.delete(&context.db).map_err(Into::into)
    }

    #[graphql(description = "Change the ordering of an affiliation within a contribution")]
    fn move_affiliation(
        context: &Context,
        #[graphql(description = "Thoth ID of affiliation to be moved")] affiliation_id: Uuid,
        #[graphql(
            description = "Ordinal representing position to which affiliation should be moved"
        )]
        new_ordinal: i32,
    ) -> FieldResult<Affiliation> {
        let affiliation = context.load_current(&affiliation_id)?;
        AffiliationPolicy::can_move(context, &affiliation)?;

        if new_ordinal == affiliation.affiliation_ordinal {
            // No action required
            return Ok(affiliation);
        }

        affiliation
            .change_ordinal(context, affiliation.affiliation_ordinal, new_ordinal)
            .map_err(Into::into)
    }

    #[graphql(description = "Change the ordering of a contribution within a work")]
    fn move_contribution(
        context: &Context,
        #[graphql(description = "Thoth ID of contribution to be moved")] contribution_id: Uuid,
        #[graphql(
            description = "Ordinal representing position to which contribution should be moved"
        )]
        new_ordinal: i32,
    ) -> FieldResult<Contribution> {
        let contribution = context.load_current(&contribution_id)?;
        ContributionPolicy::can_move(context, &contribution)?;

        if new_ordinal == contribution.contribution_ordinal {
            // No action required
            return Ok(contribution);
        }

        contribution
            .change_ordinal(context, contribution.contribution_ordinal, new_ordinal)
            .map_err(Into::into)
    }

    #[graphql(description = "Change the ordering of an issue within a series")]
    fn move_issue(
        context: &Context,
        #[graphql(description = "Thoth ID of issue to be moved")] issue_id: Uuid,
        #[graphql(description = "Ordinal representing position to which issue should be moved")]
        new_ordinal: i32,
    ) -> FieldResult<Issue> {
        let issue = context.load_current(&issue_id)?;
        IssuePolicy::can_move(context, &issue)?;

        if new_ordinal == issue.issue_ordinal {
            // No action required
            return Ok(issue);
        }

        issue
            .change_ordinal(context, issue.issue_ordinal, new_ordinal)
            .map_err(Into::into)
    }

    #[graphql(description = "Change the ordering of a reference within a work")]
    fn move_reference(
        context: &Context,
        #[graphql(description = "Thoth ID of reference to be moved")] reference_id: Uuid,
        #[graphql(
            description = "Ordinal representing position to which reference should be moved"
        )]
        new_ordinal: i32,
    ) -> FieldResult<Reference> {
        let reference = context.load_current(&reference_id)?;
        ReferencePolicy::can_move(context, &reference)?;

        if new_ordinal == reference.reference_ordinal {
            // No action required
            return Ok(reference);
        }

        reference
            .change_ordinal(context, reference.reference_ordinal, new_ordinal)
            .map_err(Into::into)
    }

    #[graphql(description = "Change the ordering of an additional resource within a work")]
    fn move_additional_resource(
        context: &Context,
        #[graphql(description = "Thoth ID of additional resource to be moved")]
        additional_resource_id: Uuid,
        #[graphql(
            description = "Ordinal representing position to which additional resource should be moved"
        )]
        new_ordinal: i32,
    ) -> FieldResult<AdditionalResource> {
        let additional_resource = context.load_current(&additional_resource_id)?;
        AdditionalResourcePolicy::can_move(context, &additional_resource)?;

        if new_ordinal == additional_resource.resource_ordinal {
            return Ok(additional_resource);
        }

        additional_resource
            .change_ordinal(context, additional_resource.resource_ordinal, new_ordinal)
            .map_err(Into::into)
    }

    #[graphql(description = "Change the ordering of an award within a work")]
    fn move_award(
        context: &Context,
        #[graphql(description = "Thoth ID of award to be moved")] award_id: Uuid,
        #[graphql(description = "Ordinal representing position to which award should be moved")]
        new_ordinal: i32,
    ) -> FieldResult<Award> {
        let award = context.load_current(&award_id)?;
        AwardPolicy::can_move(context, &award)?;

        if new_ordinal == award.award_ordinal {
            return Ok(award);
        }

        award
            .change_ordinal(context, award.award_ordinal, new_ordinal)
            .map_err(Into::into)
    }

    #[graphql(description = "Change the ordering of an endorsement within a work")]
    fn move_endorsement(
        context: &Context,
        #[graphql(description = "Thoth ID of endorsement to be moved")] endorsement_id: Uuid,
        #[graphql(
            description = "Ordinal representing position to which endorsement should be moved"
        )]
        new_ordinal: i32,
    ) -> FieldResult<Endorsement> {
        let endorsement = context.load_current(&endorsement_id)?;
        EndorsementPolicy::can_move(context, &endorsement)?;

        if new_ordinal == endorsement.endorsement_ordinal {
            return Ok(endorsement);
        }

        endorsement
            .change_ordinal(context, endorsement.endorsement_ordinal, new_ordinal)
            .map_err(Into::into)
    }

    #[graphql(description = "Change the ordering of a book review within a work")]
    fn move_book_review(
        context: &Context,
        #[graphql(description = "Thoth ID of book review to be moved")] book_review_id: Uuid,
        #[graphql(
            description = "Ordinal representing position to which book review should be moved"
        )]
        new_ordinal: i32,
    ) -> FieldResult<BookReview> {
        let book_review = context.load_current(&book_review_id)?;
        BookReviewPolicy::can_move(context, &book_review)?;

        if new_ordinal == book_review.review_ordinal {
            return Ok(book_review);
        }

        book_review
            .change_ordinal(context, book_review.review_ordinal, new_ordinal)
            .map_err(Into::into)
    }

    #[graphql(description = "Change the ordering of a subject within a work")]
    fn move_subject(
        context: &Context,
        #[graphql(description = "Thoth ID of subject to be moved")] subject_id: Uuid,
        #[graphql(description = "Ordinal representing position to which subject should be moved")]
        new_ordinal: i32,
    ) -> FieldResult<Subject> {
        let subject = context.load_current(&subject_id)?;
        SubjectPolicy::can_move(context, &subject)?;

        if new_ordinal == subject.subject_ordinal {
            // No action required
            return Ok(subject);
        }

        subject
            .change_ordinal(context, subject.subject_ordinal, new_ordinal)
            .map_err(Into::into)
    }

    #[graphql(description = "Change the ordering of a work relation within a work")]
    fn move_work_relation(
        context: &Context,
        #[graphql(description = "Thoth ID of work relation to be moved")] work_relation_id: Uuid,
        #[graphql(
            description = "Ordinal representing position to which work relation should be moved"
        )]
        new_ordinal: i32,
    ) -> FieldResult<WorkRelation> {
        let work_relation = context.load_current(&work_relation_id)?;
        WorkRelationPolicy::can_move(context, &work_relation)?;

        if new_ordinal == work_relation.relation_ordinal {
            // No action required
            return Ok(work_relation);
        }

        work_relation
            .change_ordinal(context, work_relation.relation_ordinal, new_ordinal)
            .map_err(Into::into)
    }

    #[graphql(
        description = "Start uploading a publication file (e.g. PDF, EPUB, XML) for a given publication. Returns an upload session ID, a presigned S3 PUT URL, and required PUT headers."
    )]
    async fn init_publication_file_upload(
        context: &Context,
        #[graphql(description = "Input for starting a publication file upload")]
        data: NewPublicationFileUpload,
    ) -> FieldResult<FileUploadResponse> {
        let publication: Publication = context.load_current(&data.publication_id)?;

        let new_upload: NewFileUpload = data.into();
        FilePolicy::can_create(context, &new_upload, Some(publication.publication_type))?;

        let work: Work = context.load_current(&publication.work_id)?;
        work.doi.ok_or(ThothError::WorkMissingDoiForFileUpload)?;

        let imprint: Imprint = context.load_current(&work.imprint_id)?;
        let storage_config = StorageConfig::from_imprint(&imprint)?;

        new_upload
            .create_upload_response(&context.db, context.s3_client(), &storage_config, 30)
            .await
            .map_err(Into::into)
    }

    #[graphql(
        description = "Start uploading a front cover image for a given work. Front covers must be JPEG ('image/jpeg', '.jpg' or '.jpeg' filenames); the hosted cover is stored under a canonical '.jpg' key. Returns an upload session ID, a presigned S3 PUT URL, and required PUT headers."
    )]
    async fn init_frontcover_file_upload(
        context: &Context,
        #[graphql(description = "Input for starting a front cover upload")]
        data: NewFrontcoverFileUpload,
    ) -> FieldResult<FileUploadResponse> {
        let work: Work = context.load_current(&data.work_id)?;

        let new_upload: NewFileUpload = data.into();
        FilePolicy::can_create(context, &new_upload, None)?;

        work.doi.ok_or(ThothError::WorkMissingDoiForFileUpload)?;

        let imprint: Imprint = context.load_current(&work.imprint_id)?;
        let storage_config = StorageConfig::from_imprint(&imprint)?;

        new_upload
            .create_upload_response(&context.db, context.s3_client(), &storage_config, 30)
            .await
            .map_err(Into::into)
    }

    #[graphql(
        description = "Start uploading a file for an additional resource. Supported resource types include AUDIO, VIDEO, IMAGE, DOCUMENT, DATASET, and SPREADSHEET."
    )]
    async fn init_additional_resource_file_upload(
        context: &Context,
        #[graphql(description = "Input for starting an additional resource upload")]
        data: NewAdditionalResourceFileUpload,
    ) -> FieldResult<FileUploadResponse> {
        let additional_resource: AdditionalResource =
            context.load_current(&data.additional_resource_id)?;
        context.require_cdn_write_for(&additional_resource)?;

        let new_upload: NewFileUpload = data.into();
        FilePolicy::validate_resource_file_extension(
            &new_upload.declared_extension,
            additional_resource.resource_type,
        )?;
        FilePolicy::validate_resource_file_mime_type(
            additional_resource.resource_type,
            &new_upload.declared_mime_type,
        )?;

        let work: Work = context.load_current(&additional_resource.work_id)?;
        work.doi.ok_or(ThothError::WorkMissingDoiForFileUpload)?;

        let imprint: Imprint = context.load_current(&work.imprint_id)?;
        let storage_config = StorageConfig::from_imprint(&imprint)?;

        new_upload
            .create_upload_response(&context.db, context.s3_client(), &storage_config, 30)
            .await
            .map_err(Into::into)
    }

    #[graphql(
        description = "Start uploading a hosted featured video for a work. The uploaded file is promoted to a DOI-scoped resource path."
    )]
    async fn init_work_featured_video_file_upload(
        context: &Context,
        #[graphql(description = "Input for starting a featured video upload")]
        data: NewWorkFeaturedVideoFileUpload,
    ) -> FieldResult<FileUploadResponse> {
        let work_featured_video: WorkFeaturedVideo =
            context.load_current(&data.work_featured_video_id)?;
        context.require_cdn_write_for(&work_featured_video)?;

        let new_upload: NewFileUpload = data.into();
        FilePolicy::validate_resource_file_extension(
            &new_upload.declared_extension,
            ResourceType::Video,
        )?;
        FilePolicy::validate_resource_file_mime_type(
            ResourceType::Video,
            &new_upload.declared_mime_type,
        )?;

        let work: Work = context.load_current(&work_featured_video.work_id)?;
        work.doi.ok_or(ThothError::WorkMissingDoiForFileUpload)?;

        let imprint: Imprint = context.load_current(&work.imprint_id)?;
        let storage_config = StorageConfig::from_imprint(&imprint)?;

        new_upload
            .create_upload_response(&context.db, context.s3_client(), &storage_config, 30)
            .await
            .map_err(Into::into)
    }

    #[graphql(
        description = "Complete a file upload, validate it, and promote it to its final DOI-based location."
    )]
    async fn complete_file_upload(
        context: &Context,
        #[graphql(description = "Input for completing a file upload")] data: CompleteFileUpload,
    ) -> FieldResult<File> {
        let file_upload: FileUpload = context.load_current(&data.file_upload_id)?;
        FilePolicy::can_delete(context, &file_upload)?;

        let (work, publication, additional_resource, work_featured_video) =
            file_upload.load_scope(context)?;
        let doi = work
            .doi
            .as_ref()
            .ok_or(ThothError::WorkMissingDoiForFileUpload)?;

        let imprint: Imprint = context.load_current(&work.imprint_id)?;
        let storage_config = StorageConfig::from_imprint(&imprint)?;

        let s3_client = context.s3_client();
        let cloudfront_client = context.cloudfront_client();

        let temp_key = temp_key(&file_upload.file_upload_id);
        let (bytes, mime_type) =
            head_object(s3_client, &storage_config.s3_bucket, &temp_key).await?;
        let resource_type = match file_upload.file_type {
            crate::model::file::FileType::AdditionalResource => Some(
                additional_resource
                    .as_ref()
                    .map(|resource| resource.resource_type)
                    .ok_or(ThothError::AdditionalResourceFileUploadMissingAdditionalResourceId)?,
            ),
            crate::model::file::FileType::WorkFeaturedVideo => {
                work_featured_video
                    .as_ref()
                    .ok_or(ThothError::WorkFeaturedVideoFileUploadMissingWorkFeaturedVideoId)?;
                Some(ResourceType::Video)
            }
            crate::model::file::FileType::Frontcover
            | crate::model::file::FileType::Publication => None,
        };
        FilePolicy::can_complete_upload(
            context,
            &file_upload,
            publication.as_ref().map(|pubn| pubn.publication_type),
            resource_type,
            bytes,
            &mime_type,
        )?;

        let featured_video_dimensions = if matches!(
            file_upload.file_type,
            crate::model::file::FileType::WorkFeaturedVideo
        ) {
            probe_video_dimensions(
                s3_client,
                &storage_config.s3_bucket,
                &temp_key,
                &file_upload.declared_extension,
                bytes,
            )
            .await
        } else {
            None
        };

        let canonical_key = file_upload.canonical_key(doi)?;
        let cdn_url = build_cdn_url(&storage_config.cdn_domain, &canonical_key);

        // Validate related metadata BEFORE the irreversible S3 copy and the file
        // record insert. persist_file_record and sync_related_metadata are not in
        // a single transaction, so letting sync_related_metadata fail here would
        // leave an orphaned file record and final S3 object behind.
        file_upload.precheck_related_metadata(context, &work, &cdn_url)?;

        copy_temp_object_to_final(
            s3_client,
            &storage_config.s3_bucket,
            &temp_key,
            &canonical_key,
        )
        .await?;

        let (file, old_object_key) = file_upload.persist_file_record(
            context,
            &canonical_key,
            &cdn_url,
            &mime_type,
            bytes,
        )?;
        file_upload.sync_related_metadata(
            context,
            &work,
            &cdn_url,
            &file.sha256,
            featured_video_dimensions,
        )?;

        reconcile_replaced_object(
            s3_client,
            cloudfront_client,
            &storage_config.s3_bucket,
            &storage_config.cloudfront_dist_id,
            old_object_key.as_deref(),
            &canonical_key,
        )
        .await?;

        file_upload.clone().delete(&context.db)?;

        delete_object(s3_client, &storage_config.s3_bucket, &temp_key).await?;

        Ok(file)
    }

    #[graphql(description = "Delete a single contact using its ID")]
    fn delete_contact(
        context: &Context,
        #[graphql(description = "Thoth ID of contact to be deleted")] contact_id: Uuid,
    ) -> FieldResult<Contact> {
        let contact = context.load_current(&contact_id)?;
        ContactPolicy::can_delete(context, &contact)?;

        contact.delete(&context.db).map_err(Into::into)
    }

    #[graphql(
        description = "Create a new metric platform with the specified values. Superuser only. The code is stored exactly as supplied and becomes the platform's stable identifier. Records one before/after audit entry atomically with the creation. Creates no source, mapping or collection behaviour"
    )]
    fn create_metric_platform(
        context: &Context,
        #[graphql(description = "Values for metric platform to be created")]
        data: NewMetricPlatform,
    ) -> FieldResult<MetricPlatform> {
        authorize_metric_registry_admin(context)
            .and_then(|actor| create_metric_platform(&context.db, actor, &data))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Replace a metric platform's mutable values, selected by its exact stable code. Superuser only. This is a complete replacement of displayName, enabled and publicDescription, not a partial patch; the code and ownershipClass cannot be changed. A request that matches the stored values changes nothing, moves no timestamp and records no audit entry. Any real change records one before/after audit entry atomically"
    )]
    fn update_metric_platform(
        context: &Context,
        #[graphql(description = "Values for metric platform to be updated")]
        data: PatchMetricPlatform,
    ) -> FieldResult<MetricPlatform> {
        authorize_metric_registry_admin(context)
            .and_then(|actor| update_metric_platform(&context.db, actor, &data))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Create a new metric measure with the specified values. Superuser only. The code is stored exactly as supplied and becomes the measure's stable identifier. Records one before/after audit entry atomically with the creation"
    )]
    fn create_metric_measure(
        context: &Context,
        #[graphql(description = "Values for metric measure to be created")] data: NewMetricMeasure,
    ) -> FieldResult<MetricMeasure> {
        authorize_metric_registry_admin(context)
            .and_then(|actor| create_metric_measure(&context.db, actor, &data))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Replace a metric measure's mutable values, selected by its exact stable code. Superuser only. This is a complete replacement of displayName, publicVisibility, definition, methodologyVersion and enabled, not a partial patch; the code and the canonical semantic values category, unit, allowNegative, additiveAcrossTime and additiveAcrossWorks cannot be changed. A request that matches the stored values changes nothing, moves no timestamp and records no audit entry"
    )]
    fn update_metric_measure(
        context: &Context,
        #[graphql(description = "Values for metric measure to be updated")]
        data: PatchMetricMeasure,
    ) -> FieldResult<MetricMeasure> {
        authorize_metric_registry_admin(context)
            .and_then(|actor| update_metric_measure(&context.db, actor, &data))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Create a new metric platform/measure mapping, referencing its platform and measure by their exact stable codes. Superuser only. Records one before/after audit entry atomically with the creation. Creating a mapping starts, schedules and enqueues no downstream activity of any kind"
    )]
    fn create_metric_platform_measure(
        context: &Context,
        #[graphql(description = "Values for metric platform/measure mapping to be created")]
        data: NewMetricPlatformMeasure,
    ) -> FieldResult<MetricPlatformMeasure> {
        authorize_metric_registry_admin(context)
            .and_then(|actor| create_metric_platform_measure(&context.db, actor, &data))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Replace a metric platform/measure mapping's mutable values, selected by the exact stable codes of its platform and measure. Superuser only. This is a complete replacement, not a partial patch; the mapped platform and measure cannot be changed. A request that matches the stored values changes nothing and records no audit entry. Changing directCollection enqueues, backfills and activates nothing"
    )]
    fn update_metric_platform_measure(
        context: &Context,
        #[graphql(description = "Values for metric platform/measure mapping to be updated")]
        data: PatchMetricPlatformMeasure,
    ) -> FieldResult<MetricPlatformMeasure> {
        authorize_metric_registry_admin(context)
            .and_then(|actor| update_metric_platform_measure(&context.db, actor, &data))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Create a new metric source with the specified values. Superuser only. The code and driverKey are stored exactly as supplied; a DRIVER source requires a non-blank driverKey and every other acquisition type requires none. Records one before/after audit entry atomically with the creation. Creates no account, driver, checkpoint or collection behaviour"
    )]
    fn create_metric_source(
        context: &Context,
        #[graphql(description = "Values for metric source to be created")] data: NewMetricSource,
    ) -> FieldResult<MetricSource> {
        authorize_metric_registry_admin(context)
            .and_then(|actor| create_metric_source(&context.db, actor, &data))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Replace a metric source's mutable values, selected by its exact stable code. Superuser only. This is a complete replacement of enabled, defaultLookbackDays and defaultFinalizationDelayDays, not a partial patch; the code, acquisitionType and driverKey cannot be changed. A request that matches the stored values changes nothing and records no audit entry. Any real change records one before/after audit entry atomically"
    )]
    fn update_metric_source(
        context: &Context,
        #[graphql(description = "Values for metric source to be updated")] data: PatchMetricSource,
    ) -> FieldResult<MetricSource> {
        authorize_metric_registry_admin(context)
            .and_then(|actor| update_metric_source(&context.db, actor, &data))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Create a new metric source account, referencing its source and platform by their exact stable codes and supplying its closed typed configuration. Superuser only. Records one before/after audit entry atomically with the creation. Creating an account starts, schedules and collects nothing"
    )]
    fn create_metric_source_account(
        context: &Context,
        #[graphql(description = "Values for metric source account to be created")]
        data: NewMetricSourceAccount,
    ) -> FieldResult<MetricSourceAccount> {
        authorize_metric_registry_admin(context)
            .and_then(|actor| create_metric_source_account(&context.db, actor, &data))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Replace a metric source account's mutable values, selected by its exact stable code. Superuser only. This is a complete replacement of configuration and enabled, not a partial patch; the code, source, platform, externalKey and expectedPublisherId cannot be changed. A request that matches the stored values changes nothing and records no audit entry. An account whose stored configuration is outside the supported representations is neither updated nor audited"
    )]
    fn update_metric_source_account(
        context: &Context,
        #[graphql(description = "Values for metric source account to be updated")]
        data: PatchMetricSourceAccount,
    ) -> FieldResult<MetricSourceAccount> {
        authorize_metric_registry_admin(context)
            .and_then(|actor| update_metric_source_account(&context.db, actor, &data))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Replace a metric source account's coverage window and succession, selected by its exact stable code. Superuser only. This is a complete replacement of windowStart, windowEnd and succession, where null clears one; the window runs from windowStart inclusive to windowEnd exclusive, and the account's coverage counts only inside it. A window alone never lowers what a day requires, and accounts stand in for each other only inside a succession: a label that groups accounts of one publisher and platform only, asserting that they collect one source of traffic, so that on each day the members whose window contains it must together assert it. A request that matches the stored values changes nothing and records no audit entry, and any real change records one before/after audit entry atomically. An account whose stored configuration is outside the supported representations is neither updated nor audited"
    )]
    fn update_metric_source_account_window(
        context: &Context,
        #[graphql(description = "The exact stable code of the metric source account")] code: String,
        #[graphql(
            description = "The first day the account's coverage counts, inclusive, or null for no start"
        )]
        window_start: Option<Date>,
        #[graphql(
            description = "The day from which the account's coverage no longer counts, exclusive, or null for no end. It must be after windowStart"
        )]
        window_end: Option<Date>,
        #[graphql(
            description = "The account's succession: 1 to 64 lowercase letters, digits and single hyphens, shared only by accounts of one publisher and platform that collect one source of traffic, or null for none"
        )]
        succession: Option<String>,
    ) -> FieldResult<MetricSourceAccount> {
        let data = MetricSourceAccountWindow {
            code,
            window_start: window_start.map(Into::into),
            window_end: window_end.map(Into::into),
            succession,
        };
        authorize_metric_registry_admin(context)
            .and_then(|actor| update_metric_source_account_window(&context.db, actor, &data))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Recompute the native-month projection of every work now under a publisher's imprints from its canonical records, in chunks of at most 50 works, each its own transaction. Superuser only. It changes no canonical record, is idempotent, and runs beside ingestion and reads; a chunk that fails leaves the earlier chunks committed and exact, and is retried by calling it again"
    )]
    fn recompute_metric_native_months(
        context: &Context,
        #[graphql(description = "The publisher whose works are recomputed")] publisher_id: Uuid,
    ) -> FieldResult<MetricNativeMonthRecomputeResult> {
        authorize_metric_registry_admin(context)
            .and_then(|_| recompute_metric_native_months(&context.db, publisher_id))
            .map_err(IntoFieldError::into_field_error)
    }

    // ----------------------------------------------------------------------
    // Async job engine (`THOTH-ASYNC-01-ENGINE-01B`)
    //
    // Ten executor operations, each authorized through the executor map
    // before the engine runs, and four operator commands, each superuser
    // only. Every engine call runs in its own engine-owned READ COMMITTED
    // transaction with the registry the `Context` carries.
    // ----------------------------------------------------------------------

    // ----------------------------------------------------------------------
    // Release R emission commands (R1, thoth#1141 section 12). Superuser only; each command row is
    // committed before its SQL function runs as one autocommit statement.
    // ----------------------------------------------------------------------

    #[graphql(
        description = "Switch emission of event kinds on or off (Release R). Superuser only. A start is followed by the arm, so the first epoch can open only once the floor settles"
    )]
    fn async_switch_emission(
        context: &Context,
        #[graphql(description = "The kinds, direction, authority and reason")]
        input: SwitchAsyncEmissionInput,
    ) -> FieldResult<AsyncEmissionCommandResult> {
        context
            .require_superuser()
            .map_err(IntoFieldError::into_field_error)?;
        let actor = context
            .user_id()
            .map_err(IntoFieldError::into_field_error)?;
        crate::model::async_event::commands::switch_emission(
            &context.db,
            &crate::model::async_event::commands::Audit {
                request_id: input.request_id,
                actor,
                authority: &input.authority,
                reason: &input.reason,
            },
            &input.kinds,
            input.enabled,
            input.gap_authority.as_deref(),
        )
        .map(AsyncEmissionCommandResult::from)
        .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Record a period in which writes may have committed without events (Release R). Superuser only"
    )]
    fn async_record_emission_gap(
        context: &Context,
        #[graphql(description = "The kinds, cause, start, authority and reason")]
        input: RecordAsyncEmissionGapInput,
    ) -> FieldResult<AsyncEmissionCommandResult> {
        context
            .require_superuser()
            .map_err(IntoFieldError::into_field_error)?;
        let actor = context
            .user_id()
            .map_err(IntoFieldError::into_field_error)?;
        crate::model::async_event::commands::record_gap(
            &context.db,
            &crate::model::async_event::commands::Audit {
                request_id: input.request_id,
                actor,
                authority: &input.authority,
                reason: &input.reason,
            },
            &input.kinds,
            &input.cause,
            &input.from_at,
        )
        .map(AsyncEmissionCommandResult::from)
        .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Close a recorded emission gap (Release R). Superuser only. Gaps other than SWITCH_STOP and TRIGGER_DISABLED take two calls"
    )]
    fn async_close_emission_gap(
        context: &Context,
        #[graphql(description = "The gap, the assertion, authority and reason")]
        input: CloseAsyncEmissionGapInput,
    ) -> FieldResult<AsyncEmissionCommandResult> {
        context
            .require_superuser()
            .map_err(IntoFieldError::into_field_error)?;
        let actor = context
            .user_id()
            .map_err(IntoFieldError::into_field_error)?;
        crate::model::async_event::commands::close_gap(
            &context.db,
            &crate::model::async_event::commands::Audit {
                request_id: input.request_id,
                actor,
                authority: &input.authority,
                reason: &input.reason,
            },
            input.gap_id,
            input.assertion,
        )
        .map(AsyncEmissionCommandResult::from)
        .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Re-emit WORK_CHANGED for up to 1000 works (Release R). Superuser only"
    )]
    fn async_reemit_work_events(
        context: &Context,
        #[graphql(description = "The works, authority and reason")]
        input: ReemitAsyncWorkEventsInput,
    ) -> FieldResult<AsyncEmissionCommandResult> {
        context
            .require_superuser()
            .map_err(IntoFieldError::into_field_error)?;
        let actor = context
            .user_id()
            .map_err(IntoFieldError::into_field_error)?;
        crate::model::async_event::commands::reemit_work(
            &context.db,
            &crate::model::async_event::commands::Audit {
                request_id: input.request_id,
                actor,
                authority: &input.authority,
                reason: &input.reason,
            },
            &input.work_ids,
        )
        .map(AsyncEmissionCommandResult::from)
        .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(description = "Register a route (Release R). Superuser only")]
    fn async_register_route(
        context: &Context,
        #[graphql(description = "The command input")] input: RegisterAsyncRouteInput,
    ) -> FieldResult<AsyncEmissionCommandResult> {
        context
            .require_superuser()
            .map_err(IntoFieldError::into_field_error)?;
        let actor = context
            .user_id()
            .map_err(IntoFieldError::into_field_error)?;
        let audit = crate::model::async_event::commands::Audit {
            request_id: input.request_id,
            actor,
            authority: &input.authority,
            reason: &input.reason,
        };
        crate::model::async_route::commands::register_route(
            &context.db,
            &audit,
            &input.route_key,
            &input.owning_domain,
            &input.consumer_identity,
        )
        .map(AsyncEmissionCommandResult::from)
        .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(description = "Create a route revision (Release R). Superuser only")]
    fn async_create_route_revision(
        context: &Context,
        #[graphql(description = "The command input")] input: CreateAsyncRouteRevisionInput,
    ) -> FieldResult<AsyncEmissionCommandResult> {
        context
            .require_superuser()
            .map_err(IntoFieldError::into_field_error)?;
        let actor = context
            .user_id()
            .map_err(IntoFieldError::into_field_error)?;
        let audit = crate::model::async_event::commands::Audit {
            request_id: input.request_id,
            actor,
            authority: &input.authority,
            reason: &input.reason,
        };
        {
            let versions: Vec<i16> = input
                .accepted_versions
                .iter()
                .map(|v| i16::try_from(*v))
                .collect::<Result<_, _>>()
                .map_err(|_| FieldError::from("accepted_versions out of range"))?;
            let compat = match (&input.compat_policy_id, input.compat_policy_version) {
                (Some(id), Some(version)) => Some((id.as_str(), version)),
                (None, None) => None,
                _ => return Err(FieldError::from("compat policy needs both id and version")),
            };
            crate::model::async_route::commands::create_revision(
                &context.db,
                &audit,
                &input.route_key,
                &crate::model::async_route::commands::RevisionSpec {
                    consumed_event_kind: &input.consumed_event_kind,
                    accepted_versions: &versions,
                    job_kind: &input.job_kind,
                    materializer_contract_version: input.materializer_contract_version,
                    compat_policy: compat,
                },
            )
        }
        .map(AsyncEmissionCommandResult::from)
        .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(description = "Open the first epoch of a route (Release R). Superuser only")]
    fn async_open_route_epoch(
        context: &Context,
        #[graphql(description = "The command input")] input: AsyncRouteEpochInput,
    ) -> FieldResult<AsyncEmissionCommandResult> {
        context
            .require_superuser()
            .map_err(IntoFieldError::into_field_error)?;
        let actor = context
            .user_id()
            .map_err(IntoFieldError::into_field_error)?;
        let audit = crate::model::async_event::commands::Audit {
            request_id: input.request_id,
            actor,
            authority: &input.authority,
            reason: &input.reason,
        };
        crate::model::async_route::commands::open_epoch(
            &context.db,
            &audit,
            &input.route_key,
            input.revision_id,
            &input.deployment_ref,
        )
        .map(AsyncEmissionCommandResult::from)
        .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(description = "Close the open epoch of a route (Release R). Superuser only")]
    fn async_close_route_epoch(
        context: &Context,
        #[graphql(description = "The command input")] input: AsyncRouteBoundaryInput,
    ) -> FieldResult<AsyncEmissionCommandResult> {
        context
            .require_superuser()
            .map_err(IntoFieldError::into_field_error)?;
        let actor = context
            .user_id()
            .map_err(IntoFieldError::into_field_error)?;
        let audit = crate::model::async_event::commands::Audit {
            request_id: input.request_id,
            actor,
            authority: &input.authority,
            reason: &input.reason,
        };
        crate::model::async_route::commands::close_epoch(&context.db, &audit, &input.route_key)
            .map(AsyncEmissionCommandResult::from)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(description = "Transition a route to another revision (Release R). Superuser only")]
    fn async_transition_route_epoch(
        context: &Context,
        #[graphql(description = "The command input")] input: AsyncRouteEpochInput,
    ) -> FieldResult<AsyncEmissionCommandResult> {
        context
            .require_superuser()
            .map_err(IntoFieldError::into_field_error)?;
        let actor = context
            .user_id()
            .map_err(IntoFieldError::into_field_error)?;
        let audit = crate::model::async_event::commands::Audit {
            request_id: input.request_id,
            actor,
            authority: &input.authority,
            reason: &input.reason,
        };
        crate::model::async_route::commands::transition_epoch(
            &context.db,
            &audit,
            &input.route_key,
            input.revision_id,
            &input.deployment_ref,
        )
        .map(AsyncEmissionCommandResult::from)
        .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(description = "Withdraw a route revision (Release R). Superuser only")]
    fn async_withdraw_route_revision(
        context: &Context,
        #[graphql(description = "The command input")] input: WithdrawAsyncRouteRevisionInput,
    ) -> FieldResult<AsyncEmissionCommandResult> {
        context
            .require_superuser()
            .map_err(IntoFieldError::into_field_error)?;
        let actor = context
            .user_id()
            .map_err(IntoFieldError::into_field_error)?;
        let audit = crate::model::async_event::commands::Audit {
            request_id: input.request_id,
            actor,
            authority: &input.authority,
            reason: &input.reason,
        };
        {
            let plan: serde_json::Value = serde_json::from_str(&input.plan)
                .map_err(|_| FieldError::from("plan is not valid JSON"))?;
            crate::model::async_route::commands::withdraw_revision(
                &context.db,
                &audit,
                &input.route_key,
                input.revision_id,
                &plan,
            )
        }
        .map(AsyncEmissionCommandResult::from)
        .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(description = "Retire a route (Release R). Superuser only")]
    fn async_retire_route(
        context: &Context,
        #[graphql(description = "The command input")] input: AsyncRouteBoundaryInput,
    ) -> FieldResult<AsyncEmissionCommandResult> {
        context
            .require_superuser()
            .map_err(IntoFieldError::into_field_error)?;
        let actor = context
            .user_id()
            .map_err(IntoFieldError::into_field_error)?;
        let audit = crate::model::async_event::commands::Audit {
            request_id: input.request_id,
            actor,
            authority: &input.authority,
            reason: &input.reason,
        };
        crate::model::async_route::commands::retire_route(&context.db, &audit, &input.route_key)
            .map(AsyncEmissionCommandResult::from)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Claim ready async jobs of the requested kinds and payload versions. Requires the DISSEMINATION_WORKER role, and every requested kind this server knows must be one that role executes, or nothing is claimed. A request claims at most once: a later claim field with the same field name and arguments returns the same result, and any other is refused with ASYNC_JOB_DUPLICATE_CLAIM, so send a claim as the only field of its request"
    )]
    fn claim_async_jobs(
        context: &Context,
        #[graphql(
            description = "The executor name, the kinds with their payload versions, and the bounds"
        )]
        input: ClaimAsyncJobsInput,
    ) -> FieldResult<Option<AsyncJobClaimResult>> {
        run_async_job_claim(context, AsyncJobClaimField::Execution, &input).map(Some)
    }

    #[graphql(
        description = "Renew the lease of an execution or reconciliation claim. Requires the DISSEMINATION_WORKER role and the current claim token, and the lease must not have expired. The lease never passes the attempt's runtime deadline"
    )]
    fn renew_async_job_lease(
        context: &Context,
        #[graphql(description = "The claim and the requested lease")]
        input: RenewAsyncJobLeaseInput,
    ) -> FieldResult<AsyncJobLeaseRenewal> {
        authorize_executor(context)
            .map(|profile| profile.worker_claim(input.async_job_id, input.claim_token))
            .and_then(|claim| {
                with_engine_transaction(&context.db, |conn| {
                    renew_on(conn, context.async_registry, &claim, input.lease_seconds)
                })
            })
            .map(AsyncJobLeaseRenewal::from)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Record that a claimed job's external effect is starting. The kind's effect window must remain on both the lease and the attempt's runtime deadline. Requires the DISSEMINATION_WORKER role and the current claim token"
    )]
    fn mark_async_job_effect_started(
        context: &Context,
        #[graphql(description = "The claimed job and its claim token")] input: AsyncJobClaimInput,
    ) -> FieldResult<AsyncJob> {
        authorize_executor(context)
            .map(|profile| profile.worker_claim(input.async_job_id, input.claim_token))
            .and_then(|claim| {
                with_engine_transaction(&context.db, |conn| {
                    mark_effect_started_on(conn, context.async_registry, &claim)
                })
            })
            .map(AsyncJob::from)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Record that the provider acknowledged a claimed job's external effect. Requires the DISSEMINATION_WORKER role and the current claim token"
    )]
    fn mark_async_job_effect_confirmed(
        context: &Context,
        #[graphql(description = "The claimed job, its claim token and the provider's reference")]
        input: MarkAsyncJobEffectConfirmedInput,
    ) -> FieldResult<AsyncJob> {
        authorize_executor(context)
            .map(|profile| profile.worker_claim(input.async_job_id, input.claim_token))
            .and_then(|claim| {
                with_engine_transaction(&context.db, |conn| {
                    mark_effect_confirmed_on(
                        conn,
                        context.async_registry,
                        &claim,
                        input.provider_ref.as_deref(),
                    )
                })
            })
            .map(AsyncJob::from)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Checkpoint a claimed job and yield it until resumeAt, keeping its targets held. If the job's waiting deadline has passed, it moves to RECONCILIATION_REQUIRED or FAILED instead, as the returned status shows. Requires the DISSEMINATION_WORKER role and the current claim token"
    )]
    fn wait_async_job(
        context: &Context,
        #[graphql(
            description = "The claimed job, its claim token, the checkpoint and when to resume"
        )]
        input: WaitAsyncJobInput,
    ) -> FieldResult<AsyncJob> {
        authorize_executor(context)
            .map(|profile| profile.worker_claim(input.async_job_id, input.claim_token))
            .and_then(|claim| {
                with_engine_transaction(&context.db, |conn| {
                    wait_on(conn, context.async_registry, &claim, input.wait_request())
                })
            })
            .map(AsyncJob::from)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Complete a claimed job with its evidence. The returned status is SUCCEEDED, or RECONCILIATION_REQUIRED when evidence given after the effect started cannot be recorded. Requires the DISSEMINATION_WORKER role and the current claim token"
    )]
    fn complete_async_job(
        context: &Context,
        #[graphql(description = "The claimed job, its claim token, the outcome and the evidence")]
        input: CompleteAsyncJobInput,
    ) -> FieldResult<AsyncJob> {
        authorize_executor(context)
            .map(|profile| profile.worker_claim(input.async_job_id, input.claim_token))
            .and_then(|claim| {
                with_engine_transaction(&context.db, |conn| {
                    complete_on(
                        conn,
                        context.async_registry,
                        &claim,
                        input.complete_request(),
                    )
                })
            })
            .map(AsyncJob::from)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Report a claimed job's failure. Before its effect started the job is retried or fails; after that it requires reconciliation, unless the absence of the effect is proven. Requires the DISSEMINATION_WORKER role and the current claim token"
    )]
    fn fail_async_job(
        context: &Context,
        #[graphql(description = "The claimed job, its claim token and the failure")]
        input: FailAsyncJobInput,
    ) -> FieldResult<AsyncJob> {
        authorize_executor(context)
            .map(|profile| profile.worker_claim(input.async_job_id, input.claim_token))
            .and_then(|claim| {
                with_engine_transaction(&context.db, |conn| {
                    fail_on(conn, context.async_registry, &claim, input.fail_request())
                })
            })
            .map(AsyncJob::from)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Yield a claimed job before its effect started, without using its retry budget. Requires the DISSEMINATION_WORKER role and the current claim token"
    )]
    fn release_async_job(
        context: &Context,
        #[graphql(description = "The claimed job and its claim token")] input: AsyncJobClaimInput,
    ) -> FieldResult<AsyncJob> {
        authorize_executor(context)
            .map(|profile| profile.worker_claim(input.async_job_id, input.claim_token))
            .and_then(|claim| {
                with_engine_transaction(&context.db, |conn| {
                    release_on(conn, context.async_registry, &claim)
                })
            })
            .map(AsyncJob::from)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Claim async jobs that require reconciliation, as their reconciler. Requires the DISSEMINATION_WORKER role, and every requested kind this server knows must be one that role reconciles, or nothing is claimed. It shares the one claim a request may run with claimAsyncJobs"
    )]
    fn claim_async_job_reconciliations(
        context: &Context,
        #[graphql(
            description = "The executor name, the kinds with their payload versions, and the bounds"
        )]
        input: ClaimAsyncJobsInput,
    ) -> FieldResult<Option<AsyncJobClaimResult>> {
        run_async_job_claim(context, AsyncJobClaimField::Reconciliation, &input).map(Some)
    }

    #[graphql(
        description = "Resolve a claimed reconciliation with its evidence. An executor reconciler cannot accept a regression. Requires the DISSEMINATION_WORKER role and the current reconciliation claim token"
    )]
    fn resolve_async_job_reconciliation(
        context: &Context,
        #[graphql(description = "The claimed job, its claim token, the outcome and the evidence")]
        input: ResolveAsyncJobReconciliationInput,
    ) -> FieldResult<AsyncJob> {
        authorize_executor(context)
            .map(|profile| profile.worker_claim(input.async_job_id, input.claim_token))
            .and_then(|claim| {
                with_engine_transaction(&context.db, |conn| {
                    resolve_reconciliation_on(
                        conn,
                        context.async_registry,
                        &claim,
                        input.resolution(),
                    )
                })
            })
            .map(AsyncJob::from)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Cancel an async job before its effect started, in the states its kind allows; a running or waiting job whose effect started is stopped and moves to RECONCILIATION_REQUIRED instead. Superuser only. The decision, a refusal included, is recorded and returned as data"
    )]
    fn cancel_async_job(
        context: &Context,
        #[graphql(description = "The job, the reason and the request ID")]
        input: AsyncJobCommandInput,
    ) -> FieldResult<AsyncJobCommandResult> {
        authorize_async_command(context, &input.reason, input.request_id)
            .and_then(|actor| {
                with_engine_transaction(&context.db, |conn| {
                    let command = cancel_job_command_on(
                        conn,
                        context.async_registry,
                        &actor,
                        input.async_job_id,
                    )?;
                    AsyncJobCommandResult::read(conn, command)
                })
            })
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Create a new job retrying a FAILED or CANCELLED async job that provably wrote no effect, once per job and only where its kind allows. Superuser only. The decision, a refusal included, is recorded and returned as data, with the new job when applied"
    )]
    fn retry_async_job(
        context: &Context,
        #[graphql(description = "The job, the reason and the request ID")]
        input: AsyncJobCommandInput,
    ) -> FieldResult<AsyncJobCommandResult> {
        authorize_async_command(context, &input.reason, input.request_id)
            .and_then(|actor| {
                with_engine_transaction(&context.db, |conn| {
                    let command = retry_job_command_on(
                        conn,
                        context.async_registry,
                        &actor,
                        input.async_job_id,
                    )?;
                    AsyncJobCommandResult::read(conn, command)
                })
            })
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Resolve an async job that requires reconciliation with one of its kind's staff outcomes and the evidence that outcome needs. Refused while an executor holds a live reconciliation claim. Superuser only. The decision, a refusal included, is recorded and returned as data"
    )]
    fn resolve_async_job_reconciliation_as_staff(
        context: &Context,
        #[graphql(
            description = "The job, the outcome, its evidence, the reason and the request ID"
        )]
        input: ResolveAsyncJobReconciliationAsStaffInput,
    ) -> FieldResult<AsyncJobCommandResult> {
        authorize_async_command(context, &input.reason, input.request_id)
            .and_then(|actor| {
                with_engine_transaction(&context.db, |conn| {
                    let command = resolve_reconciliation_command_on(
                        conn,
                        context.async_registry,
                        &actor,
                        input.async_job_id,
                        input.resolution(),
                    )?;
                    AsyncJobCommandResult::read(conn, command)
                })
            })
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Erase an async job's recorded diagnostics: the error details, provider references and evidence of its finished attempts, and a finished job's provider reference and checkpoint. An open attempt is left unchanged. Superuser only. The decision is recorded and returned as data"
    )]
    fn redact_async_job_diagnostics(
        context: &Context,
        #[graphql(description = "The job, the reason and the request ID")]
        input: AsyncJobCommandInput,
    ) -> FieldResult<AsyncJobCommandResult> {
        authorize_async_command(context, &input.reason, input.request_id)
            .and_then(|actor| {
                with_engine_transaction(&context.db, |conn| {
                    let command =
                        redact_job_diagnostics_command_on(conn, &actor, input.async_job_id)?;
                    AsyncJobCommandResult::read(conn, command)
                })
            })
            .map_err(IntoFieldError::into_field_error)
    }
}
