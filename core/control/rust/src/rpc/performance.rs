// SPDX-License-Identifier: AGPL-3.0-or-later
//! `performance.prepare`, `performance.warmth`, `performance.contents`, `performance.import`,
//! and `performance.reopen`, matching `core/control/src/json_rpc.cpp:863-885, 1641-1657, 1669`.

use super::{array, fields, integer, join, string, Failure, Result};
use crate::json::{quote, Value};
use crate::session::Session;

pub(super) fn prepare(session: &mut Session, p: &Value) -> Result<String> {
    fields(p, &["directory", "directories"])?;
    if let Some(list) = p.member("directories") {
        let mut dirs = Vec::new();
        for d in array(Some(list), 64, 1)? {
            dirs.push(string(Some(d))?.to_owned());
        }
        let held = session.prepare_performances(&dirs).map_err(|e| Failure::new(-32005, e))?;
        let first = held.first().copied().unwrap_or(false);
        let flags: Vec<String> = held.iter().map(|&b| if b { "true" } else { "false" }.to_owned()).collect();
        return Ok(format!(r#"{{"prepared":{},"held":{}}}"#, if first { "true" } else { "false" }, join(&flags)));
    }
    let dir = if p.member("directory").is_some() { string(p.member("directory"))? } else { "" };
    let prepared = session.prepare_performance(dir).map_err(|e| Failure::new(-32005, e))?;
    Ok(if prepared { r#"{"prepared":true}"# } else { r#"{"prepared":false}"# }.to_owned())
}

pub(super) fn warmth(session: &Session, p: &Value) -> Result<String> {
    fields(p, &["directories"])?;
    let mut dirs = Vec::new();
    for d in array(p.member("directories"), 64, 1)? {
        dirs.push(string(Some(d))?.to_owned());
    }
    let warm = session.performance_warmth(&dirs);
    let flags: Vec<String> = warm.iter().map(|&b| if b { "true" } else { "false" }.to_owned()).collect();
    Ok(format!(r#"{{"warm":{}}}"#, join(&flags)))
}

pub(super) fn contents(session: &Session, p: &Value) -> Result<String> {
    fields(p, &["directory"])?;
    let dir = string(p.member("directory"))?;
    let held = session.performance_contents(dir).map_err(|e| Failure::new(-32005, e))?;
    let parts: Vec<String> = held
        .parts
        .iter()
        .map(|x| format!(r#"{{"id":{},"name":{},"bus":{}}}"#, x.id, quote(&x.name), if x.bus { "true" } else { "false" }))
        .collect();
    let scenes: Vec<String> = held.scenes.iter().map(|x| format!(r#"{{"id":{},"name":{}}}"#, x.id, quote(&x.name))).collect();
    Ok(format!(r#"{{"parts":{},"scenes":{}}}"#, join(&parts), join(&scenes)))
}

pub(super) fn import(session: &mut Session, p: &Value) -> Result<String> {
    fields(p, &["directory", "parts", "scenes"])?;
    let mut chosen = Vec::new();
    if let Some(list) = p.member("parts") {
        for x in array(Some(list), 256, 0)? {
            chosen.push(integer(Some(x), u32::MAX)?);
        }
    }
    let mut scenes = Vec::new();
    if let Some(list) = p.member("scenes") {
        for x in array(Some(list), 256, 0)? {
            scenes.push(integer(Some(x), u32::MAX)?);
        }
    }
    let dir = string(p.member("directory"))?;
    let r = session.import_performance(dir, &chosen, &scenes).map_err(|e| Failure::new(-32005, e))?;
    let parts: Vec<String> = r.parts.iter().map(u32::to_string).collect();
    let notes: Vec<String> = r.notes.iter().map(|n| quote(n)).collect();
    Ok(format!(r#"{{"parts":{},"notes":{},"missingItems":{}}}"#, join(&parts), join(&notes), super::packages_install::item_refs_json(&r.missing_items)))
}

pub(super) fn reopen(session: &mut Session, p: &Value) -> Result<String> {
    fields(p, &[])?;
    let notice = session.reopen_performance().map_err(|_| Failure::new(-32603, "Internal error"))?;
    Ok(format!(r#"{{"notice":{}}}"#, quote(&notice)))
}
