// SPDX-License-Identifier: AGPL-3.0-or-later
//! `audition.start`, `audition.stop`, `audition.switch`, `audition.get`, matching `core/control/src/json_rpc.cpp:982-1006`.

use super::{array, boolean, fields, integer, string, Failure, Result};
use crate::json::{quote, Value};
use crate::session::{AuditionError, Compared, Session};

fn map_error(e: AuditionError) -> Failure {
    match e {
        AuditionError::Invalid(m) => Failure::new(-32602, m),
        AuditionError::Failed(m) => Failure::new(-32005, m),
    }
}

pub(super) fn start(session: &mut Session, p: &Value) -> Result<String> {
    fields(p, &["id", "part", "versions"])?;
    let mut versions = Vec::new();
    if let Some(list) = p.member("versions") {
        for v in array(Some(list), 64, 1)? {
            fields(v, &["format", "id", "from", "to"])?;
            versions.push(Compared {
                format: string(v.member("format"))?.to_owned(),
                id: string(v.member("id"))?.to_owned(),
                from: string(v.member("from"))?.to_owned(),
                to: string(v.member("to"))?.to_owned(),
            });
        }
    }
    let id = string(p.member("id"))?;
    let part = if p.member("part").is_some() { integer(p.member("part"), u32::MAX)? } else { 0 };
    session.audition_start(id, part, &versions).map_err(map_error)?;
    Ok(r#"{"accepted":true}"#.to_owned())
}

pub(super) fn stop(session: &mut Session, p: &Value) -> Result<String> {
    fields(p, &["keep"])?;
    let keep = p.member("keep").is_some() && boolean(p.member("keep"))?;
    session.audition_stop(keep).map_err(|e| Failure::new(-32005, e))?;
    Ok(r#"{"accepted":true}"#.to_owned())
}

pub(super) fn switch(session: &mut Session, p: &Value) -> Result<String> {
    fields(p, &["side"])?;
    let side = string(p.member("side"))?;
    session.audition_switch(side).map_err(map_error)?;
    Ok(format!(r#"{{"side":{}}}"#, quote(side)))
}

pub(super) fn get(session: &Session, p: &Value) -> Result<String> {
    fields(p, &[])?;
    let a = session.audition();
    Ok(format!(r#"{{"id":{},"kind":{},"part":{}}}"#, quote(&a.id), quote(&a.kind), a.part))
}
