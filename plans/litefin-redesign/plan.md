---
type: planning
entity: plan
plan: "litefin-redesign"
status: active
created: "2026-12-06"
updated: "2026-12-22"
---

# Plan: litefin-redesign

## Problem / Context

Issue #449. The reference is now `butaca-mockup-litefin.zip` (2026-12-06): nine design-canvas
pages at 1920x1080 plus `canvas.json`. The previous reference (`butaca-rediseno-mockup.zip`) and
its plan `plans/butaca-mockup-fidelity` are superseded. Phase 1 of that plan (commit `efe7afed2`)
is history and stays cited, nothing else survives.

The app today keeps the previous bar, palette and screen compositions. The new mockup changes the
shared chrome, the type family, the Home composition, and adds two screens that do not exist
(Genre, Series) plus a split Settings with an Apariencia page.

## Target Outcome

Every surface of the app is the Litefin design: Poppins, a 112 px bar with five destination pills,
the 470 px framed hero, gradient media cards, a six-column library with a genre filter and an A to Z
index, a full-screen detail with a floating back disc, a series screen with a fixed season column,
the new OSD, the six-column search keyboard, and the split settings with Apariencia.

Proven with a reviewed 1920x1080 capture per surface, and with host, hostsim, release, replay and
capture gates green on the committed tree.

## Reference

- `plans/litefin-redesign/reference/butaca-mockup-litefin.zip`, the untouched export.
- `plans/litefin-redesign/reference/project/`, the nine `.dc.html` sources, readable HTML with
  inline styles. Measurements come from their `style` attributes.
- `plans/litefin-redesign/reference/pages/01..08.png`, the pages rendered at 1920x1080 with their
  sample data. `04-detail`, `05-series` and `06-player` render without a bar by design.

## What already exists (verified in `main` `50d43d08c`)

- Five pill destinations already routed: `app/chrome.rs`'s `Pill::{Home, Section(Movies),
  Section(TV), Favorites, Search}`. Favoritos is `ContentArg::Collection` with `is_favorites()`.
- Settings is one page with three groups (`screens/settings/page.rs`, `Field`/`Group`). The
  mockup's seven-entry rail is new structure.
- Genre is a filter inside the library menu plus a chip on the detail, with no screen of its own.
- One `DetailScreen` serves films and series (`screens/detail/`), with seasons in `season.rs` and
  episodes in `episodes.rs`.
- The bar is `Bridge::draw_chrome`; the strip is `TabContainer` at `GroupId(0xFFFF_0001)`.
- `ui/theme.rs` holds compile-time tokens, and `text.rs` the `FontRole` faces. There is no runtime
  theme switch.
- Search draws no keyboard: it uses the system text input (`textinput.rs`).
- Gates: `make check` (host suite plus lint, machine-wide lock) and `make check-replay` (sim build
  plus `tests/replay_fixtures.py`). Captures come from `make screenshots` on the simulator.

## Guiding Decisions & Constraints

- The Litefin export is the only visual reference. The accent is violet `#AA5CC3`; the mockup's
  blue `#00A4DC` survives only as the second stop of the logo gradient.
- Poppins replaces the current faces, in the weights the export uses: 300 (hero title), 400, 500
  (nav), 600 (buttons, section titles), 700.
- The bar is 112 px, sticky, with a pill group (radius 22, items 60 px tall, radius 16, 24 px
  label, 26 px icon) and three 56 px discs plus a 52 px profile and the clock.
- Five destinations in the pill group: Inicio, Peliculas, Series, Favoritos, Buscar. They already
  exist and already route (`app/chrome.rs`, `Pill`), so this is the bar's shape and nothing else.
  Favoritos is a real destination today, not a library filter.
- The bar is drawn by `Bridge::draw_chrome` in `app/bridge.rs` and the strip is the `TabContainer`
  at `GroupId(0xFFFF_0001)`. The geometry pin lives in
  `ui/widgets_tab_strip_geometry_tests.rs`.
- Hero: 470 px tall, radius 22, 4 px accent border, gradient wash, title 64 px / 300 with .32em
  tracking, meta row 24 px with chips, synopsis 24 px capped at 1180 px, primary button 64 px,
  info disc 64 px, carousel dots at the bottom right in the accent.
- Focus must be the real FocusManager state, never a hover simulation. The mockup's 4 px accent
  outline at 4 px offset with a 1.03 scale is the target for cards and pills; round discs use a
  3 px white outline and a 1.06 scale.
- The couch legibility floor is 24 px for content. Secondary labels may go to 20-22 px only where
  the mockup does.
- Real server data. Tears of Steel, Sintel, Sprite Fright and Cosmos Laundromat are the Blender
  open movies already credited in `docs/screenshots/CREDITS.md`. The series, its episodes, the
  remaining minutes and every bracketed string are placeholders.
- Every existing capability survives even where the mockup does not draw it, moved into the
  profile menu or Settings: item menu, server and account switching, diagnostics, sign out.
- Use and extend the shared theme, text, layout, widget and motion systems. No screen-local
  design system.
- Fixed 1920x1080 canvas, LG safe margins, remote-first focus.

## Requirements

### Functional

- [ ] Five destinations reachable by remote, with the pill group as the shared focus strip.
- [ ] Home, Library, Genre, Detail, Series, Player, Search and Settings match their pages.
- [ ] Genre and Series exist as screens with their own routes and focus paths.
- [ ] Settings becomes a split view with the seven rail entries and a working Apariencia page.
- [ ] Every capability that exists today is still reachable.

### Non-Functional

- [ ] Key, pointer and focus identities stay coherent across the new geometry.
- [ ] Content text stays at or above 24 px and inside the safe margins.
- [ ] Poppins ships with fallback coverage and is verified on the television.
- [ ] Frame budget unchanged: the bar must not add a per-frame solve.

## Scope

### In Scope

- Shared chrome, type roles, palette tokens, Home, Library, Genre, Detail, Series, Player OSD,
  Search and Settings presentation.
- The new routes, focus links and activation paths those screens need.
- Apariencia: the four themes, the accent swatches, text size, card labels and the backdrop
  switch, persisted like the other preferences.
- Regression tests, re-recorded replay fixtures, simulator captures, CI.

### Out of Scope

- A navigation model beyond the five destinations, or a playback engine rewrite.
- The mockup's placeholder data, toasts or sample seasons.
- Merge, release, or any deployment to the television.
- Bug fixes unrelated to presentation (#466 keeps its own PR).

## Definition of Done

- [ ] Every surface has a reviewed 1920x1080 capture next to its mockup page.
- [ ] No screen keeps the previous bar, faces or palette.
- [ ] The five destinations, Genre, Series and Apariencia work with the remote.
- [ ] Host, hostsim, release, replay and capture gates pass on the committed tree.
- [ ] ARM and Simulator CI green before any device work.

## Testing Strategy

- [ ] Unit and geometry tests for the bar, the hero, the cards and each new screen.
- [ ] Navigation tests for the five destinations and the two new screens.
- [ ] Replay fixtures re-recorded once the faces and geometry settle, with the bar pin rewritten.
- [ ] One 1920x1080 capture per surface, produced by the supported capture path, reviewed against
  `reference/pages/`.

## Phases

| Phase | Title | Contribution | Why Separate | Detail | Status |
|-------|-------|--------------|--------------|--------|--------|
| 1 | Type, tokens and the shared bar | Establishes Poppins, the palette tokens and the 112 px bar with five destinations | Every later screen sits under it, and it is the only phase that changes global type metrics | [Phase](phases/phase-1.md) | complete |
| 2 | Home | The framed hero, the four category cards and the shelf geometry | Visually the largest single surface and the reference for card and shelf tokens | [Phase](phases/phase-2.md) | complete |
| 3 | Library, Genre and Search | Tabs, filters, the A to Z index, the six-column grid, the genre screen and the search keyboard | Shares the grid and chip widgets, and adds the first new route | [Phase](phases/phase-3.md) | complete |
| 4 | Detail and Series | The full-screen detail with a floating back disc, and the new series screen | Needs its own focus model because the bar is absent | [Phase](phases/phase-4.md) | complete |
| 5 | Player OSD | The new transport row, the track panel and the secondary actions | Playback presentation with its own state and device validation | [Phase](phases/phase-5.md) | complete |
| 6 | Settings and Apariencia | The split view, the seven rail entries and the appearance preferences | The only phase with new persisted product settings | [Phase](phases/phase-6.md) | complete |

## Changelog

### 2026-12-22

**Phase 4 is complete, and the plan is in follow-up.** The Series screen's capture - the last thing
the phase's acceptance owed - is in `evidence/phase-4-series.png` and
`evidence/phase-4-series-episodes.png`, produced by two new scenes in `tests/screenshots/scenes.json`
rather than by hand, so the figures re-render with the screen. The other two acceptance clauses were
already pinned by tests and were checked rather than assumed: BACK and the back disc both leave the
page, RIGHT from the season column enters the list and LEFT returns to the SELECTED season card, and
OK on a part-watched episode plays it from its stored position.

Taking the capture found #617 and the fix went in with it: the episode row is the reference's shape
now (`1. Regreso`, meta line above the synopsis, no separate kicker), because the old four-line stack
measured 276 px against a 226 px pitch and painted each air date over the next episode's heading. One
deviation from this phase's own description is worth recording: the row carries no `EN CURSO` pill
beside the title. A part-watched episode says so on the still instead, where the plate, the remaining
time and the progress bar already are, and the pill would be a fifth line on a row that has no room
for a fourth.

The Series screen's two-column block landed (#611): the season `TabStrip` became the reference's
320px vertical card column and the episode list moved beside it, which made `build_layout` grow a
side-by-side pair and retired `TAB_EP_GAP`. Phase 4 stays active: what is left on that screen is the
header, not the structure.

### 2026-12-20

The phase table said `pending` for all six phases while five of them had landed, which is the
same defect `todo.md` carried (see issue #602). The `Status` column now states what the tree
shows: phases 1, 2, 3, 5 and 6 are complete, each with its `evidence/` capture, and phase 4 is
in progress because Detail landed but the Series screen did not (`screens/detail/season.rs` is
still a horizontal `TabStrip`, and there is no `screens/series/`). Nothing else in the table
changed: the contribution and rationale columns are the plan's own history.


### 2026-12-06

- Plan created for the Litefin export, superseding `plans/butaca-mockup-fidelity`.
- Reference versioned: the zip, the nine `.dc.html` sources and eight 1920x1080 renders.
