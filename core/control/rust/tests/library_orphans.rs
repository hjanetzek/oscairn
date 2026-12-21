// SPDX-License-Identifier: AGPL-3.0-or-later
//! Format 4 library parts keep exactly the item types they declare alive.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use oscairn_control::files::item_types::built_in;
use oscairn_control::files::library::Library;
use oscairn_package::sha256;
use std::path::{Path, PathBuf};

const OWNER: &str = "org.example.organ";
const TYPE_ID: &str = "org.example.organ.voicing";
const OTHER_TYPE_ID: &str = "org.example.organ.registration";
const TYPE: &str = r#"{"format":"oscairn.type","version":1,"id":"org.example.organ.voicing","name":"Voicing","plural":"Voicings","recognize":{"folder":".ovoicing","document":"voicing.json","format":"org.example.organ.voicing"},"storage":"managed","folder":"Voicings","identity":"id"}"#;
const OTHER_TYPE: &str = r#"{"format":"oscairn.type","version":1,"id":"org.example.organ.registration","name":"Registration","plural":"Registrations","recognize":{"folder":".oregistration","document":"registration.json","format":"org.example.organ.registration"},"storage":"managed","folder":"Registrations","identity":"id"}"#;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("oscairn-format4-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    home
}

// Each tuple is archive filename, installed type ID, and the real manifest bytes. The installed
// filename is the type ID, while the files key keeps the archive's different filename.
fn seed(home: &Path, library: &str, declarations: &[(&str, &str, &str)], items: &str) {
    let mut files = Vec::new();
    for (archive, type_id, manifest) in declarations {
        write(&home.join("Types").join(OWNER).join(format!("{type_id}.json")), manifest);
        files.push(format!("\"Types/{OWNER}/{archive}\":\"{}\"", sha256(manifest.as_bytes())));
    }
    write(
        &home.join("Libraries").join(library).join("library.json"),
        &format!(r#"{{"id":"{library}","name":"Example","files":{{{}}},"items":{items}}}"#, files.join(",")),
    );
}

fn registered(library: &Library, id: &str) -> bool {
    library.types.iter().any(|t| t.id == id && t.owner == OWNER)
}

fn owns(library: &Library, id: &str) -> bool {
    library.types.iter().find(|t| t.id == id).is_some_and(|t| library.installed_owns(t))
}

#[test]
fn format4_init_library_keeps_owner_type_until_removed() {
    let home = home("init");
    let manifest = home.join("Types/org.example.organ/org.example.organ.voicing.json");
    seed(&home, "org.example.organ.init", &[("voicing.json", TYPE_ID, TYPE)], "[]");
    let mut library = Library::new(&home, built_in(), "").unwrap();
    library.forget_orphans();
    assert!(manifest.exists(), "the init library's type manifest was deleted on open");
    assert!(registered(&library, TYPE_ID) && owns(&library, TYPE_ID), "the init declaration did not register and unlock its type");

    std::fs::remove_dir_all(home.join("Libraries/org.example.organ.init")).unwrap();
    library.rescan();
    library.forget_orphans();
    assert!(!manifest.exists(), "the orphan manifest remains after the init library was removed");
    assert!(!registered(&library, TYPE_ID), "the orphan type remains registered after the init library was removed");
    drop(library);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn format4_parts_track_distinct_declared_types() {
    let home = home("parts");
    let voicing = home.join("Types/org.example.organ/org.example.organ.voicing.json");
    let registration = home.join("Types/org.example.organ/org.example.organ.registration.json");
    seed(&home, "org.example.organ.init", &[("voicing.json", TYPE_ID, TYPE)], "[]");
    seed(&home, "org.example.organ.examples", &[("registration.json", OTHER_TYPE_ID, OTHER_TYPE)], "[]");
    let mut library = Library::new(&home, built_in(), "").unwrap();
    assert!(registered(&library, TYPE_ID) && registered(&library, OTHER_TYPE_ID), "both parts' types were not registered");
    assert!(owns(&library, TYPE_ID) && owns(&library, OTHER_TYPE_ID), "a declared type is read-only");

    std::fs::remove_dir_all(home.join("Libraries/org.example.organ.examples")).unwrap();
    library.rescan();
    library.forget_orphans();
    assert!(voicing.exists() && registered(&library, TYPE_ID) && owns(&library, TYPE_ID), "removing one part damaged the other part's type");
    assert!(!registration.exists() && !registered(&library, OTHER_TYPE_ID), "the init part kept another part's type alive");

    std::fs::remove_dir_all(home.join("Libraries/org.example.organ.init")).unwrap();
    library.rescan();
    library.forget_orphans();
    assert!(!voicing.exists() && !registered(&library, TYPE_ID), "the last declaring part's orphan type remains");
    drop(library);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn damaged_items_and_hostile_files_have_identical_acceptance() {
    let home = home("hostile");
    let manifest = home.join("Types/org.example.organ/org.example.organ.voicing.json");
    seed(&home, "org.example.organ.init", &[("voicing.json", TYPE_ID, TYPE)], r#"[{"kind":1}]"#);
    let library = Library::new(&home, built_in(), "").unwrap();
    assert!(manifest.exists() && registered(&library, TYPE_ID) && owns(&library, TYPE_ID), "a damaged items entry rejected the whole library");
    drop(library);

    std::fs::remove_dir_all(home.join("Libraries")).unwrap();
    let digest = sha256(TYPE.as_bytes());
    let mut entries = Vec::new();
    for n in 0..256 {
        entries.push(format!("\"Types/{OWNER}/bad{n}.json\":\"hash\""));
    }
    entries.push(format!("\"/Types/{OWNER}/voicing.json\":\"{digest}\""));
    entries.push(format!("\"Types/{OWNER}/nested/voicing.json\":\"{digest}\""));
    entries.push(format!("\"Types/org.example.organ-extra/voicing.json\":\"{digest}\""));
    entries.push(format!("\"Types/{OWNER}/voicing.json\":\"hash\""));
    write(
        &home.join("Libraries/org.example.organ.examples/library.json"),
        &format!(r#"{{"id":"org.example.organ.examples","name":"Example","files":{{{}}},"items":[]}}"#, entries.join(",")),
    );
    write(&manifest, TYPE);
    let library = Library::new(&home, built_in(), "").unwrap();
    assert!(!manifest.exists() && !registered(&library, TYPE_ID), "hostile files metadata kept an orphan alive");
    drop(library);

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn non_dot_prefix_does_not_own_type() {
    let home = home("prefix");
    let manifest = home.join("Types/org.example.organ/org.example.organ.voicing.json");
    seed(&home, "org.example.organ-extra", &[("voicing.json", TYPE_ID, TYPE)], "[]");
    let library = Library::new(&home, built_in(), "").unwrap();
    assert!(!manifest.exists() && !registered(&library, TYPE_ID), "org.example.organ-extra kept the owner type alive");
    drop(library);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn declaration_controls_item_read_only() {
    let home = home("readonly");
    seed(&home, "org.example.organ.init", &[("voicing.json", TYPE_ID, TYPE)], "[]");
    write(
        &home.join("Voicings/One.ovoicing/voicing.json"),
        r#"{"format":"org.example.organ.voicing","version":1,"info":{"id":"one","name":"One","description":"","tags":[],"color":"","revision":"r","parent":"","hash":"","origin":null}}"#,
    );
    let mut library = Library::new(&home, built_in(), "").unwrap();
    assert!(library.items().iter().any(|i| i.id == "one" && !i.read_only), "the declaring part's item is read-only");
    std::fs::remove_dir_all(home.join("Libraries/org.example.organ.init")).unwrap();
    library.rescan();
    assert!(library.items().iter().any(|i| i.id == "one" && i.read_only), "the orphan item is editable");
    assert!(registered(&library, TYPE_ID), "an item incorrectly allowed the orphan type to be forgotten");
    std::fs::remove_dir_all(home.join("Voicings/One.ovoicing")).unwrap();
    library.rescan();
    library.forget_orphans();
    assert!(!registered(&library, TYPE_ID), "the type remains after its last item and declaring part are gone");
    drop(library);
    let _ = std::fs::remove_dir_all(&home);
}
