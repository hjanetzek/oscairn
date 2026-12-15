// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC 0051 step 1 (#621): a widget compiled at run time by slint-interpreter and drawn inside the shell's own compiled
//! tree, through Slint's experimental ComponentContainer (slint/widgets/on/slot.slint) fed by a ComponentFactory whose
//! instances the interpreter makes with `create_embedded`. And the probe that measured it on the Mac and the FANTOM.
//! A prototype: the widget runtime (contract, caching, limits, focus, fallback) is step 4 (#624).
//!
//! The probe runs when OSCAIRN_WIDGET_PROBE names a set, or a file `widget-probe` in the config folder holds one
//! (a device's start script passes no environment of its own): `all` measures, in order, the memory, the compile
//! times, 32 cached definitions, the draws (bursts the KMS backend's frame statistics report, SLINT_KMS_FRAME_STATS,
//! which the probe turns on) and the repeaters. Every line it writes starts with "widget-probe:".

use crate::{Shell, WidgetProbe};
use slint::{ComponentFactory, ComponentHandle, Model, ModelRc, VecModel};
use slint_interpreter::{Compiler, ComponentDefinition, ComponentInstance, DiagnosticLevel, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// `@oscairn/widget-1.slint`, served from memory: the contract's names with fixed tokens.
const LIBRARY: &str = include_str!("../slint/widgets/widget-1.slint");
const LIBRARY_DIR: &str = "/oscairn-library";
/// The sample widget: RFC 0051's ADSR sketch (a path, four handles, a text).
pub const ADSR: &str = include_str!("../tests/fixtures/widgets/adsr.slint");

/// Runs a future that never waits (the loader below answers at once) to its end.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = future.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Compiles a widget's source. Imports reach only the host's library and, when given, the widget's own folder: the
/// default loader reads any path (RFC 0051, Security).
pub fn compile(source: &str, folder: Option<PathBuf>) -> Result<ComponentDefinition, String> {
    let mut compiler = Compiler::default();
    compiler.set_library_paths(HashMap::from([("oscairn".to_string(), PathBuf::from(LIBRARY_DIR))]));
    compiler.set_file_loader(move |path| {
        let found = if path == Path::new(LIBRARY_DIR).join("widget-1.slint") {
            Ok(LIBRARY.to_string())
        } else {
            match (&folder, path.canonicalize()) {
                (Some(folder), Ok(p)) if p.starts_with(folder) => std::fs::read_to_string(p),
                _ => Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "outside the widget's folder")),
            }
        };
        Box::pin(std::future::ready(Some(found)))
    });
    let result = block_on(compiler.build_from_source(source.to_string(), PathBuf::from("widget.slint")));
    let errors: Vec<String> = result.diagnostics().filter(|d| d.level() == DiagnosticLevel::Error).map(|d| d.to_string()).collect();
    let definition = result.components().next();
    match definition {
        Some(definition) if errors.is_empty() => Ok(definition),
        _ => Err(errors.join("; ")),
    }
}

/// A widget shown in the shell's slot: its bound values, which the host changes, and the instance while it is shown.
pub struct Shown {
    pub values: Rc<VecModel<Value>>,
    #[cfg_attr(not(test), allow(dead_code))] // the tests ask whether the slot made one
    pub instance: Rc<RefCell<Option<ComponentInstance>>>,
}

/// Shows `definition` in the shell's slot at `place` (1 Part Edit's pane, 2 the whole page), with `count` values.
pub fn show(ui: &Shell, definition: ComponentDefinition, place: i32, count: usize) -> Shown {
    let values = Rc::new(VecModel::from(vec![Value::Number(0.5); count]));
    let instance = Rc::new(RefCell::new(None));
    let (model, made) = (values.clone(), instance.clone());
    let factory = ComponentFactory::new(move |ctx| {
        let t = Instant::now();
        let widget = definition.create_embedded(ctx).map_err(|e| eprintln!("widget-probe: no instance: {e}")).ok()?;
        let _ = widget.set_property("values", Value::Model(ModelRc::from(model.clone() as Rc<dyn Model<Data = Value>>)));
        let texts: Vec<Value> = ["12 ms", "340 ms", "-6.0 dB", "1.2 s"].iter().map(|t| Value::String((*t).into())).collect();
        let _ = widget.set_property("texts", Value::Model(ModelRc::new(VecModel::from(texts))));
        let _ = widget.set_property("focused", Value::Number(1.));
        eprintln!("widget-probe: instance ms={:.3}", ms(t.elapsed()));
        *made.borrow_mut() = Some(widget.clone_strong());
        Some(widget)
    });
    let probe = ui.global::<WidgetProbe>();
    probe.set_place(0); // a new factory in a slot that stays would not be asked for an instance
    probe.set_factory(factory);
    probe.set_place(place);
    Shown { values, instance }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.
}

/// The resident size in KiB, from /proc on Linux and proc_pid_rusage on macOS (0 elsewhere): a measurement only.
fn resident_kib() -> u64 {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        return status.lines().find_map(|l| l.strip_prefix("VmRSS:")).and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok()).unwrap_or(0);
    }
    #[cfg(target_os = "macos")]
    {
        let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
        if unsafe { libc::proc_pid_rusage(std::process::id() as i32, libc::RUSAGE_INFO_V2, &mut info as *mut _ as *mut libc::rusage_info_t) } == 0 {
            return info.ri_resident_size / 1024;
        }
    }
    0
}

/// A widget of at least `bytes` of source: rows of a rectangle, a path and a text, each bound to a value.
pub fn stress(bytes: usize) -> String {
    let mut s = String::from("import { OscairnWidget, Theme } from \"@oscairn/widget-1.slint\";\nexport component Stress inherits OscairnWidget {\n    in property <[float]> values;\n");
    let mut i = 0;
    while s.len() < bytes {
        let (x, y) = (i % 16, (i / 16) % 16);
        s += &format!(
            "    Rectangle {{ x: parent.width * {x} / 16; y: parent.height * {y} / 16; width: parent.width / 16; height: parent.height / 16; border-width: 1px; border-color: Theme.muted;\n        \
             Rectangle {{ y: parent.height * (1 - root.values[{v}]); height: parent.height * root.values[{v}]; background: Theme.accent.with-alpha(0.3); }}\n        \
             Path {{ stroke: Theme.accent; stroke-width: 1px; viewbox-width: 100; viewbox-height: 100; MoveTo {{ x: 0; y: 100; }} LineTo {{ x: 50; y: 100 - root.values[{v}] * 100; }} LineTo {{ x: 100; y: 100; }} }}\n        \
             Text {{ text: \"{i}\"; color: Theme.ink; font-size: Theme.small; }}\n    }}\n",
            v = i % 4
        );
        i += 1;
    }
    s + "}\n"
}

/// A widget whose repeater makes `n` rectangles.
pub fn repeater(n: usize) -> String {
    format!(
        "import {{ OscairnWidget, Theme }} from \"@oscairn/widget-1.slint\";\nexport component Many inherits OscairnWidget {{\n    \
         for i in {n}: Rectangle {{ x: mod(i, 100) * parent.width / 100; y: floor(i / 100) * 2px; width: 2px; height: 2px; background: Theme.accent; }}\n}}\n"
    )
}

/// The set asked for: the environment's, else the config folder's `widget-probe` file.
pub fn asked() -> Option<String> {
    std::env::var("OSCAIRN_WIDGET_PROBE")
        .ok()
        .or_else(|| std::fs::read_to_string(crate::settings::config_dir()?.join("widget-probe")).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn timed(source: &str) -> (Result<ComponentDefinition, String>, f64) {
    let t = Instant::now();
    let d = compile(source, None);
    (d, ms(t.elapsed()))
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// The probe's steps, each run after the one before ends, on the UI thread (the compiler's definitions cannot leave it).
pub fn probe(ui: &Shell, set: &str) -> slint::Timer {
    eprintln!("widget-probe: set {set}, resident KiB before any widget={}", resident_kib());
    let ui = ui.as_weak();
    let step = Rc::new(std::cell::Cell::new(0usize));
    let state: Rc<RefCell<(Vec<ComponentDefinition>, Option<Shown>, Instant)>> = Rc::new(RefCell::new((Vec::new(), None, Instant::now())));
    let timer = slint::Timer::default();
    // One step per tick; a draw step keeps ticking until its burst is done.
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(33), move || {
        let Some(ui) = ui.upgrade() else { return };
        let mut s = state.borrow_mut();
        let n = step.get();
        // Steps: 0 wait for the shell to settle; 1 compiles; 2-7 draw bursts (pane, page; sample then stress); 8+ repeaters.
        let draws: [(&str, i32); 4] = [("adsr", 1), ("adsr", 2), ("stress", 1), ("stress", 2)];
        let repeats = [100usize, 1_000, 10_000]; // 2.6 KiB each on the Mac: no more on the unit
        match n {
            0 => {
                if s.2.elapsed() < Duration::from_secs(10) {
                    return;
                }
                eprintln!("widget-probe: resident KiB after the shell settled={}", resident_kib());
            }
            1 => {
                let (first, cold) = timed(ADSR);
                let first = first.unwrap_or_else(|e| panic!("the sample widget: {e}"));
                eprintln!("widget-probe: sample {} bytes compile cold ms={cold:.2}, resident KiB={}", ADSR.len(), resident_kib());
                let warm: Vec<f64> = (0..30).map(|_| timed(ADSR).1).collect();
                eprintln!("widget-probe: sample compile warm ms median={:.2} min={:.2} max={:.2}", median(warm.clone()), warm.iter().cloned().fold(f64::MAX, f64::min), warm.iter().cloned().fold(0., f64::max));
                s.0.push(first);
                // 32 cached: distinct sources, as 32 plugins' widgets would be.
                for i in 1..32 {
                    s.0.push(compile(&ADSR.replace("Adsr inherits", &format!("Adsr{i} inherits")), None).unwrap());
                }
                eprintln!("widget-probe: 32 sample definitions cached, resident KiB={}", resident_kib());
                let big = stress(64 * 1024);
                let (d, cold) = timed(&big);
                let d = d.unwrap_or_else(|e| panic!("the stress widget: {e}"));
                let warm: Vec<f64> = (0..5).map(|_| timed(&big).1).collect();
                eprintln!("widget-probe: stress {} bytes compile first ms={cold:.2} warm median ms={:.2}, resident KiB={}", big.len(), median(warm), resident_kib());
                s.0.push(d);
            }
            2..=9 => {
                // Even steps show a widget and animate it for 5 s; odd steps leave 3 s still, so the frame statistics end a burst.
                let (name, place) = draws[(n - 2) / 2];
                if n % 2 == 0 {
                    if s.1.is_none() {
                        let definition = if name == "adsr" { s.0[0].clone() } else { s.0[32].clone() };
                        eprintln!("widget-probe: draw {name} at {} start", if place == 1 { "pane" } else { "page" });
                        s.1 = Some(show(&ui, definition, place, 4));
                        s.2 = Instant::now();
                    }
                    let t = s.2.elapsed().as_secs_f32();
                    if t < 5. {
                        let shown = s.1.as_ref().unwrap();
                        for i in 0..4 {
                            shown.values.set_row_data(i, Value::Number((0.5 + 0.45 * (t * 2. + i as f32).sin()) as f64));
                        }
                        return;
                    }
                    eprintln!("widget-probe: draw {name} at {} end", if place == 1 { "pane" } else { "page" });
                    s.2 = Instant::now();
                } else {
                    if s.2.elapsed() < Duration::from_secs(3) {
                        return;
                    }
                    s.1 = None;
                    ui.global::<WidgetProbe>().set_place(0);
                }
            }
            _ if n - 10 < repeats.len() * 2 => {
                let r = repeats[(n - 10) / 2];
                if n % 2 == 0 {
                    let before = resident_kib();
                    let (d, c) = timed(&repeater(r));
                    match d {
                        Ok(d) => {
                            eprintln!("widget-probe: repeater {r} compile ms={c:.2}");
                            s.1 = Some(show(&ui, d, 2, 0));
                            s.2 = Instant::now();
                            eprintln!("widget-probe: repeater {r} shown, resident KiB before={before}");
                        }
                        Err(e) => eprintln!("widget-probe: repeater {r} refused: {e}"),
                    }
                } else {
                    if s.2.elapsed() < Duration::from_secs(3) {
                        return;
                    }
                    eprintln!("widget-probe: repeater {r} resident KiB after its frames={}", resident_kib());
                    s.1 = None;
                    ui.global::<WidgetProbe>().set_place(0);
                }
            }
            _ => {
                if n == 10 + repeats.len() * 2 {
                    s.0.clear();
                    eprintln!("widget-probe: done; definitions dropped, resident KiB={}", resident_kib());
                }
                step.set(n + 1);
                return;
            }
        }
        step.set(n + 1);
    });
    timer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Screen;

    /// The embedding works at this Slint version: a widget compiled here is drawn inside the shell's compiled tree.
    /// It fails when a Slint upgrade changes ComponentContainer, ComponentFactory or create_embedded.
    #[test]
    fn a_runtime_widget_draws_in_the_shell() {
        let mut s = Screen::new();
        s.frame();
        let before = s.pixels.clone();
        let shown = show(&s.ui, compile(ADSR, None).unwrap(), 2, 4);
        s.frame();
        assert!(shown.instance.borrow().is_some(), "the slot asked the factory for an instance");
        assert_ne!(before, s.pixels, "the widget drew");
        let drawn = s.pixels.clone();
        shown.values.set_row_data(2, Value::Number(0.9));
        assert!(s.frame().is_some(), "a value the host changes redraws the widget");
        assert_ne!(drawn, s.pixels);
    }

    /// Imports reach the host's library only: no other path is read (the default loader reads any).
    #[test]
    fn a_widget_reads_no_file_outside_its_folder() {
        let e = compile("import { X } from \"/etc/passwd\";\nexport component W inherits Rectangle {}\n", None).err().expect("refused");
        assert!(e.contains("outside the widget's folder"), "{e}");
    }

    /// The numbers of RFC 0051's Device cost on this computer: `cargo test --release --features widgets measure -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn measure() {
        let mut s = Screen::new();
        s.set_scale(1.55);
        s.frame();
        let before = resident_kib();
        let first = compile(ADSR, None).unwrap();
        let one = resident_kib();
        let cached: Vec<ComponentDefinition> = (1..32).map(|i| compile(&ADSR.replace("Adsr inherits", &format!("Adsr{i} inherits")), None).unwrap()).collect();
        println!("resident KiB: before a widget {before}, after a compile {one}, with 32 cached {}", resident_kib());
        drop((first, cached));
        let big = stress(64 * 1024);
        for (name, source) in [("sample", ADSR.to_string()), ("stress", big)] {
            let (d, cold) = timed(&source);
            let d = d.unwrap();
            let warm = median((0..10).map(|_| timed(&source).1).collect());
            for place in [1, 2] {
                let shown = show(&s.ui, d.clone(), place, 4);
                let t = Instant::now();
                s.frame();
                let first = ms(t.elapsed());
                let mut frames: Vec<f64> = (0..200)
                    .map(|f| {
                        for i in 0..4 {
                            shown.values.set_row_data(i, Value::Number(0.5 + 0.45 * ((f + i) as f64 * 0.1).sin()));
                        }
                        let t = Instant::now();
                        s.frame();
                        ms(t.elapsed())
                    })
                    .collect();
                frames.sort_by(f64::total_cmp);
                println!(
                    "{name} {} bytes: compile cold {cold:.2} ms warm {warm:.2} ms; at {}: first frame {first:.2} ms, frames p50 {:.3} p90 {:.3} max {:.3} ms, painted {} px",
                    source.len(),
                    if place == 1 { "pane" } else { "page" },
                    frames[100],
                    frames[180],
                    frames[199],
                    s.painted
                );
                s.ui.global::<WidgetProbe>().set_place(0);
                s.frame();
            }
        }
        for n in [100, 1_000, 10_000, 50_000, 200_000] {
            let rss = resident_kib();
            let (d, c) = timed(&repeater(n));
            let t = Instant::now();
            let shown = show(&s.ui, d.unwrap(), 2, 0);
            s.frame();
            println!("repeater {n}: compile {c:.2} ms, instance and first frame {:.1} ms, resident +{} KiB", ms(t.elapsed()), resident_kib().saturating_sub(rss));
            drop(shown);
            s.ui.global::<WidgetProbe>().set_place(0);
            s.frame();
        }
    }
}
