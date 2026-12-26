// SPDX-License-Identifier: AGPL-3.0-or-later
//! The cursor device as DrivenByMoss sees it (RFC drivenbymoss (draft), "The model", step 4): the selected part's banks
//! as the controller-mapping service pages a knob row eight wide (Assign from its Sound's controls, then the role banks,
//! then its effects) as the device's parameter pages, eight parameters each. A knob plays what a panel knob of that bank
//! plays: a plugin parameter, a control, the part's level or mute.

use drivenbymoss::protocol::ValueOp;

use super::report::{decibels, Device, DevicePage, DeviceParam};
use crate::session::{Assignment, AssignmentKind, Session};

/// The pages reported, and the parameters on each.
pub const PAGES: usize = 8;
pub const PER_PAGE: usize = 8;

/// A bank's name with ASCII dashes ("Assign 1-8"): the controllers' displays have no others.
fn plain_dashes(text: &str) -> String {
    text.replace(['–', '—'], "-")
}

/// What a slot plays as the library's parameter sees it: 0 to 1.
fn slot_value(session: &Session, a: &Assignment) -> f64 {
    match a.kind {
        AssignmentKind::Parameter => {
            let (Ok(info), Ok(v)) = (session.find_parameter(a.node, a.param), session.parameter(a.node, a.param)) else { return 0.0 };
            if info.maximum > info.minimum {
                ((v - info.minimum) / (info.maximum - info.minimum)).clamp(0.0, 1.0)
            } else {
                0.0
            }
        }
        AssignmentKind::Control => session.live_values().0.iter().find(|(id, _)| *id == a.id).map_or(0.0, |(_, v)| *v),
        AssignmentKind::PartLevel => session.parts().iter().find(|p| p.id == a.id).map_or(0.0, |p| p.level.clamp(0.0, 1.0)),
        AssignmentKind::PartMute => session.parts().iter().find(|p| p.id == a.id).map_or(0.0, |p| if p.mute { 1.0 } else { 0.0 }),
        _ => 0.0,
    }
}

fn slot_text(session: &Session, a: &Assignment, v: f64) -> String {
    match a.kind {
        AssignmentKind::Parameter => session.parameter(a.node, a.param).and_then(|value| session.parameter_text(a.node, a.param, value)).unwrap_or_default(),
        AssignmentKind::PartLevel => decibels(v),
        AssignmentKind::PartMute => if v >= 0.5 { "Muted" } else { "On" }.to_owned(),
        AssignmentKind::None => String::new(),
        _ => format!("{} %", (v * 100.0).round() as i64),
    }
}

/// The banks of the part `part` (its id) as pages, at most [`PAGES`].
fn banks(session: &Session, part: u32) -> Vec<(String, Vec<(Assignment, String)>)> {
    let mut banks = session.knob_bank_pages(part, PER_PAGE as u32);
    banks.truncate(PAGES);
    banks
}

/// The part's cursor device: its name, its banks as pages, `page` the one shown (clamped). None: the part has no bank.
pub fn device(session: &Session, part: u32, name: &str, page: usize) -> Option<Device> {
    let banks = banks(session, part);
    if banks.is_empty() {
        return None;
    }
    let pages = banks
        .iter()
        .map(|(bank, slots)| DevicePage {
            name: plain_dashes(bank),
            params: slots
                .iter()
                .map(|(a, label)| {
                    // A parameter by its own name ("Brightness", not "basic: Brightness"): the displays are narrow.
                    let name = match a.kind {
                        AssignmentKind::None => String::new(),
                        AssignmentKind::Parameter => {
                            session.find_parameter(a.node, a.param).map_or_else(|_| label.clone(), |p| p.name.to_string_lossy().into_owned())
                        }
                        _ => label.clone(),
                    };
                    let value = slot_value(session, a);
                    DeviceParam { name: plain_dashes(&name), value, text: slot_text(session, a, value) }
                })
                .collect(),
        })
        .collect::<Vec<_>>();
    let page = page.min(pages.len() - 1);
    Some(Device { name: name.to_owned(), pages, page })
}

/// A knob of the device (`index`: its page times [`PER_PAGE`] plus its place) moved: what its slot plays set as a panel
/// knob of that bank sets it. None: no such knob, or an operation the host does not take; a blank slot takes it and
/// plays nothing.
pub fn param_command(session: &mut Session, part: u32, index: i32, op: &ValueOp) -> Option<()> {
    let index = usize::try_from(index).ok().filter(|i| *i < PAGES * PER_PAGE)?;
    let banks = banks(session, part);
    let Some((a, _)) = banks.get(index / PER_PAGE).and_then(|(_, slots)| slots.get(index % PER_PAGE)).cloned() else { return Some(()) };
    let current = slot_value(session, &a);
    let v = match op {
        ValueOp::Set(v) | ValueOp::Immediately(v) => *v,
        // A stepped parameter moves whole steps, as Oscairn's own mapping (ControllerMapping::play): one a detent
        // (1/127), at least one a change, so a small turn still reaches the next choice and a switch flips.
        ValueOp::Inc(d) => match steps(session, &a) {
            Some(n) if *d != 0.0 => {
                let by = (d.abs() * 127.0).round().max(1.0).copysign(*d);
                ((current * n).round() + by).clamp(0.0, n) / n
            }
            _ => current + d,
        },
        ValueOp::Reset => match a.kind {
            AssignmentKind::Parameter => {
                let info = session.find_parameter(a.node, a.param).ok()?;
                if info.maximum > info.minimum {
                    (info.default_value - info.minimum) / (info.maximum - info.minimum)
                } else {
                    0.0
                }
            }
            _ => 0.0,
        },
        ValueOp::Touch(_) | ValueOp::Indicate(_) => return Some(()),
    };
    if !v.is_finite() {
        return None;
    }
    let v = v.clamp(0.0, 1.0);
    let _ = match a.kind {
        AssignmentKind::Parameter => {
            let info = session.find_parameter(a.node, a.param).ok()?;
            let plain = info.minimum + v * (info.maximum - info.minimum);
            // A stepped parameter (a switch, a note, a channel) to its nearest step: the plugin would cut the rest off, so
            // a switch only came on at the knob's top.
            let plain = if info.flags & clap_sys::ext::params::CLAP_PARAM_IS_STEPPED != 0 { plain.round() } else { plain };
            session.set_parameter(a.node, a.param, plain).map(|_| ())
        }
        AssignmentKind::Control => session.drivenbymoss_play_control(a.id, v),
        AssignmentKind::PartLevel => match session.parts().iter().find(|p| p.id == a.id).map(|p| p.mute) {
            Some(mute) => session.set_part_level(a.id, v, mute),
            None => Ok(()),
        },
        AssignmentKind::PartMute => match session.parts().iter().find(|p| p.id == a.id).map(|p| p.level) {
            Some(level) => session.set_part_level(a.id, level, v >= 0.5),
            None => Ok(()),
        },
        _ => Ok(()),
    };
    Some(())
}

/// A stepped parameter's number of steps (its maximum less its minimum); None for any other slot.
fn steps(session: &Session, a: &Assignment) -> Option<f64> {
    if a.kind != AssignmentKind::Parameter {
        return None;
    }
    let info = session.find_parameter(a.node, a.param).ok()?;
    let n = info.maximum - info.minimum;
    (info.flags & clap_sys::ext::params::CLAP_PARAM_IS_STEPPED != 0 && n >= 1.0).then_some(n)
}

/// The number of pages the part's device has.
pub fn page_count(session: &Session, part: u32) -> usize {
    banks(session, part).len()
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::drivenbymoss::report::{self, Model, ModelReporter, Track, TrackKind};
    use std::time::Duration;

    /// A Session whose one part plays the Basic Synth (OSCAIRN_TEST_PLUGIN); None without it.
    fn synth() -> Option<(Session, u32)> {
        let path = std::env::var("OSCAIRN_TEST_PLUGIN").ok().filter(|p| !p.is_empty())?;
        let mut session = Session::new(48000.0, 256).expect("session");
        let node = session.add("synth", &path, "").expect("the synth");
        let part = session.add_part("Synth", Default::default(), None).expect("part");
        session.insert_into_part(part, 0, node, Default::default()).expect("in the part");
        session.commit().expect("commit");
        Some((session, part))
    }

    /// A Session whose one part plays the step sequencer (OSCAIRN_TEST_SEQUENCER); None without it.
    fn sequencer() -> Option<(Session, u32)> {
        let path = std::env::var("OSCAIRN_TEST_SEQUENCER").ok().filter(|p| !p.is_empty())?;
        let mut session = Session::new(48000.0, 256).expect("session");
        let node = session.add("seq", &path, "org.oscairn.step-sequencer").expect("the step sequencer");
        let part = session.add_part("Sequencer", Default::default(), None).expect("part");
        session.insert_into_part(part, 0, node, Default::default()).expect("in the part");
        session.commit().expect("commit");
        Some((session, part))
    }

    /// A parameter slot of the part's banks, one whose range is not 0 to 1 if there is one (a knob's value is scaled to
    /// it): its knob index and assignment.
    fn first_parameter(session: &Session, part: u32) -> Option<(i32, Assignment)> {
        let all: Vec<(i32, Assignment)> = banks(session, part)
            .iter()
            .enumerate()
            .flat_map(|(page, (_, slots))| {
                slots.iter().enumerate().filter(|(_, (a, _))| a.kind == AssignmentKind::Parameter).map(move |(k, (a, _))| ((page * PER_PAGE + k) as i32, *a))
            })
            .collect();
        let scaled = |a: &Assignment| session.find_parameter(a.node, a.param).is_ok_and(|p| p.minimum != 0.0 || p.maximum != 1.0);
        all.iter().find(|(_, a)| scaled(a)).or(all.first()).copied()
    }

    #[test]
    fn a_parts_banks_are_the_devices_pages_and_a_knob_sets_its_parameter() {
        let Some((mut session, part)) = synth() else { return };
        let shown = device(&session, part, "Synth", 0).expect("the synth's banks make a device");
        assert!(!shown.pages.is_empty() && shown.pages.len() <= PAGES);
        assert!(shown.pages.iter().all(|p| p.params.len() <= PER_PAGE && !p.name.contains('–')), "pages of eight, plain dashes");
        let (index, a) = first_parameter(&session, part).expect("a parameter on a page");
        let info = session.find_parameter(a.node, a.param).expect("its info");
        param_command(&mut session, part, index, &ValueOp::Set(1.0)).expect("taken");
        assert_eq!(session.parameter(a.node, a.param).unwrap(), info.maximum, "the knob at its top: the parameter's maximum");
        param_command(&mut session, part, index, &ValueOp::Set(0.25)).expect("taken");
        let quarter = info.minimum + 0.25 * (info.maximum - info.minimum);
        let stepped = info.flags & clap_sys::ext::params::CLAP_PARAM_IS_STEPPED != 0;
        let v = session.parameter(a.node, a.param).unwrap();
        assert!(
            if stepped { (v - quarter).abs() <= 0.5 } else { (v - quarter).abs() < 1e-9 },
            "a quarter of the knob: a quarter of its range ({v}, {quarter})"
        );
        param_command(&mut session, part, index, &ValueOp::Reset).expect("taken");
        assert!((session.parameter(a.node, a.param).unwrap() - info.default_value).abs() < 1e-9, "reset: its default");
        let shown = device(&session, part, "Synth", usize::MAX).expect("device");
        assert_eq!(shown.page, shown.pages.len() - 1, "a page past the last shows the last");
        assert_eq!(param_command(&mut session, part, (PAGES * PER_PAGE) as i32, &ValueOp::Set(0.5)), None, "no knob past the eighth page");
    }

    #[test]
    fn a_knob_on_a_stepped_parameter_goes_to_the_nearest_step() {
        // The step sequencer's own part: its role banks hold its steps, each step's on a stepped 0-or-1.
        let Some((mut session, part)) = sequencer() else { return };
        let switch = banks(&session, part).iter().enumerate().find_map(|(page, (_, slots))| {
            slots.iter().enumerate().find_map(|(k, (a, _))| {
                let info = session.find_parameter(a.node, a.param).ok()?;
                let stepped = info.flags & clap_sys::ext::params::CLAP_PARAM_IS_STEPPED != 0;
                (a.kind == AssignmentKind::Parameter && stepped && info.minimum == 0.0 && info.maximum == 1.0).then_some(((page * PER_PAGE + k) as i32, *a))
            })
        });
        let Some((index, a)) = switch else { panic!("a stepped switch on the sequencer's pages") };
        param_command(&mut session, part, index, &ValueOp::Set(0.0)).expect("taken");
        param_command(&mut session, part, index, &ValueOp::Set(0.6)).expect("taken");
        assert_eq!(session.parameter(a.node, a.param).unwrap(), 1.0, "past the middle: on");
        param_command(&mut session, part, index, &ValueOp::Set(0.4)).expect("taken");
        assert_eq!(session.parameter(a.node, a.param).unwrap(), 0.0, "below it: off");
        // An encoder (valueInc): a detent is a whole step, the smallest turn too, clamped to the ends.
        param_command(&mut session, part, index, &ValueOp::Inc(1.0 / 128.0)).expect("taken");
        assert_eq!(session.parameter(a.node, a.param).unwrap(), 1.0, "a detent right: on");
        param_command(&mut session, part, index, &ValueOp::Inc(1.0 / 128.0)).expect("taken");
        assert_eq!(session.parameter(a.node, a.param).unwrap(), 1.0, "past its end: still on");
        param_command(&mut session, part, index, &ValueOp::Inc(-0.001)).expect("taken");
        assert_eq!(session.parameter(a.node, a.param).unwrap(), 0.0, "the smallest turn left: off");
    }

    #[test]
    fn an_encoder_steps_a_stepped_parameter_by_its_detents() {
        // The step sequencer's step notes: stepped, 0 to 127.
        let Some((mut session, part)) = sequencer() else { return };
        let many = banks(&session, part).iter().enumerate().find_map(|(page, (_, slots))| {
            slots.iter().enumerate().find_map(|(k, (a, _))| {
                let n = steps(&session, a)?;
                (n >= 3.0).then_some(((page * PER_PAGE + k) as i32, *a, n))
            })
        });
        let Some((index, a, n)) = many else { panic!("a step's note on the sequencer's pages") };
        let minimum = session.find_parameter(a.node, a.param).expect("its info").minimum;
        param_command(&mut session, part, index, &ValueOp::Set(0.0)).expect("taken");
        param_command(&mut session, part, index, &ValueOp::Inc(2.0 / 127.0)).expect("taken");
        assert_eq!(session.parameter(a.node, a.param).unwrap(), minimum + 2.0, "an accelerated turn of two detents: two steps");
        param_command(&mut session, part, index, &ValueOp::Inc(-10.0)).expect("taken");
        assert_eq!(session.parameter(a.node, a.param).unwrap(), minimum, "clamped to its start ({n} steps)");
    }

    #[test]
    fn the_device_is_reported_with_its_pages_and_parameters() {
        let mut model = Model {
            tracks: vec![Track { name: "Synth".into(), kind: TrackKind::Instrument, level: 1.0, pan: 0.0, mute: false, solo: false, slots: Vec::new() }],
            selected: Some(0),
            ..Model::default()
        };
        let param = |name: &str, value: f64, text: &str| report::DeviceParam { name: name.into(), value, text: text.into() };
        model.device = Some(Device {
            name: "Synth".into(),
            pages: vec![
                DevicePage { name: "Assign 1-8".into(), params: vec![param("Cutoff", 0.25, "1.2 kHz"), param("", 0.0, "")] },
                DevicePage { name: "Filter".into(), params: vec![param("Resonance", 0.5, "50 %")] },
            ],
            page: 1,
        });
        let report = ModelReporter::default().report(&model, Duration::ZERO);
        for line in [
            "/device/exists 1",
            "/device/name Synth",
            "/device/param/0/name Cutoff",
            "/device/param/0/value 0.250000",
            "/device/param/0/value/str 1.2 kHz",
            "/device/param/8/name Resonance",
            "/device/page/1/name Filter",
            "/device/page/count 2",
            "/device/page/selected 1",
            "/device/param/count 16",
            "/device/sibling/1/selected 1",
        ] {
            assert!(report.lines().any(|l| l == line), "{line} in the report");
        }
        model.device = None;
        let report = ModelReporter::default().report(&model, Duration::ZERO);
        assert!(report.contains("/device/exists 0\n") && report.contains("/device/page/selected -1\n"), "no banks, no device");
    }
}
