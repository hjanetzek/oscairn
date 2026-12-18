// SPDX-License-Identifier: AGPL-3.0-or-later
//! `assets.*` RPCs (`core/control/src/json_rpc.cpp` RFC 0009):
//! `assets.register`, `assets.import`, `assets.libraries`, `assets.uninstall`, and `assets.collect`.

use super::{fields, join, string, Failure, Result};
use crate::json::{self, Value};
use crate::session::Session;

fn failed(message: String) -> Failure {
    Failure::new(-32005, message)
}

pub(super) fn dispatch(session: &Session, method: &str, p: &Value) -> Result<String> {
    match method {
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
