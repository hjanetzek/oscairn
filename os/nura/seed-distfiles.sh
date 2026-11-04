#!/bin/sh
# Put the remote sources of the oscairn package (JUCE's wayland branch, the Sampler) into pmbootstrap's distfiles
# cache, so that "pmbootstrap build --src=... oscairn" (which skips $source) builds without network.
# Usage: seed-distfiles.sh [pmbootstrap config]   (needs sudo: the cache is owned by root)
set -eu

cfg=${1:-$HOME/.config/pmbootstrap-oscairn-duet.cfg}
work=$(sed -n 's/^work *= *//p' "$cfg")
[ -n "$work" ] || { echo "no work dir in $cfg" >&2; exit 1; }
dest="$work/cache_distfiles"
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Read the "name::url" entries and the sha512sums from the APKBUILD.
apkbuild="$here/oscairn/APKBUILD"
_jucecommit=$(sed -n 's/^_jucecommit=//p' "$apkbuild")
_samplercommit=$(sed -n 's/^_samplercommit=//p' "$apkbuild")
sed -n '/^source="/,/^"/p' "$apkbuild" | grep '::' | sed 's/^\t//' |
	sed "s/\$_jucecommit/$_jucecommit/g; s/\$_samplercommit/$_samplercommit/g" |
	while IFS= read -r entry; do
		name=${entry%%::*}
		url=${entry#*::}
		if [ -e "$dest/$name" ]; then
			echo "have $name"
			continue
		fi
		echo "fetch $name"
		curl -fsSL -o "$tmp/$name" "$url"
	done

sed -n '/^sha512sums="/,/^"/p' "$apkbuild" | grep '  ' > "$tmp/sha512sums"
for f in "$tmp"/*; do
	name=$(basename "$f")
	[ "$name" = sha512sums ] && continue
	(cd "$tmp" && grep "  $name\$" sha512sums | sha512sum -c -)
	sudo install -m 664 -g 300 "$f" "$dest/$name"
done
ls -l "$dest"
