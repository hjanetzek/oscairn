// SPDX-License-Identifier: AGPL-3.0-or-later
//! Integration tests for host setters/callbacks, sample rate changes, placement policy, and `Graph::sounding`.

#![allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]

use oscairn_control::session::{
    AudioDevice, AudioDevices, AudioHost, AudioSetting, ControllerHost, ControllerProfile, HostError, Lamp, LampHost, Lamps, MidiPort, PlacementMode, PlacementPolicy,
};
use oscairn_control::{repository, JsonRpc, Session};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn call(rpc: &mut JsonRpc, session: &mut Session, method: &str, params: &str) -> String {
    let req = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{params}}}"#);
    rpc.dispatch(session, req.as_bytes()).unwrap_or_default()
}

struct StubAudio {
    state: AudioDevices,
}

impl AudioHost for StubAudio {
    fn devices(&mut self) -> Result<AudioDevices, HostError> {
        Ok(self.state.clone())
    }
    fn set(&mut self, setting: &AudioSetting) -> Result<AudioDevices, HostError> {
        if let Some(out) = &setting.output {
            if out == "missing" {
                return Err("no such output device".into());
            }
            if out == "unknown" {
                return Err(HostError::Invalid("No audio output is named unknown".into()));
            }
            self.state.output = out.clone();
        }
        if let Some(inp) = &setting.input {
            self.state.input = inp.clone();
        }
        if let Some(rate) = setting.sample_rate {
            self.state.sample_rate = rate;
        }
        if let Some(size) = setting.buffer_size {
            self.state.buffer_size = size;
        }
        self.state.source = "user".into();
        Ok(self.state.clone())
    }
}

struct StubControllers {
    ports: Vec<MidiPort>,
}

impl ControllerHost for StubControllers {
    fn list(&mut self) -> Result<Vec<MidiPort>, HostError> {
        Ok(self.ports.clone())
    }
    fn choose(&mut self, input: &str, profiles: Option<&[String]>) -> Result<Vec<MidiPort>, HostError> {
        if let Some(port) = self.ports.iter_mut().find(|p| p.name == input) {
            match profiles {
                Some(ids) => {
                    port.automatic = false;
                    port.chosen = ids.to_vec();
                    port.playing = ids.to_vec();
                }
                None => {
                    port.automatic = true;
                    port.chosen.clear();
                }
            }
        }
        Ok(self.ports.clone())
    }
    fn ignore(&mut self, input: &str, ignored: bool) -> Result<Vec<MidiPort>, HostError> {
        if let Some(port) = self.ports.iter_mut().find(|p| p.name == input) {
            port.ignored = ignored;
        }
        Ok(self.ports.clone())
    }
}

struct StubLamps;

impl LampHost for StubLamps {
    fn set_lamps(&mut self, lamps: &[Lamp]) -> Result<Lamps, String> {
        let mut unknown = Vec::new();
        let mut sent = 0u32;
        for l in lamps {
            if l.control == "play" {
                sent += 1;
            } else {
                unknown.push(l.control.clone());
            }
        }
        Ok(Lamps { supported: true, sent, unknown })
    }
}

#[test]
fn audio_host_unblocks_rpc_and_clears_back_to_32005() {
    let mut session = Session::new(48_000.0, 128).unwrap();
    let mut rpc = JsonRpc::new();

    let err_list = call(&mut rpc, &mut session, "audio.devices", "{}");
    assert!(err_list.contains("-32005"), "expected -32005, got {err_list}");
    assert!(err_list.contains("This engine has no audio device to choose"));

    let err_set = call(&mut rpc, &mut session, "audio.set", r#"{"sampleRate":96000}"#);
    assert!(err_set.contains("-32005"), "expected -32005, got {err_set}");

    session.set_audio_host(Some(Box::new(StubAudio {
        state: AudioDevices {
            outputs: vec![AudioDevice { name: "Main".into(), sample_rates: vec![48_000.0, 96_000.0], buffer_sizes: vec![64, 128] }],
            inputs: vec![],
            output: "Main".into(),
            input: String::new(),
            sample_rate: 48_000.0,
            buffer_size: 128,
            source: "default".into(),
            notice: String::new(),
            fixed: false,
        },
    })));

    let listed = call(&mut rpc, &mut session, "audio.devices", "{}");
    assert!(listed.contains(r#""output":"Main""#), "got {listed}");
    assert!(listed.contains(r#""sampleRate":48000"#), "got {listed}");
    assert!(listed.contains(r#""bufferSize":128"#), "got {listed}");
    assert!(listed.contains(r#""fixed":false"#), "got {listed}");

    let updated = call(&mut rpc, &mut session, "audio.set", r#"{"sampleRate":96000,"bufferSize":64}"#);
    assert!(updated.contains(r#""sampleRate":96000"#), "got {updated}");
    assert!(updated.contains(r#""bufferSize":64"#), "got {updated}");
    assert!(updated.contains(r#""source":"user""#), "got {updated}");

    let failed = call(&mut rpc, &mut session, "audio.set", r#"{"output":"missing"}"#);
    assert!(failed.contains("-32005"), "got {failed}");
    assert!(failed.contains("no such output device"), "got {failed}");
    let refused = call(&mut rpc, &mut session, "audio.set", r#"{"output":"unknown"}"#);
    assert!(refused.contains("-32602") && refused.contains("No audio output is named unknown"), "got {refused}");

    session.set_audio_host(None);
    let cleared = call(&mut rpc, &mut session, "audio.devices", "{}");
    assert!(cleared.contains("-32005"), "got {cleared}");
}

#[test]
fn controller_and_lamp_hosts_delegate() {
    let mut session = Session::new(48_000.0, 128).unwrap();
    let mut rpc = JsonRpc::new();

    assert!(call(&mut rpc, &mut session, "controllers.inputs", "{}").contains("-32005"));
    assert_eq!(session.set_lamps(&[]).unwrap(), Lamps::default());

    session.set_controller_host(Some(Box::new(StubControllers {
        ports: vec![MidiPort {
            name: "KeyLab".into(),
            profiles: vec![ControllerProfile { id: "kl".into(), name: "KeyLab 61".into() }],
            automatic: true,
            chosen: vec![],
            playing: vec!["kl".into()],
            use_kind: "controller".into(),
            ignored: false,
        }],
    })));
    session.set_lamp_host(Some(Box::new(StubLamps)));

    let listed = call(&mut rpc, &mut session, "controllers.inputs", "{}");
    assert!(listed.contains(r#""name":"KeyLab""#), "got {listed}");
    let chosen = call(&mut rpc, &mut session, "controllers.choose", r#"{"input":"KeyLab","profiles":["kl"]}"#);
    assert!(chosen.contains(r#""automatic":false"#), "got {chosen}");
    let ignored = call(&mut rpc, &mut session, "controllers.ignore", r#"{"input":"KeyLab","ignored":true}"#);
    assert!(ignored.contains(r#""ignored":true"#), "got {ignored}");

    let lamps = session
        .set_lamps(&[Lamp { control: "play".into(), on: true, ..Lamp::default() }, Lamp { control: "nope".into(), on: true, ..Lamp::default() }])
        .unwrap();
    assert_eq!(lamps, Lamps { supported: true, sent: 1, unknown: vec!["nope".into()] });
}

#[test]
fn sample_rate_validation_and_transport_sync() {
    let mut session = Session::new(48_000.0, 128).unwrap();
    assert_eq!(session.sample_rate(), 48_000.0);
    for bad in [0.0, -44_100.0, f64::NAN, f64::INFINITY] {
        assert!(session.set_sample_rate(bad).is_err(), "expected {bad} rejected");
    }
    assert_eq!(session.sample_rate(), 48_000.0);

    let mut audio = session.take_audio().unwrap();
    session.set_playing(true);
    session.set_tempo(120.0).unwrap();
    let mut left = [0.0f32; 128];
    let mut right = [0.0f32; 128];
    // 187.5 blocks of 128 frames = 24000 frames = 0.5 s = 1.0 beat at 120 BPM. Run 187 blocks then change rate.
    for _ in 0..187 {
        let outs = [left.as_mut_ptr(), right.as_mut_ptr()];
        assert!(audio.process(&outs, 128));
    }
    let beat_before = session.transport_state().beat;

    session.set_sample_rate(96_000.0).unwrap();
    assert_eq!(session.sample_rate(), 96_000.0);
    assert_eq!(session.graph().rate(), 96_000.0);

    // One block at 96 kHz advances ~0.00267 beats from beat_before (not doubled or halved).
    let outs = [left.as_mut_ptr(), right.as_mut_ptr()];
    assert!(audio.process(&outs, 128));
    let beat_after = session.transport_state().beat;
    let delta = beat_after - beat_before;
    assert!((delta - (128.0 / 96_000.0 * 2.0)).abs() < 0.01, "beat jumped: before={beat_before}, after={beat_after}");
}

#[test]
fn bundled_plugins_sounding_placement_and_callbacks() {
    let mut session = Session::new(48_000.0, 128).unwrap();
    assert!(session.bundled_plugins().is_empty());
    let paths = vec![PathBuf::from("/opt/oscairn/plugins"), PathBuf::from("/usr/lib/clap")];
    session.set_bundled_plugins(paths.clone());
    assert_eq!(session.bundled_plugins(), paths.as_slice());

    // Absent node returns u32::MAX, matching C++ Graph::sounding.
    assert_eq!(session.graph().sounding(999), u32::MAX);

    let mut policy = PlacementPolicy::default();
    assert!(!policy.uses_worker("clap", "org.example.synth"));
    policy.worker = "/usr/bin/oscairn-plugin-worker".into();
    policy.standard = PlacementMode::Worker;
    policy.plugins.insert("org.example.local".into(), PlacementMode::Engine);
    policy.own_host.insert("com.vendor.*".into());
    assert!(policy.uses_worker("clap", "org.example.synth"));
    assert!(!policy.uses_worker("clap", "org.example.local"));
    assert!(!policy.uses_worker("lv2", "org.example.synth"));
    assert!(policy.is_own_host("com.vendor.piano"));
    assert!(!policy.is_own_host("org.other.piano"));
    session.set_placement_policy(policy.clone());
    assert_eq!(session.placement_policy(), policy);

    let seen = Arc::new(AtomicBool::new(false));
    let flag = seen.clone();
    session.on_app_running(Some(Box::new(move |id| {
        flag.store(id == "com.example.app", Ordering::SeqCst);
        false
    })));
    session.on_app_running(None);
    assert!(!seen.load(Ordering::SeqCst));

    // repository::set_transport is re-exported at crate root and accepts/clears a transport.
    repository::set_transport(Some(Arc::new(|_url, _from, _sink| Ok(200))));
    repository::set_transport(None);
}
