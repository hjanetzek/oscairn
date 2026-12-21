// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC 0052's device picker, by buttons alone: a layout's `item-picker` drawn as the Library's item row with what it plays
//! and its changed or missing mark, reached by the dial and opened by a press; the Library's list for its type with the
//! built-in pinned first under search, tags and the filter's value, a calm loading row while the list is asked, Enter
//! choosing and Back changing nothing; and a list of 1000 items building only the page of rows the window shows.

use super::library::{labels, rows};
use super::*;
use crate::library::{Outcome, Pick, Screen as Library};
use crate::params::Request;
use crate::{LibraryState, PartState};
use serde_json::Value;

fn param(id: u32, name: &str, module: &str, max: f64, stepped: bool) -> Value {
    json!({"id": id, "name": name, "module": module, "field": "", "index": 0, "minimum": 0.0, "maximum": max, "defaultValue": 0.0, "stepped": stepped, "flags": 0, "widget": "auto", "priority": 0, "group": 0})
}

/// A reverb with a mode (a stepped parameter, id 4) and a model picker filtered by it.
fn layout() -> String {
    json!({
        "format": "oscairn.layout", "version": 1,
        "screen": {"mode": "full", "min": {"width": 300, "height": 150}},
        "pages": [{"id": "main", "title": "Main", "elements": [
            {"element": "knob", "parameter": {"module": "Master", "field": "", "index": 0}},
            {"element": "list", "parameter": {"module": "Mode", "field": "", "index": 0}},
            {"element": "item-picker", "id": "reverb", "type": "org.example.reverb-model", "label": "Model", "maxVersion": 2,
             "filter": {"field": "mode", "param": 4}}]}]
    })
    .to_string()
}

fn tiles(ui: &Shell) -> Vec<crate::GridTile> {
    ui.global::<crate::GridState>().get_tiles().iter().collect()
}

fn picker_tile(ui: &Shell) -> crate::GridTile {
    let all = tiles(ui);
    let found = all.iter().find(|t| t.kind == 12).cloned();
    assert!(found.is_some(), "an item picker among {:?}", all.iter().map(|t| (t.name.to_string(), t.kind)).collect::<Vec<_>>());
    found.unwrap_or_default()
}

fn methods(out: &mut Vec<crate::params::Out>) -> Vec<(&'static str, Value)> {
    std::mem::take(out).into_iter().map(|(_, m, p)| (m, p)).collect()
}

fn chosen(state: &str, id: &str, name: &str) -> Value {
    json!({"choices": [{"picker": "reverb", "type": "org.example.reverb-model", "id": id, "sha256": if id.is_empty() { "" } else { "ab" }, "name": name, "builtIn": id.is_empty(), "state": state, "filterValue": 1}]})
}

/// The page opened on the layout, its parameters listed and the mode at 1.
fn page(s: &mut Screen) -> crate::params::Screen {
    s.ui.set_screen(7);
    app_theme(s);
    let mut p = crate::params::Screen::new(&s.ui);
    p.open(2, "Reverb");
    p.set_layouts(vec![layout()]);
    p.shown();
    methods(&mut p.out);
    p.reply(Request::List, Ok(json!({"parameters": [param(1, "Mix", "Master", 1., false), param(4, "Mode", "Mode", 3., true)]})));
    p.reply(Request::Values, Ok(json!({"values": [{"node": 2, "param": 4, "value": 1.0}]})));
    s.frame();
    p
}

// The element is one tile drawn as the Library's item row: its label, the built-in's name until `assets.chosen` answers,
// then what plays, marked when the load rule found a different item or none.
#[test]
fn the_element_shows_what_plays_and_its_marks() {
    fit_to_window();
    let mut s = Screen::new();
    let ui = &s.ui.clone_strong();
    let mut p = page(&mut s);
    // Listing the parameters asked what each picker plays (the page asked nothing of the plugin itself).
    let asked = methods(&mut p.out);
    assert!(asked.iter().any(|(m, a)| *m == "assets.chosen" && a == &json!({"node": 2})), "{asked:?}");
    let t = picker_tile(ui);
    assert_eq!((t.name.as_str(), t.value.as_str(), t.symbol), ("Model", "Oscairn", 0), "the built-in's name before the answer");
    p.reply(Request::Chosen, Ok(chosen("ok", "hall", "Hall Plate")));
    s.frame();
    let t = picker_tile(ui);
    assert_eq!((t.value.as_str(), t.symbol), ("Hall Plate", 0));
    png(&s, "item-picker-element");
    p.reply(Request::Chosen, Ok(chosen("changed", "hall", "Hall Plate")));
    s.frame();
    assert_eq!(picker_tile(ui).symbol, 1, "changed: a different version plays");
    png(&s, "item-picker-element-changed");
    p.reply(Request::Chosen, Ok(chosen("missing", "", "Oscairn")));
    s.frame();
    let t = picker_tile(ui);
    assert_eq!((t.value.as_str(), t.symbol), ("Oscairn", 2), "missing: the built-in plays");
    // The element never reaches the engine as a parameter: no screen knob plays it, no value is asked or set for it.
    assert!(methods(&mut p.out).iter().all(|(m, _)| *m != "params.set"));
}

// The dial reaches the element like any tile and a press opens the picker for its type, its cap, its filter's value now
// and the item playing; nothing is sent. A move of the filter's parameter asks `assets.chosen` again.
#[test]
fn the_dial_reaches_it_and_a_press_opens_the_picker() {
    fit_to_window();
    let mut s = Screen::new();
    let ui = &s.ui.clone_strong();
    let mut p = page(&mut s);
    p.reply(Request::Chosen, Ok(chosen("ok", "hall", "Hall Plate")));
    methods(&mut p.out);
    let at = tiles(ui).iter().position(|t| t.kind == 12).unwrap_or(99) as i32;
    p.act(Action::Move { pane: None, by: 1 });
    p.act(Action::Move { pane: None, by: at });
    assert!(picker_tile(ui).cursor, "the border cursor on the element");
    assert_eq!(p.take_pick(), None, "nothing opens before the press");
    p.act(Action::Confirm(None));
    let pick = p.take_pick();
    assert_eq!(
        pick,
        Some(Pick { node: 2, picker: "reverb".into(), item_type: "org.example.reverb-model".into(), label: "Model".into(), none: "Oscairn".into(), max_version: 2, fits: Some(("mode".into(), 1)), chosen: "hall".into() })
    );
    assert!(methods(&mut p.out).iter().all(|(m, _)| *m != "params.set" && *m != "assets.choose"), "a press only opens the picker");
    // The mode moves: the host may have reset the choice, so the page asks again, and the picker filters by the new value.
    p.changed(&json!({"changes": [{"node": 2, "param": 4, "kind": "value", "value": 3.0}]}));
    assert!(methods(&mut p.out).iter().any(|(m, _)| *m == "assets.chosen"));
    assert_eq!(p.fits_now("reverb"), Some(3));
}

// A choice is one `assets.choose`; when it is taken the page asks what plays again; a refusal is said on the page.
#[test]
fn a_choice_is_one_request_and_a_refusal_is_said() {
    let mut s = Screen::new();
    let mut p = page(&mut s);
    methods(&mut p.out);
    p.choose_item("reverb", "hall", "ab");
    assert_eq!(methods(&mut p.out), [("assets.choose", json!({"node": 2, "picker": "reverb", "id": "hall", "sha256": "ab"}))]);
    p.reply(Request::Choose("reverb".into()), Ok(json!({"accepted": true})));
    assert_eq!(methods(&mut p.out).iter().map(|o| o.0).collect::<Vec<_>>(), ["assets.chosen"]);
    p.reply(Request::Choose("reverb".into()), Err(crate::client::Error { code: -32003, message: "the model does not fit Plate".into(), data: Value::Null }));
    s.frame();
    assert!(methods(&mut p.out).is_empty(), "a refusal asks nothing more");
}

/// The picker's items: an id, a name, its tags and the modes it fits (none: every mode).
type Stock = (String, String, Vec<&'static str>, Option<Vec<i64>>);

fn stock(n: usize) -> Vec<Stock> {
    (0..n).map(|i| (format!("m{i:04}"), format!("Model {i:04}"), if i % 2 == 0 { vec!["dark"] } else { vec!["bright"] }, (i % 3 == 0).then(|| vec![3]))).collect()
}

/// The Library opened as the picker, and the engine's answers by hand (the queries kept to look at).
struct Picker {
    s: Screen,
    c: Library,
    items: Vec<Stock>,
    queries: Vec<Value>,
    /// The queries asked and not yet answered.
    waiting: Vec<crate::library::Send>,
}

impl Picker {
    fn new(items: Vec<Stock>) -> Picker {
        let s = Screen::new();
        tall(&s.ui);
        let mut c = Library::new(&s.ui);
        c.pick(Pick { node: 2, picker: "reverb".into(), item_type: "org.example.reverb-model".into(), label: "Model".into(), none: "Oscairn".into(), max_version: 2, fits: Some(("mode".into(), 1)), chosen: String::new() });
        c.open();
        c.shown();
        let mut p = Picker { s, c, items, queries: vec![], waiting: vec![] };
        p.ask();
        p
    }

    /// Takes what the screen asked: the queries wait for `answer`, the rest is answered at once.
    fn ask(&mut self) {
        for send in std::mem::take(&mut self.c.out) {
            if send.method == "library.query" {
                self.queries.push(send.params.clone());
                self.waiting.push(send);
            } else {
                let r = match send.method {
                    "library.libraries" => json!({"libraries": [{"id": "friend", "name": "A Friend's", "items": 3}]}),
                    "packages.installed" => json!({"packages": []}),
                    _ => json!({"state": "idle"}),
                };
                self.c.reply(send.request, Ok(r));
            }
        }
    }

    /// The queries answered as the engine would: text, tags and `fits` narrowing, at most `limit`, `total` all that match.
    fn answer(&mut self) {
        for send in std::mem::take(&mut self.waiting) {
            let q = &send.params;
            let text = q["text"].as_str().unwrap_or_default().to_lowercase();
            let tags: Vec<&str> = q["tags"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let fits = q["fits"]["value"].as_i64();
            let matched: Vec<&Stock> = self.items.iter().filter(|i| i.1.to_lowercase().contains(&text) && tags.iter().all(|t| i.2.contains(t)) && i.3.as_ref().is_none_or(|m| fits.is_none_or(|f| m.contains(&f)))).collect();
            let limit = q["limit"].as_u64().unwrap_or(200) as usize;
            let mut counts: Vec<(String, u64)> = vec![];
            for t in matched.iter().flat_map(|i| &i.2) {
                match counts.iter_mut().find(|c| c.0 == *t) {
                    Some(c) => c.1 += 1,
                    None => counts.push((t.to_string(), 1)),
                }
            }
            let items: Vec<Value> = matched.iter().take(limit).map(|i| json!({"id": i.0, "name": i.1, "type": "org.example.reverb-model", "tags": i.2, "hash": format!("h-{}", i.0), "version": 1})).collect();
            let r = json!({"items": items, "total": matched.len(), "tags": counts.iter().map(|c| json!({"tag": c.0, "count": c.1})).collect::<Vec<_>>()});
            self.c.reply(send.request, Ok(r));
        }
        self.ask();
    }

    fn act(&mut self, action: Action) -> Outcome {
        let o = self.c.act(action);
        self.ask();
        o
    }

    fn ui(&self) -> &Shell {
        &self.s.ui
    }

    fn side_labels(&self) -> Vec<String> {
        self.ui().global::<LibraryState>().get_side_rows().iter().map(|r| r.label.to_string()).collect()
    }
}

// Opening asks the picker's type off the frame (its cap, its filter's value, the most the engine gives), and shows the
// built-in and a calm loading row until the answer; then the built-in stays pinned first under the search, a tag and a
// new filter value, each of which asks again. The bar has no actions: nothing is auditioned from it.
#[test]
fn the_built_in_is_pinned_first_under_every_filter() {
    let mut p = Picker::new(stock(12));
    assert_eq!(p.queries, [json!({"type": "org.example.reverb-model", "limit": 1000, "maxVersion": 2, "fits": {"field": "mode", "value": 1}})]);
    let r = rows(p.ui());
    assert_eq!(labels(p.ui()), ["Oscairn", "Loading…"]);
    assert!(r[1].busy && !r[1].warn, "a calm loading row, not a warning");
    assert_eq!(r[0].value.as_str(), "Playing", "the built-in plays now");
    assert_eq!(crate::tests::library::tabs(p.ui()), ["Model"]);
    assert!(p.c.bar_tools().is_empty());
    assert_eq!(p.c.path(), ["Library", "Choose Model"]);
    p.answer();
    let all = labels(p.ui());
    assert_eq!(all.first().map(String::as_str), Some("Oscairn"));
    assert!(all.contains(&"Model 0001".to_string()) && !all.contains(&"Model 0000".to_string()), "a model for mode 3 only is left out at 1: {all:?}");
    // The search, typed on the keyboard.
    assert!(matches!(p.c.ask_search(), Outcome::Prompt(t, _) if t == "Search the Model"));
    p.c.entered("0002");
    p.ask();
    assert_eq!(labels(p.ui()), ["Oscairn", "Loading…"], "the list asked again shows the loading row");
    p.answer();
    assert_eq!(labels(p.ui()), ["Oscairn", "Model 0002"]);
    assert_eq!(p.queries.last().map(|q| q["text"].clone()), Some(json!("0002")));
    p.c.clear_search();
    p.ask();
    p.answer();
    // A tag, chosen by buttons: the left knob into the sidebar, the dial onto the tag, a press.
    p.act(Action::Move { pane: Some(0), by: 1 });
    let at = p.side_labels().iter().position(|l| l.starts_with("bright"));
    assert!(at.is_some(), "the tags in the sidebar: {:?}", p.side_labels());
    let on = p.ui().global::<LibraryState>().get_side_rows().iter().position(|r| r.cursor).unwrap_or(0);
    p.act(Action::Move { pane: None, by: at.unwrap_or(0) as i32 - on as i32 });
    p.act(Action::Confirm(None));
    assert_eq!(p.queries.last().map(|q| q["tags"].clone()), Some(json!(["bright"])));
    p.answer();
    let all = labels(p.ui());
    assert_eq!(all.first().map(String::as_str), Some("Oscairn"));
    assert!(all.iter().skip(1).all(|l| ["Model 0001", "Model 0005", "Model 0007", "Model 0011"].contains(&l.as_str())), "{all:?}");
    // The filter's parameter moves while the picker is open: the list is asked for the new value.
    p.c.refit(3);
    p.ask();
    assert_eq!(p.queries.last().map(|q| q["fits"].clone()), Some(json!({"field": "mode", "value": 3})));
    p.answer();
    assert_eq!(labels(p.ui()).first().map(String::as_str), Some("Oscairn"));
    assert!(labels(p.ui()).contains(&"Model 0003".to_string()), "a mode 3 model fits now");
}

// The dial moves the cursor and nothing is chosen (or auditioned) until Enter; Enter on an item names its id and hash,
// on the built-in names none; Back closes with nothing chosen.
#[test]
fn enter_chooses_and_back_changes_nothing() {
    let mut p = Picker::new(stock(6));
    p.answer();
    let o = p.act(Action::Move { pane: None, by: 1 });
    assert_eq!(o, Outcome::Stay);
    let o = p.act(Action::Move { pane: Some(1), by: 2 });
    assert_eq!(o, Outcome::Stay, "the knob under the screen scrolls the list as the dial does");
    assert!(p.c.out.is_empty() && p.waiting.is_empty(), "a cursor move asks nothing: no preview");
    let at = rows(p.ui()).iter().position(|r| r.cursor);
    assert_eq!(at, Some(2));
    let label = labels(p.ui())[2].clone();
    let id = p.items.iter().find(|i| i.1 == label).map(|i| i.0.clone()).unwrap_or_default();
    assert_eq!(p.act(Action::Confirm(None)), Outcome::Picked(id.clone(), format!("h-{id}")));
    // The built-in, by going back to the top.
    p.act(Action::End(-1));
    assert_eq!(p.act(Action::Confirm(None)), Outcome::Picked(String::new(), String::new()));
    // Back: the cursor dropped, then out with nothing chosen.
    assert_eq!(p.act(Action::Cancel(None)), Outcome::Stay);
    assert_eq!(p.act(Action::Cancel(None)), Outcome::Back);
    // Leaving the screen ends the picker: the Library opens on its own list next.
    p.c.hidden();
    assert!(p.c.picking().is_none());
}

// 1000 items (the most a query gives) build only the page of rows the window shows, as 10 do: the frame's cost does not
// grow with the list. The footer says there are more than the list holds.
#[test]
fn a_thousand_items_build_one_page_of_rows() {
    let mut few = Picker::new(stock(10));
    few.answer();
    few.s.frame();
    few.c.show(); // laid out again for the rows the window now holds
    let per = few.ui().global::<PartState>().get_rows_per_view() as usize;
    let small = rows(few.ui()).len();
    let mut many = Picker::new(stock(3000)); // 2000 fit mode 1
    many.answer();
    let started = std::time::Instant::now();
    many.s.frame();
    let first = started.elapsed();
    many.c.show();
    let shown = rows(many.ui()).len();
    assert!(per > 1 && shown <= per + 1, "one view of rows ({per}), not {shown}");
    assert_eq!(small, 7, "a short list's rows all reach the window: the built-in and the 6 of 10 that fit mode 1");
    assert!(shown >= small, "the long list fills the view as the short one does");
    let view = many.ui().global::<PartState>().get_view().to_string();
    assert!(view.contains("of 1001") && view.contains("2000 in all"), "the built-in and 1000 items of 2000: {view}");
    // To the end and back: still one page, the last item reached by the buttons.
    many.act(Action::Move { pane: None, by: 1 }); // the cursor shown, then to the end
    many.act(Action::End(1));
    many.s.frame();
    assert!(rows(many.ui()).len() <= per + 1);
    let last = many.items.iter().filter(|i| i.3.as_ref().is_none_or(|m| m.contains(&1))).nth(999).map(|i| i.1.clone());
    assert_eq!(labels(many.ui()).last().cloned(), last);
    assert!(rows(many.ui()).last().is_some_and(|r| r.cursor), "the cursor on the last row");
    // A headless frame of the 1000-item list: printed, as the device measure is (ui/PROGRESS.md); not a pass or fail here.
    println!("item picker: first frame with 1000 items {first:?}, {shown} rows of {per} per view");
}

// The whole walk on the shell by panel moves alone, as a device's buttons and dial send them: Home, the part, its insert
// chain, the plugin's Parameters; the dial onto the picker, a press opens the Library's list for its type over the page;
// Back closes it with nothing sent; again, the dial onto an item and a press: one `assets.choose`, the page back, and the
// element names the item when `assets.chosen` answers.
#[test]
fn the_picker_walked_on_the_shell_by_buttons() {
    let folder = std::env::temp_dir().join(format!("oscairn-item-picker-walk-{}", std::process::id()));
    let _ = std::fs::create_dir_all(folder.join("Layouts"));
    let _ = std::fs::write(folder.join("Layouts/reverb.json"), layout());
    let mut f = Fixture::on("item-picker-walk", None);
    f.engine.answer(); // session.hello
    f.pump();
    let mut graph = super::part::part_graph();
    graph["nodes"][1]["plugin"] = json!({"name": "Chorus", "id": "org.example.reverb", "version": "1.0.0", "path": folder.to_string_lossy()});
    let ui = f.screen.ui.clone_strong();
    let saw: std::rc::Rc<std::cell::RefCell<Vec<(String, Value)>>> = Default::default();
    let choice = std::rc::Rc::new(std::cell::RefCell::new(chosen("ok", "", "Oscairn")));
    let settle = |f: &mut Fixture, saw: &std::rc::Rc<std::cell::RefCell<Vec<(String, Value)>>>| {
        while let Some(r) = f.engine.try_request(std::time::Duration::from_millis(12)) {
            let method = r["method"].as_str().unwrap_or_default().to_string();
            let result = match method.as_str() {
                "performance.info" => json!({"id": "p1", "name": "Grand", "unsaved": false}),
                "graph.get" => graph.clone(),
                "params.list" => json!({"parameters": [param(1, "Mix", "Master", 1., false), param(4, "Mode", "Mode", 3., true)]}),
                "params.get" => json!({"values": [{"node": 2, "param": 4, "value": 1.0}]}),
                "params.text" => json!({"text": "1"}),
                "assets.chosen" => choice.borrow().clone(),
                "assets.choose" => {
                    *choice.borrow_mut() = chosen("ok", "m0001", "Model 0001");
                    json!({"accepted": true})
                }
                "library.query" => json!({"items": [{"id": "m0001", "name": "Model 0001", "hash": "h1", "tags": []}, {"id": "m0002", "name": "Model 0002", "hash": "h2", "tags": []}], "total": 2, "tags": []}),
                "library.libraries" => json!({"libraries": []}),
                "packages.installed" => json!({"packages": []}),
                "session.status" => json!({"midiInputs": [], "midiOutputs": []}),
                "harmony.get" => json!({"key": {"root": 0, "scale": [0, 2, 4, 5, 7, 9, 11], "name": "Major"}, "parts": [], "scales": ["Major"]}),
                "edit.history" => json!({"undo": "", "redo": ""}),
                "record.get" => json!({"recording": 0, "retro": {"seconds": 30}, "takes": []}),
                "parts.meters" => json!({"meters": []}),
                _ => json!({}),
            };
            saw.borrow_mut().push((method.clone(), r["params"].clone()));
            f.reply(&r, json!({"result": result}));
        }
    };
    settle(&mut f, &saw);
    let mut total = std::collections::BTreeMap::<String, i64>::new();
    let mut nav = |f: &mut Fixture, key: &str, by: i64| {
        *total.entry(key.into()).or_default() += by;
        f.navigation(json!(total.clone()));
    };
    nav(&mut f, "move", 0); // the first read is only a baseline
    nav(&mut f, "move", 1);
    nav(&mut f, "confirm", 1);
    settle(&mut f, &saw);
    nav(&mut f, "move:1", 1);
    nav(&mut f, "confirm:1", 1);
    settle(&mut f, &saw);
    super::part_page::choose(&ui, "Insert effects…", "", &mut |key, by| {
        nav(&mut f, key, by);
        settle(&mut f, &saw);
    });
    super::chain::chain_press(&ui, 1, "Parameters", &mut |key, by| {
        nav(&mut f, key, by);
        settle(&mut f, &saw);
    });
    let mut step = |key: &str, by: i64| {
        nav(&mut f, key, by);
        settle(&mut f, &saw);
    };
    assert_eq!(ui.get_screen(), 7, "the parameter page");
    assert!(saw.borrow().iter().any(|(m, p)| m == "assets.chosen" && p["node"] == 2), "the page asked what its picker plays");
    assert_eq!(picker_tile(&ui).value.as_str(), "Oscairn");
    // The dial onto the element, a press: the picker over the page.
    for _ in 0..10 {
        if picker_tile(&ui).cursor {
            break;
        }
        step("move", 1);
    }
    assert!(picker_tile(&ui).cursor, "the dial reaches the element");
    step("confirm", 1);
    assert_eq!((ui.get_screen(), title(&ui)), (13, "Library › Choose Model".to_string()), "the picker opens");
    assert!(saw.borrow().iter().any(|(m, p)| m == "library.query" && p["type"] == "org.example.reverb-model" && p["fits"] == json!({"field": "mode", "value": 1}) && p["maxVersion"] == 2));
    assert_eq!(labels(&ui), ["Oscairn", "Model 0001", "Model 0002"], "the built-in pinned first");
    // The search by buttons: the dial onto the first row, up to the row of tabs, on to the search box, a press; the
    // on-screen keyboard typed by the dial (its first letter q, then m) and Done.
    crate::shell::set_text_on_screen(true);
    step("move", 1);
    step("move", -1);
    step("move", 1);
    step("confirm", 1);
    let keys = ui.global::<crate::KeyboardState>();
    assert!(keys.get_open(), "the keyboard opens for the search");
    assert_eq!(keys.get_title().as_str(), "Search the Model");
    let key = |ui: &Shell| ui.global::<crate::KeyboardState>().get_keys().iter().find(|k| k.cursor).map(|k| k.label.to_string());
    for _ in 0..60 {
        if key(&ui).as_deref() == Some("m") {
            break;
        }
        step("move", 1);
    }
    step("confirm", 1);
    for _ in 0..60 {
        if key(&ui).as_deref() == Some("Done") {
            break;
        }
        step("move", -1);
    }
    step("confirm", 1);
    assert!(!ui.global::<crate::KeyboardState>().get_open());
    assert!(saw.borrow().iter().any(|(m, p)| m == "library.query" && p["text"] == "m" && p["type"] == "org.example.reverb-model"), "the search asks the picker's type again");
    assert_eq!(labels(&ui).first().map(String::as_str), Some("Oscairn"), "the built-in stays first under the search");
    // Back (the panel's cancel is the bar's Back): the page again, nothing chosen.
    step("move", 1);
    step("cancel", 1);
    assert_eq!(ui.get_screen(), 7, "Back closes the picker onto the page");
    assert!(!saw.borrow().iter().any(|(m, _)| m == "assets.choose"), "Back changes nothing");
    // Again, and Enter on the first item.
    step("confirm", 1);
    assert_eq!(ui.get_screen(), 13);
    step("move", 1);
    step("move", 1);
    step("confirm", 1);
    assert_eq!(ui.get_screen(), 7, "a choice closes the picker");
    let chose: Vec<Value> = saw.borrow().iter().filter(|(m, _)| m == "assets.choose").map(|(_, p)| p.clone()).collect();
    assert_eq!(chose, [json!({"node": 2, "picker": "reverb", "id": "m0001", "sha256": "h1"})]);
    assert_eq!(picker_tile(&ui).value.as_str(), "Model 0001", "the element names the item once the answer comes");
    let _ = std::fs::remove_dir_all(&folder);
}
