//! `WIDGET-CITATIONS-01` evidence for the public citations read
//! (`metricWidgetCitations`, ADR-0021, thoth#1158).
//!
//! The fixture is the citation write-path fixture: one OBP-like publisher
//! with six DOI works, a cancelled work and one foreign publisher's work. The
//! publisher is given the `SPHINX` package so it holds `METRICS_WIDGET`.

use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use chrono::NaiveDate;
use serde_json::{json, Value as JsonValue};

use super::*;
use crate::graphql::{create_schema, Context, GraphQLRequest};
use crate::model::metric_citation::write_tests::{exec, setup, Fixture};
use crate::model::tests::db::{test_context_anonymous, TestDbGuard};
use crate::model::Uuid;

const BOOK: &str = "10.5555/obp.1";

fn doi(value: &str) -> Doi {
    Doi::from_str(value).expect("a valid DOI")
}

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn entitled() -> (TestDbGuard, Fixture) {
    let (guard, f) = setup();
    set_package(&f, f.publisher_id, "SPHINX");
    (guard, f)
}

fn set_package(f: &Fixture, publisher: Uuid, package: &str) {
    exec(
        &f.pool,
        &format!(
            "UPDATE publisher SET subscription_package = '{package}' \
             WHERE publisher_id = '{publisher}'"
        ),
    );
}

fn input(value: &str) -> MetricWidgetCitationsInput {
    MetricWidgetCitationsInput {
        doi: doi(value),
        chapter_dois: None,
        first: None,
        after: None,
    }
}

fn with_chapters(value: &str, chapters: &[&str]) -> MetricWidgetCitationsInput {
    MetricWidgetCitationsInput {
        chapter_dois: Some(chapters.iter().map(|c| doi(c)).collect()),
        ..input(value)
    }
}

fn read(
    f: &Fixture,
    input: &MetricWidgetCitationsInput,
) -> Result<MetricWidgetCitations, MetricWidgetError> {
    metric_widget_citations(
        &f.pool,
        MetricWidgetSwitch::On,
        MetricWidgetCitationsSwitch::On,
        &AtomicUsize::new(0),
        input,
    )
}

/// One child work of `parent`, in the parent's imprint, with its DOI.
fn add_child(f: &Fixture, parent: Uuid, child_doi: &str, ordinal: usize) -> Uuid {
    let child = Uuid::new_v4();
    exec(
        &f.pool,
        &format!(
            "INSERT INTO work (work_id, work_type, work_status, imprint_id, doi) \
             SELECT '{child}', 'book-chapter', 'forthcoming', imprint_id, '{child_doi}' \
             FROM work WHERE work_id = '{parent}'"
        ),
    );
    exec(
        &f.pool,
        &format!(
            "INSERT INTO work_relation (relator_work_id, related_work_id, relation_type, \
                                       relation_ordinal) \
             VALUES ('{parent}', '{child}', 'has-child', {ordinal}), \
                    ('{child}', '{parent}', 'is-child-of', 1)"
        ),
    );
    child
}

fn link(
    f: &Fixture,
    work: Uuid,
    id: &str,
    year: Option<i32>,
    published: Option<NaiveDate>,
    extra: (&str, &str),
) -> Uuid {
    let link_id = Uuid::new_v4();
    exec(
        &f.pool,
        &format!(
            "INSERT INTO metric_citation_work_state \
               (cited_work_id, source_id, match_status, last_matched_at, external_work_id, \
                last_attempted_at, last_refreshed_at, unconfirmed) \
             VALUES ('{work}', '{}', 'MATCHED', now(), 'W1', now(), now(), FALSE) \
             ON CONFLICT DO NOTHING",
            f.source_id
        ),
    );
    let sort = published
        .or_else(|| year.map(|y| date(y, 1, 1)))
        .unwrap_or_else(|| date(1, 1, 1));
    let (extra_cols, extra_vals) = extra;
    exec(
        &f.pool,
        &format!(
            "INSERT INTO metric_citation_link \
               (link_id, cited_work_id, source_id, citing_external_id, citing_title, \
                citing_publication_year, citing_publication_date, citing_sort_date, status\
                {extra_cols}) \
             VALUES ('{link_id}', '{work}', '{}', '{id}', 'Title {id}', {}, {}, '{sort}', \
                     'ACTIVE'{extra_vals})",
            f.source_id,
            year.map_or("NULL".to_string(), |y| y.to_string()),
            published.map_or("NULL".to_string(), |d| format!("'{d}'")),
        ),
    );
    link_id
}

fn plain(f: &Fixture, work: Uuid, id: &str, year: i32) -> Uuid {
    link(f, work, id, Some(year), Some(date(year, 6, 1)), ("", ""))
}

fn ids(page: &MetricWidgetCitations) -> Vec<String> {
    page.links
        .iter()
        .map(|l| l.citing_title.clone().unwrap_or_default())
        .collect()
}

// ==========================================================================
// Switches, input, claims
// ==========================================================================

#[test]
fn the_switch_parses_exactly_off_and_on() {
    assert_eq!(
        "OFF".parse::<MetricWidgetCitationsSwitch>(),
        Ok(MetricWidgetCitationsSwitch::Off)
    );
    assert_eq!(
        "ON".parse::<MetricWidgetCitationsSwitch>(),
        Ok(MetricWidgetCitationsSwitch::On)
    );
    for bad in ["", "on", "Off", "TRUE", " ON", "ON "] {
        assert!(
            bad.parse::<MetricWidgetCitationsSwitch>().is_err(),
            "{bad:?}"
        );
    }
    assert_eq!(
        MetricWidgetCitationsSwitch::default(),
        MetricWidgetCitationsSwitch::Off
    );
}

#[test]
fn either_switch_off_refuses_uniformly_and_consumes_no_claim() {
    let (_guard, f) = entitled();
    for (widget, citations) in [
        (MetricWidgetSwitch::Off, MetricWidgetCitationsSwitch::On),
        (MetricWidgetSwitch::On, MetricWidgetCitationsSwitch::Off),
        (MetricWidgetSwitch::Off, MetricWidgetCitationsSwitch::Off),
    ] {
        let claims = AtomicUsize::new(0);
        let result = metric_widget_citations(&f.pool, widget, citations, &claims, &input(BOOK));
        assert_eq!(result, Err(MetricWidgetError::Unavailable));
        assert_eq!(claims.load(Ordering::SeqCst), 0, "no claim is consumed");
    }
}

#[test]
fn a_second_widget_family_field_in_one_request_is_refused_in_either_order() {
    let (_guard, f) = entitled();
    let claims = AtomicUsize::new(0);
    metric_widget_citations(
        &f.pool,
        MetricWidgetSwitch::On,
        MetricWidgetCitationsSwitch::On,
        &claims,
        &input(BOOK),
    )
    .expect("the first field is served");
    let second = metric_widget_citations(
        &f.pool,
        MetricWidgetSwitch::On,
        MetricWidgetCitationsSwitch::On,
        &claims,
        &input(BOOK),
    );
    assert_eq!(
        second,
        Err(MetricWidgetError::QueryLimitExceeded(ONE_SELECTION_MESSAGE))
    );
    // A claim already taken (as by `metricWidget`) refuses this read.
    let taken = AtomicUsize::new(1);
    let result = metric_widget_citations(
        &f.pool,
        MetricWidgetSwitch::On,
        MetricWidgetCitationsSwitch::On,
        &taken,
        &input(BOOK),
    );
    assert_eq!(
        result,
        Err(MetricWidgetError::QueryLimitExceeded(ONE_SELECTION_MESSAGE))
    );
}

#[test]
fn input_failures_are_refused_before_any_slot_or_statement() {
    let (_guard, f) = entitled();
    let mut bad_size = input(BOOK);
    bad_size.first = Some(0);
    assert_eq!(
        read(&f, &bad_size),
        Err(MetricWidgetError::QueryLimitExceeded(BAD_PAGE_SIZE_MESSAGE))
    );
    bad_size.first = Some(51);
    assert!(read(&f, &bad_size).is_err());
    let mut bad_cursor = input(BOOK);
    bad_cursor.after = Some(String::new());
    assert!(read(&f, &bad_cursor).is_err());
    bad_cursor.after = Some("x".repeat(METRIC_WIDGET_CITATIONS_MAX_CURSOR + 1));
    assert!(read(&f, &bad_cursor).is_err());
    let repeated = with_chapters(BOOK, &["10.5555/c.1", "10.5555/C.1"]);
    assert_eq!(
        read(&f, &repeated),
        Err(MetricWidgetError::QueryInvalid(
            DUPLICATE_CHAPTER_DOI_MESSAGE
        ))
    );
    let many: Vec<String> = (0..=METRIC_WIDGET_MAX_CHAPTER_DOIS)
        .map(|n| format!("10.5555/many.{n}"))
        .collect();
    let refs: Vec<&str> = many.iter().map(String::as_str).collect();
    assert_eq!(
        read(&f, &with_chapters(BOOK, &refs)),
        Err(MetricWidgetError::QueryLimitExceeded(
            TOO_MANY_CHAPTER_DOIS_MESSAGE
        ))
    );
    assert_eq!(SLOTS_IN_USE.load(Ordering::SeqCst), 0);
}

#[test]
fn a_busy_slot_refuses_this_read_and_leaves_the_widgets_slots_alone() {
    let (_guard, f) = entitled();
    let held = try_take_slot().expect("the one slot");
    assert!(try_take_slot().is_none());
    assert_eq!(read(&f, &input(BOOK)), Err(MetricWidgetError::Busy));
    // The widget's own slots are a different counter.
    let widget_slot = crate::model::metric_widget::try_take_slot();
    assert!(widget_slot.is_some(), "metricWidget still gets a slot");
    drop(widget_slot);
    drop(held);
    assert_eq!(SLOTS_IN_USE.load(Ordering::SeqCst), 0);
    read(&f, &input(BOOK)).expect("the slot is free again");
}

// ==========================================================================
// Entitlement
// ==========================================================================

#[test]
fn entitlement_follows_the_package_and_every_refusal_is_identical() {
    let (_guard, f) = setup();
    plain(&f, f.works[0], "A", 2023);
    for package in ["OASIS", "OBELISK"] {
        set_package(&f, f.publisher_id, package);
        assert_eq!(
            read(&f, &input(BOOK)),
            Err(MetricWidgetError::Unavailable),
            "{package}"
        );
    }
    for package in ["SPHINX", "PYRAMID"] {
        set_package(&f, f.publisher_id, package);
        assert_eq!(
            read(&f, &input(BOOK)).expect(package).link_count,
            1,
            "{package}"
        );
    }
    assert_eq!(
        read(&f, &input("10.5555/no-such-work")),
        Err(MetricWidgetError::Unavailable)
    );
    // A foreign publisher's work (OBELISK) is the same refusal.
    assert_eq!(
        read(&f, &input("10.5555/other.1")),
        Err(MetricWidgetError::Unavailable)
    );
}

#[test]
fn a_withdrawn_work_is_served_like_the_widget_does() {
    let (_guard, f) = entitled();
    plain(&f, f.withdrawn_work, "W", 2022);
    let page = read(&f, &input("10.5555/obp.w")).expect("served");
    assert_eq!(page.link_count, 1);
}

// ==========================================================================
// Scope
// ==========================================================================

#[test]
fn the_scope_is_the_work_alone_unless_listed_children_are_named() {
    let (_guard, f) = entitled();
    let book = f.works[0];
    let chapter = add_child(&f, book, "https://doi.org/10.5555/obp.1.c1", 1);
    let other_chapter = add_child(&f, book, "https://doi.org/10.5555/obp.1.c2", 2);
    plain(&f, book, "BOOK", 2023);
    plain(&f, chapter, "C1", 2022);
    plain(&f, other_chapter, "C2", 2021);

    assert_eq!(read(&f, &input(BOOK)).unwrap().link_count, 1, "work only");
    let mut empty = input(BOOK);
    empty.chapter_dois = Some(vec![]);
    assert_eq!(
        read(&f, &empty).unwrap().link_count,
        1,
        "empty list means work only"
    );
    let page = read(&f, &with_chapters(BOOK, &["10.5555/obp.1.c1"])).unwrap();
    assert_eq!(page.link_count, 2);
    assert_eq!(ids(&page), ["Title BOOK", "Title C1"]);
    let all = read(
        &f,
        &with_chapters(BOOK, &["10.5555/obp.1.c1", "10.5555/OBP.1.C2"]),
    )
    .unwrap();
    assert_eq!(all.link_count, 3);
}

#[test]
fn a_chapter_embed_is_served_alone_and_refuses_chapter_dois() {
    let (_guard, f) = entitled();
    let chapter = add_child(&f, f.works[0], "https://doi.org/10.5555/obp.1.c1", 1);
    plain(&f, chapter, "C1", 2022);
    assert_eq!(read(&f, &input("10.5555/obp.1.c1")).unwrap().link_count, 1);
    let refused = read(
        &f,
        &with_chapters("10.5555/obp.1.c1", &["10.5555/obp.1.c1"]),
    );
    assert_eq!(
        refused,
        Err(MetricWidgetError::QueryInvalid(NOT_A_CHILD_MESSAGE))
    );
}

#[test]
fn a_non_child_and_a_foreign_child_are_one_refusal() {
    let (_guard, f) = entitled();
    let foreign_parent = f.foreign_work;
    let foreign_child = add_child(&f, foreign_parent, "https://doi.org/10.5555/other.1.c1", 1);
    plain(&f, foreign_child, "F", 2020);
    for chapters in [
        ["10.5555/obp.2"],
        ["10.5555/other.1.c1"],
        ["10.5555/not-a-work"],
    ] {
        assert_eq!(
            read(&f, &with_chapters(BOOK, &chapters)),
            Err(MetricWidgetError::QueryInvalid(NOT_A_CHILD_MESSAGE)),
            "{chapters:?}"
        );
    }
}

#[test]
fn more_than_five_hundred_child_works_are_refused_before_any_slot() {
    let (_guard, f) = entitled();
    let book = f.works[0];
    for n in 0..=METRIC_WIDGET_MAX_CHILD_WORKS {
        add_child(&f, book, &format!("https://doi.org/10.5555/kid.{n}"), n + 1);
    }
    assert_eq!(
        read(&f, &with_chapters(BOOK, &["10.5555/obp.1.c1"])),
        Err(MetricWidgetError::QueryLimitExceeded(
            TOO_MANY_CHILDREN_MESSAGE
        ))
    );
    assert_eq!(SLOTS_IN_USE.load(Ordering::SeqCst), 0);
}

// ==========================================================================
// Paging and projection
// ==========================================================================

#[test]
fn pages_follow_the_cursor_and_only_the_first_carries_the_aggregates() {
    let (_guard, f) = entitled();
    let book = f.works[0];
    for (n, year) in [2024, 2023, 2023, 2021, 2020].into_iter().enumerate() {
        link(
            &f,
            book,
            &format!("L{n}"),
            Some(year),
            Some(date(year, 6, 1 + n as u32)),
            ("", ""),
        );
    }
    let mut request = input(BOOK);
    request.first = Some(2);
    let first = read(&f, &request).unwrap();
    assert_eq!(first.link_count, 5);
    assert_eq!(
        first
            .by_citing_year
            .iter()
            .map(|y| (y.year, y.count))
            .collect::<Vec<_>>(),
        [
            (Some(2020), 1),
            (Some(2021), 1),
            (Some(2023), 2),
            (Some(2024), 1)
        ]
    );
    assert!(first.page_info.has_next_page);
    assert_eq!(first.links.len(), 2);
    assert_eq!(first.links[0].citing_publication_year, Some(2024));

    request.after = first.page_info.end_cursor.clone();
    let second = read(&f, &request).unwrap();
    assert_eq!(second.link_count, 0, "no aggregates after the first page");
    assert!(second.by_citing_year.is_empty());
    assert!(second.last_refreshed_at.is_none());
    request.after = second.page_info.end_cursor.clone();
    let third = read(&f, &request).unwrap();
    assert!(!third.page_info.has_next_page);
    assert!(third.page_info.end_cursor.is_none());

    let mut seen: Vec<_> = [&first, &second, &third]
        .iter()
        .flat_map(|page| page.links.iter().map(|l| l.link_id))
        .collect();
    assert_eq!(seen.len(), 5);
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 5, "no repeats");
}

#[test]
fn a_cursor_is_bound_to_its_request_and_cannot_be_forged_or_replayed() {
    let (_guard, f) = entitled();
    let book = f.works[0];
    for n in 0..3 {
        plain(&f, book, &format!("L{n}"), 2020 + n);
        plain(&f, f.works[1], &format!("M{n}"), 2020 + n);
    }
    let mut request = input(BOOK);
    request.first = Some(1);
    let cursor = read(&f, &request).unwrap().page_info.end_cursor.unwrap();

    let mut foreign_book = input("10.5555/obp.2");
    foreign_book.first = Some(1);
    foreign_book.after = Some(cursor.clone());
    assert_eq!(
        read(&f, &foreign_book),
        Err(MetricWidgetError::QueryInvalid(BAD_CURSOR_MESSAGE))
    );
    let mut tampered = input(BOOK);
    tampered.after = Some(format!("{}x", &cursor[..cursor.len() - 1]));
    assert!(read(&f, &tampered).is_err());
    let mut junk = input(BOOK);
    junk.after = Some("not-a-cursor".into());
    assert_eq!(
        read(&f, &junk),
        Err(MetricWidgetError::QueryInvalid(BAD_CURSOR_MESSAGE))
    );
    // The same book with a changed child list is another request.
    let mut with_child = with_chapters(BOOK, &[]);
    with_child.after = Some(cursor);
    assert!(
        read(&f, &with_child).is_ok(),
        "an empty list is the same request"
    );
}

#[test]
fn a_cursor_survives_a_link_withdrawn_between_pages() {
    let (_guard, f) = entitled();
    let book = f.works[0];
    let ids: Vec<Uuid> = (0..3)
        .map(|n| plain(&f, book, &format!("L{n}"), 2020 + n))
        .collect();
    let mut request = input(BOOK);
    request.first = Some(1);
    let first = read(&f, &request).unwrap();
    assert_eq!(first.links[0].link_id, ids[2]);
    exec(
        &f.pool,
        &format!(
            "UPDATE metric_citation_link SET status = 'WITHDRAWN', withdrawn_at = now() \
             WHERE link_id = '{}'",
            ids[2]
        ),
    );
    request.after = first.page_info.end_cursor;
    let second = read(&f, &request).unwrap();
    assert_eq!(second.links[0].link_id, ids[1]);
}

#[test]
fn authors_are_cut_to_five_with_the_total_kept_and_unsafe_urls_are_null() {
    // The table keeps at most five names; the read cuts again as a bound.
    let wide = MetricCitationLink {
        link_id: Uuid::new_v4(),
        citing_external_id: "X".into(),
        citing_doi: None,
        citing_title: Some("T".into()),
        citing_type: None,
        citing_publication_year: Some(2024),
        citing_publication_date: None,
        citing_sort_date: date(2024, 1, 1).into(),
        citing_venue: None,
        citing_authors: Some(crate::model::metric_citation::read::MetricCitationAuthors {
            names: ["A", "B", "C", "D", "E", "F", "G"]
                .map(String::from)
                .to_vec(),
            total: Some(7),
        }),
        citing_url: Some("https://u:p@example.org/".into()),
        source: crate::model::metric_citation::read::MetricCitationSource { code: "x".into() },
        cited_work: crate::model::metric_citation::read::MetricCitedWork {
            work_id: Uuid::new_v4(),
            full_title: Some("Book".into()),
            doi: Some("10.5555/obp.1".into()),
            work_type: crate::model::work::WorkType::Monograph,
        },
        first_seen_at: Default::default(),
    };
    let mapped = map_link(wide);
    let shown = mapped.citing_authors.unwrap();
    assert_eq!(shown.names, ["A", "B", "C", "D", "E"]);
    assert_eq!(shown.total, Some(7));
    assert_eq!(mapped.citing_url, None, "credentials make the URL null");

    assert_eq!(
        https_url_only(Some("https://u:p@example.org/".into())),
        None
    );
    assert_eq!(https_url_only(Some("http://example.org/".into())), None);
    assert_eq!(https_url_only(Some("https://".into())), None);
    assert_eq!(https_url_only(Some("https://ex ample.org/".into())), None);
    assert_eq!(https_url_only(None), None);
    assert_eq!(
        https_url_only(Some("https://example.org/a?b#c".into())).as_deref(),
        Some("https://example.org/a?b#c")
    );
}

#[test]
fn a_second_citing_source_with_data_fails_closed_as_the_uniform_refusal() {
    let (_guard, f) = entitled();
    plain(&f, f.works[0], "A", 2023);
    let other = Uuid::new_v4();
    exec(
        &f.pool,
        &format!(
            "INSERT INTO metric_source (source_id, code, acquisition_type, driver_key, enabled) \
             VALUES ('{other}', 'second-citations', 'DRIVER', 'second-citations', TRUE)"
        ),
    );
    exec(
        &f.pool,
        &format!(
            "INSERT INTO metric_citation_work_state \
               (cited_work_id, source_id, match_status, last_matched_at, external_work_id, \
                last_attempted_at, last_refreshed_at, unconfirmed) \
             VALUES ('{}', '{other}', 'MATCHED', now(), 'W2', now(), now(), FALSE)",
            f.works[0]
        ),
    );
    exec(
        &f.pool,
        &format!(
            "INSERT INTO metric_citation_link (cited_work_id, source_id, citing_external_id, \
                                              citing_sort_date, status) \
             VALUES ('{}', '{other}', 'Z', '2020-01-01', 'ACTIVE')",
            f.works[0]
        ),
    );
    let result = read(&f, &input(BOOK));
    assert_eq!(result, Err(MetricWidgetError::Unavailable));
}

// ==========================================================================
// Through the schema
// ==========================================================================

async fn execute(context: &Context, query: &str) -> JsonValue {
    let request: GraphQLRequest =
        serde_json::from_value(json!({ "query": query })).expect("a GraphQL request");
    serde_json::to_value(request.execute(&create_schema(), context).await)
        .expect("a serialized response")
}

#[test]
fn the_sdl_declares_the_field_and_the_public_types_without_internals() {
    // Descriptions sit between the fields in the SDL: drop them first.
    let sdl = create_schema().as_sdl();
    let mut without_docs = String::new();
    let mut in_doc = false;
    for part in sdl.split('"') {
        if !in_doc {
            without_docs.push_str(part);
        }
        in_doc = !in_doc;
    }
    let squeeze = |text: &str| text.split_whitespace().collect::<String>();
    let flat = squeeze(&without_docs);
    let field = flat
        .find("metricWidgetCitations(")
        .expect("the field is declared");
    let declaration = &flat[field..];
    let end = declaration
        .find("MetricWidgetCitations!")
        .expect("its return type");
    assert!(
        declaration[..end].contains("input:MetricWidgetCitationsInput!)"),
        "the field takes exactly one required input"
    );
    let fragment =
        "inputMetricWidgetCitationsInput{doi:Doi!chapterDois:[Doi!]first:Intafter:String}";
    assert!(flat.contains(fragment), "missing {fragment}");
    for forbidden in ["firstSeenAt", "sourceCode", "unconfirmed", "matchStatus"] {
        let start = flat
            .find("typeMetricWidgetCitationLink{")
            .expect("link type");
        let end = flat[start..].find('}').unwrap() + start;
        assert!(
            !flat[start..end].contains(forbidden),
            "{forbidden} must not be public"
        );
    }
}

#[tokio::test]
async fn the_field_is_anonymous_and_refuses_two_widget_fields_in_one_document() {
    let (_guard, f) = entitled();
    plain(&f, f.works[0], "A", 2023);
    let context = test_context_anonymous(Arc::clone(&f.pool))
        .with_metric_widget(MetricWidgetSwitch::On)
        .with_metric_widget_citations(MetricWidgetCitationsSwitch::On);
    let one = "{ metricWidgetCitations(input: {doi: \"10.5555/obp.1\"}) \
               { linkCount links { citingTitle } pageInfo { hasNextPage } } }";
    let response = execute(&context, one).await;
    assert_eq!(
        response["data"]["metricWidgetCitations"]["linkCount"], 1,
        "{response}"
    );

    let context = test_context_anonymous(Arc::clone(&f.pool))
        .with_metric_widget(MetricWidgetSwitch::On)
        .with_metric_widget_citations(MetricWidgetCitationsSwitch::On);
    let two = "{ a: metricWidgetCitations(input: {doi: \"10.5555/obp.1\"}) { linkCount } \
                 b: metricWidgetCitations(input: {doi: \"10.5555/obp.1\"}) { linkCount } }";
    let response = execute(&context, two).await;
    let text = response.to_string();
    assert!(text.contains(ONE_SELECTION_MESSAGE), "{text}");
}

#[tokio::test]
async fn the_switch_off_through_the_schema_is_the_uniform_unavailable_error() {
    let (_guard, f) = entitled();
    let context =
        test_context_anonymous(Arc::clone(&f.pool)).with_metric_widget(MetricWidgetSwitch::On);
    let response = execute(
        &context,
        "{ metricWidgetCitations(input: {doi: \"10.5555/obp.1\"}) { linkCount } }",
    )
    .await;
    assert!(response["data"].is_null() || response["data"]["metricWidgetCitations"].is_null());
    assert!(
        response.to_string().contains("METRIC_WIDGET_UNAVAILABLE"),
        "{response}"
    );
}
