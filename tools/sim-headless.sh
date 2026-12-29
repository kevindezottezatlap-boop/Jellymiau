#!/usr/bin/env bash
# sim-headless.sh — run a simulator job with NO window on the desktop.
#
# **Why this exists.** `xvfb-run` alone does NOT keep the window off the screen: SDL2 prefers
# Wayland over X11, so a simulator launched under a bare `xvfb-run` from a Wayland session still
# connects to the REAL compositor and opens a real window — which steals focus from whoever is
# working at the machine (owner, 2026-12-07: "me sigues cortando con las ventanas emergentes").
# The log line that tells the two apart is the first `video driver:` line: `x11` means the
# virtual display, `wayland` means it escaped.
#
# So: unset the session's Wayland socket, force SDL's X11 driver (and a silent audio driver) and
# only then start the virtual X server. Every caller — `tests/replay_fixtures.py`,
# `tests/record_fixture.py`, `tools/screenshots.py`, a hand-driven `butaca-sim` — is wrapped:
#
#   tools/sim-headless.sh python3 tests/replay_fixtures.py --sim rust-modules/target-sim/release/butaca-sim
#   tools/sim-headless.sh rust-modules/target-sim/release/butaca-sim 127.0.0.1 32400
#
# A capture taken this way is the same render as a windowed one (the drawable is the window's own
# framebuffer); what it cannot show is frame rate or anything about the television — see the
# `ui-sim` skill for what a simulator may and may not prove.
set -euo pipefail
exec env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET \
    SDL_VIDEODRIVER=x11 SDL_AUDIODRIVER=dummy \
    xvfb-run -a -s '-screen 0 1920x1080x24' "$@"
