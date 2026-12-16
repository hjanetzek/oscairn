// SPDX-License-Identifier: AGPL-3.0-or-later
//! A plain instrument's saved state as the C++ graph's instrument pool writes and reads it (PreparedInstrument.cpp's
//! saveSnapshot and loadSnapshot, #683): the C++ keeps an instrument with no audio input, 1 to 16 note inputs and no
//! note outputs in a pool of instances, whose snapshot is the pool ("pool 1", each slot's sound, the selection) with
//! each instance's own under its slot. The Rust graph plays such a plugin as itself, the pool's one default sound, so
//! its state is saved and read in the pool's layout, the same files as the C++'s.
//!
//! shortcut: one sound per pool, the default one, as the Rust Session has no sounds.prepare, presets or state loads that
//! would prepare others; a saved pool with more is refused, never opened with them lost. Port PreparedInstrument into
//! the Rust graph when those come.

use oscairn_clap_host::state::{self, Bundle};
use oscairn_clap_host::{Failure, Instance};
use std::path::Path;

/// PreparedInstrument's capacity: the pool's slots.
const SLOTS: usize = 8;

/// preparedInstrument's test: whether the C++ graph keeps this plugin in a pool. A stand-in is not one (Graph::add(host)
/// adds it as it is).
pub(super) fn pooled(h: &Instance) -> bool {
    let inputs = h.ports(true, <[_]>::len);
    let outputs = h.ports(false, <[_]>::len);
    h.failure().is_empty()
        && h.sound_context_capacity() == 0
        && inputs == 0
        && outputs != 0
        && (1..=16).contains(&h.note_input_ports())
        && h.note_output_ports() == 0
}

/// The node's state into `directory`: a pool's layout for a pooled plugin, its own snapshot otherwise.
pub(super) fn save(h: &Instance, directory: &str) -> Result<(), Failure> {
    if !pooled(h) {
        return h.save_snapshot(directory);
    }
    let bundle = Bundle::new(directory)?;
    h.save_snapshot(&bundle.temporary.join("0").to_string_lossy())?;
    let mut text = String::from("pool 1\n1 \"Default\"\n");
    text.push_str(&"0\n".repeat(SLOTS - 1));
    text.push_str(&"0 ".repeat(16));
    text.push('\n');
    state::write(&bundle.temporary.join("snapshot"), text.as_bytes())?;
    bundle.publish()
}

/// The node's state from `directory`, as save writes it; a pool's read as PreparedInstrument::loadSnapshot reads it,
/// refused as it refuses it.
pub(super) fn load(h: &Instance, directory: &str) -> Result<(), Failure> {
    if !pooled(h) {
        return h.load_snapshot(directory);
    }
    let data = state::read(&Path::new(directory).join("snapshot"), 4096)?;
    let mut r = Reader { text: &data, at: 0 };
    let bad = |m: &str| Failure::runtime(m);
    if r.word().as_deref() != Some(b"pool".as_slice()) || r.unsigned() != Some(1) {
        return Err(bad("Invalid instrument pool snapshot"));
    }
    let mut used = [false; SLOTS];
    for (i, slot) in used.iter_mut().enumerate() {
        match r.unsigned() {
            Some(0) => continue,
            Some(1) => {}
            _ => return Err(bad("Invalid pool slot")),
        }
        match r.quoted() {
            Some(name) if name.len() <= 63 && !name.contains(&0) => *slot = true,
            _ => return Err(bad("Invalid pool sound name")),
        }
        // Each slot's instance is loaded as it is read, the pool's own taking the first.
        if i == 0 {
            h.load_snapshot(&Path::new(directory).join("0").to_string_lossy())?;
            h.service();
        }
    }
    if !used[0] {
        return Err(bad("Missing default pool sound"));
    }
    let mut selected = [0u32; 16];
    for s in &mut selected {
        match r.unsigned() {
            Some(n) if (n as usize) < SLOTS && used.get(n as usize) == Some(&true) => *s = n,
            _ => return Err(bad("Invalid pool selection")),
        }
    }
    r.skip_space();
    if r.at < r.text.len() {
        return Err(bad("Trailing pool data"));
    }
    if used.iter().skip(1).any(|&u| u) || selected.iter().any(|&s| s != 0) {
        return Err(bad("an instrument pool with sounds prepared beside its own: not in the Rust control layer yet"));
    }
    Ok(())
}

/// isspace in the classic locale: a space, tab, line feed, vertical tab, form feed or carriage return.
fn space(c: &u8) -> bool {
    matches!(c, b' ' | b'\t'..=b'\r')
}

/// What an istream in the classic locale reads, as PreparedInstrument::loadSnapshot reads it: words, unsigned numbers
/// and std::quoted strings, each after white space.
struct Reader<'a> {
    text: &'a [u8],
    at: usize,
}
impl Reader<'_> {
    fn skip_space(&mut self) {
        while self.text.get(self.at).is_some_and(space) {
            self.at += 1;
        }
    }
    /// operator>>(string): the characters up to the next white space; none at the end.
    fn word(&mut self) -> Option<Vec<u8>> {
        self.skip_space();
        let start = self.at;
        while self.text.get(self.at).is_some_and(|c| !space(c)) {
            self.at += 1;
        }
        (self.at > start).then(|| self.text[start..self.at].to_vec())
    }
    /// operator>>(unsigned): an optional sign and digits, a minus taken modulo 2^32; none when no digit follows or it
    /// overflows.
    fn unsigned(&mut self) -> Option<u32> {
        self.skip_space();
        let negative = match self.text.get(self.at) {
            Some(b'-') => {
                self.at += 1;
                true
            }
            Some(b'+') => {
                self.at += 1;
                false
            }
            _ => false,
        };
        let start = self.at;
        let mut n: u32 = 0;
        let mut overflow = false;
        while let Some(d) = self.text.get(self.at).filter(|c| c.is_ascii_digit()) {
            match n.checked_mul(10).and_then(|n| n.checked_add(u32::from(d - b'0'))) {
                Some(v) => n = v,
                None => overflow = true,
            }
            self.at += 1;
        }
        if self.at == start || overflow {
            return None;
        }
        Some(if negative { n.wrapping_neg() } else { n })
    }
    /// operator>>(std::quoted): between double quotes, a backslash taking the next character as it is; without a
    /// leading quote, a word.
    fn quoted(&mut self) -> Option<Vec<u8>> {
        self.skip_space();
        if self.text.get(self.at) != Some(&b'"') {
            return self.word();
        }
        self.at += 1;
        let mut out = Vec::new();
        loop {
            let c = *self.text.get(self.at)?;
            self.at += 1;
            match c {
                b'"' => return Some(out),
                b'\\' => {
                    out.push(*self.text.get(self.at)?);
                    self.at += 1;
                }
                _ => out.push(c),
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::Reader;

    // The istream reads the pool's snapshot as loadSnapshot does: numbers glued to what follows, a minus wrapped, a
    // quoted name's escapes, an unquoted name as a word, and an unterminated quote read as nothing.
    #[test]
    fn reads_as_an_istream() {
        let mut r = Reader { text: b"\x0bpool 1\n1\"De\\\"f ault\"x -1 +7 4294967296 Plain\n\"open", at: 0 };
        assert_eq!(r.word().unwrap(), b"pool");
        assert_eq!((r.unsigned(), r.unsigned()), (Some(1), Some(1)));
        assert_eq!(r.quoted().unwrap(), b"De\"f ault");
        assert_eq!(r.unsigned(), None); // "x"
        r.at += 1;
        assert_eq!((r.unsigned(), r.unsigned(), r.unsigned()), (Some(u32::MAX), Some(7), None));
        assert_eq!(r.quoted().unwrap(), b"Plain");
        assert_eq!(r.quoted(), None);
    }
}
