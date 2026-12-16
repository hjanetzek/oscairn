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
