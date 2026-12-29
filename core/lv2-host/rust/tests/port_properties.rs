// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The port properties a control port's parameter carries beside its range: `pprops:logarithmic` (RFC jack-audio-and-midi,
// draft: the logarithmic hint comes from the plugin hosts). The fixture bundle is OSCAIRN_LV2_TEST_BUNDLE, copied with its
// synth's gain port marked logarithmic; none named: skipped, as other ctests run `cargo test` without it.

use oscairn_lv2_host::clap::{Lv2BufferLimits, ProcessingMode};
use oscairn_lv2_host::load::load_lv2_plugin;
use std::fs;
use std::path::PathBuf;

const GAIN: &str = r#"lv2:symbol "gain"; lv2:name "Gain"; lv2:minimum 0; lv2:maximum 2; lv2:default 0.5]"#;

/// The fixture bundle copied to a folder of its own, its first gain port's line changed by `edit`.
fn bundle(tag: &str, edit: impl Fn(&str) -> String) -> Option<String> {
    let fixture = std::env::var_os("OSCAIRN_LV2_TEST_BUNDLE")?;
    let root = std::env::temp_dir().join(format!("oscairn-lv2-port-properties-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let copy: PathBuf = root.join("test fixture.lv2");
    fs::create_dir_all(&copy).expect("a work directory");
    for file in fs::read_dir(fixture).expect("the fixture bundle") {
        let file = file.expect("a file of the bundle");
        fs::copy(file.path(), copy.join(file.file_name())).expect("copies the bundle");
    }
    let ttl = copy.join("fixture.ttl");
    let text = fs::read_to_string(&ttl).expect("the fixture's description");
    assert!(text.contains(GAIN), "the fixture's gain port as this test knows it");
    fs::write(&ttl, text.replacen(GAIN, &edit(GAIN), 1)).expect("written");
    Some(copy.to_str().expect("a UTF-8 path").to_owned())
}

fn logarithmic(bundle: &str) -> bool {
    let host = load_lv2_plugin(bundle, "urn:oscairn:test:synth", 48000.0, 64, ProcessingMode::Realtime, Lv2BufferLimits::default()).expect("the synth loads");
    host.parameters().iter().find(|p| p.name == "Gain").expect("its gain").logarithmic
}

#[test]
fn a_logarithmic_port_says_so_and_another_does_not() {
    let marked = |line: &str| line.replace(']', "; lv2:portProperty <http://lv2plug.in/ns/ext/port-props#logarithmic>]");
    let Some(marked) = bundle("marked", marked) else { return };
    assert!(logarithmic(&marked), "pprops:logarithmic");
    let Some(plain) = bundle("plain", str::to_owned) else { return };
    assert!(!logarithmic(&plain), "no port property");
    let integer = |line: &str| line.replace(']', "; lv2:portProperty lv2:integer]");
    let Some(other) = bundle("integer", integer) else { return };
    assert!(!logarithmic(&other), "another port property");
}
