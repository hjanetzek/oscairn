// SPDX-License-Identifier: AGPL-3.0-or-later
//! The open Performance as one self-contained text, `performance.state`'s, and loaded back from one (`performance.load`'s
//! `state`), for a host that keeps it in a file of its own (a zynthian snapshot).
//!
//! The text is the base64 (RFC 4648, its standard alphabet, padded) of a pack of the folder `snapshot_performance` writes:
//! "OSPF", the version 1, the number of files, then each file by its path in the folder and its bytes. Numbers are 32-bit
//! little-endian; a path or a file is its length and its bytes. Samples and plugins stay references, as the folder holds
//! them. The DAW wrapper's state (hosts/plugin-core's "OSPS") packs a folder the same way.

use super::super::Session;
use super::load::TemporaryDirectory;
use oscairn_clap_host::state::temporary_folder;
use std::path::Path;

const MAGIC: &[u8; 4] = b"OSPF";
const VERSION: u32 = 1;
/// The most files a state holds.
pub const MAX_STATE_FILES: u32 = 65536;
/// The largest pack a state holds, decoded: 256 MiB, room for a large Performance's documents and its plugins' states.
pub const MAX_STATE_BYTES: usize = 256 * 1024 * 1024;
/// The longest state text: the base64 of the largest pack.
pub const MAX_STATE_TEXT: usize = MAX_STATE_BYTES.div_ceil(3) * 4;
/// The longest path of a file in the pack.
const MAX_PATH: usize = 4096;

fn bad(why: &str) -> String {
    format!("not an Oscairn Performance state: {why}")
}

/// A file's path in its folder as text, when it stays inside: UTF-8, `/` between parts, none empty, `.` or `..`, and no
/// `\\`, `:` or NUL, which Windows reads as separators, drives or streams (plugin-core's rule).
fn inside(path: &[u8]) -> Option<&str> {
    let path = std::str::from_utf8(path).ok()?;
    let fine = !path.contains(['\\', ':', '\0']) && !path.split('/').any(|part| matches!(part, "" | "." | ".."));
    fine.then_some(path)
}

/// The value of a base64 digit, a number below 64.
fn digit(n: u32) -> char {
    let n = (n & 63) as u8;
    char::from(match n {
        0..=25 => b'A' + n,
        26..=51 => b'a' + (n - 26),
        52..=61 => b'0' + (n - 52),
        62 => b'+',
        _ => b'/',
    })
}
fn value(c: u8) -> Option<u32> {
    Some(u32::from(match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    }))
}

/// `bytes` in base64, padded.
pub(crate) fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let chunks = bytes.chunks_exact(3);
    let rest = chunks.remainder();
    for chunk in chunks {
        let n = chunk.iter().fold(0u32, |n, &b| n << 8 | u32::from(b));
        out.extend([digit(n >> 18), digit(n >> 12), digit(n >> 6), digit(n)]);
    }
    match *rest {
        [a] => {
            let n = u32::from(a) << 16;
            out.extend([digit(n >> 18), digit(n >> 12), '=', '=']);
        }
        [a, b] => {
            let n = u32::from(a) << 16 | u32::from(b) << 8;
            out.extend([digit(n >> 18), digit(n >> 12), digit(n >> 6), '=']);
        }
        _ => {}
    }
    out
}

/// The bytes of base64 `text`, which is untrusted: only the standard alphabet, padded to a multiple of four, padding
/// only at its end, and unused bits zero (one text for each pack); at most MAX_STATE_TEXT long.
pub(crate) fn decode(text: &str) -> Result<Vec<u8>, String> {
    let text = text.as_bytes();
    if text.len() > MAX_STATE_TEXT {
        return Err(format!("a Performance state is at most {MAX_STATE_TEXT} characters long ({MAX_STATE_BYTES} bytes decoded)"));
    }
    if !text.len().is_multiple_of(4) {
        return Err(bad("its base64 is not a multiple of four characters long"));
    }
    let wrong = || bad("it is not base64");
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let last = text.len() / 4;
    for (i, chunk) in text.chunks_exact(4).enumerate() {
        let &[a, b, c, d] = chunk else { return Err(wrong()) };
        let (a, b) = (value(a).ok_or_else(wrong)?, value(b).ok_or_else(wrong)?);
        let end = i + 1 == last;
        match (c, d) {
            (b'=', b'=') if end => {
                if b & 15 != 0 {
                    return Err(wrong());
                }
                out.push((a << 2 | b >> 4) as u8);
            }
            (c, b'=') if end => {
                let c = value(c).ok_or_else(wrong)?;
                if c & 3 != 0 {
                    return Err(wrong());
                }
                let n = a << 18 | b << 12 | c << 6;
                out.extend([(n >> 16) as u8, (n >> 8) as u8]);
            }
            (c, d) => {
                let n = a << 18 | b << 12 | value(c).ok_or_else(wrong)? << 6 | value(d).ok_or_else(wrong)?;
                out.extend([(n >> 16) as u8, (n >> 8) as u8, n as u8]);
            }
        }
    }
    Ok(out)
}

fn put(out: &mut Vec<u8>, s: &[u8]) -> Result<(), String> {
    let n = u32::try_from(s.len()).map_err(|_| "a file of the Performance is too large for a Performance state")?;
    out.extend(n.to_le_bytes());
    out.extend(s);
    Ok(())
}

/// The files of `folder` and the folders in it, sorted by their paths, packed. A link or other file that is not a regular
/// one is refused (the folder a snapshot writes has none), as is a pack past the limits a load takes.
pub(crate) fn pack(folder: &Path) -> Result<Vec<u8>, String> {
    fn walk(folder: &Path, prefix: &str, out: &mut Vec<(String, std::path::PathBuf)>) -> Result<(), String> {
        let read = |e: std::io::Error| format!("could not read {}: {e}", folder.display());
        for entry in std::fs::read_dir(folder).map_err(read)? {
            let entry = entry.map_err(read)?;
            let name = entry.file_name();
            let name = name.to_str().ok_or_else(|| format!("{} is not a UTF-8 name", entry.path().display()))?;
            let path = format!("{prefix}{name}");
            let kind = entry.file_type().map_err(read)?;
            if kind.is_dir() {
                walk(&entry.path(), &format!("{path}/"), out)?;
            } else if kind.is_file() {
                out.push((path, entry.path()));
            } else {
                return Err(format!("{} is not a file or a folder", entry.path().display()));
            }
            if out.len() > MAX_STATE_FILES as usize {
                return Err(format!("a Performance state holds at most {MAX_STATE_FILES} files"));
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(folder, "", &mut files)?;
    files.sort();
    let mut out = MAGIC.to_vec();
    out.extend(VERSION.to_le_bytes());
    out.extend((files.len() as u32).to_le_bytes());
    for (path, file) in files {
        if path.len() > MAX_PATH || inside(path.as_bytes()).is_none() {
            return Err(format!("{} cannot be in a Performance state", file.display()));
        }
        put(&mut out, path.as_bytes())?;
        put(&mut out, &std::fs::read(&file).map_err(|e| format!("could not read {}: {e}", file.display()))?)?;
        if out.len() > MAX_STATE_BYTES {
            return Err(format!("this Performance is larger than a Performance state holds, {MAX_STATE_BYTES} bytes"));
        }
    }
    Ok(out)
}

/// What is left of the pack being read.
struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (taken, rest) = self.0.split_at_checked(n).ok_or_else(|| bad("it ends early"))?;
        self.0 = rest;
        Ok(taken)
    }
    fn number(&mut self) -> Result<u32, String> {
        Ok(self.take(4)?.iter().rev().fold(0, |n, &b| n << 8 | u32::from(b)))
    }
    fn string(&mut self) -> Result<&'a [u8], String> {
        let n = self.number()?;
        self.take(n as usize)
    }
}

/// The files of a pack, each by its path, which is untrusted: every length is checked against what is left, and a path
/// must stay inside the folder it is written to, once.
pub(crate) fn unpack(bytes: &[u8]) -> Result<Vec<(&str, &[u8])>, String> {
    if bytes.len() > MAX_STATE_BYTES {
        return Err(format!("a Performance state is at most {MAX_STATE_BYTES} bytes"));
    }
    let mut r = Reader(bytes.strip_prefix(MAGIC).ok_or_else(|| bad("no state header"))?);
    let version = r.number()?;
    if version != VERSION {
        return Err(format!("this Performance state is version {version}; this Oscairn reads version {VERSION}"));
    }
    let count = r.number()?;
    if count > MAX_STATE_FILES {
        return Err(bad("too many files"));
    }
    let mut files: Vec<(&str, &[u8])> = Vec::new();
    for _ in 0..count {
        let path = r.string()?;
        let path = inside(path).filter(|p| p.len() <= MAX_PATH).ok_or_else(|| bad("a file outside its folder"))?;
        files.push((path, r.string()?));
    }
    if !r.0.is_empty() {
        return Err(bad("bytes after its end"));
    }
    // A file twice, or one also the folder of another: the second would write over the first, or not at all.
    let mut paths = std::collections::BTreeSet::new();
    if !files.iter().all(|(path, _)| paths.insert(*path)) {
        return Err(bad("a file twice"));
    }
    let folder_too = |path: &str| path.match_indices('/').any(|(at, _)| path.get(..at).is_some_and(|folder| paths.contains(folder)));
    if paths.iter().any(|path| folder_too(path)) {
        return Err(bad("a file twice"));
    }
    Ok(files)
}

/// `files` written into `folder`, a new one; each path checked again.
fn write_files(files: &[(&str, &[u8])], folder: &Path) -> Result<(), String> {
    for (path, contents) in files {
        let file = folder.join(inside(path.as_bytes()).ok_or_else(|| bad("a file outside its folder"))?);
        let parent = file.parent().unwrap_or(folder);
        std::fs::create_dir_all(parent).and_then(|()| std::fs::write(&file, contents)).map_err(|e| format!("could not write {}: {e}", file.display()))?;
    }
    Ok(())
}

/// A new folder of its own, private to this user, in the system's temporary folder; removed with what is in it when dropped.
fn private_folder() -> Result<TemporaryDirectory, String> {
    let path = temporary_folder(&std::env::temp_dir()).ok_or_else(|| "could not make a temporary folder for a Performance state".to_owned())?;
    Ok(TemporaryDirectory { path })
}

/// `bytes` written into `file`, a new one (one already there is refused, never written over); its size. A file half written
/// is removed.
fn write_new_file(file: &str, bytes: &[u8]) -> Result<u64, String> {
    use std::io::Write;
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(file).map_err(|e| format!("cannot create {file}: {e}"))?;
    if let Err(e) = out.write_all(bytes).and_then(|()| out.sync_all()) {
        let _ = std::fs::remove_file(file);
        return Err(format!("cannot write {file}: {e}"));
    }
    Ok(bytes.len() as u64)
}

/// The bytes of a state's `file`, at most MAX_STATE_BYTES, read no further.
fn read_state_file(file: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let f = std::fs::File::open(file).map_err(|e| format!("cannot open {file}: {e}"))?;
    let mut bytes = Vec::new();
    f.take(MAX_STATE_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| format!("cannot read {file}: {e}"))?;
    if bytes.len() > MAX_STATE_BYTES {
        return Err(bad("larger than the 256 MiB a state may be"));
    }
    Ok(bytes)
}

/// A part's state `file` unpacked whole into a new private folder, the Sound's (sound.json and its nodes), or refused.
fn unpack_part_state(file: &str) -> Result<TemporaryDirectory, String> {
    let bytes = read_state_file(file)?;
    let files = unpack(&bytes)?;
    if !files.iter().any(|(path, _)| *path == "sound.json") {
        return Err(bad("no sound.json: not a part's state"));
    }
    let holder = private_folder()?;
    write_files(&files, &holder.path)?;
    Ok(holder)
}

impl Session {
    /// parts.state: the part written as a Sound (sound.json and its nodes, as parts.saveSound writes one, but in no
    /// library), packed as a Performance's state is, into `file`, a new one. Its size and the Sound's name. Nothing of what
    /// is open changes: not the part, not the unsaved mark, not the library. A part from a library Sound keeps that Sound's
    /// ID and revision, as parts.exportSound does.
    pub fn write_part_state(&mut self, part_id: u32, file: &str) -> Result<(u64, String), String> {
        let part = self.find_part(part_id)?.clone();
        let from = if part.from.sound.is_empty() { None } else { self.library()?.find(&part.from.sound).filter(|i| i.kind == "sound").cloned() };
        let mut info = match &from {
            Some(item) => {
                let types = self.library()?.types.clone();
                let mut info = super::sounds::sound_info(Path::new(&item.path), &types)?;
                info.revision = part.from.revision.clone();
                info
            }
            None => super::PerformanceInfo::default(),
        };
        if info.name.is_empty() {
            info.name = if part.name.is_empty() { "Sound".to_owned() } else { part.name.clone() };
        }
        let holder = private_folder()?;
        let folder = holder.path.join("sound");
        let at = folder.to_str().ok_or_else(|| format!("{} is not a UTF-8 path", folder.display()))?;
        let (written, _, _) = self.write_document_inner(at, info, Some(&part))?;
        let bytes = pack(&folder)?;
        Ok((write_new_file(file, &bytes)?, written.name)) // the holder and the Sound in it go here
    }

    /// parts.loadState: the Sound in a part's state `file` in place of what the part plays, as parts.loadSound loads a
    /// library Sound (the part's input, output, sends, fader, solo and own ports kept; what it held rings out). The file is
    /// unpacked into a private folder, which goes once the Sound is read: its plugins hold their states then. A file refused,
    /// or a Sound that does not load, leaves the part as it was.
    pub fn load_part_state(&mut self, part_id: u32, file: &str) -> Result<Vec<String>, String> {
        self.find_part(part_id)?;
        let holder = unpack_part_state(file)?;
        self.load_sound_into(part_id, &holder.path) // the folder goes here, loaded or not
    }

    /// parts.add's `stateFile`: a new part playing the Sound in a part's state `file`, named `name` (empty: the Sound's),
    /// with its input and output, or its own ports (`jack`), as one undo step. All or nothing: a file refused adds no part
    /// and opens no ports; a Sound that does not load takes away the part and its ports again.
    pub fn add_part_from_state(
        &mut self,
        name: &str,
        input: super::super::PartInput,
        output: Option<u32>,
        jack: Option<&super::super::PartPortNames>,
        file: &str,
    ) -> Result<(u32, Option<super::super::OpenedPorts>), String> {
        let holder = unpack_part_state(file)?;
        self.begin_together("Add a part from its state");
        let result = (|| {
            let (part, opened) = match jack {
                Some(names) => self.add_part_with_ports(name, names).map(|(part, opened)| (part, Some(opened)))?,
                None => (self.add_part(name, input, output)?, None),
            };
            self.commit()?;
            let loaded = self.load_sound_into(part, &holder.path).and_then(|_| if name.is_empty() { Ok(()) } else { self.set_part_name(part, name) });
            match loaded {
                Ok(()) => Ok((part, opened)),
                Err(error) => {
                    self.remove_part(part)?;
                    self.commit()?; // its ports go with it
                    Err(error)
                }
            }
        })();
        self.end_together();
        result
    }

    /// performance.state: the open Performance written as `snapshot_performance` writes it, packed and in base64. What is
    /// open stays as it was: its unsaved mark, last.json and the asset roots.
    pub fn performance_state(&mut self) -> Result<String, String> {
        Ok(encode(&self.performance_pack()?))
    }

    /// The open Performance packed, as `performance_state` gives it before its base64.
    fn performance_pack(&mut self) -> Result<Vec<u8>, String> {
        let holder = private_folder()?;
        let folder = holder.path.join("performance");
        let at = folder.to_str().ok_or_else(|| format!("{} is not a UTF-8 path", folder.display()))?;
        self.snapshot_performance(at)?;
        pack(&folder) // the holder and the snapshot in it go here
    }

    /// performance.state's `file`: the pack itself (no base64) written into `file`, a new file, for a state too large for
    /// a message of the control socket (a request line is at most 64 KiB, a reply's queue 1 MiB). Its size.
    pub fn write_performance_state(&mut self, file: &str) -> Result<u64, String> {
        let bytes = self.performance_pack()?;
        write_new_file(file, &bytes)
    }

    /// performance.load's `stateFile`: a file `write_performance_state` wrote, opened as `load_performance_state` opens a
    /// text. At most `MAX_STATE_BYTES`, read no further.
    pub fn load_performance_state_file(&mut self, file: &str, fresh: bool) -> Result<(), String> {
        match read_state_file(file) {
            Ok(bytes) => self.load_performance_pack(&bytes, fresh),
            Err(e) => {
                self.refused_load(&e);
                Err(e)
            }
        }
    }

    /// performance.load's `state`: the Performance in a text `performance_state` gave, opened as `load_performance` opens a
    /// folder (`fresh` as there), from a new private folder the text is unpacked into. That folder is neither remembered
    /// (last.json) nor the open Performance's root (performance.reload has nothing to read); it is kept while what opened
    /// from it is open, and goes when another Performance opens. A text that is refused, or a load that fails, leaves the
    /// playing Performance as it was, and is counted and told as a folder's refused load is.
    pub fn load_performance_state(&mut self, state: &str, fresh: bool) -> Result<(), String> {
        match decode(state) {
            Ok(bytes) => self.load_performance_pack(&bytes, fresh),
            Err(e) => {
                self.refused_load(&e);
                Err(e)
            }
        }
    }

    /// A pack, as `load_performance_state` opens its text decoded.
    fn load_performance_pack(&mut self, bytes: &[u8], fresh: bool) -> Result<(), String> {
        let unpacked = (|| -> Result<TemporaryDirectory, String> {
            let files = unpack(bytes)?;
            let holder = private_folder()?;
            write_files(&files, &holder.path)?;
            Ok(holder)
        })();
        let holder = match unpacked {
            Ok(holder) => holder,
            Err(e) => {
                self.refused_load(&e);
                return Err(e);
            }
        };
        let Some(at) = holder.path.to_str().map(str::to_owned) else {
            let e = format!("{} is not a UTF-8 path", holder.path.display());
            self.refused_load(&e);
            return Err(e);
        };
        self.performance.from_state = Some(holder);
        let loaded = self.load_performance(&at, fresh);
        // Opened, the folder is the Performance's now (state_folder); one whose load failed goes here.
        self.performance.from_state = None;
        loaded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips_and_is_strict() -> Result<(), String> {
        for (bytes, text) in [(&b""[..], ""), (b"f", "Zg=="), (b"fo", "Zm8="), (b"foo", "Zm9v"), (b"foob", "Zm9vYg=="), (b"\xff\xfe\x00", "//4A")] {
            assert_eq!(encode(bytes), text);
            assert_eq!(decode(text)?, bytes, "{text}");
        }
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(decode(&encode(&all))?, all);
        for bad in ["Zg=", "Zg", "Z===", "Zh==", "Zm9=", "Zg==Zg==", "Zm9v\n", "Zm-v", "=Zm9", "Zm=v", "é123"] {
            assert!(decode(bad).is_err(), "{bad}");
        }
        Ok(())
    }

    fn with(paths: &[&[u8]]) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend(VERSION.to_le_bytes());
        out.extend((paths.len() as u32).to_le_bytes());
        for path in paths {
            out.extend((path.len() as u32).to_le_bytes());
            out.extend(*path);
            out.extend(1u32.to_le_bytes());
            out.push(b'x');
        }
        out
    }

    #[test]
    fn a_pack_is_refused_unless_whole_and_inside() {
        assert!(unpack(&with(&[b"performance.json", b"nodes/node-1/state"])).is_ok());
        for bad in [&b"../x"[..], b"/x", b"a//x", b"a/./x", b"a/..", b"a/", b"", b"a\\..\\x", b"C:x", b"a\0x", b"\xff"] {
            assert!(unpack(&with(&[bad])).is_err(), "{}", String::from_utf8_lossy(bad));
        }
        assert!(unpack(&with(&[b"a", b"a"])).is_err(), "a file twice");
        assert!(unpack(&with(&[b"a", b"a/b"])).is_err(), "a file that is a folder too");
        assert!(unpack(&with(&[b"a/b/c", b"a.txt", b"a/b"])).is_err(), "a file that is a folder too, not beside it in order");
        assert!(unpack(&with(&[b"a", b"ab", b"b/a"])).is_ok(), "names that share a start");
        let whole = with(&[b"performance.json"]);
        for n in 0..whole.len() {
            assert!(unpack(whole.get(..n).unwrap_or_default()).is_err(), "cut at {n}");
        }
        assert!(unpack(&[whole.as_slice(), b"x"].concat()).is_err(), "bytes after its end");
        let mut wrong = whole.clone();
        wrong.get_mut(..4).unwrap_or_default().copy_from_slice(b"OSPS");
        assert!(unpack(&wrong).err().unwrap_or_default().contains("no state header"));
        let mut version = whole.clone();
        version.get_mut(4..8).unwrap_or_default().copy_from_slice(&2u32.to_le_bytes());
        assert!(unpack(&version).err().unwrap_or_default().contains("version 2"));
        let mut many = MAGIC.to_vec();
        many.extend(VERSION.to_le_bytes());
        many.extend((MAX_STATE_FILES + 1).to_le_bytes());
        assert!(unpack(&many).err().unwrap_or_default().contains("too many files"));
        let mut huge = whole;
        huge.get_mut(12..16).unwrap_or_default().copy_from_slice(&u32::MAX.to_le_bytes()); // the path's length
        assert!(unpack(&huge).err().unwrap_or_default().contains("ends early"));
    }

    #[test]
    fn a_folder_packs_and_unpacks_as_it_was() -> Result<(), String> {
        let from = private_folder()?;
        std::fs::create_dir_all(from.path.join("nodes/node-1")).map_err(|e| e.to_string())?;
        std::fs::write(from.path.join("performance.json"), "{}").map_err(|e| e.to_string())?;
        std::fs::write(from.path.join("nodes/node-1/state"), [0u8, 1, 2]).map_err(|e| e.to_string())?;
        let packed = pack(&from.path)?;
        let files = unpack(&packed)?;
        assert_eq!(files, vec![("nodes/node-1/state", &[0u8, 1, 2][..]), ("performance.json", &b"{}"[..])]);
        let to = private_folder()?;
        write_files(&files, &to.path)?;
        assert_eq!(std::fs::read(to.path.join("nodes/node-1/state")).map_err(|e| e.to_string())?, [0, 1, 2]);
        assert!(write_files(&[("../escaped", b"x")], &to.path).is_err() && !to.path.join("../escaped").exists(), "write_files checks too");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc/passwd", from.path.join("link")).map_err(|e| e.to_string())?;
            assert!(pack(&from.path).is_err(), "a link is not packed");
        }
        Ok(())
    }
}
