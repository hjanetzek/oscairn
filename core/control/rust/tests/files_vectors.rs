// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC 0049 step 2: the file readers' recorded vectors (core/control/tests/vectors/files.txt),
//! written by the C++ readers (core/control/tests/files_vectors.cpp), read again by their Rust
//! ports. Every output must be the C++'s, byte for byte: what was read, or the error, and the
//! files written. A case named by its seed, target and change is made here from the seed as the
//! C++ made it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use oscairn_control::files::info::{content_hash_file, info_json, read_info, read_info_file, write_info, Info};
use oscairn_control::files::item_types::{add_item_type, built_in, read_declared_type, read_item_type, ItemType};
use oscairn_control::files::library::{fields_json, read_extracted, stamp, Library, LibraryItem, LibraryQuery};
use oscairn_control::files::setlist::{read_setlist, setlist_from_version_1, setlist_json, setlist_performances, write_setlist, Setlist};
use oscairn_control::files::signing::{
    archive_message, build_message, index_message, item_message, key_id, load_key, read_signatures, verify, write_private_file, write_signatures, Signature,
};
use oscairn_control::json::{self, quote, Value};
use oscairn_layout::Param;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn count(v: &Value) -> usize {
    1 + match v {
        Value::Array(items) => items.iter().map(count).sum(),
        Value::Object(members) => members.iter().map(|(_, v)| count(v)).sum(),
        _ => 0,
    }
}

const SMALL_ORDER_KEY: &str = "0100000000000000000000000000000000000000000000000000000000000000";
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
        "sign" => {
            let file = scratch.join("sign.key");
            let _ = std::fs::remove_file(&file);
            write_private_file(&file, format!("oscairn-key-1\n{format}\n").as_bytes()).unwrap();
            let key = load_key(&file).unwrap();
            let s = key.sign(input);
            let flipped = |at: usize| {
                let mut t = s.clone();
                let c = if &t.signature[at..=at] == "0" { "1" } else { "0" };
                t.signature.replace_range(at..=at, c);
                t
            };
            let hex = |b: Vec<u8>| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
            let message = text();
            let mut out = format!(
                "{}\n{}\n{}\n{}\n{}\n{}\n{}\n",
                key.public_key(),
                key_id(&key.public_key()),
                s.signature,
                hex(build_message(&message, "id", "1.0", "linux-x86_64", "digest")),
                hex(archive_message(input)),
                hex(item_message(&message)),
                hex(index_message(input))
            );
            let longer = [input, b"x"].concat();
            let checks: [(Signature, &[u8]); 8] = [
                (s.clone(), input),
                (s.clone(), &longer),
                (flipped(0), input),
                (flipped(63), input),
                (flipped(64), input),
                (flipped(127), input),
                (Signature { key: s.key.clone(), signature: format!("{}00", s.signature) }, input),
                (Signature { key: s.key[2..].to_owned(), signature: s.signature.clone() }, input),
            ];
            for (t, m) in checks {
                out.push(if verify(&t, m) { '1' } else { '0' });
            }
            out
        }
        "verify" => {
            let t = text();
            let mut parts = t.splitn(3, ' ');
            let (key, signature, message) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            (if verify(&Signature { key: key.into(), signature: signature.into() }, message.as_bytes()) { "1" } else { "0" }).to_owned()
        }
        "sigfile" => {
            let (file, again) = (scratch.join("Synth.clap.sig"), scratch.join("again.sig"));
            let _ = std::fs::remove_file(&file);
            let _ = std::fs::remove_file(&again);
            put(&file, input);
            placeless(
                scratch,
                attempt(|| {
                    let list = read_signatures(&file)?;
                    write_signatures(&again, &list)?;
                    Ok(String::from_utf8_lossy(&std::fs::read(&again).unwrap()).into_owned())
                }),
            )
        }
        "keyfile" => {
            let file = scratch.join("Keys").join("author.key");
            let _ = std::fs::remove_dir_all(file.parent().unwrap());
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            write_private_file(&file, input).unwrap();
            placeless(scratch, attempt(|| load_key(&file).map(|k| k.public_key())))
        }
        _ => panic!("no op {op} for {}", text()),
    }
}

// ---- the library: files_vectors.cpp's libraryRun, the same steps over the Rust Library

fn at(v: Option<&Value>, i: usize) -> Option<&Value> {
    match v {
        Some(Value::Array(items)) => items.get(i),
        _ => None,
    }
}

fn elements(v: Option<&Value>) -> &[Value] {
    match v {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

fn text_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

fn integer(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.parse().unwrap(),
        _ => 0,
    }
}

fn stamp_of(f: &Path) -> i64 {
    stamp(f).unwrap_or(0)
}

/// Seconds since 1970, or before now when negative.
fn set_time(f: &Path, seconds: i64) {
    use std::time::{Duration, SystemTime};
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs() as i64;
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs((if seconds < 0 { now + seconds } else { seconds }) as u64);
    let mut options = std::fs::File::options();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.access_mode(0x100).custom_flags(0x0200_0000); // FILE_WRITE_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS (a folder too)
    }
    #[cfg(not(windows))]
    options.read(true);
    options.open(f).unwrap().set_modified(at).unwrap();
}

fn sql_value(v: &Value, home: &Path) -> String {
    match v {
        Value::String(s) => {
            // <home>/a/b: that file in the data folder, by the platform's separators.
            let value = match s.strip_prefix("<home>/") {
                Some(rel) => home.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR)).display().to_string(),
                None => s.clone(),
            };
            format!("'{}'", value.replace('\'', "''"))
        }
        Value::Number(n) => n.parse::<i64>().unwrap().to_string(),
        Value::Object(_) => match (v.member("stamp"), v.member("sql")) {
            (Some(s), _) => stamp_of(&home.join(text_of(Some(s)))).to_string(),
            (_, Some(s)) => text_of(Some(s)),
            _ => "NULL".into(),
        },
        _ => "NULL".into(),
    }
}

fn sha256(s: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn item_dump(i: &LibraryItem, input: &str) -> String {
    let masked = |id: &str| {
        if id == sha256(&i.path) {
            "<path hash>".to_owned()
        } else if id.len() == 16 && !input.contains(id) {
            "<random>".to_owned()
        } else {
            id.to_owned()
        }
    };
    let fields: Vec<String> = i.fields.iter().map(|(k, v)| format!("{}:{}", quote(k), quote(v))).collect();
    let tags: Vec<String> = i.tags.iter().map(|t| quote(t)).collect();
    format!(
        r#"{{"id":{},"kind":{},"name":{},"description":{},"path":{},"tags":[{}],"favorite":{},"recent":{},"color":{},"revision":{},"hash":{},"library":{},"origin":[{},{},{}],"readOnly":{},"inPlace":{},"fields":{{{}}}}}"#,
        quote(&masked(&i.id)),
        quote(&i.kind),
        quote(&i.name),
        quote(&i.description),
        quote(&i.path),
        tags.join(","),
        i.favorite,
        i.recent,
        quote(&i.color),
        quote(&masked(&i.revision)),
        quote(&i.hash),
        quote(&i.library),
        quote(&i.origin.library),
        quote(&i.origin.item),
        quote(&i.origin.hash),
        i.read_only,
        i.in_place,
        fields.join(",")
    )
}

/// The index as written, as files_vectors.cpp's indexDump writes it.
fn index_dump(home: &Path, input: &str) -> Vec<u8> {
    use rusqlite::types::ValueRef;
    let file = home.join("library").join("index.sqlite");
    if !file.exists() {
        return b"none".to_vec();
    }
    let mut out = Vec::new();
    let read = (|| -> rusqlite::Result<()> {
        let db = rusqlite::Connection::open_with_flags(&file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut s = db.prepare("SELECT path,kind,modified,id,name,description,tags,color,revision,hash,origin_library,origin_item,origin_hash,fields FROM items ORDER BY path")?;
        let mut rows = s.query([])?;
        while let Some(r) = rows.next()? {
            let path = match r.get_ref(0)? {
                ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
                _ => String::new(),
            };
            let mut row: Vec<Vec<u8>> = Vec::new();
            for c in 0..14 {
                row.push(match r.get_ref(c)? {
                    ValueRef::Integer(n) => {
                        let mut file = c == 2 && n == stamp_of(Path::new(&path));
                        if c == 2 {
                            for f in std::fs::read_dir(&path).into_iter().flatten().flatten() {
                                file = file || n == stamp_of(&f.path());
                            }
                        }
                        if file { b"\"file\"".to_vec() } else { n.to_string().into_bytes() }
                    }
                    ValueRef::Text(t) => {
                        let made = (c == 3 || c == 8) && t.len() == 16 && !input.as_bytes().windows(16).any(|w| w == t);
                        if made {
                            quote("<random>").into_bytes()
                        } else if c == 3 && t == sha256(&path).as_bytes() {
                            quote("<path hash>").into_bytes()
                        } else {
                            quote_bytes(t)
                        }
                    }
                    ValueRef::Null => b"null".to_vec(),
                    _ => b"\"(blob)\"".to_vec(),
                });
            }
            out.extend_from_slice(b"\n[");
            out.extend_from_slice(&row.join(&b","[..]));
            out.push(b']');
        }
        Ok(())
    })();
    if read.is_err() {
        return b"unreadable".to_vec();
    }
    out
}

/// detail::quote over bytes that may not be UTF-8.
fn quote_bytes(t: &[u8]) -> Vec<u8> {
    match std::str::from_utf8(t) {
        Ok(s) => quote(s).into_bytes(),
        Err(_) => {
            let mut out = vec![b'"'];
            for &c in t {
                match c {
                    b'"' | b'\\' => out.extend_from_slice(&[b'\\', c]),
                    c if c < 32 => out.extend_from_slice(format!("\\u{:04x}", c).as_bytes()),
                    c => out.push(c),
                }
            }
            out.push(b'"');
            out
        }
    }
}

fn library_run(input: &[u8], scratch: &Path) -> Vec<u8> {
    let in_text = String::from_utf8(input.to_vec()).unwrap();
    let d = json::parse(input).expect("a library case that is not JSON");
    let home = scratch.join("Home");
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let place = |v: Option<&Value>| home.join(text_of(v).replace("<pid>", &std::process::id().to_string()));
    let write = |f: Option<&Value>| {
        let file = place(at(f, 0));
        if text_of(at(f, 0)).ends_with('/') {
            std::fs::create_dir_all(&file).unwrap();
            return;
        }
        let mut bytes = text_of(at(f, 1)).into_bytes();
        bytes.extend(std::iter::repeat_n(b' ', integer(at(f, 2)) as usize));
        put(&file, &bytes);
    };
    for f in elements(d.member("files")) {
        write(Some(f));
    }
    for m in elements(d.member("many")) {
        let folder = place(at(Some(m), 0));
        std::fs::create_dir_all(&folder).unwrap();
        for i in 0..integer(at(Some(m), 1)) {
            std::fs::write(folder.join(format!("f{i}{}", text_of(at(Some(m), 2)))), b"").unwrap();
        }
    }
    for t in elements(d.member("times")) {
        set_time(&place(at(Some(t), 0)), integer(at(Some(t), 1)));
    }
    if let Some(sql) = d.member("indexSql") {
        std::fs::create_dir_all(home.join("library")).unwrap();
        let mut all = text_of(Some(sql));
        for row in elements(d.member("index")) {
            let values: Vec<String> = elements(Some(row)).iter().map(|v| sql_value(v, &home)).collect();
            all += &format!(";INSERT INTO items VALUES({})", values.join(","));
        }
        rusqlite::Connection::open(home.join("library").join("index.sqlite")).unwrap().execute_batch(&all).expect("a planted index that SQLite refuses");
    }
    let mut library: Option<Library> = None;
    let mut out: Vec<u8> = Vec::new();
    for step in elements(d.member("steps")) {
        let (name, arg) = match step {
            Value::String(s) => (s.clone(), None),
            Value::Object(members) => (members[0].0.clone(), Some(&members[0].1)),
            _ => panic!("a step that is neither"),
        };
        let result: Result<Vec<u8>, String> = (|| {
            let s = |t: String| Ok(t.into_bytes());
            match name.as_str() {
                "open" => {
                    let l = Library::new(&home, built_in(), "")?;
                    let n = l.items().len();
                    library = Some(l);
                    return s(n.to_string());
                }
                "close" => {
                    library = None;
                    return s("closed".into());
                }
                "write" => {
                    write(arg);
                    return s("written".into());
                }
                "time" => {
                    set_time(&place(at(arg, 0)), integer(at(arg, 1)));
                    return s("set".into());
                }
                "remove" => {
                    let p = place(arg);
                    let _ = std::fs::remove_dir_all(&p).or_else(|_| std::fs::remove_file(&p));
                    return s("removed".into());
                }
                "user" => {
                    let f = home.join("library").join("user.json");
                    return Ok(if f.exists() { std::fs::read(f).unwrap() } else { b"none".to_vec() });
                }
                "index" => return Ok(index_dump(&home, &in_text)),
                "listing" => {
                    let pid = std::process::id().to_string();
                    let mut names: Vec<String> = std::fs::read_dir(place(arg))
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|e| {
                            let n = e.file_name().to_string_lossy().into_owned();
                            match n.find(&format!("-{pid}-")) {
                                Some(p) => format!("{}<pid>{}", &n[..p + 1], &n[p + 1 + pid.len()..]),
                                None => n,
                            }
                        })
                        .collect();
                    names.sort();
                    names.dedup();
                    return s(names.join(","));
                }
                "types" => {
                    let mut kinds: Vec<String> = library.as_ref().map_or_else(built_in, |l| l.types.clone()).iter().map(|t| format!("{}{}", t.kind(), if t.owner.is_empty() { String::new() } else { format!("@{}", t.owner) })).collect();
                    kinds.sort();
                    kinds.dedup();
                    return s(kinds.join(","));
                }
                _ => {}
            }
            let Some(l) = library.as_mut() else { panic!("no library open for {name}") };
            match name.as_str() {
                "rescan" => s(l.rescan().to_string()),
                "items" => {
                    let mut items = l.items().to_vec();
                    items.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
                    s(items.iter().map(|i| format!("\n{}", item_dump(i, &in_text))).collect())
                }
                "query" => {
                    let a = arg;
                    let q = LibraryQuery {
                        text: text_of(a.and_then(|a| a.member("text"))),
                        tags: elements(a.and_then(|a| a.member("tags"))).iter().map(|t| text_of(Some(t))).collect(),
                        types: elements(a.and_then(|a| a.member("types"))).iter().map(|t| text_of(Some(t))).collect(),
                        favorites: a.and_then(|a| a.member("favorites")).is_some(),
                        recent: a.and_then(|a| a.member("recent")).is_some(),
                        limit: a.and_then(|a| a.member("limit")).map_or(200, |l| integer(Some(l)) as u32),
                        kind: text_of(a.and_then(|a| a.member("kind"))),
                        source: text_of(a.and_then(|a| a.member("source"))),
                        id: text_of(a.and_then(|a| a.member("id"))),
                    };
                    let r = l.query(&q);
                    let mut o = format!("total {}", r.total);
                    for i in &r.items {
                        o += &format!("\n{}", item_dump(i, &in_text));
                    }
                    o += "\ntags:";
                    for (t, n) in &r.tags {
                        o += &format!(" {t}={n}");
                    }
                    o += "\ncolors:";
                    for (t, c) in &r.tag_colors {
                        o += &format!(" {t}={c}");
                    }
                    o += "\nhidden:";
                    for t in &r.hidden_tags {
                        o += &format!(" {t}");
                    }
                    s(o)
                }
                "installed" => s(l.installed().iter().map(|x| format!("\n{} {} {}", x.id, x.name, x.items)).collect()),
                "favorite" => l.set_favorite(&text_of(at(arg, 0)), at(arg, 1) == Some(&Value::Bool(true))).map(|()| b"ok".to_vec()),
                "tag" => l.set_tag(&text_of(at(arg, 0)), at(arg, 1) == Some(&Value::Bool(true)), &text_of(at(arg, 2))).map(|()| b"ok".to_vec()),
                "used" => l.used(&text_of(arg)).map(|()| b"ok".to_vec()),
                "newFolder" => l.new_folder(&text_of(at(arg, 0)), &text_of(at(arg, 1))).map(|p| p.display().to_string().into_bytes()),
                "installType" => {
                    let manifest = text_of(at(arg, 1));
                    let t = read_declared_type(&l.types, manifest.as_bytes(), &text_of(at(arg, 0)))?;
                    l.install_type(t, manifest.as_bytes()).map(|()| b"ok".to_vec())
                }
                "forgetOrphans" => {
                    l.forget_orphans();
                    s("ok".into())
                }
                "addFolder" => l.add_folder(&place(arg).display().to_string()).map(|()| b"ok".to_vec()),
                "removeFolder" => {
                    let p = place(arg);
                    let p = std::fs::canonicalize(&p).unwrap_or(p);
                    l.remove_folder(&p.display().to_string()).map(|()| b"ok".to_vec())
                }
                "folders" => s(l.folders().join("|")),
                _ => panic!("no library step {name}"),
            }
        })();
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(b": ");
        match result {
            Ok(r) => out.extend_from_slice(&r),
            Err(e) => out.extend_from_slice(format!("error: {}", e.split('\0').next().unwrap_or_default()).as_bytes()),
        }
        out.push(b'\n');
    }
    drop(library);
    // The data folder as the system names it (a canonical path, macOS's /private/var) is <dir> too.
    let real = std::fs::canonicalize(scratch).unwrap().display().to_string();
    let dir = scratch.display().to_string();
    if real != dir {
        out = replace_bytes(&out, real.as_bytes(), dir.as_bytes());
    }
    placeless_bytes(scratch, out)
}

fn replace_bytes(text: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

/// placeless over bytes that may not be UTF-8.
fn placeless_bytes(scratch: &Path, text: Vec<u8>) -> Vec<u8> {
    let dir = scratch.display().to_string();
    let mut text = text;
    while let Some(at) = text.windows(dir.len()).position(|w| w == dir.as_bytes()) {
        text.splice(at..at + dir.len(), b"<dir>".iter().copied());
        if cfg!(windows) {
            let end = text[at..].iter().position(|&c| c == b'\n').map_or(text.len(), |n| at + n);
            for c in &mut text[at..end] {
                if *c == b'\\' {
                    *c = b'/';
                }
            }
        }
    }
    text
}

/// What an extractor answered, for typeManifests()[format], whose text the vectors hold as the seed type<format>.
fn extracted_run(seeds: &HashMap<String, Value>, format: &str, input: &[u8]) -> String {
    let mut manifest = String::new();
    emit(&seeds[&format!("type{format}")], &mut manifest, &mut 0, usize::MAX, -1);
    let t = read_item_type(manifest.as_bytes()).unwrap();
    attempt(|| read_extracted(input, &t).map(|(identity, fields)| format!("{identity}\n{}", fields_json(&fields))))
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

/// The parameter sets the layout cases are read against (layout-params.json, recorded from the UI's lists).
fn layout_params(folder: &Path) -> HashMap<String, Vec<Param>> {
    let doc = json::parse(&std::fs::read(folder.join("layout-params.json")).unwrap()).unwrap();
    let Value::Object(sets) = doc else { panic!("layout-params.json is not an object") };
    let text = |p: &Value, k: &str| match p.member(k) {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    let whole = |p: &Value, k: &str| match p.member(k) {
        Some(Value::Number(n)) => n.parse::<u64>().unwrap(),
        _ => 0,
    };
    sets.into_iter()
        .map(|(name, list)| {
            let Value::Array(list) = list else { panic!("{name} is not a list") };
            let ps = list
                .iter()
                .map(|p| Param {
                    id: whole(p, "id") as u32,
                    name: text(p, "name"),
                    module: text(p, "module"),
                    field: text(p, "field"),
                    index: whole(p, "index"),
                    stepped: p.member("stepped") == Some(&Value::Bool(true)),
                    view: whole(p, "view"),
                })
                .collect();
            (name, ps)
        })
        .collect()
}

/// Whether some object in `v` has a key twice.
fn key_twice(v: &Value) -> bool {
    match v {
        Value::Array(items) => items.iter().any(key_twice),
        Value::Object(members) => members.iter().enumerate().any(|(i, (k, _))| members[..i].iter().any(|(j, _)| j == k)) || members.iter().any(|(_, v)| key_twice(v)),
        _ => false,
    }
}

/// What the UI draws of each layout case (oscairn_layout::read), against what the UI's own reader drew before the
/// shared one (layouts-drawn.txt, recorded from the UI's own reader, ui/src/plugin_layout.rs at 26056f21). Equal wherever both draw. The
/// listed differences, counted: a key given twice (the first counts now, as the check reads it; serde_json took the
/// last); files the check refuses that the old reader drew; and files the check passes that the old reader refused.
fn layouts_drawn(folder: &Path, cases: &[(String, Vec<u8>)], sets: &HashMap<String, Vec<Param>>) -> (usize, usize, usize, Vec<String>) {
    let recorded: Vec<Value> = std::fs::read(folder.join("layouts-drawn.txt")).unwrap().split(|&b| b == b'\n').filter(|l| !l.is_empty()).map(|l| json::parse(l).unwrap()).collect();
    assert_eq!(recorded.len(), cases.len(), "layouts-drawn.txt has a line per layout case");
    let drawn = |n: usize| -> String {
        match (recorded[n].member("drawn"), recorded[n].member("same")) {
            (Some(Value::String(d)), _) => d.clone(),
            (_, Some(Value::Number(k))) => match recorded[k.parse::<usize>().unwrap()].member("drawn") {
                Some(Value::String(d)) => d.clone(),
                _ => panic!("case {n}: no drawing to be the same as"),
            },
            _ => panic!("case {n}: nothing recorded"),
        }
    };
    let (mut twice, mut refused_now, mut drawn_now, mut failures) = (0, 0, 0, Vec::new());
    for (n, (set, input)) in cases.iter().enumerate() {
        let old = drawn(n);
        let new = oscairn_layout::read(input, "layout.json", &sets[set]);
        if old == "unread" {
            // Not UTF-8: the UI reads files as text, so neither reader ever sees it; the check refuses it.
            assert!(new.is_err(), "case {n}: text that is not UTF-8 was read");
            continue;
        }
        match (old == "refused", new) {
            (true, Err(_)) => {}
            (true, Ok(_)) => drawn_now += 1,
            (false, Err(_)) => refused_now += 1,
            (false, Ok(l)) => {
                let new = format!("{l:?}");
                if new == old {
                    continue;
                }
                if json::parse(input).is_some_and(|v| key_twice(&v)) {
                    twice += 1;
                    continue;
                }
                failures.push(format!("case {n} ({set}): {}\n  old: {old}\n  new: {new}", String::from_utf8_lossy(&input[..input.len().min(300)])));
            }
        }
    }
    (twice, refused_now, drawn_now, failures)
}

#[test]
fn the_rust_readers_give_what_the_cpp_recorded() {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/vectors/files.txt");
    let all = std::fs::read(&file).unwrap();
    let scratch = std::env::temp_dir().join(format!("oscairn-files-vectors-rust-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let mut seeds: HashMap<String, Value> = HashMap::new();
    let sets = layout_params(file.parent().unwrap());
    let mut layouts: Vec<(String, Vec<u8>)> = Vec::new();
    let (mut cases, mut split, mut small_order, mut not_utf8_rows, mut failures) = (0, 0, 0, 0, Vec::new());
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
        let got = match op.as_str() {
            "library" => library_run(&input, &scratch),
            "extracted" => extracted_run(&seeds, format, &input).into_bytes(),
            "layout" => {
                layouts.push((format.to_owned(), input.clone()));
                oscairn_layout::check(&input, "layout.json", &sets[format]).err().unwrap_or_default().into_bytes()
            }
            _ => run(op, format, need_id, &input, &scratch).into_bytes(),
        };
        cases += 1;
        let mut recorded = bytes(&line, "out").unwrap_or_default();
        // The library's listed difference: index rows whose name is text that is not UTF-8, or a blob, which the library
        // never writes (it reads only UTF-8 documents, and writes text). The C++ takes their bytes as the item's name; the
        // Rust refuses the rows and reads the items' files again, as for any other row the library could not have written.
        if op == "library" && std::str::from_utf8(&recorded).is_err() {
            let has = |text: &[u8], what: &[u8]| text.windows(what.len()).any(|w| w == what);
            assert!(has(&recorded, b"\"name\":\"N\xff\",\"description\":\"\""), "line {}: the C++ took the row not UTF-8", n + 1);
            assert!(has(&recorded, b"\"name\":\"N\",\"description\":\"\""), "line {}: the C++ took the blob", n + 1);
            assert!(has(&got, b"\"name\":\"File 0\",\"description\":\"About File 0\""), "line {}: the Rust read the first file", n + 1);
            assert!(has(&got, b"\"name\":\"File 1\",\"description\":\"About File 1\""), "line {}: the Rust read the second file", n + 1);
            not_utf8_rows += 1;
            continue;
        }
        if let Err(e) = std::str::from_utf8(&recorded) {
            // The one listed difference: a version 1 setlist's name cut at 256 bytes, which the C++
            // cuts at the byte, splitting a character (and its own reader then refuses the setlist it
            // wrote); the Rust cuts the character whole.
            assert_eq!(op, "setlist1", "line {}: the C++'s output is not UTF-8 at {}", n + 1, e.valid_up_to());
            recorded = String::from_utf8_lossy(&recorded).replace('\u{fffd}', "").into_bytes();
            split += 1;
        }
        // The other listed difference: a signature by a small-order key (the identity point here), which no honest signer
        // makes and which Monocypher takes for any message; the Rust (ed25519-dalek's verify_strict) refuses it.
        if op == "verify" && input.starts_with(SMALL_ORDER_KEY.as_bytes()) && recorded == b"1" && got == b"0" {
            small_order += 1;
            continue;
        }
        if got != recorded {
            failures.push(format!(
                "line {}: {op}\n  in:       {}\n  recorded: {}\n  Rust:     {}",
                n + 1,
                String::from_utf8_lossy(&input[..input.len().min(400)]),
                String::from_utf8_lossy(&recorded),
                String::from_utf8_lossy(&got)
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    let (twice, refused_now, drawn_now, drawn_failures) = layouts_drawn(file.parent().unwrap(), &layouts, &sets);
    assert!(drawn_failures.is_empty(), "{} layouts draw otherwise than before:\n{}", drawn_failures.len(), drawn_failures.iter().take(8).cloned().collect::<Vec<_>>().join("\n"));
    // The listed differences of what the UI draws (each kind in the pull request, #23): the check refuses what the old
    // reader drew (a field the format does not define, a value of the wrong type, a row a table lacks); the check passes
    // what it refused (an empty page, a detail before its table, 1.0, 1e0, -0, "", " 0" read as whole numbers, a key
    // twice whose last value named nothing); a key twice where both draw, the first value counting now.
    assert_eq!((twice, refused_now, drawn_now), (24, 742, 21), "the layouts drawn otherwise, by kind");
    assert_eq!(split, 4, "the names the C++ splits");
    assert_eq!(small_order, 2, "the signatures by a small-order key the C++ takes");
    assert_eq!(not_utf8_rows, 1, "the index rows not UTF-8 the C++ takes");
    assert!(cases > 2000, "only {cases} cases in {}", file.display());
    assert!(
        failures.is_empty(),
        "{} of {cases} cases differ from the C++:\n{}",
        failures.len(),
        failures.iter().take(8).cloned().collect::<Vec<_>>().join("\n")
    );
}
