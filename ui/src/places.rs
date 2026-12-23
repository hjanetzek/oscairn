// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where a computer's windows were (#25): `windows.json` in the configuration folder, an object of each window's place and
//! size by its name (windows.rs `name`), read at start and written at the end. The file is anybody's to change: what is not a
//! place is left out, and a size is kept within what a window can be. Which displays there are is asked when a window is
//! shown (windows.rs), as one may be gone since.

use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// The longest file read, in bytes; ours is a few hundred.
const FILE_MAX: u64 = 64 * 1024;
/// The largest side of a window, and the farthest from the first display's corner one may be.
const SIDE_MAX: f64 = 16384.;
const FAR: f64 = 100_000.;
/// How much of a window's top edge must be on a display for it to be dragged back by hand.
#[cfg(any(feature = "desktop", test))]
const GRIP: (f64, f64) = (80., 20.);

/// A window's place: its corner in the desktop's units (points on macOS, pixels elsewhere; none where the system does not say,
/// as on Wayland) and its size in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub at: Option<(f64, f64)>,
    pub size: (f64, f64),
}

/// A display in the desktop's units, with how many of them a logical pixel is on it (1 on macOS, else its scale).
#[cfg(any(feature = "desktop", test))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    pub at: (f64, f64),
    pub size: (f64, f64),
    pub unit: f64,
}

/// The places in the file's text for the windows in `names`; `least` is the least size a window has.
pub fn parse(text: &str, names: &[&str], least: (f32, f32)) -> BTreeMap<String, Place> {
    let Ok(Value::Object(all)) = serde_json::from_str::<Value>(text) else { return BTreeMap::new() };
    let place = |v: &Value| {
        let number = |key: &str| v[key].as_f64().filter(|n| n.is_finite());
        let size = (number("width")?.clamp(least.0.into(), SIDE_MAX), number("height")?.clamp(least.1.into(), SIDE_MAX));
        let at = number("x").zip(number("y")).filter(|(x, y)| x.abs() <= FAR && y.abs() <= FAR);
        Some(Place { at, size })
    };
    names.iter().filter_map(|name| Some((name.to_string(), place(all.get(*name)?)?))).collect()
}

pub fn text(places: &BTreeMap<String, Place>) -> String {
    let all: Map<String, Value> = places
        .iter()
        .map(|(name, p)| {
            let mut v = json!({"width": p.size.0, "height": p.size.1});
            if let Some((x, y)) = p.at {
                v["x"] = json!(x);
                v["y"] = json!(y);
            }
            (name.clone(), v)
        })
        .collect();
    format!("{:#}\n", Value::Object(all))
}

pub fn read(path: &std::path::Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path)?.take(FILE_MAX).read_to_string(&mut text)?;
    Ok(text)
}

/// Where a window that no display shows the top edge of goes: the middle of the first display, no larger than it. None when
/// it can be reached where it is, or nothing is known of the displays or its place.
#[cfg(any(feature = "desktop", test))]
pub fn brought_back(place: &Place, displays: &[Display]) -> Option<Place> {
    let (x, y) = place.at?;
    let reached = |d: &Display| {
        let across = (x + place.size.0 * d.unit).min(d.at.0 + d.size.0) - x.max(d.at.0);
        across >= GRIP.0 * d.unit && y >= d.at.1 && y + GRIP.1 * d.unit <= d.at.1 + d.size.1
    };
    let first = displays.first()?;
    if displays.iter().any(reached) {
        return None;
    }
    let size = (place.size.0.min(first.size.0 / first.unit), place.size.1.min(first.size.1 / first.unit));
    let middle = |at: f64, room: f64, side: f64| at + (room - side * first.unit) / 2.;
    Some(Place { at: Some((middle(first.at.0, first.size.0, size.0), middle(first.at.1, first.size.1, size.1))), size })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEAST: (f32, f32) = (900., 620.);
    const LAPTOP: Display = Display { at: (0., 0.), size: (1440., 900.), unit: 1. };

    fn at(x: f64, y: f64) -> Place {
        Place { at: Some((x, y)), size: (1000., 700.) }
    }

    #[test]
    fn places_come_back_as_they_were_kept() {
        let kept = BTreeMap::from([("home".to_string(), at(-1200.5, 40.)), ("oscairn.library".to_string(), Place { at: None, size: (1280., 720.) })]);
        assert_eq!(parse(&text(&kept), &["home", "oscairn.library"], LEAST), kept);
    }

    // The file is outside input: nothing in it panics, makes a window that cannot be used, or is carried along.
    #[test]
    fn a_hostile_file_places_nothing_unusable() {
        for bad in ["", "null", "[]", "{", "{\"home\": 3}", "{\"home\": {}}", "{\"home\": {\"width\": \"9\", \"height\": 700}}", "{\"home\": {\"width\": 1e999, \"height\": 700}}", &"[".repeat(100_000)] {
            assert!(parse(bad, &["home"], LEAST).is_empty(), "{:.60}", bad);
        }
        let odd = parse(r#"{"home": {"x": 1e300, "y": 0, "width": -5, "height": 1e300}, "other": {"width": 1000, "height": 700}}"#, &["home"], LEAST);
        assert_eq!(odd, BTreeMap::from([("home".to_string(), Place { at: None, size: (900., SIDE_MAX) })]));
    }

    #[test]
    fn a_file_is_read_no_further_than_its_limit() {
        let path = std::env::temp_dir().join(format!("oscairn-ui-places-{}.json", std::process::id()));
        std::fs::write(&path, " ".repeat(FILE_MAX as usize + 10)).unwrap();
        assert_eq!(read(&path).unwrap().len() as u64, FILE_MAX);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_window_is_brought_back_only_from_where_no_display_shows_it() {
        let side = Display { at: (1440., -200.), size: (3840., 2160.), unit: 2. };
        for (place, displays) in [(at(100., 50.), vec![LAPTOP]), (at(-900., 50.), vec![LAPTOP]), (at(1500., -150.), vec![LAPTOP, side])] {
            assert_eq!(brought_back(&place, &displays), None, "{place:?}");
        }
        // Its display unplugged; left of, above and below the one there is; a sliver at the edge.
        for place in [at(1500., -150.), at(-1000., 50.), at(100., -30.), at(100., 890.), at(1400., 50.)] {
            assert_eq!(brought_back(&place, &[LAPTOP]), Some(at(220., 100.)), "{place:?}");
        }
        assert_eq!(brought_back(&at(5000., 0.), &[]), None, "no display known: left alone");
        assert_eq!(brought_back(&Place { at: None, ..at(0., 0.) }, &[LAPTOP]), None);
    }

    #[test]
    fn a_window_brought_back_fits_the_display() {
        let scaled = Display { at: (0., 0.), size: (1920., 1200.), unit: 2. };
        let big = Place { at: Some((9000., 0.)), size: (2000., 500.) };
        assert_eq!(brought_back(&big, &[scaled]), Some(Place { at: Some((0., 100.)), size: (960., 500.) }));
    }
}
