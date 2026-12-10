//! `IDENTITY-02` (ADR-0018): the superuser identity reads, the package rule
//! in the publisher guards, and the permissions `me` reports.
//!
//! The directory is an in-memory double that counts its calls, so a denial is
//! proved by "no call was made", not only by an error. No test reaches ZITADEL.

use std::collections::HashMap;
use std::sync::Arc;

use diesel::{sql_query, RunQueryDsl};
use serde_json::{json, Value as JsonValue};
use zitadel::actix::introspection::IntrospectedUser;

use super::{create_schema, Context, GraphQLRequest, Schema};
use crate::db::PgPool;
use crate::identity::fake::FakeDirectory;
use crate::identity::{
    IdentityDirectory, IdentityMode, IdentityRuntime, PackageRule, RawAuthorization, RawUser,
    RawUserKind,
};
use crate::model::publisher::{Publisher, ThothPackage};
use crate::model::tests::db as test_db;
use crate::policy::{PolicyContext, Role};

fn run_sync(schema: &Schema, context: &Context, query: &str) -> JsonValue {
    let request: GraphQLRequest =
        serde_json::from_value(json!({ "query": query })).expect("request");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    serde_json::to_value(runtime.block_on(request.execute(schema, context))).expect("response")
}

fn set_package(pool: &PgPool, publisher: &Publisher, package: ThothPackage) {
    let mut connection = pool.get().expect("connection");
    sql_query(format!(
        "UPDATE publisher SET subscription_package = '{package}' WHERE publisher_id = '{}'",
        publisher.publisher_id
    ))
    .execute(&mut connection)
    .expect("set package");
}

fn scoped_user(user_id: &str, roles: &[(Role, &str)]) -> IntrospectedUser {
    let mut project_roles: HashMap<String, HashMap<String, String>> = HashMap::new();
    for (role, org) in roles {
        project_roles
            .entry(role.as_ref().to_string())
            .or_default()
            .insert((*org).to_string(), "role".to_string());
    }
    let mut user = test_db::test_superuser(user_id);
    user.project_roles = Some(project_roles);
    user
}

fn grant(user: &str, org: &str, roles: &[&str]) -> RawAuthorization {
    RawAuthorization {
        user_id: user.to_string(),
        org_id: org.to_string(),
        roles: roles.iter().map(|r| r.to_string()).collect(),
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

fn runtime(
    mode: IdentityMode,
    rule: PackageRule,
    directory: &Arc<FakeDirectory>,
) -> IdentityRuntime {
    let directory: Arc<dyn IdentityDirectory> = directory.clone();
    IdentityRuntime::new(mode, rule, Some(directory))
}

const READS: [&str; 3] = [
    "{ identityStatus { mode packageRuleOn } }",
    "{ identityPublisherAccess(publisherId: \"00000000-0000-0000-0000-000000000001\") { linked } }",
    "{ identityAccount(userId: \"1\") { userId } }",
];

#[test]
fn every_identity_read_is_denied_to_everyone_but_a_superuser_before_any_call() {
    let (_guard, pool) = test_db::setup_test_db();
    let publisher = test_db::create_publisher(&pool);
    let org = publisher.zitadel_id.clone().unwrap();
    let directory = Arc::new(FakeDirectory::with(vec![], vec![]));
    let schema = create_schema();

    let callers: Vec<(&str, Option<IntrospectedUser>)> = vec![
        ("anonymous", None),
        ("plain user", Some(scoped_user("u", &[]))),
        (
            "publisher admin",
            Some(scoped_user(
                "u",
                &[
                    (Role::PublisherAdmin, &org),
                    (Role::PublisherUser, &org),
                    (Role::CdnWrite, &org),
                ],
            )),
        ),
        (
            "metrics machine",
            Some(scoped_user("u", &[(Role::MetricsIngestService, "")])),
        ),
    ];
    for (label, user) in callers {
        let context = test_db::test_context_for(
            Arc::clone(&pool),
            user.map(|mut u| {
                // `scoped_user` starts from a superuser; strip it for these callers.
                if let Some(roles) = u.project_roles.as_mut() {
                    roles.remove(Role::Superuser.as_ref());
                }
                u
            }),
        )
        .with_identity(runtime(IdentityMode::Read, PackageRule::Off, &directory));
        for query in READS {
            let response = run_sync(&schema, &context, query);
            // A denial is an error with no data and no sign that the mode
            // was even looked at.
            assert!(
                response["data"]
                    .as_object()
                    .is_none_or(|fields| fields.values().all(JsonValue::is_null)),
                "{label}: {query}: {response}"
            );
            let message = response["errors"][0]["message"]
                .as_str()
                .unwrap_or_default();
            assert!(!message.is_empty(), "{label}: {query}: {response}");
            assert!(!message.contains("not enabled"), "{label}: {response}");
        }
    }
    assert_eq!(directory.call_count(), 0, "a denied read must make no call");
}

#[test]
fn identity_reads_are_refused_while_the_mode_is_off_and_make_no_call() {
    let (_guard, pool) = test_db::setup_test_db();
    let publisher = test_db::create_publisher(&pool);
    let directory = Arc::new(FakeDirectory::with(vec![], vec![]));
    let schema = create_schema();
    let context = test_db::test_context_with_user(Arc::clone(&pool), test_db::test_superuser("su"))
        .with_identity(runtime(IdentityMode::Off, PackageRule::Off, &directory));

    let status = run_sync(&schema, &context, READS[0]);
    assert_eq!(status["data"]["identityStatus"]["mode"], "OFF");

    for query in [
        format!(
            "{{ identityPublisherAccess(publisherId: \"{}\") {{ linked }} }}",
            publisher.publisher_id
        ),
        READS[2].to_string(),
    ] {
        let response = run_sync(&schema, &context, &query);
        assert!(response["errors"][0]["message"]
            .as_str()
            .unwrap()
            .contains("not enabled"));
    }
    // Also off with no directory at all (the default context).
    let default = test_db::test_context_with_user(pool, test_db::test_superuser("su"));
    assert!(run_sync(&schema, &default, READS[2])["errors"].is_array());
    assert_eq!(directory.call_count(), 0);
}

#[test]
fn a_superuser_reads_a_publishers_access_judged_against_its_package() {
    let (_guard, pool) = test_db::setup_test_db();
    let publisher = test_db::create_publisher(&pool);
    let org = publisher.zitadel_id.clone().unwrap();
    set_package(&pool, &publisher, ThothPackage::Obelisk);
    let directory = Arc::new(FakeDirectory::with(
        vec![
            grant("1", &org, &["PUBLISHER_USER", "WORK_LIFECYCLE"]),
            grant(
                "2",
                &org,
                &[
                    "PUBLISHER_USER",
                    "WORK_LIFECYCLE",
                    "PUBLISHER_ADMIN",
                    "CDN_WRITE",
                ],
            ),
            grant("3", "someone-elses-org", &["PUBLISHER_USER"]),
        ],
        vec![human("1", "Amy"), human("2", "Bo"), human("3", "Cy")],
    ));
    let schema = create_schema();
    let context = test_db::test_context_with_user(Arc::clone(&pool), test_db::test_superuser("su"))
        .with_identity(runtime(IdentityMode::Read, PackageRule::On, &directory));

    let response = run_sync(
        &schema,
        &context,
        &format!(
            "{{ identityPublisherAccess(publisherId: \"{}\") {{ linked \
             people {{ userId displayName grant {{ roles preset missingRoles excessRoles }} }} }} }}",
            publisher.publisher_id
        ),
    );
    assert!(response.get("errors").is_none(), "{response}");
    let access = &response["data"]["identityPublisherAccess"];
    assert_eq!(access["linked"], true);
    let people = access["people"].as_array().unwrap();
    assert_eq!(
        people.len(),
        2,
        "another organisation's person is not listed"
    );
    assert_eq!(people[0]["displayName"], "Amy");
    assert_eq!(people[0]["grant"]["preset"], "USER");
    assert_eq!(people[0]["grant"]["missingRoles"], json!(["CDN_WRITE"]));
    assert_eq!(people[1]["grant"]["preset"], "ADMIN");
    assert_eq!(people[1]["grant"]["missingRoles"], json!([]));

    let status = run_sync(&schema, &context, READS[0]);
    assert_eq!(status["data"]["identityStatus"]["mode"], "READ");
    assert_eq!(status["data"]["identityStatus"]["packageRuleOn"], true);
}

#[test]
fn a_superuser_reads_one_person_across_publishers_and_a_failure_is_an_error() {
    let (_guard, pool) = test_db::setup_test_db();
    let publisher = test_db::create_publisher(&pool);
    let org = publisher.zitadel_id.clone().unwrap();
    let directory = Arc::new(FakeDirectory::with(
        vec![
            grant(
                "7",
                &org,
                &["PUBLISHER_USER", "WORK_LIFECYCLE", "CDN_WRITE"],
            ),
            grant("7", "unlinked-org", &["PUBLISHER_USER"]),
        ],
        vec![human("7", "Dee")],
    ));
    let schema = create_schema();
    let context = test_db::test_context_with_user(Arc::clone(&pool), test_db::test_superuser("su"))
        .with_identity(runtime(IdentityMode::Read, PackageRule::Off, &directory));
    let query = "{ identityAccount(userId: \"7\") { userId displayName grants { organisationId \
                 publisherId grant { excessRoles } } } }";
    let response = run_sync(&schema, &context, query);
    assert!(response.get("errors").is_none(), "{response}");
    let grants = response["data"]["identityAccount"]["grants"]
        .as_array()
        .unwrap();
    assert_eq!(grants.len(), 2);
    let linked = grants
        .iter()
        .find(|g| g["organisationId"] == org.as_str())
        .unwrap();
    assert_eq!(linked["publisherId"], publisher.publisher_id.to_string());
    // The default package is OASIS, which does not allow CDN_WRITE.
    assert_eq!(linked["grant"]["excessRoles"], json!(["CDN_WRITE"]));
    let unlinked = grants
        .iter()
        .find(|g| g["organisationId"] == "unlinked-org")
        .unwrap();
    assert!(unlinked["publisherId"].is_null());

    // A bad id is refused without a call, and a failing directory is an error.
    let calls = directory.call_count();
    let bad = run_sync(
        &schema,
        &context,
        "{ identityAccount(userId: \"1 OR 1\") { userId } }",
    );
    assert!(bad["errors"].is_array());
    assert_eq!(directory.call_count(), calls);
    directory.set_failing(true);
    let failed = run_sync(&schema, &context, query);
    assert!(failed["errors"].is_array() && failed["data"]["identityAccount"].is_null());
}

// ---- The package rule in the guards and in `me` ------------------------

#[test]
fn the_package_rule_only_changes_cdn_write_and_only_when_on() {
    let (_guard, pool) = test_db::setup_test_db();
    let publisher = test_db::create_publisher(&pool);
    let org = publisher.zitadel_id.clone().unwrap();
    let directory = Arc::new(FakeDirectory::default());

    let all_roles = [
        (Role::PublisherUser, org.as_str()),
        (Role::PublisherAdmin, org.as_str()),
        (Role::WorkLifecycle, org.as_str()),
        (Role::CdnWrite, org.as_str()),
    ];
    for package in [
        ThothPackage::Oasis,
        ThothPackage::Obelisk,
        ThothPackage::Sphinx,
        ThothPackage::Pyramid,
    ] {
        set_package(&pool, &publisher, package);
        for rule in [PackageRule::Off, PackageRule::On] {
            let context = test_db::test_context_with_user(Arc::clone(&pool), {
                let mut user = scoped_user("u", &all_roles);
                user.project_roles
                    .as_mut()
                    .unwrap()
                    .remove(Role::Superuser.as_ref());
                user
            })
            .with_identity(runtime(IdentityMode::Off, rule, &directory));
            let cdn = context.require_role_for_publisher(&publisher, Role::CdnWrite);
            let expected_cdn = rule == PackageRule::Off || package != ThothPackage::Oasis;
            assert_eq!(cdn.is_ok(), expected_cdn, "{package} {rule} CDN_WRITE");
            for role in [
                Role::PublisherUser,
                Role::PublisherAdmin,
                Role::WorkLifecycle,
            ] {
                assert!(
                    context.require_role_for_publisher(&publisher, role).is_ok(),
                    "{package} {rule} {role:?} must be unaffected"
                );
            }
        }
    }
}

#[test]
fn the_package_rule_never_adds_a_role_the_token_lacks_and_spares_superusers() {
    let (_guard, pool) = test_db::setup_test_db();
    let publisher = test_db::create_publisher(&pool);
    let org = publisher.zitadel_id.clone().unwrap();
    set_package(&pool, &publisher, ThothPackage::Sphinx);
    let directory = Arc::new(FakeDirectory::default());

    // Allowed by the package but not granted: still denied with the rule on.
    let mut user = scoped_user("u", &[(Role::PublisherUser, &org)]);
    user.project_roles
        .as_mut()
        .unwrap()
        .remove(Role::Superuser.as_ref());
    let context = test_db::test_context_with_user(Arc::clone(&pool), user).with_identity(runtime(
        IdentityMode::Off,
        PackageRule::On,
        &directory,
    ));
    assert!(context
        .require_role_for_publisher(&publisher, Role::CdnWrite)
        .is_err());

    // Superusers are unaffected, on a package that does not allow CDN_WRITE.
    set_package(&pool, &publisher, ThothPackage::Oasis);
    let superuser =
        test_db::test_context_with_user(Arc::clone(&pool), test_db::test_superuser("su"))
            .with_identity(runtime(IdentityMode::Off, PackageRule::On, &directory));
    assert!(superuser
        .require_role_for_publisher(&publisher, Role::CdnWrite)
        .is_ok());
}

#[test]
fn me_reports_cdn_write_by_package_only_with_the_rule_on() {
    let (_guard, pool) = test_db::setup_test_db();
    let publisher = test_db::create_publisher(&pool);
    let org = publisher.zitadel_id.clone().unwrap();
    let directory = Arc::new(FakeDirectory::default());
    let schema = create_schema();
    let query = "{ me { publisherContexts { permissions { cdnWrite publisherAdmin } } } }";

    let me_cdn = |package: ThothPackage, rule: PackageRule| {
        set_package(&pool, &publisher, package);
        let mut user = scoped_user("u", &[(Role::CdnWrite, &org), (Role::PublisherAdmin, &org)]);
        user.project_roles
            .as_mut()
            .unwrap()
            .remove(Role::Superuser.as_ref());
        let context = test_db::test_context_with_user(Arc::clone(&pool), user)
            .with_identity(runtime(IdentityMode::Off, rule, &directory));
        let response = run_sync(&schema, &context, query);
        assert!(response.get("errors").is_none(), "{response}");
        let permissions = &response["data"]["me"]["publisherContexts"][0]["permissions"];
        assert_eq!(permissions["publisherAdmin"], true, "unaffected");
        permissions["cdnWrite"].as_bool().unwrap()
    };
    assert!(
        me_cdn(ThothPackage::Oasis, PackageRule::Off),
        "today's behaviour"
    );
    assert!(!me_cdn(ThothPackage::Oasis, PackageRule::On));
    assert!(me_cdn(ThothPackage::Obelisk, PackageRule::On));
    assert!(me_cdn(ThothPackage::Sphinx, PackageRule::On));
    assert!(me_cdn(ThothPackage::Pyramid, PackageRule::On));

    // A superuser still sees every permission with the rule on.
    set_package(&pool, &publisher, ThothPackage::Oasis);
    let context = test_db::test_context_with_user(Arc::clone(&pool), test_db::test_superuser("su"))
        .with_identity(runtime(IdentityMode::Off, PackageRule::On, &directory));
    let response = run_sync(&schema, &context, query);
    let all = response["data"]["me"]["publisherContexts"]
        .as_array()
        .unwrap();
    assert!(all.iter().all(|c| c["permissions"]["cdnWrite"] == true));
}
