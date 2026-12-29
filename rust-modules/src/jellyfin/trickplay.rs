//! Jellyfin trickplay addressing and bounded sheet selection. No image, network or GPU work:
//! this module only answers "which sheet, which tile" for a playhead position.
//!
//! Wire shape (Jellyfin 10.9 and later, `BaseItemDto.Trickplay`): keyed first by MEDIA SOURCE id and
//! then by thumbnail width (`"320"`). One entry describes the whole width: a thumbnail's pixel size
//! (`Width`/`Height`), a sheet's grid in thumbnails per row/column (`TileWidth`/`TileHeight`, NOT
//! pixels), how many thumbnails there are across EVERY sheet (`ThumbnailCount`) and the
//! milliseconds between them (`Interval`). How many sheets that makes is arithmetic, not a field.
//!
//! Adapted from `sostk/native-jelly` (`jf/trickplay.rs`, GPL-3.0-or-later), whose tile arithmetic
//! was verified against a real server on 2026-10.

use std::collections::BTreeMap;

use super::dto::TrickplayInfoDto;

/// The width the seek preview prefers: at or below 320 px, nearest above only when the server
/// generated nothing smaller.
pub(crate) const PREFERRED_WIDTH: u32 = 320;
/// Largest sheet a decode may touch: the default 320x180, 10x10 sheet is 5.76 MP.
const SHEET_PIXELS_MAX: u64 = 6_291_456;
/// Largest sheet edge, so a malformed grid cannot ask for a 65535-wide decode.
const SHEET_EDGE_MAX: u64 = 4096;

/// The grid every sheet of one width shares, validated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sheet {
    /// One thumbnail's pixels.
    pub width: u32,
    pub height: u32,
    /// Grid: thumbnails per row / per column.
    pub cols: u32,
    pub rows: u32,
}

impl Sheet {
    fn valid(self, interval: u32) -> bool {
        let sheet_w = u64::from(self.width) * u64::from(self.cols);
        let sheet_h = u64::from(self.height) * u64::from(self.rows);
        self.width > 0
            && self.height > 0
            && self.cols > 0
            && self.rows > 0
            && interval > 0
            && sheet_w <= SHEET_EDGE_MAX
            && sheet_h <= SHEET_EDGE_MAX
            && sheet_w * sheet_h <= SHEET_PIXELS_MAX
    }
}

/// A selected resolution: its sheet grid, the interval, and the total thumbnail count in playhead
/// order (sheet 0 first).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Manifest {
    pub width: u32,
    pub sheet: Sheet,
    pub total: u32,
    pub interval: u32,
}

/// Which tile of which sheet shows a playhead position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tile {
    pub sheet: u64,
    /// Crop origin inside the sheet, in pixels.
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Manifest {
    /// Choose the manifest to use from the item's `Trickplay` map: the entry of the media source
    /// being played, at the width closest to 320 from below when possible. Another version's
    /// timeline is not a substitute, so an unlisted source answers nothing, unless the item has a
    /// single source and there is nothing to confuse it with.
    pub(crate) fn select(
        map: &BTreeMap<String, BTreeMap<String, TrickplayInfoDto>>,
        source: &str,
    ) -> Option<Manifest> {
        let widths = map
            .iter()
            .find(|(key, _)| same_id(key, source))
            .or_else(|| map.iter().next().filter(|_| map.len() == 1))
            .map(|(_, widths)| widths)?;
        widths
            .iter()
            .filter_map(|(key, dto)| build(key.parse::<u32>().ok()?, dto))
            .min_by_key(|m| (m.width > PREFERRED_WIDTH, m.width.abs_diff(PREFERRED_WIDTH)))
    }

    /// The tile for `ms` into the item. Positions past the generated range clamp to the last
    /// thumbnail instead of hiding the preview, which is what seeking to an unindexed tail needs.
    pub(crate) fn tile(&self, ms: i64) -> Option<Tile> {
        let per_sheet = self.sheet.cols * self.sheet.rows;
        if self.interval == 0 || self.total == 0 || per_sheet == 0 {
            return None;
        }
        let n = (ms.max(0) as u64 / u64::from(self.interval)).min(u64::from(self.total - 1)) as u32;
        let within = n % per_sheet;
        Some(Tile {
            sheet: u64::from(n / per_sheet),
            x: (within % self.sheet.cols) * self.sheet.width,
            y: (within / self.sheet.cols) * self.sheet.height,
            w: self.sheet.width,
            h: self.sheet.height,
        })
    }

    /// `GET /Videos/{item}/Trickplay/{width}/{sheet}.jpg`, with the media source pinned. The
    /// source id is what keeps a different version's timeline out of this one.
    pub(crate) fn sheet_path(&self, item: &str, source: &str, sheet: u64) -> String {
        let mut path = format!("/Videos/{item}/Trickplay/{}/{sheet}.jpg", self.width);
        if !source.is_empty() {
            path.push_str("?mediaSourceId=");
            path.push_str(source);
        }
        path
    }
}

/// Two spellings of one GUID: the manifest's keys are dashless where another endpoint may not be.
fn same_id(a: &str, b: &str) -> bool {
    let plain = |s: &str| s.replace('-', "").to_ascii_lowercase();
    plain(a) == plain(b)
}

fn build(width: u32, dto: &TrickplayInfoDto) -> Option<Manifest> {
    let size = |v: i32| v.max(0) as u32;
    let (total, interval) = (size(dto.thumbnail_count), size(dto.interval));
    let sheet = Sheet {
        width: size(dto.width),
        height: size(dto.height),
        cols: size(dto.tile_width),
        rows: size(dto.tile_height),
    };
    (total > 0 && sheet.valid(interval)).then_some(Manifest { width, sheet, total, interval })
}

#[cfg(test)]
mod tests {
    use super::*;

    type Map = BTreeMap<String, BTreeMap<String, TrickplayInfoDto>>;

    /// The wire's own JSON, so a wrong idea of the nesting cannot be repeated in a hand-built map.
    fn map(json: &str) -> Map {
        serde_json::from_str(json).unwrap()
    }

    fn info(w: i32, h: i32, grid: i32, count: i32, interval: i32) -> String {
        format!(
            r#"{{"Width":{w},"Height":{h},"TileWidth":{grid},"TileHeight":{grid},"ThumbnailCount":{count},"Interval":{interval},"Bandwidth":1}}"#
        )
    }

    fn one(source: &str, width: &str, info: &str) -> Map {
        map(&format!(r#"{{"{source}":{{"{width}":{info}}}}}"#))
    }

    #[test]
    fn tile_boundaries_cross_into_the_second_sheet_and_clamp_at_the_end() {
        let m = Manifest::select(&one("ms1", "320", &info(320, 180, 10, 105, 10_000)), "ms1").unwrap();
        let tile = |sheet, x, y| Tile { sheet, x, y, w: 320, h: 180 };
        assert_eq!(m.tile(-1), Some(tile(0, 0, 0)));
        assert_eq!(m.tile(0), m.tile(9_999));
        assert_eq!(m.tile(10_000), Some(tile(0, 320, 0)));
        assert_eq!(m.tile(100_000), Some(tile(0, 0, 180)));
        assert_eq!(m.tile(999_999), Some(tile(0, 2880, 1620)), "index 99 is the sheet's last");
        assert_eq!(m.tile(1_000_000), Some(tile(1, 0, 0)), "index 100 opens the second sheet");
        assert_eq!(m.tile(i64::MAX), Some(tile(1, 1280, 0)), "past the end: the last thumbnail");
    }

    #[test]
    fn selection_prefers_the_largest_width_at_or_below_320() {
        let (s, m, l) = (
            info(160, 90, 10, 10, 10_000),
            info(320, 180, 10, 10, 10_000),
            info(640, 360, 1, 1, 10_000),
        );
        let all = map(&format!(r#"{{"a":{{"160":{s},"320":{m},"640":{l}}}}}"#));
        assert_eq!(Manifest::select(&all, "a").unwrap().width, 320);
        // With nothing at or below 320, the nearest above is still better than nothing.
        assert_eq!(Manifest::select(&one("a", "640", &l), "a").unwrap().width, 640);
    }

    /// Two versions of a film can be cut differently, so each has its own timeline.
    #[test]
    fn the_playing_version_picks_its_own_timeline() {
        let (a, b) = (info(320, 180, 10, 10, 10_000), info(320, 180, 10, 77, 5_000));
        let both = map(&format!(r#"{{"aa11":{{"320":{a}}},"bb22":{{"320":{b}}}}}"#));
        assert_eq!(Manifest::select(&both, "BB-22").unwrap().total, 77);
        assert!(Manifest::select(&both, "cc33").is_none(), "never another version's");
        assert_eq!(Manifest::select(&one("aa11", "320", &a), "").unwrap().total, 10);
    }

    #[test]
    fn a_malformed_entry_is_refused() {
        for bad in [
            info(4096, 2160, 10, 100, 10_000), // a grid that would ask for an enormous decode
            info(320, 180, 10, 100, 0),
            info(320, 180, 0, 100, 10_000),
            info(320, 180, 10, 0, 10_000),
            info(0, 180, 10, 100, 10_000),
        ] {
            assert!(Manifest::select(&one("a", "320", &bad), "a").is_none(), "{bad}");
        }
    }

    #[test]
    fn the_sheet_url_names_the_item_the_width_the_sheet_and_the_source() {
        let m = Manifest::select(&one("a", "320", &info(320, 180, 10, 105, 10_000)), "a").unwrap();
        assert_eq!(
            m.sheet_path("0123456789abcdef0123456789abcdef", "feedface", 2),
            "/Videos/0123456789abcdef0123456789abcdef/Trickplay/320/2.jpg?mediaSourceId=feedface"
        );
        assert_eq!(m.sheet_path("mv-1", "", 0), "/Videos/mv-1/Trickplay/320/0.jpg");
    }
}
