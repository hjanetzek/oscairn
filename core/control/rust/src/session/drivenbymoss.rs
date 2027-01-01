// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC drivenbymoss (draft): the Session's side of the DrivenByMoss host (crate::drivenbymoss::host).

use std::path::PathBuf;
use std::time::Instant;

use super::Session;
use crate::drivenbymoss::host::MidiOut;

impl Session {
    /// A controller message for a DrivenByMoss controller, if one is bound to its input.
    pub(super) fn drivenbymoss_midi(&mut self, source: u8, bytes: &[u8]) -> bool {
        let Some(input) = self.midi_inputs.iter().find(|i| i.source == source).map(|i| i.name.clone()) else { return false };
        let mut host = std::mem::take(&mut self.drivenbymoss);
        let taken = host.midi(self, &input, bytes);
        self.drivenbymoss = host;
        taken
    }

    /// The DrivenByMoss controllers' tick.
    pub(super) fn service_drivenbymoss(&mut self, now: Instant) {
        let mut host = std::mem::take(&mut self.drivenbymoss);
        host.service(self, now);
        self.drivenbymoss = host;
    }

    /// Where the DrivenByMoss controllers' MIDI goes: the output's name and the message. Control thread.
    pub fn set_drivenbymoss_output(&mut self, output: Option<MidiOut>) {
        self.drivenbymoss.set_output(output);
    }

    /// Switches the DrivenByMoss controllers on or off (default: `OSCAIRN_DRIVENBYMOSS`), and
    /// their looking for USB controllers (default on), their configuration files in `config_dir`
    /// (default: `drivenbymoss` in the data home).
    pub fn configure_drivenbymoss(&mut self, enabled: bool, usb: bool, config_dir: Option<PathBuf>) {
        self.drivenbymoss.configure(enabled, usb, config_dir);
        self.drivenbymoss.bind(&self.midi_inputs);
        self.apply_ignored();
    }

    /// The MIDI ports the host must not open (by the start of their names): those of devices a
    /// DrivenByMoss controller drives over USB.
    pub fn drivenbymoss_claimed_ports(&self) -> Vec<String> {
        self.drivenbymoss.claimed_ports()
    }

    /// A node's plugin id (its descriptor's), for finding the step sequencer behind a part.
    pub fn node_plugin_id(&self, node: u32) -> Option<String> {
        self.graph.node(node).map(|n| n.host.descriptor(|d| d.id.to_string_lossy().into_owned()))
    }

    /// A control's value (0 to 1) played from a controller's knob, as a panel knob of its bank plays it.
    pub fn drivenbymoss_play_control(&mut self, id: u32, value: f64) -> Result<(), String> {
        self.play_macro(id, value, true)
    }

    /// How often the DrivenByMoss host looked for USB controllers (diagnostics: once a second at most).
    pub fn drivenbymoss_usb_scans(&self) -> u64 {
        self.drivenbymoss.usb_scans()
    }

    /// The inputs a DrivenByMoss controller is bound to.
    pub fn drivenbymoss_inputs(&self) -> Vec<String> {
        self.drivenbymoss.inputs()
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::*;
    use crate::session::{EndpointKind, MidiEndpoint, PartInput};

    const INPUT: &str = "Maschine MK2 In ";
    const SOURCE: u8 = 3;

    /// The MIDI sent, by the output's name.
    type Sent = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    /// A Session of two parts with a Maschine Mk2 on input 3, its MIDI out kept.
    fn mk2() -> (Session, Sent, PathBuf) {
        let mut session = Session::new(48000.0, 64).expect("session");
        session.add_part("Piano", PartInput::default(), None).expect("part");
        session.add_part("Drums", PartInput::default(), None).expect("part");
        let dir = std::env::temp_dir().join(format!("oscairn-dbm-session-{}", std::process::id()));
        let sent = Arc::new(Mutex::new(Vec::new()));
        let kept = sent.clone();
        session.set_drivenbymoss_output(Some(Box::new(move |output: &str, bytes: &[u8]| kept.lock().expect("sent").push((output.to_owned(), bytes.to_vec())))));
        session.configure_drivenbymoss(true, false, Some(dir.clone()));
        session.set_midi_inputs(vec![MidiEndpoint { kind: EndpointKind::Usb, source: SOURCE, name: INPUT.into(), port: 0 }]);
        (session, sent, dir)
    }

    /// Runs the controllers' ticks from `from` for `ms`, each answered before the next.
    fn run(session: &mut Session, from: Instant, ms: u64) {
        for t in (0..ms).step_by(5) {
            session.service_drivenbymoss(from + Duration::from_millis(t));
            let mut host = std::mem::take(&mut session.drivenbymoss);
            assert!(host.sync(session, Duration::from_secs(5)), "the library answers");
            session.drivenbymoss = host;
        }
    }

    #[test]
    fn a_maschine_on_the_session_lights_its_leds_plays_its_pads_and_selects_parts() {
        let (mut session, sent, dir) = mk2();
        assert_eq!(session.drivenbymoss_inputs(), vec![INPUT.to_owned()]);
        assert_ne!(session.ignored_sources() & 1 << SOURCE, 0, "the parts do not play its raw messages");
        let start = Instant::now();
        run(&mut session, start, 2000);
        assert!(session.drivenbymoss.failures().is_empty(), "{:?}", session.drivenbymoss.failures());
        assert!(sent.lock().expect("sent").iter().any(|(out, bytes)| out == "Maschine MK2 Out" && bytes.len() == 3), "LEDs to its output");

        // A pad: through the note input, released where it went.
        assert!(session.drivenbymoss_midi(SOURCE, &[0x90, 36, 100]));
        assert_eq!(session.drivenbymoss.playing_notes(INPUT).len(), 1, "the pad plays a note");
        assert!(session.drivenbymoss_midi(SOURCE, &[0x80, 36, 0]));
        assert!(session.drivenbymoss.playing_notes(INPUT).is_empty(), "and its release ends it");

        // Group B: the second part is the one the controls follow.
        let drums = session.parts()[1].id;
        assert!(session.drivenbymoss_midi(SOURCE, &[0xB0, 101, 127]));
        assert!(session.drivenbymoss_midi(SOURCE, &[0xB0, 101, 0]));
        run(&mut session, start + Duration::from_millis(2000), 100);
        assert_eq!(session.control_part(), drums);

        // Its input gone: the controller is let go, and the parts play the input again.
        session.set_midi_inputs(Vec::new());
        assert!(session.drivenbymoss_inputs().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn switched_off_no_input_is_bound() {
        let mut session = Session::new(48000.0, 64).expect("session");
        session.configure_drivenbymoss(false, false, None);
        session.set_midi_inputs(vec![MidiEndpoint { kind: EndpointKind::Usb, source: SOURCE, name: INPUT.into(), port: 0 }]);
        assert!(session.drivenbymoss_inputs().is_empty());
        assert_eq!(session.ignored_sources(), 0);
        assert!(!session.drivenbymoss_midi(SOURCE, &[0x90, 36, 100]));
    }
}
