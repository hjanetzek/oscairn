// SPDX-License-Identifier: AGPL-3.0-or-later
//! library.save, library.load, packages.installed, packages.removal and packages.preinstalled,
//! matching core/control/src/json_rpc.cpp.

use super::{boolean, fields, join, string, Failure, Result};
use super::library::warnings_json;
use crate::files::packages::Withdrawal;
use crate::json::{quote, Value};
use crate::session::{PackagePart, PackagePartInfo, Session};

pub(super) fn withdrawn_json(w: &Withdrawal) -> String {
    if w.reason.is_empty() {
        "null".to_owned()
    } else {
        format!(r#"{{"repository":{},"reason":{},"date":{}}}"#, quote(&w.repository), quote(&w.reason), quote(&w.date))
    }
}

pub(super) fn parts_json(list: &[PackagePartInfo]) -> String {
    let out: Vec<String> = list
        .iter()
        .map(|q| {
            let status = if q.kind == "app" { format!(r#","status":{}"#, quote(&q.status)) } else { String::new() };
            format!(
                r#"{{"kind":{},"role":{},"id":{},"version":{},"name":{},"platform":{},"items":{},"size":{},"installed":{},"here":{}{status}}}"#,
                quote(&q.kind),
                quote(&q.role),
                quote(&q.id),
                quote(&q.version),
                quote(&q.name),
                quote(&q.platform),
                q.items,
                q.size,
                q.installed,
                q.here
            )
        })
        .collect();
    join(&out)
}

pub(super) fn part_json(x: &PackagePart, bytes: bool) -> String {
    let extra = if bytes { format!(r#","bytes":{}"#, x.bytes) } else { String::new() };
    format!(r#"{{"id":{},"version":{},"kind":{},"name":{}{extra}}}"#, quote(&x.id), quote(&x.version), quote(&x.kind), quote(&x.name))
}

pub(super) fn library_save(session: &mut Session, p: &Value) -> Result<String> {
    fields(p, &["name", "new"])?;
    let name = if p.member("name").is_some() { string(p.member("name"))? } else { "" };
    let as_new = p.member("new").is_some() && boolean(p.member("new"))?;
    let id = session.save_performance_to_library(name, as_new).map_err(|e| Failure::new(-32005, e))?;
    Ok(format!(r#"{{"id":{}}}"#, quote(&id)))
}

pub(super) fn library_load(session: &mut Session, p: &Value) -> Result<String> {
    fields(p, &["id", "fresh"])?;
    let id = string(p.member("id"))?;
    let fresh = p.member("fresh").is_some() && boolean(p.member("fresh"))?;
    session.load_performance_from_library(id, fresh).map_err(|e| Failure::new(-32005, e))?;
    Ok(r#"{"loaded":true}"#.to_owned())
}

pub(super) fn installed(session: &mut Session, p: &Value) -> Result<String> {
    fields(p, &[])?;
    let list = session.installed_packages().map_err(|e| Failure::new(-32005, e))?;
    let out: Vec<String> = list
        .iter()
        .map(|x| {
            let signers: Vec<String> = x.signers.iter().map(|k| quote(k)).collect();
            let parts = if x.kind == "package" { format!(r#","parts":{}"#, parts_json(&x.parts)) } else { String::new() };
            format!(
                r#"{{"id":{},"version":{},"kind":{},"repository":{},"sha256":{},"signers":{},"otherBuild":{},"withdrawn":{},"dependency":{},"name":{}{parts}}}"#,
                quote(&x.id),
                quote(&x.version),
                quote(&x.kind),
                quote(&x.repository),
                quote(&x.sha256),
                join(&signers),
                x.other_build,
                withdrawn_json(&x.withdrawn),
                x.dependency,
                quote(&x.name)
            )
        })
        .collect();
    Ok(format!(r#"{{"packages":{}}}"#, join(&out)))
}

pub(super) fn removal(session: &mut Session, p: &Value) -> Result<String> {
    fields(p, &["id", "version"])?;
    let id = string(p.member("id"))?;
    let version = if p.member("version").is_some() { string(p.member("version"))? } else { "" };
    let r = session.package_removal(id, version).map_err(|e| Failure::new(-32005, e))?;
    let dependents: Vec<String> = r
        .dependents
        .iter()
        .map(|d| {
            let examples = if d.kind == "own" {
                let items: Vec<String> = d.examples.iter().map(|e| quote(e)).collect();
                format!(r#","examples":{}"#, join(&items))
            } else {
                String::new()
            };
            format!(
                r#"{{"kind":{},"id":{},"name":{},"version":{},"items":{}{examples}}}"#,
                quote(&d.kind),
                quote(&d.id),
                quote(&d.name),
                quote(&d.version),
                d.items
            )
        })
        .collect();
    let unused: Vec<String> = r.unused.iter().map(|u| part_json(u, true)).collect();
    let warnings = if r.warnings.is_empty() { String::new() } else { format!(",\"warnings\":[{}]", warnings_json(&r.warnings)) };
    Ok(format!(r#"{{"package":{},"dependents":{},"unused":{}{warnings}}}"#, part_json(&r.package, true), join(&dependents), join(&unused)))
}

pub(super) fn preinstalled(session: &mut Session, p: &Value) -> Result<String> {
    fields(p, &[])?;
    let x = session.preinstalled().map_err(|e| Failure::new(-32005, e))?;
    let out: Vec<String> = x
        .packages
        .iter()
        .map(|q| {
            format!(
                r#"{{"id":{},"name":{},"version":{},"state":{},"error":{}}}"#,
                quote(&q.id),
                quote(&q.name),
                quote(&q.version),
                quote(&q.state),
                quote(&q.error)
            )
        })
        .collect();
    Ok(format!(r#"{{"state":{},"release":{},"error":{},"job":{},"packages":{}}}"#, quote(&x.state), quote(&x.release), quote(&x.error), x.job, join(&out)))
}
