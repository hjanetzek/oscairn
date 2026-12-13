// SPDX-License-Identifier: AGPL-3.0-or-later
//! Part Edit (#531) on the shell through the fake engine: a part opens from Play with its chain column
//! beside its settings; the dial walks the column and the pane follows (a plugin's page for a plugin);
//! Confirm goes into the pane and Back out to the column, then to Play; the bar switches parts and
//! opens Routing; a plugin's Parameters on the chain screen open Part Edit focused on it.

use super::*;

use crate::EditState;

fn quiet(f: &mut Fixture, graph: &serde_json::Value) {
    while let Some(r) = f.engine.try_request(std::time::Duration::from_millis(30)) {
        let result = match r["method"].as_str().unwrap_or_default() {
            "performance.info" => json!({"id": "p1", "name": "Grand", "unsaved": false}),
            "graph.get" => graph.clone(),
            "edit.history" => json!({"undo": "", "redo": ""}),
            "params.list" => super::pages::param_list(),
            "params.get" => json!({"values": []}),
            "params.text" => json!({"text": "t"}),
            "window.info" => json!({"available": false}),
            "session.status" => json!({"midiInputs": [], "failures": []}),
            "harmony.get" => json!({"key": {"root": 0, "scale": [0, 2, 4, 5, 7, 9, 11], "name": "Major"}, "parts": [], "scales": ["Major", "Minor"]}),
            "parts.meters" | "wires.meters" => json!({"meters": []}),
            "library.query" => json!({"items": [], "total": 0}),
            _ => json!({}),
        };
        f.reply(&r, json!({"result": result}));
    }
}

fn tiles(ui: &Shell) -> Vec<String> {
    ui.global::<EditState>().get_tiles().iter().map(|t| t.name.to_string()).collect()
}

/// (screen, the bar's title, the tile chosen, the column has the dial)
fn at(ui: &Shell) -> (i32, String, String, bool) {
    let e = ui.global::<EditState>();
    let chosen = tiles(ui).get(e.get_chosen() as usize).cloned().unwrap_or_default();
    (ui.get_screen(), title(ui), chosen, e.get_column_focus())
}

fn s(screen: i32, title: &str, chosen: &str, column: bool) -> (i32, String, String, bool) {
    (screen, title.into(), chosen.into(), column)
}

#[test]
fn part_edit_by_buttons_and_the_dial() {
    let graph = super::part::part_graph();
    let mut f = super::bar::play_on_the_shell("part-edit-dial", json!({"id": "p1", "name": "Grand", "unsaved": false}), graph.clone());
    quiet(&mut f, &graph);
    let ui = f.screen.ui.clone_strong();
    // Play: the dial onto the first part's strip, a press opens Part Edit with PART chosen and the dial in its settings.
    shell::act(Action::Move { pane: Some(1), by: 1 });
    shell::act(Action::Confirm(Some(1)));
    quiet(&mut f, &graph);
    assert_eq!(at(&ui), s(4, "Part 1 · Keys", "PART", false));
    assert_eq!(tiles(&ui), ["PART", "Chorus", "Rhodes", "Send to Reverb", "+ Add"], "the chain in signal order, its send, then + Add");
    // The editor's pane starts on the splitter: the Part list moved right by the column, the column's width.
    assert!(ui.get_edit_column_w() > 100. && ui.get_pane_x() == ui.get_edit_column_w() && ui.get_list_x() == ui.get_pane_x());
    assert_eq!(ui.get_pane_width(), 1280. - ui.get_pane_x(), "the pane runs to the right edge");
    // Back: out of the pane to the column; the dial now walks the tiles and the pane follows.
    shell::act(Action::Cancel(None));
    assert_eq!(at(&ui), s(4, "Part 1 · Keys", "PART", true));
    shell::act(Action::Move { pane: None, by: 1 });
    quiet(&mut f, &graph);
    assert_eq!(at(&ui), s(7, "Part 1 · Keys › Chorus", "Chorus", true), "a plugin's tile shows its page");
    assert_eq!(ui.get_grid_x(), ui.get_pane_x(), "the plugin's page is in the pane");
    shell::act(Action::Move { pane: None, by: 1 });
    quiet(&mut f, &graph);
    assert_eq!(at(&ui), s(7, "Part 1 · Keys › Rhodes", "Rhodes", true));
    // Confirm: into the page; Back: to the column again.
    shell::act(Action::Confirm(None));
    assert_eq!(at(&ui), s(7, "Part 1 · Keys › Rhodes", "Rhodes", false));
    shell::act(Action::Cancel(None));
    assert_eq!(at(&ui), s(7, "Part 1 · Keys › Rhodes", "Rhodes", true));
    // The send shows the part's settings (its level is there).
    shell::act(Action::Move { pane: None, by: 1 });
    assert_eq!(at(&ui), s(4, "Part 1 · Keys", "Send to Reverb", true));
    // The bar's part switcher by the dial: Back's stop, then ▶, a press.
    let next = ui.global::<Bar>().get_actions().iter().position(|a| a.label == "▶").expect("▶ on the bar");
    for _ in 0..=next + 1 {
        shell::act(Action::Move { pane: Some(2), by: 1 });
    }
    shell::act(Action::Confirm(None));
    quiet(&mut f, &graph);
    assert_eq!(at(&ui), s(4, "Part 2 · Low", "PART", false), "▶ opens the next part");
    assert_eq!(tiles(&ui), ["PART", "Bass", "+ Add"]);
    // Back twice: the column, then Play.
    shell::act(Action::Cancel(None));
    shell::act(Action::Cancel(None));
    assert_eq!(ui.get_screen(), 3);
}

#[test]
fn part_edit_by_touch_from_the_chain_and_to_routing() {
    let graph = super::part::part_graph();
    let mut f = super::bar::play_on_the_shell("part-edit-touch", json!({"id": "p1", "name": "Grand", "unsaved": false}), graph.clone());
    quiet(&mut f, &graph);
    let ui = f.screen.ui.clone_strong();
    ui.global::<crate::PlayState>().invoke_part_tapped(0);
    quiet(&mut f, &graph);
    assert_eq!(at(&ui), s(4, "Part 1 · Keys", "PART", false));
    // A tap on a tile chooses it; the column has the dial.
    ui.global::<EditState>().invoke_tapped(2);
    quiet(&mut f, &graph);
    assert_eq!(at(&ui), s(7, "Part 1 · Keys › Rhodes", "Rhodes", true));
    // PART's Insert effects open the chain screen; there a plugin's Parameters open Part Edit focused on it.
    ui.global::<EditState>().invoke_tapped(0);
    shell::act(Action::Confirm(None));
    quiet(&mut f, &graph);
    for _ in 0..40 {
        let rows = ui.global::<crate::PartState>().get_rows();
        if rows.iter().any(|r| r.cursor && r.label == "Insert effects") {
            break;
        }
        shell::act(Action::Move { pane: None, by: 1 });
    }
    shell::act(Action::Confirm(None));
    quiet(&mut f, &graph);
    assert_eq!(ui.get_screen(), 5);
    shell::act(Action::Move { pane: None, by: 1 }); // the first move shows the cursor
    shell::act(Action::Move { pane: None, by: 1 });
    shell::act(Action::Confirm(None)); // Chorus, then its Parameters
    shell::act(Action::Move { pane: None, by: 1 });
    shell::act(Action::Confirm(None));
    quiet(&mut f, &graph);
    assert_eq!(at(&ui), s(7, "Part 1 · Keys › Chorus", "Chorus", false), "the chain's Parameters: Part Edit on Chorus");
    // Back returns where it came from: the chain, then (the chain's own Back) the part's settings.
    ui.global::<Bar>().invoke_back_tapped();
    assert_eq!(ui.get_screen(), 5);
    ui.global::<Bar>().invoke_back_tapped();
    ui.global::<Bar>().invoke_back_tapped();
    quiet(&mut f, &graph);
    assert_eq!((ui.get_screen(), at(&ui).2), (4, "PART".to_string()));
    // The bar's ◀ wraps to the last part; Routing opens the graph.
    let actions = |ui: &Shell| -> Vec<String> { ui.global::<Bar>().get_actions().iter().map(|a| a.label.to_string()).collect() };
    let prev = actions(&ui).iter().position(|a| a == "◀").unwrap();
    ui.global::<Bar>().invoke_action(prev as i32);
    quiet(&mut f, &graph);
    assert_eq!(at(&ui).1, "Part 3 · Reverb");
    let routing = actions(&ui).iter().position(|a| a == "Routing").unwrap();
    ui.global::<Bar>().invoke_action(routing as i32);
    quiet(&mut f, &graph);
    assert_eq!(ui.get_screen(), 12);
}

// Pictures: the keyboard's 1280x720 at 1.55 and a desktop window, PART and a plugin chosen, in target/screens as part-edit-*.png.
#[test]
fn part_edit_pictures() {
    let graph = super::part::part_graph();
    let mut f = super::bar::play_on_the_shell("part-edit-pics", json!({"id": "p1", "name": "Grand", "unsaved": false}), graph.clone());
    quiet(&mut f, &graph);
    let ui = f.screen.ui.clone_strong();
    let plugin = |name: &str, feature: &str| crate::scan::Plugin { id: format!("org.{name}"), name: name.into(), path: String::new(), vendor: String::new(), features: vec![feature.into()] };
    shell::plugins_found(vec![plugin("Phaser", "audio-effect"), plugin("Rotary", "audio-effect"), plugin("Arp", "note-effect"), plugin("Piano", "instrument")]);
    ui.global::<crate::PlayState>().invoke_part_tapped(0);
    quiet(&mut f, &graph);
    for (window, (w, h, scale)) in [("fantom", (1280, 720, 1.55f32)), ("desktop", (1600, 1000, 1.))] {
        f.screen.resize(w, h);
        f.screen.set_scale(scale);
        for (what, tile) in [("part", 0), ("plugin", 2), ("add", 4)] {
            ui.global::<EditState>().invoke_tapped(tile);
            quiet(&mut f, &graph);
            f.screen.frame();
            quiet(&mut f, &graph);
            f.screen.frame();
            png(&f.screen, &format!("part-edit-{window}-{what}"));
        }
        // The Add menu's Effect: the effects found, never an instrument.
        ui.global::<crate::MenuState>().invoke_tapped(0);
        f.screen.frame();
        f.screen.frame();
        png(&f.screen, &format!("part-edit-{window}-add-effect"));
        shell::act(Action::Cancel(None));
        shell::act(Action::Cancel(None));
    }
}

/// Answers as `quiet` does, `graph.add` with node 50, and the methods and params asked in `saw`.
fn serve(f: &mut Fixture, graph: &serde_json::Value, saw: &mut Vec<(String, serde_json::Value)>) {
    while let Some(r) = f.engine.try_request(std::time::Duration::from_millis(30)) {
        let method = r["method"].as_str().unwrap_or_default().to_string();
        saw.push((method.clone(), r["params"].clone()));
        let result = match method.as_str() {
            "graph.add" => json!({"node": 50}),
            "graph.get" => graph.clone(),
            "performance.info" => json!({"id": "p1", "name": "Grand", "unsaved": false}),
            "edit.history" => json!({"undo": "", "redo": ""}),
            "params.list" => super::pages::param_list(),
            "params.get" => json!({"values": []}),
            "params.text" => json!({"text": "t"}),
            "window.info" => json!({"available": false}),
            "session.status" => json!({"midiInputs": [], "failures": []}),
            "parts.meters" | "wires.meters" => json!({"meters": []}),
            "library.query" => json!({"items": [], "total": 0}),
            _ => json!({}),
        };
        f.reply(&r, json!({"result": result}));
    }
}

fn menu_rows(ui: &Shell) -> Vec<(String, bool, bool)> {
    ui.global::<crate::MenuState>().get_rows().iter().map(|r| (r.label.to_string(), r.enabled, r.cursor)).collect()
}

// "+ Add" (#531): one menu at the column's end with Effect (after the plugin chosen last), MIDI effect (before the
// instrument) and Send, each a submenu of what fits, recently added first; the plugin is added and inserted there,
// then its tile is chosen with its editor open. By the dial and buttons, then by touch (a send, from another part).
#[test]
fn part_edit_add_menu_by_the_dial_and_touch() {
    let graph = super::part::part_graph();
    let mut f = super::bar::play_on_the_shell("part-edit-add", json!({"id": "p1", "name": "Grand", "unsaved": false}), graph.clone());
    let mut saw = Vec::new();
    serve(&mut f, &graph, &mut saw);
    let ui = f.screen.ui.clone_strong();
    let plugin = |id: &str, name: &str, feature: &str| crate::scan::Plugin { id: id.into(), name: name.into(), path: format!("/p/{name}.clap"), vendor: String::new(), features: vec![feature.into()] };
    shell::plugins_found(vec![plugin("org.alpha", "Alpha", "audio-effect"), plugin("org.arp", "Arp", "note-effect"), plugin("org.phaser", "Phaser", "audio-effect"), plugin("org.piano", "Piano", "instrument")]);
    ui.global::<crate::PlayState>().invoke_part_tapped(0);
    serve(&mut f, &graph, &mut saw);
    // The column: PART, Chorus, Rhodes (the dial leaves it last), Send, + Add; a press opens the menu.
    shell::act(Action::Cancel(None));
    for _ in 0..4 {
        shell::act(Action::Move { pane: None, by: 1 });
    }
    assert_eq!(at(&ui).2, "+ Add");
    shell::act(Action::Confirm(None));
    f.screen.frame();
    let labels = |ui: &Shell| menu_rows(ui).into_iter().map(|r| (r.0, r.1)).collect::<Vec<_>>();
    assert_eq!(labels(&ui), [("Effect after Rhodes".to_string(), true), ("MIDI effect before Rhodes".into(), true), ("Send (no bus to send to)".into(), false)]);
    // MIDI effect: only the note effect; Effect: the audio effects, never an instrument.
    shell::act(Action::Move { pane: None, by: 1 });
    shell::act(Action::Confirm(None));
    assert_eq!(labels(&ui), [("Arp".to_string(), true)]);
    shell::act(Action::Cancel(None));
    shell::act(Action::Move { pane: None, by: -1 });
    shell::act(Action::Confirm(None));
    assert_eq!(labels(&ui), [("Alpha".to_string(), true), ("Phaser".into(), true)]);
    shell::act(Action::Move { pane: None, by: 1 });
    shell::act(Action::Confirm(None));
    serve(&mut f, &graph, &mut saw);
    assert!(saw.iter().any(|(m, p)| m == "graph.add" && p["pluginId"] == "org.phaser" && p["name"] == "Phaser"), "{saw:?}");
    // Keys' chain is Chorus, Rhodes: after Rhodes is index 2.
    assert!(saw.iter().any(|(m, p)| m == "parts.insert" && *p == json!({"part": 10, "index": 2, "node": 50})), "{saw:?}");
    assert!(saw.iter().any(|(m, _)| m == "graph.commit"));
    // The engine's graph with the new node: its tile chosen, its page in the pane with the dial.
    let mut added = graph.clone();
    added["nodes"].as_array_mut().unwrap().push(json!({"id": 50, "name": "Phaser", "audioInputs": [{"channels": 2}], "audioOutputs": [{"channels": 2}], "enabled": true}));
    added["parts"][0]["chain"] = json!([2, 1, 50]);
    f.engine.send(&format!("{}\n", json!({"jsonrpc": "2.0", "method": "graph.changed", "params": {}})));
    f.pump();
    serve(&mut f, &added, &mut saw);
    assert_eq!(at(&ui), s(7, "Part 1 · Keys › Phaser", "Phaser", false), "the new tile chosen, its editor open {:?}", saw.iter().rev().take(12).map(|x| x.0.clone()).collect::<Vec<_>>());
    // Recent first: the Effect submenu now starts with Phaser. By touch: + Add, then Effect.
    ui.global::<EditState>().invoke_tapped(tiles(&ui).iter().position(|t| t == "+ Add").unwrap() as i32);
    f.screen.frame();
    assert_eq!(menu_rows(&ui)[0].0, "Effect after Phaser");
    ui.global::<crate::MenuState>().invoke_tapped(0);
    f.screen.frame();
    assert_eq!(labels(&ui), [("Phaser".to_string(), true), ("Alpha".into(), true)], "the plugin added last comes first");
    shell::act(Action::Cancel(None));
    shell::act(Action::Cancel(None));
    // A send by touch, from Low (which sends nowhere yet): Send › Reverb, then the send's tile is chosen.
    ui.global::<Bar>().invoke_action(1); // ▶
    serve(&mut f, &added, &mut saw);
    assert_eq!(at(&ui).1, "Part 2 · Low");
    ui.global::<EditState>().invoke_tapped(tiles(&ui).iter().position(|t| t == "+ Add").unwrap() as i32);
    f.screen.frame();
    assert_eq!(menu_rows(&ui).iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["Effect at the end", "MIDI effect before Bass", "Send"], "PART was chosen last: the end");
    ui.global::<crate::MenuState>().invoke_tapped(2);
    f.screen.frame();
    ui.global::<crate::MenuState>().invoke_tapped(0);
    serve(&mut f, &added, &mut saw);
    assert!(saw.iter().any(|(m, p)| m == "parts.send" && *p == json!({"part": 11, "bus": 12, "level": 0.5})), "{saw:?}");
    let mut sent = added.clone();
    sent["parts"][1]["sends"] = json!([{"bus": 12, "level": 0.5}]);
    f.engine.send(&format!("{}\n", json!({"jsonrpc": "2.0", "method": "graph.changed", "params": {}})));
    f.pump();
    serve(&mut f, &sent, &mut saw);
    assert_eq!(at(&ui).2, "Send to Reverb", "the new send chosen");
}

// The keyboard's bar (1280x720 at 1.55, 826 across) has no room for the part switcher, Routing, Undo, Redo, Save,
// Record and Capture even as icons, so by the bar's rule they fold into "More": there the switcher says what it does,
// and the dial and a touch reach the next part and Routing through it.
#[test]
fn part_edit_folded_bar_by_the_dial_and_touch() {
    let graph = super::part::part_graph();
    let mut f = super::bar::play_on_the_shell("part-edit-more", json!({"id": "p1", "name": "Grand", "unsaved": false}), graph.clone());
    quiet(&mut f, &graph);
    let ui = f.screen.ui.clone_strong();
    f.screen.resize(1280, 720);
    f.screen.set_scale(1.55);
    ui.global::<crate::PlayState>().invoke_part_tapped(0);
    quiet(&mut f, &graph);
    f.screen.frame();
    f.screen.frame();
    assert!(ui.global::<Bar>().get_more(), "folded at the keyboard's size");
    let rows = || -> Vec<(String, bool)> { ui.global::<crate::MenuState>().get_rows().iter().map(|r| (r.label.to_string(), r.cursor)).collect() };
    // By the dial: Back, then More (the bar's one other stop); a press opens it, the dial goes down to Next part.
    shell::act(Action::Move { pane: Some(2), by: 1 });
    assert!(ui.global::<Bar>().get_back_cursor());
    shell::act(Action::Move { pane: None, by: 1 });
    assert!(ui.global::<Bar>().get_more_cursor());
    shell::act(Action::Confirm(None));
    f.screen.frame();
    f.screen.frame();
    png(&f.screen, "part-edit-fantom-more");
    let words: Vec<String> = rows().into_iter().map(|r| r.0).collect();
    assert_eq!(words[..3], ["Previous part", "Next part", "Routing"], "{words:?}");
    while !rows().iter().any(|r| r.1 && r.0 == "Next part") {
        shell::act(Action::Move { pane: None, by: 1 });
    }
    shell::act(Action::Confirm(None));
    quiet(&mut f, &graph);
    assert_eq!(at(&ui), s(4, "Part 2 · Low", "PART", false), "Next part opens Part 2");
    // By touch: More, then Routing.
    f.screen.frame();
    ui.global::<Bar>().invoke_more_tapped();
    ui.global::<crate::MenuState>().invoke_tapped(2);
    quiet(&mut f, &graph);
    assert_eq!(ui.get_screen(), 12, "Routing from the More menu");
}
