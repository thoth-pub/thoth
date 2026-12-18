//! Staff commands of Release R slice R2 (spec sections 6, 8 and 12): register a route, create a
//! revision, open, close and transition an epoch, withdraw a revision, retire a route.
//!
//! Every command commits its `async_route_command` row first (spec 6.2), then runs one SQL
//! function as one autocommit statement. A control that fails to get a tried lock, or finds that
//! `K(route)` changed, retries up to five times with the waits of spec 6.5 and then records a
//! committed retryable `ROUTE_BUSY` refusal.

use std::thread::sleep;
use std::time::Duration;

use diesel::pg::PgConnection;
use diesel::sql_types::{Array, Integer, Nullable, SmallInt, Text};
use diesel::{QueryableByName, RunQueryDsl};
use rand::Rng;
use thoth_errors::{ThothError, ThothResult};

use crate::db::PgPool;
use crate::model::async_event::commands::{Audit, EmissionOutcome};
use crate::model::Uuid;

/// Attempts of a control, and of the other members (spec 6.5).
pub const CONTROL_ATTEMPTS: usize = 5;
/// Millisecond ranges of the four waits between five attempts (spec 6.5).
pub const BACKOFF_MS: [(u64, u64); 4] = [(100, 200), (200, 400), (400, 800), (800, 1600)];
/// How long a control's intent keeps the materializer away from the route (spec 6.7).
pub const INTENT_SECONDS: i64 = 15;

#[derive(QueryableByName)]
struct Json {
    #[diesel(sql_type = Text)]
    value: String,
}

#[derive(QueryableByName)]
struct Kinds {
    #[diesel(sql_type = Array<Text>)]
    value: Vec<String>,
}

/// The fields of a revision's semantic signature (spec 4.4).
#[derive(Debug, Clone)]
pub struct RevisionSpec<'a> {
    pub consumed_event_kind: &'a str,
    pub accepted_versions: &'a [i16],
    pub job_kind: &'a str,
    pub materializer_contract_version: i32,
    pub compat_policy: Option<(&'a str, i32)>,
}

fn internal(error: diesel::result::Error) -> ThothError {
    ThothError::InternalError(error.to_string())
}

fn refused(code: &str, retryable: bool) -> EmissionOutcome {
    EmissionOutcome {
        outcome: "REFUSED".into(),
        code: Some(code.into()),
        retryable: Some(retryable),
        result: serde_json::Value::Null,
    }
}

fn parse(text: &str) -> ThothResult<EmissionOutcome> {
    serde_json::from_str(text).map_err(|error| ThothError::InternalError(error.to_string()))
}

/// Commit the command row (or find the earlier one of the same request) and return its id.
/// `Err` is an answer that writes nothing: a conflicting request, an invalid reason or an unknown
/// route (spec 12.1, marked N).
fn open_command(
    connection: &mut PgConnection,
    kind: &str,
    audit: &Audit,
    route_key: Option<&str>,
    revision_id: Option<Uuid>,
    input: &serde_json::Value,
) -> Result<Uuid, EmissionOutcome> {
    if audit.authority.trim().is_empty()
        || audit.reason.trim().is_empty()
        || audit.reason.chars().count() > 2000
    {
        return Err(refused("ASYNC_ROUTE_REASON_INVALID", false));
    }
    let unavailable = || refused("ASYNC_ROUTE_COMMAND_UNAVAILABLE", true);
    if let Some(route) = route_key {
        if kind != "REGISTER_ROUTE" {
            let known = diesel::sql_query(
                "SELECT route_key AS value FROM async_route WHERE route_key = $1",
            )
            .bind::<Text, _>(route)
            .load::<Json>(connection)
            .map_err(|_| unavailable())?;
            if known.is_empty() {
                return Err(refused("ROUTE_UNKNOWN", false));
            }
        }
    }
    let digest_input = input.to_string();
    let inserted = diesel::sql_query(
        "INSERT INTO async_route_command (request_id, command_kind, route_key, revision_id, actor, authority, \
         reason, input, input_digest) \
         VALUES ($1::uuid, $2::async_route_command_kind, $3, $4::uuid, $5, $6, $7, $8::jsonb, md5($8)) \
         ON CONFLICT (request_id) DO NOTHING RETURNING command_id::text AS value",
    )
    .bind::<Text, _>(audit.request_id.to_string())
    .bind::<Text, _>(kind)
    .bind::<Nullable<Text>, _>(route_key.map(str::to_owned))
    .bind::<Nullable<Text>, _>(revision_id.map(|id| id.to_string()))
    .bind::<Text, _>(audit.actor)
    .bind::<Text, _>(audit.authority)
    .bind::<Text, _>(audit.reason)
    .bind::<Text, _>(&digest_input)
    .load::<Json>(connection)
    .map_err(|_| unavailable())?;
    if let Some(row) = inserted.into_iter().next() {
        return row.value.parse().map_err(|_| unavailable());
    }
    let same = diesel::sql_query(
        "SELECT command_id::text AS value FROM async_route_command \
          WHERE request_id = $1::uuid AND input_digest = md5($2) AND command_kind = $3::async_route_command_kind",
    )
    .bind::<Text, _>(audit.request_id.to_string())
    .bind::<Text, _>(&digest_input)
    .bind::<Text, _>(kind)
    .load::<Json>(connection)
    .map_err(|_| unavailable())?;
    match same.into_iter().next() {
        Some(row) => row.value.parse().map_err(|_| unavailable()),
        None => Err(refused("ASYNC_ROUTE_REQUEST_CONFLICT", false)),
    }
}

/// The code a failed attempt maps to, when it is one the engine retries or records.
fn retryable_lock_error(text: &str) -> Option<&'static str> {
    if text.contains("ASYNC_ROUTE_KEY_BUSY")
        || text.contains("ASYNC_ROUTE_KEYS_CHANGED")
        || text.contains("lock timeout")
        || text.contains("could not obtain lock")
    {
        Some("ROUTE_BUSY")
    } else if text.contains("statement timeout")
        || text.contains("transaction timeout")
        || text.contains("idle-in-transaction")
    {
        Some("ROUTE_DEADLINE")
    } else {
        None
    }
}

fn finish_refused(
    connection: &mut PgConnection,
    command: Uuid,
    code: &str,
) -> ThothResult<EmissionOutcome> {
    let stored = diesel::sql_query(
        "SELECT async_command_finish($1::uuid, 'REFUSED', $2, true, NULL)::text AS value",
    )
    .bind::<Text, _>(command.to_string())
    .bind::<Text, _>(code)
    .get_result::<Json>(connection)
    .map_err(internal)?;
    parse(&stored.value)
}

fn wait_before(attempt: usize) {
    let (low, high) = BACKOFF_MS[attempt.min(BACKOFF_MS.len() - 1)];
    let wait = rand::rng().random_range(low..=high);
    sleep(Duration::from_millis(wait));
}

/// Run one control: intent, `K(route)`, the SQL call, and the retry loop of spec 6.5.
fn run_control<F>(
    connection: &mut PgConnection,
    command: Uuid,
    route_key: &str,
    extra_revision: Option<Uuid>,
    mut call: F,
) -> ThothResult<EmissionOutcome>
where
    F: FnMut(&mut PgConnection, &[String]) -> diesel::QueryResult<String>,
{
    let mut last_code = "ROUTE_BUSY";
    for attempt in 0..CONTROL_ATTEMPTS {
        // the control's intent keeps the materializer off the route while the attempts run (6.7)
        diesel::sql_query(
            "INSERT INTO async_route_control_intent (route_key, until) \
             VALUES ($1, clock_timestamp() + ($2 || ' seconds')::interval) \
             ON CONFLICT (route_key) DO UPDATE SET until = EXCLUDED.until",
        )
        .bind::<Text, _>(route_key)
        .bind::<Text, _>(INTENT_SECONDS.to_string())
        .execute(connection)
        .map_err(internal)?;
        let kinds = diesel::sql_query("SELECT async_route_kinds($1, $2::uuid) AS value")
            .bind::<Text, _>(route_key)
            .bind::<Nullable<Text>, _>(extra_revision.map(|id| id.to_string()))
            .get_result::<Kinds>(connection)
            .map_err(internal)?
            .value;
        match call(connection, &kinds) {
            Ok(text) => return parse(&text),
            Err(error) => {
                let text = error.to_string();
                match retryable_lock_error(&text) {
                    Some(code) => {
                        last_code = code;
                        if attempt + 1 < CONTROL_ATTEMPTS {
                            wait_before(attempt);
                        }
                    }
                    None => return Err(internal(error)),
                }
            }
        }
    }
    finish_refused(connection, command, last_code)
}

fn connection(
    pool: &PgPool,
) -> ThothResult<diesel::r2d2::PooledConnection<diesel::r2d2::ConnectionManager<PgConnection>>> {
    pool.get()
        .map_err(|error| ThothError::InternalError(error.to_string()))
}

/// `asyncRegisterRoute`.
pub fn register_route(
    pool: &PgPool,
    audit: &Audit,
    route_key: &str,
    owning_domain: &str,
    consumer_identity: &str,
) -> ThothResult<EmissionOutcome> {
    let input = serde_json::json!({"route_key": route_key, "owning_domain": owning_domain,
                                   "consumer_identity": consumer_identity});
    let mut conn = connection(pool)?;
    let command = match open_command(&mut conn, "REGISTER_ROUTE", audit, None, None, &input) {
        Ok(id) => id,
        Err(refusal) => return Ok(refusal),
    };
    let answer =
        diesel::sql_query("SELECT async_route_register($1, $2, $3, $4, $5::uuid)::text AS value")
            .bind::<Text, _>(route_key)
            .bind::<Text, _>(owning_domain)
            .bind::<Text, _>(consumer_identity)
            .bind::<Text, _>(audit.actor)
            .bind::<Text, _>(command.to_string())
            .get_result::<Json>(&mut conn);
    match answer {
        Ok(row) => parse(&row.value),
        Err(error) => Err(internal(error)),
    }
}

/// `asyncCreateRouteRevision`.
pub fn create_revision(
    pool: &PgPool,
    audit: &Audit,
    route_key: &str,
    spec: &RevisionSpec,
) -> ThothResult<EmissionOutcome> {
    let input = serde_json::json!({
        "route_key": route_key, "consumed_event_kind": spec.consumed_event_kind,
        "accepted_versions": spec.accepted_versions, "job_kind": spec.job_kind,
        "materializer_contract_version": spec.materializer_contract_version,
        "compat_policy": spec.compat_policy.map(|(id, version)| serde_json::json!([id, version])),
    });
    let mut conn = connection(pool)?;
    let command = match open_command(
        &mut conn,
        "CREATE_REVISION",
        audit,
        Some(route_key),
        None,
        &input,
    ) {
        Ok(id) => id,
        Err(refusal) => return Ok(refusal),
    };
    let answer = diesel::sql_query(
        "SELECT async_route_create_revision($1, $2, $3::smallint[], $4, $5, $6, $7, $8, $9::uuid)::text AS value",
    )
    .bind::<Text, _>(route_key)
    .bind::<Text, _>(spec.consumed_event_kind)
    .bind::<Array<SmallInt>, _>(spec.accepted_versions.to_vec())
    .bind::<Text, _>(spec.job_kind)
    .bind::<Integer, _>(spec.materializer_contract_version)
    .bind::<Nullable<Text>, _>(spec.compat_policy.map(|(id, _)| id.to_owned()))
    .bind::<Nullable<Integer>, _>(spec.compat_policy.map(|(_, version)| version))
    .bind::<Text, _>(audit.actor)
    .bind::<Text, _>(command.to_string())
    .get_result::<Json>(&mut conn);
    match answer {
        Ok(row) => parse(&row.value),
        Err(error) => Err(internal(error)),
    }
}

fn boundary(
    pool: &PgPool,
    audit: &Audit,
    op: &str,
    route_key: &str,
    revision: Option<Uuid>,
    deployment_ref: Option<&str>,
) -> ThothResult<EmissionOutcome> {
    let kind = match op {
        "OPEN" => "OPEN_EPOCH",
        "CLOSE" => "CLOSE_EPOCH",
        _ => "TRANSITION_EPOCH",
    };
    let input = serde_json::json!({"route_key": route_key, "revision_id": revision.map(|id| id.to_string()),
                                   "deployment_ref": deployment_ref});
    let mut conn = connection(pool)?;
    let command = match open_command(&mut conn, kind, audit, Some(route_key), revision, &input) {
        Ok(id) => id,
        Err(refusal) => return Ok(refusal),
    };
    run_control(
        &mut conn,
        command,
        route_key,
        revision,
        |connection, kinds| {
            diesel::sql_query(
            "SELECT async_route_move_boundary($1, $2, $3::uuid, $4::text[], $5, $6::uuid)::text AS value",
        )
        .bind::<Text, _>(op)
        .bind::<Text, _>(route_key)
        .bind::<Nullable<Text>, _>(revision.map(|id| id.to_string()))
        .bind::<Array<Text>, _>(kinds.to_vec())
        .bind::<Nullable<Text>, _>(deployment_ref.map(str::to_owned))
        .bind::<Text, _>(command.to_string())
        .get_result::<Json>(connection)
        .map(|row| row.value)
        },
    )
}

/// `asyncOpenRouteEpoch`.
pub fn open_epoch(
    pool: &PgPool,
    audit: &Audit,
    route_key: &str,
    revision: Uuid,
    deployment_ref: &str,
) -> ThothResult<EmissionOutcome> {
    boundary(
        pool,
        audit,
        "OPEN",
        route_key,
        Some(revision),
        Some(deployment_ref),
    )
}

/// `asyncCloseRouteEpoch`.
pub fn close_epoch(pool: &PgPool, audit: &Audit, route_key: &str) -> ThothResult<EmissionOutcome> {
    boundary(pool, audit, "CLOSE", route_key, None, None)
}

/// `asyncTransitionRouteEpoch`.
pub fn transition_epoch(
    pool: &PgPool,
    audit: &Audit,
    route_key: &str,
    revision: Uuid,
    deployment_ref: &str,
) -> ThothResult<EmissionOutcome> {
    boundary(
        pool,
        audit,
        "TRANSITION",
        route_key,
        Some(revision),
        Some(deployment_ref),
    )
}

/// `asyncWithdrawRouteRevision`. `plan` is an array of `{event_id, type, authority, reason}`.
pub fn withdraw_revision(
    pool: &PgPool,
    audit: &Audit,
    route_key: &str,
    revision: Uuid,
    plan: &serde_json::Value,
) -> ThothResult<EmissionOutcome> {
    let input = serde_json::json!({"route_key": route_key, "revision_id": revision.to_string(), "plan": plan});
    let mut conn = connection(pool)?;
    let command = match open_command(
        &mut conn,
        "WITHDRAW_REVISION",
        audit,
        Some(route_key),
        Some(revision),
        &input,
    ) {
        Ok(id) => id,
        Err(refusal) => return Ok(refusal),
    };
    let plan_text = plan.to_string();
    run_control(
        &mut conn,
        command,
        route_key,
        Some(revision),
        |connection, kinds| {
            diesel::sql_query(
            "SELECT async_route_withdraw_revision($1, $2::uuid, $3::text[], $4::jsonb, $5::uuid)::text AS value",
        )
        .bind::<Text, _>(route_key)
        .bind::<Text, _>(revision.to_string())
        .bind::<Array<Text>, _>(kinds.to_vec())
        .bind::<Text, _>(&plan_text)
        .bind::<Text, _>(command.to_string())
        .get_result::<Json>(connection)
        .map(|row| row.value)
        },
    )
}

/// `asyncRetireRoute`.
pub fn retire_route(pool: &PgPool, audit: &Audit, route_key: &str) -> ThothResult<EmissionOutcome> {
    let input = serde_json::json!({"route_key": route_key});
    let mut conn = connection(pool)?;
    let command = match open_command(
        &mut conn,
        "RETIRE_ROUTE",
        audit,
        Some(route_key),
        None,
        &input,
    ) {
        Ok(id) => id,
        Err(refusal) => return Ok(refusal),
    };
    run_control(&mut conn, command, route_key, None, |connection, kinds| {
        diesel::sql_query("SELECT async_route_retire($1, $2::text[], $3::uuid)::text AS value")
            .bind::<Text, _>(route_key)
            .bind::<Array<Text>, _>(kinds.to_vec())
            .bind::<Text, _>(command.to_string())
            .get_result::<Json>(connection)
            .map(|row| row.value)
    })
}
