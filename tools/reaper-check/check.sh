#!/bin/sh
# In the container (run.sh): one format's REAPER run. The temporary folder stays in the container, where the plugin's
# Unix sockets work (a folder shared with macOS has none).
set -eu
format=$1 out=/tmp/out
# The library: the Basic Synth alone, as the CLAP shell's test makes it, kept where the test made it.
OSCAIRN_KEEP_TEST_HOME=1 /build/plugin-cargo/*/release/examples/clap_shell /build/hosts/plugin-clap/Oscairn.clap \
	/build/plugins/oscairn-basic-synth.clap > /tmp/shell.log 2>&1 || { cat /tmp/shell.log; exit 1; }
home=$(ls -d /tmp/oscairn-clap-shell-test-*)
id=$(python3 -c "import sqlite3,sys; print(sqlite3.connect(sys.argv[1]).execute(\"select id from items where kind='performance'\").fetchone()[0])" "$home/library/index.sqlite")
mkdir -p ~/.clap ~/.vst3 $out
cp /build/hosts/plugin-clap/Oscairn.clap /build/core/oscairn-plugin-worker /build/hosts/plugin-clap/oscairn-widget-check ~/.clap/
cp -R /build/Release/Oscairn.vst3 ~/.vst3/
cp /build/core/oscairn-plugin-worker /build/hosts/plugin-clap/oscairn-widget-check ~/.vst3/Oscairn.vst3/Contents/*-linux/
Xvfb :9 -screen 0 1280x800x24 > /dev/null 2>&1 &
export DISPLAY=:9 OUT=$out FORMAT=$format OSCAIRN_DATA_HOME=$home OSCAIRN_BUNDLED_PLUGINS=/build/plugins
sleep 1
# The project is made with the Performance named, the way a pick in the editor would; the new REAPER has only the project's state.
PHASE=new OSCAIRN_CLAP_PERFORMANCE=$id timeout 240 /opt/reaper/reaper -nosplash -newinst /check/check.lua > $out/reaper.log 2>&1 || { tail $out/reaper.log; exit 1; }
PHASE=reopen timeout 240 /opt/reaper/reaper -nosplash -newinst /check/check.lua >> $out/reaper.log 2>&1 || { tail $out/reaper.log; exit 1; }
cp -R $out /out/$format
python3 /check/compare.py $out "$format"
