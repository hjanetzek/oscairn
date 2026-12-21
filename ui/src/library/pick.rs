// SPDX-License-Identifier: AGPL-3.0-or-later
//! The device's item picker (RFC 0052 "The device's picker"): the Library's list screen opened for one item type over a
//! plugin's page, its tab row, search and sidebar as they are. The built-in choice is pinned as the first row of every
//! list and filter; the list is asked off the frame (`library.query` with the picker's `type`, `maxVersion` and `fits`)
//! and a calm loading row shows until it answers; the dial and the knobs move the cursor and nothing is chosen until a
//! press. Nothing is auditioned on a cursor move.

use serde_json::{json, Value};

/// A plugin's `item-picker` being chosen for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pick {
    pub node: u64,
    pub picker: String,
    pub item_type: String,
    /// The element's label (the tab's name) and its built-in name (`Oscairn` for models).
    pub label: String,
    pub none: String,
    /// 0: any.
    pub max_version: u32,
    /// The filter's field, even before its value is known. Empty when the picker has no filter.
    pub filter: Option<String>,
    /// The filter's field and its parameter's current plain value, once known.
    pub fits: Option<(String, i64)>,
    /// The item playing now, by id and content hash (both empty: the built-in): its row is lit.
    pub chosen: String,
    pub chosen_hash: String,
}

impl Pick {
    /// The Library's query made the picker's: its type in place of the kind, and its version cap and filter.
    pub fn query(&self, mut params: Value) -> Value {
        if let Some(p) = params.as_object_mut() {
            p.remove("kind");
            p.insert("type".into(), json!(self.item_type));
            if self.max_version > 0 {
                p.insert("maxVersion".into(), json!(self.max_version));
            }
            if let Some((field, value)) = &self.fits {
                p.insert("fits".into(), json!({"field": field, "value": value}));
            }
        }
        params
    }

    /// A declared filter still waiting for its value must not turn into an unfiltered query.
    pub fn filter_pending(&self) -> bool {
        self.filter.is_some() && self.fits.is_none()
    }

    /// Whether two snapshots name the same picker, independent of its current filter value.
    pub fn same_picker(&self, other: &Pick) -> bool {
        self.node == other.node
            && self.picker == other.picker
            && self.item_type == other.item_type
            && self.max_version == other.max_version
            && self.filter == other.filter
    }

    /// Whether the filter identity and value agree. An unresolved value in the request is filled in by
    /// `assets.chosen`; a known value must still match exactly (the request generation guards later changes).
    pub fn same_filter(&self, other: &Pick) -> bool {
        if self.filter != other.filter {
            return false;
        }
        match (&self.fits, &other.fits) {
            (Some(a), Some(b)) => a == b,
            (None, None) => true,
            (None, Some(_)) => self.filter.is_some(),
            (Some(_), None) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_query_names_the_type_the_cap_and_the_filter() {
        let mut p = Pick { item_type: "org.example.reverb-model".into(), ..Pick::default() };
        assert_eq!(p.query(json!({"kind": "sound", "limit": 1000, "text": "hall"})), json!({"type": "org.example.reverb-model", "limit": 1000, "text": "hall"}));
        p.max_version = 2;
        p.fits = Some(("mode".into(), 4));
        assert_eq!(p.query(json!({"kind": "sound", "limit": 1000})), json!({"type": "org.example.reverb-model", "limit": 1000, "maxVersion": 2, "fits": {"field": "mode", "value": 4}}));
    }
}
