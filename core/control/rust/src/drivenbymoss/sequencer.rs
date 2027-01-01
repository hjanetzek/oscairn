// SPDX-License-Identifier: AGPL-3.0-or-later
//! The step sequencer as DrivenByMoss sees it (RFC drivenbymoss (draft), "The model", step 4): a part's sequencer
//! track's patterns as the clip launcher's slots (A and B), and the pattern shown as the cursor clip, a step grid of
//! quarter-beat steps. A grid edit sets the sequencer's parameters as edits: undoable, saved with the Performance.
//!
//! The parameter ids are the step sequencer's (plugins/step-sequencer/rust/src/params.rs, plugins/README.md "Step
//! Sequencer"), which the plugin documents as never changing meaning.

use drivenbymoss::protocol::{Cmd, SlotAction, ValueOp};

use super::report::{Clip, Slot};
use crate::session::{Session, WireKind};

/// The step sequencer's plugin id.
pub const PLUGIN_ID: &str = "org.oscairn.step-sequencer";
pub const TRACKS: u32 = 2;
pub const PATTERNS: u32 = 2;
pub const STEPS: u32 = 16;
const REQUESTED_PATTERN: u32 = 1;
const ACTIVE_PATTERN: u32 = 2;

const fn channel(track: u32) -> u32 {
    10 + track * 10
}
const fn playhead(track: u32) -> u32 {
    12 + track * 10
}
const fn length(pattern: u32, track: u32) -> u32 {
    pattern * 10000 + track * 1000 + 50
}
const fn step_on(pattern: u32, track: u32, step: u32) -> u32 {
    pattern * 10000 + track * 1000 + 100 + step
}
const fn step_note(pattern: u32, track: u32, step: u32) -> u32 {
    pattern * 10000 + track * 1000 + 200 + step
}

/// One sequencer track: its node, and the track in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Track {
    pub node: u32,
    pub track: u32,
}

fn value(session: &Session, node: u32, param: u32) -> f64 {
    session.parameter(node, param).unwrap_or(0.0)
}

/// The sequencer track that plays the part at `position`: a step sequencer in the part itself (its first track), else
/// one whose notes reach the part's plugins by a wire, the first of its tracks whose channel the wire's zones pass.
pub fn track_of(session: &Session, position: usize) -> Option<Track> {
    let part = session.parts().get(position)?;
    let is_sequencer = |node: u32| session.node_plugin_id(node).is_some_and(|id| id == PLUGIN_ID);
    let mut nodes: Vec<u32> = part.chain.clone();
    for split in &part.splits {
        for lane in &split.lanes {
            nodes.extend(lane.chain.iter().copied());
        }
    }
    if let Some(&node) = nodes.iter().find(|&&n| is_sequencer(n)) {
        return Some(Track { node, track: 0 });
    }
    for w in session.wires() {
        if w.kind != WireKind::Notes || !w.connected || !nodes.contains(&w.to) || !is_sequencer(w.from) {
            continue;
        }
        for track in 0..TRACKS {
            let ch = value(session, w.from, channel(track)).clamp(0.0, 15.0) as u16;
            if w.zones.is_empty() || w.zones.iter().any(|z| z.channels & (1 << ch) != 0) {
                return Some(Track { node: w.from, track });
            }
        }
    }
    None
}

/// The pattern the cursor clip shows: the one the controller chose (a launch or select), else the one playing.
pub fn shown(session: &Session, t: Track, chosen: Option<u32>) -> u32 {
    chosen.filter(|p| *p < PATTERNS).unwrap_or_else(|| (value(session, t.node, ACTIVE_PATTERN).clamp(0.0, f64::from(PATTERNS - 1))) as u32)
}

fn on(session: &Session, t: Track, pattern: u32, step: u32) -> bool {
    value(session, t.node, step_on(pattern, t.track, step)) >= 0.5
}

fn note(session: &Session, t: Track, pattern: u32, step: u32) -> u8 {
    value(session, t.node, step_note(pattern, t.track, step)).clamp(0.0, 127.0) as u8
}

/// The track's patterns as launcher slots. `selected`: whether the part is the selected one, whose shown pattern is
/// the selected slot.
pub fn slots(session: &Session, t: Track, playing: bool, selected: bool, chosen: Option<u32>) -> Vec<Slot> {
    let active = value(session, t.node, ACTIVE_PATTERN) as i64;
    let requested = value(session, t.node, REQUESTED_PATTERN) as i64;
    let shown = shown(session, t, chosen);
    (0..PATTERNS)
        .map(|p| Slot {
            name: if p == 0 { "A" } else { "B" },
            has_content: (0..STEPS).any(|x| on(session, t, p, x)),
            selected: selected && p == shown,
            playing: playing && active == i64::from(p),
            queued: playing && requested == i64::from(p) && active != i64::from(p),
        })
        .collect()
}

/// The shown pattern as the cursor clip.
pub fn clip(session: &Session, t: Track, playing: bool, chosen: Option<u32>) -> Clip {
    let pattern = shown(session, t, chosen);
    let length = value(session, t.node, length(pattern, t.track)).clamp(1.0, f64::from(STEPS)) as u32;
    let active = value(session, t.node, ACTIVE_PATTERN) as i64;
    let playing_step = if playing && active == i64::from(pattern) { value(session, t.node, playhead(t.track)) as i32 } else { -1 };
    let steps = (0..STEPS).filter(|&x| on(session, t, pattern, x)).map(|x| (x, note(session, t, pattern, x))).collect();
    Clip { length, playing_step, steps }
}

/// A grid command on the shown pattern, carried out on the sequencer's parameters, its steps counted from the grid's
/// `offset` (the page the controller shows); None: not a grid command, or one the sequencer cannot take (muted,
/// duration, velocity and the other step attributes; steps other than a quarter beat; steps past its 16). A step
/// holds one note: setting another note on it replaces the first. Paging and scrolling are the host's (the offset).
pub fn grid_command(session: &mut Session, t: Track, chosen: Option<u32>, offset: u32, cmd: &Cmd<'_>) -> Option<()> {
    let pattern = shown(session, t, chosen);
    let set = |session: &mut Session, step: u32, to_on: bool, to_note: Option<u8>| {
        if let Some(n) = to_note {
            if note(session, t, pattern, step) != n {
                let _ = session.set_parameter(t.node, step_note(pattern, t.track, step), f64::from(n));
            }
        }
        if on(session, t, pattern, step) != to_on {
            let _ = session.set_parameter(t.node, step_on(pattern, t.track, step), if to_on { 1.0 } else { 0.0 });
        }
    };
    let here = |session: &Session, step: u32, row: u8| on(session, t, pattern, step) && note(session, t, pattern, step) == row;
    let cell = |step: i32, row: i32| -> Option<(u32, u8)> {
        let step = u32::try_from(step).ok().map(|s| s + offset).filter(|s| *s < STEPS)?;
        let row = u8::try_from(row).ok().filter(|r| *r <= 127)?;
        Some((step, row))
    };
    match cmd {
        Cmd::GridStepSize { value, .. } => ((value - 0.25).abs() < 1e-9).then_some(()),
        Cmd::GridClearAll { .. } => {
            for x in 0..STEPS {
                set(session, x, false, None);
            }
            Some(())
        }
        Cmd::GridClearRow { row, .. } => {
            for x in 0..STEPS {
                if i32::from(note(session, t, pattern, x)) == *row && on(session, t, pattern, x) {
                    set(session, x, false, None);
                }
            }
            Some(())
        }
        Cmd::GridClearColumn { column, .. } => {
            if let Some(x) = u32::try_from(*column).ok().map(|x| x + offset).filter(|x| *x < STEPS) {
                set(session, x, false, None);
            }
            Some(())
        }
        Cmd::GridStepToggle { note: row, step, .. } => {
            let (x, r) = cell(*step, row.0)?;
            let to = !here(session, x, r);
            set(session, x, to, Some(r));
            Some(())
        }
        Cmd::GridStepSet { note: row, step, .. } | Cmd::GridStepSetFrom { note: row, step, .. } | Cmd::GridStepUpdate { note: row, step, .. } => {
            let (x, r) = cell(*step, row.0)?;
            set(session, x, true, Some(r));
            Some(())
        }
        Cmd::GridStepClear { note: row, step, .. } => {
            let (x, r) = cell(*step, row.0)?;
            if here(session, x, r) {
                set(session, x, false, None);
            }
            Some(())
        }
        Cmd::GridStepMoveY { note: row, step, row: to, .. } => {
            let (x, r) = cell(*step, row.0)?;
            let to = u8::try_from(*to).ok().filter(|n| *n <= 127)?;
            if here(session, x, r) {
                set(session, x, true, Some(to));
            }
            Some(())
        }
        _ => None,
    }
}

/// The clip's length from the controller (its loop length or end, in beats) as the shown pattern's length, 1 to 16
/// quarter-beat steps; its start and loop start only at 0, where the sequencer's patterns start. None: not one of these.
pub fn length_command(session: &mut Session, t: Track, chosen: Option<u32>, cmd: &Cmd<'_>) -> Option<()> {
    let pattern = shown(session, t, chosen);
    let param = length(pattern, t.track);
    let current = value(session, t.node, param);
    match cmd {
        Cmd::ClipLoopLength { op } | Cmd::ClipEnd { op } => {
            let steps = match op {
                ValueOp::Set(beats) | ValueOp::Immediately(beats) => beats * 4.0,
                ValueOp::Inc(beats) => current + beats * 4.0,
                ValueOp::Reset => f64::from(STEPS),
                ValueOp::Touch(_) | ValueOp::Indicate(_) => return Some(()),
            };
            if !steps.is_finite() {
                return None;
            }
            let _ = session.set_parameter(t.node, param, steps.round().clamp(1.0, f64::from(STEPS)));
            Some(())
        }
        Cmd::ClipStart { op } | Cmd::ClipLoopStart { op } => match op {
            ValueOp::Set(start) | ValueOp::Immediately(start) => (*start == 0.0).then_some(()),
            ValueOp::Reset | ValueOp::Touch(_) | ValueOp::Indicate(_) => Some(()),
            ValueOp::Inc(_) => None,
        },
        _ => None,
    }
}

/// A launcher slot's command: a launch requests its pattern (it starts at the next bar while playing) and makes it the
/// shown one; a select only shows it. Returns the pattern now shown, when it changed; None: not taken.
pub fn slot_command(session: &mut Session, t: Track, slot: i32, action: SlotAction) -> Option<Option<u32>> {
    let slot = u32::try_from(slot).ok().filter(|s| *s < PATTERNS)?;
    match action {
        SlotAction::Launch | SlotAction::LaunchAlt => {
            let _ = session.set_parameter(t.node, REQUESTED_PATTERN, f64::from(slot));
            Some(Some(slot))
        }
        SlotAction::Select => Some(Some(slot)),
        SlotAction::LaunchRelease | SlotAction::LaunchReleaseAlt => Some(None),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::drivenbymoss::report::{self, ModelReporter, View};
    use drivenbymoss::protocol::{GridChannel, GridId, GridRow};
    use std::time::Duration;

    const GRID: GridId = GridId { steps: 16, rows: 128 };

    /// A Session whose only part holds the step sequencer (OSCAIRN_TEST_SEQUENCER, its built .clap); None without it.
    fn sequencer() -> Option<(Session, u32, u32)> {
        let path = std::env::var("OSCAIRN_TEST_SEQUENCER").ok().filter(|p| !p.is_empty())?;
        let mut session = Session::new(48000.0, 256).expect("session");
        let node = session.add("seq", &path, PLUGIN_ID).expect("the step sequencer");
        let part = session.add_part("Seq", Default::default(), None).expect("part");
        session.insert_into_part(part, 0, node, Default::default()).expect("in the part");
        session.commit().expect("commit");
        Some((session, part, node))
    }

    #[test]
    fn a_parts_step_sequencer_is_its_track_and_its_pattern_the_clip() {
        let Some((session, _, node)) = sequencer() else { return };
        let t = track_of(&session, 0).expect("the part's sequencer track");
        assert_eq!(t, Track { node, track: 0 });
        let clip = clip(&session, t, false, None);
        assert_eq!((clip.length, clip.playing_step, clip.steps.len()), (16, -1, 16), "16 steps, every one on by default, nothing playing");
        assert_eq!(clip.steps[0], (0, 45), "step 1's default note");
        let slots = slots(&session, t, false, true, None);
        assert_eq!(slots.iter().map(|s| (s.name, s.has_content, s.selected)).collect::<Vec<_>>(), vec![("A", true, true), ("B", true, false)]);
    }

    #[test]
    fn a_sequencer_in_another_part_plays_a_part_through_its_notes_wire() {
        // The startup Performance's shape: Synth (an instrument) and Sequencer (its notes to the Synth) as two parts.
        let (Some(seq), Some(synth)) =
            (std::env::var("OSCAIRN_TEST_SEQUENCER").ok().filter(|p| !p.is_empty()), std::env::var("OSCAIRN_TEST_PLUGIN").ok().filter(|p| !p.is_empty()))
        else {
            return;
        };
        let mut session = Session::new(48000.0, 256).expect("session");
        let instrument = session.add("synth", &synth, "").expect("the synth");
        let sequencer = session.add("seq", &seq, PLUGIN_ID).expect("the step sequencer");
        let synth_part = session.add_part("Synth", Default::default(), None).expect("part");
        let seq_part = session.add_part("Sequencer", Default::default(), None).expect("part");
        session.insert_into_part(synth_part, 0, instrument, Default::default()).expect("in the part");
        session.insert_into_part(seq_part, 0, sequencer, Default::default()).expect("in the part");
        assert_eq!(track_of(&session, 0), None, "no wire yet: the Synth has no sequencer");
        session.connect_notes(sequencer, instrument).expect("the notes wire");
        session.commit().expect("commit");
        assert_eq!(track_of(&session, 0), Some(Track { node: sequencer, track: 0 }), "the wire's sequencer, its first track");
        assert_eq!(track_of(&session, 1), Some(Track { node: sequencer, track: 0 }), "and the Sequencer part's own");
    }

    #[test]
    fn grid_edits_are_the_sequencers_parameters_and_undo_gives_them_back() {
        let Some((mut session, _, _)) = sequencer() else { return };
        let t = track_of(&session, 0).expect("track");
        let toggle = |step, note| Cmd::GridStepToggle { grid: GRID, channel: GridChannel(0), note: GridRow(note), step, velocity: 100 };
        assert!(grid_command(&mut session, t, None, 0, &toggle(0, 45)).is_some());
        assert!(!clip(&session, t, false, None).steps.contains(&(0, 45)), "toggling step 1's own note turns it off");
        assert!(grid_command(&mut session, t, None, 0, &toggle(0, 60)).is_some());
        assert!(clip(&session, t, false, None).steps.contains(&(0, 60)), "another note on the step: on, with that note");
        assert!(grid_command(&mut session, t, None, 0, &Cmd::GridClearAll { grid: GRID }).is_some());
        assert!(clip(&session, t, false, None).steps.is_empty(), "clear all");
        assert!(session.undo().expect("undo"));
        assert!(!clip(&session, t, false, None).steps.is_empty(), "undone: the steps are back");
        assert!(
            grid_command(&mut session, t, None, 0, &Cmd::GridStepSize { grid: GRID, value: 0.125 }).is_none(),
            "the sequencer's steps are quarter beats only"
        );
    }

    #[test]
    fn a_paged_grids_steps_are_counted_from_its_page() {
        let Some((mut session, _, _)) = sequencer() else { return };
        let t = track_of(&session, 0).expect("track");
        let grid = GridId { steps: 8, rows: 128 };
        let toggle = Cmd::GridStepToggle { grid, channel: GridChannel(0), note: GridRow(60), step: 1, velocity: 100 };
        grid_command(&mut session, t, None, 8, &toggle).expect("toggled");
        assert!(clip(&session, t, false, None).steps.contains(&(9, 60)), "column 2 of the second page of 8 is step 10");
        let past = Cmd::GridStepToggle { grid, channel: GridChannel(0), note: GridRow(60), step: 1, velocity: 100 };
        assert!(grid_command(&mut session, t, None, 16, &past).is_none(), "a step past the sequencer's 16 is refused");
    }

    #[test]
    fn the_clips_loop_length_is_the_patterns_length() {
        let Some((mut session, _, _)) = sequencer() else { return };
        let t = track_of(&session, 0).expect("track");
        length_command(&mut session, t, None, &Cmd::ClipLoopLength { op: ValueOp::Set(2.0) }).expect("taken");
        assert_eq!(clip(&session, t, false, None).length, 8, "2 beats: 8 steps");
        length_command(&mut session, t, None, &Cmd::ClipLoopLength { op: ValueOp::Inc(-1.75) }).expect("taken");
        assert_eq!(clip(&session, t, false, None).length, 1, "down to one step");
        length_command(&mut session, t, None, &Cmd::ClipEnd { op: ValueOp::Set(9.0) }).expect("taken");
        assert_eq!(clip(&session, t, false, None).length, 16, "at most 16");
        assert!(length_command(&mut session, t, None, &Cmd::ClipLoopStart { op: ValueOp::Set(1.0) }).is_none(), "the pattern starts at its first step");
    }

    #[test]
    fn a_launch_requests_the_pattern_and_shows_it() {
        let Some((mut session, _, node)) = sequencer() else { return };
        let t = track_of(&session, 0).expect("track");
        assert_eq!(slot_command(&mut session, t, 1, SlotAction::Launch), Some(Some(1)));
        assert_eq!(session.parameter(node, REQUESTED_PATTERN).unwrap(), 1.0, "pattern B requested");
        assert_eq!(shown(&session, t, Some(1)), 1);
        assert_eq!(slot_command(&mut session, t, 2, SlotAction::Launch), None, "no third pattern");
    }

    #[test]
    fn the_reporter_reports_the_slots_and_the_clip_on_the_grids_asked_for() {
        let Some((mut session, part, _)) = sequencer() else { return };
        let view = View { selected_part: part, grids: vec![(16, 128, 0)], ..View::default() };
        let mut reporter = ModelReporter::default();
        let first = reporter.report(&report::model(&session, &view), Duration::ZERO);
        for line in ["/track/0/slot/count 2", "/track/0/slot/1/name B", "/clip/exists 1", "/clip/loopLength 4.000000", "/clip/grid/16x128/playingStep -1"] {
            assert!(first.lines().any(|l| l == line), "{line} in the report");
        }
        assert!(first.lines().any(|l| l.starts_with("/clip/grid/16x128/step/0/0/45 1 0 0 0.125 1.0")), "step 1, a beat");
        let t = track_of(&session, 0).expect("track");
        let toggle = Cmd::GridStepToggle { grid: GRID, channel: GridChannel(0), note: GridRow(45), step: 0, velocity: 100 };
        grid_command(&mut session, t, None, 0, &toggle).expect("toggled");
        let next = reporter.report(&report::model(&session, &view), Duration::ZERO);
        assert!(next.lines().any(|l| l == "/clip/grid/16x128/step/0/0/45 0"), "a step gone is reported once as 0: {next}");
    }
}
