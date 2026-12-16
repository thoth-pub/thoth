//! Deployment settings of the identity capability (ADR-0018 section 4.9).

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use thoth_errors::{ThothError, ThothResult};

use super::directory::IdentityDirectory;
use super::zitadel::ZitadelDirectory;

/// The capability switch of ADR-0018 section 4.9 item 1.
///
/// The ADR also names a `write` mode. No write operation exists in this
/// release, so `write` is refused at startup rather than accepted and
/// ignored: a value that cannot do what it says must stop the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IdentityMode {
    /// No identity operation is served and no ZITADEL call is made (default).
    #[default]
    Off,
    /// The superuser directory reads are served.
    Read,
}

impl FromStr for IdentityMode {
    type Err = String;

    /// Accepts exactly `OFF` and `READ`. `WRITE` and anything else fail, so
    /// an unparseable value stops the process rather than resolving to either.
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "OFF" => Ok(IdentityMode::Off),
            "READ" => Ok(IdentityMode::Read),
            "WRITE" => Err(
                "Invalid identity mode: WRITE is not available in this release. Expected OFF or READ."
                    .to_string(),
            ),
            other => Err(format!(
                "Invalid identity mode: {other}. Expected OFF or READ."
            )),
        }
    }
}

impl fmt::Display for IdentityMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            IdentityMode::Off => "OFF",
            IdentityMode::Read => "READ",
        })
    }
}

/// The package-rule setting of ADR-0018 section 4.9 item 4: whether a
/// publisher-scoped role counts only while the publisher's package allows it
/// (section 4.7 item 3). It does not depend on [`IdentityMode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PackageRule {
    /// A role counts whenever ZITADEL grants it (today's behaviour, default).
    #[default]
    Off,
    /// A package-dependent role counts only while the package allows it.
    On,
}

impl PackageRule {
    pub fn is_on(self) -> bool {
        self == PackageRule::On
    }
}

impl FromStr for PackageRule {
    type Err = String;

    /// Accepts exactly `OFF` and `ON`.
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "OFF" => Ok(PackageRule::Off),
            "ON" => Ok(PackageRule::On),
            other => Err(format!(
                "Invalid identity package rule setting: {other}. Expected OFF or ON."
            )),
        }
    }
}

impl fmt::Display for PackageRule {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            PackageRule::Off => "OFF",
            PackageRule::On => "ON",
        })
    }
}

/// A secret that never prints.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Secret(value.into())
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(<redacted>)")
    }
}

/// The identity settings as read from the command line and environment.
///
/// `Debug` is implemented by hand so the key can never reach a log.
#[derive(Clone, Default)]
pub struct IdentitySettings {
    pub mode: IdentityMode,
    pub package_rule: PackageRule,
    /// The one ZITADEL project this deployment manages (section 4.2). Never
    /// client input.
    pub project_id: Option<String>,
    /// The service account's JSON key, base64 encoded. Never client input.
    pub service_key: Option<Secret>,
}

impl fmt::Debug for IdentitySettings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IdentitySettings")
            .field("mode", &self.mode)
            .field("package_rule", &self.package_rule)
            .field("project_id", &self.project_id)
            .field("service_key", &self.service_key.as_ref().map(|_| "<set>"))
            .finish()
    }
}

/// What a request's `Context` carries: the effective mode, the package rule
/// and the directory the reads use. It is cheap to clone and never holds the
/// key in a printable form.
#[derive(Clone)]
pub struct IdentityRuntime {
    mode: IdentityMode,
    package_rule: PackageRule,
    directory: Option<Arc<dyn IdentityDirectory>>,
}

impl Default for IdentityRuntime {
    /// Everything off, no directory.
    fn default() -> Self {
        IdentityRuntime {
            mode: IdentityMode::Off,
            package_rule: PackageRule::Off,
            directory: None,
        }
    }
}

impl fmt::Debug for IdentityRuntime {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IdentityRuntime")
            .field("mode", &self.mode)
            .field("package_rule", &self.package_rule)
            .field("directory", &self.directory.as_ref().map(|_| "<set>"))
            .finish()
    }
}

impl IdentityRuntime {
    /// A runtime that serves reads from `directory`. The mode is `READ` only
    /// when a directory is given: a deployment without a credential behaves
    /// as `OFF` (ADR-0018 section 4.9 item 1).
    pub fn new(
        mode: IdentityMode,
        package_rule: PackageRule,
        directory: Option<Arc<dyn IdentityDirectory>>,
    ) -> Self {
        let mode = match (mode, directory.is_some()) {
            (IdentityMode::Read, true) => IdentityMode::Read,
            _ => IdentityMode::Off,
        };
        IdentityRuntime {
            mode,
            package_rule,
            directory,
        }
    }

    /// Build the runtime from the settings and the ZITADEL URL.
    ///
    /// A malformed project ID or key stops the process (an `Err`); a missing
    /// project ID or key resolves to `OFF` with a warning that names no value.
    pub fn from_settings(settings: &IdentitySettings, zitadel_url: &str) -> ThothResult<Self> {
        if settings.mode == IdentityMode::Off {
            return Ok(IdentityRuntime::new(
                IdentityMode::Off,
                settings.package_rule,
                None,
            ));
        }
        let (Some(project_id), Some(key)) = (
            settings.project_id.as_deref().filter(|v| !v.is_empty()),
            settings
                .service_key
                .as_ref()
                .filter(|v| !v.expose().is_empty()),
        ) else {
            log::warn!(
                "identity mode is READ but the project ID or the service key is not set: identity administration stays OFF"
            );
            return Ok(IdentityRuntime::new(
                IdentityMode::Off,
                settings.package_rule,
                None,
            ));
        };
        let directory = ZitadelDirectory::from_base64_key(zitadel_url, project_id, key.expose())
            .map_err(|error| ThothError::InternalError(error.to_string()))?;
        Ok(IdentityRuntime::new(
            IdentityMode::Read,
            settings.package_rule,
            Some(Arc::new(directory)),
        ))
    }

    pub fn mode(&self) -> IdentityMode {
        self.mode
    }

    pub fn package_rule(&self) -> PackageRule {
        self.package_rule
    }

    /// The directory, only while the effective mode serves reads.
    pub(crate) fn read_directory(&self) -> Option<&Arc<dyn IdentityDirectory>> {
        match self.mode {
            IdentityMode::Read => self.directory.as_ref(),
            IdentityMode::Off => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_parses_exactly_off_and_read_and_refuses_write() {
        assert_eq!("OFF".parse::<IdentityMode>(), Ok(IdentityMode::Off));
        assert_eq!("READ".parse::<IdentityMode>(), Ok(IdentityMode::Read));
        let write = "WRITE".parse::<IdentityMode>().unwrap_err();
        assert!(write.contains("not available"));
        for invalid in ["", "read", "Off", " READ", "ON"] {
            assert!(invalid.parse::<IdentityMode>().is_err(), "{invalid}");
        }
        assert_eq!(IdentityMode::default(), IdentityMode::Off);
    }

    #[test]
    fn package_rule_parses_exactly_off_and_on() {
        assert_eq!("OFF".parse::<PackageRule>(), Ok(PackageRule::Off));
        assert_eq!("ON".parse::<PackageRule>(), Ok(PackageRule::On));
        for invalid in ["", "on", "TRUE", "READ"] {
            assert!(invalid.parse::<PackageRule>().is_err(), "{invalid}");
        }
        assert_eq!(PackageRule::default(), PackageRule::Off);
    }

    #[test]
    fn settings_and_runtime_never_print_the_key() {
        let settings = IdentitySettings {
            mode: IdentityMode::Read,
            package_rule: PackageRule::On,
            project_id: Some("123".to_string()),
            service_key: Some(Secret::new("TOP-SECRET-KEY")),
        };
        assert!(!format!("{settings:?}").contains("TOP-SECRET-KEY"));
        assert!(!format!("{:?}", settings.service_key).contains("TOP-SECRET-KEY"));
    }

    #[test]
    fn read_mode_without_a_directory_is_off() {
        let runtime = IdentityRuntime::new(IdentityMode::Read, PackageRule::Off, None);
        assert_eq!(runtime.mode(), IdentityMode::Off);
        assert!(runtime.read_directory().is_none());
    }

    #[test]
    fn a_missing_project_or_key_resolves_to_off() {
        let url = "https://zitadel.example";
        for (project_id, key) in [
            (None, None),
            (Some("1".to_string()), None),
            (None, Some(Secret::new("a2V5"))),
            (Some(String::new()), Some(Secret::new("a2V5"))),
            (Some("1".to_string()), Some(Secret::new(""))),
        ] {
            let settings = IdentitySettings {
                mode: IdentityMode::Read,
                package_rule: PackageRule::Off,
                project_id,
                service_key: key,
            };
            let runtime = IdentityRuntime::from_settings(&settings, url).unwrap();
            assert_eq!(runtime.mode(), IdentityMode::Off);
            assert!(runtime.read_directory().is_none());
        }
    }

    #[test]
    fn a_malformed_key_stops_startup_and_the_error_does_not_echo_it() {
        let settings = IdentitySettings {
            mode: IdentityMode::Read,
            package_rule: PackageRule::Off,
            project_id: Some("123".to_string()),
            service_key: Some(Secret::new("not base64 SECRETVALUE!!")),
        };
        let error = IdentityRuntime::from_settings(&settings, "https://zitadel.example")
            .expect_err("a malformed key must fail");
        assert!(!error.to_string().contains("SECRETVALUE"));
    }

    #[test]
    fn mode_off_never_builds_a_directory_even_with_a_key() {
        let settings = IdentitySettings {
            mode: IdentityMode::Off,
            package_rule: PackageRule::On,
            project_id: Some("123".to_string()),
            service_key: Some(Secret::new("garbage")),
        };
        let runtime = IdentityRuntime::from_settings(&settings, "https://z.example").unwrap();
        assert_eq!(runtime.mode(), IdentityMode::Off);
        assert_eq!(runtime.package_rule(), PackageRule::On);
    }
}
