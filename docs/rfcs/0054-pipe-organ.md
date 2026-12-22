# RFC 0054: Oscairn Pipe Organ, and where the tonewheel organ ends

Status: proposed, 2026-12-22; not built. Every budget below is a design target worked out from the Sampler's
published measurements, not a measurement of a pipe-organ engine, which does not exist yet.
Tracker: [#277](https://github.com/oscairn/oscairn/issues/277), whose decisions of 2026-11-26 this RFC follows, and its
sub-issues #308 to #316.
Builds on the Sampler's port to Rust ([oscairn/sampler#26](https://github.com/oscairn/sampler/issues/26)), sample packs
([oscairn/samplepack](https://github.com/oscairn/samplepack)), item types ([RFC 0023](0023-item-types.md)), packages with
parts ([RFC 0050](0050-packages-with-multiple-part-types.md)), models as library items
([RFC 0052](0052-models-as-library-items.md)) and the shared sample playback described in
[RFC 0053](0053-piano-and-electric-piano.md#what-comes-from-the-sampler).

## Progress

Checked when built and tested. Each step is its own pull request or release.

- [ ] 1. **Shared sample playback** (sampler#26, with RFC 0053's step 2): the streamer and the sample voice as Rust crates.
- [ ] 2. **`organ-model`**: the organ and rank documents, their readers, schemas and limits, and the key-to-pipe resolver with
      couplers. `no_std`, no audio (#308). Independent of step 1.
- [ ] 3. **`pipe-dsp`**: the pipe voice, windchests, tremulants and enclosures as a `no_std` crate, with offline tests and an
      instruction-count gate.
- [ ] 4. **`org.oscairn.pipe-organ`, playable** (#309): the CLAP shell, divisions on MIDI channels, stops, couplers and the
      built-in Oscairn organ of generated ranks. Measured on the FANTOM-0.
- [ ] 5. **Sampled ranks**: attacks, loops, releases by hold time, streaming, memory estimates; the item types and picker. The importer change of [Packaging](#packaging-a-sample-set) lands first.
- [ ] 6. **Playing aids**: expression shoes (#310), pistons and memory levels (#311), crescendo and Tutti (#312).
- [ ] 7. **A first church organ** as a package (#314): two manuals and pedal, from ranks that may be redistributed.
- [ ] 8. **The organ console** in the editor (#315), and Performance scenes that recall a piston.
- [ ] 9. **Importing sample sets** the user owns (#313), as a tool outside the plugin.
- [ ] 10. **Room**: the send per division, then convolution if its cost on the device allows.

## The boundary

| | `org.oscairn.organ` | `org.oscairn.pipe-organ` |
| --- | --- | --- |
| Instruments | Tonewheel organs, and transistor or combo organs | Pipe organs, and digital church organs played from ranks |
| Sound source | Computed: 91 shared wheels, or a divider's footages | One pipe per key per rank: a recorded or generated sample |
| Samples | **None streamed, ever** | Streamed from sample packs |
| Cost grows with | Almost nothing: 10 to 61 keys is 12 to 17 µs a block on the FANTOM-0 | Every sounding pipe |
| Registration | Nine drawbars or footage tabs, continuous levels | Stops on or off, by division; pistons |
| Couplers, pedal division | Not needed | Central |
| Velocity | Only the percussion's level | Not used |
| Swell | One expression level | A box per division, which filters as it closes |
| Speaker | The rotary effect, a separate plugin | The room |
| Item type | `org.oscairn.organ.voicing`, a small table | `org.oscairn.pipe-organ.organ` and `.rank`, naming thousands of samples |

**The rule: if the sound of a key is a mix of shared oscillators, it is `org.oscairn.organ`; if each key has a pipe of its
own on each stop, it is `org.oscairn.pipe-organ`.**

- **Transistor and combo organs stay where they are.** The transistor generator is already a mode of
  `org.oscairn.organ`, with footages, pulse widths and a filter in its voicing data. It needs no streaming, and its players
  expect footage tabs and vibrato.
- **`org.oscairn.organ` gets no streamer,** no pipe mode and no sampled ranks. Recorded key clicks, if a voicing ever has
  them, stay short and in memory.
- **Why not one organ plugin.** They share the word and a keyboard. The tonewheel engine is
  nearly free, so it can sit in any Performance. Adding a streamer, a thousand pipe slots and an organ definition would cost that
  for nothing. Parameter IDs are permanent, and the two sets hardly overlap.
- **Why not the Sampler.** Couplers, wind, releases chosen by hold time and hundreds of voices from one key are not a sampled
  sound's elements. The shared part is the sample playback, which both take from the same crates.

#277 used the working name Classical Organ. This RFC uses **Oscairn Pipe Organ** and the ID `org.oscairn.pipe-organ`; the ID
is permanent from the first release, so [the name must be settled](#open-questions) before then.

## Architecture

```
 MIDI by channel ─> divisions ─> couplers ─> keys per division ─> stops drawn ─> pipes to start and stop
                                                                                        │
            ┌───────────────────────────────────────────────────────────────────────────┘
            v
   pipe voices ──> division bus ──> enclosure (swell box) ──┬──> direct ─────────> out
     ^      │                                               └──> room send ──> room
     │      └─ air used ─> windchest pressure ─┐
     └────────── pitch and level ──────────────┴── tremulant
```

| Crate | Holds | Uses |
| --- | --- | --- |
| `samplepack` (exists) | Packs, waveforms, decoder | - |
| Streamer and sample voice (sampler#26) | Heads, rings, I/O thread, interpolation, loops | `samplepack` |
| `organ-model`, `no_std` | Documents, limits, stops, couplers, pistons as pure logic | - |
| `pipe-dsp`, `no_std` | Pipe voice, wind, tremulant, enclosure, generated ranks | The sample voice |
| `pipe-organ-clap` | Parameters, state, assets, pickers, voice budget | All |

`org.oscairn.pipe-organ` uses the same pinned crates as the Sampler and the piano. It has no reader, decoder or I/O thread of its
own.

### Divisions, stops and ranks

- **A rank** is one set of pipes of one character, normally one pipe a key. It is the unit that is sampled, and it can be shared.
- **A stop** is what the player draws. It plays one or more ranks: a mixture plays several; a borrowed stop plays another
  stop's rank, perhaps at another pitch.
- **A division** is a keyboard's worth of stops: Great, Swell, Choir, Pedal, up to 8. Each listens on its own MIDI
  channel, by default Great 1, Swell 2, Pedal 3 and Choir 4. Oscairn's parts and zones do the routing, so a second keyboard, a
  pedalboard or a split of one keyboard needs nothing from the plugin.
- **One pipe sounds once.** If two stops or a coupler ask for the same pipe, it plays at one level and is released when the last
  request ends. This is a count per pipe, and it is what an organ does: the pipe is already blowing.

### Couplers

A coupler is `{from, to, shift, keys}`: keys played on one division also play on another, shifted by -12, 0 or +12 semitones,
over all keys or only the lowest (bass) or highest (melody) held one. **Unison off** silences a division's own keys and leaves its
couplers.

- **Couplers read the keys the player holds, not the keys other couplers add**, unless the coupler says `"through": true`. The
  document's reader refuses `through` couplers that form a cycle, so resolution always ends.
- A change of coupler, stop or piston while keys are held starts and stops only the pipes that differ.
- Key events are applied at their sample offset. A block's changes are resolved to pipe starts and stops before any audio is rendered.

### Attack, sustain and release

A pipe's start (its **chiff**) and its end carry most of what makes it real.

- **Attack.** The recorded attack plays from its first frame. A pipe may have several: one is chosen by the time since that
  pipe last sounded, since a pipe still ringing speaks differently. A generated rank adds a noise burst and
  slower upper harmonics.
- **Speaking delay.** Low pipes speak late. The delay is in the recording; the document can add a fixed or random few milliseconds
  per pipe, so a chord does not start as one edge.
- **Sustain** loops. The waveform format holds one forward loop a region, so an importer picks the best and bakes its crossfade.
  Several loops chosen at random would hide repetition better; they need a new waveform version and wait for evidence.
- **Release by hold time.** A staccato note has not filled the room, so its tail is short. Each pipe has 1 to 4 releases, each with the
  longest hold it suits:

```
hold = frames from the pipe's start to its release
release = the first whose maxHold >= hold, in ascending order; the last has no limit
```

- **No click at the join.** The loop and the release are crossfaded over a few periods of the pipe. The release starts at the
  offset, among 8 computed when the rank is prepared, whose phase best matches the loop's position. Its level is
  scaled to the pipe's level at that moment.
- **Attack, loop and releases can share one record.** A waveform's key bank has a start frame, so an uncut recording is stored once and
  named by several key banks.

### Wind

Pipes share air. Each **windchest** has one pressure *p*, with 1 as nominal, updated every 16 frames:

```
q  = sum of airflow(i) * sqrt(p) over the pipes sounding on this chest
dp/dt = (supply * (rest - p) - q) / capacity          a slow bellows: sag, then recovery
wind  = p * (1 + tremulant depth * tremulant wave)
pitch(i) = pitchOfWind(rank) * (wind - 1)   cents
level(i) = levelOfWind(rank) * (wind - 1)   dB
```

- **Sag** follows from it: a full chord on a full registration drops the pitch slightly, and a short bass note
  shakes the notes held over it. `rest` is not in the document: the plugin derives it so that
  one 8' stop's chord sits at nominal pressure.
- *p* is clamped to 0.5 to 1.2 and the step is stable for every allowed `capacity`, so no document can make it diverge.
- **A tremulant** modulates the chest, so its pitch and level move together as they should. A rank recorded with its own
  tremulant can be a separate rank, switched in by the same control.
- **Steadiness** is one parameter that scales the effect, from a rigid modern supply (0) to the model's full amount.
- It costs one small update a chest, and one ratio and gain shared by the chest's pipes. Reed pipes shift much less than flue
  pipes, hence the values per rank.

### Swell boxes

An enclosed division passes through its **enclosure**. Closing the shutters lowers the level and removes more treble
than bass: one gain and one high-shelf filter, both interpolated from a table of positions in the document. The shoe's value is smoothed, so
a coarse MIDI pedal makes no steps.

- There is one shoe per enclosure, up to 8, each a parameter that a pedal jack, a MIDI CC or a panel control can drive.
- **Pistons and scenes never move a shoe** (#310, #311).
- The filter runs on the division's bus, so it costs the same for one pipe or a hundred.

### Pistons, crescendo and Tutti

- **A piston** stores which stops, couplers and tremulants are drawn: **general** for the whole organ, **divisional** for one.
  Memory levels multiply them, so several organists can share an organ.
- Limits: 32 generals, 16 divisionals a division, 32 levels. The organ's document provides the starting set; what the player
  sets is saved in the plugin's state and travels with the Performance or Sound.
- **Recall Piston** is a stepped parameter, so a scene or a button can recall one by number. The plugin reports every
  stop that changes, so the screen, panel lights and undo stay right.
- **The crescendo pedal** adds stops in the document's order as it opens. What it adds is laid over the player's own
  registration and disappears as it closes; it is never written into the stops. **Tutti** is the same overlay at its end.

### Parameters for an organ whose stops are data

CLAP parameter IDs are permanent, but each organ has other stops. So the plugin declares **256 control slots** with fixed IDs.
An organ's stops, couplers and tremulants take slots by the `slot` its document gives, permanent for that organ.

- Loading an organ renames the slots and hides unused ones with `CLAP_PARAM_RESCAN_INFO`, which allows a new name and
  hidden flag while the plugin is active. No parameter is added or removed.
- A state stores drawn stops by the organ's **stop ID** as well as by slot, so a revised organ restores what it can and reports
  the rest.
- Whether every Oscairn screen follows a rename at once is to be checked in step 4.

### The room

- **A rank recorded with its room** (wet) has it in its releases. It needs no reverb, and the plugin adds none.
- **A dry rank** needs one. Each division has a **room send** with a level and a delay, for its place in the building, taken after
  the enclosure.
- **First, the host's reverb.** The sends leave on a second output port, so the Performance's reverb serves the organ and any
  choir or strings beside it, in one room and at one cost.
- **Then, convolution**, for a recorded church. A partitioned convolver is worth building only if a 2 s stereo
  response stays under 250 µs a block on the FANTOM-0. It would be a mode of Oscairn Effects, useful to every part, not code inside
  the organ. Impulse responses need an item type of their own, which does not exist yet.
- The document says `"room": "wet"` or `"dry"` per rank, so mixing them does not put one in two rooms.

## Models

### Two item types

`org.oscairn.pipe-organ` declares both in a required `library` part, in `Types/org.oscairn.pipe-organ/`:

| Type ID | Folder suffix | Document | Kept in |
| --- | --- | --- | --- |
| `org.oscairn.pipe-organ.organ` | `.opipe-organ` | `organ.json` | `Items/org.oscairn.pipe-organ.organ/` |
| `org.oscairn.pipe-organ.rank` | `.opipe-rank` | `rank.json` | `Items/org.oscairn.pipe-organ.rank/` |

Both suffixes are within the readers' 16 characters. Both types are managed, identified by `id`, with `recognize.version` left out.

```json
{ "format": "oscairn.type", "version": 1,
  "id": "org.oscairn.pipe-organ.organ", "name": "Pipe Organ", "plural": "Pipe Organs",
  "recognize": { "folder": ".opipe-organ", "document": "organ.json", "format": "org.oscairn.pipe-organ.organ" },
  "storage": "managed", "folder": "Items/org.oscairn.pipe-organ.organ", "identity": "id", "fields": [] }
```

**Why ranks are items.** A rank is what gets recorded, licensed and credited. As an item it is stored once and used by several
organs, and a player can build an organ from ranks of different sets.

### The organ document

```json
{ "format": "org.oscairn.pipe-organ.organ", "version": 1,
  "info": { "id": "com.example.organ.chapel", "name": "Chapel" },
  "chests": [ { "id": "main", "capacity": 0.2, "supply": 4.0 } ],
  "enclosures": [ { "id": "swell-box", "closed": { "level": -20.0, "shelfHz": 1200, "shelf": -14.0 } } ],
  "divisions": [
    { "id": "great", "name": "Great", "channel": 1, "low": 36, "high": 96 },
    { "id": "swell", "name": "Swell", "channel": 2, "low": 36, "high": 96, "enclosure": "swell-box" },
    { "id": "pedal", "name": "Pedal", "channel": 3, "low": 36, "high": 67 } ],
  "stops": [
    { "slot": 0, "id": "gt-principal-8", "name": "Principal 8'", "division": "great", "family": "principal",
      "ranks": [ { "rank": { "id": "com.example.rank.principal", "sha256": "<64 hex>" }, "chest": "main", "shift": 0, "level": 0.0 } ] } ],
  "couplers": [ { "slot": 40, "id": "sw-gt-8", "name": "Swell to Great", "from": "great", "to": "swell", "shift": 0 } ],
  "tremulants": [ { "slot": 60, "id": "sw-trem", "name": "Tremulant", "chests": ["main"], "rate": 5.5, "depth": 0.03 } ],
  "crescendo": [ ["gt-principal-8"], ["sw-gt-8"] ],
  "pistons": { "general": [ ["gt-principal-8"] ] } }
```

### The rank document

```json
{ "format": "org.oscairn.pipe-organ.rank", "version": 1,
  "info": { "id": "com.example.rank.principal", "name": "Principal" },
  "source": "sampled", "footage": 8, "low": 36, "high": 96, "room": "dry",
  "attack": [ { "waveform": "<64 hex>" } ],
  "release": [ { "waveform": "<64 hex>", "maxHoldMs": 180 }, { "waveform": "<64 hex>" } ],
  "wind": { "airflow": 1.0, "pitchOfWind": 40.0, "levelOfWind": 12.0 } }
```

The values in both show the shape only; none is measured.

- **`source`** is `sampled` or `generated`. A generated rank has harmonic levels, attack times and noise in place of waveforms.
- **Limits a reader enforces:** 8 divisions, 256 slots, 256 ranks an organ, 16 ranks a stop, 32 chests, 8 enclosures, 128 keys and 4 releases a
  rank, 1 MiB a document. Unknown fields, unknown references and values out of range are refused, never clamped.
- **One choice in the picker: the organ.** The plugin then finds its ranks among the installed items by RFC 0052's load rule. A
  rank that is missing leaves its stop silent and marked, and is reported; the other stops play.
- **What the state names.** The organ through the picker, and, in `oscairn.asset-dependencies`, the organ, its ranks, their waveforms and their samples. The host reads at
  most 65,536 references from a plugin. An organ that would exceed that is refused when it is chosen, since an export would silently leave
  samples out.
- **Versions:** as in [RFC 0053](0053-piano-and-electric-piano.md#versions), each type counting its own document version.

The concepts of stops, ranks, windchests, enclosures and releases by hold time are those of organs and of established
sample-set formats such as [GrandOrgue](https://github.com/GrandOrgue/grandorgue)'s organ definition files. The format is our own: JSON,
typed, bounded, with audio named by content. No code, file layout or key names are taken from other players.

### The built-in Oscairn organ

A small two-manual and pedal organ of 8 stops, compiled in, so the plugin always sounds (RFC 0052):

- Great: Principal 8', Octave 4', Fifteenth 2'. Swell: Stopped Flute 8', String 8', Trumpet 8'. Pedal: Bourdon 16', Octave
  Bass 8'. The usual couplers and one enclosure.
- **Its ranks are generated**, not recorded: harmonic levels and attack shapes in a table, rendered into memory off the audio thread when
  the organ is prepared. Every third pipe, half a second each with an exact loop: 8 ranks × 21 pipes × 48,000 bytes, about 8 MiB.
- They play through the same pipe voice as sampled ranks, with the same wind, enclosures and couplers, and never stream.
- It is neutral: stop names are the common ones, and nothing names a builder or a maker.

Generated ranks are also the first form of #316's modeled ranks for organs too large to sample. A short exact loop of 4,096
frames makes 8,000 pipes 63 MiB, with no storage reads. Ranks computed live, pipe by pipe, can follow if these are not good enough.

**Makers' and builders' names** follow RFC 0052: organs and ranks named for a particular maker or instrument ship only in `kind: "models"`
packages of their own, `modelsFor` `org.oscairn.pipe-organ`. The name is in the package and its items' `info`, never in the plugin.

## Packaging a sample set

A set is one format 4 package of `library` parts, depending on `org.oscairn.sample-types`:

| Part | Holds |
| --- | --- |
| `<package>.organ`, required | The organ item |
| `<package>.<division>`, required, one a division | Its rank items, waveforms (`.owf`) and samples (`.osp`) |
| `licenses` | The recordings' licenses and credits |

**How it travels** ([RFC 0050](0050-packages-with-multiple-part-types.md#part-listings)):

- A sample under 1 MiB, which is most pipes, goes in a pack of up to 64 MiB. One of 1 to 16 MiB is a blob. A longer one is cut into
  16 MiB chunks. Everything is named by its hash, and an interrupted download resumes.
- **Why a part per division.** Packs are filled in path order, and a sample's path is its hash. Adding one sample can
  move the boundaries of every later pack in its part. With one part a division, an update to the Swell does not fetch the Great again.
- **All divisions are required.** An optional part may not be needed by a required one. A smaller edition is a second organ item that names
  fewer ranks, or a package of its own.
- The same rank in two packages is stored once on the device, since samples are kept by content.

**A gap to close first.** The official importer accepts only managed item folders in a `kind: "models"` release and refuses sample and
waveform files. [RFC 0053](0053-piano-and-electric-piano.md#packages) proposes the change; organ sets need it, and need several `library` parts in one
release.

**Importing a set the user owns** (#313) is a separate tool that writes this format: decode to PCM, dither to the pack format's
16 bits, find loops and releases, write the documents. The result stays on the user's devices unless the set's license allows more. The tool reads
other formats from their documentation; code from another player is used only if its license permits it. GrandOrgue's is the GPL, version 2 or later.

## Budgets on the FANTOM-0

The device: four Cortex-A53 cores at up to 1.8 GHz, 992 MiB seen by the kernel, 48 kHz in blocks of 128 frames. A block lasts
2,667 µs; a worker may take half of it, 1,333 µs, or 4,000 µs with the extra block of
[RFC 0045](0045-audio-scheduling-on-small-devices.md).

### Time

**Pipes, not notes, are what costs.** Ten keys on 15 stops are 150 pipes, before any releases. The target is **192 sounding pipes**.

The Sampler's [cost document](https://github.com/oscairn/sampler/blob/main/docs/cost.md) counts 7,502 instructions a block for an unfiltered
mono voice, at about 1.0 ns each on this core. At that cost 128 pipes would take 960 µs. A pipe voice does less: no filter, no
LFO, a flat sustain, and one pitch ratio close to 1 that is shared by its chest.

| Work a block | Basis | Mean, µs |
| --- | --- | --- |
| 192 mono pipes | **Target 4,000 instructions each**, to be proved in step 3 | 770 |
| Wind, tremulants | Every 16 frames, up to 32 chests | 10 |
| Enclosures, buses, sends | Up to 8 stereo buses | 40 |
| Couplers, events, shell | Estimate | 40 |
| **Total** | | **860** |

- The Sampler's 99th percentile with 64 voices was 1.67 times its mean on this device. That ratio gives about 1,440 µs, so the organ should be
  listed for the extra block, as the Sampler is, unless step 4 measures otherwise. An organist is used to delay; 2.7 ms is
  the sound's travel over one meter.
- **If a voice cannot reach 4,000 instructions**, the limit is what fits: 128 pipes at the Sampler's cost.
- **Decoding** runs on the I/O thread. A mono 48 kHz stream costs about 1.8 million instructions a second, so 192 streams would be about 35% of a core. Loops of
  up to 16,384 frames stay in memory, so a held pipe stops streaming after its first pass. Only long loops and releases keep a stream.
- **Over the limit**, through `oscairn.voice-budget`: the oldest and quietest releases go first, each with a short fade. Pipes of held keys
  go last. A note is given up with all its pipes.

### Memory

Per region the Sampler keeps a head of 4,096 frames: 8,272 bytes mono, 16,544 stereo. For an organ of 25 stops of 61 pipes, 1,525 pipes, each with
one attack and two releases:

| Item | Mono | Stereo |
| --- | --- | --- |
| Heads, 3 a pipe | 36 MiB | 72 MiB |
| Loops in memory, if every one has 16,384 frames | 48 MiB | 95 MiB |
| Stream rings, 192 | 3 MiB | 3 MiB |
| **Total** | **87 MiB** | **170 MiB** |

- **The limit for one instance is 128 MiB**, of the profile's 300 MiB floor for a whole Performance. So a set meant for the device is mono, or
  stereo with fewer stops.
- **Every pipe of the organ is ready, drawn or not.** Drawing a stop must sound at once, so loading a rank when its stop is drawn is not an option.
- An organ over the limit is refused before it loads, through `oscairn.memory`'s estimate, with both sizes in the message. 8,000 sampled
  pipes need about 189 MiB for mono heads alone: that is a desktop's organ, or one with generated ranks.
- **Load time is a gate:** heads are read in file order in batches. At the 167 MB/s measured for sequential reads, 87 MiB is at least 0.6 s, with decoding on
  top.

### Screen

- The first layout uses the host's own elements: the item picker, a list of stops by division, pistons as buttons, shoes as
  sliders. 256 slots are paged by division, never drawn at once.
- Every page draws a frame in under 33 ms at Part Edit's pane on the FANTOM-0, and every stop, piston and shoe works by dial and buttons.
- The console with drawknobs or tabs (step 8) is a widget ([RFC 0051](0051-layout-widgets-and-tabs.md)) with that same limit and the first layout as its fallback.

## Tests and gates

| What | Passes when |
| --- | --- |
| Couplers | Every combination on a small organ gives the expected set of pipes; `through` cycles are refused; no pipe starts twice |
| No stuck pipes | Random keys, stops, couplers and pistons for 10 minutes, then all keys up: every pipe is released and the plugin goes silent |
| Release choice | Holds just below, at and above each `maxHoldMs` pick the right one |
| Release join | At 100 random hold times, the crossfade's level stays within a set range of the loop's |
| Wind | A chord on one 8' stop sits at nominal pitch; full organ sags and recovers; every allowed document stays within the clamp |
| Shoes | No piston, scene or crescendo changes one |
| Hostile documents | Fuzzed organ and rank files are refused or load within the limits, with no panic |
| Real time | No allocation, lock or file access in `process()`, an organ change included |
| Cost | Instructions a pipe held to a baseline in CI; 192 pipes timed on the device |
| Missing rank | Its stop is silent and reported; the others play |

## Ruled out

- **A pipe mode or sample streaming in `org.oscairn.organ`** ([the boundary](#the-boundary)).
- **One plugin per organ.** An organ is data; #277 decided this.
- **A Sound per stop on the Sampler, layered in a Performance.** No couplers, wind or shared pipes, and one part for every stop.
- **Reading another player's organ files at run time.** The plugin would carry their quirks and unbounded inputs forever. A converter runs once,
  off the instrument.
- **Loading ranks as stops are drawn** (above).
- **Convolution inside the organ plugin.** The room belongs to everything that plays in it.
- **Velocity to level.** Organ keys do not do that. A tracker action's effect on the attack could be added per rank later.

## Open questions

1. **The name.** #277 decided on Classical Organ; this RFC proposes Oscairn Pipe Organ, `org.oscairn.pipe-organ`. Digital church organs
   fit the first better, sampled pipes the second. Settle it before step 4 releases an ID.
2. Which ranks may be redistributed for step 7. The survey in
   [#321](https://github.com/oscairn/oscairn/issues/321) found one public-domain sampled pipe organ; the free organ sets it
   checked do not allow it. Whether that organ has enough stops is not checked.
3. Whether one loop a pipe is enough on long held chords, or the waveform format needs several.
4. How crescendo sequences are set on the digital organs players know, so the default behaves as they expect (#312).
5. Whether 256 slots cover the largest organs people will want.
