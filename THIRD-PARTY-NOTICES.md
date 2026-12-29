# Third-party notices

This file accompanies the **Butaca** application package (`com.butaca`), an unofficial
native Jellyfin client for LG webOS 4.x televisions. Butaca itself is Copyright (c) 2026 Gleb
Linnik and is distributed under GPL-3.0-or-later (see `LICENSE`; the brand reservation and the
non-affiliation statements are in `TRADEMARKS.md`, alongside it in both the repository and this
package).

The file is organised by **relationship**. Both the applicable license and the actual
relationship affect obligations; dynamic linking is not a blanket exemption:

1. **Redistributed in this package** — third-party code or assets that are physically inside the
   files you received (compiled into the `butaca` binary, embedded in it, or shipped beside
   it). These carry real attribution obligations, discharged here and in `licenses/`.
2. **Dynamically linked, not redistributed** — libraries that already exist on your television
   and are loaded at run time by SONAME. No copy of them is contained in this package.
3. **Not determined** — components we could not establish a licence for, listed as unknown
   rather than guessed.

Full licence texts are **not** repeated inline. They are in the `licenses/` directory of this
package; the exact required contents of that directory are listed in section 5.

---

## 1. LGPL-2.1 components and your right to modify and replace them

Two different situations, and the difference matters for what we owe you.

### 1.1 FFmpeg — **redistributed inside this package**

Butaca **ships its own build of FFmpeg**. Earlier releases linked against the television's copy;
they no longer do, because the TV's version moves with the firmware (libavformat 55, 57, 58, 59 and
60 across webOS 2 to 11) and the components compiled into it cannot be determined from outside.

| Shipped file | Upstream | Licence |
|---|---|---|
| `libavutil-butaca.so.61`, `libavcodec-butaca.so.63`, `libavformat-butaca.so.63` | FFmpeg **9.0**, unmodified | LGPL-2.1-or-later |

**These libraries are covered by the GNU Lesser General Public License, version 2.1 or later.** A
complete copy of that licence is supplied with this package at `licenses/LGPL-2.1.txt`.

**Complete corresponding source.** The exact upstream tarball these were built from —
`ffmpeg-9.0.tar.xz`, sha256 `7f607a00dd0d28a729d5a4811205812eef01cf6ef6155025febb6f36a9062d52`,
from <https://ffmpeg.org/releases/> — is attached to every Butaca release alongside the `.ipk`.
The sources are **unmodified**: no patches are applied. The complete configure invocation that
produced them, including every enabled component, is `ci/build-ffmpeg.sh` in the Butaca
repository, which is also attached to each release.

**Configuration.** Built with `--disable-everything` plus an explicit component list, **without**
`--enable-gpl`, `--enable-version3` or `--enable-nonfree`, so no GPL-licensed or non-free FFmpeg
component is present. Only demuxers, parsers, bitstream filters and *subtitle* decoders are
enabled — video and audio are decoded by the television's hardware, not by FFmpeg. The one
external library enabled is **zlib**, the television's own `libz.so.1` (not redistributed — see
section 3), which the Matroska demuxer needs to inflate compressed subtitle tracks.

**You may modify and replace them.** They are ordinary shared libraries, loaded at run time by
`dlopen` from the application's own directory; no FFmpeg code is linked into the `butaca`
executable. Build your own from the source above and put it in the app directory under the same
file name, and Butaca will load yours instead, with no change to the application. The `-butaca`
suffix in the file names exists so these cannot be confused with — or accidentally replace — the
television's own FFmpeg; it denotes nothing about their content, which is stock upstream.

One disclosure, so the claim is not overstated: the application reads FFmpeg struct fields at
byte offsets fixed for the ABI of the versions above, and refuses to demux at all if the library
it loads reports different majors. A replacement built from the same upstream release works; one
built from a different release will be declined rather than misread.

### 1.2 Native ASS rendering — redistributed inside this package

`libass-butaca.so.0` contains the Butaca facade and this pinned, statically linked stack.
The Linux simulator uses the same sources in `libass-butaca-host.so.0`.

| Component | Version | Licence |
|---|---|---|
| libass | 0.17.5 | ISC (`licenses/libass-ISC.txt`) |
| FreeType | 2.14.3 | Elected FreeType License; contributed MIT and Zlib code (`licenses/FreeType.txt`, `licenses/Zlib.txt`) |
| FriBidi | 1.0.17 | LGPL-2.1-or-later (`licenses/LGPL-2.1.txt`) |
| HarfBuzz | 14.5.0 | Old MIT (`licenses/HarfBuzz-Old-MIT.txt`) |

Portions of this software are copyright © 2026 The FreeType Project
(https://freetype.org). All rights reserved. Its built-in gzip reader contains
zlib 1.3.1, Copyright (C) 1995-2024 Jean-loup Gailly and Mark Adler. FriBidi is
Copyright (C) 1999, 2000, 2017-2019 Dov Grobgeld; 2001, 2002, 2004, 2005 Behdad Esfahbod;
2004 Sharif FarsiWeb, Inc.; and other contributors;
the complete per-file notices accompany its source. libass and HarfBuzz copyright
notices are retained in their licence files above.

The exact upstream archives, checksums and licences are recorded in
`ci/libass-dependencies.json`. Each versioned Butaca source release contains all
four archives, the facade (`src/ass.c`, `include/ass.h`), and its complete build
recipe (`ci/build-libass.sh`, `ci/build-libass.py`). Upstream sources are unmodified.
The library is built without system font providers or external font-library
dependencies. FreeType's optional external compression/image libraries are disabled;
HarfBuzz uses FreeType and its built-in Unicode data, without ICU or platform shapers.

You may modify and rebuild the complete library, including FriBidi, using the
matching source release, then replace `libass-butaca.so.0` in the app directory. The
application loads that file by absolute path and checks the Butaca facade ABI.
This distribution supplies source for the entire combined library, including the
GPL-3.0-or-later facade, so recipients can rebuild and relink it. No library in this
stack is taken from, or installed into, the television's firmware.

### 1.3 Libraries provided by your television

Butaca also links dynamically against the following libraries (glibc/GLib are
**LGPL-2.1-or-later**; libcurl is **curl** licensed), which are
part of your television's own system software and are **not** distributed by us:

| Library | Version on this webOS 4.5 build | SONAME(s) the app requests |
|---|---|---|
| GLib | 2.48.2 | `libglib-2.0.so.0` |
| GNU C Library (glibc) | 2.24 | `libc.so.6`, `libm.so.6`, `libpthread.so.0`, `librt.so.1`, `libdl.so.2`, `ld-linux.so.3` |
| libcurl | 7.x | `libcurl.so.4` or `libcurl.so.5` (whichever the firmware provides) |

libcurl uses the curl license, not LGPL; its distinct grant is listed in section 3.
For these libraries, Butaca uses the ordinary shared-library mechanism (LGPL-2.1 §6(b)): no code from
them is copied into the executable, and the dynamic loader resolves them at run time against the
television's own `/usr/lib`. To use your own build, install an interface-compatible library under
the same SONAME. The GPL-3.0-or-later terms under which Butaca is distributed permit modification of the
application for your own use and reverse engineering for debugging such modifications.

One further disclosure: small fragments of glibc's own startup and compatibility code **are**
statically linked into `butaca` by the toolchain (`crt1.o` and objects from `libc_nonshared.a`
— this is why the binary defines `_start`, `__libc_csu_init`, `__libc_csu_fini`, `fstat64`,
`lstat64`, `fstatat64`). They are covered by the same LGPL-2.1 notice and licence copy above.
Whether those particular files additionally carry glibc's linking exception was **not verified**
for the NDK build used here.

---

## 2. Redistributed in this package

### 2.1 Vendored C source, compiled into `butaca`

**nanosvg** and **nanosvgrast** — Copyright (c) 2013-14 Mikko Mononen <memon@inside.org>
Licence: **Zlib** (`licenses/Zlib.txt`). The vendored headers are byte-identical to upstream
(github.com/memononen/nanosvg); they are not altered.
The upstream headers credit, and we reproduce, the following derivations:

- The SVG parser is based on **Anti-Grain Geometry 2.4** SVG example — Copyright (C) 2002-2004
  Maxim Shemanarev (McSeem).
- Arc calculation code is from **canvg** (https://code.google.com/p/canvg/).
- Bounding-box calculation is based on the method described at blog.hackers-cafe.net.
- The polygon rasterizer is heavily based on the **stb_truetype** rasterizer by Sean Barrett
  (http://nothings.org/).

### 2.2 Icon artwork embedded in `butaca`

The following SVG icons are compiled into the binary. All are visually modified from upstream
(stroke width and/or colour); modifications are stated where the licence requires it.

**Google Material Design Icons** — the `person` icon (`assets/icons/user.svg`)
Copyright Google LLC. Licence: **Apache License 2.0** (`licenses/Apache-2.0.txt`).
*Modified*: the transparent bounding-box path was removed and an explicit white fill added.
The upstream repository contains no `NOTICE` file, so no NOTICE content is propagated.

**Feather Icons** — the `delete` icon (`assets/icons/backspace.svg`)
Copyright (c) 2013-2023 Cole Bemis. Licence: **MIT** (`licenses/MIT.txt`).
*Modified*: stroke width 2 → 2.2, stroke colour set to white.
The three chevron icons (`chevron.svg`, `chevron-down.svg`, `chevron-up.svg`) use the same vertex
coordinates as Feather's `chevron-right` / `chevron-down` / `chevron-up`, re-expressed as paths
at stroke width 3. Whether that constitutes derivation or independent authorship of trivial
geometry was **not established**; they are credited here out of caution under the same notice.

**Heroicons** - the `check` icon (`assets/icons/check.svg`)
Copyright (c) Tailwind Labs, Inc. Licence: **MIT** (`licenses/MIT.txt`).
The path data `M5 13l4 4L19 7` on a 24×24 grid is identical to Heroicons v1
`optimized/outline/check.svg` (confirmed against upstream). *Modified*: stroke width 2 → 3,
stroke colour set to white.

**Heroicons** - the `heart` and `heart-fill` icons (`assets/icons/heart.svg`, `assets/icons/heart-fill.svg`)

Both are Heroicons v1 "heart" (MIT). The outline is drawn from the SOLID path so the two states
share one silhouette: the favourite control changes its fill, never its shape (issue #414).

**Heroicons** - the `home` icon (`assets/icons/home.svg`)
Copyright (c) Tailwind Labs, Inc. Licence: **MIT** (`licenses/MIT.txt`).
The house is Heroicons v1 `optimized/outline/home.svg`, re-expressed as one path so the
rasterizer's even-odd rule cannot knock the doorway out of the wall. *Modified*: stroke width
2 → 2.4, stroke colour set to white.

**Lucide** - the `settings`, `arrow-up-down`, `list`, `layout-grid` and `square` icons
(`assets/icons/settings.svg`, `assets/icons/arrow-up-down.svg`, `assets/icons/list.svg`,
`assets/icons/layout-grid.svg`, `assets/icons/square.svg`)
Copyright (c) 2026 Lucide Icons and Contributors. Licence: **ISC** (`licenses/lucide.txt`).
The path data comes from Lucide's icons of the same names. *Modified*: stroke colour set to
white, and each mark's subpaths folded into one path element.

The remaining icons in the application are original work by the Butaca author. See section 4
for a trademark note that applies to some of them.

### 2.3 Fonts

**Manrope** — `appfont-manrope-400.ttf`, `appfont-manrope-600.ttf`, `appfont-manrope-700.ttf`, `appfont-manrope-800.ttf`, `appfont-clock-700.ttf`
Copyright 2018 The Manrope Project Authors (https://github.com/sharanda/manrope), per the font's
own name table.
Licence: **SIL Open Font License 1.1** — the full text ships in this package as `OFL.txt`.
Provenance: downloaded from the Google Fonts repository `google/fonts`, path
`ofl/manrope/Manrope[wght].ttf` at commit `b31870aff700ab7a1d74fa0c6887d95beb9e0037`.
*Modified*: static instances at weight 400 / 600 / 700 / 800, instantiated with fontTools 4.68.0. `appfont-manrope-800.ttf` is the avatar's initial — the design mockup's `#avatar { font-weight: 800 }`. `appfont-clock-700.ttf` is weight 700 with the font's own `tnum` (tabular figures) single substitutions applied to the cmap, which is what the mockup's `font-variant-numeric: tabular-nums` asks a browser for.
The reference cuts (`600`, `clock`) and the wordmark's also carry the face's GPOS pairs flattened into a legacy `kern` table, because SDL_ttf has no way to ask for GPOS and the app applies them itself at layout time.
`appfont-manrope-600.ttf` is the cut the top navigation is set in: the supplied design mockup
specifies `font: 600 17px Manrope` for `#mainnav button` and its clock, and the 400/700 pair the
app already shipped is a weight away from it in either direction.
Checksums: `appfont-manrope-400.ttf`
`d37c889f1aabea0eb8adf78c4ce1682466890cdfda762bf94af8391d10e306bb`; `appfont-manrope-600.ttf`
`d566a435052b77f0c8f29830d4ec663bc92483973706dd295330734e48e0daa7`; `appfont-manrope-700.ttf`
`9b5d326141885b08315c77f7251c1d6638f3a0b39fcd380245d9d2e99773055f`; `appfont-clock-700.ttf`
`3c1636a0c37f4f858dc5fa2d0a5abe7fb9c91a58ea8caaaed12f9454bd06138a`; `appfont-manrope-800.ttf`
`c1053365079f3fa68811983eae164dabb698dc46b980b7b09f438df001cd6a3f`.
The Manrope copyright statement declares **no Reserved Font Name**, so OFL §3 imposes no rename.

**Fraunces** — `appfont-fraunces-600.ttf`, `appfont-fraunces-700.ttf`, `appfont-brand-700.ttf`
Copyright 2020 The Fraunces Project Authors (https://github.com/undercasetype/Fraunces), per the
font's own name table.
Licence: **SIL Open Font License 1.1** — the full text ships in this package as `OFL.txt`.
Provenance: downloaded from the Google Fonts repository `google/fonts`, path
`ofl/fraunces/Fraunces[SOFT,WONK,opsz,wght].ttf` at commit
`ac502d8eff76ef4d9477cdcc8ef7d0c84fde5372`.
*Modified*: static instances at weight 600 / 700, optical size 72, SOFT 0, WONK 0, instantiated
with fontTools 4.68.0. `appfont-brand-700.ttf` is the wordmark's cut: weight 700 instanced at
optical size **30**, which is the optical size a browser selects for the mockup's
`#logo { font-size: 30px }` out of the font's `opsz 9..144` axis. The 72pt instance the app
shipped is about 10% narrower at 30px, so the wordmark came out 94px wide against the design's 104.
Checksums: `appfont-fraunces-600.ttf`
`924063c7375c2d328aca04b6000f7004f924dbc36e64e9cf7dd0ec3433515b7b`; `appfont-fraunces-700.ttf`
`0d63f1f9df608dc8146a37fc4720937852b3c6f93ab0cca9038bc911ec53194d`; `appfont-brand-700.ttf`
`1b43219365f2888274eb8532b43afb1d2f76ef27882dfc311605ce77dd831360`.
The Fraunces copyright statement declares **no Reserved Font Name**, so OFL §3 imposes no rename.

**Inter** — `appfont.ttf`, `appfont-bold.ttf`
Copyright 2016 The Inter Project Authors (https://github.com/rsms/inter), per the fonts' own
name table; the licence file shipped with this package states "Copyright 2020". Version
4.001 (git-66647c0bb).
Licence: **SIL Open Font License 1.1** — the full text ships in this package as `OFL.txt`.
*Modified*: these are static instances cut from the Inter variable font at weight 400 / 700 and
optical size 18, with tabular figures frozen and a legacy `kern` table synthesised. Inter's
copyright statement declares **no Reserved Font Name**, so OFL §3 imposes no rename and the
family name "Inter" is retained. The fonts also carry the upstream trademark statement
"Inter UI and Inter is a trademark of rsms."

**Noto Sans CJK KR** — `appfont-cjk.ttf`
Copyright © 2014-2021 Adobe (https://www.adobe.com/), per the font's own name table. Version
2.004, from `github.com/notofonts/noto-cjk` release `Sans2.004`, asset
`Sans/Variable/TTF/NotoSansCJKkr-VF.ttf`.
Licence: **SIL Open Font License 1.1** — the same text that ships in this package as `OFL.txt`.
The licence body distributed with Noto CJK and the one distributed with Inter are identical; only
their copyright headers differ, and both copyright statements are reproduced here and inside each
font's own name table (IDs 0, 7, 13 and 14).
*Modified*: this is a static instance cut from the variable font at weight 400, with the `GSUB`,
`GPOS`, `GDEF`, `BASE`, `DSIG`, `vhea` and `vmtx` tables removed — all of them unreadable by
SDL2_ttf 2.0.x, which performs no shaping and no vertical layout. **No codepoint was removed**:
all 44810 ship. The recipe is `tools/cut-noto-cjk.py`, which pins the input by sha256.
The Reserved Font Name declared by this font's copyright statement is **"Source"** (Noto Sans CJK
derives from Adobe's Source Han Sans), which this package does not use, so OFL §3 imposes no
rename and the family name "Noto Sans CJK KR" is retained. The font also carries the upstream
trademark statement "Source is a trademark of Adobe in the United States and/or other countries."

*Why it ships:* it is the second link of the application's font fallback chain. Inter covers no
Hangul, Kana or Han, so without this face every Korean, Japanese and Chinese title in the library
renders as empty boxes. See `rust-modules/src/text.rs` for the chain and
`rust-modules/src/fontcov.rs` for the coverage each face is required to have.

**Noto Sans Arabic** - `appfont-arabic.ttf`
Copyright 2022 The Noto Project Authors (https://github.com/notofonts/arabic), per the font's own
name table. Version 2.013, from `github.com/notofonts/arabic` release `NotoSansArabic-v2.013`,
asset `NotoSansArabic/hinted/ttf/NotoSansArabic-Regular.ttf`.
Licence: **SIL Open Font License 1.1** - the same text that ships in this package as `OFL.txt`.
*Unmodified*: the hinted Regular static face ships byte-for-byte as upstream publishes it. Unlike
`appfont-cjk.ttf`, no table is removed and no codepoint is subset, because the bundled libass
subtitle worker shapes through the face's own `GSUB`/`GPOS`/`GDEF` tables - that is how Arabic
letters join. The recipe is `tools/cut-noto-script.py`, which pins the input by sha256.
Checksum: `appfont-arabic.ttf`
`bdff3e5659d67e67def05b33f749683b9376ae819d65d3dd62ac4640b3aaef48`.

**Noto Sans Hebrew** - `appfont-hebrew.ttf`
Copyright 2024 The Noto Project Authors (https://github.com/notofonts/hebrew), per the font's own
name table. Version 3.001, from `github.com/notofonts/hebrew` release `NotoSansHebrew-v3.001`,
asset `NotoSansHebrew/hinted/ttf/NotoSansHebrew-Regular.ttf`.
Licence: **SIL Open Font License 1.1**. *Unmodified*, for the same shaping-table reason as the
Arabic face above. The recipe is `tools/cut-noto-script.py`.
Checksum: `appfont-hebrew.ttf`
`cdefaf8efd47045f6820928eba84db5bed7557539328952b5f828315485e02ee`.

**Noto Sans Thai** - `appfont-thai.ttf`
Copyright 2022 The Noto Project Authors (https://github.com/notofonts/thai), per the font's own
name table. Version 2.002, from `github.com/notofonts/thai` release `NotoSansThai-v2.002`, asset
`NotoSansThai/hinted/ttf/NotoSansThai-Regular.ttf`.
Licence: **SIL Open Font License 1.1**. *Unmodified*, for the same shaping-table reason. The
recipe is `tools/cut-noto-script.py`.
Checksum: `appfont-thai.ttf`
`61cf814eec46b294d6ea4401ac295d0cecd5207bd2331dcc5a15e7301d30ee44`.

**Noto Sans Devanagari** - `appfont-devanagari.ttf`
Copyright 2022 The Noto Project Authors (https://github.com/notofonts/devanagari), per the font's
own name table. Version 2.007, from `github.com/notofonts/devanagari` release
`NotoSansDevanagari-v2.007`, asset `NotoSansDevanagari/hinted/ttf/NotoSansDevanagari-Regular.ttf`.
Licence: **SIL Open Font License 1.1**. *Unmodified*, for the same shaping-table reason. The
recipe is `tools/cut-noto-script.py`.
Checksum: `appfont-devanagari.ttf`
`4e3c66638958c3e2ab5d37f47a8deb89fffeb7be9985c665a519bbc7ba762313`.

Every one of these four declares **"Noto"** as its Reserved Font Name (name ID 7). Because each
face is redistributed UNMODIFIED, OFL §3 imposes no rename and the family names "Noto Sans
Arabic", "Noto Sans Hebrew", "Noto Sans Thai" and "Noto Sans Devanagari" are retained.

*Why they ship:* the bundled libass subtitle worker has no system font provider by construction,
so a subtitle outside Latin and CJK drew as a row of missing-glyph boxes (issue #584). Each face
is the last-resort fallback (`path_default`) for its script, chosen per track in
`rust-modules/src/player/ass.rs`; `rust-modules/src/fontcov.rs` asserts the coverage each one is
required to have, and `rust-modules/src/player/ass/tests.rs` grades the Arabic joining in pixels.

### 2.4 Rust code statically linked into `butaca`

The application core is Rust. The Rust standard library is compiled from source
(`-Z build-std`) and linked in, together with the crates below. All of this code is
redistributed in the binary. Where a package offers a choice of licences, our election is
stated; election does not alter your rights under the other arms.

**Elected MIT** (`licenses/MIT.txt`), with the copyright holders required by that licence:

| Package | Version(s) | Declared licence | Copyright |
|---|---|---|---|
| The Rust standard library (`core`, `alloc`, `std`, `panic_unwind`, `unwind`, and the `rustc-std-workspace-*` shims) | rustc 1.98.0-nightly (c397dae80 2026-07-02) | MIT OR Apache-2.0 | The Rust Project Developers |
| — its in-tree backtrace support (`library/backtrace`) | 0.3.76 | MIT OR Apache-2.0 | 2014 Alex Crichton |
| — its in-tree mpmc channels (`library/std/src/sync/mpmc`) | in-tree | MIT OR Apache-2.0 | 2019 The Crossbeam Project Developers |
| addr2line | 0.25.1 | Apache-2.0 OR MIT | The `addr2line` authors |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | Jonas Schievink, oyvindln |
| anyhow | 1.0.105 | MIT OR Apache-2.0 | David Tolnay |
| bitstream-io | 4.10.0 | MIT/Apache-2.0 | Copyright (c) 2017 Brian Langenberger |
| bitflags | 2.13.0 | MIT OR Apache-2.0 | 2014 The Rust Project Developers |
| bytemuck | 1.25.0 | Zlib OR Apache-2.0 OR MIT | 2019 Daniel "Lokathor" Gee |
| byteorder-lite | 0.1.0 | Unlicense OR MIT | 2015 Andrew Gallant |
| cfg-if | 1.0.4 | MIT OR Apache-2.0 | 2014 Alex Crichton |
| crc | 3.4.0 | MIT OR Apache-2.0 | Copyright (c) 2017 crc-rs Developers |
| crc-catalog | 2.5.0 | MIT OR Apache-2.0 | Copyright (c) 2019 Akhil Velagapudi |
| crc32fast | 1.5.0 | MIT OR Apache-2.0 | 2018 Sam Rijs, Alex Crichton and contributors |
| either | 1.18.0 | MIT OR Apache-2.0 | Copyright (c) 2015 (the upstream notice names no holder) |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | The image-rs Developers |
| flate2 | 1.1.9 | MIT OR Apache-2.0 | 2014-2026 Alex Crichton |
| gimli | 0.32.3 | MIT OR Apache-2.0 | The `gimli` authors |
| hashbrown | 0.17.1 | MIT OR Apache-2.0 | Amanieu d'Antras |
| image | 0.25.10 | MIT OR Apache-2.0 | The image-rs Developers |
| itoa | 1.0.18 | MIT OR Apache-2.0 | David Tolnay |
| libc | 0.2.186 and 0.2.185 | MIT OR Apache-2.0 | The Rust Project Developers |
| memchr | 2.8.2 and 2.7.6 | Unlicense OR MIT | 2015 Andrew Gallant |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 | 2013-2014 RAD Game Tools and Valve Software; 2010-2014 Rich Geldreich and Tenacious Software LLC; (c) 2017 Frommi; (c) 2017-2024 oyvindln |
| no_std_io2 | 0.9.4 | Apache-2.0 OR MIT | Copyright (c) 2020-2021 Brendan Molloy |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | 2014 The Rust Project Developers |
| object | 0.37.3 | Apache-2.0 OR MIT | The `object` authors |
| png | 0.18.1 | MIT OR Apache-2.0 | 2015 nwin |
| rustc-demangle | 0.1.27 | MIT/Apache-2.0 | Alex Crichton |
| serde | 1.0.228 | MIT OR Apache-2.0 | Erick Tryzelaar, David Tolnay |
| serde_core | 1.0.228 | MIT OR Apache-2.0 | Erick Tryzelaar, David Tolnay |
| serde_json | 1.0.157 | MIT OR Apache-2.0 | Erick Tryzelaar, David Tolnay |
| smallvec | 1.16.2 | MIT OR Apache-2.0 | Copyright (c) 2018 The Servo Project Developers |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 | Copyright (c) 2017 Robert Grosse |
| tinyvec | 1.13.3 | Zlib OR Apache-2.0 OR MIT | Copyright (c) 2019 Daniel "Lokathor" Gee |
| zune-core | 0.5.1 | MIT OR Apache-2.0 OR Zlib | The zune-image developers |
| zune-jpeg | 0.5.15 | MIT OR Apache-2.0 OR Zlib | The zune-image developers |

**MIT only — no alternative arm** (`licenses/MIT.txt`):

| Package | Version | Copyright |
| bitvec | 1.1.1 | Copyright (c) 2018 myrrlyn (Alexander Payne) |
| bitvec_helpers | 4.0.2 | Copyright (c) 2026 quietvoid |
|---|---|---|
| core_maths | 0.1.1 | Copyright (c) 2024 Robert Bastian |
| dolby_vision | 3.4.0 | Copyright (c) 2026 quietvoid (Dolby Vision Profile 7 to 8.1 conversion, `ff.rs`) |
| funty | 2.0.0 | Copyright (c) 2020 myrrlyn (Alexander Payne) |
| libm | 0.2.16 | Copyright (c) 2018 Jorge Aparicio and the third-party copyright notices preserved verbatim in `licenses/libm.txt` |
| qrcodegen | 1.8.0 | Copyright (c) Project Nayuki. The complete upstream MIT notice is preserved in `licenses/qrcodegen.txt` |
| radium | 0.7.0 | Copyright (c) 2019 kneecaw (Nika Layzell) |
| simd-adler32 | 0.3.9 | (c) 2021 Marvin Countryman |
| tap | 1.0.1 | Copyright (c) 2017 Elliot Linder |
| wyz | 0.5.1 | Copyright (c) 2018 myrrlyn (Alexander Payne) |
| zmij | 1.0.21 | David Tolnay (a Rust port of Victor Zverovich's C++ `zmij`) |
| rust-lang/libm — compiled *inside* `compiler_builtins` and exposed as intrinsics on this target | as vendored in rustc 1.98.0-nightly | (c) 2018 Jorge Aparicio; musl libc (c) 2005-2020 Rich Felker, et al.; CORE-MATH; and the fdlibm-derived notice: (c) 1993, 2004 Sun Microsystems; (c) 2003-2011 David Schultz; (c) 2003-2009 Steven G. Kargl; (c) 2003-2009 Bruce D. Evans; (c) 2008 Stephen L. Moshier; (c) 2017-2018 Arm Limited |

**Apache-2.0** (`licenses/Apache-2.0.txt`) — elected for `moxcms` and `pxfm`; the sole declared licence of `calendrical_calculations`:

| Package | Version | Declared licence | Copyright |
|---|---|---|---|
| calendrical_calculations | 0.2.4 | Apache-2.0 | Copyright 2023 The Unicode Consortium |
| moxcms | 0.8.1 | BSD-3-Clause OR Apache-2.0 | (c) Radzivon Bartoshyk |
| pxfm | 0.1.29 | BSD-3-Clause OR Apache-2.0 | (c) Radzivon Bartoshyk |

**ICU4X code and compiled locale data — Unicode-3.0** (`licenses/ICU4X.txt`).
These packages provide locale parsing, plural selection, regional number/date formatting and
supporting data structures. Their upstream licence files are byte-identical and are reproduced
verbatim in `licenses/ICU4X.txt`, including both notices:

> Copyright © 2020-2024 Unicode, Inc.
>
> Portions of ICU4X may have been adapted from ICU4C and/or ICU4J.
> ICU 1.8.1 to ICU 57.1 © 1995-2016 International Business Machines Corporation and others.

| Package | Version |
|---|---|
| fixed_decimal | 0.7.2 |
| icu_calendar | 2.1.1 |
| icu_calendar_data | 2.1.1 |
| icu_collections | 2.1.1 |
| icu_datetime | 2.1.1 |
| icu_datetime_data | 2.1.2 |
| icu_decimal | 2.1.1 |
| icu_decimal_data | 2.1.1 |
| icu_locale | 2.1.1 |
| icu_locale_core | 2.3.0 |
| icu_locale_data | 2.1.2 |
| icu_pattern | 0.4.2 |
| icu_plurals | 2.1.1 |
| icu_plurals_data | 2.1.1 |
| icu_provider | 2.3.1 |
| icu_time | 2.1.1 |
| icu_time_data | 2.1.1 |
| ixdtf | 0.6.6 |
| litemap | 0.8.3 |
| potential_utf | 0.1.6 |
| tinystr | 0.8.4 |
| writeable | 0.6.4 |
| yoke | 0.8.3 |
| zerofrom | 0.1.8 |
| zerotrie | 0.2.5 |
| zerovec | 0.11.8 |

`calendrical_calculations` implements algorithms from *Calendrical Calculations* by Reingold &
Dershowitz, Cambridge University Press, 4th edition (2018), released as Lisp code under
Apache-2.0. Its package licence carries the Unicode Consortium copyright reproduced above;
its source retains the upstream algorithm attribution. It ships no separate `NOTICE` file.
`core_maths` also identifies Rust standard-library method signatures, implementations and
documentation as its source; the Rust notices above apply to that material.

The registry `libm` package is an ICU4X dependency in addition to the compiler's vendored math
implementation. `licenses/libm.txt` preserves its complete upstream licence and musl/CORE-MATH
attributions. `qrcodegen` supplies the QR code linking viewers to the translation contribution
guide; its source-header licence notice is preserved verbatim in `licenses/qrcodegen.txt`.

The versions above come from the locked ARM runtime dependency graph (`cargo tree
--no-default-features --target arm-unknown-linux-gnueabi --edges normal,no-proc-macro`), excluding
dev dependencies, build dependencies and host proc-macro implementations.

**Conjunctive licence — no election possible:**

**compiler_builtins 0.1.160**, declared `MIT AND Apache-2.0 WITH LLVM-exception AND (MIT OR
Apache-2.0)`. Both `licenses/MIT.txt` and `licenses/Apache-2.0.txt` together with
`licenses/LLVM-exception.txt` apply. It contains code derived from **LLVM's compiler-rt**
(https://llvm.org/): work derived from compiler-rt prior to 2019-01-19 is used under the MIT
licence with the copyright "Copyright (c) 2009-2016 by the contributors listed in CREDITS.TXT"
(https://github.com/llvm/llvm-project/blob/main/compiler-rt/CREDITS.TXT); work derived after
that date is used under Apache-2.0 with the LLVM exception. The LLVM exception waives Apache-2.0
§4(a), (b) and (d) for portions embedded into object form by compilation; it waives nothing in
MIT, so the MIT notice above is required and is given.

**Unicode Character Database tables in Rust `core`**
(`library/core/src/unicode`, statically linked; reached by character classification and case
mapping): Copyright © 1991-2024 Unicode, Inc. Licence: **UNICODE LICENSE V3**
(`licenses/Unicode-3.0.txt`). That licence permits this notice to appear in associated
documentation, which is what this file is.

**Independent JPEG Group acknowledgement.** The `image` crate contains a Rust translation of
`jfdctint.c` from the Independent JPEG Group's libjpeg version 9a
(`src/codecs/jpeg/transform.rs`), reached through the JPEG encoder used by the application's
capture module, which is compiled into every configuration of the binary. As required by IJG
condition (2) for distribution of executable code:

> This software is based in part on the work of the Independent JPEG Group.

IJG code is copyright (C) 1991-2014, Thomas G. Lane, Guido Vollbeding.

**Not in the binary, listed to prevent a false conclusion.** `serde_derive`, `proc-macro2`,
`quote`, `syn`, `unicode-ident`, `autocfg`, `synstructure`, `yoke-derive`,
`zerofrom-derive` and `zerovec-derive` are host build-time machinery and contribute no
code to the shipped binary. `foldhash` appears in the Rust source tree but is **not** compiled
here (the standard library takes `hashbrown` with default features disabled, which does not
enable it) — verified absent from the binary. `rustc-literal-escaper`, `proc_macro`,
`panic_abort` are build-std source components; final object inclusion is recorded in the linker evidence. `std_detect` supplies CPU capability detection in the Rust runtime and is covered by the Rust notices above.

### 2.5 Compiler runtime fragments statically linked into `butaca`

- **GCC runtime startup objects** (`crtbegin.o`, `crtend.o`) from the webOS NDK's GCC 12.2.0.
  Licence: GPL-3.0-or-later **WITH GCC-exception-3.1**. The GCC Runtime Library Exception
  permits distributing eligible compilation output under the application terms; the exception
  text is supplied as `licenses/GCC-exception-3.1.txt`. Like the glibc startup objects, these are
  part of the NDK's compiler and C runtime (webosbrew native-toolchain) and are System Libraries
  under GPL section 1.
- **Butaca auxv compatibility seam** (`src/compat/getauxval.c`), GPL-3.0-or-later. It supplies a bounded immutable process snapshot for the Rust runtime. Project-local linker guards exclude the old NDK `libglibc_polyfills.a` from every newly built ELF.

### 2.6 Native crash capture

The crash record comes from code carried in this repository, not from a bundled SDK:
`src/crashtrace.c` installs the handler for the fatal signals, writes the record to the
television's runtime directory and re-raises the signal so the process still dies with its original
status, while `src/crashfmt.h` holds the formatting and the maps-line decision that
`ci/crashfmt-test.c` grades on its own. Licence: **GPL-3.0-or-later**, the same as the rest of
Butaca. No third-party crash library is linked into `butaca`, and the package ships no crash
daemon: both left with the telemetry.

`tools/butaca-stackwalk.c` reads those records offline. It is a development tool and is not part of
the package.

### 2.7 Code adapted from Native Jelly

Two units are adapted, not copied verbatim, from **Native Jelly**
(https://github.com/sostk/native-jelly), a Jellyfin client for LG webOS built on PlxNative.
Licence: **GPL-3.0-or-later**, the same as Butaca.

- `rust-modules/src/jellyfin/trickplay.rs` (manifest selection and tile addressing) and
  `rust-modules/src/ui/trickplay_preview.rs` (the scrub preview worker), adapted from
  `jf/trickplay.rs`, `appkit/scrub_preview.rs` and `app/adapters/poster/trickplay.rs`.
- `rust-modules/src/ff_audio_convert.rs` and its tests, adapted from `ff_audio_convert.rs`.

The AC-3 conversion idea itself is **SchulzCode/WebOS-Jellyfin-Native**'s, released under 0BSD,
as Native Jelly's own header records. No code from that project is included.

### 2.8 Translations adapted from Fin Native and Native Jelly

Part of the French, German, Italian, Portuguese (Brazil), Dutch, Polish, Russian, Chinese
(Simplified) and Korean catalogs in `locales/` comes from **Fin Native**
(https://github.com/tiper/fin-native) and **Native Jelly**, corrected and completed here. The
line-breaking rules for Chinese and Japanese in `rust-modules/src/ui/text_view.rs` are adapted from
Native Jelly's file of the same name. Licence of both: **GPL-3.0-or-later**.

---

## 3. Dynamically linked, not redistributed

The libraries below are part of your television's software. This package contains no copy of
them; Butaca loads them at run time. Their upstream terms and the applicable GPL linking basis must be assessed separately; absence
of a bundled copy alone does not establish that no obligation applies.

| Library | Version on this build | Licence | Note |
|---|---|---|---|
| FFmpeg (libavformat / libavcodec / libavutil) | **9.0, shipped in this package** | LGPL-2.1-or-later | See section 1.1 |
| GLib | 2.48.2 | LGPL-2.1-or-later | See section 1 |
| GNU C Library | 2.24 | LGPL-2.1-or-later | See section 1 |
| SDL2 (LG fork) | 2.0.4 | Zlib | Copyright (C) 1997-2016 Sam Lantinga |
| zlib | 1.2.11 on this build (1.2.7 to 1.3.1 across the firmware inventories) | Zlib | Copyright (C) 1995-2017 Jean-loup Gailly and Mark Adler. Loaded by the bundled FFmpeg, not by `butaca` |
| SDL2_ttf | 2.0.14 | Zlib | Zlib-licensed since 2.0.11 |
| libcurl | 7.53.1 (LG SONAME `libcurl.so.5`) | curl (MIT/X derivate) | Copyright (c) 1996 - 2017, Daniel Stenberg, <daniel@haxx.se>, and many contributors |
| libwayland-client | 0.3.0 | MIT | Copyright © 2008-2012 Kristian Høgsberg; © 2010-2012 Intel Corporation; © 2011 Benjamin Franzke; © 2012 Collabora, Ltd. The licence of *this LG build specifically* was not read off the device |
| luna-service2 | 3.21.2 | Apache-2.0 | Licence taken from the webOS OSE upstream project; not read off this LG build |
| libgcc_s | the television's own | GPL-3.0-or-later WITH GCC-exception-3.1 | Version not determined; its exported symbol versions stop at `GCC_4.7.0`. Exact source and applicable Runtime Library Exception require audit |
| FreeType | libtool 6.16.0, i.e. release 2.9.0 (inferred from the so-version, not read from the binary) | FTL OR GPL-2.0-or-later | **Not** linked by Butaca — reached only inside the television's own SDL2_ttf. Credit given voluntarily: *Portions of this software are copyright © The FreeType Project (www.freetype.org). All rights reserved.* |

---

## 4. Not determined, and matters outside licensing

**Licence not established.** The following are used but we could not determine a licence, and we
decline to guess one:

- `libGLESv2.so.2` — the television's OpenGL ES 2.0 implementation (an LG shim over the ARM Mali
  driver). Proprietary; no published licence located.
- `libAcbAPI.so.1`, `libplayerAPIs.so.1` (StarfishMediaAPIs), `libpf-1.0.so.1` — LG proprietary
  media components of webOS. No published licence located. Butaca uses locally declared
  interoperability interfaces; the owner has closed the review of their provenance and GPL/platform
  basis, treating them as GPL-3.0 section 1 System Libraries never redistributed with the
  application.
**Historical NDK archive:** pre-migration builds included `libglibc_polyfills.a`, whose licence was not established. It is excluded from new linker inputs. This does not grant permission for previously distributed copies.

**Non-affiliation.** Butaca is an independent, unofficial application. It is not affiliated
with, endorsed by, or sponsored by LG Electronics, Plex GmbH, Fandango Media (Rotten Tomatoes),
IMDb.com, or The Movie Database. "webOS", "LG", "Plex", "Rotten Tomatoes", "IMDb", "TMDB" and all
other trademarks are the property of their respective owners. Where those names appear in the
application, they identify whose review score is being shown and nothing more.

**Third-party brands in the interface (not a licence matter).** Review scores fetched from the
user's own media server are labelled with the name of the service that published them, set
as ordinary text. No third-party logo, wordmark or brand colour is reproduced: the only glyphs
beside a score are two original drawings — a tomato and a group of people — that indicate the
verdict, not the vendor. Nothing here is owed under any licence in this file.

*This paragraph previously described a set of shipped icons depicting the Rotten Tomatoes fruit
and popcorn marks, and IMDb/TMDB rendered as name-and-brand-colour chips. Those eleven assets were
removed in favour of the above; the notice is kept accurate rather than deleted, because a stale
disclosure that over-states what a package contains is its own problem.*

---

## 5. The `licenses/` directory

This package must contain the following licence texts, verbatim, plus the project and
runtime notices listed below:

| File | Required by |
|---|---|
| `licenses/LGPL-2.1.txt` | FFmpeg, FriBidi, GLib, GNU C Library (§1) — GNU Lesser General Public License, version 2.1 |
| `licenses/MIT.txt` | Feather Icons, Heroicons, the MIT-elected Rust packages, Sentry Native and libunwind (§2.2, §2.4, §2.6). One copy of the MIT text; the copyright holders it refers to are the ones named in this file |
| `licenses/lucide.txt` | Lucide icons: settings, sort, list, grid (§2.2) |
| `licenses/Apache-2.0.txt` | Google Material Design Icons; calendrical_calculations; moxcms; pxfm; compiler_builtins (§2.2, §2.4) |
| `licenses/LLVM-exception.txt` | compiler_builtins (§2.4) |
| `licenses/Unicode-3.0.txt` | Unicode Character Database tables in Rust `core` (§2.4) — UNICODE LICENSE V3, "Copyright © 1991-2024 Unicode, Inc." |
| `licenses/ICU4X.txt` | ICU4X runtime code and compiled locale data, including its Unicode and IBM notices (§2.4) |
| `licenses/libm.txt` | Registry libm and its upstream musl/CORE-MATH attributions (§2.4) |
| `licenses/qrcodegen.txt` | Project Nayuki QR code generator, complete upstream MIT notice (§2.4) |
| `licenses/Zlib.txt` | nanosvg (§2.1), FreeType's built-in gzip reader (§1.2) |
| `licenses/libass-ISC.txt` | libass (§1.2), including its copyright notice |
| `licenses/FreeType.txt` | FreeType's elected FTL and contributed module notices (§1.2) |
| `licenses/HarfBuzz-Old-MIT.txt` | HarfBuzz and its copyright holders (§1.2) |

`OFL.txt` (SIL Open Font License 1.1, for **Manrope, Fraunces, Inter and Noto Sans CJK KR** — §2.3)
already ships at the root of this package. Keep it there; do not add a second copy under
`licenses/`, and do not add a second copy per font: the upstream licence bodies are byte-identical,
and what differs between them (the copyright statement and the Reserved Font Name) is reproduced in
§2.3 and carried inside each font's own name table.

No BSD-3-Clause text is required because Apache-2.0 is elected for `moxcms` and `pxfm`. The full GPLv3 text is supplied at the package root as `LICENSE`; `LICENSING.md` states
the GPL-3.0-or-later election. Also retain `licenses/GCC-exception-3.1.txt` and
`licenses/Butaca-historical-MIT.txt`.

---

## 6. Deliberately not listed

Two third-party components exist in the Butaca source repository but are **not** part of this
package, and therefore carry no obligation discharged here: **libjpeg-turbo**
(`libturbojpeg.so.0`, copied to developer televisions by the development deploy step only) and
**jsmpeg** (a host-side development tool). Neither is present in the installed application.

## Source-only attribution

The historical polyfill entry describes the pre-migration build and does not license it. Every
ELF that ships in the package is checked for its exact linker inputs by `ci/check-link-evidence.py`
and `ci/check-packaged-elf.py`, which is what proves the old archive is absent from new builds.

**Frank Muller** contributed the server connection port fix in commit
`11b867a34b54dda5a9c6b99127b9dffdf90a23fd` (`plex/origin.rs`, `plex/probe.rs`) under the
then-current MIT grant. That original grant and Gleb Linnik notice are preserved in
`licenses/Butaca-historical-MIT.txt`; no ownership transfer is claimed.

The three Dolby Vision RPU test fixtures `tests/fixtures/dovi-p7-*.bin` are quietvoid's
`dovi_tool` test assets (`assets/tests/fel_orig.bin`, `mel_orig.bin`, `mel_to_81.bin`), MIT,
Copyright (c) 2026 quietvoid. They are test inputs only and are not in the package.

Source bundles also contain SDL2 Zlib headers, embedded Mesa/Khronos MIT and SGI-B-2.0
header blocks, Khronos GLES2 MIT/Apache-2.0 headers, and the MIT-licensed jsmpeg tool
(Copyright (c) 2017 Dominic Szablewski). Preserve their original embedded notices. Exact per-file
license assignments are in the inventory; the SGI text is in `licenses/SGI-B-2.0.txt`; none of `include/` is claimed as original LG ABI work.
