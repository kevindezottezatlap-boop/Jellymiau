#!/usr/bin/env python3
"""Cut the Poppins faces the Litefin redesign draws with into `pkg/`.

Poppins ships as one 160 KB file per weight, five of which the mockup uses: 300 for the hero
title, 400 for the interface, 500 for the bar's pills, 600 for buttons and section titles, 700 for
emboldened runs. The app's other faces are subsets, so these are too, cut to the Latin ranges the
product actually speaks.

The clock keeps the face's own proportional figures: Poppins carries no `tnum` feature, and the
reference does not ask for one, so the time breathes by a couple of pixels as the minutes change
exactly as it does on the mockup's page.

Usage:
    tools/cut-poppins.py --src DIR --out pkg
    tools/cut-poppins.py --src DIR --out pkg --prescale Poppins-Medium.ttf:Poppins-500-sub:0.9666667
"""
import argparse
import os
import sys

from fontTools import subset
from fontTools.ttLib import TTFont

RANGES = (
    "U+0020-007E,U+00A0-00FF,U+0100-017F,U+2000-206F,U+20A0-20BF,"
    "U+2122,U+2190-2193,U+2212,U+25CF"
)

WEIGHTS = {
    "Poppins-Light.ttf": "appfont-poppins-300.ttf",
    "Poppins-Regular.ttf": "appfont-poppins-400.ttf",
    "Poppins-Medium.ttf": "appfont-poppins-500.ttf",
    "Poppins-SemiBold.ttf": "appfont-poppins-600.ttf",
    "Poppins-Bold.ttf": "appfont-poppins-700.ttf",
}


def prescale(font: TTFont, ratio: float) -> None:
    """Shrink outlines and advances by `ratio`.

    SDL_ttf takes an INTEGER point size and the firmware exposes no DPI setter, so a CSS size of
    14.5 px is unreachable by asking for it. A face whose outlines and advances are 29/30 of
    normal renders that size when it is drawn at 15, which is how the shipped Manrope subtitle cut
    reaches 14.5 and 13.5.
    """
    from fontTools.pens.transformPen import TransformPen
    from fontTools.pens.ttGlyphPen import TTGlyphPen

    glyf = font["glyf"]
    glyph_set = font.getGlyphSet()
    hmtx = font["hmtx"]
    for name in font.getGlyphOrder():
        advance, lsb = hmtx[name]
        hmtx[name] = (int(round(advance * ratio)), int(round(lsb * ratio)))
    for name in font.getGlyphOrder():
        pen = TTGlyphPen(glyph_set)
        glyph_set[name].draw(TransformPen(pen, (ratio, 0, 0, ratio, 0, 0)))
        glyf[name] = pen.glyph()


def cut(src: str, dst: str, ratio: float | None = None) -> None:
    font = TTFont(src)
    if ratio is not None:
        prescale(font, ratio)
    options = subset.Options()
    options.layout_features = ["kern", "tnum"]
    options.name_IDs = ["*"]
    options.notdef_outline = True
    options.recalc_bounds = True
    options.drop_tables = []
    subsetter = subset.Subsetter(options=options)
    subsetter.populate(unicodes=subset.parse_unicodes(RANGES))
    subsetter.subset(font)
    font.save(dst)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", required=True, help="directory holding the upstream Poppins ttf files")
    ap.add_argument("--out", required=True, help="destination directory, normally pkg")
    ap.add_argument(
        "--prescale",
        action="append",
        default=[],
        metavar="SRC:DEST:RATIO",
        help="also cut SRC with outlines and advances scaled by RATIO into DEST.ttf",
    )
    args = ap.parse_args()

    for name, out in WEIGHTS.items():
        src = os.path.join(args.src, name)
        if not os.path.exists(src):
            print(f"missing {src}", file=sys.stderr)
            return 1
        dst = os.path.join(args.out, out)
        cut(src, dst)
        print(f"{out}: {os.path.getsize(dst)} bytes")

    for spec in args.prescale:
        name, dest, ratio = spec.split(":", 2)
        src = os.path.join(args.src, name)
        dst = os.path.join(args.out, dest + ".ttf")
        cut(src, dst, ratio=float(ratio))
        print(f"{dest}.ttf: {os.path.getsize(dst)} bytes (prescaled {ratio})")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
