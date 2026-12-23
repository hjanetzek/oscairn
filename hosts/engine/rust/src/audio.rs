// SPDX-License-Identifier: AGPL-3.0-or-later
//! The null device playing the Session (AudioEngine's constructor and callback, as `--audio null` runs them).

use oscairn_audio_host::channel_map::{AudioConfiguration, ChannelMap, ChannelMapError, MAX_AUDIO_CHANNELS};
use oscairn_audio_host::null_backend::{AudioSink, Device, NullBackend, NullStream, StreamInfo, StreamRequest};
use oscairn_control::session::{HostAudio, Session, SessionAudio};
use oscairn_engine_core::graph::Port;
use oscairn_engine_core::process::steady_ns;
use std::cell::UnsafeCell;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

/// AudioEngine::maxFrames: a longer callback is played in blocks of this.
const MAX_FRAMES: u32 = 512;
/// OSCAIRN_AUDIO_BUFFER_FRAMES's default.
const BUFFER_FRAMES: u32 = 128;
/// realtime.h's mixingReserve: the part of a callback no worker is waited for in.
const MIXING_RESERVE: f64 = 0.15;
const CHANNELS: usize = MAX_AUDIO_CHANNELS as usize;

/// A stream not started yet, and what it plays.
pub struct Output {
    stream: NullStream,
    info: StreamInfo,
    counters: Arc<Counters>,
}

/// What the callback tells the control thread.
#[derive(Default)]
struct Counters {
    late: AtomicU64,
    load: AtomicU64, // f64 bits: the callback's share of its period, smoothed
}

struct Callback {
    state: UnsafeCell<State>,
    counters: Arc<Counters>,
}
struct State {
    session: SessionAudio,
    map: ChannelMap,
    period_of_frame: f64, // nanoseconds
    last: i64,
}
// SAFETY: `state` is reached in `process` alone, which one stream calls from its one thread; the counters are atomics.
unsafe impl Sync for Callback {}

impl Output {
    /// The null device opened as `config` asks, and the startup Performance made at its rate.
    pub fn open(config: &AudioConfiguration, plugins: &Path) -> Result<(Session, Output), String> {
        let map = ChannelMap::new(config.clone(), MAX_FRAMES).map_err(|e| match e {
            ChannelMapError::Configuration(e) => e.message(),
            ChannelMapError::ZeroMaxFrames | ChannelMapError::TooLarge => "Invalid audio channel map",
        })?;
        let wanted = |channels: &[u32]| if channels.is_empty() { 0 } else { ChannelMap::required(channels).max(config.device_channels) };
        let given = |x: u32, default: u32| if x > 0 { x } else { default };
        let (rate, frames) = (f64::from(given(config.sample_rate, 48_000)), given(config.buffer_frames, BUFFER_FRAMES));
        let device = |channels| Device { name: "null".into(), rates: vec![rate], sizes: vec![frames], channels };
        let request = StreamRequest { output_channels: wanted(&config.outputs), input_channels: wanted(&config.inputs), exact_channels: true, rate, frames, ..StreamRequest::default() };

        let layout = map.layout();
        let ports = |ports: &[oscairn_audio_host::channel_map::AudioPort]| ports.iter().map(|p| Port { id: p.id, channels: p.channels }).collect::<Vec<_>>();
        let names = layout.outputs.iter().map(|p| p.name.clone()).collect();
        let mut session =
            Session::startup(rate, MAX_FRAMES, ports(&layout.inputs), ports(&layout.outputs), names, plugins).map_err(|e| format!("the session did not start: {e}"))?;
        let audio = session.take_audio().ok_or("the session has no audio side")?;

        let counters = Arc::<Counters>::default();
        let state = State { session: audio, map, period_of_frame: 1e9 / rate, last: 0 };
        let sink = Arc::new(Callback { state: UnsafeCell::new(state), counters: counters.clone() });
        let stream = NullBackend::new(vec![device(request.output_channels)], vec![device(request.input_channels)], true).open(&request, sink)?;
        let info = stream.info();
        eprintln!("oscairn: audio output \"{}\", {rate:.0} Hz, {frames}-sample buffer", info.output);
        Ok((session, Output { stream, info, counters }))
    }

    pub fn start(&mut self) -> Result<(), String> {
        let error = self.stream.start();
        if error.is_empty() { Ok(()) } else { Err(format!("the audio device did not start: {error}")) }
    }

    pub fn status(&self) -> HostAudio {
        HostAudio {
            device: self.info.output.clone(),
            sample_rate: self.info.rate,
            buffer_size: self.info.frames,
            cpu_load: f64::from_bits(self.counters.load.load(Relaxed)),
            underruns: self.counters.late.load(Relaxed), // the null device counts none: the callbacks that came a buffer late
            ..HostAudio::default()
        }
    }
}

impl AudioSink for Callback {
    // shortcut: the null device's thread is not made real-time; a hardware device's must be (AudioEngine::process).
    fn process(&self, inputs: &[Vec<f32>], outputs: &mut [Vec<f32>], frames: u32) {
        // SAFETY: the stream's one thread, one call at a time (Callback's Sync).
        let State { session, map, period_of_frame, last } = unsafe { &mut *self.state.get() };
        let period = (*period_of_frame * f64::from(frames)) as i64;
        let start = steady_ns();
        if *last > 0 && start - *last > 2 * period {
            self.counters.late.fetch_add(1, Relaxed);
        }
        *last = start;
        // RFC 0045: no wait on a worker past this callback's deadline.
        session.set_callback_deadline(start + (period as f64 * (1.0 - MIXING_RESERVE)) as i64);
        let mut ins = [None; CHANNELS];
        for (slot, channel) in ins.iter_mut().zip(inputs) {
            *slot = Some(channel.as_slice());
        }
        let mut outs = [const { None }; CHANNELS];
        let (ni, no) = (inputs.len().min(CHANNELS), outputs.len().min(CHANNELS));
        for (slot, channel) in outs.iter_mut().zip(outputs) {
            *slot = Some(channel.as_mut_slice());
        }
        map.process(ins.get(..ni).unwrap_or_default(), outs.get_mut(..no).unwrap_or_default(), frames, |ins, outs, frames, _| {
            let mut from = [std::ptr::null::<f32>(); CHANNELS];
            for (p, channel) in from.iter_mut().zip(ins) {
                *p = channel.as_ptr();
            }
            let mut to = [std::ptr::null_mut::<f32>(); CHANNELS];
            for (p, channel) in to.iter_mut().zip(outs.iter_mut()) {
                *p = channel.as_mut_ptr();
            }
            session.process_with(from.get(..ins.len()).unwrap_or_default(), to.get(..outs.len()).unwrap_or_default(), frames, &[], &[], &[])
        });
        session.set_callback_deadline(0);
        let end = steady_ns();
        session.block_times(start, end, period);
        let load = f64::from_bits(self.counters.load.load(Relaxed)) * 0.95 + 0.05 * (end - start) as f64 / period.max(1) as f64;
        self.counters.load.store(load.to_bits(), Relaxed);
    }
}
