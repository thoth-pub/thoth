use crate::model::Uuid;
use zitadel::actix::introspection::IntrospectedUser;

use crate::db::PgPool;
use crate::identity::PackageRule;
use crate::model::publisher::Publisher;
use crate::model::publisher::{ManagedRole, ThothPackage};
use crate::model::{Crud, PublisherId, PublisherIds};
use thoth_errors::{ThothError, ThothResult};

use std::collections::HashSet;
use strum::AsRefStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, AsRefStr)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum Role {
    Superuser,
    PublisherAdmin,
    PublisherUser,
    WorkLifecycle,
    CdnWrite,
    /// The `DIS-02` durable distribution worker
    /// ([ADR-0008](../../docs/engineering/decisions/ADR-0008-machine-roles-and-durable-job-primitives.md)
    /// section 3.2).
    ///
    /// This is a **Publisher-Services-specific** machine role, not a generic
    /// service role. Since `THOTH-ASYNC-01-ENGINE-01B` it permits the async
    /// job executor operations (`claimAsyncJobs`, `renewAsyncJobLease`,
    /// `markAsyncJobEffectStarted`, `markAsyncJobEffectConfirmed`,
    /// `waitAsyncJob`, `completeAsyncJob`, `failAsyncJob`, `releaseAsyncJob`,
    /// `claimAsyncJobReconciliations`, `resolveAsyncJobReconciliation` and the
    /// `asyncJobTargetState` query), only for kinds whose executor or reconciler
    /// domain is `Dissemination`. It gains no async job operator command and no
    /// async job operator read. It is unscoped because
    /// a back-catalogue worker genuinely operates across every publisher, which
    /// is the only condition under which ADR-0008 section 3.1 permits an
    /// unscoped machine role: a per-organisation grant would have to be
    /// re-issued for every publisher and would silently skip the first
    /// unenrolled one, which is a fail-*open* failure mode for coverage.
    ///
    /// It confers **no** publisher scope, no `CDN_WRITE` capability and no
    /// Metrics permission, and `SUPERUSER` does not imply it.
    DisseminationWorker,
    /// The `MET-WP5-01` Metrics ingestion service caller
    /// ([ADR-0008](../../docs/engineering/decisions/ADR-0008-machine-roles-and-durable-job-primitives.md)
    /// convention; #907 Specification Amendments 1 and 2).
    ///
    /// A **Metrics-specific** unscoped machine role for the Sphinx
    /// orchestration caller, whose MOM-1 workload claims and ingests across
    /// managed source accounts and publishers rather than as one publisher
    /// organisation. Its complete MOM-1 operation set is fixed by #907
    /// Amendment 2 and is consumed only by the separately authorized
    /// `MET-WP2-02` and `MET-WP4-01` slices; defining the role grants nothing
    /// to any existing operation.
    ///
    /// It confers **no** publisher scope, no `PublisherPermissions`, no
    /// package/capability entitlement, no `SUPERUSER`, no
    /// `DISSEMINATION_WORKER` and no `METRICS_READ_SERVICE` authority, and
    /// `SUPERUSER` does not imply it.
    MetricsIngestService,
    /// The `MET-WP5-01` Metrics read service caller
    /// ([ADR-0008](../../docs/engineering/decisions/ADR-0008-machine-roles-and-durable-job-primitives.md)
    /// convention; #907 Specification Amendments 1 and 2).
    ///
    /// A **Metrics-specific** unscoped machine role for Thoth-owned
    /// server-side Metrics query clients. Its complete MOM-1 operation set is
    /// fixed by #907 Amendment 2 and is consumed only by the separately
    /// authorized `MET-WP4-02` slice; publisher entitlement for the data it
    /// may serve (for example `METRICS_DASHBOARD`) remains a separate
    /// ADR-0001 check that this role never supplies.
    ///
    /// It confers **no** publisher scope, no `PublisherPermissions`, no
    /// package/capability entitlement, no `SUPERUSER`, no
    /// `DISSEMINATION_WORKER` and no `METRICS_INGEST_SERVICE` authority, and
    /// `SUPERUSER` does not imply it.
    MetricsReadService,
    /// The ROR institution sync caller (ROR-SYNC-01C, thoth#1024;
    /// [ADR-0008](../../docs/engineering/decisions/ADR-0008-machine-roles-and-durable-job-primitives.md)
    /// section 3.1).
    ///
    /// An unscoped machine role for the weekly sync of `institution` from the
    /// ROR dump. Institutions form one global table, which is the genuinely
    /// global workload ADR-0008 section 3.1 requires for an unscoped role. Its
    /// only extra authority is writing an institution's `ror_status` and
    /// `ror_successor`; otherwise it may do what any authenticated caller may.
    ///
    /// It confers **no** publisher scope, no `PublisherPermissions`, no
    /// `SUPERUSER`, no other machine role's authority, and `SUPERUSER` does
    /// not imply it.
    RorSyncService,
}

impl Role {
    /// Whether the package rule can ever refuse this role.
    fn is_package_governed(self) -> bool {
        self.managed()
            .is_some_and(ManagedRole::is_package_dependent)
    }

    /// The managed role this role key is, for the four publisher-scoped roles
    /// of ADR-0018 section 4.5 rule 2.
    fn managed(self) -> Option<ManagedRole> {
        match self {
            Role::PublisherUser => Some(ManagedRole::PublisherUser),
            Role::PublisherAdmin => Some(ManagedRole::PublisherAdmin),
            Role::WorkLifecycle => Some(ManagedRole::WorkLifecycle),
            Role::CdnWrite => Some(ManagedRole::CdnWrite),
            Role::Superuser
            | Role::DisseminationWorker
            | Role::MetricsIngestService
            | Role::MetricsReadService
            | Role::RorSyncService => None,
        }
    }
}

/// The authorization rule of ADR-0018 section 4.7 item 3: with the rule on, a
/// publisher-scoped role that depends on the package counts only while the
/// package allows it. With the rule off, every role counts as it does today.
/// Roles the rule does not govern (base roles, unscoped roles) always count.
pub(crate) fn package_rule_permits(rule: PackageRule, role: Role, package: ThothPackage) -> bool {
    match (rule, role.managed()) {
        (PackageRule::On, Some(managed)) if managed.is_package_dependent() => {
            package.allows_managed_role(managed)
        }
        _ => true,
    }
}

/// The permissions a non-superuser holds at a publisher once the package rule
/// is applied. Superusers are unaffected and never pass through here.
pub(crate) fn apply_package_rule(
    permissions: PublisherPermissions,
    rule: PackageRule,
    package: ThothPackage,
) -> PublisherPermissions {
    PublisherPermissions {
        cdn_write: permissions.cdn_write && package_rule_permits(rule, Role::CdnWrite, package),
        ..permissions
    }
}

/// The unscoped-role check, expressed once.
///
/// This trait is **private to this module** deliberately. It is the shared
/// implementation of a key-presence check on `project_roles`, and nothing more:
/// it is not a general service-role API, there is no `ServiceRole` type, no role
/// registry and no machine-identity storage.
///
/// Sharing this implementation pattern between `SUPERUSER`,
/// `DISSEMINATION_WORKER`, the two Metrics machine roles and
/// `ROR_SYNC_SERVICE` says nothing about
/// what any of them may do. ADR-0008 section 3.1 fixes that independently:
/// `SUPERUSER` authority does not imply machine-role authority, holding a
/// machine role confers no administrative authority, and no machine role
/// implies another.
trait UnscopedRoleAccess {
    fn has_unscoped_role(&self, role: Role) -> bool;
}

impl UnscopedRoleAccess for IntrospectedUser {
    fn has_unscoped_role(&self, role: Role) -> bool {
        let role = role.as_ref();
        self.project_roles
            .as_ref()
            .is_some_and(|roles| roles.contains_key(role))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PublisherPermissions {
    pub publisher_admin: bool,
    pub work_lifecycle: bool,
    pub cdn_write: bool,
}

impl PublisherPermissions {
    pub fn for_superuser() -> Self {
        Self {
            publisher_admin: true,
            work_lifecycle: true,
            cdn_write: true,
        }
    }
}

pub(crate) trait UserAccess {
    fn is_superuser(&self) -> bool;

    /// Whether the user holds the unscoped `DISSEMINATION_WORKER` project role.
    ///
    /// This is the one explicit guard predicate for that role. There is no role
    /// inheritance anywhere in this module, so this is true only when the role
    /// itself is present.
    fn is_dissemination_worker(&self) -> bool;

    /// Whether the user holds the unscoped `METRICS_INGEST_SERVICE` project
    /// role.
    ///
    /// True only when that exact role key is present: there is no inheritance
    /// from `SUPERUSER`, from `METRICS_READ_SERVICE` or from any other role.
    /// This slice defines the predicate; consuming operations are wired by
    /// their owning `MET-WP2-02` / `MET-WP4-01` tasks under separate
    /// authorization.
    fn is_metrics_ingest_service(&self) -> bool;

    /// Whether the user holds the unscoped `METRICS_READ_SERVICE` project
    /// role.
    ///
    /// True only when that exact role key is present: there is no inheritance
    /// from `SUPERUSER`, from `METRICS_INGEST_SERVICE` or from any other role.
    /// This slice defines the predicate; consuming operations are wired by
    /// their owning `MET-WP4-02` task under separate authorization.
    fn is_metrics_read_service(&self) -> bool;

    /// Whether the user holds the unscoped `ROR_SYNC_SERVICE` project role.
    ///
    /// True only when that exact role key is present: there is no inheritance
    /// from `SUPERUSER` or from any other role.
    fn is_ror_sync_service(&self) -> bool;

    /// Returns true if the user has the given role scoped to the given ZITADEL organisation id.
    fn has_role_for_org(&self, role: Role, org_id: &str) -> bool;

    /// Return all ZITADEL organisation ids the user has any publisher-scoped role for.
    ///
    /// This is intended for building publisher switcher lists in the frontend.
    fn publisher_org_ids(&self) -> Vec<String>;

    /// Compute the user's permissions for a specific publisher organisation.
    fn permissions_for_org(&self, org_id: &str) -> PublisherPermissions;
}

impl UserAccess for IntrospectedUser {
    fn is_superuser(&self) -> bool {
        self.has_unscoped_role(Role::Superuser)
    }

    fn is_dissemination_worker(&self) -> bool {
        self.has_unscoped_role(Role::DisseminationWorker)
    }

    fn is_metrics_ingest_service(&self) -> bool {
        self.has_unscoped_role(Role::MetricsIngestService)
    }

    fn is_metrics_read_service(&self) -> bool {
        self.has_unscoped_role(Role::MetricsReadService)
    }

    fn is_ror_sync_service(&self) -> bool {
        self.has_unscoped_role(Role::RorSyncService)
    }

    fn has_role_for_org(&self, role: Role, org_id: &str) -> bool {
        let role = role.as_ref();
        self.project_roles
            .as_ref()
            .and_then(|roles| roles.get(role))
            .and_then(|scoped| scoped.get(org_id))
            .is_some()
    }

    fn publisher_org_ids(&self) -> Vec<String> {
        if self.is_superuser() {
            // Superusers can access everything; callers should decide how to list publishers.
            return vec![];
        }

        let Some(project_roles) = self.project_roles.as_ref() else {
            return vec![];
        };

        let mut org_ids: HashSet<String> = HashSet::new();

        // Collect org ids from all scoped project roles, excluding the unscoped
        // ones. This is future-proof: adding a new publisher-scoped role
        // automatically enables publisher selection.
        //
        // `DISSEMINATION_WORKER`, `METRICS_INGEST_SERVICE`,
        // `METRICS_READ_SERVICE` and `ROR_SYNC_SERVICE` are excluded for the
        // same reason `SUPERUSER` is: each is an unscoped project role, so any organisation key present
        // under it is not a publisher the account may act for. Without this a
        // machine-only account would appear to hold publisher organisations in
        // the frontend switcher list, which it must not.
        let unscoped_keys = [
            Role::Superuser.as_ref(),
            Role::DisseminationWorker.as_ref(),
            Role::MetricsIngestService.as_ref(),
            Role::MetricsReadService.as_ref(),
            Role::RorSyncService.as_ref(),
        ];
        for (role_key, scoped) in project_roles {
            if unscoped_keys.contains(&role_key.as_str()) {
                continue;
            }

            for org_id in scoped.keys() {
                org_ids.insert(org_id.clone());
            }
        }

        let mut out: Vec<String> = org_ids.into_iter().collect();
        out.sort();
        out
    }

    fn permissions_for_org(&self, org_id: &str) -> PublisherPermissions {
        if self.is_superuser() {
            return PublisherPermissions::for_superuser();
        }

        PublisherPermissions {
            publisher_admin: self.has_role_for_org(Role::PublisherAdmin, org_id),
            work_lifecycle: self.has_role_for_org(Role::WorkLifecycle, org_id),
            cdn_write: self.has_role_for_org(Role::CdnWrite, org_id),
        }
    }
}

pub(crate) trait PolicyContext {
    /// Return a reference to the database connection pool for the current request context.
    fn db(&self) -> &PgPool;

    /// Return the authenticated user for the current request, if any.
    fn user(&self) -> Option<&IntrospectedUser>;

    /// Return true while internally syncing metadata from a completed hosted file upload.
    fn allow_hosted_file_url_update(&self) -> bool {
        false
    }

    /// The package-rule setting of ADR-0018 section 4.9 item 4. Off unless a
    /// context says otherwise, which is today's behaviour.
    fn package_rule(&self) -> PackageRule {
        PackageRule::Off
    }

    /// Require that a user is authenticated and return the authenticated user.
    ///
    /// # Errors
    ///
    /// Returns [`ThothError::Unauthorised`] if no user is present in the context.
    fn require_authentication(&self) -> ThothResult<&IntrospectedUser> {
        self.user().ok_or(ThothError::Unauthorised)
    }

    /// Return the user id of the authenticated user.
    ///
    /// # Errors
    ///
    /// Returns [`ThothError::Unauthorised`] if no user is present in the context.
    fn user_id(&self) -> ThothResult<&str> {
        self.user()
            .map(|u| u.user_id.as_str())
            .ok_or(ThothError::Unauthorised)
    }

    /// Require that the authenticated user has the `SUPERUSER` role.
    ///
    /// # Errors
    ///
    /// Returns [`ThothError::Unauthorised`] if the user is not authenticated or does not have
    /// the superuser role.
    fn require_superuser(&self) -> ThothResult<&IntrospectedUser> {
        let user = self.require_authentication()?;
        if user.is_superuser() {
            Ok(user)
        } else {
            Err(ThothError::Unauthorised)
        }
    }

    /// Require that the authenticated user holds the `DISSEMINATION_WORKER`
    /// role.
    ///
    /// This is the one explicit guard for the role's permitted operations: the
    /// async job executor operations of `THOTH-ASYNC-01-ENGINE-01B`, whose
    /// engine then admits only kinds of the `Dissemination` domain. It mirrors [`Self::require_superuser`] in
    /// shape and in nothing else: `SUPERUSER` does **not** satisfy it, and this
    /// guard confers no publisher scope, no administrative authority and no
    /// capability of any other role. A principal that must genuinely act as
    /// both is granted both roles explicitly, and may then exercise exactly the
    /// operations each is independently allowed — which is a per-operation
    /// decision and not a general role-composition rule.
    ///
    /// # Errors
    ///
    /// Returns [`ThothError::Unauthorised`] if the user is not authenticated or
    /// does not hold the role.
    fn require_dissemination_worker(&self) -> ThothResult<&IntrospectedUser> {
        let user = self.require_authentication()?;
        if user.is_dissemination_worker() {
            Ok(user)
        } else {
            Err(ThothError::Unauthorised)
        }
    }

    /// Require that the authenticated user holds the `METRICS_INGEST_SERVICE`
    /// role.
    ///
    /// The one explicit guard for the MOM-1 protected ingestion and rollup
    /// operations fixed by #907 Amendment 2, consumed by the separately
    /// authorized `MET-WP2-02` and `MET-WP4-01` slices. It mirrors
    /// [`Self::require_dissemination_worker`] in shape and in nothing else:
    /// `SUPERUSER` does **not** satisfy it, `METRICS_READ_SERVICE` does not
    /// satisfy it, and it confers no publisher scope, no administrative
    /// authority and no capability of any other role. A principal that must
    /// genuinely act under two service authorities holds both roles
    /// explicitly; no role composition is introduced.
    ///
    /// # Errors
    ///
    /// Returns [`ThothError::Unauthorised`] if the user is not authenticated or
    /// does not hold the role.
    #[allow(dead_code)]
    fn require_metrics_ingest_service(&self) -> ThothResult<&IntrospectedUser> {
        let user = self.require_authentication()?;
        if user.is_metrics_ingest_service() {
            Ok(user)
        } else {
            Err(ThothError::Unauthorised)
        }
    }

    /// Require that the authenticated user holds the `METRICS_READ_SERVICE`
    /// role.
    ///
    /// The one explicit guard for the MOM-1 protected Metrics read operations
    /// fixed by #907 Amendment 2, consumed by the separately authorized
    /// `MET-WP4-02` slice. `SUPERUSER` does **not** satisfy it,
    /// `METRICS_INGEST_SERVICE` does not satisfy it, and passing it never
    /// supplies publisher package/capability entitlement, which remains a
    /// separate ADR-0001 check.
    ///
    /// # Errors
    ///
    /// Returns [`ThothError::Unauthorised`] if the user is not authenticated or
    /// does not hold the role.
    #[allow(dead_code)]
    fn require_metrics_read_service(&self) -> ThothResult<&IntrospectedUser> {
        let user = self.require_authentication()?;
        if user.is_metrics_read_service() {
            Ok(user)
        } else {
            Err(ThothError::Unauthorised)
        }
    }

    /// Authorise the current user against the publisher derived from the given value.
    fn require_publisher_for<T: PublisherId>(&self, value: &T) -> ThothResult<&IntrospectedUser> {
        self.require_role_for_publisher(value, Role::PublisherUser)
    }

    /// Authorise the current user to edit publisher and imprint data for the publisher derived from the given value.
    fn require_publisher_admin_for<T: PublisherId>(
        &self,
        value: &T,
    ) -> ThothResult<&IntrospectedUser> {
        self.require_role_for_publisher(value, Role::PublisherAdmin)
    }

    /// Authorise the current user to change lifecycle-related fields (status, publication date, superseding, etc.).
    fn require_work_lifecycle_for<T: PublisherId>(
        &self,
        value: &T,
    ) -> ThothResult<&IntrospectedUser> {
        self.require_role_for_publisher(value, Role::WorkLifecycle)
    }

    /// Authorise the current user to upload or modify files for the publisher derived from the given value.
    #[allow(dead_code)]
    fn require_cdn_write_for<T: PublisherId>(&self, value: &T) -> ThothResult<&IntrospectedUser> {
        self.require_role_for_publisher(value, Role::CdnWrite)
    }

    /// Authorise the current user against all publishers derived from the given value.
    ///
    /// This is intended for entities that span more than one publisher scope, e.g. `WorkRelation`.
    fn require_publishers_for<T: PublisherIds>(&self, value: &T) -> ThothResult<&IntrospectedUser> {
        self.require_role_for_publishers(value, Role::PublisherUser)
    }

    /// Authorise the current user against the publisher derived from the given value,
    /// requiring the specified ZITADEL project role for that publisher's organisation.
    fn require_role_for_publisher<T: PublisherId>(
        &self,
        value: &T,
        role: Role,
    ) -> ThothResult<&IntrospectedUser> {
        let user = self.require_authentication()?;
        if user.is_superuser() {
            return Ok(user);
        }

        let org_id = value.zitadel_id(self.db())?;

        if user.has_role_for_org(role, &org_id) {
            if self.package_rule().is_on() && role.is_package_governed() {
                let publisher = Publisher::from_id(self.db(), &value.publisher_id(self.db())?)?;
                if !package_rule_permits(self.package_rule(), role, publisher.subscription_package)
                {
                    return Err(ThothError::Unauthorised);
                }
            }
            Ok(user)
        } else {
            Err(ThothError::Unauthorised)
        }
    }

    /// Authorise the current user against all publishers derived from the given value,
    /// requiring the specified ZITADEL project role for each publisher's organisation.
    ///
    /// This is intended for entities that span more than one publisher scope, e.g. `WorkRelation`.
    fn require_role_for_publishers<T: PublisherIds>(
        &self,
        value: &T,
        role: Role,
    ) -> ThothResult<&IntrospectedUser> {
        let user = self.require_authentication()?;
        if user.is_superuser() {
            return Ok(user);
        }

        for org_id in value.zitadel_ids(self.db())? {
            if !user.has_role_for_org(role, &org_id) {
                return Err(ThothError::Unauthorised);
            }
        }

        if self.package_rule().is_on() && role.is_package_governed() {
            for publisher_id in value.publisher_ids(self.db())? {
                let publisher = Publisher::from_id(self.db(), &publisher_id)?;
                if !package_rule_permits(self.package_rule(), role, publisher.subscription_package)
                {
                    return Err(ThothError::Unauthorised);
                }
            }
        }

        Ok(user)
    }

    /// Load an entity by primary key after requiring authentication.
    fn load_current<T: Crud>(&self, id: &Uuid) -> ThothResult<T> {
        self.require_authentication()?;
        T::from_id(self.db(), id)
    }
}

pub(crate) struct HostedFileSyncContext<'a, C> {
    inner: &'a C,
}

impl<'a, C> HostedFileSyncContext<'a, C> {
    pub(crate) fn new(inner: &'a C) -> Self {
        Self { inner }
    }
}

impl<C: PolicyContext> PolicyContext for HostedFileSyncContext<'_, C> {
    fn db(&self) -> &PgPool {
        self.inner.db()
    }

    fn user(&self) -> Option<&IntrospectedUser> {
        self.inner.user()
    }

    fn allow_hosted_file_url_update(&self) -> bool {
        true
    }

    fn package_rule(&self) -> PackageRule {
        self.inner.package_rule()
    }
}

/// A policy for create actions.
///
/// Some create operations require additional parameters beyond the `New*` input (e.g. markup
/// format). Use the `Params` type parameter for those cases.
pub(crate) trait CreatePolicy<New, Params = ()> {
    fn can_create<C: PolicyContext>(ctx: &C, data: &New, params: Params) -> ThothResult<()>;
}

/// A policy for update actions.
///
/// Some update operations require additional parameters beyond the `Patch*` input.
pub(crate) trait UpdatePolicy<Model, Patch, Params = ()> {
    fn can_update<C: PolicyContext>(
        ctx: &C,
        current: &Model,
        patch: &Patch,
        params: Params,
    ) -> ThothResult<()>;
}

/// A policy for delete actions.
pub(crate) trait DeletePolicy<Model> {
    fn can_delete<C: PolicyContext>(ctx: &C, current: &Model) -> ThothResult<()>;
}

/// A policy for move / reorder actions.
pub(crate) trait MovePolicy<Model> {
    fn can_move<C: PolicyContext>(ctx: &C, current: &Model) -> ThothResult<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::HashMap;

    fn mk_user(
        project_roles: Option<HashMap<String, HashMap<String, String>>>,
    ) -> IntrospectedUser {
        IntrospectedUser {
            user_id: "user-1".to_string(),
            username: None,
            name: None,
            given_name: None,
            family_name: None,
            preferred_username: None,
            email: None,
            email_verified: None,
            locale: None,
            project_roles,
            metadata: None,
        }
    }

    fn scoped(org_id: &str) -> HashMap<String, String> {
        let mut m = HashMap::new();
        // ZITADEL stores a label/value (often domain) as the map value; it is irrelevant for our checks.
        m.insert(org_id.to_string(), "label".to_string());
        m
    }

    #[test]
    fn role_as_ref_is_screaming_snake_case() {
        assert_eq!(Role::Superuser.as_ref(), "SUPERUSER");
        assert_eq!(Role::PublisherAdmin.as_ref(), "PUBLISHER_ADMIN");
        assert_eq!(Role::PublisherUser.as_ref(), "PUBLISHER_USER");
        assert_eq!(Role::WorkLifecycle.as_ref(), "WORK_LIFECYCLE");
        assert_eq!(Role::CdnWrite.as_ref(), "CDN_WRITE");
        assert_eq!(Role::DisseminationWorker.as_ref(), "DISSEMINATION_WORKER");
        assert_eq!(
            Role::MetricsIngestService.as_ref(),
            "METRICS_INGEST_SERVICE"
        );
        assert_eq!(Role::MetricsReadService.as_ref(), "METRICS_READ_SERVICE");
        assert_eq!(Role::RorSyncService.as_ref(), "ROR_SYNC_SERVICE");
    }

    // ----------------------------------------------------------------------
    // `MET-WP5-01` minimum Metrics service roles (#907)
    // ----------------------------------------------------------------------

    fn user_with_roles(keys: &[&str]) -> IntrospectedUser {
        let mut roles: HashMap<String, HashMap<String, String>> = HashMap::new();
        for key in keys {
            roles.insert((*key).to_string(), HashMap::new());
        }
        mk_user(Some(roles))
    }

    /// Every principal class the matrix names, each with exactly the roles it
    /// holds, so the predicate/guard truth table below is exhaustive rather
    /// than illustrative.
    fn principal_matrix() -> Vec<(&'static str, IntrospectedUser, bool, bool, bool)> {
        vec![
            ("no roles at all", mk_user(None), false, false, false),
            (
                "empty role map",
                mk_user(Some(HashMap::new())),
                false,
                false,
                false,
            ),
            (
                "ingest service only",
                user_with_roles(&["METRICS_INGEST_SERVICE"]),
                true,
                false,
                false,
            ),
            (
                "read service only",
                user_with_roles(&["METRICS_READ_SERVICE"]),
                false,
                true,
                false,
            ),
            (
                "superuser only",
                user_with_roles(&["SUPERUSER"]),
                false,
                false,
                false,
            ),
            (
                "dissemination worker only",
                user_with_roles(&["DISSEMINATION_WORKER"]),
                false,
                false,
                false,
            ),
            (
                "every publisher-scoped human role",
                {
                    let mut roles: HashMap<String, HashMap<String, String>> = HashMap::new();
                    for role in [
                        Role::PublisherAdmin,
                        Role::PublisherUser,
                        Role::WorkLifecycle,
                        Role::CdnWrite,
                    ] {
                        roles.insert(role.as_ref().to_string(), scoped("org-1"));
                    }
                    mk_user(Some(roles))
                },
                false,
                false,
                false,
            ),
            (
                "superuser plus dissemination worker",
                user_with_roles(&["SUPERUSER", "DISSEMINATION_WORKER"]),
                false,
                false,
                false,
            ),
            (
                "both Metrics roles, granted explicitly",
                user_with_roles(&["METRICS_INGEST_SERVICE", "METRICS_READ_SERVICE"]),
                true,
                true,
                false,
            ),
            (
                "case variant of the ingest key",
                user_with_roles(&["metrics_ingest_service"]),
                false,
                false,
                false,
            ),
            (
                "whitespace variant of the read key",
                user_with_roles(&[" METRICS_READ_SERVICE"]),
                false,
                false,
                false,
            ),
            (
                "generic service keys that do not exist",
                user_with_roles(&["SERVICE", "MACHINE", "WORKER", "METRICS_SERVICE"]),
                false,
                false,
                false,
            ),
            (
                "deferred sync role key",
                user_with_roles(&["METRICS_SYNC_SERVICE"]),
                false,
                false,
                false,
            ),
            (
                "ROR sync service only",
                user_with_roles(&["ROR_SYNC_SERVICE"]),
                false,
                false,
                true,
            ),
            (
                "superuser plus ROR sync service, granted explicitly",
                user_with_roles(&["SUPERUSER", "ROR_SYNC_SERVICE"]),
                false,
                false,
                true,
            ),
            (
                "case variant of the ROR sync key",
                user_with_roles(&["ror_sync_service"]),
                false,
                false,
                false,
            ),
            (
                "near-miss ROR keys that do not exist",
                user_with_roles(&["ROR_SERVICE", "ROR_SYNC", "ROR_SYNC_SERVICE "]),
                false,
                false,
                false,
            ),
        ]
    }

    #[test]
    fn metrics_predicates_follow_the_exact_role_key_and_nothing_else() {
        for (label, user, ingest, read, _) in principal_matrix() {
            assert_eq!(
                user.is_metrics_ingest_service(),
                ingest,
                "{label}: ingest predicate"
            );
            assert_eq!(
                user.is_metrics_read_service(),
                read,
                "{label}: read predicate"
            );
        }
    }

    #[test]
    fn no_metrics_role_implies_any_other_authority() {
        let ingest = user_with_roles(&["METRICS_INGEST_SERVICE"]);
        let read = user_with_roles(&["METRICS_READ_SERVICE"]);
        for (label, user) in [("ingest", &ingest), ("read", &read)] {
            assert!(!user.is_superuser(), "{label} must not confer SUPERUSER");
            assert!(
                !user.is_dissemination_worker(),
                "{label} must not confer DISSEMINATION_WORKER"
            );
            for org in ["org-1", ""] {
                assert_eq!(
                    user.permissions_for_org(org),
                    PublisherPermissions::default(),
                    "{label} must confer no publisher permission"
                );
                for role in [
                    Role::PublisherAdmin,
                    Role::PublisherUser,
                    Role::WorkLifecycle,
                    Role::CdnWrite,
                ] {
                    assert!(!user.has_role_for_org(role, org));
                }
            }
        }
        assert!(
            !ingest.is_metrics_read_service(),
            "ingest must not imply read"
        );
        assert!(
            !read.is_metrics_ingest_service(),
            "read must not imply ingest"
        );
    }

    #[test]
    fn the_ror_sync_predicate_follows_the_exact_role_key_and_nothing_else() {
        for (label, user, _, _, ror_sync) in principal_matrix() {
            assert_eq!(
                user.is_ror_sync_service(),
                ror_sync,
                "{label}: ROR sync predicate"
            );
        }
    }

    #[test]
    fn the_ror_sync_role_implies_no_other_authority_and_superuser_does_not_imply_it() {
        let ror_sync = user_with_roles(&["ROR_SYNC_SERVICE"]);
        assert!(
            !ror_sync.is_superuser(),
            "ROR_SYNC_SERVICE must not confer SUPERUSER"
        );
        assert!(!ror_sync.is_dissemination_worker());
        assert!(!ror_sync.is_metrics_ingest_service());
        assert!(!ror_sync.is_metrics_read_service());
        for org in ["org-1", ""] {
            assert_eq!(
                ror_sync.permissions_for_org(org),
                PublisherPermissions::default(),
                "ROR_SYNC_SERVICE must confer no publisher permission"
            );
            for role in [
                Role::PublisherAdmin,
                Role::PublisherUser,
                Role::WorkLifecycle,
                Role::CdnWrite,
            ] {
                assert!(!ror_sync.has_role_for_org(role, org));
            }
        }

        let superuser = user_with_roles(&["SUPERUSER"]);
        assert!(superuser.is_superuser());
        assert!(
            !superuser.is_ror_sync_service(),
            "SUPERUSER must not confer the ROR sync machine role"
        );
    }

    #[test]
    fn a_metrics_machine_only_account_holds_no_publisher_scope() {
        // ZITADEL may carry an organisation key under an unscoped role; it is
        // not a publisher the account may act for.
        for key in ["METRICS_INGEST_SERVICE", "METRICS_READ_SERVICE"] {
            let mut roles: HashMap<String, HashMap<String, String>> = HashMap::new();
            roles.insert(key.to_string(), scoped("org-1"));
            let user = mk_user(Some(roles));
            assert!(
                user.publisher_org_ids().is_empty(),
                "{key}: a Metrics machine account must not appear to hold publisher organisations"
            );
            assert_eq!(
                user.permissions_for_org("org-1"),
                PublisherPermissions::default()
            );
        }
    }

    #[test]
    fn publisher_org_ids_still_collects_scoped_roles_alongside_the_metrics_roles() {
        let mut roles: HashMap<String, HashMap<String, String>> = HashMap::new();
        roles.insert(Role::PublisherUser.as_ref().to_string(), scoped("org-1"));
        roles.insert(
            Role::MetricsIngestService.as_ref().to_string(),
            scoped("org-8"),
        );
        roles.insert(
            Role::MetricsReadService.as_ref().to_string(),
            scoped("org-9"),
        );
        let user = mk_user(Some(roles));
        assert_eq!(
            user.publisher_org_ids(),
            vec!["org-1".to_string()],
            "only the genuinely publisher-scoped role contributes organisations"
        );
        assert!(user.has_role_for_org(Role::PublisherUser, "org-1"));
        assert!(user.is_metrics_ingest_service() && user.is_metrics_read_service());
    }

    #[cfg(feature = "backend")]
    mod guards {
        use super::*;
        use crate::model::tests::db::failing_pool;

        /// A minimal policy context over an unreachable database: the guards
        /// must decide from the introspected principal alone, so none of them
        /// may ever touch the pool.
        struct Ctx {
            db: PgPool,
            user: Option<IntrospectedUser>,
        }

        impl PolicyContext for Ctx {
            fn db(&self) -> &PgPool {
                &self.db
            }
            fn user(&self) -> Option<&IntrospectedUser> {
                self.user.as_ref()
            }
        }

        fn ctx(user: Option<IntrospectedUser>) -> Ctx {
            Ctx {
                db: failing_pool(),
                user,
            }
        }

        #[test]
        fn the_guards_follow_the_predicate_truth_table_and_fail_closed() {
            assert!(matches!(
                ctx(None).require_metrics_ingest_service(),
                Err(ThothError::Unauthorised)
            ));
            assert!(matches!(
                ctx(None).require_metrics_read_service(),
                Err(ThothError::Unauthorised)
            ));
            for (label, user, ingest, read, _) in principal_matrix() {
                let user_id = user.user_id.clone();
                let c = ctx(Some(user));
                let ingest_result = c.require_metrics_ingest_service();
                let read_result = c.require_metrics_read_service();
                match (ingest, ingest_result) {
                    (true, Ok(granted)) => assert_eq!(granted.user_id, user_id),
                    (false, Err(ThothError::Unauthorised)) => {}
                    (expected, other) => {
                        panic!("{label}: ingest guard expected {expected}, got {other:?}")
                    }
                }
                match (read, read_result) {
                    (true, Ok(granted)) => assert_eq!(granted.user_id, user_id),
                    (false, Err(ThothError::Unauthorised)) => {}
                    (expected, other) => {
                        panic!("{label}: read guard expected {expected}, got {other:?}")
                    }
                }
            }
        }

        #[test]
        fn the_metrics_guards_grant_nothing_to_the_existing_guards_and_vice_versa() {
            let ingest = ctx(Some(user_with_roles(&["METRICS_INGEST_SERVICE"])));
            let read = ctx(Some(user_with_roles(&["METRICS_READ_SERVICE"])));
            for (label, c) in [("ingest", &ingest), ("read", &read)] {
                assert!(
                    matches!(c.require_superuser(), Err(ThothError::Unauthorised)),
                    "{label} must not pass the superuser guard"
                );
                assert!(
                    matches!(
                        c.require_dissemination_worker(),
                        Err(ThothError::Unauthorised)
                    ),
                    "{label} must not pass the worker guard"
                );
            }
            let superuser = ctx(Some(user_with_roles(&["SUPERUSER"])));
            assert!(superuser.require_superuser().is_ok());
            assert!(matches!(
                superuser.require_metrics_ingest_service(),
                Err(ThothError::Unauthorised)
            ));
            assert!(matches!(
                superuser.require_metrics_read_service(),
                Err(ThothError::Unauthorised)
            ));
        }
    }

    #[test]
    fn is_dissemination_worker_checks_project_roles_key() {
        let mut roles: HashMap<String, HashMap<String, String>> = HashMap::new();
        roles.insert(
            Role::DisseminationWorker.as_ref().to_string(),
            HashMap::new(),
        );

        let user = mk_user(Some(roles));
        assert!(user.is_dissemination_worker());

        assert!(!mk_user(None).is_dissemination_worker());
    }

    #[test]
    fn neither_superuser_nor_the_worker_role_implies_the_other() {
        let mut superuser_roles: HashMap<String, HashMap<String, String>> = HashMap::new();
        superuser_roles.insert(Role::Superuser.as_ref().to_string(), HashMap::new());
        let superuser = mk_user(Some(superuser_roles));
        assert!(superuser.is_superuser());
        assert!(
            !superuser.is_dissemination_worker(),
            "SUPERUSER must not confer machine-role authority"
        );

        let mut worker_roles: HashMap<String, HashMap<String, String>> = HashMap::new();
        worker_roles.insert(
            Role::DisseminationWorker.as_ref().to_string(),
            HashMap::new(),
        );
        let worker = mk_user(Some(worker_roles));
        assert!(worker.is_dissemination_worker());
        assert!(
            !worker.is_superuser(),
            "a machine role must not confer administrative authority"
        );
    }

    #[test]
    fn a_worker_only_account_holds_no_publisher_scope_or_permission() {
        let mut roles: HashMap<String, HashMap<String, String>> = HashMap::new();
        // ZITADEL may still carry an organisation key under an unscoped role;
        // it is not a publisher this account may act for.
        roles.insert(
            Role::DisseminationWorker.as_ref().to_string(),
            scoped("org-1"),
        );
        let user = mk_user(Some(roles));

        assert!(
            user.publisher_org_ids().is_empty(),
            "a worker account must not appear to hold publisher organisations"
        );
        assert_eq!(
            user.permissions_for_org("org-1"),
            PublisherPermissions::default(),
            "the worker role confers no publisher_admin, work_lifecycle or cdn_write capability"
        );
        assert_eq!(
            user.permissions_for_org("org-2"),
            PublisherPermissions::default()
        );
        assert!(!user.has_role_for_org(Role::PublisherUser, "org-1"));
        assert!(!user.has_role_for_org(Role::CdnWrite, "org-1"));
    }

    #[test]
    fn a_ror_sync_machine_only_account_holds_no_publisher_scope() {
        // ZITADEL may carry an organisation key under an unscoped role; it is
        // not a publisher the account may act for.
        let mut roles: HashMap<String, HashMap<String, String>> = HashMap::new();
        roles.insert(Role::RorSyncService.as_ref().to_string(), scoped("org-1"));
        let user = mk_user(Some(roles));
        assert!(
            user.publisher_org_ids().is_empty(),
            "a ROR sync machine account must not appear to hold publisher organisations"
        );
        assert_eq!(
            user.permissions_for_org("org-1"),
            PublisherPermissions::default()
        );
        assert_eq!(
            user.permissions_for_org("org-2"),
            PublisherPermissions::default()
        );
        assert!(!user.has_role_for_org(Role::PublisherUser, "org-1"));
        assert!(!user.has_role_for_org(Role::CdnWrite, "org-1"));
    }

    #[test]
    fn publisher_org_ids_still_collects_scoped_roles_alongside_the_ror_sync_role() {
        let mut roles: HashMap<String, HashMap<String, String>> = HashMap::new();
        roles.insert(Role::PublisherUser.as_ref().to_string(), scoped("org-1"));
        roles.insert(Role::RorSyncService.as_ref().to_string(), scoped("org-9"));
        let user = mk_user(Some(roles));
        assert_eq!(
            user.publisher_org_ids(),
            vec!["org-1".to_string()],
            "only the genuinely publisher-scoped role contributes organisations"
        );
        assert!(user.has_role_for_org(Role::PublisherUser, "org-1"));
        assert!(user.is_ror_sync_service());
    }

    #[test]
    fn publisher_org_ids_still_collects_scoped_roles_alongside_the_worker_role() {
        let mut roles: HashMap<String, HashMap<String, String>> = HashMap::new();
        roles.insert(Role::PublisherUser.as_ref().to_string(), scoped("org-1"));
        roles.insert(
            Role::DisseminationWorker.as_ref().to_string(),
            scoped("org-9"),
        );

        let user = mk_user(Some(roles));
        assert_eq!(user.publisher_org_ids(), vec!["org-1".to_string()]);
    }

    #[test]
    fn is_superuser_checks_project_roles_key() {
        let mut roles: HashMap<String, HashMap<String, String>> = HashMap::new();
        roles.insert(Role::Superuser.as_ref().to_string(), HashMap::new());

        let user = mk_user(Some(roles));
        assert!(user.is_superuser());

        let user = mk_user(None);
        assert!(!user.is_superuser());
    }

    #[test]
    fn has_role_for_org_requires_scope_match() {
        let mut roles: HashMap<String, HashMap<String, String>> = HashMap::new();
        roles.insert(Role::PublisherUser.as_ref().to_string(), scoped("org-1"));

        let user = mk_user(Some(roles));
        assert!(user.has_role_for_org(Role::PublisherUser, "org-1"));
        assert!(!user.has_role_for_org(Role::PublisherUser, "org-2"));
        assert!(!user.has_role_for_org(Role::PublisherAdmin, "org-1"));
    }

    #[test]
    fn publisher_org_ids_collects_all_scoped_orgs_except_superuser() {
        let mut roles: HashMap<String, HashMap<String, String>> = HashMap::new();
        roles.insert(Role::PublisherUser.as_ref().to_string(), scoped("org-1"));

        // add another role with overlapping and new orgs
        let mut admin_scoped = scoped("org-2");
        admin_scoped.insert("org-1".to_string(), "label".to_string());
        roles.insert(Role::PublisherAdmin.as_ref().to_string(), admin_scoped);

        let user = mk_user(Some(roles));
        let orgs = user.publisher_org_ids();

        assert_eq!(orgs, vec!["org-1".to_string(), "org-2".to_string()]);
    }

    #[test]
    fn publisher_org_ids_is_empty_for_superuser() {
        let mut roles: HashMap<String, HashMap<String, String>> = HashMap::new();
        roles.insert(Role::Superuser.as_ref().to_string(), HashMap::new());

        let user = mk_user(Some(roles));
        assert!(user.publisher_org_ids().is_empty());
    }

    #[test]
    fn permissions_for_org_sets_booleans_from_roles() {
        let mut roles: HashMap<String, HashMap<String, String>> = HashMap::new();
        roles.insert(Role::PublisherAdmin.as_ref().to_string(), scoped("org-1"));
        roles.insert(Role::WorkLifecycle.as_ref().to_string(), scoped("org-1"));

        let user = mk_user(Some(roles));
        let p = user.permissions_for_org("org-1");

        assert!(p.publisher_admin);
        assert!(p.work_lifecycle);
        assert!(!p.cdn_write);

        // different org should yield no permissions
        let p = user.permissions_for_org("org-2");
        assert_eq!(p, PublisherPermissions::default());
    }

    #[test]
    fn permissions_for_org_all_true_for_superuser() {
        let mut roles: HashMap<String, HashMap<String, String>> = HashMap::new();
        roles.insert(Role::Superuser.as_ref().to_string(), HashMap::new());

        let user = mk_user(Some(roles));
        let p = user.permissions_for_org("any");

        assert_eq!(p, PublisherPermissions::for_superuser());
    }
}

#[cfg(test)]
mod package_rule_tests {
    use super::*;

    const PACKAGES: [ThothPackage; 4] = [
        ThothPackage::Oasis,
        ThothPackage::Obelisk,
        ThothPackage::Sphinx,
        ThothPackage::Pyramid,
    ];

    const ALL_ROLES: [Role; 9] = [
        Role::Superuser,
        Role::PublisherAdmin,
        Role::PublisherUser,
        Role::WorkLifecycle,
        Role::CdnWrite,
        Role::DisseminationWorker,
        Role::MetricsIngestService,
        Role::MetricsReadService,
        Role::RorSyncService,
    ];

    #[test]
    fn with_the_rule_off_every_role_permits_on_every_package() {
        for package in PACKAGES {
            for role in ALL_ROLES {
                assert!(package_rule_permits(PackageRule::Off, role, package));
            }
        }
    }

    #[test]
    fn with_the_rule_on_only_cdn_write_depends_on_the_package() {
        for package in PACKAGES {
            for role in ALL_ROLES {
                let expected = role != Role::CdnWrite || package != ThothPackage::Oasis;
                assert_eq!(
                    package_rule_permits(PackageRule::On, role, package),
                    expected,
                    "{role:?} {package}"
                );
            }
        }
    }

    #[test]
    fn applying_the_rule_changes_only_cdn_write() {
        let held = PublisherPermissions {
            publisher_admin: true,
            work_lifecycle: true,
            cdn_write: true,
        };
        assert_eq!(
            apply_package_rule(held, PackageRule::Off, ThothPackage::Oasis),
            held
        );
        assert_eq!(
            apply_package_rule(held, PackageRule::On, ThothPackage::Oasis),
            PublisherPermissions {
                cdn_write: false,
                ..held
            }
        );
        assert_eq!(
            apply_package_rule(held, PackageRule::On, ThothPackage::Sphinx),
            held
        );
        // The rule never grants.
        let none = PublisherPermissions::default();
        for package in PACKAGES {
            for rule in [PackageRule::Off, PackageRule::On] {
                assert_eq!(apply_package_rule(none, rule, package), none);
            }
        }
    }
}
