// SPDX-License-Identifier: AGPL-3.0-or-later
//! The model reporter (RFC drivenbymoss (draft), "The model"): what the host reports to a
//! DrivenByMoss controller as the model of a DAW, as the library's Bitwig host reports it
//! (`ModelReporter`, `BitwigModel.collect`): lines of `<address> <value>`, only the addresses whose
//! value changed since the last report; everything again after the library asks (`refresh`) or a
//! Performance loads; and an address the library set by a command reported again a moment later,
//! so a controller that took over a value (a fader, a knob) is told where it ended up.
//!
//! The reporter reads a [`Model`], a snapshot the host takes of the Session, so it has no Session
//! of its own: the parts as tracks, the master, the transport, undo, and the notes the selected
//! part plays (the drum pads' lighting).

use std::collections::BTreeMap;
use std::time::Duration;

/// How long after a command set a value its address is reported again (the Bitwig host's
/// `CommandHandler.reportAgain`).
pub const REPORT_AGAIN: Duration = Duration::from_millis(300);

/// The drum pads reported: every note.
pub const DRUM_PADS: u8 = 128;

/// The last value of each address, and the lines a report produces.
#[derive(Debug)]
pub struct Reporter {
    last: BTreeMap<String, String>,
    lines: String,
    dump: bool,
    pending: BTreeMap<String, Duration>,
}

impl Default for Reporter {
    fn default() -> Self {
        Reporter { last: BTreeMap::new(), lines: String::new(), dump: true, pending: BTreeMap::new() }
    }
}

impl Reporter {
    /// The next report has every address, changed or not (the library's `refresh`, a Performance
    /// loaded). The first report is one.
    pub fn dump(&mut self) {
        self.dump = true;
    }

    /// An address's value: a line when it changed, or always in a dump. A value is one line.
    pub fn put(&mut self, address: &str, value: &str) {
        let value = value.replace(['\n', '\r'], " ");
        let changed = self.last.get(address) != Some(&value);
        if changed {
            self.last.insert(address.to_owned(), value.clone());
        }
        if self.dump || changed {
            self.lines.push_str(address);
            self.lines.push(' ');
            self.lines.push_str(&value);
            self.lines.push('\n');
        }
    }

    pub fn flag(&mut self, address: &str, value: bool) {
        self.put(address, if value { "1" } else { "0" });
    }

    pub fn int(&mut self, address: &str, value: i64) {
        self.put(address, &value.to_string());
    }

    /// A number with six decimals, as the Bitwig host writes them; a value that is not finite is 0.
    pub fn number(&mut self, address: &str, value: f64) {
        self.put(address, &format!("{:.6}", if value.is_finite() { value } else { 0.0 }));
    }

    /// Forgets the addresses starting with `prefix`: their next value is reported, changed or not.
    pub fn forget(&mut self, prefix: &str) {
        self.last.retain(|address, _| !address.starts_with(prefix));
    }

    /// [`Reporter::forget`] at `at` (the host's clock): a value a command set, reported again.
    pub fn forget_later(&mut self, prefix: &str, at: Duration) {
        self.pending.insert(prefix.to_owned(), at);
    }

    /// Carries out the forgets due at `now`.
    pub fn due(&mut self, now: Duration) {
        let due: Vec<String> = self.pending.iter().filter(|(_, at)| **at <= now).map(|(p, _)| p.clone()).collect();
        for prefix in due {
            self.pending.remove(&prefix);
            self.forget(&prefix);
        }
    }

    /// The lines reported since the last time; the dump, if one was asked, is done.
    pub fn take(&mut self) -> String {
        self.dump = false;
        std::mem::take(&mut self.lines)
    }

    /// The last value reported at an address.
    pub fn last(&self, address: &str) -> Option<&str> {
        self.last.get(address).map(String::as_str)
    }
}

/// What a part is to the library: a track that plays notes, audio, or an effect (a bus).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Instrument,
    Audio,
    Effect,
}

impl TrackKind {
    fn name(self) -> &'static str {
        match self {
            TrackKind::Instrument => "INSTRUMENT",
            TrackKind::Audio => "AUDIO",
            TrackKind::Effect => "EFFECT",
        }
    }
}

/// A part, as a track.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub name: String,
    pub kind: TrackKind,
    /// Its level as a gain, 0 to 1 at most (a fader's travel).
    pub level: f64,
    /// −1 (left) to 1 (right).
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    /// Its sequencer track's patterns as launcher slots; none without one (step 4).
    pub slots: Vec<Slot>,
}

/// A clip launcher slot: a pattern of a part's sequencer track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub name: &'static str,
    pub has_content: bool,
    /// The selected part's shown pattern.
    pub selected: bool,
    pub playing: bool,
    /// Requested, starting at the next bar.
    pub queued: bool,
}

/// The cursor clip: the selected part's sequencer track's shown pattern, as a step grid of quarter-beat steps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clip {
    /// Its steps, 1 to 16.
    pub length: u32,
    /// The step playing now, -1 for none.
    pub playing_step: i32,
    /// Each step on, with its note.
    pub steps: Vec<(u32, u8)>,
}

/// The cursor device: the selected part, its banks as parameter pages (step 4).
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub name: String,
    pub pages: Vec<DevicePage>,
    /// The page shown.
    pub page: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DevicePage {
    pub name: String,
    pub params: Vec<DeviceParam>,
}

/// A parameter of a page: what a knob slot plays, its name (empty: a blank slot), its value 0 to 1 and its text.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceParam {
    pub name: String,
    pub value: f64,
    pub text: String,
}

/// A step of the grid as its value (`StepInfo::to_wire`'s 24 values): a note start, half a step long (the sequencer's
/// gate), at the velocity it plays (the beat louder), the library's defaults for the rest.
fn step_wire(beat: bool) -> String {
    format!("1 0 0 0.125 {} 0.0 1.0 0.0 0.0 0.0 0.0 0.0 1 1.0 1 0 1 1 1 1 0 0.0 0.0 0.0", if beat { "1.0" } else { "0.7" })
}

/// What the host reports: a snapshot of the Session.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    /// The Performance's parts, in order.
    pub tracks: Vec<Track>,
    /// The selected part's position (the part the controls follow). None while there are parts
    /// reports the first one selected: without a selected track the pads go dark.
    pub selected: Option<usize>,
    /// The library's track bank (its `bank track` command).
    pub track_offset: u32,
    pub playing: bool,
    pub tempo: f64,
    pub master_level: f64,
    pub master_pan: f64,
    pub can_undo: bool,
    pub can_redo: bool,
    /// The notes the selected part plays now, key and velocity (1 to 127): from the controller,
    /// and from its sequencer track. They light the pads.
    pub playing_notes: Vec<(u8, u8)>,
    /// Whether the controller wants a drum machine reported (its model setup).
    pub drum: bool,
    /// Counts the Performances loaded: another one reports everything again.
    pub performances: u64,
    /// The cursor clip, when the selected part has a sequencer track.
    pub clip: Option<Clip>,
    /// The cursor device, when the selected part has banks.
    pub device: Option<Device>,
    /// The step grids the controller asked for (its model setup's note clips): steps, rows, and the first step shown
    /// (the page the controller scrolled to).
    pub grids: Vec<(u16, u16, u32)>,
}

impl Default for Model {
    fn default() -> Self {
        Model {
            tracks: Vec::new(),
            selected: None,
            track_offset: 0,
            playing: false,
            tempo: 120.0,
            master_level: 1.0,
            master_pan: 0.0,
            can_undo: false,
            can_redo: false,
            playing_notes: Vec::new(),
            drum: true,
            performances: 0,
            clip: None,
            device: None,
            grids: Vec::new(),
        }
    }
}

/// A gain in decibels with one decimal, `-inf dB` for silence.
pub fn decibels(gain: f64) -> String {
    if gain > 0.0 {
        format!("{:.1} dB", 20.0 * gain.log10())
    } else {
        "-inf dB".to_owned()
    }
}

/// A pan as the Bitwig host writes it: `C`, or `L` or `R` with the percent.
pub fn pan_text(pan: f64) -> String {
    let percent = (pan.abs() * 100.0).round() as i64;
    if percent == 0 {
        "C".to_owned()
    } else {
        format!("{}{percent}", if pan < 0.0 { "L" } else { "R" })
    }
}

/// A part's color as a track's, by its position (parts have none of their own yet).
pub fn color(position: usize) -> String {
    const PALETTE: [[u8; 3]; 8] =
        [[255, 94, 94], [255, 165, 0], [240, 210, 0], [110, 210, 90], [60, 200, 200], [80, 140, 255], [170, 110, 255], [255, 100, 200]];
    let [r, g, b] = PALETTE.get(position % PALETTE.len()).copied().unwrap_or([200, 200, 200]);
    format!("{r} {g} {b}")
}

/// A note's name as Oscairn's pads show it (pads.cpp's noteName): `C4` is 60.
pub fn note_name(note: u8) -> String {
    const NAMES: [&str; 12] = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"];
    if note > 127 {
        return "–".to_owned();
    }
    format!("{}{}", NAMES.get(usize::from(note % 12)).copied().unwrap_or("?"), i32::from(note / 12) - 1)
}

/// What the host adds to the Session's state: the controller's view of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct View {
    /// The selected part's id (the part the controls follow), 0 for none.
    pub selected_part: u32,
    /// The library's track bank.
    pub track_offset: u32,
    /// The notes the selected part plays now from the controller and its sequencer, key and velocity.
    pub playing_notes: Vec<(u8, u8)>,
    /// False when the controller's model setup wants no drum machine.
    pub no_drum: bool,
    /// The Performances the host saw load: another one reports everything again.
    pub performances: u64,
    /// The pattern the controller chose to show (a launch or select), else the one playing.
    pub pattern: Option<u32>,
    /// The step grids the controller asked for, with the first step each shows.
    pub grids: Vec<(u16, u16, u32)>,
    /// The cursor device's page shown.
    pub page: usize,
}

/// The model of the Session as the library is told it: its parts as tracks, the master, the
/// transport and undo, with the host's view.
pub fn model(session: &crate::session::Session, view: &View) -> Model {
    use crate::session::InputKind;
    let parts = session.parts();
    let transport = session.transport_state();
    let (master_level, master_pan) = session.master();
    let (undo, redo) = session.history();
    let selected = parts.iter().position(|p| view.selected_part != 0 && p.id == view.selected_part).or(if parts.is_empty() { None } else { Some(0) });
    use super::sequencer;
    Model {
        tracks: parts
            .iter()
            .enumerate()
            .map(|(i, p)| Track {
                name: p.name.clone(),
                kind: match p.input.kind {
                    InputKind::Notes | InputKind::None => TrackKind::Instrument,
                    InputKind::Audio => TrackKind::Audio,
                    InputKind::Bus => TrackKind::Effect,
                },
                level: p.level,
                pan: p.pan,
                mute: p.mute,
                solo: p.solo,
                slots: sequencer::track_of(session, i)
                    .map_or_else(Vec::new, |t| sequencer::slots(session, t, transport.playing, selected == Some(i), view.pattern)),
            })
            .collect(),
        selected: parts.iter().position(|p| view.selected_part != 0 && p.id == view.selected_part),
        track_offset: view.track_offset,
        playing: transport.playing,
        tempo: transport.tempo,
        master_level,
        master_pan,
        can_undo: !undo.is_empty(),
        can_redo: !redo.is_empty(),
        playing_notes: view.playing_notes.clone(),
        drum: !view.no_drum,
        performances: view.performances,
        clip: selected.and_then(|i| sequencer::track_of(session, i)).map(|t| sequencer::clip(session, t, transport.playing, view.pattern)),
        device: selected.and_then(|i| parts.get(i)).and_then(|p| super::device::device(session, p.id, &p.name, view.page)),
        grids: view.grids.clone(),
    }
}

/// The reporter of one controller: the model reported in the Bitwig host's order.
#[derive(Debug, Default)]
pub struct ModelReporter {
    pub reporter: Reporter,
    /// The track whose playing notes were reported last: the library keeps one note cache, so a
    /// new selection's are reported again and the last one's cleared.
    cursor: Option<usize>,
    performances: u64,
    /// The grid steps reported on, by address: one gone is reported once as 0.
    grid: std::collections::BTreeSet<String>,
}

impl ModelReporter {
    /// The lines for `model` since the last report, empty when nothing changed. `now` is the host's
    /// clock, for the values reported again after a command.
    pub fn report(&mut self, model: &Model, now: Duration) -> String {
        let r = &mut self.reporter;
        r.due(now);
        if model.performances != self.performances {
            self.performances = model.performances;
            r.dump();
        }
        let selected = model.selected.filter(|s| *s < model.tracks.len()).or(if model.tracks.is_empty() { None } else { Some(0) });

        // BitwigModel.collect's order: the host's features first, the transport, the tracks (each
        // track's values, then the count, then the selection), the master, the project, the drum
        // machine. The features: valueInc alone (an encoder's turn as itself, `…/inc`, so a stepped
        // parameter moves whole steps: device::param_command); else the basic command forms and no
        // transport commands.
        r.put("/host/features", "valueInc");
        r.flag("/play", model.playing);
        r.flag("/record", false);
        r.flag("/repeat", false);
        r.number("/tempo", model.tempo);
        r.int("/numerator", 4);
        r.int("/denominator", 4);
        r.int("/track/offset", i64::from(model.track_offset));
        for (i, t) in model.tracks.iter().enumerate() {
            let p = format!("/track/{i}/");
            r.flag(&format!("{p}exists"), true);
            r.int(&format!("{p}number"), i as i64);
            r.put(&format!("{p}type"), t.kind.name());
            if Some(i) != selected {
                r.flag(&format!("{p}select"), false);
            }
            r.flag(&format!("{p}recarm"), false);
            r.flag(&format!("{p}monitor"), false);
            r.flag(&format!("{p}autoMonitor"), false);
            r.flag(&format!("{p}canHoldNotes"), t.kind == TrackKind::Instrument);
            r.flag(&format!("{p}canHoldAudio"), t.kind == TrackKind::Audio);
            r.put(&format!("{p}name"), &t.name);
            r.put(&format!("{p}color"), &color(i));
            r.flag(&format!("{p}mute"), t.mute);
            r.flag(&format!("{p}solo"), t.solo);
            r.flag(&format!("{p}active"), true);
            r.number(&format!("{p}volume"), t.level.clamp(0.0, 1.0));
            r.put(&format!("{p}volume/str"), &decibels(t.level));
            r.number(&format!("{p}pan"), (t.pan.clamp(-1.0, 1.0) + 1.0) / 2.0);
            r.put(&format!("{p}pan/str"), &pan_text(t.pan));
            r.int(&format!("{p}send/count"), 0);
            r.flag(&format!("{p}isStopped"), !model.playing);
            r.int(&format!("{p}slot/count"), t.slots.len() as i64);
            for (n, slot) in t.slots.iter().enumerate() {
                let sp = format!("{p}slot/{n}/");
                r.flag(&format!("{sp}exists"), true);
                r.flag(&format!("{sp}hasContent"), slot.has_content);
                r.put(&format!("{sp}name"), slot.name);
                r.put(&format!("{sp}color"), &color(i));
                r.flag(&format!("{sp}selected"), slot.selected);
                r.flag(&format!("{sp}playing"), slot.playing);
                r.flag(&format!("{sp}recording"), false);
                r.flag(&format!("{sp}playQueued"), slot.queued);
                r.flag(&format!("{sp}recQueued"), false);
                r.flag(&format!("{sp}stopQueued"), false);
            }
        }
        // A position that went with its part is no longer selected.
        let gone: Vec<String> = r
            .last
            .iter()
            .filter(|(a, v)| *v == "1" && a.ends_with("/select"))
            .filter(|(a, _)| {
                a.strip_prefix("/track/")
                    .and_then(|rest| rest.strip_suffix("/select"))
                    .and_then(|n| n.parse::<usize>().ok())
                    .is_some_and(|n| n >= model.tracks.len())
            })
            .map(|(a, _)| a.clone())
            .collect();
        for address in gone {
            r.flag(&address, false);
        }
        r.int("/track/count", model.tracks.len() as i64);
        if let Some(s) = selected {
            r.flag(&format!("/track/{s}/select"), true);
        }
        // The selected track's playing notes, as `channel:...:key:velocity` entries.
        if selected != self.cursor {
            if let Some(c) = self.cursor {
                r.put(&format!("/track/{c}/playingnotes"), "");
            }
            if let Some(s) = selected {
                r.forget(&format!("/track/{s}/playingnotes"));
            }
            self.cursor = selected;
        }
        if let Some(s) = selected {
            let mut notes: Vec<(u8, u8)> = model.playing_notes.iter().filter(|(k, _)| *k < 128).map(|&(k, v)| (k, v.clamp(1, 127))).collect();
            notes.sort_unstable();
            notes.dedup_by(|a, b| {
                a.0 == b.0 && {
                    b.1 = b.1.max(a.1);
                    true
                }
            });
            let text = notes.iter().map(|(k, v)| format!("0:0:0:0:0:{k}:{v}")).collect::<Vec<_>>().join(";");
            r.put(&format!("/track/{s}/playingnotes"), &text);
        }
        r.flag("/master/select", false);
        r.put("/master/name", "Master");
        r.put("/master/color", "200 200 200");
        r.flag("/master/mute", false);
        r.flag("/master/solo", false);
        r.flag("/master/active", true);
        r.number("/master/volume", model.master_level.clamp(0.0, 1.0));
        r.put("/master/volume/str", &decibels(model.master_level));
        r.number("/master/pan", (model.master_pan.clamp(-1.0, 1.0) + 1.0) / 2.0);
        r.put("/master/pan/str", &pan_text(model.master_pan));
        r.flag("/project/canUndo", model.can_undo);
        r.flag("/project/canRedo", model.can_redo);
        // The cursor device (step 4): the selected part's banks as eight parameter pages of eight.
        let device = model.device.as_ref();
        let exists = device.is_some();
        let name = device.map_or("", |d| d.name.as_str());
        r.int("/device/count", i64::from(exists));
        r.flag("/device/exists", exists);
        r.int("/device/position", if exists { 0 } else { -1 });
        r.put("/device/name", name);
        r.flag("/device/bypass", false);
        r.flag("/device/window", false);
        r.flag("/device/pinned", false);
        r.flag("/device/expand", false);
        for i in 1..=8 {
            let p = format!("/device/sibling/{i}/");
            let here = exists && i == 1;
            r.put(&format!("{p}name"), if here { name } else { "" });
            r.flag(&format!("{p}bypass"), false);
            r.int(&format!("{p}position"), if here { 0 } else { -1 });
            r.flag(&format!("{p}selected"), here);
        }
        let pages = device.map_or(&[][..], |d| d.pages.as_slice());
        for i in 0..super::device::PAGES * super::device::PER_PAGE {
            let p = format!("/device/param/{i}/");
            let param = pages.get(i / super::device::PER_PAGE).and_then(|page| page.params.get(i % super::device::PER_PAGE));
            let value = param.map_or(0.0, |x| x.value);
            r.put(&format!("{p}name"), param.map_or("", |x| x.name.as_str()));
            r.number(&format!("{p}value"), value);
            r.put(&format!("{p}value/str"), param.map_or("", |x| x.text.as_str()));
            r.int(&format!("{p}steps"), -1);
            r.number(&format!("{p}modulated"), value);
        }
        r.int("/device/param/count", (pages.len() * super::device::PER_PAGE) as i64);
        for (i, page) in pages.iter().enumerate() {
            r.put(&format!("/device/page/{i}/name"), &page.name);
        }
        r.int("/device/page/count", pages.len() as i64);
        r.int("/device/page/selected", device.map_or(-1, |d| d.page as i64));
        // The cursor clip (step 4): the sequencer track's shown pattern, on each grid the controller asked for.
        let clip = model.clip.as_ref();
        let length = clip.map_or(0, |c| c.length);
        r.flag("/clip/exists", clip.is_some());
        r.number("/clip/start", 0.0);
        r.number("/clip/end", f64::from(length) * 0.25);
        r.flag("/clip/loop", clip.is_some());
        r.number("/clip/loopStart", 0.0);
        r.number("/clip/loopLength", f64::from(length) * 0.25);
        r.flag("/clip/shuffle", false);
        r.number("/clip/accent", 0.0);
        r.flag("/clip/pinned", false);
        r.put("/clip/color", &if clip.is_some() { selected.map_or_else(|| "0 0 0".to_owned(), color) } else { "0 0 0".to_owned() });
        let mut steps = std::collections::BTreeSet::new();
        for &(cols, rows, offset) in &model.grids {
            let grid = format!("/clip/grid/{cols}x{rows}/");
            // The window of `cols` steps from `offset`: the playing step as its column there, -1 outside.
            let window = |x: i64| (x >= i64::from(offset) && x < i64::from(offset) + i64::from(cols)).then(|| x - i64::from(offset));
            r.int(&format!("{grid}playingStep"), clip.and_then(|c| window(i64::from(c.playing_step))).unwrap_or(-1));
            for &(x, note) in clip.map_or(&[][..], |c| c.steps.as_slice()) {
                if let (Some(column), true) = (window(i64::from(x)), u16::from(note) < rows) {
                    let address = format!("{grid}step/0/{column}/{note}");
                    r.put(&address, &step_wire(x % 4 == 0));
                    steps.insert(address);
                }
            }
        }
        for gone in self.grid.iter().filter(|a| !steps.contains(*a)) {
            r.put(gone, "0");
        }
        self.grid = steps;
        if model.drum {
            // The selected part's drum pads: every note, named, in its color. Which pad plays which
            // note is the library's key table.
            let exists = selected.is_some();
            r.flag("/drum/exists", exists);
            r.put("/drum/name", selected.and_then(|s| model.tracks.get(s)).map_or("", |t| t.name.as_str()));
            r.flag("/drum/bypass", false);
            r.flag("/drum/hasDrumPads", exists);
            r.flag("/drum/hasLayers", false);
            r.flag("/drum/hasMutedPads", false);
            r.flag("/drum/hasSoloedPads", false);
            let pad_color = selected.map_or_else(|| "0 0 0".to_owned(), color);
            for i in 0..DRUM_PADS {
                let p = format!("/drum/pad/{i}/");
                r.flag(&format!("{p}exists"), exists);
                r.flag(&format!("{p}select"), false);
                r.put(&format!("{p}name"), &if exists { note_name(i) } else { String::new() });
                r.put(&format!("{p}color"), &pad_color);
                r.flag(&format!("{p}mute"), false);
                r.flag(&format!("{p}solo"), false);
                r.flag(&format!("{p}active"), true);
            }
        }
        r.take()
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn two_parts() -> Model {
        Model {
            tracks: vec![
                Track { name: "Piano".into(), kind: TrackKind::Instrument, level: 1.0, pan: 0.0, mute: false, solo: false, slots: Vec::new() },
                Track { name: "Drums".into(), kind: TrackKind::Instrument, level: 0.5, pan: -0.25, mute: true, solo: false, slots: Vec::new() },
            ],
            selected: Some(1),
            ..Model::default()
        }
    }

    fn lines(text: &str) -> Vec<&str> {
        text.lines().collect()
    }

    #[test]
    fn the_first_report_is_everything_and_the_next_only_what_changed() {
        let mut m = ModelReporter::default();
        let model = two_parts();
        let first = m.report(&model, Duration::ZERO);
        assert!(first.starts_with("/host/features valueInc\n"), "the host's features first");
        for line in [
            "/track/1/name Drums",
            "/track/1/mute 1",
            "/track/1/volume 0.500000",
            "/track/1/volume/str -6.0 dB",
            "/track/1/pan 0.375000",
            "/track/1/pan/str L25",
            "/track/count 2",
            "/track/1/select 1",
            "/track/0/select 0",
            "/drum/pad/60/name C4",
            "/master/volume/str 0.0 dB",
        ] {
            assert!(lines(&first).contains(&line), "{line} in the first report");
        }
        assert_eq!(m.report(&model, Duration::ZERO), "", "nothing changed, nothing reported");
        let mut changed = model.clone();
        changed.tracks[0].level = 0.25;
        changed.playing = true;
        let next = m.report(&changed, Duration::ZERO);
        let mut got = lines(&next);
        got.sort_unstable();
        assert_eq!(got, vec!["/play 1", "/track/0/isStopped 0", "/track/0/volume 0.250000", "/track/0/volume/str -12.0 dB", "/track/1/isStopped 0"]);
    }

    #[test]
    fn a_track_is_reported_before_the_count_and_the_count_before_the_selection() {
        let report = ModelReporter::default().report(&two_parts(), Duration::ZERO);
        let at = |line: &str| report.lines().position(|l| l == line).unwrap_or_else(|| panic!("{line}"));
        assert!(at("/track/1/name Drums") < at("/track/count 2"));
        assert!(at("/track/count 2") < at("/track/1/select 1"));
    }

    #[test]
    fn a_dump_or_another_performance_reports_everything_again() {
        let mut m = ModelReporter::default();
        let model = two_parts();
        let first = m.report(&model, Duration::ZERO);
        m.reporter.dump();
        assert_eq!(m.report(&model, Duration::ZERO), first);
        let mut loaded = model.clone();
        loaded.performances += 1;
        assert_eq!(m.report(&loaded, Duration::ZERO), first);
    }

    #[test]
    fn a_value_a_command_set_is_reported_again_after_a_moment() {
        let mut m = ModelReporter::default();
        let model = two_parts();
        m.report(&model, Duration::ZERO);
        m.reporter.forget_later("/track/1/", Duration::from_millis(10) + REPORT_AGAIN);
        assert_eq!(m.report(&model, Duration::from_millis(100)), "", "not yet");
        let again = m.report(&model, Duration::from_millis(310));
        assert!(again.lines().all(|l| l.starts_with("/track/1/")) && again.contains("/track/1/volume 0.500000"), "{again}");
    }

    #[test]
    fn without_a_selection_the_first_part_is_selected_and_a_part_gone_is_unselected() {
        let mut m = ModelReporter::default();
        let mut model = two_parts();
        m.report(&model, Duration::ZERO);
        model.tracks.pop();
        model.selected = None;
        let report = m.report(&model, Duration::ZERO);
        assert!(report.contains("/track/1/select 0\n") && report.contains("/track/count 1\n") && report.contains("/track/0/select 1\n"), "{report}");
    }

    #[test]
    fn the_selected_parts_playing_notes_light_its_pads_and_a_new_selection_clears_the_last() {
        let mut m = ModelReporter::default();
        let mut model = two_parts();
        model.playing_notes = vec![(38, 90), (36, 127), (38, 100)];
        let report = m.report(&model, Duration::ZERO);
        assert!(report.contains("/track/1/playingnotes 0:0:0:0:0:36:127;0:0:0:0:0:38:100\n"), "sorted, one per key, its loudest: {report}");
        model.selected = Some(0);
        model.playing_notes.clear();
        let report = m.report(&model, Duration::ZERO);
        assert!(report.contains("/track/1/playingnotes \n") && report.contains("/track/0/playingnotes \n"), "{report}");
    }

    #[test]
    fn without_a_sequencer_there_are_no_slots_and_no_clip() {
        let mut model = two_parts();
        model.grids = vec![(16, 128, 0)];
        let report = ModelReporter::default().report(&model, Duration::ZERO);
        assert!(
            report.contains("/track/0/slot/count 0\n") && report.contains("/clip/exists 0\n") && report.contains("/clip/grid/16x128/playingStep -1\n"),
            "{report}"
        );
        assert!(!report.contains("/clip/grid/16x128/step/"), "no steps");
    }

    #[test]
    fn a_paged_grid_shows_its_window_and_the_playing_step_in_it() {
        let mut model = two_parts();
        model.grids = vec![(8, 128, 8)];
        model.clip = Some(Clip { length: 16, playing_step: 10, steps: vec![(0, 45), (12, 60)] });
        let report = ModelReporter::default().report(&model, Duration::ZERO);
        assert!(report.contains("/clip/grid/8x128/step/0/4/60 1 0 0 0.125 1.0 "), "step 13 is column 5 of the second page: {report}");
        assert!(!report.contains("/clip/grid/8x128/step/0/0/45"), "step 1 is on the first page");
        assert!(report.contains("/clip/grid/8x128/playingStep 2\n"), "step 11 plays: column 3");
        model.clip = Some(Clip { length: 16, playing_step: 3, steps: vec![] });
        let report = ModelReporter::default().report(&model, Duration::ZERO);
        assert!(report.contains("/clip/grid/8x128/playingStep -1\n"), "playing on the other page");
    }

    #[test]
    fn a_clip_is_reported_on_each_grid_asked_for_within_its_size() {
        let mut model = two_parts();
        model.grids = vec![(16, 128, 0), (8, 128, 0)];
        model.clip = Some(Clip { length: 16, playing_step: 3, steps: vec![(0, 45), (12, 60)] });
        let report = ModelReporter::default().report(&model, Duration::ZERO);
        assert!(report.contains("/clip/grid/16x128/step/0/12/60 1 0 0 0.125 1.0 "), "step 13, a beat, on the 16-step grid");
        assert!(report.contains("/clip/grid/8x128/step/0/0/45 ") && !report.contains("/clip/grid/8x128/step/0/12/"), "the 8-step grid takes its first 8 steps");
        assert!(report.contains("/clip/grid/16x128/playingStep 3\n") && report.contains("/clip/loopLength 4.000000\n"));
    }

    #[test]
    fn texts_as_the_bitwig_host_writes_them() {
        assert_eq!(decibels(0.0), "-inf dB");
        assert_eq!(decibels(1.0), "0.0 dB");
        assert_eq!((pan_text(0.0), pan_text(-1.0), pan_text(0.5)), ("C".into(), "L100".into(), "R50".into()));
        assert_eq!((note_name(60), note_name(61), note_name(0)), ("C4".into(), "C♯4".into(), "C-1".into()));
    }

    #[test]
    fn the_sessions_parts_master_and_undo_are_the_model() {
        let mut session = crate::session::Session::new(48000.0, 64).expect("session");
        let piano = session.add_part("Piano", crate::session::PartInput::default(), None).expect("part");
        let drums = session.add_part("Drums", crate::session::PartInput::default(), None).expect("part");
        session.set_part_level(drums, 0.5, true).expect("level");
        session.set_master(0.25, 0.5).expect("master");
        let m = model(&session, &View { selected_part: drums, ..View::default() });
        assert_eq!(m.tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Piano", "Drums"]);
        assert_eq!((m.tracks[1].level, m.tracks[1].mute, m.tracks[0].kind), (0.5, true, TrackKind::Instrument));
        assert_eq!((m.selected, m.master_level, m.master_pan, m.drum), (Some(1), 0.25, 0.5, true));
        assert_eq!(model(&session, &View { selected_part: piano, ..View::default() }).selected, Some(0));
        assert_eq!(model(&session, &View::default()).selected, None, "none selected: the reporter selects the first");
    }
}
