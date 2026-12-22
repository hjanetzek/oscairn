// SPDX-License-Identifier: AGPL-3.0-or-later
//! What one CLAP instrument costs in the host on this machine: several instances, held chords and note changes, a
//! synthetic transport, and optionally parameter edits and state saves, rendered offline as fast as possible, reported as
//! JSON (core/clap-host/README.md).
use clap_sys::events::{
    clap_event_header, clap_event_transport, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_TRANSPORT, CLAP_TRANSPORT_HAS_BEATS_TIMELINE, CLAP_TRANSPORT_HAS_TEMPO,
    CLAP_TRANSPORT_IS_PLAYING,
};
use clap_sys::ext::params::{CLAP_PARAM_IS_READONLY, CLAP_PARAM_IS_STEPPED};
use clap_sys::fixedpoint::CLAP_BEATTIME_FACTOR;
use clap_sys::id::{clap_id, CLAP_INVALID_ID};
use clap_sys::plugin_features::CLAP_PLUGIN_FEATURE_INSTRUMENT;
use oscairn_clap_host::{discovery, event::Event, general, Instance, Statistics};
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

const USAGE: &str = "KICK CLAP benchmark
  kick-clap-bench --plugin PATH --id ID [options]
  --rate 48000 --frames 128 --instances 1 --notes 8
  --seconds 10 --warmup 1 --parameter ID --automation-hz 30
  --snapshot-ms 250 --output report.json
Optional kick-clap-device-bench additionally supports:
  --audio --driver ALSA --device NAME [--audible]
  --list-devices
Offline mode runs as fast as possible; it does not measure device xruns.
Device output is muted unless --audible is specified.
";

/// The most frames in a block, and each channel's room.
const CAPACITY: usize = 32768;

struct Options {
    path: String,
    id: String,
    output: String,
    rate: f64,
    seconds: f64,
    warmup: f64,
    automation_hz: f64,
    frames: u32,
    instances: u32,
    notes: u32,
    snapshot_ms: u32,
    parameter: Option<clap_id>,
    device: bool, // asked for an audio device, which is another tool's
    help: bool,
}
impl Default for Options {
    fn default() -> Self {
        Options {
            path: String::new(),
            id: String::new(),
            output: String::new(),
            rate: 48000.0,
            seconds: 10.0,
            warmup: 1.0,
            automation_hz: 30.0,
            frames: 128,
            instances: 1,
            notes: 8,
            snapshot_ms: 0,
            parameter: None,
            device: false,
            help: false,
        }
    }
}

fn real(value: &str, minimum: f64, maximum: f64, key: &str) -> Result<f64, String> {
    value.parse().ok().filter(|n: &f64| n.is_finite() && (minimum..=maximum).contains(n)).ok_or_else(|| format!("Invalid {key}"))
}
fn integer(value: &str, minimum: u32, maximum: u32, key: &str) -> Result<u32, String> {
    let number = real(value, minimum.into(), maximum.into(), key)?;
    if number.fract() == 0.0 {
        Ok(number as u32)
    } else {
        Err(format!("Expected integer {key}"))
    }
}

fn parse(arguments: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let (mut audio, mut list, mut device_options) = (false, false, false);
    let mut rest = arguments.iter();
    while let Some(key) = rest.next() {
        match key.as_str() {
            "--help" => o.help = true,
            "--audio" => audio = true,
            "--audible" => device_options = true,
            "--list-devices" => list = true,
            _ => {
                let value = rest.next().ok_or_else(|| format!("Missing value for {key}"))?;
                match key.as_str() {
                    "--plugin" => o.path.clone_from(value),
                    "--id" => o.id.clone_from(value),
                    "--output" => o.output.clone_from(value),
                    "--driver" | "--device" => device_options |= !value.is_empty(),
                    "--rate" => o.rate = real(value, 8000.0, 384000.0, key)?,
                    "--frames" => o.frames = integer(value, 16, CAPACITY as u32, key)?,
                    "--instances" => o.instances = integer(value, 1, 64, key)?,
                    "--notes" => o.notes = integer(value, 1, 32, key)?,
                    "--seconds" => o.seconds = real(value, 0.01, 3600.0, key)?,
                    "--warmup" => o.warmup = real(value, 0.0, 60.0, key)?,
                    "--parameter" => o.parameter = Some(integer(value, 0, CLAP_INVALID_ID - 1, key)?),
                    "--automation-hz" => o.automation_hz = real(value, 0.1, 1000.0, key)?,
                    "--snapshot-ms" => o.snapshot_ms = integer(value, 0, 60000, key)?,
                    _ => return Err(format!("Unknown option {key}")),
                }
            }
        }
    }
    if !o.help && !list && (o.path.is_empty() || o.id.is_empty()) {
        return Err("Provide --plugin and --id".into());
    }
    if !audio && device_options {
        return Err("Device options require --audio".into());
    }
    o.device = audio || list;
    Ok(o)
}

/// Text as a JSON string.
fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out + "\""
}
/// A number as JSON has it: 12 significant digits, null for none.
fn number(n: f64) -> String {
    if n.is_finite() {
        general(n, 12)
    } else {
        "null".into()
    }
}

/// The measured blocks. Its quantiles are upper bounds in bins of 1 percent of a block's time, not exact timings.
struct Timing {
    calls: u64,
    frames: u64,
    deadline_misses: u64,
    total_us: f64,
    maximum_us: f64,
    maximum_load: f64,
    histogram: [u64; 1024],
}
impl Timing {
    fn new() -> Timing {
        Timing { calls: 0, frames: 0, deadline_misses: 0, total_us: 0.0, maximum_us: 0.0, maximum_load: 0.0, histogram: [0; 1024] }
    }
    fn record(&mut self, us: f64, frames: u32, rate: f64) {
        self.calls += 1;
        self.frames += u64::from(frames);
        self.total_us += us;
        self.maximum_us = self.maximum_us.max(us);
        let load = us / (f64::from(frames) / rate * 1e6);
        self.maximum_load = self.maximum_load.max(load);
        self.deadline_misses += u64::from(load > 1.0);
        let bin = if load >= 10.23 { 1023 } else { (load * 100.0) as usize };
        self.histogram[bin] += 1;
    }
    fn load_upper_bound(&self, quantile: f64) -> f64 {
        if self.calls == 0 {
            return 0.0;
        }
        let target = ((quantile.clamp(0.0, 1.0) * self.calls as f64).ceil() as u64).max(1);
        let mut sum = 0;
        for (i, n) in self.histogram[..1023].iter().enumerate() {
            sum += n;
            if sum >= target {
                return (i + 1) as f64 / 100.0;
            }
        }
        f64::INFINITY // the overflow bin has no upper bound
    }
}

struct Loaded {
    host: Instance,
    buffer: Vec<f32>, // two channels of CAPACITY
    baseline: Statistics,
}

/// What control() did while measuring.
#[derive(Default)]
struct Changes {
    notes: u64,
    parameters: u64,
    transport: u64,
    snapshots: u64,
    snapshot_bytes: u64,
    snapshot_failures: u64,
    snapshot_maximum_us: f64,
    snapshot_total_us: f64,
}

struct Workload {
    options: Options,
    plugin: discovery::Plugin,
    instances: Vec<Loaded>,
    mix: Vec<f32>,
    measuring: bool,
    failed: bool,
    message: String,
    progress: u64,
    measured: Timing,
    changes: Changes,
    peak: f64,
    load_us: f64,
    next_notes: f64,
    next_parameter: f64,
    next_snapshot: f64,
    next_service: f64,
    control_stage: Option<u64>,
    render_stage: Option<u64>,
    beats: f64,
    held: Vec<i32>,
}
impl Workload {
    fn new(options: Options) -> Workload {
        Workload {
            options,
            plugin: Default::default(),
            instances: Vec::new(),
            mix: vec![0.0; CAPACITY * 2],
            measuring: false,
            failed: false,
            message: String::new(),
            progress: 0,
            measured: Timing::new(),
            changes: Changes::default(),
            peak: 0.0,
            load_us: 0.0,
            next_notes: 0.0,
            next_parameter: 0.0,
            next_snapshot: f64::INFINITY,
            next_service: 0.0,
            control_stage: None,
            render_stage: None,
            beats: 0.0,
            held: Vec::new(),
        }
    }

    /// The plugin with the exact ID, loaded once per instance; false with the reason in `message`.
    fn load(&mut self) -> bool {
        let start = Instant::now();
        let loaded = self.load_instances();
        self.load_us = start.elapsed().as_secs_f64() * 1e6;
        loaded.map_err(|e| self.message = e).is_ok()
    }
    fn load_instances(&mut self) -> Result<(), String> {
        let o = &self.options;
        let scan = discovery::inspect(Path::new(&o.path), false, None);
        if !scan.failures.is_empty() {
            return Err(scan.failures.iter().map(|f| format!("{}\n", f.message)).collect());
        }
        self.plugin = scan.plugins.into_iter().find(|p| p.id == o.id).ok_or("Exact plugin ID was not found")?;
        if !self.plugin.features.iter().any(|f| f.as_bytes() == CLAP_PLUGIN_FEATURE_INSTRUMENT.to_bytes()) {
            return Err("This workload requires an instrument".into());
        }
        for _ in 0..o.instances {
            let host = Instance::load(&self.plugin.path, &self.plugin.id, o.rate, o.frames, false, 0).map_err(|e| e.message)?;
            if o.snapshot_ms != 0 && !host.supports_state() {
                return Err("Snapshot workload requires opaque state support".into());
            }
            if o.parameter.is_some_and(|id| !host.parameters(|ps| ps.iter().any(|p| p.id == id && p.flags & CLAP_PARAM_IS_READONLY == 0))) {
                return Err("Automation parameter is missing or read-only".into());
            }
            self.instances.push(Loaded { host, buffer: vec![0.0; CAPACITY * 2], baseline: Statistics::default() });
        }
        if o.snapshot_ms != 0 {
            self.next_snapshot = f64::from(o.snapshot_ms) / 1000.0;
        }
        Ok(())
    }

    /// Called once, after the warmup.
    fn begin_measurement(&mut self) {
        for i in &mut self.instances {
            i.baseline = i.host.statistics();
        }
        self.changes = Changes::default();
        self.measuring = true;
    }

    fn fail(&mut self, reason: String) {
        self.message = reason;
        self.failed = true;
    }

    /// The main thread's work between blocks: the host's service, the notes, the parameter edits and the state saves.
    fn control(&mut self, elapsed: f64) {
        let mut done = Changes::default();
        if elapsed >= self.next_service {
            for i in &self.instances {
                i.host.service();
                while i.host.pop_output().is_some() {}
            }
            self.next_service = elapsed + 1.0 / 200.0;
        }
        if elapsed >= self.next_notes {
            let first = 36 + (elapsed * 2.0) as i32 % 12;
            let keys: Vec<i32> = (first..).take(self.options.notes as usize).collect();
            for i in &self.instances {
                for (n, key) in keys.iter().enumerate() {
                    if let Some(held) = self.held.get(n) {
                        i.host.send_event(&Event::note(false, *held, 0.0, 0, 0, 0, -1));
                    }
                    i.host.send_event(&Event::note(true, *key, 0.7, 0, 0, 0, -1));
                }
            }
            self.held = keys;
            self.next_notes = elapsed + 0.5;
            done.notes = 1;
        }
        if let Some(id) = self.options.parameter.filter(|_| elapsed >= self.next_parameter) {
            let position = 0.5 + 0.25 * (elapsed * 3.0).sin();
            let refused = self.instances.iter().any(|i| {
                let value = i.host.parameters(|ps| {
                    ps.iter().find(|p| p.id == id).map(|p| {
                        let value = p.minimum + position * (p.maximum - p.minimum);
                        if p.flags & CLAP_PARAM_IS_STEPPED != 0 {
                            value.round()
                        } else {
                            value
                        }
                    })
                });
                value.is_some_and(|v| !i.host.set_parameter(id, v))
            });
            if refused {
                self.fail("Parameter event could not be queued".into());
            }
            self.next_parameter = elapsed + 1.0 / self.options.automation_hz;
            done.parameters = 1;
        }
        let stage = Some((elapsed * 2.0) as u64);
        if stage != self.control_stage {
            self.control_stage = stage;
            done.transport = 1;
        }
        if elapsed >= self.next_snapshot {
            for n in 0..self.instances.len() {
                self.snapshot(n);
            }
            self.next_snapshot = elapsed + f64::from(self.options.snapshot_ms) / 1000.0;
        }
        if self.measuring {
            self.changes.notes += done.notes;
            self.changes.parameters += done.parameters;
            self.changes.transport += done.transport;
        }
    }
    /// One instance's state, saved as the engine saves it: to a new folder, timed with its files.
    fn snapshot(&mut self, instance: usize) {
        let folder = std::env::temp_dir().join(format!("kick-clap-bench-{}-{}", std::process::id(), self.changes.snapshots));
        let _ = std::fs::remove_dir_all(&folder);
        let start = Instant::now();
        let saved = self.instances[instance].host.save_state(&folder.to_string_lossy());
        let us = start.elapsed().as_secs_f64() * 1e6;
        let bytes = std::fs::metadata(folder.join("state.clap")).map_or(0, |m| m.len());
        let _ = std::fs::remove_dir_all(&folder);
        if self.measuring {
            let c = &mut self.changes;
            c.snapshots += 1;
            c.snapshot_bytes += bytes;
            c.snapshot_total_us += us;
            c.snapshot_maximum_us = c.snapshot_maximum_us.max(us);
            c.snapshot_failures += u64::from(saved.is_err());
        }
        if let Err(e) = saved {
            self.fail(e.message);
        }
    }

    /// A block of every instance, mixed. Allocates nothing.
    fn render(&mut self, frames: u32) {
        let started = Instant::now();
        let count = frames as usize;
        if count == 0 || count > CAPACITY {
            self.failed |= count != 0;
            return;
        }
        let rate = self.options.rate;
        let stage = (self.progress as f64 / rate * 2.0) as u64;
        // Periodic tempo changes, jumps and stops exercise the host's sleep and wake: a synthetic timeline.
        let tempo = if (stage / 2) % 2 == 1 { 135.0 } else { 120.0 };
        let playing = stage % 8 != 7;
        if self.render_stage != Some(stage) && stage.is_multiple_of(32) {
            self.beats = 0.0;
        }
        self.render_stage = Some(stage);
        // SAFETY: plain old data, all zeros valid.
        let mut transport: clap_event_transport = unsafe { std::mem::zeroed() };
        transport.header = clap_event_header {
            size: size_of::<clap_event_transport>() as u32,
            time: 0,
            space_id: CLAP_CORE_EVENT_SPACE_ID,
            type_: CLAP_EVENT_TRANSPORT,
            flags: 0,
        };
        transport.flags = CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | if playing { CLAP_TRANSPORT_IS_PLAYING } else { 0 };
        transport.tempo = tempo;
        transport.song_pos_beats = (self.beats * CLAP_BEATTIME_FACTOR as f64) as i64;
        if playing {
            self.beats += f64::from(frames) / rate * tempo / 60.0;
        }
        let (left, right) = self.mix.split_at_mut(CAPACITY);
        let mix = [&mut left[..count], &mut right[..count]];
        let share = self.instances.len() as f32;
        for m in mix {
            m.fill(0.0);
        }
        for i in &mut self.instances {
            let (a, b) = i.buffer.split_at_mut(CAPACITY);
            let channels = [a.as_mut_ptr(), b.as_mut_ptr()];
            // SAFETY: this thread is the instance's audio thread; two channels of CAPACITY samples, count at most that; no
            // inputs and no events; the transport outlives the call.
            let sounded = unsafe { i.host.process(std::ptr::null(), 0, channels.as_ptr(), 2, frames, std::ptr::null(), 0, &transport) };
            // A false block is a fault when the host counted a process error (a control silence is not one).
            self.failed |= !sounded && i.host.statistics().process_errors != 0;
            for (m, c) in self.mix.chunks_exact_mut(CAPACITY).zip(i.buffer.chunks_exact(CAPACITY)) {
                for (m, c) in m[..count].iter_mut().zip(c) {
                    *m += c / share;
                }
            }
        }
        for value in self.mix.chunks_exact(CAPACITY).flat_map(|c| &c[..count]) {
            if !value.is_finite() {
                self.failed = true;
            } else if self.measuring {
                self.peak = self.peak.max(f64::from(value.abs()));
            }
        }
        if self.measuring {
            self.measured.record(started.elapsed().as_secs_f64() * 1e6, frames, rate);
        }
        self.progress += u64::from(frames);
    }

    /// The warmup, then the measured blocks, the last one cut to the exact length.
    fn run(&mut self) {
        let blocks = |seconds: f64, rate: f64| (seconds * rate).ceil() as u64;
        let (frames, rate) = (u64::from(self.options.frames), self.options.rate);
        let (warmup, target) = (blocks(self.options.warmup, rate), blocks(self.options.seconds, rate));
        while self.progress < warmup && !self.failed {
            self.control(self.progress as f64 / rate);
            self.render(frames.min(warmup - self.progress) as u32);
        }
        self.begin_measurement();
        while self.measured.frames < target && !self.failed {
            self.control(self.progress as f64 / rate);
            if self.failed {
                break;
            }
            self.render(frames.min(target - self.measured.frames) as u32);
        }
    }

    fn report(&self) -> String {
        let (o, p, m, c) = (&self.options, &self.plugin, &self.measured, &self.changes);
        let total = |f: fn(&Statistics) -> u64| self.instances.iter().map(|i| f(&i.host.statistics()) - f(&i.baseline)).sum::<u64>();
        let error =
            if self.failed && self.message.is_empty() { "Plugin processing failed or the device callback exceeded buffer capacity" } else { &self.message };
        let completed = error.is_empty() && m.frames >= (o.seconds * o.rate).ceil() as u64;
        let build = if cfg!(debug_assertions) { "Debug" } else { "Release" };
        let per = |total: f64, count: f64| number(if count == 0.0 { 0.0 } else { total / count });
        [
            "{\n".to_owned(),
            format!("\"schema\":1,\"mode\":\"offline\",\"completed\":{completed},\"error\":{}", quote(error)),
            format!(",\"revision\":{},\"build_type\":{}", quote(option_env!("KICK_BENCH_REVISION").unwrap_or("unknown")), quote(build)),
            format!(",\"load_us\":{},\"architecture\":{},\"system\":{}", number(self.load_us), quote(std::env::consts::ARCH), quote(std::env::consts::OS)),
            format!(",\"compiler\":{},\n", quote(option_env!("KICK_BENCH_COMPILER").unwrap_or("rustc"))),
            format!("\"plugin\":{{\"path\":{},\"id\":{},\"name\":{}", quote(&o.path), quote(&o.id), quote(&p.name)),
            format!(",\"vendor\":{},\"version\":{}}},\n", quote(&p.vendor), quote(&p.version)),
            format!("\"settings\":{{\"rate\":{},\"frames\":{},\"instances\":{}", number(o.rate), o.frames, o.instances),
            format!(",\"notes_per_instance\":{},\"seconds\":{},\"warmup_seconds\":{}", o.notes, number(o.seconds), number(o.warmup)),
            format!(",\"parameter\":{}", o.parameter.map_or("null".into(), |id| id.to_string())),
            format!(",\"automation_hz\":{}", number(o.parameter.map_or(0.0, |_| o.automation_hz))),
            format!(",\"snapshot_ms\":{},\"audible\":false}},\n", o.snapshot_ms),
            format!("\"render\":{{\"callbacks\":{},\"frames\":{},\"audio_seconds\":{}", m.calls, m.frames, number(m.frames as f64 / o.rate)),
            format!(",\"mean_us\":{},\"maximum_us\":{}", per(m.total_us, m.calls as f64), number(m.maximum_us)),
            format!(",\"mean_load_ratio\":{}", per(m.total_us, m.frames as f64 / o.rate * 1e6)),
            format!(",\"maximum_load_ratio\":{}", number(m.maximum_load)),
            format!(",\"p50_load_upper_bound\":{}", number(m.load_upper_bound(0.5))),
            format!(",\"p95_load_upper_bound\":{}", number(m.load_upper_bound(0.95))),
            format!(",\"p99_load_upper_bound\":{}", number(m.load_upper_bound(0.99))),
            format!(",\"deadline_misses\":{},\"plugin_deadline_misses\":{}", m.deadline_misses, total(|s| s.deadline_misses)),
            format!(",\"control_silences\":{},\"idle_blocks\":{}", total(|s| s.control_silences), total(|s| s.idle_blocks)),
            format!(",\"dropped_events\":{},\"process_errors\":{}", total(|s| s.dropped_events), total(|s| s.process_errors)),
            format!(",\"peak_amplitude\":{}}},\n", number(self.peak)),
            format!("\"control\":{{\"note_changes\":{},\"parameter_changes\":{},\"transport_changes\":{}", c.notes, c.parameters, c.transport),
            format!(",\"snapshots\":{},\"snapshot_bytes\":{},\"snapshot_failures\":{}", c.snapshots, c.snapshot_bytes, c.snapshot_failures),
            format!(",\"snapshot_mean_us\":{}", per(c.snapshot_total_us, c.snapshots as f64)),
            format!(",\"snapshot_maximum_us\":{}}},\n\"device\":null\n}}\n", number(c.snapshot_maximum_us)),
        ]
        .concat()
    }
}

fn run(arguments: &[String]) -> Result<bool, String> {
    let options = parse(arguments)?;
    let print = |text: &str| std::io::stdout().write_all(text.as_bytes()).map_err(|e| e.to_string());
    if options.help {
        return print(USAGE).map(|()| true);
    }
    if options.device {
        return Err("Use kick-clap-device-bench for audio-device measurements".into());
    }
    let mut workload = Workload::new(options);
    let loaded = workload.load();
    if loaded {
        workload.run();
    }
    let (output, report) = (&workload.options.output, workload.report());
    if output.is_empty() {
        print(&report)?;
    } else {
        std::fs::write(output, report).map_err(|_| format!("Cannot write benchmark report: {output}"))?;
    }
    Ok(loaded && !workload.failed)
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    match run(&arguments) {
        Ok(completed) => ExitCode::from(u8::from(!completed)),
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "{e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
#[path = "../bench_tests.rs"]
#[allow(clippy::unwrap_used)]
mod tests;
