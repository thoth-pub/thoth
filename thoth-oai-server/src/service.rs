use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

use oai_pmh::core::{DatestampWindow, MetadataPrefix};
use quick_xml::{events::Event, Reader, Writer};
use reqwest::Client;
use thoth_api::model::{work::license_is_open, Timestamp};
use thoth_client::{OaiWorkCursor, OaiWorkStatus, Publisher, QueryParameters, ThothClient, Work};
use thoth_errors::{ThothError, ThothResult};
use uuid::Uuid;

pub(crate) const RECORD_PREFIX: &str = "oai:thoth.pub";
pub(crate) const REPOSITORY_NAME: &str = "Thoth OAI-PMH Repository";
pub(crate) const ADMIN_EMAIL: &str = "support@thoth.pub";
pub(crate) const SAMPLE_ID: &str = "5a08ff03-7d53-42a9-bfb5-7fc81c099c52";
#[cfg(test)]
pub(crate) const PAGE_LIMIT: i64 = 50;
/// The `earliestDatestamp` of a repository that exposes no record yet.
pub(crate) const EMPTY_REPOSITORY_DATESTAMP: &str = "1970-01-01T00:00:00Z";

const OAI_DC_SPEC: &str = "dublin_core::thoth";
const OAI_OPENAIRE_SPEC: &str = "openaire::thoth";
const MARCXML_SPEC: &str = "marc21xml::thoth";
const DELEGATED_RECORD_CACHE_LIMIT: usize = 2048;
type DelegatedRecordCacheKey = (Uuid, &'static str);

/// One cached export, with the datestamp of the work it was rendered for.
#[derive(Clone)]
struct DelegatedRecord {
    datestamp: Timestamp,
    xml: String,
}

/// A bounded first-in-first-out cache of exported records.
///
/// An entry is served only for the datestamp it was rendered for, so a work
/// that changed since is exported again instead of being served stale.
#[derive(Default)]
struct DelegatedRecordCache {
    entries: HashMap<DelegatedRecordCacheKey, DelegatedRecord>,
    insertion_order: VecDeque<DelegatedRecordCacheKey>,
}

impl DelegatedRecordCache {
    fn get(&self, key: &DelegatedRecordCacheKey, datestamp: Timestamp) -> Option<String> {
        self.entries
            .get(key)
            .filter(|record| record.datestamp == datestamp)
            .map(|record| record.xml.clone())
    }

    fn get_any(&self, key: &DelegatedRecordCacheKey) -> Option<String> {
        self.entries.get(key).map(|record| record.xml.clone())
    }

    /// Drop every cached export of `work_id` rendered for another datestamp.
    fn retain_current(&mut self, work_id: Uuid, datestamp: Timestamp) {
        self.entries
            .retain(|key, record| key.0 != work_id || record.datestamp == datestamp);
    }

    fn insert(&mut self, key: DelegatedRecordCacheKey, value: DelegatedRecord) {
        match self.entries.entry(key) {
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                entry.insert(value);
                return;
            }
            std::collections::hash_map::Entry::Vacant(entry) => {
                self.insertion_order.push_back(*entry.key());
                entry.insert(value);
            }
        }

        while self.entries.len() > DELEGATED_RECORD_CACHE_LIMIT {
            if let Some(oldest_key) = self.insertion_order.pop_front() {
                self.entries.remove(&oldest_key);
            } else {
                break;
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct OaiService {
    public_url: String,
    export_url: String,
    thoth_client: Arc<ThothClient>,
    export_client: Client,
    delegated_record_cache: Arc<Mutex<DelegatedRecordCache>>,
}

#[derive(Debug, Clone)]
pub(crate) struct SetRecord {
    pub spec: String,
    pub name: String,
}

/// One work the repository exposes, as `GetRecord` needs it.
#[derive(Debug, Clone)]
pub(crate) struct ExposedWork {
    pub set_spec: String,
    pub datestamp: Timestamp,
    /// The work is withdrawn: the repository announces it as a deleted
    /// record and serves no metadata for it.
    pub deleted: bool,
}

/// How one page of a list is read from Thoth's API: the works after a
/// position, oldest change first, up to an optional time.
///
/// The repository's order is `updatedAtWithRelations`, then work ID. A page
/// continues from the last work the previous one read, never from a row
/// number, so a work that does not change is never skipped when others are
/// updated during a harvest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PageRead {
    after: OaiWorkCursor,
    /// Leaves out works updated at or after this time: the second after
    /// `until`, because a datestamp is an update time cut to whole seconds.
    /// The OAI-PMH core checks every header against the window again.
    updated_before: Option<Timestamp>,
}

impl PageRead {
    /// `after` is the position a resumption token carried. A list starts
    /// there or at the window's `from`, whichever is later, so a token can
    /// never move a read to before `from`; with neither, at the beginning.
    ///
    /// `None` means the request selects nothing and nothing is read: a
    /// `from` in the future, or an `until` before the first possible update.
    /// A bound that Thoth's API cannot carry is never dropped in a way that
    /// widens the read.
    fn new(
        window: Option<&DatestampWindow>,
        after: Option<OaiWorkCursor>,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Option<Self> {
        let timestamp = |value: chrono::DateTime<chrono::Utc>| {
            Timestamp::parse_from_rfc3339(&value.to_rfc3339()).ok()
        };
        let start = OaiWorkCursor::start();

        let from = match window.and_then(|window| window.from) {
            None => start,
            // No work was updated in the future (a day allows for clocks).
            Some(from) if from > now + chrono::Duration::days(1) => return None,
            // Every work updated at `from` or later comes after this. A
            // `from` the API cannot carry is here before every work.
            Some(from) => timestamp(from).map_or(start, |from| OaiWorkCursor {
                updated_at_with_relations: from,
                work_id: Uuid::nil(),
            }),
        };
        let updated_before = match window.and_then(|window| window.until) {
            None => None,
            Some(until) => match until
                .checked_add_signed(chrono::Duration::seconds(1))
                .and_then(timestamp)
            {
                Some(before) if before <= start.updated_at_with_relations => return None,
                Some(before) => Some(before),
                // Not sendable: before every work, or after all of them.
                None if until < now => return None,
                None => None,
            },
        };
        Some(Self {
            after: after.map_or(from, |after| after.max(from)),
            updated_before,
        })
    }
}

impl OaiService {
    pub(crate) fn new(public_url: String, gql_endpoint: String, export_url: String) -> Self {
        Self {
            public_url,
            export_url,
            thoth_client: Arc::new(ThothClient::new(gql_endpoint)),
            export_client: Client::new(),
            delegated_record_cache: Arc::new(Mutex::new(DelegatedRecordCache::default())),
        }
    }

    pub(crate) fn repository_url(&self) -> String {
        self.public_url.trim_end_matches('/').to_string()
    }

    /// The publishers whose works this repository exposes: those whose
    /// package grants `OAI_PMH` and that have the `OAI_PMH` distribution
    /// platform enabled. Thoth's API decides; this is read on every request,
    /// so a publisher that stops qualifying disappears at once.
    ///
    /// Every read of works goes through this list. It is never replaced by
    /// "no filter": Thoth's API reads an empty or absent publisher list as
    /// every publisher.
    async fn exposed_publishers(&self) -> ThothResult<Vec<Publisher>> {
        self.thoth_client.get_oai_pmh_publishers().await
    }

    /// The earliest datestamp of an exposed record, or `None` while the
    /// repository exposes nothing.
    pub(crate) async fn earliest(&self) -> ThothResult<Option<Timestamp>> {
        let publishers = self.exposed_publisher_ids(None).await?;
        if publishers.is_empty() {
            return Ok(None);
        }
        self.thoth_client
            .get_oai_earliest_works_updated(publishers)
            .await
    }

    /// The latest datestamp of an exposed record, or `None` while the
    /// repository exposes nothing.
    pub(crate) async fn latest(&self) -> ThothResult<Option<Timestamp>> {
        let publishers = self.exposed_publisher_ids(None).await?;
        if publishers.is_empty() {
            return Ok(None);
        }
        self.thoth_client
            .get_oai_latest_works_updated(publishers)
            .await
    }

    /// One set per distinct set specification of the exposed publishers. Two
    /// publishers whose names reduce to the same specification share one
    /// set, which then selects the records of both.
    pub(crate) async fn list_sets(&self) -> ThothResult<Vec<SetRecord>> {
        let mut sets: Vec<SetRecord> = Vec::new();
        for publisher in self.exposed_publishers().await? {
            let spec = Self::set_spec(&publisher.publisher_name);
            if sets.iter().any(|set| set.spec == spec) {
                continue;
            }
            sets.push(SetRecord {
                spec,
                name: publisher.publisher_name,
            });
        }
        Ok(sets)
    }

    /// The exposed work behind an identifier.
    ///
    /// Fails with [`ThothError::EntityNotFound`] when the work does not
    /// exist, has a status the repository does not serve, has no licence
    /// Thoth recognises as open, or belongs to a publisher that is not
    /// exposed: the four are deliberately indistinguishable to a harvester.
    /// A withdrawn, openly licensed work of an exposed publisher is
    /// returned, marked deleted.
    pub(crate) async fn get_exposed_work(&self, work_id: Uuid) -> ThothResult<ExposedWork> {
        let scope = self
            .thoth_client
            .get_oai_work_scope(work_id)
            .await
            .map_err(Self::missing_work_as_not_found)?;
        let deleted = match scope.status {
            OaiWorkStatus::Live => false,
            OaiWorkStatus::Withdrawn => true,
            OaiWorkStatus::NotServed => return Err(ThothError::EntityNotFound),
        };
        if !scope.license_is_open {
            return Err(ThothError::EntityNotFound);
        }
        let publisher = self
            .exposed_publishers()
            .await?
            .into_iter()
            .find(|publisher| publisher.publisher_id == scope.publisher_id)
            .ok_or(ThothError::EntityNotFound)?;
        Ok(ExposedWork {
            set_spec: Self::set_spec(&publisher.publisher_name),
            datestamp: scope.updated_at_with_relations,
            deleted,
        })
    }

    /// The exposed work behind an identifier, for `GetRecord`'s header.
    ///
    /// Also drops any cached export of the work that was rendered before its
    /// current datestamp, so the metadata read that follows is fresh.
    pub(crate) async fn get_record(&self, work_id: Uuid) -> ThothResult<ExposedWork> {
        let work = self.get_exposed_work(work_id).await?;
        if let Ok(mut cache) = self.delegated_record_cache.lock() {
            cache.retain_current(work_id, work.datestamp);
        }
        Ok(work)
    }

    /// The metadata of one record, for a caller that holds only its
    /// identifier.
    ///
    /// A cached export is served as it is: it was stored by a gated read (a
    /// list batch, or this method) and [`Self::get_record`] has dropped it if
    /// it was stale. Without one, the work goes through the gate again
    /// before anything is exported.
    pub(crate) async fn get_record_metadata(
        &self,
        work_id: Uuid,
        metadata_prefix: MetadataPrefix,
    ) -> ThothResult<String> {
        let cache_key = (work_id, metadata_prefix.as_str());
        let cached = self
            .delegated_record_cache
            .lock()
            .ok()
            .and_then(|cache| cache.get_any(&cache_key));
        if let Some(record) = cached {
            return Ok(record);
        }
        let work = self.get_exposed_work(work_id).await?;
        if work.deleted {
            return Err(ThothError::EntityNotFound);
        }
        self.get_metadata(work_id, work.datestamp, metadata_prefix)
            .await
    }

    /// The number of records a list without a datestamp window holds, for
    /// `completeListSize`: Thoth's API counts the openly licensed works of
    /// the exposed publishers. Paging does not depend on it.
    pub(crate) async fn list_source_count(
        &self,
        metadata_prefix: MetadataPrefix,
        set_spec: Option<&str>,
    ) -> ThothResult<i64> {
        let publishers = self.exposed_publisher_ids(set_spec).await?;
        if publishers.is_empty() {
            return Ok(0);
        }
        let publishers = Some(publishers);
        if metadata_prefix == MetadataPrefix::MarcXml {
            self.thoth_client.get_oai_book_count(publishers).await
        } else {
            self.thoth_client.get_oai_work_count(publishers).await
        }
    }

    /// One batch of a list: up to `limit` openly licensed works after
    /// `after`, oldest change first.
    ///
    /// A work without a licence Thoth recognises as open is not in the
    /// repository for any package, withdrawn or not. Thoth's API is asked
    /// for open works only (`licenseIsOpen: true`), and every work it
    /// returns is checked again here, so one never reaches a header even if
    /// the API did not apply the filter. Should that check drop a work, the
    /// batch is topped up from the pages that follow, because the OAI-PMH
    /// core reads a batch shorter than `limit` as the end of the list.
    pub(crate) async fn list_source_batch(
        &self,
        metadata_prefix: MetadataPrefix,
        set_spec: Option<&str>,
        window: Option<&DatestampWindow>,
        after: Option<OaiWorkCursor>,
        limit: i64,
    ) -> ThothResult<Vec<Work>> {
        let publishers = self.exposed_publisher_ids(set_spec).await?;
        if publishers.is_empty() {
            return Ok(Vec::new());
        }
        let Some(mut read) = PageRead::new(window, after, chrono::Utc::now()) else {
            return Ok(Vec::new());
        };
        let wanted = usize::try_from(limit).unwrap_or(0);
        let mut batch: Vec<Work> = Vec::new();
        while batch.len() < wanted {
            let parameters = Self::query_parameters();
            let page = if metadata_prefix == MetadataPrefix::MarcXml {
                self.thoth_client
                    .get_oai_books(
                        Some(publishers.clone()),
                        limit,
                        parameters,
                        read.after,
                        read.updated_before,
                    )
                    .await?
            } else {
                self.thoth_client
                    .get_oai_works(
                        Some(publishers.clone()),
                        limit,
                        parameters,
                        read.after,
                        read.updated_before,
                    )
                    .await?
            };
            let page_len = page.len();
            let Some(last) = page.last() else {
                break;
            };
            let next = OaiWorkCursor {
                updated_at_with_relations: last.updated_at_with_relations,
                work_id: last.work_id,
            };
            batch.extend(
                page.into_iter()
                    .filter(|work| license_is_open(work.license.as_deref())),
            );
            // A page shorter than asked for is the last one; a page that
            // does not move the position forward must not be read again.
            if page_len < wanted || next <= read.after {
                break;
            }
            read.after = next;
        }
        // Works beyond `limit` are read again by the next batch, which
        // starts after the last work kept here.
        batch.truncate(wanted);
        Ok(batch)
    }

    /// The position of a work in the repository's order, as a resumption
    /// token carries it: its exact update time and its ID.
    pub(crate) fn work_cursor(work: &Work) -> String {
        format!(
            "{}|{}",
            work.updated_at_with_relations.to_rfc3339(),
            work.work_id
        )
    }

    /// Reads back [`Self::work_cursor`]. The value returns from a harvester,
    /// so anything else is refused.
    pub(crate) fn parse_work_cursor(value: &str) -> Option<OaiWorkCursor> {
        let (updated, work_id) = value.split_once('|')?;
        Some(OaiWorkCursor {
            updated_at_with_relations: Timestamp::parse_from_rfc3339(updated).ok()?,
            work_id: Uuid::parse_str(work_id).ok()?,
        })
    }

    /// The metadata of one exposed work, rendered by the export API.
    ///
    /// `datestamp` is the work's current datestamp, as the caller just read
    /// it from a gated source ([`Self::get_exposed_work`] or a list batch).
    pub(crate) async fn get_metadata(
        &self,
        work_id: Uuid,
        datestamp: Timestamp,
        metadata_prefix: MetadataPrefix,
    ) -> ThothResult<String> {
        let (specification, element_local_name, format_name): (&str, &[u8], &str) =
            match metadata_prefix {
                MetadataPrefix::OaiDc => (OAI_DC_SPEC, b"dc", "Dublin Core"),
                MetadataPrefix::OaiOpenaire => (OAI_OPENAIRE_SPEC, b"resource", "OpenAIRE"),
                MetadataPrefix::MarcXml => (MARCXML_SPEC, b"record", "MARCXML"),
            };
        self.get_delegated_record(
            work_id,
            datestamp,
            metadata_prefix,
            specification,
            element_local_name,
            format_name,
        )
        .await
    }

    pub(crate) async fn has_metadata_dissemination(
        &self,
        work_id: Uuid,
        datestamp: Timestamp,
        metadata_prefix: MetadataPrefix,
    ) -> ThothResult<bool> {
        match self.get_metadata(work_id, datestamp, metadata_prefix).await {
            Ok(_) => Ok(true),
            Err(error) if Self::is_transient_export_error(&error) => Err(error),
            Err(_) => Ok(false),
        }
    }

    async fn get_delegated_record(
        &self,
        work_id: Uuid,
        datestamp: Timestamp,
        metadata_prefix: MetadataPrefix,
        specification: &str,
        element_local_name: &[u8],
        format_name: &str,
    ) -> ThothResult<String> {
        let cache_key = (work_id, metadata_prefix.as_str());
        if let Some(record) = self.get_cached_delegated_record(&cache_key, datestamp) {
            return Ok(record);
        }

        let response = self
            .export_client
            .get(format!(
                "{}/specifications/{}/work/{}",
                self.export_url.trim_end_matches('/'),
                specification,
                work_id
            ))
            .send()
            .await
            .map_err(|error| ThothError::RequestError(error.to_string()))?;

        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|error| ThothError::RequestError(error.to_string()))?;
        if !status.is_success() {
            return Err(ThothError::RequestError(format!(
                "Export {}: {}",
                status.as_u16(),
                body
            )));
        }

        let record = Self::extract_xml_element(&body, element_local_name, format_name)?;
        self.cache_delegated_record(
            cache_key,
            DelegatedRecord {
                datestamp,
                xml: record.clone(),
            },
        );
        Ok(record)
    }

    fn get_cached_delegated_record(
        &self,
        key: &DelegatedRecordCacheKey,
        datestamp: Timestamp,
    ) -> Option<String> {
        self.delegated_record_cache
            .lock()
            .ok()
            .and_then(|cache| cache.get(key, datestamp))
    }

    fn cache_delegated_record(&self, key: DelegatedRecordCacheKey, value: DelegatedRecord) {
        if let Ok(mut cache) = self.delegated_record_cache.lock() {
            cache.insert(key, value);
        }
    }

    pub(crate) fn oai_identifier(work_id: Uuid) -> String {
        format!("{RECORD_PREFIX}:{work_id}")
    }

    pub(crate) fn parse_oai_identifier(identifier: &str) -> ThothResult<Uuid> {
        identifier
            .strip_prefix(&format!("{RECORD_PREFIX}:"))
            .ok_or(ThothError::InvalidUuid)
            .and_then(|value| Uuid::parse_str(value).map_err(|_| ThothError::InvalidUuid))
    }

    /// A datestamp in the repository's granularity: whole seconds, UTC.
    /// A fraction of a second is cut, never rounded.
    pub(crate) fn timestamp_xml(timestamp: Timestamp) -> String {
        let value = timestamp.to_rfc3339().replace("+00:00", "Z");
        match (value.find('.'), value.strip_suffix('Z')) {
            (Some(fraction), Some(_)) => format!("{}Z", &value[..fraction]),
            _ => value,
        }
    }

    /// The set specification of a publisher: its name reduced to lower-case
    /// ASCII letters, digits and `_`, with runs of spaces as single hyphens.
    ///
    /// The OAI-PMH schema allows only unreserved URI characters in a
    /// `setSpec`, so other letters are dropped rather than kept. A name with
    /// none of the allowed characters would give an empty, invalid
    /// specification, so it gets `publisher-` and the hexadecimal UTF-8 bytes
    /// of the start of its name instead. The specification depends on the
    /// name alone, so a list header and `ListSets` always agree.
    pub(crate) fn set_spec(publisher_name: &str) -> String {
        let spec = publisher_name
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric() || ch.is_whitespace() || *ch == '_')
            .collect::<String>()
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("-");
        if !spec.is_empty() {
            return spec;
        }
        let hex: String = publisher_name
            .bytes()
            .take(16)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!("publisher-{hex}")
    }

    pub(crate) fn query_parameters() -> QueryParameters {
        QueryParameters::new()
            .with_all_abstracts()
            .with_all_titles()
            .with_issues()
            .with_languages()
            .with_publications()
            .with_subjects()
            .with_fundings()
            .with_relations()
            .with_references()
    }

    /// The IDs of the exposed publishers a list request may read: all of
    /// them, or those of one set.
    ///
    /// An unknown set fails with [`ThothError::EntityNotFound`], and so does
    /// a known request that would read no publisher at all, so the answer is
    /// never empty when a set is given. With no set it may be empty: the
    /// caller must then read nothing, never "every publisher".
    async fn exposed_publisher_ids(&self, set_spec: Option<&str>) -> ThothResult<Vec<Uuid>> {
        let publishers = self.exposed_publishers().await?;
        let Some(set_spec) = set_spec else {
            return Ok(publishers
                .into_iter()
                .map(|publisher| publisher.publisher_id)
                .collect());
        };
        let ids: Vec<Uuid> = publishers
            .into_iter()
            .filter(|publisher| Self::set_spec(&publisher.publisher_name) == set_spec)
            .map(|publisher| publisher.publisher_id)
            .collect();
        if ids.is_empty() {
            return Err(ThothError::EntityNotFound);
        }
        Ok(ids)
    }

    /// Thoth's API answers a missing work with a GraphQL error, which the
    /// client reports as a request error; read it as "not found".
    fn missing_work_as_not_found(error: ThothError) -> ThothError {
        match &error {
            ThothError::RequestError(message)
                if message.contains(&ThothError::EntityNotFound.to_string()) =>
            {
                ThothError::EntityNotFound
            }
            _ => error,
        }
    }

    fn extract_xml_element(
        body: &str,
        element_local_name: &[u8],
        format_name: &str,
    ) -> ThothResult<String> {
        let mut reader = Reader::from_str(body);
        reader.config_mut().trim_text(false);
        let mut writer = Writer::new(Vec::new());
        let mut capture_depth = 0usize;
        let mut capturing = false;

        loop {
            match reader.read_event() {
                Ok(Event::Start(event)) => {
                    let is_record = event.local_name().as_ref() == element_local_name;
                    if capturing {
                        capture_depth += 1;
                        writer
                            .write_event(Event::Start(event.to_owned()))
                            .map_err(|error| {
                                ThothError::InternalError(format!(
                                    "Could not write {format_name}: {error}"
                                ))
                            })?;
                    } else if is_record {
                        capturing = true;
                        capture_depth = 1;
                        writer
                            .write_event(Event::Start(event.to_owned()))
                            .map_err(|error| {
                                ThothError::InternalError(format!(
                                    "Could not write {format_name}: {error}"
                                ))
                            })?;
                    }
                }
                Ok(Event::Empty(event)) => {
                    let is_record = event.local_name().as_ref() == element_local_name;
                    if capturing || is_record {
                        writer
                            .write_event(Event::Empty(event.to_owned()))
                            .map_err(|error| {
                                ThothError::InternalError(format!(
                                    "Could not write {format_name}: {error}"
                                ))
                            })?;
                        if is_record && !capturing {
                            return String::from_utf8(writer.into_inner()).map_err(|_| {
                                ThothError::InternalError(format!(
                                    "Could not parse {format_name} XML"
                                ))
                            });
                        }
                    }
                }
                Ok(Event::End(event)) => {
                    if capturing {
                        writer
                            .write_event(Event::End(event.to_owned()))
                            .map_err(|error| {
                                ThothError::InternalError(format!(
                                    "Could not write {format_name}: {error}"
                                ))
                            })?;
                        capture_depth -= 1;
                        if capture_depth == 0 {
                            return String::from_utf8(writer.into_inner()).map_err(|_| {
                                ThothError::InternalError(format!(
                                    "Could not parse {format_name} XML"
                                ))
                            });
                        }
                    }
                }
                Ok(Event::Text(event)) => {
                    if capturing {
                        writer
                            .write_event(Event::Text(event.to_owned()))
                            .map_err(|error| {
                                ThothError::InternalError(format!(
                                    "Could not write {format_name}: {error}"
                                ))
                            })?;
                    }
                }
                Ok(Event::CData(event)) => {
                    if capturing {
                        writer
                            .write_event(Event::CData(event.to_owned()))
                            .map_err(|error| {
                                ThothError::InternalError(format!(
                                    "Could not write {format_name}: {error}"
                                ))
                            })?;
                    }
                }
                Ok(Event::GeneralRef(event)) => {
                    if capturing {
                        writer
                            .write_event(Event::GeneralRef(event.to_owned()))
                            .map_err(|error| {
                                ThothError::InternalError(format!(
                                    "Could not write {format_name}: {error}"
                                ))
                            })?;
                    }
                }
                Ok(Event::Comment(event)) => {
                    if capturing {
                        writer
                            .write_event(Event::Comment(event.to_owned()))
                            .map_err(|error| {
                                ThothError::InternalError(format!(
                                    "Could not write {format_name}: {error}"
                                ))
                            })?;
                    }
                }
                Ok(Event::PI(event)) => {
                    if capturing {
                        writer
                            .write_event(Event::PI(event.to_owned()))
                            .map_err(|error| {
                                ThothError::InternalError(format!(
                                    "Could not write {format_name}: {error}"
                                ))
                            })?;
                    }
                }
                Ok(Event::Decl(_)) | Ok(Event::DocType(_)) => {}
                Ok(Event::Eof) => {
                    return Err(ThothError::InternalError(format!(
                        "No {format_name} element found"
                    )));
                }
                Err(error) => {
                    return Err(ThothError::InternalError(format!(
                        "Could not parse {format_name} XML: {error}"
                    )));
                }
            }
        }
    }

    fn is_transient_export_error(error: &ThothError) -> bool {
        let ThothError::RequestError(message) = error else {
            return false;
        };
        let message = message.to_ascii_lowercase();
        let has_transient_status = [429, 500, 502, 503, 504]
            .iter()
            .any(|status| message.contains(&format!("export {status}")));
        let has_network_failure = [
            "timed out",
            "timeout",
            "connection refused",
            "connection reset",
            "error sending request",
            "temporary failure",
            "dns error",
            "failed to lookup address",
        ]
        .iter()
        .any(|needle| message.contains(needle));
        has_transient_status || has_network_failure
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_spec_normalizes_publisher_name() {
        assert_eq!(
            OaiService::set_spec("Punctum Books, Inc."),
            "punctum-books-inc"
        );
        assert_eq!(
            OaiService::set_spec("Open Access_ Press"),
            "open-access_-press"
        );
    }

    #[test]
    fn set_spec_is_always_a_valid_oai_set_spec() {
        // Letters outside ASCII are not allowed in a setSpec, so they go.
        assert_eq!(OaiService::set_spec("Éditions École"), "ditions-cole");
        assert_eq!(OaiService::set_spec("Ca' Foscari"), "ca-foscari");
        // A name with no allowed character still gets a non-empty spec.
        let fallback = OaiService::set_spec("出版社");
        assert_eq!(fallback, "publisher-e587bae78988e7a4be");
        assert_eq!(OaiService::set_spec("!!!"), "publisher-212121");
        for spec in [fallback, OaiService::set_spec("Open Access_ Press")] {
            assert!(!spec.is_empty());
            assert!(spec
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'));
        }
    }

    #[test]
    fn cached_export_is_served_only_for_the_datestamp_it_was_rendered_for() {
        let work_id = Uuid::parse_str("5a08ff03-7d53-42a9-bfb5-7fc81c099c52").unwrap();
        let other_id = Uuid::parse_str("5a08ff03-7d53-42a9-bfb5-7fc81c099c53").unwrap();
        let old = Timestamp::parse_from_rfc3339("2024-01-01T00:00:00Z").unwrap();
        let new = Timestamp::parse_from_rfc3339("2024-02-01T00:00:00Z").unwrap();
        let record = |datestamp| DelegatedRecord {
            datestamp,
            xml: "<dc/>".to_string(),
        };

        let mut cache = DelegatedRecordCache::default();
        cache.insert((work_id, "oai_dc"), record(old));
        cache.insert((work_id, "marcxml"), record(new));
        cache.insert((other_id, "oai_dc"), record(old));

        assert!(cache.get(&(work_id, "oai_dc"), old).is_some());
        // The work changed since: the cached export is not served for it.
        assert!(cache.get(&(work_id, "oai_dc"), new).is_none());

        // `GetRecord` drops the work's stale exports and keeps the rest.
        cache.retain_current(work_id, new);
        assert!(cache.get_any(&(work_id, "oai_dc")).is_none());
        assert!(cache.get_any(&(work_id, "marcxml")).is_some());
        assert!(cache.get_any(&(other_id, "oai_dc")).is_some());
    }

    #[test]
    fn export_cache_stays_within_its_limit() {
        let stamp = Timestamp::parse_from_rfc3339("2024-01-01T00:00:00Z").unwrap();
        let mut cache = DelegatedRecordCache::default();
        for index in 0..(DELEGATED_RECORD_CACHE_LIMIT as u128 + 10) {
            cache.insert(
                (Uuid::from_u128(index), "oai_dc"),
                DelegatedRecord {
                    datestamp: stamp,
                    xml: String::new(),
                },
            );
        }
        assert_eq!(cache.entries.len(), DELEGATED_RECORD_CACHE_LIMIT);
        assert!(cache.get_any(&(Uuid::from_u128(0), "oai_dc")).is_none());
    }

    #[test]
    fn datestamps_are_cut_to_whole_seconds() {
        let stamp =
            |value| OaiService::timestamp_xml(Timestamp::parse_from_rfc3339(value).unwrap());
        assert_eq!(stamp("2024-01-01T10:00:00Z"), "2024-01-01T10:00:00Z");
        assert_eq!(stamp("2024-01-01T10:00:00.987654Z"), "2024-01-01T10:00:00Z");
        assert_eq!(stamp("2024-01-01T12:00:00.5+02:00"), "2024-01-01T10:00:00Z");
    }

    #[test]
    fn a_page_starts_at_the_later_of_token_and_from_and_ends_a_second_after_until() {
        let at = |value: &str| {
            chrono::DateTime::parse_from_rfc3339(value)
                .unwrap()
                .to_utc()
        };
        let stamp = |value| Timestamp::parse_from_rfc3339(value).unwrap();
        let now = at("2026-12-17T00:00:00Z");
        let window = DatestampWindow {
            from: Some(at("2024-01-10T00:00:00Z")),
            until: Some(at("2024-01-20T23:59:59Z")),
        };
        let from = OaiWorkCursor {
            updated_at_with_relations: stamp("2024-01-10T00:00:00Z"),
            work_id: Uuid::nil(),
        };
        let token = OaiWorkCursor {
            updated_at_with_relations: stamp("2024-01-15T08:00:00.123456Z"),
            work_id: Uuid::from_u128(7),
        };
        let before = Some(stamp("2024-01-21T00:00:00Z"));

        assert_eq!(
            PageRead::new(None, None, now),
            Some(PageRead {
                after: OaiWorkCursor::start(),
                updated_before: None
            })
        );
        assert_eq!(
            PageRead::new(Some(&window), None, now),
            Some(PageRead {
                after: from,
                updated_before: before
            })
        );
        // A token's position continues the list; `until` still applies.
        assert_eq!(
            PageRead::new(Some(&window), Some(token), now),
            Some(PageRead {
                after: token,
                updated_before: before
            })
        );
        // A forged token cannot move the read to before `from`.
        for forged in [
            OaiWorkCursor::start(),
            OaiWorkCursor {
                updated_at_with_relations: stamp("2024-01-09T23:59:59.999999Z"),
                work_id: Uuid::max(),
            },
        ] {
            assert_eq!(
                PageRead::new(Some(&window), Some(forged), now),
                Some(PageRead {
                    after: from,
                    updated_before: before
                })
            );
        }
        assert_eq!(
            PageRead::new(
                Some(&DatestampWindow {
                    from: None,
                    until: window.until
                }),
                None,
                now
            ),
            Some(PageRead {
                after: OaiWorkCursor::start(),
                updated_before: before
            })
        );
    }

    #[test]
    fn a_bound_the_api_cannot_carry_never_widens_the_read() {
        let at = |value: &str| {
            chrono::DateTime::parse_from_rfc3339(value)
                .unwrap()
                .to_utc()
        };
        let now = at("2026-12-17T00:00:00Z");
        let window = |from, until| DatestampWindow { from, until };
        let far_future = chrono::DateTime::<chrono::Utc>::MAX_UTC;
        let far_past = chrono::DateTime::<chrono::Utc>::MIN_UTC;
        let year_10000 = chrono::NaiveDate::from_ymd_opt(10000, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc();

        // A `from` in the future selects nothing: nothing is read.
        for from in [year_10000, far_future, at("2026-12-19T00:00:00Z")] {
            assert_eq!(
                PageRead::new(Some(&window(Some(from), None)), None, now),
                None
            );
        }
        // An `until` before any work selects nothing either.
        for until in [far_past, at("1969-12-31T23:59:58Z")] {
            assert_eq!(
                PageRead::new(Some(&window(None, Some(until))), None, now),
                None
            );
        }
        // Bounds beyond every work in the harmless direction select
        // everything, which is what the request asked for.
        assert_eq!(
            PageRead::new(Some(&window(Some(far_past), Some(far_future))), None, now),
            Some(PageRead {
                after: OaiWorkCursor::start(),
                updated_before: None
            })
        );
    }

    #[test]
    fn a_work_cursor_round_trips_to_the_microsecond_and_refuses_anything_else() {
        let cursor = OaiService::parse_work_cursor(
            "2024-03-01T10:00:00.123456+00:00|5a08ff03-7d53-42a9-bfb5-7fc81c099c52",
        )
        .expect("cursor");
        assert_eq!(
            cursor.updated_at_with_relations.to_rfc3339(),
            "2024-03-01T10:00:00.123456+00:00"
        );
        assert_eq!(
            cursor.work_id,
            Uuid::parse_str("5a08ff03-7d53-42a9-bfb5-7fc81c099c52").unwrap()
        );
        for invalid in [
            "",
            "50",
            "2024-03-01T10:00:00Z",
            "2024-03-01T10:00:00Z|not-a-uuid",
            "yesterday|5a08ff03-7d53-42a9-bfb5-7fc81c099c52",
        ] {
            assert!(
                OaiService::parse_work_cursor(invalid).is_none(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn oai_identifier_round_trip() {
        let work_id = Uuid::parse_str("5a08ff03-7d53-42a9-bfb5-7fc81c099c52").unwrap();
        let identifier = OaiService::oai_identifier(work_id);

        assert_eq!(
            OaiService::parse_oai_identifier(&identifier).unwrap(),
            work_id
        );
    }

    #[test]
    fn extract_xml_element_returns_record_element() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<collection xmlns="http://www.loc.gov/MARC21/slim">
  <record>
    <leader>00000nam a2200000 i 4500</leader>
    <controlfield tag="001">123</controlfield>
  </record>
</collection>"#;
        let record = OaiService::extract_xml_element(xml, b"record", "MARCXML").unwrap();

        assert!(record.starts_with("<record"));
        assert!(record.contains("<leader>00000nam a2200000 i 4500</leader>"));
        assert!(record.contains("<controlfield tag=\"001\">123</controlfield>"));
        assert!(!record.contains("<collection"));
    }

    #[test]
    fn parse_oai_identifier_requires_exact_prefix() {
        assert!(OaiService::parse_oai_identifier(
            "oai:another.repo:5a08ff03-7d53-42a9-bfb5-7fc81c099c52"
        )
        .is_err());
    }
}
