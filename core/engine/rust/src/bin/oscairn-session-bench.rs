//! oscairn-session-bench (core/engine/rust/src/bench/session.rs says what it measures and its arguments).

#[cfg(unix)]
fn main() {
    if let Err(e) = oscairn_engine_core::bench::session::run_main() {
        eprintln!("{e}");
        std::process::exit(2);
    }
}
#[cfg(not(unix))]
fn main() {
    eprintln!("oscairn-session-bench is POSIX only");
}
