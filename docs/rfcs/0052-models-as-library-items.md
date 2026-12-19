# RFC 0052: Models as library items

Status: proposed, 2026-12-19, from the owner's decisions of that day on #775 ([below](#decided-by-the-owner-2026-12-19));
not built. Tracker: #775.
Builds on item types ([RFC 0023](0023-item-types.md)), sound assets and the `oscairn.assets` extension
([RFC 0009](0009-sound-assets-and-dependencies.md)), the library and its files
([RFC 0021](0021-sounds-performances-and-library.md)), moving sounds to newer plugin versions
([RFC 0043](0043-moving-sounds-to-newer-plugin-versions.md)), packages with parts
([RFC 0050](0050-packages-with-multiple-part-types.md)) and the two control layers
([RFC 0049](0049-control-layer-in-rust.md)).

**Why a new RFC, not a section of RFC 0023.** RFC 0023 says what an item type is, and every step it
names but the DJ types is built. This change touches the Performance and Sound files, the
`oscairn.assets` extension, exports, the repository index and version moves as much as item types.
RFC 0023 keeps its rules; this RFC adds a kind of type that plugins read, and only says what
changes elsewhere.

## Progress

Checked when built and tested. Each slice is one pull request with its tests, in both control layers
where it touches them, and a test that is shown to fail with the code broken. **Bounded** marks a slice
a local model can take with this text as its brief; **judgment** marks one that needs a Claude agent.

- [ ] 1. **Listing by type** (bounded). The library index keeps each managed item's document `version`
      and its content hash (as `info.hash` is computed), for every type. `assets.items`
      ([below](#the-assetsitems-request)) in both layers, its order, filter and caps. A transcript,
      `core/control/tests/transcripts/items.txt`, over a test type: no items, one, two with the same id
      and other hashes, a version above `maxVersion`, more than the cap, a type not known. A package
      whose required `library` part holds only `Types/` installs and its type is known (a corpus case;
      whether today's readers accept such a part is not checked, and they change if they refuse it). Docs:
      `docs/control-protocol.md`.
- [ ] 2. **`oscairn.assets/draft-5`** (judgment: ABI and threads). The header's struct and two members
      ([below](#the-list-call-in-oscairnassets)), `tools/check-clap-ext.py`, the vendored
      `oscairn-clap-sys` bindings and `core/clap-host/rust/src/bindings.rs` regenerated, the
      pass-through in `core/clap-host/rust/src/host.rs` (NULL in the indexer's table,
      `discovery.rs`), the worker's forwarding (`core/engine/rust/src/worker/mod.rs`), and the
      embedder tables of both layers answering from slice 1's code. `core/clap-host/tests/Fixture.cpp`
      gains a call from the main thread and one from `process()`, and a test compares every field the
      fixture reads with `assets.items`, in process and in a worker; the call from `process()` returns
      0. Docs: `docs/plugin-porting.md`.
- [x] 3. **`dependencies.items`** (bounded). Performance version 14 and Sound version 9
      ([below](#dependenciesitems-in-performance-and-sound-files)): written at every save from the
      nodes' item references, refused when it differs from them on read, in both layers' readers and
      writers, `docs/performance.schema.json`, `docs/performance-format.md`, recorded vectors made again.
- [ ] 4. **The load rule and its report** (bounded). The four steps of
      [hash mismatch](#which-item-a-state-gets) run at a Performance load, a Sound load and an import, in
      both layers, each `changed` or `missing` result a `session.status` notice in the words given.
      Extends `items.txt` or a transcript of its own: same id and hash, same hash and another id, same
      id and another hash, nothing.
- [ ] 5. **Export collectors** (judgment: the largest piece, two layers' archive code). Exports carry
      the model items their Performances and Sounds name, with their types and licenses
      ([below](#exports-and-imports)); an install of such an archive lists what it lacks as
      `missingItems`. C++ `core/control/src/performance.cpp` and `library.cpp`, Rust
      `core/control/rust/src/session/export.rs` and `assets.rs`. Tests: `control-archives` (export, then
      install on a second home with and without the model), `docs/library-archive.md`.
- [ ] 6. **Catalog lookup by hash** (judgment for the index; the request is bounded). The index's
      library parts gain `typed` ([below](#the-catalog-lookup-by-hash)), written and checked by
      the template's `build-index.py` (`tools/package-repository/test_build_index_v4.py`); `packages.findItem` in both
      layers, in a transcript against a folder repository.
- [ ] 7. **Version moves report model changes** (bounded). `versions.job`'s items gain `models`, and an
      item whose models differ is `changed` ([below](#version-moves)). Tests: `control-version-moves` and the
      Rust move tests, with a fixture plugin whose state names a model.
- [ ] 8. **Removal warnings** (bounded). `packages.removal`, `packages.removePart` and `library.delete`
      name the saved Performances and Sounds whose `dependencies.items` an item they remove satisfies
      ([below](#removing-a-model)). Tests in `control-package` and the Rust package tests.

The plugin side is not in this list: the organ (oscairn/organ#37) and the rotary (oscairn/effects#38)
declare their types, ship their models as library parts, list them with draft 5 and save
`{type, id, sha256}` in their state. Once the organ reads its voicings by type, its `library_root`
lookup of `org.oscairn.organ.voicings` and that asset library go, in the same release.

## Problem

The organ's voicings, the rotary's models and next each effect's models are data a plugin reads.
Today the organ finds its voicings by asking for one asset library by ID (`library_root`, draft 2), so
a model works only if a particular package installed it. A product built on Oscairn that ships only a
plugin's own model, a maker's models from the Catalog, a user's own, and exports that carry the models
they use all need the plugin to find its models by **what they are**, not by who installed them.

## Outcome

A plugin's models are library items of an item type the plugin's package declares. The library indexes
them wherever they came from. The plugin lists them by type through `oscairn.assets`, a saved state
names one by type, id and content hash, Performances and Sounds record the ones they use, exports carry
them, and an import missing one can find it in the Catalog by its hash. Every plugin also has a
built-in model, compiled in, named **Oscairn**: it needs no package and plays when a model is missing.

## Model types

A model type is an ordinary RFC 0023 type, **managed**, identified by `id`, declared in a `library`
part's `Types/` like any other ([decision 1](#decided-by-the-owner-2026-12-19)). Plugin and asset
packages still declare none; models never ship in `assets` parts.

**Naming.** RFC 0023 already requires a type's ID to be under the ID of the package that declares it
(`org.oscairn.sample-types.sample`, `.waveform`). For a version 4 package that is the package's `id`.
A model type's ID is `<package ID>.<kind>`, where `<kind>` is one lowercase word (letters, digits and
`-`) naming one model in the singular; for an effect's models it is `<effect>-model`. Its document
`format` is the type ID, its folder suffix `.o` plus the kind, its folder the plural in capitals.
The suffix is a dot and a lowercase word of at most 16 characters, dot included: both readers refuse
any other (`t.suffix.len() < 2 || t.suffix.len() > 16` in `core/control/rust/src/files/item_types.rs`,
`t.suffix.size() < 2 || t.suffix.size() > 16` in `core/control/src/item_types.cpp`), so a kind is at
most 14 characters. The first two:

| Type ID | Declared by | `recognize` | `folder` |
| --- | --- | --- | --- |
| `org.oscairn.organ.voicing` | `org.oscairn.organ` | folder `.ovoicing`, document `voicing.json`, format `org.oscairn.organ.voicing` | `Voicings` |
| `org.oscairn.effects.rotary-model` | `org.oscairn.effects` | folder `.orotary-model`, document `model.json`, format `org.oscairn.effects.rotary-model` | `RotaryModels` |

The rotary ships in `org.oscairn.effects`. The effects' other kinds, with their suffixes and lengths:
`reverb-model` (`.oreverb-model`, 14), `delay-model` (`.odelay-model`, 13), `eq-model` (`.oeq-model`,
10), `dynamics-model` (`.odynamics-model`, 16), `chorus-model` (`.ochorus-model`, 14), `tremolo-model`
(`.otremolo-model`, 15), `amp-model` (`.oamp-model`, 11) and `rotary-model` (`.orotary-model`, 14),
each type `org.oscairn.effects.<kind>`.

**Items are folders.** A model is a managed item: a folder holding its document with an info block,
`Voicings/<name>.ovoicing/voicing.json`, never a flat `.json` file. The plugin's own models folder beside
the plugin file, which it reads on a host without draft 5, holds items in the same layout. There is no
reading of flat files: formats break freely before the first public release, and today's `Voicings/*.json`
move into folders with this change.
A model type never uses the `oscairn.` prefix, so its kind is its whole ID and never one of Oscairn's.

**The type lives in a required part.** The plugin's package declares the type in a required `library`
part (`Types/org.oscairn.organ/voicing.json`), so the type is known with every model part off. That part
may hold only `Types/`, with no items: a plugin with no init Sounds need not invent any, and neither the
organ nor the effects has an init library part today. It may also be the init library, when there is one. The
models themselves ship in `library` parts (`org.oscairn.organ.voicings-hammond`), required or optional
as the publisher chooses under RFC 0050's part roles, which this RFC does not change. A model package
from another publisher names the plugin's package in `dependencies.packages` and declares no type; an
export carries the type as RFC 0023 step 3 already does, read-only until the owner's package is
installed. Read-only items are still listed and still play.

**Versioning.** The type's manifest leaves out `recognize.version`, so the library indexes items of
every document version; each model document carries its own `version`, which counts up when its
format changes. The plugin passes the highest version it reads when it lists, and sees no item it
cannot read. The type ID never changes for a new format; only a different kind of thing gets a new
type. A plugin version's RFC 0043 claim (`opensStateFrom`) covers states that name models as it covers
any other state.

**Identity and hash.** An item's `id` is its info block's, made by its publisher or at the user's first
save, as for any managed item. Its **sha256** is computed by the host the way a Performance's
`info.hash` is: the document without its info block, then each other file in the item's folder by path
with its own SHA-256, in path order. The host never takes a hash a file claims. Names, tags and
revisions are not contents.

## Which item a state gets

A plugin's state names a model as `{type, id, sha256}`. Among the installed items of that type, in list
order ([below](#the-list-call-in-oscairnassets)), the state gets
([decision 3](#decided-by-the-owner-2026-12-19)):

1. the first with that id and that sha256;
2. else the first with that sha256, whatever its id: the same contents, so nothing is reported;
3. else the first with that id: it plays, and the change is **reported**;
4. else none: the built-in model, Oscairn, plays, and the model is **reported missing**.

A state never falls back to the built-in model while step 3 finds an item. The plugin applies these
steps to what the list call gives it; the host applies the same steps to the Performance's or Sound's
`dependencies.items` at a load or an import and reports in `session.status`'s `notices`, so the report
does not depend on the plugin:

- `<part>: <plugin>'s <type name> '<item name>' has changed since this was saved; the installed one plays`
- `<part>: <plugin>'s <type name> '<id>' is not installed; Oscairn plays`

`resolve` (draft 1) answers an item reference by its document's path only at steps 1 and 2: a given
hash must match, as for any reference.

## The list call in `oscairn.assets`

`oscairn.assets/draft-5` adds two trailing members, as each draft has; a host answers drafts 1 to 4
with the same table. A plugin on a host without draft 5 gets NULL and uses its own models folder beside
the plugin file, as today.

```c
/* Draft 5: the installed library items of a type (docs/rfcs/0052-models-as-library-items.md). Main
 * thread only. item_count takes a snapshot of the items of `type` (an item type's ID, at most 128
 * bytes) whose document version is at most max_version (0: any), ordered by name, then id, then
 * sha256, then library, bytewise; it returns how many it holds, at most OSCAIRN_ITEMS_MAX, and
 * replaces this instance's (this clap_host_t's) earlier snapshot. item_get copies entry `index` of the latest
 * snapshot into item and returns true; false when index is past its end or there is none. Called on
 * any other thread, item_count returns 0 and item_get false, doing nothing. An unknown or malformed
 * type gives 0. Paths are read-only and stay valid while the item is installed. From an indexer,
 * item_count and item_get are NULL. */
static const char OSCAIRN_EXT_ASSETS[] = "oscairn.assets/draft-5";
static const char OSCAIRN_EXT_ASSETS_DRAFT_4[] = "oscairn.assets/draft-4";
#define OSCAIRN_ITEMS_MAX 1024
typedef struct oscairn_item {
    char type[129];    /* the type's ID, as asked */
    char id[65];       /* the item's info id, at most 64 bytes */
    char name[257];    /* its info name, UTF-8, at most 256 bytes, no control characters */
    char sha256[65];   /* its contents' SHA-256 as the host computed it, 64 lowercase hex digits */
    char library[65];  /* the installed library holding it; empty: the user's own storage */
    char path[1024];   /* its document's absolute path, read-only */
    uint32_t version;  /* its document's version */
} oscairn_item_t;
typedef struct oscairn_host_assets {
    /* ... draft 1 to 4 members as they are ... */
    uint32_t (CLAP_ABI *item_count)(const clap_host_t*, const char* type, uint32_t max_version); /* draft 5 */
    bool (CLAP_ABI *item_get)(const clap_host_t*, uint32_t index, oscairn_item_t* item);          /* draft 5 */
} oscairn_host_assets_t;
```

- **Threads.** The host knows its main thread and checks it before anything else; a refused call takes
  no lock and allocates nothing. State loads run on the main thread, so a plugin lists while it loads a
  state and when it opens its chooser, never from `process()` or `activate()`.
- **Limits.** At most 1024 items per snapshot (the first 1024 in order; a count of exactly
  `OSCAIRN_ITEMS_MAX` may mean more), strings as the struct bounds them, documents within the library's
  4 MiB bound. An item whose name, id or path does not fit is left out, never cut short.
- **One snapshot per instance.** The snapshot belongs to the `clap_host_t` the call is given, so each
  plugin instance has its own: two instances listing on the main thread, interleaved, never overwrite
  each other's. It is freed when the instance is destroyed.
- **A snapshot, not a live list.** An install between two lists changes the next snapshot, never the one
  the plugin is reading. The host pushes nothing; the plugin lists again when it opens its chooser.
- **Workers.** A plugin in a worker process gets the same answers: each call is one exchange with the
  engine, which keeps the snapshot for that instance, as `resolve` and `library_root` are forwarded now.
- **Hostile input.** Unsigned and user-made models are listed like any other; the plugin's reader
  refuses malformed documents, as the organ's and rotary's do.

The chooser shows Oscairn first, then the listed items.

## The `assets.items` request

Answered in each control layer by the same code as the list call, so one transcript covers both layers
and the fixture plugin's reads can be compared field by field with it. Permission `library`, like the
other `assets.*` requests.

| Method | Parameters | Result |
| --- | --- | --- |
| `assets.items` | `type` (an item type's ID), optional `maxVersion` (0 or absent: any) | `items`: each `{type, id, name, sha256, library, path, version}`, in the call's order and under its caps; `truncated`: true when more matched than the 1024 returned. A type not known is `-32602` |

```json
{"jsonrpc":"2.0","id":7,"method":"assets.items","params":{"type":"org.oscairn.organ.voicing","maxVersion":1}}
{"jsonrpc":"2.0","id":7,"result":{"items":[{"type":"org.oscairn.organ.voicing","id":"6f1c…","name":"Hammond B3",
 "sha256":"9a0e…","library":"org.oscairn.organ.voicings-hammond","path":"/…/Voicings/Hammond B3.ovoicing/voicing.json",
 "version":1}],"truncated":false}}
```

## `dependencies.items` in Performance and Sound files

A plugin lists each model its state names in `oscairn.asset-dependencies` as a reference with
`library` empty, `path` `<type ID>:<id>` and `sha256` the item's hash, `optional` true (the built-in
model is its fallback). A type ID always holds a dot, so these paths never meet draft 4's `sample:` and
`waveform:` references.

Performance version 14 and Sound version 9 add `dependencies`: `{"items": [{type, id, sha256}]}`, the
nodes' item references without repeats, sorted by type, id and sha256, at most 4096. A save writes it;
a reader refuses a file whose list is not exactly that. It is what the load rule, the export
collectors, the Catalog lookup and the removal warnings read, without opening the nodes.

## Exports and imports

The export collectors of both control layers (`Session::exportArchive` and the Rust `export.rs`, for
Performances, Sounds, library items, libraries and setlists alike) gather, for each
`dependencies.items` entry of the items they export:

- the item the load rule's steps 1 to 3 pick, its whole folder, into the export's library part under
  its type's folder;
- its type's manifest under `Types/<owner package ID>/`, as RFC 0023 step 3 carries types now;
- the license texts of the package that installed it, under `Licenses/<library ID>/`, and its `source`
  when the license needs one (RFC 0050's copyleft rule, per part).

A step 3 pick is exported and named in the export's notes as changed; a step 4 entry is named as
missing and the export goes on, as an optional asset reference does. The built-in model needs nothing.
Exports still carry no optional part and no whole asset library (RFC 0050).

Installing an archive installs the model items it carries as any managed items. Its answer
(`library.install`, `performance.import`) gains `missingItems`: each `dependencies.items` entry that
neither the archive nor the device satisfies at step 1 or 2, `{type, id, sha256}`, for the app to offer
from the Catalog.

## The Catalog lookup by hash

The repository index (version 2, RFC 0050) gives each `library` part `typed`: each item of a type a
package declares (not Oscairn's own Performances, Sounds, setlists, samples and waveforms),
`{type, id, sha256}`, at most 4096 per part. The index builder computes the hashes from the part's files
by the rule above and refuses a part that exceeds the bound.

| Method | Parameters | Result |
| --- | --- | --- |
| `packages.findItem` | `type`, `sha256`, optional `id` | `matches`: at most 16, each `{repository, package, release, part, id, sha256, exact}`, from the enabled repositories' indexes as `packages.list` reads them: those with the hash (`exact` true) first, then, with `id` given, those with that id (`exact` false), newest stable release first in each |

The app offers an exact match with `packages.install` or `packages.addPart`; an inexact one is offered
as a changed model, which the load rule reports once it is installed.

## Version moves

`versions.move` re-saves a state through the newer plugin version, which may name another hash for a
model (step 3). A move must report that sound change, never make it silently. Each item in
`versions.job` gains `models`: each entry whose `{type, id, sha256}` the move changes,
`{node, type, id, before, after}` (`after` null when the moved state names no such model), and an item
with any is `changed`, as a parameter change makes it. The job opens each node in a worker, whose list call is forwarded as any worker's is, so the plugin
lists models as at any load; a model missing there is reported and does not fail the move.

## Removing a model

`packages.removal`, `packages.removePart` and `library.delete` name the saved Performances and Sounds
whose `dependencies.items` the removed items satisfy at steps 1 or 2, as a warning. Nothing is refused:
those Performances then play by the load rule, and say so.

## Ruled out

- **Models in `assets` parts, or plugin packages declaring types.** Library parts already carry types
  and items, and RFC 0023's rule stays ([decision 1](#decided-by-the-owner-2026-12-19)).
- **Falling back to the built-in model on a hash mismatch.** The installed item with the same id plays,
  reported ([decision 3](#decided-by-the-owner-2026-12-19)).
- **A list callback across the ABI.** Count and get, over a snapshot, keep allocation and reentrancy out
  of the plugin's side and freeze well in a transcript.
- **A `default: on` flag for parts.** Deferred by the owner on 2026-12-19; optional parts keep RFC 0050's
  rules.

## Decided by the owner 2026-12-19

1. Models ship as `library` parts; RFC 0023 is unchanged; the types are declared in the library part's
   `Types/`.
2. A per-part `default: on` flag was proposed, then deferred the same day: optional parts keep RFC 0050's
   rules.
3. On a hash mismatch the plugin loads the installed item with the same id and reports it, never the
   built-in; `versions.move` reports the sound change.
4. The built-in model in every plugin is named "Oscairn".
