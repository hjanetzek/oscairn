// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC 0051 step 4 (#624): a layout's `widget` drawn by the widget runtime (src/widgets.rs), in Part Edit's pane and on
//! a full page. Compiled only when the shell is idle, its fallback drawn until then; its focus stops are the grid's tiles,
//! so the dial and the screen knobs reach each one and each is an accessible node; the host's theme reaches it; a
//! widget that cannot be drawn (it does not compile, its file is too large, it has too many elements, its frames are
//! too slow, its API version is not this host's) keeps its fallback. Pictures at a desktop's and the FANTOM's sizes.

use super::*;
use crate::nav::Action;
use crate::params::Request;
#[cfg(feature = "widgets")]
use crate::widgets;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/widgets")
}

fn param(id: u32, name: &str, index: u64) -> serde_json::Value {
    json!({"id": id, "name": name, "module": "Env", "field": "", "index": index, "minimum": 0., "maximum": 1.,
        "defaultValue": 0.5, "stepped": false, "flags": 0, "widget": "auto", "priority": 0, "group": 0})
}

fn list() -> serde_json::Value {
    json!({"parameters": [param(1, "Attack time", 0), param(2, "Decay time", 1), param(3, "Sustain level", 2), param(4, "Release time", 3), param(5, "Level", 4)]})
}

fn reference(index: u64) -> serde_json::Value {
    json!({"module": "Env", "field": "", "index": index})
}

/// A page with a widget over the envelope's four parameters (its fallback a knob for the first) and a knob under it.
fn layout(source: &str, component: &str, api: u32) -> String {
    json!({
        "format": "oscairn.layout", "version": 2,
        "screen": {"mode": "full", "min": {"width": 300, "height": 150}},
        "pages": [{"id": "env", "title": "Envelope", "elements": [
            {"element": "widget", "source": source, "component": component, "api": api,
                "parameters": [reference(0), reference(1), reference(2), reference(3)],
                "fallback": {"element": "knob", "label": "Attack", "parameter": reference(0)},
                "place": {"x": 0, "y": 0, "w": 12, "h": 5}},
            {"element": "knob", "label": "Level", "parameter": reference(4), "place": {"x": 0, "y": 5, "w": 3, "h": 3}}]}]
    })
    .to_string()
}

type Page = Rc<RefCell<crate::params::Screen>>;

/// The page opened as the shell opens a plugin's (its folder, id and version, its layouts), with the grid's callbacks
/// the shell gives it; in Part Edit's pane (the chain column beside it) or on a full page.
fn open(s: &mut Screen, folder: &Path, version: &str, text: String, part_edit: bool) -> Page {
    #[cfg(feature = "widgets")]
    widgets::reset();
    let tiles: Vec<crate::EditTile> = if part_edit {
        ["PART", "Synth"].iter().enumerate().map(|(k, n)| crate::EditTile { name: (*n).into(), kind: k as i32, ..Default::default() }).collect()
    } else {
        vec![]
    };
    s.ui.global::<crate::EditState>().set_tiles(slint::ModelRc::new(slint::VecModel::from(tiles)));
    s.ui.set_screen(7);
    app_theme(s);
    let p: Page = Rc::new(RefCell::new(crate::params::Screen::new(&s.ui)));
    {
        let mut q = p.borrow_mut();
        q.open(3, "Synth");
        q.set_plugin("org.example.synth", version, Some(folder.to_path_buf()));
        q.set_layouts(vec![text]);
        q.shown();
        q.reply(Request::List, Ok(list()));
        let v = |param: u32, value: f64| json!({"node": 3, "param": param, "value": value});
        q.reply(Request::Values, Ok(json!({"values": [v(1, 0.2), v(2, 0.4), v(3, 0.6), v(4, 0.3), v(5, 0.5)]})));
    }
    let g = s.ui.global::<crate::GridState>();
    let c = p.clone();
    g.on_tap(move |t, stop| c.borrow_mut().tap(t, stop));
    let c = p.clone();
    g.on_resized(move || c.borrow_mut().shown());
    let c = p.clone();
    g.on_widget_input(move || c.borrow_mut().widget_input());
    s.frame();
    p.borrow_mut().shown();
    s.frame();
    p.borrow_mut().out.clear();
    p
}

#[cfg(feature = "widgets")]
/// The shell goes idle: the runtime compiles what the page asked for, and the page lays out again.
fn idle(s: &mut Screen) {
    while widgets::idle() {}
    s.frame();
    s.frame();
}

fn tiles(ui: &Shell) -> Vec<crate::GridTile> {
    ui.global::<crate::GridState>().get_tiles().iter().collect()
}

fn stops(ui: &Shell) -> Vec<String> {
    tiles(ui).into_iter().filter(|t| t.kind == 11).map(|t| t.name.to_string()).collect()
}

fn cursor(ui: &Shell) -> Option<String> {
    tiles(ui).into_iter().find(|t| t.cursor).map(|t| t.name.to_string())
}

#[cfg(feature = "widgets")]
type Rect4 = (f32, f32, f32, f32);

/// The window's accessible sliders, in tree order: label, value and rectangle in the window (logical pixels).
#[cfg(feature = "widgets")]
fn sliders(ui: &Shell) -> Vec<(String, String, Rect4)> {
    use i_slint_core::accessibility::AccessibleStringProperty;
    use i_slint_core::item_tree::ItemRc;
    let root = i_slint_core::window::WindowInner::from_pub(ui.window()).component();
    let mut stack = vec![ItemRc::new_root(root)];
    let mut out = vec![];
    while let Some(item) = stack.pop() {
        if item.is_visible() && item.accessible_role() == i_slint_core::items::AccessibleRole::Slider {
            let text = |p| item.accessible_string_property(p).map(|s| s.to_string()).unwrap_or_default();
            let at = item.map_to_window(Default::default());
            let size = item.geometry().size;
            out.push((text(AccessibleStringProperty::Label), text(AccessibleStringProperty::Value), (at.x, at.y, size.width, size.height)));
        }
        stack.extend(item.next_sibling());
        stack.extend(item.first_child());
    }
    out
}

#[cfg(feature = "widgets")]
fn instance(p: &Page) -> slint_interpreter::ComponentInstance {
    p.borrow().widget_instance(0).expect("the widget is drawn")
}

#[cfg(feature = "widgets")]
fn sets(p: &Page) -> Vec<(u64, f64)> {
    std::mem::take(&mut p.borrow_mut().out).into_iter().filter(|o| o.1 == "params.set").map(|o| (o.2["values"][0]["param"].as_u64().unwrap(), o.2["values"][0]["value"].as_f64().unwrap())).collect()
}

/// The widget's fallback until the shell is idle, then the widget, in Part Edit's pane and on a full page, at a
/// desktop's size and the FANTOM's; each picture in target/screens.
#[test]
#[cfg(feature = "widgets")]
fn a_widget_draws_in_part_edit_and_on_a_full_page() {
    for (part_edit, w, h, scale, name) in [
        (true, 1440, 900, 1.0, "widget-part-edit-desktop"),
        (true, 1280, 720, 1.55, "widget-part-edit-fantom"),
        (false, 1440, 900, 1.0, "widget-page-desktop"),
        (false, 1280, 720, 1.55, "widget-page-fantom"),
    ] {
        let mut s = Screen::sized(w, h);
        s.set_scale(scale);
        let p = open(&mut s, &fixtures(), "1.0", layout("adsr.slint", "Adsr", 1), part_edit);
        assert!(stops(&s.ui).is_empty(), "{name}: nothing compiled when the page opens");
        assert!(widgets::cached().is_empty(), "{name}: nothing compiled when the page opens");
        let fallback = tiles(&s.ui).into_iter().find(|t| t.name == "Attack").expect("the fallback's knob");
        assert_eq!(fallback.kind, 1, "{name}: the fallback is drawn until the widget is ready");
        let before = s.pixels.clone();
        idle(&mut s);
        assert_eq!(stops(&s.ui), ["Attack", "Decay", "Sustain", "Release"], "{name}: the widget's stops are the page's tiles");
        assert!(!tiles(&s.ui).iter().any(|t| t.kind == 1 && t.name == "Attack"), "{name}: the fallback is gone");
        assert_ne!(before, s.pixels, "{name}: the widget drew");
        // In the pane the page starts right of the chain column; on a full page at the window's left.
        let first = tiles(&s.ui).into_iter().find(|t| t.kind == 11).unwrap();
        let place = s.ui.global::<crate::WidgetState>().get_places().row_data(0).expect("the widget's place");
        assert_eq!((place.x, place.y, place.w), (first.x, first.y, first.w * 4.), "{name}: the stops lie over the widget");
        let column = s.ui.get_edit_column_w();
        assert_eq!(column > 0., part_edit, "{name}: the chain column is shown in Part Edit only");
        // The values reach it: a value changed redraws it.
        let drawn = s.pixels.clone();
        p.borrow_mut().changed(&json!({"changes": [{"node": 3, "kind": "value", "param": 3, "value": 0.95}]}));
        p.borrow_mut().settle();
        s.frame();
        assert_ne!(drawn, s.pixels, "{name}: a value the engine changed redraws the widget");
        assert_eq!(instance(&p).get_property("values").ok().and_then(|v| match v {
            slint_interpreter::Value::Model(m) => m.row_data(2),
            _ => None,
        }), Some(slint_interpreter::Value::Number(0.95)));
        // The cursor on a stop: the host's border around it, the widget's handle lit and its value said.
        p.borrow_mut().act(Action::Move { pane: None, by: 1 }); // the first move shows the cursor on the first stop
        p.borrow_mut().act(Action::Move { pane: None, by: 2 });
        s.frame();
        assert_eq!(cursor(&s.ui).as_deref(), Some("Sustain"));
        png(&s, name);
    }
}

/// Every stop is reached by the dial, in the widget's order, and by the left knob; the right knob changes the stop's
/// value, a press then the dial does too; the widget is told which stop the cursor is on; each stop is an accessible
/// node with its label and its value's text.
#[test]
#[cfg(feature = "widgets")]
fn the_dial_and_the_knobs_reach_every_stop() {
    let mut s = Screen::sized(1280, 720);
    let p = open(&mut s, &fixtures(), "1.0", layout("adsr.slint", "Adsr", 1), true);
    idle(&mut s);
    let act = |a: Action| {
        p.borrow_mut().act(a);
    };
    let mut seen = vec![];
    for _ in 0..5 {
        act(Action::Move { pane: None, by: 1 });
        seen.push(cursor(&s.ui).unwrap());
    }
    assert_eq!(seen, ["Attack", "Decay", "Sustain", "Release", "Level"], "the dial walks the stops in the widget's order, then the page");
    act(Action::End(-1));
    let mut left = vec![cursor(&s.ui).unwrap()];
    for _ in 0..3 {
        act(Action::Move { pane: Some(0), by: 1 });
        left.push(cursor(&s.ui).unwrap());
    }
    assert_eq!(left, ["Attack", "Decay", "Sustain", "Release"], "the left knob walks them across");
    s.frame();
    assert_eq!(instance(&p).get_property("focused").ok(), Some(slint_interpreter::Value::Number(3.)), "the widget knows the cursor's stop");
    p.borrow_mut().out.clear();
    act(Action::Move { pane: Some(1), by: 5 });
    assert_eq!(sets(&p), [(4, 0.35)], "the right knob changes the stop's parameter by hundredths of its range");
    act(Action::Move { pane: Some(0), by: -2 });
    assert_eq!(cursor(&s.ui).as_deref(), Some("Decay"));
    act(Action::Confirm(None));
    act(Action::Move { pane: None, by: -2 });
    let out = sets(&p);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].0, 2);
    assert!((out[0].1 - 0.38).abs() < 1e-9, "a press, then the dial changes it: {out:?}");
    act(Action::Confirm(None));
    s.frame();
    // The accessible tree: one slider node per stop, labeled, its value the parameter's text.
    let nodes = sliders(&s.ui);
    assert_eq!(nodes.iter().map(|n| n.0.as_str()).collect::<Vec<_>>(), ["Attack", "Decay", "Sustain", "Release"], "each stop is an accessible slider");
    assert_eq!(nodes[1].1, "0.38", "its value is the parameter's text");
}

/// An `adjust` stop: the knob goes to the widget's `adjust`, which sets two parameters; a press is its `activate`.
/// And a touch on a handle selects its stop and drags its value in a gesture.
#[test]
#[cfg(feature = "widgets")]
fn a_widget_adjusts_activates_and_takes_a_touch() {
    let mut s = Screen::sized(1280, 720);
    let p = open(&mut s, &fixtures(), "1.0", layout("knobbed.slint", "Knobbed", 1), false);
    idle(&mut s);
    assert_eq!(stops(&s.ui), ["Both", "Second"]);
    p.borrow_mut().act(Action::Move { pane: None, by: 1 });
    p.borrow_mut().out.clear();
    p.borrow_mut().act(Action::Move { pane: Some(1), by: 10 });
    let out = sets(&p);
    assert_eq!(out.iter().map(|o| o.0).collect::<Vec<_>>(), [1, 2], "the widget's adjust set both: {out:?}");
    assert!((out[0].1 - 0.3).abs() < 1e-6 && (out[1].1 - 0.3).abs() < 1e-6, "{out:?}");
    p.borrow_mut().act(Action::Confirm(None));
    assert_eq!(sets(&p), [(2, 0.5)], "a press is the widget's activate");
    p.borrow_mut().act(Action::Cancel(None));

    // A touch on the ADSR's sustain handle: the cursor goes to its stop, a drag sets it between a gesture's begin and end.
    let p = open(&mut s, &fixtures(), "1.0", layout("adsr.slint", "Adsr", 1), false);
    idle(&mut s);
    // The first stop's node is the widget's first quarter: where the widget is in the window, and its size.
    let (_, _, (ox, oy, quarter, height)) = sliders(&s.ui).into_iter().next().unwrap();
    // The sample draws its curve inset by the theme's padding.
    let pad = s.ui.global::<crate::Theme>().get_pad();
    let (seg, height) = ((4. * quarter - 2. * pad) / 4., height - 2. * pad);
    let (a, d, sus) = (0.2, 0.4, 0.6);
    let x = ox + pad + (a + d) * seg + seg; // the sustain handle's end
    let top = oy + pad + (1. - sus) * height;
    let at = |kind: &str, x: f32| {
        use slint::platform::{PointerEventButton, WindowEvent};
        let position = slint::LogicalPosition::new(x, top);
        s.ui.window().dispatch_event(match kind {
            "down" => WindowEvent::PointerPressed { position, button: PointerEventButton::Left },
            "move" => WindowEvent::PointerMoved { position },
            _ => WindowEvent::PointerReleased { position, button: PointerEventButton::Left },
        });
    };
    p.borrow_mut().out.clear();
    at("down", x);
    at("move", x + seg / 10.);
    at("up", x + seg / 10.);
    s.frame();
    s.frame();
    assert_eq!(cursor(&s.ui).as_deref(), Some("Sustain"), "a touch on a handle selects its stop");
    let out: Vec<(String, serde_json::Value)> = std::mem::take(&mut p.borrow_mut().out).into_iter().map(|o| (o.1.to_string(), o.2)).collect();
    let methods: Vec<&str> = out.iter().map(|o| o.0.as_str()).collect();
    assert_eq!(methods.first(), Some(&"params.gesture"), "{out:?}");
    assert!(methods.contains(&"params.set"), "{out:?}");
    assert_eq!(methods.last(), Some(&"params.gesture"), "{out:?}");
    assert_eq!(out[0].1["begin"], true);
    assert_eq!(out.last().unwrap().1["begin"], false);
}

/// The host's theme reaches the widget's `Theme`, and a theme changed reaches it while it is drawn.
#[test]
#[cfg(feature = "widgets")]
fn a_theme_change_reaches_the_widget() {
    let mut s = Screen::sized(1280, 720);
    let p = open(&mut s, &fixtures(), "1.0", layout("adsr.slint", "Adsr", 1), false);
    idle(&mut s);
    let accent = |p: &Page| instance(p).get_global_property("Theme", "accent").ok();
    let brush = |c: slint::Color| Some(slint_interpreter::Value::Brush(slint::Brush::SolidColor(c)));
    assert_eq!(accent(&p), brush(s.ui.global::<crate::Theme>().get_accent()), "the host's accent");
    let before = s.pixels.clone();
    let other = all_themes().into_iter().find(|t| t.data.ink("accent") != s.ui.global::<crate::Theme>().get_accent()).expect("a theme of another accent");
    theme::apply(&s.ui, &other);
    s.frame();
    assert_eq!(accent(&p), brush(other.data.ink("accent")), "the new theme's accent");
    assert_eq!(instance(&p).get_global_property("Theme", "ink").ok(), brush(other.data.ink("text")));
    assert_ne!(before, s.pixels, "the widget is drawn in it");
}

/// A widget that cannot be drawn keeps its fallback, and the page says why, calmly.
#[test]
#[cfg(feature = "widgets")]
fn a_widget_that_cannot_be_drawn_keeps_its_fallback() {
    let big = std::env::temp_dir().join(format!("oscairn-widget-big-{}", std::process::id()));
    std::fs::create_dir_all(&big).unwrap();
    let mut text = crate::widgets::ADSR.to_string();
    while text.len() <= 16 * 1024 {
        text += "// padding, as a long widget's would be\n";
    }
    std::fs::write(big.join("adsr.slint"), text).unwrap();
    let cases: [(&Path, &str, &str, u32, &str); 5] = [
        (&fixtures(), "broken.slint", "Broken", 1, "nothing"),
        (&big, "adsr.slint", "Adsr", 1, "larger than 16384 bytes"),
        (&fixtures(), "many.slint", "Many", 1, "more than 1000"),
        (&fixtures(), "slow.slint", "Slow", 1, "a frame took"),
        (&fixtures(), "adsr.slint", "Adsr", 2, "widget API version 2 is not supported"),
    ];
    for (folder, file, component, api, why) in cases {
        let mut s = Screen::sized(1280, 720);
        open(&mut s, folder, "1.0", layout(file, component, api), true);
        idle(&mut s);
        assert!(stops(&s.ui).is_empty(), "{file} api {api}: not drawn");
        assert!(tiles(&s.ui).iter().any(|t| t.kind == 1 && t.name == "Attack"), "{file} api {api}: its fallback is");
        let message = s.ui.global::<crate::GridState>().get_message().to_string();
        assert!(message.contains(why), "{file} api {api}: {message}");
        assert!(widgets::cached().is_empty(), "{file}: nothing kept");
    }
    std::fs::remove_dir_all(big).unwrap();
}

/// Compiled definitions are kept per plugin version (and id, file digest, host build), at most eight, the least
/// recently used dropped first; a definition dropped frees its memory (RFC 0051, Device cost).
#[test]
#[cfg(feature = "widgets")]
fn the_cache_keeps_eight_the_least_recently_used_out() {
    let mut s = Screen::sized(1280, 720);
    let version = |v: usize| format!("1.{v}");
    let p = open(&mut s, &fixtures(), &version(0), layout("adsr.slint", "Adsr", 1), false);
    idle(&mut s);
    drop(p);
    let at = |s: &mut Screen, v: usize| {
        let p = open_kept(s, &version(v));
        idle(s);
        assert_eq!(stops(&s.ui).len(), 4, "version {v} drawn");
        p
    };
    for v in 1..8 {
        at(&mut s, v);
    }
    let versions = || widgets::cached().iter().map(|k| k.version.clone()).collect::<Vec<_>>();
    assert_eq!(versions().len(), widgets::CACHED);
    at(&mut s, 0); // used again: the most recent
    at(&mut s, 8);
    let kept = versions();
    assert_eq!(kept.len(), widgets::CACHED, "{kept:?}");
    assert!(!kept.contains(&version(1)), "the least recently used went: {kept:?}");
    assert!(kept.contains(&version(0)), "the one used again stays: {kept:?}");
    let digests: std::collections::HashSet<u64> = widgets::cached().iter().map(|k| k.digest).collect();
    assert_eq!(digests.len(), 1, "the same file");
}

#[cfg(feature = "widgets")]
/// `open` without forgetting what the runtime has compiled.
fn open_kept(s: &mut Screen, version: &str) -> Page {
    let p: Page = Rc::new(RefCell::new(crate::params::Screen::new(&s.ui)));
    {
        let mut q = p.borrow_mut();
        q.open(3, "Synth");
        q.set_plugin("org.example.synth", version, Some(fixtures()));
        q.set_layouts(vec![layout("adsr.slint", "Adsr", 1)]);
        q.shown();
        q.reply(Request::List, Ok(list()));
    }
    let c = p.clone();
    s.ui.global::<crate::GridState>().on_resized(move || c.borrow_mut().shown());
    s.frame();
    p.borrow_mut().shown();
    s.frame();
    p
}

/// The host's file loader serves the widget's own folder and the library only: no path out of the folder, no file of
/// another's, no component name that would write the host's own file.
#[test]
#[cfg(feature = "widgets")]
fn the_loader_serves_only_the_folder_and_the_library() {
    let _s = Screen::new();
    let root = std::env::temp_dir().join(format!("oscairn-widget-loader-{}", std::process::id()));
    std::fs::create_dir_all(root.join("plugin/Layouts")).unwrap();
    std::fs::write(root.join("secret.slint"), "export component Secret inherits Rectangle {}\n").unwrap();
    std::fs::write(root.join("plugin/Layouts/peek.slint"), "import { Secret } from \"../../secret.slint\";\nexport component Peek inherits Secret {}\n").unwrap();
    let e = widgets::compile_widget(&root.join("plugin/Layouts"), "peek.slint", "Peek").err().expect("refused");
    assert!(e.contains("outside the widget's folder"), "{e}");
    let e = widgets::compile_widget(&root.join("plugin/Layouts"), "peek.slint\"; import \"x", "Peek").err().expect("refused");
    assert!(e.contains("characters"), "{e}");
    assert!(widgets::compile_widget(&fixtures(), "adsr.slint", "Adsr").is_ok(), "its own folder and the library");
    std::fs::remove_dir_all(root).unwrap();
}

/// Without the `widgets` feature (or before the shell is idle) a layout's widget is its fallback, and the page works.
#[test]
fn a_widget_is_its_fallback_until_drawn() {
    let mut s = Screen::sized(1280, 720);
    let p = open(&mut s, &fixtures(), "1.0", layout("adsr.slint", "Adsr", 1), true);
    assert!(stops(&s.ui).is_empty());
    assert_eq!(tiles(&s.ui).iter().map(|t| (t.name.to_string(), t.kind)).collect::<Vec<_>>(), [("Attack".to_string(), 1), ("Level".to_string(), 1)]);
    p.borrow_mut().act(Action::Move { pane: None, by: 1 });
    assert_eq!(cursor(&s.ui).as_deref(), Some("Attack"));
}
