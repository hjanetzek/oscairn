// SPDX-License-Identifier: AGPL-3.0-or-later
//! App relay, app lifecycle, and engine lifetime/timing JSON-RPC handlers (`apps.*`,
//! `engine.{attach,release,timing}`), matching `core/control/src/json_rpc.cpp`.

use super::{array, boolean, encode, fields, integer, invalid, string, Failure, JsonRpc, Result, PERMISSION_NAMES};
use crate::json::{quote, Value};
use crate::session::Session;

/// Messages between apps (RFC 0022), relayed by a multi-client transport (`LocalServer`).
/// Each method returns its JSON result object, or `Err(reason)` which maps to `-32602`
/// (matching C++ `AppRelay` throwing `std::invalid_argument`).
pub trait AppRelay {
    fn connect(&mut self, app: &str, permissions: Option<u32>) -> std::result::Result<String, String>;
    fn request(&mut self, app: &str, action: &str, argument: &str) -> std::result::Result<String, String>;
    fn answer(&mut self, request: u64, result: &str) -> std::result::Result<String, String>;
    fn pong(&mut self, ping: u64) -> std::result::Result<String, String>;
}

const PLAIN_ERR: &str = "An app's ID and version are 1 to 64 letters, digits, dots, hyphens and underscores, beginning with a letter or digit and not ending in a dot";
const NAME_ERR: &str = "An app or action is named with 1 to 128 letters, digits, dots, hyphens and underscores";
const APP_ID_ERR: &str = "An app's ID is 1 to 64 letters, digits, dots, hyphens and underscores, beginning with a letter or digit and not ending in a dot";

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')
}

fn plain<'a>(p: &'a Value, field: &str) -> Result<&'a str> {
    let v = string(p.member(field))?;
    let bytes = v.as_bytes();
    if bytes.is_empty()
        || bytes.len() > 64
        || !bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        || bytes.last() == Some(&b'.')
        || !bytes.iter().copied().all(is_ident_byte)
    {
        return Err(invalid(PLAIN_ERR));
    }
    Ok(v)
}

fn name<'a>(p: &'a Value, field: &str) -> Result<&'a str> {
    let v = string(p.member(field))?;
    let bytes = v.as_bytes();
    if bytes.is_empty() || bytes.len() > 128 || !bytes.iter().copied().all(is_ident_byte) {
        return Err(invalid(NAME_ERR));
    }
    Ok(v)
}

fn app_id(p: &Value) -> Result<&str> {
    let v = name(p, "app")?;
    let bytes = v.as_bytes();
    if bytes.len() > 64 || !bytes.first().is_some_and(u8::is_ascii_alphanumeric) || bytes.last() == Some(&b'.') {
        return Err(invalid(APP_ID_ERR));
    }
    Ok(v)
}

fn text<'a>(p: &'a Value, field: &str) -> Result<&'a str> {
    let Some(v) = p.member(field) else { return Ok("") };
    let s = string(Some(v))?;
    if s.len() > 16384 {
        return Err(invalid("An argument or result is at most 16 KiB"));
    }
    Ok(s)
}

/// Dispatches `apps.{connect,request,answer,pong}` without touching `Session` (safe for `LocalServer`'s helper thread).
pub(super) fn call_control_free(relay: &mut (dyn AppRelay + '_), method: &str, p: &Value) -> Result<String> {
    match method {
        "apps.connect" => {
            fields(p, &["app", "permissions"])?;
            let permissions = if let Some(list) = p.member("permissions") {
                let mut mask = 0u32;
                for item in array(Some(list), PERMISSION_NAMES.len(), 0)? {
                    let s = string(Some(item))?;
                    let Some(bit) = PERMISSION_NAMES.iter().position(|&n| n == s) else {
                        return Err(invalid("Unknown permission"));
                    };
                    mask |= 1u32 << bit;
                }
                Some(mask)
            } else {
                None
            };
            let app = if p.member("app").is_some() { app_id(p)? } else { "" };
            relay.connect(app, permissions).map_err(|e| Failure::new(-32602, e))
        }
        "apps.request" => {
            fields(p, &["app", "action", "argument"])?;
            let app = if p.member("app").is_some() { app_id(p)? } else { "" };
            let action = name(p, "action")?;
            let argument = text(p, "argument")?;
            relay.request(app, action, argument).map_err(|e| Failure::new(-32602, e))
        }
        "apps.answer" => {
            fields(p, &["request", "result"])?;
            let req = u64::from(integer(p.member("request"), u32::MAX)?);
            let result = text(p, "result")?;
            relay.answer(req, result).map_err(|e| Failure::new(-32602, e))
        }
        "apps.pong" => {
            fields(p, &["ping"])?;
            let ping = u64::from(integer(p.member("ping"), u32::MAX)?);
            relay.pong(ping).map_err(|e| Failure::new(-32602, e))
        }
        _ => Err(Failure::new(-32601, "Method not found")),
    }
}

/// Dispatches `engine.{attach,release,timing}` and `apps.*`.
pub(super) fn call(session: &mut Session, client: &mut JsonRpc, relay: Option<&mut (dyn AppRelay + '_)>, method: &str, p: &Value) -> Result<String> {
    match method {
        "engine.attach" => {
            fields(p, &[])?;
            client.attach();
            Ok(r#"{"accepted":true}"#.to_owned())
        }
        "engine.release" => {
            fields(p, &[])?;
            client.release();
            Ok(r#"{"accepted":true}"#.to_owned())
        }
        "engine.timing" => {
            fields(p, &["reset"])?;
            let reset = p.member("reset").is_some() && boolean(p.member("reset"))?;
            let histogram = |h: &crate::session::timing::Histogram| {
                let buckets = h.counts.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
                format!(
                    r#"{{"count":{},"max":{},"maxAt":{},"maxCpu":{},"buckets":[{}]}}"#,
                    h.count(),
                    encode(h.max_ns as f64 / 1e3),
                    encode(h.max_at as f64 / 1e9),
                    encode(h.max_cpu_ns as f64 / 1e3),
                    buckets
                )
            };
            let snapshot = |s: &crate::session::timing::Snapshot| {
                format!(
                    r#"{{"seconds":{},"steady":{},"startup":{}}}"#,
                    encode(s.seconds),
                    histogram(&s.steady),
                    histogram(&s.startup)
                )
            };
            let report = session.engine_timing(reset);
            let instances = report
                .instances
                .iter()
                .map(|i| {
                    let nodes = i.nodes.iter().map(|s| quote(s)).collect::<Vec<_>>().join(",");
                    let parts = i.parts.iter().map(|s| quote(s)).collect::<Vec<_>>().join(",");
                    format!(
                        r#"{{"plugin":{},"memory":{},"inUse":{},"idle":{},"nodes":[{}],"parts":[{}],"worker":{}}}"#,
                        quote(&i.plugin),
                        i.memory,
                        i.in_use,
                        encode(i.idle),
                        nodes,
                        parts,
                        quote(&i.worker)
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            let o = &report.open;
            let open = format!(
                r#"{{"name":{},"reused":{},"loaded":{},"kept":{},"total":{},"read":{},"load":{},"restore":{},"reset":{},"save":{},"beside":{},"publish":{},"callbackMax":{{"read":{},"publish":{},"after":{}}}}}"#,
                quote(&o.name),
                o.reused,
                o.loaded,
                o.kept,
                encode(o.total),
                encode(o.read),
                encode(o.load),
                encode(o.restore),
                encode(o.reset),
                encode(o.save),
                encode(o.beside),
                encode(o.publish),
                encode(o.callback_max.read),
                encode(o.callback_max.publish),
                encode(o.callback_max.after)
            );
            let cores = std::env::var("OSCAIRN_AUDIO_THREAD_CORES").unwrap_or_default();
            Ok(format!(
                r#"{{"warmupBlocks":512,"bucketBounds":[16,32,64,128,256,512,1024,2048,4096,8192,16384,32768,65536],"callback":{},"lateness":{},"workers":[],"instances":[{}],"cores":{},"open":{}}}"#,
                snapshot(&report.callback),
                snapshot(&report.lateness),
                instances,
                quote(&cores),
                open
            ))
        }
        "apps.removeData" => {
            fields(p, &["app"])?;
            let app = plain(p, "app")?;
            session.remove_app_data(app).map_err(|e| Failure::new(-32005, e))?;
            Ok(r#"{"removed":true}"#.to_owned())
        }
        "apps.started" | "apps.failed" => {
            fields(p, &["app", "version"])?;
            let app = plain(p, "app")?;
            let version = plain(p, "version")?;
            let kept = if method == "apps.started" { session.app_started(app, version) } else { session.app_failed(app, version) }
                .map_err(|e| Failure::new(-32005, e))?;
            Ok(format!(r#"{{"version":{}}}"#, quote(&kept)))
        }
        "apps.front" => {
            if relay.is_none() {
                return Err(Failure::new(-32601, "Method not found"));
            }
            fields(p, &["app"])?;
            session.app_front(app_id(p)?);
            Ok(r#"{"front":true}"#.to_owned())
        }
        "apps.connect" | "apps.request" | "apps.answer" | "apps.pong" => {
            let Some(relay) = relay else { return Err(Failure::new(-32601, "Method not found")) };
            call_control_free(relay, method, p)
        }
        _ => Err(Failure::new(-32601, "Method not found")),
    }
}
