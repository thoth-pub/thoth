//! The asynchronous detector (spec 7.1): one pass over the inbox, one transaction per pair, then the
//! inbox delete in a transaction of its own. It takes no routing key and locks no business row.

use diesel::sql_types::{BigInt, Text};
use diesel::{QueryableByName, RunQueryDsl};
use thoth_errors::{ThothError, ThothResult};

use crate::db::PgPool;

/// Inbox read batch (spec 6.5).
pub const INBOX_BATCH: i64 = 500;
/// Attempts per pair per pass (spec 6.5).
pub const PAIR_ATTEMPTS: usize = 3;

#[derive(QueryableByName)]
struct InboxRow {
    #[diesel(sql_type = Text)]
    event_id: String,
    #[diesel(sql_type = Text)]
    event_kind: String,
    #[diesel(sql_type = BigInt)]
    routing_generation: i64,
}

#[derive(QueryableByName)]
struct Text1 {
    #[diesel(sql_type = Text)]
    value: String,
}

/// What one pass did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DetectorStats {
    pub events_read: usize,
    pub pairs_classified: usize,
    pub pairs_left: usize,
    pub inbox_deleted: usize,
}

fn internal(error: diesel::result::Error) -> ThothError {
    ThothError::InternalError(error.to_string())
}

/// One pass. The position is kept in memory only; the next pass starts again from the beginning.
pub fn run_once(pool: &PgPool, worker_name: &str) -> ThothResult<DetectorStats> {
    let mut connection = pool
        .get()
        .map_err(|error| ThothError::InternalError(error.to_string()))?;
    let mut stats = DetectorStats::default();
    let mut run: Option<String> = None;
    let mut cursor: (String, i64, String) = (
        String::new(),
        i64::MIN,
        "00000000-0000-0000-0000-000000000000".to_string(),
    );
    loop {
        let rows = diesel::sql_query(
            "SELECT event_id::text AS event_id, event_kind, routing_generation FROM async_event_inbox \
              WHERE (event_kind, routing_generation, event_id) > ($1, $2, $3::uuid) \
              ORDER BY event_kind, routing_generation, event_id LIMIT $4",
        )
        .bind::<Text, _>(&cursor.0)
        .bind::<BigInt, _>(cursor.1)
        .bind::<Text, _>(&cursor.2)
        .bind::<BigInt, _>(INBOX_BATCH)
        .load::<InboxRow>(&mut connection)
        .map_err(internal)?;
        if rows.is_empty() {
            return Ok(stats);
        }
        for row in &rows {
            stats.events_read += 1;
            let routes = diesel::sql_query(
                "SELECT route_key AS value FROM async_route_epoch \
                  WHERE consumed_event_kind = $1 AND activation_generation <= $2 \
                    AND (deactivation_generation IS NULL OR $2 < deactivation_generation) ORDER BY route_key",
            )
            .bind::<Text, _>(&row.event_kind)
            .bind::<BigInt, _>(row.routing_generation)
            .load::<Text1>(&mut connection)
            .map_err(internal)?;
            for route in routes {
                let marked = diesel::sql_query(
                    "SELECT event_id::text AS value FROM async_route_pair \
                      WHERE event_id = $1::uuid AND route_key = $2 AND classified_at IS NOT NULL",
                )
                .bind::<Text, _>(&row.event_id)
                .bind::<Text, _>(&route.value)
                .load::<Text1>(&mut connection)
                .map_err(internal)?;
                if !marked.is_empty() {
                    continue;
                }
                if run.is_none() {
                    // inserted and committed on its own when the run finds its first pair to write
                    let id = diesel::sql_query(
                        "INSERT INTO async_detector_run (run_kind, worker_name) VALUES ('ASYNC', $1) \
                         RETURNING run_id::text AS value",
                    )
                    .bind::<Text, _>(worker_name)
                    .get_result::<Text1>(&mut connection)
                    .map_err(internal)?;
                    run = Some(id.value);
                }
                let mut done = false;
                for _ in 0..PAIR_ATTEMPTS {
                    let answer = diesel::sql_query(
                        "SELECT async_detector_pair($1::uuid, $2, $3::uuid) AS value",
                    )
                    .bind::<Text, _>(&row.event_id)
                    .bind::<Text, _>(&route.value)
                    .bind::<Text, _>(run.as_deref().unwrap_or_default())
                    .get_result::<Text1>(&mut connection);
                    if answer.is_ok() {
                        done = true;
                        break;
                    }
                }
                if done {
                    stats.pairs_classified += 1;
                } else {
                    stats.pairs_left += 1;
                }
            }
            let deleted =
                diesel::sql_query("SELECT async_detector_delete_inbox($1::uuid)::text AS value")
                    .bind::<Text, _>(&row.event_id)
                    .get_result::<Text1>(&mut connection);
            if matches!(deleted, Ok(ref v) if v.value == "true") {
                stats.inbox_deleted += 1;
            }
        }
        let last = rows.last().expect("a non-empty batch");
        cursor = (
            last.event_kind.clone(),
            last.routing_generation,
            last.event_id.clone(),
        );
    }
}
