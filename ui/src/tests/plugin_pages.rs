// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Sampler's and the VA's layout files drawn with their parameters (#430): the Sampler's Elements page (32 drawbars,
//! two rows of 16) and the VA's Oscillators page (a list for each wave) in Part Edit at the FANTOM's size, in
//! target/screens as plugin-pages-*.png.
//!
//! `ui/tests/fixtures/sampler-layout.json` and `va-layout.json` are copies of oscairn/sampler's and oscairn/va's
//! `Layouts/`; `sampler-params.json` and `va-params.json` their `params.list` as each one's docs/parameters.md lists it.

use super::tab_placement::{fixture, open_with, FANTOM};
use super::*;

fn list(name: &str) -> serde_json::Value {
    serde_json::from_str(&fixture(name)).unwrap()
}

/// A layout fixture with its least screen lowered to the FANTOM's pane (the files ask 960 x 540 today; the plugins lower it).
fn layout(name: &str) -> String {
    let mut l: serde_json::Value = serde_json::from_str(&fixture(name)).unwrap();
    l["screen"]["min"] = json!({"width": 640, "height": 360});
    l.to_string()
}

/// The pixels of the page's area (Part Edit's pane) that differ between two pictures.
fn differ(a: &Screen, b: &Screen) -> usize {
    let k = a.scale;
    let (x0, x1) = ((a.ui.get_grid_x() * k) as usize, ((a.ui.get_grid_x() + a.ui.get_grid_width()) * k) as usize);
    (0..a.h).flat_map(|y| (x0..x1.min(a.w)).map(move |x| y * a.w + x)).filter(|&i| a.pixels[i] != b.pixels[i]).count()
}

// A drawbar 16 to a row at the FANTOM's size is about 38 logical px wide: its value under it is still read, not cut to
// "...". The page drawn with every element level saying "0.000" and then "0.001" (the Sampler's own form) differs under
// the drawbars; values cut before their last digit would draw the same.
#[test]
fn a_sixteen_wide_drawbar_row_shows_its_values_at_the_fantoms_size() {
    let params = list("sampler-params.json");
    let shown = |text: &'static str| {
        let (mut s, mut p) = open_with(&params, vec![layout("sampler-layout.json")], FANTOM, true, &move |id, v| if (27..=58).contains(&id) { text.into() } else { format!("{v}") });
        p.show_page(1);
        s.frame();
        let drawbars = s.ui.global::<crate::GridState>().get_tiles().iter().filter(|t| t.kind == 8).count();
        assert_eq!(drawbars, 32, "the Elements page");
        s
    };
    let (zero, one) = (shown("0.000"), shown("0.001"));
    assert!(differ(&zero, &one) >= 32, "every drawbar's value is drawn: {} pixels differ", differ(&zero, &one));
}

// A layout's list says the value as the plugin's text has it: the VA's wave named (a plugin whose texts name its waves),
// not its number.
#[test]
fn a_list_shows_the_plugins_value_text() {
    const WAVES: [&str; 5] = ["Saw", "Saw 2", "Pulse", "Triangle", "Sine"];
    let (s, _p) = open_with(&list("va-params.json"), vec![layout("va-layout.json")], FANTOM, true, &|id, v| if (40..=42).contains(&id) { WAVES[v as usize].into() } else { format!("{v}") });
    let wave = s.ui.global::<crate::GridState>().get_tiles().iter().find(|t| t.name == "Wave").unwrap();
    assert_eq!((wave.kind, wave.value.as_str()), (4, "Saw"));
}

// Pictures of the two pages as the plugins' value texts give them: the Sampler writes a stepped value as a whole number
// and any other with three decimals; the VA a stepped one or a box destination (every control on this page) as a whole
// number, and today its waves as numbers too.
#[test]
fn plugin_page_pictures() {
    let sampler = list("sampler-params.json");
    let stepped: Vec<u32> = sampler["parameters"].as_array().unwrap().iter().filter(|q| q["stepped"] == true).map(|q| q["id"].as_u64().unwrap() as u32).collect();
    let sampler_text = move |id: u32, v: f64| if stepped.contains(&id) { format!("{v:.0}") } else { format!("{v:.3}") };
    picture("sampler-elements", &sampler, "sampler-layout.json", 1, &sampler_text);
    picture("va-oscillators", &list("va-params.json"), "va-layout.json", 0, &|_, v| format!("{v:.0}"));
}

fn picture(name: &str, params: &serde_json::Value, file: &str, page: i32, text: &dyn Fn(u32, f64) -> String) {
    let (mut s, mut p) = open_with(params, vec![layout(file)], FANTOM, true, text);
    p.show_page(page);
    s.frame();
    png(&s, &format!("plugin-pages-{name}-fantom"));
}

/// A page of knobs, one to a column of `names.len()`, every value saying `text`, at the FANTOM's size in Part Edit.
fn knobs(names: &[&str], text: &'static str) -> Screen {
    let params: Vec<serde_json::Value> = names
        .iter()
        .enumerate()
        .map(|(k, n)| json!({"id": k + 1, "name": n, "module": format!("M{k}"), "field": "", "index": 0, "minimum": 0.0, "maximum": 1.0, "defaultValue": 0.5, "stepped": false, "flags": 0, "widget": "auto", "priority": 0, "group": 0}))
        .collect();
    let elements: Vec<serde_json::Value> =
        (0..names.len()).map(|k| json!({"element": "knob", "parameter": {"module": format!("M{k}"), "field": "", "index": 0}, "place": {"x": k, "y": 0, "w": 1, "h": 2}})).collect();
    let layout = json!({"format": "oscairn.layout", "version": 1, "screen": {"mode": "full", "min": {"width": 640, "height": 360}, "grid": {"columns": names.len(), "rows": 8}},
        "pages": [{"id": "main", "title": "Main", "elements": elements}]})
    .to_string();
    open_with(&json!({ "parameters": params }), vec![layout], FANTOM, true, &move |_, _| text.into()).0
}

/// The pixels that differ between two pictures in each of `n` equal columns of the page's area.
fn differ_by_column(a: &Screen, b: &Screen, n: usize) -> Vec<usize> {
    let k = a.scale;
    let (x0, x1) = ((a.ui.get_grid_x() * k) as usize, ((a.ui.get_grid_x() + a.ui.get_grid_width()) * k) as usize);
    let w = (x1.min(a.w) - x0) / n;
    (0..n).map(|c| (0..a.h).flat_map(|y| (x0 + c * w..x0 + (c + 1) * w).map(move |x| y * a.w + x)).filter(|&i| a.pixels[i] != b.pixels[i]).count()).collect()
}

// A knob too narrow for its name and value side by side (twelve to a row at the FANTOM's size, as oscairn/effects' pages
// can be) says its value under the knob: "0.80" is read, not cut to "0..." or "0.8...". The page drawn with every value
// "0.80" and then "0.81" differs in every knob's column; a value cut before its last digit would draw the same.
#[test]
fn a_knobs_value_beside_a_short_name_is_not_cut() {
    let names = ["Mix", "Time", "Fdbk", "Tone", "Size", "Damp", "Rate", "Depth", "Wet", "Dry", "Lo", "Hi"];
    let (a, b) = (knobs(&names, "0.80"), knobs(&names, "0.81"));
    png(&a, "plugin-pages-knob-values-fantom");
    let d = differ_by_column(&a, &b, names.len());
    assert!(d.iter().all(|&n| n > 0), "every knob's value is drawn whole: {d:?} pixels differ by column");
}

// A knob's tile is laid out by its name and its width, not its value (#702 review): turning a knob from "1" to
// "-12.5 dB" does not cut its name. Six knobs with long names to a row: the names drawn and then with their last
// letter changed differ in every column, with either value.
#[test]
fn a_knobs_name_stays_whole_whatever_its_value_says() {
    let names = ["Feedback", "Modulation", "Resonance", "Brightness", "Character", "Spread"];
    let other: Vec<String> = names.iter().map(|n| format!("{}x", &n[..n.len() - 1])).collect();
    let other: Vec<&str> = other.iter().map(|n| n.as_str()).collect();
    for value in ["1", "-12.5 dB"] {
        let (a, b) = (knobs(&names, value), knobs(&other, value));
        png(&a, &format!("plugin-pages-knob-names-{}-fantom", if value == "1" { "short" } else { "long" }));
        let d = differ_by_column(&a, &b, names.len());
        assert!(d.iter().all(|&n| n > 0), "every name is drawn whole with the value {value:?}: {d:?} pixels differ by column");
    }
}
