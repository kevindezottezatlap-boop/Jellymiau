# Phase 2 - Home

Reference: `../reference/pages/01-home.png` and `../reference/project/Main.dc.html`.

## What it delivers

The Inicio page as the mockup draws it.

- Hero: 470 px box, radius 22, 4 px accent border, gradient wash left to right, title 64 px / 300
  uppercase with .32em tracking, meta row at 24 px with three chips, synopsis 24 px capped at
  1180 px, primary button 64 px with a play triangle and the label, a 64 px info disc, and the
  carousel dots at the bottom right (10 px tall, active dot 28 px wide, in the accent).
- "Mis medios": section title 40 px / 600 and a four-column grid of 16:9 gradient cards, radius 14,
  with a centred 40 px / 600 label and a 24 px caption under each.
- "Continuar viendo": 400x225 cards, radius 14, an 8 px accent progress bar on the card's bottom
  edge, title 24 / 600 and the remaining time at 22 px `rgba(255,255,255,.7)`.
- "Añadido recientemente en Películas": 240x360 posters, radius 14, title 24 / 600 and year 22 px.
- Page: `padding 40 72 80`, 56 px between sections, three-column content width 1776 px.

## Open points

- The mockup's hero rotates every 7 s. The current hero has its own shelf and fade contract; decide
  whether rotation is in scope or the existing single hero stays with the same geometry.
- The category cards are real library destinations, not decoration.

## Acceptance

- A 1920x1080 capture next to `01-home.png`, with the shelves at the mockup's geometry.
- Focus on a card shows the 4 px accent outline at 4 px offset and the 1.03 scale.
- No placeholder series, minutes or bracketed text anywhere.

## Design analysis (2026-12-07)

Read against `screens/home/mod.rs` before touching it. The reference's Home is four stacked blocks
in one scrolling page: the hero CARD, "Mis medios", "Continuar viendo", "Añadido recientemente".

### The hero card is the hard part, and it is one rect

Today the billboard is FULL-BLEED: `Backdrop` paints the wash, the art and the atmospheric ramp
over `Rect::FULL`, and the dive (`sp`) slides the art up out of the panel. The reference insets all
of that into one rounded card:

- `HERO_CARD = Rect::new(MARGIN_X, TOP_BAR_H + 40, SCR_W - 2*MARGIN_X, 470)` - 1776x470 at y 152.
- The card is drawn as an accent PLATE (`p.rrect(card, 22, 22, ACCENT)`) and the art inside it,
  inset 4 so the plate reads as the reference's 4px ring (`p.tex(inner, inner.cover(...), 18, …)`).
- `Rect::cover` on a 16:9 texture into 1776x462 wants 999px of height, so EVERY art draw inside the
  card must run under `p.clipped(inner)`; the rounded corners come from the painter's `rad`, and the
  wash and the ramp have to be carried by `AmbientWash::draw_ground(p, inner, …)` - it is already
  rect-parameterised, `Rect::FULL` is simply the rect it is given today.
- `base_scrim_ramp` is expressed in SCREEN y (`HERO_BASE_SCRIM_Y0`, `KNEE_Y = 0.65*SCR_H`). Inside
  the card those stops have to be re-derived from the card's own foot, and the legibility table
  plus `route`'s narrative read the same curve, so that re-derivation is the one place this phase
  can quietly break the reading rules.
- The dive: with a card there is nothing to slide out of the panel. The card fades and the shelves
  rise (`sp` already multiplies the art's alpha by `1 - sp`), so `art_rect`'s `-snap*(SCR_H-120)`
  term is what goes away.
- `hero_row_y`/`hero_text_metrics` are shared by the draw, hit-testing, the focus group and the
  pointer stops, so the block is INSET by moving `TEXT_TOP` and capping the blurb - not by nudging
  each row. The reference's content inset is 80 from the card's left and 64 from its foot, and its
  block is ~330 tall, which is what makes `TEXT_TOP = card.y + 56` plus a 3-line cap fit.

### Where this phase deviates from the drawing, and why

- **The title stays the server's CLEARLOGO, not the reference's 64px tracked text.** The comp draws
  text because it has no artwork; a real library has logos, and at 64px with `.32em` tracking a
  long title ("Elephants Dream") runs past the card. The logo band already has a text fallback for
  items without one, so nothing is lost when the server has no logo.
- **The rings and dots:** the reference's 4px accent ring, its 64px accent `Reproducir` pill and the
  carousel dots inside the card's bottom right are all drawn; the bare chevron mark beside the info
  disc retires with the comp.

### Tests that will have to move with it

`screens/home/tests.rs` (destination round trips, row stepping, pointer column per snap phase),
`landing_hero`'s legibility table, and `route`'s narrative geometry. Every one of them is
host-testable, so the change lands with them updated in the same commit - not after.
