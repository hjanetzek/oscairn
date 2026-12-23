//! oscairn-rest-bench (core/engine/rust/src/bench/rest.rs says what it measures and its arguments).

#[cfg(unix)]
fn main() {
    if let Err(e) = oscairn_engine_core::bench::rest::run_main() {
        eprintln!("{e}");
        std::process::exit(2);
    }
}
#[cfg(not(unix))]
fn main() {
    eprintln!("oscairn-rest-bench is POSIX only");
}
