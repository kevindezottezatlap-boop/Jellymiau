# Phase 5 - Player OSD

Reference: `../reference/pages/06-player.png`.

## What it delivers

- Top left: back arrow and `Title (year)` at 40 px. Top right: the clock.
- Bottom row: a 112 px accent pause disc, then the 10 s rewind, restart, previous and next discs,
  the "Termina a las HH:MM" text at 26 px and the chapter name at 26 px in a dimmer tone, then the
  favourite, subtitles, audio and settings discs at the right.
- Progress: elapsed time at the left, remaining at the right, both 26 px, with a thin track and a
  round knob in the accent.
- The track panel: a floating card over the video with three tabs (Subtitulos, Audio, Calidad), rows
  of 56 px, the active row tinted, a check on the current value, and the panel's own focus face.

## Notes

- The existing HUD already has the transport, the track panels, chapters, skip intro and up next.
  This phase is geometry and material, not new playback behavior.
- The panel must keep the current contract that a track change does not restart the stream (#469).

## Acceptance

- Capture of the OSD over a real frame, and of each of the three panel tabs.
- Every disc is reachable and activatable with the remote, and focus is visible without hover.
