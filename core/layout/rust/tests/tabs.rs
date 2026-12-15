// SPDX-License-Identifier: AGPL-3.0-or-later
//! Nested pages and the `tabs` block (format version 2, RFC 0051 step 3, #623): the check refuses what
//! core/control/tests/layout_check.cpp has layout.cpp refuse, in the same words, and `read` gives the UI the pages,
//! their tabs, the groups of a third level and each level's placement.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use oscairn_layout::{check, read, Param};

fn params() -> Vec<Param> {
    (1..=3).map(|id| Param { id, name: format!("P{id}"), module: format!("M{id}"), ..Param::default() }).collect()
}

fn leaf(id: &str, param: u32) -> String {
    format!(r#"{{"id":"{id}","title":"{id}","elements":[{{"element":"knob","parameter":{{"id":{param}}}}}]}}"#)
}

/// A file of `version` with the tabs block `tabs` ("" none) and the pages `pages`.
fn file(version: u32, tabs: &str, pages: &str) -> String {
    let tabs = if tabs.is_empty() { String::new() } else { format!(r#""tabs":{tabs},"#) };
    format!(r#"{{"format":"oscairn.layout","version":{version},"screen":{{"mode":"full","min":{{"width":1,"height":1}}}},{tabs}"pages":{pages}}}"#)
}

fn three() -> String {
    format!(r#"[{},{{"id":"b","title":"B","pages":[{},{{"id":"c","title":"C","pages":[{},{}]}}]}}]"#, leaf("a", 1), leaf("b1", 2), leaf("x", 3), leaf("y", 1))
}

fn refused(text: &str) -> String {
    check(text.as_bytes(), "t.json", &params()).unwrap_err()
}

#[test]
fn the_check_refuses_each_rule_in_the_cpps_words() {
    let ok = |text: &str| check(text.as_bytes(), "t.json", &params());
    assert_eq!(ok(&file(2, r#"{"levels":[{"placement":"left"},{"placement":"bottom"},{"placement":"host"}]}"#, &three())), Ok(()));
    assert_eq!(ok(&file(2, r#"{"levels":[{}]}"#, &three())), Ok(()), "a level without a placement is the host's");
    assert_eq!(ok(&file(2, "{}", &format!("[{}]", leaf("a", 1)))), Ok(()), "an empty tabs block");
    assert_eq!(ok(&file(1, "", &format!("[{}]", leaf("a", 1)))), Ok(()), "a version 1 file of elements");
    let many = format!("[{}]", vec![leaf("p", 1); 17].join(","));
    for (text, why) in [
        (file(2, r#"{"levels":[{"placement":"middle"}]}"#, &three()), r#"t.json/tabs/levels/0/placement is not top, bottom, left, right or host: "middle""#),
        (file(2, r#"{"levels":[{"placement":"top"},{"placement":"top"}]}"#, &format!("[{}]", leaf("a", 1))), "t.json/tabs/levels has 2 levels; the pages have 1"),
        (file(2, r#"{"levels":[{},{},{},{}]}"#, &three()), "t.json/tabs/levels has more than three levels"),
        (file(2, r#"{"levels":[{"look":"round"}]}"#, &three()), "t.json/tabs/levels/0/look is a field the format does not define"),
        (file(2, r#"{"style":"x"}"#, &three()), "t.json/tabs/style is a field the format does not define"),
        (file(2, "5", &three()), "t.json/tabs is not an object"),
        (file(2, "null", &three()), "t.json/tabs is not an object"),
        (file(2, r#"{"levels":5}"#, &three()), "t.json/tabs/levels is not an array"),
        (file(2, r#"{"levels":[3]}"#, &three()), "t.json/tabs/levels/0 is not an object"),
        (file(2, r#"{"levels":[{"placement":5}]}"#, &three()), r#"t.json/tabs/levels/0 "placement" is not a string"#),
        (file(2, "", &format!(r#"[{{"id":"a","elements":[],"pages":[{}]}}]"#, leaf("b", 1))), r#"t.json/pages/0 has both "elements" and "pages""#),
        (file(2, "", &format!(r#"[{{"id":"a","pages":[{{"id":"b","pages":[{{"id":"c","pages":[{}]}}]}}]}}]"#, leaf("d", 1))), "t.json/pages/0/pages/0/pages/0/pages is a fourth level of pages (three at most)"),
        (file(2, "", &format!(r#"[{{"id":"a","pages":{many}}}]"#)), "t.json/pages/0/pages has more than 16 pages"),
        (file(2, "", &many), "t.json/pages has more than 16 pages"),
        (file(2, "", r#"[{"id":"a","pages":[]}]"#), "t.json/pages/0/pages needs at least one page"),
        (file(2, "", r#"[{"id":"a","pages":[{"id":"b","elements":[{"element":"knob","parameter":{"id":9}}]}]}]"#), "t.json/pages/0/pages/0/elements/0/parameter resolves to no parameter with id 9"),
        (file(1, "{}", &format!("[{}]", leaf("a", 1))), "t.json/tabs needs format version 2"),
        (file(1, "", &format!(r#"[{{"id":"a","pages":[{}]}}]"#, leaf("b", 1))), "t.json/pages/0/pages needs format version 2"),
        (file(3, "", &format!("[{}]", leaf("a", 1))), "t.json is not oscairn.layout version 1 or 2"),
    ] {
        assert_eq!(refused(&text), why, "{text}");
    }
}

#[test]
fn read_gives_the_nested_pages_their_tabs_groups_and_placements() {
    let text = file(2, r#"{"levels":[{"placement":"left"},{"placement":"bottom"},{}]}"#, &three());
    let l = read(text.as_bytes(), "t.json", &params()).unwrap();
    assert_eq!(l.places, [1, 2, -1]);
    assert_eq!(l.pages.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["a", "B"]);
    assert!(l.pages[0].tabs.is_empty() && l.pages[0].groups.is_empty(), "a page of elements has no tabs");
    assert_eq!(l.pages[1].tabs, ["b1", "x", "y"]);
    assert_eq!(l.pages[1].groups, vec![("b1".to_string(), 0..1), ("C".to_string(), 1..3)]);
    assert_eq!(l.pages[1].items.iter().map(|i| (i.param, i.tab)).collect::<Vec<_>>(), [(1, Some(0)), (2, Some(1)), (0, Some(2))]);
    // Second-level entries of one page each keep their own names (the groups stay; the third level of one has no row).
    let ones = file(2, "", &format!(r#"[{{"id":"a","pages":[{{"id":"g1","title":"Group One","pages":[{}]}},{{"id":"g2","title":"Group Two","pages":[{}]}}]}}]"#, leaf("Only1", 1), leaf("Only2", 2)));
    let l = read(ones.as_bytes(), "t.json", &params()).unwrap();
    assert_eq!(l.pages[0].groups, vec![("Group One".to_string(), 0..1), ("Group Two".to_string(), 1..2)]);
    // Two levels: the tabs are the second, no groups; a file without the block leaves every level to the host.
    let two = file(2, r#"{"levels":[{"placement":"right"},{"placement":"top"}]}"#, &format!(r#"[{{"id":"a","title":"A","pages":[{},{}]}}]"#, leaf("X", 1), leaf("Y", 2)));
    let l = read(two.as_bytes(), "t.json", &params()).unwrap();
    assert_eq!((l.places, l.pages[0].tabs.len(), l.pages[0].groups.len()), ([3, 0, -1], 2, 0));
    let plain = read(file(1, "", &format!("[{}]", leaf("a", 1))).as_bytes(), "t.json", &params()).unwrap();
    assert_eq!(plain.places, [-1; 3]);
}
