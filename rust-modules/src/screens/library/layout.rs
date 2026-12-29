//! Pure geometry for the owned Library's single vertical document.

use crate::ui::consts::{CARD_H, MARGIN_X, MARGIN_Y, SCR_H, SCR_W};
use crate::ui::card_row::RowStyle;

/// **The reference's grid: SIX poster columns** (`grid-template-columns: repeat(6, ...)`,
/// `gap: 36`). The count is this screen's own — the Collection page keeps the shared five — because
/// the Library's lattice is the one the redesign draws, and it is settled here rather than by
/// resizing the poster constants every other screen shares.
pub(crate) const GRID_COLS: usize = 6;
const EPISODE_COLS: usize = 4;
/// The Thumbnail view's denser lattice: ten small covers per row.
const THUMB_COLS: usize = 10;
/// The List view's row height: one full-width line with a small cover and its title.
const LIST_ROW_H: f32 = 96.0;
/// Air between two List rows (the row carries its own text, so no caption band).
const LIST_ROW_GAP: f32 = 12.0;

/// The four ways the Library draws its poster wall (owner, #545: "lista - ilustración - tarjeta -
/// miniatura, como Jellyfin"). Illustration (the shared six-column poster wall, artwork only) is
/// the default; Card is the same wall with each card's title/year block under its art; Thumbnail
/// is the lattice at ten small covers; List is one full-width text row per title with a small
/// cover. A listing of Episodes keeps its four-column still grid whatever this says — view modes
/// describe the poster wall, not the episode stills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ViewMode {
    List,
    Illustration,
    Card,
    Thumbnail,
}

impl ViewMode {
    pub(super) const fn code(self) -> u8 {
        match self {
            ViewMode::List => 0,
            ViewMode::Illustration => 1,
            ViewMode::Thumbnail => 2,
            ViewMode::Card => 3,
        }
    }
    pub(super) const fn from_code(code: u8) -> Self {
        match code {
            0 => ViewMode::List,
            2 => ViewMode::Thumbnail,
            3 => ViewMode::Card,
            _ => ViewMode::Illustration,
        }
    }
    /// The next mode in the cycle, so the toolbar's one control walks List → Illustration →
    /// Card → Thumbnail → List.
    pub(super) const fn next(self) -> Self {
        match self {
            ViewMode::List => ViewMode::Illustration,
            ViewMode::Illustration => ViewMode::Card,
            ViewMode::Card => ViewMode::Thumbnail,
            ViewMode::Thumbnail => ViewMode::List,
        }
    }
    /// Whether the poster wall draws each card's title/year block under its art. Illustration is
    /// the artwork alone; Card and Thumbnail name their cards; List has its own row text.
    pub(super) const fn captions(self) -> bool {
        matches!(self, ViewMode::Card | ViewMode::Thumbnail)
    }
}
pub(super) const MAX_LIBRARY_PILLS: usize = 8;
pub(super) const MAX_SHELVES: usize = 12;
pub(super) use crate::ui::poster_grid::{GridBand, MAX_GRID_BANDS};
pub(super) const CONTENT_TOP: f32 = crate::ui::consts::GRID_TOP_Y;
pub(super) const LIBRARY_ROW_H: f32 = crate::ui::widgets::StatusOverlay::CTRL_H + crate::ui::consts::CARD_DY + crate::ui::consts::TITLE_DY;
/// The control row's own height (the chips' 52).
pub(super) const CHIP_H: f32 = 52.0;
/// Where the control row sits inside the head: the head starts at the control row (the library's
/// heading is gone, owner 2026-12-16), so the posters rise by the heading's whole band.
pub(super) const CHIP_BAND_Y: f32 = 0.0;
/// **The head is the control row and its air**: the icon controls and the `CARD_DY` down to the
/// grid's first row.
pub(super) const GRID_HEAD_H: f32 = CHIP_BAND_Y
    + CHIP_H
    + crate::ui::consts::CARD_DY;
pub(super) const RAIL_TRACK_W: f32 = crate::ui::poster_grid::RAIL_TRACK_W;
/// The rail's slot height. 27 letters (#, A-Z) at this pitch are 810 px, which fits the band the
/// rail is given on a 1080 screen with no scroll and no fade (owner, 2026-12-15: the whole A-Z has
/// to fit vertically).
pub(super) const RAIL_PITCH: f32 = 30.0;
pub(super) const RAIL_CAP_PAD: f32 = 10.0;
/// The letters the rail always shows, in order — the reference's rail without its Ñ (the server
/// folds Ñ and N into one run, so a separate Ñ would be a second N).
pub(super) const RAIL_ALPHABET: [&str; 27] = [
    "#", "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M",
    "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z",
];
/// The alphabet rail's band - the SHARED one ([`crate::ui::poster_grid::RAIL_BAND`]), because the
/// grid's columns and Home's shelves have to sit on one lattice. Re-exported rather than
/// re-declared, so the rail's own width cannot drift from the band it is given.
pub(super) use crate::ui::poster_grid::RAIL_AIR;
/// The grid's right edge: the shared poster band's end. Home draws nothing in the rail's band but
/// reserves it too, which is what makes the two screens' columns line up.
pub(super) const GRID_RIGHT: f32 = MARGIN_X + crate::ui::poster_grid::BAND_W;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Block {
    LibraryRow,
    Shelf(usize),
    Toolbar,
    Grid(usize),
    Status,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Layout {
    pub libraries: bool,
    pub shelves: usize,
    pub rows: usize,
    pub grid_head: bool,
    pub status: bool,
    /// An empty answer under the heading row: the document keeps one grid pitch below the
    /// heading for its read-out, so the read-out scrolls with the page and never lands on a shelf.
    pub empty: bool,
    episodes: bool,
    pub view_mode: ViewMode,
    pitches: [f32; MAX_SHELVES],
    grid_bands: [GridBand; MAX_GRID_BANDS],
}

impl Layout {
    pub(super) const SHAPE: &'static str = "LibraryLayout{libraries:bool,shelves:u32,rows:u32,grid_head:bool,status:bool,empty:bool,episodes:bool,view_mode:u8,pitches:[f32;12],grid_bands:[(row:u32,expansion:f32)]}";

    pub(super) fn write(&self, c: &mut crate::ui::machine::Canon) {
        let Self { libraries, shelves, rows, grid_head, status, empty, episodes, view_mode, pitches, grid_bands } = self;
        c.bool(*libraries).u32(*shelves as u32).u32(*rows as u32).bool(*grid_head).bool(*status).bool(*empty).bool(*episodes).u32(view_mode.code() as u32);
        for pitch in pitches { c.f32(*pitch); }
        c.seq(grid_bands.iter().filter(|band| band.row != usize::MAX).count());
        for band in grid_bands.iter().filter(|band| band.row != usize::MAX) {
            c.u32(band.row as u32).f32(band.expansion);
        }
    }

    pub(super) fn new(libraries: bool, shelf_pitches: &[f32], rows: usize, grid_head: bool) -> Self {
        let mut pitches = [crate::ui::consts::ROW_PITCH; MAX_SHELVES];
        for (to, from) in pitches.iter_mut().zip(shelf_pitches.iter().take(MAX_SHELVES)) {
            *to = *from;
        }
        Self {
            libraries,
            shelves: shelf_pitches.len().min(MAX_SHELVES),
            rows,
            grid_head,
            status: false,
            empty: false,
            episodes: false,
            view_mode: ViewMode::Illustration,
            pitches,
            grid_bands: [GridBand::CLOSED; MAX_GRID_BANDS],
        }
    }

    pub(super) fn failed(libraries: bool, shelf_pitches: &[f32]) -> Self {
        Self { status: true, ..Self::new(libraries, shelf_pitches, 0, false) }
    }

    /// This layout with the Géneros panel band at `h` — see [`Layout::genre_band`].
    pub(super) fn with_episodes(self, episodes: bool) -> Self { Self { episodes, ..self } }

    pub(super) fn with_view_mode(self, view_mode: ViewMode) -> Self { Self { view_mode, ..self } }

    pub(super) fn with_grid_bands(mut self, bands: [GridBand; MAX_GRID_BANDS]) -> Self {
        self.grid_bands = bands;
        self
    }

    pub(super) fn with_grid_focus(mut self, row: Option<usize>) -> Self {
        self.grid_bands = [GridBand::CLOSED; MAX_GRID_BANDS];
        self.grid_bands[..1].copy_from_slice(&crate::ui::poster_grid::settled(row.filter(|&row| row < self.rows)));
        self
    }

    pub(super) fn row_expansion(&self, row: usize) -> f32 {
        self.grid_bands.iter().find(|band| band.row == row).map_or(0.0, |band| band.expansion)
    }

    fn band_growth_before(&self, row: usize) -> f32 {
        crate::ui::poster_grid::growth_before(row.min(self.rows), &self.grid_bands)
    }

    fn row_top(&self, row: usize) -> f32 {
        self.grid_top() + row as f32 * self.grid_pitch() + self.band_growth_before(row)
    }

    pub(super) fn is_episodes(&self) -> bool { self.episodes }

    pub(super) fn cols(&self) -> usize {
        if self.episodes {
            EPISODE_COLS
        } else {
            match self.view_mode {
                ViewMode::List => 1,
                ViewMode::Illustration | ViewMode::Card => GRID_COLS,
                ViewMode::Thumbnail => THUMB_COLS,
            }
        }
    }

    /// The grid keeps the shared episode treatment and gap, fitting four stills in the band
    /// before the alphabet rail. Its height follows the shared aspect, so the grid's hit boxes,
    /// scroll window and draws all describe the same cards.
    pub(super) fn style(&self) -> RowStyle {
        // **Both grids FILL the band**: the card's width is what the six (or four) columns and
        // their shared gap leave, and its height follows the style's own aspect. The reference's
        // grid is six posters across at `gap: 36`, which is what [`GRID_COLS`] is; a fixed 300
        // card and a five-column count is the older lattice, and it left a column's width unused.
        let (base, cols) = if self.episodes {
            (RowStyle::EPISODE, EPISODE_COLS)
        } else {
            (RowStyle::HOME, self.cols())
        };
        if self.view_mode == ViewMode::List && !self.episodes {
            // One full-width text row: the cover is drawn inside the row, not as a card, so the
            // style only supplies the band's width, the row's fixed height and a rest-scale focus
            // (the row's focus is a plate, never a magnified card).
            return RowStyle {
                w: GRID_RIGHT - MARGIN_X,
                h: LIST_ROW_H,
                gap: 0.0,
                focus_scale: 1.0,
                ..RowStyle::HOME
            };
        }
        let w = (GRID_RIGHT - MARGIN_X - (cols - 1) as f32 * base.gap) / cols as f32;
        let style = RowStyle { w, h: w * base.h / base.w, ..base };
        style.with_right_reserve(SCR_W - GRID_RIGHT)
    }

    pub(super) fn card_w(&self) -> f32 { self.style().w }

    pub(super) fn card_h(&self) -> f32 { self.style().h }

    pub(super) fn grid_pitch(&self) -> f32 {
        if self.view_mode == ViewMode::List && !self.episodes {
            // The List row carries its own text, so there is no caption band to reserve under it.
            self.card_h() + LIST_ROW_GAP
        } else {
            self.card_h() + crate::ui::card_row::LABEL_BAND_COLLAPSED + crate::ui::consts::UNDER_LABEL_AIR
        }
    }

    pub(super) fn cell_x(&self, col: usize) -> f32 {
        let style = self.style();
        MARGIN_X + col as f32 * (style.w + style.gap)
    }

    pub(super) fn library_h(&self) -> f32 {
        if self.libraries { LIBRARY_ROW_H } else { 0.0 }
    }

    pub(super) fn shelf_pitch(&self, index: usize) -> f32 {
        self.pitches.get(index).copied().unwrap_or(crate::ui::consts::ROW_PITCH)
    }

    pub(super) fn shelf_origin(&self, index: usize) -> f32 {
        self.library_h() + self.pitches[..index.min(self.shelves)].iter().sum::<f32>()
    }

    pub(super) fn grid_block_top(&self) -> f32 {
        self.library_h() + self.pitches[..self.shelves].iter().sum::<f32>()
    }

    pub(super) fn grid_top(&self) -> f32 {
        self.grid_block_top()
            + if self.grid_head { GRID_HEAD_H } else { 0.0 }
    }

    pub(super) fn row_y(&self, row: usize, scroll: f32) -> f32 {
        CONTENT_TOP + self.row_top(row) - scroll
    }

    pub(super) fn shelf_y(&self, shelf: usize, scroll: f32) -> f32 {
        CONTENT_TOP + self.shelf_origin(shelf) - scroll
    }

    pub(super) fn doc_to_grid(&self, scroll: f32) -> f32 { scroll - self.grid_top() }

    pub(super) fn doc_h(&self) -> f32 { self.row_top(self.rows) + self.empty_band().map_or(0.0, |(_, h)| h) }

    /// The document band an empty answer's read-out stands in — `(top, height)` in document
    /// space, directly under the heading row — when the layout reserves one.
    pub(super) fn empty_band(&self) -> Option<(f32, f32)> {
        (self.empty && self.grid_head && self.rows == 0).then(|| (self.grid_top(), self.grid_pitch()))
    }

    pub(super) fn max_scroll(&self) -> f32 {
        (self.doc_h() - (SCR_H - CONTENT_TOP) + MARGIN_Y).max(0.0)
    }

    pub(super) fn row_reveal(&self, row: usize) -> f32 {
        let top = if row == 0 { self.grid_block_top() } else { self.row_top(row) };
        top.clamp(0.0, self.max_scroll())
    }

    pub(super) fn shelf_reveal(&self, shelf: usize) -> f32 {
        (self.shelf_origin(shelf) - crate::ui::consts::TITLE_DY).clamp(0.0, self.max_scroll())
    }

    pub(super) fn first(&self) -> Option<Block> {
        if self.libraries { Some(Block::LibraryRow) }
        else if self.shelves > 0 { Some(Block::Shelf(0)) }
        else if self.status { Some(Block::Status) }
        else if self.grid_head { Some(Block::Toolbar) }
        else { None }
    }

    pub(super) fn seat_for_scroll(&self, scroll: f32, saved_row: usize) -> Option<Block> {
        let first = self.first()?;
        if scroll <= 0.5 { return Some(first); }
        let mut best = (f32::INFINITY, first);
        for shelf in 0..self.shelves {
            let d = (self.shelf_reveal(shelf) - scroll).abs();
            if d < best.0 { best = (d, Block::Shelf(shelf)); }
        }
        if self.grid_head {
            for row in [saved_row.min(self.rows.saturating_sub(1)), 0] {
                let d = (self.row_reveal(row) - scroll).abs();
                if d < best.0 {
                    best = (d, if self.rows > 0 { Block::Grid(row) } else { Block::Toolbar });
                }
            }
        }
        Some(best.1)
    }

    /// Grid rows one screenful spans below the content top: a row revealed at the top of the
    /// viewport leaves every row at least this far below it undrawn. The grid head band only
    /// pushes rows further down, so the document's head shows no more than this either.
    #[cfg(any(test, feature = "devtriggers"))]
    pub(super) fn rows_per_screen(&self) -> usize {
        ((SCR_H - CONTENT_TOP) / self.grid_pitch()).ceil() as usize
    }

    pub(super) fn visible_rows(&self, scroll: f32) -> (usize, usize) {
        if self.rows == 0 { return (0, 0); }
        let local = self.doc_to_grid(scroll);
        let pitch = self.grid_pitch();
        // Prefix growth is nonnegative and at most the sparse bands' total. This conservative
        // inverse retains only nearby rows without scanning a catalog or binary-searching it.
        let growth = self.band_growth_before(self.rows);
        let lo = ((local - self.card_h() - growth) / pitch).floor().max(0.0) as usize;
        let hi = (((local + SCR_H - CONTENT_TOP) / pitch).ceil().max(0.0) as usize + 1).min(self.rows);
        (lo.min(hi), hi)
    }

}

/// The original fixed rail band: it never follows the scrolling first grid row.
///
/// Its x is the CENTRE of the shared poster band's reserved strip rather than "the margin minus
/// half a track": the strip is what Home reserves too (see
/// [`crate::ui::poster_grid::RAIL_BAND`]), so the rail sits in the air it is charged for - and it is
/// the strip's AIR that the track is pushed past, so the fifth column keeps the same air on its right
/// as every other column has between it and its neighbour. The track's right edge lands on the safe
/// frame, which is the one place in that band a 44px strip fits whole.
pub(super) fn rail_geom(n: usize) -> (f32, f32, f32, f32) {
    // **The rail hangs from the top of the content band**, beside the heading and the toolbar, so
    // the whole alphabet fits vertically (owner, 2026-12-15). The control row no longer reaches
    // the rail's strip: the TYPE chip that pushed the chevrons under the rail (#504) is gone, and
    // the row now ends well left of `GRID_RIGHT`.
    const TOP: f32 = CONTENT_TOP;
    let visible = ((SCR_H - MARGIN_Y - TOP - RAIL_CAP_PAD) / RAIL_PITCH).floor().max(1.0);
    let height = visible.min(n as f32) * RAIL_PITCH;
    let cx = GRID_RIGHT + RAIL_AIR + RAIL_TRACK_W * 0.5;
    (TOP, cx, height, (n as f32 * RAIL_PITCH - height).max(0.0))
}

pub(super) fn rail_scroll_target(scroll: f32, drive: usize, n: usize) -> f32 {
    let (_, _, height, max) = rail_geom(n);
    let drive = drive.min(n.saturating_sub(1)) as f32;
    crate::ui::card_row::reveal(scroll, (drive + 2.0) * RAIL_PITCH - height,
        (drive - 1.0) * RAIL_PITCH, max)
}

/// Preserve the selected favourite while reserving a visible overflow control.
pub(super) fn library_window(widths: &[f32], selected: usize, available: f32, gap: f32, more: f32, cap: usize) -> (usize, usize) {
    if widths.is_empty() || cap == 0 { return (0, 0); }
    let total = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
    if widths.len() <= cap && total <= available { return (0, widths.len()); }
    let budget = available - more - gap;
    let room = cap.saturating_sub(1).max(1);
    let selected = selected.min(widths.len() - 1);
    for start in 0..=selected {
        let mut width = 0.0;
        let mut len = 0;
        for &pill in widths.iter().skip(start).take(room) {
            let step = pill + if len == 0 { 0.0 } else { gap };
            if len > 0 && width + step > budget { break; }
            width += step;
            len += 1;
        }
        if selected < start + len { return (start, len); }
    }
    (selected, 1)
}

pub(super) fn shelf_pitch(landscape: bool, expanded: f32) -> f32 {
    let art = if landscape { crate::ui::card_row::RowStyle::EPISODE.h } else { CARD_H };
    crate::ui::consts::TITLE_DY + crate::ui::consts::CARD_DY + art
        + crate::ui::card_row::under_band(expanded)
        + crate::ui::consts::UNDER_LABEL_AIR
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_rows_without_focus_use_the_shared_collapsed_band() {
        for episodes in [false, true] {
            let layout = Layout::new(false, &[], 10_000, true).with_episodes(episodes);
            let pitch = layout.card_h() + crate::ui::card_row::under_band(0.0)
                + crate::ui::consts::UNDER_LABEL_AIR;
            assert!((layout.row_y(1, 0.0) - layout.row_y(0, 0.0) - pitch).abs() < 0.001);
        }
    }

    #[test]
    fn only_the_focused_all_row_reserves_its_caption_and_the_last_caption_fits() {
        use crate::ui::card_row::{BAND_OPEN, UNDER_LABEL_H};
        for episodes in [false, true] {
            let compact = Layout::new(true, &[shelf_pitch(false, 0.0)], 40, true)
                .with_episodes(episodes);
            for focused in [0, 3, 39] {
                let layout = compact.with_grid_focus(Some(focused));
                assert!((layout.doc_h() - compact.doc_h() - BAND_OPEN).abs() < 0.002);
                for row in [0, 3, 39] {
                    let growth = if row > focused { BAND_OPEN } else { 0.0 };
                    assert!((layout.row_y(row, 0.0) - compact.row_y(row, 0.0) - growth).abs() < 0.002);
                    assert_eq!(layout.row_expansion(row), f32::from(row == focused));
                }
                let scroll = layout.row_reveal(focused);
                let (lo, hi) = layout.visible_rows(scroll);
                assert!((lo..hi).contains(&focused));
                assert!(hi - lo < 8, "paging remains bounded for both card shapes");
                assert!(layout.row_y(focused, scroll) + layout.card_h() + UNDER_LABEL_H
                    <= SCR_H - MARGIN_Y + 0.01);
            }
        }
    }

    fn posters(libraries: bool, shelves: usize, rows: usize, grid_head: bool) -> Layout {
        Layout::new(libraries, &vec![crate::ui::consts::ROW_PITCH; shelves], rows, grid_head)
    }

    /// **The caption band is the ROW's, and every card of that row is named in it.** The focused
    /// cell draws its block bright and its four neighbours draw theirs dimmed
    /// (`card_row::LabelInk`), so a row is one height whether or not the cursor is on it - which is
    /// the defect the owner photographed ("solo la enfocada tiene título"). Rows without focus keep
    /// their band closed: they have nowhere to put a block, and reserving 92px of emptiness under
    /// every one of them is the regression `LABEL_BAND_COLLAPSED` exists to prevent.
    #[test]
    fn every_row_captions_its_cards_the_way_the_reference_does() {
        use crate::ui::card_row::band_reveal;
        let layout = posters(true, 0, 40, true).with_grid_focus(Some(3));
        for row in 0..8 {
            let open = layout.row_expansion(row);
            assert_eq!(open, if row == 3 { 1.0 } else { 0.0 }, "row {row}'s band state");
            // **Every row shows its captions**, focused or not: the reference names every card, and
            // the band no longer closes (`card_row::LABEL_BAND_COLLAPSED` is the whole block).
            assert_eq!(band_reveal(open), 1.0, "row {row}'s caption reveal");
        }
    }

    #[test]
    fn the_document_stacks_chip_then_shelves_then_the_grid() {
        let bare = posters(false, 0, 40, true);
        assert_eq!(bare.grid_block_top(), 0.0, "no chip, no shelves: the grid heads the page");
        assert_eq!(bare.grid_top(), GRID_HEAD_H, "…under its own heading row");

        let chipped = posters(true, 0, 40, true);
        assert_eq!(chipped.grid_block_top(), LIBRARY_ROW_H, "the chip's block leads");

        let shelved = posters(true, 12, 40, true);
        assert_eq!(
            shelved.grid_block_top(),
            LIBRARY_ROW_H + 12.0 * crate::ui::consts::ROW_PITCH,
            "twelve shelves push the grid exactly twelve pitches down"
        );
        // …and a shelf's own origin is the one Home hangs a shelf from, so `card_row` draws here
        // unchanged: heading at origin − TITLE_DY, cards at origin + CARD_DY
        assert_eq!(shelved.shelf_origin(0), LIBRARY_ROW_H);
        assert_eq!(
            shelved.shelf_origin(3) - shelved.shelf_origin(2),
            crate::ui::consts::ROW_PITCH
        );

        // a grid with nothing in it draws no heading and no control row, so the block IS the grid
        let empty = posters(true, 2, 0, false);
        assert_eq!(empty.grid_top(), empty.grid_block_top());
    }

    /// **`doc_to_grid` is the fix for this screen's sharpest geometry bug.** `browse::want` derived
    /// its page window straight from `SCROLL`, i.e. assuming scroll 0 is grid row 0 — so under a
    /// document with a header and twelve shelves it asked for pages thirteen rows into the catalog
    /// while row 0's own slots sat unloaded.
    #[test]
    fn the_page_window_is_grid_local_whatever_is_above_the_grid() {
        let rows = 1667; // a 10k-item section
        let flat = posters(false, 0, rows, true);
        let deep = posters(true, 12, rows, true);

        // at each document's own head, both ask for row 0 — the bug was that only the flat one did
        assert_eq!(flat.visible_rows(0.0).0, 0);
        assert_eq!(deep.visible_rows(0.0).0, 0);
        assert_eq!(
            deep.visible_rows(deep.grid_top()).0,
            0,
            "scrolled exactly to the grid's top, the first wanted row is still 0"
        );
        // …and one pitch further down, both have moved by exactly one row
        assert_eq!(
            deep.visible_rows(deep.grid_top() + deep.grid_pitch()).0,
            flat.visible_rows(flat.grid_top() + flat.grid_pitch()).0
        );
        // the window never runs past the catalog
        assert!(deep.visible_rows(1.0e9).1 <= rows);
    }

    /// **`max_scroll` and `row_reveal` are ONE invariant**, and this is the test that holds them to
    /// it: if they disagree the last row's caption sits off the panel, which is the bug the old
    /// hand-written `max_y`/`lo` pair carried a paragraph about.
    #[test]
    fn the_last_row_can_always_reach_its_own_caption() {
        for shelves in [0usize, 1, 12] {
            for rows in [1usize, 2, 40, 1667] {
                let lay = posters(true, shelves, rows, true);
                let last = lay.row_reveal(rows - 1);
                assert!(
                    last <= lay.max_scroll() + 0.001,
                    "row_reveal must never ask past max_scroll ({shelves} shelves, {rows} rows)"
                );
                // the whole last row — card, label band and the air under it — is on the panel
                let bottom = CONTENT_TOP + lay.doc_h() - last;
                assert!(
                    bottom <= SCR_H + 0.001,
                    "the last row's caption is off the panel ({shelves} shelves, {rows} rows): {bottom}"
                );
            }
        }
    }

    /// Row snapping puts the focused row's OWN TOP EDGE at the viewport, clamped — not the minimal
    /// reveal `card_row::reveal` performs, which is right for a shelf inside a page and wrong for a
    /// wall of posters you walk down.
    #[test]
    fn row_snapping_targets_the_rows_own_top_edge() {
        let lay = posters(false, 0, 40, true);
        // **Row 0 is the canvas's own exception**: its target is the grid BLOCK's top, so the
        // heading and the two chips directly above it stay on screen. Snapping past them would
        // scroll away the count and the controls the moment focus entered the grid.
        assert_eq!(lay.row_reveal(0), lay.grid_block_top());
        assert_ne!(
            lay.row_reveal(0),
            lay.grid_top(),
            "…which is NOT the row's own top edge — every other row is"
        );
        assert_eq!(lay.row_reveal(3), lay.grid_top() + 3.0 * lay.grid_pitch());
        // …and the clamp is the document's, so the last rows share one resting scroll
        assert_eq!(lay.row_reveal(39), lay.max_scroll());
    }

    // ---- the focus projection ----------------------------------------------------------------

    #[test]
    fn six_column_grid_fills_only_the_reserved_content_band() {
        use crate::ui::poster_grid::RAIL_BAND;
        let layout = posters(false, 0, 40, true);
        // **Six columns, and they are the reference's**: the card is whatever the band leaves, its
        // height follows the poster's 2:3, and the last column's right edge is the content edge.
        assert_eq!(layout.cols(), 6);
        assert!((layout.card_h() / layout.card_w() - 1.5).abs() < 0.001,
            "a poster keeps its 2:3: {}x{}", layout.card_w(), layout.card_h());
        assert_eq!(layout.cell_x(0), MARGIN_X);
        let right = layout.cell_x(GRID_COLS - 1) + layout.card_w();
        assert!((right - GRID_RIGHT).abs() < 0.01);
        assert!(right + RAIL_BAND <= SCR_W - MARGIN_X + 0.01);
        // The rail's own strip is clear of the band: `rail_geom` centres the track in the band's
        // tail, past `RAIL_AIR` of air, and lands its right edge on the safe frame.
        let (_, rail_cx, _, _) = rail_geom(12);
        let track_left = rail_cx - RAIL_TRACK_W * 0.5;
        let track_right = rail_cx + RAIL_TRACK_W * 0.5;
        assert!((track_left - GRID_RIGHT - RAIL_AIR).abs() < 0.01,
            "the rail starts one RAIL_AIR past the last column: {track_left} vs {GRID_RIGHT}");
        assert!((track_right - (SCR_W - MARGIN_X)).abs() < 0.01,
            "the rail's track ends on the safe frame: {track_right}");
    }

    #[test]
    fn episode_grid_fits_four_stills_before_the_rail_and_reveals_the_last_caption() {
        let lay = posters(true, 2, 40, true).with_episodes(true);
        assert_eq!(lay.cols(), 4);
        assert_eq!(lay.cell_x(0), MARGIN_X);
        assert!((lay.cell_x(lay.cols() - 1) + lay.card_w() - GRID_RIGHT).abs() < 0.01);
        assert!((lay.card_w() / lay.card_h() - RowStyle::EPISODE.w / RowStyle::EPISODE.h).abs() < 0.001);
        // A still's row is shorter than a poster's.
        assert!(lay.grid_pitch() < posters(false, 2, 40, true).grid_pitch());
        assert_eq!(lay.row_reveal(8), lay.grid_top() + 8.0 * lay.grid_pitch());
        let last = lay.row_reveal(39);
        assert!(lay.row_y(39, last) + lay.grid_pitch() <= SCR_H - MARGIN_Y + 0.01);
        let (lo, hi) = lay.visible_rows(lay.row_reveal(8));
        assert!(lo <= 8 && hi > 8);
        assert!(hi - lo < 8, "the episode page window stays bounded: {lo}..{hi}");
    }

    #[test]
    fn document_stacks_favourite_row_shelves_and_grid() {
        let portrait = shelf_pitch(false, 1.0);
        let landscape = shelf_pitch(true, 1.0);
        let lay = Layout::new(true, &[portrait, landscape], 10, true);
        assert_eq!(lay.shelf_origin(0), LIBRARY_ROW_H);
        assert_eq!(lay.shelf_origin(1), LIBRARY_ROW_H + portrait);
        assert_eq!(lay.grid_block_top(), LIBRARY_ROW_H + portrait + landscape);
        assert_eq!(lay.grid_top(), lay.grid_block_top() + GRID_HEAD_H);
        assert!(landscape < portrait);
    }

    #[test]
    fn page_window_is_grid_local_with_a_large_header() {
        let pitches = [shelf_pitch(false, 1.0); MAX_SHELVES];
        let lay = Layout::new(true, &pitches, 80, true);
        assert_eq!(lay.visible_rows(0.0), (0, 1), "the legacy window prefetches row zero above the grid");
        let at_grid = lay.row_reveal(8);
        let (lo, hi) = lay.visible_rows(at_grid);
        assert!(lo <= 8 && hi > 8, "{lo}..{hi}");
    }

    #[test]
    fn rows_per_screen_bounds_what_a_revealed_row_leaves_on_screen() {
        // The poster-gate scenes derive their targets from this: a row this far below the
        // revealed one (or below the document's head) must not be on screen at all.
        let lay = posters(true, 2, 40, true);
        let per = lay.rows_per_screen();
        assert!(per >= 2, "{per}");
        for row in [0, 8, 20] {
            let scroll = lay.row_reveal(row);
            assert!(lay.row_y(row + per, scroll) >= SCR_H, "row {row}: +{per} is on screen");
            // Tight, not merely safe: below the head band a full screenful really is this many.
            assert!(row == 0 || lay.row_y(row + per - 1, scroll) < SCR_H, "row {row}: +{} is off screen", per - 1);
        }
    }

    #[test]
    fn last_row_caption_settles_inside_overscan() {
        let lay = Layout::new(false, &[], 17, true);
        let scroll = lay.row_reveal(16);
        let bottom = lay.row_y(16, scroll) + lay.grid_pitch();
        assert!(bottom <= SCR_H - MARGIN_Y + 0.01, "{bottom}");
    }

    #[test]
    fn restored_scroll_seats_the_block_it_displays() {
        let lay = Layout::new(true, &[500.0, 360.0], 20, true);
        assert_eq!(lay.seat_for_scroll(0.0, 12), Some(Block::LibraryRow));
        assert_eq!(lay.seat_for_scroll(lay.shelf_reveal(1), 12), Some(Block::Shelf(1)));
        assert_eq!(lay.seat_for_scroll(lay.row_reveal(12), 12), Some(Block::Grid(12)));
    }

    #[test]
    fn view_modes_change_columns_and_the_list_row_carries_its_own_text() {
        let illustration = posters(false, 0, 40, true);
        assert_eq!(illustration.cols(), 6, "illustration keeps the shared six-column wall");
        assert_eq!(illustration.view_mode, ViewMode::Illustration);

        let thumb = illustration.with_view_mode(ViewMode::Thumbnail);
        assert_eq!(thumb.cols(), 10);
        assert!(thumb.card_w() < illustration.card_w(), "thumbnail cards are smaller");

        let list = illustration.with_view_mode(ViewMode::List);
        assert_eq!(list.cols(), 1);
        assert_eq!(list.card_h(), LIST_ROW_H);
        assert!((list.card_w() - (GRID_RIGHT - MARGIN_X)).abs() < 0.01,
            "a List row spans the whole content band");
        assert!(list.grid_pitch() < illustration.grid_pitch(),
            "a List row carries its own text, so no caption band is reserved under it");

        // Episodes keep their four still columns whatever the poster-wall mode says.
        for mode in [ViewMode::List, ViewMode::Illustration, ViewMode::Card, ViewMode::Thumbnail] {
            assert_eq!(illustration.with_episodes(true).with_view_mode(mode).cols(), 4);
        }
        let card = illustration.with_view_mode(ViewMode::Card);
        assert_eq!(card.cols(), 6, "a Card wall keeps the illustration's six columns");
        assert!(card.view_mode.captions() && !illustration.view_mode.captions(), "only a card names its art");
    }

    #[test]
    fn the_view_mode_chip_cycles_through_all_four_modes() {
        assert_eq!(ViewMode::Illustration.next(), ViewMode::Card);
        assert_eq!(ViewMode::Card.next(), ViewMode::Thumbnail);
        assert_eq!(ViewMode::Thumbnail.next(), ViewMode::List);
        assert_eq!(ViewMode::List.next(), ViewMode::Illustration);
        for mode in [ViewMode::List, ViewMode::Illustration, ViewMode::Card, ViewMode::Thumbnail] {
            assert_eq!(ViewMode::from_code(mode.code()), mode);
        }
        assert_eq!(ViewMode::from_code(255), ViewMode::Illustration,
            "an unknown stored code falls back to the default");
    }
}
