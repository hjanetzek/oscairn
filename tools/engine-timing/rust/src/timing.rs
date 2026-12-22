// SPDX-License-Identifier: AGPL-3.0-or-later
//! The engine's answers read from its socket, and the report made of them.

use oscairn_engine_core::timing::{Histogram, BUCKETS};
use oscairn_layout::json::{parse, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

const USAGE: &str = "usage: oscairn-engine-timing SOCKET [--seconds N] [--no-reset]";
/// The longest answer read.
const MAX_ANSWER: u64 = 64 << 20;
const NO_NUMBER: &str = "the engine's answer has a number missing";

pub struct Options {
    socket: String,
    wait: Duration,
    reset: bool,
}
impl Options {
    pub fn parse(args: &[String]) -> Result<Options, String> {
        let (socket, rest) = args.split_first().filter(|(s, _)| !s.starts_with('-')).ok_or(USAGE)?;
        let (mut wait, mut reset, mut rest) = (None, true, rest.iter());
        while let Some(arg) = rest.next() {
            match arg.as_str() {
                "--seconds" => {
                    let n = rest.next().and_then(|n| n.parse().ok()).and_then(|n| Duration::try_from_secs_f64(n).ok());
                    wait = Some(n.ok_or("--seconds needs a number of seconds")?);
                }
                "--no-reset" => reset = false,
                _ => return Err(format!("unknown argument {arg}")),
            }
        }
        Ok(Options { socket: socket.clone(), wait: wait.unwrap_or(Duration::from_secs(if reset { 10 } else { 0 })), reset })
    }
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a Value, String> {
    v.member(key).ok_or_else(|| format!("the engine's answer has no {key}"))
}
fn number(v: &Value, key: &str) -> Result<f64, String> {
    match field(v, key)? {
        Value::Number(n) => n.parse().ok(),
        _ => None,
    }
    .ok_or_else(|| NO_NUMBER.to_owned())
}
fn string(v: &Value) -> &str {
    if let Value::String(s) = v { s } else { "" }
}
fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    field(v, key).map(string)
}
fn array<'a>(v: &'a Value, key: &str) -> Result<&'a [Value], String> {
    Ok(if let Value::Array(a) = field(v, key)? { a } else { &[] })
}
/// The strings of an array, the first after `before` and each other after a comma; empty for none.
fn list(v: &Value, key: &str, before: &str) -> Result<String, String> {
    let names: Vec<&str> = array(v, key)?.iter().map(string).collect();
    Ok(if names.is_empty() { String::new() } else { format!("{before}{}", names.join(", ")) })
}

struct Connection {
    stream: BufReader<UnixStream>,
    id: u32,
}
impl Connection {
    fn open(path: &str) -> Result<Connection, String> {
        let stream = UnixStream::connect(path).map_err(|e| format!("{path}: {e}"))?;
        Ok(Connection { stream: BufReader::new(stream), id: 0 })
    }
    /// One request's result; notifications (no id) are skipped.
    fn call(&mut self, method: &str, params: &str) -> Result<Value, String> {
        let closed = "the engine closed the connection";
        self.id += 1;
        let line = format!("{{\"jsonrpc\":\"2.0\",\"id\":{},\"method\":\"{method}\",\"params\":{params}}}\n", self.id);
        self.stream.get_mut().write_all(line.as_bytes()).map_err(|_| closed)?;
        loop {
            let mut answer = Vec::new();
            self.stream.by_ref().take(MAX_ANSWER).read_until(b'\n', &mut answer).map_err(|_| closed)?;
            if answer.pop() != Some(b'\n') {
                return Err(closed.into());
            }
            let Some(answer) = parse(&answer).filter(|a| a.member("id").is_some()) else { continue };
            if let Some(error) = answer.member("error") {
                return Err(format!("{method}: {}", error.member("message").map_or("", string)));
            }
            return field(&answer, "result").cloned();
        }
    }
    /// The deadline misses and the audio underruns so far.
    fn counts(&mut self) -> Result<(f64, f64), String> {
        let status = self.call("session.status", "{}")?;
        Ok((number(&status, "deadlineMisses")?, number(&status, "audioUnderruns")?))
    }
}

fn histogram(measurement: &Value, key: &str) -> Result<Histogram, String> {
    let v = field(measurement, key)?;
    let mut h = Histogram::default();
    for (count, n) in h.counts.iter_mut().zip(array(v, "buckets")?) {
        let Value::Number(n) = n else { return Err(NO_NUMBER.into()) };
        *count = n.parse::<f64>().map_err(|_| NO_NUMBER)? as u64;
    }
    h.max_ns = (number(v, "max")? * 1e3) as i64;
    h.max_at = (number(v, "maxAt")? * 1e9) as i64;
    h.max_cpu_ns = (number(v, "maxCpu")? * 1e3) as i64;
    Ok(h)
}

struct Row {
    name: String,
    steady: Histogram,
    startup: Histogram,
}

fn summary(out: &mut impl Write, what: &str, name: &str, h: &Histogram) -> std::io::Result<()> {
    write!(out, "{name:<24} {what:<8} {:8}", h.count())?;
    if h.count() > 0 {
        let [p50, p99, p999] = [0.5, 0.99, 0.999].map(|q| h.percentile_microseconds(q));
        write!(out, " {p50:7.0} {p99:7.0} {p999:7.0} {:9.1} {:8.2}", h.max_ns as f64 / 1e3, h.max_at as f64 / 1e9)?;
    }
    writeln!(out)
}

pub fn run(options: &Options, out: &mut impl Write) -> Result<(), String> {
    let mut engine = Connection::open(&options.socket)?;
    let before = engine.counts()?;
    if options.reset {
        engine.call("engine.timing", "{\"reset\":true}")?;
    }
    std::thread::sleep(options.wait);
    let timing = engine.call("engine.timing", "{}")?;
    let after = engine.counts()?;
    let mut text = Vec::new();
    report(options, &timing, before, after, &mut text)?;
    out.write_all(&text).and_then(|()| out.flush()).map_err(|e| e.to_string())
}

fn report(options: &Options, r: &Value, before: (f64, f64), after: (f64, f64), out: &mut impl Write) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    let workers = array(r, "workers")?;
    // A worker as its lines begin: its name and node.
    let named = |w: &Value| Ok::<_, String>(format!("{} ({})", text(w, "name")?, number(w, "node")? as i64));

    let mut rows = Vec::new();
    let mut add = |name: String, m: &Value| {
        rows.push(Row { name, steady: histogram(m, "steady")?, startup: histogram(m, "startup")? });
        Ok::<_, String>(())
    };
    add("callback duration".into(), field(r, "callback")?)?;
    add("callback lateness".into(), field(r, "lateness")?)?;
    // Each worker's round trip, then its parts: until the engine came for the block (collect), until
    // the worker's audio thread ran (wake), and the worker's run and the CPU time its audio thread used in it.
    for w in workers {
        let name = named(w)?;
        add(format!("{name} round trip"), field(w, "roundTrip")?)?;
        for part in ["collect", "wake", "run", "cpu"] {
            add(format!("{name} {part}"), field(w, part)?)?;
        }
    }

    let since = if options.reset { "" } else { ", since the last reset" };
    let window = number(field(r, "callback")?, "seconds")?;
    writeln!(out, "engine timing over {:.1} s (the window: {window:.1} s){since}; times in microseconds, a percentile as its bucket's upper bound", options.wait.as_secs_f64()).map_err(io)?;
    writeln!(out, "deadline misses {:+.0}, audio underruns {:+.0} over the interval (now {:.0} and {:.0})", after.0 - before.0, after.1 - before.1, after.0, after.1).map_err(io)?;
    // The last Performance opened: where its time went, and how many instances it reused and loaded.
    let open = field(r, "open")?;
    let n = |key| number(open, key);
    if !text(open, "name")?.is_empty() || n("total")? > 0.0 {
        writeln!(
            out,
            "last open, {}: {:.0} ms (read {:.0}: loads {:.0}, state loads {:.0}, resets {:.0}, state saves {:.0}; publish {:.0}), {:.0} instances reused ({:.0} holding their state), {:.0} loaded",
            text(open, "name")?, n("total")?, n("read")?, n("load")?, n("restore")?, n("reset")?, n("save")?, n("publish")?, n("reused")?, n("kept")?, n("loaded")?
        )
        .map_err(io)?;
    }
    // The instances loaded: each in use or idle (kept warm) with its memory, its worker, and the layout's nodes on it
    // with their parts (RFC 0045), in an order the same Performance keeps from one load to the next.
    let cores = match text(r, "cores")? {
        "" => "any core".to_owned(),
        cores => format!("cores {cores}"),
    };
    writeln!(out, "audio threads on {cores} (no worker has a core of its own)").map_err(io)?;
    for i in array(r, "instances")? {
        let used = if matches!(field(i, "inUse")?, Value::Bool(true)) { "in use".to_owned() } else { format!("idle {} s", number(i, "idle")? as i64) };
        let mut parts = list(i, "parts", " (")?;
        if !parts.is_empty() {
            parts.push(')');
        }
        let mebibytes = number(i, "memory")? / f64::from(1 << 20);
        writeln!(out, "instance {} on {}: {mebibytes:.1} MiB, {used}{}{parts}", text(i, "plugin")?, text(i, "worker")?, list(i, "nodes", ": ")?).map_err(io)?;
    }
    // Each worker's blocks past its allowance in the window: played late, or silenced (heard as a dropout),
    // of those not handed over because the worker was busy; the panics that followed a block it did not
    // render (each ends the part's notes); its audio thread's page faults and involuntary context switches;
    // and its worst block, run beside the CPU time of that same block (startup or steady, the longer run).
    for w in workers {
        let n = |key| number(w, key);
        // The parts a worker plays for: several where they share its instance (sound contexts).
        writeln!(
            out,
            "{}{}: allowance {:.0}, past it {:.0} played late and {:.0} silenced ({:.0} not handed: busy), {:.0} panics after a miss, page faults {:.0} minor {:.0} major, {:.0} involuntary context switches",
            named(w)?, list(w, "parts", " for ")?, n("allowance")?, n("late")?, n("silent")?, n("busy")?, n("missPanics")?, n("minorFaults")?, n("majorFaults")?, n("involuntarySwitches")?
        )
        .map_err(io)?;
        // The load guard on its lane: notes given up and why.
        if let Some(g) = w.member("guard") {
            let n = |key| number(g, key);
            if n("limit")? > 0.0 {
                writeln!(
                    out,
                    "  load guard: lane limit {:.0} us, took {:.0} us in the last block; notes faded {:.0} for the lane, {:.0} for the lanes' total, {:.0} for lost blocks, {:.0} for the callback's time, {:.0} choked (a block about to be missed); {:.0} blocks lost",
                    n("limit")?, n("took")?, n("faded")?, n("fadedForTotal")?, n("fadedForLoss")?, n("fadedForDeadline")?, n("choked")?, n("lost")?
                )
                .map_err(io)?;
            }
        }
    }
    for w in workers {
        let run = field(w, "run")?;
        let (steady, startup) = (histogram(run, "steady")?, histogram(run, "startup")?);
        let worst = if startup.max_ns > steady.max_ns { startup } else { steady };
        let (ran, cpu, at) = (worst.max_ns as f64 / 1e3, worst.max_cpu_ns as f64 / 1e3, worst.max_at as f64 / 1e9);
        writeln!(out, "{}: worst block ran {ran:.0} us, its audio thread used {cpu:.0} us of CPU, at {at:.2} s", named(w)?).map_err(io)?;
    }
    writeln!(out, "startup: the first {:.0} blocks after a start (engine, device, Performance load, worker restart)\n", number(r, "warmupBlocks")?).map_err(io)?;
    table(&rows, out).map_err(io)
}

fn table(rows: &[Row], out: &mut impl Write) -> std::io::Result<()> {
    writeln!(out, "{:<24} {:<8} {:>8} {:>7} {:>7} {:>7} {:>9} {:>8}", "measurement", "", "blocks", "p50", "p99", "p99.9", "max", "max at s")?;
    for row in rows {
        summary(out, "steady", &row.name, &row.steady)?;
        if row.startup.count() > 0 {
            summary(out, "startup", "", &row.startup)?;
        }
    }
    write!(out, "\nsteady histograms, blocks per bucket:\n{:<14}", "bucket (us)")?;
    for i in 1..=rows.len() {
        write!(out, " {:>10}", format!("[{i}]"))?;
    }
    writeln!(out)?;
    for b in 0..BUCKETS {
        let counts: Vec<u64> = rows.iter().filter_map(|r| r.steady.counts.get(b).copied()).collect();
        if counts.iter().all(|&c| c == 0) {
            continue;
        }
        let upper = Histogram::upper_microseconds;
        let label = match b {
            0 => "< 16".to_owned(),
            _ if b + 1 == BUCKETS => format!(">= {}", upper(b - 1)),
            _ => format!("{}-{}", upper(b - 1), upper(b)),
        };
        write!(out, "{label:<14}")?;
        for count in counts {
            write!(out, " {count:10}")?;
        }
        writeln!(out)?;
    }
    for (i, row) in rows.iter().enumerate() {
        writeln!(out, "[{}] {}", i + 1, row.name)?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    fn options(args: &[&str]) -> Result<Options, String> {
        Options::parse(&args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>())
    }
    /// The tool's report from an engine that expects and answers `exchange`: its requests on lines starting "> ", what
    /// the engine sends on the others.
    fn played(exchange: &'static str, args: &[&str]) -> Result<String, String> {
        static RUN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let run = RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("oscairn-timing-{}-{run}.sock", std::process::id()));
        let listener = UnixListener::bind(&path).unwrap();
        let engine = std::thread::spawn(move || {
            let mut stream = BufReader::new(listener.accept().unwrap().0);
            for line in exchange.lines() {
                if let Some(expected) = line.strip_prefix("> ") {
                    let mut request = String::new();
                    stream.read_line(&mut request).unwrap();
                    assert_eq!(request.trim_end(), expected);
                } else {
                    stream.get_mut().write_all(format!("{line}\n").as_bytes()).unwrap();
                }
            }
        });
        let args: Vec<&str> = std::iter::once(path.to_str().unwrap()).chain(args.iter().copied()).collect();
        let mut out = Vec::new();
        let result = run_to(&args, &mut out);
        std::fs::remove_file(&path).unwrap();
        engine.join().unwrap();
        result.map(|()| String::from_utf8(out).unwrap())
    }
    fn run_to(args: &[&str], out: &mut Vec<u8>) -> Result<(), String> {
        run(&options(args)?, out)
    }

    /// report.txt is what the C++ tool this one replaced printed for the same exchange.
    #[test]
    fn prints_what_the_cpp_tool_printed() {
        let out = played(include_str!("../tests/exchange.txt"), &["--seconds", "0.2"]).unwrap();
        for (ours, theirs) in out.lines().zip(include_str!("../tests/report.txt").lines()) {
            assert_eq!(ours, theirs);
        }
        assert_eq!(out, include_str!("../tests/report.txt"));
    }

    #[test]
    fn says_what_is_wrong() {
        let status = "> {\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"session.status\",\"params\":{}}\n";
        assert_eq!(played(status, &[]).unwrap_err(), "the engine closed the connection");
        let refused = Box::leak(format!("{status}{{\"id\":1,\"error\":{{\"message\":\"no\"}}}}").into_boxed_str());
        assert_eq!(played(refused, &[]).unwrap_err(), "session.status: no");
        let empty = Box::leak(format!("{status}{{\"id\":1,\"result\":{{}}}}").into_boxed_str());
        assert_eq!(played(empty, &[]).unwrap_err(), "the engine's answer has no deadlineMisses");
        for bad in [&["--no-reset"][..], &[], &["s", "--seconds"], &["s", "--seconds", "-1"], &["s", "--seconds", "nan"], &["s", "--what"]] {
            assert!(options(bad).is_err(), "{bad:?}");
        }
        assert!(options(&["s", "--no-reset"]).is_ok_and(|o| o.wait.is_zero()));
    }
}
