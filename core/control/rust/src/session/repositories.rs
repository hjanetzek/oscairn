// SPDX-License-Identifier: AGPL-3.0-or-later
//! Package repository configuration on `Session` (`core/control/src/packages.cpp` RFC 0031):
//! `repositories`, `add_repository`, `remove_repository`, `set_repository_enabled`, and
//! `set_device_repositories`.
//!
//! `add_repository` and `remove_repository` also update `trust.json` for the repository's root
//! key (`core/control/src/trust.cpp`) through `Session`'s trust store methods.

use super::trust::{TrustError, TrustedKey};
use super::Session;
use crate::files::packages::{self, Repository, MAX_ADDED};

/// Shipped-repository overrides held by `Session` (`deviceRepositories_` and `hideOfficial_`).
#[derive(Clone, Debug, Default)]
pub(super) struct State {
    pub(in crate::session) device_repositories: Vec<Repository>,
    pub(in crate::session) hide_official: bool,
}

/// Failure from a repository configuration call: `Invalid` maps to JSON-RPC `-32602`
/// (`std::invalid_argument` in C++), `Failed` maps to `-32005` (`std::exception`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoError {
    Invalid(String),
    Failed(String),
}

impl std::fmt::Display for RepoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RepoError::Invalid(m) | RepoError::Failed(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for RepoError {}

impl From<TrustError> for RepoError {
    fn from(err: TrustError) -> Self {
        match err {
            TrustError::Invalid(m) => RepoError::Invalid(m),
            TrustError::Failed(m) => RepoError::Failed(m),
        }
    }
}

impl Session {
    pub(super) fn shipped_repositories(&self) -> Vec<Repository> {
        let mut out = self.repositories.device_repositories.clone();
        out.insert(0, packages::official());
        out
    }

    /// `Session::repositories`: the repositories this device knows, shipped first, then user-added,
    /// each with its enabled flag and disambiguated display name.
    pub fn repositories(&self) -> Result<Vec<Repository>, RepoError> {
        packages::listed(self.shipped_repositories(), self.repositories.hide_official).map_err(RepoError::Failed)
    }

    /// `Session::addRepository`: validates and stores a user repository, trusting its root key for
    /// `repositories` unless it is already shipped or revoked.
    pub fn add_repository(&mut self, input: &Repository) -> Result<(), RepoError> {
        let r = packages::checked(input, "user").map_err(RepoError::Invalid)?;
        let ships = self.shipped_repositories();
        if ships.iter().any(|s| s.address == r.address) {
            return Err(RepoError::Invalid(format!("{} is listed already, as this device ships it", r.address)));
        }
        if !ships.iter().any(|s| s.key == r.key) {
            let mut k = TrustedKey { id: String::new(), key: r.key.clone(), name: r.name.clone(), scope: vec!["repositories".into()], revoked: false };
            for t in self.trusted_keys()? {
                if t.key == r.key {
                    if t.revoked {
                        return Err(RepoError::Invalid(format!("the repository's root key {} is revoked on this device", t.id)));
                    }
                    k = t;
                    k.scope.push("repositories".into());
                }
            }
            self.set_trusted_key(k)?;
        }
        let _lock = packages::lock();
        let mut known = packages::read_known().map_err(RepoError::Failed)?;
        known.added.retain(|a| a.address != r.address);
        if known.added.len() >= MAX_ADDED {
            return Err(RepoError::Invalid(format!("at most {MAX_ADDED} repositories can be added")));
        }
        known.enabled.remove(&r.address);
        known.added.push(r);
        packages::write_known(&known).map_err(RepoError::Failed)
    }

    /// `Session::removeRepository`: removes a user-added repository and drops the `repositories`
    /// trust scope from its root key when no other listed repository shares that key.
    pub fn remove_repository(&mut self, address: &str) -> Result<(), RepoError> {
        let at = packages::address_of(address);
        let ships = self.shipped_repositories();
        if ships.iter().any(|s| s.address == at) {
            return Err(RepoError::Invalid(
                if at == packages::official().address {
                    "the official repository can be turned off but not removed"
                } else {
                    "a repository this device ships can be turned off but not removed"
                }
                .into(),
            ));
        }
        let (key, shared) = {
            let _lock = packages::lock();
            let mut known = packages::read_known().map_err(RepoError::Failed)?;
            let Some(pos) = known.added.iter().position(|a| a.address == at) else {
                return Err(RepoError::Invalid(format!("no repository {at} on this device")));
            };
            let key = known.added.remove(pos).key;
            known.enabled.remove(&at);
            packages::write_known(&known).map_err(RepoError::Failed)?;
            let shared = known.added.iter().any(|a| a.key == key) || ships.iter().any(|s| s.key == key);
            (key, shared)
        };
        if !shared {
            for mut t in self.trusted_keys()? {
                if t.key == key {
                    let before = t.scope.len();
                    t.scope.retain(|s| s != "repositories");
                    if t.scope.len() != before {
                        if t.scope.is_empty() && !t.revoked {
                            self.remove_trusted_key(&t.id)?;
                        } else {
                            self.set_trusted_key(t)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// `Session::setRepositoryEnabled`: turns a known repository on or off in `repositories.json`.
    pub fn set_repository_enabled(&mut self, address: &str, enabled: bool) -> Result<(), RepoError> {
        let at = packages::address_of(address);
        let all = self.repositories()?;
        if !all.iter().any(|r| r.address == at) {
            return Err(RepoError::Invalid(format!("no repository {at} on this device")));
        }
        let _lock = packages::lock();
        let mut known = packages::read_known().map_err(RepoError::Failed)?;
        known.enabled.insert(at, enabled);
        packages::write_known(&known).map_err(RepoError::Failed)
    }

    /// `Session::setDeviceRepositories`: replaces the device-shipped repositories and whether the
    /// official repository defaults to disabled.
    pub fn set_device_repositories(&mut self, list: &[Repository], hide_official: bool) -> Result<(), RepoError> {
        let mut out: Vec<Repository> = Vec::new();
        let official_address = packages::official().address;
        for input in list {
            let r = packages::checked(input, "device").map_err(RepoError::Invalid)?;
            if r.address == official_address || out.iter().any(|o| o.address == r.address) {
                return Err(RepoError::Invalid(format!("{} is listed twice", r.address)));
            }
            out.push(r);
        }
        self.repositories.device_repositories = out;
        self.repositories.hide_official = hide_official;
        Ok(())
    }
}
