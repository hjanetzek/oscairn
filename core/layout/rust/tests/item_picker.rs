// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC 0052's item-picker layout element, shared with the C++ layout check.

use oscairn_layout::{check, check_with_pickers, Param};
use std::collections::HashSet;

fn params() -> Vec<Param> {
    let continuous = Param { id: 1, module: "Master".into(), ..Param::default() };
    let mode = Param { id: 300, module: "Mode".into(), stepped: true, ..Param::default() };
    vec![continuous, mode]
}

fn layout(elements: &str) -> String {
    let head = r#"{"format":"oscairn.layout","version":1,"screen":{"mode":"full","min":{"width":1,"height":1}},"pages":[{"id":"p","elements":["#;
    let tail = r#"]}]}"#;
    format!("{head}{elements}{tail}")
}

fn picker(fields: &str) -> String {
    let mut out = String::from(r#"{"element":"item-picker","#);
    out.push_str(fields);
    out.push('}');
    out
}

#[test]
fn item_picker_validation_matches_rfc() {
    let ps = params();
    let one = picker(r#""id":"reverb","type":"org.oscairn.effects.reverb-model","label":"Model","none":"None","maxVersion":1"#);
    let two = picker(r#""id":"reverb-2","type":"org.oscairn.effects.reverb-model","maxVersion":4294967295,"filter":{"field":"mode","param":300}"#);
    assert_eq!(check(layout(&format!("{one},{two}")).as_bytes(), "pickers.json", &ps), Ok(()));

    let cases = vec![
        (picker(r#""type":"org.example.model""#), "needs a \"id\""),
        (picker(r#""id":"","type":"org.example.model""#), "1 to 32 bytes"),
        (picker(r#""id":"Reverb","type":"org.example.model""#), "1 to 32 bytes"),
        (picker(r#""id":"reverb""#), "needs a \"type\""),
        (picker(r#""id":"reverb","type":"oscairn.performance""#), "item type's ID"),
        (picker(r#""id":"reverb","type":"org..model""#), "item type's ID"),
        (picker(r#""id":"reverb","type":"org.example.model","none":"""#), "1 to 32 bytes"),
        (picker(r#""id":"reverb","type":"org.example.model","maxVersion":-1"#), "0 to 4294967295"),
        (picker(r#""id":"reverb","type":"org.example.model","maxVersion":1.5"#), "whole number"),
        (picker(r#""id":"reverb","type":"org.example.model","maxVersion":4294967296"#), "0 to 4294967295"),
        (picker(r#""id":"reverb","type":"org.example.model","filter":{"field":"Mode","param":300}"#), "1 to 32 bytes"),
        (picker(r#""id":"reverb","type":"org.example.model","filter":{"field":"mode","param":1}"#), "not stepped"),
        (picker(r#""id":"reverb","type":"org.example.model","filter":{"field":"mode","param":999}"#), "resolves to no parameter"),
        (picker(r#""id":"reverb","type":"org.example.model","filter":{"field":"mode","param":0}"#), "resolves to no parameter with id 0"),
        (picker(r#""id":"reverb","type":"org.example.model","filter":{"field":"mode","param":4294967296}"#), "is not a parameter id"),
        (picker(r#""id":"reverb","type":"org.example.model","parameter":{"id":1}"#), "field the format does not define"),
        (picker(r#""id":"reverb","type":"org.example.model","fallback":{"element":"label"}"#), "field the format does not define"),
    ];
    for (element, why) in cases {
        let text = layout(&element);
        let error = check(text.as_bytes(), "bad-picker.json", &ps).err().unwrap_or_default();
        assert!(!error.is_empty() && error.contains(why), "{why}: {error}");
    }
    let duplicate = layout(&format!("{one},{one}"));
    assert!(check(duplicate.as_bytes(), "duplicate.json", &ps).is_err());
}

#[test]
fn item_picker_ids_are_shared_transactionally() {
    let ps = params();
    let one = picker(r#""id":"reverb","type":"org.example.model""#);
    let text = layout(&one);
    let mut ids = HashSet::new();
    assert_eq!(check_with_pickers(text.as_bytes(), "one.json", &ps, &mut ids), Ok(()));
    assert!(check_with_pickers(text.as_bytes(), "two.json", &ps, &mut ids).is_err());

    let bad = layout(&picker(r#""id":"bad","type":"oscairn.performance""#));
    let mut untouched = HashSet::new();
    assert!(check_with_pickers(bad.as_bytes(), "bad.json", &ps, &mut untouched).is_err());
    assert!(untouched.is_empty());
}

/// The reader draws each picker as a host-own focus stop after the selections, with what the host's picker needs.
#[test]
fn read_numbers_pickers_after_the_selections() {
    use oscairn_layout::{read, Picker};
    let ps = params();
    let sel = r#"{"element":"selection","id":"bank","count":2}"#;
    let one = picker(r#""id":"reverb","type":"org.oscairn.effects.reverb-model","label":"Model","maxVersion":3,"filter":{"field":"mode","param":300}"#);
    let two = picker(r#""id":"wave","type":"org.example.wave","none":"None""#);
    let knob = r#"{"element":"knob","parameter":{"id":1}}"#;
    let text = layout(&format!("{one},{sel},{knob},{two}")).replace(r#""version":1"#, r#""version":2"#);
    let l = read(text.as_bytes(), "pickers.json", &ps);
    assert!(l.is_ok(), "{l:?}");
    let Ok(l) = l else { return };
    let drawn: Vec<(usize, &str)> = l.pages.iter().flat_map(|p| &p.items).map(|i| (i.param, i.widget)).collect();
    // Two plugin parameters, one selection (index 2), then the pickers (3 and 4).
    assert_eq!(drawn, [(3, "picker"), (2, "buttons"), (0, "knob"), (4, "picker")]);
    assert_eq!(
        l.pickers,
        [
            Picker { id: "reverb".into(), item_type: "org.oscairn.effects.reverb-model".into(), label: "Model".into(), none: "Oscairn".into(), max_version: 3, filter: Some(("mode".into(), 300)) },
            Picker { id: "wave".into(), item_type: "org.example.wave".into(), label: "wave".into(), none: "None".into(), max_version: 0, filter: None },
        ]
    );
}
