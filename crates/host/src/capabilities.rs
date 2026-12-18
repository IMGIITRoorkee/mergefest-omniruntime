//! Which capabilities an app may use in one run, and the check every host function makes.
//!
//! Two sets decide it:
//!
//! - **requested**: what the app's `app.toml` asks for. A wish, not a permission.
//! - **allowed**: what whoever runs the app is willing to give, e.g. `--grant storage`.
//!
//! The app is granted only what is in both. A host function that needs a capability calls
//! [`Grants::require`] before doing anything else.

use std::collections::BTreeSet;
use std::fmt;

use openrt_manifest::Capability;

/// The capabilities an app may use for one run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grants(BTreeSet<Capability>);

impl Grants {
    /// Grants what the app `requested` and the host `allowed`: both, never just one.
    pub fn new(requested: &BTreeSet<Capability>, allowed: &BTreeSet<Capability>) -> Self {
        Self(requested.intersection(allowed).copied().collect())
    }

    /// Whether `capability` was granted.
    pub fn allows(&self, capability: Capability) -> bool {
        self.0.contains(&capability)
    }

    /// Checks that `capability` was granted, before host function `function` does any
    /// work. Call this first in every host function that needs a capability.
    pub fn require(
        &self,
        capability: Capability,
        function: &'static str,
    ) -> Result<(), CapabilityDenied> {
        if self.allows(capability) {
            Ok(())
        } else {
            Err(CapabilityDenied {
                capability,
                function,
            })
        }
    }
}

impl fmt::Display for Grants {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("none");
        }
        let names: Vec<_> = self.0.iter().map(|c| c.name()).collect();
        f.write_str(&names.join(", "))
    }
}

/// An app called a host function without the capability it needs.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "the app called `{function}`, which needs the `{capability}` capability, but it was not granted"
)]
pub struct CapabilityDenied {
    /// The capability that was missing.
    pub capability: Capability,
    /// The host function that was called, e.g. `openrt.storage_get`.
    pub function: &'static str,
}
