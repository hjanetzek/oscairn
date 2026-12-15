// SPDX-License-Identifier: AGPL-3.0-or-later
//! Layout folders per plugin id (#699): a bundle of several plugins gives each its own `Layouts/<id>/`, the plain
//! `Layouts/` is the fallback, and an id that is not a safe path component never names a folder.
#![allow(clippy::unwrap_used)]

use oscairn_layout::{folder, folder_name_ok, widget_file};
use std::fs;

#[test]
fn each_plugin_of_a_bundle_reads_its_own_folder_and_the_rest_the_plain_one() {
    let root = std::env::temp_dir().join(format!("oscairn-layout-folders-{}", std::process::id()));
    let build = root.join("effects.clap");
    fs::create_dir_all(build.join("Layouts/org.example.reverb")).unwrap();
    fs::create_dir_all(build.join("Layouts/org.example.delay")).unwrap();
    // A folder a hostile id would reach by `..`: never read.
    fs::create_dir_all(build.join("evil")).unwrap();
    assert_eq!(folder(&build, "org.example.reverb"), build.join("Layouts/org.example.reverb"));
    assert_eq!(folder(&build, "org.example.delay"), build.join("Layouts/org.example.delay"));
    assert_eq!(folder(&build, "org.example.rotary"), build.join("Layouts"), "no folder of its own: the plain one");
    assert_eq!(folder(&build, "../evil"), build.join("Layouts"), "a separator never names a folder");
    // `widgets` is the plain layouts' widget folder, never a plugin's own.
    fs::create_dir_all(build.join("Layouts/widgets")).unwrap();
    assert_eq!(folder(&build, "widgets"), build.join("Layouts"), "a plugin called widgets reads the plain layouts");
    // A build file: the folder beside it.
    fs::write(root.join("single.so"), b"").unwrap();
    assert_eq!(folder(&root.join("single.so"), "org.example.single"), root.join("Layouts"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn an_id_names_a_folder_only_as_one_safe_path_component() {
    for good in ["org.oscairn.reverb", "a", "x-y_z.9", &"a".repeat(128)] {
        assert!(folder_name_ok(good), "{good}");
    }
    for bad in ["widgets", "", ".", "..", "...", "a/b", "..\\b", "/abs", "a:b", "a b", "é", "a\0b", &"a".repeat(129)] {
        assert!(!folder_name_ok(bad), "{bad:?}");
    }
}

#[test]
fn a_widget_source_stays_in_its_own_layout_folders_widgets() {
    let own = std::path::Path::new("/b/Layouts/org.example.reverb");
    assert_eq!(widget_file(own, "widgets/vowel.slint"), Some(own.join("widgets/vowel.slint")));
    assert_eq!(widget_file(own, "widgets/images/a.png"), Some(own.join("widgets/images/a.png")));
    for bad in ["vowel.slint", "widgets", "widgets/", "widgets//a", "widgets/../../org.example.delay/widgets/a.slint", "widgets/./a", "/widgets/a", "../org.example.delay/widgets/a.slint", "org.example.delay/widgets/a.slint", "widgets\\..\\a", "widgets/c:a"] {
        assert_eq!(widget_file(own, bad), None, "{bad:?}");
    }
}
