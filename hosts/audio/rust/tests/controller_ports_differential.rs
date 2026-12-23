// SPDX-License-Identifier: AGPL-3.0-or-later
//! Differential tests for `ControllerPorts.cpp`: the same profile files and command script go
//! through the C++ class and the Rust class, and every listed/applied port and surface is compared.

use oscairn_audio_host::controller_ports::{read_profile, ControllerPorts, MidiPort};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::LazyLock;

#[path = "../../../../core/test-support/recorded.rs"]
mod recorded;
/// What the C++ answered; it is built and asked only with OSCAIRN_ORACLE set.
static CPP: recorded::Recorded = recorded::Recorded::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/recorded/controller_ports.txt"));

static ORACLE: LazyLock<PathBuf> = LazyLock::new(|| {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| manifest.join("target"), PathBuf::from);
    let shim = target.join("controller-ports-profile-shim");
    std::fs::create_dir_all(&shim).expect("the oracle shim directory");
    // The oracle receives every profile as a file. An empty built-in table keeps the C++ and
    // Rust profile sets identical without duplicating the shipped JSON in the test.
    std::fs::write(shim.join("ProfileData.h"), "#pragma once\n#include <string_view>\nnamespace ProfileData { struct Profile { const char* name; std::string_view json; }; inline constexpr Profile all[] = {}; }\n").unwrap();
    let out = target.join("controller-ports-oracle");
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "c++".into());
    let mut build = Command::new(cxx);
    build.args(["-std=c++20", "-O0", "-ffunction-sections", "-fdata-sections"]);
    for include in [
        "../",
        "../../../core/control/include",
        "../../../core/control/third_party",
        "../../../core/engine/include",
        "../../../core/plugin-host/include",
        "../../../core/hardware/include",
        "../../../core/clap-ext/include",
        "../../../core/clap-host/third_party/clap/include",
    ] {
        build.arg("-I").arg(manifest.join(include));
    }
    build.arg("-I").arg(&shim);
    build.arg(manifest.join("../../common/Profile.cpp"));
    build.arg(manifest.join("../ControllerPorts.cpp"));
    build.arg(manifest.join("../controller_ports_oracle.cpp"));
    if cfg!(target_os = "macos") {
        build.arg("-Wl,-dead_strip");
    } else {
        build.arg("-Wl,--gc-sections");
    }
    let built = build.arg("-o").arg(&out).output().expect("runs the C++ compiler");
    assert!(built.status.success(), "the oracle does not build:\n{}{}", String::from_utf8_lossy(&built.stdout), String::from_utf8_lossy(&built.stderr));
    out
});

static NEXT: AtomicU64 = AtomicU64::new(0);
struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("oscairn-rust-controller-ports-differential-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        for folder in ["cpp-data", "cpp-config", "rust-data", "rust-config"] {
            std::fs::create_dir_all(path.join(folder)).unwrap();
        }
        Self(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone)]
enum Choice {
    Automatic,
    None,
    Ids(Vec<String>),
}
#[derive(Clone)]
enum Op {
    Set(Vec<String>),
    List,
    Applied,
    Surfaces,
    Outputs(Vec<String>),
    Choose(String, Choice),
    Ignore(String, bool),
    Changes,
}
fn hex(text: &str) -> String {
    let mut out = String::new();
    for byte in text.as_bytes() {
        write!(out, "{byte:02x}").unwrap();
    }
    if out.is_empty() {
        "-".into()
    } else {
        out
    }
}
fn names(values: &[String]) -> String {
    values.iter().map(|value| hex(value)).collect::<Vec<_>>().join(" ")
}
fn encode(op: &Op) -> String {
    match op {
        Op::Set(inputs) => format!("set {}", names(inputs)),
        Op::List => "list".into(),
        Op::Applied => "applied".into(),
        Op::Surfaces => "surfaces".into(),
        Op::Outputs(outputs) => format!("outputs {}", names(outputs)),
        Op::Choose(input, Choice::Automatic) => format!("choose {} auto", hex(input)),
        Op::Choose(input, Choice::None) => format!("choose {} none", hex(input)),
        Op::Choose(input, Choice::Ids(ids)) => format!("choose {} {}", hex(input), ids.iter().map(|id| hex(id)).collect::<Vec<_>>().join(",")),
        Op::Ignore(input, ignored) => format!("ignore {} {}", hex(input), u8::from(*ignored)),
        Op::Changes => "changes".into(),
    }
}
fn script(ops: &[Op]) -> String {
    let mut out = String::new();
    for op in ops {
        writeln!(out, "{}", encode(op)).unwrap();
    }
    out.push_str("exit\n");
    out
}

fn format_list(ports: &[MidiPort]) -> String {
    let mut out = String::new();
    for port in ports {
        write!(out, "L {} {}", hex(&port.name), port.profiles.len()).unwrap();
        for profile in &port.profiles {
            write!(out, " {}:{}", hex(&profile.id), hex(&profile.name)).unwrap();
        }
        write!(out, " {} C", u8::from(port.automatic)).unwrap();
        for id in &port.chosen {
            write!(out, " {}", hex(id)).unwrap();
        }
        out.push_str(" P");
        for id in &port.playing {
            write!(out, " {}", hex(id)).unwrap();
        }
        writeln!(out, " {} {}", hex(&port.use_), u8::from(port.ignored)).unwrap();
    }
    out
}

fn joined<T, F>(values: &[T], mut format: F) -> String
where
    F: FnMut(&T) -> String,
{
    if values.is_empty() {
        return "-".into();
    }
    values.iter().map(&mut format).collect::<Vec<_>>().join(",")
}
fn bits(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}
fn format_group(group: &oscairn_audio_host::controller_ports::ControlGroup) -> String {
    let mut out = format!("Q {} {} {} ", group.role as u8, hex(&group.kind), group.count);
    out.push_str(&joined(&group.rows, |row| format!("{}:{}", hex(&row.name), row.bank as u8)));
    out.push('|');
    out.push_str(&joined(&group.modes, |mode| hex(mode)));
    out.push('|');
    write!(out, "{}{}{}{}{}|", u8::from(group.scenes), u8::from(group.paged), u8::from(group.switches), u8::from(group.panic), u8::from(group.jump)).unwrap();
    out.push_str(&joined(&group.functions, |function| hex(function)));
    out.push('|');
    out.push_str(&joined(&group.follows, |follow| hex(follow)));
    out.push('|');
    out.push_str(&joined(&group.rest, |rest| bits(*rest)));
    out.push('|');
    write!(out, "{} {} {} ", hex(&group.midi.device), group.midi.port, group.midi.channel).unwrap();
    out.push_str(&joined(&group.midi.channels, |channel| channel.to_string()));
    write!(out, " {} ", group.midi.message as u8).unwrap();
    out.push_str(&joined(&group.midi.numbers, |number| number.to_string()));
    out.push(' ');
    out.push_str(&joined(&group.midi.encodings, |encoding| (*encoding as u8).to_string()));
    out.push(' ');
    out.push_str(&joined(&group.midi.steps, |steps| format!("{}:{}", steps[0], steps[1])));
    writeln!(out, " {}{}", u8::from(group.midi.latch), u8::from(group.midi.feedback)).unwrap();
    out
}
fn format_applied(ports: &ControllerPorts) -> String {
    let applied = ports.applied();
    let mut out = String::new();
    for port in applied.ports {
        writeln!(out, "P {} {} {}", hex(&port.input), hex(&port.device), port.port).unwrap();
    }
    for name in applied.ignored {
        writeln!(out, "I {}", hex(&name)).unwrap();
    }
    for group in &applied.groups {
        out.push_str(&format_group(group));
    }
    writeln!(out, "G {}", applied.groups.len()).unwrap();
    out
}
fn rust_script(root: &TempDir, files: &[PathBuf], ops: &[Op]) -> String {
    let mut profiles = files.iter().map(|file| read_profile(&file.to_string_lossy()).unwrap()).collect::<Vec<_>>();
    profiles.sort_by(|a, b| a.id.cmp(&b.id));
    let ports = ControllerPorts::from_profiles(profiles, &root.path().join("rust-data"), &root.path().join("rust-config")).unwrap();
    let mut out = String::new();
    for op in ops {
        match op {
            Op::Set(inputs) => ports.set_inputs(inputs.clone()),
            Op::List => out.push_str(&format_list(&ports.list())),
            Op::Applied => out.push_str(&format_applied(&ports)),
            Op::Surfaces => {
                for surface in ports.surfaces() {
                    writeln!(out, "S {} {} {} {}", surface.input, hex(&surface.device), surface.port, u8::from(surface.display)).unwrap();
                }
            }
            Op::Outputs(outputs) => {
                for output in ports.outputs(outputs) {
                    writeln!(out, "O {} {} {}", output.output, hex(&output.device), output.port).unwrap();
                }
            }
            Op::Choose(input, choice) => {
                let choice = match choice {
                    Choice::Automatic => None,
                    Choice::None => Some(Vec::new()),
                    Choice::Ids(ids) => Some(ids.clone()),
                };
                match ports.choose(input, choice) {
                    Ok(list) => out.push_str(&format_list(&list)),
                    Err(error) => writeln!(out, "E {}", hex(&error.to_string())).unwrap(),
                }
            }
            Op::Ignore(input, ignored) => match ports.ignore(input, *ignored) {
                Ok(list) => out.push_str(&format_list(&list)),
                Err(error) => writeln!(out, "E {}", hex(&error.to_string())).unwrap(),
            },
            Op::Changes => writeln!(out, "C {}", ports.changes()).unwrap(),
        }
    }
    out
}
fn cpp_script(root: &TempDir, files: &[PathBuf], ops: &[Op]) -> String {
    let profiles = files.iter().map(|file| std::fs::read_to_string(file).unwrap());
    CPP.text(profiles.chain([script(ops)]).collect::<Vec<_>>().join("\n"), || ask_cpp(root, files, ops))
}
fn ask_cpp(root: &TempDir, files: &[PathBuf], ops: &[Op]) -> String {
    let output = Command::new(&*ORACLE)
        .args(files)
        .env("OSCAIRN_DATA_HOME", root.path().join("cpp-data"))
        .env("OSCAIRN_CONFIG_HOME", root.path().join("cpp-config"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("runs the oracle");
    let mut child = output;
    child.stdin.take().unwrap().write_all(script(ops).as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "the oracle fails: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}
fn check(root: &TempDir, files: &[PathBuf], ops: &[Op]) {
    let cpp = cpp_script(root, files, ops);
    let rust = rust_script(root, files, ops);
    assert_eq!(rust, cpp, "script:\n{}", script(ops));
}

#[test]
fn reference_controller_flow_matches_cpp() {
    let root = TempDir::new();
    let stock = root.path().join("stock.json");
    let custom = root.path().join("custom.json");
    let source = include_str!("../../../common/profiles/smk37-elite.json");
    std::fs::write(&stock, source).unwrap();
    std::fs::write(
        &custom,
        source
            .replace("\"smk37-elite\"", "\"smk37-elite-custom\"")
            .replace("(stock firmware)", "(custom firmware)")
            .replace("\"ignore\": true", "\"ignore\": false"),
    )
    .unwrap();
    let files = vec![stock, custom];
    let inputs = vec!["IAC Bus 1".into(), "SMK-37 Elite -Private".into(), "SMK-37 Elite -Master".into(), "SMK-37 Elite -MCP".into()];
    let ops = vec![
        Op::Set(inputs.clone()),
        Op::List,
        Op::Applied,
        Op::Surfaces,
        Op::Outputs(inputs.clone()),
        Op::Changes,
        Op::Choose("SMK-37 Elite -Master".into(), Choice::None),
        Op::Applied,
        Op::Choose("SMK-37 Elite -Master".into(), Choice::Ids(vec!["smk37-elite".into(), "smk37-elite-custom".into()])),
        Op::Applied,
        Op::Choose("SMK-37 Elite -Master".into(), Choice::Automatic),
        Op::Choose("Left keyboard".into(), Choice::Ids(vec!["smk37-elite-custom".into()])),
        Op::Set([inputs.clone(), vec!["Left keyboard".into()]].concat()),
        Op::List,
        Op::Applied,
        Op::Ignore("IAC Bus 1".into(), true),
        Op::Ignore("SMK-37 Elite -MCP".into(), true),
        Op::Ignore("SMK-37 Elite -MCP".into(), false),
        Op::Changes,
    ];
    check(&root, &files, &ops);
}

#[test]
fn empty_case_and_repeated_name_edges_match_cpp() {
    let root = TempDir::new();
    let file = root.path().join("modx.json");
    std::fs::write(&file, include_str!("../../../common/profiles/modx-m-usb.json")).unwrap();
    let files = vec![file];
    let ops = vec![
        Op::Set(Vec::new()),
        Op::List,
        Op::Applied,
        Op::Outputs(Vec::new()),
        Op::Set(vec!["MODX M one".into(), "modx m two".into(), "MODX M three".into(), "unknown".into()]),
        Op::List,
        Op::Applied,
        Op::Surfaces,
        Op::Outputs(vec!["MODX M".into(), "modx m".into(), "unknown".into()]),
        Op::Choose("unknown".into(), Choice::Ids(vec!["modx-m-usb".into()])),
        Op::List,
    ];
    check(&root, &files, &ops);
}
