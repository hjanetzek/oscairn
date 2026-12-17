// SPDX-License-Identifier: AGPL-3.0-or-later
//! Setlists in the library (`Session::setlist`, `Session::saveSetlist`), ported from
//! `core/control/src/performance.cpp`.

use super::{performance, Session};
use crate::files::info::{read_bounded, read_info_file, Origin};
use crate::files::library::random_id;
use crate::files::setlist::{read_setlist, write_setlist, Setlist};
use std::path::PathBuf;

const DOCUMENT: &str = "setlist.json";
const FORMAT: &str = "oscairn.setlist";

impl Session {
    /// `Session::setlist`: read a setlist document from the library by ID.
    pub fn setlist(&mut self, id: &str) -> Result<Setlist, String> {
        let l = self.library()?;
        let item = l.find(id).filter(|i| i.kind == "setlist").ok_or_else(|| performance::bad("no such setlist in the library"))?;
        let item_id = item.id.clone();
        let path = PathBuf::from(&item.path).join(DOCUMENT);
        let bytes = read_bounded(&path, 1024 * 1024)?;
        let mut s = read_setlist(&bytes, &l.types)?;
        s.info.id = item_id; // a copied folder's first one is the one listed
        Ok(s)
    }

    /// `Session::saveSetlist`: validate info, update an existing user setlist or create a new one,
    /// and rescan the library.
    pub fn save_setlist(&mut self, mut s: Setlist) -> Result<String, String> {
        let l = self.library()?;
        performance::check_info_fields(&s.info.name, &s.info.description, &s.info.tags, &s.info.color)?;
        // A locked library's setlist (or a non-setlist ID) is saved as a new one of the user's own.
        let existing = if s.info.id.is_empty() {
            None
        } else {
            l.find(&s.info.id).filter(|i| i.kind == "setlist" && i.library.is_empty()).map(|i| PathBuf::from(&i.path))
        };
        let folder = if let Some(folder) = existing {
            let was = read_info_file(&folder.join(DOCUMENT), FORMAT, &l.types)?;
            s.info.parent = was.revision;
            s.info.origin = was.origin;
            folder
        } else {
            s.info.id = random_id();
            s.info.parent.clear();
            s.info.origin = Origin::default();
            l.new_folder(&s.info.name, "setlist")?
        };
        s.info.revision = random_id();
        let id = s.info.id.clone();
        write_setlist(&folder, s, &l.types)?;
        l.rescan();
        Ok(id)
    }
}
