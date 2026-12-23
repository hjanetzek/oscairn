// SPDX-License-Identifier: AGPL-3.0-or-later
//! properties.*: an LV2 plugin's typed properties (patch:Set and patch:Get), as json_rpc.cpp answers them and
//! PropertyWire.h writes and reads their values.

use super::{encode, fields, invalid, join, node, string, Failure, Result};
use crate::json::{self, Value};
use crate::session::Session;
use oscairn_engine_core::lv2::{FilePath, PropertyType, PropertyValue};

const TYPES: [(&str, PropertyType); 8] = [
    ("unknown", PropertyType::Unknown),
    ("bool", PropertyType::Bool),
    ("int", PropertyType::Int),
    ("long", PropertyType::Long),
    ("float", PropertyType::Float),
    ("double", PropertyType::Double),
    ("string", PropertyType::String),
    ("path", PropertyType::Path),
];
const MAX_TEXT: usize = 4096;

fn wire(value: &PropertyValue) -> String {
    let (kind, payload) = match value {
        PropertyValue::Bool(v) => ("bool", v.to_string()),
        PropertyValue::Int(v) => ("int", v.to_string()),
        PropertyValue::Long(v) => ("long", json::quote(&v.to_string())), // exact through JavaScript clients
        PropertyValue::Float(v) => ("float", encode(f64::from(*v))),
        PropertyValue::Double(v) => ("double", encode(*v)),
        PropertyValue::String(v) => ("string", json::quote(v)),
        PropertyValue::Path(v) => ("path", json::quote(&v.value)),
    };
    format!(r#"{{"type":"{kind}","value":{payload}}}"#)
}

fn value_from(v: Option<&Value>) -> Result<PropertyValue> {
    let bad = || invalid("Invalid typed property value");
    let Some(Value::Object(members)) = v else { return Err(bad()) };
    let (mut kind, mut payload) = (None, None);
    for (key, value) in members {
        match key.as_str() {
            "type" if kind.is_none() => kind = Some(value),
            "value" if payload.is_none() => payload = Some(value),
            _ => return Err(bad()),
        }
    }
    let (Some(payload), Some(Value::String(kind))) = (payload, kind) else { return Err(bad()) };
    let (_, kind) = TYPES.iter().find(|(name, _)| name == kind).ok_or_else(|| invalid("Unknown property type"))?;
    // As from_chars reads one: no plus sign.
    let whole = |s: &str| s.parse::<i64>().ok().filter(|_| !s.starts_with('+')).ok_or_else(bad);
    let real = |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(bad);
    match (kind, payload) {
        (PropertyType::Bool, Value::Bool(v)) => Ok(PropertyValue::Bool(*v)),
        (PropertyType::String | PropertyType::Path, Value::String(s)) => {
            if s.len() > MAX_TEXT || s.contains('\0') {
                return Err(bad());
            }
            Ok(if *kind == PropertyType::Path { PropertyValue::Path(FilePath { value: s.clone() }) } else { PropertyValue::String(s.clone()) })
        }
        (PropertyType::Long, Value::String(s)) => Ok(PropertyValue::Long(whole(s)?)),
        (PropertyType::Int, Value::Number(s)) => Ok(PropertyValue::Int(whole(s)?.try_into().map_err(|_| bad())?)),
        (PropertyType::Double, Value::Number(s)) => Ok(PropertyValue::Double(real(s)?)),
        (PropertyType::Float, Value::Number(s)) => {
            let v = real(s)?;
            if v.abs() > f64::from(f32::MAX) {
                return Err(bad());
            }
            Ok(PropertyValue::Float(v as f32))
        }
        _ => Err(bad()),
    }
}

pub(super) fn answer(method: &str, p: &Value, session: &mut Session) -> Result<String> {
    match method {
        "properties.list" => fields(p, &["node"])?,
        "properties.set" => fields(p, &["node", "uri", "value"])?,
        _ => fields(p, &["node", "uri"])?,
    }
    let n = node(session, p.member("node"))?;
    let properties = session.lv2(n).map(|h| h.properties()).unwrap_or_default();
    if method == "properties.list" {
        let values: Vec<String> = properties
            .iter()
            .map(|v| {
                let kind = TYPES.iter().find(|(_, t)| *t == v.type_).map_or("unknown", |(name, _)| name);
                format!(
                    r#"{{"uri":{},"name":{},"type":"{kind}","readable":{},"writable":{}}}"#,
                    json::quote(&v.uri),
                    json::quote(&v.name),
                    v.readable,
                    v.writable
                )
            })
            .collect();
        return Ok(format!(r#"{{"properties":{}}}"#, join(&values)));
    }
    let uri = string(p.member("uri"))?;
    let found = properties.iter().find(|v| v.uri == uri).ok_or_else(|| invalid("Unknown property URI"))?;
    let accepted = match method {
        "properties.get" => {
            let value = session.lv2(n).and_then(|h| h.property_value(uri));
            return Ok(format!(r#"{{"value":{}}}"#, value.as_ref().map_or_else(|| "null".into(), wire)));
        }
        "properties.request" if !found.readable => return Err(invalid("Property is not readable")),
        "properties.request" => session.lv2(n).is_some_and(|h| h.request_property(uri)),
        _ if !found.writable => return Err(invalid("Property is read-only")),
        _ => session.set_property(n, uri, &value_from(p.member("value"))?),
    };
    if !accepted {
        return Err(Failure::new(-32005, "Property request rejected (type, size, capability or queue limit)".to_owned()));
    }
    Ok(r#"{"accepted":true}"#.into())
}
