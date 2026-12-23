// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC 0051 step 7 (#627): the same widget in several windows of one process, as plugin windows on a desktop and editors
//! in a DAW are: drawn alike in each at its own scale, each window's page and theme its own; and the loader in a process
//! that is not Oscairn's (its environment, its working folder), reading only the widget's folder.

use super::widget_runtime::{idle, instance, layout, layouts, list, open_beside, stops, Page};
use super::*;
use crate::widgets;
use slint_interpreter::Value;
use std::path::{Path, PathBuf};

/// The widgets guide's example plugin's `Layouts` folder (docs/layout-widgets.md).
fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../sdk/rust/examples/sine/Layouts")
}

fn example_parameters() -> serde_json::Value {
    let p = |id: u32, module: &str, field: &str| {
        json!({"id": id, "name": format!("{module} {field}"), "module": module, "field": field, "index": 0, "minimum": 0., "maximum": 1.,
            "defaultValue": 0.5, "stepped": false, "flags": 0, "widget": "auto", "priority": 0, "group": 0})
    };
    json!({"parameters": [p(1, "Envelope", "attack"), p(2, "Envelope", "release"), p(3, "Output", "")]})
}

/// The picture the example must be in `s`: itself in a bare window of the same size and scale, with the same theme and
/// inputs, in 8-bit RGB.
fn alone(p: &Page, scale: f32, w: usize, h: usize) -> Vec<Rgb8Pixel> {
    let live = instance(p);
    let definition = widgets::compile_widget(&example().join("widgets"), "envelope.slint", "Envelope").unwrap();
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    window.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
    window.set_size(PhysicalSize::new(w as u32, h as u32));
    let bare = definition.create_with_existing_window(window.window()).unwrap();
    for (name, _) in definition.global_properties("Theme").unwrap() {
        bare.set_global_property("Theme", &name, live.get_global_property("Theme", &name).unwrap()).unwrap();
    }
    for name in ["values", "texts", "focused"] {
        bare.set_property(name, live.get_property(name).unwrap()).unwrap();
    }
    bare.show().unwrap();
    let mut pixels = vec![Rgb8Pixel::default(); w * h];
    window.draw_if_needed(|r| {
        r.render(&mut pixels, w);
    });
    pixels
}

/// The guide's example in three windows open at once, each at its own size and scale: Part Edit on the FANTOM's screen, a
/// desktop window at 2 and an editor of a DAW's usual size at 1.25. Each draws what the widget alone draws at that scale.
#[test]
fn the_example_widget_is_the_same_picture_in_every_window() {
    // The trial's frame limit is for the devices' speed, not a slow test runner's.
    widgets::FRAME_CAP.with(|c| c.set(std::time::Duration::from_secs(5)));
    let contexts = [("widget-window-device", 1280, 720, 1.55, true), ("widget-window-desktop", 2000, 1400, 2.0, false), ("widget-window-editor", 1000, 700, 1.25, false)];
    widgets::reset();
    let text = std::fs::read_to_string(example().join("sine.json")).unwrap();
    let mut open: Vec<(Screen, Page)> = contexts
        .iter()
        .map(|&(_, w, h, scale, part_edit)| {
            let mut s = Screen::sized(w, h);
            s.set_scale(scale);
            let p = open_beside(&mut s, &example(), "1.0", text.clone(), part_edit, example_parameters());
            (s, p)
        })
        .collect();
    for ((name, _, _, scale, _), (s, p)) in contexts.iter().zip(&mut open) {
        idle(s);
        assert_eq!(stops(&s.ui), ["Attack", "Release"], "{name}: the widget is drawn");
        png(s, name);
        let at = s.ui.global::<crate::WidgetState>().get_places().row_data(0).unwrap();
        let tree = widget_origin(s);
        let px = |l: f32| (l * scale).round() as usize;
        let (x, y, w, h) = (px(tree.0), px(tree.1), px(at.w), px(at.h));
        let want = alone(p, *scale, w, h);
        // Inside the corners' radius: outside it the page shows through.
        let edge = px(s.ui.global::<crate::Theme>().get_radius()) + 2;
        // A page places a widget at a fraction of a pixel, so its edges are blended otherwise: each pixel is one the
        // alone picture has there, or lies between those beside it (16 of 255 more or less: the tip of a stroke is drawn on
        // one side of the fraction only).
        let mut far = 0;
        for j in edge..h - edge {
            for i in edge..w - edge {
                let near = [-1isize, 0, 1].into_iter().flat_map(|dj| [-1isize, 0, 1].map(|di| want[j.wrapping_add_signed(dj) * w + i.wrapping_add_signed(di)]));
                let a = s.pixels[(y + j) * s.w + x + i];
                far += usize::from([|p: Rgb8Pixel| p.r, |p: Rgb8Pixel| p.g, |p: Rgb8Pixel| p.b].iter().any(|c| {
                    let (low, high) = near.clone().map(c).fold((255u8, 0u8), |(l, m), v| (l.min(v), m.max(v)));
                    !(low.saturating_sub(16)..=high.saturating_add(16)).contains(&c(a))
                }));
            }
        }
        assert_eq!(far, 0, "{name}: {far} pixels of {w}x{h} are not the widget's own at scale {scale}");
    }
}

/// Where the first widget is drawn in the window, in logical pixels.
fn widget_origin(s: &Screen) -> (f32, f32) {
    use i_slint_core::item_tree::ItemRc;
    let mut stack = vec![ItemRc::new_root(i_slint_core::window::WindowInner::from_pub(s.ui.window()).component())];
    while let Some(item) = stack.pop() {
        if item.is_visible() && item.downcast::<i_slint_core::items::ComponentContainer>().is_some() {
            let at = item.map_to_window(Default::default());
            return (at.x, at.y);
        }
        stack.extend(item.next_sibling());
        stack.extend(item.first_child());
    }
    panic!("no widget is drawn")
}

/// Two windows with widgets waiting: the page opened last neither drops what the first one queued nor is the only one told
/// when they are ready, also when both wait for the same widget.
#[test]
fn every_window_gets_the_widgets_it_waits_for() {
    for second in ["adsr.slint", "knobbed.slint"] {
        widgets::reset();
        let component = if second == "adsr.slint" { "Adsr" } else { "Knobbed" };
        let (mut a, mut b) = (Screen::sized(1280, 720), Screen::sized(1440, 900));
        let _pa = open_beside(&mut a, &layouts(), "1.0", layout("adsr.slint", "Adsr", 1), false, list());
        let pb = open_beside(&mut b, &layouts(), "1.0", layout(second, component, 1), false, list());
        // The second window opens its page again: its own waiting widget goes, the first window's stays.
        pb.borrow_mut().set_layouts(vec![layout(second, component, 1)]);
        assert!(stops(&a.ui).is_empty() && stops(&b.ui).is_empty(), "nothing is compiled when a page opens");
        pb.borrow_mut().shown();
        // As the event loop does: a page told of the first compile asks again for what it still waits for.
        while widgets::idle() {
            slint::platform::update_timers_and_animations();
        }
        a.frame();
        b.frame();
        assert!(!stops(&a.ui).is_empty(), "{second}: the first window's page has its widget");
        assert!(!stops(&b.ui).is_empty(), "{second}: the second window's page has its widget");
    }
    // Both wait for one widget and the first window goes to another page: the second's still comes.
    widgets::reset();
    let (mut a, mut b) = (Screen::sized(1280, 720), Screen::sized(1440, 900));
    let pa = open_beside(&mut a, &layouts(), "1.0", layout("adsr.slint", "Adsr", 1), false, list());
    let _pb = open_beside(&mut b, &layouts(), "1.0", layout("adsr.slint", "Adsr", 1), false, list());
    pa.borrow_mut().set_layouts(vec![layout("knobbed.slint", "Knobbed", 1)]);
    idle(&mut b);
    assert!(!stops(&b.ui).is_empty(), "the widget the first window no longer waits for");
}

/// A window's theme reaches its own widgets, not those of another window with another theme.
#[test]
fn a_widget_takes_its_own_windows_theme() {
    widgets::reset();
    let (mut a, mut b) = (Screen::sized(1280, 720), Screen::sized(1280, 720));
    let pa = open_beside(&mut a, &layouts(), "1.0", layout("adsr.slint", "Adsr", 1), false, list());
    let pb = open_beside(&mut b, &layouts(), "1.0", layout("adsr.slint", "Adsr", 1), false, list());
    idle(&mut a);
    idle(&mut b);
    let accent = |p: &Page| instance(p).get_global_property("Theme", "accent").unwrap();
    let brush = |s: &Screen| Value::Brush(slint::Brush::SolidColor(s.ui.global::<crate::Theme>().get_accent()));
    let other = all_themes().into_iter().find(|t| t.data.ink("accent") != a.ui.global::<crate::Theme>().get_accent()).expect("a theme of another accent");
    theme::apply(&b.ui, &other);
    assert_ne!(brush(&a), brush(&b));
    assert_eq!((accent(&pa), accent(&pb)), (brush(&a), brush(&b)));
}

/// The loader as it runs inside a DAW: `a_host_process` again in a process of its own whose environment holds Slint's
/// variables and whose working folder holds files named as the widget's imports are.
#[test]
fn the_loader_reads_only_the_widgets_folder_in_another_process() {
    let root = std::env::temp_dir().join(format!("oscairn-widget-host-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (daw, folder) = (root.join("daw"), root.join("Layouts/widgets"));
    std::fs::create_dir_all(&daw).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let head = "import { OscairnWidget } from \"@oscairn/widget-1.slint\";\n";
    let image = |path: &str| format!("{head}export component W inherits OscairnWidget {{ Image {{ source: @image-url(\"{path}\"); }} }}\n");
    let import = |path: &str| format!("{head}import {{ Theirs }} from \"{path}\";\nexport component W inherits OscairnWidget {{ Theirs {{ }} }}\n");
    std::fs::write(daw.join("project.slint"), "export component Theirs inherits Rectangle { }\n").unwrap();
    std::fs::write(daw.join("project.png"), super::widget_runtime::PNG).unwrap();
    std::fs::write(folder.join("own.png"), super::widget_runtime::PNG).unwrap();
    let project = |name: &str| daw.join(name).display().to_string().replace('\\', "/");
    std::fs::write(folder.join("refused0.slint"), import("project.slint")).unwrap(); // in the working folder
    std::fs::write(folder.join("refused1.slint"), import(&project("project.slint"))).unwrap();
    std::fs::write(folder.join("refused2.slint"), image("project.png")).unwrap();
    std::fs::write(folder.join("refused3.slint"), image(&project("project.png"))).unwrap();
    std::fs::write(folder.join("refused4.slint"), image("../../daw/project.png")).unwrap();
    // Accepted only by a compiler told to allow experimental syntax.
    std::fs::write(folder.join("refused5.slint"), format!("{head}export component W inherits OscairnWidget {{ in property <int> focused; match root.focused {{ 0: Rectangle {{ }} *: Rectangle {{ }} }} }}\n")).unwrap();
    std::fs::write(folder.join("own.slint"), image("own.png")).unwrap();
    std::fs::write(folder.join("scaled.slint"), format!("{head}export component W inherits OscairnWidget {{ out property <float> scale: 1px / 1phx; }}\n")).unwrap();
    for (name, value) in [("SLINT_EMBED_RESOURCES", "true"), ("SLINT_STYLE", "the-daws-style"), ("SLINT_SCALE_FACTOR", "3"), ("SLINT_ENABLE_EXPERIMENTAL_FEATURES", "1")] {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::widget_windows::a_host_process", "--ignored", "--nocapture"])
            .env(name, value)
            .env("OSCAIRN_TEST_WIDGETS", &folder)
            .current_dir(&daw)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && said.contains("1 passed"), "{name}={value}:\n{said}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// The child of `the_loader_reads_only_the_widgets_folder_in_another_process`, which runs it.
#[test]
#[ignore = "run by the_loader_reads_only_the_widgets_folder_in_another_process"]
fn a_host_process() {
    let _s = Screen::new();
    let folder = PathBuf::from(std::env::var_os("OSCAIRN_TEST_WIDGETS").expect("the widget's folder"));
    for k in 0..6 {
        let e = widgets::compile_widget(&folder, &format!("refused{k}.slint"), "W").err().unwrap_or_else(|| panic!("refused{k} compiled"));
        assert!(["widget's folder", "Cannot find image", "experimental"].iter().any(|w| e.contains(w)), "refused{k}: {e}");
    }
    widgets::compile_widget(&folder, "own.slint", "W").expect("a widget with an image in its own folder");
    // Its pixels are the window's, whatever scale the process names.
    let scaled = widgets::compile_widget(&folder, "scaled.slint", "W").expect("a widget that reads its scale");
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    window.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: 2. });
    let drawn = scaled.create_with_existing_window(window.window()).unwrap();
    assert_eq!(drawn.get_property("scale").unwrap(), Value::Number(2.), "the window's scale");
}
