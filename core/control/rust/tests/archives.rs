// SPDX-License-Identifier: AGPL-3.0-or-later
//! Performances and Sounds leaving a device as .olib files and arriving on others, ported from
//! core/control/tests/archives.cpp (control-archives) with a real plugin: installed as the user's own and as a locked
//! library, chosen items, another device's archive, the plugin store, signatures and claims, library updates, asset
//! libraries, and two libraries sharing an ID. Not here: version 3 archives, which the Rust does not install, built-in
//! keys stood in for (no setter), budgets that do not fit (`unfit`), and oscairn-sign's own checks; those stay with
//! the C++ test. Exports of models (RFC 0052) are in library_export.rs.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use oscairn_control::files::library::{LibraryItem, LibraryQuery};
use oscairn_control::json::quote;
use oscairn_control::session::{ChainPlace, ExportSigning, InstallError, Installed, InstalledPlugin, PartInput, TrustedKey};
use oscairn_control::Session;
use oscairn_package::manifest::Kind;
use oscairn_package::read::PartState;
use oscairn_package::rules::{platform, plugin_folder_name};
use oscairn_package::signing::{build_message, key_id, Key};
use oscairn_package::write::{bundle_digest, manifest_json, write};
use oscairn_package::{sha256, Container, Manifest, Selection};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

const SYNTH: &str = "org.kick.test.synth";

/// The data folder is the process's: one test at a time.
static HOME: Mutex<()> = Mutex::new(());

/// A temporary folder holding every device's data folder, and the fixture plugin; none without the fixture.
struct Bench {
    root: PathBuf,
    fixture: PathBuf,
    _one: MutexGuard<'static, ()>,
}
impl Drop for Bench {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn bench(name: &str) -> Option<Bench> {
    let Some(fixture) = std::env::var_os("OSCAIRN_TEST_MEMORY").filter(|p| !p.is_empty()) else {
        eprintln!("OSCAIRN_TEST_MEMORY not set: skipped");
        return None;
    };
    let one = HOME.lock().unwrap_or_else(PoisonError::into_inner);
    let root = std::env::temp_dir().join(format!("oscairn-archives-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    Some(Bench { root: root.canonicalize().unwrap(), fixture: fixture.into(), _one: one })
}

impl Bench {
    fn at(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
    fn file(&self, name: &str) -> String {
        self.at(name).to_str().unwrap().to_owned()
    }
    /// A Session of the device whose data folder is `name`.
    fn device(&self, name: &str) -> Session {
        fs::create_dir_all(self.at(name)).unwrap();
        std::env::set_var("OSCAIRN_DATA_HOME", self.at(name));
        Session::new(48000.0, 64).unwrap()
    }
    /// A copy of the fixture at `to`, with `more` at its end.
    fn build(&self, to: &str, more: &str) -> PathBuf {
        let bytes = [fs::read(&self.fixture).unwrap(), more.into()].concat();
        put(&self.at(to), bytes);
        self.at(to)
    }
    /// Device "a": a part saved as a Sound that uses a sample, saved as the Performance Set, and exported as Set.olib with
    /// this device's build of the synth and another platform's. The Sound's and the Performance's IDs, the sample's path.
    fn packed(&self) -> (String, String, String) {
        let mut a = self.device("a");
        let part = synth_part(&mut a, "Bass", &self.fixture);
        let sound = a.save_part_as_sound(part, "Bass", false).unwrap().id;
        put(&self.at("bass.wav"), wav(1));
        let sample = a.import_asset(&self.file("bass.wav")).unwrap();
        use_asset(&mut a, &[(&sample.library, &sample.path, &sample.sha256)]);
        let performance = a.save_performance_to_library("Set", false).unwrap();
        let version = self.version(&mut a);
        let build = self.build("other/Synth.clap", "\n"); // a package holds one copy of identical files
        a.add_plugin_build("clap", SYNTH, &version, &other(), build.to_str().unwrap()).unwrap();
        assert_eq!(a.export_performance(&self.file("Set.olib"), false, &ExportSigning::default()).unwrap(), Vec::<String>::new(), "nothing left out");
        (sound, performance, sample.path)
    }
    /// The fixture's version, as an export of it says.
    fn version(&self, s: &mut Session) -> String {
        let probe = self.file("version-probe.olib");
        let _ = fs::remove_file(&probe);
        s.export_performance(&probe, false, &ExportSigning::default()).unwrap();
        manifest(Path::new(&probe)).plugins[0].version.clone()
    }
}

/// A platform that is not this device's.
fn other() -> String {
    if platform() == "linux-arm64" { "macos-arm64" } else { "linux-arm64" }.into()
}

fn put(path: &Path, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// 480 samples of 16-bit mono sound at 48 kHz, each `level`.
fn wav(level: u16) -> Vec<u8> {
    let u32s = |v: u32| v.to_le_bytes();
    let head = [&b"RIFF"[..], &u32s(36 + 960), b"WAVEfmt ", &u32s(16), &[1, 0, 1, 0], &u32s(48000), &u32s(96000), &[2, 0, 16, 0], b"data", &u32s(960)].concat();
    [head, level.to_le_bytes().repeat(480)].concat()
}

fn synth_part(s: &mut Session, name: &str, build: &Path) -> u32 {
    let node = s.add("synth", build.to_str().unwrap(), SYNTH).unwrap();
    let part = s.add_part(name, PartInput::default(), None).unwrap();
    s.insert_into_part(part, 0, node, ChainPlace::default()).unwrap();
    s.commit().unwrap();
    part
}

/// The library's items of a kind.
fn items(s: &mut Session, kind: &str) -> Vec<LibraryItem> {
    let all = s.library_query(&LibraryQuery { kind: kind.into(), ..LibraryQuery::default() }).unwrap();
    all.items.into_iter().map(|i| i.item).collect()
}

/// The fixture uses no samples: the library's one Sound is given these files, as a sampler's Sound lists them.
fn use_asset(s: &mut Session, files: &[(&str, &str, &str)]) {
    let document = Path::new(&items(s, "sound")[0].path).join("sound.json");
    let text = fs::read_to_string(&document).unwrap();
    assert!(text.contains(r#""assets":[]"#), "the Sound's plugin lists its samples");
    let list: Vec<_> = files.iter().map(|(l, p, h)| format!(r#"{{"library":{},"path":{},"sha256":"{h}"}}"#, quote(l), quote(p))).collect();
    fs::write(document, text.replacen(r#""assets":[]"#, &format!(r#""assets":[{}]"#, list.join(",")), 1)).unwrap();
    s.library_rescan().unwrap();
}

fn install(s: &mut Session, file: &str, as_library: bool, yes: bool) -> Installed {
    s.install_archive(file, as_library, &[], yes, None).unwrap()
}

/// Why an install without a yes is refused.
fn refusal(s: &mut Session, file: &str, as_library: bool) -> String {
    match s.install_archive(file, as_library, &[], false, None).unwrap_err() {
        InstallError::CodeRefused(r) => r.message,
        InstallError::Invalid(why) | InstallError::Failed(why) => why,
    }
}

fn manifest(file: &Path) -> Manifest {
    Manifest::parse(Container::open(file).unwrap().manifest()).unwrap()
}

/// Each build in an archive: platform, digest.
fn builds(file: &Path) -> Vec<(String, String)> {
    manifest(file).parts.iter().flat_map(|p| p.builds.iter().map(|b| (p.platform.clone(), b.sha256.clone()))).collect()
}

/// `from` unpacked as a package folder, without the blobs `leave` takes.
fn as_folder(from: &Path, to: &Path, leave: &dyn Fn(&str) -> bool) {
    let c = Container::open(from).unwrap();
    put(&to.join("library.json"), c.manifest());
    if let Some(signature) = c.signature() {
        put(&to.join("library.sig"), signature);
    }
    for (hash, size) in c.zip_blobs().into_iter().filter(|b| !leave(&b.0)) {
        put(&to.join("blobs").join(&hash[..2]).join(&hash), c.blob_bytes(&hash, size).unwrap());
    }
}

/// The blobs of an archive's build part for a platform: its listing and what that names.
fn build_blobs(file: &Path, platform: &str) -> Vec<String> {
    let c = Container::open(file).unwrap();
    let m = manifest(file);
    let part = m.parts.iter().find(|p| p.kind == Kind::Build && p.platform == platform).unwrap();
    let listing = String::from_utf8(c.blob_bytes(&part.listing, part.listing_size).unwrap()).unwrap();
    let mut out: Vec<_> = c.zip_blobs().into_iter().map(|b| b.0).filter(|h| listing.contains(h.as_str())).collect();
    out.push(part.listing.clone());
    out
}

#[test]
fn an_export_installs_as_the_users_own() {
    let Some(t) = bench("own") else { return };
    let (sound, performance, sample) = t.packed();
    let archive = t.file("Set.olib");
    let mut found = builds(&t.at("Set.olib"));
    found.sort();
    let mut expected = vec![(platform(), bundle_digest(&t.fixture).unwrap()), (other(), bundle_digest(&t.at("other/Synth.clap")).unwrap())];
    expected.sort();
    assert_eq!(found, expected, "the plugin goes with it, this device's build and the other platform's");

    let mut a = t.device("a");
    assert!(a.export_library_item(&performance, &archive, false, &ExportSigning::default()).is_err(), "an export never overwrites a file");
    a.export_library_item(&performance, &t.file("Saved.olib"), false, &ExportSigning::default()).unwrap();
    let saved = a.archive_contents(&t.file("Saved.olib")).unwrap();
    assert_eq!((saved.kind.as_str(), saved.id.as_str()), ("performance", performance.as_str()));
    assert_eq!(saved.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), [performance.as_str(), &sound], "with its part's Sound");

    // Its plugin builds are unsigned (RFC 0006): listed first, refused without a yes, leaving nothing.
    let mut b = t.device("b");
    let contents = b.archive_contents(&archive).unwrap();
    assert!(contents.code.len() == 2 && contents.code.iter().all(|c| c.status == "unsigned" && c.kind == "plugin") && contents.signer.status == "unsigned");
    let why = refusal(&mut b, &archive, false);
    assert!(why.contains("unknown source") && why.contains(&format!("({}) unsigned", platform())), "it lists the build: {why}");
    assert!(items(&mut b, "sound").is_empty() && !t.at("b/Plugins").exists(), "a refused install leaves nothing");
    let first = install(&mut b, &archive, false, true);
    assert_eq!((first.added, first.skipped, first.notes.len(), first.code.len()), (2, 0, 0, 2));

    let (sounds, performances) = (items(&mut b, "sound"), items(&mut b, "performance"));
    assert_eq!((sounds.len(), performances.len()), (1, 1));
    assert!(sounds[0].id != sound && performances[0].id != performance && sounds[0].library.is_empty(), "under new IDs, as the user's own");
    assert_eq!((&sounds[0].origin.item, &sounds[0].origin.hash), (&sound, &sounds[0].hash), "it records where it came from, and its hash as imported");
    let document = fs::read_to_string(Path::new(&performances[0].path).join("performance.json")).unwrap();
    let name = t.fixture.file_name().unwrap().to_str().unwrap();
    assert!(document.contains(&format!(r#""pathHint":"{name}""#)) && !document.contains(t.fixture.to_str().unwrap()), "a build's name, not where it was");

    // The store lists the plugin with both platforms' builds and what uses it; both go again with a re-export.
    let listed = b.installed_plugins().unwrap();
    assert!(listed.len() == 1 && listed[0].id == SYNTH && listed[0].platforms.len() == 2 && listed[0].used_by.len() == 2 && !listed[0].open, "{listed:?}");
    assert!(b.export_library_item(&sounds[0].id, &t.file("Again.olib"), false, &ExportSigning::default()).unwrap().is_empty());
    assert_eq!(builds(&t.at("Again.olib")).len(), 2, "a re-export carries every platform's build");

    b.load_performance_from_library(&performances[0].id, false).unwrap();
    assert!(b.parts().len() == 1 && b.parts()[0].from.sound == sounds[0].id, "the Performance's part points at the Sound's copy");
    assert!(t.at("b/assets/user").join(&sample).is_file(), "the sample came with it");

    let again = install(&mut b, &archive, false, false);
    assert_eq!((again.added, again.skipped, items(&mut b, "sound").len()), (0, 2, 1), "installing again adds nothing, and asks nothing");
    b.delete_library_item(&sounds[0].id).unwrap();
    let back = install(&mut b, &archive, false, false);
    assert_eq!((back.added, back.skipped), (1, 1), "a deleted copy comes again, the unchanged one is skipped");
}

#[test]
fn an_export_installs_as_a_locked_library() {
    let Some(t) = bench("locked") else { return };
    let (sound, performance, sample) = t.packed();
    let archive = t.file("Set.olib");
    let mut b = t.device("b");
    install(&mut b, &archive, false, true);
    assert_eq!(install(&mut b, &archive, true, false).added, 2);
    // A manifest past the old 4 MiB limit still reads (a converted library's does): padded with JSON whitespace.
    let folder = fs::read_dir(t.at("b/Libraries")).unwrap().next().unwrap().unwrap().path();
    let text = fs::read_to_string(folder.join("library.json")).unwrap();
    let end = text.rfind('}').unwrap();
    fs::write(folder.join("library.json"), format!("{}{}{}", &text[..end], " ".repeat((4 << 20) + 1), &text[end..])).unwrap();
    b.library_rescan().unwrap();
    let libraries = b.libraries().unwrap();
    assert!(libraries.len() == 1 && libraries[0].items == 2, "{libraries:?}");
    let library = libraries[0].id.clone();
    assert!(items(&mut b, "sound").iter().any(|i| i.id == sound && i.library == library), "its items keep their IDs, locked");
    assert_eq!(b.library_query(&LibraryQuery { source: library.clone(), ..LibraryQuery::default() }).unwrap().total, 2);

    b.load_performance_from_library(&performance, false).unwrap();
    assert_ne!(b.save_performance_to_library("", false).unwrap(), performance, "saving a locked Performance makes a new one");
    let part = b.parts()[0].id;
    assert_ne!(b.save_part_as_sound(part, "", false).unwrap().id, sound, "and saving a part from a locked Sound a new Sound");
    b.delete_library_item(&sound).unwrap();
    let restored = install(&mut b, &archive, true, false);
    assert_eq!((restored.added, restored.skipped), (1, 1), "installing again restores only what was deleted");

    let edit = oscairn_control::session::PerformanceInfo { name: "Mine".into(), tags: vec!["bass".into()], ..Default::default() };
    assert!(b.library_edit(&sound, &edit).is_err(), "a locked item's info is not edited");
    let own = b.library_copy(&sound).unwrap();
    let copy = |b: &mut Session| items(b, "sound").into_iter().find(|i| i.id == own).unwrap();
    let copied = copy(&mut b);
    assert!(copied.library.is_empty() && copied.name == "Bass", "the user's own, under its name");
    assert_eq!((&copied.origin.library, &copied.origin.item, &copied.origin.hash), (&library, &sound, &copied.hash), "it records where it came from");
    b.library_edit(&own, &edit).unwrap();
    assert_eq!(copy(&mut b).name, "Mine");
    b.delete_library_item(&own).unwrap();
    b.uninstall_library(&library).unwrap();
    assert!(b.libraries().unwrap().is_empty());
    assert_eq!((items(&mut b, "performance").len(), items(&mut b, "sound").len()), (2, 2), "its items go, the user's stay");
    assert!(t.at("b/assets/user").join(&sample).is_file(), "and so does the sample");
}

#[test]
fn chosen_items_only() {
    let Some(t) = bench("chosen") else { return };
    let (sound, _, _) = t.packed();
    t.device("a").export_library_item(&sound, &t.file("Bass.olib"), false, &ExportSigning::default()).unwrap();
    let mut c = t.device("c");
    assert!(c.install_archive(&t.file("Set.olib"), false, &["nothing".into()], true, None).is_err(), "an item the archive does not have is refused");
    let one = c.install_archive(&t.file("Set.olib"), false, &[sound], true, None).unwrap();
    assert_eq!((one.added, items(&mut c, "performance").len(), items(&mut c, "sound").len()), (1, 0, 1));
    let alone = install(&mut c, &t.file("Bass.olib"), false, false);
    assert_eq!((alone.added, alone.skipped, items(&mut c, "sound").len()), (0, 1, 1), "the same Sound from another archive is not added twice");
}

#[test]
fn an_archive_made_for_another_device() {
    let Some(t) = bench("elsewhere") else { return };
    t.packed();
    let archive = t.at("Set.olib");
    // This platform's build part left out, as a repository exports a package for another device: refused (RFC 0050).
    let mine = build_blobs(&archive, &platform());
    as_folder(&archive, &t.at("Elsewhere.olib"), &|h| mine.iter().any(|m| m == h));
    let mut c = t.device("c");
    let why = refusal(&mut c, &t.file("Elsewhere.olib"), false);
    assert!(why.contains(&format!("no {} build", platform())) && why.contains("another device"), "{why}");
    // The other platform's left out: its items install, with this device's build alone.
    let theirs = build_blobs(&archive, &other());
    as_folder(&archive, &t.at("Here.olib"), &|h| theirs.iter().any(|m| m == h));
    assert_eq!(install(&mut c, &t.file("Here.olib"), false, true).added, 2);
    assert_eq!(c.installed_plugins().unwrap()[0].platforms, [platform()]);
}

#[test]
fn what_an_install_cut_short_left_is_cleared() {
    let Some(t) = bench("stale") else { return };
    let home = t.at("o");
    let mut child = std::process::Command::new("true").spawn().unwrap();
    child.wait().unwrap();
    let (gone, alive) = (child.id(), std::process::id());
    let stale = [".install-1".to_owned(), ".export-1".into(), format!(".install-{gone}-7"), format!(".export-{gone}-7")];
    let kept = [".install-2".to_owned(), ".other-1".into(), format!(".install-{alive}-7")];
    for name in stale.iter().chain(&kept) {
        put(&home.join(name).join("Sounds/big.bin"), "x");
    }
    for name in [".install-1", ".export-1", ".other-1"] {
        fs::File::open(home.join(name)).unwrap().set_modified(SystemTime::now() - Duration::from_secs(25 * 3600)).unwrap();
    }
    put(&t.at("outside/keep.bin"), "x");
    let link = home.join(format!(".install-{gone}-8"));
    std::os::unix::fs::symlink(t.at("outside"), &link).unwrap();
    let mut o = t.device("o");
    assert!(items(&mut o, "sound").is_empty());
    assert!(stale.iter().all(|n| !home.join(n).exists()), "one whose process is gone, or over a day old in the older form, goes");
    assert!(kept.iter().all(|n| home.join(n).is_dir()), "a newer one, a running process's and any other hidden folder stay");
    assert!(link.is_symlink() && t.at("outside/keep.bin").exists(), "a link of that name is not followed");
    fs::create_dir_all(home.join(&stale[2])).unwrap();
    assert!(o.install_archive(&t.file("missing.olib"), false, &[], false, None).is_err());
    assert!(!home.join(&stale[2]).exists(), "and before an install");
}

#[test]
fn the_index_is_used_while_a_file_is_unchanged() {
    let Some(t) = bench("index") else { return };
    let mut e = t.device("e");
    e.save_performance_to_library("Indexed", false).unwrap();
    e.library_rescan().unwrap();
    drop(e);
    let index = rusqlite::Connection::open(t.at("e/library/index.sqlite")).unwrap();
    assert_eq!(index.execute("UPDATE items SET name='From the index' WHERE name='Indexed'", []).unwrap(), 1);
    drop(index);
    assert_eq!(items(&mut t.device("e"), "performance")[0].name, "From the index");
}

#[test]
fn a_plugin_rebuilt_in_place_is_exported_as_rebuilt() {
    let Some(t) = bench("rebuilt") else { return };
    let build = t.build("f/Synth.clap", "");
    let mut f = t.device("f");
    f.add("synth", build.to_str().unwrap(), SYNTH).unwrap();
    f.commit().unwrap();
    assert!(f.export_performance(&t.file("Before.olib"), false, &ExportSigning::default()).unwrap().is_empty());
    assert_eq!(builds(&t.at("Before.olib"))[0].1, bundle_digest(&build).unwrap());
    // Rebuilt as a linker does: written beside it and moved over it.
    let next = t.build("f/Synth.clap.new", "rebuilt");
    fs::rename(next, &build).unwrap();
    fs::File::open(&build).unwrap().set_modified(SystemTime::now() + Duration::from_secs(60)).unwrap();
    assert!(f.export_performance(&t.file("After.olib"), false, &ExportSigning::default()).unwrap().is_empty());
    assert_eq!(builds(&t.at("After.olib"))[0].1, bundle_digest(&build).unwrap());
    assert_ne!(builds(&t.at("After.olib")), builds(&t.at("Before.olib")));
}

#[test]
fn a_performance_plays_the_stores_build() {
    let Some(t) = bench("store") else { return };
    t.packed();
    let archive = t.file("Set.olib");
    let mut d = t.device("d");
    install(&mut d, &archive, false, true);
    let performance = items(&mut d, "performance")[0].id.clone();
    d.load_performance_from_library(&performance, false).unwrap();
    assert!(d.session_status().failures.is_empty(), "the plugin opens from the store: {:?}", d.session_status().failures);
    assert!(install(&mut d, &archive, false, false).notes.is_empty(), "the same build is not installed twice");
    let p = d.installed_plugins().unwrap().remove(0);
    assert!(p.open, "the store says the open Performance plays it");
    assert!(d.remove_plugin(&p.format, &p.id, &p.version, "").is_err() && !d.installed_plugins().unwrap().is_empty(), "so it is not removed");
    d.remove_plugin(&p.format, &p.id, &p.version, &other()).unwrap();
    assert_eq!(d.installed_plugins().unwrap()[0].platforms, [platform()], "one platform's build removed alone");
    fs::create_dir_all(t.at("d/Victim")).unwrap();
    assert!(d.remove_plugin(&p.format, &p.id, &p.version, &format!("{}/../../../../Victim", platform())).is_err());
    assert!(t.at("d/Victim").is_dir(), "a platform that climbs out of the store is refused, removing nothing");

    let node = d.parts()[0].chain[0];
    d.remove(node, false).unwrap();
    d.commit().unwrap();
    d.remove_plugin(&p.format, &p.id, &p.version, "").unwrap();
    assert!(d.installed_plugins().unwrap().is_empty(), "removed once nothing open plays it");
    let cut = t.at("d/Plugins/clap/.synth@1.removing");
    fs::create_dir_all(cut.join("bundle")).unwrap();
    assert!(d.installed_plugins().unwrap().is_empty() && !cut.exists(), "a removal cut short is cleared away");
    d.load_performance_from_library(&performance, false).unwrap();
    assert_eq!(d.session_status().failures.len(), 1, "what used it opens with a stand-in");
    install(&mut d, &archive, false, true);
    d.load_performance_from_library(&performance, false).unwrap();
    assert!(d.session_status().failures.is_empty(), "and plays again once it is installed again");
}

#[test]
fn a_broken_build_in_the_store_can_be_removed() {
    let Some(t) = bench("broken") else { return };
    t.packed();
    let mut g = t.device("g");
    install(&mut g, &t.file("Set.olib"), false, true);
    let folder = fs::read_dir(t.at("g/Plugins/clap")).unwrap().next().unwrap().unwrap().path().join(platform());
    fs::write(folder.join(t.fixture.file_name().unwrap()), "not a plugin").unwrap();
    let performance = items(&mut g, "performance")[0].id.clone();
    g.load_performance_from_library(&performance, false).unwrap();
    let p = g.installed_plugins().unwrap().remove(0);
    assert!(g.session_status().failures.len() == 1 && !p.open, "a stand-in for it does not play it");
    g.remove_plugin(&p.format, &p.id, &p.version, "").unwrap();
    assert!(g.installed_plugins().unwrap().is_empty());
}
