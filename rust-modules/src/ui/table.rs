//! ui/table.rs — a reusable, animated list/table widget (Apple-TV "settings" look).
//!
//! A single selectable list built from `Section`s of `Row`s. The focused row is drawn as a
//! light rounded "pill" that SLIDES between rows (a spring on its y), rows scroll with a spring
//! when they overflow the frame, and everything is drawn through a `Painter` so the owner can
//! fade/translate the whole thing in (the open animation). It knows nothing about playback or
//! metadata: the caller builds the sections, drives selection, and reads `sel` back — so the
//! same widget serves the in-player track menu and the Settings, Privacy and Legal surfaces.
#![allow(dead_code)]
use crate::ui::label::{HAlign, Label, VAlign};
use crate::ui::theme;
use crate::ui::{Painter, Rect, Spring};
use std::ffi::CString;

/// small trailing chip on a row (audio-description, forced, SDH, …)
pub enum Badge {
    Ad,
    Forced,
    Sdh,
    Cc,
    Text(String),
}
impl Badge {
    pub(crate) fn text(&self) -> &str {
        match self {
            Badge::Ad => crate::i18n::msg::widgets_badge_ad(),
            Badge::Forced => crate::i18n::msg::widgets_badge_forced(),
            Badge::Sdh => crate::i18n::msg::widgets_badge_sdh(),
            Badge::Cc => crate::i18n::msg::widgets_badge_cc(),
            Badge::Text(s) => s.as_str(),
        }
    }
}

pub struct Row {
    pub label: String,
    pub detail: String, // optional sub-line ("" = none)
    pub badges: Vec<Badge>,
    pub checked: bool, // shows the leading checkmark (the ACTIVE item)
    /// A **switch** rather than a choice: `Some(on)` states itself as the word `On`/`Off` at the
    /// row's TRAILING edge — never as a mark in the leading column. A mark says where you are, a
    /// word says what is set, and no row is allowed to say both; the on/off PAIR of marks this once
    /// drew (a ring, ticked when on) is gone from the design system, assets and all.
    pub toggle: Option<bool>,
    /// Any other trailing read-out, in the same slot and the same voice as [`Row::toggle`]'s
    /// `On`/`Off` — a row whose value is a word rather than a state ("English", "Title"). Wins over
    /// `toggle` if both are somehow set.
    pub value: Option<String>,
    /// Quieten the read-out a further step (the value is context rather than the point).
    pub value_dim: bool,
    /// THE trailing accessory icon slot (an SVG asset, never a font glyph): the drill-in
    /// chevron (via the [`Row::chevron`] sugar) or e.g. the sort menu's direction chevron.
    pub ticon: Option<crate::ui::icons::Icon>,
    /// Reserve [`Self::ticon`]'s column even when this row draws no icon — see [`Row::ticon_slot`].
    pub ticon_slot: bool,
    /// See [`Row::status`]: a semantic dot drawn before the read-out.
    pub status: bool,
    /// THE leading accessory icon — the SAME column the [`Row::checked`] checkmark occupies, for
    /// lists whose rows are ACTIONS rather than a picker's options (the item context menu's
    /// `[icon] [label]` rows). `checked` wins the slot when both are set: a picker's active mark is
    /// state, an action glyph is only decoration.
    pub licon: Option<crate::ui::icons::Icon>,
    pub dim: bool, // render dimmer (unavailable / de-emphasised)
    /// A **non-selectable hairline** that groups the rows above it from the rows below (the item
    /// menu's navigation-vs-state divider). It occupies a global row index like any other row, but
    /// [`TableView::move_sel`] steps OVER it, [`TableView::hit_row`] refuses it, and
    /// [`TableView::set_sections`] never lands the selection on one — so a caller can never focus
    /// a line that does nothing. (A second `Section` cannot do this job: a headerless section adds
    /// vertical air but draws no rule, because the hairline rides the section HEADER.)
    pub sep: bool,
    /// The row's action is **destructive** — it ends or removes something (Sign out, Remove from
    /// Deck). Semantics only, never drawn: it exists so a menu never OPENS with its focus on one
    /// ([`TableView::opening_row`]). A stray OK on a freshly opened menu must be harmless; the row
    /// stays one press away, it is simply never where focus starts.
    pub destructive: bool,
}
impl Row {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            detail: String::new(),
            badges: Vec::new(),
            checked: false,
            toggle: None,
            value: None,
            value_dim: false,
            ticon: None,
            ticon_slot: false,
            status: false,
            licon: None,
            dim: false,
            sep: false,
            destructive: false,
        }
    }
    /// The grouping hairline — a row that draws a rule and cannot be focused.
    pub fn separator() -> Self {
        Self {
            sep: true,
            ..Self::new("")
        }
    }
    pub fn checked(mut self, v: bool) -> Self {
        self.checked = v;
        self
    }
    /// Mark this row a SWITCH at the given state — see [`Row::toggle`].
    pub fn toggle(mut self, on: bool) -> Self {
        self.toggle = Some(on);
        self
    }
    /// Give this row a trailing read-out — see [`Row::value`].
    pub fn value(mut self, v: impl Into<String>) -> Self {
        self.value = Some(v.into());
        self
    }
    /// Quieten the read-out a step — see [`Row::value_dim`].
    pub fn value_dim(mut self, v: bool) -> Self {
        self.value_dim = v;
        self
    }
    /// The word this row's trailing slot shows, if any: an explicit [`Row::value`], else a switch's
    /// `On`/`Off`. ONE resolver, so the two can never both be drawn.
    fn readout(&self) -> Option<&str> {
        match (&self.value, self.toggle) {
            (Some(v), _) => Some(v.as_str()),
            (None, Some(on)) => Some(if on { crate::i18n::msg::widgets_toggle_on() } else { crate::i18n::msg::widgets_toggle_off() }),
            (None, None) => None,
        }
    }
    pub fn detail(mut self, d: impl Into<String>) -> Self {
        self.detail = d.into();
        self
    }
    pub fn badge(mut self, b: Badge) -> Self {
        self.badges.push(b);
        self
    }
    /// sugar: the "›" drill-in affordance is just the Chevron icon in the trailing slot
    pub fn chevron(mut self, v: bool) -> Self {
        if v {
            self.ticon = Some(crate::ui::icons::Icon::Chevron);
        }
        self
    }
    /// **This row opens its own value in place** rather than leading somewhere: a picker's row,
    /// drawn with the mockup's `▾`. `ChevronDown` is deliberately not `Chevron`, so
    /// [`TableView::row_opens`] keeps saying `false` for it: RIGHT must not navigate into a picker
    /// that OK is what opens.
    pub fn opens_in_place(mut self) -> Self {
        self.ticon = Some(crate::ui::icons::Icon::ChevronDown);
        self
    }
    /// **A status dot before the read-out**, for a value that states a state rather than a choice
    /// (the mockup puts one beside a connected server's name).
    pub fn status(mut self, on: bool) -> Self {
        self.status = on;
        self
    }
    /// **Hold the trailing accessory's column open on a row that draws none.**
    ///
    /// For a list where only SOME rows go somewhere: without it the read-out beside the chevron
    /// shifts right on every row that has none, so a column of years reads as ragged text instead
    /// of a column you can compare down. The design states it as a reserved 26px slot at
    /// `opacity:0` (`Person Screen.dc.html`: "the column is reserved on every row so the year
    /// column stays on one guide"). Ignored when a `ticon` is actually set.
    pub fn ticon_slot(mut self, v: bool) -> Self {
        self.ticon_slot = v;
        self
    }
    pub fn ticon(mut self, i: crate::ui::icons::Icon) -> Self {
        self.ticon = Some(i);
        self
    }
    pub fn licon(mut self, i: crate::ui::icons::Icon) -> Self {
        self.licon = Some(i);
        self
    }
    pub fn dim(mut self, v: bool) -> Self {
        self.dim = v;
        self
    }
    /// Mark the row's action destructive — see [`Row::destructive`].
    pub fn destructive(mut self, v: bool) -> Self {
        self.destructive = v;
        self
    }
    /// `tall` is the TABLE's two-line measure — see [`TableView::tall_rows`]. A row cannot answer
    /// this alone: 92 and 98 are both correct, and which one applies is a property of the LIST.
    fn height_in(&self, tall: f32) -> f32 {
        if self.sep {
            SEP_H
        } else if self.detail.is_empty() {
            ROW_H
        } else {
            tall
        }
    }
}

pub struct Section {
    pub header: String, // "" = no header row
    /// Right-aligned accessory on the HEADER line — a second fact about the group, one rung down
    /// and in the header's own dim ink ("Dolby Atmos"; the Sources list's owner handle beside a
    /// machine name). It is the last run on that line and is **elided** to [`ACCESSORY_W`], so a
    /// long owner handle truncates on a character instead of colliding with the header or
    /// widening the panel — the rows below it are never touched.
    pub accessory: String,
    /// Dim the WHOLE group — header, accessory and every row — at one alpha.
    ///
    /// Deliberately not [`Row::dim`] applied row by row: a row's dim is an ink role, and the state
    /// this expresses (an unreachable server, still granted and still pinned) is a fact about the
    /// GROUP, whose header would otherwise stay the brightest thing in the panel. One alpha over
    /// the lot is also what keeps a dimmed row's own read-out ("On") legible as itself: nothing was
    /// unpinned, so nothing may read as off.
    pub dim: bool,
    pub rows: Vec<Row>,
}
impl Section {
    pub fn new(header: impl Into<String>) -> Self {
        Self {
            header: header.into(),
            accessory: String::new(),
            dim: false,
            rows: Vec::new(),
        }
    }
    pub fn accessory(mut self, a: impl Into<String>) -> Self {
        self.accessory = a.into();
        self
    }
    /// Dim the whole group at [`GROUP_DIM_A`] — see [`Section::dim`].
    pub fn dim(mut self, v: bool) -> Self {
        self.dim = v;
        self
    }
    pub fn row(mut self, r: Row) -> Self {
        self.rows.push(r);
        self
    }
}

/// A [`Row::separator`]'s row height. The hairline sits on its centre line, so this IS the gap
/// between the two groups it divides — a gap between stacked blocks comes from a `space` rung, so
/// it is the rung, not a hand-tuned number.
const SEP_H: f32 = theme::space::MD;
/// The list's own vertical padding — air above the first row, air below the last.
/// [`TableView::update`] subtracts it from the frame height it is given, so a caller never derives
/// this number itself. It USED to be something every popover screen subtracted by hand
/// (`panel_h - 40.0`), which is exactly the footgun this constant's own doc used to warn about and
/// which half the callers fell into anyway — passing the raw frame height straight through, so the
/// scroll clamp thought the viewport was `PAD_V` taller than it is and stopped short of the true
/// bottom. Settings ▸ Privacy & data's *Delete all local data* row (last in its list) was the
/// reported case; `legal.rs`, `onboard.rs` and both of `consent.rs`'s tables had the identical bug.
pub const PAD_V: f32 = TOP_PAD + BOT_PAD;
/// A plain row (label only) — mockup rowBase padding 13 + 34px label.
///
/// `pub` for the same caller shape [`CONTENT_X`] is: a block that draws ROWS of its own on the
/// app's ground rather than mounting a [`TableView`] (`screens::search::render`'s `recents` — its rows are the
/// user's own words and have to stay editable in place). It re-derived this and the four constants
/// below from the mockup, so a row-height change here silently misaligned that block while both
/// modules' own tests stayed green.
pub const ROW_H: f32 = 60.0;
const ROW_H_TALL: f32 = 92.0; // a row that carries a detail sub-line (title HEADLINE + detail CAPTION)
/// **A CATALOG list's two-line row: 98, against a settings table's 92** — see
/// [`TableView::tall_rows`].
///
/// It arrived as the height of a row carrying a leading 54x81 POSTER, a slot this widget briefly
/// grew for a catalog list and no longer has: the canvas retired the chip the next day ("a
/// poster at that size is a grey rectangle 222 times over") in favour of one large preview beside
/// the list. The chip went with it rather than being kept as a variant nobody draws — it is not an
/// answer waiting for its next caller, it is one that was measured and rejected. The taller ROW
/// survives it, because that was never about the poster: it is what a `BODY` title over a
/// `CAPTION` sub-line wants when the list IS the screen.
pub const ROW_H_ART: f32 = 98.0;
const ROW_SUB_GAP: f32 = 15.0; // title baseline → detail cap-top, in a two-line row
/// Panel header ("AUDIO"/"SUBTITLES", a server over its libraries). 58px in BOTH size classes and
/// whatever the header's own size — the band is fixed so a size change cannot reflow a panel.
/// `pub` for the [`ROW_H`] caller shape.
pub const HDR_H: f32 = 58.0;
/// Measure a [`Section::accessory`] is elided to. It is the LAST run on the header line, so it is
/// the one that gives way: a 34-character owner handle truncates on a character and the library
/// names underneath keep their full width.
const ACCESSORY_W: f32 = 320.0;
/// The alpha a [`Section::dim`]med group is drawn at — the same weight an unreachable tab pill
/// takes, applied once over header and rows together.
const GROUP_DIM_A: f32 = 0.52;
const DIV_H: f32 = 24.0; // gap + hairline between sections
/// The list's own air above its first row. `pub` because a panel that stacks something ABOVE the
/// list (the Sources panel's level band) has to subtract it to put the SEAM on the space scale —
/// otherwise the two paddings add and the gap lands between rungs.
pub const TOP_PAD: f32 = 20.0;
pub const BOT_PAD: f32 = 20.0;
/// Distance from a table frame's top edge to the cap-top of its first section label.
///
/// Route screens use this to align that label with the narrative title in the neighbouring
/// column.  Keeping the relationship here means a future table-padding retune cannot silently
/// break every two-column screen.
pub const FIRST_HEADER_CAP_OFFSET: f32 = TOP_PAD + HEADER_CAP_INSET;
const HEADER_CAP_INSET: f32 = 8.0;
/// Pill (row) inset from the panel's left/right. `pub` for the [`ROW_H`] caller shape.
/// **The card grid's own geometry** — the Settings page's, measured off the redesign mockup's DOM
/// at 1920x1080 (`tests/screenshots` compares its captures to it).
///
/// Opt-in and OFF everywhere else. The app's couch ladder draws a row title at HEADLINE 32 and its
/// sub-line at CAPTION 24 because a television is read from three metres; the mockup's own comp is
/// set at 17 and 14, so this pack carries its numbers for the ONE page that is held against it
/// pixel for pixel. A table without a pack keeps the ladder, the app's card tokens and the couch
/// floor.
#[derive(Clone, Copy, Debug)]
pub struct CardGrid {
    /// Frame gutter, the gap between columns, the gap between bands, and one card's height.
    pub side: f32,
    pub col_gap: f32,
    pub row_gap: f32,
    pub row_h: f32,
    /// The card's radius and its inner padding (`.set-row { border-radius:18px; padding:20px 24px }`).
    pub rad: f32,
    pub pad: f32,
    /// The list's own air above the first band, and the band a group header occupies — which the
    /// reference splits as 8px of margin above its 18px label and 12 below it — and the gap between
    /// groups. `28` between groups and `38` for a header reproduce the mockup's own pitch: a group's
    /// first card lands 18px under its label and the next label 42px under a card's plate.
    pub top_pad: f32,
    pub header_h: f32,
    pub div_h: f32,
    /// The header label's own offset inside its band (the reference's 8px margin).
    pub header_inset: f32,
    /// Resting plate and its hairline, then the focused plate and its ring — and the scale the
    /// reference's `.is-focused` transform applies about the card's own centre.
    pub fill: [f32; 4],
    pub ring: [f32; 4],
    pub focus_fill: [f32; 4],
    pub focus_ring: [f32; 4],
    pub focus_scale: f32,
    /// The status dot's diameter (`.sv .dot { width:9px }`).
    pub dot_w: f32,
    /// The group header: `.set-group { font:800 13px; letter-spacing:.2em }` in the reference's gold.
    pub header_sz: std::os::raw::c_int,
    pub header_ink: [f32; 4],
    /// The face that size is set in: the comp asks **800**, which is the ExtraBold cut, not the
    /// interface's 700 and certainly not the 400 a bare `Label` gives.
    pub header_role: crate::text::FontRole,
    /// The card's sub-line face: `.sv span` is 500, one rung under the 400 the app's body runs.
    pub detail_role: crate::text::FontRole,
    /// The card's three runs: title, sub-line and read-out.
    pub title_sz: std::os::raw::c_int,
    pub title_ink: [f32; 4],
    pub detail_sz: std::os::raw::c_int,
    pub detail_ink: [f32; 4],
    pub value_sz: std::os::raw::c_int,
    pub value_ink: [f32; 4],
}

pub const SIDE: f32 = 12.0;
const CONTENT_PAD: f32 = 20.0; // text/check padding inside the pill (mockup rowBase 13px 20px)
/// Where a row's own content starts, measured from the panel's left edge. Exposed so a panel that
/// draws chrome ABOVE the list (the Sources panel's level pills) can start it on the same line the
/// rows do, instead of re-deriving two private constants and drifting from them.
pub const CONTENT_X: f32 = SIDE + CONTENT_PAD;
const CHECK_W: f32 = 32.0; // leading check column
const GAP: f32 = 16.0; // check→label gap
/// Focused-row pill corner radius. `pub` for the [`ROW_H`] caller shape.
pub const PILL_RAD: f32 = 18.0;
/// Air above and below a card (issue #415): two cards must read as two plates, which a contiguous
/// band of rows cannot.
const CARD_GAP: f32 = 10.0;
/// A card's corner radius, a touch rounder than the capsule since it now has its own edge.
const CARD_RAD: f32 = 20.0;
/// The card's own edge weight (idle and focused alike).
const CARD_RING_W: f32 = 1.0;
/// The status dot's diameter and its gap to the read-out, the mockup's 9px at this ramp.
const STATUS_DOT_W: f32 = 10.0;
const STATUS_DOT_GAP: f32 = 10.0;
/// Weight of the focused card's wash: a tint of the chrome's tone, not the solid capsule.
const CARD_FOCUS_A: f32 = 0.24;
/// Pill inset from the row's top/bottom. `pub` for the [`ROW_H`] caller shape.
pub const PILL_INSET: f32 = 3.0;
const PANEL_BG: [f32; 4] = theme::SURFACE_PANEL; // opaque panel colour — fade masks + badge knockout
/// Air between two chips of one right-aligned badge run (a subtitle row's `FORCED` + `SDH`).
const BADGE_GAP: f32 = 10.0;
const ACCESSORY_GAP: f32 = 14.0;
/// The empty band under a row's lowest ink, which every row kind leaves: a plain row's label is
/// centred in `ROW_H` with 13px under it, and a two-line row's centred pair leaves ~12.
const ROW_INK_PAD: f32 = 12.0;
/// A section header's ink ends at its CAPTION caps below `HEADER_CAP_INSET`.
const HDR_INK_PAD: f32 = HDR_H - HEADER_CAP_INSET - theme::size::CAPTION as f32;

/// The bottom-edge fade shared by rows and headers ([`TableView::bottom_edge_alpha`]): opaque
/// while `ink_bot` has `pad + BOT_PAD` of viewport below it, transparent once the edge reaches it.
fn edge_alpha(ink_bot: f32, vis_bot: f32, pad: f32) -> f32 {
    ((vis_bot - ink_bot) / (pad + BOT_PAD)).clamp(0.0, 1.0)
}

/// A row's two text columns as [`TableView::row_columns`] resolves them: the primary label's (and
/// its sub-line's) width, and the trailing value's, which the value is elided to.
/// The share of a row's text span the primary label is guaranteed (up to its natural width)
/// when a trailing value does not fit beside it — see [`TableView::row_columns`].
const LABEL_SHARE: f32 = 0.6;
/// The label's measured width is hugged with this factor (the text-fit tests' own 2% headroom,
/// `fontcov::advances::HEADROOM`, plus a hair) so the label it keeps is truly whole on the set.
const LABEL_HUG_MARGIN: f32 = 1.025;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RowColumns {
    pub label_w: f32,
    pub value_w: f32,
}
const ACCESSORY_ICON_W: f32 = 26.0;
/// The trailing read-out's WEIGHT: `size::LABEL` **bold**, which is what the `Butaca Design
/// System`'s `TableView` authors it as (`var(--font-weight-bold) var(--size-label)`) and what its
/// prose says in words. The product drew it regular until 2026-08-21 — a rung below the row's
/// HEADLINE label in size, a step behind it in ink, AND a weight lighter, which is three
/// de-emphases stacked on the one run that answers the row's question. The read-out is not a
/// caption of the label; it is the value, and it has to hold its own beside the badge run next to
/// it. The step back is the INK's alone.
///
/// ONE constant, because the three calls at the draw site have to agree: the cap band the run is
/// centred on, the advance width it adds to `trailing`, and the paint. Bold glyphs are WIDER than
/// their regular twins, so measuring on one flag and painting on the other under-counts `trailing`
/// — and `trailing` is the LABEL's elision budget (`text_w` below), so the label would be elided
/// as though the read-out were narrower than it is and run right into it. The BADGE run is not at
/// risk: it is placed outside the read-out, while the complete trailing-width calculation
/// reserves both runs before measuring the label.
const VALUE_BOLD: std::os::raw::c_int = 1;

pub struct TableView {
    pub sections: Vec<Section>,
    pub sel: i32, // global index across all sections' rows (headers are not selectable)
    /// Does the LIST hold focus? `false` draws no selection pill at all — the "nothing selected"
    /// mode this widget did not have.
    ///
    /// It exists for a panel with a control OUTSIDE the list (the Sources panel's Browse / On Home
    /// segments): while focus is up there, a table that always paints its selection puts a second
    /// accent capsule on screen, and the two are indistinguishable. `sel` is REMEMBERED across the
    /// trip — you come back to the row you left, so this suppresses the pill rather than clearing
    /// the selection.
    ///
    /// Defaults to `true`, so every panel whose list is the only focusable thing is unchanged.
    pub list_focused: bool,
    /// compact size class: BODY regular row LABELS instead of the default HEADLINE bold (the small
    /// account popover; HEADLINE-bold rows overwhelmed a 440px panel of one-word actions). Set it
    /// on every ACTION menu — the item context menu, account, more, and the library sort/filter/
    /// genre menus all do; only a PICKER of title+detail rows stays on the default.
    ///
    /// It no longer affects HEADERS: those are CAPS at CAPTION in both classes, because the caps
    /// are what make a header a label and a size that varied could tie with its own rows.
    pub compact: bool,
    /// **A row-label size override** — `None` keeps the class ladder ([`Self::compact`] chooses
    /// BODY or HEADLINE). Settings asks for TITLE: its rows are the page's only content and the
    /// owner wants them a step up.
    label_size: Option<std::os::raw::c_int>,
    /// Whether [`Self::label_size`] is bold; the Settings picker options read regular like
    /// their option row.
    label_bold: bool,
    /// see [`TableView::tall_rows`]
    tall: bool,
    /// How many cells one VISUAL row holds — 1 (the default) is the classic list every other
    /// caller draws. `2` pairs consecutive rows into two columns inside each `Section`, which is
    /// what Settings' root asks for (#297). Rows keep their reading order: the element index is
    /// still row-major, so an owner's action vector, its focus keys and its pointer stops are the
    /// same list either way; only the geometry changes.
    cols: usize,
    /// **Every row is its own card** (issue #415, the settings root): a plate lifted off the panel
    /// with its own edge, and a focus wash instead of the solid capsule. Off by default — a menu,
    /// a picker and a library list are one list on the panel, which is what a card would break.
    cards: bool,
    /// The measured geometry this grid wears, when its page is held against the mockup (see
    /// [`CardGrid`]). `None` keeps the app's couch ladder and card tokens.
    grid: Option<CardGrid>,
    /// Semantic ink for section labels. Ambient routes can raise this role for contrast without
    /// replacing the shared table header renderer or changing row/detail hierarchy.
    pub header_ink: [f32; 4],
    /// **Draw the leading column as RADIO buttons** (2026-12-14, Settings' centered selector):
    /// every row wears an empty ring and the active one a filled accent dot, so a one-of-many
    /// choice says so before you move. Off by default: a menu keeps its check mark.
    radio: bool,
    // the highlight pill's top and bottom edges spring INDEPENDENTLY (content coords), so moving
    // to a taller/shorter row morphs the pill smoothly instead of snapping its height.
    hl_top: Spring,
    hl_bot: Spring,
    scroll: Spring,
}
impl TableView {
    pub(crate) const MOTION_SHAPE: &'static str = "TableViewMotion{sel:i32,list_focused:bool,compact:bool,tall:bool,header_ink:[f32;4],hl_top:Spring{pos:f32,vel:f32},hl_bot:Spring{pos:f32,vel:f32},scroll:Spring{pos:f32,vel:f32}}";

    /// The owner records its row data separately. These fields determine layout, the selected
    /// face and subsequent motion; no text/texture cache or renderer pointer is traversed.
    pub(crate) fn write_motion(&self, c: &mut crate::ui::machine::Canon) {
        let Self { sections: _, sel, list_focused, compact, label_size: _, label_bold: _, tall, cols: _, cards: _, grid: _, header_ink, radio: _, hl_top, hl_bot, scroll } = self;
        c.u32(*sel as u32).bool(*list_focused).bool(*compact).bool(*tall);
        for component in header_ink { c.f32(*component); }
        for spring in [hl_top, hl_bot, scroll] { c.f32(spring.pos).f32(spring.vel); }
    }

    /// See [`TableView::radio`].
    pub fn radio(&mut self, v: bool) {
        self.radio = v;
    }

    #[cfg(test)]
    pub fn is_radio(&self) -> bool {
        self.radio
    }

    /// **Two-line rows at the CATALOG measure (98) rather than the settings one (92).**
    ///
    /// Opt-in per table, because both are right: a settings row is a line of chrome in a panel, and
    /// a row in a list that IS the screen carries a `BODY` title
    /// over a `CAPTION` sub-line and wants the air. The canvas states 98 for that list and 92 is
    /// what every other table here has always drawn.
    pub fn tall_rows(&mut self, v: bool) {
        self.tall = v;
    }
    fn tall_row_h(&self) -> f32 {
        if let Some(g) = self.grid {
            return g.row_h;
        }
        if self.tall {
            ROW_H_ART
        } else {
            ROW_H_TALL
        }
    }

    /// **Pair consecutive rows into `cols` columns**, a grid inside every section's row block.
    ///
    /// One component, not a Settings-only copy: the cells are the same pills, the same ink and
    /// the same focus face, and `draw`, `hit_row`, `row_frame`, the pill and the focus walk all
    /// read this one field. Section headers still span the full frame. `1` restores the list.
    pub fn grid(&mut self, cols: usize) {
        self.cols = cols.max(1);
    }

    /// **Draw every row as its own card** (issue #415: Ajustes like the redesign mockup). The plate
    /// is lifted off the panel and rimmed, the focused one wears a wash of the chrome's tone, and
    /// the label keeps reading ink instead of flipping to the near-black of the solid capsule.
    ///
    /// Opt-in per table, because the other tables here are lists: a popover's actions, a picker's
    /// levels and a library's entries read as one column on one ground, and a plate per row would
    /// turn each of them into a stack of unrelated boxes.
    pub fn cards(&mut self, on: bool) {
        self.cards = on;
    }

    /// Wear a measured card-grid geometry (see [`CardGrid`]). Implies [`Self::cards`]: a grid of
    /// plates is what the pack describes.
    pub fn card_grid(&mut self, grid: CardGrid) {
        self.cards = true;
        self.grid = Some(grid);
    }

    /// The measured pack, when this table has one (the column count is [`Self::cols`]).
    pub(crate) fn card_grid_metrics(&self) -> Option<CardGrid> {
        self.grid
    }

    pub(crate) fn cols(&self) -> usize {
        self.cols.max(1)
    }

    /// One cell's width inside a `frame_w`-wide table. `frame_w` for the classic list (the gutter
    /// is `2 * SIDE` in both shapes, so `1` column is the width every caller always had).
    pub(crate) fn cell_width(&self, frame_w: f32) -> f32 {
        let cols = self.cols() as f32;
        let (side, gap) = match self.grid {
            Some(g) => (g.side, g.col_gap),
            None => (SIDE, theme::space::MD),
        };
        ((frame_w - 2.0 * side - (cols - 1.0) * gap) / cols).max(0.0)
    }

    /// The width to hand [`Self::row_columns`]/[`Self::label_width`] for one cell — the row's TEXT
    /// budget, which is not the pill's rect: the classic table has always measured against the
    /// whole frame (the `SIDE` gutters included), and a grid keeps that relationship by handing a
    /// cell's width with the gutters it excludes added back. Keeping the two apart is what stops a
    /// grid retune from silently shrinking every single-column list's labels.
    pub(crate) fn cell_budget_w(&self, frame_w: f32) -> f32 {
        if self.cols() == 1 {
            frame_w
        } else {
            self.cell_width(frame_w) + 2.0 * SIDE
        }
    }

    /// Cell `col`'s left edge inside `frame` — the one formula the draw, the hit test and the
    /// focus projection share.
    fn cell_x(&self, frame: Rect, col: usize) -> f32 {
        let (side, gap) = match self.grid {
            Some(g) => (g.side, g.col_gap),
            None => (SIDE, theme::space::MD),
        };
        frame.x + side + col as f32 * (self.cell_width(frame.w) + gap)
    }

    /// Which column global row `target` occupies (row-major, restarting at 0 in each section).
    fn col_of(&self, target: i32) -> usize {
        let cols = self.cols();
        let mut n = 0i32;
        for sec in &self.sections {
            for i in 0..sec.rows.len() {
                if n == target {
                    return i % cols;
                }
                n += 1;
            }
        }
        0
    }

    /// Every cell of a grid table as `(visual band, column, global row index)`, bands numbered
    /// monotonically across sections (so the first band of the next section really is the next
    /// band). Separators are skipped. `ui::geom::Table`'s grid walk is the only caller.
    pub(crate) fn grid_cells(&self) -> Vec<(usize, usize, i32)> {
        let cols = self.cols();
        let mut out = Vec::new();
        let mut band = 0usize;
        let mut gi = 0i32;
        for sec in &self.sections {
            for (i, row) in sec.rows.iter().enumerate() {
                if !row.sep {
                    out.push((band + i / cols, i % cols, gi));
                }
                gi += 1;
            }
            band += sec.rows.len().div_ceil(cols);
        }
        out
    }
    pub const fn new() -> Self {
        Self {
            sections: Vec::new(),
            sel: 0,
            list_focused: true,
            compact: false,
            label_size: None,
            label_bold: true,
            tall: false,
            cols: 1,
            cards: false,
            grid: None,
            header_ink: theme::TEXT_TERTIARY,
            radio: false,
            hl_top: Spring::at(0.0),
            hl_bot: Spring::at(0.0),
            scroll: Spring::at(0.0),
        }
    }

    /// The row under the pointer in a `frame`-anchored draw (screen coords), or None — popover
    /// click support (hover→focus, click→commit) shares the draw's own layout walk.
    /// **Where row `i` is on screen** — the exact inverse of [`Self::hit_row`], walked the same
    /// way so the two can never disagree about a row's band.
    ///
    /// It exists for `ui::popover::Opener`: a context menu anchors beside the element it was opened
    /// from, and a caller that measured that band itself would be a second layout of this widget.
    /// Answers `None` for a header, a hairline, or a row scrolled out of the frame — all three are
    /// cases where there is nothing on screen to anchor to.
    pub fn row_rect(&self, frame: Rect, i: i32) -> Option<Rect> {
        self.row_frame(frame, i)
            .filter(|r| r.y + r.h > frame.y && r.y < frame.y + frame.h)
    }

    /// Row `i`'s frame under the live scroll WHETHER OR NOT it is inside the viewport — the one
    /// walk [`row_rect`](Self::row_rect), [`hit_row`](Self::hit_row) and `ui::geom::Table::place`
    /// share (spec §7.1). `None` for a header index, a separator, or an index out of range.
    pub fn row_frame(&self, frame: Rect, i: i32) -> Option<Rect> {
        let top0 = frame.y + self.pads().0;
        let scroll = self.scroll.pos;
        let mut out = None;
        self.walk(|cy, gi, _, col| {
            if gi != i || gi < 0 || self.rows_at(gi).sep {
                return;
            }
            let sy = top0 + cy - scroll;
            let h = self.rows_at(gi).height_in(self.tall_row_h());
            out = Some(Rect::new(self.cell_x(frame, col), sy, self.cell_width(frame.w), h));
        });
        out
    }

    /// The next SELECTABLE row from `i` in direction `delta` (−1/+1; 0 answers `i` itself if
    /// selectable), stepping over separators as `move_sel` does; `None` at the ends.
    pub fn next_selectable(&self, i: i32, delta: i32) -> Option<i32> {
        let n = self.n_rows();
        if n == 0 || i < 0 || i >= n {
            return None;
        }
        if delta == 0 {
            return (!self.rows_at(i).sep).then_some(i);
        }
        let mut j = i + delta;
        while j >= 0 && j < n {
            if !self.rows_at(j).sep {
                return Some(j);
            }
            j += delta;
        }
        None
    }

    /// The nearest selectable row to `i` (what `set_sections` and `move_sel` settle on).
    pub fn settle(&self, i: i32) -> i32 {
        self.settle_sel(i)
    }
    pub fn hit_row(&self, frame: Rect, mx: f32, my: f32) -> Option<i32> {
        if !frame.contains(mx, my) {
            return None;
        }
        let top0 = frame.y + self.pads().0;
        let scroll = self.scroll.pos;
        let mut hit = None;
        self.walk(|cy, gi, _, col| {
            if gi < 0 || self.rows_at(gi).sep {
                return; // headers and grouping hairlines are not click targets
            }
            let sy = top0 + cy - scroll;
            let x = self.cell_x(frame, col);
            let w = self.cell_width(frame.w);
            if my >= sy
                && my <= sy + self.rows_at(gi).height_in(self.tall_row_h())
                && mx >= x
                && mx <= x + w
            {
                hit = Some(gi);
            }
        });
        hit
    }

    /// replace the contents and re-anchor selection. `slide=false` snaps the pill to the new
    /// selection (use when the whole list changed, e.g. Audio↔Subtitles); `true` lets it glide.
    /// The scroll goes back to the top only when the selection moved: the same row again is a list
    /// that was re-read in place, and [`Self::update`] keeps that row in view from where it is.
    pub fn set_sections(&mut self, sections: Vec<Section>, sel: i32, slide: bool) {
        let was = self.sel;
        self.sections = sections;
        let n = self.n_rows();
        self.sel = if n == 0 { 0 } else { self.settle_sel(sel) };
        if !slide {
            let top = self.row_top(self.sel);
            self.hl_top.jump(top + PILL_INSET);
            self.hl_bot
                .jump(top + self.row_height(self.sel) - PILL_INSET);
            if self.sel != was {
                self.scroll.jump(0.0);
            }
        }
    }

    /// **Open** a menu on `sections`: [`Self::set_sections`] with the selection on
    /// [`Self::opening_row`] and the pill snapped there. Every menu that has no prior selection to
    /// restore opens through this, so none can open with its focus on a destructive action.
    pub fn open_sections(&mut self, sections: Vec<Section>) {
        self.sections = sections;
        let sel = self.opening_row();
        let sections = std::mem::take(&mut self.sections);
        self.set_sections(sections, sel, false);
    }

    /// Where a menu's focus STARTS: the first selectable row that is not [`Row::destructive`]; the
    /// first selectable row when every row is destructive (the menu still has to focus something,
    /// and then the one action on offer is the one asked for); `0` for an empty table.
    pub fn opening_row(&self) -> i32 {
        let n = self.n_rows();
        let selectable = || (0..n).filter(|&i| !self.rows_at(i).sep);
        selectable()
            .find(|&i| !self.rows_at(i).destructive)
            .or_else(|| selectable().next())
            .unwrap_or(0)
    }

    pub fn n_rows(&self) -> i32 {
        self.sections.iter().map(|s| s.rows.len()).sum::<usize>() as i32
    }

    /// The LAST **selectable** row's global index, or `None` for a table with none.
    ///
    /// Not `n_rows() - 1`: [`Row::separator`] rows occupy an index but cannot be landed on, so on
    /// a list that ends in one the last index is a row the selection can never reach. The route
    /// family's "DOWN off the last row enters the action band" rule
    /// ([`crate::ui::route_screen`]'s rule 2) is graded against this, so the band stays reachable
    /// whatever the list ends with.
    pub fn last_row(&self) -> Option<i32> {
        (0..self.n_rows()).rev().find(|&i| !self.rows_at(i).sep)
    }

    /// Is the selection on the last selectable row? — rule 2's own predicate.
    pub fn at_last_row(&self) -> bool {
        self.last_row() == Some(self.sel)
    }

    /// Does the row at `i` OPEN something — i.e. does it wear the drill-in chevron?
    ///
    /// The route family's rule 8 (RIGHT enters nested content) is a statement about the chevron a
    /// row already draws, so it is read off that rather than kept as a second per-screen list that
    /// can drift from what is painted. A toggle row, which changes a value in place, answers
    /// `false`, and RIGHT does nothing on it.
    pub fn row_opens(&self, i: i32) -> bool {
        i >= 0
            && i < self.n_rows()
            && matches!(self.rows_at(i).ticon, Some(crate::ui::icons::Icon::Chevron))
    }

    /// the full drawn height of the content (headers + rows + top/bottom padding) — the owner
    /// sizes its panel to this (clamped) so the panel hugs the list, tvOS-style.
    pub fn measured_height(&self) -> f32 {
        if self.n_rows() == 0 {
            return 120.0;
        }
        let (top_pad, _, _) = self.pads();
        self.content_h() + top_pad + BOT_PAD
    }

    /// Intrinsic panel width for complete labels at the table's own typography. Action menus
    /// use this before placing their panel, rather than sizing it for one English label.
    pub(crate) fn measured_width(&self, measure: &dyn crate::ui::machine::Measure) -> f32 {
        let (size, bold) = self.label_style();
        let mut width: f32 = 0.0;
        for section in &self.sections {
            if !section.header.is_empty() {
                let header = measure.width_str(&crate::i18n::uppercase(&section.header), theme::size::CAPTION, false);
                let accessory = if section.accessory.is_empty() { 0.0 } else {
                    GAP + measure.width_str(&section.accessory, theme::size::MICRO, false).min(ACCESSORY_W)
                };
                width = width.max(2.0 * CONTENT_X + header + accessory);
            }
            for row in section.rows.iter().filter(|row| !row.sep) {
                let label = measure.width_str(&row.label, size, bold);
                let detail = measure.width_str(&row.detail, theme::size::CAPTION, false);
                width = width.max(2.0 * CONTENT_X + CHECK_W + GAP
                    + label.max(detail) + Self::trailing_width(row, measure));
            }
        }
        width.ceil()
    }

    /// Every row label or sub-line that a `frame_w`-wide panel would end in an ellipsis, with
    /// `headroom` of each row's label budget to spare — for the per-language text-fit tests, which
    /// measure with the device's own advances (`fontcov::advances::ShippedMeasure`).
    #[cfg(test)]
    pub(crate) fn elided_rows(&self, frame_w: f32, measure: &dyn crate::ui::machine::Measure, headroom: f32) -> Vec<String> {
        let (size, bold) = self.label_style();
        let mut out = Vec::new();
        for row in self.sections.iter().flat_map(|s| s.rows.iter()).filter(|r| !r.sep) {
            let budget = self.label_width(row, self.cell_budget_w(frame_w), measure) * headroom;
            for (text, size, bold) in [(&row.label, size, bold), (&row.detail, theme::size::CAPTION, false)] {
                let w = measure.width_str(text, size, bold);
                if w > budget {
                    out.push(format!("{text:?} is {w:.0}px in a {budget:.0}px column"));
                }
            }
        }
        out
    }

    fn label_style(&self) -> (std::os::raw::c_int, bool) {
        if let Some(size) = self.label_size { (size, self.label_bold) }
        else if self.compact { (theme::size::BODY, false) } else { (theme::size::HEADLINE, true) }
    }

    /// Set the row-label size class. `None` goes back to the table's own ladder.
    pub(crate) fn label_size(&mut self, size: Option<std::os::raw::c_int>) {
        self.label_size = size;
        self.label_bold = true;
    }

    /// Set the row-label size class in the regular weight (the Settings picker options).
    pub(crate) fn label_size_regular(&mut self, size: Option<std::os::raw::c_int>) {
        self.label_size = size;
        self.label_bold = false;
    }

    fn trailing_width(row: &Row, measure: &dyn crate::ui::machine::Measure) -> f32 {
        let mut width = if row.ticon.is_some() || row.ticon_slot {
            ACCESSORY_ICON_W + ACCESSORY_GAP
        } else { 0.0 };
        if !row.badges.is_empty() {
            width += row.badges.iter().map(|badge| crate::ui::widgets::badge_w(badge.text(), None, measure)).sum::<f32>()
                + BADGE_GAP * (row.badges.len() - 1) as f32 + ACCESSORY_GAP;
        }
        if let Some(value) = row.readout() {
            width += measure.width_str(value, theme::size::LABEL, VALUE_BOLD != 0) + ACCESSORY_GAP;
        }
        width
    }

    /// The same label budget used by rendering and intrinsic-width checks. `frame_w` is the width
    /// of the ROW's own box: the table's frame for a one-column list, one CELL's width for a grid
    /// (the draw passes `cell_width`).
    pub(crate) fn label_width(&self, row: &Row, frame_w: f32, measure: &dyn crate::ui::machine::Measure) -> f32 {
        self.row_columns(row, frame_w, measure).label_w
    }

    /// A row's label and trailing-value columns, resolved by priority — content hugging and
    /// compression resistance, measured rather than assumed from English lengths.
    ///
    /// When both runs fit, the value takes its natural width and the label (with its sub-line)
    /// every pixel left, as it always did. When they do not, the LABEL is the primary read: it
    /// keeps its natural width up to [`LABEL_SHARE`] of the row's text span, and the value gives
    /// way first, elided to what is left. The label only yields below its natural width once it
    /// alone would take more than that share — and then the value still keeps the rest.
    pub(crate) fn row_columns(&self, row: &Row, frame_w: f32, measure: &dyn crate::ui::machine::Measure) -> RowColumns {
        let fixed = Self::trailing_width(row, measure) - Self::value_slot(row, measure);
        let span = (frame_w - 2.0 * CONTENT_X - CHECK_W - GAP - fixed).max(0.0);
        let Some(value) = row.readout() else {
            return RowColumns { label_w: span, value_w: 0.0 };
        };
        let value_nat = measure.width_str(value, theme::size::LABEL, VALUE_BOLD != 0);
        let (size, bold) = self.label_style();
        // hugged with a margin: a measure models whole-pixel advances but not the device's
        // kerning/hinting, so a label kept at exactly its measured width can still elide on the set
        let label_nat = (measure.width_str(&row.label, size, bold) * LABEL_HUG_MARGIN).ceil();
        let slot = value_nat + ACCESSORY_GAP;
        if label_nat + slot <= span {
            return RowColumns { label_w: span - slot, value_w: value_nat };
        }
        let label_w = (span - slot).max(label_nat.min(span * LABEL_SHARE));
        RowColumns { label_w, value_w: (span - label_w - ACCESSORY_GAP).max(0.0) }
    }

    /// The trailing value's natural slot (run + its gap), `0` for a row without one.
    fn value_slot(row: &Row, measure: &dyn crate::ui::machine::Measure) -> f32 {
        row.readout().map_or(0.0, |v| measure.width_str(v, theme::size::LABEL, VALUE_BOLD != 0) + ACCESSORY_GAP)
    }

    /// How opaque a row spanning `y..y + h` is drawn at the viewport's bottom edge `vis_bot`.
    ///
    /// The draw hard-clips to its frame, and at the TOP that is right (a row scrolling away under
    /// the crumb band). At the BOTTOM it cut the next row mid-glyph wherever the frame happened to
    /// end — the Settings column at the safe area, a popover at its height cap. So a row fades as
    /// the edge climbs from the list's own bottom air ([`BOT_PAD`]) up through its empty lower
    /// band ([`ROW_INK_PAD`]), and is fully transparent by the time the edge reaches its ink: the
    /// scissor only ever cuts padding or nothing visible. A row resting with the list's bottom
    /// air below it — where the last row settles — is whole.
    pub(crate) fn bottom_edge_alpha(&self, y: f32, h: f32, vis_bot: f32) -> f32 {
        edge_alpha(y + h - ROW_INK_PAD, vis_bot, ROW_INK_PAD)
    }

    /// The nearest **selectable** row to `i`: `i` itself when it is one, else the first non-separator
    /// after it, else the last one before it — so selection cannot come to rest on a grouping
    /// hairline, whoever set it. The one exception is a list that is ALL separators, which has no
    /// selectable row to offer and gets `i` back; that is degenerate rather than defended against
    /// (nothing can commit — `on_ok` reads no action off a hairline — and nothing panics).
    fn settle_sel(&self, i: i32) -> i32 {
        let n = self.n_rows();
        if n == 0 {
            return 0;
        }
        let i = i.clamp(0, n - 1);
        if !self.rows_at(i).sep {
            return i;
        }
        (i + 1..n)
            .find(|&j| !self.rows_at(j).sep)
            .or_else(|| (0..i).rev().find(|&j| !self.rows_at(j).sep))
            .unwrap_or(i)
    }

    /// Move the selection `delta` **selectable** rows: a separator is skipped rather than landed on,
    /// so one DOWN across the item menu's divider lands on the first state action, not on the rule.
    /// A step that would run off either end is dropped (the selection stays put), matching the old
    /// clamp.
    pub fn move_sel(&mut self, delta: i32) {
        let n = self.n_rows();
        if n == 0 {
            return;
        }
        let step = if delta < 0 { -1 } else { 1 };
        let mut cur = self.settle_sel(self.sel);
        for _ in 0..delta.abs() {
            let mut j = cur + step;
            while j >= 0 && j < n && self.rows_at(j).sep {
                j += step;
            }
            if j < 0 || j >= n {
                break;
            }
            cur = j;
        }
        self.sel = cur;
    }

    /// walk the visual layout top-to-bottom, invoking
    /// `f(content_y, global_row_index_or_-1, sec, column)` once per header (gi = -1, column 0) and
    /// once per ROW CELL (gi >= 0). Rows of one visual band share a `content_y`; the band is as
    /// tall as its tallest cell, so a [ROW_H] beside a two-line [ROW_H_TALL] cannot overlap the
    /// next band. With one column this is the walk this widget always had. Cheap; the lists are
    /// short.
    /// The air above the first band, and the two band heights a group boundary occupies.
    fn pads(&self) -> (f32, f32, f32) {
        match self.grid {
            Some(g) => (g.top_pad, g.header_h, g.div_h),
            None => (TOP_PAD, HDR_H, DIV_H),
        }
    }

    fn walk(&self, mut f: impl FnMut(f32, i32, usize, usize)) {
        let cols = self.cols();
        let (_, hdr_h, div_h) = self.pads();
        let mut y = 0.0f32;
        let mut gi = 0i32;
        for (si, sec) in self.sections.iter().enumerate() {
            if si > 0 {
                y += div_h;
            }
            if !sec.header.is_empty() {
                f(y, -1, si, 0);
                y += hdr_h;
            }
            let mut i = 0;
            while i < sec.rows.len() {
                let band = (0..cols)
                    .filter_map(|c| sec.rows.get(i + c))
                    .map(|row| row.height_in(self.tall_row_h()))
                    .fold(0.0f32, f32::max);
                for c in 0..cols {
                    if sec.rows.get(i + c).is_some() {
                        f(y, gi, si, c);
                        gi += 1;
                    }
                }
                y += band;
                i += cols;
            }
        }
    }

    fn row_top(&self, target: i32) -> f32 {
        let mut out = 0.0;
        self.walk(|y, gi, _, _| {
            if gi == target {
                out = y;
            }
        });
        out
    }
    fn row_height(&self, target: i32) -> f32 {
        let mut n = 0i32;
        for sec in &self.sections {
            for row in &sec.rows {
                if n == target {
                    return row.height_in(self.tall_row_h());
                }
                n += 1;
            }
        }
        ROW_H
    }
    fn content_h(&self) -> f32 {
        let cols = self.cols();
        let (_, hdr_h, div_h) = self.pads();
        let mut y = 0.0f32;
        for (si, sec) in self.sections.iter().enumerate() {
            if si > 0 {
                y += div_h;
            }
            if !sec.header.is_empty() {
                y += hdr_h;
            }
            let mut i = 0;
            while i < sec.rows.len() {
                // one visual band is as tall as its tallest cell
                y += (0..cols)
                    .filter_map(|c| sec.rows.get(i + c))
                    .map(|row| row.height_in(self.tall_row_h()))
                    .fold(0.0f32, f32::max);
                i += cols;
            }
        }
        y
    }

    /// `frame_h` is the SAME rect height passed to [`Self::draw`]/[`Self::hit_row`] — this
    /// function subtracts [`PAD_V`] itself, so a caller must not subtract it a second time.
    pub fn update(&mut self, dt: f32, frame_h: f32) {
        if self.n_rows() == 0 {
            return;
        }
        let visible_h = (frame_h - PAD_V).max(0.0);
        let top = self.row_top(self.sel);
        let rh = self.row_height(self.sel);
        // top and bottom edges spring independently → the pill stretches/morphs between rows
        self.hl_top.step(top + PILL_INSET, 360.0, dt);
        self.hl_bot.step(top + rh - PILL_INSET, 360.0, dt);
        // keep the selection (plus a row of context) inside the viewport
        let content_h = self.content_h();
        let max_scroll = (content_h - visible_h).max(0.0);
        let mut sc = self.scroll.pos;
        if top - rh < sc {
            sc = top - rh;
        }
        if top + 2.0 * rh > sc + visible_h {
            sc = top + 2.0 * rh - visible_h;
        }
        sc = sc.clamp(0.0, max_scroll);
        self.scroll.step(sc, 300.0, dt);
    }

    /// The highlight springs as `(top position, top velocity, bottom position, bottom velocity)`.
    /// Test-only: screens need to prove they actually advance the shared table motion without
    /// exposing its implementation as product API.
    #[cfg(test)]
    pub(crate) fn highlight_motion(&self) -> (f32, f32, f32, f32) {
        (
            self.hl_top.pos,
            self.hl_top.vel,
            self.hl_bot.pos,
            self.hl_bot.vel,
        )
    }

    /// The scroll spring's live position, in content coordinates.
    ///
    /// It was `#[cfg(test)]` — the tests are still its main reader, for the reason below — until a
    /// caller needed to draw a SCROLL RAIL beside the list. A rail is the one
    /// thing outside this widget that has to know where the scroll actually is; everything else it
    /// exposes is about rows.
    ///
    /// For tests: this is what a regression on the `update(dt, frame_h)` contract shows up as
    /// first — the pill motion test cannot see it, since a 2-row list never scrolls.
    pub(crate) fn scroll_pos(&self) -> f32 {
        self.scroll.pos
    }

    pub fn draw(&self, p: Painter, frame: Rect, measure: &dyn crate::ui::machine::Measure) {
        // **The lit row is the chrome's one tone.** It was `ACCENT` — the warm off-white of the old
        // mockup — which is why every menu's hover still read #FFCEA3 after the palette moved
        // (the owner's 2026-11-10 pass: "el hover del menú ... debería tener #7373CB").
        // **The second comp's focus plate is white at 16%** (`.sm-server.is-focused`, and the same
        // weight on its cards), not the violet `#7373cb` the app lit its menus with. One token for
        // every table in the app: a menu, a picker and a list all light the same way.
        // On a page the plate also wears the accent's edge (#629), like every focused control.
        self.draw_with_selection(p, frame, measure, theme::ROW_FOCUS_FILL, true);
    }

    /// The same table over a playing film: the focused row is the plate alone, with no coloured edge
    /// on a moving picture.
    pub(crate) fn draw_over_video(&self, p: Painter, frame: Rect, measure: &dyn crate::ui::machine::Measure) {
        self.draw_with_selection(p, frame, measure, theme::ROW_FOCUS_FILL, false);
    }

    fn draw_with_selection(
        &self,
        p: Painter,
        frame: Rect,
        measure: &dyn crate::ui::machine::Measure,
        selection_fill: [f32; 4],
        edge: bool,
    ) {
        if self.n_rows() == 0 {
            Label::new(
                crate::i18n::msg::widgets_tracks_empty_c().as_ptr(),
                theme::size::BODY,
                theme::TEXT_TERTIARY,
            )
            .h(HAlign::Center)
            .draw(p, frame);
            return;
        }
        // Hard-clip everything below to the panel frame: the list overflows, so a partial edge row is
        // cut cleanly at the frame instead of poking over the video / control buttons — and, unlike the
        // old fade masks, a tall two-line edge row is cut uniformly (the fade left its title bright but
        // faded its detail line, which read as a broken clip). Released at the end of this fn.
        p.clip(frame);
        let top0 = frame.y + self.pads().0;
        let scroll = self.scroll.pos;
        let vis_top = frame.y;
        let vis_bot = frame.y + frame.h;

        let white = theme::TEXT_PRIMARY;
        let dimc = theme::TEXT_TERTIARY; // was #8a8a8e; unified onto the tertiary grey
        // Ink over the SOLID capsule is near-black; over a card's wash it is the reading ink,
        // which is the whole point of the wash (the label stays legible on a dark plate).
        let ink = if self.cards {
            theme::TEXT_PRIMARY
        } else {
            crate::ui::ACCENT_INK
        };
        let cards = self.cards;
        // **The measured pack, or the app's own numbers.** Every expression below reads one of
        // these, so a table either wears the mockup's geometry in full or the couch ladder in full
        // — there is no half-dressed state to reason about.
        let pack = self.grid;
        let pad = pack.map_or(CONTENT_PAD, |g| g.pad);
        let row_gap = pack.map_or(CARD_GAP, |g| g.row_gap);
        let card_rad = pack.map_or(CARD_RAD, |g| g.rad);
        let card_fill = pack.map_or(theme::TABLE_CARD_FILL, |g| g.fill);
        let card_ring = pack.map_or(theme::HAIRLINE, |g| g.ring);
        let focus_fill = pack.map_or_else(|| theme::with_a(selection_fill, CARD_FOCUS_A), |g| g.focus_fill);
        let focus_ring = pack.map_or(theme::TABLE_CARD_RING, |g| g.focus_ring);
        let dot_w = pack.map_or(STATUS_DOT_W, |g| g.dot_w);
        let cell_w = self.cell_width(frame.w);
        let cell_text_w = self.cell_budget_w(frame.w);

        // ---- sliding pill (under the rows) — warm off-white; top/bottom edges morph independently ----
        // It follows its GROUP's dim: the focused row of an unreachable server must not be the one
        // bright thing in a panel that is telling you the server is unreachable.
        let py0 = top0 + self.hl_top.pos - scroll;
        let py1 = top0 + self.hl_bot.pos - scroll;
        // The pill is the selected CELL: a grid changes its x with the column (the y edges still
        // morph between bands), because a capsule spanning both columns would say the whole row
        // is one control.
        let pill = Rect::new(
            self.cell_x(frame, self.col_of(self.sel)),
            py0,
            cell_w,
            (py1 - py0).max(1.0),
        );
        // The mockup's focused CARD: a wash of the chrome's lit tone under the row plus a thin
        // border on the same tone, not the near-white accent capsule the app used to paint. The
        // caller's `selection_fill` still decides WHERE the pill is (and every non-settings table
        // keeps its own), but a settings grid passes the lit tone and the ink stays readable.
        if self.list_focused && pill.y + pill.h > vis_top && pill.y < vis_bot {
            let gp = self.group_painter(p, self.section_of_row(self.sel));
            if self.cards {
                // The mockup's focused card: a wash of the chrome's tone plus a ring on the same
                // tone, riding the SAME springs as the old capsule, so focus still travels between
                // cells and morphs between row heights. The caller's `selection_fill` decides the
                // wash's family, and the ink on top stays the reading ink.
                let card = Rect::new(
                    pill.x,
                    pill.y + row_gap * 0.5,
                    pill.w,
                    (pill.h - row_gap).max(1.0),
                );
                // `.set-row.is-focused { transform: scale(1.012) }` — the plate and its ring grow
                // about the card's own centre, which is what makes the focused card read as lifted.
                let card = match pack {
                    Some(g) => card.scaled(g.focus_scale),
                    None => card,
                };
                // The caller's fill is the family's LIT tone; over a card it is worn as a tint,
                // so the label on top keeps reading ink.
                gp.rrect(card, card_rad, card_rad, focus_fill);
                gp.rring(card, card_rad, CARD_RING_W, focus_ring);
            } else {
                gp.rrect(pill, PILL_RAD, PILL_RAD, selection_fill);
                if edge {
                    gp.rring(pill, PILL_RAD, theme::CONTROL_FOCUS_W, theme::control_focus_ring());
                }
            }
        }

        // ---- headers + rows ----
        self.walk(|cy, gi, si, col| {
            // ONE alpha over the whole group (see `Section::dim`) — pushed here, at the top of the
            // walk, so header, accessory, rows, marks and read-outs can never dim out of step.
            let p = self.group_painter(p, si);
            let sy = top0 + cy - scroll;
            // A header spans the frame; a row cell owns its column's box (identical to the
            // whole frame when there is one column). Every row-local expression below hangs off
            // these two, which is what keeps the grid from growing a second layout.
            let cell_x = self.cell_x(frame, col);
            let content_x = cell_x + pad;
            let text_right = cell_x + cell_w - pad;
            if gi == -1 {
                // panel/section header (+ hairline divider above later sections); scissor-clipped to `frame`
                if sy + HDR_H > vis_top && sy < vis_bot {
                    // fades out at the bottom edge before its caps are cut (`bottom_edge_alpha`)
                    let p = p.alpha(edge_alpha(sy + HDR_H - HDR_INK_PAD, vis_bot, HDR_INK_PAD));
                    let sec = &self.sections[si];
                    let (hx, hw) = match pack {
                        // The comp puts a group label flush with the card's own left edge; the
                        // rows' inner padding is the CARD's, and a label wearing it reads indented.
                        Some(g) => (frame.x + g.side, frame.w - 2.0 * g.side),
                        None => (frame.x + SIDE + CONTENT_PAD, frame.w - 2.0 * (SIDE + CONTENT_PAD)),
                    };
                    let hair_x = hx;
                    let hair_w = hw;
                    // No hairline between groups: the mockup separates them with the spaced-caps
                    // label and its own air, which is what keeps the settings grid reading as
                    // cards rather than as a ruled form. (`hair_x`/`hair_w` stay because the
                    // header band below is aligned to them.)
                    // **CAPS at CAPTION, one size in BOTH size classes.** The caps are what make a
                    // header read as a label rather than as a row, which is why the size stops
                    // varying: at HEADLINE — what the non-compact class used to draw — a header
                    // ties with or outweighs the rows it heads, and on the Sources panel (a
                    // two-line picker, so non-compact) that put the machine names on screen bigger
                    // than the libraries they name. Design system, `TableView.prompt.md`.
                    //
                    // `to_uppercase`, not `to_ascii_uppercase`: a header is a machine name or a
                    // library name and can be any script — the share measured here is Cyrillic.
                    let hsz = pack.map_or(theme::size::CAPTION, |g| g.header_sz);
                    let cap_y = sy + pack.map_or(HEADER_CAP_INSET, |g| g.header_inset);
                    let (cap_top, baseline) = crate::text::text_cap_band(hsz, 0);
                    let header_band = Rect::new(
                        hair_x,
                        cap_y,
                        hair_w,
                        baseline - cap_top,
                    );
                    if let Ok(cs) = CString::new(spaced_caps(&sec.header)) {
                        let header_ink = pack.map_or(theme::CHROME_LIT, |g| g.header_ink);
                        let mut lab = Label::new(cs.as_ptr(), hsz, header_ink).v(VAlign::CapTop);
                        if let Some(g) = pack {
                            lab = lab.face(g.header_role);
                        }
                        lab.draw(p, header_band);
                    }
                    // trailing accessory, one rung down and on the header's own baseline. Elided,
                    // because it is the run that gives way (see `Section::accessory`).
                    if !sec.accessory.is_empty() {
                        // MICRO, a rung below the header: "the header names the group, the
                        // accessory only qualifies it, so it never ties with the header"
                        // (`TableView.prompt.md`). At CAPTION the two were the same size and a
                        // owner handle read as loud as the machine it hangs off.
                        let asz = theme::size::MICRO;
                        let a = crate::text::elide_by(&sec.accessory, ACCESSORY_W, false, |t| {
                            measure.width_str(t, asz, false)
                        });
                        if let Ok(ac) = CString::new(a) {
                            Label::new(ac.as_ptr(), asz, self.header_ink)
                                .h(HAlign::Right)
                                .v(VAlign::Baseline)
                                .draw(p, header_band);
                        }
                    }
                }
                return;
            }
            let row = self.rows_at(gi);
            let h = row.height_in(self.tall_row_h());
            if sy + h < vis_top || sy > vis_bot {
                return; // fully scrolled out; a partial edge row is drawn and scissor-clipped to `frame`
            }
            // …and at the BOTTOM edge it is faded out before the scissor can reach its ink
            let edge = self.bottom_edge_alpha(sy, h, vis_bot);
            if edge <= 0.0 {
                return;
            }
            let p = p.alpha(edge);
            if row.sep {
                // grouping hairline, on the row's centre line and inset to the label column so it
                // reads as a divider between groups rather than a full-bleed panel rule
                p.rect(
                    Rect::new(
                        content_x,
                        sy + h * 0.5 - 1.0,
                        (text_right - content_x).max(0.0),
                        2.0,
                    ),
                    0.0,
                    theme::HAIRLINE,
                    theme::HAIRLINE,
                    0.0,
                );
                return;
            }
            // **The card itself** (issue #415): one plate per cell, inset vertically so
            // consecutive cards leave air between them — a contiguous band is what makes a list
            // read as a form rather than as a grid of objects.
            if self.cards {
                let card = Rect::new(cell_x, sy + row_gap * 0.5, cell_w, (h - row_gap).max(1.0));
                p.rrect(card, card_rad, card_rad, card_fill);
                p.rring(card, card_rad, CARD_RING_W, card_ring);
            }
            // **`list_focused` gates the INK, not just the pill.** `ink` is near-black and is only
            // legible ON the accent pill; suppressing the pill while still flipping the ink drew
            // black-on-panel rows, which is what the owner saw the moment focus moved to the
            // Sources panel's level pills. The two are one decision and are read from one flag.
            let focused = gi == self.sel && self.list_focused;
            let base = if focused {
                ink
            } else if row.dim {
                dimc
            } else if row.destructive {
                theme::DANGER_TEXT
            } else {
                white
            };
            let row_bg = if !focused {
                if cards { theme::TABLE_CARD_FILL } else { PANEL_BG }
            } else if cards {
                // a badge knocked out of the focused card gets the wash's flattened colour
                theme::mix(theme::TABLE_CARD_FILL, theme::FOCUS_PLATE, 0.5)
            } else {
                theme::FOCUS_PLATE
            };
            let cyc = sy + h * 0.5; // row vertical center

            // Leading column (SVG): the PICKER's tick, or an ACTION's glyph — one or the other, and
            // never a switch. A mark here says WHERE YOU ARE; what a row is SET to is a word at the
            // trailing edge (below), and no row is allowed to say both.
            let label_x = content_x + CHECK_W + GAP;
            if self.radio {
                let d = 26.0f32;
                let ring = Rect::new(content_x + (CHECK_W - d) * 0.5, cyc - d * 0.5, d, d);
                let rim = if row.checked { theme::accent() } else { theme::with_a(base, 0.55) };
                p.rring(ring, d * 0.5, 2.5, rim);
                if row.checked {
                    let dot = 12.0f32;
                    let r = Rect::new(ring.x + (d - dot) * 0.5, ring.y + (d - dot) * 0.5, dot, dot);
                    p.rrect(r, dot * 0.5, dot * 0.5, theme::accent());
                }
            }
            let lead = if self.radio {
                None
            } else if row.checked {
                Some(crate::ui::icons::Icon::Check)
            } else {
                row.licon
            };
            if let Some(li) = lead {
                let cs = 26.0f32;
                let cr = Rect::new(content_x + (CHECK_W - cs) * 0.5, cyc - cs * 0.5, cs, cs);
                // The ACTIVE option's tick is the accent's ink at rest (2026-12-14): selection is
                // violet, focus is the lavender plate; on the plate it takes the row's own ink.
                let tick = if row.checked && !focused { theme::accent_text() } else { base };
                crate::ui::icons::draw(p, li, cr, tick);
            }
            // trailing accessory (SVG)
            let mut trailing = 0.0f32;
            if let Some(ti) = row.ticon {
                let cs = ACCESSORY_ICON_W;
                let cr = Rect::new(text_right - cs, cyc - cs * 0.5, cs, cs);
                crate::ui::icons::draw(p, ti, cr, base);
                trailing = cs + ACCESSORY_GAP;
            } else if row.ticon_slot {
                trailing = ACCESSORY_ICON_W + ACCESSORY_GAP; // reserved, drawn empty — see `Row::ticon_slot`
            }
            // PLACE 4 — the badge run, RIGHT-ALIGNED at the trailing edge and the outermost of the
            // three trailing runs (the design system's cell is a flex row whose label block takes
            // all the slack, so `badge` — written last — is flush right, with the read-out beside
            // it). It was drawn INLINE, starting at the label's own drawn right edge, which gave a
            // chip the design pins flush a per-ROW x: a column of resolution classes, or of
            // FORCED/SDH/codec tags, landed wherever each label happened to end, so the panel read
            // as ragged text rather than as a column you can compare straight down.
            //
            // Centred on the ROW BOX (`cyc`), not on the title's cap band: the chip is a sibling of
            // the whole label block, so on a two-line row it sits level with the pair rather than
            // ~16px high, level with the first line.
            if !row.badges.is_empty() {
                let run: f32 = row
                    .badges
                    .iter()
                    .map(|b| crate::ui::widgets::badge_w(b.text(), None, measure))
                    .sum::<f32>()
                    + BADGE_GAP * (row.badges.len() - 1) as f32;
                let mut bx = text_right - trailing - run;
                for b in row.badges.iter() {
                    // the shared chip leaf in this row's contextual colours: the row's own ink for
                    // the label, the design's keyline for the ring (the pill's near-black ink over
                    // a focused row, where a 55%-white stroke would vanish), the row's ground
                    // knocked out of the interior
                    let sty = crate::ui::widgets::BadgeStyle::Outlined {
                        col: base,
                        border: if focused { base } else { theme::OVERLAY_BORDER },
                        bg: row_bg,
                    };
                    bx += crate::ui::widgets::badge(p, bx, cyc, b.text(), None, sty, measure) + BADGE_GAP;
                }
                trailing += run + ACCESSORY_GAP;
            }
            // Trailing VALUE — the read-out that says what this row is set to ("On"/"Off" for a
            // switch, or any word). One step behind the label in ink, so the label is what you read
            // and the value is what you check; over the focused row's near-white pill that step is
            // an alpha of the pill's own ink rather than a grey, which would go muddy on it. That
            // step is the ink's ALONE — the run itself is bold (see [`VALUE_BOLD`], which all three
            // calls below take so the measure and the paint can never be two different faces).
            // **The status dot**, before the read-out: state, not a choice (see `Row::status`).
            let dot = if row.status { dot_w + STATUS_DOT_GAP } else { 0.0 };
            if row.status {
                let cy = cyc;
                p.rect(
                    Rect::new(text_right - trailing - dot + STATUS_DOT_GAP * 0.5, cy - dot_w * 0.5, dot_w, dot_w),
                    0.0,
                    theme::STATUS_DOT,
                    theme::STATUS_DOT,
                    0.0,
                );
            }
            trailing += dot;
            if let Some(v) = row.readout() {
                let ink = match pack {
                    Some(g) if !row.dim && !row.value_dim => g.value_ink,
                    _ => row_value_ink(row, focused, cards),
                };
                // the value gives way before the label (`row_columns`): elided to its column
                let vsz = pack.map_or(theme::size::LABEL, |g| g.value_sz);
                let value_w = self.row_columns(row, cell_text_w, measure).value_w;
                let v = crate::text::elide_by(v, value_w, false, |t| {
                    measure.width_str(t, vsz, VALUE_BOLD != 0)
                });
                if let Ok(vc) = std::ffi::CString::new(v) {
                    let vy = crate::text::text_vcenter_y(vsz, VALUE_BOLD, cyc);
                    p.text(
                        vc.as_ptr(),
                        text_right - trailing,
                        vy,
                        vsz,
                        ink,
                        2,
                        VALUE_BOLD,
                    );
                }
            }
            // Single-line rows centre their label on the row by cap band. Two-line rows stack a
            // title over a detail sub-line: lay the pair out off both cap bands and centre it in the
            // tall row, with an explicit gap between the title baseline and the detail cap-top
            // (layout ≠ paint — the old fixed offsets left the two lines cramped after centring).
            let two_line = !row.detail.is_empty();
            // two-line rows follow the table's size class too (compact = BODY regular titles)
            let (tsz, tbold) = match pack {
                Some(g) => (g.title_sz, 1),
                None => {
                    let (s, b) = self.label_style();
                    (s, b as i32)
                }
            };
            let dsz = pack.map_or(theme::size::CAPTION, |g| g.detail_sz);
            let (title_y, detail_y) = if two_line {
                let (t_top, t_base) = crate::text::text_cap_band(tsz, tbold);
                let (d_top, d_base) = crate::text::text_cap_band(dsz, 0);
                let (t_cap, d_cap) = (t_base - t_top, d_base - d_top); // cap heights
                let pair_gap = ROW_SUB_GAP; // title baseline → detail cap-top
                let pair_top = sy + (h - (t_cap + pair_gap + d_cap)) * 0.5; // title cap-top
                (pair_top - t_top, pair_top + t_cap + pair_gap - d_top)
            } else {
                (0.0, 0.0) // unused single-line; Label centres the label
            };
            // PLACE 2 — the label over its optional sub-line. Compact tables read their single-line
            // labels at BODY regular.
            let (lsz, lbold) = match pack {
                Some(g) => (g.title_sz, 1),
                None => {
                    let (s, b) = self.label_style();
                    (s, b as i32)
                }
            };
            let text_w = self.label_width(row, cell_text_w, measure);
            let lbl = crate::text::elide_by(&row.label, text_w, false, |t| {
                measure.width_str(t, lsz, lbold != 0)
            });
            if let Ok(cs) = CString::new(lbl) {
                if two_line {
                    p.text(cs.as_ptr(), label_x, title_y, tsz, base, 0, tbold);
                } else {
                    let mut lab = Label::new(cs.as_ptr(), lsz, base);
                    if lbold == 1 {
                        lab = lab.bold();
                    }
                    lab.draw(p, Rect::new(label_x, sy, 0.0, h));
                }
            }
            // detail sub-line, elided (long Cyrillic descriptors would run off the edge) — to the
            // SAME right edge as the label above it, because the design system puts the pair in one
            // `flex:1` box. It used to elide against the bare row width, which was harmless only
            // while the badges sat on the title's line: right-aligned and row-centred, a chip now
            // occupies the sub-line's band too, and an unbounded sub-line would run under it.
            if !row.detail.is_empty() {
                let sub = if focused && !cards {
                    theme::ROW_VALUE_INK_ON
                } else if row.dim {
                    dimc
                } else {
                    pack.map_or(dimc, |g| g.detail_ink)
                };
                let detail = crate::text::elide_by(&row.detail, text_w, false, |t| {
                    measure.width_str(t, dsz, false)
                });
                if let Ok(cd) = CString::new(detail) {
                    match pack {
                        Some(g) => {
                            Label::new(cd.as_ptr(), dsz, sub)
                                .face(g.detail_role)
                                .v(VAlign::CapTop)
                                .draw(p, Rect::new(label_x, detail_y, text_w.max(1.0), dsz as f32 * 1.6));
                        }
                        None => {
                            p.text(cd.as_ptr(), label_x, detail_y, dsz, sub, 0, 0);
                        }
                    }
                }
            }
        });

        p.clip_clear();
    }

    /// `p`, dimmed if section `si` is — the ONE place [`Section::dim`] becomes an alpha.
    fn group_painter(&self, p: Painter, si: usize) -> Painter {
        if self.sections.get(si).is_some_and(|s| s.dim) {
            p.alpha(GROUP_DIM_A)
        } else {
            p
        }
    }

    /// Which section global row `gi` belongs to (0 when it belongs to none — an empty table).
    fn section_of_row(&self, gi: i32) -> usize {
        let mut n = 0i32;
        for (si, sec) in self.sections.iter().enumerate() {
            n += sec.rows.len() as i32;
            if gi < n {
                return si;
            }
        }
        0
    }

    /// **One row, for an in-place edit** — a read-out that changes while the list does not (the
    /// Subtitles panel's Color value), so a press re-writes that row alone instead of rebuilding
    /// every section. `None` past the end. The caller must not change the row's height class.
    pub(crate) fn row_mut(&mut self, gi: i32) -> Option<&mut Row> {
        usize::try_from(gi).ok().and_then(|gi| self.sections.iter_mut().flat_map(|s| s.rows.iter_mut()).nth(gi))
    }

    fn rows_at(&self, gi: i32) -> &Row {
        let mut n = 0i32;
        for sec in &self.sections {
            for row in &sec.rows {
                if n == gi {
                    return row;
                }
                n += 1;
            }
        }
        // unreachable for a valid gi (draw early-returns when there are no rows)
        self.sections
            .iter()
            .flat_map(|s| s.rows.iter())
            .next()
            .unwrap()
    }
}

/// The ink of a row's trailing read-out ([`Row::readout`]): one step behind the row's label, so it
/// follows the row's [`Row::dim`] as well as its own [`Row::value_dim`]. A dim row's label is
/// already [`theme::TEXT_TERTIARY`], so its read-out takes [`theme::ROW_VALUE_INK_DIM`] below
/// that; drawn at the live row's ink, a step that cannot be taken (the Timing section's Earlier at
/// its floor) still announced itself at the trailing edge. Over the focused pill a dim row's
/// read-out takes the quiet rung.
fn row_value_ink(row: &Row, focused: bool, cards: bool) -> [f32; 4] {
    if cards {
        // Over a card's wash the value keeps the resting inks, a step behind the label.
        return match (row.dim, row.value_dim) {
            (true, _) => theme::TEXT_TERTIARY,
            (false, false) => theme::TEXT_SECONDARY,
            (false, true) => theme::TEXT_TERTIARY,
        };
    }
    match (focused, row.dim, row.value_dim) {
        (true, false, false) => theme::ROW_VALUE_INK_ON,
        (true, _, _) => theme::ROW_VALUE_INK_ON_DIM,
        (false, true, _) => theme::ROW_VALUE_INK_DIM,
        (false, false, false) => theme::TEXT_SECONDARY,
        (false, false, true) => theme::TEXT_TERTIARY,
    }
}


/// A section header in the mockup's voice: upper-case with one thin space between characters, so a
/// two-word group reads as a label rather than as a row of text. Non-ASCII scripts are left alone
/// (spacing a Cyrillic or CJK run letter by letter is noise, not emphasis).
fn spaced_caps(text: &str) -> String {
    if !text.is_ascii() {
        return crate::i18n::uppercase(text);
    }
    crate::i18n::uppercase(text)
        .chars()
        .map(|c| c.to_string())
        .collect::<Vec<_>>()
        .join("\u{2009}")
}

#[cfg(test)]
mod selection_tone_tests {
    use super::*;

    /// **Every list and menu lights its row with the chrome's one tone** (issue: the menu hover
    /// still drew #FFCEA3 after the palette moved). The table's public `draw` is the path every
    /// popover takes, so pinning its fill is what keeps them from drifting back.
    #[test]
    fn the_selected_row_fill_is_the_chrome_tone() {
        assert_eq!(theme::CHROME_LIT[0], 0xaa as f32 / 255.0);
        assert_eq!(theme::CHROME_LIT[1], 0x5c as f32 / 255.0);
        assert_eq!(theme::CHROME_LIT[2], 0xc3 as f32 / 255.0);
        // The one chrome tone is the mockup's accent now.
        assert_eq!(theme::CHROME_LIT, theme::ACCENT);
    }
}

#[cfg(test)]
mod tests {
    /// **A carded table paints one plate per row, and a plain one paints none** (issue #415).
    ///
    /// The flag alone is not the gate: what makes the settings root read as a grid of objects is
    /// a rounded plate under each CELL. This counts them off the draw census, so a change that
    /// keeps the flag and drops the paint fails here.
    #[test]
    fn a_carded_table_paints_one_plate_per_row_and_a_plain_one_does_not() {
        struct Fixed;
        impl crate::ui::machine::Measure for Fixed {
            fn width(&self, text: &std::ffi::CStr, _size: i32, _bold: bool) -> f32 {
                text.to_string_lossy().chars().count() as f32 * 10.0
            }
            fn cap_h(&self, size: i32) -> f32 { size as f32 * 0.7 }
            fn line_h(&self, size: i32) -> f32 { size as f32 * 1.2 }
        }
        let frame = Rect::new(0.0, 0.0, 1400.0, 700.0);
        let mut table = TableView::new();
        table.grid(2);
        table.set_sections(
            vec![
                Section::new("A").row(Row::new("One")).row(Row::new("Two")),
                Section::new("B").row(Row::new("Three")),
            ],
            0,
            false,
        );
        // Tag 2 is `Painter::rrect`: the one primitive a plate or the focus capsule is drawn with.
        let plates = |t: &TableView| {
            crate::ui::draw_census::capture(|| {
                t.draw(crate::ui::Painter::recording(), frame, &Fixed);
            })
            .into_iter()
            .filter(|(tag, _)| *tag == 2)
            .count()
        };
        let list = plates(&table);
        table.cards(true);
        assert_eq!(
            plates(&table),
            list + 3,
            "one plate per row cell, on top of the focus capsule's own"
        );
    }

    /// **A dimmed row's read-out dims with it.** The Timing section's Earlier row at the
    /// selected kind's floor is `dim`, and its "−0.1 s" read-out was drawn at the SAME ink as the
    /// live Later row's — so the step that could not be taken still announced itself at the
    /// trailing edge. The read-out stays one step behind its label: a dim label is
    /// [`theme::TEXT_TERTIARY`], so a dim row's value sits below that.
    #[test]
    fn a_dim_rows_readout_follows_the_row_dim() {
        let live = Row::new("Later").value("+0.1 s").value_dim(true);
        let dimmed = Row::new("Earlier").value("\u{2212}0.1 s").value_dim(true).dim(true);
        assert_ne!(
            row_value_ink(&dimmed, false, false),
            row_value_ink(&live, false, false),
            "a dim row's read-out must not keep the live row's ink",
        );
        assert!(
            row_value_ink(&dimmed, false, false)[3] < theme::TEXT_TERTIARY[3],
            "a dim row's read-out sits a step behind its dim label",
        );
        // an undimmed, unquietened read-out is unchanged
        let plain = Row::new("Audio").value("English");
        assert_eq!(row_value_ink(&plain, false, false), theme::TEXT_SECONDARY);
        assert_eq!(row_value_ink(&plain, true, false), theme::ROW_VALUE_INK_ON);
        // over the focused pill a dim row's read-out takes the quiet rung
        let dim_plain = Row::new("Audio").value("English").dim(true);
        assert_eq!(row_value_ink(&dim_plain, true, false), theme::ROW_VALUE_INK_ON_DIM);
    }

    /// The focus plate is dark, so what a focused row prints beside or under its label is light
    /// (#651). It was black at .6 from the days of the near-white pill, and could not be read.
    #[test]
    fn a_focused_rows_second_ink_reads_on_the_focus_plate() {
        let ink = theme::ROW_VALUE_INK_ON;
        let seen = theme::mix(theme::FOCUS_PLATE, theme::with_a(ink, 1.0), ink[3]);
        let ratio = crate::ui::widgets::contrast(seen, theme::FOCUS_PLATE);
        assert!(ratio >= 4.5, "contrast {ratio:.2}");
    }

    #[test]
    fn table_motion_canonical_state_covers_hidden_spring_velocity_and_layout_flags() {
        fn hash(table: &super::TableView) -> u64 {
            let mut c = crate::ui::machine::Canon::new();
            table.write_motion(&mut c);
            c.finish()
        }
        let baseline = hash(&super::TableView::new());
        for field in 0..7 {
            let mut table = super::TableView::new();
            match field {
                0 => table.hl_top.vel = 1.0,
                1 => table.hl_bot.vel = 1.0,
                2 => table.scroll.vel = 1.0,
                3 => table.sel = 7,
                4 => table.list_focused = !table.list_focused,
                5 => table.compact = !table.compact,
                6 => table.tall = !table.tall,
                _ => unreachable!(),
            }
            assert_ne!(hash(&table), baseline, "field {field}");
            assert_eq!(hash(&table), hash(&table), "reading state must not advance animation");
        }
    }

    use super::*;

    /// ONE trailing read-out per row, resolved in ONE place. The rule the design system states and
    /// this widget enforces is that **a mark says where you are and a word says what is set, and no
    /// row is allowed to say both** — so a switch's state is the WORD `On`/`Off` at the trailing
    /// edge (there is no ring/ticked-ring pair any more, assets and all), a leading tick is not a
    /// read-out at all, and a row carrying both a `value` and a `toggle` draws exactly one of them.
    ///
    /// Worth pinning even though it is four lines of `match`: `library.rs`'s Sources test spells the
    /// `On`/`Off` mapping out a second time to grade the row MODEL, and this is the assertion that
    /// the copy it grades is the copy the widget actually draws.
    #[test]
    fn a_row_states_exactly_one_trailing_read_out() {
        assert_eq!(
            Row::new("Unwatched only").toggle(true).readout(),
            Some("On")
        );
        assert_eq!(
            Row::new("Unwatched only").toggle(false).readout(),
            Some("Off")
        );
        assert_eq!(Row::new("Genre").value("All").readout(), Some("All"));
        // both set: the explicit word wins and the switch's is NOT drawn beside it
        assert_eq!(
            Row::new("Genre").value("Comedy").toggle(true).readout(),
            Some("Comedy")
        );
        // a leading mark is a different column with a different job — it states no value
        assert_eq!(Row::new("English").checked(true).readout(), None);
        assert_eq!(Row::new("Chapters").readout(), None);
    }

    /// The shared table promises a travelling focus pill. A caller that changes `sel` but forgets
    /// to call `update` gets exactly the reported failure: new-row ink with the old pill, followed
    /// by a later jump. Pin both halves of the motion contract here — moving and genuinely resting.
    /// **The last SELECTABLE row is not the last index.** `route_screen`'s rule 2 (DOWN off the
    /// last row enters the action band) is graded on this, so on a list that ends in a grouping
    /// hairline — which `move_sel` can never land on — the band would be unreachable if the
    /// predicate were `sel == n_rows() - 1`.
    #[test]
    fn the_last_selectable_row_is_never_a_grouping_hairline() {
        let mut t = TableView::new();
        t.set_sections(
            vec![Section::new("S")
                .row(Row::new("a"))
                .row(Row::new("b"))
                .row(Row::separator())],
            0,
            false,
        );
        assert_eq!(t.n_rows(), 3);
        assert_eq!(t.last_row(), Some(1), "the hairline is not a landable row");
        t.sel = 1;
        assert!(t.at_last_row());
        t.sel = 0;
        assert!(!t.at_last_row());

        let empty = TableView::new();
        assert_eq!(empty.last_row(), None);
        assert!(!empty.at_last_row());
    }

    /// **A menu never opens with its focus on a destructive action.** The opening row steps over
    /// destructive rows and separators; when every row is destructive it is the first anyway.
    #[test]
    fn a_menu_opens_on_its_first_non_destructive_row() {
        let mut t = TableView::new();
        t.open_sections(vec![Section::new("S")
            .row(Row::new("Sign out").destructive(true))
            .row(Row::separator())
            .row(Row::new("Settings"))]);
        assert_eq!(t.sel, 2);
        assert_eq!(t.opening_row(), 2);

        t.open_sections(vec![Section::new("S")
            .row(Row::separator())
            .row(Row::new("Remove").destructive(true))]);
        assert_eq!(t.sel, 1, "all destructive: the first selectable row anyway");

        t.open_sections(vec![Section::new("S").row(Row::new("a")).row(Row::new("b"))]);
        assert_eq!(t.sel, 0, "an ordinary menu still opens on its first row");

        t.open_sections(Vec::new());
        assert_eq!(t.sel, 0);
    }

    /// **A row OPENS something exactly when it wears the drill-in chevron.** `route_screen`'s
    /// rule 8 is read off the painted affordance rather than kept as a second per-screen list.
    #[test]
    fn a_row_opens_something_exactly_when_it_wears_the_drill_in_chevron() {
        let mut t = TableView::new();
        t.set_sections(
            vec![Section::new("S")
                .row(Row::new("a door").chevron(true))
                .row(Row::new("a switch").toggle(true))
                .row(Row::new("a plain row"))],
            0,
            false,
        );
        assert!(t.row_opens(0));
        assert!(!t.row_opens(1), "a switch changes a value in place");
        assert!(!t.row_opens(2));
        assert!(!t.row_opens(-1), "and an out-of-range ask answers no rather than panicking");
        assert!(!t.row_opens(99));
    }

    /// **#297: the two-column grid is one component.** Cells pair up inside a section, keep the
    /// reading order, share a band's top edge, and the hit test resolves the CELL under the
    /// pointer rather than the last row of the band.
    #[test]
    fn a_two_column_grid_pairs_cells_and_hits_each_one() {
        let mut t = TableView::new();
        t.grid(2);
        t.set_sections(
            vec![Section::new("G")
                .row(Row::new("a"))
                .row(Row::new("b"))
                .row(Row::new("c"))],
            0,
            false,
        );
        let frame = Rect::new(0.0, 0.0, 1320.0, 600.0);
        let a = t.row_frame(frame, 0).expect("cell a");
        let b = t.row_frame(frame, 1).expect("cell b");
        let c = t.row_frame(frame, 2).expect("cell c");
        assert_eq!(a.y, b.y, "a pair shares one band");
        assert!(b.x > a.x + a.w, "the second column starts after the first");
        assert!(c.y > a.y, "the third row starts a new band");
        assert!((a.w - b.w).abs() < 1e-4, "both cells share one width");
        assert_eq!(a.w, t.cell_width(frame.w));
        assert_eq!(t.hit_row(frame, a.x + 4.0, a.y + 4.0), Some(0));
        assert_eq!(t.hit_row(frame, b.x + 4.0, b.y + 4.0), Some(1), "the pointer picks its own cell");
        assert_eq!(t.hit_row(frame, c.x + 4.0, c.y + 4.0), Some(2));
        // The reading order is still the element order: the grid changes geometry, not identity.
        assert_eq!(t.n_rows(), 3);
        assert_eq!(t.cols(), 2);
    }

    #[test]
    fn the_focus_pill_runs_between_rows_and_goes_quiet_at_rest() {
        let _serial = crate::testlock::serial();
        let mut t = TableView::new();
        t.set_sections(
            vec![Section::new("").row(Row::new("One")).row(Row::new("Two"))],
            0,
            false,
        );
        let start = t.highlight_motion();
        t.move_sel(1);
        t.update(1.0 / 60.0, t.measured_height());
        let running = t.highlight_motion();
        assert!(
            running.0 > start.0,
            "the pill did not leave its old row: {running:?}"
        );
        assert!(
            running.1.abs() > 0.0,
            "a travelling edge must carry velocity: {running:?}"
        );

        for _ in 0..240 {
            t.update(1.0 / 60.0, t.measured_height());
        }
        let resting = t.highlight_motion();
        let target = t.row_top(1) + PILL_INSET;
        assert!(
            (resting.0 - target).abs() < 0.01,
            "pill stopped away from row 1: {resting:?}"
        );
        assert!(
            resting.1.abs() < 0.01,
            "settled pill still reports motion: {resting:?}"
        );
    }

    /// **Regression for the Settings ▸ Privacy & data report**: "Delete all local data" (the last
    /// row) never scrolled fully into view. `update`'s `frame_h` is the SAME height passed to
    /// `draw`/`hit_row` — a caller that (wrongly) subtracted [`PAD_V`] before calling `update`, or
    /// an `update` that (wrongly) failed to subtract it internally, makes the scroll clamp believe
    /// the viewport is `PAD_V` taller than the clipped frame it is actually drawn into, so it stops
    /// short of the true bottom by exactly that amount — the last row settles PARTIALLY behind the
    /// clip. This overflows a small frame on purpose and settles on the last row.
    #[test]
    fn scrolling_to_the_last_row_reveals_it_fully_above_the_bottom_pad() {
        let _serial = crate::testlock::serial();
        let mut t = TableView::new();
        let mut sec = Section::new("S");
        for i in 0..20 {
            sec = sec.row(Row::new(format!("row {i}")));
        }
        t.set_sections(vec![sec], 0, false);
        let content_h = t.measured_height() - PAD_V;
        let frame_h = 300.0; // far shorter than the 20-row content, so this frame must scroll
        assert!(content_h > frame_h, "test needs overflowing content");

        t.move_sel(t.n_rows() - 1);
        for _ in 0..300 {
            t.update(1.0 / 60.0, frame_h);
        }

        // The frame passed to `draw` reserves TOP_PAD above row 0 and BOT_PAD below the last row —
        // so at rest the last row's bottom (`content_h`, in content coordinates) must land exactly
        // `BOT_PAD` above the clipped frame's bottom edge, not merely somewhere inside it.
        let last_row_bottom_on_screen = TOP_PAD + content_h - t.scroll_pos();
        let want = frame_h - BOT_PAD;
        assert!(
            (last_row_bottom_on_screen - want).abs() < 0.5,
            "last row settled at {last_row_bottom_on_screen}, wanted {want} \
             (frame_h={frame_h}, content_h={content_h}, scroll={})",
            t.scroll_pos()
        );
    }

    /// Changing a value rebuilds the list around the same row. It must not travel back to the top.
    #[test]
    fn a_list_rebuilt_around_the_same_row_keeps_its_scroll() {
        let _serial = crate::testlock::serial();
        let section = || (0..20).fold(Section::new("S"), |s, i| s.row(Row::new(format!("row {i}"))));
        let mut t = TableView::new();
        t.set_sections(vec![section()], 0, false);
        t.move_sel(15);
        for _ in 0..300 {
            t.update(1.0 / 60.0, 300.0);
        }
        let at = t.scroll_pos();
        assert!(at > 0.0);
        t.set_sections(vec![section()], t.sel, false);
        assert_eq!(t.scroll_pos(), at);
        t.set_sections(vec![section()], 0, false);
        assert_eq!(t.scroll_pos(), 0.0, "another row is another place");
    }

    /// Owner reports: the Settings table (issue 10) and the player's Quality popover (its last
    /// rung) ended in a row cut mid-glyph by the viewport's bottom edge. A row crossing that edge
    /// must be transparent before the edge reaches its ink, and a row resting with the list's own
    /// bottom air below it must be whole. Swept over every scroll a DOWN walk passes through, in
    /// both a Settings-sized frame and a popover-sized one, with plain and two-line rows.
    #[test]
    fn no_row_is_drawn_cut_mid_glyph_at_the_bottom_edge() {
        let _serial = crate::testlock::serial();
        for (frame_h, detail_every) in [(300.0f32, 2usize), (520.0, 3), (455.0, 0)] {
            let mut t = TableView::new();
            let mut sec = Section::new("S");
            for i in 0..18 {
                let mut row = Row::new(format!("row {i}")).value("value");
                if detail_every > 0 && i % detail_every == 0 { row = row.detail("detail"); }
                sec = sec.row(row);
            }
            t.set_sections(vec![sec, Section::new("T").row(Row::new("tail"))], 0, false);
            let frame = Rect::new(0.0, 100.0, 700.0, frame_h);
            let bottom = frame.y + frame.h;
            let mut crossed = 0;
            for step in 0..t.n_rows() {
                if step > 0 { t.move_sel(1); }
                for _ in 0..12 { t.update(1.0 / 60.0, frame_h); }
                for i in 0..t.n_rows() {
                    let Some(r) = t.row_frame(frame, i) else { continue };
                    let a = t.bottom_edge_alpha(r.y, r.h, bottom);
                    if r.y < bottom && r.y + r.h > bottom {
                        crossed += 1;
                        assert!(a == 0.0 || r.y + r.h - ROW_INK_PAD <= bottom,
                            "row {i} at {}..{} is drawn at {a} while the edge {bottom} cuts its ink", r.y, r.y + r.h);
                    }
                    if r.y + r.h + BOT_PAD <= bottom {
                        assert_eq!(a, 1.0, "row {i} resting above the bottom air is whole");
                    }
                }
            }
            assert!(crossed > 0, "the premise: rows do cross the bottom edge at {frame_h}");
        }
    }
}
