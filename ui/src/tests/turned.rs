// SPDX-License-Identifier: AGPL-3.0-or-later
//! A device draws a theme as the desktop does (#26): the FANTOM-07's panel is mounted turned, so its renderer draws every
//! screen a quarter round, where a rounding tie falls to the other side and an edge lands a pixel off. At the profile's
//! own scale no edge does: only the anti-aliased pixels of round corners differ, a little (the renderer shades a curve
//! along its rows). At 1.55, which that scale is near and is often called, edges move: 10 logical px are 15.5.

use super::bar::play_on_the_shell;
use super::*;

/// The most one channel differs between the two drawings, and the longest run of differing pixels along a row or column:
/// a corner's is short, a moved edge's as long as the edge.
fn differs(s: &mut Screen) -> (u8, usize) {
    let turned = s.turned();
    let (mut most, mut run, mut columns) = (0, 0, vec![0usize; s.w]);
    for y in 0..s.h {
        let mut row = 0;
        for (x, column) in columns.iter_mut().enumerate() {
            let (a, b) = (turned[y * s.w + x], s.pixels[y * s.w + x]);
            let d = a.r.abs_diff(b.r).max(a.g.abs_diff(b.g)).max(a.b.abs_diff(b.b));
            most = most.max(d);
            (row, *column) = if d > 0 { (row + 1, *column + 1) } else { (0, 0) };
            run = run.max(row).max(*column);
        }
    }
    (most, run)
}

#[test]
fn the_fantoms_turned_panel_draws_every_edge_where_the_desktop_does() {
    let scale = crate::profile::Profile::load(Some("fantom-07")).unwrap().scale as f32;
    assert!((1.54..1.56).contains(&scale), "{scale}");
    for theme in all_themes() {
        fit_to_window();
        let mut f = play_on_the_shell("turned", json!({"id": "p1", "name": "Grand Piano", "unsaved": false}), play_graph());
        let s = &mut f.screen;
        s.resize(1280, 720);
        s.set_scale(scale);
        theme::apply(&s.ui, &theme);
        for screen in ["Play", "Home"] {
            if screen == "Home" {
                s.ui.invoke_key(slint::SharedString::from(slint::platform::Key::Escape));
                s.ui.invoke_key(slint::SharedString::from(slint::platform::Key::RightArrow)); // the cursor's border too
            }
            assert_eq!(s.ui.get_screen(), if screen == "Home" { 0 } else { 3 });
            s.frame();
            s.frame();
            let (most, run) = differs(s);
            assert!(most < 64 && run < 24, "{screen} in {}: {most} of 255, {run} pixels in a row", theme.data.id);
        }
    }
}
