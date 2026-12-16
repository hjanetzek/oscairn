// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC 0051 step 5 (#625): the widget check `oscairn-plugin-check` runs (`oscairn-ui --check-widgets`, src/widgets.rs
//! `check_layout`) refuses what the runtime refuses, one fixture per denied item and per limit, naming the layout file,
//! the element's JSON path, the widget file and the problem; the example widget the guide shows passes.
#![cfg(feature = "widgets")]

use crate::widgets;
use serde_json::json;
use std::path::{Path, PathBuf};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oscairn-widget-check-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("widgets")).unwrap();
    dir
}

/// A layout of one widget element per `(file, component)`, each bound to four parameters.
fn layout(dir: &Path, widgets: &[(&str, &str)]) -> PathBuf {
    let elements: Vec<_> = widgets
        .iter()
        .map(|(file, component)| {
            json!({"element": "widget", "source": format!("widgets/{file}"), "component": component, "api": 1,
                "parameters": [{"id": 1}, {"id": 2}, {"id": 3}, {"id": 4}],
                "fallback": {"element": "knob", "parameter": {"id": 1}}, "place": {"x": 0, "y": 0, "w": 12, "h": 4}})
        })
        .collect();
    let text = json!({"format": "oscairn.layout", "version": 2, "screen": {"mode": "full", "min": {"width": 300, "height": 150}},
        "pages": [{"id": "p", "elements": elements}]});
    let file = dir.join("check.json");
    std::fs::write(&file, text.to_string()).unwrap();
    file
}

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/widgets").join(name)).unwrap()
}

const HEAD: &str = "import { OscairnWidget, Theme } from \"@oscairn/widget-1.slint\";\n";

#[test]
fn the_check_refuses_each_denied_item_and_limit() {
    let dir = scratch("denied");
    let w = dir.join("widgets");
    // Each case: its file, its component, its text and the words of its refusal.
    let body = |inner: &str| format!("{HEAD}export component W inherits OscairnWidget {{ {inner} }}\n");
    let cases: Vec<(String, &str, String, &str)> = vec![
        ("timer.slint".into(), "Ticks", fixture("timer.slint"), "timer"),
        ("many.slint".into(), "Many", fixture("many.slint"), "more than 1000"),
        ("nested.slint".into(), "Nested", fixture("nested.slint"), "more than 1000"),
        ("broken.slint".into(), "Broken", fixture("broken.slint"), "nothing"),
        ("bounds.slint".into(), "Bounds", fixture("bounds.slint"), "not inside the widget"),
        ("popup.slint".into(), "W", body("p := PopupWindow { } TouchArea { clicked => { p.show(); } }"), "popup"),
        ("input.slint".into(), "W", body("TextInput { }"), "TextInput"),
        ("inherits.slint".into(), "W", format!("{HEAD}component Box inherits FocusScope {{ }}\nexport component W inherits OscairnWidget {{ Box {{ }} }}\n"), "may not have a FocusScope"),
        ("focus.slint".into(), "W", body("FocusScope { key-pressed(e) => { accept } }"), "may not have a FocusScope"),
        ("drag.slint".into(), "W", body("DragArea { }"), "may not have a DragArea"),
        ("drop.slint".into(), "W", body("DropArea { }"), "may not have a DropArea"),
        ("url.slint".into(), "W", body("Image { source: @image-url(\"https://example.org/x.png\"); }"), "image"),
        ("outside.slint".into(), "W", body("Image { source: @image-url(\"../x.png\"); }"), "image"),
        ("font.slint".into(), "W", format!("import \"face.ttf\";\n{}", body("")), "font"),
        ("unbounded.slint".into(), "W", format!("{HEAD}export component W inherits OscairnWidget {{ in property <int> n; for i in n: Rectangle {{ }} }}\n"), "more than 1000"),
        ("grow.slint".into(), "W", body("property <[int]> a; TouchArea { clicked => { a.push(1); } }"), "ArrayPush"),
        ("large.slint".into(), "W", body(&format!("/* {} */", "x".repeat(17 * 1024))), "larger than 16384"),
        ("absent.slint".into(), "W", String::new(), "Cannot find requested import"),
        ("named.slint".into(), "Other", body(""), "No exported type called 'Other'"),
    ];
    std::fs::write(w.join("face.ttf"), b"not really a font").unwrap();
    for (file, _, text, _) in &cases {
        if !text.is_empty() {
            std::fs::write(w.join(file), text).unwrap();
        }
    }
    let file = layout(&dir, &cases.iter().map(|(f, c, _, _)| (f.as_str(), *c)).collect::<Vec<_>>());
    let (passed, lines) = widgets::check_layout(&file);
    assert!(!passed, "{lines:#?}");
    for (k, (f, c, _, why)) in cases.iter().enumerate() {
        let at = format!("FAIL: widget check.json/pages/0/elements/{k} widgets/{f} ({c}): ");
        assert!(lines.iter().any(|l| l.starts_with(&at) && l.contains(why)), "{f}: no \"{at}...{why}\" in {lines:#?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_check_holds_a_folder_to_its_limits() {
    let dir = scratch("limits");
    let w = dir.join("widgets");
    let one = format!("{HEAD}export component W inherits OscairnWidget {{ }}\n");
    for k in 0..33 {
        std::fs::write(w.join(format!("w{k}.slint")), &one).unwrap();
    }
    std::fs::create_dir_all(w.join("images")).unwrap();
    std::fs::write(w.join("images/a.png"), vec![0u8; 1024 * 1024 + 1]).unwrap();
    std::fs::write(w.join("images/b.png"), vec![0u8; 1024 * 1024]).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("check.json"), w.join("link.slint")).unwrap();
    let (passed, lines) = widgets::check_layout(&layout(&dir, &[("w0.slint", "W")]));
    assert!(!passed);
    assert!(lines.iter().any(|l| l == "FAIL: widgets folder: 33 widget files, more than 32"), "{lines:#?}");
    assert!(lines.iter().any(|l| l == "FAIL: widgets folder: 2097153 bytes of images, more than 2097152"), "{lines:#?}");
    #[cfg(unix)]
    assert!(lines.iter().any(|l| l.starts_with("FAIL: widgets folder: widgets/link.slint is a link")), "{lines:#?}");
    // The widget itself passes, with a warning: four parameters, one stop (its whole rectangle).
    assert!(lines.iter().any(|l| l.starts_with("ok: widget check.json/pages/0/elements/0 widgets/w0.slint (W) compiles")), "{lines:#?}");
    assert!(lines.iter().any(|l| l.starts_with("warning: widget check.json/pages/0/elements/0 widgets/w0.slint (W) binds 4 parameters and has 1 focus stops")), "{lines:#?}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// The guide's example widget (docs/layout-widgets.md), in the SDK's example instrument: the check passes it, and a
/// widget written for an API version this host lacks is a warning (its fallback is drawn), not a refusal.
#[test]
fn the_example_widget_passes() {
    let sine = Path::new(env!("CARGO_MANIFEST_DIR")).join("../sdk/rust/examples/sine/Layouts/sine.json");
    let (passed, lines) = widgets::check_layout(&sine);
    assert!(passed, "{lines:#?}");
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].starts_with("ok: widget sine.json/pages/0/elements/0 widgets/envelope.slint (Envelope) compiles and draws within the limits at 1280x480, 2 focus stops"), "{lines:#?}");
    let dir = scratch("api");
    std::fs::write(dir.join("v.json"), std::fs::read_to_string(&sine).unwrap().replace("\"api\": 1", "\"api\": 2")).unwrap();
    let (passed, lines) = widgets::check_layout(&dir.join("v.json"));
    assert!(passed && lines[0].starts_with("warning: widget v.json/pages/0/elements/0 widgets/envelope.slint (Envelope): widget API version 2 is not one this host draws"), "{lines:#?}");
    std::fs::remove_dir_all(dir).unwrap();
}
