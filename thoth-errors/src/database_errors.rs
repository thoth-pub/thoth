use phf::{phf_map, Map};
use std::borrow::Cow;

use crate::ThothError;

/// A map of database constraint name and a corresponding error to output
/// when the constraint is violated.
///
/// To obtain a list of unique and check constraints:
/// ```sql
/// SELECT conname
/// FROM pg_catalog.pg_constraint con
/// INNER JOIN pg_catalog.pg_namespace nsp ON nsp.oid = connamespace
/// WHERE nsp.nspname = 'public'
/// AND contype in ('u', 'c');
/// ```
///
/// To obtain a list of non-primary-key indeces:
/// ```sql
/// SELECT indexname
/// FROM pg_indexes
/// WHERE schemaname = 'public'
/// AND indexname NOT LIKE '%_pkey';
/// ```
static DATABASE_CONSTRAINT_ERRORS: Map<&'static str, &'static str> = phf_map! {
    "affiliation_affiliation_ordinal_check" => "An affiliation ordinal number must be greater than 0.",
    "affiliation_position_check" => "Position must not be an empty string.",
    "affiliation_affiliation_ordinal_contribution_id_uniq" => "An affiliation with this ordinal number already exists.",
    "abstract_content_check" => "Abstract content must not be an empty string.",
    "abstract_uniq_locale_idx" => "Abstract with this locale code and type of current work already exists.",
    "abstract_unique_canonical_true_idx" => "Canonical abstract of current work already exists.",
    "additional_resource_resource_ordinal_work_id_uniq" => "An additional resource with this ordinal number already exists.",
    "biography_content_check" => "Biography content must not be an empty string.",
    "biography_uniq_locale_idx" => "Biography with this locale code of current contribution already exists.",
    "biography_unique_canonical_true_idx" => "Canonical biography of current contribution already exists.",
    "award_award_ordinal_work_id_uniq" => "An award with this ordinal number already exists.",
    "book_review_review_ordinal_work_id_uniq" => "A book review with this ordinal number already exists.",
    "contribution_contribution_ordinal_check" => "A contribution ordinal number must be greater than 0.",
    "contribution_contribution_ordinal_work_id_uniq" => "A contribution with this ordinal number already exists.",
    "contribution_first_name_check" => "First name must not be an empty string.",
    "contribution_full_name_check" => "Full name must not be an empty string.",
    "contribution_last_name_check" => "Last name must not be an empty string.",
    "contribution_work_id_contributor_id_contribution_type_uniq" => "A contribution of this type already exists for this contributor.",
    "contributor_first_name_check" => "First name must not be an empty string.",
    "contributor_full_name_check" => "Full name must not be an empty string.",
    "contributor_last_name_check" => "Last name must not be an empty string.",
    "contributor_orcid_check" => "Invalid ORCID ID.",
    "contributor_website_check" => "Website must not be an empty string.",
    "doi_uniq_idx" => "A work with this DOI already exists.",
    "email_uniq_idx" => "An account with this email already exists.",
    "endorsement_author_name_check" => "Author name must not be an empty string.",
    "endorsement_endorsement_ordinal_work_id_uniq" => "An endorsement with this ordinal number already exists.",
    "funding_grant_number_check" => "Grant number must not be an empty string.",
    "funding_program_check" => "Program must not be an empty string.",
    "funding_project_name_check" => "Project name must not be an empty string.",
    "funding_project_shortname_check" => "Project shortname must not be an empty string.",
    "imprint_imprint_name_check" => "Imprint name must not be an empty string.",
    "imprint_imprint_url_check" => "Invalid URL.",
    "imprint_storage_cfg_all_or_none" => "Storage configuration must be complete: all fields (S3 bucket, region, CDN domain, CloudFront distribution ID) must be provided together, or all must be empty.",
    "imprint_uniq_idx" => "An imprint with this name already exists.",
    "institution_doi_uniq_idx" => "An institution with this DOI already exists.",
    "institution_ror_uniq_idx" => "An institution with this ROR ID already exists.",
    "institution_institution_doi_check" => "Invalid DOI.",
    "institution_institution_name_check" => "Name must not be an empty string.",
    "institution_ror_check" => "Invalid ROR.",
    "institution_ror_successor_check" => "Invalid ROR successor.",
    "institution_ror_state_check" => "An institution without a ROR ID must be ACTIVE with no successor.",
    "institution_ror_successor_self_check" => "An institution cannot be its own ROR successor.",
    "institution_ror_active_successor_check" => "An ACTIVE institution cannot have a ROR successor.",
    "issue_issue_ordinal_check" => "An issue ordinal number must be greater than 0.",
    "issue_series_id_work_id_uniq" => "An issue on the selected series already exists for this work.",
    "issue_issue_ordinal_series_id_uniq" => "An issue with this ordinal number already exists.",
    "language_uniq_work_idx" => "Duplicate language code.",
    "location_checksum_and_algorithm_all_or_none" => "Location checksum and checksum_algorithm must be provided together, or both must be empty.",
    "location_full_text_url_check" => "Invalid URL.",
    "location_landing_page_check" => "Invalid URL.",
    "location_uniq_canonical_true_idx" => "A canonical location for this publication already exists.",
    "location_uniq_platform_idx" => "A location on the selected platform already exists.",
    "location_url_check" => "A location must have a landing page and/or a full text URL.",
    // Metrics registry administration (MET-WP1-12). These are exactly the
    // baseline registry constraints reachable from the nine protected
    // superuser-only administration operations, plus the two CHECK constraints
    // the MET-WP1-12 audit migration introduces. Mapping them here is what
    // keeps a constraint failure from reaching a GraphQL client as raw
    // PostgreSQL text: an unmapped violation falls through to
    // ThothError::DatabaseError, which carries the driver's own message.
    "metric_measure_code_check" => "Metric measure code must not be an empty string.",
    "metric_measure_code_key" => "A metric measure with this code already exists.",
    "metric_measure_definition_check" => "Metric measure definition must not be an empty string.",
    "metric_measure_display_name_check" => "Metric measure display name must not be an empty string.",
    "metric_platform_code_check" => "Metric platform code must not be an empty string.",
    "metric_platform_code_key" => "A metric platform with this code already exists.",
    "metric_platform_display_name_check" => "Metric platform display name must not be an empty string.",
    "metric_platform_measure_platform_id_measure_id_key" => "A mapping between this metric platform and this metric measure already exists.",
    "metric_platform_measure_supported_grains_check" => "Supported grains must list at least one reporting grain, with no duplicates, and never both MONTH and QUARTER.",
    "metric_registry_history_action_before_state_check" => "Metric registry history is invalid: a creation must record no previous state and an update must record one.",
    "metric_registry_history_actor_check" => "Metric registry history actor must not be an empty string.",
    // Metrics source administration (MET-WP1-13). Exactly the metric_source /
    // metric_source_account constraints reachable from the six protected
    // superuser-only source-administration operations, plus the driver-key
    // CHECK and the two source-audit CHECKs the MET-WP1-13 migration adds.
    // The driver-key message is byte-identical to the coordinator's own
    // application-boundary pre-check message, so the two boundaries are
    // indistinguishable to a client.
    "metric_source_code_check" => "Metric source code must not be an empty string.",
    "metric_source_code_key" => "A metric source with this code already exists.",
    "metric_source_default_finalization_delay_days_check" => "Metric source default finalization delay days must not be negative.",
    "metric_source_default_lookback_days_check" => "Metric source default lookback days must not be negative.",
    "metric_source_driver_key_check" => "A DRIVER metric source requires a non-blank driver key, and a non-DRIVER metric source must not carry one.",
    "metric_source_account_code_check" => "Metric source account code must not be an empty string.",
    "metric_source_account_code_key" => "A metric source account with this code already exists.",
    "metric_source_account_expected_publisher_id_fkey" => "Metrics data can only refer to an existing publisher, and a publisher that Metrics data refers to cannot be deleted.",
    "metric_source_account_external_key_check" => "Metric source account external key must not be an empty string.",
    "metric_source_account_platform_id_fkey" => "The metric platform of a metric source account must be an existing metric platform.",
    "metric_source_account_source_id_external_key_key" => "A metric source account with this external key already exists for this metric source.",
    "metric_source_account_source_id_fkey" => "The metric source of a metric source account must be an existing metric source.",
    // Account windows and successions (MET-WP4-MONTH-01). Each message is
    // byte-identical to the coordinator's own pre-check refusal, so the CHECKs
    // never fire from the API and the two boundaries are indistinguishable.
    "metric_source_account_succession_check" => "A metric source account succession must be 1 to 64 lowercase letters, digits and single hyphens.",
    "metric_source_account_window_check" => "A metric source account window must end after it starts.",
    "metric_source_registry_history_action_before_state_check" => "Metric source registry history is invalid: a creation must record no previous state and an update must record one.",
    "metric_source_registry_history_actor_check" => "Metric source registry history actor must not be an empty string.",
    // Metrics foreign keys to legacy parents (MET-WP11-B-LEGACY-FK-ERRORS, #990).
    // Every Metrics foreign key to `publisher`, `work`, `publication` or
    // `institution` is `NO ACTION`, so the same constraint name fires both when
    // a Metrics row is written with a missing parent and when a referenced
    // parent is deleted, directly or through the legacy `ON DELETE CASCADE`
    // chain publisher -> imprint -> work -> publication. Each message is
    // therefore true in both contexts and names only the parent type. Work and
    // publication share one message because a row that references both may
    // report either constraint first.
    // `metric_source_account_expected_publisher_id_fkey` above carries the
    // same publisher message.
    "metric_import_publisher_id_fkey" => "Metrics data can only refer to an existing publisher, and a publisher that Metrics data refers to cannot be deleted.",
    "metric_publisher_platform_approval_publisher_id_fkey" => "Metrics data can only refer to an existing publisher, and a publisher that Metrics data refers to cannot be deleted.",
    "metric_coverage_run_publisher_id_fkey" => "Metrics data can only refer to an existing publisher, and a publisher that Metrics data refers to cannot be deleted.",
    "metric_record_work_id_fkey" => "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.",
    "metric_record_publication_id_fkey" => "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.",
    "metric_record_institution_id_fkey" => "Metrics data can only refer to an existing institution, and an institution that Metrics data refers to cannot be deleted.",
    "metric_rollup_work_day_work_id_fkey" => "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.",
    "metric_rollup_work_day_publication_id_fkey" => "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.",
    "metric_rollup_work_day_institution_id_fkey" => "Metrics data can only refer to an existing institution, and an institution that Metrics data refers to cannot be deleted.",
    "metric_rollup_work_month_work_id_fkey" => "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.",
    "metric_rollup_work_month_publication_id_fkey" => "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.",
    "metric_rollup_work_country_month_work_id_fkey" => "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.",
    "metric_rollup_work_country_month_publication_id_fkey" => "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.",
    "metric_rollup_work_institution_month_work_id_fkey" => "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.",
    "metric_rollup_work_institution_month_publication_id_fkey" => "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.",
    "metric_rollup_work_institution_month_institution_id_fkey" => "Metrics data can only refer to an existing institution, and an institution that Metrics data refers to cannot be deleted.",
    "metric_rollup_work_month_ambiguity_work_id_fkey" => "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.",
    "metric_rollup_work_country_year_work_id_fkey" => "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.",
    "metric_rollup_work_country_year_publication_id_fkey" => "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.",
    "metric_rollup_work_institution_year_work_id_fkey" => "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.",
    "metric_rollup_work_institution_year_publication_id_fkey" => "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.",
    "metric_rollup_work_institution_year_institution_id_fkey" => "Metrics data can only refer to an existing institution, and an institution that Metrics data refers to cannot be deleted.",
    "file_frontcover_work_unique_idx" => "A frontcover file for this work already exists.",
    "file_object_key_unique_idx" => "A file with this object key already exists.",
    "file_publication_unique_idx" => "A publication file for this publication already exists.",
    "file_additional_resource_unique_idx" => "A file for this additional resource already exists.",
    "file_work_featured_video_unique_idx" => "A file for this featured video already exists.",
    "file_type_check" => "File type is invalid: frontcover must have work_id, publication must have publication_id, additional_resource must have additional_resource_id, work_featured_video must have work_featured_video_id.",
    "file_upload_type_check" => "File upload type is invalid: frontcover must have work_id, publication must have publication_id, additional_resource must have additional_resource_id, work_featured_video must have work_featured_video_id.",
    "orcid_uniq_idx" => "A contributor with this ORCID ID already exists.",
    "price_publication_id_currency_code_uniq" => "A price in this currency already exists for this publication.",
    "price_unit_price_check" => "Price values must be greater than zero. To indicate an unpriced Publication, omit all Prices.",
    "publication_depth_in_check" => "Publication depth must be greater than 0.0.",
    "publication_depth_in_not_missing" => "When specifying Depth, both values (mm and in) must be supplied.",
    "publication_depth_mm_check" => "Publication depth must be greater than 0.0.",
    "publication_depth_mm_not_missing" => "When specifying Depth, both values (mm and in) must be supplied.",
    "publication_height_in_check" => "Publication height must be greater than 0.0.",
    "publication_height_in_not_missing" => "When specifying Height, both values (mm and in) must be supplied.",
    "publication_height_mm_check" => "Publication height must be greater than 0.0.",
    "publication_height_mm_not_missing" => "When specifying Height, both values (mm and in) must be supplied.",
    "publication_isbn_check" => "A valid ISBN must be exactly 17 characters.",
    "publication_isbn_idx" => "A publication with this ISBN already exists.",
    "publication_non_physical_no_dimensions" => "Width/Height/Depth/Weight are only applicable to physical (Paperback/Hardback) Publications.",
    "publication_publication_type_work_id_uniq" => "A publication with the selected type already exists.",
    "publication_weight_g_check" => "Publication weight must be greater than 0.0.",
    "publication_weight_g_not_missing" => "When specifying Weight, both values (g and oz) must be supplied.",
    "publication_weight_oz_check" => "Publication weight must be greater than 0.0.",
    "publication_weight_oz_not_missing" => "When specifying Weight, both values (g and oz) must be supplied.",
    "publication_width_in_check" => "Publication width must be greater than 0.0.",
    "publication_width_in_not_missing" => "When specifying Width, both values (mm and in) must be supplied.",
    "publication_width_mm_check" => "Publication width must be greater than 0.0.",
    "publication_width_mm_not_missing" => "When specifying Width, both values (mm and in) must be supplied.",
    "publisher_publisher_name_check" => "Publisher name must not be an empty string.",
    "publisher_publisher_shortname_check" => "Publisher shortname must not be an empty string.",
    "publisher_publisher_url_check" => "Invalid URL.",
    "publisher_uniq_idx" => "A publisher with this name already exists.",
    "reference_article_title_check" => "Article title must not be an empty string.",
    "reference_author_check" => "Author must not be an empty string.",
    "reference_component_number_check" => "Component number must not be an empty string.",
    "reference_doi_andor_unstructured_citation" => "A reference must have a DOI and/or the unstructured citation.",
    "reference_doi_check" => "Invalid DOI.",
    "reference_edition_check" => "Edition number must be greater than 0.",
    "reference_first_page_check" => "First page must not be an empty string.",
    "reference_isbn_check" => "A valid ISBN must be exactly 17 characters.",
    "reference_issn_check" => "Invalid ISSN.",
    "reference_issue_check" => "Issue must not be an empty string.",
    "reference_journal_title_check" => "Journal title must not be an empty string.",
    "reference_reference_ordinal_check" => "A reference ordinal number must be greater than 0.",
    "reference_reference_ordinal_work_id_uniq" => "A reference with this ordinal number already exists.",
    "reference_series_title_check" => "Series title must not be an empty string.",
    "reference_standard_citation_required_fields" => "A citation for a standard must include a standard designator as well as the name and acronym of a standards body.",
    "reference_standard_designator_check" => "Standard designator must not be an empty string.",
    "reference_standards_body_acronym_check" => "Standards body acronym must not be an empty string.",
    "reference_standards_body_name_check" => "Standards body name must not be an empty string.",
    "reference_unstructured_citation_check" => "Unstructured citation must not be an empty string.",
    "reference_url_check" => "Invalid URL.",
    "reference_volume_check" => "Volume must not be an empty string.",
    "reference_volume_title_check" => "Volume title must not be an empty string.",
    "series_issn_digital_check" => "Invalid digital ISSN.",
    "series_issn_digital_idx" => "A series with this digital ISSN already exists.",
    "series_issn_print_check" => "Invalid print ISSN.",
    "series_issn_print_idx" => "A series with this print ISSN already exists.",
    "series_series_cfp_url_check" => "Invalid CFP URL.",
    "series_series_description_check" => "Series description must not be an empty string.",
    "series_series_name_check" => "Series name must not be an empty string.",
    "series_series_url_check" => "Invalid series URL.",
    "subject_ordinal_type_uniq" => "A subject with this ordinal number and type already exists.",
    "subject_subject_code_check" => "Subject codes must not be an empty string.",
    "subject_subject_ordinal_check" => "A subject ordinal number must be greater than 0.",
    "title_unique_canonical_true_idx" => "Canonical title of current work already exists.",
    "title_full_title_check" => "Full title must not be an empty string.",
    "title_subtitle_check" => "Subtitle must not be an empty string.",
    "title_title_check" => "Title must not be an empty string.",
    "title_uniq_locale_idx" => "Title with this locale code of current work already exists.",
    "work_active_withdrawn_date_check" => "Withdrawn Date can only be set for a withdrawn or superseded Work.",
    "work_active_publication_date_check" => "Active, superseded and withdrawn works must have a publication date.",
    "work_audio_count_check" => "An audio count must be greater than 0.",
    "work_bibliography_note_check" => "Bibliography note must not be an empty string.",
    "work_chapter_no_edition" => "Chapters must not have an edition number.",
    "work_chapter_no_lccn" => "Chapters must not have a LCCN.",
    "work_chapter_no_oclc" => "Chapters must not have an OCLC number.",
    "work_chapter_no_toc" => "Chapters must not have a table of contents.",
    "work_copyright_holder_check" => "Copyright holder must not be an empty string.",
    "work_cover_caption_check" => "Cover caption must not be an empty string.",
    "work_cover_url_check" => "Invalid cover URL.",
    "work_doi_check" => "Invalid DOI.",
    "work_edition_check" => "Edition number must be greater than 0.",
    "work_first_page_check" => "First page must not be an empty string.",
    "work_general_note_check" => "General note must not be an empty string.",
    "work_image_count_check" => "An image count must be greater than 0.",
    "work_inactive_no_withdrawn_date_check" => "A withdrawn or superseded Work must include Withdrawn Date.",
    "work_landing_page_check" => "Invalid landing page URL.",
    "work_last_page_check" => "Last page must not be an empty string.",
    "work_lccn_check" => "LCCN must not be an empty string.",
    "work_license_check" => "Invalid license URL.",
    "work_long_abstract_check" => "Long abstract must not be an empty string.",
    "work_non_chapter_has_edition" => "Edition number is required (except for chapters).",
    "work_non_chapter_no_first_page" => "First page can only be set for book chapters.",
    "work_non_chapter_no_last_page" => "Last page can only be set for book chapters.",
    "work_non_chapter_no_page_interval" => "Page interval can only be set for book chapters.",
    "work_oclc_check" => "OCLC number must not be an empty string.",
    "work_page_breakdown_check" => "Page breakdown must not be an empty string.",
    "work_page_count_check" => "A page count must be greater than 0.",
    "work_page_interval_check" => "Page interval must not be an empty string.",
    "work_place_check" => "Place must not be an empty string.",
    "work_reference_check" => "Reference must not be an empty string.",
    "work_relation_ids_check" => "A work must not be related to itself.",
    "work_relation_ordinal_type_uniq" => "A relation with this ordinal number and type already exists.",
    "work_relation_relation_ordinal_check" => "A work relation ordinal number must be greater than 0.",
    "work_relation_relator_related_uniq" => "A relation between these two works already exists.",
    "work_relation_single_book_chapter_parent" => "A book chapter may belong to only one parent work.",
    "work_short_abstract_check" => "Short absract must not be an empty string.",
    "work_table_count_check" => "A table count must be greater than 0.",
    "work_toc_check" => "Table of content must not be an empty string.",
    "work_video_count_check" => "A video count must be greater than 0.",
    "work_withdrawn_date_after_publication_date_check" => "Publication date must be before withdrawn date.",
    "work_featured_video_title_check" => "Featured video title must not be an empty string.",
    "work_featured_video_work_id_key" => "A featured video for this work already exists."
};

impl From<diesel::result::Error> for ThothError {
    fn from(error: diesel::result::Error) -> ThothError {
        use diesel::result::Error;
        match error {
            Error::DatabaseError(kind, info) => {
                if let Some(constraint_name) = info.constraint_name() {
                    if let Some(error) = DATABASE_CONSTRAINT_ERRORS.get(constraint_name) {
                        return ThothError::DatabaseConstraintError(Cow::Borrowed(error));
                    }
                }
                // A delete (or key update) that other rows still reference: Postgres
                // words it "update or delete on table ... violates foreign key constraint".
                if matches!(kind, diesel::result::DatabaseErrorKind::ForeignKeyViolation)
                    && info.message().starts_with("update or delete on table")
                {
                    return ThothError::DatabaseConstraintError(Cow::Borrowed(
                        "This record cannot be deleted because other records still depend on it.",
                    ));
                }
                ThothError::DatabaseError(info.message().to_string())
            }
            Error::NotFound => ThothError::EntityNotFound,
            _ => ThothError::InternalError("".into()),
        }
    }
}

impl From<diesel::r2d2::PoolError> for ThothError {
    fn from(error: diesel::r2d2::PoolError) -> ThothError {
        ThothError::InternalError(error.to_string())
    }
}

impl From<diesel::ConnectionError> for ThothError {
    fn from(error: diesel::ConnectionError) -> ThothError {
        ThothError::InternalError(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use diesel::result::{DatabaseErrorKind, Error};

    struct TestDatabaseError {
        message: &'static str,
        constraint: Option<&'static str>,
    }
    impl diesel::result::DatabaseErrorInformation for TestDatabaseError {
        fn message(&self) -> &str {
            self.message
        }
        fn details(&self) -> Option<&str> {
            None
        }
        fn hint(&self) -> Option<&str> {
            None
        }
        fn table_name(&self) -> Option<&str> {
            None
        }
        fn column_name(&self) -> Option<&str> {
            None
        }
        fn constraint_name(&self) -> Option<&str> {
            self.constraint
        }

        fn statement_position(&self) -> Option<i32> {
            None
        }
    }

    fn error_information(
        message: &'static str,
        constraint: Option<&'static str>,
    ) -> Box<TestDatabaseError> {
        Box::new(TestDatabaseError {
            message,
            constraint,
        })
    }

    #[test]
    fn test_foreign_key_delete_error_is_not_a_raw_database_error() {
        let info = error_information(
            "update or delete on table \"work\" violates foreign key constraint \"some_fkey\" on table \"other\"",
            Some("some_fkey"),
        );
        assert_eq!(
            ThothError::from(Error::DatabaseError(
                DatabaseErrorKind::ForeignKeyViolation,
                info
            )),
            ThothError::DatabaseConstraintError(Cow::Borrowed(
                "This record cannot be deleted because other records still depend on it."
            ))
        )
    }
    #[test]
    fn test_unique_contribution_error() {
        let error_information = error_information(
            "duplicate key value violates unique constraint \"contribution_contribution_ordinal_work_id_uniq\"",
            Some("contribution_contribution_ordinal_work_id_uniq")
        );
        assert_eq!(
            ThothError::from(Error::DatabaseError(
                DatabaseErrorKind::UniqueViolation,
                error_information
            )),
            ThothError::DatabaseConstraintError(Cow::Borrowed(
                "A contribution with this ordinal number already exists."
            ))
        )
    }
    #[test]
    fn test_unique_contribution_error_display() {
        let error_information = error_information(
            "duplicate key value violates unique constraint \"contribution_contribution_ordinal_work_id_uniq\"",
            Some("contribution_contribution_ordinal_work_id_uniq")
        );
        let error = ThothError::from(Error::DatabaseError(
            DatabaseErrorKind::UniqueViolation,
            error_information,
        ));
        assert_eq!(
            format!("{error}"),
            "A contribution with this ordinal number already exists.",
        )
    }

    /// Both institution conflict messages are a contract for operators and
    /// third-party clients (ROR-SYNC-01B, thoth#1023).
    #[test]
    fn institution_conflict_messages_are_pinned() {
        for (constraint, expected) in [
            (
                "institution_ror_uniq_idx",
                "An institution with this ROR ID already exists.",
            ),
            (
                "institution_doi_uniq_idx",
                "An institution with this DOI already exists.",
            ),
        ] {
            let error = ThothError::from(Error::DatabaseError(
                DatabaseErrorKind::UniqueViolation,
                Box::new(TestDatabaseError {
                    message: "duplicate key value violates unique constraint",
                    constraint: Some(constraint),
                }),
            ));
            assert_eq!(
                error,
                ThothError::DatabaseConstraintError(Cow::Borrowed(expected))
            );
            assert_eq!(format!("{error}"), expected);
        }
    }

    #[test]
    fn test_non_constraint_error() {
        let error_information = error_information("Some error happened", None);
        assert_eq!(
            ThothError::from(Error::DatabaseError(
                DatabaseErrorKind::Unknown,
                error_information
            )),
            ThothError::DatabaseError("Some error happened".to_string())
        )
    }

    #[test]
    fn test_non_constraint_error_display() {
        let error_information = error_information("Some error happened", None);
        let error = ThothError::from(Error::DatabaseError(
            DatabaseErrorKind::Unknown,
            error_information,
        ));
        assert_eq!(format!("{error}"), "Database error: Some error happened")
    }

    #[test]
    fn test_not_found_error() {
        assert_eq!(
            ThothError::from(Error::NotFound),
            ThothError::EntityNotFound
        )
    }

    /// Every Metrics source/source-account/audit constraint the `MET-WP1-13`
    /// administration surface can reach maps to a bounded message, exactly as
    /// the `MET-WP1-12` guard below proves for the registry surface.
    #[test]
    fn metrics_source_administration_constraints_map_to_bounded_messages() {
        const REACHABLE: [&str; 16] = [
            "metric_source_code_check",
            "metric_source_code_key",
            "metric_source_default_finalization_delay_days_check",
            "metric_source_default_lookback_days_check",
            "metric_source_driver_key_check",
            "metric_source_account_code_check",
            "metric_source_account_code_key",
            "metric_source_account_expected_publisher_id_fkey",
            "metric_source_account_external_key_check",
            "metric_source_account_platform_id_fkey",
            "metric_source_account_source_id_external_key_key",
            "metric_source_account_source_id_fkey",
            "metric_source_account_succession_check",
            "metric_source_account_window_check",
            "metric_source_registry_history_action_before_state_check",
            "metric_source_registry_history_actor_check",
        ];

        for constraint in REACHABLE {
            let raw = "new row for relation \"metric_source\" violates check constraint; \
                       DETAIL: Failing row contains (driver_key)=(x).; \
                       CONTEXT: SQL statement \"INSERT INTO metric_source\"";
            let error = ThothError::from(Error::DatabaseError(
                DatabaseErrorKind::Unknown,
                error_information(raw, Some(constraint)),
            ));

            let ThothError::DatabaseConstraintError(message) = &error else {
                panic!("`{constraint}` is unmapped, so PostgreSQL text would reach the client: {error:?}");
            };
            for leaked in [
                "INSERT INTO",
                "DETAIL:",
                "CONTEXT:",
                "SQL statement",
                "Failing row",
                constraint,
            ] {
                assert!(
                    !message.contains(leaked),
                    "`{constraint}` message leaks `{leaked}`: {message}"
                );
            }
        }
    }

    /// Every Metrics registry/audit constraint the `MET-WP1-12` administration
    /// surface can reach maps to a bounded message.
    ///
    /// This is the sanitization guard: a name missing from the map falls
    /// through to `ThothError::DatabaseError`, which carries PostgreSQL's own
    /// text, so the assertion below is deliberately about the *variant* as well
    /// as the message.
    #[test]
    fn metrics_registry_constraints_map_to_bounded_messages() {
        const REACHABLE: [&str; 11] = [
            "metric_measure_code_check",
            "metric_measure_code_key",
            "metric_measure_definition_check",
            "metric_measure_display_name_check",
            "metric_platform_code_check",
            "metric_platform_code_key",
            "metric_platform_display_name_check",
            "metric_platform_measure_platform_id_measure_id_key",
            "metric_platform_measure_supported_grains_check",
            "metric_registry_history_action_before_state_check",
            "metric_registry_history_actor_check",
        ];

        for constraint in REACHABLE {
            let raw = "duplicate key value violates unique constraint; \
                       DETAIL: Key (code)=(x) already exists.; \
                       CONTEXT: SQL statement \"INSERT INTO metric_platform\"";
            let error = ThothError::from(Error::DatabaseError(
                DatabaseErrorKind::Unknown,
                error_information(raw, Some(constraint)),
            ));

            let ThothError::DatabaseConstraintError(message) = &error else {
                panic!("`{constraint}` is unmapped, so PostgreSQL text would reach the client: {error:?}");
            };
            for leaked in [
                "INSERT INTO",
                "DETAIL:",
                "CONTEXT:",
                "SQL statement",
                constraint,
            ] {
                assert!(
                    !message.contains(leaked),
                    "`{constraint}` message leaks `{leaked}`: {message}"
                );
            }
        }
    }

    const METRICS_PUBLISHER_FK_MESSAGE: &str = "Metrics data can only refer to an existing publisher, and a publisher that Metrics data refers to cannot be deleted.";
    const METRICS_WORK_OR_PUBLICATION_FK_MESSAGE: &str = "Metrics data can only refer to an existing work or publication, and a work or publication that Metrics data refers to cannot be deleted, directly or by deleting its work, imprint or publisher.";
    const METRICS_INSTITUTION_FK_MESSAGE: &str = "Metrics data can only refer to an existing institution, and an institution that Metrics data refers to cannot be deleted.";

    /// The 23 Metrics foreign keys to a legacy parent (`MET-WP11-B-LEGACY-FK-ERRORS`,
    /// #990), each with the referencing table, the referenced parent table and
    /// the message its parent group must map to.
    const METRICS_LEGACY_PARENT_FKS: [(&str, &str, &str, &str); 23] = [
        (
            "metric_source_account_expected_publisher_id_fkey",
            "metric_source_account",
            "publisher",
            METRICS_PUBLISHER_FK_MESSAGE,
        ),
        (
            "metric_import_publisher_id_fkey",
            "metric_import",
            "publisher",
            METRICS_PUBLISHER_FK_MESSAGE,
        ),
        (
            "metric_publisher_platform_approval_publisher_id_fkey",
            "metric_publisher_platform_approval",
            "publisher",
            METRICS_PUBLISHER_FK_MESSAGE,
        ),
        (
            "metric_coverage_run_publisher_id_fkey",
            "metric_coverage_run",
            "publisher",
            METRICS_PUBLISHER_FK_MESSAGE,
        ),
        (
            "metric_record_work_id_fkey",
            "metric_record",
            "work",
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_day_work_id_fkey",
            "metric_rollup_work_day",
            "work",
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_month_work_id_fkey",
            "metric_rollup_work_month",
            "work",
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_country_month_work_id_fkey",
            "metric_rollup_work_country_month",
            "work",
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_institution_month_work_id_fkey",
            "metric_rollup_work_institution_month",
            "work",
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_month_ambiguity_work_id_fkey",
            "metric_rollup_work_month_ambiguity",
            "work",
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_country_year_work_id_fkey",
            "metric_rollup_work_country_year",
            "work",
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_institution_year_work_id_fkey",
            "metric_rollup_work_institution_year",
            "work",
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
        ),
        (
            "metric_record_publication_id_fkey",
            "metric_record",
            "publication",
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_day_publication_id_fkey",
            "metric_rollup_work_day",
            "publication",
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_month_publication_id_fkey",
            "metric_rollup_work_month",
            "publication",
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_country_month_publication_id_fkey",
            "metric_rollup_work_country_month",
            "publication",
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_institution_month_publication_id_fkey",
            "metric_rollup_work_institution_month",
            "publication",
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_country_year_publication_id_fkey",
            "metric_rollup_work_country_year",
            "publication",
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_institution_year_publication_id_fkey",
            "metric_rollup_work_institution_year",
            "publication",
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
        ),
        (
            "metric_record_institution_id_fkey",
            "metric_record",
            "institution",
            METRICS_INSTITUTION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_day_institution_id_fkey",
            "metric_rollup_work_day",
            "institution",
            METRICS_INSTITUTION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_institution_month_institution_id_fkey",
            "metric_rollup_work_institution_month",
            "institution",
            METRICS_INSTITUTION_FK_MESSAGE,
        ),
        (
            "metric_rollup_work_institution_year_institution_id_fkey",
            "metric_rollup_work_institution_year",
            "institution",
            METRICS_INSTITUTION_FK_MESSAGE,
        ),
    ];

    /// Every Metrics foreign key to a legacy parent maps to its parent group's
    /// static message in both PostgreSQL contexts: a Metrics row written with a
    /// missing parent, and a referenced parent being deleted (directly or
    /// through the legacy cascade chain).
    #[test]
    fn metrics_legacy_parent_foreign_keys_map_to_group_messages_in_both_contexts() {
        let mut per_parent = std::collections::HashMap::new();
        for (constraint, child, parent, expected) in METRICS_LEGACY_PARENT_FKS {
            *per_parent.entry(parent).or_insert(0) += 1;
            let child_write = format!(
                "insert or update on table \"{child}\" violates foreign key constraint \"{constraint}\""
            );
            let parent_delete = format!(
                "update or delete on table \"{parent}\" violates foreign key constraint \"{constraint}\" on table \"{child}\""
            );
            for raw in [child_write, parent_delete] {
                let raw: &'static str = Box::leak(raw.into_boxed_str());
                let error = ThothError::from(Error::DatabaseError(
                    DatabaseErrorKind::ForeignKeyViolation,
                    error_information(raw, Some(constraint)),
                ));
                assert_eq!(
                    error,
                    ThothError::DatabaseConstraintError(Cow::Borrowed(expected)),
                    "`{constraint}` must map to its parent group's message for: {raw}"
                );
                assert_eq!(format!("{error}"), expected);
            }
        }
        assert_eq!(per_parent.get("publisher"), Some(&4));
        assert_eq!(per_parent.get("work"), Some(&8));
        assert_eq!(per_parent.get("publication"), Some(&7));
        assert_eq!(per_parent.get("institution"), Some(&4));
    }

    /// The three Metrics legacy-parent messages carry no identifier, table,
    /// column, constraint or SQL text.
    #[test]
    fn metrics_legacy_parent_messages_leak_no_database_detail() {
        for message in [
            METRICS_PUBLISHER_FK_MESSAGE,
            METRICS_WORK_OR_PUBLICATION_FK_MESSAGE,
            METRICS_INSTITUTION_FK_MESSAGE,
        ] {
            assert!(!message.contains('_'), "message contains `_`: {message}");
            for leaked in [
                "metric_",
                "violates",
                "foreign key",
                "constraint",
                "DETAIL",
                "table",
            ] {
                assert!(
                    !message.to_lowercase().contains(&leaked.to_lowercase()),
                    "message leaks `{leaked}`: {message}"
                );
            }
            for (constraint, ..) in METRICS_LEGACY_PARENT_FKS {
                assert!(!message.contains(constraint));
            }
            // No UUID-shaped text: no run of 8 hex digits followed by `-`.
            let bytes = message.as_bytes();
            for window in bytes.windows(9) {
                let looks_like_uuid =
                    window[..8].iter().all(u8::is_ascii_hexdigit) && window[8] == b'-';
                assert!(
                    !looks_like_uuid,
                    "message contains UUID-shaped text: {message}"
                );
            }
        }
    }

    #[test]
    fn test_constraint_error_consistency() {
        fn is_snake_case_character(c: u8) -> bool {
            c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_'
        }

        for (constraint, error) in DATABASE_CONSTRAINT_ERRORS.entries() {
            // check that the constraint name is in snake_case
            for character in constraint.as_bytes().iter() {
                assert!(is_snake_case_character(*character));
            }
            // All error messages must start with a capital letter
            assert!(error.chars().next().unwrap().is_uppercase());
            // All error messages must end with a full stop
            assert_eq!(error.chars().last().unwrap(), '.')
        }
    }
}
