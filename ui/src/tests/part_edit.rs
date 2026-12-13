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
    // "+ Add" opens the insert effects (the chain screen); there a plugin's Parameters open Part Edit focused on it.
    ui.global::<EditState>().invoke_tapped(4);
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
    ui.global::<crate::PlayState>().invoke_part_tapped(0);
    quiet(&mut f, &graph);
    for (window, (w, h, scale)) in [("fantom", (1280, 720, 1.55f32)), ("desktop", (1600, 1000, 1.))] {
        f.screen.resize(w, h);
        f.screen.set_scale(scale);
        for (what, tile) in [("part", 0), ("plugin", 1)] {
            ui.global::<EditState>().invoke_tapped(tile);
            quiet(&mut f, &graph);
            f.screen.frame();
            quiet(&mut f, &graph);
            f.screen.frame();
            png(&f.screen, &format!("part-edit-{window}-{what}"));
        }
    }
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
