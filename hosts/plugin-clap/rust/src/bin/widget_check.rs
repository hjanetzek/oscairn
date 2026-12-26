// SPDX-License-Identifier: AGPL-3.0-or-later
//! The DAW plugin's widget checker (RFC 0051, #627), which ships beside the plugin's binary: the editor's install check
//! runs it in a child process, as the desktop app runs its own `oscairn-ui --check-widgets`. In a DAW that program would
//! be the DAW.
//!   oscairn-widget-check --check-widgets LAYOUT

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.as_slice() {
        [_, flag, layout] if flag == "--check-widgets" => std::process::exit(oscairn_ui::check_widgets(std::path::Path::new(layout))),
        _ => {
            eprintln!("usage: oscairn-widget-check --check-widgets LAYOUT");
            std::process::exit(2)
        }
    }
}
