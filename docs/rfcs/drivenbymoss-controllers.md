# RFC drivenbymoss (draft): Controllers with modes, through DrivenByMoss, in Rust

Status: draft, 2026-12-17. Steps 1 and 2 done on branch `drivenbymoss` (2026-12-19); nothing upstream.

This is the second version of this draft. The first one hosted the library through its C
interface in the C++ Session. It was built and played on a Maschine Mk2 (pads, patterns, knobs;
branch `drivenbymoss-c++`, frozen on origin/main of 2026-11-27). It is not carried further:
- main is moving the Session to Rust ([RFC 0049](0049-control-layer-in-rust.md));
- RFC 0049's rule ("feature work until the switch") keeps new Session behaviour out of the C++.

Builds on:
- **Controller profiles** ([RFC 0024](0024-device-profiles.md)).
- **Physical controls, banks and instant controls** and **the pad map**
  ([RFC 0011](0011-performance-ui-and-editors.md#physical-controls),
  [RFC 0011](0011-performance-ui-and-editors.md#pads)).
- **The step sequencer** ([RFC 0012](0012-sync-external-midi-and-multi-device.md)).
- **The Rust Session** (RFC 0049).

The first controller is the Native Instruments Maschine Mk2: its pads, patterns and knobs.

## Progress

- [ ] 1. The library as a crate of the Rust workspace, behind the cargo feature `drivenbymoss` (the dependency and the feature built and tested, the catalog read, the CMake option `OSCAIRN_DRIVENBYMOSS`; the offline vendoring open)
- [x] 2. The host in the Rust control layer: instances, the backend, the tick, the model reporter; checked against the library's recorded Maschine Mk2 sessions (an instance started on a simulated clock sets up its note input and asks for the model; the library's two recorded Mk2 sessions replay as recorded, LEDs as the Java version's; the reporter sends the Session's parts, master, transport, undo, drum pads and playing notes change-only, everything again after `refresh` or a Performance load, and a value a command set again after 300 ms). The cursor device, clip and launcher are reported with steps 4 and 5; the configuration folder is `drivenbymoss` in the data home.
- [ ] 3. Notes played into one part, in the Rust graph
- [ ] 4. Maschine Mk2 pads, patterns and knobs on the Rust Session, checked on a simulated clock
  - done 2026-12-26: the step sequencer as the library's clip and launcher (`src/drivenbymoss/sequencer.rs`). The sequencer track behind a part (in its chain, or wired to it by a notes wire whose zones pass the track's channel), its patterns A and B as launcher slots (playing, queued at the next bar, selected), the shown pattern as the cursor clip on each step grid the controller's model setup asks for (its note clips), and the grid edits (toggle, set, clear, clear row/column/all, move a step's note) as undoable edits of the sequencer's parameters. Checked with the real step sequencer in a Session (also the startup Performance's shape: the sequencer in its own part, wired to the Synth);
  - checked on the hardware 2026-12-26, a Maschine JAM over USB with the startup Performance: its sequencer modes edit the step sequencer (the Note sequencer's 8-step grid paging through the 16 steps, the 16- and 32-step grids of the others, the Raindrop sequencer's whole-clip grid), clear columns and rows, and the clip's loop length sets the pattern's length;
  - done 2026-12-26: the cursor device (`src/drivenbymoss/device.rs`): the selected part's banks as the controller-mapping service pages a knob row eight wide, as up to eight parameter pages of eight, each slot by its name (a parameter by its own), value and text; a knob sets what its slot plays (a plugin parameter scaled to its range, a control, the part's level or mute; reset: the parameter's default), the page buttons choose among the banks, another part shows its first page. Checked with the Basic Synth in a Session; not yet on the hardware;
  - open: note repeat, the Mk2 cases on a simulated clock, the device on the hardware.
- [ ] 5. In the engine: MIDI in and out, ports bound by name, the in-process HID transport. Under way on the engine with `OSCAIRN_CONTROL=rust` (RFC 0049's #762–#764), on by default in a build with it since 2026-12-30 (`OSCAIRN_DRIVENBYMOSS=0` turns it off; the engine program's default, not the library's):
  - done: a controller bound to each input the catalog names, its raw messages kept from the parts; the library on a thread of its own (its objects are not `Send`, and it keeps state per thread), the control thread handing it MIDI and a model snapshot each tick and carrying out what comes back; MIDI out by the output's name through the engine shell (`hosts/audio/rust`: the Session's `set_drivenbymoss_output`, the shell's `Midi::sender_by_name`), sysex paced; the transport, tempo, undo, track bank, selection, level and mute carried out. Checked on a Session with a simulated Mk2 (LEDs out, a pad played and released, group B selecting the second part);
  - meanwhile: the note input plays on the control thread into the parts that take the controller's input (step 3 makes it one part); the device, clip and launcher wait for step 4;
  - done 2026-12-20: the in-process USB transport. A Maschine Mk2 or JAM connected over USB is bound (looked for once a second, unless a MIDI port binds it), the library drives it through `libdbm_nihost.so` and is polled every 2 ms between ticks; its pads' notes come back filtered and translated and play as the built-in keys' into the selected part alone (since 2026-12-30, `Session::note_to_part`; before, into every part taking the built-in keys), each release to the part its press went to, every part where the selected one takes no notes (a bus); the Mk2's own MIDI port stays closed (the engine shell skips the ports the host claims, `Midi::set_claimed`). The strips' pan is carried out. Checked on the hardware with a Maschine JAM: pads play the Basic Synth at velocity 127, each release to its press, chords overlapping; the strips set the parts' levels;
  - open: the Mk2 on the hardware, a Launchpad over MIDI ports.
- [ ] 6. Settings: choosing a DrivenByMoss controller for a port, its settings kept
- [ ] 7. More controllers: the Launch Control XL, a Launchpad

## Problem

Controller profiles (RFC 0024) describe controllers whose controls each do one thing: a knob
plays a target, a fader a level, a pad a note. That covers keyboards and simple pad and fader
boxes.

It does not cover the controllers musicians buy for a groovebox: a Maschine, a Launchpad, an APC,
a Push-style grid.
- Their pads play notes in one mode and edit steps in another, light up with what plays, and
  select clips and scenes.
- Their buttons change what everything else does.
- Some have displays.

A profile cannot describe that. RFC 0024 leaves open "how a profile declares controls with
displays of their own ... and what drives them". Writing each controller's modes for Oscairn
would repeat years of work that exists.

[DrivenByMoss](https://github.com/git-moss/DrivenByMoss) by Jürgen Moßgraber implements these
controllers for Bitwig Studio and Reaper:
- its views, modes, scales, note repeat, step sequencers and displays;
- for Launchpads, Maschines, APCs, Fire, MPC/Force, Push, Mackie MCU and HUI with extenders, and
  generic Flexi mappings.

[drivenbymoss-rust](https://github.com/hjanetzek/drivenbymoss-rust) (LGPL-3.0-only) is its port
to Rust. Its Bitwig extension is its most tested host, with conformance scenarios replayed
against the Java version.

## Outcome

Oscairn hosts DrivenByMoss as a second kind of controller support, beside controller profiles:

- **Controller profiles** stay for controllers whose controls each play one target (the SMK37
  Elite, a MODX M over USB), as now.
- **DrivenByMoss** takes a controller with modes, chosen for its port.
  - The engine runs it inside the Rust Session.
  - It reports parts, Sound banks, the pads' notes, the sequencer's patterns and the transport to
    it as the model of a DAW.
  - It carries out what the library asks.

A port is one of: a profile's, Mackie Control (Oscairn's own), ignored, or a DrivenByMoss
controller's.

## The library, as a crate

- **A Rust dependency, not a loaded library.** The crate `drivenbymoss` builds as an `rlib`
  beside its C interface. The Rust Session uses its API directly: no C header, no callbacks
  through pointers, no shared library to load. That is RFC 0049's rule: Rust parts call each
  other directly.
- **The API the host uses** (`drivenbymoss::app::App` and `drivenbymoss::backend::Backend`):

  | Call | What it does |
  | --- | --- |
  | `App::new_single(backend, config_path, uuid, app_version)` | one controller, its MIDI ports numbered 0.. by the host, its configuration file in `config_path` |
  | `start_infrastructure` | starts the controller |
  | `on_midi_event(device_id, bytes)` | MIDI from the controller |
  | `update_model(text)` or `update_model_bin(bytes)` | the host's model, as lines of `<address> <value>` or in the binary form |
  | `tick` | every 30 ms, from the host (no thread of the library's own) |
  | `set_time_ms` | a simulated clock, for tests |
  | `take_notifications` | the texts to show |
  | `take_setting_changes`, `formatted_document_settings` | settings, global and per document |
  | `enable_device_transport` | the library drives a Maschine itself over HID (`nihost`) |
  | `drivenbymoss::controller::catalog_json` | the controllers, their UUIDs and port names per OS, for matching ports |

- **What the host implements:** `Backend` takes the library's output:
  - typed commands (`send_command(&Cmd)`, not text);
  - MIDI out (`send_midi_data`);
  - notes "as if played" (`process_midi_arg`);
  - the note input's filters and key and velocity tables;
  - opening and closing the ports;
  - its log.
- **Its rules,** as for the C version:
  - `App` is single-threaded (`Rc`): one control thread owns it.
  - `Backend`'s methods run inside the call that caused them, and calling the `App` from them is
    not allowed. They only queue: a command is carried out after the call returns.
- **License:** LGPL-3.0-only, linked statically into an AGPL-3.0-or-later program. That is
  compatible. The LGPL's relinking condition holds because Oscairn's whole source is published.
  [CREDITS](../../CREDITS.md) credits Jürgen Moßgraber once it is in the build.
- **Optional:** the cargo feature `drivenbymoss` of `oscairn-control`, and `OSCAIRN_DRIVENBYMOSS`
  in CMake, which turns it on (off by default). The crate is pinned to a commit of its repository
  (a git dependency in `core/Cargo.toml`'s lock). A build without it has none of this RFC. The
  crate's `lua` feature (controller scripts in Lua 5.4, built from C by `mlua`) stays off until
  step 7.

## Where it runs

In the **engine**, in the Rust Session's control thread, beside the controller input (RFC 0049
section 5). A DrivenByMoss controller plays the same things as the controller-mapping service and
more, so it runs where that does, with any UI attached or none. RFC 0011 moved the mapping into
the engine because the app's path through the control API was too slow to play.

- **The tick.** Every 30 ms, per instance (the order of the Bitwig host's `tickLoop`):
  1. the MIDI the input thread queued from the controller goes in (`on_midi_event`);
  2. the model's changes are reported (`update_model`);
  3. `tick`;
  4. the commands the backend queued are carried out on the Session;
  5. its notifications go to the clients (`controllers.get`'s `notice`) and its changed settings
     are kept.
- **MIDI in.** The controller input already pushes each source's MIDI bytes from the MIDI thread
  (`ControllerMidi::push`). A port bound to a DrivenByMoss controller has its messages copied into
  the instance's bounded, lock-free queue, dropped and counted when full. If a message matches the
  note input, it is played (below). Nothing else from that input reaches the parts: the
  controller's buttons and knobs are the library's, as a Mackie port's are.
- **MIDI out.** `send_midi_data` goes to the port's output: LEDs, pad colours, sysex for displays.
  - Short messages are sent at once.
  - Sysex is queued and paced (about 1 KiB per 5 ms tick), so a display's update cannot hold up
    the control thread.
  - The Rust Session has no MIDI output to devices yet: the control surfaces' feedback (Mackie,
    knob feedback, lamps) is still the C++ engine shell's. This RFC asks for one output path that
    those and DrivenByMoss share (step 5).
- **In-process HID.** With `enable_device_transport` the library drives a Maschine itself over
  hidraw, with no MIDI ports and no `dbm-nihost` daemon. The first version needed the daemon (NI
  has no Linux driver), plus a udev rule, a user service, and the Mk2's own class-compliant port
  kept closed (`OSCAIRN_MIDI_EXCLUDE`). The in-process transport is preferred where it works; the
  daemon stays the fallback.

### Notes

The controller's pads do not go through the library's thread. DrivenByMoss gives the host what
to play, and the host plays it, as Bitwig's note inputs do.

- **What the library says:**
  - `set_note_input_filters(0, index, filters)` gives hex prefixes (`80`, `90`: the Mk2's notes
    off and on).
  - The key and velocity translation tables have 128 entries each: the note played (−1 blocks
    it) and the velocity played. They change with the view and the octave.
- **What the host does with it:**
  - It keeps the filters and tables per instance, swapped whole when they change (the MIDI thread
    reads them without a lock), and applies them on the MIDI thread.
  - A matching message is translated and played into the **selected part** (the part the
    controls follow, `controllers.view`), as Bitwig's note input plays its cursor track. A
    blocked note plays nothing.
  - The library still sees every message, because it lights the pads from them.
  - `process_midi_arg` (a chord's other notes, "as if played") is played the same way, from the
    control thread.
  - A release goes to the part its press went to, even after the selection or the table changed.
- **Note repeat** needs a repeater on the note input. Oscairn's arpeggiator (RFC 0032) could
  provide one. Until then its commands are refused.

### Notes into one part (step 3)

**A note played into one part** reaches that part's plugins and no other, wherever the part's
input comes from:
- Its connections from the graph's input.
- Its MIDI out taps and its harmony.
- Its own zones still apply.
- A release reaches the last Performance's plugins while they ring out.

Oscairn's graph has nothing like it today. The first version added it to the C++ graph and to
both engine cores, through `Session::partNote` and `Graph::setInputParts`. That code never went
upstream. Main's graph is Rust only since 2026-12-13, so this goes into the Rust graph:
- each input event carries the part it plays into, 0 for all;
- the input's note sources, harmonies and taps skip an event aimed at another part;
- a lock-free queue for the control thread's part notes, which the audio thread drains (at most
  64 a block).

It needs main's agreement, and after RFC 0049's switch it needs no C++ half.

## The model

DrivenByMoss sees a DAW: tracks, devices with parameter pages, a clip launcher, a step grid, a
browser, markers. The host reports what Oscairn has, in its terms, and leaves out the rest; the
library tolerates what is never reported (views stay empty). Reporting follows the Bitwig host's
`ModelReporter`:
- only what changed since the last report;
- everything again after `refresh` and after a Performance loads;
- items before their counts;
- `/host/features` first;
- a value the library set is reported again 300 ms later, for its takeover.

The binary form (`update_model_bin`) replaces the text form once both are measured.

| DrivenByMoss | Oscairn | Notes |
| --- | --- | --- |
| tracks (`/track/<p>/...`: exists, name, color, select, mute, solo, volume, pan) | the Performance's parts, in order; the selected part is the selected track | There is always a selected part while a Performance has one, or the pads go dark |
| master | the master level | |
| cursor device and its parameter pages | the selected part's banks as the controller-mapping service pages a knob row eight wide: Assign from its Sound's controls, then the role banks, then its effects | Pages of eight, as wide as the Mk2's knobs. A knob plays what a panel knob of that bank plays |
| drum pads (`/drum/pad/<i>/...`) | the notes the selected part plays from its pads: names from the Sound where it names them, else note names | Lighting only; which pad plays which note is the library's key table |
| playing notes | the notes the selected part plays, from the controller and from its sequencer track | Lights the pads with what plays |
| cursor clip and step grid (`/clip/...`, `/clip/grid/16x128/...`) | the step sequencer's track that plays the selected part, its shown pattern | Below |
| clip launcher slots | that track's patterns: slot 0 = A, slot 1 = B | Playing = the active pattern, queued = requested and not yet active |
| transport, tempo, undo | the transport, the tempo, the Session's undo | |
| scenes, markers, arranger, browser | not reported in the first steps | Oscairn's scenes are snapshots of a Performance, not launcher rows; the browser could become the Library later |

**The step grid on the sequencer.** Oscairn's sequencer has two tracks with two patterns each (A
and B) of up to 16 steps. Each step has one note, on or off, and a lock. The library's grid is 16
steps by 128 notes, in steps of a quarter beat.
- **Reported:** a grid step (x, note) is on where the track's step x is on with that note; the
  playhead and the loop (the track's length) go with it.
- **Edits:** `toggle`, `set`, `clear`, `clearRow`, `clearColumn` and `clearAll` set the steps'
  parameters as edits: undoable and saved with the Performance. A step holds one note, so a toggle
  of another note replaces it.
- **Refused:** step sizes other than a quarter beat, scrolling past 16, and the step attributes
  the sequencer lacks (`muted`, `duration`, `velocity`).
- **Drum patterns** need the sequencer to grow drum tracks, a step per row. The Mk2's drum step
  page edits one pad's 16 steps, so two pads cannot share a step.

## The Maschine Mk2

The first controller: it exercises pads, patterns and knobs at once, and is the port's most
complete conformance target for pads.

- **Transport:** in-process over HID (`enable_device_transport`), else through `dbm-nihost`'s ALSA
  ports `Maschine MK2 In` and `Maschine MK2 Out`.
- **Model setup:** eight tracks (the group buttons A–H select parts), a full flat track list. The
  note input takes notes on and off only.
- **Pads** (PAD MODE: Drum, Play, Chords):
  - Drum plays pads 36–51 shifted by the drum octave.
  - Play plays the scale in a 4 × 4 grid.
  - Chords plays a chord's other notes through `process_midi_arg`.
  - ACCENT fixes the velocity.
  - A pad lights while its note plays: pressed, or played by the sequencer.
- **Patterns:** STEP turns the pads into the 16 steps of the selected drum pad or of the last
  played note. PATTERN turns them into the launcher, where pads 1 and 2 queue patterns A and B.
- **Knobs:** in its device mode the eight knobs play the selected part's banks, a page at a time,
  with the bank's and the parameters' names on the displays. The Mk2 starts in its Volume mode
  (the parts' levels). The eighth button above the display (Parameters) reaches the device mode,
  and its up and down buttons page through the banks.
- **The real Shift:** the user's dbm-nihost sends the Mk2's real SHIFT, so the manual's "STEP LEFT
  = Shift" workaround does not apply: STEP LEFT is Stop.

### What the first version found on the hardware (2026-11-04 and 11-05)

These are checks the Rust host must pass again:

- **Every channel message and sysex must reach the controllers.** The C++ engine first handed
  the controllers only what the audio block takes (its performance controllers), so every Mk2
  button (all CCs) was dropped. Tests that fed the Session directly did not see it.
- **Levels and mutes the library sets must reach the sound,** through the live gains, not only
  the model.
- **CC 100 and 101 (group buttons A and B) must arrive.** JUCE's ALSA client was a MIDI 2.0 client,
  so the kernel held them back as RPN selections. midir's client should be MIDI 1.0, but that
  needs checking on the hardware.
- **What worked:** the pads, the buttons (PLAY, PAD MODE, STEP, PATTERN, the group buttons and
  Master ‹ ›), step edits on the sequencer, Shift + pad functions, the Volume mode's knobs, TEMPO,
  and the Filter bank's knobs.
- **Never checked on the hardware:** the displays' names, and the launcher's queued pattern.

## Implementation plan

Steps 1, 2 and 4 can be built now against the Rust Session, which runs in the replay harness
(`oscairn-replay-rust`) and its unit tests. Step 5 waits for RFC 0049's switch and the engine
shell's port (#23 stage 7). Step 3 waits for main's agreement on the graph.

1. **The crate in the build.**
   - `oscairn-control`'s optional dependency `drivenbymoss` (a git dependency at a pinned
     commit, `default-features = false`) and its feature `drivenbymoss`.
   - The core workspace's lock pins it; `OSCAIRN_UI_VENDOR` takes its crates for offline builds.
   - **Checked:** the crate builds and lists the Maschine Mk2 (`catalog_json`); the workspace
     builds and tests without the feature as before.
2. **The host.** `oscairn_control::drivenbymoss`:
   - an `Instance` per port (`App::new_single` with Oscairn's `Backend`), its configuration
     folder `drivenbymoss` in the data home;
   - the backend queuing typed commands, MIDI out, notes to play and the note input's tables;
   - the tick in the order above, on the host's clock (a simulated one in tests);
   - the model reporter: change-only, a dump after `refresh`, the report-again rule.
   - **Checked:** the library's recorded Maschine Mk2 sessions (pad modes, the global buttons)
     replayed through the instance give the same commands, MIDI and note input tables after every
     input, as the first version checked through the C interface.
3. **Notes into one part** in the Rust graph and engine core, as above.
   - **Checked:** a note into one part sounds only there, and its release reaches it, also across
     a Performance load (the first version's `control-pads` checks, as Rust tests).
4. **Maschine Mk2 on the Session.** Parts as tracks, the group buttons selecting parts, the note
   input into the selected part, the step grid and launcher on the sequencer, the transport,
   knobs on the banks.
   - **Checked:** on a simulated clock, with a Session of two parts, the first version's
     `drivenbymoss-host-mk2` cases:
     - Play's scale, Chords' notes and their releases, Drum's 36–51;
     - a release after the view changed;
     - group B selecting the second part;
     - ACCENT;
     - STEP + pad 13 putting the pad's note on step 13 (undo gives it back);
     - PATTERN + pad 2 queuing B;
     - Parameters and the page buttons on the banks.
5. **In the engine.** The engine shell binds a port whose trimmed name is a one-port controller's
   input in the catalog (as `ControllerPorts::applied()` does in C++), with the output the catalog
   pairs with it. MIDI in from the controller input's push, MIDI out through the shared output
   path, the in-process HID transport where the library opens the device.
   - **Checked on the hardware:** the list above, and the latency from a pad to sound.
6. **Settings.** Settings lists DrivenByMoss controllers among the choices for a matching port.
   The library's global settings stay in its configuration file; its document settings are saved
   with the Performance.
7. **More controllers.** The Launch Control XL (faders, knobs, buttons on the parts' levels,
   sends, mutes, solos); then a Launchpad (session view on the patterns, note view through the note
   input). With DrivenByMoss's Mackie MCU and HUI working, Oscairn's own Mackie Control is kept for
   builds without the library or replaced: decided then.

## Open questions

- Whether the pad map (RFC 0011) should drive the library's drum pads, so a KICK's pads and a
  Maschine's play the same notes.
- How the library's notifications and display texts reach Oscairn's own screen, for controllers
  without a display.
- Whether an instance runs in the engine process or in a helper process of its own (as plugins
  do, RFC 0010). The library catches its panics at its C boundary; called as a crate, the host
  wraps each call in `catch_unwind` the same way.
- Lua controllers: whether users' controller scripts become library items and package assets.
- Whether the binary model form (`update_model_bin`) is worth it on a small device, against the
  text form's simplicity: measured in step 4.

## Ruled out

- **Porting each controller's modes to Oscairn:** DrivenByMoss has them, tested against the
  original.
- **Running it in the app:** the app's path to the engine was measured too slow to play (RFC
  0011); the engine plays the controls.
- **Extending controller profiles with modes:** a profile describes controls, not a controller's
  behaviour; the two kinds stay apart.
- **The C interface and a shared library** (the first version): with the Session in Rust they
  add a seam with nothing on the other side.
- **Carrying the C++ host to main:** RFC 0049 keeps new Session behaviour out of the C++.
