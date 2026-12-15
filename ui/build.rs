// SPDX-License-Identifier: AGPL-3.0-or-later
//! The screens (slint/), and the built-in profiles and themes, built in as text: the
//! UI reads the same files the engine does, not copies of them.

use std::fmt::Write;
use std::path::Path;

fn main() {
    // The `widgets` feature (RFC 0051 step 1, #621): the shell's slot for a runtime widget is Slint's ComponentContainer,
    // which 1.18.1 has only among its experimental elements; without the feature the slot is an empty element of the same names.
    let widgets = std::env::var_os("CARGO_FEATURE_WIDGETS").is_some();
    if widgets {
        std::env::set_var("SLINT_ENABLE_EXPERIMENTAL_FEATURES", "1");
    }
    let slot = std::path::PathBuf::from(if widgets { "slint/widgets/on" } else { "slint/widgets/off" });
    let config = slint_build::CompilerConfiguration::new().with_library_paths([("oscairn-widgets".to_string(), slot)].into());
    slint_build::compile_with_config("slint/shell.slint", config).expect("Slint build failed");
    // The release and the commit, which the Settings app's About page says (CMake gives them; a plain cargo build has neither).
    println!("cargo:rerun-if-env-changed=OSCAIRN_RELEASE");
    println!("cargo:rerun-if-env-changed=OSCAIRN_SOURCE_COMMIT");
    let mut code = String::new();
    // Each built-in by its id: a profile's file name, a theme's folder name.
    for (name, dir, file) in [("PROFILES", "../hosts/common/profiles", ""), ("THEMES", "../hosts/common/themes", "theme.json")] {
        println!("cargo:rerun-if-changed={dir}");
        let mut found: Vec<(String, String)> = std::fs::read_dir(dir)
            .expect("the built-in profiles and themes")
            .filter_map(|e| {
                let path = e.ok()?.path();
                let id = path.file_stem()?.to_str()?.to_string();
                let path = if file.is_empty() { path } else { path.join(file) };
                let path = std::fs::canonicalize(path).ok().filter(|p| p.extension().is_some_and(|x| x == "json"))?;
                Some((id, path.display().to_string()))
            })
            .collect();
        found.sort();
        writeln!(code, "pub const {name}: &[(&str, &str)] = &[").unwrap();
        for (id, path) in found {
            println!("cargo:rerun-if-changed={path}");
            writeln!(code, "    ({id:?}, include_str!({path:?})),").unwrap();
        }
        writeln!(code, "];").unwrap();
    }
    // The theme a device shows when neither the user nor its profile chose one.
    let default = std::fs::read_to_string("../hosts/common/themes/default").expect("themes/default");
    writeln!(code, "pub const DEFAULT_THEME: &str = {:?};", default.trim()).unwrap();
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("built_in.rs"), code).unwrap();
}
