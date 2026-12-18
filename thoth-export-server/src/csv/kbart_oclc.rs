use csv::Writer;
use serde::Serialize;
use std::convert::TryFrom;
use std::io::Write;
use thoth_client::{ContributionType, PublicationType, Work, WorkType};
use thoth_errors::{ThothError, ThothResult};

use super::{CsvRow, CsvSpecification};

#[derive(Copy, Clone)]
pub(crate) struct KbartOclc;

const KBART_ERROR: &str = "kbart::oclc";

#[derive(Debug, Serialize)]
struct KbartOclcRow {
    publication_title: String,
    print_identifier: Option<String>,
    online_identifier: Option<String>,
    date_first_issue_online: Option<i64>,
    num_first_vol_online: Option<i64>,
    num_first_issue_online: Option<i64>,
    date_last_issue_online: Option<i64>,
    num_last_vol_online: Option<i64>,
    num_last_issue_online: Option<i64>,
    title_url: String,
    first_author: Option<String>,
    title_id: String,
    embargo_info: Option<String>,
    coverage_depth: String,
    notes: Option<String>,
    publisher_name: Option<String>,
    publication_type: String,
    date_monograph_published_print: Option<i64>,
    date_monograph_published_online: i64,
    monograph_volume: Option<i64>,
    monograph_edition: Option<i64>,
    first_editor: Option<String>,
    parent_publication_title_id: Option<String>,
    preceding_publication_title_id: Option<String>,
    access_type: String,
    oclc_number: Option<String>,
}

impl CsvSpecification for KbartOclc {
    fn handle_event<W: Write>(w: &mut Writer<W>, works: &[Work]) -> ThothResult<()> {
        match works {
            [] => Err(ThothError::IncompleteMetadataRecord(
                KBART_ERROR.to_string(),
                "Not enough data".to_string(),
            )),
            [work] => CsvRow::<KbartOclc>::csv_row(work, w),
            _ => {
                for work in works.iter() {
                    // Do not include Chapters in full publisher metadata record
                    // (assumes that a publisher will always have more than one work)
                    if work.work_type != WorkType::BOOK_CHAPTER {
                        CsvRow::<KbartOclc>::csv_row(work, w).ok();
                    }
                }
                Ok(())
            }
        }
    }
}

impl CsvRow<KbartOclc> for Work {
    fn csv_row<W: Write>(&self, w: &mut Writer<W>) -> ThothResult<()> {
        w.serialize(KbartOclcRow::try_from(self.clone())?)
            .map_err(|e| e.into())
    }
}

impl TryFrom<Work> for KbartOclcRow {
    type Error = ThothError;

    fn try_from(work: Work) -> ThothResult<Self> {
        // title_url is mandatory in KBART but optional in Thoth
        let landing_page = work.landing_page.ok_or_else(|| {
            ThothError::IncompleteMetadataRecord(
                KBART_ERROR.to_string(),
                "Missing Landing Page".to_string(),
            )
        })?;
        // Don't output works with no publication date (mandatory in KBART)
        let publication_date = work.publication_date.ok_or_else(|| {
            ThothError::IncompleteMetadataRecord(
                KBART_ERROR.to_string(),
                "Missing Publication Date".to_string(),
            )
        })?;
        // Don't output works with no license
        work.license.ok_or_else(|| {
            ThothError::IncompleteMetadataRecord(
                KBART_ERROR.to_string(),
                "Missing License".to_string(),
            )
        })?;

        let mut print_identifier = None;
        let mut online_identifier = None;
        let mut print_edition_exists = false;
        for publication in work.publications {
            if publication.publication_type == PublicationType::PDF && publication.isbn.is_some() {
                online_identifier = publication.isbn.as_ref().map(|i| i.to_string());
            }
            if publication.publication_type == PublicationType::PAPERBACK {
                print_edition_exists = true;
                if publication.isbn.is_some() {
                    print_identifier = publication.isbn.as_ref().map(|i| i.to_string());
                }
            }
            if publication.publication_type == PublicationType::HARDBACK {
                print_edition_exists = true;
            }
        }
        let mut first_author = None;
        let mut first_editor = None;
        let mut contributions = work.contributions;
        // The first author/editor will usually be the contributor with contribution_ordinal 1,
        // but this is not guaranteed, so we select the highest-ranked contributor of the
        // appropriate contribution type who is listed as a "main" contributor.
        // WorkQuery should already have retrieved these sorted by ordinal, but sort again for safety
        contributions.sort_by_key(|a| a.contribution_ordinal);
        for contribution in contributions {
            if contribution.main_contribution {
                if work.work_type == WorkType::EDITED_BOOK {
                    if contribution.contribution_type == ContributionType::EDITOR {
                        first_editor = Some(contribution.last_name);
                        break;
                    }
                } else if contribution.contribution_type == ContributionType::AUTHOR {
                    first_author = Some(contribution.last_name);
                    break;
                }
            }
        }
        let date_monograph_published_online = chrono::Datelike::year(&publication_date).into();
        let date_monograph_published_print = match print_edition_exists {
            true => Some(date_monograph_published_online),
            false => None,
        };
        Ok(KbartOclcRow {
            publication_title: work.titles[0].full_title.clone(),
            print_identifier,
            online_identifier,
            date_first_issue_online: None,
            num_first_vol_online: None,
            num_first_issue_online: None,
            date_last_issue_online: None,
            num_last_vol_online: None,
            num_last_issue_online: None,
            title_url: landing_page,
            first_author,
            title_id: work
                .doi
                .map(|d| d.to_string())
                .unwrap_or_else(|| work.work_id.to_string()),
            embargo_info: None,
            coverage_depth: "fulltext".to_string(),
            notes: None,
            publisher_name: Some(work.imprint.publisher.publisher_name),
            publication_type: match work.work_type {
                WorkType::BOOK_SET => "Serial".to_string(),
                _ => "Monograph".to_string(),
            },
            date_monograph_published_print,
            date_monograph_published_online,
            // Note that it is possible for a work to belong to more than one series.
            // Only one series can be listed in KBART, so we select the first one found (if any).
            monograph_volume: work
                .issues
                .first()
                .and_then(|i| i.issue_number.as_ref())
                .copied(),
            monograph_edition: work.edition,
            first_editor,
            // This should match the series' `title_id` if also provided in the KBART.
            parent_publication_title_id: work
                .issues
                .first()
                .and_then(|i| i.series.issn_digital.as_ref().map(|s| s.to_string())),
            preceding_publication_title_id: None,
            access_type: "F".to_string(),
            // OCLC recommends including the OCLC Control Number when available.
            // Emit the stored value exactly, with no prefixing, stripping or parsing.
            oclc_number: work.oclc,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::DELIMITER_TAB;
    use csv::QuoteStyle;
    use std::fmt;
    use std::str::FromStr;
    use thoth_api::model::Doi;
    use thoth_api::model::Isbn;
    use thoth_api::model::Orcid;
    use thoth_client::{
        ContributionType, PublicationType, WorkContributions, WorkContributionsContributor,
        WorkImprint, WorkImprintPublisher, WorkIssues, WorkIssuesSeries, WorkPublications,
        WorkStatus, WorkType,
    };
    use uuid::Uuid;

    struct TestResult {
        headers: String,
        title: String,
        print_identifier: String,
        online_identifier: String,
        title_url: String,
        first_author: String,
        title_id: String,
        publisher_name: String,
        publication_type: String,
        date_monograph_published_print: String,
        date_monograph_published_online: String,
        monograph_volume: String,
        monograph_edition: String,
        first_editor: String,
        parent_publication_title_id: String,
        oclc_number: String,
    }

    impl fmt::Display for TestResult {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            writeln!(f,
                "{}{}\t{}\t{}\t\t\t\t\t\t\t{}\t{}\t{}\t\tfulltext\t\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t\tF\t{}",
                self.headers,
                self.title,
                self.print_identifier,
                self.online_identifier,
                self.title_url,
                self.first_author,
                self.title_id,
                self.publisher_name,
                self.publication_type,
                self.date_monograph_published_print,
                self.date_monograph_published_online,
                self.monograph_volume,
                self.monograph_edition,
                self.first_editor,
                self.parent_publication_title_id,
                self.oclc_number,
            )
        }
    }

    #[test]
    fn test_kbart_oclc() {
        let mut test_work: Work = Work {
            work_id: Uuid::from_str("00000000-0000-0000-AAAA-000000000001").unwrap(),
            updated_at_with_relations: thoth_api::model::Timestamp::parse_from_rfc3339(
                "2024-01-01T00:00:00Z",
            )
            .unwrap(),
            work_status: WorkStatus::ACTIVE,
            // We must manually set full_title within this test framework, but
            // Thoth UI compiles it automatically from title + (optional) subtitle
            titles: vec![thoth_client::WorkTitles {
                title_id: Uuid::from_str("00000000-0000-0000-CCCC-000000000001").unwrap(),
                locale_code: thoth_client::LocaleCode::EN,
                full_title: "Book Title: Book Subtitle".to_string(),
                title: "Book Title".to_string(),
                subtitle: Some("Book Subtitle".to_string()),
                canonical: true,
            }],
            abstracts: vec![
                thoth_client::WorkAbstracts {
                    abstract_id: Uuid::from_str("00000000-0000-0000-AAAA-000000000001").unwrap(),
                    work_id: Uuid::from_str("00000000-0000-0000-AAAA-000000000001").unwrap(),
                    content: "Lorem ipsum dolor sit amet".to_string(),
                    locale_code: thoth_client::LocaleCode::EN,
                    abstract_type: thoth_client::AbstractType::SHORT,
                    canonical: true,
                },
                thoth_client::WorkAbstracts {
                    abstract_id: Uuid::from_str("00000000-0000-0000-AAAA-000000000002").unwrap(),
                    work_id: Uuid::from_str("00000000-0000-0000-AAAA-000000000001").unwrap(),
                    content: "Lorem ipsum dolor sit amet, consectetur adipiscing elit".to_string(),
                    locale_code: thoth_client::LocaleCode::EN,
                    abstract_type: thoth_client::AbstractType::LONG,
                    canonical: true,
                },
            ],
            work_type: WorkType::MONOGRAPH,
            reference: None,
            edition: Some(1),
            doi: Some(Doi::from_str("https://doi.org/10.00001/BOOK.0001").unwrap()),
            publication_date: chrono::NaiveDate::from_ymd_opt(1999, 12, 31),
            withdrawn_date: None,
            license: Some("http://creativecommons.org/licenses/by/4.0/".to_string()),
            copyright_holder: Some("Author 1; Author 2".to_string()),
            general_note: None,
            bibliography_note: None,
            place: Some("León, Spain".to_string()),
            page_count: Some(334),
            page_breakdown: Some("x+334".to_string()),
            first_page: None,
            last_page: None,
            page_interval: None,
            image_count: Some(15),
            table_count: None,
            audio_count: None,
            video_count: None,
            landing_page: Some("https://www.book.com".to_string()),
            toc: None,
            lccn: None,
            oclc: Some("123456789".to_string()),
            cover_url: Some("https://www.book.com/cover".to_string()),
            cover_caption: None,
            imprint: WorkImprint {
                imprint_name: "OA Editions Imprint".to_string(),
                imprint_url: None,
                crossmark_doi: None,
                default_currency: None,
                default_place: None,
                default_locale: None,
                publisher: WorkImprintPublisher {
                    publisher_name: "OA Editions".to_string(),
                    publisher_shortname: Some("OAE".to_string()),
                    publisher_url: None,
                    accessibility_statement: None,
                    contacts: vec![],
                },
            },
            issues: vec![
                WorkIssues {
                    issue_ordinal: 21,
                    issue_number: Some(20),
                    series: WorkIssuesSeries {
                        series_id: Uuid::parse_str("00000000-0000-0000-BBBB-000000000002").unwrap(),
                        series_type: thoth_client::SeriesType::BOOK_SERIES,
                        series_name: "Name of series".to_string(),
                        issn_print: Some("1234-5678".to_string()),
                        issn_digital: Some("8765-4321".to_string()),
                        series_url: None,
                        series_description: None,
                        series_cfp_url: None,
                    },
                },
                WorkIssues {
                    issue_ordinal: 51,
                    issue_number: Some(50),
                    series: WorkIssuesSeries {
                        series_id: Uuid::parse_str("00000000-0000-0000-BBBB-000000000002").unwrap(),
                        series_type: thoth_client::SeriesType::BOOK_SERIES,
                        series_name: "Name of second series".to_string(),
                        issn_print: Some("1111-2222".to_string()),
                        issn_digital: Some("3333-4444".to_string()),
                        series_url: None,
                        series_description: None,
                        series_cfp_url: None,
                    },
                },
            ],
            contributions: vec![
                WorkContributions {
                    contribution_type: ContributionType::AUTHOR,
                    first_name: Some("Author".to_string()),
                    last_name: "First".to_string(),
                    full_name: "Author First".to_string(),
                    main_contribution: true,
                    biographies: vec![],
                    contribution_ordinal: 1,
                    contributor: WorkContributionsContributor {
                        orcid: Some(
                            Orcid::from_str("https://orcid.org/0000-0002-0000-0001").unwrap(),
                        ),
                        website: None,
                    },
                    affiliations: vec![],
                },
                WorkContributions {
                    contribution_type: ContributionType::AUTHOR,
                    first_name: Some("Author".to_string()),
                    last_name: "Second".to_string(),
                    full_name: "Author Second".to_string(),
                    main_contribution: true,
                    biographies: vec![],
                    contribution_ordinal: 2,
                    contributor: WorkContributionsContributor {
                        orcid: None,
                        website: None,
                    },
                    affiliations: vec![],
                },
                WorkContributions {
                    contribution_type: ContributionType::EDITOR,
                    first_name: Some("Editor".to_string()),
                    last_name: "FirstEd".to_string(),
                    full_name: "Editor FirstEd".to_string(),
                    main_contribution: true,
                    biographies: vec![],
                    contribution_ordinal: 3,
                    contributor: WorkContributionsContributor {
                        orcid: None,
                        website: None,
                    },
                    affiliations: vec![],
                },
            ],
            languages: vec![],
            publications: vec![
                WorkPublications {
                    publication_id: Uuid::from_str("00000000-0000-0000-DDDD-000000000004").unwrap(),
                    publication_type: PublicationType::PDF,
                    isbn: Some(Isbn::from_str("978-1-56619-909-4").unwrap()),
                    width_mm: None,
                    width_cm: None,
                    width_in: None,
                    height_mm: None,
                    height_cm: None,
                    height_in: None,
                    depth_mm: None,
                    depth_cm: None,
                    depth_in: None,
                    weight_g: None,
                    weight_oz: None,
                    accessibility_standard: None,
                    accessibility_additional_standard: None,
                    accessibility_exception: None,
                    accessibility_report_url: None,
                    prices: vec![],
                    locations: vec![],
                },
                WorkPublications {
                    publication_id: Uuid::from_str("00000000-0000-0000-CCCC-000000000003").unwrap(),
                    publication_type: PublicationType::HARDBACK,
                    isbn: Some(Isbn::from_str("978-1-4028-9462-6").unwrap()),
                    width_mm: None,
                    width_cm: None,
                    width_in: None,
                    height_mm: None,
                    height_cm: None,
                    height_in: None,
                    depth_mm: None,
                    depth_cm: None,
                    depth_in: None,
                    weight_g: None,
                    weight_oz: None,
                    accessibility_standard: None,
                    accessibility_additional_standard: None,
                    accessibility_exception: None,
                    accessibility_report_url: None,
                    prices: vec![],
                    locations: vec![],
                },
                WorkPublications {
                    publication_id: Uuid::from_str("00000000-0000-0000-BBBB-000000000002").unwrap(),
                    publication_type: PublicationType::PAPERBACK,
                    isbn: Some(Isbn::from_str("978-3-16-148410-0").unwrap()),
                    width_mm: None,
                    width_cm: None,
                    width_in: None,
                    height_mm: None,
                    height_cm: None,
                    height_in: None,
                    depth_mm: None,
                    depth_cm: None,
                    depth_in: None,
                    weight_g: None,
                    weight_oz: None,
                    accessibility_standard: None,
                    accessibility_additional_standard: None,
                    accessibility_exception: None,
                    accessibility_report_url: None,
                    prices: vec![],
                    locations: vec![],
                },
                WorkPublications {
                    publication_id: Uuid::from_str("00000000-0000-0000-EEEE-000000000005").unwrap(),
                    publication_type: PublicationType::HTML,
                    isbn: None,
                    width_mm: None,
                    width_cm: None,
                    width_in: None,
                    height_mm: None,
                    height_cm: None,
                    height_in: None,
                    depth_mm: None,
                    depth_cm: None,
                    depth_in: None,
                    weight_g: None,
                    weight_oz: None,
                    accessibility_standard: None,
                    accessibility_additional_standard: None,
                    accessibility_exception: None,
                    accessibility_report_url: None,
                    prices: vec![],
                    locations: vec![],
                },
                WorkPublications {
                    publication_id: Uuid::from_str("00000000-0000-0000-FFFF-000000000006").unwrap(),
                    publication_type: PublicationType::XML,
                    isbn: Some(Isbn::from_str("978-92-95055-02-5").unwrap()),
                    width_mm: None,
                    width_cm: None,
                    width_in: None,
                    height_mm: None,
                    height_cm: None,
                    height_in: None,
                    depth_mm: None,
                    depth_cm: None,
                    depth_in: None,
                    weight_g: None,
                    weight_oz: None,
                    accessibility_standard: None,
                    accessibility_additional_standard: None,
                    accessibility_exception: None,
                    accessibility_report_url: None,
                    prices: vec![],
                    locations: vec![],
                },
            ],
            subjects: vec![],
            fundings: vec![],
            relations: vec![],
            references: vec![],
        };
        let mut test_result = TestResult {
            headers: "publication_title\tprint_identifier\tonline_identifier\tdate_first_issue_online\tnum_first_vol_online\tnum_first_issue_online\tdate_last_issue_online\tnum_last_vol_online\tnum_last_issue_online\ttitle_url\tfirst_author\ttitle_id\tembargo_info\tcoverage_depth\tnotes\tpublisher_name\tpublication_type\tdate_monograph_published_print\tdate_monograph_published_online\tmonograph_volume\tmonograph_edition\tfirst_editor\tparent_publication_title_id\tpreceding_publication_title_id\taccess_type\toclc_number\n".to_string(),
            title: "Book Title: Book Subtitle".to_string(),
            print_identifier: "978-3-16-148410-0".to_string(),
            online_identifier: "978-1-56619-909-4".to_string(),
            title_url: "https://www.book.com".to_string(),
            first_author: "First".to_string(),
            title_id: "10.00001/BOOK.0001".to_string(),
            publisher_name: "OA Editions".to_string(),
            publication_type: "Monograph".to_string(),
            date_monograph_published_print: "1999".to_string(),
            date_monograph_published_online: "1999".to_string(),
            monograph_volume: "20".to_string(),
            monograph_edition: "1".to_string(),
            first_editor: "".to_string(),
            parent_publication_title_id: "8765-4321".to_string(),
            oclc_number: "123456789".to_string(),
        };
        let to_test =
            KbartOclc.generate(&[test_work.clone()], QuoteStyle::Necessary, DELIMITER_TAB);
        // OCLC number present: row ends with `\tF\t123456789\n`
        assert_eq!(to_test, Ok(test_result.to_string()));
        assert!(to_test
            .as_ref()
            .unwrap()
            .contains("\taccess_type\toclc_number\n"));
        assert!(to_test.as_ref().unwrap().ends_with("\tF\t123456789\n"));

        // Remove OCLC number: oclc_number column remains but the final cell is empty,
        // and the work is still exported. Row ends with `\tF\t\n`.
        test_work.oclc = None;
        test_result.oclc_number = "".to_string();
        let to_test =
            KbartOclc.generate(&[test_work.clone()], QuoteStyle::Necessary, DELIMITER_TAB);
        assert_eq!(to_test, Ok(test_result.to_string()));
        assert!(to_test
            .as_ref()
            .unwrap()
            .contains("\taccess_type\toclc_number\n"));
        assert!(to_test.as_ref().unwrap().ends_with("\tF\t\n"));

        // Remove DOI: title_id falls back to work_id
        test_work.doi = None;
        test_result.title_id = "00000000-0000-0000-aaaa-000000000001".to_string();
        // Remove paperback publication: date_monograph_published_print (for hardback)
        // still appears, but no print_identifier (paperback ISBN) is present
        test_work.publications.remove(2);
        test_result.print_identifier = "".to_string();
        // Make first-numbered author a non-main contributor:
        // second-numbered author appears as first_author instead
        test_work.contributions[0].main_contribution = false;
        test_result.first_author = "Second".to_string();
        // Make work a book set: publication_type becomes Serial
        test_work.work_type = WorkType::BOOK_SET;
        test_result.publication_type = "Serial".to_string();
        let to_test =
            KbartOclc.generate(&[test_work.clone()], QuoteStyle::Necessary, DELIMITER_TAB);
        assert_eq!(to_test, Ok(test_result.to_string()));

        // Remove hardback publication: no date_monograph_published_print
        test_work.publications.remove(1);
        test_result.date_monograph_published_print = "".to_string();
        // Remove PDF publication's ISBN: no online_identifier
        test_work.publications[0].isbn = None;
        test_result.online_identifier = "".to_string();
        // Make work an edited book: first_author becomes empty,
        // first_editor lists first-numbered editor,
        // publication_type reverts to Monograph
        test_work.work_type = WorkType::EDITED_BOOK;
        test_result.first_author = "".to_string();
        test_result.first_editor = "FirstEd".to_string();
        test_result.publication_type = "Monograph".to_string();
        let to_test =
            KbartOclc.generate(&[test_work.clone()], QuoteStyle::Necessary, DELIMITER_TAB);
        assert_eq!(to_test, Ok(test_result.to_string()));

        // Remove landing page: KBART fails to generate
        test_work.landing_page = None;
        let to_test =
            KbartOclc.generate(&[test_work.clone()], QuoteStyle::Necessary, DELIMITER_TAB);
        assert_eq!(
            to_test,
            Err(ThothError::IncompleteMetadataRecord(
                KBART_ERROR.to_string(),
                "Missing Landing Page".to_string(),
            ))
        );

        // Reinstate landing page but remove publication date: ditto
        test_work.landing_page = Some("https://www.book.com".to_string());
        test_work.publication_date = None;
        let to_test =
            KbartOclc.generate(&[test_work.clone()], QuoteStyle::Necessary, DELIMITER_TAB);
        assert_eq!(
            to_test,
            Err(ThothError::IncompleteMetadataRecord(
                KBART_ERROR.to_string(),
                "Missing Publication Date".to_string(),
            ))
        );

        // Reinstate publication date but remove license: ditto
        test_work.publication_date = chrono::NaiveDate::from_ymd_opt(1999, 12, 31);
        test_work.license = None;
        let to_test =
            KbartOclc.generate(&[test_work.clone()], QuoteStyle::Necessary, DELIMITER_TAB);
        assert_eq!(
            to_test,
            Err(ThothError::IncompleteMetadataRecord(
                KBART_ERROR.to_string(),
                "Missing License".to_string(),
            ))
        );
    }
}
