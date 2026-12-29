---
type: planning
entity: todo
plan: "litefin-redesign"
updated: "2026-12-22"
---

# Todo: litefin-redesign

> Tracking [litefin-redesign](plan.md)

## Active Phase: none - every phase has landed

All six phases have landed, each with its `evidence/` capture. Phase 4 was the last one open: its
Series screen now has the two-column block, the header, the meta row and a reviewed capture of both
the hero and the episode list, so the phase is complete and the plan is in follow-up.

### Phase Context

- **Scope**: [Phase 4](phases/phase-4.md)
- **Latest Handover**: _(none: the `/tmp/opencode/handoff-2026-12-06-litefin.md` file no longer
  exists - `/tmp/opencode` is tmpfs and was cleared on reboot)_
- **Relevant Docs**: `docs/DESIGN.md`, `rust-modules/src/ui/CLAUDE.md`,
  `rust-modules/src/screens/CLAUDE.md`

### Pending

- None

### In Progress

- None

### Completed

- [x] **The Series screen's capture, and the defect it found.** Phase 4's acceptance owed "captures
      of both screens" and the Detail half had been standing alone since the phase opened. Two
      scenes went into `tests/screenshots/scenes.json` (`series` and `series-seasons`, on the demo
      catalog's `sherlock-holmes`, whose second chapter is part-watched) so the figure is produced by
      the same declarative driver as every other one and re-renders with the screen.

      Taking it is what found #617: the episode list stacks its rows on a CONSTANT 226 px pitch taken
      from the still while MEASURING their text, which came out 276 px with a three-line synopsis. A
      row's air date was painted over the next episode's `EPISODIO N` kicker, every date one row down
      read as if it belonged to the episode below it, and the two text hit boxes overlapped by 82 px,
      so a pointer in that band was over two episodes at once. Three of the five demo chapters hit it.

      The fix is the reference's own row rather than a nudge: `1. Regreso` puts the number INSIDE the
      heading, the meta line moves ABOVE the synopsis, and the separate kicker line - the fourth
      stacked line the row could not afford - goes. The summary then takes however many lines are
      left inside the still's 180 px, up to three, so a title that wraps costs the third line of
      synopsis instead of the row below it. Measured with the fixture metric: 174 px of block in both
      shapes, a 206 px hit box on a 226 px pitch, 20 px of air. Pinned by a measurement, not a
      capture, because no replay fixture opens a show detail at all (#612).

      One more thing the capture exposed, in the capture tool rather than the app: `tests/mock_jf.py`
      answered 200 with its 1x1 placeholder for a clearLogo the item does not have, where a real
      Jellyfin 404s and the hero falls back to title text (`poster.rs::logo_key` says so in as many
      words). The scrolled page's compact title was therefore a white box. The mock 404s Logo and Art
      now, and the figure reads `Sherlock Holmes`.

- [x] **Library: the A-Z rail's door.** The rail stays the vertical `MasterDetail` MASTER
      (`MasterSide::Right`), not the reference's horizontal band under the Géneros card - the
      owner's 2026-12-15 call, recorded in `library/layout.rs`. The horizontal band is a recorded
      deviation, not pending work.

      The question this bullet held open - "decide whether the control row declares its own door to
      the rail" - was answered by reading the code: **it already declares one**, and has since
      `adbd25068`, long before the bullet was written. The row's own edge IS a `Stop`, which is the
      half the bullet got right; `Link { from: toolbar, dir: Right, to: master }` is what crosses it.
      Verified by probe and then pinned: RIGHT from the row's last control enters the rail at the
      alphabet's head, and LEFT returns to the exact control it left, not to the row's first one.
      Both halves fail if the link is removed. Pinned rather than noted because the row keeps being
      reshaped - Géneros became a section, and Sugerencias and the paging chevrons went with the
      vertical scroll - and the next reshape could close the door without anyone noticing.

- [x] **Series detail** (`reference/project/Serie.dc.html`). The two-column block, the header and the
      meta row all landed; the entries below carry each piece. Two entries of the reference's
      `2021-2024 · 3 temporadas · TV-14 · 4K · HDR10 · Drama · Misterio` are recorded DEVIATIONS
      rather than pending work, and two claims this plan made about the row were simply false:
      - **`4K` was never missing.** The resolution pill has been drawn in that row all along
        (`draw_identity_line`, off `ui::fmt::resolution`). Checked in the source before writing a
        line of it.
      - **`HDR10` was**, and is the one thing this bullet really owed. Landed.
      - **The genres are not coming back to this row.** They were MOVED out of it into the details
        table under the hero, deliberately, because in the meta row they were pointer-only stops
        that the remote could see and never reach - the comment recording that sits where they used
        to be drawn. Putting them back would retire their focus group to match a static mockup.
      - The reference's 300x450 series poster is NOT pending: both kinds draw the Detail frame's
        440x660, a deviation already recorded with that frame.

- [x] **The meta row names WHICH HDR a picture is** (`4K · HDR10`). The server has named it all
      along in `VideoRangeType`; `Detail::hdr` kept a yes/no of it and `dovi` kept the layering,
      and both threw away the one thing a badge has to say, so a 4K HDR10 file looked exactly
      like a 4K SDR one. `hdr` also had NO reader left: the facts-row tone-mapping warning its
      doc comment described went with the Plex Pass surfaces in `17d339de1`, and the comment
      outlived it. The resolution and the accessibility tags were a hand-rolled badge followed by
      a three-entry loop; they are one `hero::meta_badges` now, which is what makes the row's
      width measurable at all - the widest run is 392 px of a 1224 px column, leaving 121 px.

- [x] **The primary control names the episode a started show would resume** (`T2:E3`). The label
      and the capsule's WIDTH now come from one function, `hero::play_label`, threaded through
      `hero_widths` and its eight call sites, so the capsule cannot be sized for one string and
      drawn with another. Two corrections the plan owed: the capsule did NOT say "nothing for a
      show" - a show mid-episode printed the episode's elapsed minutes, measured - and the
      reference's `Continuar` verb is NOT drawn, because measured with the fixture's own metric
      `Continuar T2:E3` leaves 5.8 px of the row's 1824 and `Continuar T12:E13` overruns it by
      18.2, i.e. any two-digit episode. Jellyfin's own client draws no text there at all, only a
      play icon with a `Continuar` tooltip, and names the episode in a separate `A continuación`
      row as `S2:E3`, leaving the initials untranslated in every language.

- [x] **The Series meta row states a finished run as a range** (`2021-2024`). `Detail` grew an
      `end_year` fed from the DTO's `EndDate`, which was already on the wire and read by nothing
      but a person's death date. `hero_year` prints the range only for a show whose end year is
      strictly later than its start: an ongoing show has no end to state, a one-year run would
      read `2019-2019` which says less than `2019`, and an end before the start is a server
      contradiction rather than a range.

- [x] **The seasons sit BESIDE their episodes** (`detail/season.rs`, `episodes.rs`, `mod.rs`): the
      horizontal `TabStrip` became the reference's 320px vertical column of season cards (eyebrow,
      name over `N capitulos · M vistos`, the active one filled with the accent), and the episode
      list moved to its right at `LIST_X = MARGIN_X + 320 + 48`. The flow is no longer a pure stack:
      `build_layout` gives the Season and Episode sections a shared `top` and advances by the TALLER
      of the two, which retired `TAB_EP_GAP` (its 48px is horizontal now). The season group became a
      `GroupKind::Column` with a geometric RIGHT edge and the episode group stops on its RIGHT, so
      the walk is Up/Down through the seasons and RIGHT/LEFT across the pair; both extents are the
      real drawn rects, so reveal scrolls to the focused card. Deviations recorded at the code site:
      the reference's 36px season title is not drawn (the active card already names the season) and
      the `EN CURSO` pill is not added (the still carries the resume state in its progress bar and
      time-left label). `make check` exit 0 on the committed tree: 4157 + 4198 + 102 tests
      <!-- completed: 2026-12-22 -->

- [x] **The Detail has no bar**: its own back disc at the header's corner (the reference's 64px
      circle, drawn by the page and turned into a real Back group by the dispatcher, so it is both
      walkable and clickable) and **the clock**, which is the APP's: a new `Chrome::Clock` gives a
      page the clock and nothing else, drawn by the bridge's own `localtime_r` at the reference's
      28px near-white (at the bar's 17px `--muted` it vanished into the poster). The dispatcher now
      draws chrome for any argument that asks for one, not only for the bar. The strip's links are
      gone: UP from the hero has nothing to reach and BACK is the way out. `Settings` keeps its bar
      <!-- completed: 2026-12-08 -->
- [x] Capture: `evidence/phase-4-barless-header.png` <!-- completed: 2026-12-08 -->

- [x] **The details table**: the reference's key-plus-chips rows under the hero (`screens/detail/
      table.rs`), a 160px key at the page margin and a field of 24px chips after it, with the rule
      under each row. The genres left the identity line for it. The genre range moved from `0x2000`
      to 1792, because anything at or above `FIRST_ITEM_ELEM` is read as a PROJECTED key and
      resolved to nothing, and with it the chips now PLACE and can be pressed with the pointer. The
      studios row is drawn and not walked: the app has no studio destination, so a stop there would
      be a control that does nothing. New message `browse.detail.studios`, and `theme::CHIP_FILL`
      <!-- completed: 2026-12-07 -->
- [x] **The replay tool now knows how to adopt an input-only divergence** (`tools/butaca-rec`,
      `tests/test_harness.py`): a resolution that moved with a control is adoptable when `diverged`,
      `present_diffs`, `land_diffs`, `result_diffs` and `effect_diffs` are all 0, with the written
      reason stored and `first_frame: null` in the record. 352 harness tests green. It is what makes
      a moved control on a screen whose canon carries no focus adoptable at all <!-- completed: 2026-12-07 -->
- [x] Capture: `evidence/phase-4-details-table.png` <!-- completed: 2026-12-07 -->

- [x] **Phase 4, the Detail frame**: the reference's poster (440x660, gap 64), the copy column solved
      from it (1224 wide), and the reference's ORDER - title, meta, rating row, **the action row,
      then the prose**. The actions used to sit under the cast line at the far right of the column;
      they now hang under the rating line, left-aligned with the title they act on. `HeroChain::foot`
      is the hero's own foot (poster, prose or cast line, whichever is lowest) and the below-hero
      flow anchors there. Deliberate deviations kept: the cast line stays in the hero (it is the only
      place a director is named), the title keeps the 72 rung (the ladder has no 80) and the page
      margin stays 96 <!-- completed: 2026-12-07 -->
- [x] Capture: `evidence/phase-4-detail-frame.png` <!-- completed: 2026-12-07 -->

- [x] **Every card is named, always** (the owner's call on 2026-12-07): `card_row::LABEL_BAND_COLLAPSED`
      is now the whole block, so the band no longer travels, `BAND_OPEN` is 0 and `band_reveal`
      answers 1 at every expansion. Every row of Home, the Library grid, Search and Detail reserves
      its title + caption line whether or not the cursor is on it, which is what the reference
      draws. The travel machinery stays because it is one expression every screen reads
      <!-- completed: 2026-12-07 -->
- [x] Capture: `evidence/phase-2-shelf-captions.png` <!-- completed: 2026-12-07 -->
- [x] `make check` EXIT 0: 4006 lib, 4047 hostsim, 102 storage. `make check-replay` needed
      `tests/replay_fixtures.py --fill` first (drawing every caption measures strings the recordings
      never learned) and then a re-record of all three fixtures: their initial hashes had moved, so
      `tools/butaca-rec rerecord` accepted them without a judgement call. **3 fixtures / 6 replays /
      0 failures, all `verdict=SAME`** <!-- completed: 2026-12-07 -->

- [x] **The six-column grid and the watched disc**: the Library's lattice is now the reference's
      (`cols()` is 6, and the card's width is what the band leaves after the shared 36 gap, so the
      last column's right edge IS the content edge and a poster keeps its 2:3). The `300x450`
      five-column grid was the older lattice, and it left a column's width unused. A watched poster
      wears the reference's accent disc (`widgets::draw_watched_disc`, 40px, dark tick, top-right),
      decided by `poster_mark` so a show three episodes in still wears nothing
      <!-- completed: 2026-12-07 -->
- [x] Capture: `evidence/phase-3-six-column-grid.png` <!-- completed: 2026-12-07 -->

- [x] **The Géneros panel**: the reference's card (fill .05, 1px hairline, radius 20, padding 24/32)
      with a caps label over a wrapped field of stadium chips 56 high - a chip fills with the accent
      while its genre is on, and a focus ring rather than a fill keeps that state readable under the
      cursor. Fed by the list the store publishes; **the genre filter is now a SET** (the browse
      state's `genre_filter`, `QueryEdit::GenreToggle`), and the wire joins it into Jellyfin's
      comma-separated `GenreIds`, so the panel is genuinely combinable. The Filter menu stays the
      one-genre radio (choosing a row replaces the set) and its value line shows the whole set.
      New message `browse.library.genres` (plural) for the tab and the panel's label
      <!-- completed: 2026-12-07 -->
- [x] `make check` EXIT 0: 4006 lib, 4047 hostsim, 102 storage; `make check-replay` 3 fixtures /
      6 replays / 0 failures after `tools/butaca-rec rerecord` of all three (the `LibraryLayout`
      SHAPE gained `genre_band:f32`, so the old artifacts could not be loaded) <!-- completed: 2026-12-07 -->
- [x] Capture: `evidence/phase-3-genres-panel.png` <!-- completed: 2026-12-07 -->

- [x] **The Library's control row** under the band: the reference's `13 de 16` count (`loaded of
      matching`, from the listing itself), the two verb pills `Aleatorio` (one title of this
      listing, seeded by the frame's ms, opening its Detail) and `Solo no vistas` (the listing's
      own filter flipped through `LibraryWork::Commit`, and the pill states itself when ON), in the
      same focus row as the chips. New message `browse.library.random` in the three catalogs <!-- completed: 2026-12-07 -->
- [x] `make check` EXIT 0: 4002 lib, 4043 hostsim, 102 storage; `make check-replay` 3 fixtures /
      6 replays / 0 failures, all `verdict=SAME` <!-- completed: 2026-12-07 -->
- [x] Capture: `evidence/phase-3-control-row.png` <!-- completed: 2026-12-07 -->

- [x] **The Library's tab band**: `screens/library/mod.rs` (`library_capsules`) (58px tabs, `gap` 12, radius 16 via
      `TabPill::selected`, `padding 0 26`), `GRID_HEAD_H` + 78, its own focus row with
      `STRIP.Down → band → chips → grid`, and activation: Películas → `LibraryType::Primary`,
      Colecciones → `LibraryType::Collections` (only where the section offers it), Favoritos →
      `LibraryReq::Tab`, Género → the genre panel. `LibraryReq::Type` is the new request the loop
      turns into the same `LibraryCmd::SetType` the TYPE menu delivers <!-- completed: 2026-12-07 -->
- [x] `make check` EXIT 0: 4002 lib, 4043 hostsim, 102 storage; `make check-replay` 3 fixtures /
      6 replays / 0 failures, all `verdict=SAME` (the Library is not on a fixture's route, so no
      re-record was needed) <!-- completed: 2026-12-07 -->
- [x] Capture: `evidence/phase-3-tab-band.png` <!-- completed: 2026-12-07 -->

- [x] **The frame on the reference's 72px margin, the text on the safe 96** (`consts::MARGIN_ART_X`):
      the hero card (and its 80px copy inset → x 152), the `Mis medios` row and every shelf's cards
      moved; headings, captions and controls keep `MARGIN_X`, and `card_row::place_label` floors a
      label block at the safe line whatever its card's margin is. The split is the OWNER's decision
      (2026-12-07) because `MARGIN_X` is LG's 5% overscan evidence - a page-wide 72 would put text
      24px inside the zone the 90→96 fix was made to leave, and `docs/lg-self-checklist.md` would
      have been declaring a guarantee it no longer kept <!-- completed: 2026-12-07 -->
- [x] `make check` EXIT 0 after the margin: 3998 lib, 4039 hostsim, 102 storage; `make check-replay`
      3 fixtures / 6 replays / 0 failures, all `verdict=SAME` (all three re-recorded) <!-- completed: 2026-12-07 -->
- [x] Capture: `evidence/phase-2-page-margin.png` <!-- completed: 2026-12-07 -->
- [x] **The shelves are the reference's cards**: `RowStyle::HOME_CONTINUE` (400x225, radius 14,
      gap 36) for "Continuar viendo" with its own bar - 8px, ACCENT, NO track, exactly the comp's
      `width: {{pct}}` div - and `RowStyle::HOME_POSTER` (240x360, radius 14, gap 32) for the rest.
      Each row takes its own slot (`slot_fixed`/`shelf_top`), so the short deck leaves no hole, and
      every shelf starts at its band's top. The deck draws `Art::Still` (its own 16:9 picture) <!-- completed: 2026-12-07 -->
- [x] **A bar key carried onto a page without the bar is repaired before the press**
      (`Dispatch::repair_owner_focus`), which is what let fixture 12 be re-recorded at all: it
      refused every attempt with `impossible focus resolution`. Host test:
      `a_strip_key_carried_onto_a_page_without_the_bar_is_repaired`; the repair touches ONLY the
      bar's namespace, so a page's own mid-landing spot key is untouched (three detail/BACK tests
      proved that the first, broader version was wrong) <!-- completed: 2026-12-07 -->
- [x] `make check` EXIT 0: 3998 lib, 4039 hostsim, 102 storage. `make check-replay`: 3 fixtures /
      6 replays / 0 failures, all `verdict=SAME` <!-- completed: 2026-12-07 -->
- [x] Capture: `evidence/phase-2-shelves.png` <!-- completed: 2026-12-07 -->
- [x] Hero as the reference's inset CARD: 1776x470 at (72, 152), radius 22, the art cropped inside a
      4px accent ring, the billboard's wedge clipped to the plate, the dots inside its bottom right,
      `PEEK_Y` moved so the first section starts under the card, and headings drawn at rest <!-- completed: 2026-12-07 -->
- [x] Hero actions: the accent primary pill (64 high) that turns white under focus, and the 64px
      info disc under a 2px white .25 rim; the bare chevron mark retired with the comp <!-- completed: 2026-12-07 -->
- [x] The blurb capped at the reference's 1180 and the card's own ramp expressed against its foot <!-- completed: 2026-12-07 -->
- [x] `make check` EXIT 0 after the card: 3993 lib, 4034 hostsim, 102 storage <!-- completed: 2026-12-07 -->
- [x] `make check` EXIT 0 after "Mis medios": 3996 lib, 4037 hostsim, 102 storage <!-- completed: 2026-12-07 -->
- [x] `make check-replay` 3 fixtures / 6 replays / 0 failures, every mode `verdict=SAME`, through
      the headless wrapper and with the shape bumped by the new row state <!-- completed: 2026-12-07 -->
- [x] `tools/butaca-rec` counts every printed input divergence, not only those naming a
      resolution (the harness test's third case) <!-- completed: 2026-12-07 -->
- [x] **The meta row as the reference draws it**: `CatalogMovie` carries the item's `genres` and
      the selected file's `width`/`height` (from `MediaSources`, `Genres` added to the listing's
      `Fields`), and the hero draws year and runtime as text plus three chips - age rating, quality
      (`ui::fmt::resolution`, the picker's own vocabulary) and the genres joined. Optional on the
      wire and OMITTED when empty, so an older recording still re-encodes canonically <!-- completed: 2026-12-07 -->
- [x] `make check` EXIT 0 after the chips: 3997 lib, 4038 hostsim, 102 storage. `make check-replay`
      3 fixtures / 6 replays / 0 failures, every mode `verdict=SAME` (all three re-recorded: the
      row's new fields move the recording's INITIAL) <!-- completed: 2026-12-07 -->
- [x] "Mis medios": a 40/600 heading and the reference's four-column grid of 16:9 cards (radius 14,
      a two-stop wash keyed on the library KIND, a centred 40/600 label and a 24/500 caption), built
      from the retained directory one card per destination, with its own focus group (`Library(0)`
      in `Located`), the 4px accent focus ring at 4px offset, `HomeReq::Tab` on OK, and links
      hero → row → first shelf. Driven on the simulator: DOWN focused the first card, RIGHT the
      second, OK opened the Series library <!-- completed: 2026-12-07 -->
- [x] `tools/sim-headless.sh`: `xvfb-run` alone was NOT enough - SDL preferred the session's
      Wayland socket and opened a real window that stole focus. The wrapper unsets it and forces
      SDL's X11 driver; every simulator job goes through it, and the log's `video driver: x11` is
      the proof it landed in the virtual display <!-- completed: 2026-12-07 -->
- [x] The row is part of the page's HEAD: it fades with the hero and stops being a focus stop once
      the grid owns the panel, and `PEEK_Y` is now DERIVED from its foot <!-- completed: 2026-12-07 -->

- [x] Version the Litefin reference in `plans/litefin-redesign/reference/` <!-- completed: 2026-12-06 -->
- [x] Render the nine pages at 1920x1080 with sample data <!-- completed: 2026-12-06 -->
- [x] Confirm the scope decisions with the owner (accent, navigation, plan replacement) <!-- completed: 2026-12-06 -->
- [x] Rewrite issue #449 against the new reference <!-- completed: 2026-12-06 -->
- [x] Cut the five Poppins faces plus the prescaled subtitle cut (`tools/cut-poppins.py`) <!-- completed: 2026-12-06 -->
- [x] Point every `FontRole` at Poppins and ship the cuts in `APP_FILES` <!-- completed: 2026-12-06 -->
- [x] Bar geometry to Litefin: 112 / 72 / 60 / track 6 / gap 6 / radius 16 / 24px labels / 26px icons <!-- completed: 2026-12-06 -->
- [x] Centre the pill group and move the profile, gear and clock to the right group <!-- completed: 2026-12-06 -->
- [x] Rewrite the bar's geometry pin and the chip test; 13 strip tests green <!-- completed: 2026-12-06 -->
- [x] Flat bar material: the track never takes glass again, with the reason in `tab_glass_on` <!-- completed: 2026-12-06 -->
- [x] Poppins metrics: `kern` pins rewritten (no pairs), pill face moved to Poppins 500 <!-- completed: 2026-12-06 -->
- [x] Retire the server badge the mockup does not draw, with its `STRIP_BASE + 8` stop <!-- completed: 2026-12-06 -->
- [x] Wordmark on the left, decoded once from `pkg/butaca-name.png` at 40 high <!-- completed: 2026-12-06 -->
- [x] Active tab in the accent; the focus capsule stays white so the two states differ <!-- completed: 2026-12-06 -->
- [x] Every destination carries a mark AND its word; a marked pill is glyph + 12px air + label <!-- completed: 2026-12-06 -->
- [x] The random disc: `dice.svg`, `RANDOM_FRAME` at x 1546, focus, dispatch from every bar-wearing
      screen, and `Bridge::random_title` picking a real card (listing on the Library, catalog
      elsewhere). Driven on the simulator: UP onto the strip, RIGHT to the disc, OK opened a real
      series' detail page <!-- completed: 2026-12-07 -->
- [x] Both bar discs share the reference's `rgba(255,255,255,.08)` ground; the violet plate was a
      colour story the comp does not tell <!-- completed: 2026-12-07 -->
- [x] `make check` EXIT 0: 3993 lib, 4034 hostsim, 102 storage, lint and the C gates <!-- completed: 2026-12-07 -->
- [x] Re-recorded and rebaselined `12-filmography-detail-return` and `6-settings-family`, which
      the redrawn bar moves (state-only divergence, `divergence.json` carries the reason) <!-- completed: 2026-12-07 -->
- [x] `tools/butaca-rec rebaseline --adopt-inputs`: the record a shared-control redesign needs, bound
      to the replay's own `input diverge` lines (one per counted difference), a written `--reason`,
      and still refused for any result or effect divergence <!-- completed: 2026-12-07 -->
- [x] `1-boot-home-chip-grid` re-recorded and rebaselined with that record: the same UP press seats
      on Inicio instead of Peliculas because the pills moved, with everything else unchanged <!-- completed: 2026-12-07 -->
- [x] `make check-replay`: 3 fixtures, 6 replays, 0 failures, every mode `verdict=SAME` <!-- completed: 2026-12-07 -->
- [x] Captures: `evidence/phase-1-bar-progress.png`, `phase-1-bar-wordmark.png`,
      `phase-1-bar-random-disc.png`, `phase-1-bar-final.png` <!-- completed: 2026-12-07 -->

- [x] **Search (Buscar) landed** - the two-column layout below is in as the production
      `screens/search/` (`layout.rs`, `render.rs`, `draft.rs`); capture
      `evidence/phase-3-search-layout.png`. <!-- completed: 2026-12-08 -->
- [x] **Settings (Ajustes) landed** - the four-section rail and the Apariencia section (themes,
      accent, text size) are in `screens/settings/page.rs`; captures
      `evidence/phase-6-settings-picker.png`, `evidence/phase-6-settings-rail.png`,
      `evidence/phase-6-settings-subtitle-picker.png`. <!-- completed: 2026-12-09 -->

### Resolved planning notes (Search and Settings, both landed)

The Buscar and Ajustes notes below were the open design; both have landed and are kept for the
record, not as pending work.

- **Buscar's two-column layout needs an ASYMMETRIC shelf viewport, and the shared one is
  symmetric.** `ui/card_row.rs:321` sizes a row's viewport as `SCR_W - 2 * margin_x`, so a row can
  only be centred; the reference puts the results column between x 656 (600-wide aside + 56) and
  the right margin, which no `margin_x` can express. What the screen needs, in order:
  1. A per-style viewport: `RowStyle::viewport_w: f32` (0 = the symmetric default), read by the two
     places `vw` is computed (`card_row.rs:321` and `:352`). This is the ONLY shared-engine change;
     Home/Library keep 0 and their current behaviour.
  2. `screens/search/layout.rs`: `ASIDE_W = 600`, `MAIN_X = 656`, `MAIN_W = SCR_W - MAIN_X - 72`,
     `FIELD` at (72, `TOP_BAR_H + 32`, 488, 76), `CONTENT_TOP` = the aside's RECENTES top,
     `RESULTS_TOP` = the main column's summary line, `top()`/`reveal()` from `RESULTS_TOP`,
     `recent()` at `FIELD.x`, and `style()` setting `margin_x: MAIN_X` + `viewport_w: MAIN_W`.
  3. `screens/search/render.rs`: the group headings and tiles move from `MARGIN_X` to `MAIN_X`, the
     RECENTES label and chips to `FIELD.x`; the summary line (`{n} resultados para «q» en todas las
     bibliotecas`, 26px secondary) is new and needs one catalog key in es/en/be - `browse.search.count`
     already gives the count, no new plural rule.
  4. NOT an in-app keyboard: **the owner's decision of 2026-12-08 is "system keyboard always"**, so
     the reference's 36-key grid is deliberately not implemented and the aside holds the field and
     the recents only. `Delivery::Keyboard { up }` (the platform IME) stays the only text entry.
  5. Rejected along the way: keeping the shelves full-width and only moving the field into a 600
     column (that loses the two-column structure the reference draws), and faking the left edge with
     `margin_x` (the viewport would still be symmetric).

- **Ajustes (`reference/project/Ajustes.dc.html`) - the owner's decision of 2026-12-08 is the FULL
  screen, themes included.** Facts measured before starting:
  - `locales/en/settings.json` holds 389 keys and **none** about theme/accent/appearance; the accent
    is `theme::ACCENT` / `theme::CHROME_ACCENT`, both compile-time constants (`ui/theme.rs:316` and
    `:391`), so the mock's six accent discs and four theme cards are new FUNCTIONALITY, not layout.
  - The reference is a 460px rail of seven sections (Cuenta, Apariencia, Pantalla de inicio,
    Reproducción, Subtítulos, Servidor, Acerca de) plus a panel; today's page is a two-column table
    of groups on one screen (`screens/settings/page.rs`), with no rail and no sections model.
  - Order that keeps every step shippable: (1) the `Appearance { theme, accent }` setting persisted
    like every other preference, with `theme::accent()` returning today's violet when unset and
    `make check-replay` proving `SAME` - no pixels move; (2) the four backgrounds as theme tokens
    behind the same setting, again with the default identical to today; (3) the rail + sections
    model over the EXISTING settings rows; (4) the theme cards, accent discs and segmented/toggle
    controls drawn from the mock, wired to (1) and (2).
  - Not to be confused with the Library's A-Z rail: this one is a section list, not a `MasterDetail`
    pane, so it needs no `MasterSide::Top`.

- **Ajustes step 3, DECIDED (2026-12-09): the rail is a focus group with the table shifted, not
  a section→panel model.** Evidence behind the call:
  - `screens/settings/page.rs:1041` delegates `groups`/`place`/`neighbour` to the page's `Table`
    (`InnerHost`), and `page.rs:283` takes ALL page geometry from `RouteLayout::settings()`
    (`ui/route_screen.rs:799`: content = `(56, 230, 1808, 770)`). A section→panel model would
    replace that one table with seven screens' worth of state, pickers and anchoring
    (`picker_frame` hangs off `layout().content`).
  - The reference itself tolerates empty sections ("Esta sección no se ha maquetado en el mockup"),
    so a rail whose five un-modelled sections are honest empty states is faithful, while the three
    the app HAS (Servidores, Reproducción, Audio) keep every row reachable.
  - What it costs: `content.x` moves 460 + 72 and `content.w` shrinks to the right margin; a new
    `GroupId` for the seven rail stops in `groups()`/`place()`; OK or RIGHT on a rail stop focuses
    that section's first row in the existing table; the seven section labels need catalog keys (the
    page has only three today: `settings.servers_group`, `settings.playback_section`,
    `settings.audio_title`).
  - The rail's labels go at `MARGIN_X` (not the reference's 72) for the same 5% overscan reason the
    Buscar field did - `ui::consts`' safe-area audit is what catches it.

- **Ajustes step 3, AS BUILT (2026-12-09): four sections, not the reference's seven.** Supersedes the
  "five un-modelled sections are honest empty states" line above, which was the wrong call once the
  page's real content was read closely:
  - The rail lists the sections this page HAS, in the reference's own look (460px panel, 72px
    plates, 8px apart): **Cuenta** (the server account: current, add, disconnect), **Reproducción**
    (the transport knobs), **Pantalla de inicio** (show recently added, whose own detail line says
    it leads the Home screen) and **Subtítulos** (three subtitle rows). **Home comes AFTER Playback
    here, and that is not the reference's order**: moving that switch out of the playback block is
    what carved its section, and the flat row index is part of the recorded anchor's state hash.
    Re-ordering it needs a re-recording, the same one step 4 needs for its new rows (see Blocked).
    `Apariencia` arrives with step 4, where the theme cards and accent discs it names exist;
    `Servidor` is `Cuenta` in this app (the account IS the server), and `Acerca de` lives in the
    account menu. A stop a viewer can press and get nothing from would be worse than a shorter rail.
  - **The rail carries no state**: the stop it lights is derived from the table's own selection
    (`RootPage::row_groups`), and a stop's job is to move the cursor to that section's first row
    (OK and RIGHT), while LEFT out of a row comes back to its section and LEFT on the rail still
    leaves the page. `State::write` is untouched, which is what keeps the recorded settings anchor's
    state hashes valid.
  - **The rows went to ONE column.** Two columns in a 1268px pane elide the server line and the
    Home-screen line in English (`387px in a 380px column`, `511px in a 469px column`), and a
    settings row that ends in an ellipsis on the television is the one thing the fit tests exist to
    forbid. The reference's `main` is one column of groups anyway.
  - `RouteLayout::settings()` now gives `content = (556, 230, 1268, 770)`: the rail's 460 plus
    `MARGIN_X`, with the same margin on the right. Rail plates start at `MARGIN_ART_X` (72) and their
    LABELS at `MARGIN_X` (96), so every read run keeps the 5% overscan clearance while the panel
    still reaches the frame's own edge.
  - Four catalog keys (`settings.rail.*`) in es/en/be, which are at once the rail's labels and the
    table's section headers: one string, two places, so they cannot drift.
  - Tests: the rail's group and plates, the arrows' walk and their ends, OK/RIGHT seating the
    section's first row, and LEFT returning to the section (all in `settings/page.rs`'s module).
  - **The first cut filed rows into buckets by the enum's VARIANT ORDER while drawing sections in
    `Group::ALL`'s order**, so the playback section was drawn with the Home row on top and the
    recorded anchor diverged on 527 frames while every unit test stayed green (they only counted
    rows). `index()` now answers from `ALL`, which is the one list the rail, the sections and the
    flat walk all read. `make check-replay` is what caught it, and it is the reason the anchor is
    re-graded on every PR that touches this page.

### The recipe to re-record a Settings anchor (step 4 and the rail's order)

`tests/record_fixture.py` is the working driver: it reads the committed fixture for its world and
its flow, boots the simulator in the recorder's controlled mode against `tests/mock_jf.py`, drives
the recorded presses through the remote FIFO and leaves a recording that passes
`tools/butaca-rec check`. `python3 tests/record_fixture.py --fixture 6-settings-family` for this
one. What it never does is decide: after reading the divergence, the replacement is
`tools/butaca-rec rebaseline <dir> 6-settings-family --log <events.log> --reason <token>` (an anchor
needs the record and the written reason), or `rerecord` when the state SHAPE moved. Both preserve
the anchor flag. So step 4's new rows and the rail's reference order are a re-record, not a
blocker: the flow is unchanged, only what it draws.

### Blocked

- **The genre row of the details table is reachable with the remote, and NOT the way it reads**
  (2026-12-13, #445). The row is a focus group: UP from the first shelf lands on it and LEFT/RIGHT
  walk the chips, which is what makes them reachable with a D-pad at all. It is deliberately NOT in
  the DOWN walk (`groups` marks it `AxisMask::HORIZONTAL`), so DOWN off the action row still goes
  straight to the shelves, as the reference's page and its recording have it.
  What is still missing is the natural order - DOWN through the table, one extra move on the way to
  the shelves - because that shifts every press of `12-filmography-detail-return`, and re-recording
  it is refused: measured 2026-12-07 and again 2026-12-13, the shifted flow's single OK lands on a
  control the controlled recorder will not run (`ContentReq::Play` then, the Library's genre filter
  now). The tool HAS an input-only adoption path (see Completed), so the missing piece is a
  recording of the new flow, not a permission: a BACK-only walk, or a controlled `ContentReq::Play`
  so a flow may legitimately end on a film. When that lands, drop the `HORIZONTAL` mask, delete the
  UP step in `DetailScreen::neighbour` and let the arrows walk the page in the order it is drawn.

## Changelog

### 2026-12-22

The Series two-column block landed (#611), so it moved from Pending to Completed and the Pending
entry was rewritten to only what is still open there. Then the year range landed too, and with it a
correction this file owed: it claimed the end year was one "the wire does not carry". That was wrong.
`EndDate` has been in the DTO all along (`jellyfin/dto.rs`, commented there as "a series' end"), read
by nothing but a person's death date. Then the primary control learned to name the episode, with
the verb deliberately left out after measuring that it does not fit a two-digit episode. What is
then the meta row learned to name which HDR the picture is, which closes that screen: of the
reference's meta row, `4K` turned out to have been drawn all along and the genres are a recorded
deviation, living in the details table where they have a focus group.

### 2026-12-20

- Reconciled the plan against `main` after the 43 commits that followed `b18522391`. Phases 1-3, 5
  and 6 have all landed with evidence; only the Series screen of Phase 4 remains open. Active Phase
  moved from 2 to 4.
- Search and Settings recorded as landed: Search as the production `screens/search/`
  (`evidence/phase-3-search-layout.png`), Settings rail + Apariencia
  (`evidence/phase-6-settings-*.png`). The mislabelled evidence was renumbered to the plan's phases:
  Search is Phase 3 (not 6), Settings is Phase 6 (not 7).
- Removed the Player item from Pending (the top, transport and progress rows all landed; the "STILL
  OWED" back disc/clock/year arrived with `2a4640e86`).
- Dropped the stale `/tmp/opencode/handoff-2026-12-06-litefin.md` pointer (tmpfs, gone).

### 2026-12-07

- Phase 4 opened: the Detail frame (poster 440x660, actions above the prose, `HeroChain::foot`) and
  the details table with its genre row reachable. `make check` 4008/4049/102 green; the replay gate
  is red on one fixture, see Blocked.

- Phase 1 closed except `1-boot-home-chip-grid`, blocked on the replay tool's missing input
  adoption path.
- Phase 2 opened on the hero card.

### 2026-12-06

- Plan and reference created.
- Phase 1: Poppins, bar geometry, flat material, wordmark, accent selection, mark+word pills, the
  random disc and both discs' ground are in and gated.
