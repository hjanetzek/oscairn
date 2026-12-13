// SPDX-License-Identifier: AGPL-3.0-or-later
//! A layout file's `stepper` and `range` (#531): a whole-number value between a minus and a plus, and
//! one thin lane for a parameter pair. Both work by touch and, without touch, by the cursor, a press
//! and the dial; a stepper's button repeats when held; a range's ends never cross and its text names
//! keys as notes. Pictures at the FANTOM's size (1280x720 at 1.55).

use super::*;
use crate::params::Request;

#[allow(clippy::too_many_arguments)]
fn param(id: u32, name: &str, module: &str, field: &str, index: u64, min: f64, max: f64, default: f64) -> serde_json::Value {
    json!({"id": id, "name": name, "module": module, "field": field, "index": index, "minimum": min, "maximum": max,
        "defaultValue": default, "stepped": true, "flags": 0, "widget": "auto", "priority": 0, "group": 0})
}

fn list() -> serde_json::Value {
    json!({"parameters": [
        param(1, "Transpose", "Part", "", 0, -48., 48., 0.),
        param(2, "Octave", "Part/Keys", "", 0, -4., 4., 0.),
        param(3, "Low key", "Part/Keys", "keyLow", 1, 0., 127., 0.),
        param(4, "High key", "Part/Keys", "keyHigh", 1, 0., 127., 127.),
        param(5, "Low velocity", "Part/Keys", "velocityLow", 1, 1., 127., 1.),
        param(6, "High velocity", "Part/Keys", "velocityHigh", 1, 1., 127., 127.),
    ]})
}

fn reference(module: &str, field: &str, index: u64) -> serde_json::Value {
    json!({"module": module, "field": field, "index": index})
}

/// A part-like page: two steppers and a key and a velocity range, placed at their cells of a 12 by 8 grid.
fn part_layout(mode: &str, min: (u32, u32)) -> String {
    json!({
        "format": "oscairn.layout", "version": 1,
        "screen": {"mode": mode, "min": {"width": min.0, "height": min.1}},
        "pages": [{"id": "part", "title": "Part", "elements": [
            {"element": "stepper", "label": "Transpose", "parameter": reference("Part", "", 0), "place": {"x": 0, "y": 0, "w": 3, "h": 2}},
            {"element": "stepper", "label": "Octave", "parameter": reference("Part/Keys", "", 0), "place": {"x": 3, "y": 0, "w": 3, "h": 2}},
            {"element": "range", "label": "Keys", "parameter": reference("Part/Keys", "keyLow", 1),
                "high": reference("Part/Keys", "keyHigh", 1), "place": {"x": 0, "y": 2, "w": 6, "h": 2}},
            {"element": "range", "label": "Velocity", "parameter": reference("Part/Keys", "velocityLow", 1),
                "high": reference("Part/Keys", "velocityHigh", 1), "place": {"x": 6, "y": 2, "w": 6, "h": 2}}]}]
    })
    .to_string()
}

/// The values a page starts with.
fn values(low_key: f64, high_key: f64, low_velocity: f64, high_velocity: f64) -> serde_json::Value {
    let v = |param: u32, value: f64| json!({"node": 3, "param": param, "value": value});
    json!({"values": [v(1, 0.), v(2, 0.), v(3, low_key), v(4, high_key), v(5, low_velocity), v(6, high_velocity)]})
}

/// The page opened with the shell's grid callbacks handed to it, as the app hands them: a touch on the window
/// reaches this screen, and what it sends is in `p.out`.
fn open(s: &mut Screen) -> std::rc::Rc<std::cell::RefCell<crate::params::Screen>> {
    s.ui.set_screen(7);
    app_theme(s);
    let p = std::rc::Rc::new(std::cell::RefCell::new(crate::params::Screen::new(&s.ui)));
    {
        let mut q = p.borrow_mut();
        q.open(3, "Part");
        q.set_layouts(vec![part_layout("full", (900, 400)), part_layout("compact", (300, 150))]);
        q.shown();
        q.out.clear();
        q.reply(Request::List, Ok(list()));
        q.reply(Request::Values, Ok(values(0., 127., 1., 127.)));
    }
    let g = s.ui.global::<crate::GridState>();
    let tap = p.clone();
    g.on_tap(move |t, stop| tap.borrow_mut().tap(t, stop));
    let grab = p.clone();
    g.on_grab(move |t, part| grab.borrow_mut().grab(t, part));
    let drag = p.clone();
    g.on_drag(move |t, part, n| drag.borrow_mut().drag(t, part, n));
    let release = p.clone();
    g.on_release(move |t| release.borrow_mut().release(t));
    s.frame();
    p.borrow_mut().shown();
    s.frame();
    p.borrow_mut().out.clear();
    p
}

fn sent(out: &mut Vec<crate::params::Out>) -> Vec<(&'static str, serde_json::Value)> {
    std::mem::take(out).into_iter().map(|(_, m, p)| (m, p)).collect()
}

fn tiles(ui: &Shell) -> Vec<crate::GridTile> {
    ui.global::<crate::GridState>().get_tiles().iter().collect()
}

fn tile(ui: &Shell, name: &str) -> crate::GridTile {
    tiles(ui).into_iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no tile {name}"))
}

fn cursor(ui: &Shell) -> Option<String> {
    tiles(ui).into_iter().find(|t| t.cursor).map(|t| t.name.to_string())
}

fn pointer(ui: &Shell, kind: &str, x: f32, y: f32) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let position = slint::LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    ui.window().dispatch_event(match kind {
        "down" => WindowEvent::PointerPressed { position, button },
        "move" => WindowEvent::PointerMoved { position },
        _ => WindowEvent::PointerReleased { position, button },
    });
    if kind == "up" {
        ui.window().dispatch_event(WindowEvent::PointerExited);
    }
}

fn tap(ui: &Shell, x: f32, y: f32) {
    pointer(ui, "down", x, y);
    pointer(ui, "move", x, y);
    pointer(ui, "up", x, y);
}

/// Where a tile's touchable part starts in the window: a coarse sweep for a tap that puts the cursor on
/// `name`, then each edge halved down to a quarter pixel. A stepper's is its control box (its name line
/// takes no touch); a range's is the whole tile.
fn area_origin(ui: &Shell, name: &str, w: f32, h: f32) -> (f32, f32) {
    let hits = |x: f32, y: f32| {
        tap(ui, x, y);
        cursor(ui).as_deref() == Some(name)
    };
    let step = 8.;
    let mut hit = None;
    'sweep: for j in 0..(h / step) as usize {
        for i in 0..(w / step) as usize {
            if hits(i as f32 * step, j as f32 * step) {
                hit = Some((i as f32 * step, j as f32 * step));
                break 'sweep;
            }
        }
    }
    let (hx, hy) = hit.unwrap_or_else(|| panic!("{name} takes a touch: {:?} view {}x{} pages {:?}",
        tiles(ui).iter().map(|t| (t.name.to_string(), t.kind, t.cursor)).collect::<Vec<_>>(),
        ui.global::<crate::GridState>().get_view_width(), ui.global::<crate::GridState>().get_view_height(),
        ui.global::<crate::GridState>().get_pages().iter().map(|p| p.to_string()).collect::<Vec<_>>()));
    let edge = |mut out: f32, mut inside: f32, at: &dyn Fn(f32) -> bool| {
        while (inside - out).abs() > 0.25 {
            let mid = (out + inside) / 2.;
            if at(mid) {
                inside = mid;
            } else {
                out = mid;
            }
        }
        inside
    };
    (edge(hx - step, hx, &|x| hits(x, hy + step)), edge(hy - step, hy, &|y| hits(hx + step, y)))
}

/// A tile's control box as slint/grid.slint lays it out: its top in the tile, its height, and a stepper's button width.
fn control_box(ui: &Shell, t: &crate::GridTile) -> (f32, f32, f32) {
    let theme = ui.global::<crate::Theme>();
    let (pad, narrow, small, touch) = (theme.get_pad(), theme.get_pad_narrow(), theme.get_small(), theme.get_touch());
    let top = narrow + small + narrow;
    let height = touch.min(t.h - top - narrow);
    (top, height, height.min((t.w - 2. * pad) / 3.))
}

/// The value of the last `params.set` for `param`, if there is one.
fn set_value(out: &[(&'static str, serde_json::Value)], param: u64) -> Option<f64> {
    out.iter().rev().find(|o| o.0 == "params.set").and_then(|o| {
        o.1["values"].as_array().and_then(|v| v.iter().find(|v| v["param"] == param)).and_then(|v| v["value"].as_f64())
    })
}

fn sent_page(p: &std::rc::Rc<std::cell::RefCell<crate::params::Screen>>) -> Vec<(&'static str, serde_json::Value)> {
    sent(&mut p.borrow_mut().out)
}

// A stepper steps by its minus and plus (touch), by a press and the dial, stops at its ends, and repeats
// when a button is held. The picture at the FANTOM's size shows both steppers and both ranges.
#[test]
fn a_stepper_steps_by_touch_by_the_dial_and_repeats_when_held() {
    fit_to_window();
    let mut s = Screen::new();
    let ui = &s.ui.clone_strong();
    let p = open(&mut s);
    // The sweep finds the stepper's control box (its name line takes no touch): its left is the tile's plus a
    // pad, its top the control's; back to the tile's own corner.
    let (cx, cy) = area_origin(ui, "Transpose", 640., 720.);
    let t = tile(ui, "Transpose");
    let (top, height, side) = control_box(ui, &t);
    let theme = ui.global::<crate::Theme>();
    let pad = theme.get_pad();
    let (ox, oy) = (cx - pad, cy - top);
    let middle = oy + t.y + top + height / 2.;
    let minus = ox + t.x + pad + side / 2.;
    let plus = ox + t.x + t.w - pad - side / 2.;
    p.borrow_mut().reply(Request::Values, Ok(values(0., 127., 1., 127.)));
    sent_page(&p);
    assert_eq!(tile(ui, "Transpose").value.as_str(), "0", "the reset shows");

    tap(ui, minus, middle);
    assert_eq!(set_value(&sent_page(&p), 1), Some(-1.), "the minus steps down by one");
    tap(ui, plus, middle);
    assert_eq!(set_value(&sent_page(&p), 1), Some(0.), "the plus steps up by one");

    // Without touch: a press lets the dial step the value; the cursor is on the tile the tap chose.
    p.borrow_mut().act(Action::Confirm(None));
    p.borrow_mut().act(Action::Move { pane: None, by: 1 });
    assert_eq!(set_value(&sent_page(&p), 1), Some(1.), "the dial steps the stepper by one");
    p.borrow_mut().act(Action::Cancel(None));

    // The ends: the plus at 48 and the minus at -48 send nothing.
    p.borrow_mut().reply(Request::Values, Ok(json!({"values": [{"node": 3, "param": 1, "value": 48.}]})));
    sent_page(&p);
    tap(ui, plus, middle);
    assert!(sent_page(&p).is_empty(), "the plus at the maximum sends nothing");
    p.borrow_mut().reply(Request::Values, Ok(json!({"values": [{"node": 3, "param": 1, "value": -48.}]})));
    sent_page(&p);
    tap(ui, minus, middle);
    assert!(sent_page(&p).is_empty(), "the minus at the minimum sends nothing");

    // A long press repeats: after 400 ms the button steps on its own, then every 80 ms until let go.
    p.borrow_mut().reply(Request::Values, Ok(json!({"values": [{"node": 3, "param": 1, "value": 0.}]})));
    sent_page(&p);
    pointer(ui, "down", plus, middle);
    std::thread::sleep(std::time::Duration::from_millis(450));
    s.frame();
    std::thread::sleep(std::time::Duration::from_millis(120));
    s.frame();
    let held = sent_page(&p).into_iter().filter(|o| o.0 == "params.set").count();
    assert!(held >= 2, "a held plus repeats: {held} steps");
    // Let go, it stops: no step for the release itself, and none later.
    pointer(ui, "up", plus, middle);
    std::thread::sleep(std::time::Duration::from_millis(200));
    s.frame();
    assert!(sent_page(&p).is_empty(), "a held plus stops when let go");
    // The page left while the plus is held (a button leaves it, the finger stays): the steps stop.
    pointer(ui, "down", plus, middle);
    s.ui.set_screen(0);
    p.borrow_mut().hidden();
    s.frame();
    sent_page(&p);
    std::thread::sleep(std::time::Duration::from_millis(600));
    s.frame();
    assert!(sent_page(&p).is_empty(), "a held plus stops when the page is left");
    pointer(ui, "up", plus, middle);
    s.ui.set_screen(7);
    p.borrow_mut().shown();
    s.frame();
    sent_page(&p);

    // The FANTOM's picture: Transpose 3, Octave -2, keys C-1 to G9, velocities 1 to 127.
    p.borrow_mut().reply(Request::Values, Ok(json!({"values": [
        {"node": 3, "param": 1, "value": 3.}, {"node": 3, "param": 2, "value": -2.},
        {"node": 3, "param": 3, "value": 0.}, {"node": 3, "param": 4, "value": 127.},
        {"node": 3, "param": 5, "value": 1.}, {"node": 3, "param": 6, "value": 127.}]})));
    // At the FANTOM's 1.55 the window is 826 by 464 logical: the compact file, all four elements in view.
    s.set_scale(1.55);
    s.frame();
    p.borrow_mut().shown();
    s.frame();
    assert_eq!(tile(ui, "Keys").value.as_str(), "C-1–G9", "the key range names its ends as notes");
    assert_eq!(tile(ui, "Velocity").value.as_str(), "1 – 127", "the velocity range reads plain numbers");
    png(&s, "widgets-fantom");
    s.set_scale(1.0);
    s.frame();
}

/// A drag from one place to another: down, one move, up.
fn drag(ui: &Shell, from: (f32, f32), to: (f32, f32)) {
    pointer(ui, "down", from.0, from.1);
    pointer(ui, "move", to.0, to.1);
    pointer(ui, "up", to.0, to.1);
}

// A range drags its two ends, never letting the low pass the high, and the dial moves the end a press chose.
#[test]
fn a_range_moves_each_end_by_touch_and_by_the_dial() {
    fit_to_window();
    let mut s = Screen::new();
    let ui = &s.ui.clone_strong();
    let p = open(&mut s);
    let (ox, oy) = area_origin(ui, "Keys", 640., 720.);
    let t = tile(ui, "Keys");
    let (top, height, _) = control_box(ui, &t);
    let theme = ui.global::<crate::Theme>();
    let (pad, reach) = (theme.get_pad(), theme.get_thumb() / 2.);
    let along = t.w - 2. * pad - 2. * reach;
    // The sweep found the Keys tile's own corner (a range's whole tile takes touch); the grid's is its less the tile's.
    let (gx, gy) = (ox - t.x, oy - t.y);
    let at = |norm: f32| (gx + t.x + pad + reach + norm * along, gy + t.y + top + height / 2.);
    p.borrow_mut().reply(Request::Values, Ok(values(0., 127., 1., 127.)));
    sent_page(&p);

    drag(ui, at(0.), at(0.5));
    let low = set_value(&sent_page(&p), 3).expect("the low end dragged to the middle");
    assert!((61. ..= 64.).contains(&low), "the low end dragged to the middle: {low}");
    drag(ui, at(1.), at(0.75));
    let high = set_value(&sent_page(&p), 4).expect("the high end dragged down");
    assert!(high > low && (93. ..= 96.).contains(&high), "the high end dragged down: {high}");
    drag(ui, at(0.), at(1.));
    assert_eq!(set_value(&sent_page(&p), 3), Some(high), "the low end stops at the high");
    drag(ui, at(1.), at(0.));
    assert_eq!(set_value(&sent_page(&p), 4).unwrap_or(high), high, "the high end stops at the low");

    // The dial: a press takes the low end, the next press the high end, and each step moves that end.
    p.borrow_mut().reply(Request::Values, Ok(values(10., 100., 1., 127.)));
    sent_page(&p);
    p.borrow_mut().act(Action::Confirm(None));
    p.borrow_mut().act(Action::Move { pane: None, by: 1 });
    assert_eq!(set_value(&sent_page(&p), 3), Some(11.), "the dial moves the chosen low end");
    p.borrow_mut().act(Action::Confirm(None));
    p.borrow_mut().act(Action::Move { pane: None, by: -1 });
    assert_eq!(set_value(&sent_page(&p), 4), Some(99.), "the dial moves the chosen high end");

    // A velocity range reads plain numbers, and its ends never cross either: with the high at 100, the low dragged
    // to the far end stops at 100.
    p.borrow_mut().reply(Request::Values, Ok(values(0., 127., 1., 100.)));
    sent_page(&p);
    let v = tile(ui, "Velocity");
    let (vtop, vheight, _) = control_box(ui, &v);
    let valong = v.w - 2. * pad - 2. * reach;
    let vat = |norm: f32| (gx + v.x + pad + reach + norm * valong, gy + v.y + vtop + vheight / 2.);
    drag(ui, vat(0.), vat(1.));
    assert_eq!(set_value(&sent_page(&p), 5), Some(100.), "the velocity low end stops at its high");
}
