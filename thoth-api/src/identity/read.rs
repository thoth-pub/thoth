//! The superuser directory reads (ADR-0018 section 4.5, "read the directory,
//! one person, one publisher's access").
//!
//! Everything here is pure over an [`IdentityDirectory`]: the resolvers look
//! publishers up in the database and hand the facts in, so these functions
//! need no database and no network in tests.

use std::collections::{BTreeMap, BTreeSet};

use thoth_errors::{ThothError, ThothResult};

use super::directory::{
    AuthorizationFilter, IdentityDirectory, RawAuthorization, RawUser, RawUserKind,
};
use crate::model::publisher::{ManagedRole, ThothPackage};
use crate::model::Uuid;

/// The base roles of a preset (ADR-0018 section 4.5 rule 1).
const USER_BASE: [ManagedRole; 2] = [ManagedRole::PublisherUser, ManagedRole::WorkLifecycle];
const ADMIN_BASE: [ManagedRole; 3] = [
    ManagedRole::PublisherUser,
    ManagedRole::PublisherAdmin,
    ManagedRole::WorkLifecycle,
];

/// A role preset. Thoth stores none: it is read from a grant (section 4.7
/// item 4) as the preset whose base roles equal the grant's base roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    User,
    Admin,
}

impl Preset {
    fn base_roles(self) -> &'static [ManagedRole] {
        match self {
            Preset::User => &USER_BASE,
            Preset::Admin => &ADMIN_BASE,
        }
    }

    /// The target of one person at one publisher: the preset's base roles
    /// plus the package-dependent roles the package allows (section 4.7
    /// item 4).
    pub fn target(self, package: ThothPackage) -> BTreeSet<ManagedRole> {
        let mut roles: BTreeSet<ManagedRole> = self.base_roles().iter().copied().collect();
        roles.extend(
            ManagedRole::ALL
                .into_iter()
                .filter(|role| role.is_package_dependent() && package.allows_managed_role(*role)),
        );
        roles
    }
}

/// The kind of account behind a grant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountKind {
    Human,
    Machine,
    /// Not reported by ZITADEL, or not found.
    Unknown,
}

/// What a grant holds, judged against the package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantAssessment {
    /// The managed roles of the grant, in the fixed order of
    /// [`ManagedRole::ALL`].
    pub managed_roles: Vec<ManagedRole>,
    /// Whether the grant also holds a role key outside the four managed roles
    /// (`SUPERUSER`, a machine role, anything future). Such an account is
    /// protected under ADR-0018 section 4.5 rule 3.
    pub holds_unmanaged_roles: bool,
    /// The preset the grant has, if its base roles equal one exactly and the
    /// account is human. A grant without a preset has no target.
    pub preset: Option<Preset>,
    /// Roles of the target that the grant lacks. Empty without a preset or
    /// without a known package.
    pub missing: Vec<ManagedRole>,
    /// Managed roles the grant holds that the package does not allow. Judged
    /// whatever the preset, and empty without a known package.
    pub excess: Vec<ManagedRole>,
}

/// Judge one grant's role keys against a package.
///
/// `package` is `None` for an organisation that no publisher links to; then
/// nothing can be called missing or excess.
pub fn assess_grant(
    role_keys: &[String],
    package: Option<ThothPackage>,
    kind: AccountKind,
) -> GrantAssessment {
    let held: BTreeSet<ManagedRole> = role_keys
        .iter()
        .filter_map(|key| ManagedRole::from_key(key))
        .collect();
    let holds_unmanaged_roles = role_keys
        .iter()
        .any(|key| ManagedRole::from_key(key).is_none());

    let base_held: BTreeSet<ManagedRole> = held
        .iter()
        .copied()
        .filter(|role| !role.is_package_dependent())
        .collect();
    let preset = if kind == AccountKind::Human {
        [Preset::User, Preset::Admin].into_iter().find(|preset| {
            preset.base_roles().iter().copied().collect::<BTreeSet<_>>() == base_held
        })
    } else {
        None
    };

    let (missing, excess) = match package {
        Some(package) => {
            let excess = held
                .iter()
                .copied()
                .filter(|role| !package.allows_managed_role(*role))
                .collect();
            let missing = preset
                .map(|preset| preset.target(package).difference(&held).copied().collect())
                .unwrap_or_default();
            (missing, excess)
        }
        None => (Vec::new(), Vec::new()),
    };

    GrantAssessment {
        managed_roles: held.into_iter().collect(),
        holds_unmanaged_roles,
        preset,
        missing,
        excess,
    }
}

/// The facts about a publisher that the reads need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublisherFacts {
    pub id: Uuid,
    pub name: String,
    pub package: ThothPackage,
    pub zitadel_id: Option<String>,
}

/// One person's access at one publisher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonAccess {
    pub user_id: String,
    pub kind: AccountKind,
    pub state: Option<String>,
    pub login_name: Option<String>,
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub email_verified: Option<bool>,
    pub grant: GrantAssessment,
}

/// One publisher's access list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublisherAccess {
    pub publisher: PublisherFacts,
    /// Whether the publisher has a ZITADEL organisation (`zitadel_id`).
    pub linked: bool,
    pub people: Vec<PersonAccess>,
}

/// One grant of a person, with the publisher its organisation links to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonGrant {
    pub org_id: String,
    pub publisher: Option<PublisherFacts>,
    pub grant: GrantAssessment,
}

/// One person across publishers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonAccessAll {
    pub user_id: String,
    pub kind: AccountKind,
    pub state: Option<String>,
    pub login_name: Option<String>,
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub email_verified: Option<bool>,
    pub grants: Vec<PersonGrant>,
}

/// ZITADEL IDs are decimal strings. Refusing anything else keeps a caller's
/// text out of the identity provider request.
pub fn validate_zitadel_id(value: &str) -> ThothResult<()> {
    if (1..=32).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit()) {
        Ok(())
    } else {
        Err(ThothError::InternalError("Invalid user ID.".to_string()))
    }
}

/// Merge rows for the same (user, organisation) into one with the union of
/// their roles, so a repeated row cannot make a grant look smaller.
fn merge_grants(rows: Vec<RawAuthorization>) -> BTreeMap<(String, String), BTreeSet<String>> {
    let mut merged: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for row in rows {
        merged
            .entry((row.org_id, row.user_id))
            .or_default()
            .extend(row.roles);
    }
    merged
}

struct UserFacts {
    kind: AccountKind,
    state: Option<String>,
    login_name: Option<String>,
    display_name: Option<String>,
    email: Option<String>,
    email_verified: Option<bool>,
}

fn user_facts(user: Option<&RawUser>) -> UserFacts {
    match user {
        None => UserFacts {
            kind: AccountKind::Unknown,
            state: None,
            login_name: None,
            display_name: None,
            email: None,
            email_verified: None,
        },
        Some(user) => {
            let (kind, display_name, email, email_verified) = match &user.kind {
                RawUserKind::Human {
                    display_name,
                    email,
                    email_verified,
                } => (
                    AccountKind::Human,
                    display_name.clone(),
                    email.clone(),
                    Some(*email_verified),
                ),
                RawUserKind::Machine { name } => (AccountKind::Machine, name.clone(), None, None),
                RawUserKind::Unknown => (AccountKind::Unknown, None, None, None),
            };
            UserFacts {
                kind,
                state: user.state.clone(),
                login_name: user.login_name.clone(),
                display_name,
                email,
                email_verified,
            }
        }
    }
}

/// One publisher's access list. A publisher without an organisation has
/// none and makes no call.
pub async fn publisher_access(
    directory: &dyn IdentityDirectory,
    publisher: PublisherFacts,
) -> ThothResult<PublisherAccess> {
    let Some(org_id) = publisher.zitadel_id.clone() else {
        return Ok(PublisherAccess {
            publisher,
            linked: false,
            people: Vec::new(),
        });
    };

    let rows = directory
        .list_authorizations(&AuthorizationFilter::Organisation(org_id.clone()))
        .await?;
    // The directory already drops other organisations; keep the guarantee
    // here too, so a faulty implementation cannot leak another publisher.
    let rows: Vec<RawAuthorization> = rows.into_iter().filter(|r| r.org_id == org_id).collect();
    let merged = merge_grants(rows);

    let user_ids: Vec<String> = merged.keys().map(|(_, user)| user.clone()).collect();
    let users = if user_ids.is_empty() {
        Vec::new()
    } else {
        directory.list_users(&user_ids).await?
    };

    let mut people: Vec<PersonAccess> = merged
        .into_iter()
        .map(|((_, user_id), roles)| {
            let raw = users.iter().find(|u| u.user_id == user_id);
            let facts = user_facts(raw);
            let role_keys: Vec<String> = roles.into_iter().collect();
            PersonAccess {
                grant: assess_grant(&role_keys, Some(publisher.package), facts.kind),
                user_id,
                kind: facts.kind,
                state: facts.state,
                login_name: facts.login_name,
                display_name: facts.display_name,
                email: facts.email,
                email_verified: facts.email_verified,
            }
        })
        .collect();
    people.sort_by(|a, b| {
        a.display_name
            .as_deref()
            .unwrap_or("")
            .to_lowercase()
            .cmp(&b.display_name.as_deref().unwrap_or("").to_lowercase())
            .then_with(|| a.user_id.cmp(&b.user_id))
    });

    Ok(PublisherAccess {
        publisher,
        linked: true,
        people,
    })
}

/// The raw material of a person read: their grants and their account.
pub struct PersonRaw {
    pub grants: BTreeMap<String, BTreeSet<String>>,
    pub user: Option<RawUser>,
}

/// Read one person's grants and account. The caller maps the organisations to
/// publishers, then calls [`assess_person`].
pub async fn read_person(
    directory: &dyn IdentityDirectory,
    user_id: &str,
) -> ThothResult<PersonRaw> {
    validate_zitadel_id(user_id)?;
    let rows = directory
        .list_authorizations(&AuthorizationFilter::User(user_id.to_string()))
        .await?;
    let rows: Vec<RawAuthorization> = rows.into_iter().filter(|r| r.user_id == user_id).collect();
    let grants = merge_grants(rows)
        .into_iter()
        .map(|((org, _), roles)| (org, roles))
        .collect();
    let ids = [user_id.to_string()];
    let user = directory
        .list_users(&ids)
        .await?
        .into_iter()
        .find(|u| u.user_id == user_id);
    Ok(PersonRaw { grants, user })
}

/// Judge a person's grants against the publishers their organisations link
/// to. `None` when ZITADEL knows neither the account nor any grant of it.
pub fn assess_person(
    user_id: &str,
    raw: PersonRaw,
    publishers_by_org: &BTreeMap<String, PublisherFacts>,
) -> Option<PersonAccessAll> {
    if raw.user.is_none() && raw.grants.is_empty() {
        return None;
    }
    let facts = user_facts(raw.user.as_ref());
    let grants = raw
        .grants
        .into_iter()
        .map(|(org_id, roles)| {
            let publisher = publishers_by_org.get(&org_id).cloned();
            let role_keys: Vec<String> = roles.into_iter().collect();
            PersonGrant {
                grant: assess_grant(
                    &role_keys,
                    publisher.as_ref().map(|p| p.package),
                    facts.kind,
                ),
                org_id,
                publisher,
            }
        })
        .collect();
    Some(PersonAccessAll {
        user_id: user_id.to_string(),
        kind: facts.kind,
        state: facts.state,
        login_name: facts.login_name,
        display_name: facts.display_name,
        email: facts.email,
        email_verified: facts.email_verified,
        grants,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::fake::FakeDirectory;

    fn keys(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn grant(user: &str, org: &str, roles: &[&str]) -> RawAuthorization {
        RawAuthorization {
            user_id: user.to_string(),
            org_id: org.to_string(),
            roles: keys(roles),
        }
    }

    fn human(id: &str, name: &str) -> RawUser {
        RawUser {
            user_id: id.to_string(),
            state: Some("USER_STATE_ACTIVE".to_string()),
            login_name: Some(format!("{name}@example.org")),
            kind: RawUserKind::Human {
                display_name: Some(name.to_string()),
                email: Some(format!("{name}@example.org")),
                email_verified: true,
            },
        }
    }

    fn publisher(package: ThothPackage, org: Option<&str>) -> PublisherFacts {
        PublisherFacts {
            id: Uuid::new_v4(),
            name: "Press".to_string(),
            package,
            zitadel_id: org.map(str::to_string),
        }
    }

    const USER: [&str; 2] = ["PUBLISHER_USER", "WORK_LIFECYCLE"];
    const ADMIN: [&str; 3] = ["PUBLISHER_USER", "PUBLISHER_ADMIN", "WORK_LIFECYCLE"];

    #[test]
    fn presets_are_read_from_base_roles_exactly() {
        let human = AccountKind::Human;
        let pkg = Some(ThothPackage::Oasis);
        assert_eq!(
            assess_grant(&keys(&USER), pkg, human).preset,
            Some(Preset::User)
        );
        assert_eq!(
            assess_grant(&keys(&ADMIN), pkg, human).preset,
            Some(Preset::Admin)
        );
        // CDN_WRITE is not a base role: it does not change the preset.
        let with_cdn = [USER.as_slice(), &["CDN_WRITE"]].concat();
        assert_eq!(
            assess_grant(&keys(&with_cdn), pkg, human).preset,
            Some(Preset::User)
        );
        // Anything else has no preset and so no target.
        for roles in [
            vec!["PUBLISHER_USER"],
            vec!["PUBLISHER_USER", "PUBLISHER_ADMIN"],
            vec!["WORK_LIFECYCLE"],
            vec![],
        ] {
            let assessed = assess_grant(&keys(&roles), pkg, human);
            assert_eq!(assessed.preset, None, "{roles:?}");
            assert!(assessed.missing.is_empty());
        }
    }

    #[test]
    fn machine_and_unknown_accounts_never_have_a_preset() {
        for kind in [AccountKind::Machine, AccountKind::Unknown] {
            let assessed = assess_grant(&keys(&ADMIN), Some(ThothPackage::Sphinx), kind);
            assert_eq!(assessed.preset, None);
            assert!(assessed.missing.is_empty());
        }
    }

    #[test]
    fn the_target_follows_the_package() {
        let human = AccountKind::Human;
        // A preset user on Obelisk lacks CDN_WRITE.
        let obelisk = assess_grant(&keys(&USER), Some(ThothPackage::Obelisk), human);
        assert_eq!(obelisk.missing, vec![ManagedRole::CdnWrite]);
        assert!(obelisk.excess.is_empty());
        // The same grant on Oasis is complete.
        let oasis = assess_grant(&keys(&USER), Some(ThothPackage::Oasis), human);
        assert!(oasis.missing.is_empty() && oasis.excess.is_empty());
        // CDN_WRITE on Oasis is excess, whatever the preset.
        let held = [USER.as_slice(), &["CDN_WRITE"]].concat();
        let excess = assess_grant(&keys(&held), Some(ThothPackage::Oasis), human);
        assert_eq!(excess.excess, vec![ManagedRole::CdnWrite]);
        let no_preset = assess_grant(&keys(&["CDN_WRITE"]), Some(ThothPackage::Oasis), human);
        assert_eq!(no_preset.preset, None);
        assert_eq!(no_preset.excess, vec![ManagedRole::CdnWrite]);
    }

    #[test]
    fn an_unlinked_organisation_has_no_missing_or_excess() {
        let held = [ADMIN.as_slice(), &["CDN_WRITE"]].concat();
        let assessed = assess_grant(&keys(&held), None, AccountKind::Human);
        assert!(assessed.missing.is_empty() && assessed.excess.is_empty());
        assert_eq!(assessed.preset, Some(Preset::Admin));
    }

    #[test]
    fn unmanaged_roles_are_flagged_and_never_counted_as_managed() {
        let held = [USER.as_slice(), &["SUPERUSER", "METRICS_INGEST_SERVICE"]].concat();
        let assessed = assess_grant(&keys(&held), Some(ThothPackage::Oasis), AccountKind::Human);
        assert!(assessed.holds_unmanaged_roles);
        assert_eq!(
            assessed.managed_roles,
            vec![ManagedRole::PublisherUser, ManagedRole::WorkLifecycle]
        );
        assert!(!assess_grant(&keys(&USER), None, AccountKind::Human).holds_unmanaged_roles);
    }

    #[tokio::test]
    async fn a_publisher_without_an_organisation_makes_no_call() {
        let directory = FakeDirectory::default();
        let access = publisher_access(&directory, publisher(ThothPackage::Sphinx, None))
            .await
            .unwrap();
        assert!(!access.linked && access.people.is_empty());
        assert_eq!(directory.call_count(), 0);
    }

    #[tokio::test]
    async fn publisher_access_lists_only_its_own_organisation_sorted_by_name() {
        let directory = FakeDirectory::with(
            vec![
                grant("2", "org-a", &USER),
                grant("1", "org-a", &ADMIN),
                grant("3", "org-b", &ADMIN),
            ],
            vec![human("1", "Zed"), human("2", "Amy"), human("3", "Other")],
        );
        let access = publisher_access(&directory, publisher(ThothPackage::Oasis, Some("org-a")))
            .await
            .unwrap();
        let names: Vec<_> = access
            .people
            .iter()
            .map(|p| p.display_name.clone().unwrap())
            .collect();
        assert_eq!(names, vec!["Amy", "Zed"]);
        assert!(access.people.iter().all(|p| p.user_id != "3"));
        assert_eq!(access.people[1].grant.preset, Some(Preset::Admin));
    }

    #[tokio::test]
    async fn a_user_zitadel_does_not_know_is_unknown_and_protected_not_dropped() {
        let directory = FakeDirectory::with(vec![grant("9", "org-a", &ADMIN)], vec![]);
        let access = publisher_access(&directory, publisher(ThothPackage::Oasis, Some("org-a")))
            .await
            .unwrap();
        assert_eq!(access.people.len(), 1);
        assert_eq!(access.people[0].kind, AccountKind::Unknown);
        assert_eq!(access.people[0].grant.preset, None);
    }

    #[tokio::test]
    async fn repeated_rows_for_one_grant_are_unioned() {
        let directory = FakeDirectory::with(
            vec![
                grant("1", "org-a", &["PUBLISHER_USER"]),
                grant("1", "org-a", &["WORK_LIFECYCLE"]),
            ],
            vec![human("1", "Amy")],
        );
        let access = publisher_access(&directory, publisher(ThothPackage::Oasis, Some("org-a")))
            .await
            .unwrap();
        assert_eq!(access.people.len(), 1);
        assert_eq!(access.people[0].grant.preset, Some(Preset::User));
    }

    #[tokio::test]
    async fn a_directory_failure_is_an_error_never_an_empty_list() {
        let directory =
            FakeDirectory::with(vec![grant("1", "org-a", &USER)], vec![human("1", "A")]);
        directory.set_failing(true);
        assert!(
            publisher_access(&directory, publisher(ThothPackage::Oasis, Some("org-a")))
                .await
                .is_err()
        );
        assert!(read_person(&directory, "1").await.is_err());
    }

    #[tokio::test]
    async fn a_person_read_joins_organisations_to_publishers() {
        let directory = FakeDirectory::with(
            vec![
                grant("1", "org-a", &USER),
                grant("1", "org-x", &USER),
                grant("2", "org-a", &ADMIN),
            ],
            vec![human("1", "Amy"), human("2", "Bo")],
        );
        let raw = read_person(&directory, "1").await.unwrap();
        let mut by_org = BTreeMap::new();
        by_org.insert(
            "org-a".to_string(),
            publisher(ThothPackage::Obelisk, Some("org-a")),
        );
        let person = assess_person("1", raw, &by_org).unwrap();
        assert_eq!(person.grants.len(), 2);
        let a = person.grants.iter().find(|g| g.org_id == "org-a").unwrap();
        assert!(a.publisher.is_some());
        assert_eq!(a.grant.missing, vec![ManagedRole::CdnWrite]);
        let x = person.grants.iter().find(|g| g.org_id == "org-x").unwrap();
        assert!(x.publisher.is_none() && x.grant.missing.is_empty());
    }

    #[tokio::test]
    async fn an_unknown_person_is_none_and_a_bad_id_is_refused_before_any_call() {
        let directory = FakeDirectory::default();
        let raw = read_person(&directory, "5").await.unwrap();
        assert!(assess_person("5", raw, &BTreeMap::new()).is_none());
        let calls = directory.call_count();
        for bad in [
            "",
            "abc",
            "1 2",
            "1\"}",
            "123456789012345678901234567890123",
        ] {
            assert!(read_person(&directory, bad).await.is_err(), "{bad}");
        }
        assert_eq!(directory.call_count(), calls);
    }
}
