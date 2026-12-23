//! oscairn-group-bench (core/engine/rust/src/bench/group.rs says what it measures and its arguments).

#[cfg(unix)]
fn main() {
    if let Err(e) = oscairn_engine_core::bench::group::run_main() {
        eprintln!("{e}");
        std::process::exit(2);
    }
}
#[cfg(not(unix))]
fn main() {
    eprintln!("oscairn-group-bench is POSIX only");
}
