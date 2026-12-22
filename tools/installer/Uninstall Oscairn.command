#!/bin/sh
# Removes what the macOS installer installed (docs/desktop-installer.md): one DAW plugin format or more, or everything.
# Opened in the Finder it asks which; from a terminal:
#
#   "/Library/Application Support/Oscairn/Uninstall Oscairn.command" [clap] [vst3] [au] | all
set -euf
root=${OSCAIRN_UNINSTALL_ROOT:-} # the test's scratch folder; sudo drops it

fail() { echo "Nothing was removed: $*" >&2; exit 1; }

if [ $# = 0 ]; then
	echo "Remove Oscairn's DAW plugins (clap, vst3, au: one or more, with spaces between), or all of Oscairn (all)."
	printf 'Remove (Return alone removes nothing): '
	read -r answer || answer=
	set -- $answer
	[ $# != 0 ] || fail "no choice was made."
fi
for choice; do
	case $choice in (clap | vst3 | au | all) ;; (*) fail "\"$choice\" is not clap, vst3, au or all." ;; esac
done
[ -n "$root" ] || [ "$(id -u)" = 0 ] || exec sudo "$0" "$@"

remove() { # NAME PATH
	rm -rf "$root${2:?}"
	[ -n "$root" ] || pkgutil --forget "org.oscairn.installer.$1" > /dev/null 2>&1 || true
	echo "Removed $2"
}
for choice; do
	case $choice in (clap | all) remove clap /Library/Audio/Plug-Ins/CLAP/Oscairn.clap ;; esac
	case $choice in (vst3 | all) remove vst3 /Library/Audio/Plug-Ins/VST3/Oscairn.vst3 ;; esac
	case $choice in (au | all) remove au /Library/Audio/Plug-Ins/Components/Oscairn.component ;; esac
	if [ "$choice" = all ]; then
		remove app /Applications/Oscairn.app
		remove uninstaller "/Library/Application Support/Oscairn"
		echo "Your Performances, libraries and settings stay in Library/Application Support/Oscairn in your home folder."
	fi
done
