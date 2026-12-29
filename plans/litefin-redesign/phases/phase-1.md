# Phase 1 - Type, tokens and the shared bar

Reference: `../reference/pages/01-home.png` and `../reference/project/TopBar.dc.html`.

## What it delivers

Poppins, the palette the mockup uses, and the 112 px bar with its five destination pills. Every
later phase sits under this one, so it is the only phase that moves global type metrics.

## The bar, measured off the reference

| Item | Today | Litefin |
|---|---|---|
| Height | `TOP_BAR_H` 79 | 112 |
| Side margin | `CHROME_MARGIN_X` 48 | 72 |
| Wordmark | 34 px, Fraunces | 34 px / 600, Poppins |
| Logo mark | 44 px SVG | 44 px SVG, same gradient `#AA5CC3 -> #00A4DC` |
| Pill track | none, `TAB_TRACK_PAD` 0 | `padding 6`, radius 22, `rgba(255,255,255,.06)` fill, 1 px `rgba(255,255,255,.08)` border, `gap 6` |
| Pill | `TAB_PILL_H` 49, 17 px label | 60 tall, radius 16, `padding 0 26`, 24 px / 500 label, 26 px icon, 12 px gap |
| Active pill | focus face | filled in the accent, label in the accent's ink |
| Right group | avatar 46, gear 46, clock | random disc 56, settings disc 56, profile 52, clock 26 px, `gap 16` |
| Material | glass over the page | `rgba(16,16,16,.88)` with `blur 18` and a 1 px bottom hairline |

The reference puts the wordmark in a 260 px flex slot, the pill group centred in the remaining
space and the right group in another 260 px slot, everything separated by 40 px. Because the app
draws absolute boxes, the pill group is centred on 960 and the right group is anchored on the
1848 right edge.

## Type

- Ship Poppins in the five weights the export uses (300, 400, 500, 600, 700) as a new
  `text::FontRole`, with the same fallback chain the current faces use.
- Two sizes the scale does not have: the hero title at 64 and the wordmark at 34. Add them to
  `theme::size` as documented rungs rather than literals. 40, 32, 26, 24 and 22 already exist.
- Keep the 24 px couch floor for content.

## Palette

- The accent stays violet `#AA5CC3` (`theme::ACCENT`). Confirm its ink pair for filled pills.
- New roles the mockup needs: the bar's material, its hairline, the pill track fill, the idle disc
  fill, the hero card border and the carousel dot. Each one is a role in `theme.rs`, never a
  literal at the call site.

## Destinations

- The five pills already exist and already route: `Pill::{Home, Section(Movies), Section(TV),
  Favorites, Search}` in `app/chrome.rs`. Favoritos is a real destination backed by
  `ContentArg::Collection` with `is_favorites()`. This phase changes the bar's shape and type, not
  its alphabet.
- Open question carried from the issue: the mockup note says Series opens the series screen, but a
  pill cannot choose a series. Today it opens the library filtered to TV. Keep that until the owner
  decides.

## Gates for this phase

- Rewrite `the_top_bar_is_the_supplied_mockups_own_geometry` in
  `rust-modules/src/ui/widgets_tab_strip_geometry_tests.rs` with the Litefin numbers, so a later
  tweak cannot walk the bar off the reference again.
- Re-record the replay fixtures whose text metrics move with the new faces. Do it once, at the end
  of the phase, with the reason recorded.
- `make check`, `make check-replay` and a 1920x1080 capture of the bar over Home.

## Acceptance

- The bar's boxes match the table above to 0.01 px in the geometry test.
- Five destinations reachable with the remote, focus visible on every pill and every disc.
- No screen still ships Manrope or Fraunces.
