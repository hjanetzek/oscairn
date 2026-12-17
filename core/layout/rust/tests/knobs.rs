// SPDX-License-Identifier: AGPL-3.0-or-later
//! A widget's `knobs` mapping (#736): per entry of its shared selection, the bound parameters the screen knobs play.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use oscairn_layout::{check, read, Param};

fn params(n: u32) -> Vec<Param> {
    (1..=n).map(|id| Param { id, name: format!("P{id}"), module: format!("M{id}"), ..Param::default() }).collect()
}

fn file(version: u32, elements: &str) -> String {
    format!(
        r#"{{"format":"oscairn.layout","version":{version},"screen":{{"mode":"full","min":{{"width":1,"height":1}}}},"pages":[{{"id":"p","elements":[{elements}]}}]}}"#
    )
}

fn selection(count: i64) -> String {
    format!(r#"{{"element":"selection","id":"op","count":{count}}}"#)
}

fn widget(extra: &str) -> String {
    format!(
        r#"{{"element":"widget","source":"widgets/w.slint","component":"W","api":1,"place":{{"x":0,"y":0,"w":1,"h":1}},"fallback":{{"element":"knob","parameter":{{"id":1}}}}{extra}}}"#
    )
}

fn refused(text: &str, ps: &[Param]) -> String {
    check(text.as_bytes(), "k.json", ps).unwrap_err()
}

#[test]
fn knobs_resolve_each_entry_to_its_bound_parameters() {
    let ps = params(4);
    let text = file(
        2,
        &format!(
            r#"{},{}"#,
            selection(2),
            widget(r#","selection":"op","parameters":[{"id":4},{"id":2},{"id":3},{"id":1}],"knobs":[[2,1],[3,0]]"#)
        ),
    );
    assert_eq!(check(text.as_bytes(), "k.json", &ps), Ok(()));
    let l = read(text.as_bytes(), "k.json", &ps).unwrap();
    assert_eq!(l.pages[0].widgets[0].params, vec![3, 1, 2, 0]);
    assert_eq!(l.pages[0].widgets[0].knobs, vec![vec![2, 1], vec![0, 3]]);
}

#[test]
fn knobs_accept_one_entry_empty_entries_and_the_maximum() {
    let ps = params(2);
    let one = file(2, &format!(r#"{},{}"#, selection(1), widget(r#","selection":"op","parameters":[{"id":2},{"id":1}],"knobs":[[1,0]]"#)));
    assert_eq!(check(one.as_bytes(), "k.json", &ps), Ok(()));
    assert_eq!(read(one.as_bytes(), "k.json", &ps).unwrap().pages[0].widgets[0].knobs, vec![vec![0, 1]]);
    let empty = file(2, &format!(r#"{},{}"#, selection(1), widget(r#","selection":"op","parameters":[{"id":1}],"knobs":[[]]"#)));
    assert_eq!(check(empty.as_bytes(), "k.json", &ps), Ok(()));
    assert_eq!(read(empty.as_bytes(), "k.json", &ps).unwrap().pages[0].widgets[0].knobs, vec![Vec::<usize>::new()]);

    let big = params(128);
    let bound: Vec<String> = (1..=128).map(|id| format!(r#"{{"id":{id}}}"#)).collect();
    let entries: Vec<String> = (0..64).map(|_| "[127,0]".to_owned()).collect();
    let text = file(
        2,
        &format!(
            r#"{},{}"#,
            selection(64),
            widget(&format!(r#","selection":"op","parameters":[{}],"knobs":[{}]"#, bound.join(","), entries.join(",")))
        ),
    );
    assert_eq!(check(text.as_bytes(), "k.json", &big), Ok(()));
}

#[test]
fn knobs_follow_a_table_selection_too() {
    let ps = params(2);
    let text = file(
        2,
        &format!(
            r#"{{"element":"table","id":"t","rows":2,"columns":[]}},{}"#,
            widget(r#","selection":"t","parameters":[{"id":1},{"id":2}],"knobs":[[1],[0]]"#)
        ),
    );
    assert_eq!(check(text.as_bytes(), "k.json", &ps), Ok(()));
    assert_eq!(read(text.as_bytes(), "k.json", &ps).unwrap().pages[0].widgets[0].knobs, vec![vec![1], vec![0]]);
}

#[test]
fn knobs_refuse_each_malformed_or_out_of_range_case() {
    let ps = params(4);
    let base = widget(r#","parameters":[{"id":1},{"id":2}]"#);
    let with_selection = |knobs: &str| file(2, &format!(r#"{},{}"#, selection(2), widget(&format!(r#","selection":"op","parameters":[{{"id":1}},{{"id":2}}],"knobs":{knobs}"#))));
    for (text, want) in [
        (file(2, &format!(r#"{},{}"#, selection(2), widget(r#","parameters":[{"id":1}],"knobs":[[0],[0]]"#))), "k.json/pages/0/elements/1/knobs needs a \"selection\""),
        (file(2, &format!(r#"{},{}"#, selection(2), widget(r#","selection":"op","parameters":[{"id":1}],"knobs":5"#))), "k.json/pages/0/elements/1/knobs is not an array of knob parameters"),
        (with_selection("[[0]]"), "k.json/pages/0/elements/1/knobs has 1 entries; selection \"op\" has 2"),
        (file(2, &format!(r#"{},{}"#, selection(1), widget(r#","selection":"op","parameters":[{"id":1}],"knobs":[[0],[0]]"#))), "k.json/pages/0/elements/1/knobs has 2 entries; selection \"op\" has 1"),
        (with_selection("[[0],0]"), "k.json/pages/0/elements/1/knobs/1 is not an array of parameter indices"),
        (with_selection("[[0],null]"), "k.json/pages/0/elements/1/knobs/1 is not an array of parameter indices"),
        (with_selection("[[0],[\"0\"]]"), "k.json/pages/0/elements/1/knobs/1/0 is not a whole number"),
        (with_selection("[[0],[null]]"), "k.json/pages/0/elements/1/knobs/1/0 is not a whole number"),
        (with_selection("[[0],[true]]"), "k.json/pages/0/elements/1/knobs/1/0 is not a whole number"),
        (with_selection("[[0],[[]]]"), "k.json/pages/0/elements/1/knobs/1/0 is not a whole number"),
        (with_selection("[[0],[{}]]"), "k.json/pages/0/elements/1/knobs/1/0 is not a whole number"),
        (with_selection("[[0],[1.5]]"), "k.json/pages/0/elements/1/knobs/1/0 is not a whole number"),
        (with_selection("[[0],[1e999]]"), "k.json/pages/0/elements/1/knobs/1/0 is not a whole number"),
        (with_selection("[[0],[2]]"), "k.json/pages/0/elements/1/knobs/1/0 is not a bound parameter index (0 to 1)"),
        (with_selection("[[0],[-1]]"), "k.json/pages/0/elements/1/knobs/1/0 is not a bound parameter index (0 to 1)"),
        (with_selection("[[0],[9223372036854775808]]"), "k.json/pages/0/elements/1/knobs/1/0 is not a bound parameter index (0 to 1)"),
        (file(2, &format!(r#"{},{}"#, selection(1), widget(r#","selection":"op","knobs":[[0]]"#))), "k.json/pages/0/elements/1/knobs/0/0 is not a bound parameter index (the widget binds none)"),
        (file(2, &format!(r#"{},{}"#, selection(1), widget(&format!(r#","selection":"op","parameters":[{{"id":1}}],"knobs":[[{}]]"#, vec!["0"; 129].join(","))))), "k.json/pages/0/elements/1/knobs/0 names more than 128 parameters"),
        (file(2, &format!(r#"{},{}"#, selection(64), widget(&format!(r#","selection":"op","parameters":[{{"id":1}}],"knobs":[{}]"#, vec!["[0]"; 65].join(","))))), "k.json/pages/0/elements/1/knobs has more than 64 entries"),
        (file(2, &format!(r#"{{"element":"table","id":"t","rows":2,"columns":[]}},{}"#, widget(r#","selection":"t","parameters":[{"id":1}],"knobs":[[0]]"#))), "k.json/pages/0/elements/1/knobs has 1 entries; selection \"t\" has 2"),
        (r#"{"format":"oscairn.layout","version":2,"screen":{"mode":"full","min":{"width":1,"height":1}},"pages":[{"id":"p","elements":[{"element":"knob","parameter":{"id":1},"knobs":[]}]}]}"#.to_owned(), "k.json/pages/0/elements/0/knobs is a field the format does not define for a knob"),
    ] {
        assert_eq!(refused(&text, &ps), want, "{text}");
        assert!(read(text.as_bytes(), "k.json", &ps).is_err(), "{text}");
    }
    // A widget with no parameters cannot name any index, even one in range of the schema's 128.
    let none = file(2, &format!(r#"{},{}"#, selection(1), widget(r#","selection":"op","knobs":[[0]]"#)));
    assert_eq!(refused(&none, &ps), "k.json/pages/0/elements/1/knobs/0/0 is not a bound parameter index (the widget binds none)");
    // The base widget without knobs still passes.
    assert_eq!(check(file(2, &format!(r#"{},{}"#, selection(2), base)).as_bytes(), "k.json", &ps), Ok(()));
}
