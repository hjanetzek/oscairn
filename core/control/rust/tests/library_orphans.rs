// SPDX-License-Identifier: AGPL-3.0-or-later
//! Format 4 dotted library parts keep their package's item types alive.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use oscairn_control::files::item_types::built_in;
use oscairn_control::files::library::Library;
use std::path::{Path, PathBuf};

const OWNER: &str = "org.example.organ";
const TYPE_ID: &str = "org.example.organ.voicing";
const OTHER_TYPE_ID: &str = "org.example.organ.registration";
const TYPE: &str = r#"{"format":"oscairn.type","version":1,"id":"org.example.organ.voicing","name":"Voicing","plural":"Voicings","recognize":{"folder":".ovoicing","document":"voicing.json","format":"org.example.organ.voicing"},"storage":"managed","folder":"Items/org.example.organ.voicing","identity":"id"}"#;
const OTHER_TYPE: &str = r#"{"format":"oscairn.type","version":1,"id":"org.example.organ.registration","name":"Registration","plural":"Registrations","recognize":{"folder":".oregistration","document":"registration.json","format":"org.example.organ.registration"},"storage":"managed","folder":"Items/org.example.organ.registration","identity":"id"}"#;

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

// A real Format 4 required init part can have only id and name; no files map is required.
fn seed(home: &Path, library: &str, type_id: &str, manifest: &str) {
    write(
        &home.join("Libraries").join(library).join("library.json"),
        &format!(r#"{{"id":"{library}","name":"Example"}}"#),
    );
    write(&home.join("Types").join(OWNER).join(format!("{type_id}.json")), manifest);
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
    seed(&home, "org.example.organ.init", TYPE_ID, TYPE);
    let mut library = Library::new(&home, built_in(), "").unwrap();
    library.forget_orphans();
    assert!(manifest.exists(), "the minimal init library's type manifest was deleted on open");
    assert!(registered(&library, TYPE_ID) && owns(&library, TYPE_ID), "the minimal init library did not own its type");

    std::fs::remove_dir_all(home.join("Libraries/org.example.organ.init")).unwrap();
    library.rescan();
    library.forget_orphans();
    assert!(!manifest.exists(), "the orphan manifest remains after the init library was removed");
    assert!(!registered(&library, TYPE_ID), "the orphan type remains registered after the init library was removed");
    drop(library);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn format4_parts_share_owner_until_last_part_removed() {
    let home = home("parts");
    let voicing = home.join("Types/org.example.organ/org.example.organ.voicing.json");
    let registration = home.join("Types/org.example.organ/org.example.organ.registration.json");
    seed(&home, "org.example.organ.init", TYPE_ID, TYPE);
    seed(&home, "org.example.organ.examples", OTHER_TYPE_ID, OTHER_TYPE);
    let mut library = Library::new(&home, built_in(), "").unwrap();
    assert!(registered(&library, TYPE_ID) && registered(&library, OTHER_TYPE_ID), "both types were not registered");
    assert!(owns(&library, TYPE_ID) && owns(&library, OTHER_TYPE_ID), "a dotted part did not unlock its owner's types");

    std::fs::remove_dir_all(home.join("Libraries/org.example.organ.examples")).unwrap();
    library.rescan();
    library.forget_orphans();
    assert!(voicing.exists() && registration.exists(), "one dotted part damaged another part's type");
    assert!(registered(&library, TYPE_ID) && registered(&library, OTHER_TYPE_ID), "the remaining init part did not keep the owner alive");

    std::fs::remove_dir_all(home.join("Libraries/org.example.organ.init")).unwrap();
    library.rescan();
    library.forget_orphans();
    assert!(!voicing.exists() && !registration.exists(), "an orphan manifest remains after the last part was removed");
    assert!(!registered(&library, TYPE_ID) && !registered(&library, OTHER_TYPE_ID), "orphan types remain registered");
    drop(library);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn non_init_part_needs_a_safe_type_declaration() {
    let home = home("declaration");
    let manifest = home.join("Types/org.example.organ/org.example.organ.voicing.json");
    write(&manifest, TYPE);
    let digest = oscairn_package::sha256(TYPE.as_bytes());
    let files = format!(r#"{{"Types/org.example.organ/voicing.json":"{digest}"}}"#);
    write(
        &home.join("Libraries/org.example.organ.examples/library.json"),
        &format!(r#"{{"id":"org.example.organ.examples","name":"Examples","files":{files}}}"#),
    );
    let mut library = Library::new(&home, built_in(), "").unwrap();
    assert!(manifest.exists() && registered(&library, TYPE_ID) && owns(&library, TYPE_ID), "a safe declaration did not retain the type");
    std::fs::remove_dir_all(home.join("Libraries/org.example.organ.examples")).unwrap();
    library.rescan();
    library.forget_orphans();
    assert!(!manifest.exists() && !registered(&library, TYPE_ID), "the declared part's removal left an orphan");
    drop(library);

    write(&manifest, TYPE);
    write(
        &home.join("Libraries/org.example.organ.hammond/library.json"),
        r#"{"id":"org.example.organ.hammond","name":"Models","files":{"Items/org.example.organ.voicing/One.ovoicing/voicing.json":"hash"}}"#,
    );
    let library = Library::new(&home, built_in(), "").unwrap();
    assert!(!manifest.exists() && !registered(&library, TYPE_ID), "a same-prefix dependent package without a Types declaration kept the type");
    drop(library);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn declarations_are_per_type() {
    let home = home("per-type");
    let manifest = home.join("Types/org.example.organ/org.example.organ.voicing.json");
    let other = home.join("Types/org.example.organ/org.example.organ.registration.json");
    write(&manifest, TYPE);
    write(&other, OTHER_TYPE);
    let digest = oscairn_package::sha256(TYPE.as_bytes());
    let files = format!(r#"{{"Types/{OWNER}/voicing.json":"{digest}"}}"#);
    write(
        &home.join("Libraries/org.example.organ.examples/library.json"),
        &format!(r#"{{"id":"org.example.organ.examples","name":"Examples","files":{files}}}"#),
    );
    let library = Library::new(&home, built_in(), "").unwrap();
    assert!(registered(&library, TYPE_ID) && owns(&library, TYPE_ID), "the declared type was not retained");
    assert!(!registered(&library, OTHER_TYPE_ID) && !other.exists(), "one declaration kept another type alive");
    drop(library);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn non_dot_prefix_does_not_own_type() {
    let home = home("prefix");
    let manifest = home.join("Types/org.example.organ/org.example.organ.voicing.json");
    seed(&home, "org.example.organ-extra", TYPE_ID, TYPE);
    let library = Library::new(&home, built_in(), "").unwrap();
    assert!(!manifest.exists() && !registered(&library, TYPE_ID), "org.example.organ-extra kept the owner type alive");
    drop(library);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn hostile_metadata_duplicate_and_oversized_files_do_not_keep_an_orphan() {
    let home = home("hostile");
    let manifest = home.join("Types/org.example.organ/org.example.organ.voicing.json");
    write(&manifest, TYPE);
    write(&home.join("Types/org.example.organ/duplicate.json"), TYPE);
    write(&home.join("Types/org.example.organ/oversized.json"), &"x".repeat(64 * 1024 + 1));
    let digest = oscairn_package::sha256(TYPE.as_bytes());
    let wrong = "0".repeat(64);
    let files = format!(
        r#"{{"Types/{OWNER}/voicing.json":"{wrong}","Types/{OWNER}/../escape.json":"{digest}","Types/{OWNER}/.voicing.json":"{digest}","Types/{OWNER}/foo\\bar.json":"{digest}","Types/{OWNER}/C:.json":"{digest}"}}"#
    );
    write(
        &home.join("Libraries/org.example.organ.examples/library.json"),
        &format!(r#"{{"id":"org.example.organ.examples","name":"Example","files":{files}}}"#),
    );
    let library = Library::new(&home, built_in(), "").unwrap();
    assert!(!manifest.exists() && !registered(&library, TYPE_ID), "hostile metadata or a duplicate kept an orphan alive");
    drop(library);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn oversized_type_manifest_is_not_accepted() {
    let home = home("oversized");
    write(
        &home.join("Libraries/org.example.organ.init/library.json"),
        r#"{"id":"org.example.organ.init","name":"Example"}"#,
    );
    let manifest = home.join("Types/org.example.organ/org.example.organ.voicing.json");
    write(&manifest, &format!("{TYPE}{}", " ".repeat(64 * 1024)));
    let library = Library::new(&home, built_in(), "").unwrap();
    assert!(!registered(&library, TYPE_ID), "an oversized manifest was accepted");
    drop(library);
    let _ = std::fs::remove_dir_all(&home);
}

#[cfg(unix)]
#[test]
fn type_manifest_symlink_is_not_accepted() {
    let home = home("symlink");
    let manifest = home.join("Types/org.example.organ/org.example.organ.voicing.json");
    let external = home.join("external.json");
    write(&external, TYPE);
    std::fs::create_dir_all(manifest.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&external, &manifest).unwrap();
    seed(&home, "org.example.organ.init", TYPE_ID, TYPE);
    std::fs::remove_file(&manifest).unwrap();
    std::os::unix::fs::symlink(&external, &manifest).unwrap();
    let library = Library::new(&home, built_in(), "").unwrap();
    assert!(!registered(&library, TYPE_ID), "a symlink supplied an external type manifest");
    drop(library);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn item_read_only_follows_the_same_owner_rule() {
    let home = home("readonly");
    seed(&home, "org.example.organ.init", TYPE_ID, TYPE);
    write(
        &home.join("Items/org.example.organ.voicing/One.ovoicing/voicing.json"),
        r#"{"format":"org.example.organ.voicing","version":1,"info":{"id":"one","name":"One","description":"","tags":[],"color":"","revision":"r","parent":"","hash":"","origin":null}}"#,
    );
    let mut library = Library::new(&home, built_in(), "").unwrap();
    assert!(library.items().iter().any(|i| i.id == "one" && !i.read_only), "the init part's item is read-only");
    std::fs::remove_dir_all(home.join("Libraries/org.example.organ.init")).unwrap();
    library.rescan();
    assert!(library.items().iter().any(|i| i.id == "one" && i.read_only), "the orphan item is editable");
    assert!(registered(&library, TYPE_ID), "an item incorrectly allowed the orphan type to be forgotten");
    std::fs::remove_dir_all(home.join("Items/org.example.organ.voicing/One.ovoicing")).unwrap();
    library.rescan();
    library.forget_orphans();
    assert!(!registered(&library, TYPE_ID), "the type remains after its last item and part are gone");
    drop(library);
    let _ = std::fs::remove_dir_all(&home);
}

#[cfg(unix)]
#[test]
fn linked_library_owner_and_types_folders_are_not_followed() {
    let cases: [(&str, &str); 3] = [
        ("Libraries/org.example.organ.init", "a linked library folder kept the type"),
        ("Types/org.example.organ", "a linked owner folder supplied a type manifest"),
        ("Types", "a linked Types folder supplied a type manifest"),
    ];
    for (index, (link, what)) in cases.into_iter().enumerate() {
        let home = home(&format!("linked-{index}"));
        seed(&home, "org.example.organ.init", TYPE_ID, TYPE);
        let link = home.join(link);
        let target = home.join("external").join(link.file_name().unwrap());
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::rename(&link, &target).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let library = Library::new(&home, built_in(), "").unwrap();
        assert!(!owns(&library, TYPE_ID), "{what}");
        drop(library);
        let _ = std::fs::remove_dir_all(&home);
    }
}

#[test]
fn a_type_id_past_the_package_id_limit_is_declared() {
    let home = home("long-type");
    // Item type IDs go to 128 bytes; package IDs stop at 64.
    let long_id = format!("{OWNER}.{}", "v".repeat(70));
    let manifest_text = TYPE.replace(TYPE_ID, &long_id);
    let manifest = home.join("Types").join(OWNER).join(format!("{long_id}.json"));
    write(&manifest, &manifest_text);
    let digest = oscairn_package::sha256(manifest_text.as_bytes());
    write(
        &home.join("Libraries/org.example.organ.examples/library.json"),
        &format!(r#"{{"id":"org.example.organ.examples","name":"Examples","files":{{"Types/{OWNER}/voicing.json":"{digest}"}}}}"#),
    );
    let library = Library::new(&home, built_in(), "").unwrap();
    assert!(manifest.exists() && registered(&library, &long_id) && owns(&library, &long_id), "a declared type ID longer than 64 bytes was not retained");
    drop(library);
    let _ = std::fs::remove_dir_all(&home);
}
