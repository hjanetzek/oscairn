# RFC 0053: Oscairn Piano, and electric pianos as a plugin of their own

Status: proposed, 2026-12-22; not built. Every budget below is a design target worked out from the Sampler's
published measurements, not a measurement of a piano engine, which does not exist yet.
Builds on the Sampler's port to Rust and its shared building blocks
([oscairn/sampler#26](https://github.com/oscairn/sampler/issues/26)), sample packs and waveforms
([oscairn/samplepack](https://github.com/oscairn/samplepack)), sound assets
([RFC 0009](0009-sound-assets-and-dependencies.md)), item types ([RFC 0023](0023-item-types.md)), packages with
parts ([RFC 0050](0050-packages-with-multiple-part-types.md)), layouts ([RFC 0051](0051-layout-widgets-and-tabs.md))
and models as library items ([RFC 0052](0052-models-as-library-items.md)).
The pipe organ ([RFC 0054](0054-pipe-organ.md)) shares its sample playback.

## Progress

Checked when built and tested. Each step is its own pull request or release; steps 1 and 2 belong to the Sampler.

- [ ] 1. **Shared sample playback** (sampler#26): the streamer and the sample voice as Rust crates beside
      `samplepack`, with the Sampler's tests and cost gates passing on them ([below](#what-comes-from-the-sampler)).
- [ ] 2. **A second user's needs in those crates**: several regions chosen by the caller, a start frame inside a
      record, a decay the caller can change while a voice sounds. Tested without a plugin.
- [ ] 3. **`piano-dsp`, the resonance**: the string bank, dampers and pedal as a `no_std` crate with offline tests
      and an instruction-count gate. No samples and no plugin.
- [ ] 4. **`org.oscairn.piano`, playable**: the CLAP shell, the built-in Oscairn model, velocity, continuous
      sustain, sostenuto, voice budget, state. Measured on the FANTOM-0.
- [ ] 5. **The model type**: `org.oscairn.piano.model`, its reader and schema, the item picker, and sampled models
      over sample packs. The importer change of [Packages](#packages) lands first.
- [ ] 6. **Mechanical sound**: release samples, damper and pedal noise, hammer hardness, una corda.
- [ ] 7. **Body**: lid positions, soundboard coloring of the modeled parts, duplex strings.
- [ ] 8. **A sampled concert piano** under an open license, as a package, with its size and load time measured.
- [ ] 9. **`org.oscairn.ep`**: the tine voice first, then reed, then damped string
      ([below](#electric-pianos-a-separate-plugin)). Independent of steps 5 to 8.

## Problem

A piano played from the Sampler is a set of unrelated recordings. Four things a pianist hears are missing:

- **Strings are not connected.** Holding a silent chord and striking another should make the held strings ring.
  With the sustain pedal down, every string should answer every note.
- **The pedal is a switch.** The host passes half-pedal values unchanged, but a note-hold rule at CC 64 = 64 has
  nowhere to put them. Pressing the pedal again while a note dies away should catch what is left.
- **The key's release has no sound**, or always the same one.
- **Touch changes steps, not tone**: brightness jumps at each velocity layer's edge.

Full physical modeling answers all four, but its hardest part, the attack of hammer, string and soundboard, is what a
recording does best. Recordings are poor at exactly what depends on the other strings and the pedal.

## Outcome

- **`org.oscairn.piano`** plays recorded notes and models what connects them: string resonance, dampers and
  pedals, duplex strings, hammer hardness, mechanical noise, lid.
- It streams through the crates the Sampler's port produces. There is no second sample engine.
- Pianos are library items of type `org.oscairn.piano.model`. The built-in one, **Oscairn**, needs no package.
- **Electric pianos are a separate plugin, `org.oscairn.ep`**, modeled first, with optional attack samples.
- 64 sounding notes are the target on the FANTOM-0, inside a stated time and memory budget.

## Architecture

```
 note, velocity ──> region choice ──> sample voices (up to 64 notes) ──> hammer tilt ──┬──> stereo sum ──┐
                                                                                       │                │
 pedals ──> damper position per key ──> voice decay                                    └─> bridge (mono)│
                   │                                                                            │       │
                   └──────────────────> string bank (modes of undamped strings, duplex) <──────┘       │
                                                  │                                                     │
                                                  └──> soundboard color ───────────────────────────────>├──> lid ──> out
 key-off, pedal moves ──> release, damper and pedal noise voices ──────────────────────────────────────>┘
```

| Piece | Where it lives | State |
| --- | --- | --- |
| `.osp` packs and `.owf` waveforms: parse, verify, decode | `samplepack`, Rust, `no_std` | Exists |
| Streamer: preload heads, I/O thread, stream rings | New crate from the Sampler | sampler#26, not started |
| Sample voice: interpolation, loops, envelope, reading a head or a ring | New crate from the Sampler | sampler#26, not started |
| `piano-dsp`: string bank, dampers, tilt, lid, generated notes | The piano's repository, `no_std`, no allocation | This RFC |
| `piano-clap`: parameters, state, assets, models, voice budget | The piano's repository | This RFC |

### What comes from the Sampler

The Sampler's plan cuts its engine into three pieces at the port: reading samples from packs, sample playback, and the
per-layer voice (filters, envelopes, LFOs, controller routing). The piano uses the first two. From the third it takes
only the amplitude envelope: a piano voice has no LFO, no controller matrix and no resonant filter, and should not
pay for them.

Each plugin compiles the crates in at a pinned version, so there is no shared library at run time and the pieces are
optimized with each engine's own loop. sampler#26 owns their names and interfaces. What this RFC asks of them:

1. The caller chooses regions; the crate does not own key, velocity or trigger rules.
2. A region may start at any frame of its record. `.owf` key banks already have a start frame, and the Sampler
   already keeps a decoded head for one that does not start at 0.
3. The caller may change a sounding voice's decay rate at each control step, for the dampers.
4. A voice exposes its current output level, for release samples and the voice budget.
5. The late-stream rule stays: a voice whose data did not arrive fades out and is counted. The audio thread never
   waits.

**Order matters.** The piano does not start its own streamer to get ahead of the port. Step 3 needs none of it and can
be built now; steps 4 and later wait for step 1.

### The note

- **One region per note.** Two crossfaded velocity layers would double the voices at every note. The nearest
  layer plays, and a first-order tilt filter moves its brightness to the struck velocity, so there is no step at a
  layer's edge. **Hammer hardness** offsets the same tilt.
- **Samples are recorded dry of what is modeled:** one string group at a time, pedal up. A set recorded with the pedal
  down would sound its resonance twice, so a model says which it is ([the document](#the-document)).
- **Una corda** (CC 67) uses the model's own soft samples when it has them, else a level and tilt offset.
- **Tuning**: stretch and temperament are per-key offsets in the model, applied to samples and strings alike, so
  resonance stays in tune with the notes that cause it.

### Strings, dampers and pedals

**The string bank** is a set of damped modes, each a rotating complex number that decays: up to 1,024, shared among
88 keys, more for the bass and few for the treble. Its input is the mono sum of the sounding voices, the
bridge. Modal banks are an established real-time method for piano strings (Bank, Zambon and Fontana,
["A Modal-Based Real-Time Piano Synthesizer"](https://home.mit.bme.hu/~bank/publist/taslp-piano/index.html), 2010).

- **It cannot run away.** The bank's output never feeds its input, and every mode decays.
- **It does not double a note.** While a key's sample sounds, the output of that key's own modes is faded down: the
  recording already holds them.
- **It costs what is open.** Modes of fully damped strings are skipped once silent.

**A damper is a position, not a state.** For key *k*, with pedal *p* from 0 to 1:

```
lift(k)  = 1 while the key is held or latched by sostenuto, else clamp((p - start) / (end - start), 0, 1)
decay(k) = free(k) + damped(k) * (1 - lift(k))^curve
```

`start`, `end` and `curve` come from the model. Both the key's modes and its sample voice use `decay(k)`, so:

| The player does | What happens |
| --- | --- |
| Holds keys silently, strikes others | The held strings are undamped and ring |
| Presses the pedal fully | Every string is undamped |
| Half-pedals | Strings decay faster, the treble sooner than the bass |
| Releases a key, then presses the pedal quickly | The voice's decay slows again: the pedal catches what is left |
| Uses sostenuto (CC 66) | Only the keys held at that moment stay lifted |
| Plays the top of the keyboard | Those strings have no dampers in the model (`free` always), pedal or not |

- **Notes end when silent,** not at key-off: the plugin sends `NOTE_END` once the voice is below -96 dBFS, the
  Sampler's rule. Voice counts therefore grow with the pedal down, which is what the budget is for.
- **A switch pedal sends 0 and 127** and gets a normal sustain pedal. Half-pedaling needs a continuous pedal and an input
  that reads one. The FANTOM-07 profile declares its HOLD jack a footswitch; its CTRL jacks are expression inputs.
  Whether HOLD can read a continuous pedal is not known.
- **Duplex strings**, the short undamped lengths beyond the bridge, are a small fixed group in the same bank, high in
  pitch, always open, with one level parameter.

### Mechanical sound

- **Release samples** play at key-off, at a level that follows the note's level at that moment, so a long-decayed note
  ends quietly. A model may give several, by velocity.
- **Damper, key and pedal noise** are short regions with one level parameter each. Pedal noise follows how fast the pedal moves.
- These use their own 32 voices, so noise never takes a note.

### Body and lid

The recordings already contain a soundboard and a room. So:

- **Soundboard color** applies only to modeled sound: the string bank, and the generated built-in model.
- **Lid** is the difference from the position recorded: a stereo set of at most 16 second-order filters and one short
  early reflection. Positions are open, half, closed and removed. A model may supply its own differences.
- **No convolution in the plugin.** Room is the Performance's reverb, which other parts share.

### Parameters

Permanent CLAP IDs, neutral names. First set: Level, Tone (role `OSCAIRN_ROLE_TONE`,
[RFC 0044](0044-panel-sections.md)), Hammer Hardness, Velocity Curve, String Resonance, Pedal Resonance, Duplex, Release Level, Key
Noise, Pedal Noise, Half-Pedal Point, Lid, Stereo Width, Tuning Stretch, Polyphony Limit. The model is chosen with the
item picker, never a parameter ([RFC 0052](0052-models-as-library-items.md#ruled-out)).

## Electric pianos: a separate plugin

**Recommendation: `org.oscairn.ep`, its own plugin and package, sharing crates with the piano and no code path at
run time.**

| | One plugin for both | Separate `org.oscairn.ep` (recommended) |
| --- | --- | --- |
| Sound source | Two engines behind a switch | One each |
| Signal path | Linear until the output for one; a nonlinear pickup **per note** for the other | Each loop has one shape and is optimized for it |
| String resonance | Useless in electric mode, except where strings are shared | Not present |
| Memory | An electric sound still loads the streamer and rings | A few MiB; no streamer unless a model has attack samples |
| Parameters | Union of both; half hidden at any time | Lid and dampers in one; pickup position, bark and tremolo in the other |
| Parameter IDs | Permanent, so a wrong union stays forever | Each set small |
| Panel sections | One plugin in two slots | `piano` and `epiano` are already separate slots in RFC 0044 |
| Releases | A change to either can alter saved sounds of the other | Independent `soundChanges` claims |
| **What it costs** | | Two packages, layouts and release pipelines to keep |
| **What it costs** | | A layered piano and electric piano is two instances, about one worker's fixed memory more |

The two costs are real but fixed. Unifying gives up something at every note and in every saved sound.

**The rule for which plugin an instrument belongs to: does striking one note make other notes' strings ring?** If so
it needs the string bank and is a piano model. So an electric grand, with hammered strings, pedals and
pickups but no soundboard, is an `org.oscairn.piano` model with its body off.

**The voices of `org.oscairn.ep`**, one compiled kernel each, chosen by a stepped Type parameter:

| Type | Vibrating part | Pickup | What makes it recognizable |
| --- | --- | --- | --- |
| Tine | A struck rod coupled to a tuned bar: a few inharmonic modes | Magnetic: output follows the rate of change of flux, asymmetric around the rest position | Bell at the attack, bark when struck hard |
| Reed | A struck steel reed: nearly harmonic modes | Electrostatic: output follows the changing gap | Hollow when soft, reedy and clipped when hard |
| String | A short string struck from below, damped by felt at key-off | One or two magnetic pickups, with selectable position and phase | Percussive, with a sharp release |

- **Modes, then the pickup's curve, per note.** The curve must come before notes are summed: applied after,
  a chord would intermodulate as it does in an amplifier. It runs oversampled by two, to keep its harmonics from folding.
  Published models of both the tine and the reed take this form, a mechanical part followed by a nonlinear pickup
  ([Falaize and Hélie, 2017](https://hal.archives-ouvertes.fr/hal-01470949);
  [Pfeifle, 2017](https://dafx.de/paper-archive/details/W0D0fMDJBUxiacAi_398wg)).
- **Attack samples are optional**, per model: a short hammer noise in memory, never streamed.
- **Amplifier, tremolo, phaser and chorus are effects**, from Oscairn Effects. The plugin has none but a stereo tremolo
  that belongs to the instrument itself.
- Its model type is `org.oscairn.ep.model` (suffix `.oep-model`), with a built-in Oscairn for **each** Type. A model's
  `fits` names its Type, so the picker shows only models that fit (RFC 0052).
- Recorded electric pianos stay playable today, on the Sampler. This plugin does not replace those Sounds.

## Models

### The type

`org.oscairn.piano` declares it in a required `library` part, `Types/org.oscairn.piano/model.json`:

```json
{ "format": "oscairn.type", "version": 1,
  "id": "org.oscairn.piano.model", "name": "Piano Model", "plural": "Piano Models",
  "recognize": { "folder": ".opiano-model", "document": "model.json", "format": "org.oscairn.piano.model" },
  "storage": "managed", "folder": "Items/org.oscairn.piano.model", "identity": "id", "fields": [] }
```

A model is then `Items/org.oscairn.piano.model/<Name>.opiano-model/model.json`. The suffix is 13 characters, within the
readers' limit of 16. `recognize.version` is left out, so the library lists every document version and the plugin asks
for those it reads.

### The document

```json
{ "format": "org.oscairn.piano.model", "version": 1,
  "info": { "id": "com.example.piano.studio-grand", "name": "Studio Grand" },
  "notes":    { "waveform": "<64 hex>", "pedal": "up", "soft": "<64 hex>" },
  "release":  { "waveform": "<64 hex>", "followLevel": 1.0 },
  "noise":    { "damper": "<64 hex>", "pedalDown": "<64 hex>", "pedalUp": "<64 hex>" },
  "tuning":   { "stretch": [[21, -12.0], [60, 0.0], [108, 18.0]] },
  "damper":   { "start": 0.35, "end": 0.75, "curve": 2.0, "highestDamped": 88 },
  "strings":  { "modes": 1024, "inharmonicity": [[21, 0.0003], [108, 0.01]], "decay": [[21, 14.0], [108, 0.4]] },
  "duplex":   { "level": -30.0 },
  "hammer":   { "tilt": [[1, -9.0], [64, 0.0], [127, 6.0]] },
  "body":     { "color": [], "lid": { "recorded": "open" } } }
```

The values show the shape only; none is measured.

- **Audio is named, not embedded.** Samples are items of `org.oscairn.sample-types.sample`, mapped to keys and velocities by
  `.owf` waveforms, and both are named by content. The host stores each once, and a model's own hash covers its audio,
  since a different recording has a different ID.
- **Every field but `format`, `version` and `info` may be left out** and takes the built-in model's value. Values out of
  range and unknown fields are refused, never clamped.
- `.owf` allows 1,024 samples in a waveform: 88 keys in 11 velocity layers, or every third key in more.
- Sample packs are 16-bit. Deeper recordings are dithered to 16 bits on import. A quiet layer should be recorded at a
  healthy level with its gain in the waveform.
- **The state** holds the choice as `{picker, type, id, sha256}`. The plugin lists the model, its waveforms and their
  samples in `oscairn.asset-dependencies`, so exports carry everything that sounds.

### Versions

RFC 0052's rules, applied:

- The document's `version` counts up on any format change, an added field included. The type's ID never changes.
- The picker's `maxVersion` is the highest version this build reads; it keeps reading all older ones.
- `info.id` is permanent once published. A changed model is reported when a sound that uses it opens.
- A release that changes how an unchanged model sounds says so in its `soundChanges` claim
  ([RFC 0043](0043-moving-sounds-to-newer-plugin-versions.md)).

### The built-in Oscairn model

RFC 0052 requires a built-in model that is compiled in and needs no package. A sampled piano cannot fit in a
binary, and a silent fallback would break that rule. So the built-in model is **generated**:

- `piano-dsp` holds a small table: partial frequencies, levels and two decay rates per key range, and a hammer noise shape.
- When the model is prepared, off the audio thread, the plugin renders every third key at two velocities, 2 s each,
  into memory. After that a crossfaded loop decays by the table.
- Those notes play through the same sample voice as recorded ones. The audio thread has one path, and the
  resonance, dampers and lid all work on it.

At 48 kHz, mono, 16-bit, that is 30 keys × 2 × 2 s = 11 MiB, shared by all contexts of an instance. Rendering is estimated at
about 0.35 s on the FANTOM-0 (40 partials a note on average); the gate is 0.5 s. It should be a plain, usable piano, not an
imitation of any instrument. It is neutral: no maker's name appears in it, in the parameters or in the plugin.

### Makers' names

- A model made to sound like a particular maker's instrument ships only in a package of its own, with release
  `"kind": "models"` and an ID such as `org.oscairn.piano.<maker>`. `modelsFor` names `org.oscairn.piano`, a soft
  relation and never a dependency.
- The maker's name may appear in that package's ID, name, summary and tags and its items' `info`. It may not appear in the plugin's
  ID, name, parameters, value texts, layouts, defaults or built-in model, nor in `org.oscairn.ep`'s Types.
- Only audio whose license allows redistribution goes in, with its credit in the package's `licenses` part. Recordings of
  another maker's sampled instrument never do.

### Packages

| Package | Parts |
| --- | --- |
| `org.oscairn.piano` | `build` per platform with its `Layouts/`; a required `library` with the type and an init Sound; `licenses` |
| A sampled piano | One `library` part: the model items, with their waveforms and samples; `licenses` |
| `org.oscairn.ep` | As the piano; its models need no samples |

- A package with samples depends on `org.oscairn.sample-types`, which declares the sample and waveform types.
- **A gap to close first.** The official repository's importer takes only managed item folders in a `kind: "models"` release
  and refuses anything else, handler-kept `.osp` and `.owf` files included. Proposed: accept those of
  `org.oscairn.sample-types`, each named by an item in the package, and refuse one that nothing names. This is a change
  in [oscairn/packages](https://github.com/oscairn/packages), and RFC 0054 needs it too.
- Transfer is [RFC 0050](0050-packages-with-multiple-part-types.md#chunks)'s: samples under 1 MiB travel in packs of up to
  64 MiB, larger ones as blobs, and files over 16 MiB in chunks.

## Budgets on the FANTOM-0

The device: four Cortex-A53 cores at up to 1.8 GHz, 992 MiB seen by the kernel, 48 kHz in blocks of 128 frames. A
block lasts 2,667 µs. A worker may take half of it, 1,333 µs, or 4,000 µs with the extra block of
[RFC 0045](0045-audio-scheduling-on-small-devices.md).

### Time

Planning figures. The Sampler's [cost document](https://github.com/oscairn/sampler/blob/main/docs/cost.md) counts 8,826 instructions a
block for an unfiltered stereo voice and 12,166 with a filter, and measured about 1.0 ns an instruction on this core.

| Work a block | Basis | Mean, µs |
| --- | --- | --- |
| 64 stereo notes | Target 9,500 instructions each: the unfiltered voice and a tilt | 610 |
| String bank, 1,024 modes, pedal down | 256 four-lane groups × 7 instructions × 128 frames | 230 |
| Lid, soundboard color, reflection | Estimate | 60 |
| Release and noise voices, events, shell | Estimate | 50 |
| **Total** | | **950** |

- **The mean fits half a block; the worst blocks may not.** With 64 mono voices the Sampler's 99th percentile was 1.67
  times its mean on this device. The same ratio here gives about 1,590 µs, above 1,333. So the profile should give the piano the extra
  block, as it does the Sampler, unless step 4's measurement shows it is not needed. That adds one block, 2.7 ms.
- **If it still does not fit, in this order:** fewer modes, the bass modes at half rate, then a lower device polyphony. Never a
  silent change to a saved sound's parameters.
- **Reading and decoding** run on the I/O thread, below the audio threads. A 48 kHz stereo stream costs about 3.8 million
  instructions a second to decode, so 64 are about a quarter of a core. Uncompressed they are 12.3 MB/s, against about 167 MB/s
  measured for sequential reads.
- **Over the limit**, the plugin gives up notes through `oscairn.voice-budget`: releases first, then the
  quietest pedaled notes, held keys last. The string bank keeps ringing, which hides much of the loss.
- **`org.oscairn.ep`**: a target of 6,000 instructions a voice, so 64 notes are about 380 µs with nothing to stream.

### Memory

| Item | Size |
| --- | --- |
| Note heads: 88 keys × 8 layers, stereo, 16,544 bytes each | 11.1 MiB |
| Release heads: 88 keys × 3, stereo | 4.2 MiB |
| Stream rings: 96 of 16,464 bytes | 1.5 MiB |
| String bank, voices, filters, tables | under 1 MiB |
| Built-in model, only while chosen | 11 MiB |
| **Limit for one instance, samples included** | **80 MiB** |

The profile's floor for a whole Performance is 300 MiB, so 80 leaves room for other parts. A model over the limit is
refused before it loads, through `oscairn.memory`'s estimate, with a reason that names both sizes. Whole samples
stay on storage and in the kernel's reclaimable file cache.

### Screen

- The layout uses only the host's own elements: item picker, knobs, switches, a list for the lid. There is no custom widget in the first
  version, so there is no Slint code to check or fall back from.
- Every page draws a frame in under 33 ms at Part Edit's pane on the FANTOM-0 (RFC 0051's limit) and is fully usable by
  dial and buttons.
- Two pages: **Piano** (model, Tone, hardness, resonance, lid, level) and **Mechanics** (noises, half-pedal
  point, tuning, polyphony).

## Tests and gates

| What | Passes when |
| --- | --- |
| Silence | No input, pedal down for 60 s: output is exactly zero after the tail, with no denormal numbers |
| Resonance | Hold C3 silently, strike and release C4: energy remains at C3's harmonics, and none when C3 is not held |
| Half pedal | Decay time rises monotonically with the pedal position; a pedal caught after key-off slows the decay |
| Stability | Random pedals and notes for 10 minutes: the bank's energy never exceeds its input's bound |
| No doubling | One note with the resonance on and off differs by less than a set level at the note's own partials |
| Real time | No allocation, lock or file access in `process()`, a model change included |
| Cost | Instruction counts per voice and per 128 modes held to a baseline in CI; the 64-note case timed on the device |
| Fallback | A state naming a missing model plays Oscairn, keeps its parameters, and the host reports it |
| Portability | `piano-dsp` builds for a target with no standard library |

## Ruled out

- **A fully modeled acoustic piano, now.** The attack is the costly and least certain part. The string bank, dampers and
  body are the reusable half, and the generated model leaves a place for a modeled attack later.
- **Resonance samples** (a second, pedal-down recording of each note): doubles storage and streams, and knows nothing of which
  strings are open.
- **Piano resonance as a feature of the Sampler.** It needs every voice of the instrument and the pedal's position, and would
  add cost and parameters to every other sampled sound.
- **A second streaming engine,** or copying the Sampler's C++ streamer into a Rust plugin until the port lands.
- **Convolution for the soundboard on the device.** Not needed for a coloration this small.
- **Electric pianos on the FM engine as the answer to this RFC.** Those Sounds remain; they are a different instrument.

## Open questions

1. Is the generated built-in piano good enough to be what a new user hears first, or should the init Sound use
   a sampled piano from a required package? Recommended: judge by listening at step 4.
2. Which openly licensed recordings meet the dry, pedal-up requirement for step 8.
3. Whether the extra block's 2.7 ms is acceptable for a piano, to be judged by playing.
4. Whether piano and electric piano parts should be able to share one worker process to save its fixed memory (RFC 0045's
   plugin groups).
