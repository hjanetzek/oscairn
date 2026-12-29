// SPDX-License-Identifier: AGPL-3.0-or-later
//! Parameter automation from the host (RFC jack-audio-and-midi, draft: modulation from the host): the records of a timed
//! parameter input (zynthian's and clapjack's TPI), read on the audio thread and applied by the graph as a third source
//! of a block's parameter events, beside the control thread's queue and the glides.
//!
//! The control thread registers targets (`Graph::set_automation_target`): a table of `AUTOMATION_TARGETS` slots the audio
//! thread only reads, each a target's node, parameter, range and flags, published as a sequence lock does. The audio
//! thread (`GraphAudio::automate`, before `process` for the same block) turns each record into events at its frame of
//! the block: `SET` a value, `RAMP` a glide of the record's duration, `MOD` a modulation amount, at once or as a glide,
//! `RELEASE` the target's offset back to 0 and its glides stopped. It knows where each target's value and offset are
//! (`TargetState`): from the value the control thread had at registration, its own records, and the values and amounts
//! queued for the target since. Nothing here allocates or locks on the audio thread.

use super::{oscairn_param, param_event, Exchange, Glide, Graph, GraphAudio, GLIDE_PIECE, QUEUED_PARAMETERS};
use std::sync::atomic::{fence, AtomicU64, Ordering::*};

/// The targets a graph has room for: a TPI area's `n_targets`.
pub const AUTOMATION_TARGETS: usize = 4096;
/// A glide's target when it is not an automation target's.
pub(super) const NO_TARGET: u32 = u32::MAX;

const VALID: u64 = 1;
const MODULATABLE: u64 = 2;
const HOLD: u64 = 4; // a save has the target's base in the plugin: its values wait
const STEPPED: u64 = 8;
const FLAGS: u64 = 0xff; // below the generation
const ENGAGED_VALUE: u64 = 1; // a SET or RAMP since the last RELEASE
const ENGAGED_MOD: u64 = 2; // a MOD since the last RELEASE

/// A TPI record's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutomationKind {
    /// The value, at the frame.
    Set,
    /// From where the value is to the record's, over its duration: a straight line, or geometric with `log`.
    Ramp,
    /// CLAP parameter modulation: an offset in the parameter's own units around its value, from the offset it has
    /// over the duration; only for parameters marked `CLAP_PARAM_IS_MODULATABLE`.
    Mod,
    /// The target's automation ends: its offset goes to 0, its glides stop, its value stays.
    Release,
}

/// What became of a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutomateResult {
    Applied,
    /// No such target, a value not finite, or a `MOD` on a parameter that takes no modulation: counted, as jalv counts it.
    Invalid,
    /// The block's 256 parameter events (or its 256 glides) are taken: counted, the record dropped.
    Full,
}

/// A target as the control thread registers it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutomationTarget {
    pub node: u32,
    pub param: u32,
    pub minimum: f64,
    pub maximum: f64,
    /// `CLAP_PARAM_IS_MODULATABLE`: `MOD` records apply.
    pub modulatable: bool,
    /// `CLAP_PARAM_IS_STEPPED`: values are whole, a `RAMP` is a `SET` of its end.
    pub stepped: bool,
    /// Its value as the control thread knows it, where the first `RAMP` starts.
    pub value: f64,
    /// The controls' modulation of it now (Session::syncModulation's amount), which its offset is added to.
    pub control: f64,
}

/// A target's slot in the table: written by the control thread (a sequence lock: `state` last), read by the audio
/// thread, except `engaged` and `value`, the audio thread's.
#[derive(Default)]
pub(super) struct Slot {
    state: AtomicU64,   // generation << 8 | flags
    address: AtomicU64, // node << 32 | param
    range: [AtomicU64; 2],
    seed: [AtomicU64; 2], // AutomationTarget's value and control
    engaged: AtomicU64,
    value: AtomicU64, // where its records have the value, bits
}

/// The audio thread's knowledge of a target, taken again from its slot whenever the slot's generation changes.
#[derive(Default)]
pub(super) struct TargetState {
    generation: u64,
    pub(super) node: u32,
    pub(super) param: u32,
    flags: u64,
    minimum: f64,
    maximum: f64,
    pub(super) value: f64,
    pub(super) offset: f64,  // the records' modulation
    pub(super) control: f64, // the controls' modulation, queued
}
impl TargetState {
    pub(super) fn held(&self) -> bool {
        self.flags & HOLD != 0
    }
}

/// The audio thread's view of target `target`, refreshed from its slot; none: not registered (or being written).
pub(super) fn resolve<'a>(x: &Exchange, targets: &'a mut [TargetState], target: u32) -> Option<&'a mut TargetState> {
    let slot = x.automation.get(target as usize)?;
    let state = slot.state.load(Acquire);
    if state & VALID == 0 {
        return None;
    }
    let st = targets.get_mut(target as usize)?;
    if st.generation != state >> 8 || st.flags & VALID == 0 {
        let address = slot.address.load(Relaxed);
        let (minimum, maximum) = (f64::from_bits(slot.range[0].load(Relaxed)), f64::from_bits(slot.range[1].load(Relaxed)));
        let (value, control) = (f64::from_bits(slot.seed[0].load(Relaxed)), f64::from_bits(slot.seed[1].load(Relaxed)));
        fence(Acquire);
        if slot.state.load(Relaxed) >> 8 != state >> 8 {
            return None; // written again meanwhile
        }
        *st = TargetState {
            generation: state >> 8,
            node: (address >> 32) as u32,
            param: address as u32,
            flags: 0,
            minimum,
            maximum,
            value,
            offset: 0.0,
            control,
        };
    }
    st.flags = state & FLAGS;
    Some(st)
}

/// Where the records have a target's value, for the control thread.
pub(super) fn published(x: &Exchange, target: u32, st: &TargetState) {
    if let Some(slot) = x.automation.get(target as usize) {
        slot.value.store(st.value.to_bits(), Relaxed);
    }
}

impl Graph {
    /// Registers `target` (below AUTOMATION_TARGETS) for `t`'s parameter, in place of what it was. Values and modulation
    /// queued for that parameter from now on carry the target, so the audio thread knows where it is. False: no such slot.
    pub fn set_automation_target(&mut self, target: u32, t: AutomationTarget) -> bool {
        let Some(slot) = self.exchange.automation.get(target as usize) else { return false };
        self.automation_index.retain(|_, &mut v| v != target);
        let generation = (slot.state.load(Relaxed) >> 8) + 1;
        slot.state.store(generation << 8, Release); // not valid while written
        fence(Release);
        slot.address.store(u64::from(t.node) << 32 | u64::from(t.param), Relaxed);
        slot.range[0].store(t.minimum.to_bits(), Relaxed);
        slot.range[1].store(t.maximum.to_bits(), Relaxed);
        slot.seed[0].store(t.value.to_bits(), Relaxed);
        slot.seed[1].store(t.control.to_bits(), Relaxed);
        slot.engaged.store(0, Relaxed);
        slot.value.store(t.value.to_bits(), Relaxed);
        let flags = VALID | if t.modulatable { MODULATABLE } else { 0 } | if t.stepped { STEPPED } else { 0 };
        slot.state.store((generation + 1) << 8 | flags, Release);
        self.automation_index.insert((t.node, t.param), target);
        true
    }
    /// Unregisters `target`: its records are refused from the next one on.
    pub fn clear_automation_target(&mut self, target: u32) {
        let Some(slot) = self.exchange.automation.get(target as usize) else { return };
        self.automation_index.retain(|_, &mut v| v != target);
        let generation = (slot.state.load(Relaxed) >> 8) + 1;
        slot.state.store(generation << 8, Release);
        slot.engaged.store(0, Relaxed);
    }
    /// Holds a target's `SET` and `RAMP` records back (dropped, its glide stopped) while `hold`: a save writes its base.
    pub fn hold_automation_target(&self, target: u32, hold: bool) {
        if let Some(slot) = self.exchange.automation.get(target as usize) {
            if hold {
                slot.state.fetch_or(HOLD, Release);
            } else {
                slot.state.fetch_and(!HOLD, Release);
            }
        }
    }
    /// Whether records drive a target now: its value (a `SET` or `RAMP` since the last `RELEASE`), and its offset (a `MOD`).
    pub fn automation_engaged(&self, target: u32) -> (bool, bool) {
        let e = self.exchange.automation.get(target as usize).map_or(0, |s| s.engaged.load(Relaxed));
        (e & ENGAGED_VALUE != 0, e & ENGAGED_MOD != 0)
    }
    /// Where the records have a target's value (its registration's until they move it).
    pub fn automation_value(&self, target: u32) -> f64 {
        self.exchange.automation.get(target as usize).map_or(0.0, |s| f64::from_bits(s.value.load(Relaxed)))
    }
    /// The records refused since the graph started: invalid, and past the block's room.
    pub fn automation_refused(&self) -> (u64, u64) {
        (self.exchange.automation_refused[0].load(Relaxed), self.exchange.automation_refused[1].load(Relaxed))
    }
}

impl GraphAudio {
    /// A TPI record for `target` into the next block (`process`'s, called after this for the same block): at `frame` of
    /// it, over `dur_frames` (`RAMP` and `MOD`; 0: at once), geometric with `log` (`RAMP`, where both ends have one sign
    /// and neither is 0). The block's parameter events have room for 256, which the control thread's queue and the
    /// glides share; past it a record is refused. Allocates nothing, takes no lock.
    pub fn automate(&mut self, target: u32, kind: AutomationKind, value: f64, frame: u32, dur_frames: u32, log: bool) -> AutomateResult {
        let result = self.apply_record(target, kind, value, frame, dur_frames, log);
        let counter = match result {
            AutomateResult::Applied => return result,
            AutomateResult::Invalid => 0,
            AutomateResult::Full => 1,
        };
        if let Some(c) = self.exchange.automation_refused.get(counter) {
            c.fetch_add(1, Relaxed);
        }
        result
    }

    fn apply_record(&mut self, target: u32, kind: AutomationKind, value: f64, frame: u32, dur_frames: u32, log: bool) -> AutomateResult {
        let x = &*self.exchange;
        let Some(st) = resolve(x, &mut self.targets, target) else { return AutomateResult::Invalid };
        if !value.is_finite() && kind != AutomationKind::Release {
            return AutomateResult::Invalid;
        }
        let frame = frame.min(self.max_frames.saturating_sub(1));
        let (node, param) = (st.node, st.param);
        let slot = x.automation.get(target as usize);
        let engage = |bits: u64| {
            if let Some(s) = slot {
                s.engaged.fetch_or(bits, Relaxed);
            }
        };
        match kind {
            AutomationKind::Set | AutomationKind::Ramp => {
                if st.held() {
                    return AutomateResult::Applied; // a save writes the base meanwhile; the next record goes on
                }
                let mut to = value.clamp(st.minimum, st.maximum);
                let stepped = st.flags & STEPPED != 0;
                if stepped {
                    to = to.trunc();
                }
                let dur = if kind == AutomationKind::Ramp && !stepped { dur_frames } else { 0 };
                let moving = self.glides.iter().position(|g| (g.node, g.param) == (node, param) && !g.modulation);
                // A glide in progress plays on up to this record's frame: zynthian's segments chain so, each replacing
                // the last mid-block (the value would otherwise stand still from the block's start to the record).
                if let Some(g) = moving.and_then(|i| self.glides.get_mut(i)) {
                    self.automated = advance(g, frame, &mut self.params, self.automated);
                }
                if dur == 0 {
                    let Some(p) = self.params.get_mut(self.automated) else { return AutomateResult::Full };
                    *p = param_event(node, param, crate::event::PARAM_VALUE, to, frame);
                    self.automated += 1;
                    if let Some(i) = moving {
                        self.glides.swap_remove(i);
                    }
                    st.value = to;
                    published(x, target, st);
                } else {
                    let from = moving.and_then(|i| self.glides.get(i)).map_or(st.value, |g| g.at);
                    let g = Glide { node, param, at: from, to, left: dur, start: frame, target, modulation: false, log: log && from * to > 0.0 };
                    if !place(&mut self.glides, moving, g) {
                        return AutomateResult::Full;
                    }
                }
                engage(ENGAGED_VALUE);
            }
            AutomationKind::Mod => {
                if st.flags & MODULATABLE == 0 {
                    return AutomateResult::Invalid;
                }
                let span = st.maximum - st.minimum;
                let to = value.clamp(-span, span);
                let moving = self.glides.iter().position(|g| (g.node, g.param) == (node, param) && g.modulation);
                if dur_frames == 0 {
                    let Some(p) = self.params.get_mut(self.automated) else { return AutomateResult::Full };
                    *p = param_event(node, param, crate::event::PARAM_MOD, to + st.control, frame);
                    self.automated += 1;
                    if let Some(i) = moving {
                        self.glides.swap_remove(i);
                    }
                    st.offset = to;
                } else {
                    let from = moving.and_then(|i| self.glides.get(i)).map_or(st.offset, |g| g.at);
                    let g = Glide { node, param, at: from, to, left: dur_frames, start: frame, target, modulation: true, log: false };
                    if !place(&mut self.glides, moving, g) {
                        return AutomateResult::Full;
                    }
                }
                engage(ENGAGED_MOD);
            }
            AutomationKind::Release => {
                let modulated = st.offset != 0.0 || self.glides.iter().any(|g| g.target == target && g.modulation);
                if modulated {
                    let Some(p) = self.params.get_mut(self.automated) else { return AutomateResult::Full };
                    *p = param_event(node, param, crate::event::PARAM_MOD, st.control, frame);
                    self.automated += 1;
                    st.offset = 0.0;
                }
                self.glides.retain(|g| g.target != target);
                if let Some(s) = slot {
                    s.engaged.store(0, Relaxed);
                }
            }
        }
        AutomateResult::Applied
    }

    /// The last block's parameter events, as the plugins got them (the tests').
    #[cfg(test)]
    pub(super) fn block_params(&self) -> &[crate::bindings::oscairn_param] {
        self.params.get(..self.param_count).unwrap_or_default()
    }
}

/// `g` in place of the glide at `moving`, or added where the list has room (it never grows past QUEUED_PARAMETERS).
/// Plays `g` on to `until` in this block (a point every 32 frames, as `process` does, into `params` from `count`, while
/// there is room); its value, frames left and start are then where it is at `until`. Returns the events' count.
fn advance(g: &mut Glide, until: u32, params: &mut [oscairn_param], mut count: usize) -> usize {
    if until <= g.start || g.left == 0 {
        return count;
    }
    let span = (until - g.start).min(g.left);
    let pieces = (span / GLIDE_PIECE).max(1);
    let (left, from, begin) = (g.left, g.at, g.start);
    let mut start = begin;
    for k in 1..=pieces {
        let end = (u64::from(span) * u64::from(k) / u64::from(pieces)) as u32;
        let fraction = f64::from(end) / f64::from(left);
        g.at = if end >= left {
            g.to
        } else if g.log {
            from * (g.to / from).powf(fraction)
        } else {
            from + (g.to - from) * fraction
        };
        if count < QUEUED_PARAMETERS {
            if let Some(p) = params.get_mut(count) {
                *p = param_event(g.node, g.param, crate::event::PARAM_VALUE, g.at, start);
                count += 1;
            }
        }
        start = begin + end;
    }
    g.left = left - span;
    g.start = until;
    count
}

fn place(glides: &mut Vec<Glide>, moving: Option<usize>, g: Glide) -> bool {
    if let Some(at) = moving.and_then(|i| glides.get_mut(i)) {
        *at = g;
    } else if glides.len() < QUEUED_PARAMETERS {
        glides.push(g);
    } else {
        return false;
    }
    true
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::event::{PARAM_MOD, PARAM_VALUE};
    use crate::tests::{ALLOCATIONS, COUNTING};

    const NODE: u32 = 7;
    const PARAM: u32 = 3;
    const BLOCK: u32 = 128;

    fn graph(modulatable: bool) -> (Graph, GraphAudio) {
        let (mut graph, audio) = Graph::new(48000.0, BLOCK).unwrap();
        let t = AutomationTarget { node: NODE, param: PARAM, minimum: 0.0, maximum: 10.0, modulatable, stepped: false, value: 1.0, control: 0.0 };
        assert!(graph.set_automation_target(0, t));
        (graph, audio)
    }
    /// A block (no plan: the parameter events are built all the same); each event's kind, frame and value.
    fn block(audio: &mut GraphAudio) -> Vec<(u16, u32, f64)> {
        let (mut l, mut r) = ([0f32; BLOCK as usize], [0f32; BLOCK as usize]);
        assert!(audio.process(&[l.as_mut_ptr(), r.as_mut_ptr()], BLOCK, None, &[], None));
        audio
            .block_params()
            .iter()
            .filter(|p| p.node == NODE && p.event.u32_at(16) == PARAM)
            .map(|p| (p.event.kind(), p.event.time(), p.event.f64_at(48)))
            .collect()
    }
    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn a_set_is_an_event_at_its_frame() {
        let (graph, mut audio) = graph(false);
        assert_eq!(audio.automate(0, AutomationKind::Set, 4.0, 40, 0, false), AutomateResult::Applied);
        assert_eq!(block(&mut audio), vec![(PARAM_VALUE, 40, 4.0)]);
        assert_eq!(block(&mut audio), vec![], "once");
        assert!(graph.automation_engaged(0).0 && near(graph.automation_value(0), 4.0));
        assert_eq!(audio.automate(0, AutomationKind::Set, 99.0, 0, 0, false), AutomateResult::Applied);
        assert_eq!(block(&mut audio), vec![(PARAM_VALUE, 0, 10.0)], "within its range");
    }

    /// zynthian's modulation manager chains RAMP segments: the next one, mid-block, takes over where the last one is at
    /// its frame, and the last one plays up to it.
    #[test]
    fn a_ramp_replacing_a_glide_mid_block_takes_over_where_it_is() {
        let (_graph, mut audio) = graph(false);
        audio.automate(0, AutomationKind::Ramp, 9.0, 0, 256, false); // 1 to 9 over two blocks
        let first = block(&mut audio);
        assert!(first.last().is_some_and(|p| near(p.2, 5.0)), "{first:?}");
        audio.automate(0, AutomationKind::Ramp, 1.0, 64, 128, false); // back to 1 from frame 64
        let points = block(&mut audio);
        let want = [(0, 6.0), (32, 7.0), (64, 5.5), (96, 4.0)];
        assert_eq!(points.len(), 4, "{points:?}");
        for ((kind, at, v), (t, w)) in points.iter().zip(want) {
            assert!(*kind == PARAM_VALUE && *at == t && near(*v, w), "{points:?}");
        }
    }

    #[test]
    fn a_ramp_is_a_point_every_32_frames_linear_or_geometric() {
        let (_graph, mut audio) = graph(false);
        audio.automate(0, AutomationKind::Ramp, 5.0, 0, 128, false);
        let points = block(&mut audio);
        let want = [(0, 2.0), (32, 3.0), (64, 4.0), (96, 5.0)];
        assert_eq!(points.len(), 4, "{points:?}");
        for ((kind, at, v), (t, w)) in points.iter().zip(want) {
            assert!(*kind == PARAM_VALUE && *at == t && near(*v, w), "{points:?}");
        }
        assert_eq!(block(&mut audio), vec![], "over");
        // From 5 to 0.3125 geometric: halved every 32 frames.
        audio.automate(0, AutomationKind::Ramp, 0.3125, 0, 128, true);
        let points = block(&mut audio);
        for ((_, at, v), (t, w)) in points.iter().zip([(0, 2.5), (32, 1.25), (64, 0.625), (96, 0.3125)]) {
            assert!(*at == t && near(*v, w), "{points:?}");
        }
        // To 0 geometric is a straight line.
        audio.automate(0, AutomationKind::Ramp, 0.0, 0, 128, true);
        assert!(near(block(&mut audio)[1].2, 0.3125 / 2.0));
    }

    #[test]
    fn a_ramp_starts_at_its_frame_and_goes_on_into_the_next_block() {
        let (_graph, mut audio) = graph(false);
        audio.automate(0, AutomationKind::Set, 0.0, 0, 0, false);
        audio.automate(0, AutomationKind::Ramp, 8.0, 64, 128, false);
        let first = block(&mut audio);
        assert_eq!(first[0], (PARAM_VALUE, 0, 0.0));
        assert!(first[1..].iter().map(|p| p.1).eq([64, 96]) && near(first[2].2, 4.0), "{first:?}");
        let second = block(&mut audio);
        assert!(second.iter().map(|p| p.1).eq([0, 32]) && near(second[1].2, 8.0), "{second:?}");
    }

    #[test]
    fn a_mod_ramps_its_offset_and_a_release_takes_it_back() {
        let (graph, mut audio) = graph(true);
        audio.automate(0, AutomationKind::Mod, 2.0, 0, 64, false);
        let points = block(&mut audio);
        assert!(points.iter().all(|p| p.0 == PARAM_MOD) && points.iter().map(|p| p.1).eq([0, 32]), "{points:?}");
        assert!(near(points[0].2, 1.0) && near(points[1].2, 2.0), "from no offset: {points:?}");
        assert!(graph.automation_engaged(0) == (false, true));
        audio.automate(0, AutomationKind::Mod, 4.0, 0, 0, false);
        assert_eq!(block(&mut audio), vec![(PARAM_MOD, 0, 4.0)]);
        // The controls' own modulation is under the offset.
        assert!(graph.queue_modulation(NODE, PARAM, 1.0));
        assert_eq!(block(&mut audio), vec![(PARAM_MOD, 0, 5.0)]);
        audio.automate(0, AutomationKind::Mod, 6.0, 0, 128, false);
        audio.automate(0, AutomationKind::Release, 0.0, 10, 0, false);
        assert_eq!(block(&mut audio), vec![(PARAM_MOD, 10, 1.0)], "the controls' alone, its glide stopped");
        assert_eq!(graph.automation_engaged(0), (false, false));
        assert_eq!(block(&mut audio), vec![]);
    }

    #[test]
    fn a_mod_on_a_parameter_that_takes_none_and_an_unknown_target_are_invalid() {
        let (mut graph, mut audio) = graph(false);
        assert_eq!(audio.automate(0, AutomationKind::Mod, 1.0, 0, 0, false), AutomateResult::Invalid);
        assert_eq!(audio.automate(1, AutomationKind::Set, 1.0, 0, 0, false), AutomateResult::Invalid);
        assert_eq!(audio.automate(0, AutomationKind::Set, f64::NAN, 0, 0, false), AutomateResult::Invalid);
        assert_eq!(audio.automate(u32::MAX, AutomationKind::Set, 1.0, 0, 0, false), AutomateResult::Invalid);
        graph.clear_automation_target(0);
        assert_eq!(audio.automate(0, AutomationKind::Set, 1.0, 0, 0, false), AutomateResult::Invalid);
        assert_eq!(graph.automation_refused(), (5, 0));
        assert_eq!(block(&mut audio), vec![]);
    }

    #[test]
    fn a_ramp_after_a_queued_value_starts_from_it() {
        let (graph, mut audio) = graph(false);
        assert!(graph.queue_parameter(NODE, PARAM, 6.0));
        block(&mut audio);
        audio.automate(0, AutomationKind::Ramp, 8.0, 0, 64, false);
        let points = block(&mut audio);
        assert!(near(points[0].2, 7.0), "{points:?}");
    }

    #[test]
    fn past_the_blocks_room_records_are_refused_without_allocating() {
        let (mut graph, mut audio) = graph(true);
        for t in 1..AUTOMATION_TARGETS as u32 {
            let target = AutomationTarget { node: NODE + 1, param: t, minimum: 0.0, maximum: 1.0, modulatable: true, stepped: false, value: 0.0, control: 0.0 };
            assert!(graph.set_automation_target(t, target));
        }
        let before = ALLOCATIONS.load(Relaxed);
        COUNTING.with(|c| c.set(true));
        let mut applied = 0;
        let mut full = 0;
        for t in 0..300u32 {
            match audio.automate(t, AutomationKind::Set, 0.5, 0, 0, false) {
                AutomateResult::Applied => applied += 1,
                AutomateResult::Full => full += 1,
                AutomateResult::Invalid => {}
            }
        }
        let mut ramps = 0;
        for t in 300..700u32 {
            if audio.automate(t, AutomationKind::Ramp, 0.5, 0, 1000, false) == AutomateResult::Applied {
                ramps += 1;
            }
        }
        let (mut l, mut r) = ([0f32; BLOCK as usize], [0f32; BLOCK as usize]);
        assert!(audio.process(&[l.as_mut_ptr(), r.as_mut_ptr()], BLOCK, None, &[], None));
        COUNTING.with(|c| c.set(false));
        assert_eq!(ALLOCATIONS.load(Relaxed), before, "nothing allocates");
        assert_eq!((applied, full, ramps), (256, 44, 256));
        assert_eq!(graph.automation_refused(), (0, 44 + 144));
        assert_eq!(audio.block_params().len(), 256);
    }
}
