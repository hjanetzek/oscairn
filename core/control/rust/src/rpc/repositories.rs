// SPDX-License-Identifier: AGPL-3.0-or-later
//! `packages.*` repository configuration RPCs (`core/control/src/json_rpc.cpp` RFC 0031):
//! `packages.repositories`, `packages.addRepository`, `packages.removeRepository`,
//! `packages.enableRepository`, and `packages.setDeviceRepositories`.

use super::{array, boolean, fields, join, string, Failure, Result};
use crate::files::packages::Repository;
use crate::json::{self, Value};
use crate::session::{RepoError, Session};
use oscairn_package::signing::key_id;

const ACCEPTED: &str = r#"{"accepted":true}"#;

fn map_error(e: RepoError) -> Failure {
    match e {
        RepoError::Invalid(m) => Failure::new(-32602, m),
        RepoError::Failed(m) => Failure::new(-32005, m),
    }
}

fn parse_repository(r: &Value) -> Result<Repository> {
    fields(r, &["address", "key", "name"])?;
    let address = string(r.member("address"))?.to_owned();
    let name = if r.member("name").is_some() { string(r.member("name"))?.to_owned() } else { String::new() };
    let key = string(r.member("key"))?.to_owned();
    Ok(Repository { address, name, key, origin: String::new(), enabled: false })
}

pub(super) fn repositories(session: &Session, p: &Value) -> Result<String> {
    fields(p, &[])?;
    let list = session.repositories().map_err(map_error)?;
    let out: Vec<String> = list
        .iter()
        .map(|r| {
            format!(
                r#"{{"address":{},"name":{},"key":{},"id":{},"origin":{},"enabled":{}}}"#,
                json::quote(&r.address),
                json::quote(&r.name),
                json::quote(&r.key),
                json::quote(&key_id(&r.key)),
                json::quote(&r.origin),
                if r.enabled { "true" } else { "false" }
            )
        })
        .collect();
    Ok(format!(r#"{{"repositories":{}}}"#, join(&out)))
}

pub(super) fn mutate(session: &mut Session, method: &str, p: &Value) -> Result<String> {
    match method {
        "packages.addRepository" => {
            let repo = parse_repository(p)?;
            session.add_repository(&repo).map_err(map_error)?;
        }
        "packages.removeRepository" => {
            fields(p, &["address"])?;
            let address = string(p.member("address"))?;
            session.remove_repository(address).map_err(map_error)?;
        }
        "packages.enableRepository" => {
            fields(p, &["address", "enabled"])?;
            let address = string(p.member("address"))?;
            let enabled = boolean(p.member("enabled"))?;
            session.set_repository_enabled(address, enabled).map_err(map_error)?;
        }
        "packages.setDeviceRepositories" => {
            fields(p, &["repositories", "hideOfficial"])?;
            let items = array(p.member("repositories"), 64, 0)?;
            let mut list = Vec::with_capacity(items.len());
            for r in items {
                list.push(parse_repository(r)?);
            }
            let hide_official = p.member("hideOfficial").is_some() && boolean(p.member("hideOfficial"))?;
            session.set_device_repositories(&list, hide_official).map_err(map_error)?;
        }
        _ => return Err(Failure::new(-32601, "Method not found")),
    }
    Ok(ACCEPTED.to_owned())
}
