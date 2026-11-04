# Sourced by /usr/share/cage-ui/cage-ui-session.sh: run Oscairn full-screen in cage.
# The session runs with "set -eu -o pipefail" (from cage-ui-autorotate.sh): never fail here.
# Settings (PipeWire quantum here; profile, arguments and scale in oscairn-kiosk): /etc/default/oscairn.

OSCAIRN_QUANTUM=128
[ -f /etc/default/oscairn ] && . /etc/default/oscairn

# A panel profile scales its layout to the window, so the outputs stay at scale 1 and Oscairn
# draws at the panel's resolution. An output scale would make the compositor scale Oscairn's
# buffer up instead (XWayland), which blurs text and icons.
oscairn_set_scale() {
	wlr-randr --json | jq -r '.[] | select(.enabled) | .name' |
	while read -r output; do
		wlr-randr --output "$output" --scale "$1"
	done
}
oscairn_set_scale 1 || true

# The engine opens its audio device once, at start-up, through ALSA "default", i.e. PipeWire.
# During login PipeWire is only socket-activated and WirePlumber has not set up a sink yet, so
# that open would fail. Wait (up to 10 s) until there is a default sink.
oscairn_wait_for_audio() {
	i=0
	while [ "$i" -lt 100 ]; do
		wpctl inspect @DEFAULT_AUDIO_SINK@ >/dev/null 2>&1 && return 0
		sleep 0.1
		i=$((i + 1))
	done
	return 1
}
oscairn_wait_for_audio || true

# The engine processes the profile's block (128 frames, 2.7 ms at 48 kHz). PipeWire picks its
# quantum from its clients, so force the same for the whole graph (fine for a kiosk); otherwise
# the ALSA device's period and PipeWire's differ and the engine's callbacks come unevenly.
if [ -n "$OSCAIRN_QUANTUM" ]; then
	pw-metadata -n settings 0 clock.force-quantum "$OSCAIRN_QUANTUM" >/dev/null 2>&1 || true
	export PIPEWIRE_LATENCY="$OSCAIRN_QUANTUM/48000"
fi

CAGE_UI_COMMAND=/usr/libexec/oscairn/oscairn-kiosk
