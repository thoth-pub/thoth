//! Thoth's identity module (ADR-0018, stage `IDENTITY-02`).
//!
//! This module owns every ZITADEL management call that Thoth makes for
//! publisher identity (ADR-0018 section 4.2 and invariant 1). In this stage it
//! only **reads**: who holds which Thoth role at which publisher. Nothing in it
//! writes to ZITADEL, and nothing is stored: ZITADEL stays the only store of
//! users and grants (section 4.4).
//!
//! * [`settings`] holds the deployment settings and the request-scoped
//!   [`IdentityRuntime`] that carries them; every setting defaults to off.
//! * [`directory`] defines the read interface and its data, which the
//!   ZITADEL client ([`zitadel`]) and the test double ([`fake`]) implement.
//! * [`read`] turns grants into the answers the superuser queries give,
//!   judged against the package-to-role matrix of
//!   [`ThothPackage::allows_managed_role`](crate::model::publisher::ThothPackage::allows_managed_role).
//!
//! The credential never leaves [`settings`] and [`zitadel`]: no type here
//! prints it, and no error text carries a response body, a token or a key.

pub mod directory;
#[cfg(test)]
pub(crate) mod fake;
pub mod read;
pub mod settings;
pub mod zitadel;

pub use directory::{
    AuthorizationFilter, IdentityDirectory, RawAuthorization, RawUser, RawUserKind,
};
pub use settings::{IdentityMode, IdentityRuntime, IdentitySettings, PackageRule, Secret};
