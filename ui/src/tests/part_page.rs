// SPDX-License-Identifier: AGPL-3.0-or-later
//! The PART page (#531) on the shell through the fake engine: the part's settings drawn from the host's layout file
//! (ui/layouts/part.json) by the plugin pages' renderer, tabs along the bottom of the pane (Main, Input, Output,
//! Voices, Key), each control sending the request the Part settings list sends.

use super::*;

use crate::{EditState, GridState};

/// Answers as the engine would, and the methods and params asked in `saw`.
fn serve(f: &mut Fixture, graph: &serde_json::Value, saw: &mut Vec<(String, serde_json::Value)>) {
    let start = saw.len();
    while let Some(r) = f.engine.try_request(std::time::Duration::from_millis(30)) {
        assert!(saw.len() - start < 300, "the shell asks without end: {:?}", &saw[saw.len() - 5..]);
        let method = r["method"].as_str().unwrap_or_default().to_string();
        saw.push((method.clone(), r["params"].clone()));
        let result = match method.as_str() {
            "performance.info" => json!({"id": "p1", "name": "Grand", "unsaved": false}),
            "graph.get" => graph.clone(),
            "edit.history" => json!({"undo": "", "redo": ""}),
            "params.list" => super::pages::param_list(),
            "params.get" => json!({"values": []}),
            "params.text" => json!({"text": "t"}),
            "window.info" => json!({"available": false}),
            "session.status" => json!({"midiInputs": [{"source": 1, "name": "FANTOM", "kind": "usb", "port": 0}], "midiOutputs": [], "failures": []}),
            "harmony.get" => json!({"key": {"root": 0, "scale": [0, 2, 4, 5, 7, 9, 11], "name": "Major"}, "parts": [], "scales": ["Major", "Minor"]}),
            "parts.meters" | "wires.meters" => json!({"meters": []}),
            "library.query" => json!({"items": [], "total": 0}),
            _ => json!({}),
        };
        f.reply(&r, json!({"result": result}));
    }
}

/// The tiles shown: (name, value, the cursor is on it).
fn tiles(ui: &Shell) -> Vec<(String, String, bool)> {
    ui.global::<GridState>().get_tiles().iter().map(|t| (t.name.to_string(), t.value.to_string(), t.cursor)).collect()
}

fn pages(ui: &Shell) -> (Vec<String>, i32) {
    let g = ui.global::<GridState>();
    (g.get_pages().iter().map(|p| p.to_string()).collect(), g.get_page())
}

fn open(name: &str) -> (Fixture, serde_json::Value, Vec<(String, serde_json::Value)>) {
    let graph = super::part::part_graph();
    let mut f = super::bar::play_on_the_shell(name, json!({"id": "p1", "name": "Grand", "unsaved": false}), graph.clone());
    let mut saw = Vec::new();
    serve(&mut f, &graph, &mut saw);
    f.screen.ui.global::<crate::PlayState>().invoke_part_tapped(0);
    serve(&mut f, &graph, &mut saw);
    f.screen.frame();
    (f, graph, saw)
}

// Pictures: each tab at the keyboard's 1280x720 at 1.55 and a desktop window, in target/screens as part-page-*.png.
#[test]
fn part_page_pictures() {
    let (mut f, graph, mut saw) = open("part-page-pics");
    let ui = f.screen.ui.clone_strong();
    for (window, (w, h, scale)) in [("fantom", (1280, 720, 1.55f32)), ("desktop", (1600, 1000, 1.))] {
        f.screen.resize(w, h);
        f.screen.set_scale(scale);
        for (k, tab) in ["main", "input", "output", "voices", "key"].iter().enumerate() {
            ui.global::<GridState>().invoke_show_page(k as i32);
            serve(&mut f, &graph, &mut saw);
            f.screen.frame();
            f.screen.frame();
            png(&f.screen, &format!("part-page-{window}-{tab}"));
        }
        ui.global::<GridState>().invoke_show_page(0);
    }
    assert_eq!(pages(&ui).0, ["Main", "Input", "Output", "Voices", "Key"]);
}

/// The PART page by the dial alone: the cursor moved on until it is on the tile `tile`, pressed, and for a list the choice
/// `choice` reached and pressed. `step` sends a move ("move") or a press ("confirm") as the test sends them.
pub fn choose(ui: &Shell, tile: &str, choice: &str, step: &mut dyn FnMut(&str, i64)) {
    let on = |ui: &Shell| ui.global::<GridState>().get_tiles().iter().find(|t| t.cursor).map(|t| t.name.to_string());
    for _ in 0..60 {
        if on(ui).as_deref() == Some(tile) {
            break;
        }
        step("move", 1);
    }
    assert_eq!(on(ui).as_deref(), Some(tile), "the dial reaches {tile} on the PART page");
    step("confirm", 1);
    if choice.is_empty() {
        return;
    }
    let at = |ui: &Shell| {
        let g = ui.global::<GridState>();
        g.get_list_open() && g.get_list().row_data(g.get_list_cursor().max(0) as usize).is_some_and(|c| c == choice)
    };
    for _ in 0..40 {
        if at(ui) {
            break;
        }
        step("move", 1);
    }
    assert!(at(ui), "the dial reaches {choice} in {tile}'s list");
    step("confirm", 1);
}

/// `choose`'s step by the shell's actions: the dial, and a press.
pub fn by_actions(key: &str, by: i64) {
    shell::act(if key == "move" { Action::Move { pane: None, by: by as i32 } } else { Action::Confirm(None) });
}

/// The tile named `name` on the page shown.
fn tile(ui: &Shell, name: &str) -> (usize, crate::GridTile) {
    ui.global::<GridState>().get_tiles().iter().enumerate().find(|(_, t)| t.name == name).unwrap_or_else(|| panic!("no tile {name}: {:?}", tiles(ui)))
}

/// The requests asked since `from`, by method.
fn asked(saw: &[(String, serde_json::Value)], from: usize, method: &str) -> Vec<serde_json::Value> {
    saw[from..].iter().filter(|(m, _)| m == method).map(|(_, p)| p.clone()).collect()
}

// The PART page without touch: from Home by panel moves only (the device's dial, its press and EXIT), a part's page,
// where the dial stops on every tile of every tab the page declares, a press on each does what its kind does (a value
// is changed until the next press, a range's low end then its high, a switch flips and is flipped back with its
// request, a list opens and a press keeps its value), the tabs along the bottom come after the tiles, and the Name's
// Remove part chosen twice removes the part.
#[test]
fn part_page_by_the_dial_and_buttons() {
    let graph = super::part::part_graph();
    let mut f = Fixture::on("part-page-dial", Some("fantom-07"));
    f.engine.answer(); // session.hello
    f.pump();
    let ui = f.screen.ui.clone_strong();
    let mut saw = Vec::new();
    serve(&mut f, &graph, &mut saw);
    let mut total = std::collections::BTreeMap::<String, i64>::new();
    let mut nav = |f: &mut Fixture, saw: &mut Vec<(String, serde_json::Value)>, key: &str, by: i64| {
        *total.entry(key.into()).or_default() += by;
        f.navigation(json!(total.clone()));
        serve(f, &graph, saw);
    };
    nav(&mut f, &mut saw, "move", 0); // the first read is only a baseline
    nav(&mut f, &mut saw, "move", 1); // the Performance tile
    nav(&mut f, &mut saw, "confirm", 1);
    assert_eq!(ui.get_screen(), 3, "Home's Performance tile opens Play");
    nav(&mut f, &mut saw, "move:1", 1);
    nav(&mut f, &mut saw, "confirm:1", 1);
    assert_eq!((ui.get_screen(), title(&ui)), (7, "Part 1 · Keys".to_string()), "a press on a part opens its PART page");
    assert_eq!(pages(&ui), (vec!["Main".to_string(), "Input".into(), "Output".into(), "Voices".into(), "Key".into()], 0));
    let cursor = |ui: &Shell| ui.global::<GridState>().get_tiles().iter().position(|t| t.cursor);
    let mut visited: Vec<String> = Vec::new();
    for page in 0..5 {
        let declared = ui.global::<GridState>().get_tiles().row_count();
        assert!(declared > 0, "page {page} declares no tiles");
        if page == 0 {
            nav(&mut f, &mut saw, "move", 1); // the first move shows the cursor on the first tile
        } else {
            // From its tab, back past the first tab onto the last tile, then back to the first.
            for _ in 0..page + declared {
                nav(&mut f, &mut saw, "move", -1);
            }
        }
        assert_eq!(cursor(&ui), Some(0), "page {page}: the dial at the first tile");
        let mut here = 0;
        while let Some(at) = cursor(&ui) {
            let t = ui.global::<GridState>().get_tiles().row_data(at).unwrap();
            let name = t.name.to_string();
            let from = saw.len();
            match t.kind {
                // A switch flips, with its request, and flips back.
                3 => {
                    let was = t.value.to_string();
                    nav(&mut f, &mut saw, "confirm", 1);
                    assert_ne!(tile(&ui, &name).1.value.to_string(), was, "{name}: a press flips it");
                    let method = match name.as_str() {
                        "Power" => "graph.enable",
                        "Mute" => "parts.level",
                        "Solo" => "parts.solo",
                        _ => "wires.enable",
                    };
                    assert_eq!(asked(&saw, from, method).len(), 1, "{name}: {method} sent");
                    nav(&mut f, &mut saw, "confirm", 1);
                    assert_eq!(tile(&ui, &name).1.value.to_string(), was, "{name}: and back");
                }
                // A list opens on its value; a press keeps it, asking nothing.
                4 => {
                    nav(&mut f, &mut saw, "confirm", 1);
                    assert!(ui.global::<GridState>().get_list_open(), "{name}: a press opens its list");
                    nav(&mut f, &mut saw, "confirm", 1);
                    assert!(!ui.global::<GridState>().get_list_open(), "{name}: a press closes it");
                    assert!(saw[from..].iter().all(|(m, _)| !m.starts_with("parts.") && m != "harmony.set"), "{name}: its own value kept, nothing sent: {:?}", &saw[from..]);
                }
                // A value: changed until the next press (a range's low end, then its high).
                kind => {
                    assert!([0, 5, 9].contains(&kind), "{name}: a kind the walk knows ({kind})");
                    nav(&mut f, &mut saw, "confirm", 1);
                    assert!(tile(&ui, &name).1.editing, "{name}: a press starts the change");
                    if kind == 5 {
                        nav(&mut f, &mut saw, "confirm", 1);
                        assert_eq!(tile(&ui, &name).1.part, 1, "{name}: the second press, the high end");
                    }
                    nav(&mut f, &mut saw, "confirm", 1);
                    assert!(!tile(&ui, &name).1.editing, "{name}: the last press ends it");
                }
            }
            visited.push(format!("{page}:{name}"));
            here += 1;
            nav(&mut f, &mut saw, "move", 1);
            if cursor(&ui) == Some(at) {
                break;
            }
        }
        assert_eq!(here, declared, "page {page}: the dial visited every tile it declares: {visited:?}");
        // Past the last tile: the tabs along the bottom, on the page shown; the next one opened by a press.
        let strip = ui.global::<GridState>().get_page_cursor();
        assert_eq!(strip, page as i32, "page {page}: after the last tile the cursor is on its tab");
        if page < 4 {
            nav(&mut f, &mut saw, "move", 1);
            nav(&mut f, &mut saw, "confirm", 1);
            assert_eq!(pages(&ui).1, page as i32 + 1, "a press on the next tab opens it");
        }
    }
    eprintln!("visited {visited:?}");
    // Remove part: the Name's Remove part, chosen twice.
    let from = saw.len();
    for _ in 0..4 {
        nav(&mut f, &mut saw, "move", -1);
    }
    nav(&mut f, &mut saw, "confirm", 1);
    assert_eq!(pages(&ui).1, 0, "back on Main");
    let declared = ui.global::<GridState>().get_tiles().row_count();
    let step = &mut |key: &str, by: i64| nav(&mut f, &mut saw, key, by);
    for _ in 0..declared {
        step("move", -1); // from Main's tab onto its last tile, then back to its first
    }
    choose(&ui, "Name", "Remove part…", step);
    assert_eq!(tile(&ui, "Name").1.value.as_str(), "Remove part? Choose it again");
    choose(&ui, "Name", "Remove part…", step);
    assert_eq!(asked(&saw, from, "parts.remove"), [json!({"part": 10})]);
    assert_eq!(ui.get_screen(), 3, "the part removed, the shell back on Play");
}

// The PART page by touch and from the engine: taps and drags send the Part settings list's requests (pan, mute, solo,
// a pedal's receive, a transpose and an octave, the keys, a send, the output, the key), a refusal is said on the page,
// the engine's graph.changed and controls.changed show, Rename goes by the on-screen keyboard, and Back goes to Play.
#[test]
fn part_page_by_touch_and_from_the_engine() {
    let (mut f, graph, mut saw) = open("part-page-touch");
    let ui = f.screen.ui.clone_strong();
    let g = ui.global::<GridState>();
    assert_eq!((ui.get_screen(), title(&ui)), (7, "Part 1 · Keys".to_string()));
    assert_eq!(tile(&ui, "Range").1.value.as_str(), "C2–C7");
    assert_eq!(tile(&ui, "Level").1.value.as_str(), "−6.0 dB");
    assert_eq!((tile(&ui, "Transpose").1.value.as_str(), tile(&ui, "Octave").1.value.as_str()), ("0", "−1"), "−12 is an octave down");
    // A tap on a switch flips it.
    let from = saw.len();
    g.invoke_tap(tile(&ui, "Mute").0 as i32, 0);
    serve(&mut f, &graph, &mut saw);
    assert_eq!(asked(&saw, from, "parts.level"), [json!({"part": 10, "level": 0.5, "mute": true})]);
    // A refusal is said on the page.
    let from = saw.len();
    g.invoke_tap(tile(&ui, "Solo").0 as i32, 0);
    let r = loop {
        let r = f.engine.request();
        if r["method"] == "parts.solo" {
            break r;
        }
        f.reply(&r, json!({"result": {}}));
    };
    f.reply(&r, json!({"error": {"code": -32602, "message": "no such part"}}));
    serve(&mut f, &graph, &mut saw);
    assert_eq!(g.get_message().as_str(), "The engine refused: no such part");
    let _ = from;
    // The steppers' plus: a semitone up (−11), then an octave up (+1: 0 and +1 make +1).
    let from = saw.len();
    g.invoke_tap(tile(&ui, "Transpose").0 as i32, 1);
    serve(&mut f, &graph, &mut saw);
    assert_eq!(asked(&saw, from, "parts.input").last().unwrap()["input"]["zones"][0]["transpose"], json!(-11));
    g.invoke_tap(tile(&ui, "Octave").0 as i32, 1);
    serve(&mut f, &graph, &mut saw);
    assert_eq!(asked(&saw, from, "parts.input").last().unwrap()["input"]["zones"][0]["transpose"], json!(1));
    assert_eq!((tile(&ui, "Transpose").1.value.as_str(), tile(&ui, "Octave").1.value.as_str()), ("+1", "0"));
    // The range's low end dragged to the far left: the lowest key, C-1; the high end kept.
    let from = saw.len();
    let range = tile(&ui, "Range").0 as i32;
    g.invoke_grab(range, 0);
    g.invoke_drag(range, 0, 0.);
    g.invoke_release(range);
    f.screen.frame();
    serve(&mut f, &graph, &mut saw);
    assert_eq!(asked(&saw, from, "parts.input").last().expect("the range dragged")["input"]["zones"][0]["keys"], json!([0, 96]));
    assert_eq!(tile(&ui, "Range").1.value.as_str(), "C-1–C7");
    // Input: the sostenuto pedal to None, from its list by touch.
    g.invoke_show_page(1);
    let from = saw.len();
    g.invoke_tap(tile(&ui, "Sostenuto pedal").0 as i32, 0);
    assert!(g.get_list_open());
    g.invoke_choose(1);
    serve(&mut f, &graph, &mut saw);
    assert_eq!(asked(&saw, from, "parts.input").last().unwrap()["input"]["receive"], json!({"sustain": "none", "sostenuto": "none"}));
    // Plays from: a device ticked in its list (the Any device row first, then the kinds, then FANTOM).
    let from = saw.len();
    g.invoke_tap(tile(&ui, "Plays from").0 as i32, 0);
    let list: Vec<String> = g.get_list().iter().map(|s| s.to_string()).collect();
    assert_eq!(list[..2], ["Any device".to_string(), "✓ Any device".into()], "{list:?}");
    let fantom = list.iter().position(|l| l == "FANTOM").expect("the connected input is offered");
    g.invoke_choose(fantom as i32);
    serve(&mut f, &graph, &mut saw);
    assert_eq!(asked(&saw, from, "parts.input").last().unwrap()["input"]["devices"], json!([{"kind": "usbNamed", "port": 0, "pattern": "FANTOM", "match": "equals"}]));
    assert_eq!(tile(&ui, "Plays from").1.value.as_str(), "FANTOM");
    // Output: the send to Reverb dragged to silence removes it; Plays to the Reverb bus.
    g.invoke_show_page(2);
    let from = saw.len();
    let send = tile(&ui, "Send to Reverb").0 as i32;
    g.invoke_grab(send, 0);
    g.invoke_drag(send, 0, 0.);
    g.invoke_release(send);
    f.screen.frame();
    serve(&mut f, &graph, &mut saw);
    assert_eq!(asked(&saw, from, "parts.send").last().unwrap(), &json!({"part": 10, "bus": 12}));
    g.invoke_tap(tile(&ui, "Plays to").0 as i32, 0);
    g.invoke_choose(1);
    serve(&mut f, &graph, &mut saw);
    assert_eq!(asked(&saw, from, "parts.output"), [json!({"part": 10, "bus": 12})]);
    // Voices: notes at once from the list; Key: a root of its own, and then its scale shows.
    g.invoke_show_page(3);
    let from = saw.len();
    g.invoke_tap(tile(&ui, "Notes at once").0 as i32, 0);
    g.invoke_choose(4); // any, 1, 2, 3, 4
    serve(&mut f, &graph, &mut saw);
    assert_eq!(asked(&saw, from, "parts.input").last().unwrap()["input"]["maxNotes"], json!(4));
    g.invoke_show_page(4);
    assert!(tiles(&ui).iter().all(|t| t.0 != "Scale"), "no scale while the key is the Performance's");
    let from = saw.len();
    g.invoke_tap(tile(&ui, "Key").0 as i32, 0);
    g.invoke_choose(3); // the Performance's, C, C♯, D
    serve(&mut f, &graph, &mut saw);
    assert_eq!(asked(&saw, from, "harmony.set"), [json!({"part": 10, "key": {"root": 2, "scale": "Major"}})]);
    assert_eq!(tile(&ui, "Scale").1.value.as_str(), "Major", "a key of its own shows its scale");
    // The engine's graph.changed and controls.changed show.
    let mut changed = graph.clone();
    changed["parts"][0]["name"] = json!("Stage");
    changed["parts"][0]["input"]["maxNotes"] = json!(8);
    f.engine.send(&format!("{}\n", json!({"jsonrpc": "2.0", "method": "graph.changed", "params": {"revision": 5}})));
    f.pump();
    serve(&mut f, &changed, &mut saw);
    g.invoke_show_page(3);
    assert_eq!(tile(&ui, "Notes at once").1.value.as_str(), "8");
    g.invoke_show_page(0);
    assert_eq!(tile(&ui, "Name").1.value.as_str(), "Stage");
    f.engine.send(&format!("{}\n", json!({"jsonrpc": "2.0", "method": "controls.changed", "params": {"parts": [{"part": 10, "level": 0.25, "mute": false}], "master": {"level": 1.0, "pan": 0.0}}})));
    f.pump();
    assert_eq!(tile(&ui, "Level").1.value.as_str(), "−12.0 dB");
    // Rename: the Name's Rename opens the keyboard; Done sends parts.name and the commit.
    let from = saw.len();
    shell::set_text_on_screen(true);
    g.invoke_tap(tile(&ui, "Name").0 as i32, 0);
    g.invoke_choose(1);
    let keys = ui.global::<crate::KeyboardState>();
    assert!(keys.get_open());
    assert_eq!(keys.get_before().as_str(), "Stage", "the caret after the name");
    keys.invoke_pressed(14); // p
    shell::act(Action::End(1));
    shell::act(Action::Confirm(None)); // Done
    serve(&mut f, &changed, &mut saw);
    assert_eq!(asked(&saw, from, "parts.name"), [json!({"part": 10, "name": "Stagep"})]);
    assert!(!asked(&saw, from, "graph.commit").is_empty());
    // Sound: Load sound opens the chooser, whose Back is the PART page.
    g.invoke_tap(tile(&ui, "Sound").0 as i32, 0);
    g.invoke_choose(1);
    serve(&mut f, &changed, &mut saw);
    assert_eq!(ui.get_screen(), 6, "Load sound: the sound chooser");
    ui.global::<crate::Bar>().invoke_back_tapped();
    serve(&mut f, &changed, &mut saw);
    assert_eq!(ui.get_screen(), 7);
    // Back (touch): the column, then Play.
    ui.global::<crate::Bar>().invoke_back_tapped();
    assert!(ui.global::<EditState>().get_column_focus());
    ui.global::<crate::Bar>().invoke_back_tapped();
    assert_eq!(ui.get_screen(), 3);
}

// A performance instrument: with the PART page open and nothing happening, it asks nothing and draws nothing; a status
// that says what the last said costs neither.
#[test]
fn part_page_at_rest_costs_no_request_and_no_frame() {
    let (mut f, graph, mut saw) = open("part-page-idle");
    assert_eq!(f.screen.ui.get_screen(), 7);
    let status = json!({"cpuLoad": 0.42, "audioDevice": "null", "sampleRate": 48000});
    f.engine.send(&format!("{}\n", json!({"jsonrpc": "2.0", "method": "status", "params": status})));
    f.pump();
    for _ in 0..3 {
        slint::platform::update_timers_and_animations();
        serve(&mut f, &graph, &mut saw);
    }
    f.screen.frame();
    f.screen.frame();
    assert_eq!(f.screen.frame(), None, "nothing is drawn at rest");
    f.engine.send(&format!("{}\n", json!({"jsonrpc": "2.0", "method": "status", "params": status})));
    f.pump();
    assert!(f.engine.try_request(std::time::Duration::from_millis(700)).is_none(), "an unchanged status asked for something");
    std::thread::sleep(std::time::Duration::from_millis(1200));
    slint::platform::update_timers_and_animations();
    assert!(f.engine.try_request(std::time::Duration::from_millis(500)).is_none(), "nothing is asked at rest");
    assert_eq!(f.screen.frame(), None, "nothing is drawn at rest");
}

// The host's layout file reads against the PART page's parameters, as a plugin's is read against its own: every element
// resolves (a part with notes in, a bus to send to, a key of its own, and a bus part that takes none), and it has the
// five tabs. A file that did not read would leave the page to the generated editor's list.
#[test]
fn the_part_layout_file_reads_against_the_page_parameters() {
    let s = Screen::new();
    let mut graph = super::part::part_graph();
    graph["parts"][0]["key"] = json!({"root": 2, "scale": [], "name": "Minor"});
    for id in [10, 12] {
        let part = super::part::part_screen(&s, &graph, id);
        let (list, values, _) = part.page();
        let params = crate::params::editor_parameters(crate::grid::parse(&list));
        assert_eq!(params.len(), values.len(), "part {id}: every parameter has its value");
        let layout = crate::plugin_layout::parse(crate::part::PAGE_LAYOUT, &params).unwrap_or_else(|e| panic!("part {id}: {e}"));
        assert_eq!(layout.pages.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["Main", "Input", "Output", "Voices", "Key"]);
        assert_eq!(crate::plugin_layout::pick(&[layout], 826., 380.), Some(0), "it is the page at the FANTOM's pane");
    }
}
