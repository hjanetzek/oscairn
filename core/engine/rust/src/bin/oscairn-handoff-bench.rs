//! oscairn-handoff-bench (core/engine/rust/src/bench/handoff.rs says what it measures and its options).

#[cfg(unix)]
fn main() {
    match oscairn_engine_core::bench::handoff::run_main() {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    }
}
#[cfg(not(unix))]
fn main() {
    eprintln!("oscairn-handoff-bench is POSIX only");
}
