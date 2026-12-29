# Phase 4 - Detail and Series

Reference: `../reference/pages/04-detail.png`, `05-series.png`.

## What it delivers

- **Film detail**, full screen, no bar: a floating back disc at the top left, the clock at the top
  right, a 2:3 poster at 464x696, the title at 72 px, the meta row, the rating row with the star and
  the technical chips (resolution, codec, audio, subtitles), an action row of discs (rewind, mark
  watched, favourite, playlist, track, more), the synopsis at 26 px, and a Generos / Estudios /
  Etiquetas block with values.
- **Series detail**, a new screen: the same header shape with the series poster, the year range and
  the season count in the meta row, then a fixed 320 px column of season cards (name, episode count,
  watched count, the active one filled in the accent) and a vertical list of episodes at 320x180
  thumbnails with the title, an EN CURSO pill, duration, year and synopsis.

## Notes

- The mockup removes the bar from these two screens. That changes how BACK and the clock work and
  what the focus model composes: a screen without the strip must still be walkable.
- The series screen is new: it needs its own route, its own data request and its own focus links.

## Acceptance

- Captures of both screens.
- BACK and the back disc both leave the screen, and the focus never gets trapped between the season
  column and the episode list.
- The episode list resumes the in-progress episode on OK.
