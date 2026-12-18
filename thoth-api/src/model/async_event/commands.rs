//! Staff commands of the emission functions (R1, spec sections 5.4 and 12). Each command commits
//! its `async_route_command` row first, as the first-lock rule requires, and then runs one SQL
//! function as a single autocommit statement on a pooled connection that holds nothing else.

use diesel::pg::PgConnection;
use diesel::sql_types::{Bool, Nullable, Text};
use diesel::{Connection, QueryableByName, RunQueryDsl};
use serde::Deserialize;
use thoth_errors::{ThothError, ThothResult};

use crate::db::PgPool;
use crate::model::Uuid;

#[derive(QueryableByName)]
struct Json {
    #[diesel(sql_type = Text)]
    value: String,
}

#[derive(QueryableByName)]
struct Maybe {
    #[diesel(sql_type = Nullable<Text>)]
    value: Option<String>,
}

/// What a command answered, as stored on its row.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct EmissionOutcome {
    pub outcome: String,
    pub code: Option<String>,
    pub retryable: Option<bool>,
    #[serde(default)]
    pub result: serde_json::Value,
}

/// One kind's emission state for `asyncEmissionState`.
#[derive(Debug, Clone, QueryableByName)]
pub struct EmissionKindState {
    #[diesel(sql_type = Text)]
    pub event_kind: String,
    #[diesel(sql_type = Bool)]
    pub emission_enabled: bool,
    #[diesel(sql_type = Bool)]
    pub floor_set: bool,
    #[diesel(sql_type = Bool)]
    pub floor_settled: bool,
    #[diesel(sql_type = Bool)]
    pub emitter_installed: bool,
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    pub uncovered_gaps: i64,
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    pub inbox_depth_capped: i64,
    #[diesel(sql_type = Nullable<diesel::sql_types::Double>)]
    pub oldest_inbox_age_seconds: Option<f64>,
}

/// The audit fields every command carries.
#[derive(Debug, Clone)]
pub struct Audit<'a> {
    pub request_id: Uuid,
    pub actor: &'a str,
    pub authority: &'a str,
    pub reason: &'a str,
}

pub const INBOX_DEPTH_CAP: i64 = 10_000;

fn internal(error: diesel::result::Error) -> ThothError {
    ThothError::InternalError(error.to_string())
}

fn json_arg(value: &serde_json::Value) -> String {
    value.to_string()
}

/// Commit the command row (or find the earlier one of the same request) and return its id, or the
/// refusal when the request id was used with different input.
fn open_command(
    connection: &mut PgConnection,
    kind: &str,
    request_id: Uuid,
    actor: &str,
    authority: &str,
    reason: &str,
    input: &serde_json::Value,
) -> Result<Uuid, EmissionOutcome> {
    let refused = |code: &str| EmissionOutcome {
        outcome: "REFUSED".into(),
        code: Some(code.into()),
        retryable: Some(false),
        result: serde_json::Value::Null,
    };
    if authority.trim().is_empty() || reason.trim().is_empty() || reason.chars().count() > 2000 {
        return Err(refused("ASYNC_ROUTE_REASON_INVALID"));
    }
    let insert = diesel::sql_query(
        "INSERT INTO async_route_command (request_id, command_kind, actor, authority, reason, input, input_digest) \
         VALUES ($1::uuid, $2::async_route_command_kind, $3, $4, $5, $6::jsonb, md5($6)) \
         ON CONFLICT (request_id) DO NOTHING RETURNING command_id::text AS value",
    )
    .bind::<Text, _>(request_id.to_string())
    .bind::<Text, _>(kind)
    .bind::<Text, _>(actor)
    .bind::<Text, _>(authority)
    .bind::<Text, _>(reason)
    .bind::<Text, _>(json_arg(input))
    .load::<Json>(connection)
    .map_err(|_| refused("ASYNC_ROUTE_COMMAND_UNAVAILABLE"))?;
    if let Some(row) = insert.into_iter().next() {
        return row
            .value
            .parse()
            .map_err(|_| refused("ASYNC_ROUTE_COMMAND_UNAVAILABLE"));
    }
    let same = diesel::sql_query(
        "SELECT command_id::text AS value FROM async_route_command \
          WHERE request_id = $1::uuid AND input_digest = md5($2) AND command_kind = $3::async_route_command_kind",
    )
    .bind::<Text, _>(request_id.to_string())
    .bind::<Text, _>(json_arg(input))
    .bind::<Text, _>(kind)
    .load::<Json>(connection)
    .map_err(|_| refused("ASYNC_ROUTE_COMMAND_UNAVAILABLE"))?;
    match same.into_iter().next() {
        Some(row) => Ok(row
            .value
            .parse()
            .map_err(|_| refused("ASYNC_ROUTE_COMMAND_UNAVAILABLE"))?),
        None => Err(refused("ASYNC_ROUTE_REQUEST_CONFLICT")),
    }
}

/// Turns the answer of a control function into its outcome. A key that was not granted in time and
/// a bound that was hit are recorded on the command row as retryable refusals (`ROUTE_BUSY`,
/// `ROUTE_DEADLINE`, spec 6.5 and 12.1); any other SQL error stays an internal error and leaves
/// the row undecided, so a retry with the same request id runs again.
fn decide(
    connection: &mut PgConnection,
    command: Uuid,
    answer: diesel::QueryResult<Json>,
) -> ThothResult<EmissionOutcome> {
    match answer {
        Ok(row) => parse(&row.value),
        Err(error) => {
            let text = error.to_string();
            let code = if text.contains("ASYNC_ROUTE_KEY_BUSY")
                || text.contains("lock timeout")
                || text.contains("could not obtain lock")
            {
                "ROUTE_BUSY"
            } else if text.contains("statement timeout") || text.contains("transaction timeout") {
                "ROUTE_DEADLINE"
            } else {
                return Err(internal(error));
            };
            let stored = diesel::sql_query(
                "SELECT async_command_finish($1::uuid, 'REFUSED', $2, true, NULL)::text AS value",
            )
            .bind::<Text, _>(command.to_string())
            .bind::<Text, _>(code)
            .get_result::<Json>(connection)
            .map_err(internal)?;
            parse(&stored.value)
        }
    }
}

fn parse(text: &str) -> ThothResult<EmissionOutcome> {
    serde_json::from_str(text).map_err(|error| ThothError::InternalError(error.to_string()))
}

/// `asyncSwitchEmission`: the switch, then the arm after a start, each a command of its own (the
/// arm's request id is derived from the switch's, so a retried mutation finds both outcomes).
pub fn switch_emission(
    pool: &PgPool,
    audit: &Audit,
    kinds: &[String],
    enabled: bool,
    gap_authority: Option<&str>,
) -> ThothResult<EmissionOutcome> {
    let Audit {
        request_id,
        actor,
        authority,
        reason,
    } = audit.clone();
    let input =
        serde_json::json!({"kinds": kinds, "enabled": enabled, "gap_authority": gap_authority});
    let mut connection = pool
        .get()
        .map_err(|error| ThothError::InternalError(error.to_string()))?;
    let command = match open_command(
        &mut connection,
        "SWITCH_EMISSION",
        request_id,
        actor,
        authority,
        reason,
        &input,
    ) {
        Ok(id) => id,
        Err(refusal) => return Ok(refusal),
    };
    let text = diesel::sql_query(
        "SELECT async_event_emission_switch($1::text[], $2, $3, $4, $5, $6, $7::uuid)::text AS value",
    )
    .bind::<diesel::sql_types::Array<Text>, _>(kinds.to_vec())
    .bind::<Bool, _>(enabled)
    .bind::<Text, _>(actor)
    .bind::<Text, _>(authority)
    .bind::<Text, _>(reason)
    .bind::<Nullable<Text>, _>(gap_authority.map(str::to_owned))
    .bind::<Text, _>(command.to_string())
    .get_result::<Json>(&mut connection);
    let switched = decide(&mut connection, command, text)?;
    if !enabled || switched.outcome != "APPLIED" {
        return Ok(switched);
    }
    let arm_request = diesel::sql_query("SELECT uuid_generate_v5($1::uuid, 'arm')::text AS value")
        .bind::<Text, _>(request_id.to_string())
        .get_result::<Json>(&mut connection)
        .map_err(internal)?
        .value
        .parse::<Uuid>()
        .map_err(|error| ThothError::InternalError(error.to_string()))?;
    let arm_input = serde_json::json!({"kinds": kinds});
    let arm_command = match open_command(
        &mut connection,
        "ARM_EMISSION",
        arm_request,
        actor,
        authority,
        reason,
        &arm_input,
    ) {
        Ok(id) => id,
        Err(refusal) => return Ok(refusal),
    };
    let text = diesel::sql_query(
        "SELECT async_event_emission_arm($1::text[], $2, $3, $4, $5::uuid)::text AS value",
    )
    .bind::<diesel::sql_types::Array<Text>, _>(kinds.to_vec())
    .bind::<Text, _>(actor)
    .bind::<Text, _>(authority)
    .bind::<Text, _>(reason)
    .bind::<Text, _>(arm_command.to_string())
    .get_result::<Json>(&mut connection);
    decide(&mut connection, arm_command, text)
}

/// `asyncRecordEmissionGap`.
pub fn record_gap(
    pool: &PgPool,
    audit: &Audit,
    kinds: &[String],
    cause: &str,
    from_at: &str,
) -> ThothResult<EmissionOutcome> {
    let Audit {
        request_id,
        actor,
        authority,
        reason,
    } = audit.clone();
    let input = serde_json::json!({"kinds": kinds, "cause": cause, "from_at": from_at});
    let mut connection = pool
        .get()
        .map_err(|error| ThothError::InternalError(error.to_string()))?;
    let command = match open_command(
        &mut connection,
        "RECORD_EMISSION_GAP",
        request_id,
        actor,
        authority,
        reason,
        &input,
    ) {
        Ok(id) => id,
        Err(refusal) => return Ok(refusal),
    };
    let text = diesel::sql_query(
        "SELECT async_event_record_emission_gap($1::text[], $2, $3::timestamptz, $4, $5, $6, $7::uuid)::text AS value",
    )
    .bind::<diesel::sql_types::Array<Text>, _>(kinds.to_vec())
    .bind::<Text, _>(cause)
    .bind::<Text, _>(from_at)
    .bind::<Text, _>(actor)
    .bind::<Text, _>(authority)
    .bind::<Text, _>(reason)
    .bind::<Text, _>(command.to_string())
    .get_result::<Json>(&mut connection);
    decide(&mut connection, command, text)
}

/// `asyncCloseEmissionGap`.
pub fn close_gap(
    pool: &PgPool,
    audit: &Audit,
    gap_id: Uuid,
    assertion: bool,
) -> ThothResult<EmissionOutcome> {
    let Audit {
        request_id,
        actor,
        authority,
        reason,
    } = audit.clone();
    let input = serde_json::json!({"gap_id": gap_id.to_string(), "assertion": assertion});
    let mut connection = pool
        .get()
        .map_err(|error| ThothError::InternalError(error.to_string()))?;
    let command = match open_command(
        &mut connection,
        "CLOSE_EMISSION_GAP",
        request_id,
        actor,
        authority,
        reason,
        &input,
    ) {
        Ok(id) => id,
        Err(refusal) => return Ok(refusal),
    };
    let text = diesel::sql_query(
        "SELECT async_event_close_emission_gap($1::uuid, $2, $3, $4, $5, $6::uuid)::text AS value",
    )
    .bind::<Text, _>(gap_id.to_string())
    .bind::<Text, _>(actor)
    .bind::<Text, _>(authority)
    .bind::<Text, _>(reason)
    .bind::<Bool, _>(assertion)
    .bind::<Text, _>(command.to_string())
    .get_result::<Json>(&mut connection);
    decide(&mut connection, command, text)
}

/// `asyncReemitWorkEvents`: an ordinary emitting transaction, audited by its own command row.
pub fn reemit_work(
    pool: &PgPool,
    audit: &Audit,
    work_ids: &[Uuid],
) -> ThothResult<EmissionOutcome> {
    let Audit {
        request_id,
        actor,
        authority,
        reason,
    } = audit.clone();
    let ids: Vec<String> = work_ids.iter().map(Uuid::to_string).collect();
    let input = serde_json::json!({"work_ids": ids});
    let mut connection = pool
        .get()
        .map_err(|error| ThothError::InternalError(error.to_string()))?;
    let command = match open_command(
        &mut connection,
        "REEMIT_WORK_EVENTS",
        request_id,
        actor,
        authority,
        reason,
        &input,
    ) {
        Ok(id) => id,
        Err(refusal) => return Ok(refusal),
    };
    // One transaction: lock the command row (a duplicate of the request waits here and then reads
    // the stored outcome), run the re-emission under a savepoint, and record the outcome with it.
    let uuids: Vec<uuid::Uuid> = work_ids.iter().map(|id| id.into_inner()).collect();
    let stored = connection
        .transaction::<String, diesel::result::Error, _>(|conn| {
            let locked = diesel::sql_query(
                "SELECT CASE WHEN outcome IS NULL THEN NULL ELSE jsonb_build_object('outcome', outcome, \
                 'code', outcome_code, 'retryable', retryable, 'result', result)::text END AS value \
                 FROM async_route_command WHERE command_id = $1::uuid FOR UPDATE",
            )
            .bind::<Text, _>(command.to_string())
            .get_result::<Maybe>(conn)?
            .value;
            if let Some(stored) = locked {
                return Ok(stored);
            }
            let attempt = conn.transaction::<serde_json::Value, diesel::result::Error, _>(|inner| {
                let row = diesel::sql_query(
                    "SELECT async_event_reemit_work($1::uuid[])::text AS value",
                )
                .bind::<diesel::sql_types::Array<diesel::sql_types::Uuid>, _>(uuids.clone())
                .get_result::<Json>(inner)?;
                Ok(serde_json::from_str(&row.value).unwrap_or_default())
            });
            let (outcome, code, result) = match attempt {
                Ok(result) => ("APPLIED", "OK", result),
                Err(error) => {
                    let text = error.to_string();
                    if text.contains("EMISSION_DISABLED") {
                        ("REFUSED", "EMISSION_DISABLED", serde_json::Value::Null)
                    } else if text.contains("EMISSION_REEMIT_TOO_MANY") {
                        ("REFUSED", "EMISSION_REEMIT_TOO_MANY", serde_json::Value::Null)
                    } else {
                        // Transient or unknown: leave the row undecided so a retry runs again.
                        return Err(error);
                    }
                }
            };
            let text = diesel::sql_query(
                "SELECT async_command_finish($1::uuid, $2, $3, false, $4::jsonb)::text AS value",
            )
            .bind::<Text, _>(command.to_string())
            .bind::<Text, _>(outcome)
            .bind::<Text, _>(code)
            .bind::<Text, _>(result.to_string())
            .get_result::<Json>(conn)?;
            Ok(text.value)
        })
        .map_err(internal)?;
    parse(&stored)
}

/// `asyncEmissionState`: flags, floor, emitter, uncovered gaps and the capped inbox depth.
pub fn emission_state(pool: &PgPool) -> ThothResult<Vec<EmissionKindState>> {
    let mut connection = pool
        .get()
        .map_err(|error| ThothError::InternalError(error.to_string()))?;
    diesel::sql_query(format!(
        "SELECT k.event_kind AS event_kind, k.emission_enabled AS emission_enabled, \
                (k.emission_floor_xid IS NOT NULL) AS floor_set, \
                (k.emission_floor_xid IS NOT NULL AND pg_snapshot_xmin(pg_current_snapshot()) >= k.emission_floor_xid) AS floor_settled, \
                async_event_emitter_installed(k.event_kind) AS emitter_installed, \
                (SELECT count(*) FROM async_emission_gap g WHERE g.event_kind = k.event_kind AND g.covered_at IS NULL) AS uncovered_gaps, \
                (SELECT count(*) FROM (SELECT 1 FROM async_event_inbox i WHERE i.event_kind = k.event_kind LIMIT {INBOX_DEPTH_CAP}) c) AS inbox_depth_capped, \
                (SELECT extract(epoch FROM clock_timestamp() - min(i.created_at))::float8 FROM async_event_inbox i WHERE i.event_kind = k.event_kind) AS oldest_inbox_age_seconds \
           FROM async_event_kind k ORDER BY k.event_kind"
    ))
    .load::<EmissionKindState>(&mut connection)
    .map_err(internal)
}

/// `async_event_set_emission_versions` (spec 5.5): the producer emission set of a kind.
pub fn set_emission_versions(
    pool: &PgPool,
    audit: &Audit,
    kind: &str,
    versions: &[i16],
) -> ThothResult<EmissionOutcome> {
    let Audit {
        request_id,
        actor,
        authority,
        reason,
    } = audit.clone();
    let input = serde_json::json!({"kind": kind, "versions": versions});
    let mut connection = pool
        .get()
        .map_err(|error| ThothError::InternalError(error.to_string()))?;
    let command = match open_command(
        &mut connection,
        "SET_EMISSION_VERSIONS",
        request_id,
        actor,
        authority,
        reason,
        &input,
    ) {
        Ok(id) => id,
        Err(refusal) => return Ok(refusal),
    };
    let text = diesel::sql_query(
        "SELECT async_event_set_emission_versions($1, $2::smallint[], $3, $4, $5, $6::uuid)::text AS value",
    )
    .bind::<Text, _>(kind)
    .bind::<diesel::sql_types::Array<diesel::sql_types::SmallInt>, _>(versions.to_vec())
    .bind::<Text, _>(actor)
    .bind::<Text, _>(authority)
    .bind::<Text, _>(reason)
    .bind::<Text, _>(command.to_string())
    .get_result::<Json>(&mut connection);
    decide(&mut connection, command, text)
}
