# RFC mpc-plugins (draft): Akai MPC plugins, rebuilt from source

Status: draft, 2026-11-17; nothing built. Builds on the plugin workers
([RFC 0010](0010-plugin-worker-isolation.md)), the parameter pages and `oscairn.ui` hints
([RFC 0011](0011-performance-ui-and-editors.md), [`ui/GRID.md`](../../ui/GRID.md)), packages and
the repository ([RFC 0006](0006-packages-and-portability.md),
[RFC 0031](0031-package-repository-and-distribution.md)), and the Nura images
([`os/nura`](../../os/nura/README.md)).

**Scope:** only plugins whose source is published under a licence that lets Oscairn build and
pass them on. They are rebuilt as CLAP plugins for Oscairn's targets, first `aarch64` with musl
on Nura. No MPC binary is loaded, and Oscairn gets no VST2 hosting of any kind.

## Progress

- [ ] 1. A CLAP wrapper for Open MPC's engine interface (`mpc_engine_t`): three ports built and played on a Linux desktop
- [ ] 2. Their pages and knobs: the port's layout as `oscairn.ui` pages and tabs, its Q-Link order as the screen knobs
- [ ] 3. A CLAP entry point for the vendor SDK's framework (`mpc::Plugin`): the SDK's three examples built and played
- [ ] 4. Nura: a first set built for `aarch64-alpine-linux-musl` with pmbootstrap and played on the Duet
- [ ] 5. Recipes from the community catalogue: every portable entry with a pinned source, its licence and its targets
- [ ] 6. Upstream: the CLAP wrapper offered to Open MPC and the entry point to inMusic's SDK

## Problem

On 2026-11-12 inMusic released MPC OS 3.10.1 with a plugin SDK for its standalone MPC and Force
hardware, under the MIT licence
([SDK](https://github.com/inmusic-software/mpc-plugin-builder-sdk),
[Synthtopia](https://www.synthtopia.com/content/2026/11/12/akai-opens-mpc-3-to-vibe-coding-with-latest-update/),
[Synth Anatomy](https://synthanatomy.com/2026/11/akai-mpc-os-3-10-1-brings-mpc-plugin-sdk-for-custom-instrument-and-fx-plugins.html)).
A community, Open MPC, had built plugins for the MPC before that
([repository](https://github.com/open-mpc/mpc-vst-plugins)).

Its catalogue lists **261 entries**: 141 instruments, 108 effects and 12 add-ins, generated
2026-11-16 ([catalog.json](https://open-mpc.github.io/catalog.json)). They are made for the kind
of instrument Oscairn is:
- **The device:** a small Linux device with a touch screen and knobs, no plugin windows and no
  mouse.
- **The model:** parameters as the whole interface, the UI as data, a modest ARM CPU.

The plugins on the MPC are binaries, and of no use to Oscairn as they are:
- **CPUs:** 243 of the 261 latest versions are built for 32-bit ARM only, and 16 for AArch64.
- **libc:** all of them need glibc, where Nura has musl.
- **Format:** all speak the VST2 binary interface.

Their source, though, is mostly published. That decides this RFC: rebuild, don't host.

## What there is to rebuild

Counted on 2026-11-16 from the catalogue and each entry's repository (GitHub's language
statistics and file trees, 190 repositories):

| Entries | |
| --- | --- |
| 261 | in the catalogue |
| 12 | add-ins: changes to the MPC's own program (`LD_PRELOAD`), not plugins |
| 8 | under an open licence, but with no source in their repository (four Dragonfly reverbs, OsTirus, GHOST, Clif Tape, 8Bit Schmitter) |
| 12 | source published under a restrictive licence: PolyForm Noncommercial or Shield, MAME, two custom licences |
| **229** | **open licence and source in the repository** |

How those 229 are built:

| Entries | Built on |
| --- | --- |
| 216 | Open MPC's generic wrapper: a `vst.json`, a `params.json`, a layout, and an engine behind `mpc_engine_t` (`wrapper/engine.h`); the VST2 binary comes from `wrapper/vst2_wrap.c` |
| 10 | inMusic's SDK framework: a `plugin.json` and a class derived from `mpc::Plugin` (`framework/mpc_plugin.h`) |
| 3 | something of their own (Crate Digger, Magic Tape Echo, DJFX Looper) |

- **Licences of the 226 on the two wrappers:**
  - MIT: 127.
  - GPL-3.0 (only or later): 85.
  - AGPL-3.0: 9.
  - GPL-2.0, LGPL-3.0, BSD: 5.
- **Kinds:** 130 instruments and 96 effects.
- **What they are:**
  - Drum machines and grooveboxes, emulations, lo-fi and tape tools.
  - Ports of Ableton Move's Schwung engines, ports of Mutable Instruments modules.
  - Ports of plugins that also exist as CLAP or LV2: Dexed, Odin 2, OB-Xd, Helm, 34 Airwindows
    entries.

## Outcome

- **On the Duet:** an MPC port is an ordinary CLAP plugin, built for `aarch64` with musl and
  installed as a package.
  - It runs in a worker like any CLAP plugin.
  - It shows its pages and tabs as its author laid them out for the MPC's screen, and the screen
    knobs follow its Q-Link order.
  - Its state is saved in the Performance.
- **Everywhere else:** the same recipe builds it for the FANTOM-0 (glibc), a Linux desktop and
  macOS. Nothing in Oscairn's engine knows it came from the MPC.
- **The two wrappers** are MIT code beside the community's and the vendor's own, offered upstream,
  so a port's author can ship a CLAP build too.

## Open MPC's engine interface

`wrapper/engine.h` (50 lines) is the whole interface between a port's DSP and a plugin format:

```c
typedef struct {
    void *(*create)(const char *data_dir);
    void (*destroy)(void *inst);
    void (*midi)(void *inst, const uint8_t *msg, int len);
    void (*set_param)(void *inst, const char *key, const char *val);
    int  (*get_param)(void *inst, const char *key, char *buf, int buf_len);
    void (*render)(void *inst, int16_t *out_lr, int frames);                         /* instruments */
    void (*process)(void *inst, const int16_t *in_lr, int16_t *out_lr, int frames);  /* effects */
    void (*song_pos)(void *inst, double ppq, double bpm, int playing, int frames);   /* optional */
} mpc_engine_t;
const mpc_engine_t *mpc_engine(void);
```

- **Audio:** 44.1 kHz, interleaved 16-bit stereo, blocks of 128 frames (any count from 1 to 128
  with `SAMPLE_ACCURATE`).
- **Parameters:** string key and value pairs, whose keys, ranges, option lists and order come
  from the port's `params.json`. Order is locked in `params.lock`, append-only.
- **Optional `get_param` keys:**
  - `state`: the saved chunk.
  - `<key>_name` and `<key>_display`: dynamic names and value text.
  - `<key>:<n>`: preset names.
- **Optional weak symbols:** `mpc_engine_changed`, for values the engine changes itself.
- **Locking:** the wrapper never calls two of these at once for an instance.

The community already builds this interface as a second format: `wrapper/vst3_wrap.c` makes a
desktop VST3 plugin of any generic-wrapper port ([`docs/DESKTOP_VST3.md`](https://github.com/open-mpc/mpc-vst-plugins/blob/main/docs/DESKTOP_VST3.md)).
- It resamples to and from 44.1 kHz at any host rate (`wrapper/resample.h`, windowed sinc).
- An effect reports the 128-frame block as latency; an instrument renders ahead.
- Parameters keep their VST2 index as their ID, and CCs reach the engine as MIDI.
- State is the engine's `state` or `key=value` lines.
- Its identity is stable across builds.
- It leaves out what only an MPC needs (the parameter-0 hold, Q-Link tick counting, button
  debounce).

A CLAP wrapper is the same job, and simpler: CLAP takes notes and CCs as events, and has no
separate controller object.

## Design

### A CLAP wrapper for `mpc_engine_t`

`clap_wrap.c` sits beside `vst2_wrap.c` and `vst3_wrap.c`. It is built from the same generated
`params.h`, by the same build tool (`tools/build_port.sh`, or a CLAP twin of `build_vst3.sh`).

| CLAP | The engine |
| --- | --- |
| Plugin ID | `org.open-mpc.<vendor>.<uid>`, from `vst.json`: stable across builds and targets |
| Note and MIDI events | `midi()`: notes, CC, pitch bend and pressure as MIDI bytes, at the start of the engine block holding them, or at their frame with `SAMPLE_ACCURATE` |
| Parameters | One per `params.json` entry with its index as its ID: option lists stepped with their text, whole numbers stepped, text readouts read-only; set at the block start, as the engine takes them |
| Values the engine changes | `params` events out (presets, `mpc_engine_changed`, `display_rev`) |
| Transport | `song_pos()`, and the tempo for engines that follow it |
| State | The engine's `state`, or `key=value` lines, with the program |
| Presets | `vst.json` presets as a preset-discovery provider |
| Audio | 128-frame engine blocks through the community's resampler at the host's rate; 16-bit to and from float at the edge; an effect's latency reported (`clap.latency`: 179 frames at 48 kHz) |
| Engine data | `MODULE_SUBDIR` beside the library, found through `dladdr` as on the MPC |
| Window | None: the pages are data (below) |

- **Compile-time flag:** sources are compiled with `-DMPC_DESKTOP=1`, as the VST3 build does, so
  an engine leaves out drawing on the MPC's screen.
- **The device's MIDI port:** a MIDI generator on the MPC sends through an ALSA sequencer port of
  its own, because the MPC discards plugin MIDI. Under CLAP it should send note events out
  instead, so Oscairn can route them to parts like its own arpeggiator. That needs an optional
  output hook in `engine.h` (open question 3); until then such ports build without it.

### A CLAP entry point for the SDK's framework

- **What it adds:** `MPC_PLUGIN_ENTRY(Class)` turns an `mpc::Plugin` into `VSTPluginMain`. A
  second macro, or a header of its own, turns the same class into a CLAP plugin.
- **Mapping:**
  - Its parameters become CLAP parameters.
  - Its programs become presets.
  - Its chunk becomes state.
  - `ui.json` becomes `oscairn.ui` pages.
- **No resampling:** the framework is float and takes the rate and block size in `prepare`, so
  it needs neither the resampler nor 16-bit samples.
- **Coverage:** ten catalogue entries today, and every plugin written on the SDK from now on.

### Pages and knobs

- **What a port carries:**
  - A layout: `layout.conf`, from which the build makes `TUI.json`.
  - A Q-Link order per page: `Q-Links.json`, with variants such as `Q-Links - 8by1.json` for the
    Force.
- **What the wrapper declares:** both, through the `oscairn.ui` extension (draft 6, MIT,
  [oscairn-clap](https://github.com/oscairn/oscairn-clap)):
  - a page or tab per skin page, each parameter on its page;
  - widget hints where the layout names them (knob, fader, switch, list);
  - each page's knob order for the screen knobs.
- **What Oscairn does with it:** draws the pages in its own theme, as it does for every plugin.
  Images, film strips and custom drawing stay the MPC's.
- **In other hosts:** a host without `oscairn.ui` shows the generic parameter list.

### Building and packaging

- **A recipe per port:**
  - Its repository at a pinned release commit, its licence, and the wrapper it uses.
  - Its targets: `aarch64-alpine-linux-musl`, `aarch64-linux-gnu` (the FANTOM-0's Buildroot),
    `x86_64-linux-gnu`, macOS.
  - The catalogue's `repo`, `license`, `versions` and `tags` give most of it, so a script turns
    the catalogue into recipes.
  - Third-party DSP is vendored in the ports already (Open MPC's porting rule), so builds work
    offline.
- **On Nura:** a recipe becomes an APKBUILD, built with pmbootstrap like the `oscairn` package
  ([`os/nura`](../../os/nura/README.md)).
  - The first set goes into one aport, `oscairn-mpc-plugins`, holding a curated list, with a
    subpackage per plugin.
  - One APKBUILD per port follows once the build is routine.
- **Elsewhere:** the same recipes make RFC 0031's per-platform archives.
- **Licences:** each built plugin keeps its own licence, recorded in the package, with its
  source repository and commit. A CLAP plugin is a separate work for Oscairn, as the README
  says of every plugin. The GPL and AGPL ports are distributed with their source named and
  pinned.
- **Excluded from distribution:** the restrictive entries (PolyForm, MAME, custom). A user may
  build them for their own use under their terms; Oscairn's repository does not carry them.
- **Duplicates:** a plugin Oscairn can host as CLAP from its upstream (Dexed, Odin 2, OB-Xd,
  Airwindows) is built only if its MPC port adds something, such as pages laid out for a small
  screen.

### Placement

The plugins are CLAP plugins and are placed as any other (RFC 0010, RFC 0045): in a worker. The
catalogue's measured CPU for an entry, where it has one (36 entries), is the first cost for
placement until Oscairn has measured its own.

## Implementation plan

1. **The CLAP wrapper on a Linux desktop.**
   - Write `clap_wrap.c` against a checkout of Open MPC (`MPC_VST`), and build three MIT ports
     with it: an instrument, an effect and a `SAMPLE_ACCURATE` instrument.
   - Test them as Open MPC tests its ports (`tools/host_test.c`: instances, parameter round
     trip, options, MIDI to audio, state), through Oscairn's CLAP host and with
     `clap-validator`.
   - Play them in a Performance at 48 kHz, and save and restore it.
2. **Pages and knobs.** Translate the generated skin, or the layout, into `oscairn.ui` pages and
   knob orders. Check them in the Rust UI's parameter pages against the MPC skin's screenshots
   the ports publish.
3. **The SDK entry point.**
   - Build the SDK's SimpleSynth, StereoDelay and DrumSynth as CLAP plugins.
   - Compare each with its VST2 build at 44.1 kHz, sample for sample. The SDK's `host_sim`
     drives the VST2 side, as a test tool only.
4. **Nura.**
   - The `oscairn-mpc-plugins` aport with the first set.
   - Build it for `aarch64-alpine-linux-musl` with pmbootstrap, record each port's musl changes
     (expected few: the engines depend on nothing beyond `libc`, `libm`, `libpthread` and
     `libdl`), and play the set on the Duet.
   - Measure the resampler's cost on its cores.
5. **Recipes from the catalogue.** The script from `catalog.json` to recipes, a build of every
   portable entry for each target in CI, and a list of those that fail, with why.
6. **Upstream.** Offer `clap_wrap.c` and its build tool to Open MPC (MIT), and the entry point to
   inMusic's SDK (MIT), whose `plugin.json` keeps a `format` key "so other formats can be added
   later".

## Open questions

1. **musl.** How many engines build for musl unchanged? Nothing in the porting rules depends on
   glibc beyond its symbol versions, but nobody has tried. Step 4 counts them.
2. **44.1 kHz and 16 bits.** The engine interface fixes both. Resampling costs CPU on a
   Cortex-A53 and adds 128 frames of latency to every effect; 16-bit samples limit the dynamic
   range.
   - Should Open MPC be asked for an optional float path at the host's rate (`render_f32`,
     `process_f32` with a `prepare(rate)`), which an engine adds when it can?
   - Or is the resampled path good enough for these plugins, many of which are lo-fi by design?
3. **MIDI out.** The catalogue has 22 entries tagged MIDI, 14 sequencers and 12 arpeggiators;
   on the MPC they send through an ALSA port of their own. An optional `midi_out` hook in
   `engine.h`, which the CLAP wrapper turns into note events, would make them note effects in
   Oscairn. It needs Open MPC's agreement and a change in each such engine.
4. **Where the wrappers live.**
   - Upstream (Open MPC, the SDK) is where port authors would find them.
   - Until they are accepted, `plugins/mpc-clap` in this repository, under MIT?
5. **Which ports first.** Those Oscairn has nothing like: drum machines, the Schwung and Mutable
   engines, grooveboxes. Or a spread across kinds, to find the wrapper's gaps quickly?
6. **RFC 0022's prior-art row** for the MPC says third-party plugins cannot be installed. That is
   out of date since MPC OS 3.10.1.

## Ruled out

- **Loading MPC binaries.** It would need:
  - a VST2 adapter;
  - a 32-bit ARM worker for the 243 armv7-only builds, on kernels whose support for 32-bit
    programs is unknown, and which newer Arm cores (Cortex-A715, X2 onwards) no longer have;
  - and a glibc runtime on Nura.
  Rebuilding from source needs none of it, and works on desktops too.
- **Entries without source, and restrictive licences:** 20 entries (8 and 12). They are not
  built or carried.
- **The add-ins and device patches.** They change the MPC's program, not plugins.
- **A VST2 wrapper or host in Oscairn.** The CLAP wrapper replaces VST2 at the plugin side, and
  [architecture.md](../architecture.md)'s "VST2 compatibility is not promised" stays as it is.
- **Using "VST" in Oscairn's interface.** It is Steinberg's trademark; these are "MPC ports".
