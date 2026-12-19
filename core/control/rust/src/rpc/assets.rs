// SPDX-License-Identifier: AGPL-3.0-or-later
//! `assets.*` RPCs (`core/control/src/json_rpc.cpp` RFC 0009):
//! `assets.register`, `assets.import`, `assets.libraries`, `assets.uninstall`, `assets.collect`, and `assets.items`.

use super::{fields, invalid, join, string, Failure, Result};
use crate::json::{self, Value};
use crate::session::Session;

fn failed(message: String) -> Failure {
    Failure::new(-32005, message)
}

fn max_version(p: &Value) -> Result<u32> {
    let Some(value) = p.member("maxVersion") else { return Ok(0) };
    let Value::Number(number) = value else { return Err(invalid("Expected a number")) };
    let n = number.parse::<f64>().map_err(|_| invalid("Expected a finite representable number"))?;
    if !n.is_finite() {
        return Err(invalid("Expected a finite representable number"));
    }
    if n < 0.0 || n > u32::MAX as f64 || n.fract() != 0.0 {
        return Err(invalid("Integer outside permitted range"));
    }
    Ok(n as u32)
}

pub(super) fn dispatch(session: &mut Session, method: &str, p: &Value) -> Result<String> {
    match method {
        "assets.items" => {
            fields(p, &["type", "maxVersion"])?;
            let type_id = string(p.member("type"))?;
            let max_version = max_version(p)?;
            let r = session.asset_items(type_id, max_version).map_err(|e| if e.ends_with("unknown item type") { invalid(&e) } else { failed(e) })?;
            let items: Vec<String> = r
                .items
                .iter()
                .map(|item| {
                    format!(
                        r#"{{"type":{},"id":{},"name":{},"sha256":{},"library":{},"path":{},"version":{}}}"#,
                        json::quote(type_id),
                        json::quote(&item.id),
                        json::quote(&item.name),
                        json::quote(&item.hash),
                        json::quote(&item.library),
                        json::quote(&item.path),
                        item.version
                    )
                })
                .collect();
            Ok(format!(r#"{{"items":{},"truncated":{}}}"#, join(&items), r.truncated))
        }
        "assets.register" => {
            fields(p, &["folder"])?;
            let folder = string(p.member("folder"))?;
            let f = session.register_asset_folder(folder).map_err(failed)?;
            Ok(format!(r#"{{"library":{},"directory":{}}}"#, json::quote(&f.library), json::quote(&f.directory)))
        }
        "assets.import" => {
            fields(p, &["file"])?;
            let file = string(p.member("file"))?;
            let r = session.import_asset(file).map_err(failed)?;
            Ok(format!(r#"{{"library":{},"path":{},"sha256":{}}}"#, json::quote(&r.library), json::quote(&r.path), json::quote(&r.sha256)))
        }
        "assets.libraries" => {
            fields(p, &[])?;
            let list = session.asset_libraries().map_err(failed)?;
            let libraries: Vec<String> = list
                .iter()
                .map(|l| {
                    format!(
                        r#"{{"id":{},"name":{},"path":{},"files":{}}}"#,
                        json::quote(&l.id),
                        json::quote(&l.name),
                        json::quote(&l.path),
                        l.files
                    )
                })
                .collect();
            Ok(format!(r#"{{"libraries":{}}}"#, join(&libraries)))
        }
        "assets.uninstall" => {
            fields(p, &["library"])?;
            let library = string(p.member("library"))?;
            session.uninstall_asset_library(library).map_err(failed)?;
            Ok(r#"{"accepted":true}"#.to_owned())
        }
        "assets.collect" => {
            fields(p, &["remove"])?;
            let remove = match p.member("remove") {
                None => false,
                Some(Value::Bool(b)) => *b,
                Some(_) => return Err(Failure::new(-32602, "remove must be true or false")),
            };
            let r = session.collect_assets(remove).map_err(failed)?;
            let libraries: Vec<String> = r.libraries.iter().map(|l| json::quote(l)).collect();
            Ok(format!(r#"{{"libraries":{},"files":{},"bytes":{}}}"#, join(&libraries), r.files, r.bytes))
        }
        _ => Err(Failure::new(-32601, "Method not found")),
    }
}
