// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC 0049 step 2: the file readers' recorded vectors (core/control/tests/vectors/files.txt),
//! written by the C++ readers (core/control/tests/files_vectors.cpp), read again by their Rust
//! ports. Every output must be the C++'s, byte for byte: what was read, or the error, and the
//! files written. A case named by its seed, target and change is made here from the seed as the
//! C++ made it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use oscairn_control::files::info::{content_hash_file, info_json, read_info, read_info_file, write_info, Info};
use oscairn_control::files::item_types::{add_item_type, built_in, read_declared_type, read_item_type, ItemType};
use oscairn_control::files::setlist::{read_setlist, setlist_from_version_1, setlist_json, setlist_performances, write_setlist, Setlist};
use oscairn_control::json::{self, quote, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn count(v: &Value) -> usize {
    1 + match v {
        Value::Array(items) => items.iter().map(count).sum(),
        Value::Object(members) => members.iter().map(|(_, v)| count(v)).sum(),
        _ => 0,
    }
}

const REPLACEMENTS: [&str; 8] = ["null", "\"x\"", "9", "-1", "[]", "{}", "true", "\"\\u0000\""];
const REMOVED: i64 = 100;
const TWICE: i64 = 101;
const NEIGHBOR: i64 = 102;
const LONG_TEXT: i64 = 103;

/// files_vectors.cpp's emit: the value numbered `target` changed by `change`.
fn emit(v: &Value, out: &mut String, index: &mut usize, target: usize, change: i64) {
    let mine = *index;
    *index += 1;
    if mine == target && (0..REMOVED).contains(&change) {
        out.push_str(REPLACEMENTS[change as usize]);
        *index += count(v) - 1;
        return;
    }
    if mine == target && change == LONG_TEXT {
        out.push_str(&format!("\"{}é\"", "a".repeat(255)));
        *index += count(v) - 1;
        return;
    }
    match v {
        Value::String(s) => out.push_str(&quote(s)),
        Value::Number(n) => out.push_str(n),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Null => out.push_str("null"),
        Value::Array(items) => {
            out.push('[');
            for (i, e) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                emit(e, out, index, target, change);
            }
            out.push(']');
        }
        Value::Object(members) => {
            out.push('{');
            let mut first = true;
            for (name, value) in members {
                let name = quote(name);
                if *index == target && change == REMOVED {
                    *index += count(value);
                    continue;
                }
                if !first {
                    out.push(',');
                }
                first = false;
                if *index == target && change == TWICE {
                    out.push_str(&format!("{name}:null,"));
                }
                out.push_str(&name);
                out.push(':');
                emit(value, out, index, target, change);
            }
            if mine == target && change == NEIGHBOR {
                out.push_str(if first { "\"zz\":1" } else { ",\"zz\":1" });
            }
            out.push('}');
        }
    }
}

fn type_dump(t: &ItemType) -> String {
    let fields: Vec<String> = t.fields.iter().map(|f| format!(r#"{{"id":{},"name":{},"facet":{}}}"#, quote(&f.id), quote(&f.name), f.facet)).collect();
    let extensions: Vec<String> = t.extensions.iter().map(|x| quote(x)).collect();
    format!(
        r#"{{"id":{},"name":{},"plural":{},"suffix":{},"document":{},"format":{},"version":{},"extensions":[{}],"storage":{},"folder":{},"identity":{},"fields":[{}],"owner":{},"extractor":{},"handler":{},"kind":{},"indexed":{},"inPlace":{}}}"#,
        quote(&t.id),
        quote(&t.name),
        quote(&t.plural),
        quote(&t.suffix),
        quote(&t.document),
        quote(&t.format),
        t.version,
        extensions.join(","),
        quote(&t.storage),
        quote(&t.folder),
        quote(&t.identity),
        fields.join(","),
        quote(&t.owner),
        quote(&t.extractor),
        quote(&t.handler),
        quote(t.kind()),
        t.indexed(),
        t.in_place()
    )
}

/// An error as the C++ test writes it: "error: " and what(), which as a C string ends at a NUL.
fn attempt(f: impl FnOnce() -> Result<String, String>) -> String {
    f().unwrap_or_else(|e| format!("error: {}", e.split('\0').next().unwrap_or_default()))
}

fn put(file: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
}

/// The scratch folder's path written as <dir>, with forward slashes, as the C++ writes it.
fn placeless(scratch: &Path, text: String) -> String {
    let dir = scratch.display().to_string();
    let mut text = text;
    while let Some(at) = text.find(&dir) {
        text.replace_range(at..at + dir.len(), "<dir>");
        if cfg!(windows) {
            let end = text[at..].find('\n').map_or(text.len(), |n| at + n);
            let fixed = text[at..end].replace('\\', "/");
            text.replace_range(at..end, &fixed);
        }
    }
    text
}

fn setlist_out(s: &Setlist) -> String {
    format!("{}\n{}", setlist_json(s), setlist_performances(s).join(","))
}

fn run(op: &str, format: &str, need_id: bool, input: &[u8], scratch: &Path) -> String {
    let types = built_in();
    let text = || String::from_utf8_lossy(input).into_owned();
    match op {
        "type" => attempt(|| {
            let t = read_item_type(input)?;
            let owner = t.id.rfind('.').map_or(t.id.as_str(), |dot| &t.id[..dot]).to_owned();
            let mut added = t.clone();
            if added.owner.is_empty() {
                added.owner = "test".to_owned();
            }
            let mut list = built_in();
            let add = attempt(|| add_item_type(&mut list, added).map(|()| "added".to_owned()));
            let declared = attempt(|| read_declared_type(&types, input, &owner).map(|d| type_dump(&d)));
            Ok(format!("{}\nadd: {add}\ndeclared by {owner}: {declared}", type_dump(&t)))
        }),
        "info" => attempt(|| read_info(input, format, need_id, &types).map(|i| info_json(&i))),
        "setlist" => attempt(|| read_setlist(input, &types).map(|s| setlist_out(&s))),
        "setlist1" => attempt(|| setlist_from_version_1(input).map(|s| setlist_out(&s))),
        "setlistWrite" => {
            let folder = scratch.join("Write.osetlist");
            let _ = std::fs::remove_dir_all(&folder);
            put(&folder.join("nodes/a/b.bin"), b"one");
            put(&folder.join("nodes/a-b.bin"), b"two");
            placeless(
                scratch,
                attempt(|| {
                    let info = write_setlist(&folder, read_setlist(input, &types)?, &types)?;
                    Ok(format!("{}\n{}", info_json(&info), String::from_utf8_lossy(&std::fs::read(folder.join("setlist.json")).unwrap())))
                }),
            )
        }
        "file" => {
            let folder = scratch.join("File.oscairn");
            let _ = std::fs::remove_dir_all(&folder);
            let file = folder.join("performance.json");
            put(&file, input);
            put(&folder.join("nodes/a/b.bin"), b"one");
            put(&folder.join("nodes/a-b.bin"), b"two");
            put(&folder.join("nodes/c.txt"), b"three");
            let info = Info {
                id: "0000000000000001".into(),
                name: "Written \"over\"\n".into(),
                tags: vec!["a".into(), "b".into()],
                hash: "h".into(),
                ..Info::default()
            };
            let mut out = format!("{}\n{}\n", attempt(|| read_info_file(&file, format, &types).map(|i| info_json(&i))), attempt(|| content_hash_file(&file)));
            out += &attempt(|| write_info(&file, &info).map(|()| String::from_utf8_lossy(&std::fs::read(&file).unwrap()).into_owned()));
            placeless(scratch, out)
        }
        _ => panic!("no op {op} for {}", text()),
    }
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

/// A member as text, or as hex where its name ends in Hex.
fn bytes(line: &Value, name: &str) -> Option<Vec<u8>> {
    match (line.member(name), line.member(&format!("{name}Hex"))) {
        (Some(Value::String(s)), _) => Some(s.clone().into_bytes()),
        (_, Some(Value::String(h))) => Some(unhex(h)),
        _ => None,
    }
}

fn number(line: &Value, name: &str) -> Option<i64> {
    match line.member(name) {
        Some(Value::Number(n)) => n.parse().ok(),
        _ => None,
    }
}

#[test]
fn the_rust_readers_give_what_the_cpp_recorded() {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/vectors/files.txt");
    let all = std::fs::read(&file).unwrap();
    let scratch = std::env::temp_dir().join(format!("oscairn-files-vectors-rust-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let mut seeds: HashMap<String, Value> = HashMap::new();
    let (mut cases, mut split, mut failures) = (0, 0, Vec::new());
    for (n, line) in all.split(|&b| b == b'\n').enumerate().filter(|(_, l)| !l.is_empty()) {
        assert!(json::preflight(line, 8).is_none(), "line {} is not JSON", n + 1);
        let line = json::parse(line).unwrap_or_else(|| panic!("line {} is not JSON", n + 1));
        if let Some(Value::String(name)) = line.member("seed").filter(|_| line.member("op").is_none()) {
            seeds.insert(name.clone(), json::parse(&bytes(&line, "in").unwrap()).unwrap());
            continue;
        }
        let Some(Value::String(op)) = line.member("op") else { panic!("line {} has no op", n + 1) };
        let format = match line.member("format") {
            Some(Value::String(f)) => f.as_str(),
            _ => "",
        };
        let mut input = match (line.member("seed"), number(&line, "target"), number(&line, "change")) {
            (Some(Value::String(seed)), Some(target), Some(change)) => {
                let mut text = String::new();
                emit(&seeds[seed], &mut text, &mut 0, target as usize, change);
                text.into_bytes()
            }
            _ => bytes(&line, "in").unwrap(),
        };
        input.extend(std::iter::repeat_n(b' ', number(&line, "pad").unwrap_or(0) as usize));
        let need_id = line.member("needId") != Some(&Value::Bool(false));
        let got = run(op, format, need_id, &input, &scratch);
        cases += 1;
        let mut recorded = bytes(&line, "out").unwrap_or_default();
        if let Err(e) = std::str::from_utf8(&recorded) {
            // The one listed difference: a version 1 setlist's name cut at 256 bytes, which the C++
            // cuts at the byte, splitting a character (and its own reader then refuses the setlist it
            // wrote); the Rust cuts the character whole.
            assert_eq!(op, "setlist1", "line {}: the C++'s output is not UTF-8 at {}", n + 1, e.valid_up_to());
            recorded = String::from_utf8_lossy(&recorded).replace('\u{fffd}', "").into_bytes();
            split += 1;
        }
        if got.as_bytes() != recorded {
            failures.push(format!(
                "line {}: {op}\n  in:       {}\n  recorded: {}\n  Rust:     {got}",
                n + 1,
                String::from_utf8_lossy(&input[..input.len().min(400)]),
                String::from_utf8_lossy(&recorded)
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    assert_eq!(split, 4, "the names the C++ splits");
    assert!(cases > 2000, "only {cases} cases in {}", file.display());
    assert!(
        failures.is_empty(),
        "{} of {cases} cases differ from the C++:\n{}",
        failures.len(),
        failures.iter().take(8).cloned().collect::<Vec<_>>().join("\n")
    );
}
