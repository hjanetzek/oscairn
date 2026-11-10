# Oscairn on postmarketOS / Nura

Packages for building Nura (formerly postmarketOS) images that boot straight into Oscairn,
running in a [cage](https://github.com/cage-kiosk/cage) kiosk session on PipeWire. The setup
follows the Kick port (`behringer-kick/Linux/nura`), which runs on the same device, and reuses
what was learned there: real-time limits, waiting for PipeWire, output scale, touchscreen
rotation, USB boot.

Unlike the Buildroot image in [`os/buildroot`](../README.md), this uses a ready distribution
(Alpine edge, musl, systemd) with its mainline device kernels.

| Target | Nura device | Profile | Status |
|---|---|---|---|
| Lenovo IdeaPad Duet (Chromebook) | `google-kukui` (mainline MediaTek kernel) | `lenovo-duet` | boots into Oscairn: native Wayland, OpenGL, touch |

## Packages

| Package | What it does |
|---|---|
| `oscairn/` | Builds Oscairn from this checkout for musl: `/usr/bin/Oscairn` (the app), `/usr/bin/oscairn-engine` (its audio engine helper), `oscairn-plugin-worker`, `oscairn-plugin-scan`, `oscairn-render`, `oscairn-midi-monitor`, the CLAP plugins in `/usr/lib/clap`, the themes in `/usr/share/oscairn/themes`; with LV2 hosting (Lilv); debug info in `oscairn-dbg` |
| `postmarketos-ui-oscairn/` | Kiosk UI: `postmarketos-base-ui-cage` + `oscairn` + `pipewire-alsa`. `/etc/cage-ui/oscairn.sh` keeps the outputs at scale 1, waits for PipeWire and forces its quantum to the engine's block; `/usr/libexec/oscairn/oscairn-kiosk` starts the app with the device's profile and restarts it if it exits; settings in `/etc/default/oscairn`; a `tinydm.service` drop-in raises the real-time and locked-memory limits |
| `oscairn-quirks-google-kukui/` | Lenovo Duet only: udev rule that rotates the touchscreen and pen (the Kick image's rule), and the CPU governor and idle settings applied before each session; installed automatically (`install_if` the device package and the Oscairn UI) |
| `deploy.sh` | Builds packages (`oscairn` from this checkout) and installs them on a running device over SSH (`pmbootstrap sideload`), optionally restarting the session |
| `seed-distfiles.sh` | Puts JUCE (its wayland branch, pinned) and the Sampler into pmbootstrap's distfiles cache, so `oscairn` builds offline |

Notes on `oscairn`:

- There is no source tarball yet: it is built from a local checkout with
  `pmbootstrap build --src=<checkout> oscairn`. `--src` skips `$source`, so `prepare()` takes JUCE
  and the Sampler from the distfiles cache (seeded by `seed-distfiles.sh`) and CMake builds with
  `FETCHCONTENT_FULLY_DISCONNECTED`. The build needs no network.
- The Sampler's commit is in the APKBUILD (`_samplercommit`) as well as in
  `plugins/CMakeLists.txt` and the Buildroot package; `prepare()` stops if the APKBUILD's differs.
- `-D_LARGEFILE64_SOURCE`, as for Kick: musl 1.2.4+ hides `stat64` and friends without it.
  JUCE 9 needs no musl patch (its glibc-only parts are guarded by `__GLIBC__`).
- **Wayland and OpenGL**: built against JUCE's `wayland` branch (`OSCAIRN_JUCE_WAYLAND`, pinned to
  a commit in `CMakeLists.txt` and `_jucecommit`) with `OSCAIRN_OPENGL`. In the cage session
  (`WAYLAND_DISPLAY` set) the app is a native Wayland client drawing through EGL, with no
  XWayland; without `WAYLAND_DISPLAY` it falls back to X11. `OSCAIRN_RENDERER=software` (in
  `/etc/default/oscairn`) draws in software instead. The app logs `oscairn: drawing with …`.
- Build type `RelWithDebInfo`, in `build-nura/` inside the `--src` copy (ignored by `.gitignore`,
  so rsync keeps it between `--lax` builds). Compile jobs: pmbootstrap's `jobs` setting (one
  per core by default), but at most one per 1.5 GB of available memory, since JUCE's modules are a
  few very large translation units (about 30 jobs on a 48-thread machine with 42 GB free).
- JUCE `dlopen()`s Wayland (client, cursor, EGL, xkbcommon) and X11, so those libraries are explicit `so:` dependencies. Audio is ALSA, which
  `pipewire-alsa` routes to PipeWire; the build has no JACK backend.
- The tests are not run in the package build (`!check`); run them on the build host.

## Host setup

As for Kick (see its README, "Host setup"): pmbootstrap 3.12.1 from git, static qemu-user
registered for aarch64 **without** the `P` flag, `multipath-tools`.

All commands below work when pasted into fish or bash, run from the oscairn checkout.

Write the pmbootstrap config (its own work directory; `ui = cage` until the kiosk package is
built). Skip this if `~/.config/pmbootstrap-oscairn-duet.cfg` exists:

```sh
printf '%s\n' '[pmbootstrap]' 'device = google-kukui' 'hostname = oscairn-duet' 'is_default_channel = False' 'locale = C.UTF-8' 'service_manager = systemd' 'ssh_key_glob = ~/.ssh/id_ed25519.pub' 'ssh_keys = True' 'timezone = Europe/Berlin' 'ui = cage' "user = $USER" "work = $HOME/postmarketos/oscairn" '' '[providers]' 'postmarketos-base-ui-audio-backend = postmarketos-base-ui-audio-backend-pipewire' '' '[mirrors]' > ~/.config/pmbootstrap-oscairn-duet.cfg
```

Initialise the work directory (interactive; answers as for Kick: channel **edge**, systemd,
audio backend **PipeWire**), link the packages into pmbootstrap's pmaports checkout and seed the
distfiles cache (needs sudo: the cache is owned by root):

```sh
pmbootstrap -c ~/.config/pmbootstrap-oscairn-duet.cfg init
ln -sfn "$PWD/os/nura" ~/.local/var/pmbootstrap/cache_git/pmaports/oscairn
os/nura/seed-distfiles.sh
```

(`~/.local/var/pmbootstrap/cache_git/pmaports` is pmbootstrap's default; check with
`pmbootstrap config aports`.)

## Build and install

Build the packages, `oscairn` first, and switch the UI to Oscairn:

```sh
pmbootstrap -c ~/.config/pmbootstrap-oscairn-duet.cfg build --arch aarch64 --src="$PWD" oscairn
pmbootstrap -c ~/.config/pmbootstrap-oscairn-duet.cfg build --arch aarch64 postmarketos-ui-oscairn
pmbootstrap -c ~/.config/pmbootstrap-oscairn-duet.cfg build --arch aarch64 oscairn-quirks-google-kukui
pmbootstrap -c ~/.config/pmbootstrap-oscairn-duet.cfg config ui oscairn
```

- With `--src`, pmbootstrap does not build missing dependencies, and `install` cannot build
  `oscairn` without a source: build it first.
- Build the noarch packages with `--arch aarch64`; otherwise pmbootstrap builds them for the host
  and pulls in an x86_64 `oscairn` without `--src`, which fails.
- `install_if` packages (the Duet quirks) are not built by `install`: build them by hand.
- `--src` builds get the version `<pkgver>_p<timestamp>`, so pmbootstrap warns that the local
  pmaports have another version; that is expected.

Write the image to a USB stick (8 GB or more; check the device with `lsblk` first):

```sh
pmbootstrap -c ~/.config/pmbootstrap-oscairn-duet.cfg install --sdcard=/dev/sdX
```

Booting the Duet from USB (developer mode, `crossystem dev_boot_usb=1`, Ctrl+U), Wi-Fi without
a screen keyboard and the pmbootstrap pitfalls between installs (`shutdown`, `wipefs`) are in
the Kick README; they apply unchanged.

The SSH key is installed: `ssh <user>@oscairn-duet.local`. The app's output goes to
`~/.local/state/tinydm.log`; the engine helper's to `/tmp/oscairn-*/engine-*.sock.log`.

## Updating a running device

```sh
os/nura/deploy.sh -r oscairn                    # build from this checkout, install, restart the session
os/nura/deploy.sh oscairn oscairn-dbg           # also install the debug info
os/nura/deploy.sh -n -H 192.168.178.93 postmarketos-ui-oscairn   # already built, other address
os/nura/deploy.sh -k -n oscairn postmarketos-ui-oscairn          # a device with the Kick image
```

`deploy.sh` reads the device's user and hostname from the pmbootstrap config (default
`~/.config/pmbootstrap-oscairn-duet.cfg`, host `<hostname>.local`), builds with `--lax` (keeps
the build chroot and the CMake build directory, so ninja rebuilds only what changed; `-S` for
a strict build) and installs with `pmbootstrap sideload`. A device whose image was built with
another work dir (e.g. the Kick image) rejects the packages with "UNTRUSTED signature"; `-k`
installs this work dir's key once. `-d` prints the commands.

The faster loops from the Kick README (ninja inside the kept chroot with crossdirect, a native
musl build in Docker) work the same way; the build directory is
`/tmp/pmbootstrap-local-source-copy/build-nura`.

## The session

`postmarketos-ui-oscairn` runs, in the cage session started by tinydm as the default user:

1. `/etc/cage-ui/oscairn.sh` (sourced by `cage-ui-session.sh`): sets every output to scale 1,
   waits up to 10 s for PipeWire's default sink and forces PipeWire's quantum to 128 frames
   (`OSCAIRN_QUANTUM`), the engine's block in the `lenovo-duet` profile.
2. `/usr/libexec/oscairn/oscairn-kiosk`: starts `Oscairn --plugins /usr/lib/clap --profile …`,
   with an unlimited locked-memory limit for the engine and its workers (RFC 0025), and restarts
   it two seconds after it exits.

Settings, in `/etc/default/oscairn` (a config file, kept on upgrades); `sudo systemctl restart
tinydm` applies them:

| Variable | Default | Meaning |
|---|---|---|
| `OSCAIRN_PROFILE` | `lenovo-duet` on the Duet (from the device tree), else the computer's own | `--profile`: a built-in name or a `.json` file |
| `OSCAIRN_ARGS` | empty | more arguments, e.g. `--play` or `--buffer-frames 256` |
| `OSCAIRN_QUANTUM` | `128` | PipeWire's quantum for the whole graph; empty lets PipeWire choose |
| `OSCAIRN_SCALE` | unset | UI scale, for the desktop profile (a panel profile fills the screen by itself) |
| `OSCAIRN_RENDERER` | `opengl` | `software` draws without OpenGL |
| `OSCAIRN_AUDIO_CPUS`, `OSCAIRN_UI_CPUS` | the profile's audio cores (the Duet's 5-7); the UI on the Duet 4, else unset | CPUs for the engine and for the UI (see Lenovo Duet, Audio cores) |

## Lenovo Duet

Everything specific to the Lenovo IdeaPad Duet (board krane, Nura device `google-kukui`).
Booting it from USB, Wi-Fi without a screen keyboard and USB hubs for audio and MIDI are in the
Kick README and its `DUET.md`; they apply unchanged.

### Hardware

| | |
|---|---|
| SoC | MediaTek MT8183 (Helio P60T), mainline kernel |
| CPUs | 0–3 Cortex-A53 (`CPU part 0xd03`, capacity 741), 4–7 Cortex-A73 (`0xd09`, capacity 1024), all up to 1.99 GHz |
| GPU | Mali-G72 MP3, Panfrost (Mesa) |
| Display | 1920×1200 DSI panel (`DSI-1`), mounted rotated (output transform 90) |
| Input | touchscreen and pen; keyboard cover (Google Hammer, USB) |
| Audio | built-in speakers and microphone, ALSA UCM profiles from `alsa-ucm-conf-cros`; no headphone jack |
| USB | one USB-C port, USB 2.0 only, behind a built-in multi-TT hub |

Check the CPU layout on the device with
`grep -E "processor|CPU part" /proc/cpuinfo` or `cat /sys/devices/system/cpu/cpu*/cpu_capacity`.

### Build

The `oscairn` package is compiled with `-mcpu=cortex-a73` on aarch64, JUCE and its bundled
libraries (HarfBuzz, libpng, zlib, …) included: tuned for the A73s, where the engine and the UI
run. The A73's instruction set is ARMv8.0 with CRC, so the same package runs on the A53s and on
other ARMv8 boards.

### Audio cores (RFC 0035)

The audio cores come from the profile, as for a Buildroot image (`os/scripts/audio-cores.py`):
the last `compute.realtimeCores` of `compute.cores`, at the instrument and pass-through levels,
with at least one core left for housekeeping. `lenovo-duet` has `realtimeCores: 3`, so the audio
cores are **5–7** (three of the four A73s) and the housekeeping cores 0–4; core 4, the A73 left
over, takes the UI.

- **The engine on the audio cores:** the app works the cores out from its profile and passes them
  to the engine (`OSCAIRN_AUDIO_CPUS`), which pins itself at its start, so all its threads run
  there: JUCE's ALSA thread (`SCHED_FIFO` 80 at its first callback), PipeWire's real-time data
  loop (`data-loop.0`, created by its ALSA plugin), the graph's helpers, and the plugin workers it
  starts (`SCHED_FIFO` 70). The engine logs `oscairn-engine: on CPUs 5-7`, the app `oscairn: audio
  cores 5-7 (the profile's)`.
- **Before each session,** `postmarketos-ui-oscairn`'s `/usr/libexec/oscairn/oscairn-audio-cores`
  runs as root (`tinydm.service.d/60-oscairn-audio-cores.conf`; a failure does not stop the
  session). It reads the profile from `/usr/share/oscairn/profiles` and, as a Buildroot image's
  session does, sets the audio cores' governor to `performance`, turns off their idle states slower
  to leave than a tenth of a block (on the Duet the A73s' `cpu-sleep` and `cluster-sleep-1`, 400
  and 650 µs, against 266 µs) and moves every interrupt it can to the housekeeping cores. It logs
  to the journal (`journalctl -u tinydm | grep oscairn-audio-cores`); a reboot restores the
  kernel's defaults. The Duet's A73s share one frequency policy, so core 4 runs at full clock too.
- **The UI:** the kiosk pins the app to core 4 (`OSCAIRN_UI_CPUS`, the app logs `oscairn: UI on
  CPUs 4`), with its OpenGL renderer thread.
- **Unlike a Buildroot image** the audio cores are not an isolated cpuset partition: the session
  here is a user's under systemd, which cannot move itself into a cgroup outside its own subtree,
  and a partition nested under systemd's slices needs every ancestor to be one. Only the engine is
  pinned; other processes may still run on the audio cores, and the kernel's command line has no
  `nohz_full`.

`OSCAIRN_AUDIO_CPUS` and `OSCAIRN_UI_CPUS` in `/etc/default/oscairn` replace the profile's cores
for the engine and the UI's (CPU lists, `5-7`, `4,5`; `OSCAIRN_UI_CPUS=` for no pinning). Check on
the device:

```sh
for p in $(pgrep -x oscairn-engine) $(pgrep -x Oscairn); do
	for t in /proc/$p/task/*; do echo "$(cat $t/comm) $(grep Cpus_allowed_list $t/status | cut -f2)"; done
done
cat /sys/devices/system/cpu/cpufreq/policy*/scaling_governor
grep . /sys/devices/system/cpu/cpu5/cpuidle/state*/disable
```

A kernel built with `-mcpu=cortex-a73` would gain little: the kernel uses no NEON, its hot paths
are hand-written assembly, and the A73 adds no instructions over the A53's ARMv8.0. The kernel
is already fully preemptible (`SMP PREEMPT`); `threadirqs` on the command line or a `PREEMPT_RT`
kernel are the next steps if xruns remain.

### Profile

`lenovo-duet` (built into the app, `hosts/standalone/profiles/lenovo-duet.json`): the touch
panel (255 mm across, for its density) shows the KICK's screen layout (`kick-screen`), filling the
screen; 128-frame audio blocks; reliability `instrument`; three audio cores (`realtimeCores`). Compute and audio values are estimates until measured.

### Display and drawing

- The app is a native Wayland client of cage (JUCE's `wayland` branch) and draws with OpenGL
  through EGL on Panfrost; `OSCAIRN_RENDERER=software` draws in software for comparison.
- It sets its window to the display's bounds, and the outputs stay at scale 1, so it draws at
  the panel's resolution.
- Kick (under XWayland) needed a workaround because JUCE missed cage's first resize of a
  desktop-sized window; Oscairn's panel window asks for the whole display itself and fills it.

### Touch

`oscairn-quirks-google-kukui` rotates the touchscreen and pen with libinput's calibration matrix
(`0 -1 1 1 0 0`, 90° clockwise) and maps them to `DSI-1`. The compositor rotates the output but
not touch input. The rule works in libinput, so it applies to Wayland and X11 clients alike;
details in the Kick README, "Lenovo Duet touchscreen".

### Audio

WirePlumber sets up the card from the Chromebook UCM profiles ("Built-in Audio Speaker" and the
internal microphone); the engine plays through ALSA `default`, i.e. PipeWire, at the forced
128-frame quantum. A USB audio interface appears as a second card; make it the default sink
with `wpctl set-default <id>` (the session waits for *a* default sink, which may be the
speaker).

### Device access

The image's hostname depends on the image: the Duet that ran Kick first is still `kick-duet`.
Reach it as `ssh jeff@kick-duet.local` (mDNS can take a few seconds); deploy with
`os/nura/deploy.sh -H kick-duet.local …`. Only one kiosk UI package may be installed: the cage
session sources every `/etc/cage-ui/*.sh` in alphabetical order and the last `CAGE_UI_COMMAND`
wins, so with `postmarketos-ui-kick` or `postmarketos-ui-zynthian` also installed, another app
starts (remove them with `sudo apk del postmarketos-ui-kick postmarketos-ui-zynthian`).

## Known issues

- The 128-frame quantum is a starting point; check `pw-top` for xruns and raise
  `OSCAIRN_QUANTUM` (and `--buffer-frames`) if it crackles.
- JUCE's ALSA thread, which calls the engine's audio callback, runs as `SCHED_OTHER` (JUCE asks
  for high, not real-time, priority); PipeWire's data loop in the engine is `SCHED_FIFO`. Seen on
  a desktop; whether the callback needs real-time priority on the Duet is to be measured.
- The effect of the CPU pinning, the governor and idle settings and `-mcpu=cortex-a73` on the
  Duet is not measured yet (`pw-top` xruns and DSP load before and after).
- OpenGL through Panfrost on the Duet is not measured yet (Kick's OpenGL renderer needed about
  61 % of a core at 1920×1200); compare with `OSCAIRN_RENDERER=software`.
