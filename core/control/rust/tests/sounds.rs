// SPDX-License-Identifier: AGPL-3.0-or-later
//! sounds.cpp on the Rust Session (RFC 0021 step 1): a part with a split, three plugins, a wire of the player's and two
//! controls of its own, saved as a Sound and loaded into another Performance's part, renders sample for sample as the
//! original does. A wire crossing its edge is listed and not saved; a Performance control on the old part's control moves to
//! the Sound's of the same name, one on the old plugins is flagged; the part keeps its seat and knows where it came from;
//! undo puts the old part back; a new part comes from it; the library lists Sounds apart from Performances.
mod common;
use common::*;
use oscairn_control::files::info;
use oscairn_control::files::library::LibraryQuery;
use oscairn_control::session::{Assignment, AssignmentKind, ChainPlace, InputKind, Lane, LibraryQueryResult, Macro, MacroTarget, NoteZone, Part, PartInput, PartSource, SplitKind, TargetKind};
use oscairn_control::Session;
use std::path::Path;

const SYNTH: &str = "org.kick.test.synth";
const GAIN: u32 = 7;
const BLOCK: usize = 64;

fn parameter(node: u32) -> MacroTarget {
    MacroTarget { node, param: GAIN, ..MacroTarget::default() }
}
/// The Keys part: a copy split, low and high layers in their lanes, joining into an echo, a wire from the low layer straight
/// into the echo, and two controls of its own.
fn keys(s: &mut Rig, fixture: &str, delay: &str) -> Res<u32> {
    let (low, high, echo) = (s.add("Low", fixture, SYNTH)?, s.add("High", fixture, SYNTH)?, s.add("Echo", delay, "")?);
    s.set_parameter(low, GAIN, 0.25)?;
    s.set_parameter(high, GAIN, 0.5)?;
    let part = s.add_part("Keys", PartInput::default(), None)?;
    let split = s.add_split(part, 0, ChainPlace::default(), SplitKind::Copy, 0, 0)?;
    s.insert_into_part(part, 0, low, ChainPlace { split, lane: 0 })?;
    s.insert_into_part(part, 0, high, ChainPlace { split, lane: 1 })?;
    s.insert_into_part(part, 1, echo, ChainPlace::default())?;
    s.set_lane(part, split, 0, &Lane { zones: vec![NoteZone { high_key: 59, ..NoteZone::default() }], level: 0.5, ..Lane::default() })?;
    s.set_lane(part, split, 1, &Lane { zones: vec![NoteZone { low_key: 60, ..NoteZone::default() }], level: 0.8, ..Lane::default() })?;
    s.connect_audio(low, echo)?;
    s.set_part_level(part, 0.7, false)?;
    s.commit()?;
    let tone = s.add_macro("Tone", part)?;
    s.set_macro_targets(tone, &[MacroTarget { start: 0.1, end: 0.9, ..parameter(low) }])?;
    let bright = s.add_macro("Bright", part)?;
    s.set_macro_targets(bright, &[parameter(high)])?;
    Ok(part)
}
/// Both Sessions given the same notes: every sample matches and there is sound.
fn same(x: &mut Rig, y: &mut Rig) -> Res<bool> {
    let (mut equal, mut energy) = (true, 0.0);
    for at in 0..300 {
        for s in [&mut *x, &mut *y] {
            let notes: &[(bool, i32)] = match at {
                1 => &[(true, 72)],
                10 => &[(true, 40), (true, 100)],
                30 => &[(false, 40), (false, 72), (false, 100)],
                _ => &[],
            };
            for &(on, key) in notes {
                s.note(on, key, f64::from(u8::from(on)), 0)?;
            }
        }
        let (a, b) = (block(x, BLOCK)?, block(y, BLOCK)?);
        equal &= a == b;
        energy += a.0.iter().map(|v| v.abs()).sum::<f32>();
    }
    Ok(equal && energy > 0.0)
}
fn part(s: &Rig, at: usize) -> Res<&Part> {
    s.parts().get(at).ok_or_else(|| format!("no part {at}"))
}
fn control(s: &Rig, name: &str) -> Res<Macro> {
    s.macros().iter().find(|m| m.name == name).cloned().ok_or_else(|| format!("no control {name}"))
}
fn from(sound: &str, revision: &str, name: &str) -> PartSource {
    PartSource { sound: sound.into(), revision: revision.into(), name: name.into(), modified: false }
}
fn read(path: &Path) -> Res<String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}
/// The hash written in a Sound's info.
fn hash(path: &Path) -> Res<String> {
    let text = read(path)?;
    let (_, rest) = text.split_once(r#""hash":""#).ok_or("no hash")?;
    Ok(rest.split('"').next().unwrap_or_default().into())
}
/// The library's items of a kind, by a Session with no plugin folders: listing looks for a missing plugin in each, and one
/// beside the fixtures crashes when it is looked at.
fn list(kind: &str) -> Res<LibraryQueryResult> {
    Session::new(48000.0, BLOCK as u32)?.library_query(&LibraryQuery { kind: kind.into(), ..LibraryQuery::default() })
}
fn state_file(folder: &Path) -> Res<std::path::PathBuf> {
    for entry in std::fs::read_dir(folder).map_err(|e| e.to_string())?.flatten() {
        let path = entry.path();
        if path.is_file() {
            return Ok(path);
        }
        if let Ok(found) = state_file(&path) {
            return Ok(found);
        }
    }
    Err(format!("no file under {}", folder.display()))
}
/// A Performance whose one part holds something else, with a control of its own and Performance controls on it: (the
/// Session, the part, its control).
fn seat(fixture: &str) -> Res<(Rig, u32, u32)> {
    let mut t = session(BLOCK)?;
    let old = t.add("Old", fixture, SYNTH)?;
    let seat = t.add_part("Seat", PartInput::default(), None)?;
    t.insert_into_part(seat, 0, old, ChainPlace::default())?;
    t.set_part_level(seat, 0.7, false)?;
    t.commit()?;
    let tone = t.add_macro("Tone", seat)?;
    t.set_macro_targets(tone, &[parameter(old)])?;
    let over = t.add_macro("Super", 0)?;
    t.set_macro_targets(over, &[MacroTarget { kind: TargetKind::Macro, macro_id: tone, ..MacroTarget::default() }])?;
    let other = t.add_macro("Other", 0)?;
    t.set_macro_targets(other, &[parameter(old), MacroTarget { kind: TargetKind::PartLevel, part: seat, start: 0.0, end: 0.0, ..MacroTarget::default() }])?;
    t.assign("knob:1", Assignment { kind: AssignmentKind::Parameter, node: old, param: GAIN, id: 0 }, seat, false)?;
    Ok((t, seat, tone))
}

#[test]
fn a_part_saved_as_a_sound_plays_the_same_elsewhere() -> Res {
    let Some([fixture, delay]) = fixtures(["OSCAIRN_TEST_FIXTURE_V1", "OSCAIRN_TEST_EFFECT"]) else { return Ok(()) };
    let home = Home::new("sounds")?;
    place("", 0);

    // Saved from a Performance where a wire leaves the part for another part's echo, its mod wheel is on the low layer's
    // parameter (RFC 0011), and a control of its own is on its send to a bus, which a Sound has not.
    let mut s = session(BLOCK)?;
    let first = keys(&mut s, &fixture, &delay)?;
    let drums = s.add_part("Drums", PartInput::default(), None)?;
    let echo = s.add("Drums Echo", &delay, "")?;
    s.insert_into_part(drums, 0, echo, ChainPlace::default())?;
    let (low, high) = (node(&s, "Low")?, node(&s, "High")?);
    s.connect_audio(high, echo)?;
    s.commit()?;
    s.assign("wheel:2", Assignment { kind: AssignmentKind::Parameter, node: low, param: GAIN, id: 0 }, first, false)?;
    let room = s.add_part("Room", PartInput { kind: InputKind::Bus, ..PartInput::default() }, None)?;
    s.set_send(first, room, Some(0.5))?;
    s.commit()?;
    let verb = s.add_macro("Verb", first)?;
    s.set_macro_targets(verb, &[MacroTarget { kind: TargetKind::SendLevel, part: first, bus: room, ..MacroTarget::default() }])?;
    let saved = s.save_part_as_sound(first, "Split Keys", false)?;
    assert_eq!(saved.left, ["High to Drums Echo"], "the crossing wire is listed");
    let sound = home.0.join("home/Sounds/Split Keys.osound/sound.json");
    let original = read(&sound)?;
    for absent in ["Drums", "\"seat\"", "\"level\":0.7", "sendLevel"] {
        assert!(!original.contains(absent), "nothing of the other part, nor the part's fader or send: {absent}");
    }
    for kept in ["\"Verb\"", r#""assignments":[{"control":"wheel:2","kind":"parameter""#] {
        assert!(original.contains(kept), "its control and its mod wheel are saved with it: {kept}");
    }

    // Into another Performance's part.
    let (mut t, seat, tone) = seat(&fixture)?;
    let before = part(&t, 0)?.chain.clone();
    let flagged = t.load_sound(seat, &saved.id)?;
    let low = node(&t, "Low")?;
    let wheel = t.assignments().to_vec();
    assert!(matches!(wheel.as_slice(), [w] if w.control == "wheel:2" && w.part == seat && w.target.node == low && w.target.param == GAIN), "the Sound's mod wheel comes in place of the part's old assignment: {wheel:?}");
    assert!(flagged.iter().any(|f| f == "Other: a target on the old plugins was removed"), "a Performance control on the old plugins is flagged: {flagged:?}");
    let (over, new) = (control(&t, "Super")?, control(&t, "Tone")?);
    assert!(matches!(over.targets.as_slice(), [m] if m.macro_id == new.id) && new.id != tone && new.targets.first().is_some_and(|m| m.node == low), "Super drives the Sound's Tone: {over:?}");
    assert!(control(&t, "Other")?.targets.len() == 1 && t.macros().len() == 5, "Other keeps its part level; the old Tone went, the Sound's three came");
    let now = part(&t, 0)?;
    assert!(t.parts().len() == 1 && now.id == seat && now.name == "Split Keys" && now.level == 0.7 && now.splits.len() == 1 && now.chain.len() == 2, "the part keeps its seat and fader, with the Sound's chain: {now:?}");
    let mut reference = session(BLOCK)?;
    keys(&mut reference, &fixture, &delay)?;
    assert!(same(&mut reference, &mut t)?, "the loaded Sound renders as the part it was saved from");

    t.undo()?;
    assert!(part(&t, 0)?.chain == before && part(&t, 0)?.name == "Seat", "undo puts the old part back");
    t.redo()?;
    assert!(part(&t, 0)?.name == "Split Keys" && part(&t, 0)?.splits.len() == 1, "and redo the Sound");

    let added = t.part_from_sound(&saved.id)?;
    assert!(t.parts().len() == 2 && part(&t, 1)?.id == added && part(&t, 1)?.chain.len() == 2, "a new part from the Sound");

    // A list of dependencies its files do not agree with is refused as it loads, not only by the library.
    let empty = r#""dependencies":{"items":[]}"#;
    assert!(original.contains(empty), "the Sound has an empty dependencies.items");
    let forged = original.replace(empty, &format!(r#""dependencies":{{"items":[{{"type":"org.example.model","id":"one","sha256":"{}"}}]}}"#, "0".repeat(64)));
    std::fs::write(&sound, forged).map_err(|e| e.to_string())?;
    let refused = s.load_sound(first, &saved.id);
    assert!(refused.as_ref().is_err_and(|e| e.contains("dependencies.items")), "{refused:?}");
    Ok(())
}

/// Where a part came from, Save, Save As New, and what the library then holds.
#[test]
fn a_part_knows_its_sound_and_revision() -> Res {
    let Some([fixture, delay]) = fixtures(["OSCAIRN_TEST_FIXTURE_V1", "OSCAIRN_TEST_EFFECT"]) else { return Ok(()) };
    let home = Home::new("sound-revisions")?;
    place("", 0);
    let mut s = session(BLOCK)?;
    let first = keys(&mut s, &fixture, &delay)?;
    let saved = s.save_part_as_sound(first, "Split Keys", false)?;
    let file = home.0.join("home/Sounds/Split Keys.osound/sound.json");
    let (mut t, seat, _) = seat(&fixture)?;
    t.load_sound(seat, &saved.id)?;
    assert!(part(&t, 0)?.from == from(&saved.id, &saved.revision, "Split Keys") && !saved.revision.is_empty(), "the Sound and revision it came from: {:?}", part(&t, 0)?.from);
    t.set_part_level(seat, 0.6, false)?;
    t.commit()?;
    assert!(!part(&t, 0)?.from.modified, "its fader is its seat, not its Sound");
    let (low, high) = (node(&t, "Low")?, node(&t, "High")?);
    t.set_parameter(low, GAIN, 0.3)?;
    assert!(part(&t, 0)?.from.modified, "a parameter of its plugins edits it");

    // Save: the same Sound's next revision, which the part comes from now.
    let again = t.save_part_as_sound(seat, "", false)?;
    assert!(again.id == saved.id && again.revision != saved.revision && again.left.is_empty(), "{again:?}");
    assert_eq!(part(&t, 0)?.from, from(&saved.id, &again.revision, "Split Keys"));
    assert_ne!(t.history().0, "Part Split Keys", "saving is not an edit");
    assert!(read(&file)?.contains(&format!(r#""revision":"{}","parent":"{}""#, again.revision, saved.revision)), "its parent is the revision the part came from");

    // The hash is the contents': unchanged by saving them again, changed by an edit or a state file changed on disk.
    let written = hash(&file)?;
    assert!(written.len() == 64 && written == info::content_hash_file(&file)?, "the hash written is the one its files give");
    let resaved = t.save_part_as_sound(seat, "", false)?;
    assert!(resaved.revision != again.revision && hash(&file)? == written, "saved again unchanged: a new revision, the same hash");
    t.set_parameter(high, GAIN, 0.45)?;
    t.save_part_as_sound(seat, "", false)?;
    let edited = hash(&file)?;
    assert!(edited != written && edited == info::content_hash_file(&file)?, "an edit changes the hash");
    let state = state_file(&file.with_file_name("nodes"))?;
    let mut bytes = std::fs::read(&state).map_err(|e| e.to_string())?;
    bytes.push(b' ');
    std::fs::write(&state, bytes).map_err(|e| e.to_string())?;
    assert_ne!(info::content_hash_file(&file)?, edited, "so does a state file changed on disk");
    t.set_parameter(high, GAIN, 0.5)?;
    let latest = t.save_part_as_sound(seat, "", false)?;
    assert_eq!(hash(&file)?, written, "putting it back gives the first hash again");

    // An edit to its chain marks it within its step, so undoing the edit unmarks it.
    let split = part(&t, 0)?.splits.first().ok_or("no split")?.clone();
    let quieter = Lane { level: 0.3, ..split.lanes.first().ok_or("no lane")?.clone() };
    t.set_lane(seat, split.id, 0, &quieter)?;
    t.commit()?;
    assert!(part(&t, 0)?.from.modified, "a lane's level edits it");
    t.undo()?;
    assert!(!part(&t, 0)?.from.modified && t.lane_settings(seat, split.id, 0).is_some_and(|l| l.level == 0.5), "undoing the edit unmarks it");

    let copy = t.save_part_as_sound(seat, "Split Keys 2", true)?;
    assert!(copy.id != saved.id && part(&t, 0)?.from == from(&copy.id, &copy.revision, "Split Keys 2"), "Save As New makes another Sound, which the part comes from");
    t.load_sound(seat, &copy.id)?;
    assert_eq!(part(&t, 0)?.from, from(&copy.id, &copy.revision, "Split Keys 2"), "loading the revision it came from is no edit");

    // The first Session's part came from the first revision; the library has a newer one.
    assert_eq!(part(&s, 0)?.from, from(&saved.id, &saved.revision, "Split Keys"));
    s.library_rescan()?; // two Sessions here, so two libraries in memory; a device has one
    let listed = list("sound")?;
    let item = listed.items.iter().find(|i| i.item.id == saved.id).ok_or("the Sound is not listed")?;
    assert!(item.item.revision == latest.revision && item.item.hash == info::managed_content_hash_file(&file)?, "the library has the newer revision, with its managed hash");
    s.load_sound(first, &saved.id)?;
    assert_eq!(part(&s, 0)?.from.revision, latest.revision, "Update from library loads it");

    // Kept with the Performance, in the library or exported.
    let kept = t.save_performance_to_library("With Sources", false)?;
    let source = part(&t, 0)?.from.clone();
    let mut u = session(BLOCK)?;
    u.load_performance_from_library(&kept, false)?;
    assert_eq!(part(&u, 0)?.from, source, "saved with a library Performance");
    t.save_performance(&home.path("exported.oscairn"))?;
    let mut v = session(BLOCK)?;
    v.load_performance(&home.path("exported.oscairn"), false)?;
    assert!(part(&v, 0)?.from == source && part(&v, 0)?.splits.len() == 1, "and with an exported one");

    // Its Sound deleted, the Performance opens and plays as it was, its part a copy; Save makes a new Sound.
    std::fs::remove_dir_all(home.0.join("home/Sounds/Split Keys 2.osound")).map_err(|e| e.to_string())?;
    u.library_rescan()?;
    let mut w = session(BLOCK)?;
    w.load_performance_from_library(&kept, false)?;
    assert!(part(&w, 0)?.from.sound == copy.id && part(&w, 0)?.splits.len() == 1, "a Performance whose Sound is gone opens");
    assert!(same(&mut u, &mut w)?, "and sounds the same");
    let id = part(&w, 0)?.id;
    let new = w.save_part_as_sound(id, "", false)?;
    assert!(new.id != copy.id && part(&w, 0)?.from.sound == new.id, "Save with its Sound gone makes a new one");

    // The library tells Sounds from Performances.
    s.save_performance_to_library("Gig", false)?;
    let (sounds, performances) = (list("sound")?, list("performance")?);
    assert!(sounds.total == 2 && sounds.items.iter().all(|i| i.item.kind == "sound"), "two Sounds: {}", sounds.total);
    let mut names: Vec<&str> = performances.items.iter().map(|i| i.item.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["Gig", "With Sources"], "and two Performances, apart");
    let gig = performances.items.first().ok_or("no Performance")?.item.id.clone();
    assert!(t.load_sound(seat, &gig).is_err(), "a Performance is not loaded as a Sound");
    Ok(())
}
