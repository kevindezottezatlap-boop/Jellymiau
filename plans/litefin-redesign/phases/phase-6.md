# Phase 6 - Settings and Apariencia

Reference: `../reference/pages/08-settings.png` and `../reference/project/Ajustes.dc.html`.

## What it delivers

- Split view: a 460 px left rail with "Ajustes" at 40 px and seven entries (Cuenta, Apariencia,
  Pantalla de inicio, Reproduccion, Subtitulos, Servidor, Acerca de) at 32 px, the active one filled
  in the accent edge to edge, and a rounded content column on the right.
- **Apariencia**, the page the mockup details: a 2x2 grid of theme cards with a miniature window
  preview (Jellyfin oscuro, Negro puro, Tintado, Ambiente), a row of six accent swatches with the
  selected one ringed and its name printed, and rows for text size, card labels and blurred
  backdrop, each with its control on the right.

## The scope problem, stated plainly

This phase is the only one that adds product behaviour rather than presentation: four themes, a
configurable accent, a global text size, card labels and a backdrop switch. Themes change every
token in `ui/theme.rs` and every contrast decision behind them, and the accent is referenced by
`ACCENT` today as a single role. Text size moves every measurement in the app and invalidates every
replay fixture.

Recommendation, to confirm before this phase starts:

1. Ship **Negro puro**, **acento** and **tamaño de texto** first. They are the three that change
   what a viewer notices and they fit the existing token model (a theme is a palette, an accent is
   one role, a size is a scale multiplier).
2. Leave **Tintado** and **Ambiente** for a follow-up. "Ambiente" derives the ground from the
   focused item's artwork, which is the backdrop solve the app already has; "Tintado" needs a
   second palette that the reference does not specify beyond one miniature.
3. Card labels and blurred backdrop are small, real toggles, and can ship with the first group.

## Acceptance

- Capture of the split view and of the Apariencia page.
- Every rail entry and every control is reachable with the remote.
- The theme, accent and text size persist across a relaunch in the same shape as the existing
  preferences, with a soft default that leaves current installs unchanged.
