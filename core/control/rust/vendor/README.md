# Vendored crates

## samplepack

The reader and writer of Oscairn Sample Packs and waveforms, from the samplepack repository
(`https://github.com/oscairn/samplepack`, MIT, `LICENSE`), its `crates/samplepack`. The C++ links the same crate through
its C interface, which CMake fetches; cargo needs it before CMake has run and offline, so it is here for the Rust.

- `src/` as it is at the commit `OSCAIRN_SAMPLEPACK_COMMIT` in the top-level `CMakeLists.txt` names. The test
  `control-samplepack-vendor` fails when the two differ: copy the folder again when that commit moves.
- `Cargo.toml` is its manifest without its workspace.
