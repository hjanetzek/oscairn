// SPDX-License-Identifier: AGPL-3.0-or-later
//! Format 4 library parts keep the item types owned by their package alive.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use oscairn_control::files::item_types::built_in;
use oscairn_control::files::library::Library;
use std::path::Path;

const TYPE_ID: &str = "org.example.organ.voicing";
const TYPE: &str = r#"{"format":"oscairn.type","version":1,"id":"org.example.organ.voicing","name":"Voicing","plural":"Voicings","recognize":{"folder":".ovoicing","document":"voicing.json","format":"org.example.organ.voicing"},"storage":"managed","folder":"Voicings","identity":"id"}"#;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn seed(home: &Path, library: &str, declares: bool) {
    let files = if declares {
        r#","files":{"Types/org.example.organ/org.example.organ.voicing.json":"hash"}"#
    } else {
        ""
    };
    write(
        &home.join("Libraries").join(library).join("library.json"),
        &format!(r#"{{"id":"{library}","name":"Example"{files}}}"#),
    );
    write(&home.join("Types/org.example.organ/org.example.organ.voicing.json"), TYPE);
}

fn registered(library: &Library) -> bool {
    library.types.iter().any(|t| t.id == TYPE_ID && t.owner == "org.example.organ")
}

#[test]
fn format4_init_library_keeps_owner_type_until_removed() {
    let home = std::env::temp_dir().join(format!("oscairn-format4-orphans-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let manifest = home.join("Types/org.example.organ/org.example.organ.voicing.json");

    seed(&home, "org.example.organ.init", false);
    let mut library = Library::new(&home, built_in(), "").unwrap();
    library.forget_orphans();
    assert!(manifest.exists(), "the init library's type manifest was deleted on open");
    assert!(registered(&library), "the init library's type was unregistered on open");

    std::fs::remove_dir_all(home.join("Libraries/org.example.organ.init")).unwrap();
    library.rescan();
    library.forget_orphans();
    assert!(!manifest.exists(), "the orphan manifest remains after the init library was removed");
    assert!(!registered(&library), "the orphan type remains registered after the init library was removed");
    drop(library);

    seed(&home, "org.example.organ.examples", true);
    let mut part = Library::new(&home, built_in(), "").unwrap();
    part.forget_orphans();
    assert!(manifest.exists(), "a non-init part's Types/ metadata did not keep the owner manifest");
    assert!(registered(&part), "a non-init part's Types/ metadata did not keep the owner type registered");
    drop(part);
    std::fs::remove_dir_all(home.join("Libraries/org.example.organ.examples")).unwrap();
    let mut part = Library::new(&home, built_in(), "").unwrap();
    part.forget_orphans();
    assert!(!manifest.exists(), "the non-init part's orphan manifest remains");
    assert!(!registered(&part), "the non-init part's orphan type remains registered");
    drop(part);

    // A prefix without a dot is a different package, not a library part of org.example.organ.
    seed(&home, "org.example.organ-extra", false);
    let prefix = Library::new(&home, built_in(), "").unwrap();
    assert!(!manifest.exists(), "org.example.organ-extra kept org.example.organ's manifest alive");
    assert!(!registered(&prefix), "org.example.organ-extra kept org.example.organ's type registered");

    drop(prefix);
    let _ = std::fs::remove_dir_all(&home);
}
