// SPDX-License-Identifier: MIT
//! `oscairn.voice-budget` for a plugin's own pool of voices, the Rust counterpart of `voice-budget-plugin.hpp`: the
//! host's settings ([`Limits`]), the order to give voices up in ([`victim`]), each note's loudness ([`Report`]) and
//! each context's least important voices ([`Importance`]). It allocates nothing; all of it is for the audio thread.
//!
//! Keep a [`Limits`] (set it from [`crate::Plugin::set_voice_limits`]). When a new voice is needed, or at a block's
//! start while more sound than a limit allows, describe each voice as a [`Candidate`] and fade out the one
//! [`victim`] names (2 to 5 ms; cut it only when the pool has no free slot). [`crate::Plugin::voice_importance`] is
//! [`Importance::list`] over the same candidates, then [`Importance::write`]; past a limit the host lowered, give up
//! [`Importance::next`]'s voice, so the voices go in the order they were listed.
use crate::sys::{
    oscairn_voice_budget_least, OSCAIRN_VOICE_BUDGET_LEAST, OSCAIRN_VOICE_BUDGET_LEGATO, OSCAIRN_VOICE_BUDGET_MAX_CONTEXTS, OSCAIRN_VOICE_BUDGET_MONO,
    OSCAIRN_VOICE_BUDGET_SELECTED, OSCAIRN_VOICE_BUDGET_STRUCK,
};
use crate::{Note, VoiceContext, VoiceImportance, VoiceNote};

const MAX_CONTEXTS: usize = OSCAIRN_VOICE_BUDGET_MAX_CONTEXTS as usize;
const LEAST: usize = OSCAIRN_VOICE_BUDGET_LEAST as usize;

// RFC 0046's scale, the same in every plugin.
const STRUCK_MS: f64 = 50.0; // a voice struck this recently is not judged by its level, and goes last in its tier
const INAUDIBLE_DB: f32 = -60.0; // below this at the plugin's output a voice counts as released
const AGED_DB_PER_SECOND: f64 = 1.0; // a voice counts this much quieter for each second of its age,
const AGED_SECONDS_MOST: f64 = 10.0; // up to this many

/// The host's settings, as `set_limits` last gave them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Limits {
    /// Voices for the instance; 0: as many as the pool holds.
    pub limit: u32,
    contexts: [VoiceContext; MAX_CONTEXTS],
    count: usize,
}

impl Limits {
    pub fn set(&mut self, limit: u32, contexts: &[VoiceContext]) {
        self.limit = limit;
        self.count = contexts.len().min(MAX_CONTEXTS);
        self.contexts[..self.count].copy_from_slice(&contexts[..self.count]);
    }
    /// A context's settings: its own entry; else, for one a channel selects, the entry for the selected contexts;
    /// else none (no limit or reserve, priority 0).
    pub fn of(&self, context: u32, selected: bool) -> VoiceContext {
        let all = &self.contexts[..self.count];
        let own = all.iter().find(|c| c.context == context && context != OSCAIRN_VOICE_BUDGET_SELECTED);
        let shared = || all.iter().rfind(|c| selected && c.context == OSCAIRN_VOICE_BUDGET_SELECTED);
        own.or_else(shared).copied().unwrap_or(VoiceContext { context, ..VoiceContext::default() })
    }
}

/// The level of a linear gain in dB, -120 to 24.
pub fn level_db(gain: f64) -> f32 {
    if gain > 1e-6 {
        (20.0 * gain.log10()).clamp(-120.0, 24.0) as f32
    } else {
        -120.0
    }
}

/// A voice as the order sees it: the plugin's unit of giving up, what its limit counts.
#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    pub context: u32,
    /// A channel selects its context.
    pub selected: bool,
    /// Its key is down.
    pub held: bool,
    /// Already fading out (a choke or a steal): giving it up frees nothing new.
    pub ending: bool,
    /// The plugin's own sound plays mono, whatever the host says.
    pub mono: bool,
    /// Its gain now at the plugin's output, linear: envelope x velocity x volume expression x the sound's level.
    pub loudness: f64,
    /// Larger is newer. A note-on serial unique to each note a slot holds, never a time: [`Importance::next`] tells
    /// a listed voice from a later one in its slot by it.
    pub age: u64,
    /// Its key is up and a pedal holds it.
    pub pedaled: bool,
    /// Since its note-on; below 0 when the plugin does not keep time.
    pub age_ms: f64,
    /// Its cost relative to the plugin's other voices, for the host's estimate only.
    pub weight: f32,
}

impl Default for Candidate {
    fn default() -> Self {
        Candidate { context: 0, selected: false, held: false, ending: false, mono: false, loudness: 0.0, age: 0, pedaled: false, age_ms: -1.0, weight: 1.0 }
    }
}

/// A candidate with its key worked out (one log10), and its slot.
#[derive(Clone, Copy, Debug, Default)]
struct Ranked {
    c: Candidate,
    index: usize,
    tier: u8, // 0 released, 1 pedaled, 2 key held
    struck: bool,
    db: f32,
    audibility: f64,
}

impl Ranked {
    fn new(c: Candidate, index: usize) -> Ranked {
        let db = level_db(c.loudness);
        let struck = c.age_ms >= 0.0 && c.age_ms < STRUCK_MS;
        let tier = if !struck && db < INAUDIBLE_DB {
            0
        } else if c.held {
            2
        } else {
            u8::from(c.pedaled)
        };
        let aged = if c.age_ms > 0.0 { (c.age_ms / 1000.0 * AGED_DB_PER_SECOND).min(AGED_SECONDS_MOST * AGED_DB_PER_SECOND) } else { 0.0 };
        Ranked { c, index, tier, struck, db, audibility: f64::from(db) - aged }
    }
    /// Whether it goes before `b` within one context: the lower tier, one not just struck, the less audible, the older.
    fn before(&self, b: &Ranked) -> bool {
        if self.tier != b.tier {
            self.tier < b.tier
        } else if self.struck != b.struck {
            b.struck
        } else if self.audibility != b.audibility {
            self.audibility < b.audibility
        } else {
            self.c.age < b.c.age
        }
    }
}

/// Each context's held voices, for its reserve.
struct HeldCount {
    held: [(u32, u32); 64],
    contexts: usize,
}

impl HeldCount {
    fn new(voices: &[Option<Candidate>]) -> HeldCount {
        let mut h = HeldCount { held: [(0, 0); 64], contexts: 0 };
        for c in voices.iter().flatten().filter(|c| c.held && !c.ending) {
            let i = h.find(c.context).unwrap_or_else(|| {
                h.held[h.contexts] = (c.context, 0);
                h.contexts += 1;
                h.contexts - 1
            });
            h.held[i].1 += 1;
        }
        h
    }
    // shortcut: past 64 contexts the last slot is shared, as in voice-budget-plugin.hpp; no Oscairn plugin has that many
    fn find(&self, context: u32) -> Option<usize> {
        self.held[..self.contexts].iter().position(|h| h.0 == context).or((self.contexts == self.held.len()).then_some(self.held.len() - 1))
    }
    fn of(&self, context: u32) -> u32 {
        self.find(context).map_or(0, |i| self.held[i].1)
    }
}

/// A voice the order never gives up for a new one in `incoming`: a held mono key, or one within its context's reserve.
fn kept(c: &Candidate, limits: &Limits, held: &HeldCount, incoming: Option<u32>) -> bool {
    let settings = limits.of(c.context, c.selected);
    let mono = c.mono || u32::from(settings.flags) & (OSCAIRN_VOICE_BUDGET_MONO | OSCAIRN_VOICE_BUDGET_LEGATO) != 0;
    c.held && (mono || (incoming != Some(c.context) && held.of(c.context) <= settings.reserve))
}

/// The voice to give up by `voice-budget.h`'s order (None in `voices` is a free slot): for a new voice in context
/// `incoming`, if one waits, from context `only` alone when given (to keep it within its own limit). None when every
/// voice is protected or ending.
pub fn victim(voices: &[Option<Candidate>], limits: &Limits, incoming: Option<u32>, only: Option<u32>) -> Option<usize> {
    let held = HeldCount::new(voices);
    let mut best: Option<(Ranked, bool, u8)> = None;
    for (i, c) in voices.iter().enumerate() {
        let Some(c) = c else { continue };
        if c.ending || only.is_some_and(|o| c.context != o) || kept(c, limits, &held, incoming) {
            continue;
        }
        let r = Ranked::new(*c, i);
        let other = incoming.is_some_and(|n| c.context != n);
        let priority = limits.of(c.context, c.selected).priority;
        let better = best.as_ref().is_none_or(|(b, b_other, b_priority)| {
            if r.tier != b.tier {
                r.tier < b.tier
            } else if other != *b_other {
                !other
            } else if priority != *b_priority {
                priority < *b_priority
            } else {
                r.before(b)
            }
        });
        if better {
            best = Some((r, other, priority));
        }
    }
    best.map(|(r, ..)| r.index)
}

#[derive(Clone, Copy, Debug, Default)]
struct List {
    out: VoiceImportance,
    least: [Ranked; LEAST],
}

impl List {
    fn insert(&mut self, r: Ranked) {
        let n = usize::from(self.out.count);
        if n == LEAST && !r.before(&self.least[n - 1]) {
            return;
        }
        let mut at = n.min(LEAST - 1);
        while at > 0 && r.before(&self.least[at - 1]) {
            self.least[at] = self.least[at - 1];
            at -= 1;
        }
        self.least[at] = r;
        if n < LEAST {
            self.out.count += 1;
        }
    }
}

/// Draft 2's importance report: each context's least important voices, in [`victim`]'s order with no voice incoming,
/// so a context lowered by n gives up the n it listed first. `CONTEXTS` is how many sounds the plugin can play at once.
#[derive(Clone, Copy, Debug)]
pub struct Importance<const CONTEXTS: usize = MAX_CONTEXTS> {
    lists: [List; CONTEXTS],
    count: usize,
    /// The last `list` or `write` left a context out: past `CONTEXTS`, or past the host's capacity.
    pub truncated: bool,
}

impl<const CONTEXTS: usize> Default for Importance<CONTEXTS> {
    fn default() -> Self {
        Importance { lists: [List::default(); CONTEXTS], count: 0, truncated: false }
    }
}

impl<const CONTEXTS: usize> Importance<CONTEXTS> {
    fn find(&mut self, context: u32) -> Option<&mut List> {
        let i = self.lists[..self.count].iter().position(|l| l.out.context == context).unwrap_or(self.count);
        if i == self.count {
            let new = self.lists.get_mut(i)?;
            new.out = VoiceImportance { context, ..VoiceImportance::default() };
            new.least[0] = Ranked::default();
            self.count += 1;
        }
        self.lists.get_mut(i)
    }
    /// Builds the report, after each block.
    pub fn list(&mut self, voices: &[Option<Candidate>], limits: &Limits) {
        self.count = 0;
        self.truncated = false;
        let held = HeldCount::new(voices);
        for (i, c) in voices.iter().enumerate() {
            let Some(c) = c.filter(|c| !c.ending) else { continue };
            let Some(l) = self.find(c.context) else {
                self.truncated = true;
                continue;
            };
            l.out.voices += 1;
            l.out.weight += if c.weight > 0.0 { c.weight } else { 1.0 };
            if !kept(&c, limits, &held, None) {
                l.insert(Ranked::new(c, i));
            }
        }
        // Past its reserve a context lists only the held voices beyond it: the least important of them.
        for l in &mut self.lists[..self.count] {
            let reserve = limits.of(l.out.context, l.least[0].c.selected).reserve;
            let mut spare = held.of(l.out.context).saturating_sub(reserve);
            let mut n = 0;
            for i in 0..usize::from(l.out.count) {
                let r = l.least[i];
                if r.c.held {
                    if spare == 0 {
                        continue;
                    }
                    spare -= 1;
                }
                l.least[n] = r;
                l.out.least[n] = oscairn_voice_budget_least {
                    tier: r.tier,
                    flags: if r.struck { OSCAIRN_VOICE_BUDGET_STRUCK as u8 } else { 0 },
                    age_ms: r.c.age_ms as u16, // saturates; NaN and unknown (below 0) become 0
                    level_db: r.db,
                    weight: if r.c.weight > 0.0 { r.c.weight } else { 1.0 },
                };
                n += 1;
            }
            l.out.count = n as u16;
        }
    }
    /// The voice to give up at a block's start, past a limit the host lowered (from context `only` alone when given):
    /// the first voice the last `list` named that still sounds in its slot and may go now; when none is left,
    /// [`victim`]'s.
    pub fn next(&self, voices: &[Option<Candidate>], limits: &Limits, only: Option<u32>) -> Option<usize> {
        let held = HeldCount::new(voices);
        let mut best: Option<(&Ranked, u8)> = None;
        for l in self.lists[..self.count].iter().filter(|l| only.is_none_or(|o| l.out.context == o)) {
            // A context's first still sounding: not ended, replaced or kept since.
            let first = l.least[..usize::from(l.out.count)].iter().find_map(|r| {
                let c = (*voices.get(r.index)?)?;
                (!c.ending && c.age == r.c.age && c.context == r.c.context && !kept(&c, limits, &held, None)).then_some((r, c))
            });
            let Some((r, c)) = first else { continue };
            let priority = limits.of(c.context, c.selected).priority;
            let better = best.is_none_or(|(b, b_priority)| {
                if r.tier != b.tier {
                    r.tier < b.tier
                } else if priority != b_priority {
                    priority < b_priority
                } else {
                    r.before(b)
                }
            });
            if better {
                best = Some((r, priority));
            }
        }
        best.map(|(r, _)| r.index).or_else(|| victim(voices, limits, None, only))
    }
    /// Writes the report out; returns how many contexts it wrote.
    pub fn write(&mut self, out: &mut [VoiceImportance]) -> usize {
        let n = self.count.min(out.len());
        for (to, l) in out.iter_mut().zip(&self.lists[..n]) {
            *to = l.out;
        }
        self.truncated |= n < self.count;
        n
    }
}

/// Each note's voices and loudness, written straight into [`crate::Plugin::voice_notes`]'s buffer.
pub struct Report<'a> {
    out: &'a mut [VoiceNote],
    count: usize,
}

impl<'a> Report<'a> {
    pub fn new(out: &'a mut [VoiceNote]) -> Report<'a> {
        Report { out, count: 0 }
    }
    /// Adds a sounding voice; a note's voices are counted together, at the loudest one's level.
    pub fn add(&mut self, note: Note, loudness: f64) {
        let same = |n: &&mut VoiceNote| n.note_id == note.id && n.port_index == note.port && n.channel == note.channel && n.key == note.key;
        if let Some(n) = self.out[..self.count].iter_mut().find(same) {
            n.voices += 1;
            n.loudness = n.loudness.max(loudness as f32);
        } else if let Some(n) = self.out.get_mut(self.count) {
            *n = VoiceNote { note_id: note.id, port_index: note.port, channel: note.channel, key: note.key, voices: 1, loudness: loudness as f32 };
            self.count += 1;
        }
    }
    /// How many notes were written: `voice_notes`'s result.
    pub fn count(&self) -> usize {
        self.count
    }
}
