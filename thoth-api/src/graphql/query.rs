use crate::model::Uuid;
use juniper::{FieldError, FieldResult};

use super::types::inputs::{
    ContributionOrderBy, FundingOrderBy, IssueOrderBy, LanguageOrderBy, PriceOrderBy,
    SubjectOrderBy, TimeExpression, WorkListPositionInput,
};
use crate::graphql::types::async_job::{
    AsyncJob, AsyncJobClaimInput, AsyncJobDetail, AsyncJobExecutorActivity, AsyncJobFilterInput,
    AsyncJobKindSignals, AsyncJobListPositionInput, AsyncJobTargetState,
};
use crate::graphql::types::identity::{
    self as identity_reads, IdentityAccount, IdentityPublisherAccess, IdentityStatus,
};
use crate::graphql::types::me::{Me, ToMe};
use crate::graphql::Context;
use crate::markup::{convert_from_jats, ConversionLimit, MarkupFormat};
use crate::model::contributor::crud::MAX_CONTRIBUTOR_ORCID_BATCH;
use crate::model::{
    additional_resource::{AdditionalResource, AdditionalResourceOrderBy},
    affiliation::{Affiliation, AffiliationOrderBy},
    async_job::{
        executor::{authorize_executor, executor_activity_since, instant, kind_signals_of},
        list_jobs, read_target_state_on, with_engine_transaction, AsyncJobFilter, JobCursor,
    },
    award::{Award, AwardOrderBy},
    biography::{Biography, BiographyOrderBy},
    book_review::{BookReview, BookReviewOrderBy},
    contact::{Contact, ContactOrderBy, ContactType},
    contribution::{Contribution, ContributionType},
    contributor::{Contributor, ContributorOrderBy},
    endorsement::{Endorsement, EndorsementOrderBy},
    file::File,
    funding::Funding,
    imprint::{Imprint, ImprintOrderBy},
    institution::{Institution, InstitutionOrderBy, RorStatus},
    isbn_lookup::{work_isbn_matches, IsbnWorkMatch},
    issue::Issue,
    language::{Language, LanguageCode, LanguageRelation},
    locale::LocaleCode,
    location::{Location, LocationOrderBy, LocationPlatform},
    metric_citation::{
        read::{
            metric_citations as read_citations, metric_cited_works as read_cited_works,
            MetricCitations, MetricCitationsInput, MetricCitedWorks, MetricCitedWorksInput,
        },
        write::{citation_refresh_works, CitationRefreshWorksInput, CitationRefreshWorksPage},
    },
    metric_dashboard::{
        metric_dashboard_with_month_serving as read_metric_dashboard, MetricDashboard,
        MetricDashboardInput, MetricReadError,
    },
    metric_data_version::{read_metric_data_version, MetricDataVersion},
    metric_measure::{
        crud::{list_metric_measures, metric_measure_by_code},
        MetricMeasure,
    },
    metric_platform::{
        crud::{list_metric_platforms, metric_platform_by_code},
        MetricPlatform,
    },
    metric_platform_measure::{crud::metric_platform_measure_by_codes, MetricPlatformMeasure},
    metric_source::{crud::metric_source_by_code, MetricSource},
    metric_source_account::{crud::metric_source_account_by_code, MetricSourceAccount},
    metric_widget::{
        metric_widget_with_month_serving as read_metric_widget, MetricWidget, MetricWidgetInput,
    },
    metric_widget_citations::{
        metric_widget_citations as read_metric_widget_citations, MetricWidgetCitations,
        MetricWidgetCitationsInput,
    },
    price::{CurrencyCode, Price},
    publication::{Publication, PublicationOrderBy, PublicationType},
    publisher::{Publisher, PublisherOrderBy, ThothPackage},
    publisher_distribution_platform::{DistributionPlatform, DistributionPlatformOption},
    publisher_service_configuration::{
        PublisherServiceConfiguration, PublisherServiceConfigurationSummary,
    },
    r#abstract::{Abstract, AbstractOrderBy},
    reference::{Reference, ReferenceOrderBy},
    series::{Series, SeriesOrderBy, SeriesType},
    subject::{Subject, SubjectType},
    title::{Title, TitleOrderBy},
    work::{Work, WorkOrderBy, WorkStatus, WorkType},
    work_featured_video::{WorkFeaturedVideo, WorkFeaturedVideoOrderBy},
    work_filter_options::{work_filter_options as read_work_filter_options, WorkFilterOptions},
    Crud, Doi, Orcid, Timestamp,
};
use crate::policy::PolicyContext;
use juniper::IntoFieldError;
use thoth_errors::{ThothError, ThothResult};

pub struct QueryRoot;

/// Load one publisher's protected service configuration under the section 11.1
/// read matrix.
///
/// Anonymous callers are rejected **before** any publisher load. For an
/// authenticated caller the publisher is loaded first, so an unknown
/// `publisherId` returns `EntityNotFound`; publisher existence is already public
/// through the anonymous `publisher`/`publishers` queries, so this discloses
/// nothing new. The role check is then exactly
/// `PolicyContext::require_publisher_for`: superuser, or `PUBLISHER_USER` for
/// that publisher's organisation. There is **one** authorization decision for
/// the whole type, including `effectiveCapabilities`.
fn load_protected_configuration(
    context: &Context,
    publisher_id: Uuid,
) -> ThothResult<PublisherServiceConfiguration> {
    let publisher: Publisher = context.load_current(&publisher_id)?;
    context.require_publisher_for(&publisher)?;
    Ok(PublisherServiceConfiguration::new(publisher))
}

#[juniper::graphql_object(Context = Context)]
impl QueryRoot {
    #[allow(clippy::too_many_arguments)]
    #[graphql(description = "Query the full list of works")]
    fn works(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on full_title, doi, reference, short_abstract, long_abstract, and landing_page"
        )]
        filter: Option<String>,
        #[graphql(
            default = WorkOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<WorkOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(
            default = vec![],
            description = "Specific types to filter by",
        )]
        work_types: Option<Vec<WorkType>>,
        #[graphql(description = "(deprecated) A specific status to filter by")] work_status: Option<
            WorkStatus,
        >,
        #[graphql(
            default = vec![],
            description = "Specific statuses to filter by"
        )]
        work_statuses: Option<Vec<WorkStatus>>,
        #[graphql(
            description = "Only show results with a publication date either before (less than) or after (greater than) the specified timestamp"
        )]
        publication_date: Option<TimeExpression>,
        #[graphql(
            description = "Only show results updated either before (less than) or after (greater than) the specified timestamp"
        )]
        updated_at_with_relations: Option<TimeExpression>,
        #[graphql(
            description = "If set, only shows the results that come after this position, ordered by updatedAtWithRelations and then workId, both ascending, whatever `order` says. Pass the values of the last work of a page to get the next page; unlike `offset`, this never skips a work when others are updated between pages"
        )]
        after: Option<WorkListPositionInput>,
        #[graphql(
            description = "If true, only shows results whose licence is recognised as open (the works whose licenseIsOpen is true); if false, only the others, works without a licence included"
        )]
        license_is_open: Option<bool>,
    ) -> FieldResult<Vec<Work>> {
        let mut statuses = work_statuses.unwrap_or_default();
        if let Some(status) = work_status {
            statuses.push(status);
        }
        if let Some(after) = after {
            return Work::all_after_cursor(
                &context.db,
                limit.unwrap_or_default(),
                offset.unwrap_or_default(),
                (after.updated_at_with_relations, after.work_id),
                filter,
                publishers.unwrap_or_default(),
                work_types.unwrap_or_default(),
                statuses,
                publication_date,
                updated_at_with_relations,
                license_is_open,
            )
            .map_err(Into::into);
        }
        Work::all_by_license(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            filter,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            work_types.unwrap_or_default(),
            statuses,
            publication_date,
            updated_at_with_relations,
            license_is_open,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single work using its ID")]
    fn work(
        context: &Context,
        #[graphql(description = "Thoth work ID to search on")] work_id: Uuid,
    ) -> FieldResult<Work> {
        Work::from_id(&context.db, &work_id).map_err(Into::into)
    }

    #[graphql(
        description = "Resolve platform-reported ISBNs (ISBN-10 or ISBN-13, any hyphenation) to the Thoth work that owns the matching publication, of any type. Returns one entry per input, in input order. At most 500 ISBNs per call. Several publications of one work are one match; different works are AMBIGUOUS; a work with no DOI is NO_DOI"
    )]
    fn work_isbn_matches(
        context: &Context,
        #[graphql(description = "ISBNs as the platform wrote them: 1 to 500 entries")] isbns: Vec<
            String,
        >,
        #[graphql(
            default = vec![],
            description = "If set, only works of these publishers are considered"
        )]
        publishers: Option<Vec<Uuid>>,
    ) -> FieldResult<Vec<IsbnWorkMatch>> {
        work_isbn_matches(&context.db, &isbns, &publishers.unwrap_or_default()).map_err(Into::into)
    }

    #[graphql(description = "Query a single work using its DOI")]
    fn work_by_doi(
        context: &Context,
        #[graphql(description = "Work DOI to search on")] doi: Doi,
    ) -> FieldResult<Work> {
        Work::from_doi(&context.db, doi, vec![]).map_err(Into::into)
    }

    #[allow(clippy::too_many_arguments)]
    #[graphql(description = "Get the total number of works")]
    fn work_count(
        context: &Context,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on full_title, doi, reference, short_abstract, long_abstract, and landing_page",
        )]
        filter: Option<String>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs",
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(
            default = vec![],
            description = "Specific types to filter by",
        )]
        work_types: Option<Vec<WorkType>>,
        #[graphql(description = "(deprecated) A specific status to filter by")] work_status: Option<
            WorkStatus,
        >,
        #[graphql(
            default = vec![],
            description = "Specific statuses to filter by"
        )]
        work_statuses: Option<Vec<WorkStatus>>,
        #[graphql(
            description = "Only show results with a publication date either before (less than) or after (greater than) the specified timestamp"
        )]
        publication_date: Option<TimeExpression>,
        #[graphql(
            description = "Only show results updated either before (less than) or after (greater than) the specified timestamp"
        )]
        updated_at_with_relations: Option<TimeExpression>,
        #[graphql(
            description = "If true, only shows results whose licence is recognised as open (the works whose licenseIsOpen is true); if false, only the others, works without a licence included"
        )]
        license_is_open: Option<bool>,
    ) -> FieldResult<i32> {
        let mut statuses = work_statuses.unwrap_or_default();
        if let Some(status) = work_status {
            statuses.push(status);
        }
        Work::count_by_license(
            &context.db,
            filter,
            publishers.unwrap_or_default(),
            work_types.unwrap_or_default(),
            statuses,
            publication_date,
            updated_at_with_relations,
            license_is_open,
        )
        .map_err(Into::into)
    }

    #[allow(clippy::too_many_arguments)]
    #[graphql(description = "Query the full list of books (a subset of the full list of works)")]
    fn books(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on full_title, doi, reference, short_abstract, long_abstract, and landing_page"
        )]
        filter: Option<String>,
        #[graphql(
            default = WorkOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<WorkOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(description = "(deprecated) A specific status to filter by")] work_status: Option<
            WorkStatus,
        >,
        #[graphql(
            default = vec![],
            description = "Specific statuses to filter by"
        )]
        work_statuses: Option<Vec<WorkStatus>>,
        #[graphql(
            description = "Only show results with a publication date either before (less than) or after (greater than) the specified timestamp"
        )]
        publication_date: Option<TimeExpression>,
        #[graphql(
            description = "Only show results updated either before (less than) or after (greater than) the specified timestamp"
        )]
        updated_at_with_relations: Option<TimeExpression>,
        #[graphql(
            description = "If set, only shows the results that come after this position, ordered by updatedAtWithRelations and then workId, both ascending, whatever `order` says. Pass the values of the last work of a page to get the next page; unlike `offset`, this never skips a work when others are updated between pages"
        )]
        after: Option<WorkListPositionInput>,
        #[graphql(
            description = "If true, only shows results whose licence is recognised as open (the works whose licenseIsOpen is true); if false, only the others, works without a licence included"
        )]
        license_is_open: Option<bool>,
    ) -> FieldResult<Vec<Work>> {
        let mut statuses = work_statuses.unwrap_or_default();
        if let Some(status) = work_status {
            statuses.push(status);
        }
        if let Some(after) = after {
            return Work::all_after_cursor(
                &context.db,
                limit.unwrap_or_default(),
                offset.unwrap_or_default(),
                (after.updated_at_with_relations, after.work_id),
                filter,
                publishers.unwrap_or_default(),
                vec![
                    WorkType::Monograph,
                    WorkType::EditedBook,
                    WorkType::Textbook,
                    WorkType::JournalIssue,
                ],
                statuses,
                publication_date,
                updated_at_with_relations,
                license_is_open,
            )
            .map_err(Into::into);
        }
        Work::all_by_license(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            filter,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            vec![
                WorkType::Monograph,
                WorkType::EditedBook,
                WorkType::Textbook,
                WorkType::JournalIssue,
            ],
            statuses,
            publication_date,
            updated_at_with_relations,
            license_is_open,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single book using its DOI")]
    fn book_by_doi(
        context: &Context,
        #[graphql(description = "Book DOI to search on")] doi: Doi,
    ) -> FieldResult<Work> {
        Work::from_doi(
            &context.db,
            doi,
            vec![
                WorkType::Monograph,
                WorkType::EditedBook,
                WorkType::Textbook,
                WorkType::JournalIssue,
            ],
        )
        .map_err(Into::into)
    }

    #[allow(clippy::too_many_arguments)]
    #[graphql(
        description = "Get the total number of books (a subset of the total number of works)"
    )]
    fn book_count(
        context: &Context,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on full_title, doi, reference, short_abstract, long_abstract, and landing_page"
        )]
        filter: Option<String>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(description = "(deprecated) A specific status to filter by")] work_status: Option<
            WorkStatus,
        >,
        #[graphql(
            default = vec![],
            description = "Specific statuses to filter by"
        )]
        work_statuses: Option<Vec<WorkStatus>>,
        #[graphql(
            description = "Only show results with a publication date either before (less than) or after (greater than) the specified timestamp"
        )]
        publication_date: Option<TimeExpression>,
        #[graphql(
            description = "Only show results updated either before (less than) or after (greater than) the specified timestamp"
        )]
        updated_at_with_relations: Option<TimeExpression>,
        #[graphql(
            description = "If true, only shows results whose licence is recognised as open (the works whose licenseIsOpen is true); if false, only the others, works without a licence included"
        )]
        license_is_open: Option<bool>,
    ) -> FieldResult<i32> {
        let mut statuses = work_statuses.unwrap_or_default();
        if let Some(status) = work_status {
            statuses.push(status);
        }
        Work::count_by_license(
            &context.db,
            filter,
            publishers.unwrap_or_default(),
            vec![
                WorkType::Monograph,
                WorkType::EditedBook,
                WorkType::Textbook,
                WorkType::JournalIssue,
            ],
            statuses,
            publication_date,
            updated_at_with_relations,
            license_is_open,
        )
        .map_err(Into::into)
    }

    #[allow(clippy::too_many_arguments)]
    #[graphql(description = "Query the full list of chapters (a subset of the full list of works)")]
    fn chapters(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on full_title, doi, reference, short_abstract, long_abstract, and landing_page"
        )]
        filter: Option<String>,
        #[graphql(
            default = WorkOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<WorkOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(description = "(deprecated) A specific status to filter by")] work_status: Option<
            WorkStatus,
        >,
        #[graphql(
            default = vec![],
            description = "Specific statuses to filter by"
        )]
        work_statuses: Option<Vec<WorkStatus>>,
        #[graphql(
            description = "Only show results with a publication date either before (less than) or after (greater than) the specified timestamp"
        )]
        publication_date: Option<TimeExpression>,
        #[graphql(
            description = "Only show results updated either before (less than) or after (greater than) the specified timestamp"
        )]
        updated_at_with_relations: Option<TimeExpression>,
    ) -> FieldResult<Vec<Work>> {
        let mut statuses = work_statuses.unwrap_or_default();
        if let Some(status) = work_status {
            statuses.push(status);
        }
        Work::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            filter,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            vec![WorkType::BookChapter],
            statuses,
            publication_date,
            updated_at_with_relations,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single chapter using its DOI")]
    fn chapter_by_doi(
        context: &Context,
        #[graphql(description = "Chapter DOI to search on")] doi: Doi,
    ) -> FieldResult<Work> {
        Work::from_doi(&context.db, doi, vec![WorkType::BookChapter]).map_err(Into::into)
    }

    #[graphql(
        description = "Get the total number of chapters (a subset of the total number of works)"
    )]
    fn chapter_count(
        context: &Context,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on full_title, doi, reference, short_abstract, long_abstract, and landing_page"
        )]
        filter: Option<String>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(description = "(deprecated) A specific status to filter by")] work_status: Option<
            WorkStatus,
        >,
        #[graphql(
            default = vec![],
            description = "Specific statuses to filter by"
        )]
        work_statuses: Option<Vec<WorkStatus>>,
        #[graphql(
            description = "Only show results with a publication date either before (less than) or after (greater than) the specified timestamp"
        )]
        publication_date: Option<TimeExpression>,
        #[graphql(
            description = "Only show results updated either before (less than) or after (greater than) the specified timestamp"
        )]
        updated_at_with_relations: Option<TimeExpression>,
    ) -> FieldResult<i32> {
        let mut statuses = work_statuses.unwrap_or_default();
        if let Some(status) = work_status {
            statuses.push(status);
        }
        Work::count(
            &context.db,
            filter,
            publishers.unwrap_or_default(),
            vec![WorkType::BookChapter],
            statuses,
            publication_date,
            updated_at_with_relations,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query the full list of publications")]
    fn publications(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on isbn"
        )]
        filter: Option<String>,
        #[graphql(
            default = PublicationOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<PublicationOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(
            default = vec![],
            description = "Specific types to filter by",
        )]
        publication_types: Option<Vec<PublicationType>>,
    ) -> FieldResult<Vec<Publication>> {
        Publication::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            filter,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            publication_types.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single publication using its ID")]
    fn publication(
        context: &Context,
        #[graphql(description = "Thoth publication ID to search on")] publication_id: Uuid,
    ) -> FieldResult<Publication> {
        Publication::from_id(&context.db, &publication_id).map_err(Into::into)
    }

    #[graphql(description = "Query a single file using its ID")]
    fn file(
        context: &Context,
        #[graphql(description = "Thoth file ID to search on")] file_id: Uuid,
    ) -> FieldResult<File> {
        File::from_id(&context.db, &file_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of publications")]
    fn publication_count(
        context: &Context,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on isbn"
        )]
        filter: Option<String>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(
            default = vec![],
            description = "Specific types to filter by",
        )]
        publication_types: Option<Vec<PublicationType>>,
    ) -> FieldResult<i32> {
        Publication::count(
            &context.db,
            filter,
            publishers.unwrap_or_default(),
            publication_types.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query the full list of publishers")]
    fn publishers(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on publisher_name and publisher_shortname"
        )]
        filter: Option<String>,
        #[graphql(
            default = PublisherOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<PublisherOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
    ) -> FieldResult<Vec<Publisher>> {
        Publisher::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            filter,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            vec![],
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single publisher using its ID")]
    fn publisher(
        context: &Context,
        #[graphql(description = "Thoth publisher ID to search on")] publisher_id: Uuid,
    ) -> FieldResult<Publisher> {
        Publisher::from_id(&context.db, &publisher_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of publishers")]
    fn publisher_count(
        context: &Context,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on publisher_name and publisher_shortname"
        )]
        filter: Option<String>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
    ) -> FieldResult<i32> {
        Publisher::count(
            &context.db,
            filter,
            publishers.unwrap_or_default(),
            vec![],
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(
        description = "Query the full list of distribution platforms and their metadata. This list is code-owned and identical for every publisher"
    )]
    fn distribution_platform_options() -> Vec<DistributionPlatformOption> {
        DistributionPlatformOption::all()
    }

    #[graphql(
        description = "Query the list of publishers with an enabled assignment for a distribution platform. For OAI_PMH, only publishers whose package grants it are included"
    )]
    fn publishers_by_distribution_platform(
        context: &Context,
        #[graphql(description = "Distribution platform to search on")]
        platform: DistributionPlatform,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = PublisherOrderBy::default(),
            description = "The order in which to sort the results. Results are always additionally sorted by publisher ID ascending, so pagination is deterministic"
        )]
        order: Option<PublisherOrderBy>,
    ) -> FieldResult<Vec<Publisher>> {
        Publisher::all_by_distribution_platform(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            order.unwrap_or_default(),
            platform,
        )
        .map_err(Into::into)
    }

    #[graphql(
        description = "Get the total number of publishers with an enabled assignment for a distribution platform. For OAI_PMH, only publishers whose package grants it are counted"
    )]
    fn publisher_count_by_distribution_platform(
        context: &Context,
        #[graphql(description = "Distribution platform to search on")]
        platform: DistributionPlatform,
    ) -> FieldResult<i32> {
        Publisher::count_by_distribution_platform(&context.db, platform).map_err(Into::into)
    }

    #[graphql(
        description = "Query the publishers whose works Thoth's OAI-PMH repository exposes: those whose package grants OAI_PMH and that have the OAI_PMH distribution platform enabled, ordered by publisher ID. The list is complete, not paginated"
    )]
    fn oai_pmh_publishers(context: &Context) -> FieldResult<Vec<Publisher>> {
        Publisher::all_oai_pmh_exposed(&context.db).map_err(Into::into)
    }

    #[graphql(
        description = "Query the protected desired service configuration of one publisher. Readable only by a superuser or by a PUBLISHER_USER of that publisher"
    )]
    fn publisher_service_configuration(
        context: &Context,
        #[graphql(description = "Thoth publisher ID to search on")] publisher_id: Uuid,
    ) -> FieldResult<PublisherServiceConfiguration> {
        load_protected_configuration(context, publisher_id)
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Query the protected desired service configuration of every publisher, with the metadata of its latest recorded change. Superuser only"
    )]
    // The report's filter set is fixed by the specification: publishers,
    // packages and enabled platforms, plus pagination and ordering. Each is an
    // independent, named GraphQL argument, so collapsing them into a struct
    // would change the public contract.
    #[allow(clippy::too_many_arguments)]
    fn publisher_service_configurations(
        context: &Context,
        #[graphql(
            default = vec![],
            description = "If set, only shows results for publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results for publishers with these subscription packages"
        )]
        packages: Option<Vec<ThothPackage>>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results for publishers that have every one of these distribution platforms enabled. Multiple values narrow the results rather than widening them"
        )]
        enabled_platforms: Option<Vec<DistributionPlatform>>,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = PublisherOrderBy::default(),
            description = "The order in which to sort the results. Results are always additionally sorted by publisher ID ascending, so pagination is deterministic"
        )]
        order: Option<PublisherOrderBy>,
    ) -> FieldResult<Vec<PublisherServiceConfigurationSummary>> {
        context
            .require_superuser()
            .and_then(|_| {
                PublisherServiceConfiguration::all_summaries(
                    &context.db,
                    limit.unwrap_or_default(),
                    offset.unwrap_or_default(),
                    order.unwrap_or_default(),
                    publishers.unwrap_or_default(),
                    packages.unwrap_or_default(),
                    enabled_platforms.unwrap_or_default(),
                )
            })
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Get the total number of publishers matching a protected service configuration report filter. Superuser only"
    )]
    fn publisher_service_configuration_count(
        context: &Context,
        #[graphql(
            default = vec![],
            description = "If set, only counts publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(
            default = vec![],
            description = "If set, only counts publishers with these subscription packages"
        )]
        packages: Option<Vec<ThothPackage>>,
        #[graphql(
            default = vec![],
            description = "If set, only counts publishers that have every one of these distribution platforms enabled. Multiple values narrow the results rather than widening them"
        )]
        enabled_platforms: Option<Vec<DistributionPlatform>>,
    ) -> FieldResult<i32> {
        context
            .require_superuser()
            .and_then(|_| {
                PublisherServiceConfiguration::count(
                    &context.db,
                    publishers.unwrap_or_default(),
                    packages.unwrap_or_default(),
                    enabled_platforms.unwrap_or_default(),
                )
            })
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(description = "Query the full list of imprints")]
    fn imprints(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on imprint_name and imprint_url"
        )]
        filter: Option<String>,
        #[graphql(
            default = ImprintOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<ImprintOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
    ) -> FieldResult<Vec<Imprint>> {
        Imprint::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            filter,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            vec![],
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single imprint using its ID")]
    fn imprint(
        context: &Context,
        #[graphql(description = "Thoth imprint ID to search on")] imprint_id: Uuid,
    ) -> FieldResult<Imprint> {
        Imprint::from_id(&context.db, &imprint_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of imprints")]
    fn imprint_count(
        context: &Context,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on imprint_name and imprint_url"
        )]
        filter: Option<String>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
    ) -> FieldResult<i32> {
        Imprint::count(
            &context.db,
            filter,
            publishers.unwrap_or_default(),
            vec![],
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query the full list of contributors")]
    fn contributors(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on full_name, last_name and orcid"
        )]
        filter: Option<String>,
        #[graphql(
            default = ContributorOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<ContributorOrderBy>,
    ) -> FieldResult<Vec<Contributor>> {
        Contributor::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            filter,
            order.unwrap_or_default(),
            vec![],
            None,
            None,
            vec![],
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single contributor using its ID")]
    fn contributor(
        context: &Context,
        #[graphql(description = "Thoth contributor ID to search on")] contributor_id: Uuid,
    ) -> FieldResult<Contributor> {
        Contributor::from_id(&context.db, &contributor_id).map_err(Into::into)
    }

    #[graphql(
        description = "Query contributors by an exact set of ORCID identifiers. Intended for bulk \
                       import, which would otherwise issue one request per ORCID. Values must be \
                       supplied in the representation Thoth stores \
                       (`https://orcid.org/XXXX-XXXX-XXXX-XXXX`); matching is exact equality, so \
                       partial identifiers never match and no normalisation is applied. Unknown \
                       ORCIDs are omitted, and each matching contributor is returned at most once \
                       however often it is requested."
    )]
    fn contributors_by_orcids(
        context: &Context,
        #[graphql(
            description = "The ORCIDs to resolve, in Thoth's stored representation. At most 1000 \
                           values per request; split larger sets into explicit client-side batches."
        )]
        orcids: Vec<Orcid>,
    ) -> FieldResult<Vec<Contributor>> {
        // Bound the input before any database access: an over-sized request is
        // rejected outright rather than silently truncated.
        if orcids.len() > MAX_CONTRIBUTOR_ORCID_BATCH {
            return Err(FieldError::new(
                format!(
                    "A maximum of {MAX_CONTRIBUTOR_ORCID_BATCH} ORCIDs may be requested at once, but {} were supplied. Split the request into smaller batches.",
                    orcids.len()
                ),
                juniper::Value::null(),
            ));
        }
        Contributor::from_orcids(&context.db, &orcids).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of contributors")]
    fn contributor_count(
        context: &Context,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on full_name, last_name and orcid"
        )]
        filter: Option<String>,
    ) -> FieldResult<i32> {
        Contributor::count(&context.db, filter, vec![], vec![], vec![], None, None)
            .map_err(Into::into)
    }

    #[graphql(description = "Query the full list of contributions")]
    fn contributions(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = ContributionOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<ContributionOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(
            default = vec![],
            description = "Specific types to filter by",
        )]
        contribution_types: Option<Vec<ContributionType>>,
    ) -> FieldResult<Vec<Contribution>> {
        Contribution::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            None,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            contribution_types.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single contribution using its ID")]
    fn contribution(
        context: &Context,
        #[graphql(description = "Thoth contribution ID to search on")] contribution_id: Uuid,
    ) -> FieldResult<Contribution> {
        Contribution::from_id(&context.db, &contribution_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of contributions")]
    fn contribution_count(
        context: &Context,
        #[graphql(
            default = vec![],
            description = "Specific types to filter by",
        )]
        contribution_types: Option<Vec<ContributionType>>,
    ) -> FieldResult<i32> {
        Contribution::count(
            &context.db,
            None,
            vec![],
            contribution_types.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query the full list of series")]
    fn serieses(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on series_name, issn_print, issn_digital, series_url and series_description"
        )]
        filter: Option<String>,
        #[graphql(
            default = SeriesOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<SeriesOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(
            default = vec![],
            description = "Specific types to filter by",
        )]
        series_types: Option<Vec<SeriesType>>,
    ) -> FieldResult<Vec<Series>> {
        Series::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            filter,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            series_types.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single series using its ID")]
    fn series(
        context: &Context,
        #[graphql(description = "Thoth series ID to search on")] series_id: Uuid,
    ) -> FieldResult<Series> {
        Series::from_id(&context.db, &series_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of series")]
    fn series_count(
        context: &Context,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on series_name, issn_print, issn_digital, series_url and series_description"
        )]
        filter: Option<String>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(
            default = vec![],
            description = "Specific types to filter by",
        )]
        series_types: Option<Vec<SeriesType>>,
    ) -> FieldResult<i32> {
        Series::count(
            &context.db,
            filter,
            publishers.unwrap_or_default(),
            series_types.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query the full list of issues")]
    fn issues(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = IssueOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<IssueOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
    ) -> FieldResult<Vec<Issue>> {
        Issue::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            None,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            vec![],
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single issue using its ID")]
    fn issue(
        context: &Context,
        #[graphql(description = "Thoth issue ID to search on")] issue_id: Uuid,
    ) -> FieldResult<Issue> {
        Issue::from_id(&context.db, &issue_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of issues")]
    fn issue_count(context: &Context) -> FieldResult<i32> {
        Issue::count(&context.db, None, vec![], vec![], vec![], None, None).map_err(Into::into)
    }

    #[allow(clippy::too_many_arguments)]
    #[graphql(description = "Query the full list of languages")]
    fn languages(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = LanguageOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<LanguageOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(
            default = vec![],
            description = "Specific languages to filter by"
        )]
        language_codes: Option<Vec<LanguageCode>>,
        #[graphql(
            description = "(deprecated) A specific relation to filter by"
        )]
        language_relation: Option<LanguageRelation>,
        #[graphql(
            default = vec![],
            description = "Specific relations to filter by"
        )]
        language_relations: Option<Vec<LanguageRelation>>,
    ) -> FieldResult<Vec<Language>> {
        let mut relations = language_relations.unwrap_or_default();
        if let Some(relation) = language_relation {
            relations.push(relation);
        }
        Language::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            None,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            language_codes.unwrap_or_default(),
            relations,
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single language using its ID")]
    fn language(
        context: &Context,
        #[graphql(description = "Thoth language ID to search on")] language_id: Uuid,
    ) -> FieldResult<Language> {
        Language::from_id(&context.db, &language_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of languages associated to works")]
    fn language_count(
        context: &Context,
        #[graphql(
            default = vec![],
            description = "Specific languages to filter by"
        )]
        language_codes: Option<Vec<LanguageCode>>,
        #[graphql(
            description = "(deprecated) A specific relation to filter by"
        )]
        language_relation: Option<LanguageRelation>,
        #[graphql(
            default = vec![],
            description = "Specific relations to filter by"
        )]
        language_relations: Option<Vec<LanguageRelation>>,
    ) -> FieldResult<i32> {
        let mut relations = language_relations.unwrap_or_default();
        if let Some(relation) = language_relation {
            relations.push(relation);
        }
        Language::count(
            &context.db,
            None,
            vec![],
            language_codes.unwrap_or_default(),
            relations,
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query the full list of locations")]
    fn locations(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = LocationOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<LocationOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(
            default = vec![],
            description = "Specific platforms to filter by"
        )]
        location_platforms: Option<Vec<LocationPlatform>>,
    ) -> FieldResult<Vec<Location>> {
        Location::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            None,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            location_platforms.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single location using its ID")]
    fn location(
        context: &Context,
        #[graphql(description = "Thoth location ID to search on")] location_id: Uuid,
    ) -> FieldResult<Location> {
        Location::from_id(&context.db, &location_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of locations associated to works")]
    fn location_count(
        context: &Context,
        #[graphql(
            default = vec![],
            description = "Specific platforms to filter by"
        )]
        location_platforms: Option<Vec<LocationPlatform>>,
    ) -> FieldResult<i32> {
        Location::count(
            &context.db,
            None,
            vec![],
            location_platforms.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query the full list of prices")]
    fn prices(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = PriceOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<PriceOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(
            default = vec![],
            description = "Specific currencies to filter by"
        )]
        currency_codes: Option<Vec<CurrencyCode>>,
    ) -> FieldResult<Vec<Price>> {
        Price::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            None,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            currency_codes.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single price using its ID")]
    fn price(
        context: &Context,
        #[graphql(description = "Thoth price ID to search on")] price_id: Uuid,
    ) -> FieldResult<Price> {
        Price::from_id(&context.db, &price_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of prices associated to works")]
    fn price_count(
        context: &Context,
        #[graphql(
            default = vec![],
            description = "Specific currencies to filter by"
        )]
        currency_codes: Option<Vec<CurrencyCode>>,
    ) -> FieldResult<i32> {
        Price::count(
            &context.db,
            None,
            vec![],
            currency_codes.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[allow(clippy::too_many_arguments)]
    #[graphql(description = "Query the full list of subjects")]
    fn subjects(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on subject_code"
        )]
        filter: Option<String>,
        #[graphql(
            default = SubjectOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<SubjectOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(
            default = vec![],
            description = "Specific types to filter by",
        )]
        subject_types: Option<Vec<SubjectType>>,
        #[graphql(
            default = vec![],
            description = "Specific statuses to filter by"
        )]
        work_statuses: Option<Vec<WorkStatus>>,
    ) -> FieldResult<Vec<Subject>> {
        Subject::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            filter,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            subject_types.unwrap_or_default(),
            work_statuses.unwrap_or_default(),
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single subject using its ID")]
    fn subject(
        context: &Context,
        #[graphql(description = "Thoth subject ID to search on")] subject_id: Uuid,
    ) -> FieldResult<Subject> {
        Subject::from_id(&context.db, &subject_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of subjects associated to works")]
    fn subject_count(
        context: &Context,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on subject_code"
        )]
        filter: Option<String>,
        #[graphql(
            default = vec![],
            description = "Specific types to filter by",
        )]
        subject_types: Option<Vec<SubjectType>>,
        #[graphql(
            default = vec![],
            description = "Specific statuses to filter by"
        )]
        work_statuses: Option<Vec<WorkStatus>>,
    ) -> FieldResult<i32> {
        Subject::count(
            &context.db,
            filter,
            vec![],
            subject_types.unwrap_or_default(),
            work_statuses.unwrap_or_default(),
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query the full list of institutions")]
    fn institutions(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on institution_name, ror and institution_doi"
        )]
        filter: Option<String>,
        #[graphql(
            default = InstitutionOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<InstitutionOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows institutions with these ROR statuses. Absent or empty means every status"
        )]
        ror_statuses: Option<Vec<RorStatus>>,
    ) -> FieldResult<Vec<Institution>> {
        Institution::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            filter,
            order.unwrap_or_default(),
            vec![],
            None,
            None,
            ror_statuses.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single institution using its ID")]
    fn institution(
        context: &Context,
        #[graphql(description = "Thoth institution ID to search on")] institution_id: Uuid,
    ) -> FieldResult<Institution> {
        Institution::from_id(&context.db, &institution_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of institutions")]
    fn institution_count(
        context: &Context,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on institution_name, ror and institution_doi"
        )]
        filter: Option<String>,
        #[graphql(
            default = vec![],
            description = "If set, only counts institutions with these ROR statuses. Absent or empty means every status"
        )]
        ror_statuses: Option<Vec<RorStatus>>,
    ) -> FieldResult<i32> {
        Institution::count(
            &context.db,
            filter,
            vec![],
            ror_statuses.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query the full list of fundings")]
    fn fundings(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = FundingOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<FundingOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
    ) -> FieldResult<Vec<Funding>> {
        Funding::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            None,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            vec![],
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single funding using its ID")]
    fn funding(
        context: &Context,
        #[graphql(description = "Thoth funding ID to search on")] funding_id: Uuid,
    ) -> FieldResult<Funding> {
        Funding::from_id(&context.db, &funding_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of funding instances associated to works")]
    fn funding_count(context: &Context) -> FieldResult<i32> {
        Funding::count(&context.db, None, vec![], vec![], vec![], None, None).map_err(Into::into)
    }

    #[graphql(description = "Query the full list of affiliations")]
    fn affiliations(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = AffiliationOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<AffiliationOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
    ) -> FieldResult<Vec<Affiliation>> {
        Affiliation::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            None,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            vec![],
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single affiliation using its ID")]
    fn affiliation(
        context: &Context,
        #[graphql(description = "Thoth affiliation ID to search on")] affiliation_id: Uuid,
    ) -> FieldResult<Affiliation> {
        Affiliation::from_id(&context.db, &affiliation_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of affiliations")]
    fn affiliation_count(context: &Context) -> FieldResult<i32> {
        Affiliation::count(&context.db, None, vec![], vec![], vec![], None, None)
            .map_err(Into::into)
    }

    #[graphql(
        description = "Public, read-only filter values for the works of a set of publishers: the publishers, and the series, language codes, work types, funding institutions and contributor-affiliation institutions of their works. No login is needed. Every list is complete, deduplicated and sorted, or the request fails; no list is ever truncated. At most 100 publishers are accepted, and only one workFilterOptions field may be requested per HTTP request"
    )]
    fn work_filter_options(
        context: &Context,
        #[graphql(
            description = "The publishers whose works' filter values to list: 1 to 100 distinct IDs"
        )]
        publisher_ids: Vec<Uuid>,
    ) -> FieldResult<WorkFilterOptions> {
        read_work_filter_options(
            &context.db,
            &context.work_filter_options_claims,
            &publisher_ids,
        )
        .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(description = "Query the full list of references")]
    fn references(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = ReferenceOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<ReferenceOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
    ) -> FieldResult<Vec<Reference>> {
        Reference::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            None,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            vec![],
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single reference using its ID")]
    fn reference(
        context: &Context,
        #[graphql(description = "Thoth reference ID to search on")] reference_id: Uuid,
    ) -> FieldResult<Reference> {
        Reference::from_id(&context.db, &reference_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of references")]
    fn reference_count(context: &Context) -> FieldResult<i32> {
        Reference::count(&context.db, None, vec![], vec![], vec![], None, None).map_err(Into::into)
    }

    #[graphql(description = "Query the full list of additional resources")]
    fn additional_resources(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = AdditionalResourceOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<AdditionalResourceOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
    ) -> FieldResult<Vec<AdditionalResource>> {
        AdditionalResource::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            None,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            vec![],
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single additional resource using its ID")]
    fn additional_resource(
        context: &Context,
        #[graphql(description = "Thoth additional resource ID to search on")]
        additional_resource_id: Uuid,
    ) -> FieldResult<AdditionalResource> {
        AdditionalResource::from_id(&context.db, &additional_resource_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of additional resources")]
    fn additional_resource_count(context: &Context) -> FieldResult<i32> {
        AdditionalResource::count(&context.db, None, vec![], vec![], vec![], None, None)
            .map_err(Into::into)
    }

    #[graphql(description = "Query the full list of awards")]
    fn awards(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = AwardOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<AwardOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
    ) -> FieldResult<Vec<Award>> {
        Award::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            None,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            vec![],
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single award using its ID")]
    fn award(
        context: &Context,
        #[graphql(description = "Thoth award ID to search on")] award_id: Uuid,
    ) -> FieldResult<Award> {
        Award::from_id(&context.db, &award_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of awards")]
    fn award_count(context: &Context) -> FieldResult<i32> {
        Award::count(&context.db, None, vec![], vec![], vec![], None, None).map_err(Into::into)
    }

    #[graphql(description = "Query the full list of endorsements")]
    fn endorsements(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = EndorsementOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<EndorsementOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
    ) -> FieldResult<Vec<Endorsement>> {
        Endorsement::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            None,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            vec![],
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single endorsement using its ID")]
    fn endorsement(
        context: &Context,
        #[graphql(description = "Thoth endorsement ID to search on")] endorsement_id: Uuid,
    ) -> FieldResult<Endorsement> {
        Endorsement::from_id(&context.db, &endorsement_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of endorsements")]
    fn endorsement_count(context: &Context) -> FieldResult<i32> {
        Endorsement::count(&context.db, None, vec![], vec![], vec![], None, None)
            .map_err(Into::into)
    }

    #[graphql(description = "Query the full list of book reviews")]
    fn book_reviews(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = BookReviewOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<BookReviewOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
    ) -> FieldResult<Vec<BookReview>> {
        BookReview::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            None,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            vec![],
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single book review using its ID")]
    fn book_review(
        context: &Context,
        #[graphql(description = "Thoth book review ID to search on")] book_review_id: Uuid,
    ) -> FieldResult<BookReview> {
        BookReview::from_id(&context.db, &book_review_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of book reviews")]
    fn book_review_count(context: &Context) -> FieldResult<i32> {
        BookReview::count(&context.db, None, vec![], vec![], vec![], None, None).map_err(Into::into)
    }

    #[graphql(description = "Query the full list of featured videos")]
    fn work_featured_videos(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = WorkFeaturedVideoOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<WorkFeaturedVideoOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
    ) -> FieldResult<Vec<WorkFeaturedVideo>> {
        WorkFeaturedVideo::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            None,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            vec![],
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single featured video using its ID")]
    fn work_featured_video(
        context: &Context,
        #[graphql(description = "Thoth featured video ID to search on")]
        work_featured_video_id: Uuid,
    ) -> FieldResult<WorkFeaturedVideo> {
        WorkFeaturedVideo::from_id(&context.db, &work_featured_video_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of featured videos")]
    fn work_featured_video_count(context: &Context) -> FieldResult<i32> {
        WorkFeaturedVideo::count(&context.db, None, vec![], vec![], vec![], None, None)
            .map_err(Into::into)
    }

    #[graphql(description = "Query a title by its ID")]
    fn title(
        context: &Context,
        title_id: Uuid,
        markup_format: Option<MarkupFormat>,
    ) -> FieldResult<Title> {
        let mut title = Title::from_id(&context.db, &title_id).map_err(FieldError::from)?;
        let markup = markup_format.ok_or(ThothError::MissingMarkupFormat)?;
        title.title = convert_from_jats(&title.title, markup, ConversionLimit::Title)?;
        if let Some(subtitle) = &title.subtitle {
            title.subtitle = Some(convert_from_jats(subtitle, markup, ConversionLimit::Title)?);
        }
        title.full_title = convert_from_jats(&title.full_title, markup, ConversionLimit::Title)?;
        Ok(title)
    }

    #[graphql(description = "Query the full list of titles")]
    fn titles(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on title_, subtitle, full_title fields"
        )]
        filter: Option<String>,
        #[graphql(
            default = TitleOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<TitleOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results with these locale codes"
        )]
        locale_codes: Option<Vec<LocaleCode>>,
        #[graphql(
            default = MarkupFormat::JatsXml,
            description = "If set shows result with this markup format"
        )]
        markup_format: Option<MarkupFormat>,
    ) -> FieldResult<Vec<Title>> {
        let mut titles = Title::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            filter,
            order.unwrap_or_default(),
            vec![],
            None,
            None,
            locale_codes.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(FieldError::from)?;

        let markup = markup_format.ok_or(ThothError::MissingMarkupFormat)?;
        for title in &mut titles {
            title.title = convert_from_jats(&title.title, markup, ConversionLimit::Title)?;
            if let Some(subtitle) = &title.subtitle {
                title.subtitle = Some(convert_from_jats(subtitle, markup, ConversionLimit::Title)?);
            }
            title.full_title =
                convert_from_jats(&title.full_title, markup, ConversionLimit::Title)?;
        }
        Ok(titles)
    }

    #[graphql(description = "Query an abstract by its ID")]
    fn r#abstract(
        context: &Context,
        abstract_id: Uuid,
        #[graphql(
            default = MarkupFormat::JatsXml,
            description = "If set shows results with this markup format"
        )]
        markup_format: Option<MarkupFormat>,
    ) -> FieldResult<Abstract> {
        let mut r#abstract =
            Abstract::from_id(&context.db, &abstract_id).map_err(FieldError::from)?;
        let markup = markup_format.ok_or(ThothError::MissingMarkupFormat)?;
        r#abstract.content =
            convert_from_jats(&r#abstract.content, markup, ConversionLimit::Abstract)?;
        Ok(r#abstract)
    }

    #[allow(clippy::too_many_arguments)]
    #[graphql(description = "Query the full list of abstracts")]
    fn abstracts(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on content fields"
        )]
        filter: Option<String>,
        #[graphql(
            default = AbstractOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<AbstractOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set only shows results with these locale codes"
        )]
        locale_codes: Option<Vec<LocaleCode>>,
        #[graphql(
            default = MarkupFormat::JatsXml,
            description = "If set shows result with this markup format"
        )]
        markup_format: Option<MarkupFormat>,
    ) -> FieldResult<Vec<Abstract>> {
        let mut abstracts = Abstract::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            filter,
            order.unwrap_or_default(),
            vec![],
            None,
            None,
            locale_codes.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(FieldError::from)?;

        let markup = markup_format.ok_or(ThothError::MissingMarkupFormat)?;
        for r#abstract in &mut abstracts {
            r#abstract.content =
                convert_from_jats(&r#abstract.content, markup, ConversionLimit::Abstract)?;
        }

        Ok(abstracts)
    }

    #[graphql(description = "Query an biography by it's ID")]
    fn biography(
        context: &Context,
        biography_id: Uuid,
        #[graphql(
            default = MarkupFormat::JatsXml,
            description = "If set shows result with this markup format"
        )]
        markup_format: Option<MarkupFormat>,
    ) -> FieldResult<Biography> {
        let mut biography =
            Biography::from_id(&context.db, &biography_id).map_err(FieldError::from)?;
        let markup = markup_format.ok_or(ThothError::MissingMarkupFormat)?;
        biography.content =
            convert_from_jats(&biography.content, markup, ConversionLimit::Biography)?;
        Ok(biography)
    }

    #[allow(clippy::too_many_arguments)]
    #[graphql(description = "Query biographies by work ID")]
    fn biographies(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = "".to_string(),
            description = "A query string to search. This argument is a test, do not rely on it. At present it simply searches for case insensitive literals on content fields"
        )]
        filter: Option<String>,
        #[graphql(
            default = BiographyOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<BiographyOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results with these locale codes"
        )]
        locale_codes: Option<Vec<LocaleCode>>,
        #[graphql(
            default = MarkupFormat::JatsXml,
            description = "If set shows result with this markup format"
        )]
        markup_format: Option<MarkupFormat>,
    ) -> FieldResult<Vec<Biography>> {
        let mut biographies = Biography::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            filter,
            order.unwrap_or_default(),
            vec![],
            None,
            None,
            locale_codes.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(FieldError::from)?;

        let markup = markup_format.ok_or(ThothError::MissingMarkupFormat)?;
        for biography in &mut biographies {
            biography.content =
                convert_from_jats(&biography.content, markup, ConversionLimit::Biography)?;
        }

        Ok(biographies)
    }

    #[graphql(description = "Query the full list of contacts")]
    fn contacts(
        context: &Context,
        #[graphql(default = 100, description = "The number of items to return")] limit: Option<i32>,
        #[graphql(default = 0, description = "The number of items to skip")] offset: Option<i32>,
        #[graphql(
            default = ContactOrderBy::default(),
            description = "The order in which to sort the results"
        )]
        order: Option<ContactOrderBy>,
        #[graphql(
            default = vec![],
            description = "If set, only shows results connected to publishers with these IDs"
        )]
        publishers: Option<Vec<Uuid>>,
        #[graphql(
            default = vec![],
            description = "Specific types to filter by",
        )]
        contact_types: Option<Vec<ContactType>>,
    ) -> FieldResult<Vec<Contact>> {
        Contact::all(
            &context.db,
            limit.unwrap_or_default(),
            offset.unwrap_or_default(),
            None,
            order.unwrap_or_default(),
            publishers.unwrap_or_default(),
            None,
            None,
            contact_types.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Query a single contact using its ID")]
    fn contact(
        context: &Context,
        #[graphql(description = "Thoth contact ID to search on")] contact_id: Uuid,
    ) -> FieldResult<Contact> {
        Contact::from_id(&context.db, &contact_id).map_err(Into::into)
    }

    #[graphql(description = "Get the total number of contacts")]
    fn contact_count(
        context: &Context,
        #[graphql(
            default = vec![],
            description = "Specific types to filter by"
        )]
        contact_types: Option<Vec<ContactType>>,
    ) -> FieldResult<i32> {
        Contact::count(
            &context.db,
            None,
            vec![],
            contact_types.unwrap_or_default(),
            vec![],
            None,
            None,
        )
        .map_err(Into::into)
    }

    #[graphql(description = "Get the total number of contacts")]
    fn me(context: &Context) -> FieldResult<Me> {
        let user = context.require_authentication()?;
        user.to_me(context)
    }

    #[graphql(
        description = "The identity administration settings of this API. Superuser only. Makes no call to the identity provider"
    )]
    fn identity_status(context: &Context) -> FieldResult<IdentityStatus> {
        identity_reads::identity_status(context)
    }

    #[graphql(
        description = "Who has access to one publisher, with each person's roles judged against the publisher's package, read live from the identity provider. Superuser only. Refused unless identity reads are enabled; a failed or incomplete read is an error, never an empty list"
    )]
    async fn identity_publisher_access(
        context: &Context,
        #[graphql(description = "Thoth ID of the publisher")] publisher_id: Uuid,
    ) -> FieldResult<IdentityPublisherAccess> {
        identity_reads::identity_publisher_access(context, publisher_id).await
    }

    #[graphql(
        description = "One person and every grant they hold in the managed project, read live from the identity provider. Null when the identity provider knows neither the account nor a grant. Superuser only. Refused unless identity reads are enabled"
    )]
    async fn identity_person(
        context: &Context,
        #[graphql(description = "The identity provider's user ID (decimal digits)")]
        user_id: String,
    ) -> FieldResult<Option<IdentityAccount>> {
        identity_reads::identity_account(context, user_id).await
    }

    #[graphql(
        description = "Look up one metric platform by its stable code. Superuser only. This is an administrative lookup, not a public registry query: it returns exactly one platform and offers no listing, search, filter or pagination"
    )]
    fn metric_platform_by_code(
        context: &Context,
        #[graphql(
            description = "The platform's stable code, matched exactly. Codes are never trimmed, case-folded or otherwise normalised, so a case or whitespace variant is a different code"
        )]
        code: String,
    ) -> FieldResult<MetricPlatform> {
        context
            .require_superuser()
            .and_then(|_| metric_platform_by_code(&context.db, &code))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Look up one metric measure by its stable code. Superuser only. This is an administrative lookup, not a public registry query: it returns exactly one measure and offers no listing, search, filter or pagination"
    )]
    fn metric_measure_by_code(
        context: &Context,
        #[graphql(
            description = "The measure's stable code, matched exactly. Codes are never trimmed, case-folded or otherwise normalised, so a case or whitespace variant is a different code"
        )]
        code: String,
    ) -> FieldResult<MetricMeasure> {
        context
            .require_superuser()
            .and_then(|_| metric_measure_by_code(&context.db, &code))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Look up one metric platform/measure mapping by the stable codes of its platform and measure. Superuser only. This is an administrative lookup, not a public registry query"
    )]
    fn metric_platform_measure_by_codes(
        context: &Context,
        #[graphql(description = "The platform's stable code, matched exactly")]
        platform_code: String,
        #[graphql(description = "The measure's stable code, matched exactly")] measure_code: String,
    ) -> FieldResult<MetricPlatformMeasure> {
        context
            .require_superuser()
            .and_then(|_| {
                metric_platform_measure_by_codes(&context.db, &platform_code, &measure_code)
            })
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Look up one metric source by its stable code. Superuser only. This is an administrative lookup, not a public registry query: it returns exactly one source and offers no listing, search, filter or pagination"
    )]
    fn metric_source_by_code(
        context: &Context,
        #[graphql(
            description = "The source's stable code, matched exactly. Codes are never trimmed, case-folded or otherwise normalised, so a case or whitespace variant is a different code"
        )]
        code: String,
    ) -> FieldResult<MetricSource> {
        context
            .require_superuser()
            .and_then(|_| metric_source_by_code(&context.db, &code))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Look up one metric source account by its globally unique stable code. Superuser only. This is an administrative lookup, not a public registry query: it returns exactly one account, offers no listing, search, filter or pagination, and never exposes a stored configuration outside the supported representations"
    )]
    fn metric_source_account_by_code(
        context: &Context,
        #[graphql(
            description = "The account's stable code, matched exactly. Codes are never trimmed, case-folded or otherwise normalised, so a case or whitespace variant is a different code"
        )]
        code: String,
    ) -> FieldResult<MetricSourceAccount> {
        context
            .require_superuser()
            .and_then(|_| metric_source_account_by_code(&context.db, &code))
            .map_err(IntoFieldError::into_field_error)
    }

    // ----------------------------------------------------------------------
    // Protected Metrics read service (`MET-WP4-02`)
    //
    // Exactly these three fields make up the MOM-1 read surface, and each one
    // requires exactly `METRICS_READ_SERVICE` through the one central guard
    // before any Metrics-specific database access. No other role satisfies
    // that guard: `SUPERUSER`, `METRICS_INGEST_SERVICE`,
    // `DISSEMINATION_WORKER` and every publisher-scoped role are refused.
    // Holding the role never supplies publisher entitlement; the dashboard
    // additionally requires `METRICS_DASHBOARD` for every selected publisher
    // inside its own read (`MET-WP4-03B`).
    // ----------------------------------------------------------------------

    #[graphql(
        description = "Coverage-aware Metrics totals, timeline, countries and institutions for one bounded request. Requires the METRICS_READ_SERVICE role, and every selected publisher must be entitled to the Metrics dashboard. Absent totals and timeline values are null unless complete coverage justifies a zero, country and institution rows list only known values, and the response reports its coverage, freshness and warnings. A request intersecting Metrics reported for a reporting period fails with METRIC_QUERY_UNSUPPORTED_SOURCE_GRAIN, and so does one intersecting Metrics reported for a whole month unless this server serves monthly Metrics, and likewise one reported for a whole quarter; a served month or quarter counts only in a value whose dates contain all of it, and where days of that month or quarter are also reported the days are served and the month or quarter is marked incomplete"
    )]
    fn metric_dashboard(
        context: &Context,
        #[graphql(description = "The bounded dashboard request")] input: MetricDashboardInput,
    ) -> FieldResult<MetricDashboard> {
        context
            .require_metrics_read_service()
            .map_err(MetricReadError::from)
            .and_then(|_| read_metric_dashboard(&context.db, &input, context.metric_month_serving))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Citation links of the selected publishers' works as a bounded, paginated read with a summary, read in one snapshot. Requires the METRICS_READ_SERVICE role, and every selected publisher must be entitled to the Metrics dashboard. Works the source does not know are counted as not found, never as zero, and unconfirmed works are counted apart because their links may be out of date. Counts are never summed across sources. Refused as METRIC_CITATIONS_NOT_SERVED while this server does not serve citations"
    )]
    fn metric_citations(
        context: &Context,
        #[graphql(description = "The bounded request")] input: MetricCitationsInput,
    ) -> FieldResult<MetricCitations> {
        context
            .require_metrics_read_service()
            .map_err(MetricReadError::from)
            .and_then(|_| read_citations(&context.db, context.metric_citations_serving, &input))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "The cited works of the selected publishers with the number of active citation links each has, most cited first, as a bounded, paginated read in one snapshot. Requires the METRICS_READ_SERVICE role, and every selected publisher must be entitled to the Metrics dashboard. Counts are never summed across sources. Refused as METRIC_CITATIONS_NOT_SERVED while this server does not serve citations"
    )]
    fn metric_cited_works(
        context: &Context,
        #[graphql(description = "The bounded request")] input: MetricCitedWorksInput,
    ) -> FieldResult<MetricCitedWorks> {
        context
            .require_metrics_read_service()
            .map_err(MetricReadError::from)
            .and_then(|_| read_cited_works(&context.db, context.metric_citations_serving, &input))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "The version of the Metrics data a dashboard read is served from, which changes when the rollup frontier moves, so a service that caches dashboard reads can tell when to read again. Requires the METRICS_READ_SERVICE role. It takes no input, reads no publisher or value and does not use a dashboard read slot. It is not a coverage or freshness claim, so keep a maximum cache age as well"
    )]
    fn metric_data_version(context: &Context) -> FieldResult<MetricDataVersion> {
        context
            .require_metrics_read_service()
            .map_err(MetricReadError::from)
            .and_then(|_| read_metric_data_version(&context.db))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "The next works of the claimed publisher to look up for a running citation refresh. Requires the METRICS_INGEST_SERVICE role. Works have a DOI, are not withdrawn or cancelled and were not looked up in the last seven days; a work submitted in this refresh is never returned again. `done` is true when nothing qualifying remains or the claim's cap of 400 works is reached."
    )]
    fn citation_refresh_works(
        context: &Context,
        #[graphql(description = "The claim, the refresh and the page position")]
        input: CitationRefreshWorksInput,
    ) -> FieldResult<CitationRefreshWorksPage> {
        context
            .require_metrics_ingest_service()
            .map_err(IntoFieldError::into_field_error)?;
        citation_refresh_works(&context.db, &input).map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Every Metrics measure, enabled or disabled, ordered by code, so a service can select dashboard measures by ID. Requires the METRICS_READ_SERVICE role. At most 500 are returned; a larger registry is an error, never a truncated list"
    )]
    fn metric_measures(context: &Context) -> FieldResult<Vec<MetricMeasure>> {
        context
            .require_metrics_read_service()
            .map_err(MetricReadError::from)
            .and_then(|_| list_metric_measures(&context.db))
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Every Metrics platform, enabled or disabled, ordered by code, so a service can select dashboard platforms by ID. Requires the METRICS_READ_SERVICE role. At most 500 are returned; a larger registry is an error, never a truncated list"
    )]
    fn metric_platforms(context: &Context) -> FieldResult<Vec<MetricPlatform>> {
        context
            .require_metrics_read_service()
            .map_err(MetricReadError::from)
            .and_then(|_| list_metric_platforms(&context.db))
            .map_err(IntoFieldError::into_field_error)
    }

    // ----------------------------------------------------------------------
    // Public widget read (`MET-WP4-WIDGET-01`, ADR-0014)
    //
    // Public and capability-gated: no role is required and the caller's
    // identity is never read. The read is served only while the server switch
    // is on and only for a work whose publisher holds `METRICS_WIDGET`; every
    // check, bound and statement lives in `model::metric_widget`.
    // ----------------------------------------------------------------------

    #[graphql(
        description = "Public, read-only Metrics for one work and, optionally, its child works, for the embeddable Metrics widget. No login is needed. Served only while the server enables it and only for works whose publisher is entitled to the Metrics widget. Serves monthly timelines of at most 12 months, or quarterly or yearly timelines over all history, and only one metricWidget field may be requested at a time"
    )]
    fn metric_widget(
        context: &Context,
        #[graphql(
            description = "The work, optional child works, the date range and the timeline grain"
        )]
        input: MetricWidgetInput,
    ) -> FieldResult<MetricWidget> {
        read_metric_widget(
            &context.db,
            context.metric_widget,
            context.metric_month_serving,
            &context.metric_widget_claims,
            &input,
        )
        .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Public, read-only citations of one work and, optionally, its listed child works, for the embeddable Metrics widget. No login is needed. Served only while the server enables both the metric widget and its citations read, and only for works whose publisher is entitled to the Metrics widget. Pages of at most 50 links, newest first; the totals come with the first page only. Counts as the one metric widget field of a request"
    )]
    fn metric_widget_citations(
        context: &Context,
        #[graphql(
            description = "The work, optional listed child works, page size and where to resume"
        )]
        input: MetricWidgetCitationsInput,
    ) -> FieldResult<MetricWidgetCitations> {
        read_metric_widget_citations(
            &context.db,
            context.metric_widget,
            context.metric_widget_citations,
            &context.metric_widget_claims,
            &input,
        )
        .map_err(IntoFieldError::into_field_error)
    }

    // ----------------------------------------------------------------------
    // Async job engine (`THOTH-ASYNC-01-ENGINE-01B`)
    //
    // One executor read, authorized through the executor map like the
    // executor mutations, and four operator reads, each superuser only. No
    // read returns a claim token, and attempts and status changes are read
    // only one job at a time.
    // ----------------------------------------------------------------------

    #[graphql(
        description = "The applied evidence of a claimed job's targets, ascending by key, for the executor to check before any write. Requires the DISSEMINATION_WORKER role and the job's current claim token"
    )]
    fn async_job_target_state(
        context: &Context,
        #[graphql(description = "The claimed job and its claim token")] input: AsyncJobClaimInput,
    ) -> FieldResult<Vec<AsyncJobTargetState>> {
        authorize_executor(context)
            .map(|profile| profile.worker_claim(input.async_job_id, input.claim_token))
            .and_then(|claim| {
                with_engine_transaction(&context.db, |conn| {
                    read_target_state_on(conn, context.async_registry, &claim)
                })
            })
            .map(|states| states.into_iter().map(AsyncJobTargetState::from).collect())
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "One async job with its attempts and status changes. Superuser only. No claim token is returned"
    )]
    fn async_job(
        context: &Context,
        #[graphql(description = "Thoth ID of the async job")] async_job_id: Uuid,
    ) -> FieldResult<AsyncJobDetail> {
        context
            .require_superuser()
            .and_then(|_| {
                with_engine_transaction(&context.db, |conn| {
                    AsyncJobDetail::read(conn, async_job_id)
                })
            })
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "Async jobs, newest first, a page at a time. Superuser only. No claim token is returned, and attempts and status changes are read one job at a time through asyncJob"
    )]
    fn async_jobs(
        context: &Context,
        #[graphql(description = "Which jobs to list; every job when absent")] filter: Option<
            AsyncJobFilterInput,
        >,
        #[graphql(description = "How many jobs to return, from 1 to 100")] limit: i32,
        #[graphql(description = "List the jobs after this position; the first page when absent")]
        after: Option<AsyncJobListPositionInput>,
    ) -> FieldResult<Vec<AsyncJob>> {
        context
            .require_superuser()
            .and_then(|_| {
                let filter = filter
                    .as_ref()
                    .map(AsyncJobFilter::from)
                    .unwrap_or_default();
                let after = after.as_ref().map(JobCursor::from);
                with_engine_transaction(&context.db, |conn| {
                    list_jobs(conn, &filter, after, i64::from(limit))
                })
            })
            .map(|jobs| jobs.into_iter().map(AsyncJob::from).collect())
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "The operational signals of each requested kind, or of every kind present in this server's registry or in the job table. Superuser only"
    )]
    fn async_job_kind_signals(
        context: &Context,
        #[graphql(
            description = "Only these kinds; every kind when absent or empty. A kind present in neither the registry nor the job table is not listed"
        )]
        kinds: Option<Vec<String>>,
    ) -> FieldResult<Vec<AsyncJobKindSignals>> {
        context
            .require_superuser()
            .and_then(|_| {
                with_engine_transaction(&context.db, |conn| {
                    kind_signals_of(conn, context.async_registry, &kinds.unwrap_or_default())
                })
            })
            .map(|signals| signals.into_iter().map(AsyncJobKindSignals::from).collect())
            .map_err(IntoFieldError::into_field_error)
    }

    #[graphql(
        description = "When each executor last polled, claimed and renewed a lease, per executor name, identity and kind. Superuser only"
    )]
    fn async_job_executor_activity(
        context: &Context,
        #[graphql(
            description = "Only rows with at least one of those instants at or after this one; every row when absent"
        )]
        since: Option<Timestamp>,
    ) -> FieldResult<Vec<AsyncJobExecutorActivity>> {
        context
            .require_superuser()
            .and_then(|_| {
                with_engine_transaction(&context.db, |conn| {
                    executor_activity_since(conn, since.map(instant))
                })
            })
            .map(|rows| {
                rows.into_iter()
                    .map(AsyncJobExecutorActivity::from)
                    .collect()
            })
            .map_err(IntoFieldError::into_field_error)
    }
}
