// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the FM page costs (#289): the engine-like eight-operator plugin with every parameter, at the keyboard's
//! 1280x720 at scale 1.55: the rows the page puts on the screen, the requests it sends opening, at rest and per change,
//! and the time of a frame while one knob moves. Headless, in the software renderer.

use super::fm_table::{self, ENGINE};
use super::shots::*;
use super::*;
use crate::params::Request;
use std::time::{Duration, Instant};

pub(super) struct Cost {
    pub s: Screen,
    pub p: crate::params::Screen,
    pub texts_at_open: usize,
    pub open_ms: f64,
}

fn answer(p: &mut crate::params::Screen, texts: &mut usize) {
    for _ in 0..400 {
        let out = std::mem::take(&mut p.out);
        if out.is_empty() {
            return;
        }
        for (r, _, _) in out {
            if let Request::Text(id, bits) = r {
                *texts += 1;
                p.reply(Request::Text(id, bits), Ok(json!({"text": fm_table::text(id, f64::from_bits(bits))})));
            }
        }
    }
}

/// The page opened as the shell opens it, every request counted.
pub(super) fn open() -> Cost {
    fit_to_window();
    let mut s = Screen::sized(1280, 720);
    s.set_scale(1.55);
    s.frame();
    s.ui.set_screen(7);
    let start = Instant::now();
    let mut p = crate::params::Screen::new(&s.ui).on_grid();
    p.open(2, "Synth");
    p.shown();
    sent(&mut p.out);
    let mut texts = 0;
    p.reply(Request::List, Ok(fm_table::list(ENGINE)));
    let values: Vec<serde_json::Value> = fm_table::values(ENGINE).iter().map(|(id, v)| json!({"node": 2, "param": id, "value": v})).collect();
    answer(&mut p, &mut texts);
    p.reply(Request::Values, Ok(json!({ "values": values })));
    answer(&mut p, &mut texts);
    s.frame();
    p.shown();
    answer(&mut p, &mut texts);
    s.frame();
    let open_ms = start.elapsed().as_secs_f64() * 1e3;
    Cost { s, p, texts_at_open: texts, open_ms }
}

/// The rows the page hands the screen: tiles, and the drawn parts of its panels.
pub(super) fn rows(ui: &Shell) -> (usize, usize) {
    let g = ui.global::<crate::GridState>();
    let tiles = g.get_tiles().row_count();
    let parts = panels(ui).iter().map(|q| q.shapes.row_count() + q.points.row_count() + q.labels.row_count() + q.boxes.row_count()).sum();
    (tiles, parts)
}

/// Where a model lives: it changes when the page sets a model anew instead of writing into its rows.
fn at<T: Clone + 'static>(m: &slint::ModelRc<T>) -> usize {
    m.as_any() as *const dyn std::any::Any as *const () as usize
}

// The page's costs, printed (cargo test --release fm_page_costs -- --nocapture) and held to bounds: opening asks the text of
// the values a tile spells out and of the values at, not of every value of every parameter (1162 requests before #289); a
// page at rest asks nothing and draws nothing; a value turned is one params.set and at most one params.text, written into
// the one tile's row and the drawn lists' rows (the models stay the same ones: set anew they rebuild every row and repaint
// the page); a text for a value nothing shows draws no frame.
#[test]
fn fm_page_costs() {
    let mut c = open();
    let (tiles, parts) = rows(&c.s.ui);
    println!("open: {:.0} ms, {} params.text asked, {} tiles, {} panel parts", c.open_ms, c.texts_at_open, tiles, parts);
    assert!(c.texts_at_open <= 600, "opening asked {} texts", c.texts_at_open);
    // At rest.
    c.s.frame();
    c.p.shown();
    c.s.frame();
    assert!(sent(&mut c.p.out).is_empty(), "at rest the page asks the engine nothing");
    c.p.shown();
    assert_eq!(c.s.frame(), None, "at rest the page draws nothing");
    let ui = c.s.ui.clone_strong();
    let g = ui.global::<crate::GridState>();
    // A text for a value no tile stands at: no frame.
    let hundred = fm_table::id(1, fm_table::FINE);
    c.p.reply(Request::Text(hundred, 77f64.to_bits()), Ok(json!({"text": "77"})));
    assert_eq!(c.s.frame(), None, "a text nothing shows draws no frame");
    // One knob, 60 values.
    for want in ["", "Level"] {
    let tile = g.get_tiles().iter().position(|t| (t.kind == 1 || t.kind == 0) && t.name.starts_with(want)).expect("a knob");
    println!("tile {:?}", g.get_tiles().row_data(tile).map(|t| t.name));
    c.p.grab(tile as i32, 0);
    c.s.frame();
    sent(&mut c.p.out);
    let models = (at(&g.get_tiles()), at(&g.get_panels()), at(&g.get_tabs()), at(&g.get_pages()), at(&g.get_cards()));
    let (mut sets, mut asks, mut other) = (0, 0, 0);
    let (mut rust, mut frames, mut painted) = (0., 0., 0);
    for k in 1..=60 {
        let t = Instant::now();
        c.p.drag(tile as i32, 0, 0.01 + 0.0161 * k as f32);
        rust += t.elapsed().as_secs_f64();
        let t = Instant::now();
        c.s.frame();
        frames += t.elapsed().as_secs_f64();
        painted += c.s.painted;
        for (m, _) in sent(&mut c.p.out) {
            match m {
                "params.set" => sets += 1,
                "params.text" => asks += 1,
                _ => other += 1,
            }
        }
    }
    c.p.release(tile as i32);
    println!("60 changes: {sets} params.set, {asks} params.text, {other} other; page update {:.2} ms, frame {:.2} ms each, {} px repainted each (window {})", rust / 60. * 1e3, frames / 60. * 1e3, painted / 60, 1280 * 720);
    assert_eq!((sets, other), (60, 0));
    // A path repaints its own box, not its panel: one value moving repaints under half the window (two thirds before).
    assert!(painted / 60 < 1280 * 720 / 2, "{} px repainted per change", painted / 60);
    assert!(asks <= 60, "{asks} texts for 60 changes");
    assert_eq!(models, (at(&g.get_tiles()), at(&g.get_panels()), at(&g.get_tabs()), at(&g.get_pages()), at(&g.get_cards())), "a change set a model anew");
    }
}

/// The FM page on the shell through the fake engine, answered to the end: params.list, the values (`fm_n_values`), the texts.
fn page_on_the_shell() -> Fixture {
    page_on_the_shell_at("fm-cost", 1.)
}

/// `page_on_the_shell` at a window scale (the FANTOM's is 1.55).
fn page_on_the_shell_at(name: &str, scale: f32) -> Fixture {
    use super::fm::{fm_n, fm_n_values, parallel};
    let mut f = Fixture::new(name);
    f.screen.set_scale(scale);
    f.engine.answer(); // session.hello
    f.pump();
    f.screen.ui.global::<HomeState>().invoke_tapped(0); // Performance: Play
    let graph = super::part::part_graph();
    let list = fm_n(&[parallel()]);
    let values = fm_n_values(0., false);
    let read = |r: &serde_json::Value| {
        let of = |v: &serde_json::Value| values.iter().find(|x| Some(x.0 as u64) == v["param"].as_u64()).map_or(0., |x| x.1);
        json!({"values": r["params"]["values"].as_array().unwrap().iter().map(|v| json!({"node": v["node"], "param": v["param"], "value": of(v)})).collect::<Vec<_>>()})
    };
    let settle = |f: &mut Fixture| {
        let mut quiet = 0;
        while quiet < 2 {
            let Some(r) = f.engine.try_request(Duration::from_millis(200)) else { quiet += 1; continue };
            quiet = 0;
            let result = match r["method"].as_str().unwrap_or_default() {
                "performance.info" => json!({"id": "p1", "name": "Grand", "unsaved": false}),
                "graph.get" => graph.clone(),
                "session.status" => json!({"midiInputs": []}),
                "harmony.get" => json!({"key": {"root": 0, "scale": [0, 2, 4, 5, 7, 9, 11], "name": "Major"}, "parts": [], "scales": ["Major", "Minor"]}),
                "window.info" => json!({"available": false}),
                "params.list" => list.clone(),
                "params.get" => read(&r),
                "params.text" => json!({"text": "t"}),
                _ => json!({}),
            };
            f.engine.send(&format!("{}\n", json!({"jsonrpc": "2.0", "id": r["id"], "result": result})));
            for _ in 0..25 {
                std::thread::sleep(Duration::from_millis(2));
                f.drain();
            }
        }
    };
    settle(&mut f);
    f.screen.ui.global::<crate::PlayState>().invoke_part_tapped(0);
    settle(&mut f);
    super::part_page::choose(&f.screen.ui.clone_strong(), "Insert effects…", "", &mut super::part_page::by_actions); // the chain
    settle(&mut f);
    shell::act(Action::Move { pane: None, by: 1 });
    shell::act(Action::Move { pane: None, by: 1 });
    shell::act(Action::Confirm(None)); // the plugin's actions
    settle(&mut f);
    shell::act(Action::Move { pane: None, by: 1 });
    shell::act(Action::Confirm(None)); // Parameters
    settle(&mut f);
    f.screen.frame();
    f.screen.frame();
    f
}

// A drag delivering a value at every event of a hundred milliseconds (sixty of them, as a finger or a knob does) is shown
// and sent once a frame, the latest place winning: not one update, one frame and one params.set per event.
#[test]
fn a_burst_of_drag_events_is_one_update_a_frame() {
    let mut f = page_on_the_shell();
    let ui = f.screen.ui.clone_strong();
    let g = ui.global::<crate::GridState>();
    let tile = g.get_tiles().iter().position(|t| t.name == "Level 1").expect("an operator's level");
    g.invoke_grab(tile as i32, 0);
    f.screen.frame();
    f.drain();
    while f.engine.try_request(Duration::from_millis(100)).is_some() {}
    let (mut frames, mut painted) = (0, 0);
    let start = Instant::now();
    for k in 1..=60 {
        g.invoke_drag(tile as i32, 0, 0.01 + 0.0161 * k as f32);
        std::thread::sleep(Duration::from_micros(1600));
        if f.screen.frame().is_some() {
            frames += 1;
            painted += f.screen.painted;
        }
    }
    let burst = start.elapsed();
    std::thread::sleep(Duration::from_millis(40));
    if f.screen.frame().is_some() {
        frames += 1;
        painted += f.screen.painted;
    }
    g.invoke_release(tile as i32);
    f.screen.frame();
    let mut sets = 0;
    while let Some(r) = f.engine.try_request(Duration::from_millis(200)) {
        sets += usize::from(r["method"] == "params.set");
    }
    println!("burst of 60 drag events over {} ms: {frames} frames drawn, {sets} params.set, {painted} px repainted in all", burst.as_millis());
    assert!(frames <= 12, "{frames} frames for a burst of 60 events");
    assert!(sets <= 12, "{sets} params.set for a burst of 60 events");
    assert!(sets >= 1);
}

/// What one frame of Part Edit costs while a Performance plays (#733): the FM page in the pane at the FANTOM's 1280x720
/// at scale 1.55, drawn into the device's two buffers a quarter turn round; the part's level bars changing at the meters'
/// rate, the top bar's CPU figure, both, eight values changing a tick, and values with the bars. Each frame's time in the
/// software renderer and the pixels it repainted. A level bar repaints the bars, not the column or the pane.
#[test]
fn part_edit_while_playing_costs() {
    let mut f = page_on_the_shell_at("part-edit-cost", 1.55);
    let ui = f.screen.ui.clone_strong();
    assert_eq!(ui.get_screen(), 7, "Part Edit");
    assert!(ui.get_edit_column_w() > 0., "the chain column beside the page");
    let graph = super::part::part_graph();
    // Answers the shell's requests for up to `wait`: the meters with `peak`, the rest as an engine would at rest.
    let answer = |f: &mut Fixture, peak: f64, wait: u64| -> bool {
        let mut metered = false;
        while let Some(r) = f.engine.try_request(Duration::from_millis(wait)) {
            let result = match r["method"].as_str().unwrap_or_default() {
                "parts.meters" => {
                    metered = true;
                    json!({"meters": [{"part": 10, "peak": peak, "channels": [peak, peak * 0.8]}]})
                }
                "graph.get" => graph.clone(),
                "performance.info" => json!({"id": "p1", "name": "Grand", "unsaved": false}),
                "params.text" => json!({"text": "t"}),
                _ => json!({}),
            };
            f.engine.send(&format!("{}\n", json!({"jsonrpc": "2.0", "id": r["id"], "result": result})));
            f.drain();
            if metered {
                break;
            }
        }
        metered
    };
    for _ in 0..3 {
        answer(&mut f, 0., 60);
        f.screen.frame();
    }
    let window = f.screen.w * f.screen.h;
    // Drawn as the device draws (the KMS backend's two buffers, each two frames old when it comes back, a quarter turn
    // round): a frame repaints what it and the one before changed.
    let (mut buffers, mut ages, mut back) = ([vec![Rgb8Pixel::default(); window], vec![Rgb8Pixel::default(); window]], [0u8, 0u8], 0);
    let mut device_frame = |screen: &mut super::Screen| -> Option<usize> {
        use slint::platform::software_renderer::{RenderingRotation, RepaintBufferType};
        slint::platform::update_timers_and_animations();
        let mut painted = None;
        screen.window.draw_if_needed(|renderer| {
            renderer.set_repaint_buffer_type(match ages[back] {
                1 => RepaintBufferType::ReusedBuffer,
                2 => RepaintBufferType::SwappedBuffers,
                _ => RepaintBufferType::NewBuffer,
            });
            renderer.set_rendering_rotation(RenderingRotation::Rotate90);
            let region = renderer.render(&mut buffers[back], super::H);
            painted = Some(region.iter().map(|(_, size)| size.width as usize * size.height as usize).sum());
        });
        painted?;
        let (a, b) = ages.split_at_mut(1);
        if back == 0 { super::age::presented(&mut a[0], &mut b[0]) } else { super::age::presented(&mut b[0], &mut a[0]) }
        back = 1 - back;
        painted
    };
    for _ in 0..4 {
        f.screen.window.request_redraw();
        device_frame(&mut f.screen); // each buffer painted whole, then the first frames of two-old buffers
    }
    let mut worst_meter = 0;
    for phase in ["meters", "cpu", "meters+cpu", "values", "both"] {
        let (mut ms, mut painted, mut frames, mut handled) = (vec![], 0, 0, 0.);
        for k in 0..40 {
            if phase != "values" && phase != "cpu" {
                slint::platform::update_timers_and_animations();
                answer(&mut f, 0.2 + 0.6 * ((k as f64) * 0.7).sin().abs(), 80);
            }
            if phase.ends_with("cpu") {
                super::meters(&ui, 30 + (k * 13) % 60, 40);
            }
            if phase == "values" || phase == "both" {
                let changes: Vec<serde_json::Value> =
                    (0..8).flat_map(|j| [1, 2].map(|node| json!({"node": node, "kind": "value", "param": 101 + j, "value": 40. + ((k * 7 + j) % 50) as f64}))).collect();
                f.engine.send(&format!("{}\n", json!({"jsonrpc": "2.0", "method": "params.changed", "params": {"changes": changes}})));
                for _ in 0..10 {
                    std::thread::sleep(Duration::from_millis(2));
                    let t = Instant::now();
                    f.drain();
                    handled += t.elapsed().as_secs_f64() * 1e3;
                }
            }
            let t = Instant::now();
            if let Some(px) = device_frame(&mut f.screen) {
                ms.push(t.elapsed().as_secs_f64() * 1e3);
                painted += px;
                frames += 1;
                if phase == "meters" {
                    worst_meter = worst_meter.max(px);
                }
            }
        }
        ms.sort_by(f64::total_cmp);
        let at = |q: f64| ms.get(((ms.len() as f64 - 1.) * q) as usize).copied().unwrap_or(0.);
        println!(
            "part edit, {phase}: {frames} frames, ms p50 {:.2} p90 {:.2} max {:.2}, {} px repainted a frame of {window}; the shell's handling {:.2} ms a tick",
            at(0.5),
            at(0.9),
            at(1.),
            painted / frames.max(1),
            handled / 40.
        );
    }
    // A meter tick repaints the level bars (thin, at the foot of each tile carrying the part's sound), not the column
    // made anew (85 kpx here before #733; on the unit the whole page with it, 60 ms a frame while chords played).
    assert!(worst_meter < window / 20, "a meter tick repainted {worst_meter} px of {window}");
}

/// Option B-style widgets on Part Edit at the FANTOM's 1280x720 at scale 1.55, drawn into the device's two buffers a
/// quarter turn round: changing one parameter of an 8-row operator table repaints that cell/row, not all 8 rows or
/// every sibling widget; changing a non-widget parameter or ticking meters/CPU does not repaint idle widgets.
#[cfg(feature = "widgets")]
#[test]
fn widget_repaint_costs() {
    use slint::platform::software_renderer::{RenderingRotation, RepaintBufferType};
    struct RestoreFrameCap;
    impl Drop for RestoreFrameCap {
        fn drop(&mut self) {
            crate::widgets::FRAME_CAP.with(|c| c.set(crate::widgets::MOST_FRAME));
        }
    }
    crate::widgets::FRAME_CAP.with(|c| c.set(std::time::Duration::from_secs(5)));
    let _restore_cap = RestoreFrameCap;
    crate::widgets::reset();
    let dir = std::env::temp_dir().join(format!("oscairn-widget-repaint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("widgets")).unwrap();

    // 8-row, 40-param table widget (modeled on fm#21 operators.slint).
    let operators_slint = r#"import { OscairnWidget, Theme, Stop } from "@oscairn/widget-1.slint";
export component Operators inherits OscairnWidget {
    in property <[float]> values;
    in property <[string]> texts;
    in property <[int]> steps;
    in property <int> selected: -1;
    out property <[Stop]> stops: [
        { x: 0, y: 0.1111, w: 1, h: 0.1111, label: "Operator 1", kind: "adjust", index: 0 },
        { x: 0, y: 0.2222, w: 1, h: 0.1111, label: "Operator 2", kind: "adjust", index: 5 },
        { x: 0, y: 0.3333, w: 1, h: 0.1111, label: "Operator 3", kind: "adjust", index: 10 },
        { x: 0, y: 0.4444, w: 1, h: 0.1111, label: "Operator 4", kind: "adjust", index: 15 },
        { x: 0, y: 0.5556, w: 1, h: 0.1111, label: "Operator 5", kind: "adjust", index: 20 },
        { x: 0, y: 0.6667, w: 1, h: 0.1111, label: "Operator 6", kind: "adjust", index: 25 },
        { x: 0, y: 0.7778, w: 1, h: 0.1111, label: "Operator 7", kind: "adjust", index: 30 },
        { x: 0, y: 0.8889, w: 1, h: 0.1111, label: "Operator 8", kind: "adjust", index: 35 }
    ];
    property <[float]> colx: [0.0, 0.1, 0.4, 0.56, 0.72, 0.86];
    property <[float]> colw: [0.1, 0.3, 0.16, 0.16, 0.14, 0.14];
    property <length> rowh: root.height / 9;
    Rectangle { background: Theme.surface; border-radius: Theme.radius; }
    for n in 8: Rectangle {
        y: (n + 1) * root.rowh; width: root.width; height: root.rowh;
        Text { x: 0; width: root.colw[0] * root.width; color: Theme.operators[n]; font-size: Theme.small; horizontal-alignment: center; vertical-alignment: center; text: n + 1; }
        Rectangle { x: root.colx[1] * root.width + 2px; y: 2px; width: (root.colw[1] * root.width - 4px) * root.values[n * 5]; height: root.rowh - 4px; background: Theme.operators[n].with-alpha(0.6); }
        Text { x: root.colx[1] * root.width; width: root.colw[1] * root.width; color: Theme.ink; font-size: Theme.small; horizontal-alignment: center; vertical-alignment: center; text: root.texts[n * 5]; }
        for k in 4: Text { x: root.colx[k + 2] * root.width; width: root.colw[k + 2] * root.width; color: Theme.ink; font-size: Theme.small; horizontal-alignment: center; vertical-alignment: center; text: root.texts[n * 5 + k + 1]; }
    }
}
"#;
    // 8-path, 72-param envelope widget (modeled on fm#21 envelopes.slint).
    let envelopes_slint = r#"import { OscairnWidget, Theme, Stop } from "@oscairn/widget-1.slint";
export component Envelopes inherits OscairnWidget {
    in property <[float]> values;
    in property <[string]> texts;
    in property <int> selected: -1;
    out property <[Stop]> stops: [];
    property <int> sel: max(root.selected, 0);
    property <length> pt: 6px;
    property <length> ph: root.height - root.pt - 14px;
    property <length> pw: root.width;
    property <length> hold: root.pw * 0.14;
    property <length> seg: (root.pw - root.hold) / 4;
    property <length> least: min(20px, root.seg / 4);
    Rectangle { y: root.pt; width: root.pw; height: root.ph; background: Theme.surface; border-width: Theme.hair; border-color: Theme.border; }
    for m in 2: Path {
        property <int> n: m;
        property <int> b: n * 9;
        property <float> lv: root.values[b + 8];
        property <length> x1: root.least + root.values[b] * (root.seg - root.least);
        property <length> x2: root.seg + root.least + root.values[b + 2] * (root.seg - root.least);
        property <length> x3: 2 * root.seg + root.least + root.values[b + 4] * (root.seg - root.least);
        property <length> x4: 3 * root.seg + root.hold + root.least + root.values[b + 6] * (root.seg - root.least);
        x: 0; y: root.pt; width: root.pw; height: root.ph;
        stroke: n == root.sel ? Theme.operators[n] : Theme.operators[n].with-alpha(0.45);
        stroke-width: n == root.sel ? Theme.stroke * 1.5 : Theme.hair;
        viewbox-width: root.pw / 1px;
        viewbox-height: root.ph / 1px;
        MoveTo { x: 0; y: root.ph / 1px; }
        LineTo { x: x1 / 1px; y: (root.ph * (1 - lv * root.values[b + 1])) / 1px; }
        LineTo { x: x2 / 1px; y: (root.ph * (1 - lv * root.values[b + 3])) / 1px; }
        LineTo { x: x3 / 1px; y: (root.ph * (1 - lv * root.values[b + 5])) / 1px; }
        LineTo { x: (3 * root.seg + root.hold) / 1px; y: (root.ph * (1 - lv * root.values[b + 5])) / 1px; }
        LineTo { x: x4 / 1px; y: (root.ph * (1 - lv * root.values[b + 7])) / 1px; }
    }
    Text { x: 0; y: root.height - 14px; width: root.pw; height: 14px; color: Theme.ink; font-size: Theme.small; vertical-alignment: center;
           text: "Operator " + (root.sel + 1) + "  output level " + root.texts[root.sel * 9 + 8]; }
}
"#;
    std::fs::write(dir.join("widgets/operators.slint"), operators_slint).unwrap();
    std::fs::write(dir.join("widgets/envelopes.slint"), envelopes_slint).unwrap();

    // 104 params: 40 for operators (id 1..=40), 64 more for envelopes (id 41..=104; op level shared from operators).
    let mut params_json = Vec::new();
    for id in 1u32..=104 {
        params_json.push(json!({
            "id": id, "name": format!("P{id}"), "module": "FM", "field": "", "index": id - 1,
            "minimum": 0., "maximum": 100., "defaultValue": 50., "stepped": false, "flags": 0,
            "widget": "auto", "priority": 0, "group": 0
        }));
    }
    let op_refs: Vec<serde_json::Value> = (0..40).map(|i| json!({"module": "FM", "field": "", "index": i})).collect();
    let mut env_refs = Vec::new();
    for op in 0..8 {
        for s in 0..8 {
            env_refs.push(json!({"module": "FM", "field": "", "index": 40 + op * 8 + s}));
        }
        env_refs.push(json!({"module": "FM", "field": "", "index": op * 5})); // shared output level
    }
    let layout = json!({
        "format": "oscairn.layout", "version": 2,
        "screen": {"mode": "full", "min": {"width": 300, "height": 150}},
        "pages": [{"id": "ops", "title": "Operators", "elements": [
            {"element": "widget", "source": "widgets/operators.slint", "component": "Operators", "api": 1,
                "parameters": op_refs,
                "fallback": {"element": "knob", "label": "Op 1", "parameter": {"module": "FM", "field": "", "index": 0}},
                "place": {"x": 0, "y": 0, "w": 6, "h": 3}},
            {"element": "widget", "source": "widgets/envelopes.slint", "component": "Envelopes", "api": 1,
                "parameters": env_refs,
                "fallback": {"element": "knob", "label": "Env 1", "parameter": {"module": "FM", "field": "", "index": 40}},
                "place": {"x": 6, "y": 0, "w": 6, "h": 3}}
        ]}]
    })
    .to_string();

    fit_to_window();
    let mut s = Screen::sized(1280, 720);
    s.set_scale(1.55);
    let tiles: Vec<crate::EditTile> = ["PART", "FM"]
        .iter()
        .enumerate()
        .map(|(k, n)| crate::EditTile { name: (*n).into(), kind: k as i32, ..Default::default() })
        .collect();
    s.ui.global::<crate::EditState>().set_tiles(slint::ModelRc::new(slint::VecModel::from(tiles)));
    s.ui.set_screen(7);
    let mut p = crate::params::Screen::new(&s.ui);
    p.open(3, "FM");
    p.set_plugin("org.oscairn.fm.test", "0.6.8", Some(dir.clone()));
    p.set_layouts(vec![layout]);
    p.shown();
    p.reply(Request::List, Ok(json!({"parameters": params_json})));
    let vals: Vec<serde_json::Value> = (1u32..=104).map(|id| json!({"node": 3, "param": id, "value": 50.})).collect();
    p.reply(Request::Values, Ok(json!({"values": vals})));
    s.frame();
    p.shown();
    s.frame();
    while crate::widgets::idle() {}
    p.shown();
    s.frame();
    s.frame();
    assert_eq!(s.ui.global::<crate::WidgetState>().get_places().row_count(), 2, "both widgets drawn (msg: {})", s.ui.global::<crate::GridState>().get_message());

    let window = s.w * s.h;
    let (mut buffers, mut ages, mut back) = ([vec![Rgb8Pixel::default(); window], vec![Rgb8Pixel::default(); window]], [0u8, 0u8], 0);
    type Rect = (i32, i32, u32, u32);
    let mut device_frame = |screen: &mut super::Screen| -> Option<(usize, Vec<Rect>)> {
        slint::platform::update_timers_and_animations();
        let mut painted = None;
        screen.window.draw_if_needed(|renderer| {
            renderer.set_repaint_buffer_type(match ages[back] {
                1 => RepaintBufferType::ReusedBuffer,
                2 => RepaintBufferType::SwappedBuffers,
                _ => RepaintBufferType::NewBuffer,
            });
            renderer.set_rendering_rotation(RenderingRotation::Rotate90);
            let region = renderer.render(&mut buffers[back], super::H);
            let rects: Vec<(i32, i32, u32, u32)> = region.iter().map(|(o, sz)| (o.x, o.y, sz.width, sz.height)).collect();
            let px: usize = rects.iter().map(|&(_, _, w, h)| w as usize * h as usize).sum();
            painted = Some((px, rects));
        });
        painted.as_ref()?;
        let (a, b) = ages.split_at_mut(1);
        if back == 0 { super::age::presented(&mut a[0], &mut b[0]) } else { super::age::presented(&mut b[0], &mut a[0]) }
        back = 1 - back;
        painted
    };
    for _ in 0..4 {
        s.window.request_redraw();
        device_frame(&mut s);
    }

    // 1. Change 1 non-shared, non-stop param in operators.slint (id 2 = Op 1 Coarse).
    let mut op_coarse_px = 0usize;
    let mut op_coarse_frames = 0usize;
    let mut sample_rects = vec![];
    for k in 1..=20 {
        p.changed(&json!({"changes": [{"node": 3, "kind": "value", "param": 2, "value": 10. + k as f64 * 3.}]}));
        p.shown();
        if let Some((px, rects)) = device_frame(&mut s) {
            op_coarse_px += px;
            op_coarse_frames += 1;
            sample_rects = rects;
        }
    }
    let avg_op_coarse = op_coarse_px / op_coarse_frames.max(1);
    println!("widget_repaint: 1 op coarse param: {op_coarse_frames} frames, avg {avg_op_coarse} px/frame of {window}, rects={sample_rects:?}");

    // 2. Change 1 non-stop param in envelopes.slint (id 50 = Op 2 Attack Time).
    let mut env_px = 0usize;
    let mut env_frames = 0usize;
    for k in 1..=20 {
        p.changed(&json!({"changes": [{"node": 3, "kind": "value", "param": 50, "value": 10. + k as f64 * 3.}]}));
        p.shown();
        if let Some((px, rects)) = device_frame(&mut s) {
            env_px += px;
            env_frames += 1;
            sample_rects = rects;
        }
    }
    let avg_env = env_px / env_frames.max(1);
    println!("widget_repaint: 1 env param (op 2): {env_frames} frames, avg {avg_env} px/frame of {window}, rects={sample_rects:?}");

    // 3. Change 1 stop-bound param in operators.slint (id 1 = Op 1 Level, shared with envelopes + stop 0).
    let mut op_level_px = 0usize;
    let mut op_level_frames = 0usize;
    for k in 1..=20 {
        p.changed(&json!({"changes": [{"node": 3, "kind": "value", "param": 1, "value": 10. + k as f64 * 3.}]}));
        p.shown();
        if let Some((px, rects)) = device_frame(&mut s) {
            op_level_px += px;
            op_level_frames += 1;
            sample_rects = rects;
        }
    }
    let avg_op_level = op_level_px / op_level_frames.max(1);
    println!("widget_repaint: 1 op level param (shared+stop): {op_level_frames} frames, avg {avg_op_level} px/frame of {window}, rects={sample_rects:?}");

    // 4. Zero param changes, p.shown() called repeatedly: must draw 0 frames.
    let mut idle_frames = 0usize;
    for _ in 0..10 {
        p.shown();
        if device_frame(&mut s).is_some() {
            idle_frames += 1;
        }
    }
    println!("widget_repaint: idle shown() x10: {idle_frames} frames");

    // 5. Top-bar CPU tick with zero param changes: must repaint only the top-bar CPU readout (~2 kpx), not the widgets.
    // Flush the 2-buffer swap history from step 3 first.
    for _ in 0..2 {
        super::meters(&s.ui, 25, 40);
        device_frame(&mut s);
    }
    let mut cpu_px = 0usize;
    let mut cpu_frames = 0usize;
    let mut cpu_rects = vec![];
    for k in 1..=10 {
        super::meters(&s.ui, 30 + (k * 13) % 60, 40);
        if let Some((px, rects)) = device_frame(&mut s) {
            cpu_px += px;
            cpu_frames += 1;
            cpu_rects = rects;
        }
    }
    let avg_cpu = cpu_px / cpu_frames.max(1);
    println!("widget_repaint: top-bar cpu tick with widgets active: {cpu_frames} frames, avg {avg_cpu} px/frame of {window}, rects={cpu_rects:?}");
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(idle_frames, 0, "unchanged widget inputs must not repaint");
    assert!(avg_cpu < 10_000, "CPU tick with widgets active repainted {avg_cpu} px/frame");
    // Changing one cell in operators.slint must repaint only that cell (well under 30 kpx), not the whole 240+ kpx widget!
    assert!(avg_op_coarse < 30_000, "changing 1 cell in Operators repainted {avg_op_coarse} px/frame (whole widget blowup)");
}
