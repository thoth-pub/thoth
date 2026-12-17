//! The public, read-only `metricWidgetCitations` read for the embeddable
//! metrics widget (`WIDGET-CITATIONS-01`, thoth#1158, under `ADR-0021`).
//!
//! An anonymous caller names one work by DOI (a book or a chapter) and, for a
//! book, optionally some of its child works. The read lists the citation links
//! to those works, newest citing work first, with a keyset cursor, for
//! publishers whose package grants `METRICS_WIDGET`. No role is required and
//! the caller's identity is never consulted.
//!
//! # Order of operations
//!
//! 1. The server switches: `THOTH_METRIC_WIDGET_CITATIONS` or
//!    `THOTH_METRIC_WIDGET` `OFF` refuses with the uniform unavailable error
//!    before any claim, slot, connection or statement.
//! 2. One widget-family field per HTTP request, on the request context's
//!    claim counter that `metricWidget` shares, in both orders.
//! 3. Input-only validation, with no database access.
//! 4. This read's own single slot, taken without waiting (`metricWidget`'s two
//!    slots are never touched, so a busy citations read cannot make the
//!    widget busy); the request deadline starts here.
//! 5. One pool connection and one `READ ONLY, REPEATABLE READ` transaction.
//! 6. The prelude, then the work resolution of `metricWidget`.
//! 7. Unknown work or unentitled publisher: the uniform refusal.
//! 8. Scope: the work and its listed child works, all of the work's
//!    publisher; anything else listed is refused with one message.
//! 9. One page of links; the first page (no cursor) also carries the
//!    aggregates.
//!
//! Nothing in this module returns SQL, configuration, a package or capability
//! value, a source name or a database message to the caller, and no citing
//! text is ever logged.

use std::collections::BTreeSet;
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use diesel::sql_types::{BigInt as SqlBigInt, Nullable, Text, Uuid as SqlUuid};
use diesel::RunQueryDsl;

use crate::db::PgPool;
use crate::model::metric_citation::read::{
    read_widget_page, MetricCitationLink, MetricCitationYearCount, WidgetCitationsRead, BAD_CURSOR,
    ONE_SOURCE,
};
use crate::model::metric_dashboard::{MetricReadError, ReadDeadline, CUSTOM_PLANS_SQL};
use crate::model::metric_widget::{
    MetricWidgetError, MetricWidgetSwitch, METRIC_WIDGET_CHECKOUT_TIMEOUT, METRIC_WIDGET_DEADLINE,
    METRIC_WIDGET_MAX_CHAPTER_DOIS, METRIC_WIDGET_MAX_CHILD_WORKS, METRIC_WIDGET_RESOLUTION_SQL,
    METRIC_WIDGET_STATEMENT_TIMEOUT_SQL,
};
use crate::model::publisher::{PublisherCapability, ThothPackage};
use crate::model::{Doi, Timestamp, Uuid};

/// The most links one page may hold.
pub const METRIC_WIDGET_CITATIONS_MAX_PAGE: i32 = 50;
/// The page size when `first` is omitted.
pub const METRIC_WIDGET_CITATIONS_DEFAULT_PAGE: i32 = 20;
/// The most characters a cursor may hold.
pub const METRIC_WIDGET_CITATIONS_MAX_CURSOR: usize = 512;
/// The most author names returned for one citing work.
pub const METRIC_WIDGET_CITATIONS_MAX_AUTHORS: usize = 5;
/// The most citing works this process reads for the widget at once.
pub const METRIC_WIDGET_CITATIONS_SLOTS: usize = 1;

// ---------------------------------------------------------------------------
// Server switch
// ---------------------------------------------------------------------------

/// Whether the public citations read is served
/// (`THOTH_METRIC_WIDGET_CITATIONS`).
///
/// Read once at process start; there is no reload path. `Off`, the default,
/// refuses every read with the uniform unavailable error before any claim,
/// slot, connection or statement. Turning it on in a deployed environment is
/// a separately authorized activation. It is served only while
/// `THOTH_METRIC_WIDGET` is also `ON`; `THOTH_METRIC_CITATIONS_SERVING` (the
/// dashboard read) does not apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MetricWidgetCitationsSwitch {
    #[default]
    Off,
    On,
}

impl FromStr for MetricWidgetCitationsSwitch {
    type Err = String;

    /// Accepts exactly `OFF` and `ON` and fails on anything else, so an
    /// unparseable value stops the process rather than resolving to either.
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "OFF" => Ok(MetricWidgetCitationsSwitch::Off),
            "ON" => Ok(MetricWidgetCitationsSwitch::On),
            other => Err(format!(
                "Invalid metric widget citations setting: {other}. Expected OFF or ON."
            )),
        }
    }
}

impl std::fmt::Display for MetricWidgetCitationsSwitch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            MetricWidgetCitationsSwitch::Off => "OFF",
            MetricWidgetCitationsSwitch::On => "ON",
        })
    }
}

// ---------------------------------------------------------------------------
// GraphQL types
// ---------------------------------------------------------------------------

#[derive(juniper::GraphQLInputObject, Debug, Clone, PartialEq, Eq)]
#[graphql(
    description = "A public widget citations request: one work by DOI, optionally some of its child works, and one page of citing works"
)]
pub struct MetricWidgetCitationsInput {
    #[graphql(
        description = "DOI of the embedded work, a book or a chapter. A bare 10.x/y DOI or a doi.org URL is accepted, case-insensitively"
    )]
    pub doi: Doi,
    #[graphql(
        description = "DOIs of at most 500 child works of the embedded work to include with it, each at most once. Omitted or empty means the work ONLY, unlike metricWidget, where it means every child work. Must be omitted or empty for a chapter"
    )]
    pub chapter_dois: Option<Vec<Doi>>,
    #[graphql(description = "Page size, 1 to 50. Defaults to 20")]
    pub first: Option<i32>,
    #[graphql(
        description = "The `endCursor` of the previous page. Valid only with the same doi and chapterDois"
    )]
    pub after: Option<String>,
}

#[derive(juniper::GraphQLObject, Debug, Clone, PartialEq, Eq)]
#[graphql(description = "Citing works of one publication year")]
pub struct MetricWidgetCitationYear {
    #[graphql(description = "The citing work's publication year; null when it has none")]
    pub year: Option<i32>,
    pub count: i32,
}

#[derive(juniper::GraphQLObject, Debug, Clone, PartialEq, Eq)]
#[graphql(description = "The citing work's authors as listed, at most five names")]
pub struct MetricWidgetCitationAuthors {
    #[graphql(description = "At most five author names, plain text")]
    pub names: Vec<String>,
    #[graphql(description = "How many authors the citing work has in all, when known")]
    pub total: Option<i32>,
}

#[derive(juniper::GraphQLObject, Debug, Clone, PartialEq, Eq)]
#[graphql(description = "The work a citation link points at")]
pub struct MetricWidgetCitedWork {
    pub doi: Option<String>,
    pub full_title: Option<String>,
}

#[derive(juniper::GraphQLObject, Debug, Clone, PartialEq, Eq)]
#[graphql(
    description = "One citing work. All text is plain text from a third party and must be rendered as text"
)]
pub struct MetricWidgetCitationLink {
    #[graphql(description = "A stable key for list rendering")]
    pub link_id: Uuid,
    pub citing_title: Option<String>,
    pub citing_doi: Option<String>,
    pub citing_type: Option<String>,
    pub citing_publication_year: Option<i32>,
    pub citing_publication_date: Option<crate::model::Date>,
    pub citing_venue: Option<String>,
    pub citing_authors: Option<MetricWidgetCitationAuthors>,
    #[graphql(description = "An https URL without credentials, or null")]
    pub citing_url: Option<String>,
    pub cited_work: MetricWidgetCitedWork,
}

#[derive(juniper::GraphQLObject, Debug, Clone, PartialEq, Eq)]
#[graphql(description = "Where the next page starts")]
pub struct MetricWidgetCitationsPageInfo {
    pub has_next_page: bool,
    #[graphql(description = "Pass as `after` for the next page; null when there is none")]
    pub end_cursor: Option<String>,
}

#[derive(juniper::GraphQLObject, Debug, Clone, PartialEq, Eq)]
#[graphql(
    description = "Citation links to a work and the child works asked for, newest citing work first. The aggregates (linkCount, lastRefreshedAt, byCitingYear) are filled on the first page only: on a later page linkCount is 0 and does not mean the work has no citations, so keep the first page's values"
)]
pub struct MetricWidgetCitations {
    #[graphql(description = "Active links in scope across all pages (first page only)")]
    pub link_count: i32,
    #[graphql(
        description = "The oldest completed refresh across the matched works in scope; null when unknown, and on later pages"
    )]
    pub last_refreshed_at: Option<Timestamp>,
    #[graphql(
        description = "Active links per citing publication year, oldest first (first page only)"
    )]
    pub by_citing_year: Vec<MetricWidgetCitationYear>,
    #[graphql(description = "Active links, newest citing work first")]
    pub links: Vec<MetricWidgetCitationLink>,
    pub page_info: MetricWidgetCitationsPageInfo,
}

// ---------------------------------------------------------------------------
// Messages and errors
// ---------------------------------------------------------------------------

/// Fixed refusal text, shared with `metricWidget` where the case is the same.
pub(crate) const ONE_SELECTION_MESSAGE: &str = crate::model::metric_widget::ONE_SELECTION_MESSAGE;
const INVALID_DOI_MESSAGE: &str = "doi and chapterDois must be valid DOIs.";
const TOO_MANY_CHAPTER_DOIS_MESSAGE: &str = "chapterDois may hold at most 500 DOIs.";
const DUPLICATE_CHAPTER_DOI_MESSAGE: &str = "chapterDois must not repeat a DOI.";
const NOT_A_CHILD_MESSAGE: &str = "chapterDois must list child works of doi.";
const TOO_MANY_CHILDREN_MESSAGE: &str = "This work has more child works than the widget supports.";
const BAD_PAGE_SIZE_MESSAGE: &str = "first must be between 1 and 50.";
const BAD_CURSOR_MESSAGE: &str = "after is not a valid cursor for this work.";

/// Why a read was refused or failed, for operators only; never returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CitationsReason {
    SwitchOff,
    UnknownWork,
    NotEntitled,
    NoSlot,
    CheckoutFailed,
    DeadlinePassed,
    MultipleSources,
    Database,
    UnexpectedRow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Failure {
    error: MetricWidgetError,
    reason: Option<CitationsReason>,
}

impl Failure {
    fn new(error: MetricWidgetError, reason: CitationsReason) -> Self {
        Failure {
            error,
            reason: Some(reason),
        }
    }

    fn input(error: MetricWidgetError) -> Self {
        Failure {
            error,
            reason: None,
        }
    }
}

impl From<diesel::result::Error> for Failure {
    fn from(_: diesel::result::Error) -> Self {
        Failure::new(MetricWidgetError::Internal, CitationsReason::Database)
    }
}

/// Map an error of the shared citations statements to a widget failure. The
/// deadline flag decides `METRIC_WIDGET_BUSY` alone.
fn read_failure(error: &MetricReadError, deadline_expired: bool) -> Failure {
    if deadline_expired {
        return Failure::new(MetricWidgetError::Busy, CitationsReason::DeadlinePassed);
    }
    match error {
        MetricReadError::QueryInvalid(message) if *message == BAD_CURSOR => {
            Failure::input(MetricWidgetError::QueryInvalid(BAD_CURSOR_MESSAGE))
        }
        // More than one citing source: fail closed as the uniform refusal; the
        // caller logs it at error level so operators see it.
        MetricReadError::QueryInvalid(message) if *message == ONE_SOURCE => Failure::new(
            MetricWidgetError::Unavailable,
            CitationsReason::MultipleSources,
        ),
        _ => Failure::new(MetricWidgetError::Internal, CitationsReason::Database),
    }
}

// ---------------------------------------------------------------------------
// Slot
// ---------------------------------------------------------------------------

/// Citations reads running in this process: one process-wide counter, apart
/// from the widget's own, so this read never takes a `metricWidget` slot.
static SLOTS_IN_USE: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug)]
struct SlotGuard;

impl Drop for SlotGuard {
    fn drop(&mut self) {
        SLOTS_IN_USE.fetch_sub(1, Ordering::SeqCst);
    }
}

fn try_take_slot() -> Option<SlotGuard> {
    let mut taken = SLOTS_IN_USE.load(Ordering::SeqCst);
    while taken < METRIC_WIDGET_CITATIONS_SLOTS {
        match SLOTS_IN_USE.compare_exchange_weak(
            taken,
            taken + 1,
            Ordering::SeqCst,
            Ordering::SeqCst,
        ) {
            Ok(_) => return Some(SlotGuard),
            Err(current) => taken = current,
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct ValidatedInput {
    doi: Doi,
    chapter_dois: Vec<String>,
    first: i32,
    after: Option<String>,
}

fn parse_doi(doi: &Doi) -> Result<Doi, Failure> {
    Doi::from_str(&doi.0)
        .map_err(|_| Failure::input(MetricWidgetError::QueryInvalid(INVALID_DOI_MESSAGE)))
}

/// Input-only validation: no database access.
fn validate(input: &MetricWidgetCitationsInput) -> Result<ValidatedInput, Failure> {
    let doi = parse_doi(&input.doi)?;
    let entries = input.chapter_dois.as_deref().unwrap_or_default();
    if entries.len() > METRIC_WIDGET_MAX_CHAPTER_DOIS {
        return Err(Failure::input(MetricWidgetError::QueryLimitExceeded(
            TOO_MANY_CHAPTER_DOIS_MESSAGE,
        )));
    }
    let parsed = entries
        .iter()
        .map(|entry| parse_doi(entry).map(|doi| doi.to_lowercase_string()))
        .collect::<Result<Vec<String>, Failure>>()?;
    if parsed.iter().collect::<BTreeSet<_>>().len() != parsed.len() {
        return Err(Failure::input(MetricWidgetError::QueryInvalid(
            DUPLICATE_CHAPTER_DOI_MESSAGE,
        )));
    }
    let first = input.first.unwrap_or(METRIC_WIDGET_CITATIONS_DEFAULT_PAGE);
    if !(1..=METRIC_WIDGET_CITATIONS_MAX_PAGE).contains(&first) {
        return Err(Failure::input(MetricWidgetError::QueryLimitExceeded(
            BAD_PAGE_SIZE_MESSAGE,
        )));
    }
    if let Some(after) = &input.after {
        if after.is_empty() || after.len() > METRIC_WIDGET_CITATIONS_MAX_CURSOR {
            return Err(Failure::input(MetricWidgetError::QueryInvalid(
                BAD_CURSOR_MESSAGE,
            )));
        }
    }
    Ok(ValidatedInput {
        doi,
        chapter_dois: parsed,
        first,
        after: input.after.clone(),
    })
}

// ---------------------------------------------------------------------------
// Statements and mapping
// ---------------------------------------------------------------------------

#[derive(diesel::QueryableByName)]
struct ResolutionRow {
    #[diesel(sql_type = SqlUuid)]
    work_id: Uuid,
    #[diesel(sql_type = Text)]
    work_type: String,
    #[diesel(sql_type = SqlUuid)]
    publisher_id: Uuid,
    #[diesel(sql_type = crate::schema::sql_types::ThothPackage)]
    subscription_package: ThothPackage,
    #[diesel(sql_type = Nullable<SqlUuid>)]
    child_id: Option<Uuid>,
    #[diesel(sql_type = Nullable<Text>)]
    child_doi: Option<String>,
    #[diesel(sql_type = Nullable<SqlUuid>)]
    child_publisher_id: Option<Uuid>,
}

/// Keep a URL only when it is `https:` without credentials, a host and no
/// whitespace or control characters. Anything else reads as absent.
pub(crate) fn https_url_only(value: Option<String>) -> Option<String> {
    let value = value?;
    let rest = value.strip_prefix("https://")?;
    if value.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    Some(value)
}

fn map_link(link: MetricCitationLink) -> MetricWidgetCitationLink {
    MetricWidgetCitationLink {
        link_id: link.link_id,
        citing_title: link.citing_title,
        citing_doi: link.citing_doi,
        citing_type: link.citing_type,
        citing_publication_year: link.citing_publication_year,
        citing_publication_date: link.citing_publication_date,
        citing_venue: link.citing_venue,
        citing_authors: link
            .citing_authors
            .map(|authors| MetricWidgetCitationAuthors {
                names: authors
                    .names
                    .into_iter()
                    .take(METRIC_WIDGET_CITATIONS_MAX_AUTHORS)
                    .collect(),
                total: authors.total,
            }),
        citing_url: https_url_only(link.citing_url),
        cited_work: MetricWidgetCitedWork {
            doi: link.cited_work.doi,
            full_title: link.cited_work.full_title,
        },
    }
}

fn map_read(read: WidgetCitationsRead) -> MetricWidgetCitations {
    let (link_count, last_refreshed_at, by_citing_year) = match read.summary {
        Some(summary) => (
            summary.link_count,
            summary.last_refreshed_at,
            summary
                .by_citing_year
                .into_iter()
                .map(
                    |MetricCitationYearCount { year, count }| MetricWidgetCitationYear {
                        year,
                        count,
                    },
                )
                .collect(),
        ),
        None => (0, None, Vec::new()),
    };
    MetricWidgetCitations {
        link_count,
        last_refreshed_at,
        by_citing_year,
        links: read.links.into_iter().map(map_link).collect(),
        page_info: MetricWidgetCitationsPageInfo {
            has_next_page: read.page_info.has_next_page,
            end_cursor: read.page_info.end_cursor,
        },
    }
}

/// The scope of a read: the work and the listed child works, all of the
/// work's publisher. Anything else listed is the one non-child refusal.
fn scope(request: &ValidatedInput, rows: &[ResolutionRow]) -> Result<Vec<Uuid>, Failure> {
    let first = &rows[0];
    let (work_id, publisher_id) = (first.work_id, first.publisher_id);
    if rows
        .iter()
        .any(|row| row.work_id != work_id || row.publisher_id != publisher_id)
    {
        return Err(Failure::new(
            MetricWidgetError::Internal,
            CitationsReason::UnexpectedRow,
        ));
    }
    if first.work_type == "book-chapter" {
        if !request.chapter_dois.is_empty() {
            return Err(Failure::input(MetricWidgetError::QueryInvalid(
                NOT_A_CHILD_MESSAGE,
            )));
        }
        return Ok(vec![work_id]);
    }
    let mut children = std::collections::BTreeMap::new();
    for row in rows {
        if let (Some(id), Some(child_publisher)) = (row.child_id, row.child_publisher_id) {
            children.insert(
                row.child_doi.clone().unwrap_or_default(),
                (id, child_publisher),
            );
        }
    }
    if children.len() > METRIC_WIDGET_MAX_CHILD_WORKS {
        return Err(Failure::input(MetricWidgetError::QueryLimitExceeded(
            TOO_MANY_CHILDREN_MESSAGE,
        )));
    }
    let mut works = vec![work_id];
    for doi in &request.chapter_dois {
        match children.get(doi) {
            Some((id, child_publisher)) if *child_publisher == publisher_id => works.push(*id),
            // Not a child, or a child of another publisher: one message.
            _ => {
                return Err(Failure::input(MetricWidgetError::QueryInvalid(
                    NOT_A_CHILD_MESSAGE,
                )))
            }
        }
    }
    Ok(works)
}

// ---------------------------------------------------------------------------
// The read
// ---------------------------------------------------------------------------

/// Answer one `metricWidgetCitations` request.
///
/// `claims` is the request context's claim counter, shared with
/// `metricWidget`: only the selection that claims it first may read, in
/// either order. A request refused because a switch is `OFF` claims nothing.
pub(crate) fn metric_widget_citations(
    db: &PgPool,
    widget: MetricWidgetSwitch,
    citations: MetricWidgetCitationsSwitch,
    claims: &AtomicUsize,
    input: &MetricWidgetCitationsInput,
) -> Result<MetricWidgetCitations, MetricWidgetError> {
    let started = Instant::now();
    let result =
        if widget == MetricWidgetSwitch::Off || citations == MetricWidgetCitationsSwitch::Off {
            Err(Failure::new(
                MetricWidgetError::Unavailable,
                CitationsReason::SwitchOff,
            ))
        } else if claims.fetch_add(1, Ordering::SeqCst) > 0 {
            Err(Failure::input(MetricWidgetError::QueryLimitExceeded(
                ONE_SELECTION_MESSAGE,
            )))
        } else {
            read(db, input)
        };
    log_outcome(&result, started);
    result.map_err(|failure| failure.error)
}

fn read(db: &PgPool, input: &MetricWidgetCitationsInput) -> Result<MetricWidgetCitations, Failure> {
    let request = validate(input)?;
    let _slot = try_take_slot()
        .ok_or_else(|| Failure::new(MetricWidgetError::Busy, CitationsReason::NoSlot))?;
    let deadline = ReadDeadline::new(Instant::now() + METRIC_WIDGET_DEADLINE);
    let mut connection = db
        .get_timeout(METRIC_WIDGET_CHECKOUT_TIMEOUT)
        .map_err(|_| Failure::new(MetricWidgetError::Busy, CitationsReason::CheckoutFailed))?;
    connection
        .build_transaction()
        .read_only()
        .repeatable_read()
        .run(|connection| transact(connection, &request, &deadline))
}

fn transact(
    connection: &mut diesel::PgConnection,
    request: &ValidatedInput,
    deadline: &ReadDeadline,
) -> Result<MetricWidgetCitations, Failure> {
    let deadline_failure = |error: MetricReadError| read_failure(&error, deadline.expired());
    diesel::sql_query(CUSTOM_PLANS_SQL).execute(connection)?;
    diesel::sql_query(METRIC_WIDGET_STATEMENT_TIMEOUT_SQL).execute(connection)?;

    deadline.check().map_err(deadline_failure)?;
    let rows: Vec<ResolutionRow> = diesel::sql_query(METRIC_WIDGET_RESOLUTION_SQL)
        .bind::<Text, _>(request.doi.to_lowercase_string())
        .bind::<SqlBigInt, _>(METRIC_WIDGET_MAX_CHILD_WORKS as i64 + 1)
        .load(connection)?;

    let Some(first) = rows.first() else {
        return Err(Failure::new(
            MetricWidgetError::Unavailable,
            CitationsReason::UnknownWork,
        ));
    };
    if !first
        .subscription_package
        .has_capability(PublisherCapability::MetricsWidget)
    {
        return Err(Failure::new(
            MetricWidgetError::Unavailable,
            CitationsReason::NotEntitled,
        ));
    }
    let publisher_id = first.publisher_id;
    let works = scope(request, &rows)?;

    read_widget_page(
        connection,
        publisher_id,
        &works,
        request.first,
        request.after.as_deref(),
        deadline,
    )
    .map(map_read)
    .map_err(deadline_failure)
}

/// One outcome line, never carrying citing text. Refusals are debug; a
/// refused second source is an error line with its own reason so operators
/// see it; an internal failure is an error line.
fn log_outcome(result: &Result<MetricWidgetCitations, Failure>, started: Instant) {
    let elapsed = started.elapsed().as_millis();
    match result {
        Ok(read) => log::info!(
            "metric_widget_citations outcome=ok links={} elapsed_ms={elapsed}",
            read.links.len()
        ),
        Err(failure) => match failure.reason {
            Some(CitationsReason::MultipleSources) => log::error!(
                "metric_widget_citations outcome=refused reason=more_than_one_citing_source elapsed_ms={elapsed}"
            ),
            Some(reason @ CitationsReason::Database | reason @ CitationsReason::UnexpectedRow) => {
                log::error!(
                    "metric_widget_citations outcome=internal reason={reason:?} elapsed_ms={elapsed}"
                )
            }
            Some(CitationsReason::CheckoutFailed) => log::warn!(
                "metric_widget_citations outcome=busy reason=checkout_failed elapsed_ms={elapsed}"
            ),
            reason => log::debug!(
                "metric_widget_citations outcome={} reason={reason:?} elapsed_ms={elapsed}",
                failure.error.code()
            ),
        },
    }
}

#[cfg(test)]
mod tests;
