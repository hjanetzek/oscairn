// SPDX-License-Identifier: AGPL-3.0-or-later
//! A plugin's layout files (RFC 0048 "Layout files: a plugin's screen as data", docs/layout-file.md), read by the
//! reader the plugin check shares (core/layout/rust, oscairn-layout) into the pages and tabs model the parameter pages
//! already draw (src/tabs.rs): each layout page a page, its controls tiles of the shared grid, so the tab style, the
//! scroll bar, the cursor, the dial and the screen knobs are the generated editor's own. A file the check refuses is
//! left out: the screen mode it was for gets the generated editor. What is drawn of each element: oscairn-layout's docs.

use crate::grid::Param;
use crate::tabs::{Model, Page, Placed};
pub use oscairn_layout::{pick, Layout, Place};

/// The layout files beside a plugin's build: `*.json` in `Layouts/<id>/` when the bundle has a folder for the plugin's
/// id, else in `Layouts/`, in the build folder or in the folder holding a build file (docs/layout-file.md "Where the
/// files live"; oscairn_layout::folder), by name. None readable: none.
pub fn files(build: &str, id: &str) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(oscairn_layout::folder(std::path::Path::new(build), id)) else { return vec![] };
    let mut paths: Vec<_> = read.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    paths.sort();
    paths.iter().filter_map(|p| std::fs::read_to_string(p).ok()).collect()
}

/// A layout file read against the editor's parameters, or the check's words for why it cannot be drawn.
pub fn parse(text: &str, params: &[Param]) -> Result<Layout, String> {
    let params: Vec<oscairn_layout::Param> = params
        .iter()
        .map(|p| oscairn_layout::Param { id: p.id, name: p.name.clone(), module: p.module.clone(), field: p.field.clone(), index: p.index, stepped: p.stepped, view: p.view })
        .collect();
    oscairn_layout::read(text.as_bytes(), "layout", &params)
}

/// The pages model the grid draws: one page per layout page, its nested pages its tabs (and their groups: a third level).
pub fn model(layout: &Layout) -> Model {
    let pages = layout
        .pages
        .iter()
        .map(|p| Page {
            name: p.title.clone(),
            tabs: p.tabs.clone(),
            params: p.items.iter().map(|i| Placed { param: i.param, tab: i.tab, heading: i.heading.clone() }).collect(),
            indexed: None,
            groups: p.groups.clone(),
        })
        .collect();
    Model { pages }
}
