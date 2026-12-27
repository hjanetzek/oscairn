#!/bin/sh
# Plays the DAW plugin in REAPER for Linux, headless in Docker, as CLAP and as VST3 (#294, #295): notes, Slider 1's
# automation, render, save, and the project reopened in a new REAPER, whose render must equal the first.
#
#   tools/reaper-check/run.sh <build>
#
# <build> is a Linux build folder (a path, or a Docker volume's name) configured with -DOSCAIRN_DAW_FORMATS=ON, with the
# targets oscairn_clap oscairn_vst3 oscairn_basic_synth oscairn-plugin-worker built. Run by hand, not in CI: REAPER is
# evaluation software. Exits non-zero when a check fails; each format's renders, log and project are left in
# tools/reaper-check/out/.
set -eu
[ $# -eq 1 ] || { echo "usage: $0 <build folder or Docker volume>" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
docker build -q -t oscairn-reaper-check "$here" > /dev/null
rm -rf "$here/out" && mkdir "$here/out"
status=0
for format in CLAP VST3; do
	docker run --rm -v "$1:/build:ro" -v "$here:/check:ro" -v "$here/out:/out" oscairn-reaper-check sh /check/check.sh "$format" || status=1
done
exit $status
