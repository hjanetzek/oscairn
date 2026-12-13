// SPDX-License-Identifier: AGPL-3.0-or-later
//! Part Edit (#531) on the shell: the chain column beside the Part screen or a plugin's page. The
//! column's cursor switches the pane to the chosen tile's editor; Confirm moves the dial into the
//! pane, Back out of it to the column, and Back again to where Part Edit was opened from.

use super::*;
use crate::edit::Kind;

impl App {
    fn edit_shown(&self) {
        if let Some(ui) = self.ui() {
            self.edit.show(&ui);
        }
    }

    /// A part opened (Play, the Parts list, Routing, the part switcher): PART chosen, its settings in the pane with the dial.
    pub(super) fn edit_open(&mut self, id: u32) {
        self.edit.open(id, &self.last_graph, None);
        self.edit.pane = true;
        self.part.open(id);
        self.go(Screen::Part);
        self.edit_shown();
    }

    /// A place that names a plugin (the chain, a Part row): Part Edit with that plugin chosen and its page in the pane.
    pub(super) fn edit_open_node(&mut self, node: u64, name: &str, from: Screen) {
        self.edit.choose_node(Some(node));
        self.edit.pane = true;
        self.open_params(node, name, from);
        self.edit_shown();
    }

    /// The pane shows the chosen tile's editor: a plugin's page, else the part's settings.
    pub(super) fn edit_show_chosen(&mut self) {
        match self.edit.chosen().cloned() {
            Some(t) if t.node != 0 => self.open_params(t.node, &t.name, Screen::Part),
            _ => self.go(Screen::Part),
        }
        self.edit_shown();
    }

    /// Back from the chain screen (opened from a Part row or "+ Add"): the part's settings, a plugin opened from the chain let go.
    pub(super) fn edit_chain_back(&mut self) {
        if self.edit.chosen().is_some_and(|t| t.node != 0) {
            self.edit.choose_node(None);
        }
        self.edit_show_chosen();
    }

    /// The pane's own Back went past its top: the dial goes to the column, whose Back leaves Part Edit.
    pub(super) fn edit_back(&mut self) {
        if self.edit.tiles.is_empty() {
            // The graph not read yet: no column to go to.
            return self.go(self.part_from);
        }
        self.edit_focus_pane(false);
        self.show_bar();
    }

    pub(super) fn edit_focus_pane(&mut self, pane: bool) {
        self.edit.pane = pane;
        self.edit_shown();
    }

    pub(super) fn edit_graph(&mut self) {
        self.edit.graph(&self.last_graph);
        self.edit_shown();
    }

    /// A tap on a tile: it is chosen and the column has the dial; "+ Add" opens the insert effects.
    pub(super) fn edit_tap(&mut self, i: usize) {
        if i >= self.edit.tiles.len() {
            return;
        }
        self.edit.at = i;
        self.edit.pane = false;
        self.edit_enter_or_show(false);
    }

    fn edit_enter_or_show(&mut self, enter: bool) {
        let Some(kind) = self.edit.chosen().map(|t| t.kind) else { return };
        if kind == Kind::Add {
            // shortcut: "+ Add" opens the chain screen, where effects are added today, until #531's Add menu.
            self.chain.open(self.edit.part);
            self.start_scan();
            self.go(Screen::Chain);
            return;
        }
        if enter {
            self.edit.pane = true;
            if self.screen == Screen::Part {
                self.on_part(|p| p.open(p.id()));
            }
        }
        self.edit_show_chosen();
    }

    /// The dial or buttons while the column has them.
    pub(super) fn edit_act(&mut self, action: Action) {
        let by = match action {
            Action::Move { by, .. } | Action::Arrow { dy: by, .. } => by,
            Action::Page(by) | Action::End(by) => by * self.edit.tiles.len() as i32,
            Action::Confirm(_) => return self.edit_enter_or_show(true),
            Action::Cancel(_) | Action::Reset => return,
        };
        if self.edit.step(by) {
            self.edit_show_chosen();
        }
    }

    /// The bar's own actions of Part Edit: the part switcher, then Routing.
    pub(super) fn edit_tool(&mut self, i: usize) {
        match i {
            0 | 1 => {
                if let Some(id) = self.edit.neighbor(&self.last_graph, if i == 0 { -1 } else { 1 }) {
                    self.edit_open(id);
                }
            }
            _ => {
                self.routing.opened();
                if let Some(node) = self.edit.chosen().map(|t| t.node).filter(|&n| n != 0) {
                    self.routing.choose_node(node);
                }
                self.start_scan();
                self.go(Screen::Routing);
            }
        }
    }
}
