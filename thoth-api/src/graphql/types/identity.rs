//! The superuser identity reads (ADR-0018, `IDENTITY-02`).
//!
//! Every resolver here authorizes the caller as a superuser **before** it
//! looks at the identity settings or makes any ZITADEL call, and it fails
//! closed when the mode is not `READ` (ADR-0018 invariant 3). Nothing is
//! stored; the account fields (names, email) are read live and returned to the
//! staff caller only.
//!
//! The package never appears in these types: it stays readable only through
//! the protected publisher service configuration (BE-03). Each grant carries
//! the verdict of the matrix instead (`missingRoles`, `excessRoles`).

use std::collections::BTreeMap;

use juniper::{FieldResult, GraphQLEnum, GraphQLObject};
use thoth_errors::ThothError;

use crate::graphql::Context;
use crate::identity::read::{
    self, AccountKind, GrantAssessment, PersonAccess, PersonAccessAll, PersonGrant, Preset,
    PublisherAccess, PublisherFacts,
};
use crate::identity::{IdentityDirectory, IdentityMode};
use crate::model::publisher::{ManagedRole, Publisher};
use crate::model::{Crud, Uuid};
use crate::policy::PolicyContext;

#[derive(Debug, Clone, Copy, PartialEq, Eq, GraphQLEnum)]
#[graphql(description = "Whether identity administration reads are served by this API")]
pub enum IdentityAccessMode {
    #[graphql(description = "No identity operation is served")]
    Off,
    #[graphql(description = "Superuser directory reads are served")]
    Read,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, GraphQLEnum)]
#[graphql(
    description = "A role preset, read from a grant: the preset whose base roles equal the grant's base roles exactly"
)]
pub enum IdentityPreset {
    #[graphql(description = "Publisher user and work lifecycle")]
    User,
    #[graphql(description = "Publisher user, publisher admin and work lifecycle")]
    Admin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, GraphQLEnum)]
#[graphql(description = "The kind of account behind a grant")]
pub enum IdentityAccountKind {
    Human,
    #[graphql(description = "A machine user: protected, never given a target")]
    Machine,
    #[graphql(
        description = "The identity provider did not say, or does not know the account: treated as protected"
    )]
    Unknown,
}

impl From<AccountKind> for IdentityAccountKind {
    fn from(kind: AccountKind) -> Self {
        match kind {
            AccountKind::Human => IdentityAccountKind::Human,
            AccountKind::Machine => IdentityAccountKind::Machine,
            AccountKind::Unknown => IdentityAccountKind::Unknown,
        }
    }
}

impl From<Preset> for IdentityPreset {
    fn from(preset: Preset) -> Self {
        match preset {
            Preset::User => IdentityPreset::User,
            Preset::Admin => IdentityPreset::Admin,
        }
    }
}

#[derive(Debug, Clone, GraphQLObject)]
#[graphql(description = "The identity administration settings of this API")]
pub struct IdentityStatus {
    #[graphql(description = "The effective mode. A deployment without a credential is OFF")]
    pub mode: IdentityAccessMode,
    #[graphql(
        description = "Whether a publisher-scoped role counts only while the publisher's package allows it"
    )]
    pub package_rule_on: bool,
}

#[derive(Debug, Clone, GraphQLObject)]
#[graphql(description = "What one grant holds, judged against the publisher's package")]
pub struct IdentityGrant {
    #[graphql(description = "The managed roles the grant holds")]
    pub roles: Vec<ManagedRole>,
    #[graphql(
        description = "A hint: whether the account also holds a role outside the managed roles in this project (SUPERUSER, a machine role, a future role). It does not see grants in other projects"
    )]
    pub holds_unmanaged_roles: bool,
    #[graphql(description = "The preset of the grant, if its base roles equal one exactly")]
    pub preset: Option<IdentityPreset>,
    #[graphql(description = "Roles of the target the grant lacks")]
    pub missing_roles: Vec<ManagedRole>,
    #[graphql(description = "Roles the grant holds that the package does not allow")]
    pub excess_roles: Vec<ManagedRole>,
}

impl From<GrantAssessment> for IdentityGrant {
    fn from(grant: GrantAssessment) -> Self {
        IdentityGrant {
            roles: grant.managed_roles,
            holds_unmanaged_roles: grant.holds_unmanaged_roles,
            preset: grant.preset.map(Into::into),
            missing_roles: grant.missing,
            excess_roles: grant.excess,
        }
    }
}

#[derive(Debug, Clone, GraphQLObject)]
#[graphql(description = "One person's access at one publisher")]
pub struct IdentityPublisherPerson {
    pub user_id: String,
    pub account_kind: IdentityAccountKind,
    pub state: Option<String>,
    pub login_name: Option<String>,
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub email_verified: Option<bool>,
    pub grant: IdentityGrant,
}

impl From<PersonAccess> for IdentityPublisherPerson {
    fn from(person: PersonAccess) -> Self {
        IdentityPublisherPerson {
            user_id: person.user_id,
            account_kind: person.kind.into(),
            state: person.state,
            login_name: person.login_name,
            display_name: person.display_name,
            email: person.email,
            email_verified: person.email_verified,
            grant: person.grant.into(),
        }
    }
}

#[derive(Debug, Clone, GraphQLObject)]
#[graphql(description = "Who has access to one publisher, read from the identity provider")]
pub struct IdentityPublisherAccess {
    pub publisher_id: Uuid,
    pub publisher_name: String,
    #[graphql(description = "Whether the publisher has an identity organisation to read")]
    pub linked: bool,
    pub people: Vec<IdentityPublisherPerson>,
}

impl From<PublisherAccess> for IdentityPublisherAccess {
    fn from(access: PublisherAccess) -> Self {
        IdentityPublisherAccess {
            publisher_id: access.publisher.id,
            publisher_name: access.publisher.name,
            linked: access.linked,
            people: access.people.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Clone, GraphQLObject)]
#[graphql(description = "One grant of a person, in one organisation")]
pub struct IdentityAccountGrant {
    pub organisation_id: String,
    #[graphql(description = "The publisher the organisation is linked to, if any")]
    pub publisher_id: Option<Uuid>,
    pub publisher_name: Option<String>,
    pub grant: IdentityGrant,
}

impl From<PersonGrant> for IdentityAccountGrant {
    fn from(grant: PersonGrant) -> Self {
        IdentityAccountGrant {
            organisation_id: grant.org_id,
            publisher_id: grant.publisher.as_ref().map(|p| p.id),
            publisher_name: grant.publisher.as_ref().map(|p| p.name.clone()),
            grant: grant.grant.into(),
        }
    }
}

#[derive(Debug, Clone, GraphQLObject)]
#[graphql(description = "One person and every grant they hold in the managed project")]
pub struct IdentityAccount {
    pub user_id: String,
    pub account_kind: IdentityAccountKind,
    pub state: Option<String>,
    pub login_name: Option<String>,
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub email_verified: Option<bool>,
    pub grants: Vec<IdentityAccountGrant>,
}

impl From<PersonAccessAll> for IdentityAccount {
    fn from(person: PersonAccessAll) -> Self {
        IdentityAccount {
            user_id: person.user_id,
            account_kind: person.kind.into(),
            state: person.state,
            login_name: person.login_name,
            display_name: person.display_name,
            email: person.email,
            email_verified: person.email_verified,
            grants: person.grants.into_iter().map(Into::into).collect(),
        }
    }
}

fn not_enabled() -> ThothError {
    ThothError::InternalError("Identity administration is not enabled.".to_string())
}

fn facts(publisher: Publisher) -> PublisherFacts {
    PublisherFacts {
        id: publisher.publisher_id,
        name: publisher.publisher_name,
        package: publisher.subscription_package,
        zitadel_id: publisher.zitadel_id,
    }
}

/// The directory for a read, after the superuser check and the mode check, in
/// that order.
fn directory(context: &Context) -> FieldResult<&dyn IdentityDirectory> {
    context.require_superuser()?;
    match context.identity.read_directory() {
        Some(directory) => Ok(directory.as_ref()),
        None => Err(not_enabled().into()),
    }
}

pub fn identity_status(context: &Context) -> FieldResult<IdentityStatus> {
    context.require_superuser()?;
    Ok(IdentityStatus {
        mode: match context.identity.mode() {
            IdentityMode::Off => IdentityAccessMode::Off,
            IdentityMode::Read => IdentityAccessMode::Read,
        },
        package_rule_on: context.identity.package_rule().is_on(),
    })
}

pub async fn identity_publisher_access(
    context: &Context,
    publisher_id: Uuid,
) -> FieldResult<IdentityPublisherAccess> {
    let directory = directory(context)?;
    let publisher = Publisher::from_id(&context.db, &publisher_id)?;
    Ok(read::publisher_access(directory, facts(publisher))
        .await?
        .into())
}

pub async fn identity_account(
    context: &Context,
    user_id: String,
) -> FieldResult<Option<IdentityAccount>> {
    let directory = directory(context)?;
    let raw = read::read_person(directory, &user_id).await?;
    let org_ids: Vec<String> = raw.grants.keys().cloned().collect();
    let by_org: BTreeMap<String, PublisherFacts> = Publisher::by_zitadel_ids(&context.db, org_ids)?
        .into_iter()
        .filter_map(|publisher| {
            let org = publisher.zitadel_id.clone()?;
            Some((org, facts(publisher)))
        })
        .collect();
    Ok(read::assess_person(&user_id, raw, &by_org).map(Into::into))
}
