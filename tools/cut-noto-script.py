#!/usr/bin/env python3
"""Ship the four subtitle script faces (Arabic, Hebrew, Thai, Devanagari) as `pkg/appfont-*.ttf`.

    python3 tools/cut-noto-script.py arabic path/to/NotoSansArabic-Regular.ttf
    python3 tools/cut-noto-script.py hebrew path/to/NotoSansHebrew-Regular.ttf
    python3 tools/cut-noto-script.py thai path/to/NotoSansThai-Regular.ttf
    python3 tools/cut-noto-script.py devanagari path/to/NotoSansDevanagari-Regular.ttf

This is the script-font sibling of `tools/cut-noto-cjk.py`: that face is the LAST-RESORT
fallback for CJK, these four are the same slot for scripts outside Latin and CJK. A subtitle
drawn from a script none of the shipped faces carries comes out as a row of missing-glyph boxes
(issue #584), and none of the test tiers could see it because the bundled libass worker is the
only renderer that touches them. `rust-modules/src/fontcov.rs`'s host gate stops that returning;
this script is what makes the gate satisfiable.

**The input is PINNED, by tag, path AND sha256** (asserted before anything is read). "The current
release" is not a reproducible dependency: a silent re-cut moves glyph designs without moving a
line of code.

The differences from `cut-noto-cjk.py` are the point, and a reader will otherwise assume each is
an omission:

  1. **No instancing.** These four ships are STATIC faces already cut at Regular (wght 400) by
     upstream. There is no variable axis to pin and no weight choice to make, so the face travels
     byte-for-byte as upstream publishes it.

  2. **No table is dropped, and that is load-bearing.** `cut-noto-cjk.py` drops `GSUB`/`GPOS`/
     `GDEF` because SDL2_ttf 2.0.x (the interface rasterizer) reads none of them and CJK needs no
     shaping. These faces feed the bundled **libass** worker, which links HarfBuzz statically and
     shapes through those exact tables: Arabic letters join (init/medi/fina/isol), Devanagari forms
     conjuncts and reorders matras, Thai positions tone marks. Dropping them would render
     fluent-looking WRONG text instead of boxes - strictly worse. So the shaping tables stay, and
     the script asserts their presence on the way out.

  3. **No subsetting.** Shaping tables are a web of coverage-class and lookup offsets; trimming a
     codepoint without re-linking them is how a "subset" turns into a font that shapes nothing.
     The full script set ships; these are small faces (see the weights the script prints).

  4. **No Reserved-Font-Name rename.** Every Noto font declares **"Noto"** as its Reserved Font
     Name (name ID 7). OFL §3 forbids a *Modified Version* from using it - but these faces are
     redistributed UNMODIFIED, so no rename is required and the family names "Noto Sans Arabic"
     etc. are retained. That matters: `butaca_ass_add_font` registers each face under the name
     its own name table announces, so an authored ASS that asks for "Noto Sans Arabic" by family
     finds it.

Name IDs 0, 7, 13 and 14 (copyright, trademark, licence, licence URL) are asserted present on the
way out, exactly as `cut-noto-cjk.py` does: OFL 1.1 §2 requires the notice to travel with the Font
Software, and `pkg/OFL.txt` alone does not discharge it.
"""
import hashlib
import shutil
import sys
from pathlib import Path

from fontTools.ttLib import TTFont

# --- the pins. Change a script's four together or not at all. ------------------------------------
# `asset` is the path INSIDE the release zip; the script asserts the basename, sha256 and byte
# count of the file the caller hands it, so a moved release fails before anything is read.
SCRIPTS = {
    "arabic": {
        "upstream": "https://github.com/notofonts/arabic",
        "release_tag": "NotoSansArabic-v2.013",
        "asset": "NotoSansArabic/hinted/ttf/NotoSansArabic-Regular.ttf",
        "sha256": "bdff3e5659d67e67def05b33f749683b9376ae819d65d3dd62ac4640b3aaef48",
        "bytes": 234892,
        "out": "appfont-arabic.ttf",
        "coverage_floor": (
            ("Arabic", 0x0600, 0x06FF, 256),
            ("Arabic Supplement", 0x0750, 0x077F, 48),
            ("Arabic Extended-A", 0x08A0, 0x08FF, 96),
        ),
    },
    "hebrew": {
        "upstream": "https://github.com/notofonts/hebrew",
        "release_tag": "NotoSansHebrew-v3.001",
        "asset": "NotoSansHebrew/hinted/ttf/NotoSansHebrew-Regular.ttf",
        "sha256": "cdefaf8efd47045f6820928eba84db5bed7557539328952b5f828315485e02ee",
        "bytes": 26860,
        "out": "appfont-hebrew.ttf",
        "coverage_floor": (
            ("Hebrew", 0x0590, 0x05FF, 88),
        ),
    },
    "thai": {
        "upstream": "https://github.com/notofonts/thai",
        "release_tag": "NotoSansThai-v2.002",
        "asset": "NotoSansThai/hinted/ttf/NotoSansThai-Regular.ttf",
        "sha256": "61cf814eec46b294d6ea4401ac295d0cecd5207bd2331dcc5a15e7301d30ee44",
        "bytes": 37780,
        "out": "appfont-thai.ttf",
        "coverage_floor": (
            ("Thai", 0x0E00, 0x0E7F, 87),
        ),
    },
    "devanagari": {
        "upstream": "https://github.com/notofonts/devanagari",
        "release_tag": "NotoSansDevanagari-v2.007",
        "asset": "NotoSansDevanagari/hinted/ttf/NotoSansDevanagari-Regular.ttf",
        "sha256": "4e3c66638958c3e2ab5d37f47a8deb89fffeb7be9985c665a519bbc7ba762313",
        "bytes": 243520,
        "out": "appfont-devanagari.ttf",
        "coverage_floor": (
            ("Devanagari", 0x0900, 0x097F, 128),
            ("Devanagari Extended", 0xA8E0, 0xA8FF, 32),
        ),
    },
}

# Tables a script face MUST carry for HarfBuzz shaping to work. Unlike the CJK face, these are
# the whole point of shipping the face at all - see the docstring.
SHAPING_TABLES = ("GSUB", "GPOS", "GDEF")
LICENCE_NAME_IDS = {0: "copyright", 7: "trademark", 13: "licence", 14: "licence URL"}


def covered(font: TTFont) -> set:
    cps = set()
    for table in font["cmap"].tables:
        cps |= set(table.cmap.keys())
    return cps


def check_input(cfg, path: Path) -> None:
    if path.name != Path(cfg["asset"]).name:
        raise SystemExit(
            f"expected {Path(cfg['asset']).name} (from {cfg['upstream']} @ {cfg['release_tag']}, "
            f"path {cfg['asset']}), got {path.name}")
    blob = path.read_bytes()
    if len(blob) != cfg["bytes"]:
        raise SystemExit(f"{path.name}: {len(blob)} bytes, expected {cfg['bytes']}")
    got = hashlib.sha256(blob).hexdigest()
    if got != cfg["sha256"]:
        raise SystemExit(
            f"{path.name}: sha256 {got}\n  expected {cfg['sha256']}\n"
            f"  This is a PINNED input. If you meant to move to a new release, update release_tag,\n"
            f"  asset, sha256 and bytes together, and re-read the coverage gate in\n"
            f"  rust-modules/src/fontcov.rs - a re-cut moves glyph designs.")


def main() -> None:
    if len(sys.argv) != 3 or sys.argv[1] not in SCRIPTS:
        raise SystemExit(__doc__.strip().splitlines()[2].strip())
    cfg = SCRIPTS[sys.argv[1]]
    src = Path(sys.argv[2])
    check_input(cfg, src)
    out = Path(__file__).resolve().parent.parent / "pkg" / cfg["out"]

    # The input is asserted byte-for-byte; open it read-only to check the SEMANTICS the pin cannot
    # state: coverage floors, the shaping tables, and the OFL notice chain.
    font = TTFont(src, recalcTimestamp=False)
    cps = covered(font)
    for label, lo, hi, floor in cfg["coverage_floor"]:
        n = sum(1 for cp in range(lo, hi + 1) if cp in cps)
        if n < floor:
            raise SystemExit(f"{label}: {n} codepoints, expected at least {floor}")
    missing_tables = [tag for tag in SHAPING_TABLES if tag not in font]
    if missing_tables:
        raise SystemExit(f"shaping tables missing: {', '.join(missing_tables)} - "
                         f"a script face without them renders wrong text, not boxes")
    have = {r.nameID for r in font["name"].names}
    missing_ids = [why for nid, why in LICENCE_NAME_IDS.items() if nid not in have]
    if missing_ids:
        raise SystemExit(f"name table lost the OFL notice chain: {', '.join(missing_ids)}")

    # Unmodified redistribution: copy the pinned bytes verbatim. A fontTools re-save would
    # reorder tables and re-stamp timestamps, turning "the same face upstream published" into a
    # Modified Version - which OFL §3 would then force to drop the "Noto" Reserved Font Name.
    out.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(src, out)
    print(f"{out}  {out.stat().st_size:,} bytes  {len(cps):,} codepoints")
    print(f"  sha256   {hashlib.sha256(out.read_bytes()).hexdigest()}")
    print(f"  family   {font['name'].getDebugName(1)!r} / {font['name'].getDebugName(2)!r}")
    print(f"  from     {cfg['upstream']} @ {cfg['release_tag']}  {cfg['asset']}")
    print(f"  kept     {', '.join(SHAPING_TABLES)}")


if __name__ == "__main__":
    main()
