# Replay fixtures

A directory here is one RECORDING (restructure spec §5.3): `manifest.json` (the header) and
`rec-NNNN.jsonl` segments, taken on the simulator by arming `butaca-rec` against the synthetic
mock server of the day (deleted with the Plex wire, so a re-recording needs `tests/mock_jf.py`). They are regression assertions pinned to the build lineage that recorded them
(§5.5): `tools/butaca-rec diff` compares two, `tools/butaca-rec check` verifies one against
`ALPHABET.json`, and `tests/test_harness.py` checks their schema and closed vocabulary on every
`make check`. **`make check-replay` builds the Linux simulator and executes every committed
recording in both Targets and Resolve modes.** The same driver (`tests/replay_fixtures.py`) gates
the Linux Simulator CI job and retains each run's logs. The gate
runs where the fixtures are recorded, so a failure is one a developer can reproduce locally.
It requires a successful process exit, exactly one clean summary, every difference counter zero,
and frame/grade counts matching the complete committed ledger. Missing manifests or segments,
refused fixtures, timeouts, and incomplete replay all fail; no fixture is quarantined or skipped.
The renderer-backed replay gate is separate from the pure host suite: `make check` tests its
strict result parser, but does not launch the simulator.

Controlled bootstrap accepts **Home**, **Settings**, and the typed synthetic content domain of
**12-person-detail-return** and **13-show-seasons-episodes**. `tests/focusfp.sh --rec --only 12` asks the
current simulator for Flow 12's complete typed synthetic initial input before boot, using the
same contract as replay restoration. It remains synthetic: it does not seed an auth file or patch
a recorded identifier.
Replay acceptance also covers malformed-input refusals and the supported-effect discriminator;
a live-mock focus smoke alone is not replay acceptance. A private recording must pass
`tools/butaca-rec check` before `import`/`rerecord`.

The hash includes `AppFrameV4{route,overlay,focus,tree,session,consent,initial}`: the press machine, the route/overlay words and the
focus fingerprint from phase 2, plus — since phase 5b — `tree`, which is `Dispatcher::state_hash`
(every live container instance's `LogicalState`, the tree's shape and surface phases, saved entry
arguments and return memory even after eviction, the engine's focus and the queue depth), plus
the Session owner's cached logical digest and the typed initial-input digest. Recording and
replay use the same frame-tail composition. Private initialization and complete effect payloads
can contain credentials; only their digests enter shareable probes. Synthetic construction,
not alphabet membership alone, establishes fixture provenance.

Controlled replay supplies Home/Browse results through the production dispatcher and supplies
Flow 12 Detail/Person results at their original store consumers. It binds the recorded Client
explicitly and denies resource execution and data transport. Account, playback, and every other
unlisted domain remain unsupported and fail closed before IO. Product replay has two explicit
modes: Targets substitutes each recorded Focus/Hit resolution before dependent effects, while
Resolve runs the current engine/map and grades every resolution pointwise before continuing.

Person's provider requests use the captured authority throughout controlled recording and replay.
Ambient session-cache recovery cannot retire those requests or introduce unrecorded retries.

The TV's startup WILL/DID foreground notifications are recorded and replayed through the
navigation owner. Recorded notifications cannot restore native playback, change network grants,
or authorize drawing into a physically backgrounded window. During replay the real compositor
still owns window activation, while live keys and FIFO commands cannot join the recorded input
stream. A real background/quit event interrupts replay; recorded background lifecycle remains
unsupported.

Page-capture GPU readiness is also a recorded input, sampled before dispatch. Replay supplies
that observation to the ordinary motion and presentation gates, then computes and grades the
final present decision. Faster GPU completion cannot introduce extra presents or advance a held
transition early. Missing, duplicate, late or unconsumed readiness fails closed; the independent
physical window gate still blocks drawing while backgrounded. Recordings predating this input
are refused at the product shape boundary and must be recorded afresh.

The admission contract also records each synchronous worker-spawn answer with its full request
identity and frame ordering. A refused attempt stays refused during replay, including its normal
retry/backoff; it is not turned into an admitted worker or an asynchronous failure. Natural
recording reads/mints inputs without saving or migrating credentials until validated capture
and recorder attachment. Writer write/rotation/final-flush failures fail application success.
The reader budgets decoded allocations as well as source bytes; the 64 MiB source cap alone is
not a memory bound. Confirmed local erasure retires this App's writer before sweeping its owned
recording/init/control namespace, never the arbitrary target named by `butaca-recplay`.

Historically, the phase-11 driver still fetched live but constrained the frame a result was
observed on (`rust-modules/src/ui/landgate.rs`, spec §3.3 step 3). Every landing
SITE — Home's hubs and each legacy pump's mailbox take — consumes its mailbox through a schedule
of `(frame, arrivals)` pairs per store, taken from the recording's `land` records: an arrival
that is early WAITS for its frame, the frame a landing is due polls for a bounded moment, and one
that is late, unrecorded (`extra`) or never produced (`missing`) is reported and rides the
verdict as `land_diffs`.

The **anchors** include `1-boot-home-chip-grid`, `6-settings-family` (the Settings root's
SelectServer door: the Servers page entered, one navigation focus step inside, and the BACK
step out), and `12-person-detail-return` (a tile of the Person page
opened in Detail, and the BACK that restores it). Phase 7 rerecorded the existing anchors
after an observed loader refusal and added the content-return anchor. **Phase 11 rerecorded all
three onto schema 2**, which carries the landing schedule above. **The product Resolve milestone
rerecorded them onto schema 3**, adding a typed, bit-exact Width/Cap/Line measurement table, one
final `fo` after all drains in each product frame, and ordered `rs` Focus/Hit observations.
A key missing from that table refuses the replay, with one exception: the text-prewarm walks
(`rec::speculative`), which lay out a page no frame is drawing yet so its glyphs are resident.
Their answers are recorded like any other. A key an older recording lacks inside such a walk
answers 0.0, and state, presents, effects and Focus/Hit are still graded on every frame. The
held-page walk measures Flow 12's focused cast caption, which that anchor never drew, because the
Person page is pushed before Detail's replacement capture.

**Current migration:** Home, Settings, and Flow 12 Person anchors are accepted
controlled-replay coverage. Flow 12 has typed initial state, exact synchronous admissions,
recorded content results, and denied resource execution. This bounded support does not imply
all-domain acceptance. Editing manifest fingerprints or state hashes is never a replacement for
rerecording. The Settings anchor now walks the root's SelectServer door: enter the Servers
page, one navigation focus step, BACK out. The earlier Privacy/Legal walk pressed OK on rows
the current root no longer has, and the actions the current rows open emit loop effects the
controlled contract refuses, so it was re-recorded with `tools/butaca-rec rerecord` (state
shape 380541232516096414 -> 13852987339565759636, anchor preserved). The D1 results below
describe that earlier build, not current all-domain acceptance.

**Historical Phase 12 (D1) rerecorded all three again**, and it is the cleanest example of what `rerecord` is
for: `enum Route` was folded into `AppArg`, so `ARG_SHAPE` lost its nested `Legacy:Route{…}` and
gained the seven page names flat — `state_fp` moved from `0x2ee80fef41949b4b` to
`0x489bbd488180e355` — while `LogicalState::write` still emits exactly the bytes it did before, so
NO recorded frame hash changed. The committed artifacts could not be loaded at all
(`replay: REFUSED — state shape 0x2ee80fef41949b4b recorded, 0x489bbd488180e355 here`, all three),
which is the machine-checkable condition `rerecord` verifies for itself; nothing was accepted,
because nothing could be compared. All three anchors were subsequently re-recorded against the current state shape
`10372147871357755035` (`0x8ff14588f61a5e9b`). The plaintext-consent initial
fields moved the declared census to `ControlledHomeInitV5` / `SessionInitV4`; all three
anchors were freshly recorded after the old inputs were observed being refused. The library-type
and compact-row change in #258 subsequently moved the screen census; all three anchors were
recorded again on that combined shape and replayed in both modes with every difference counter
at zero. The `CaptureReadinessV1` input subsequently moved the product wire shape; all three
anchors were freshly recorded again, and both modes graded every frame with every difference
counter at zero. The controlled effect encoder now covers preview
start/stop/transport/seek, item-menu requests, and every content-panel payload with exhaustive
matches. Replay regenerates those typed requests and compares their complete JSON payloads;
it does not decode recorded effects into executable requests. Full playback remains outside
this controlled domain. Flow 12 also waits for the initial Home root to mount before opening
Detail, so a cold renderer taking longer than the 500 ms scenario delay cannot discard the
Detail request. Fixture 12's quarantine is removed. Clean replay summaries require
`input_diffs=0 effect_diffs=0 focus_diffs=0 hit_diffs=0` as well as zero state, presentation,
result, and landing diffs.

Flow 12's own history is worth keeping, because it is what the schedule was built for. Its phase-7
recording was taken while `butaca-detail` loaded the page with a BLOCKING fetch on the SDL
thread; phase 11 made that boot arm asynchronous, so the recording no longer described the build
and the replay diverged on frames 31 and 32 — both recorded `0xd9d6d1334cf4d698`, both replayed
`0xbb2179d70158cf9b` — before re-converging. A recording taken under the async arm could not be
committed in its place: the landing then arrived ~5 ms after boot, the frame it landed on differed
between the recording and every replay, and 927 of 928 frames diverged (three runs of three). The
anchor could not be rebaselined and a stable re-recording needed the gate first. Controlled Flow
12 capture records the typed offline policy and failed provider replies without a WAN call;
replay supplies those replies and admissions with the mock off and resource execution denied. The
trigger remains part of the synthetic initial contract, not a dependency on a timely external 401.

Take the census from this directory's listing. An anchor refuses `--rebaseline` (below); when a
change instead bumps the recorded state SHAPE (`schema` or `state_fp` — 5b's `tree:u64` term did
exactly this), the old fixture cannot even be LOADED, so `tools/butaca-rec rerecord <dir> <name>`
is the verb: it verifies the shape actually moved and replaces the fixture, anchor flag preserved.

**Nothing here may carry a household byte.** The mock server's names are `s[0-9a-f]{8}`; every
other string a recording holds is a protocol constant named in `ALPHABET.json`. A recording taken
against a REAL server lives in `butaca-recordings/` (gitignored, refused by the outbound guard) and
never comes here. A fixture whose `manifest.json` carries `"anchor": true` refuses `--rebaseline`
(a behaviour-change replacement, evidenced by a divergence record); `rerecord`, above, is the
shape-bump escape an anchor does not refuse.

The playback-settings change (#217) adds the two Settings page arguments and their logical
state to the screen census. The prior anchors were observed being refused, then all three were
freshly recorded against shape `13142456728797643905` and passed Targets and Resolve with zero
difference counters. Account/preference I/O remains outside the controlled replay domain: typed
preference effects are rejected by the bridge before capture, worker admission, or persistence.

Localization adds the captured language preference to the controlled initial input
(`ControlledHomeInitV6` / `SessionInitV5`); controlled System resolves to en-US with a 24-hour
clock whatever the host's `LANG`. The #217 anchors were observed being refused on that shape, then
all three were freshly recorded against shape `14389175148146224086` and passed Targets and
Resolve with zero difference counters. The recorded text differs where the change meant it to:
Settings gains the Language destination, the Filmography count is measured as it wraps, and
Detail's release date is the locale's short numeric date (`3/14/2011`, no longer `14 Mar 2011`).

The collection page (#205) adds `AppArg`'s Collection argument, its page memory and the
Collection screen's logical state to the screen census. The prior anchors were observed being
refused (`replay: REFUSED — invalid or incompatible recording`, all three, both modes), then all
three were re-recorded with `tools/butaca-rec rerecord` against shape `7683106202277674285`
and passed Targets and Resolve with zero difference counters.

The Library's Collections type (#205) moves both halves of the census: `PmsMovie` gains
`child_count` (the hubs record and initial state), and the Library's TYPE transaction and layout
change shape (`LibraryType{code:u32}`, `LibraryLayout{…empty:bool…}`). The prior anchors were
observed being refused (`replay: REFUSED — invalid or incompatible recording`, all three, both
modes), then all three were re-recorded with `tools/butaca-rec rerecord` against shape
`5354288741423994209` and passed Targets and Resolve with zero difference counters.

The linked collection shelves on Home and the Library (#205) give a Library section-hub shelf an
optional heading group, which moves the screen census. The prior anchors were observed being
refused (`replay: REFUSED — invalid or incompatible recording`, all three, both modes), then all
three were re-recorded with `tools/butaca-rec rerecord` against shape `2955617958233795258`
and passed Targets and Resolve with zero difference counters.

The detail page's collection shelf (#205) adds an eighth Detail section slot
(`SectionId::Collections`), its remembered column and the `CollectionMember` identity to the page
memory, which moves the screen census again. The anchors recorded against `2955617958233795258`
were observed being refused (`replay: REFUSED — invalid or incompatible recording`, all three,
both modes), then all three were re-recorded with `tools/butaca-rec rerecord` against shape
`12050413345652660670` and passed Targets and Resolve with zero difference counters.

Merging the collections work into the localization branch combines both census moves: the
captured language preference with the collection page, the Library's Collections type, linked
shelf headings and the detail collection shelf. The anchors recorded against
`12050413345652660670` were observed being refused (`replay: REFUSED — invalid or incompatible
recording`, all three, both modes), then all three were re-recorded with `tools/butaca-rec
rerecord` against shape `12097267434420408384` and passed Targets and Resolve with zero difference
counters. The closed alphabet gains the Settings root's shortened crash-report sub-line
("Your crash report identifier and how to have reports deleted."), which the fit-to-slot
translation pass introduced and the Settings recording now measures.

The linked heading's member count (#205) gives a Home shelf and a hub row the hub's `totalSize`,
carried by both the hubs record (`HubsResultV1`'s shelves) and the hubs initial state
(`HubsInitialV1`'s hub rows), so the recorded Home result is no longer byte-identical. Before the
two shape descriptors named the new field, the anchors loaded and diverged on that result
(`result_diffs=1 effect_diffs=1`, all three, both modes). Once they did, the anchors recorded
against `12097267434420408384` were observed being refused (`replay: REFUSED — invalid or
incompatible recording`, all three, both modes), then all three were re-recorded with
`tools/butaca-rec rerecord` against shape `10638452537178981056` and passed Targets and Resolve
with zero difference counters.

The UI fixes batch changed recorded behaviour without moving the shape, so neither verb applied:
an input `FocusMoved` now rides the immediate lane ahead of the frame's Tick (all three anchors:
the same effects reordered, and Home's state from its first key press on), and the About card
now measures its MORE mark at caption size to fade the synopsis under it (Flow 12 refused with
`replay measurement table miss`). Each divergence was attributed by replaying with that change
alone switched off (SAME, every counter zero). The owner approved re-anchoring on 2026-09-29: all
three were recorded afresh on shape `10638452537178981056`, imported with `tools/butaca-rec
import`, marked anchor again, and passed Targets and Resolve with zero difference counters. The
alphabet gains the mock's audio-enhancement codecs (`aac`, `hevc`) and the client-localized hub
titles (`Recently Added Movies`, `Recently Added TV`).

**The #166 replay flip (Jellyfin flavor).** The controlled world's backend moved from Plex to
Jellyfin: `BootstrapAuthority` gained `DevJf` (the synthetic server identity the controlled boot
installs unprobed), the census moved to `ControlledHomeInitV7` / `SessionInitV6`, and
`recorder::features()` stamps the flavor, so the gate's simulator builds with
`--features hostsim,jellyfin` and a Plex artifact cannot even load (features mismatch, then
shape). All three anchors were observed being refused, then re-recorded with
`tools/butaca-rec rerecord` against shape `5212864836643027146` — still against a mock on
`127.0.0.1:32498`, now `tests/mock_jf.py` — and passed Targets and Resolve with every difference
counter at zero. The recordings carry the Jellyfin resource vocabulary end to end: discovery and
hubs results bind the installed `JfClient` (instance 0, no token rotation), every content
admission names client 0, and Flow 12's filmography OK opens a library-held credit's real detail
(the Jellyfin filmography query is a library query, so its rows join to themselves in the
availability index). The Settings anchor's Servers page walk is unchanged and safe: with no
configured servers the page renders the two static rows, the DOWN step lands on the Disconnect
row, and neither press emits a loop effect. The alphabet gains the mock's shapes (32-hex GUIDs,
image routes, `jf.*` hub ids, ratings and codecs, hub/episode/duration/date/audio-label
formats) recorded under `_sources.jellyfin_shapes`.

**Filmography's removal (#675).** The Filmography screen left the census (its argument, page memory
and logical state), the Person store lost its credits mailbox, and the content initial became
`ContentInitialV2` without the two triggers that seeded it. Flow 12 is renamed
`12-person-detail-return`: it walks to the second tile of the Person page, opens it, and BACK
restores that tile. Its keys are `--keys right,ok,back --first 3 --gap 1.6`. All three were
re-recorded with `tools/butaca-rec rerecord` against shape `4681595154773872401`.

**A show's page (#612).** `13-show-seasons-episodes` boots on the mock's first series
(`show=<item id>`, a content initial with `detailok` false, because OK on a show plays an episode and
playback is refused here). It crosses from the episode list to the season column and back at two
scroll positions, enters an episode's text, and goes UP onto the linked facts and DOWN again. Its
keys are `--item series:0 --keys down,left,right,down,down,left,right,right,up,down --first 3
--gap 1.3`. It stays on the first season: loading another one is an async lane the recorder does not
carry yet, and `MetadataCmd::LoadSeason` is refused.

**Rebaselining a shape.** `python3 tests/replay_fixtures.py --rebase-shape --reason <token>`
rewrites each fixture's `state_fp` and appends a `shape_history` entry, and keeps the rewrite only
if the strict replay still grades `SAME` in both modes (a refused rewrite restores the manifest
byte for byte). Both halves of that entry must belong to `ALPHABET.json`: the `from`/`to` values are
the `0x`-prefixed 16-hex spelling `ui/rec.rs` prints, and `--reason` is a TOKEN naming what moved
(the screen or feature word, e.g. `preplay`), never prose — the explanation belongs in the commit
message, because a committed fixture may not carry arbitrary strings.
