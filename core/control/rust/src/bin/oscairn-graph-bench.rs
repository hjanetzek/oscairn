// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC 0034: the time a graph block takes, rendering its parts one after another and at the same time. Blocks are paced
//! at the real block rate on a real-time thread, as an audio device's callback would run them; nothing is played.
//!
//!   oscairn-graph-bench [--seconds S] [--frames F] [--parts N] [--voices V] SYNTH.clap DELAY.clap
//!       N parts, each a synth playing a held chord of V notes (6) into its own delay. Serial and parallel
//!       alternate every half second on the same graph.
//!   oscairn-graph-bench [--seconds S] [--frames F] [--warm S] [--service-ms MS] [--idle] --performance DIR
//!       A saved Performance, through a Session, with a chord held on every channel (none with
//!       --idle). One mode per run: OSCAIRN_GRAPH_SERIAL=1 renders serially. Prints the
//!       engine process's CPU use and its workers' too. The session is serviced every --service-ms
//!       (5, as the app does; 0: never).
//!
//! OSCAIRN_PLUGIN_WORKER puts every plugin in a worker, as in the app.

#[cfg(not(unix))]
fn main() {
    eprintln!("oscairn-graph-bench is POSIX only");
}

#[cfg(unix)]
fn main() {
    let Some(options) = bench::options() else {
        eprintln!("usage: oscairn-graph-bench [--seconds S] [--frames F] [--parts N] [--voices V] SYNTH.clap DELAY.clap");
        eprintln!("       oscairn-graph-bench [--seconds S] [--frames F] [--warm S] [--service-ms MS] [--idle] --performance DIR");
        std::process::exit(2);
    };
    if let Err(e) = bench::run(&options) {
        eprintln!("oscairn-graph-bench: {e}");
        std::process::exit(1);
    }
}

#[cfg(unix)]
mod bench {
    use oscairn_control::Session;
    use oscairn_engine_core::bench::measure::{connect, make_realtime, percentile, process_cpu_ns, sorted, thread_cpu_ns, RATE};
    use oscairn_engine_core::graph::{Graph, Refused, Zone, GRAPH_INPUT, GRAPH_OUTPUT};
    use oscairn_engine_core::Event;
    use std::time::{Duration, Instant};

    /// The most events a graph takes in one block.
    const MAX_EVENTS: u32 = 512;

    pub struct Options {
        seconds: Duration,
        warm: f64,
        service: Duration,
        frames: u32,
        parts: u32,
        voices: u32,
        idle: bool,
        performance: Option<String>,
        plugins: Vec<String>,
    }

    /// The command line's options; None for one that is not a run.
    pub fn options() -> Option<Options> {
        let seconds = |v: String| v.parse().ok().and_then(|s| Duration::try_from_secs_f64(s).ok());
        let mut o = Options { seconds: Duration::from_secs(10), warm: 1.0, service: Duration::from_millis(5), frames: 128, parts: 4, voices: 6, idle: false, performance: None, plugins: Vec::new() };
        let mut args = std::env::args().skip(1);
        while let Some(a) = args.next() {
            match a.as_str() {
                "--seconds" => o.seconds = seconds(args.next()?)?,
                "--warm" => o.warm = seconds(args.next()?)?.as_secs_f64(),
                "--service-ms" => o.service = seconds(args.next()?)? / 1000,
                "--frames" => o.frames = args.next()?.parse().ok().filter(|f| (1..=8192).contains(f))?,
                "--parts" => o.parts = args.next()?.parse().ok()?,
                "--voices" => o.voices = args.next()?.parse().ok()?,
                "--idle" => o.idle = true,
                "--performance" => o.performance = Some(args.next()?),
                _ if a.starts_with("--") => return None,
                _ => o.plugins.push(a),
            }
        }
        let fits = o.parts.checked_mul(o.voices).is_some_and(|n| n <= MAX_EVENTS);
        (fits && (o.performance.is_some() || o.plugins.len() == 2)).then_some(o)
    }

    fn report(name: &str, blocks: Vec<f64>) {
        if blocks.is_empty() {
            return;
        }
        let (n, sum) = (blocks.len(), blocks.iter().sum::<f64>());
        let s = sorted(blocks);
        let at = |q| percentile(&s, q);
        println!("{name:<10} blocks {n:6}  mean {:7.1} us  p50 {:7.1}  p95 {:7.1}  p99 {:7.1}  max {:7.1}", sum / n as f64, at(0.5), at(0.95), at(0.99), at(1.0));
    }

    /// `play(block)` at each block's time for the options' seconds, on a thread scheduled as the engine's audio thread, while
    /// this one runs `service` at every `every`.
    fn paced<T: Send>(o: &Options, every: Duration, play: impl FnMut(u64) + Send, done: impl FnOnce(Instant) -> T + Send, mut service: impl FnMut() -> Result<(), String>) -> Result<T, String> {
        let period = Duration::from_secs_f64(f64::from(o.frames) / RATE);
        let blocks = (o.seconds.as_secs_f64() / period.as_secs_f64()) as u64;
        let mut play = play;
        std::thread::scope(|scope| {
            let audio = scope.spawn(move || {
                make_realtime(period);
                let began = Instant::now();
                let mut next = began;
                for b in 0..blocks {
                    std::thread::sleep(next.saturating_duration_since(Instant::now()));
                    next += period;
                    play(b);
                }
                done(began)
            });
            let began = Instant::now();
            let mut serviced = Ok(());
            while serviced.is_ok() && began.elapsed() < o.seconds {
                serviced = service();
                std::thread::sleep(every);
            }
            let done = audio.join().map_err(|_| "the audio thread panicked".to_owned());
            serviced.and(done)
        })
    }

    pub fn run(o: &Options) -> Result<(), String> {
        match &o.performance {
            Some(directory) => performance(o, directory),
            None => synths(o),
        }
    }

    fn performance(o: &Options, directory: &str) -> Result<(), String> {
        let mut session = Session::new(RATE, o.frames)?;
        session.load_performance(directory, false)?;
        let mut audio = session.take_audio().ok_or("the session has no audio side")?;
        let mut chord = Vec::new();
        if !o.idle {
            chord.extend((0..16).flat_map(|c| [48, 55, 60, 64].map(|k| Event::note(true, k, 0.7, 0, c, 0))));
        }
        let worker_seconds = |s: &Session| s.session_status().workers.iter().map(|w| w.cpu).sum::<f64>();
        let before = worker_seconds(&session);
        let (mut left, mut right) = (vec![0f32; o.frames as usize], vec![0f32; o.frames as usize]);
        let (mut times, mut level) = (Vec::new(), 0f32);
        // The chord after --warm seconds (1), as sounds may still be loading, in pieces: a Session takes
        // a limited number of events a block. Blocks count from twice that.
        let warm = (o.warm * RATE / f64::from(o.frames)) as u64;
        let mut pieces = chord.chunks(32);
        let (process, mut thread) = (process_cpu_ns(), None);
        let play = |b: u64| {
            thread.get_or_insert_with(thread_cpu_ns);
            let events = if b < warm { &[] } else { pieces.next().unwrap_or_default() };
            let start = Instant::now();
            audio.process_with(&[], &[left.as_mut_ptr(), right.as_mut_ptr()], o.frames, events, &[], &[]);
            if b >= warm.saturating_mul(2) {
                times.push(start.elapsed().as_secs_f64() * 1e6);
            }
            level = left.iter().fold(level, |l, s| l.max(s.abs()));
        };
        let done = move |began: Instant| (began.elapsed().as_secs_f64(), process_cpu_ns() - process, thread_cpu_ns());
        // The main thread services the session as the app's does, every 5 ms (--service-ms).
        let every = if o.service.is_zero() { Duration::from_millis(5) } else { o.service };
        let service = || if o.service.is_zero() { Ok(()) } else { session.service() };
        let (wall, cpu, end) = paced(o, every, play, done, service)?;
        let own = end - thread.unwrap_or(end);
        println!("engine process CPU: {:.1}% of one core over {wall:.1} s, its audio thread {:.1}%", cpu as f64 / 1e7 / wall, own as f64 / 1e7 / wall);
        println!("workers' CPU: {:.1}% of one core", 100.0 * (worker_seconds(&session) - before) / o.seconds.as_secs_f64());
        for (id, node) in session.graph().nodes() {
            println!("node {id} {} ({})", session.node_name(id).unwrap_or(""), node.host.descriptor(|d| d.id.to_string_lossy().into_owned()));
        }
        let status = session.session_status();
        for w in &status.workers {
            println!("worker {} {}: CPU {:.2} s, last block {:.0} us, most {:.0} us", w.node, w.name, w.cpu, w.block, w.block_max);
        }
        for f in &status.failures {
            println!("failed {} {}: {}", f.node, f.name, f.reason);
        }
        for n in &status.notices {
            println!("notice: {n}");
        }
        println!("loudest sample {level:.3}");
        report(if std::env::var_os("OSCAIRN_GRAPH_SERIAL").is_some() { "serial" } else { "parallel" }, times);
        Ok(())
    }

    fn synths(o: &Options) -> Result<(), String> {
        let [synth, delay] = o.plugins.as_slice() else { return Err("a synth and a delay are needed".into()) };
        let refused = |e: Refused| e.0.to_owned();
        let (mut graph, mut audio) = Graph::new(RATE, o.frames).map_err(refused)?;
        let mut chord = Vec::new();
        for p in 0..o.parts {
            let (synth, delay) = (graph.add(synth, "")?, graph.add(delay, "")?);
            graph.connect_notes(GRAPH_INPUT, synth, &[Zone::new([0, 127], [0.0, 1.0], 1 << (p % 16), 0, 1.0, 0.0)]).map_err(refused)?;
            connect(&mut graph, synth, delay, 1.0)?;
            connect(&mut graph, delay, GRAPH_OUTPUT, 1.0)?;
            chord.extend((0..o.voices).map(|v| Event::note(true, (36 + v * 5 % 48) as i16, 0.7, 0, (p % 16) as i16, 0)));
        }
        graph.commit(false).map_err(refused)?;
        let (mut left, mut right) = (vec![0f32; o.frames as usize], vec![0f32; o.frames as usize]);
        let (mut serial, mut parallel) = (Vec::new(), Vec::new());
        let half = ((0.5 * RATE / f64::from(o.frames)) as u64).max(1);
        let play = |b: u64| {
            let in_parallel = (b / half) % 2 == 1;
            audio.set_parallel(in_parallel);
            let start = Instant::now();
            audio.begin_block();
            audio.process(&[left.as_mut_ptr(), right.as_mut_ptr()], o.frames, None, if b == 0 { &chord } else { &[] }, None);
            // The first half second warms up.
            if b >= half {
                let times = if in_parallel { &mut parallel } else { &mut serial };
                times.push(start.elapsed().as_secs_f64() * 1e6);
            }
        };
        let service = || {
            graph.service();
            Ok(())
        };
        paced(o, Duration::from_millis(5), play, |_| (), service)?;
        let place = if std::env::var_os("OSCAIRN_PLUGIN_WORKER").is_some() { "in workers" } else { "in the engine" };
        println!("{} parts, {} frames at {RATE:.0} Hz (a block is {:.0} us), plugins {place}", o.parts, o.frames, 1e6 * f64::from(o.frames) / RATE);
        report("serial", serial);
        report("parallel", parallel);
        Ok(())
    }
}
