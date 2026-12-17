// SPDX-License-Identifier: AGPL-3.0-or-later
//! `trust.*`, `keys.*` and `setlists.*` JSON-RPC handlers, matching `core/control/src/json_rpc.cpp`.

use super::{array, boolean, fields, invalid, join, string, Failure, Result};
use crate::files::{item_types, setlist};
use crate::json::{quote, Value};
use crate::session::{Session, SigningKey, TrustError, TrustedKey};

fn map_trust_error(err: TrustError) -> Failure {
    match err {
        TrustError::Invalid(msg) => Failure::new(-32602, msg),
        TrustError::Failed(msg) => Failure::new(-32005, msg),
    }
}

fn signing_key_json(k: &SigningKey) -> String {
    format!(r#"{{"name":{},"id":{},"key":{}}}"#, quote(&k.name), quote(&k.id), quote(&k.key))
}

/// Minified JSON for a parsed `Value` (matching `sheredom`'s `json_write_minified`).
fn minify(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => out.push_str(n),
        Value::String(s) => out.push_str(&quote(s)),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                minify(item, out);
            }
            out.push(']');
        }
        Value::Object(members) => {
            out.push('{');
            for (i, (k, val)) in members.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&quote(k));
                out.push(':');
                minify(val, out);
            }
            out.push('}');
        }
    }
}

pub(super) fn trust_list(session: &Session, p: &Value) -> Result<String> {
    fields(p, &[])?;
    let keys = session.trusted_keys().map_err(|e| match e {
        TrustError::Invalid(msg) | TrustError::Failed(msg) => Failure::new(-32005, msg),
    })?;
    let out: Vec<String> = keys
        .iter()
        .map(|k| {
            let scope: Vec<String> = k.scope.iter().map(|s| quote(s)).collect();
            format!(
                r#"{{"id":{},"key":{},"name":{},"scope":{},"revoked":{}}}"#,
                quote(&k.id),
                quote(&k.key),
                quote(&k.name),
                join(&scope),
                if k.revoked { "true" } else { "false" }
            )
        })
        .collect();
    Ok(format!(r#"{{"keys":{}}}"#, join(&out)))
}

pub(super) fn trust_mutate(session: &mut Session, method: &str, p: &Value) -> Result<String> {
    if method == "trust.set" {
        fields(p, &["key", "name", "scope", "revoked"])?;
        let key = string(p.member("key"))?.to_owned();
        let name = string(p.member("name"))?.to_owned();
        let mut scope = Vec::new();
        for s in array(p.member("scope"), 4, 0)? {
            scope.push(string(Some(s))?.to_owned());
        }
        let revoked = p.member("revoked").is_some() && boolean(p.member("revoked"))?;
        session.set_trusted_key(TrustedKey { id: String::new(), key, name, scope, revoked }).map_err(map_trust_error)?;
    } else {
        fields(p, &["id"])?;
        let id = string(p.member("id"))?;
        session.remove_trusted_key(id).map_err(map_trust_error)?;
    }
    Ok(r#"{"accepted":true}"#.to_owned())
}

pub(super) fn keys(session: &mut Session, method: &str, p: &Value) -> Result<String> {
    if method == "keys.make" {
        fields(p, &["name"])?;
        let name = string(p.member("name"))?;
        let made = session.make_signing_key(name).map_err(map_trust_error)?;
        return Ok(signing_key_json(&made));
    }
    fields(p, &[])?;
    let list = session.signing_keys().map_err(map_trust_error)?;
    let out: Vec<String> = list.iter().map(signing_key_json).collect();
    Ok(format!(r#"{{"keys":{}}}"#, join(&out)))
}

pub(super) fn setlists_get(session: &mut Session, p: &Value) -> Result<String> {
    fields(p, &["id"])?;
    let id = string(p.member("id"))?;
    let s = session.setlist(id).map_err(|e| Failure::new(-32005, e))?;
    Ok(format!(r#"{{"setlist":{}}}"#, setlist::setlist_json(&s)))
}

pub(super) fn setlists_save(session: &mut Session, p: &Value) -> Result<String> {
    fields(p, &["setlist"])?;
    let Some(raw) = p.member("setlist") else {
        return Err(invalid("Missing setlist"));
    };
    let mut text = String::new();
    minify(raw, &mut text);
    let s = setlist::read_setlist(text.as_bytes(), &item_types::built_in()).map_err(|e| invalid(&e))?;
    let id = session.save_setlist(s).map_err(|e| Failure::new(-32005, e))?;
    Ok(format!(r#"{{"id":{}}}"#, quote(&id)))
}
