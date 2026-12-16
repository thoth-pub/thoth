//! The ZITADEL implementation of [`IdentityDirectory`] (reads only).
//!
//! Calls go to the v2 authorization and user services over their Connect
//! (JSON over HTTPS) paths, as the pre-implementation check of 2026-12-10
//! used them (ADR-0018 section 11). The service account authenticates with the
//! JWT-profile flow of the `zitadel` crate and its access token is cached in
//! memory only.
//!
//! No error text produced here carries a response body, a token or a key.

use std::fmt;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};
use thoth_errors::{ThothError, ThothResult};
use zitadel::credentials::{AuthenticationOptions, ServiceAccount};

use super::directory::{
    AuthorizationFilter, DirectoryFuture, IdentityDirectory, RawAuthorization, RawUser, RawUserKind,
};

const AUTHORIZATIONS_PATH: &str =
    "/zitadel.authorization.v2.AuthorizationService/ListAuthorizations";
const USERS_PATH: &str = "/zitadel.user.v2.UserService/ListUsers";

/// Rows asked for per page.
const PAGE_LIMIT: usize = 100;
/// Pages read at most for one listing. A listing that needs more is an error,
/// never a shorter list.
const MAX_PAGES: usize = 50;
/// The largest response body read.
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;
/// A cached token is dropped after this long (ZITADEL's lasts 60 minutes).
const TOKEN_TTL: Duration = Duration::from_secs(50 * 60);

/// Why a key or URL was refused at startup. The text names no value.
#[derive(Debug)]
pub struct KeyError(&'static str);

impl fmt::Display for KeyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

impl std::error::Error for KeyError {}

fn unavailable(detail: impl fmt::Display) -> ThothError {
    ThothError::InternalError(format!("Identity provider request failed: {detail}"))
}

/// Where the bearer token comes from.
pub(crate) trait TokenSource: Send + Sync {
    fn fetch(&self) -> DirectoryFuture<'_, String>;
}

struct ServiceAccountTokens {
    account: ServiceAccount,
    audience: String,
}

impl TokenSource for ServiceAccountTokens {
    fn fetch(&self) -> DirectoryFuture<'_, String> {
        Box::pin(async move {
            self.account
                .authenticate_with_options(
                    &self.audience,
                    &AuthenticationOptions {
                        api_access: true,
                        ..Default::default()
                    },
                )
                .await
                // The crate's error text may name an endpoint or a key
                // problem; none of it is passed on.
                .map_err(|_| unavailable("the service account could not authenticate"))
        })
    }
}

/// The ZITADEL directory of one deployment: one instance URL, one project.
pub struct ZitadelDirectory {
    base_url: String,
    project_id: String,
    tokens: Box<dyn TokenSource>,
    http: reqwest::Client,
    cached: Mutex<Option<(String, Instant)>>,
}

impl fmt::Debug for ZitadelDirectory {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ZitadelDirectory")
            .field("base_url", &self.base_url)
            .field("project_id", &self.project_id)
            .finish()
    }
}

fn http_client() -> Result<reqwest::Client, KeyError> {
    reqwest::Client::builder()
        // The bearer token must never follow a redirect to another host.
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| KeyError("the HTTP client could not be built"))
}

fn valid_project_id(project_id: &str) -> bool {
    (1..=32).contains(&project_id.len()) && project_id.bytes().all(|b| b.is_ascii_digit())
}

impl ZitadelDirectory {
    /// Build the directory from the instance URL, the project ID and the
    /// base64-encoded JSON key of the service account.
    pub fn from_base64_key(
        zitadel_url: &str,
        project_id: &str,
        key_base64: &str,
    ) -> Result<Self, KeyError> {
        if !zitadel_url.starts_with("https://") {
            return Err(KeyError("the ZITADEL URL for identity reads must be https"));
        }
        if !valid_project_id(project_id) {
            return Err(KeyError("the identity project ID must be a decimal ID"));
        }
        let decoded = STANDARD
            .decode(key_base64.trim())
            .map_err(|_| KeyError("the identity service key is not valid base64"))?;
        let json = std::str::from_utf8(&decoded)
            .map_err(|_| KeyError("the identity service key is not valid UTF-8"))?;
        let account = ServiceAccount::load_from_json(json)
            .map_err(|_| KeyError("the identity service key is not a ZITADEL JSON key"))?;
        let audience = zitadel_url.trim_end_matches('/').to_string();
        Ok(ZitadelDirectory {
            base_url: audience.clone(),
            project_id: project_id.to_string(),
            tokens: Box::new(ServiceAccountTokens { account, audience }),
            http: http_client()?,
            cached: Mutex::new(None),
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(base_url: &str, project_id: &str, tokens: Box<dyn TokenSource>) -> Self {
        ZitadelDirectory {
            base_url: base_url.trim_end_matches('/').to_string(),
            project_id: project_id.to_string(),
            tokens,
            http: http_client().expect("client"),
            cached: Mutex::new(None),
        }
    }

    async fn token(&self, force_refresh: bool) -> ThothResult<String> {
        if !force_refresh {
            let cached = self.cached.lock().expect("token cache lock");
            if let Some((token, at)) = cached.as_ref() {
                if at.elapsed() < TOKEN_TTL {
                    return Ok(token.clone());
                }
            }
        }
        let token = self.tokens.fetch().await?;
        *self.cached.lock().expect("token cache lock") = Some((token.clone(), Instant::now()));
        Ok(token)
    }

    async fn post<T: DeserializeOwned>(&self, path: &str, body: &Value) -> ThothResult<T> {
        let mut refreshed = false;
        loop {
            let token = self.token(refreshed).await?;
            let response = self
                .http
                .post(format!("{}{}", self.base_url, path))
                .bearer_auth(&token)
                .header("Connect-Protocol-Version", "1")
                .json(body)
                .send()
                .await
                .map_err(|_| unavailable("the request could not be completed"))?;
            let status = response.status();
            if status == reqwest::StatusCode::UNAUTHORIZED && !refreshed {
                refreshed = true;
                continue;
            }
            if !status.is_success() {
                return Err(unavailable(format!("status {}", status.as_u16())));
            }
            if response
                .content_length()
                .is_some_and(|length| length as usize > MAX_BODY_BYTES)
            {
                return Err(unavailable("the response was too large"));
            }
            // Read in chunks so a body without a length cannot grow past the cap.
            let mut response = response;
            let mut bytes: Vec<u8> = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|_| unavailable("the response could not be read"))?
            {
                if bytes.len() + chunk.len() > MAX_BODY_BYTES {
                    return Err(unavailable("the response was too large"));
                }
                bytes.extend_from_slice(&chunk);
            }
            return serde_json::from_slice(&bytes)
                .map_err(|_| unavailable("the response had an unexpected shape"));
        }
    }

    async fn authorizations(
        &self,
        filter: &AuthorizationFilter,
    ) -> ThothResult<Vec<RawAuthorization>> {
        let mut out = Vec::new();
        let mut raw_rows = 0usize;
        for page in 0..MAX_PAGES {
            let offset = page * PAGE_LIMIT;
            let body = authorizations_request(&self.project_id, filter, offset);
            let response: AuthorizationsResponse = self.post(AUTHORIZATIONS_PATH, &body).await?;
            let rows = response.authorizations.len();
            raw_rows += rows;
            // The total is required: without it a truncated listing could not
            // be told from a complete one. ZITADEL leaves the total out of an
            // empty listing (live check, thoth#1142), so a missing total counts
            // as zero only when the pagination object is there and no row came.
            let total = response
                .pagination
                .and_then(|p| p.total_result.or((rows == 0).then_some(0)))
                .ok_or_else(|| unavailable("the response had an unexpected shape"))?;
            for dto in response.authorizations {
                if let Some(row) = dto.into_row(&self.project_id)? {
                    out.push(row);
                }
            }
            let done = raw_rows as u64 >= total || rows == 0;
            if done {
                // A listing that does not add up is an error, not a shorter
                // list (ADR-0018 section 4.7 item 8).
                if raw_rows as u64 != total {
                    return Err(unavailable("the listing was incomplete"));
                }
                return Ok(out
                    .into_iter()
                    .filter(|row| filter_matches(filter, row))
                    .collect());
            }
        }
        Err(unavailable("the listing was too large to read completely"))
    }

    async fn users(&self, user_ids: &[String]) -> ThothResult<Vec<RawUser>> {
        let mut out = Vec::new();
        for chunk in user_ids.chunks(PAGE_LIMIT) {
            let body = json!({
                "query": { "limit": PAGE_LIMIT },
                "queries": [ { "inUserIdsQuery": { "userIds": chunk } } ],
            });
            let response: UsersResponse = self.post(USERS_PATH, &body).await?;
            let returned = response.result.len();
            // Same rule as for authorizations: an empty listing has no total.
            let total = response
                .details
                .and_then(|d| d.total_result.or((returned == 0).then_some(0)))
                .ok_or_else(|| unavailable("the response had an unexpected shape"))?;
            if total > returned as u64 {
                return Err(unavailable("the listing was incomplete"));
            }
            for dto in response.result {
                let user = dto.into_user()?;
                // Only the users asked for are passed on.
                if chunk.contains(&user.user_id) {
                    out.push(user);
                }
            }
        }
        Ok(out)
    }
}

impl IdentityDirectory for ZitadelDirectory {
    fn list_authorizations<'a>(
        &'a self,
        filter: &'a AuthorizationFilter,
    ) -> DirectoryFuture<'a, Vec<RawAuthorization>> {
        Box::pin(self.authorizations(filter))
    }

    fn list_users<'a>(&'a self, user_ids: &'a [String]) -> DirectoryFuture<'a, Vec<RawUser>> {
        Box::pin(self.users(user_ids))
    }
}

fn filter_matches(filter: &AuthorizationFilter, row: &RawAuthorization) -> bool {
    match filter {
        AuthorizationFilter::Organisation(org) => &row.org_id == org,
        AuthorizationFilter::User(user) => &row.user_id == user,
    }
}

fn authorizations_request(project_id: &str, filter: &AuthorizationFilter, offset: usize) -> Value {
    let specific = match filter {
        AuthorizationFilter::Organisation(org) => json!({ "organizationId": { "id": org } }),
        AuthorizationFilter::User(user) => json!({ "inUserIds": { "ids": [user] } }),
    };
    json!({
        "pagination": { "offset": offset, "limit": PAGE_LIMIT },
        "filters": [ { "projectId": { "id": project_id } }, specific ],
    })
}

// ---- Wire shapes ------------------------------------------------------
//
// Field names follow the v2 services as the stage-1 check used them. Unknown
// fields are ignored; a row that lacks a field the reader needs is an error,
// so a changed shape fails closed instead of reading as "no grants".

/// ZITADEL's JSON writes 64-bit counts as strings; accept either.
fn count<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Number {
        Int(u64),
        Text(String),
    }
    match Option::<Number>::deserialize(deserializer)? {
        None => Ok(None),
        Some(Number::Int(value)) => Ok(Some(value)),
        Some(Number::Text(text)) => text.parse().map(Some).map_err(serde::de::Error::custom),
    }
}

#[derive(Deserialize)]
struct Pagination {
    #[serde(default, rename = "totalResult", deserialize_with = "count")]
    total_result: Option<u64>,
}

#[derive(Deserialize)]
struct IdOnly {
    id: Option<String>,
}

#[derive(Deserialize)]
struct UserRef {
    id: Option<String>,
}

#[derive(Deserialize)]
struct RoleDto {
    key: Option<String>,
}

#[derive(Deserialize)]
struct AuthorizationDto {
    project: Option<IdOnly>,
    organization: Option<IdOnly>,
    user: Option<UserRef>,
    roles: Option<Vec<RoleDto>>,
}

#[derive(Deserialize)]
struct AuthorizationsResponse {
    #[serde(default)]
    authorizations: Vec<AuthorizationDto>,
    pagination: Option<Pagination>,
}

impl AuthorizationDto {
    /// `Ok(None)` for a row of another project; an error for a row that cannot
    /// be read with certainty.
    fn into_row(self, project_id: &str) -> ThothResult<Option<RawAuthorization>> {
        let shape = || unavailable("the response had an unexpected shape");
        // The project is required: a row that cannot be tied to the managed
        // project is never trusted (test and production share one instance).
        let project = self.project.and_then(|p| p.id).ok_or_else(shape)?;
        if project != project_id {
            return Ok(None);
        }
        let org_id = self.organization.and_then(|o| o.id).ok_or_else(shape)?;
        let user_id = self.user.and_then(|u| u.id).ok_or_else(shape)?;
        let roles = self
            .roles
            .ok_or_else(shape)?
            .into_iter()
            .map(|role| role.key.ok_or_else(shape))
            .collect::<ThothResult<Vec<String>>>()?;
        if org_id.is_empty() || user_id.is_empty() {
            return Err(shape());
        }
        Ok(Some(RawAuthorization {
            user_id,
            org_id,
            roles,
        }))
    }
}

#[derive(Deserialize)]
struct UsersResponse {
    #[serde(default)]
    result: Vec<UserDto>,
    details: Option<Pagination>,
}

#[derive(Deserialize)]
struct Profile {
    #[serde(rename = "displayName")]
    display_name: Option<String>,
}

#[derive(Deserialize)]
struct EmailDto {
    email: Option<String>,
    #[serde(default, rename = "isVerified")]
    is_verified: bool,
}

#[derive(Deserialize)]
struct HumanDto {
    profile: Option<Profile>,
    email: Option<EmailDto>,
}

#[derive(Deserialize)]
struct MachineDto {
    name: Option<String>,
}

#[derive(Deserialize)]
struct UserDto {
    #[serde(alias = "id", rename = "userId")]
    user_id: Option<String>,
    state: Option<String>,
    #[serde(rename = "preferredLoginName")]
    preferred_login_name: Option<String>,
    username: Option<String>,
    human: Option<HumanDto>,
    machine: Option<MachineDto>,
}

impl UserDto {
    fn into_user(self) -> ThothResult<RawUser> {
        let user_id = self
            .user_id
            .filter(|id| !id.is_empty())
            .ok_or_else(|| unavailable("the response had an unexpected shape"))?;
        let kind = match (self.human, self.machine) {
            (Some(human), None) => RawUserKind::Human {
                display_name: human.profile.and_then(|p| p.display_name),
                email: human.email.as_ref().and_then(|e| e.email.clone()),
                email_verified: human.email.is_some_and(|e| e.is_verified),
            },
            (None, Some(machine)) => RawUserKind::Machine { name: machine.name },
            // Both or neither: not told apart, so treated as protected.
            _ => RawUserKind::Unknown,
        };
        Ok(RawUser {
            user_id,
            state: self.state,
            login_name: self.preferred_login_name.or(self.username),
            kind,
        })
    }
}

#[cfg(test)]
mod tests;
