pub mod sql_types {
    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "award_role"))]
    pub struct AwardRole;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "contribution_type"))]
    pub struct ContributionType;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "country_code"))]
    pub struct CountryCode;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "language_relation"))]
    pub struct LanguageRelation;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "language_code"))]
    pub struct LanguageCode;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "location_platform"))]
    pub struct LocationPlatform;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "currency_code"))]
    pub struct CurrencyCode;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "publication_type"))]
    pub struct PublicationType;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "series_type"))]
    pub struct SeriesType;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "subject_type"))]
    pub struct SubjectType;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "work_type"))]
    pub struct WorkType;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "work_status"))]
    pub struct WorkStatus;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "relation_type"))]
    pub struct RelationType;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "resource_type"))]
    pub struct ResourceType;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "locale_code"))]
    pub struct LocaleCode;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "abstract_type"))]
    pub struct AbstractType;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "markup_format"))]
    pub struct MarkupFormat;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "file_type"))]
    pub struct FileType;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "contact_type"))]
    pub struct ContactType;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "accessibility_standard"))]
    pub struct AccessibilityStandard;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "accessibility_exception"))]
    pub struct AccessibilityException;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "checksum_algorithm"))]
    pub struct ChecksumAlgorithm;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "thoth_package"))]
    pub struct ThothPackage;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "distribution_platform"))]
    pub struct DistributionPlatform;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "publisher_service_configuration_source"))]
    pub struct PublisherServiceConfigurationSource;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "distribution_job_kind"))]
    pub struct DistributionJobKind;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "distribution_job_status"))]
    pub struct DistributionJobStatus;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "distribution_job_attempt_result"))]
    pub struct DistributionJobAttemptResult;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "distribution_job_cancellation_reason"))]
    pub struct DistributionJobCancellationReason;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_platform_ownership_class"))]
    pub struct MetricPlatformOwnershipClass;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_measure_category"))]
    pub struct MetricMeasureCategory;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_measure_unit"))]
    pub struct MetricMeasureUnit;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_reporting_grain"))]
    pub struct MetricReportingGrain;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_citation_match_status"))]
    pub struct MetricCitationMatchStatus;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_citation_link_status"))]
    pub struct MetricCitationLinkStatus;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_citation_refresh_status"))]
    pub struct MetricCitationRefreshStatus;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_source_acquisition_type"))]
    pub struct MetricSourceAcquisitionType;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_import_status"))]
    pub struct MetricImportStatus;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_import_error_severity"))]
    pub struct MetricImportErrorSeverity;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_record_revision_status"))]
    pub struct MetricRecordRevisionStatus;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_record_provenance_classification"))]
    pub struct MetricRecordProvenanceClassification;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_identifier_quarantine_reconciliation_state"))]
    pub struct MetricIdentifierQuarantineReconciliationState;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_coverage_status"))]
    pub struct MetricCoverageStatus;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_publisher_platform_approval_status"))]
    pub struct MetricPublisherPlatformApprovalStatus;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_registry_history_entity"))]
    pub struct MetricRegistryHistoryEntity;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_registry_history_action"))]
    pub struct MetricRegistryHistoryAction;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_source_registry_history_entity"))]
    pub struct MetricSourceRegistryHistoryEntity;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "metric_source_registry_history_action"))]
    pub struct MetricSourceRegistryHistoryAction;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "ror_status"))]
    pub struct RorStatus;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "async_job_status"))]
    pub struct AsyncJobStatus;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "async_effect_phase"))]
    pub struct AsyncEffectPhase;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "async_job_effect_class"))]
    pub struct AsyncJobEffectClass;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "async_job_revision_mode"))]
    pub struct AsyncJobRevisionMode;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "async_job_lineage"))]
    pub struct AsyncJobLineage;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "async_attempt_purpose"))]
    pub struct AsyncAttemptPurpose;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "async_attempt_result"))]
    pub struct AsyncAttemptResult;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "async_control_command_kind"))]
    pub struct AsyncControlCommandKind;

    #[derive(diesel::sql_types::SqlType, diesel::query_builder::QueryId)]
    #[diesel(postgres_type(name = "async_control_command_outcome"))]
    pub struct AsyncControlCommandOutcome;
}

use diesel::{allow_tables_to_appear_in_same_query, joinable, table};

table! {
    use diesel::sql_types::*;
    use super::sql_types::{LocaleCode, MarkupFormat, AbstractType};

    #[sql_name = "abstract"]
    work_abstract (abstract_id) {
        abstract_id -> Uuid,
        work_id -> Uuid,
        content -> Text,
        locale_code -> LocaleCode,
        abstract_type -> AbstractType,
        canonical -> Bool,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::ResourceType;

    additional_resource (additional_resource_id) {
        additional_resource_id -> Uuid,
        work_id -> Uuid,
        title -> Text,
        description -> Nullable<Text>,
        attribution -> Nullable<Text>,
        resource_type -> ResourceType,
        doi -> Nullable<Text>,
        handle -> Nullable<Text>,
        url -> Nullable<Text>,
        date -> Nullable<Date>,
        resource_ordinal -> Int4,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    additional_resource_history (additional_resource_history_id) {
        additional_resource_history_id -> Uuid,
        additional_resource_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    affiliation (affiliation_id) {
        affiliation_id -> Uuid,
        contribution_id -> Uuid,
        institution_id -> Uuid,
        affiliation_ordinal -> Int4,
        position -> Nullable<Text>,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::LocaleCode;

    biography (biography_id) {
        biography_id -> Uuid,
        contribution_id -> Uuid,
        content -> Text,
        canonical -> Bool,
        locale_code -> LocaleCode,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::{AwardRole, CountryCode};

    award (award_id) {
        award_id -> Uuid,
        work_id -> Uuid,
        title -> Text,
        url -> Nullable<Text>,
        category -> Nullable<Text>,
        year -> Nullable<Text>,
        jury -> Nullable<Text>,
        country -> Nullable<CountryCode>,
        prize_statement -> Nullable<Text>,
        role -> Nullable<AwardRole>,
        award_ordinal -> Int4,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    award_history (award_history_id) {
        award_history_id -> Uuid,
        award_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    affiliation_history (affiliation_history_id) {
        affiliation_history_id -> Uuid,
        affiliation_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::{
        AsyncEffectPhase, AsyncJobEffectClass, AsyncJobLineage, AsyncJobRevisionMode,
        AsyncJobStatus,
    };

    async_job (async_job_id) {
        async_job_id -> Uuid,
        kind -> Text,
        payload_version -> Int2,
        payload -> Jsonb,
        idempotency_key -> Text,
        effect_class -> AsyncJobEffectClass,
        revision_mode -> AsyncJobRevisionMode,
        retry_budget -> Int2,
        max_execution_claims -> Int2,
        max_reconciliation_attempts -> Int2,
        backoff_base_seconds -> Int4,
        backoff_max_seconds -> Int4,
        source_order -> Nullable<Int8>,
        source_fingerprint -> Nullable<Text>,
        source_ref -> Nullable<Text>,
        status -> AsyncJobStatus,
        priority -> Int2,
        available_at -> Timestamptz,
        effect_phase -> AsyncEffectPhase,
        attempt_count -> Int4,
        execution_claim_count -> Int2,
        prewrite_failure_count -> Int2,
        reconciliation_attempt_count -> Int2,
        claim_token -> Nullable<Uuid>,
        claimed_by -> Nullable<Text>,
        executor_principal -> Nullable<Text>,
        claimed_at -> Nullable<Timestamptz>,
        lease_expires_at -> Nullable<Timestamptz>,
        attempt_runtime_deadline -> Nullable<Timestamptz>,
        first_claimed_at -> Nullable<Timestamptz>,
        waiting_deadline -> Nullable<Timestamptz>,
        checkpoint -> Nullable<Jsonb>,
        checkpoint_version -> Int4,
        provider_ref -> Nullable<Text>,
        terminal_at -> Nullable<Timestamptz>,
        last_outcome_code -> Nullable<Text>,
        redacted_at -> Nullable<Timestamptz>,
        lineage -> AsyncJobLineage,
        parent_job_id -> Nullable<Uuid>,
        correlation_id -> Nullable<Uuid>,
        causation_ref -> Nullable<Text>,
        created_by -> Text,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    async_job_target (async_job_id, target_key) {
        async_job_id -> Uuid,
        target_key -> Text,
    }
}

table! {
    use diesel::sql_types::*;

    async_target_hold (target_key) {
        target_key -> Text,
        async_job_id -> Uuid,
        acquired_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    async_effect_target_state (target_key) {
        target_key -> Text,
        applied_order -> Nullable<Int8>,
        applied_fingerprint -> Text,
        applied_source_ref -> Nullable<Text>,
        last_job_id -> Uuid,
        last_attempt_id -> Uuid,
        regressed_at -> Nullable<Timestamptz>,
        regressed_from_order -> Nullable<Int8>,
        regressed_from_fingerprint -> Nullable<Text>,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::{
        AsyncAttemptPurpose, AsyncAttemptResult, AsyncEffectPhase, AsyncJobStatus,
    };

    async_job_attempt (async_job_attempt_id) {
        async_job_attempt_id -> Uuid,
        async_job_id -> Uuid,
        attempt_number -> Int4,
        purpose -> AsyncAttemptPurpose,
        claim_token -> Uuid,
        claimed_by -> Text,
        executor_principal -> Text,
        control_command_id -> Nullable<Uuid>,
        started_at -> Timestamptz,
        last_heartbeat_at -> Timestamptz,
        phase_at_start -> AsyncEffectPhase,
        effect_started_at -> Nullable<Timestamptz>,
        effect_confirmed_at -> Nullable<Timestamptz>,
        finished_at -> Nullable<Timestamptz>,
        result -> Nullable<AsyncAttemptResult>,
        job_status_after -> Nullable<AsyncJobStatus>,
        outcome_code -> Nullable<Text>,
        error_code -> Nullable<Text>,
        error_detail -> Nullable<Text>,
        provider_ref -> Nullable<Text>,
        evidence -> Nullable<Jsonb>,
        redacted_at -> Nullable<Timestamptz>,
        redaction_command_id -> Nullable<Uuid>,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::{AsyncControlCommandKind, AsyncControlCommandOutcome};

    async_control_command (async_control_command_id) {
        async_control_command_id -> Uuid,
        command_kind -> AsyncControlCommandKind,
        request_id -> Uuid,
        actor_principal -> Text,
        reason -> Text,
        async_job_id -> Uuid,
        request -> Jsonb,
        outcome -> Nullable<AsyncControlCommandOutcome>,
        outcome_code -> Nullable<Text>,
        result_job_id -> Nullable<Uuid>,
        created_at -> Timestamptz,
        decided_at -> Nullable<Timestamptz>,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::AsyncJobStatus;

    async_job_transition (async_job_transition_id) {
        async_job_transition_id -> Int8,
        async_job_id -> Uuid,
        from_status -> Nullable<AsyncJobStatus>,
        to_status -> AsyncJobStatus,
        cause -> Text,
        async_job_attempt_id -> Nullable<Uuid>,
        async_control_command_id -> Nullable<Uuid>,
        occurred_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::AsyncAttemptPurpose;

    async_executor_poll (executor_name, executor_principal, kind, purpose) {
        executor_name -> Text,
        executor_principal -> Text,
        kind -> Text,
        purpose -> AsyncAttemptPurpose,
        payload_versions -> Array<Int2>,
        last_poll_at -> Timestamptz,
        last_claim_at -> Nullable<Timestamptz>,
    }
}

table! {
    use diesel::sql_types::*;

    async_recovery_failure (async_job_id) {
        async_job_id -> Uuid,
        first_failed_at -> Timestamptz,
        last_failed_at -> Timestamptz,
        failure_count -> Int4,
        error_code -> Text,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::ContactType;

    contact (contact_id) {
        contact_id -> Uuid,
        publisher_id -> Uuid,
        contact_type -> ContactType,
        email -> Text,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    contact_history (contact_history_id) {
        contact_history_id -> Uuid,
        contact_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::ContributionType;

    contribution (contribution_id) {
        contribution_id -> Uuid,
        work_id -> Uuid,
        contributor_id -> Uuid,
        contribution_type -> ContributionType,
        main_contribution -> Bool,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
        first_name -> Nullable<Text>,
        last_name -> Text,
        full_name -> Text,
        contribution_ordinal -> Int4,
    }
}

table! {
    use diesel::sql_types::*;

    contribution_history (contribution_history_id) {
        contribution_history_id -> Uuid,
        contribution_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    contributor (contributor_id) {
        contributor_id -> Uuid,
        first_name -> Nullable<Text>,
        last_name -> Text,
        full_name -> Text,
        orcid -> Nullable<Text>,
        website -> Nullable<Text>,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    contributor_history (contributor_history_id) {
        contributor_history_id -> Uuid,
        contributor_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    book_review (book_review_id) {
        book_review_id -> Uuid,
        work_id -> Uuid,
        title -> Nullable<Text>,
        author_name -> Nullable<Text>,
        reviewer_orcid -> Nullable<Text>,
        reviewer_institution_id -> Nullable<Uuid>,
        url -> Nullable<Text>,
        doi -> Nullable<Text>,
        review_date -> Nullable<Date>,
        journal_name -> Nullable<Text>,
        journal_volume -> Nullable<Text>,
        journal_number -> Nullable<Text>,
        journal_issn -> Nullable<Text>,
        page_range -> Nullable<Text>,
        text -> Nullable<Text>,
        review_ordinal -> Int4,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    book_review_history (book_review_history_id) {
        book_review_history_id -> Uuid,
        book_review_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::{
        DistributionJobCancellationReason, DistributionJobKind, DistributionJobStatus,
    };

    distribution_job (distribution_job_id) {
        distribution_job_id -> Uuid,
        kind -> DistributionJobKind,
        publisher_id -> Uuid,
        work_id -> Nullable<Uuid>,
        activation_id -> Uuid,
        status -> DistributionJobStatus,
        deduplication_key -> Text,
        attempt_count -> Int4,
        available_at -> Timestamptz,
        claim_token -> Nullable<Uuid>,
        claimed_by -> Nullable<Text>,
        claimed_at -> Nullable<Timestamptz>,
        lease_expires_at -> Nullable<Timestamptz>,
        completed_at -> Nullable<Timestamptz>,
        cancellation_reason -> Nullable<DistributionJobCancellationReason>,
        last_error_code -> Nullable<Text>,
        last_error_detail -> Nullable<Text>,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::DistributionJobAttemptResult;

    distribution_job_attempt (distribution_job_attempt_id) {
        distribution_job_attempt_id -> Uuid,
        distribution_job_id -> Uuid,
        attempt_number -> Int4,
        claim_token -> Uuid,
        claimed_by -> Text,
        started_at -> Timestamptz,
        finished_at -> Nullable<Timestamptz>,
        result -> Nullable<DistributionJobAttemptResult>,
        error_code -> Nullable<Text>,
        error_detail -> Nullable<Text>,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::DistributionPlatform;

    distribution_job_target (distribution_job_id, platform) {
        distribution_job_id -> Uuid,
        platform -> DistributionPlatform,
        created_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    endorsement (endorsement_id) {
        endorsement_id -> Uuid,
        work_id -> Uuid,
        author_name -> Text,
        author_role -> Nullable<Text>,
        author_orcid -> Nullable<Text>,
        author_institution_id -> Nullable<Uuid>,
        url -> Nullable<Text>,
        text -> Nullable<Text>,
        endorsement_ordinal -> Int4,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    endorsement_history (endorsement_history_id) {
        endorsement_history_id -> Uuid,
        endorsement_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    funding (funding_id) {
        funding_id -> Uuid,
        work_id -> Uuid,
        institution_id -> Uuid,
        program -> Nullable<Text>,
        project_name -> Nullable<Text>,
        project_shortname -> Nullable<Text>,
        grant_number -> Nullable<Text>,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    funding_history (funding_history_id) {
        funding_history_id -> Uuid,
        funding_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::CurrencyCode;
    use super::sql_types::LocaleCode;

    imprint (imprint_id) {
        imprint_id -> Uuid,
        publisher_id -> Uuid,
        imprint_name -> Text,
        imprint_url -> Nullable<Text>,
        crossmark_doi -> Nullable<Text>,
        s3_bucket -> Nullable<Text>,
        cdn_domain -> Nullable<Text>,
        cloudfront_dist_id -> Nullable<Text>,
        default_currency -> Nullable<CurrencyCode>,
        default_place -> Nullable<Text>,
        default_locale -> Nullable<LocaleCode>,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    imprint_history (imprint_history_id) {
        imprint_history_id -> Uuid,
        imprint_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
use diesel::sql_types::*;
    use super::sql_types::CountryCode;
    use super::sql_types::RorStatus;

    institution (institution_id) {
        institution_id -> Uuid,
        institution_name -> Text,
        institution_doi -> Nullable<Text>,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
        ror -> Nullable<Text>,
        country_code -> Nullable<CountryCode>,
        ror_status -> RorStatus,
        ror_successor -> Nullable<Text>,
    }
}

table! {
    use diesel::sql_types::*;

    institution_history (institution_history_id) {
        institution_history_id -> Uuid,
        institution_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    issue (issue_id) {
        issue_id -> Uuid,
        series_id -> Uuid,
        work_id -> Uuid,
        issue_ordinal -> Int4,
        issue_number -> Nullable<Int4>,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    issue_history (issue_history_id) {
        issue_history_id -> Uuid,
        issue_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::LanguageRelation;
    use super::sql_types::LanguageCode;

    language (language_id) {
        language_id -> Uuid,
        work_id -> Uuid,
        language_code -> LanguageCode,
        language_relation -> LanguageRelation,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    language_history (language_history_id) {
        language_history_id -> Uuid,
        language_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::ChecksumAlgorithm;
    use super::sql_types::LocationPlatform;

    location (location_id) {
        location_id -> Uuid,
        publication_id -> Uuid,
        landing_page -> Nullable<Text>,
        full_text_url -> Nullable<Text>,
        location_platform -> LocationPlatform,
        canonical -> Bool,
        checksum -> Nullable<Text>,
        checksum_algorithm -> Nullable<ChecksumAlgorithm>,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    location_history (location_history_id) {
        location_history_id -> Uuid,
        location_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::MetricCoverageStatus;

    metric_coverage (coverage_id) {
        coverage_id -> Uuid,
        source_account_id -> Uuid,
        import_id -> Uuid,
        platform_id -> Uuid,
        measure_id -> Uuid,
        period_start -> Date,
        period_end -> Date,
        coverage_status -> MetricCoverageStatus,
        country_coverage -> Bool,
        institution_coverage -> Bool,
        notes -> Nullable<Text>,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::{MetricCoverageStatus, MetricImportStatus};

    metric_coverage_run (source_account_id, platform_id, publisher_id, measure_id, run_start) {
        source_account_id -> Uuid,
        platform_id -> Uuid,
        publisher_id -> Uuid,
        measure_id -> Uuid,
        run_start -> Date,
        run_end -> Date,
        coverage_status -> MetricCoverageStatus,
        import_status -> MetricImportStatus,
        country_coverage -> Bool,
        institution_coverage -> Bool,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::MetricReportingGrain;

    metric_identifier_quarantine (identifier_quarantine_id) {
        identifier_quarantine_id -> Uuid,
        record_provenance_id -> Uuid,
        source_account_id -> Uuid,
        platform_id -> Uuid,
        measure_id -> Uuid,
        schema_version -> Text,
        work_doi -> Text,
        period_start -> Date,
        period_end -> Date,
        reporting_grain -> MetricReportingGrain,
        country_code -> Nullable<Text>,
        value -> Int8,
        methodology_version -> Text,
        created_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::MetricIdentifierQuarantineReconciliationState;

    metric_identifier_quarantine_reconciliation (identifier_quarantine_id) {
        identifier_quarantine_id -> Uuid,
        state -> MetricIdentifierQuarantineReconciliationState,
        attempt_count -> Int4,
        last_attempted_by -> Text,
        first_attempt_at -> Timestamptz,
        last_attempt_at -> Timestamptz,
        next_attempt_at -> Nullable<Timestamptz>,
        resolved_at -> Nullable<Timestamptz>,
        record_id -> Nullable<Uuid>,
        record_revision_id -> Nullable<Uuid>,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::MetricImportStatus;

    metric_import (import_id) {
        import_id -> Uuid,
        source_account_id -> Uuid,
        publisher_id -> Nullable<Uuid>,
        format_code -> Text,
        format_version -> Text,
        raw_object_key -> Nullable<Text>,
        raw_sha256 -> Nullable<Text>,
        upstream_report_id -> Nullable<Text>,
        period_start -> Nullable<Date>,
        period_end -> Nullable<Date>,
        status -> MetricImportStatus,
        received_count -> Int8,
        accepted_count -> Int8,
        duplicate_count -> Int8,
        revision_count -> Int8,
        conflict_count -> Int8,
        invalid_count -> Int8,
        normalizer_version -> Text,
        manifest -> Jsonb,
        created_by -> Text,
        created_at -> Timestamptz,
        completed_at -> Nullable<Timestamptz>,
    }
}

table! {
    use diesel::sql_types::*;

    metric_import_batch (import_batch_id) {
        import_batch_id -> Uuid,
        import_id -> Uuid,
        batch_key -> Text,
        request_hash -> Text,
        created_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::MetricImportErrorSeverity;

    metric_import_error (import_error_id) {
        import_error_id -> Uuid,
        import_id -> Uuid,
        row_number -> Nullable<Int8>,
        error_code -> Text,
        severity -> MetricImportErrorSeverity,
        field_name -> Nullable<Text>,
        message -> Text,
        raw_value -> Nullable<Text>,
        created_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::{MetricMeasureCategory, MetricMeasureUnit};

    metric_measure (measure_id) {
        measure_id -> Uuid,
        code -> Text,
        display_name -> Text,
        category -> MetricMeasureCategory,
        unit -> MetricMeasureUnit,
        allow_negative -> Bool,
        public_visibility -> Bool,
        additive_across_time -> Bool,
        additive_across_works -> Bool,
        definition -> Text,
        methodology_version -> Nullable<Text>,
        enabled -> Bool,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    metric_native_country_month (work_id, platform_id, measure_id, month_start, country_code) {
        work_id -> Uuid,
        platform_id -> Uuid,
        measure_id -> Uuid,
        month_start -> Date,
        country_code -> Bpchar,
        value -> Int8,
        requires_institution_coverage -> Bool,
        span_months -> Int2,
    }
}

table! {
    use diesel::sql_types::*;

    metric_native_institution_month (work_id, platform_id, measure_id, month_start, institution_id) {
        work_id -> Uuid,
        platform_id -> Uuid,
        measure_id -> Uuid,
        month_start -> Date,
        institution_id -> Uuid,
        value -> Int8,
        requires_country_coverage -> Bool,
        span_months -> Int2,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::MetricCitationMatchStatus;

    metric_citation_work_state (cited_work_id, source_id) {
        cited_work_id -> Uuid,
        source_id -> Uuid,
        match_status -> MetricCitationMatchStatus,
        last_matched_at -> Nullable<Timestamptz>,
        external_work_id -> Nullable<Text>,
        reported_count -> Nullable<Int4>,
        enumerated_count -> Nullable<Int4>,
        guard_held_count -> Nullable<Int4>,
        unconfirmed -> Bool,
        last_attempted_at -> Nullable<Timestamptz>,
        last_refreshed_at -> Nullable<Timestamptz>,
        last_error_at -> Nullable<Timestamptz>,
        last_refresh_id -> Nullable<Uuid>,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::MetricCitationLinkStatus;

    metric_citation_link (link_id) {
        link_id -> Uuid,
        cited_work_id -> Uuid,
        source_id -> Uuid,
        citing_external_id -> Text,
        citing_doi -> Nullable<Text>,
        citing_title -> Nullable<Text>,
        citing_type -> Nullable<Text>,
        citing_publication_year -> Nullable<Int2>,
        citing_publication_date -> Nullable<Date>,
        citing_sort_date -> Date,
        citing_venue -> Nullable<Text>,
        citing_authors -> Nullable<Jsonb>,
        citing_url -> Nullable<Text>,
        status -> MetricCitationLinkStatus,
        first_seen_at -> Timestamptz,
        last_seen_at -> Timestamptz,
        withdrawn_at -> Nullable<Timestamptz>,
        last_refresh_id -> Nullable<Uuid>,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::MetricCitationRefreshStatus;

    metric_citation_refresh (refresh_id) {
        refresh_id -> Uuid,
        source_account_id -> Uuid,
        claim_token_hash -> Text,
        status -> MetricCitationRefreshStatus,
        started_at -> Timestamptz,
        completed_at -> Nullable<Timestamptz>,
        works_seen -> Int4,
        works_matched -> Int4,
        works_not_found -> Int4,
        links_upserted -> Int4,
        links_withdrawn -> Int4,
        links_refused -> Int4,
        links_merged -> Int4,
        last_error -> Nullable<Text>,
    }
}

table! {
    use diesel::sql_types::*;

    metric_citation_refresh_seen (refresh_id, work_id, citing_external_id) {
        refresh_id -> Uuid,
        work_id -> Uuid,
        citing_external_id -> Text,
    }
}

table! {
    use diesel::sql_types::*;

    metric_citation_batch (refresh_id, batch_key) {
        refresh_id -> Uuid,
        batch_key -> Text,
        payload_hash -> Text,
        outcome -> Jsonb,
        committed_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    metric_native_month (work_id, platform_id, measure_id, month_start) {
        work_id -> Uuid,
        platform_id -> Uuid,
        measure_id -> Uuid,
        month_start -> Date,
        value -> Nullable<Int8>,
        live -> Bool,
        requires_country_coverage -> Bool,
        requires_institution_coverage -> Bool,
        country_ambiguous -> Bool,
        institution_ambiguous -> Bool,
        span_months -> Int2,
    }
}

table! {
    use diesel::sql_types::*;

    metric_native_refusal (work_id, platform_id, measure_id, period_start, period_end) {
        work_id -> Uuid,
        platform_id -> Uuid,
        measure_id -> Uuid,
        period_start -> Date,
        period_end -> Date,
        inconsistent -> Bool,
    }
}

table! {
    use diesel::sql_types::*;

    metric_operas_export (export_id) {
        export_id -> Uuid,
        record_revision_id -> Uuid,
        mapping_id -> Uuid,
        status -> Text,
        attempt_count -> Int4,
        remote_event_id -> Nullable<Text>,
        request_hash -> Nullable<Text>,
        last_error -> Nullable<Text>,
        created_at -> Timestamptz,
        completed_at -> Nullable<Timestamptz>,
    }
}

table! {
    use diesel::sql_types::*;

    metric_operas_import (remote_instance, remote_event_id) {
        remote_instance -> Text,
        remote_event_id -> Text,
        payload_hash -> Text,
        import_id -> Nullable<Uuid>,
        status -> Text,
        created_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    metric_operas_mapping (mapping_id) {
        mapping_id -> Uuid,
        platform_id -> Uuid,
        measure_id -> Uuid,
        event_uri -> Text,
        measure_uri -> Text,
        uploader_uri -> Text,
        enabled -> Bool,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::MetricPlatformOwnershipClass;

    metric_platform (platform_id) {
        platform_id -> Uuid,
        code -> Text,
        display_name -> Text,
        ownership_class -> MetricPlatformOwnershipClass,
        enabled -> Bool,
        public_description -> Nullable<Text>,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::MetricReportingGrain;

    metric_platform_measure (platform_measure_id) {
        platform_measure_id -> Uuid,
        platform_id -> Uuid,
        measure_id -> Uuid,
        supported_grains -> Array<MetricReportingGrain>,
        supports_country -> Bool,
        supports_institution -> Bool,
        supports_publication -> Bool,
        direct_collection -> Bool,
        enabled -> Bool,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::MetricPublisherPlatformApprovalStatus;

    metric_publisher_platform_approval (publisher_platform_approval_id) {
        publisher_platform_approval_id -> Uuid,
        publisher_id -> Uuid,
        platform_id -> Uuid,
        usage_submission_enabled -> Bool,
        sales_submission_enabled -> Bool,
        approval_status -> MetricPublisherPlatformApprovalStatus,
        approved_by -> Nullable<Uuid>,
        approved_at -> Nullable<Timestamptz>,
        notes -> Nullable<Text>,
    }
}

table! {
    use diesel::sql_types::*;

    metric_reconciliation_issue (issue_id) {
        issue_id -> Uuid,
        run_id -> Uuid,
        issue_type -> Text,
        severity -> Text,
        record_id -> Nullable<Uuid>,
        remote_event_id -> Nullable<Text>,
        details -> Jsonb,
        resolved_at -> Nullable<Timestamptz>,
    }
}

table! {
    use diesel::sql_types::*;

    metric_reconciliation_run (run_id) {
        run_id -> Uuid,
        scope -> Jsonb,
        status -> Text,
        started_at -> Timestamptz,
        completed_at -> Nullable<Timestamptz>,
        summary -> Jsonb,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::MetricReportingGrain;

    metric_record (record_id) {
        record_id -> Uuid,
        identity_hash -> Text,
        work_id -> Uuid,
        publication_id -> Nullable<Uuid>,
        platform_id -> Uuid,
        measure_id -> Uuid,
        period_start -> Date,
        period_end -> Date,
        reporting_grain -> MetricReportingGrain,
        country_code -> Nullable<Bpchar>,
        institution_id -> Nullable<Uuid>,
        winning_source_account_id -> Uuid,
        current_revision_id -> Nullable<Uuid>,
        first_received_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::MetricRecordProvenanceClassification;

    metric_record_provenance (record_provenance_id) {
        record_provenance_id -> Uuid,
        record_id -> Nullable<Uuid>,
        import_id -> Uuid,
        source_record_id -> Nullable<Text>,
        source_row_number -> Nullable<Int8>,
        identity_hash -> Nullable<Text>,
        content_hash -> Nullable<Text>,
        classification -> MetricRecordProvenanceClassification,
        details -> Jsonb,
        received_at -> Timestamptz,
        import_batch_id -> Nullable<Uuid>,
        batch_row_index -> Nullable<Int8>,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::MetricRecordRevisionStatus;

    metric_record_revision (record_revision_id) {
        record_revision_id -> Uuid,
        record_id -> Uuid,
        revision_number -> Int4,
        import_id -> Uuid,
        value -> Int8,
        content_hash -> Text,
        status -> MetricRecordRevisionStatus,
        supersedes_revision_id -> Nullable<Uuid>,
        created_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::{MetricRegistryHistoryAction, MetricRegistryHistoryEntity};

    metric_registry_history (metric_registry_history_id) {
        metric_registry_history_id -> Uuid,
        entity -> MetricRegistryHistoryEntity,
        entity_id -> Uuid,
        action -> MetricRegistryHistoryAction,
        actor -> Text,
        before_state -> Nullable<Jsonb>,
        after_state -> Jsonb,
        created_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    metric_rollup_delta (delta_id) {
        delta_id -> Uuid,
        record_id -> Uuid,
        revision_id -> Uuid,
        delta_value -> Int8,
        status -> Text,
        created_at -> Timestamptz,
        applied_at -> Nullable<Timestamptz>,
        work_day_sequence -> Nullable<Int8>,
        claim_token -> Nullable<Uuid>,
        claimed_by -> Nullable<Text>,
        claimed_at -> Nullable<Timestamptz>,
        lease_expires_at -> Nullable<Timestamptz>,
    }
}

table! {
    use diesel::sql_types::*;

    metric_rollup_month_rebuild_run (run_id) {
        run_id -> Uuid,
        mode -> Text,
        status -> Text,
        step_count -> Int8,
        cursor_work_id -> Nullable<Uuid>,
        cursor_year_start -> Nullable<Date>,
        started_by -> Text,
        started_at -> Timestamptz,
        updated_at -> Timestamptz,
        build_completed_at -> Nullable<Timestamptz>,
        completed_at -> Nullable<Timestamptz>,
        start_applied_through_sequence -> Int8,
        build_steps -> Int8,
        build_replaced_steps -> Int8,
        build_units -> Int8,
        build_month_keys -> Int8,
        build_work_day_rows -> Int8,
        build_found_missing_rows -> Int8,
        build_found_extra_rows -> Int8,
        build_found_mismatched_rows -> Int8,
        build_first_frontier -> Nullable<Int8>,
        build_last_frontier -> Nullable<Int8>,
        verify_pages -> Int8,
        verify_units -> Int8,
        verify_month_keys -> Int8,
        verify_work_day_rows -> Int8,
        verify_first_frontier -> Nullable<Int8>,
        verify_last_frontier -> Nullable<Int8>,
        verify_total_expected_rows -> Int8,
        verify_total_actual_rows -> Int8,
        verify_total_missing_rows -> Int8,
        verify_total_extra_rows -> Int8,
        verify_total_mismatched_rows -> Int8,
        verify_country_expected_rows -> Int8,
        verify_country_actual_rows -> Int8,
        verify_country_missing_rows -> Int8,
        verify_country_extra_rows -> Int8,
        verify_country_mismatched_rows -> Int8,
        verify_institution_expected_rows -> Int8,
        verify_institution_actual_rows -> Int8,
        verify_institution_missing_rows -> Int8,
        verify_institution_extra_rows -> Int8,
        verify_institution_mismatched_rows -> Int8,
        verify_ambiguity_expected_rows -> Int8,
        verify_ambiguity_actual_rows -> Int8,
        verify_ambiguity_missing_rows -> Int8,
        verify_ambiguity_extra_rows -> Int8,
        verify_ambiguity_mismatched_rows -> Int8,
        verify_country_year_expected_rows -> Int8,
        verify_country_year_actual_rows -> Int8,
        verify_country_year_missing_rows -> Int8,
        verify_country_year_extra_rows -> Int8,
        verify_country_year_mismatched_rows -> Int8,
        verify_institution_year_expected_rows -> Int8,
        verify_institution_year_actual_rows -> Int8,
        verify_institution_year_missing_rows -> Int8,
        verify_institution_year_extra_rows -> Int8,
        verify_institution_year_mismatched_rows -> Int8,
    }
}

table! {
    use diesel::sql_types::*;

    metric_rollup_work_country_month (rollup_work_country_month_id) {
        rollup_work_country_month_id -> Uuid,
        work_id -> Uuid,
        publication_id -> Nullable<Uuid>,
        platform_id -> Uuid,
        measure_id -> Uuid,
        month_start -> Date,
        country_code -> Bpchar,
        value -> Int8,
        requires_institution_coverage -> Bool,
        watermark -> Int8,
    }
}

table! {
    use diesel::sql_types::*;

    metric_rollup_work_country_year (rollup_work_country_year_id) {
        rollup_work_country_year_id -> Uuid,
        work_id -> Uuid,
        publication_id -> Nullable<Uuid>,
        platform_id -> Uuid,
        measure_id -> Uuid,
        year_start -> Date,
        country_code -> Bpchar,
        value -> Int8,
        requires_institution_coverage -> Bool,
        watermark -> Int8,
    }
}

table! {
    use diesel::sql_types::*;

    metric_rollup_work_day (rollup_work_day_id) {
        rollup_work_day_id -> Uuid,
        work_id -> Uuid,
        publication_id -> Nullable<Uuid>,
        platform_id -> Uuid,
        measure_id -> Uuid,
        day -> Date,
        country_code -> Nullable<Bpchar>,
        institution_id -> Nullable<Uuid>,
        value -> Int8,
        watermark -> Int8,
    }
}

table! {
    use diesel::sql_types::*;

    metric_rollup_work_day_state (state_id) {
        state_id -> Int2,
        next_sequence -> Int8,
        applied_through_sequence -> Int8,
        watermark_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    metric_rollup_work_institution_month (rollup_work_institution_month_id) {
        rollup_work_institution_month_id -> Uuid,
        work_id -> Uuid,
        publication_id -> Nullable<Uuid>,
        platform_id -> Uuid,
        measure_id -> Uuid,
        month_start -> Date,
        institution_id -> Uuid,
        value -> Int8,
        requires_country_coverage -> Bool,
        watermark -> Int8,
    }
}

table! {
    use diesel::sql_types::*;

    metric_rollup_work_institution_year (rollup_work_institution_year_id) {
        rollup_work_institution_year_id -> Uuid,
        work_id -> Uuid,
        publication_id -> Nullable<Uuid>,
        platform_id -> Uuid,
        measure_id -> Uuid,
        year_start -> Date,
        institution_id -> Uuid,
        value -> Int8,
        requires_country_coverage -> Bool,
        watermark -> Int8,
    }
}

table! {
    use diesel::sql_types::*;

    metric_rollup_work_month (rollup_work_month_id) {
        rollup_work_month_id -> Uuid,
        work_id -> Uuid,
        publication_id -> Nullable<Uuid>,
        platform_id -> Uuid,
        measure_id -> Uuid,
        month_start -> Date,
        value -> Int8,
        requires_country_coverage -> Bool,
        requires_institution_coverage -> Bool,
        watermark -> Int8,
    }
}

table! {
    use diesel::sql_types::*;

    metric_rollup_work_month_ambiguity (rollup_work_month_ambiguity_id) {
        rollup_work_month_ambiguity_id -> Uuid,
        work_id -> Uuid,
        platform_id -> Uuid,
        measure_id -> Uuid,
        month_start -> Date,
        total_ambiguous -> Bool,
        country_ambiguous -> Bool,
        institution_ambiguous -> Bool,
        watermark -> Int8,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::MetricSourceAcquisitionType;

    metric_source (source_id) {
        source_id -> Uuid,
        code -> Text,
        acquisition_type -> MetricSourceAcquisitionType,
        driver_key -> Nullable<Text>,
        enabled -> Bool,
        default_lookback_days -> Nullable<Int4>,
        default_finalization_delay_days -> Nullable<Int4>,
    }
}

table! {
    use diesel::sql_types::*;

    metric_source_account (source_account_id) {
        source_account_id -> Uuid,
        code -> Text,
        source_id -> Uuid,
        platform_id -> Uuid,
        external_key -> Text,
        expected_publisher_id -> Nullable<Uuid>,
        configuration -> Jsonb,
        enabled -> Bool,
        window_start -> Nullable<Date>,
        window_end -> Nullable<Date>,
        succession -> Nullable<Text>,
    }
}

table! {
    use diesel::sql_types::*;

    metric_source_checkpoint (source_checkpoint_id) {
        source_checkpoint_id -> Uuid,
        source_account_id -> Uuid,
        partition_key -> Text,
        cursor -> Nullable<Jsonb>,
        last_discovered_at -> Nullable<Timestamptz>,
        last_completed_at -> Nullable<Timestamptz>,
        last_successful_period_end -> Nullable<Date>,
        lease_owner -> Nullable<Text>,
        lease_expires_at -> Nullable<Timestamptz>,
        last_error -> Nullable<Text>,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::{MetricSourceRegistryHistoryAction, MetricSourceRegistryHistoryEntity};

    metric_source_registry_history (metric_source_registry_history_id) {
        metric_source_registry_history_id -> Uuid,
        entity -> MetricSourceRegistryHistoryEntity,
        entity_id -> Uuid,
        action -> MetricSourceRegistryHistoryAction,
        actor -> Text,
        before_state -> Nullable<Jsonb>,
        after_state -> Jsonb,
        created_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::CurrencyCode;

    price (price_id) {
        price_id -> Uuid,
        publication_id -> Uuid,
        currency_code -> CurrencyCode,
        unit_price -> Float8,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    price_history (price_history_id) {
        price_history_id -> Uuid,
        price_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::PublicationType;
    use super::sql_types::AccessibilityStandard;
    use super::sql_types::AccessibilityException;

    publication (publication_id) {
        publication_id -> Uuid,
        publication_type -> PublicationType,
        work_id -> Uuid,
        isbn -> Nullable<Text>,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
        width_mm -> Nullable<Float8>,
        width_in -> Nullable<Float8>,
        height_mm -> Nullable<Float8>,
        height_in -> Nullable<Float8>,
        depth_mm -> Nullable<Float8>,
        depth_in -> Nullable<Float8>,
        weight_g -> Nullable<Float8>,
        weight_oz -> Nullable<Float8>,
        accessibility_standard -> Nullable<AccessibilityStandard>,
        accessibility_additional_standard -> Nullable<AccessibilityStandard>,
        accessibility_exception -> Nullable<AccessibilityException>,
        accessibility_report_url -> Nullable<Text>,
    }
}

table! {
    use diesel::sql_types::*;

    publication_history (publication_history_id) {
        publication_history_id -> Uuid,
        publication_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::ThothPackage;

    publisher (publisher_id) {
        publisher_id -> Uuid,
        publisher_name -> Text,
        publisher_shortname -> Nullable<Text>,
        publisher_url -> Nullable<Text>,
        zitadel_id -> Nullable<Text>,
        accessibility_statement -> Nullable<Text>,
        accessibility_report_url -> Nullable<Text>,
        subscription_package -> ThothPackage,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
        service_configuration_updated_at -> Timestamptz,
        metrics_dashboard_url -> Nullable<Text>,
        cms_url -> Nullable<Text>,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::DistributionPlatform;

    publisher_distribution_platform (publisher_id, platform) {
        publisher_id -> Uuid,
        platform -> DistributionPlatform,
        enabled -> Bool,
        activation_id -> Uuid,
        enabled_at -> Timestamptz,
        disabled_at -> Nullable<Timestamptz>,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::PublisherServiceConfigurationSource;

    publisher_service_configuration_history (publisher_service_configuration_history_id) {
        publisher_service_configuration_history_id -> Uuid,
        publisher_id -> Uuid,
        actor -> Text,
        source -> PublisherServiceConfigurationSource,
        before_state -> Jsonb,
        after_state -> Jsonb,
        created_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    publisher_history (publisher_history_id) {
        publisher_history_id -> Uuid,
        publisher_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    reference (reference_id) {
        reference_id -> Uuid,
        work_id -> Uuid,
        reference_ordinal -> Int4,
        doi -> Nullable<Text>,
        unstructured_citation -> Nullable<Text>,
        issn -> Nullable<Text>,
        isbn -> Nullable<Text>,
        journal_title -> Nullable<Text>,
        article_title -> Nullable<Text>,
        series_title -> Nullable<Text>,
        volume_title -> Nullable<Text>,
        edition -> Nullable<Int4>,
        author -> Nullable<Text>,
        volume -> Nullable<Text>,
        issue -> Nullable<Text>,
        first_page -> Nullable<Text>,
        component_number -> Nullable<Text>,
        standard_designator -> Nullable<Text>,
        standards_body_name -> Nullable<Text>,
        standards_body_acronym -> Nullable<Text>,
        url -> Nullable<Text>,
        publication_date -> Nullable<Date>,
        retrieval_date -> Nullable<Date>,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    reference_history (reference_history_id) {
        reference_history_id -> Uuid,
        reference_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::SeriesType;

    series (series_id) {
        series_id -> Uuid,
        series_type -> SeriesType,
        series_name -> Text,
        issn_print -> Nullable<Text>,
        issn_digital -> Nullable<Text>,
        series_url -> Nullable<Text>,
        imprint_id -> Uuid,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
        series_description -> Nullable<Text>,
        series_cfp_url -> Nullable<Text>,
    }
}

table! {
    use diesel::sql_types::*;

    series_history (series_history_id) {
        series_history_id -> Uuid,
        series_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::SubjectType;

    subject (subject_id) {
        subject_id -> Uuid,
        work_id -> Uuid,
        subject_type -> SubjectType,
        subject_code -> Text,
        subject_ordinal -> Int4,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    subject_history (subject_history_id) {
        subject_history_id -> Uuid,
        subject_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::WorkType;
    use super::sql_types::WorkStatus;

    work (work_id) {
        work_id -> Uuid,
        work_type -> WorkType,
        work_status -> WorkStatus,
        reference -> Nullable<Text>,
        edition -> Nullable<Int4>,
        imprint_id -> Uuid,
        doi -> Nullable<Text>,
        publication_date -> Nullable<Date>,
        withdrawn_date -> Nullable<Date>,
        place -> Nullable<Text>,
        page_count -> Nullable<Int4>,
        page_breakdown -> Nullable<Text>,
        image_count -> Nullable<Int4>,
        table_count -> Nullable<Int4>,
        audio_count -> Nullable<Int4>,
        video_count -> Nullable<Int4>,
        license -> Nullable<Text>,
        copyright_holder -> Nullable<Text>,
        landing_page -> Nullable<Text>,
        lccn -> Nullable<Text>,
        oclc -> Nullable<Text>,
        general_note -> Nullable<Text>,
        bibliography_note -> Nullable<Text>,
        toc -> Nullable<Text>,
        resources_description -> Nullable<Text>,
        cover_url -> Nullable<Text>,
        cover_caption -> Nullable<Text>,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
        first_page -> Nullable<Text>,
        last_page -> Nullable<Text>,
        page_interval -> Nullable<Text>,
        updated_at_with_relations -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    work_history (work_history_id) {
        work_history_id -> Uuid,
        work_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    work_featured_video (work_featured_video_id) {
        work_featured_video_id -> Uuid,
        work_id -> Uuid,
        title -> Text,
        url -> Nullable<Text>,
        width -> Int4,
        height -> Int4,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    work_featured_video_history (work_featured_video_history_id) {
        work_featured_video_history_id -> Uuid,
        work_featured_video_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::RelationType;

    work_relation (work_relation_id) {
        work_relation_id -> Uuid,
        relator_work_id -> Uuid,
        related_work_id -> Uuid,
        relation_type -> RelationType,
        relation_ordinal -> Int4,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    work_relation_history (work_relation_history_id) {
        work_relation_history_id -> Uuid,
        work_relation_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::LocaleCode;
    use super::sql_types::MarkupFormat;

    #[sql_name = "title"]
    work_title (title_id) {
        title_id -> Uuid,
        work_id -> Uuid,
        full_title -> Text,
        title -> Text,
        subtitle -> Nullable<Text>,
        canonical -> Bool,
        locale_code -> LocaleCode,
    }
}

table! {
    use diesel::sql_types::*;

    title_history (title_history_id) {
        title_history_id -> Uuid,
        title_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::FileType;

    file (file_id) {
        file_id -> Uuid,
        file_type -> FileType,
        work_id -> Nullable<Uuid>,
        publication_id -> Nullable<Uuid>,
        additional_resource_id -> Nullable<Uuid>,
        work_featured_video_id -> Nullable<Uuid>,
        object_key -> Text,
        cdn_url -> Text,
        mime_type -> Text,
        bytes -> Int8,
        sha256 -> Text,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;
    use super::sql_types::FileType;

    file_upload (file_upload_id) {
        file_upload_id -> Uuid,
        file_type -> FileType,
        work_id -> Nullable<Uuid>,
        publication_id -> Nullable<Uuid>,
        additional_resource_id -> Nullable<Uuid>,
        work_featured_video_id -> Nullable<Uuid>,
        declared_mime_type -> Text,
        declared_extension -> Text,
        declared_sha256 -> Text,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    abstract_history (abstract_history_id) {
        abstract_history_id -> Uuid,
        abstract_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

table! {
    use diesel::sql_types::*;

    biography_history (biography_history_id) {
        biography_history_id -> Uuid,
        biography_id -> Uuid,
        user_id -> Text,
        data -> Jsonb,
        timestamp -> Timestamptz,
    }
}

joinable!(abstract_history -> work_abstract (abstract_id));
joinable!(additional_resource -> work (work_id));
joinable!(additional_resource_history -> additional_resource (additional_resource_id));
joinable!(affiliation -> contribution (contribution_id));
joinable!(affiliation -> institution (institution_id));
joinable!(affiliation_history -> affiliation (affiliation_id));
joinable!(async_control_command -> async_job (async_job_id));
joinable!(async_effect_target_state -> async_job (last_job_id));
joinable!(async_effect_target_state -> async_job_attempt (last_attempt_id));
joinable!(async_job_attempt -> async_control_command (control_command_id));
joinable!(async_job_attempt -> async_job (async_job_id));
joinable!(async_job_target -> async_job (async_job_id));
joinable!(async_job_transition -> async_control_command (async_control_command_id));
joinable!(async_job_transition -> async_job (async_job_id));
joinable!(async_job_transition -> async_job_attempt (async_job_attempt_id));
joinable!(async_recovery_failure -> async_job (async_job_id));
joinable!(async_target_hold -> async_job (async_job_id));
joinable!(award -> work (work_id));
joinable!(award_history -> award (award_id));
joinable!(biography_history -> biography (biography_id));
joinable!(book_review -> institution (reviewer_institution_id));
joinable!(book_review -> work (work_id));
joinable!(book_review_history -> book_review (book_review_id));
joinable!(contact -> publisher (publisher_id));
joinable!(contact_history -> contact (contact_id));
joinable!(contribution -> contributor (contributor_id));
joinable!(contribution -> work (work_id));
joinable!(contribution_history -> contribution (contribution_id));
joinable!(contributor_history -> contributor (contributor_id));
joinable!(distribution_job -> publisher (publisher_id));
joinable!(distribution_job -> work (work_id));
joinable!(distribution_job_attempt -> distribution_job (distribution_job_id));
joinable!(distribution_job_target -> distribution_job (distribution_job_id));
joinable!(endorsement -> institution (author_institution_id));
joinable!(endorsement -> work (work_id));
joinable!(endorsement_history -> endorsement (endorsement_id));
joinable!(file -> work (work_id));
joinable!(file -> publication (publication_id));
joinable!(file -> additional_resource (additional_resource_id));
joinable!(file -> work_featured_video (work_featured_video_id));
joinable!(file_upload -> work (work_id));
joinable!(file_upload -> publication (publication_id));
joinable!(file_upload -> additional_resource (additional_resource_id));
joinable!(file_upload -> work_featured_video (work_featured_video_id));
joinable!(funding -> institution (institution_id));
joinable!(funding -> work (work_id));
joinable!(funding_history -> funding (funding_id));
joinable!(imprint -> publisher (publisher_id));
joinable!(imprint_history -> imprint (imprint_id));
joinable!(institution_history -> institution (institution_id));
joinable!(issue -> series (series_id));
joinable!(issue -> work (work_id));
joinable!(issue_history -> issue (issue_id));
joinable!(language -> work (work_id));
joinable!(language_history -> language (language_id));
joinable!(location -> publication (publication_id));
joinable!(location_history -> location (location_id));
joinable!(metric_coverage -> metric_import (import_id));
joinable!(metric_coverage -> metric_measure (measure_id));
joinable!(metric_coverage -> metric_platform (platform_id));
joinable!(metric_coverage -> metric_source_account (source_account_id));
joinable!(metric_coverage_run -> metric_measure (measure_id));
joinable!(metric_coverage_run -> metric_platform (platform_id));
joinable!(metric_coverage_run -> metric_source_account (source_account_id));
joinable!(metric_coverage_run -> publisher (publisher_id));
joinable!(metric_identifier_quarantine -> metric_measure (measure_id));
joinable!(metric_identifier_quarantine -> metric_platform (platform_id));
joinable!(metric_identifier_quarantine -> metric_record_provenance (record_provenance_id));
joinable!(metric_identifier_quarantine -> metric_source_account (source_account_id));
joinable!(metric_identifier_quarantine_reconciliation -> metric_identifier_quarantine (identifier_quarantine_id));
joinable!(metric_identifier_quarantine_reconciliation -> metric_record (record_id));
joinable!(metric_identifier_quarantine_reconciliation -> metric_record_revision (record_revision_id));
joinable!(metric_import -> metric_source_account (source_account_id));
joinable!(metric_import -> publisher (publisher_id));
joinable!(metric_import_batch -> metric_import (import_id));
joinable!(metric_import_error -> metric_import (import_id));
joinable!(metric_operas_export -> metric_operas_mapping (mapping_id));
joinable!(metric_operas_export -> metric_record_revision (record_revision_id));
joinable!(metric_operas_import -> metric_import (import_id));
joinable!(metric_platform_measure -> metric_measure (measure_id));
joinable!(metric_platform_measure -> metric_platform (platform_id));
joinable!(metric_publisher_platform_approval -> metric_platform (platform_id));
joinable!(metric_publisher_platform_approval -> publisher (publisher_id));
joinable!(metric_reconciliation_issue -> metric_reconciliation_run (run_id));
joinable!(metric_reconciliation_issue -> metric_record (record_id));
joinable!(metric_record -> institution (institution_id));
joinable!(metric_record -> metric_measure (measure_id));
joinable!(metric_record -> metric_platform (platform_id));
joinable!(metric_record -> metric_source_account (winning_source_account_id));
joinable!(metric_record -> publication (publication_id));
joinable!(metric_record -> work (work_id));
joinable!(metric_record_provenance -> metric_import (import_id));
joinable!(metric_record_provenance -> metric_import_batch (import_batch_id));
joinable!(metric_record_provenance -> metric_record (record_id));
joinable!(metric_record_revision -> metric_import (import_id));
joinable!(metric_record_revision -> metric_record (record_id));
joinable!(metric_rollup_work_country_month -> metric_measure (measure_id));
joinable!(metric_rollup_work_country_month -> metric_platform (platform_id));
joinable!(metric_rollup_work_country_month -> publication (publication_id));
joinable!(metric_rollup_work_country_month -> work (work_id));
joinable!(metric_rollup_work_country_year -> metric_measure (measure_id));
joinable!(metric_rollup_work_country_year -> metric_platform (platform_id));
joinable!(metric_rollup_work_country_year -> publication (publication_id));
joinable!(metric_rollup_work_country_year -> work (work_id));
joinable!(metric_rollup_work_day -> institution (institution_id));
joinable!(metric_rollup_work_day -> metric_measure (measure_id));
joinable!(metric_rollup_work_day -> metric_platform (platform_id));
joinable!(metric_rollup_work_day -> publication (publication_id));
joinable!(metric_rollup_work_day -> work (work_id));
joinable!(metric_rollup_work_institution_month -> institution (institution_id));
joinable!(metric_rollup_work_institution_month -> metric_measure (measure_id));
joinable!(metric_rollup_work_institution_month -> metric_platform (platform_id));
joinable!(metric_rollup_work_institution_month -> publication (publication_id));
joinable!(metric_rollup_work_institution_month -> work (work_id));
joinable!(metric_rollup_work_institution_year -> institution (institution_id));
joinable!(metric_rollup_work_institution_year -> metric_measure (measure_id));
joinable!(metric_rollup_work_institution_year -> metric_platform (platform_id));
joinable!(metric_rollup_work_institution_year -> publication (publication_id));
joinable!(metric_rollup_work_institution_year -> work (work_id));
joinable!(metric_rollup_work_month -> metric_measure (measure_id));
joinable!(metric_rollup_work_month -> metric_platform (platform_id));
joinable!(metric_rollup_work_month -> publication (publication_id));
joinable!(metric_rollup_work_month -> work (work_id));
joinable!(metric_rollup_work_month_ambiguity -> metric_measure (measure_id));
joinable!(metric_rollup_work_month_ambiguity -> metric_platform (platform_id));
joinable!(metric_rollup_work_month_ambiguity -> work (work_id));
joinable!(metric_source_account -> metric_platform (platform_id));
joinable!(metric_source_account -> metric_source (source_id));
joinable!(metric_source_account -> publisher (expected_publisher_id));
joinable!(metric_source_checkpoint -> metric_source_account (source_account_id));
joinable!(price -> publication (publication_id));
joinable!(price_history -> price (price_id));
joinable!(publication -> work (work_id));
joinable!(publication_history -> publication (publication_id));
joinable!(publisher_distribution_platform -> publisher (publisher_id));
joinable!(publisher_history -> publisher (publisher_id));
joinable!(publisher_service_configuration_history -> publisher (publisher_id));
joinable!(reference -> work (work_id));
joinable!(reference_history -> reference (reference_id));
joinable!(series -> imprint (imprint_id));
joinable!(series_history -> series (series_id));
joinable!(subject -> work (work_id));
joinable!(subject_history -> subject (subject_id));
joinable!(title_history -> work_title (title_id));
joinable!(work -> imprint (imprint_id));
joinable!(work_abstract -> work (work_id));
joinable!(work_history -> work (work_id));
joinable!(work_featured_video -> work (work_id));
joinable!(work_featured_video_history -> work_featured_video (work_featured_video_id));
joinable!(work_relation -> work (relator_work_id));
joinable!(work_relation_history -> work_relation (work_relation_id));
joinable!(work_title -> work (work_id));

allow_tables_to_appear_in_same_query!(
    abstract_history,
    additional_resource,
    additional_resource_history,
    affiliation,
    affiliation_history,
    async_control_command,
    async_effect_target_state,
    async_executor_poll,
    async_job,
    async_job_attempt,
    async_job_target,
    async_job_transition,
    async_recovery_failure,
    async_target_hold,
    award,
    award_history,
    biography,
    biography_history,
    book_review,
    book_review_history,
    contact,
    contact_history,
    contribution,
    contribution_history,
    contributor,
    contributor_history,
    distribution_job,
    distribution_job_attempt,
    distribution_job_target,
    endorsement,
    endorsement_history,
    file,
    file_upload,
    funding,
    funding_history,
    imprint,
    imprint_history,
    institution,
    institution_history,
    issue,
    issue_history,
    language,
    language_history,
    location,
    location_history,
    metric_coverage,
    metric_coverage_run,
    metric_identifier_quarantine,
    metric_identifier_quarantine_reconciliation,
    metric_import,
    metric_import_batch,
    metric_import_error,
    metric_measure,
    metric_citation_batch,
    metric_citation_link,
    metric_citation_refresh,
    metric_citation_refresh_seen,
    metric_citation_work_state,
    metric_native_country_month,
    metric_native_institution_month,
    metric_native_month,
    metric_native_refusal,
    metric_operas_export,
    metric_operas_import,
    metric_operas_mapping,
    metric_platform,
    metric_platform_measure,
    metric_publisher_platform_approval,
    metric_reconciliation_issue,
    metric_reconciliation_run,
    metric_record,
    metric_record_provenance,
    metric_record_revision,
    metric_registry_history,
    metric_rollup_delta,
    metric_rollup_month_rebuild_run,
    metric_rollup_work_country_month,
    metric_rollup_work_country_year,
    metric_rollup_work_day,
    metric_rollup_work_day_state,
    metric_rollup_work_institution_month,
    metric_rollup_work_institution_year,
    metric_rollup_work_month,
    metric_rollup_work_month_ambiguity,
    metric_source,
    metric_source_account,
    metric_source_checkpoint,
    metric_source_registry_history,
    price,
    price_history,
    publication,
    publication_history,
    publisher,
    publisher_distribution_platform,
    publisher_history,
    publisher_service_configuration_history,
    reference,
    reference_history,
    series,
    series_history,
    subject,
    subject_history,
    title_history,
    work,
    work_abstract,
    work_history,
    work_featured_video,
    work_featured_video_history,
    work_relation,
    work_relation_history,
    work_title,
);
