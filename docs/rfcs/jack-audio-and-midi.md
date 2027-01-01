# RFC jack (draft): JACK audio and MIDI

Status: draft, 2026-12-29. Steps 1 and 2 built on branch `dev` (2026-12-29); nothing upstream.

The engine as one JACK client on Linux: its external ports' channels as JACK audio ports and its
MIDI endpoints as JACK MIDI ports, so a patchbay (qpwgraph, Carla, Patchage) connects other
programs to the graph. On a desktop with PipeWire the same client runs through `pipewire-jack`.

The first host to run it is zynthian: Oscairn as an engine type there, as the norns engine runs
SuperCollider (zynthian-ui branch `norns`, `zyngine/zynthian_engine_norns.py`). Its needs are in
[In zynthian](#in-zynthian).

Builds on:
- **External ports and routes** ([architecture](../architecture.md#audio-ports-and-hardware-routing),
  [control protocol](../control-protocol.md#audio-routing),
  [audio device channels](../../hosts/README.md#audio-device-channels)).
- **USB audio as a routable input** (#438): a port of its own and a direct path.
- **Virtual App MIDI sources and audio inputs** (#985): `apps.registerSource`, `EndpointKind::App`,
  `ports.list`; its slice 2, an App's audio input with a direct path to the main outputs.
- **Sidechain sources** (#830) and **MIDI out from parts**
  ([RFC 0012](0012-sync-external-midi-and-multi-device.md)).
- **Hardware services and engine backends** ([RFC 0004](0004-hardware-services.md)).

## Progress

- [x] 1. The JACK backend: one client, its audio ports the logical channels of the external ports
  - built 2026-12-29: `hosts/audio/rust/src/jack_backend.rs`, `Backend::Jack` beside cpal's and the null one (cargo
    feature `jack`, CMake `OSCAIRN_JACK`), `--audio jack`, `--jack-name`, `--jack-connect physical|none`; MIDI stays the
    system's. Tested in an Arch VM on `jackd -d dummy` (`tests/jack_backend.rs`, `OSCAIRN_TEST_JACK=1`; shown failing
    with the block cutting and the exact name each taken out): two outputs and an input heard by a second client, a
    doubled server period played in the stream's blocks, one client per name. The engine there: the startup
    Performance's note on `out_1`/`out_2`; no server at the start plays on the system's device; a server killed and
    started again is found again (the device watch's tries, at most 10 s apart).
  - found: with four outputs the startup Performance is silent on main, with the null device too: a part's stereo
    wire into a wider port is left unconnected, by upstream's channel rules ("stereo to four channels needs an
    explicit choice"); the part slots don't need it, each a two-channel port of its own.
- [x] 2. JACK MIDI: ports as MIDI endpoints, in and out on the audio thread at their frames
  - built 2026-12-29: the client's ports `midi_in` and `midi_out` (`port_midi.rs`'s rings between the process
    callback, the engine's and the control thread); endpoints of the kind `jack`, the device rule kind `jack`
    (decided by the owner 2026-12-29; `EndpointKind::Jack`, saved in Performances, listed by `session.status`, in the
    UI's pickers as "JACK MIDI"); the system's MIDI ports beside them only with `--jack-system-midi on` (decided by the
    owner 2026-12-29: off by default, so zynthian does not hear each note twice). Since 2026-12-30 (the owner: "detect
    whether pipewire-jack/jack is available and use it automatically") a JACK build takes JACK where no `--audio` is
    given (the desktop app's engine), the system's MIDI ports then open beside it unless `--jack-system-midi off`, so
    the desktop's keyboards play; `--audio system` keeps to the system's devices (`hosts/engine/rust/src/options.rs`). Tested: `tests/jack_backend.rs` in
    the VM (a note at frame 100 reaches the block at frame 100 under its source number; one sent at frame 10 leaves at
    frame 10; shown failing with each frame taken out), `core/control/rust/tests/jack_endpoints.rs` and the UI's
    tests (rules of the kind, saved and opened again). The engine there: `jack_midiseq`'s notes into `midi_in` play the
    startup Performance's synth.
  - built 2026-12-30 (the owner: "show all the jack midi sources in the 'Midi Controller config', one midi_in input port
    is probably not sufficient"): `--jack-midi-sources on` lists each other client's MIDI output as an input of its own
    (`jack:from:<k>`, named by the source port, kind `jack`), at most 32, each keeping its number while it is there;
    the engine opening one makes the client's port `from_<k+1>` and connects the source to it (the part slots'
    lock-free exchange), and closing it, or the source going, unregisters it. The server's port and client notices
    and a look each second keep the list current. With JACK taken for the engine (no `--audio`), sources are on and
    the system's ports stay beside them only while the server lists no physical MIDI outputs (a plain jackd without
    a2jmidid; with PipeWire's bridge each device is then a source, there once); `--audio jack` keeps both off, so
    zynthian's routing is unchanged. Tested: `tests/jack_backend.rs` in the VM at periods 128, 256 and 1024 (listed,
    opened, a note under its number, closed, opened again, gone; shown failing with the listing and with the reading
    taken out), and the engine there: a keyboard client's note through its own input plays a part.
  - not yet: SysEx and MIDI clock over JACK; Mackie feedback and DrivenByMoss' messages go to the system's ports only;
    the other clients' MIDI inputs as outputs of their own (the sources' counterpart).
- [ ] 3. More named audio ports: what the host configures, listed by `ports.list` and the Routing screen
- [ ] 4. Tests on a JACK server of their own (the dummy driver), and the desktop checked by hand
- [ ] 5. Oscairn as zynthian's main engine, the whole Performance as one chain (zynthian-ui),
      checked by its scenario tests in a VM
- [x] 6. Parameter modulation from the host: the TPI of clapjack and zynthian, read by the engine
      ([below](#parameter-modulation-from-the-host-proposed-2026-12-29))
  - built 2026-12-29 (the owner's go after the reviews): `hosts/audio/rust/src/tpi.rs` (the area, `--automation-fd`,
    read in the audio callback every cycle at the records' frames, `reader_alive`, `n_targets` 4096), the JACK
    client's `order` port and each block's JACK time for frame-stamped records; `GraphAudio::automate` (glides of a
    record's duration and start, log, modulation glides), the targets' table, `automation.target`/`release`/`base`,
    `automation.dropped`, the base held in the plugin while a document is written, no `params.changed` echo,
    `params.list`'s `logarithmic` (LV2) and `modulatable`, status and the `automation` capability. Tested: tpi.rs's
    reader, the graph's records, tests/automation.rs (each shown failing), and the engine with a writer of its own:
    Basic Synth's Level `SET` to 0, `RAMP` back, `MOD` down, `RELEASE` heard on its part's meter.
  - open: the base is in the plugin while a save writes it (audible for that moment); RFC 0002's lane modulation
    and a TPI offset on one parameter are not summed (the last wins); `params.get` does not learn automated values;
    the descriptor over the socket. (A `RAMP` replacing a glide mid-block now plays the old one up to its frame and
    takes over from there: zynthian's chained segments had stood still at each joint.)

## Problem

On Linux the engine opens its devices through cpal on ALSA and midir on the ALSA sequencer
(`hosts/audio-device`). Other programs can't reach the graph:
- A DAW, a looper or a recorder on the same computer can't take a part's sound, or give the
  graph a sidechain or an effect's input, without a loopback device.
- MIDI between programs goes through ALSA sequencer ports, timed by the wall clock on midir's
  threads, not by the audio period.
- With PipeWire the engine's stream shows as one ALSA client with the device's channels, not as
  the graph's channels.

Zynthian, MOD and most Linux audio setups connect programs through JACK. Upstream's routing model
already has what is needed inside the graph:
- one external input port and one external output port, each with the logical channels chosen
  with `--audio-inputs` and `--audio-outputs`;
- routes by channel ranges, so channels 2/3 can be a cue or a part's own output, apart from the
  main 0/1;
- USB audio as a second input port (#438), with a direct path while a Performance does not route
  it.

What is missing is a backend that shows those channels and the MIDI endpoints as JACK ports.

## Outcome

- `oscairn-engine --audio jack` (or a setting) runs the engine as a JACK client named `oscairn`,
  or the name given (`--jack-name`): a fixed name, never one JACK makes unique, so a host that
  connects by name finds it.
- Its JACK audio ports are the external ports' logical channels, `in_1`... and `out_1`... (as JACK's own
  `system:playback_1`), and they keep their names across Performances.
- A part routed to output channels 2/3 plays into JACK ports 3 and 4; a JACK input port is a
  device input to a part, a sidechain or a wire, as today.
- JACK MIDI ports are MIDI endpoints: an input is a source the parts' device rules pick, an output
  a place `parts.midiOut` sends to.
- Audio, MIDI in and MIDI out run in the JACK process callback, each MIDI message at its frame.
- Without a JACK server the engine opens cpal as today and says so once; builds for devices
  without JACK have the backend compiled out.

## The backend (step 1)

The host's backends are an enum (`Backend::System(CpalBackend)`, `Backend::Null(NullBackend)`,
`hosts/audio/rust/src/audio_host/devices.rs:25`), chosen in `devices.rs:287`. A third,
`Backend::Jack`, behind the cargo feature `jack` of `hosts/audio/rust`, on the `jack` crate (0.14,
already in the dependency tree through cpal).

Why not cpal's own JACK host (cpal 0.18, feature `jack`):
- it opens two clients, `<name>_in` and `<name>_out` ("until we have duplex streams",
  `cpal/src/host/jack/mod.rs:32`), so input and output are separate periods;
- it connects itself to the system ports (`device.rs:249`, `332`);
- its ports are numbered, not named, and it has no MIDI.

The backend:
- **One client, one process callback**, calling the same `AudioSink::process(inputs, outputs,
  frames)` as cpal does (`hosts/audio/rust/src/null_backend.rs:88`). Its input and output
  slices are the JACK port buffers; no ring between an input and an output stream, as cpal's
  input needs now (`hosts/audio-device/src/host.rs:421`).
- **Ports registered on the control thread**, before the client activates; none in the callback.
- **The server's thread** is left at its priority and cores: the engine raises and places a device's thread itself
  (`EngineAudio::join`), not JACK's.
- **The rate and the period are the server's.** The Session's `max_frames` is fixed per graph, so a
  longer period from the server (its buffer-size callback) is played in blocks of the period the stream opened at,
  and a shorter one fits them; the Session is not made again.
- **Connections:** by default the main pair connects to the system playback ports, as the device
  does now; `--jack-connect none` leaves every port unconnected, for a patchbay or a host that owns
  the graph (zynthian's zynautoconnect) to do it.
- **Ready:** every port is registered before the engine reports that it is ready (PipeWire's
  JACK shows ports late; a host connects them once the engine says it is ready).
- **Time:** the frame time is 64 bits wide (or `jack_get_time`): a 32-bit JACK frame time wraps
  after 2^31 frames, about 12 hours at 48 kHz, and froze the norns engine's clock on a
  long-running PipeWire.
- **Faults:** no server at the start: the system's devices play, and the engine says so once. A server that goes
  away (its shutdown callback) is a lost device: the host's watch opens the client again once a server answers
  (half a second apart, then every 10 s); it does not move to the system's devices meanwhile. xruns count in the
  stream's statistics.
- **Freewheel** (JACK's offline mode) is not followed: the engine plays in real time only.

## JACK MIDI (step 2)

**In:** today a MIDI message goes through `Shared::incoming` (`audio_host/callback.rs:175`),
which stamps it with the wall clock and takes a mutex for the ring. That is right for midir's
threads, not for JACK's real-time thread. A JACK MIDI input instead hands its events to the block
being processed, with their frame offsets and source numbers, through a path that takes no lock
and allocates nothing. They are timed better than the wall clock gives.

**Out:** the callback knows each outgoing message's frame (`m.time`, `callback.rs:423`), so a
JACK MIDI output writes it at that frame, where the sender thread now waits for its time.

**Endpoints:** each JACK MIDI input port is a MIDI endpoint with a source number of its own, as a
USB keyboard or an App source is (`EndpointKind`, `core/control/rust/src/session/parts.rs:138`;
#985 adds `App`). Decided (the owner, 2026-12-29): a kind of its own, `Jack`, with a device rule kind `jack`, as
#985 added `app`:
- a part picks "every JACK MIDI input" without knowing the setup's port names (zynthian feeds the
  engine through a port of its router, whose `zynthian:…` names differ by setup);
- the UI can label and group them, and a Performance made on a desktop with USB keyboards keeps
  working under JACK.

Against it: one more kind in the device rules, the Performance format and the pickers; and a kind
says how a message arrives, not what plays it (a keyboard through a2jmidid, a DAW, a router).
`Port` with a name rule would need no format change, but `Port` is a physical DIN or TRS port with
a number, and names tie a Performance to one setup. The limits stay: 64 sources and 63 MIDI outputs (the `u64` masks).
By default one input and one output (`midi_in`, `midi_out`), more by configuration.

## More named audio ports (step 3)

Channels on the device ports are enough for part outputs and inputs: routes take channel ranges
already. Named ports beyond them, for example a pair per program ("Looper in", "DAW return"),
follow #438 and #985:
- each is an external port of its own in the graph's layout (`ChannelMap::layout`,
  `hosts/audio/rust/src/channel_map.rs:443`), as `USB audio` is, with a stable ID;
- listed in `graph.get`'s `audioInputs`/`audioOutputs` and `ports.list`, and offered on the
  Routing screen and in the part input and sidechain pickers;
- decided (the owner, 2026-12-29): **silent until routed**, routed by hand or by the host's engine (zynthian's engine
  class configures it), unlike USB audio and #985's App audio inputs, which play
  through a direct path to the main outputs while the playing Performance does not route them.
  A JACK input is connected on purpose, by a patchbay or a host, to be processed:
  - in zynthian the mixer strip already monitors the chain's inputs, so a direct path plays them
    twice, and feeds back with a microphone (the norns engine had to turn its pass-through off);
  - a program connected to the engine's input and output would loop through the direct path.

  Against it: two rules inside Oscairn for external inputs, and a Performance that does not route a
  connected input is silent, which the Routing screen has to show ("not routed"). No setting turns a direct path
  on.

The layout is fixed when the graph is built (`Graph::with_layout`,
`core/engine/rust/src/graph.rs:484`; a replacement with another output count is refused,
`graph.rs:1458`), so the ports are configured at startup. A Performance that names a port the
layout lacks loads and routes nothing, as today (the test
`a_file_naming_an_input_port_there_is_not_leaves_the_direct_path_and_a_broken_one_is_refused`,
`hosts/audio/rust/tests/usb_audio.rs:319`). Ports that
come and go at run time need a new layout at a Performance switch; not part of this RFC.

Not checked yet: the routes to output channels other than the first port's main pair at run time.
`compile` treats only wires into the first output port as the main output, with the master's
gain (`core/control/rust/src/session/parts.rs:2232`); the others take no master gain.

## In zynthian

Oscairn is the main engine and zynthian manages it: one Oscairn process for the whole device, as
the norns engine shares one SuperCollider server among its chains. zynthian starts and stops it,
gives it MIDI and audio, mixes its outputs and keeps its state in snapshots; the parts, their
routing, effects and Sounds are the Performance's, inside one graph.

Why one process, not one per chain:
- a Performance's parts, buses, sends and sidechains are routes of one graph, sample-accurate;
  as processes they would be JACK connections, a period apart (as [Ruled out](#ruled-out) says of
  JACK between plugins);
- one sample cache and one voice budget: under load the engine sheds voices across every part
  rather than a process each overloading alone;
- a plugin that crashes is restarted in its worker without the engine
  ([RFC 0010](0010-plugin-worker-isolation.md)), so a process per chain adds little isolation.

Against it: the engine ending stops every part, and one control socket serves them all.

### Step 5: the whole Performance as one chain

A zynthian engine class (zynthian-ui's, `zyngine/zynthian_engine_oscairn.py`) whose one chain is
the Oscairn Performance:
- **The process:** the class starts it at the chain's first use and ends it with the chain
  (zynthian's base engine: a command and its environment), with a fixed client name (`oscairn`),
  notices one that ends at once, and ends leftovers of an earlier zynthian at the first start.
- **Ports by name:** zynautoconnect connects by a regex on the client and ports. The chain wires
  the first two outputs (the main pair) to its mixer strip; further output pairs (a part routed to
  channels 3/4) are left for routes by hand or the class's own port routes
  (zynautoconnect's `add_processor_port_routes`).
- **No connections of its own** (`--jack-connect none`): zynthian owns the JACK graph.
- **MIDI:** the chain's one JACK MIDI input with every channel (`midi_chan` off in the class); the
  Performance's parts take their channels and zones as they do from any input.
- **Ready and loading:** the engine reports "loading, n %" and "ready" (zynthian's UI shows the
  class's `get_loading`), and its ports exist before "ready" (PipeWire's JACK shows them late).
- **Presets:** the class lists Oscairn's Performances (and a Sound to play alone) from the
  library's files, not over the socket at every listing; loading one goes over the socket.
- **Controllers:** zctrls built from the Performance's controls and the parts' parameters, set
  over the socket (not as CC), with a path to scan them again after a load changes them.
- **Snapshots:** the Performance as one blob in the class's processor state; a restore waits for
  the engine's load to finish and sets only changed values.
- **Tests:** zynthian's CI has no engine binary, so start and stop can be mocked there; real sound
  is checked by scenario tests in a VM through the chain's level meter.

What zynthian does not see this way: the parts inside the Performance. Its chain view shows one
chain, its mixer one strip for the main pair.

### Later: a zynthian chain per Oscairn part

Each zynthian chain an Oscairn part of the same process (as each norns chain shares the server):
its own JACK MIDI input (a part's device rule), its own output channel pair, its own mixer strip.
The hard part is two owners of one structure: adding or removing a chain would add or remove a
part, and a snapshot would restore zynthian's chains and the Performance together. Only once the
first way plays well, and if zynthian's mixer and chain view should show the parts.

The goal: the chains as independent as in zynthian's own engines, in one Performance. Most of a
part is its own already ([control protocol](../control-protocol.md)):

| A zynthian chain's | An Oscairn part's, today |
|---|---|
| MIDI input | `parts.input`: device rules (kind `jack` since step 2), channels, key and velocity zones |
| audio output | `parts.output` to an output channel pair, its own JACK ports |
| audio input (an effect chain) | a JACK input routed to the part (step 3, silent until routed) |
| preset change | `parts.loadSound {part,id}` replaces the part's chain alone, its input, output and fader kept; held notes play on through the old chain and its tails ring out, new notes play the Sound; several parts in one commit |
| preset save | `parts.saveSound {part}`: the part as a Sound in the library |
| sound change within an instrument | `sounds.prepare` / `sounds.select` (sound contexts, [RFC 0005](0005-sound-contexts.md)) |
| not starving the others | one voice budget shared by all, with a part's `maxNotes`, `reserve` and `priority` |
| a plugin that crashes | restarted in its worker, the engine and the other parts playing on ([RFC 0010](0010-plugin-worker-isolation.md)) |
| added or removed | `parts.add` / `parts.remove`, a graph commit |

What is missing, in the order a chain per part needs it:
1. **More JACK MIDI ports.** Step 2 has one port a direction; a chain per part needs a MIDI input per
   chain (zynthian routes each chain's devices to it), so ports by configuration, matched by a
   part's rule of the kind `jack` with the port's name. The control side is built (2026-12-29):
   a pool of slots the host has (`--jack-parts N`, the trait `PartPorts` in
   `core/control/rust/src/session/part_ports.rs`), each a 2-channel graph output port of the
   layout's and a JACK MIDI input, made under the names the client gives when a part takes the
   slot (`parts.add {jack}`, `parts.jack`; [control protocol](../control-protocol.md)) and removed
   when it lets it go. The part plays to the slot's port and takes notes from its MIDI input alone
   (one device rule of kind `jack`, `equals` the input's name). A slot is the engine run's, not
   the Performance's: a part lets it go when it is removed, plays elsewhere or another Performance
   opens (a snapshot's `performance.load {state}` too, so zynthian sets each chain's ports again
   after it), checked after every commit and at each control tick; undo and redo never open ports
   again (zynthian owns the structure). Left: a saved Performance's parts keep the slot's port as
   their output, so one reopened plays to ports without JACK ports until `parts.jack` sets them.
2. **Output channels past the first pair: not needed for the parts' slots.** Each per-part slot is
   a two-channel graph output port of its own. Step 1 found that with `--audio-outputs` of four
   channels (one external output port of four channels) the startup Performance is silent even on
   its main pair: a stereo wire into a wider port stays unconnected. That is upstream's rule, not a
   bug (`core/control/rust/tests/parts_wiring.rs`,
   `port_routes_follow_the_channel_rules_and_each_sources_mix`: stereo to four channels needs an
   explicit choice); whether a Performance's own wire should play the first pair of a wider device
   port is a design question for upstream.
3. **A part's state as one file** (built 2026-12-29, a4b46ce69). `performance.state` is the whole
   Performance; a chain's snapshot needs a part alone, without a library folder. `parts.state
   {part,file}` writes the part as a Sound, packed as a Performance's state is, into a new file,
   changing nothing open and nothing in the library; `parts.loadState {part,stateFile}` replaces a
   part's chain as `parts.loadSound` does (input, output, fader and slot kept), and `parts.add`'s
   `stateFile` adds a part from one, with `jack` too, so a chain is rebuilt in one call. A file
   only, no text form: a request is at most 64 KiB over the socket, and a reply larger than the
   connection's 1 MiB output queue closes it, which a part's plugin states can pass. Tests:
   `core/control/rust/tests/part_state.rs`.
4. **One owner of the part list.** zynthian adds, removes and orders the parts; Oscairn's own UI
   does not edit them meanwhile (a mode the engine class sets, or Oscairn's shell not run), and a
   snapshot restores the chains and their parts in one step: a `performance.load {state}` for the
   whole, then nothing to reconcile.
5. **Measured, not assumed:** that adding, removing or loading one part leaves the other parts
   free of dropouts under JACK at zynthian's period (128 or 256 frames on a Pi), with the engine
   timing (`engine.timing`) and the chain level meters of the scenario tests.
6. **Preparing a part's next preset.** `performance.prepare` prepares a whole Performance;
   `parts.loadSound` loads when asked. A Sound prepared for a part ahead (as the Setlist prepares
   its neighbors) makes a preset change only a publish; the same for the whole Performance's
   state (`performance.prepare {state}`), for zynthian's presets of the first way.

The Setlist's machinery (`performance.prepare` of the neighbors, instances kept warm,
`performance.warmth`) fits the case of one chain playing at a time: zynthian's presets of the
whole Performance switched as the Setlist switches its slots, the last one ringing out beside the
new one. Chains sounding together are parts, as above; the Setlist does not run two Performances
at once.

## Parameter modulation from the host (proposed, 2026-12-29)

To discuss with zynthian's modulation side (zynthian-oscairn, and the session that supervised zynmod). The engine's
side is being built: the graph's audio-thread entry point (`GraphAudio::automate`, `core/engine/rust/src/graph/automation.rs`),
the targets, bases and drops (`core/control/rust/src/session/automation.rs`, `SessionAudio::automate`), `automation.target`,
`automation.release`, `automation.base`, `automation.dropped` and `session.status`'s `automation`
([control protocol](../control-protocol.md)), `params.list`'s `logarithmic` and `modulatable`; the host's TPI reader next.

### What there is

- **Inside Oscairn** (upstream, built and frozen): modulator plugins (an LFO, an envelope follower, the step
  sequencer's locks) drive other plugins' parameters through lanes ([RFC 0002](0002-param-target.md)), at the
  sample, as CLAP `PARAM_VALUE` or `PARAM_MOD`; a control's relative targets on parameters that take modulation
  (`CLAP_PARAM_IS_MODULATABLE`) are `PARAM_MOD`, summed per parameter, the parameter's own value (the base)
  untouched ([RFC 0011](0011-performance-ui-and-editors.md)).
- **From a client**: values only. `params.set` (plain values), `controls.set` (0..1), `notes.controller` (MIDI
  CC), applied when the control thread reads them (its tick is 5 ms), untimed; and each value set comes back as
  `params.changed`, which a client that modulates must not take for a new base (zynthian calls it the echo trap).
- **The graph's queue** (`core/engine/rust/src/graph.rs`), lock-free from the control thread to the audio thread,
  256 entries a block, applied at the next block's start: a value (`queue`), a glide to a value over 10 ms
  (`glide_parameter`, `GLIDE_SECONDS`), a modulation amount (`queue_modulation`, `PARAM_MOD`).
- **zynthian and clapjack**: the TPI ("timed parameter input", clapjack's `src/tpi.h`, zynthian-ui's
  `zynlibs/zyntpi`, docs/modulation.md "Timed automation"): a shared memory area per plugin host, up to four
  lock-free single-writer rings of 32-byte records, `SET` (a value at a time), `RAMP` (to a value over a
  duration; `LOG` geometric), `MOD` (an offset around the value, which stays: CLAP's `PARAM_MOD`), `RELEASE`;
  times are `CLOCK_MONOTONIC` microseconds or JACK frames; targets are the host's control indices. zynthian's
  modulation manager writes `RAMP` segments 15 ms ahead at a 100 Hz tick (continuous curves, 10 ms corners),
  `SET`s for discrete controllers, as soon as possible for untimed sources; zynmod's renderer writes a ring of its
  own. A zctrl's value stays the base; a base change while automated goes to jalv as `base N V`.

### Proposal: the same TPI, read by the engine

Revised 2026-12-29 after the reviews of zynthian-oscairn (the engine class) and electra-engine (zynthian's
modulation manager and zynmod's renderer); their points below. The engine reads a TPI area as jalv and clapjack do,
so zynthian's `zyntpi`, its modulation manager and zynmod's renderer drive Oscairn's parameters unchanged: the
engine class maps each node parameter's zctrl to a target (its `graph_path`).

- **One area per engine** (one Oscairn process for every part, and one renderer ring for all of them). The engine is
  the reader: it sets `n_targets` when it attaches and increments `reader_alive` every audio cycle (the renderer
  stops writing after 100 ms without it, then sends everything again). The rings are the writers' as zynthian has
  them: 0 the manager's timed records, 1 the renderer's, 2 the manager's as-soon-as-possible ones, 3 the host's
  own. Sized for every part's segments; the manager's cap of timed targets per engine and tick
  (`modulation_max_timed_per_tick`, 256) is shared by the parts, raised where needed.
- **The descriptor**: `--automation-fd N` at the start, as jalv takes it (the engine class starts the engine and
  a zynthian restart restarts it, so enough for zynthian-oscairn), and over the control socket too, as a request's
  descriptor (electra-engine: a new area at each zynthian-side start, `tpi_generation`, without restarting the
  engine, or attached again after the engine's own restart). Readiness, as jalv's `#AUT> ready v1 N`: the
  capability `automation` in `session.hello`, the TPI version and `n_targets` in `session.status`; the class claims
  its rings only then.
- **Targets by registration**, lazily when a zctrl is bound (the manager asks `timed_target_ok` first):
  `automation.target {node, param}` gives `{target}`, `automation.release {target}`. A target whose node goes (a
  part removed, a load, `parts.loadState`, a Sound loaded: node IDs change) is dropped, its records counted invalid,
  and a notification says which (`automation.dropped {targets}`, or in `graph.changed`), so the class registers
  them again on its rescan.
- **Read on the audio thread**, once a block, as jalv's and clapjack's process callbacks do (`tpi_read` is
  lock-free): each record due in the cycle (`tpi_cycle_frame()`'s mapping of its time, `CLOCK_MONOTONIC` µs or a JACK
  frame time) is applied at the block's start; at its frame later. Not the control thread's 5 ms tick: the
  renderer stamps its records due in the same cycle (or one period ahead without the order edge), which a
  control-thread reader would turn late, a CV-driven parameter a staircase. The control thread keeps registration.
- **The order port**: an audio input never read (signal type order), reported, so zynthian connects
  `zynmod:order_out` to it and JACK runs zynmod before the engine: the renderer's records are then due in the cycle
  they are for. One per area: one per engine.
- **The records** (the audio thread needs an entry point of its own beside the control thread's queue, and glides
  of a duration, where `glide_parameter` has a fixed 10 ms):
  - `SET`: the value;
  - `RAMP`: from the value at the record's time to its value over its `dur_us` (the manager's segments about 10 ms,
    the renderer's a cycle less a frame, after a `SET` at the cycle's first frame); `TPI_LOG` geometric, for
    targets with a positive minimum;
  - `MOD`: CLAP parameter modulation, its offset in the target's own units, ramped from the offset it has over
    `dur_us`, added to the controls' own modulation of the parameter; only on parameters marked
    `CLAP_PARAM_IS_MODULATABLE`, elsewhere counted invalid as jalv counts it;
  - `RELEASE`: a `MOD` target's offset ends (0); a `SET`/`RAMP` target's automation ends, its value kept.
- **The base**: for targets `SET`/`RAMP` drive, the engine keeps a base of its own, `automation.base {target,
  value}`, which zynthian sends at every base change while a controller is bound (as `base N V` to jalv, never a
  value): a Sound or Performance saved, a part's state (`parts.state`) and the Performance's state hold the base,
  not the automated value. For `MOD` targets the value is the base already. When a binding ends, the manager (and
  the renderer, when a target goes) writes a `SET` of the base after the last segment, then `RELEASE`.
- **No echo**: values the automation drives are left out of `params.changed` (or marked `source: "automation"`); a
  `MOD` changes no value. zynthian also holds feedback of a modulated controller back, but must not need to.
- **What `params.list` adds** for the class: a logarithmic hint (`TPI_LOG` ramps and the zctrl's knob curve; from
  the plugin's role or Oscairn's own UI hints, CLAP has none; without it, linear), the decoded
  `CLAP_PARAM_IS_MODULATABLE` (the class prefers `MOD` where a parameter takes it), and the kinds it has already:
  minimum, maximum, default, stepped (discrete targets get `SET`s only, never ramps: the renderer sends at most 8
  a cycle), enumerated labels (`params.text`).

### Later

- **At the frame**: each record at its frame of the block (as JACK MIDI's events, `port_midi.rs`), not at the
  block's start.
- **Per note**: zynthian's expander writes a note ring per instance (zynring v2: note IDs, UMP per-note expression,
  parameter records of a parameter ID and an offset per note ID), attached with clapjack's `notes attach
  /proc/PID/fd/N` or `--notes-fd`. For Oscairn: a note ring per part, attached over the socket, its parameter
  records to RFC 0002's per-note lanes, and note ends reported back (clapjack's `#NOTE> end`), else the expander's
  release time per chain stands in.
- **A part's controls as targets**: `controls.set`'s 0..1 values as targets too (a part's controls are zctrls in
  the engine class), driving their own targets as RFC 0011 sums them.

### Decided and found (2026-12-29)

- **The logarithmic hint comes from the plugin hosts** (the owner): the LV2 host, which reads `lv2:integer` and
  `lv2:toggled` already (`core/lv2-host/rust/src/ports.rs`), adds `pprops:logarithmic`; CLAP has no such field, so
  its parameters are linear unless a plugin declares more through an extension later.
- **The audio thread's entry point**: the graph builds each block's parameter events on the audio thread already
  (`GraphAudio::process`, `core/engine/rust/src/graph.rs` around 2541): the control thread's queue (values and
  modulation), and the glides it holds, each cut into points every 32 frames (`GLIDE_PIECE`) at their frames, into
  one array of 256 (`params`, `QUEUED_PARAMETERS`); the glide list has room for 256 and never grows. The TPI reader
  is a third source of the same builder: an audio-side method (`GraphAudio::automate`, called by the host's
  callback before `process`) taking a record: `SET` an event at its frame, `RAMP` a glide of the record's duration
  and start frame (the `Glide` gains both, where it has a fixed 10 ms now), `MOD` a `PARAM_MOD`, ramped as a
  modulation glide (`Glide` gains a modulation flag). A target's node and parameter come from a table the control
  thread fills at registration and the audio thread only reads. Nothing allocates on the audio thread.
- **One area or several** (recommended, to measure): one per engine. The limit is the graph's budget of 256
  parameter events a block, which areas per part would not raise: a ramping parameter takes a point every 32
  frames, so at 128 frames about 64 parameters ramp at full resolution at once, beyond that fewer points each,
  down to one a block (about 256 at most); a `MOD` or a `SET` takes one event a change. So: one area per engine with
  rings of 4096 records (not 1024), `MOD` where a parameter takes it, then measured in a VM with 16 parts and a
  realistic number of modulated parameters; if the budget binds, `QUEUED_PARAMETERS` (upstream's) goes up.

## Implementation plan

1. `Backend::Jack` in `hosts/audio/rust`, behind the feature `jack`; the engine's
   `--audio jack` and `--jack-connect`; audio only. Test: a server with the dummy driver started
   by the test, a tone through the graph to a JACK port read back by a second client.
2. JACK MIDI in and out on the audio thread. Tests: a message written at frame N reaches the
   graph at frame N; a part's MIDI out leaves at its frame; the endpoints in `ports.list`.
3. Named audio ports from the configuration; the direct path decided; the Routing screen lists
   them.
4. The desktop by hand with `pipewire-jack` and qpwgraph: another program through an effect and
   back, a part's output recorded in a DAW.
5. The zynthian engine class (zynthian-ui, a branch of its own), the whole Performance as one
   chain: start and stop, ports, Performances as presets, controllers, the loading state; scenario
   tests in a VM checking the chain's sound.

The CMake option `OSCAIRN_JACK` turns the feature on for Linux desktop builds; device builds
leave it off (the products have no JACK), and the backend falls back to cpal at run time.

## Open questions

- JACK transport: follow it, or leave tempo to MIDI clock and Ableton Link?
- Latency: report the graph's latency on the JACK ports (`jack_port_set_latency_range`)?
- A zynthian chain per Oscairn part, later: how chains and the Performance stay one structure
  (who adds a part, what a snapshot restores); proposed in
  [Later: a zynthian chain per Oscairn part](#later-a-zynthian-chain-per-oscairn-part).

## Ruled out

- **JACK as the isolation layer between plugins** ([RFC 0010](0010-plugin-worker-isolation.md#ruled-out)):
  separate programs per audio period lose the graph's sample-accurate routing. Here JACK is only
  the engine's way to the outside; the graph stays in one process.
- **cpal's JACK host:** two clients, numbered ports, no MIDI (above).
- **Ports for every node's output:** a part's output and buses route to channels already; a tap on
  any node's output is a route to an output channel, not a new kind of port.
