#!/bin/bash
# The dev branch's quick check after a rebase (RFC jack, draft; the fork hjanetzek/oscairn): the parts a rebase onto
# upstream breaks first, in about 15 minutes, before the full build and tests (the fork's arch-test) move dev.
#   1. clippy with -D warnings over the workspaces with dev's features (jack, drivenbymoss, lv2), which also finds what
#      a merge left that no longer compiles;
#   2. the tests of dev's own work: the modulation interface (the graph's records, tests/automation.rs, the TPI reader),
#      the plugin worker's wire (both readers, the hostile worker's description), a part's JACK ports and state, the
#      Performance's state, the parts' wiring, JACK MIDI in pieces, DrivenByMoss and its recorded Maschine Mk2 sessions
#      (from cargo's checkout of the pinned drivenbymoss-rust, or OSCAIRN_DBM_REPLAY_DIR);
#   3. what an upstream change meets in dev's additions without a conflict: the engine's command line and status
#      against the recorded parity, the UI's permission lists, its plugin scan and the JACK keyboard.
#
#   tools/rebase-check.sh [BUILD_DIR]     (default build; configured as below when it is not there)
#
# Builds the fixtures it needs in BUILD_DIR (a CMake build with OSCAIRN_ENGINE, OSCAIRN_JACK, OSCAIRN_DRIVENBYMOSS and
# OSCAIRN_LV2 on), runs every step even after one fails, and exits 1 when any did, naming them.
set -uo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
build=$(realpath -m "${1:-$root/build}")
rust=$(sed -n 's/^set(OSCAIRN_RUST_VERSION \([0-9.]*\))$/\1/p' "$root/CMakeLists.txt")
cargo=(cargo "+$rust")
failed=()
step() { # step NAME DIR COMMAND...: run COMMAND in DIR, timed; a failure is noted and the rest goes on
    local name=$1 dir=$2 began=$SECONDS
    shift 2
    echo "::group::$name"
    if (cd "$dir" && "$@"); then status=ok; else status=FAILED; failed+=("$name"); fi
    echo "::endgroup::"
    echo "== $status: $name ($((SECONDS - began)) s)"
}

if [ ! -f "$build/CMakeCache.txt" ]; then
    cmake -S "$root" -B "$build" -G Ninja -DCMAKE_BUILD_TYPE=Release -DOSCAIRN_ENGINE=ON -DOSCAIRN_JACK=ON \
        -DOSCAIRN_DRIVENBYMOSS=ON -DOSCAIRN_LV2=ON || exit 1
fi
fixtures=(kick-clap-fixture-normal kick-clap-fixture-v2 kick-clap-fixture-at-0.1.4 kick-clap-fixture-at-0.1.5
    kick-clap-fixture-at-0.1.6 kick-clap-fixture-at-0.2.0 kick-clap-fixture-at-1.0.0 kick-clap-fixture-at-1.2.0
    kick-clap-fixture-at-2.0.0 oscairn-audio-fixture oscairn-sysex-fixture oscairn-test-delay oscairn-protocol-hostile-worker
    oscairn-plugin-worker oscairn_basic_synth_build oscairn_step_sequencer_build oscairn_package_sign oscairn-engine_build)
step "build the fixtures, the worker and the engine" "$root" cmake --build "$build" --target "${fixtures[@]}"

export OSCAIRN_TEST_FIXTURE_V1=$build/core/clap-host/tests/kick-clap-fixture-normal.clap
export OSCAIRN_TEST_FIXTURE_V2=$build/core/clap-host/tests/kick-clap-fixture-v2.clap
export OSCAIRN_TEST_PLUGIN=$build/plugins/oscairn-basic-synth.clap
export OSCAIRN_TEST_SEQUENCER=$build/plugins/oscairn-step-sequencer.clap
export OSCAIRN_TEST_EFFECT=$build/plugins/oscairn-test-delay.clap
export OSCAIRN_TEST_AUDIO=$build/core/oscairn-audio-fixture.clap OSCAIRN_TEST_AUDIO_PORTS=$build/core/oscairn-audio-fixture.clap
export OSCAIRN_TEST_SYSEX=$build/core/oscairn-sysex-fixture.clap
export OSCAIRN_TEST_HOSTILE_WORKER=$build/core/oscairn-protocol-hostile-worker
export OSCAIRN_TEST_SIGN=$build/package-cargo/release/oscairn-sign OSCAIRN_VERSIONS_WORKER=$build/core/oscairn-plugin-worker
export RUSTUP_AUTO_INSTALL=0

# 1. Clippy, as CI's own steps run it, with dev's features
step "clippy: core (control with drivenbymoss and lv2, the engine core)" "$root/core" \
    "${cargo[@]}" clippy --locked --no-deps --all-targets -p oscairn-control -p oscairn-engine-core --features oscairn-control/drivenbymoss,oscairn-control/lv2 -- -D warnings
step "clippy: the audio host (jack, drivenbymoss, usb-gadget)" "$root/hosts/audio/rust" \
    "${cargo[@]}" clippy --locked --no-deps --all-targets --features jack,drivenbymoss,usb-gadget -- -D warnings
step "clippy: the engine shell (jack, drivenbymoss, shell)" "$root/core" \
    "${cargo[@]}" clippy --locked --no-deps --all-targets -p oscairn-engine-host --features jack,drivenbymoss,shell -- -D warnings
# The UI as CI's ui-rust lints it: --all-targets builds the library as itself too, not only as the tests' (cfg(test) items
# exist only there: a merge that leans on one passed `cargo test --lib` and broke every build of oscairn-ui).
step "clippy: the UI" "$root/ui" "${cargo[@]}" clippy --locked --all-targets -- -D warnings

# 2. dev's own work
step "engine core: the graph's records, both worker readers" "$root/core" "${cargo[@]}" test --locked -p oscairn-engine-core --lib
step "control: the Session (automation, rpc, DrivenByMoss)" "$root/core" \
    "${cargo[@]}" test --locked -p oscairn-control --features drivenbymoss --lib -- --test-threads=1
for t in automation part_ports part_state performance_state parts_wiring; do
    step "control: tests/$t" "$root/core" "${cargo[@]}" test --locked -p oscairn-control --test "$t" -- --test-threads=1
done
step "control: the hostile worker's description (worker_hostile parameters)" "$root/core" \
    "${cargo[@]}" test --locked -p oscairn-control --test worker_hostile -- --test-threads=1 --exact parameters
# The recorded Maschine Mk2 sessions of the drivenbymoss-rust revision control/rust/Cargo.toml pins: in cargo's own
# checkout of it once the step before built it, unless OSCAIRN_DBM_REPLAY_DIR names another folder.
if [ -z "${OSCAIRN_DBM_REPLAY_DIR:-}" ]; then
    rev=$(sed -n 's/.*drivenbymoss-rust", rev = "\([0-9a-f]\{7\}\).*/\1/p' "$root/core/control/rust/Cargo.toml")
    for dir in "${CARGO_HOME:-$HOME/.cargo}"/git/checkouts/drivenbymoss-rust-*/"$rev"/tests/conformance/maschine_mk2/replay; do
        [ -n "$rev" ] && [ -d "$dir" ] && export OSCAIRN_DBM_REPLAY_DIR=$dir && break
    done
fi
# Not found is a failure, not a skip: drivenbymoss_replay.rs passes without a word when it has no folder.
if [ -n "${OSCAIRN_DBM_REPLAY_DIR:-}" ] && [ -d "$OSCAIRN_DBM_REPLAY_DIR" ]; then
    step "control: DrivenByMoss replays ($OSCAIRN_DBM_REPLAY_DIR)" "$root/core" \
        "${cargo[@]}" test --locked -p oscairn-control --features drivenbymoss --test drivenbymoss_replay -- --test-threads=1
else
    echo "== FAILED: DrivenByMoss replays: no folder (${OSCAIRN_DBM_REPLAY_DIR:-none in the cargo checkouts of drivenbymoss-rust ${rev:-?}}); set OSCAIRN_DBM_REPLAY_DIR"
    failed+=("DrivenByMoss replays: no folder")
fi
step "audio host: TPI, JACK MIDI, the backend (jack; a server's tests skip)" "$root/hosts/audio/rust" \
    env OSCAIRN_TEST_PLUGINS="$build/plugins" OSCAIRN_TEST_MEMORY="$OSCAIRN_TEST_FIXTURE_V1" \
    "${cargo[@]}" test --locked --features jack,drivenbymoss,usb-gadget -- --test-threads=1

# 3. what upstream's changes meet in dev's additions
step "engine shell: parity of the command line, help and status" "$root" \
    python3 hosts/engine/tests/shell_parity.py "$build/hosts/engine/oscairn-engine" "$root/hosts/common/profiles/fantom-07.json" # the engine runs in a folder of its own
step "UI: the apps' permission lists, the plugin scan, the JACK keyboard" "$root/ui" \
    "${cargo[@]}" test --locked --lib -- apps::prompt scan:: piano::

if [ ${#failed[@]} -gt 0 ]; then
    printf 'rebase check: %d failed:\n' "${#failed[@]}"
    printf '  %s\n' "${failed[@]}"
    exit 1
fi
echo "rebase check: all passed"
