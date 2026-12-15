// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where a plugin's tabs go (RFC 0051 step 2, #622): the host places them by context, along the bottom in Part Edit's pane
//! (the pages' strip lowest, the tabs' over it) and `auto` elsewhere (a desktop window, a full device page), with the
//! theme's placement and then the person's Tab placement setting over the context. Each placement by the dial, the arrows
//! and the page keys, and by touch; FM's view and a generic page in Part Edit; pictures of FM, the organ and a generic
//! page in Part Edit at the FANTOM's 1280x720 at 1.55 and in a desktop window, in target/screens as tab-placement-*.png.

use super::*;
use crate::nav::Action;
use crate::params::Request;
use crate::{EditState, EditTile, GridState, TabPlacement, Theme};

/// Part Edit's chain column beside the page (the shell's `part-edit`: the Params screen with a chain), or none.
pub(super) fn in_part_edit(s: &mut Screen, on: bool) {
    let tiles: Vec<EditTile> = if on { [("PART", 0), ("Synth", 1), ("+ Add", 5)].iter().map(|&(n, kind)| EditTile { name: n.into(), kind, ..Default::default() }).collect() } else { vec![] };
    let e = s.ui.global::<EditState>();
    e.set_tiles(slint::ModelRc::new(slint::VecModel::from(tiles)));
    e.set_chosen(i32::from(on));
    s.frame();
}

fn fixture(name: &str) -> String {
    std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Answers the texts asked for with the value's number.
fn answer(p: &mut crate::params::Screen) {
    for _ in 0..40 {
        for (r, _, _) in std::mem::take(&mut p.out) {
            if let Request::Text(id, bits) = r {
                p.reply(Request::Text(id, bits), Ok(json!({"text": format!("{}", (f64::from_bits(bits) * 100.).round() / 100.)})));
            }
        }
    }
}

/// A plugin's page (`layouts` none: the generated list) at `w` x `h` and `scale` in the keyboard's theme, in Part Edit's pane
/// or not, every parameter at its default.
fn open(list: &serde_json::Value, layouts: Vec<String>, (w, h, scale): (usize, usize, f32), pane: bool) -> (Screen, crate::params::Screen) {
    fit_to_window();
    let mut s = Screen::sized(w, h);
    theme::apply(&s.ui, &theme::chosen(&theme::Places::default(), "oscairn-block", ""));
    s.set_scale(scale);
    s.ui.set_screen(7);
    set_title(&s.ui, &["Part 1 · Keys", "Synth"]);
    in_part_edit(&mut s, pane);
    let mut p = crate::params::Screen::new(&s.ui);
    p.open(2, "Synth");
    p.set_layouts(layouts);
    p.shown();
    std::mem::take(&mut p.out);
    p.reply(Request::List, Ok(list.clone()));
    let values: Vec<serde_json::Value> = list["parameters"].as_array().unwrap().iter().map(|q| json!({"node": 2, "param": q["id"], "value": q["defaultValue"]})).collect();
    p.reply(Request::Values, Ok(json!({ "values": values })));
    answer(&mut p);
    s.frame();
    p.shown();
    answer(&mut p);
    s.frame();
    (s, p)
}

const FANTOM: (usize, usize, f32) = (1280, 720, 1.55);
const DESKTOP: (usize, usize, f32) = (1600, 1000, 1.);

#[derive(Debug, PartialEq)]
enum On {
    Nothing,
    Page(i32),
    Tab(i32),
    Tile(usize),
}

fn on(ui: &Shell) -> On {
    let g = ui.global::<GridState>();
    let tile = g.get_tiles().iter().position(|t| t.cursor);
    match (g.get_page_cursor(), g.get_tab_cursor(), tile) {
        (-1, -1, None) => On::Nothing,
        (p, -1, None) => On::Page(p),
        (-1, t, None) => On::Tab(t),
        (-1, -1, Some(t)) => On::Tile(t),
        other => panic!("more than one cursor: {other:?}"),
    }
}

/// A docked strip's height (TabPages `strip-h`).
fn strip(ui: &Shell) -> f32 {
    ui.global::<Theme>().get_touch() * 0.77
}

/// How many pixels of the selected tab's fill lie in the window's rows `y0` to `y1` (logical) across the grid.
fn selected_in(s: &Screen, y0: f32, y1: f32) -> usize {
    let k = s.w as f32 / s.ui.window().size().to_logical(s.ui.window().scale_factor()).width;
    let on = s.ui.global::<Theme>().get_tab_on();
    let x0 = (s.ui.get_grid_x() * k) as usize;
    let x1 = ((s.ui.get_grid_x() + s.ui.get_grid_width()) * k) as usize;
    ((y0 * k).max(0.) as usize..((y1 * k) as usize).min(s.h)).flat_map(|y| (x0..x1.min(s.w)).map(move |x| (x, y))).filter(|&(x, y)| {
        let p = s.pixels[y * s.w + x];
        (p.r, p.g, p.b) == (on.red(), on.green(), on.blue())
    }).count()
}

// The placement by context and setting: in Part Edit's pane the tabs go along the bottom (both strips docked there, the
// selected tab's fill drawn in the bottom band and not at the top), elsewhere `auto` (strips or rails by the area); a
// theme's own placement goes over the context, and the person's setting over both, each of top, side and bottom, Automatic
// giving the context back. Every screen reads the placement drawn (GridState.layout, 0 strips on top, 1 rails, 2 bottom).
#[test]
fn the_tabs_go_where_the_context_says_and_the_setting_overrides() {
    let list = super::tabs::five_pages();
    for size in [FANTOM, DESKTOP] {
        let (mut s, mut p) = open(&list, vec![], size, true);
        let ui = s.ui.clone_strong();
        let g = ui.global::<GridState>();
        let t = ui.global::<Theme>();
        let layout = |s: &mut Screen, p: &mut crate::params::Screen| {
            s.frame();
            p.shown();
            s.frame();
            s.ui.global::<GridState>().get_layout()
        };
        assert_eq!(layout(&mut s, &mut p), 2, "{size:?}: Part Edit's pane: along the bottom");
        let (top, bottom) = (ui.get_content_top(), ui.get_content_bottom());
        let band = 2. * strip(&ui);
        assert!(selected_in(&s, bottom - band, bottom) > 50, "{size:?}: the selected tabs are drawn along the bottom");
        assert_eq!(selected_in(&s, top, top + band + t.get_margin()), 0, "{size:?}: and nothing of them at the top");
        let view = g.get_view_height();
        assert!((view - (bottom - top - 2. * t.get_margin() - band)).abs() < 0.5, "{size:?}: the tiles stop over the two strips: {view}");
        // Out of Part Edit (a desktop window, a full page): auto, never bottom.
        in_part_edit(&mut s, false);
        assert!(layout(&mut s, &mut p) < 2, "{size:?}: elsewhere automatic: strips or rails");
        // The person's setting wins everywhere; Automatic gives the context back.
        for (setting, want) in [(TabPlacement::Bottom, 2), (TabPlacement::Top, 0), (TabPlacement::Side, 1)] {
            for pane in [true, false] {
                in_part_edit(&mut s, pane);
                t.set_tab_placement_setting(setting);
                assert_eq!(layout(&mut s, &mut p), want, "{size:?}: {setting:?} chosen, in the pane {pane}");
            }
        }
        t.set_tab_placement_setting(TabPlacement::Auto);
        in_part_edit(&mut s, true);
        assert_eq!(layout(&mut s, &mut p), 2, "{size:?}: Automatic: the context again");
        // A theme's own placement goes over the context, the person's over the theme's.
        t.set_tab_placement(TabPlacement::Side);
        assert_eq!(layout(&mut s, &mut p), 1, "{size:?}: the theme's side");
        t.set_tab_placement_setting(TabPlacement::Bottom);
        assert_eq!(layout(&mut s, &mut p), 2, "{size:?}: the person's bottom over the theme's side");
    }
}

// Without touch, tabs along the bottom: the first tile is the top (Up leaves for the top bar), the dial goes from the last
// tile onto the tabs' strip (on the tab shown), along it, then onto the pages' strip under it (on the page shown); nothing
// opens until a press; back again the same way to the last tile. The arrows: down from the last row to the tabs, down to
// the pages, up the same way; along a strip, clamped. The page keys step pages and tabs wherever the strips are.
#[test]
fn bottom_tabs_by_the_dial_and_buttons() {
    let list = super::tabs::five_pages();
    for size in [FANTOM, DESKTOP] {
        let (s, mut p) = open(&list, vec![], size, true);
        let ui = s.ui.clone_strong();
        let g = ui.global::<GridState>();
        assert_eq!(g.get_layout(), 2);
        let n = g.get_tiles().row_count();
        assert!(n > 1, "the page has rows");
        p.act(Action::Move { pane: None, by: 1 });
        assert_eq!(on(&ui), On::Tile(0));
        assert!(p.at_top(), "{size:?}: no row over the tiles: the first tile is the top");
        p.act(Action::Move { pane: None, by: -1 });
        assert_eq!(on(&ui), On::Tile(0), "nothing over it");
        p.act(Action::Move { pane: None, by: n as i32 - 1 });
        assert_eq!(on(&ui), On::Tile(n - 1));
        p.act(Action::Move { pane: None, by: 1 });
        assert_eq!(on(&ui), On::Tab(0), "{size:?}: past the last tile: the tabs' strip, on the tab shown");
        assert!(!p.at_top());
        p.act(Action::Move { pane: None, by: 7 });
        assert_eq!(on(&ui), On::Tab(7));
        p.act(Action::Move { pane: None, by: 1 });
        assert_eq!(on(&ui), On::Page(0), "{size:?}: past the last tab: the pages' strip under it, on the page shown");
        p.act(Action::Move { pane: None, by: 1 });
        assert_eq!((on(&ui), g.get_page()), (On::Page(1), 0), "along the pages, nothing opened");
        p.act(Action::Move { pane: None, by: 10 });
        assert_eq!(on(&ui), On::Page(4), "the last stop");
        p.act(Action::Move { pane: None, by: -5 });
        assert_eq!(on(&ui), On::Tab(0), "back past the first page: the tabs' strip, on the tab shown");
        p.act(Action::Move { pane: None, by: 7 });
        p.act(Action::Confirm(None));
        assert_eq!((g.get_page(), g.get_tab(), on(&ui)), (0, 7, On::Tab(7)), "a press opens the tab, the cursor stays");
        p.act(Action::Move { pane: None, by: -8 });
        let n = g.get_tiles().row_count();
        assert_eq!(on(&ui), On::Tile(n - 1), "back past the first tab: the last tile");
        // The arrows.
        p.act(Action::Arrow { dx: 0, dy: 1 });
        assert_eq!(on(&ui), On::Tab(7), "down from the last row: the tabs, on the one shown");
        p.act(Action::Arrow { dx: -1, dy: 0 });
        assert_eq!(on(&ui), On::Tab(6), "along");
        p.act(Action::Arrow { dx: 0, dy: 1 });
        assert_eq!(on(&ui), On::Page(0), "down: the pages");
        p.act(Action::Arrow { dx: 0, dy: 1 });
        assert_eq!(on(&ui), On::Page(0), "nothing under them");
        p.act(Action::Arrow { dx: -1, dy: 0 });
        assert_eq!(on(&ui), On::Page(0), "clamped at the start");
        p.act(Action::Arrow { dx: 1, dy: 0 });
        p.act(Action::Confirm(None));
        assert_eq!((g.get_page(), g.get_tabs().row_count(), on(&ui)), (1, 0, On::Page(1)), "a press opens the page (it has no tabs)");
        p.act(Action::Arrow { dx: 0, dy: -1 });
        assert!(matches!(on(&ui), On::Tile(_)), "up from the pages, with no tabs: the tiles");
        // The page keys step pages (and a page's tabs) wherever the strips are.
        p.act(Action::Page(1));
        assert_eq!(g.get_page(), 2);
        p.act(Action::Page(-1));
        p.act(Action::Page(-1));
        assert_eq!((g.get_page(), g.get_tab()), (0, 7), "back to the first page, on its last tab");
    }
}

// By touch, tabs along the bottom: a touch on the pages' strip (the lowest) opens that page, one on the tabs' strip over it
// that tab; the strips span the pane, the column at their left untouched.
#[test]
fn bottom_tabs_by_touch() {
    use slint::platform::{PointerEventButton, WindowEvent};
    let list = super::tabs::five_pages();
    for size in [FANTOM, DESKTOP] {
        let (mut s, mut p) = open(&list, vec![], size, true);
        let ui = s.ui.clone_strong();
        let g = ui.global::<GridState>();
        let picked: std::rc::Rc<std::cell::RefCell<Vec<(&str, i32)>>> = Default::default();
        let l = picked.clone();
        g.on_show_page(move |i| l.borrow_mut().push(("page", i)));
        let l = picked.clone();
        g.on_show_tab(move |i| l.borrow_mut().push(("tab", i)));
        let tap = |x: f32, y: f32| {
            let position = slint::LogicalPosition::new(x, y);
            ui.window().dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
            ui.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
            ui.window().dispatch_event(WindowEvent::PointerExited);
        };
        let (x0, w, bottom, h) = (ui.get_grid_x(), ui.get_grid_width(), ui.get_content_bottom(), strip(&ui));
        // The pages share the strip's width equally (five here).
        tap(x0 + w * 3.5 / 5., bottom - h / 2.);
        assert_eq!(picked.borrow().as_slice(), [("page", 3)], "{size:?}: the fourth page, at the very bottom");
        p.show_page(3);
        s.frame();
        assert_eq!(g.get_page(), 3);
        p.show_page(0);
        s.frame();
        p.shown();
        s.frame();
        picked.borrow_mut().clear();
        tap(x0 + w / 2., bottom - h * 1.5);
        let tab = match picked.borrow().as_slice() {
            [("tab", i)] => *i,
            other => panic!("{size:?}: the tabs' strip over the pages' takes a touch: {other:?}"),
        };
        p.show_tab(tab);
        s.frame();
        assert_eq!((g.get_page(), g.get_tab()), (0, tab), "{size:?}: that tab opens");
        picked.borrow_mut().clear();
        tap(x0 - 20., bottom - h / 2.);
        assert!(picked.borrow().is_empty(), "{size:?}: the column beside the pane is not a tab");
    }
}

/// The FM plugin (recorded `params.list` and layout files, as tests/fm_layout.rs uses them).
fn fm() -> (serde_json::Value, Vec<String>) {
    (serde_json::from_str(&fixture("fm-0.6.7-params.json")).unwrap(), vec![fixture("fm-layout-compact.json"), fixture("fm-layout.json")])
}

// FM's view in Part Edit's pane: its pages along the bottom, the operator view's panels drawn above the strips (none
// under them), and the dial still walks the view's own row over the tiles (its top) and reaches the strips after the
// last tile.
#[test]
fn fms_view_in_part_edit() {
    let (list, layouts) = fm();
    for size in [FANTOM, DESKTOP] {
        let (s, mut p) = open(&list, layouts.clone(), size, true);
        let ui = s.ui.clone_strong();
        let g = ui.global::<GridState>();
        assert_eq!(g.get_layout(), 2, "{size:?}");
        assert_eq!(g.get_pages().row_data(0).as_deref(), Some("Operators"), "{size:?}: the layout's pages");
        let panels = super::shots::panels(&ui);
        assert!(!panels.is_empty(), "{size:?}: the operator view is drawn");
        let view = g.get_view_height();
        for q in &panels {
            assert!(q.y + q.h <= view + 0.5, "{size:?}: a panel ends over the strips: {} + {} in {view}", q.y, q.h);
        }
        p.act(Action::Move { pane: None, by: 1 });
        p.act(Action::Move { pane: None, by: -1 });
        assert_eq!(on(&ui), On::Nothing, "{size:?}: back from the first tile: the view's own row, over the tiles");
        assert!(p.at_top(), "{size:?}: which is the top");
        let n = g.get_tiles().row_count();
        let mut moves = 0;
        while !matches!(on(&ui), On::Page(_)) && moves < 400 {
            p.act(Action::Move { pane: None, by: 1 });
            moves += 1;
        }
        assert_eq!(on(&ui), On::Page(0), "{size:?}: the dial reaches the pages' strip after the {n} tiles");
    }
}

// Pictures: FM, the organ and a generic page in Part Edit at the FANTOM's size and in a desktop window's, and each in a
// desktop window outside Part Edit (automatic), in the keyboard's theme, in target/screens as tab-placement-*.png.
#[test]
fn tab_placement_pictures() {
    let (fm_list, fm_layouts) = fm();
    let organ: serde_json::Value = super::drawbars::organ();
    let organ_layouts = vec![fixture("organ-layout.json"), fixture("organ-layout-compact.json")];
    let generic = super::tabs::five_pages();
    for (name, list, layouts) in [("fm", &fm_list, &fm_layouts), ("organ", &organ, &organ_layouts), ("generic", &generic, &vec![])] {
        for (place, size, pane) in [("fantom-part-edit", FANTOM, true), ("desktop-part-edit", DESKTOP, true), ("desktop-window", DESKTOP, false)] {
            let (s, _p) = open(list, layouts.clone(), size, pane);
            assert_eq!(s.ui.global::<GridState>().get_layout() == 2, pane, "{name} {place}");
            png(&s, &format!("tab-placement-{name}-{place}"));
        }
    }
}
