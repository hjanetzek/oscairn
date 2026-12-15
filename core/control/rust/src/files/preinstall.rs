// SPDX-License-Identifier: AGPL-3.0-or-later
//! The file half of preinstall.cpp: preinstalled.json, each release that ran its preinstall and
//! each package any of them installed or found installed, with the release. A package listed there
//! is never preinstalled again, so one the user removed stays removed.

use super::{data_home, write_atomically};
use crate::json::{self, quote, Value};
use std::path::PathBuf;

/// A package the preinstall saw: its ID, version and the release it was recorded by.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preinstalled {
    pub id: String,
    pub version: String,
    pub release: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Record {
    pub releases: Vec<String>,
    pub packages: Vec<Preinstalled>,
}

fn record_file() -> Result<PathBuf, String> {
    Ok(data_home()?.join("preinstalled.json"))
}

fn str(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

fn elements(v: Option<&Value>) -> &[Value] {
    match v {
        Some(Value::Array(a)) => a,
        _ => &[],
    }
}

/// preinstalled.json as it is; an empty record when it is missing, over 1 MiB or damaged.
pub fn read_record() -> Result<Record, String> {
    let mut out = Record::default();
    let file = record_file()?;
    let Ok(meta) = std::fs::metadata(&file) else { return Ok(out) };
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return Ok(out);
    }
    let bytes = std::fs::read(&file).unwrap_or_default();
    if json::preflight(&bytes, 4).is_some() {
        return Ok(out);
    }
    let Some(doc) = json::parse(&bytes) else { return Ok(out) };
    out.releases = elements(doc.member("releases")).iter().map(|v| str(Some(v))).collect();
    out.packages = elements(doc.member("packages"))
        .iter()
        .map(|v| Preinstalled { id: str(v.member("id")), version: str(v.member("version")), release: str(v.member("release")) })
        .collect();
    Ok(out)
}

pub fn write_record(r: &Record) -> Result<(), String> {
    let releases: Vec<String> = r.releases.iter().map(|x| quote(x)).collect();
    let packages: Vec<String> =
        r.packages.iter().map(|p| format!("{{\"id\":{},\"version\":{},\"release\":{}}}", quote(&p.id), quote(&p.version), quote(&p.release))).collect();
    write_atomically(
        &record_file()?,
        &format!("{{\"format\":\"oscairn.preinstalled\",\"version\":1,\"releases\":[{}],\"packages\":[{}]}}\n", releases.join(","), packages.join(",")),
    )
}

/// Remembers a package as preinstalled by this release, unless one by its ID is there already.
pub fn remember_preinstalled(id: &str, version: &str, release: &str) -> Result<(), String> {
    let mut r = read_record()?;
    if !r.packages.iter().any(|x| x.id == id) {
        r.packages.push(Preinstalled { id: id.into(), version: version.into(), release: release.into() });
    }
    write_record(&r)
}
