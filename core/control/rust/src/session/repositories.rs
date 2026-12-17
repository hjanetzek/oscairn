// SPDX-License-Identifier: AGPL-3.0-or-later
//! Package repository configuration on `Session` (`core/control/src/packages.cpp` RFC 0031):
//! `repositories`, `add_repository`, `remove_repository`, `set_repository_enabled`, and
//! `set_device_repositories`.
//!
//! `add_repository` and `remove_repository` also update `trust.json` for the repository's root
//! key (`core/control/src/trust.cpp`). When `session::trust` lands alongside this module, these
//! helpers and `hide_official` / `device_repositories` should be shared directly.

use super::Session;
use crate::files::packages::{self, Repository, MAX_ADDED};
use crate::files::{data_home, write_atomically};
use crate::json::{self, quote, Value};
use oscairn_package::signing::key_id;
use std::path::PathBuf;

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

#[derive(Clone, Debug)]
struct TrustedKey {
    id: String,
    key: String,
    name: String,
    scope: Vec<String>,
    revoked: bool,
}

fn bad_trust(why: &str) -> RepoError {
    RepoError::Failed(format!("Trust: {why}"))
}

fn trust_file() -> Result<PathBuf, RepoError> {
    Ok(data_home().map_err(RepoError::Failed)?.join("trust.json"))
}

fn trust_str(v: Option<&Value>) -> Result<String, RepoError> {
    match v {
        Some(Value::String(s)) => Ok(s.clone()),
        _ => Err(bad_trust("trust.json is damaged")),
    }
}

fn read_trust() -> Result<Vec<TrustedKey>, RepoError> {
    let file = trust_file()?;
    if !file.exists() {
        return Ok(Vec::new());
    }
    let meta = std::fs::metadata(&file).map_err(|e| RepoError::Failed(e.to_string()))?;
    if meta.len() > 4 * 1024 * 1024 {
        return Err(bad_trust("trust.json is too large"));
    }
    let bytes = std::fs::read(&file).unwrap_or_default();
    if json::preflight(&bytes, 8).is_some() {
        return Err(bad_trust("trust.json is damaged"));
    }
    let doc = json::parse(&bytes).ok_or_else(|| bad_trust("trust.json is damaged"))?;
    if trust_str(doc.member("format"))? != "oscairn.trust" {
        return Err(bad_trust("trust.json is damaged"));
    }
    let Some(Value::Array(keys)) = doc.member("keys") else {
        return Err(bad_trust("trust.json is damaged"));
    };
    let mut out = Vec::new();
    for k in keys {
        let key = trust_str(k.member("key"))?;
        let name = trust_str(k.member("name"))?;
        let id = key_id(&key);
        if id.is_empty() {
            return Err(bad_trust("trust.json is damaged"));
        }
        let mut scope = Vec::new();
        if let Some(Value::Array(s)) = k.member("scope") {
            for x in s {
                scope.push(trust_str(Some(x))?);
            }
        }
        let revoked = matches!(k.member("revoked"), Some(Value::Bool(true)));
        out.push(TrustedKey { id, key, name, scope, revoked });
    }
    Ok(out)
}

fn write_trust(keys: &[TrustedKey]) -> Result<(), RepoError> {
    let mut out = String::from("{\"format\":\"oscairn.trust\",\"version\":1,\"keys\":[");
    for (i, k) in keys.iter().enumerate() {
        let scope: Vec<String> = k.scope.iter().map(|s| quote(s)).collect();
        if i > 0 {
            out.push(',');
        }
        out += &format!(
            "\n  {{\"key\":{},\"name\":{},\"scope\":[{}],\"revoked\":{}}}",
            quote(&k.key),
            quote(&k.name),
            scope.join(","),
            if k.revoked { "true" } else { "false" }
        );
    }
    out += "\n]}\n";
    write_atomically(&trust_file()?, &out).map_err(RepoError::Failed)
}

fn official_publisher() -> TrustedKey {
    let key = "db87e97dba5b24564c782f473c543681bd87c0818bc2e41f37d1f100f3360d69".to_owned();
    TrustedKey {
        id: key_id(&key),
        key,
        name: "Oscairn".to_owned(),
        scope: vec!["apps".into(), "content".into(), "plugins".into()],
        revoked: false,
    }
}

fn valid_scope(s: &str) -> bool {
    matches!(s, "plugins" | "apps" | "content" | "repositories")
}

impl Session {
    fn shipped_repositories(&self) -> Vec<Repository> {
        let mut out = self.repositories.device_repositories.clone();
        out.insert(0, packages::official());
        out
    }

    fn built_in_trust_keys(&self) -> Vec<TrustedKey> {
        if self.repositories.hide_official {
            Vec::new()
        } else {
            vec![official_publisher()]
        }
    }

    fn trusted_keys_for_repos(&self) -> Result<Vec<TrustedKey>, RepoError> {
        let mut keys = read_trust()?;
        for k in self.built_in_trust_keys() {
            if !keys.iter().any(|t| t.key == k.key) {
                keys.push(k);
            }
        }
        for r in self.shipped_repositories() {
            if !keys.iter().any(|k| k.key == r.key) {
                keys.push(TrustedKey { id: key_id(&r.key), key: r.key, name: r.name, scope: vec!["repositories".into()], revoked: false });
            }
        }
        Ok(keys)
    }

    fn set_trusted_key_for_repos(mut t: TrustedKey) -> Result<(), RepoError> {
        t.id = key_id(&t.key);
        if t.id.is_empty() {
            return Err(RepoError::Invalid("not a public key: 64 lowercase hex digits".into()));
        }
        if t.name.is_empty() || t.name.len() > 256 {
            return Err(RepoError::Invalid("a trusted key needs a name of at most 256 bytes".into()));
        }
        for s in &t.scope {
            if !valid_scope(s) {
                return Err(RepoError::Invalid(format!("unknown trust scope {s}; plugins, apps, content or repositories")));
            }
        }
        t.scope.sort();
        t.scope.dedup();
        let mut keys = read_trust()?;
        if let Some(at) = keys.iter_mut().find(|k| k.key == t.key) {
            *at = t;
        } else {
            keys.push(t);
        }
        write_trust(&keys)
    }

    fn remove_trusted_key_for_repos(&self, id: &str) -> Result<(), RepoError> {
        let mut keys = read_trust()?;
        for b in self.built_in_trust_keys() {
            if b.id == id {
                let mut gone = b.clone();
                gone.scope.clear();
                for k in &keys {
                    if k.key == b.key {
                        gone.name = k.name.clone();
                    }
                }
                keys.retain(|k| k.key != b.key);
                keys.push(gone);
                return write_trust(&keys);
            }
        }
        let before = keys.len();
        keys.retain(|k| k.id != id);
        if keys.len() == before {
            return Err(bad_trust(&format!("no trusted key {id}")));
        }
        write_trust(&keys)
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
            for t in self.trusted_keys_for_repos()? {
                if t.key == r.key {
                    if t.revoked {
                        return Err(RepoError::Invalid(format!("the repository's root key {} is revoked on this device", t.id)));
                    }
                    k = t;
                    k.scope.push("repositories".into());
                }
            }
            Self::set_trusted_key_for_repos(k)?;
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
            for mut t in self.trusted_keys_for_repos()? {
                if t.key == key {
                    let before = t.scope.len();
                    t.scope.retain(|s| s != "repositories");
                    if t.scope.len() != before {
                        if t.scope.is_empty() && !t.revoked {
                            self.remove_trusted_key_for_repos(&t.id)?;
                        } else {
                            Self::set_trusted_key_for_repos(t)?;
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
