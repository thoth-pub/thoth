use crate::model::Uuid;
use serde::{Deserialize, Serialize};
use std::fmt;
use strum::Display;
use strum::EnumString;

use crate::graphql::types::inputs::Direction;
use crate::model::Timestamp;
#[cfg(feature = "backend")]
use crate::schema::publisher;
#[cfg(feature = "backend")]
use crate::schema::publisher_history;

#[cfg_attr(
    feature = "backend",
    derive(juniper::GraphQLEnum),
    graphql(description = "Field to use when sorting publishers list")
)]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, EnumString, Display)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PublisherField {
    #[strum(serialize = "ID")]
    PublisherId,
    #[strum(serialize = "Name")]
    #[default]
    PublisherName,
    #[strum(serialize = "ShortName")]
    PublisherShortname,
    #[strum(serialize = "URL")]
    PublisherUrl,
    ZitadelId,
    AccessibilityStatement,
    AccessibilityReportUrl,
    CreatedAt,
    UpdatedAt,
}

#[cfg_attr(
    feature = "backend",
    derive(diesel_derive_enum::DbEnum, juniper::GraphQLEnum),
    graphql(
        description = "Subscription package determining which publisher services a publisher is entitled to"
    ),
    ExistingTypePath = "crate::schema::sql_types::ThothPackage"
)]
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, EnumString, Display,
)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum ThothPackage {
    #[cfg_attr(
        feature = "backend",
        db_rename = "OASIS",
        graphql(description = "Default package, with no publisher-service capabilities")
    )]
    #[default]
    Oasis,
    #[cfg_attr(
        feature = "backend",
        db_rename = "OBELISK",
        graphql(
            description = "Package permitting OAI-PMH eligibility and private managed metrics collection"
        )
    )]
    Obelisk,
    #[cfg_attr(
        feature = "backend",
        db_rename = "SPHINX",
        graphql(
            description = "Package permitting OAI-PMH eligibility and all initial metrics capabilities"
        )
    )]
    Sphinx,
    #[cfg_attr(
        feature = "backend",
        db_rename = "PYRAMID",
        graphql(
            description = "Package permitting OAI-PMH eligibility and all initial metrics capabilities"
        )
    )]
    Pyramid,
}

#[cfg_attr(
    feature = "backend",
    derive(juniper::GraphQLEnum),
    graphql(
        description = "Capability that a subscription package may grant to a publisher. A capability permits a feature but does not configure or activate it"
    )
)]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, EnumString, Display)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum PublisherCapability {
    #[cfg_attr(
        feature = "backend",
        graphql(
            description = "Publisher works may be considered for OAI-PMH after work-level open-licence and lifecycle checks"
        )
    )]
    OaiPmh,
    #[cfg_attr(
        feature = "backend",
        graphql(
            description = "Thoth-managed drivers may collect and retain canonical metrics when a source account and platform/measure configuration are enabled"
        )
    )]
    MetricsCollect,
    #[cfg_attr(
        feature = "backend",
        graphql(
            description = "Publisher users may submit approved publisher-controlled usage or sales reports"
        )
    )]
    MetricsImport,
    #[cfg_attr(
        feature = "backend",
        graphql(
            description = "A Thoth-owned authenticated service may serve publisher dashboard metrics"
        )
    )]
    MetricsDashboard,
    #[cfg_attr(
        feature = "backend",
        graphql(
            description = "Thoth may serve bounded, public, work-level widget metrics for this publisher's works to anonymous callers through the public API"
        )
    )]
    MetricsWidget,
    #[cfg_attr(
        feature = "backend",
        graphql(
            description = "Eligible finalized canonical metrics may create and deliver OPERAS export claims"
        )
    )]
    MetricsOperasExport,
}

const OASIS_CAPABILITIES: &[PublisherCapability] = &[];

const OBELISK_CAPABILITIES: &[PublisherCapability] = &[
    PublisherCapability::OaiPmh,
    PublisherCapability::MetricsCollect,
];

const SPHINX_AND_PYRAMID_CAPABILITIES: &[PublisherCapability] = &[
    PublisherCapability::OaiPmh,
    PublisherCapability::MetricsCollect,
    PublisherCapability::MetricsImport,
    PublisherCapability::MetricsDashboard,
    PublisherCapability::MetricsWidget,
    PublisherCapability::MetricsOperasExport,
];

impl ThothPackage {
    /// The canonical package-to-capability mapping approved by ADR-0001 and
    /// `docs/engineering/decisions/package-capability-matrix.md`. Feature code
    /// must call `has_capability` rather than comparing package names.
    pub fn capabilities(self) -> &'static [PublisherCapability] {
        match self {
            ThothPackage::Oasis => OASIS_CAPABILITIES,
            ThothPackage::Obelisk => OBELISK_CAPABILITIES,
            ThothPackage::Sphinx => SPHINX_AND_PYRAMID_CAPABILITIES,
            ThothPackage::Pyramid => SPHINX_AND_PYRAMID_CAPABILITIES,
        }
    }

    pub fn has_capability(self, capability: PublisherCapability) -> bool {
        self.capabilities().contains(&capability)
    }

    /// Every package, in declaration order.
    pub const ALL: [ThothPackage; 4] = [
        ThothPackage::Oasis,
        ThothPackage::Obelisk,
        ThothPackage::Sphinx,
        ThothPackage::Pyramid,
    ];

    /// The packages that grant `capability`, for set-based database filters.
    /// Derived from [`Self::capabilities`], so the matrix stays the only
    /// place a package is tied to a capability.
    pub fn granting(capability: PublisherCapability) -> Vec<ThothPackage> {
        Self::ALL
            .into_iter()
            .filter(|package| package.has_capability(capability))
            .collect()
    }
}

/// A publisher-scoped role that Thoth's identity administration manages
/// (ADR-0018 section 4.5 rule 2). No other role key is ever granted, changed
/// or removed by it.
#[cfg_attr(
    feature = "backend",
    derive(juniper::GraphQLEnum),
    graphql(description = "A publisher-scoped role that Thoth's identity administration manages")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ManagedRole {
    PublisherUser,
    PublisherAdmin,
    WorkLifecycle,
    CdnWrite,
}

impl ManagedRole {
    /// Every managed role, in a fixed order.
    pub const ALL: [ManagedRole; 4] = [
        ManagedRole::PublisherUser,
        ManagedRole::PublisherAdmin,
        ManagedRole::WorkLifecycle,
        ManagedRole::CdnWrite,
    ];

    /// The role key as ZITADEL holds it.
    pub fn key(self) -> &'static str {
        match self {
            ManagedRole::PublisherUser => "PUBLISHER_USER",
            ManagedRole::PublisherAdmin => "PUBLISHER_ADMIN",
            ManagedRole::WorkLifecycle => "WORK_LIFECYCLE",
            ManagedRole::CdnWrite => "CDN_WRITE",
        }
    }

    /// The managed role for a ZITADEL role key, or `None` for any other key
    /// (`SUPERUSER`, machine roles, anything future).
    pub fn from_key(key: &str) -> Option<ManagedRole> {
        ManagedRole::ALL.into_iter().find(|role| role.key() == key)
    }

    /// Whether the role depends on the publisher's package. Today that is
    /// `CDN_WRITE` alone (ADR-0018 section 4.7 item 2).
    pub fn is_package_dependent(self) -> bool {
        matches!(self, ManagedRole::CdnWrite)
    }
}

impl ThothPackage {
    /// The package-to-role matrix of ADR-0018 section 4.7: whether the
    /// package allows a managed role. Every package allows the three base
    /// roles; `CDN_WRITE` is allowed on `OBELISK`, `SPHINX` and `PYRAMID`.
    /// It is a second output of the package mapping beside
    /// [`ThothPackage::capabilities`] and changes no capability code. A
    /// change to it is a change to ADR-0018 that the CTO approves.
    pub fn allows_managed_role(self, role: ManagedRole) -> bool {
        match role {
            ManagedRole::PublisherUser
            | ManagedRole::PublisherAdmin
            | ManagedRole::WorkLifecycle => true,
            ManagedRole::CdnWrite => match self {
                ThothPackage::Oasis => false,
                ThothPackage::Obelisk | ThothPackage::Sphinx | ThothPackage::Pyramid => true,
            },
        }
    }
}

/// The longest metrics dashboard URL a publisher may hold, in characters.
pub const METRICS_DASHBOARD_URL_MAX_CHARS: usize = 2048;

/// Check a publisher's metrics dashboard URL (`PUB-DASH-URL-01`).
///
/// The rules mirror the `publisher_metrics_dashboard_url_check` constraint,
/// which stays the backstop: `https` only, lower-case scheme, a non-empty host,
/// no user information, no query or fragment directly after the host, no
/// whitespace or control character, at most
/// [`METRICS_DASHBOARD_URL_MAX_CHARS`] characters. The value is stored exactly as
/// given, so nothing here normalises it.
///
/// The error text is fixed and never repeats the value.
pub fn validate_metrics_dashboard_url(url: &str) -> Result<(), &'static str> {
    const INVALID: &str = "metrics dashboard URL must be an https URL with a host, no user information, no whitespace or control characters, and at most 2048 characters";

    if is_plain_https_url(url, METRICS_DASHBOARD_URL_MAX_CHARS) {
        Ok(())
    } else {
        Err(INVALID)
    }
}

/// The longest CMS URL a publisher may hold, in characters.
pub const CMS_URL_MAX_CHARS: usize = 2048;

/// Check a publisher's CMS URL (thoth#1116).
///
/// The rules are those of [`validate_metrics_dashboard_url`] and mirror the
/// `publisher_cms_url_check` constraint, which stays the backstop. The
/// value is stored exactly as given, and the error text never repeats it.
pub fn validate_cms_url(url: &str) -> Result<(), &'static str> {
    const INVALID: &str = "CMS URL must be an https URL with a host, no user information, no whitespace or control characters, and at most 2048 characters";

    if is_plain_https_url(url, CMS_URL_MAX_CHARS) {
        Ok(())
    } else {
        Err(INVALID)
    }
}

fn is_plain_https_url(url: &str, max_chars: usize) -> bool {
    if url.chars().count() > max_chars || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    !(authority.is_empty() || authority.contains(['@', '?', '#']))
}

#[cfg_attr(feature = "backend", derive(diesel::Queryable))]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Publisher {
    pub publisher_id: Uuid,
    pub publisher_name: String,
    pub publisher_shortname: Option<String>,
    pub publisher_url: Option<String>,
    pub zitadel_id: Option<String>,
    pub accessibility_statement: Option<String>,
    pub accessibility_report_url: Option<String>,
    // Snapshots and API payloads serialized before BE-01 lack this field;
    // deserialization must not require it, so the documented OASIS default applies.
    #[serde(default)]
    pub subscription_package: ThothPackage,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    // Snapshots and API payloads serialized before BE-03 lack this field;
    // deserialization must not require it, so the documented default applies.
    #[serde(default)]
    pub service_configuration_updated_at: Timestamp,
    // Snapshots and API payloads serialized before PUB-DASH-URL-01 lack this
    // field; deserialization must not require it. Written only by
    // `setPublisherMetricsDashboardUrl` (superuser), never by `NewPublisher` or
    // `PatchPublisher`.
    #[serde(default)]
    pub metrics_dashboard_url: Option<String>,
    // Snapshots and API payloads serialized before thoth#1116 lack this field;
    // deserialization must not require it. Written only by
    // `setPublisherCmsUrl` (superuser), never by `NewPublisher` or
    // `PatchPublisher`.
    #[serde(default)]
    pub cms_url: Option<String>,
}

#[cfg_attr(
    feature = "backend",
    derive(juniper::GraphQLInputObject, diesel::Insertable),
    graphql(description = "Set of values required to define a new organisation that produces and distributes works"),
    diesel(table_name = publisher)
)]
pub struct NewPublisher {
    pub publisher_name: String,
    pub publisher_shortname: Option<String>,
    pub publisher_url: Option<String>,
    pub zitadel_id: Option<String>,
    pub accessibility_statement: Option<String>,
    pub accessibility_report_url: Option<String>,
}

#[cfg_attr(
    feature = "backend",
    derive(juniper::GraphQLInputObject, diesel::AsChangeset),
    graphql(description = "Set of values required to update an existing organisation that produces and distributes works"),
    diesel(table_name = publisher, treat_none_as_null = true)
)]
pub struct PatchPublisher {
    pub publisher_id: Uuid,
    pub publisher_name: String,
    pub publisher_shortname: Option<String>,
    pub publisher_url: Option<String>,
    pub zitadel_id: Option<String>,
    pub accessibility_statement: Option<String>,
    pub accessibility_report_url: Option<String>,
}

#[cfg_attr(feature = "backend", derive(diesel::Queryable))]
pub struct PublisherHistory {
    pub publisher_history_id: Uuid,
    pub publisher_id: Uuid,
    pub user_id: String,
    pub data: serde_json::Value,
    pub timestamp: Timestamp,
}

#[cfg_attr(
    feature = "backend",
    derive(diesel::Insertable),
    diesel(table_name = publisher_history)
)]
pub struct NewPublisherHistory {
    pub publisher_id: Uuid,
    pub user_id: String,
    pub data: serde_json::Value,
}

#[cfg_attr(
    feature = "backend",
    derive(juniper::GraphQLInputObject),
    graphql(description = "Field and order to use when sorting publishers list")
)]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PublisherOrderBy {
    pub field: PublisherField,
    pub direction: Direction,
}

impl fmt::Display for Publisher {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.publisher_name)
    }
}

#[cfg(feature = "backend")]
pub mod crud;
#[cfg(feature = "backend")]
pub mod policy;
#[cfg(feature = "backend")]
pub(crate) use policy::PublisherPolicy;
#[cfg(test)]
mod tests;
