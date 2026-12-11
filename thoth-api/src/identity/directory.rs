//! The read interface to the identity provider and the data it returns.

use std::future::Future;
use std::pin::Pin;

use thoth_errors::ThothResult;

/// A boxed future, so [`IdentityDirectory`] can be used as a trait object.
pub type DirectoryFuture<'a, T> = Pin<Box<dyn Future<Output = ThothResult<T>> + Send + 'a>>;

/// Which grants of the deployment's project to list. The project is fixed by
/// the directory and is never part of a filter (ADR-0018 section 4.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthorizationFilter {
    /// Every grant held in one organisation (a publisher's `zitadel_id`).
    Organisation(String),
    /// Every grant of one user, in any organisation.
    User(String),
}

/// One role grant of the managed project: a user holds roles in an
/// organisation. Rows of other projects are never returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawAuthorization {
    pub user_id: String,
    /// The organisation the grant is held in (the publisher's organisation).
    pub org_id: String,
    /// Every role key of the grant, managed or not.
    pub roles: Vec<String>,
}

/// What kind of account a user is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawUserKind {
    Human {
        display_name: Option<String>,
        email: Option<String>,
        email_verified: bool,
    },
    Machine {
        name: Option<String>,
    },
    /// ZITADEL returned neither a human nor a machine record. Such an account
    /// is treated as protected by every reader.
    Unknown,
}

/// A user, as ZITADEL reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawUser {
    pub user_id: String,
    /// ZITADEL's state name, for example `USER_STATE_ACTIVE`.
    pub state: Option<String>,
    pub login_name: Option<String>,
    pub kind: RawUserKind,
}

/// The reads the identity module needs. Every method either returns the
/// complete answer or an error: a failed, truncated or inconsistent listing is
/// never returned as a shorter list (ADR-0018 section 4.7 item 8).
pub trait IdentityDirectory: Send + Sync {
    /// All grants of the managed project that match `filter`.
    fn list_authorizations<'a>(
        &'a self,
        filter: &'a AuthorizationFilter,
    ) -> DirectoryFuture<'a, Vec<RawAuthorization>>;

    /// The users with the given IDs. A user ZITADEL does not know is absent
    /// from the result.
    fn list_users<'a>(&'a self, user_ids: &'a [String]) -> DirectoryFuture<'a, Vec<RawUser>>;
}
