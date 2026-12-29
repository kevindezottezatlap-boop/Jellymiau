//! **The Settings page itself: ONE screen, four sections plus the rail that indexes them**
//! (owner's redesign mockup).
//!
//! It used to be a menu of four door-cards (Select server, Quick connect, Video & playback, Sign
//! out) with the playback knobs one level in, on a page of their own. The mockup draws the whole
//! thing on one page, and the rail is its spine: a 460px column down the left listing the
//! sections, with the rows of the section a viewer is in beside it. The rail is a table of
//! contents and nothing else — a stop moves the cursor to its section's first row — so it carries
//! no state of its own and the section it lights is DERIVED from the table's own selection.
//!
//! The sections are this page's real ones: see [`Group`]. The field/
//! picker machinery of the retired `screens::preferences` (the confirmed values, the
//! optimistically-flipped switches, the Force acknowledgement) is this page's own: a picker is
//! still the page's submenu over the row it edits, sliding on the family's one push spring.
//!
//! **A row is ONE triple — the row it draws, the action its press runs and the value it shows —
//! built in the order the table draws them** (the #398 fix, kept): a row's element is its
//! FLATTENED index across the sections, so the vector `activate` reads has to be in paint order.
//! Two parallel vectors is exactly how every press from the first switch down ran somebody else's
//! field. With the rail the rows are ONE column (a half-width cell elides row labels in English),
//! so `TableView::grid` still restarts at every `Section` but never opens a second cell.

use std::borrow::Cow;
use std::sync::mpsc::{self, Receiver};

use crate::route::{DirectPlayMode, Quality};
use crate::ui::decision_prompt::{DecisionPrompt, PromptStep};
use crate::ui::frame::Budget;
use crate::ui::machine::{
    Canon, Cx, Delivery, Edge, Effects, EntryId, FocusKey, Fx, GroupId, Handled, InputEvent,
    InputKind, InstanceId, Key, LogicalState, Machine, MachineId, NavOp, NavOpKind,
};
use crate::ui::route_screen::{RouteLayout, RoutePush};
use crate::ui::screen::{
    Activate, At, AxisMask, Dir, DrawFrame, EdgeRule, ElemKind, Enter, FocusSource, FocusTarget,
    Focusable, GroupKind, GroupSpec, HitSource, Hover, Link, Placed, RenderStrategy, Screen,
    ScreenEvent, Seat, Step, Stop,
};
use crate::ui::table::{CardGrid, Row, Section, TableView};
use crate::ui::table_screen::{Header, TableScreen};
use crate::ui::{theme, Painter, Rect};

use super::super::family::{table_focus, InnerHost, SettingsPage, ALERT_GROUP};
use super::super::registry::{word, AppFx, PreferenceCmd, ALERT};

/// **The rail's own focus group.** `GroupId(0)` is the table (and the open picker) in every page
/// of the family; this page's rail is the only second group it has.
const RAIL: GroupId = GroupId(1);

/// **A rail stop's element.** Above [`super::super::registry::BAND`] on purpose: a stop names no
/// row, and every consumer that reads an element as a row index guards on that bound — so a stop
/// arriving where a row was expected is inert instead of activating somebody else's field.
const RAIL_ELEM: u32 = 0x5000_0000;

/// **The Apariencia section's own focus group** (the mockup's only modelled section): four theme
/// cards, six accent discs, two segmented controls and three switches, nineteen leaves in all.
const APPEARANCE: GroupId = GroupId(3);
const APP_BASE: u32 = 0x5100_0000;
/// 4 themes + 6 accents + 3 text sizes + 3 label modes + 3 switches.
const APP_LEN: usize = 19;
/// The mockup's disc order: Jellyfin blue first, then Jellyfin purple, then the four others.
/// `theme::ACCENTS` keeps today's violet at index 0 (the unset default), so the display order is
/// this list and the selected disc is the one whose index matches `theme::accent_index()`.
const APP_ACCENTS: [u8; 6] = [1, 0, 2, 3, 4, 5];

fn app_elem(i: usize) -> u32 {
    APP_BASE + i as u32
}

fn app_index(elem: u32) -> Option<usize> {
    let i = elem.checked_sub(APP_BASE)? as usize;
    (i < APP_LEN).then_some(i)
}

pub(crate) fn rail_elem(stop: usize) -> u32 {
    RAIL_ELEM + stop as u32
}

/// The stop an element names, if it names one.
fn rail_index(elem: u32) -> Option<usize> {
    let stop = elem.checked_sub(RAIL_ELEM)? as usize;
    (stop < Group::ALL.len()).then_some(stop)
}

/// **The Settings page's own geometry, measured off the redesign mockup's DOM at 1920x1080.**
///
/// The mockup sets this page at 17/14/15.5 with a 13px gold group header, while the app's couch
/// ladder runs 32/24/26 — a television read from three metres needs the ladder, and the comp does
/// not. This page is held against the comp pixel for pixel, so it wears the comp's numbers: that
/// trade is recorded in the plan with the top bar's material, and the pack keeps it to ONE page.
///
/// The vertical rhythm is the comp's too: a group's label sits 8px into its 38px band, its first
/// card 18px under the label, consecutive cards 12 apart, and the next label 42 under a card.
fn mockup_grid() -> CardGrid {
    use crate::ui::{theme, table::CardGrid};
    CardGrid {
        side: 0.0,
        col_gap: 26.0,
        row_gap: 12.0,
        row_h: 87.0,
        rad: 18.0,
        pad: 24.0,
        top_pad: 0.0,
        header_h: 38.0,
        div_h: 28.0,
        // The comp's label box starts 8 into the band and its caps sit ~4.5 into that box, so the
        // cap-top the painter draws lands at 243 from the page's top.
        header_inset: 12.5,
        fill: theme::with_a(theme::CHROME_TEXT, 0.043),
        ring: theme::with_a(theme::CHROME_TEXT, 0.08),
        focus_fill: theme::with_a(theme::CHROME_TEXT, 0.14),
        focus_ring: theme::with_a(theme::CHROME_TEXT, 0.35),
        focus_scale: 1.012,
        dot_w: 9.0,
        header_sz: 13,
        header_ink: theme::accent_text(),
        // `.set-group` is **800** and `.set-row .sl span` is **500**: the app's ladder has neither.
        header_role: crate::text::FontRole::Avatar,
        detail_role: crate::text::FontRole::InterfaceSub,
        title_sz: 17,
        title_ink: theme::CHROME_INK,
        detail_sz: 14,
        detail_ink: theme::CHROME_MUTED,
        value_sz: 16,
        value_ink: theme::CHROME_TEXT,
    }
}

/// `.page-title { font-size:44px }` and `.page-sub { font-size:16px }` — the comp's own rungs.
const MOCKUP_TITLE_SZ: std::os::raw::c_int = 44;
const MOCKUP_COPY_SZ: std::os::raw::c_int = 16;

/// The page's recorded shape. It was `PreferencesV2` when this was *Video & playback*; the page
/// now carries the server and interface rows as well, and which page the surface's stack has at
/// its root is a different fact about the tree than it was — so the shape moves and the replay
/// fixtures are re-recorded rather than silently re-graded against a page that changed meaning.
pub(crate) const SHAPE: &str = "SettingsHomeV1{section:u8,app_scroll:u32,picker:u8,selection:u32,busy:bool,status:str,quality:u8,direct_play:u8,confirm:bool,affirm:bool,alert_scroll:u32,alert_kind:u8,values:[str]}";

/// One knob with its own picker. The variant index rides the page's logical state (`picker as
/// u8`), so a field is APPENDED and never reordered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Quality,
    DirectPlay,
    LipSync,
    UpNext,
    UpNextWindow,
    SubtitleSize,
    SubtitlePosition,
    SubtitleBackground,
    /// #370: ask or auto-skip for server-marked intro/credits segments.
    SkipMarkers,
    /// #637: how long automatic playback goes on with nobody at the remote.
    StillWatching,
}

impl Field {
    fn title(self) -> &'static str {
        match self {
            Self::Quality => crate::i18n::msg::settings_playback_quality(),
            Self::DirectPlay => crate::i18n::msg::settings_playback_direct_play(),
            Self::LipSync => crate::i18n::msg::settings_playback_lip_sync(),
            Self::UpNext => crate::i18n::msg::settings_playback_up_next(),
            Self::UpNextWindow => crate::i18n::msg::settings_playback_up_next_window(),
            Self::SubtitleSize => crate::i18n::msg::settings_playback_subtitle_size(),
            Self::SubtitlePosition => crate::i18n::msg::settings_playback_subtitle_position(),
            Self::SubtitleBackground => crate::i18n::msg::settings_playback_subtitle_background(),
            Self::SkipMarkers => crate::i18n::msg::settings_playback_skip_markers(),
            Self::StillWatching => crate::i18n::msg::settings_playback_still_watching(),
        }
    }

    /// The mockup's second line: one short sentence saying what the knob does.
    fn detail(self) -> &'static str {
        match self {
            Self::Quality => crate::i18n::msg::settings_playback_quality_detail(),
            Self::DirectPlay => crate::i18n::msg::settings_playback_direct_play_detail(),
            Self::LipSync => crate::i18n::msg::settings_playback_lip_sync_detail(),
            Self::UpNext => crate::i18n::msg::settings_playback_up_next_detail(),
            Self::UpNextWindow => crate::i18n::msg::settings_playback_up_next_window_detail(),
            Self::SubtitleSize => crate::i18n::msg::settings_playback_subtitle_size_detail(),
            Self::SubtitlePosition => crate::i18n::msg::settings_playback_subtitle_position_detail(),
            Self::SubtitleBackground => {
                crate::i18n::msg::settings_playback_subtitle_background_detail()
            }
            Self::SkipMarkers => crate::i18n::msg::settings_playback_skip_markers_detail(),
            Self::StillWatching => crate::i18n::msg::settings_playback_still_watching_detail(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Value {
    Quality(Quality),
    DirectPlay(DirectPlayMode),
    LipSync(i64),
    UpNext(crate::server::session::UpNextPolicy),
    Window(i64),
    SubtitleSize(u8),
    SubtitlePosition(u8),
    SubtitleBackground(u8),
    Markers(crate::server::session::MarkerPolicy),
    StillWatching(u8),
}

#[derive(Clone)]
enum Action {
    /// Open one of the page's own pickers.
    Open(Field),
    /// Choose one option in the open picker.
    Pick(Value),
    /// Flip the Library's Recently Added shelf in place (#297).
    /// Show or hide the library's Colecciones tab (#545).
    ToggleCollections,
    /// Walk to the server picker page.
    Servers,
    /// Close this server's session.
    SignOut,
}

struct State {
    /// The section the rail has selected (an index into `Group::ALL`), the only one the main
    /// column shows — the mockup's `sec`.
    section: u8,
    /// How far the Apariencia panel is scrolled, in pixels: the mockup's `main` is a scrolling
    /// column and its switches sit below the fold on a 1080 screen.
    app_scroll: u32,
    picker: Option<Field>,
    /// The selected row of the level focus is on: the field list, or the open picker.
    selected: i32,
    busy: bool,
    status: String,
    quality: Quality,
    direct_play: DirectPlayMode,
    values: Vec<String>,
    confirming: bool,
    affirmative: bool,
    alert_scroll: u32,
    /// Which question the page's one alert is asking ([`AlertKind`]).
    alert_kind: AlertKind,
}

/// **The two questions the Settings root can ask** before acting: forcing direct play, and —
/// since 2026-12-14 — disconnecting from the server, which used to happen on one press.
/// The centered selector's width (the canvas's 520px at 1280 wide, on the 1920 screen).
const PICKER_W: f32 = 780.0;
/// The title block above the options: the setting's name and its one-line explanation.
const PICKER_HEAD_H: f32 = 132.0;
/// The air under the last option.
const PICKER_FOOT: f32 = 28.0;
/// The options' inset from the dialog's sides.
const PICKER_INSET: f32 = 12.0;
/// The tallest the option list grows before it scrolls inside the dialog.
const PICKER_ROWS_MAX_H: f32 = 640.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum AlertKind {
    #[default]
    ForceDirectPlay,
    Disconnect,
}

impl LogicalState for State {
    fn write(&self, c: &mut Canon) {
        c.u8(self.section)
            .u32(self.app_scroll)
            .u8(self.picker.map_or(0, |p| p as u8 + 1))
            .u32(self.selected.max(0) as u32)
            .bool(self.busy)
            .str(&self.status)
            .u8(self.quality as u8)
            .u8(self.direct_play as u8)
            .bool(self.confirming)
            .bool(self.affirmative)
            .u32(self.alert_scroll)
            .u8(self.alert_kind as u8)
            .u32(self.values.len() as u32);
        for v in &self.values {
            c.str(v);
        }
    }
    fn probe(&self, out: &mut String) {
        out.push_str(&format!(
            "settings picker={:?} sel={} busy={} confirm={}",
            self.picker, self.selected, self.busy, self.confirming
        ));
    }
}

/// The Apariencia panel's measured geometry: the nineteen leaf rects and the furniture each
/// block draws around them.
#[derive(Default, Clone, Copy)]
struct AppearanceLayout {
    rects: [Rect; APP_LEN],
    title: Rect,
    theme_label: Rect,
    accent_label: Rect,
    cards: [Rect; 4],
    swatches: [Rect; 4],
    theme_names: [Rect; 4],
    theme_descs: [Rect; 4],
    accent_name: Rect,
    seg_rows: [Rect; 2],
    seg_tracks: [Rect; 2],
    toggle_rows: [Rect; 3],
    toggle_descs: [Rect; 3],
    toggle_sw: [Rect; 3],
}

enum Pending {
    Local(Receiver<bool>),
}

/// The Settings root: every group of the mockup on one page, plus the pickers its rows open.
pub(crate) struct RootPage {
    entry: EntryId,
    /// The page's own list of rows — the parent level of every picker. `pub(super)` for the
    /// family's test modules, which assert the drawn row set and measure its text fit.
    pub(super) table: TableView,
    /// The open (or leaving) picker's options.
    picker_table: TableView,
    /// The submenu push: open while a picker is, run back on close.
    submenu: RoutePush,
    /// The picker sliding back out, still drawn in the child role until `submenu` rests closed.
    leaving: Option<Field>,
    actions: Vec<Action>,
    state: State,
    parent_row: i32,
    copy: String,
    root_copy: String,
    pending: Option<Pending>,
    /// The "Show collections" switch's optimistic value until its write lands (#545). Kept
    /// outside [`State`] on purpose: this page's logical state is a recorded shape, and the
    /// setting is an install-wide preference with a process copy of its own.
    pending_collections: Option<(bool, crate::storage_worker::TypedTicket<bool>)>,
    /// Which section each ROOT row is in, in the same flat order the table draws them. Built by
    /// [`Self::rebuild`] and read by the rail's highlight: a projection of the rows, not a choice
    /// the viewer made, so it stays out of the page's recorded state (which is why the rail can
    /// land on the codebase without moving a single recorded frame's hash).
    row_groups: Vec<Group>,
    alert: DecisionPrompt,
}

impl RootPage {
    pub(crate) fn new(entry: EntryId) -> Self {
        let mut s = Self {
            entry,
            table: TableView::new(),
            picker_table: {
                let mut t = TableView::new();
                t.radio(true);
                t
            },
            submenu: RoutePush::new(),
            leaving: None,
            actions: Vec::new(),
            state: State {
                section: Group::Account.index() as u8,
                app_scroll: 0,
                picker: None,
                selected: 0,
                busy: false,
                status: String::new(),
                quality: crate::route::quality(),
                direct_play: crate::route::direct_play_mode(),
                values: Vec::new(),
                confirming: false,
                alert_kind: AlertKind::ForceDirectPlay,
                affirmative: false,
                alert_scroll: 0,
            },
            parent_row: 0,
            copy: String::new(),
            root_copy: String::new(),
            pending: None,
            pending_collections: None,
            row_groups: Vec::new(),
            alert: DecisionPrompt::new(
                ALERT_GROUP,
                ALERT,
                ALERT + 1,
                crate::i18n::msg::settings_cancel_c(),
                crate::i18n::msg::settings_playback_enable_force_c(),
            ),
        };
        s.rebuild(0);
        s
    }

    /// The page's one layout: a centred column, title block and cards in the same measure. Focus,
    /// paint and the tick's frame height all read it, so they cannot drift apart.
    pub(super) fn layout() -> RouteLayout {
        RouteLayout::settings()
    }

    /// The rail's selected section index (the mockup's `sec`), for the family's tests.
    #[cfg(test)]
    pub(super) fn section(&self) -> usize {
        self.state.section as usize
    }

    /// Switch the main column to `group`'s section and rebuild its rows, for the family's tests.
    #[cfg(test)]
    pub(super) fn show_section(&mut self, group: Group) {
        self.state.section = group.index() as u8;
        self.state.selected = 0;
        self.parent_row = 0;
        self.rebuild(0);
    }

    /// The main column's row area: under the 40px section title, down to the 40px foot.
    pub(super) fn rows_frame() -> Rect {
        let c = Self::layout().content;
        Rect::new(c.x, 246.0, c.w, 1080.0 - 246.0 - 40.0)
    }

    /// One section row's box: full content width, 110 high (a 1px hairline, 18 top, the 26/20
    /// label pair, 18 bottom), the mockup's row metrics.
    pub(super) fn row_rect(i: usize) -> Rect {
        let c = Self::layout().content;
        Rect::new(c.x, 246.0 + 110.0 * i as f32, c.w, 110.0)
    }

    /// The main column's visible box — what its scrolling content clips to.
    fn main_view() -> Rect {
        let c = Self::layout().content;
        Rect::new(c.x, c.y, c.w, 1080.0 - c.y)
    }

    /// The table focus and activation act on: the open picker's, else the page's own.
    fn active(&self) -> &TableView {
        if self.state.picker.is_some() {
            &self.picker_table
        } else {
            &self.table
        }
    }

    /// **The rail, as the engine sees it**: a column of stops down the page's left edge.
    fn rail_group(&self) -> GroupSpec {
        let n = Group::ALL.len();
        let first = RouteLayout::settings_rail_stop(0);
        let last = RouteLayout::settings_rail_stop(n - 1);
        GroupSpec {
            id: RAIL,
            kind: GroupKind::Column,
            seat: Seat::Nearest,
            reachable: AxisMask::VERTICAL,
            // LEFT on a stop is the page's way out, exactly what LEFT on a row was before the rail
            // existed. RIGHT is answered by the page itself (it jumps to the section, which a
            // geometric projection cannot do), so the engine's own answer is inert.
            edge: [
                EdgeRule::Geometric,
                EdgeRule::Geometric,
                EdgeRule::Nav(NavOpKind::Back),
                EdgeRule::Stop,
            ],
            extent: Rect::new(
                0.0,
                first.y,
                RouteLayout::SETTINGS_RAIL_W,
                last.y + last.h - first.y,
            ),
            len: n,
            elem: ElemKind::Control,
        }
    }

    /// The section on screen — what the rail lights and which panel is drawn: the rail stop under
    /// the cursor while the cursor is on the rail, Apariencia while focus is inside its controls,
    /// and otherwise the section the table's own selection sits in.
    fn active_section(&self, _focus: Option<FocusKey<u32>>) -> Option<Group> {
        Group::ALL.get(self.state.section as usize).copied()
    }

    /// The Apariencia section's focus group: its nineteen leaves, which this page places and
    /// steps itself (the layout is three rows of cards and switches, not one list).
    fn appearance_group(&self) -> GroupSpec {
        GroupSpec {
            id: APPEARANCE,
            kind: GroupKind::Free,
            seat: Seat::First,
            reachable: AxisMask::BOTH,
            edge: [EdgeRule::Stop; 4],
            extent: Self::layout().content,
            len: APP_LEN,
            elem: ElemKind::Control,
        }
    }

    /// **Apariencia's geometry**, measured off the mockup's render at 1920x1080: the 40px section
    /// title, the four theme cards (311 square, 24 apart), the six 72px accent discs, the two
    /// segmented rows and the three switches, with its own content bottom for the scroll.
    /// Pure, so the draw, the pointer hit-test and the arrows share one arrangement.
    /// **The section heading box**: 40/600 in the main column, cap-top 15px under its top pad
    /// (y=167 on a 152 content top, the reference `08-settings.png`: cap top 167, baseline 195).
    /// ONE helper for Apariencia and the six row sections, so a change to the heading moves
    /// every section's heading together instead of leaving a 3px hop between them.
    fn title_rect(c: Rect) -> Rect {
        Rect::new(c.x, c.y + 15.0, c.w, 48.0)
    }

    /// [`Self::title_rect`] over the page's own content column, for the section headings.
    pub(super) fn section_title_rect() -> Rect {
        Self::title_rect(Self::layout().content)
    }

    fn appearance_layout(c: Rect) -> AppearanceLayout {
        const CARD_GAP: f32 = 24.0;
        const CARD_W: f32 = 311.0;
        const CARD_H: f32 = 311.0;
        const DISC: f32 = 72.0;
        const DISC_GAP: f32 = 22.0;
        const SEG_GAP: f32 = 34.0;
        const SEG_H: f32 = 101.0;
        const TRACK_W: f32 = 3.0 * OPT_W + 2.0 * 8.0 + 12.0;
        const TRACK_H: f32 = 64.0;
        // "Título y año" is the longest option, and it needs air on both sides.
        const OPT_W: f32 = 180.0;
        const OPT_H: f32 = 52.0;
        const TOGGLE_H: f32 = 110.0;
        const SW_W: f32 = 84.0;
        const SW_H: f32 = 46.0;
        let mut l = AppearanceLayout::default();
        l.title = Self::title_rect(c);
        l.theme_label = Rect::new(c.x, c.y + 102.0, c.w, 24.0);
        let cards_y = c.y + 145.0;
        for k in 0..4 {
            let card = Rect::new(c.x + k as f32 * (CARD_W + CARD_GAP), cards_y, CARD_W, CARD_H);
            l.cards[k] = card;
            l.rects[k] = card;
            // 3px border + 16px padding inside the border-box card.
            l.swatches[k] = Rect::new(card.x + 19.0, card.y + 19.0, CARD_W - 38.0, 150.0);
            l.theme_names[k] = Rect::new(card.x + 19.0, c.y + 338.0, CARD_W - 38.0, 24.0);
            l.theme_descs[k] = Rect::new(card.x + 19.0, c.y + 384.0, CARD_W - 38.0, 60.0);
        }
        l.accent_label = Rect::new(c.x, c.y + 498.0, c.w, 24.0);
        let disc_y = c.y + 541.0;
        for k in 0..6 {
            l.rects[4 + k] = Rect::new(c.x + k as f32 * (DISC + DISC_GAP), disc_y, DISC, DISC);
        }
        l.accent_name = Rect::new(
            c.x + 6.0 * (DISC + DISC_GAP) + 12.0,
            disc_y,
            (c.w - 6.0 * (DISC + DISC_GAP) - 12.0).max(0.0),
            DISC,
        );
        let seg_y = c.y + 647.0;
        for s in 0..2 {
            let row = Rect::new(c.x, seg_y + s as f32 * (SEG_H + SEG_GAP), c.w, SEG_H);
            l.seg_rows[s] = row;
            let track = Rect::new(c.x + c.w - TRACK_W, row.y + (SEG_H - TRACK_H) * 0.5, TRACK_W, TRACK_H);
            l.seg_tracks[s] = track;
            for o in 0..3 {
                l.rects[10 + s * 3 + o] = Rect::new(
                    track.x + 6.0 + o as f32 * (OPT_W + 8.0),
                    track.y + 6.0,
                    OPT_W,
                    OPT_H,
                );
            }
        }
        let toggle_y = c.y + 917.0;
        for s in 0..3 {
            let row = Rect::new(c.x, toggle_y + s as f32 * (TOGGLE_H + SEG_GAP), c.w, TOGGLE_H);
            l.toggle_rows[s] = row;
            l.toggle_descs[s] = Rect::new(c.x, row.y + 69.0, c.w - SW_W - 24.0, 24.0);
            l.toggle_sw[s] = Rect::new(c.x + c.w - SW_W, row.y + 32.0, SW_W, SW_H);
            l.rects[16 + s] = row;
        }
        l
    }

    /// How far the Apariencia panel can scroll: its content bottom (the last switch row's foot
    /// plus the main column's 40px padding) against the 1080 screen — the mockup's `main` is a
    /// scrolling column and its switches sit below the fold.
    fn appearance_max_scroll() -> f32 {
        let c = Self::layout().content;
        (c.y + 917.0 + 2.0 * 144.0 + 110.0 + 40.0 - 1080.0).max(0.0)
    }

    /// **The Settings family's focus treatment** is the lavender one the rest of the app wears
    /// (`widgets::focus_plate` on rows and the rail, `widgets::focus_ring` on the round faces).
    /// The mockup's white `.h` outline read as a hard white box around a full-width row from the
    /// couch (owner, 2026-12-16), so nothing in this page draws an outline box any more.
    fn focus_row(p: Painter, rect: Rect) {
        crate::ui::widgets::focus_plate(p, rect, 14.0);
    }

    /// One text at a rect, cap-top; the caller's size and ink.
    fn draw_run(p: Painter, text: &str, rect: Rect, sz: std::os::raw::c_int, ink: [f32; 4], bold: bool) {
        let Ok(cs) = std::ffi::CString::new(text) else { return };
        let mut label = crate::ui::label::Label::new(cs.as_ptr(), sz, ink).v(crate::ui::label::VAlign::CapTop);
        // The mockup's headings are Poppins 600 (not the 700 the ladder calls bold): the medium
        // face is that exact cut, both weights of it.
        if bold { label = label.face(crate::text::FontRole::InterfaceMedium); }
        label.draw(p, rect);
    }

    /// The swatch a theme card previews, the mockup's mini page: the sidebar, the hero block
    /// outlined in the accent and the three cards under it, inset 14 in a 150-high box.
    fn draw_theme_swatch(p: Painter, sw: Rect, k: usize) {
        let (top, bot) = theme::theme_swatch(k);
        p.rect(sw, 12.0, top, bot, 0.0);
        let wash = theme::with_a(theme::CHROME_TEXT, 0.12);
        let sidebar = Rect::new(sw.x + 14.0, sw.y + 14.0, 26.0, sw.h - 28.0);
        p.rect(sidebar, 6.0, wash, wash, 0.0);
        let bx = sidebar.x + sidebar.w + 10.0;
        let bw = (sw.x + sw.w - 14.0 - bx).max(0.0);
        let head = Rect::new(bx, sw.y + 14.0, bw, 50.0);
        let block = theme::with_a(theme::CHROME_TEXT, 0.08);
        p.rect(head, 8.0, block, block, 0.0);
        p.rring(head, 8.0, 2.0, theme::accent());
        let card = theme::with_a(theme::CHROME_TEXT, 0.14);
        let cw = (bw - 16.0) / 3.0;
        for i in 0..3 {
            let r = Rect::new(bx + i as f32 * (cw + 8.0), head.y + head.h + 10.0, cw, 50.0);
            p.rect(r, 6.0, card, card, 0.0);
        }
    }

    /// Switch the main column to `stop`'s section (the mockup's `sec`), keeping the cursor where
    /// the press was: the panel changes and the rail stays lit on the chosen stop.
    fn select_section(&mut self, stop: usize, fx: &mut Effects<'_, InnerHost>) {
        let stop = stop.min(Group::ALL.len() - 1);
        if self.state.section as usize == stop { return; }
        self.state.section = stop as u8;
        self.state.selected = 0;
        self.parent_row = 0;
        if Group::ALL[stop] == Group::Appearance { self.state.app_scroll = 0; }
        self.rebuild(0);
        fx.invalidate(crate::ui::present::Provenance::Input);
    }

    /// Switch to `stop`'s section and seat the cursor on its first control — the first Apariencia
    /// leaf, else the section's first row.
    fn enter_section(&mut self, stop: usize, fx: &mut Effects<'_, InnerHost>) {
        self.select_section(stop, fx);
        let group = Group::ALL[stop.min(Group::ALL.len() - 1)];
        let elem = match group {
            Group::Appearance => Some(app_elem(0)),
            _ if self.table.n_rows() > 0 => Some(0),
            _ => None,
        };
        if let Some(elem) = elem {
            self.reseat(FocusTarget::Elem(FocusKey { entry: self.entry, elem }), fx);
        }
    }

    /// Air under the setting the cursor is on, so its plate never touches the screen's foot.
    const APP_FOOT: f32 = 32.0;

    /// Keep the focused Apariencia leaf inside the main column: the panel scrolls like the
    /// mockup's own `main` so the switches are reachable.
    fn reveal_appearance(&mut self, i: usize) {
        let layout = Self::layout();
        let a = Self::appearance_layout(layout.content);
        let i = i.min(APP_LEN - 1);
        let top = layout.content.y;
        // The whole setting, its label included, and the page's title with the first one.
        let rect = Self::app_area(&a, i).unwrap_or(Rect::new(a.rects[i].x, top, a.rects[i].w,
            a.rects[i].y + a.rects[i].h - top));
        let mut next = self.state.app_scroll as f32;
        if rect.y - next < top { next = rect.y - top; }
        let foot = 1080.0 - Self::APP_FOOT;
        if rect.y + rect.h - next > foot { next = rect.y + rect.h - foot; }
        self.state.app_scroll = next.clamp(0.0, Self::appearance_max_scroll()).round() as u32;
    }

    /// Hand focus to an element of this page — the engine owns the cursor, so a page that wants to
    /// move it asks the engine, the same way `ui::screen`'s focus hook does on entry.
    fn reseat(&self, focus: FocusTarget<u32>, fx: &mut Effects<'_, InnerHost>) {
        fx.push(Fx::Deliver(
            MachineId::Instance(InstanceId(0)),
            Delivery::Screen(ScreenEvent::Enter(Enter::Fresh { focus })),
        ));
    }

    /// The rail's stop of a section, for the LEFT that comes back from a row.
    fn rail_stop_of(&self, group: Group) -> u32 {
        rail_elem(group.index())
    }

    /// **The selector is a centered dialog** (2026-12-14, the "menú dinámico" canvas): its own
    /// title and one line saying what the setting does over the dimmed page, then the options as
    /// radio rows. Hanging it off the row put a 520px list wherever the row happened to be, often
    /// pinned to the screen's foot.
    fn picker_dialog(&self) -> Rect {
        use crate::ui::consts::{SCR_H, SCR_W};
        let rows = self.picker_table.measured_height().min(PICKER_ROWS_MAX_H);
        let h = PICKER_HEAD_H + rows + PICKER_FOOT;
        Rect::new(((SCR_W - PICKER_W) * 0.5).round(), ((SCR_H - h) * 0.5).round(), PICKER_W, h)
    }

    /// The options' own frame inside [`Self::picker_dialog`], under its title block.
    fn picker_frame(&self) -> Rect {
        let d = self.picker_dialog();
        Rect::new(d.x + PICKER_INSET, d.y + PICKER_HEAD_H, d.w - 2.0 * PICKER_INSET,
            d.h - PICKER_HEAD_H - PICKER_FOOT)
    }

    fn active_mut(&mut self) -> &mut TableView {
        if self.state.picker.is_some() {
            &mut self.picker_table
        } else {
            &mut self.table
        }
    }

    /// The line under the title when it is saying something about a save: the in-flight or failed
    /// status, with the Force note appended while Force is on. Empty when there is nothing to say.
    fn note_text(&self) -> Cow<'_, str> {
        if !self.state.status.is_empty() {
            return if self.state.direct_play == DirectPlayMode::Forced {
                Cow::Owned(format!(
                    "{}\n\n{}",
                    self.state.status,
                    crate::i18n::msg::settings_playback_force_note()
                ))
            } else {
                Cow::Borrowed(&self.state.status)
            };
        }
        if self.state.direct_play == DirectPlayMode::Forced {
            Cow::Borrowed(crate::i18n::msg::settings_playback_force_note())
        } else {
            Cow::Borrowed("")
        }
    }

    /// The header's second line for one level: the note when there is one, else the page's own
    /// blurb on the page and nothing on a picker — the options ARE that level, and the page's
    /// sentence under the name of one knob reads as a caption of the wrong thing.
    fn header_copy(&self, level: Option<Field>) -> &str {
        if !self.copy.is_empty() {
            return &self.copy;
        }
        match level {
            Some(_) => "",
            None => &self.root_copy,
        }
    }

    /// The mockup's real second line: the active profile, the build that is running and the
    /// no-telemetry commitment. It carries no placeholder identity or version.
    fn root_subtitle(profile: &str) -> String {
        let profile = if profile.is_empty() {
            crate::i18n::msg::settings_audio_not_set()
        } else {
            profile
        };
        crate::i18n::msg::settings_root_subtitle(profile, crate::server::identity::VERSION)
    }

    fn view(&self) -> TableScreen<'_> {
        match self.state.picker {
            Some(_) => self.picker_view(self.picker_frame()),
            None => self.view_at(None),
        }
    }

    /// One picker as a compact panel over the root: the same table and title, a frame anchored to
    /// the parent row, and no second route.
    fn picker_view(&self, frame: Rect) -> TableScreen<'_> {
        let layout = Self::layout();
        TableScreen::new(
            Header::new(layout, None, "", ""),
            &self.picker_table,
            GroupId(0),
            self.entry,
        )
        .with_frame(frame)
    }

    /// One level of the page: the row list (`None`) or a picker, each with its own title. The
    /// crumb is a drawn Back disc on both, so which word it would carry never shows.
    fn view_at(&self, level: Option<Field>) -> TableScreen<'_> {
        let layout = Self::layout();
        let Some(field) = level else {
            // The root's rows only: the page draws the rail and the section's `h2` itself, as
            // the mockup does.
            return TableScreen::new(
                Header::new(layout, None, "", ""),
                &self.table,
                GroupId(0),
                self.entry,
            )
            .with_frame(Self::rows_frame());
        };
        TableScreen::new(
            Header::new(layout, None, field.title(), self.header_copy(level))
            .with_title_size(MOCKUP_TITLE_SZ)
            .with_copy_size(MOCKUP_COPY_SZ)
            .with_title_display()
            .with_back_disc(),
            &self.picker_table,
            GroupId(0),
            self.entry,
        )
        .with_frame(layout.content)
    }

    /// **The section rail**: the reference's panel, its stops, and which one is lit.
    ///
    /// Two faces, and they mean different things: the LIT plate is the section the table's own
    /// selection is in ("where I am"), the white OUTLINE is where the cursor is ("where I am
    /// going"). The reference's `.h:focus-visible` outline is that second one; without the split, a
    /// viewer who has walked right into a row would see two plates lit and no way to tell which
    /// one a press would act on.
    fn draw_rail(&self, f: &mut DrawFrame<'_, '_, InnerHost>) {
        const LABEL_SZ: i32 = 26;
        let p = f.painter;
        let panel = RouteLayout::settings_rail();
        let ground = theme::settings_panel();
        p.rect(panel, 0.0, ground, ground, 0.0);
        // The mockup's `h1`: 48/600, 72 in from the edge, cap-top at 160.
        let layout = Self::layout();
        Self::draw_run(
            p,
            crate::i18n::msg::settings_title(),
            layout.narrative,
            48,
            theme::TEXT_PRIMARY,
            true,
        );
        // The cursor is only ever on a stop when the root level is what a press acts on: under a
        // picker, `active()` is the picker's table and the stops are drawn but not reachable.
        let cursor = if self.state.picker.is_none() {
            f.cx.focus.current.and_then(|key| rail_index(key.elem))
        } else {
            None
        };
        let label_x = 72.0;
        for (stop, group) in Group::ALL.into_iter().enumerate() {
            let plate = RouteLayout::settings_rail_stop(stop);
            let is_lit = self.state.section as usize == stop;
            // The selected section is marked by a small vertical accent column on the left, not
            // a full-width filled bar (owner, 2026-12-17).
            if is_lit {
                let bar = Rect::new(plate.x + 12.0, plate.cy() - 16.0, 4.0, 32.0);
                p.rrect(bar, 2.0, 2.0, theme::accent());
            }
            if cursor == Some(stop) {
                crate::ui::widgets::focus_plate(p, plate, 16.0);
            }
            let ink = theme::CHROME_TEXT;
            let label = Rect::new(
                label_x,
                plate.y,
                plate.w - label_x - 12.0,
                plate.h,
            );
            if let Ok(text) = std::ffi::CString::new(group.label()) {
                crate::ui::label::Label::new(text.as_ptr(), LABEL_SZ, ink)
                    .v(crate::ui::label::VAlign::Middle)
                    .draw(p, label);
            }
            if self.state.picker.is_none() {
                let key = FocusKey {
                    entry: self.entry,
                    elem: rail_elem(stop),
                };
                f.stop(
                    p,
                    Stop {
                        key,
                        rect: plate,
                        rest_rect: plate,
                        clip: panel,
                        hover: Hover::Focus,
                        activate: Activate::Direct,
                    },
                );
            }
        }
    }

    fn focus(&self, fx: &mut Effects<'_, InnerHost>, group: GroupId) {
        fx.push(Fx::Deliver(
            MachineId::Instance(InstanceId(0)),
            Delivery::Screen(ScreenEvent::Enter(Enter::Fresh {
                focus: if group == GroupId(0) {
                    FocusTarget::Elem(FocusKey {
                        entry: self.entry,
                        elem: self.active().sel.max(0) as u32,
                    })
                } else {
                    FocusTarget::ContainerGroup(group)
                },
            })),
        ));
    }

    fn save_local(&mut self, value: Value, fx: &mut Effects<'_, InnerHost>) {
        let (reply, rx) = mpsc::channel();
        let command = match value {
            Value::Quality(quality) => PreferenceCmd::Quality { quality, reply },
            Value::DirectPlay(mode) => PreferenceCmd::DirectPlay { mode, reply },
            Value::LipSync(offset_ms) => PreferenceCmd::LipSync { offset_ms, reply },
            Value::UpNext(policy) => PreferenceCmd::UpNext { policy, reply },
            Value::Window(seconds) => PreferenceCmd::UpNextWindow { seconds, reply },
            Value::SubtitleSize(step) => PreferenceCmd::SubtitleScale { step, reply },
            Value::SubtitlePosition(step) => PreferenceCmd::SubtitlePosition { step, reply },
            Value::SubtitleBackground(step) => PreferenceCmd::SubtitleBackground { step, reply },
            Value::Markers(policy) => PreferenceCmd::MarkerPolicy { policy, reply },
            Value::StillWatching(episodes) => PreferenceCmd::StillWatching { episodes, reply },
        };
        self.pending = Some(Pending::Local(rx));
        self.state.busy = true;
        self.state.status = crate::i18n::msg::settings_playback_saving().into();
        fx.push(Fx::App(AppFx::Preferences(command)));
    }

    fn current_value(&self, field: Field) -> Value {
        match field {
            Field::Quality => Value::Quality(self.state.quality),
            Field::DirectPlay => Value::DirectPlay(self.state.direct_play),
            Field::LipSync => Value::LipSync(crate::route::lip_sync_offset_ms()),
            Field::UpNext => Value::UpNext(crate::route::up_next_policy()),
            Field::UpNextWindow => Value::Window(crate::route::up_next_window_s()),
            Field::SubtitleSize => Value::SubtitleSize(crate::route::subtitle_scale_step()),
            Field::SubtitlePosition => Value::SubtitlePosition(crate::route::subtitle_position_step()),
            Field::SubtitleBackground => {
                Value::SubtitleBackground(crate::route::subtitle_background_step())
            }
            Field::SkipMarkers => Value::Markers(crate::route::marker_policy()),
            Field::StillWatching => Value::StillWatching(crate::route::still_watching()),
        }
    }

    fn options(&self, field: Field) -> Vec<(String, Value)> {
        match field {
            Field::Quality => crate::route::available_quality_ladder()
                .iter()
                .map(|q| (q.label().into(), Value::Quality(*q)))
                .collect(),
            Field::DirectPlay => [
                DirectPlayMode::Auto,
                DirectPlayMode::Forced,
                DirectPlayMode::Disabled,
            ]
            .into_iter()
            .map(|m| (mode_label(m).into(), Value::DirectPlay(m)))
            .collect(),
            Field::LipSync => {
                let (min, max) = crate::route::lip_sync_offset_range_ms();
                let mut result = Vec::new();
                let mut ms = min;
                while ms <= max {
                    result.push((lip_sync_label(ms), Value::LipSync(ms)));
                    ms += crate::route::LIP_SYNC_STEP_MS;
                }
                result
            }
            Field::UpNext => [
                crate::server::session::UpNextPolicy::Auto,
                crate::server::session::UpNextPolicy::Ask,
                crate::server::session::UpNextPolicy::Off,
            ]
            .into_iter()
            .map(|p| (up_next_label(p).into(), Value::UpNext(p)))
            .collect(),
            Field::UpNextWindow => {
                let (min, max) = crate::route::up_next_window_range_s();
                let mut result = Vec::new();
                let mut s = min;
                while s <= max {
                    result.push((format!("{s} s"), Value::Window(s)));
                    s += crate::server::session::UP_NEXT_WINDOW_STEP_S;
                }
                result
            }
            Field::SubtitleSize => [
                crate::i18n::msg::settings_playback_subtitle_size_smaller(),
                crate::i18n::msg::settings_playback_subtitle_size_small(),
                crate::i18n::msg::settings_playback_subtitle_size_normal(),
                crate::i18n::msg::settings_playback_subtitle_size_large(),
                crate::i18n::msg::settings_playback_subtitle_size_larger(),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, label)| (label.into(), Value::SubtitleSize(i as u8)))
            .collect(),
            Field::SubtitlePosition => [
                crate::i18n::msg::settings_playback_subtitle_position_bottom(),
                crate::i18n::msg::settings_playback_subtitle_position_low(),
                crate::i18n::msg::settings_playback_subtitle_position_middle(),
                crate::i18n::msg::settings_playback_subtitle_position_high(),
                crate::i18n::msg::settings_playback_subtitle_position_top(),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, label)| (label.into(), Value::SubtitlePosition(i as u8)))
            .collect(),
            Field::SubtitleBackground => [
                crate::i18n::msg::settings_playback_subtitle_background_off(),
                crate::i18n::msg::settings_playback_subtitle_background_half(),
                crate::i18n::msg::settings_playback_subtitle_background_solid(),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, label)| (label.into(), Value::SubtitleBackground(i as u8)))
            .collect(),
            Field::StillWatching => std::iter::once(0)
                .chain(crate::server::session::STILL_WATCHING_STEPS)
                .map(|n| (still_watching_label(n), Value::StillWatching(n)))
                .collect(),
            Field::SkipMarkers => [
                crate::server::session::MarkerPolicy::Ask,
                crate::server::session::MarkerPolicy::Auto,
            ]
            .into_iter()
            .map(|p| (marker_label(p).into(), Value::Markers(p)))
            .collect(),
        }
    }

    fn value_label(&self, field: Field) -> String {
        let current = self.current_value(field);
        self.options(field)
            .into_iter()
            .find(|(_, v)| *v == current)
            .map_or_else(
                || crate::i18n::msg::settings_audio_not_set().into(),
                |(s, _)| s,
            )
    }

    /// One field's row, the action its press runs and the value it shows, as ONE triple: the three
    /// things that must never come apart (see the module doc).
    fn field_row(&self, field: Field) -> (Row, Action, String) {
        let value = self.value_label(field);
        let mut row = Row::new(field.title())
            .detail(field.detail())
            .value(&value)
            // The mockup puts `▾` on a row whose value opens IN PLACE and `›` on one that leads
            // somewhere; this page is the first with both kinds on it.
            .opens_in_place()
            .dim(self.state.busy);
        if field == Field::Quality && self.state.direct_play == DirectPlayMode::Forced {
            row = row.detail(crate::i18n::msg::settings_playback_overridden());
        }
        (row, Action::Open(field), value)
    }

    /// The active server as the mockup's first row draws it: the account in the value slot and the
    /// address underneath. Both are the install's own data, read only, and empty when no server is
    /// configured yet.
    fn server_line() -> (String, String) {
        let Some(list) = crate::jellyfin::boot::load_servers() else {
            return (String::new(), String::new());
        };
        match list.servers.get(list.active).or_else(|| list.servers.first()) {
            Some(entry) => (entry.user.clone(), entry.url.clone()),
            None => (String::new(), String::new()),
        }
    }

    fn rebuild(&mut self, selected: i32) {
        self.state.quality = crate::route::quality();
        self.state.direct_play = crate::route::direct_play_mode();
        self.copy = self.note_text().into_owned();
        self.state.confirming = self.alert.is_open();
        self.state.affirmative = self.alert.choice();
        self.state.alert_scroll = self.alert.scroll_target_bits();
        self.state.values.clear();
        self.actions.clear();

        // The rows, section by section, in the order they are painted: `Section` by `Section`, and
        // row-major inside each one, which is exactly the flattened index `activate` reads. They
        // are collected HERE in any order and bucketed below by `group_of`, which is the only
        // place a row's section is decided.
        let mut triples: Vec<(Row, Action, String)> = Vec::new();

        // **Cuenta**: the account this television uses, the door to another one, and the way out.
        // (`Servidor` in the reference is this: the account IS a server plus a user.)
        let (user, url) = Self::server_line();
        self.root_copy = Self::root_subtitle(&user);
        let connected = !user.is_empty();
        let value = if user.is_empty() {
            crate::i18n::msg::settings_audio_not_set().to_string()
        } else {
            user
        };
        let detail = if url.is_empty() {
            crate::i18n::msg::settings_servers_select_detail().to_string()
        } else {
            url
        };
        triples.push((
            Row::new(crate::i18n::msg::settings_servers_manage())
                .detail(detail)
                // **A connected server wears the dot** (the mockup's own mark): its value is a
                // STATE, not a choice, and the dot is what says so before the words are read.
                .status(connected)
                .value(&value)
                .chevron(true)
                .dim(self.state.busy),
            Action::Servers,
            value,
        ));
        triples.push((
            Row::new(crate::i18n::msg::settings_servers_disconnect())
                .detail(crate::i18n::msg::settings_servers_disconnect_detail())
                .destructive(true)
                .dim(self.state.busy),
            Action::SignOut,
            String::new(),
        ));

        // **Reproducción**: the transport knobs. The two switches that are about the house rather
        // than about one playback follow, and the Home one is bucketed into its own section. The
        // window configures a card that "Do not offer" never draws, so the row goes with it.
        triples.push(self.field_row(Field::Quality));
        triples.push(self.field_row(Field::DirectPlay));
        triples.push(self.field_row(Field::LipSync));
        triples.push(self.field_row(Field::UpNext));
        if crate::route::up_next_offered() {
            triples.push(self.field_row(Field::UpNextWindow));
        }
        // Only a next episode that starts by itself has anything to ask about.
        if crate::route::up_next_auto_advances() {
            triples.push(self.field_row(Field::StillWatching));
        }
        triples.push(self.field_row(Field::SkipMarkers));
        let collections = self
            .pending_collections
            .as_ref()
            .map_or_else(crate::route::collections, |(on, _)| *on);
        triples.push((
            Row::new(crate::i18n::msg::settings_library_collections())
                .detail(crate::i18n::msg::settings_library_collections_detail())
                .toggle(collections)
                .dim(self.state.busy),
            Action::ToggleCollections,
            if collections {
                crate::i18n::msg::widgets_toggle_on()
            } else {
                crate::i18n::msg::widgets_toggle_off()
            }
            .into(),
        ));

        // **Subtítulos**: the look of a track the app composes.
        triples.push(self.field_row(Field::SubtitleSize));
        triples.push(self.field_row(Field::SubtitlePosition));
        triples.push(self.field_row(Field::SubtitleBackground));

        let mut buckets: [Vec<(Row, Action, String)>; Group::ALL.len()] = Default::default();
        for triple in triples {
            buckets[group_of(&triple.1).index()].push(triple);
        }
        // **The rail's highlight is derived, never stored**: the section that is lit is the one
        // the table's own selection is in, so the two cannot disagree and nothing new enters the
        // page's recorded state.
        self.row_groups.clear();
        for (i, rows) in buckets.iter().enumerate() {
            self.row_groups
                .extend(std::iter::repeat(Group::ALL[i]).take(rows.len()));
        }
        // **One section on screen at a time** (the mockup's `sec`): only the selected section's
        // rows are put in the table, under no header — the page draws the section's name as its
        // `h2`. Apariencia has no rows at all: its panel is drawn by `draw_appearance`.
        let section_index = (self.state.section as usize).min(Group::ALL.len() - 1);
        self.state.section = section_index as u8;
        let mut sections = Vec::new();
        let mut list_values = Vec::new();
        let mut list_actions = Vec::new();
        let rows = buckets[section_index].drain(..).collect::<Vec<_>>();
        if !rows.is_empty() {
            let mut section = Section::new("");
            for (row, action, value) in rows {
                section = section.row(row);
                list_values.push(value);
                list_actions.push(action);
            }
            sections.push(section);
        }
        let list_sel = if self.state.picker.is_some() {
            self.parent_row
        } else {
            selected
        };
        for table in [&mut self.table, &mut self.picker_table] {
            table.compact = false;
            // Match the Settings option rows: 26 regular, so a picker's choices read like the row
            // they belong to instead of a bold headline menu.
            table.label_size_regular(Some(26));
            table.header_ink = theme::TEXT_READING;
            table.list_focused = true;
        }
        // **One column of cards.** The reference's `main` lists each group's rows down one
        // column, and with the rail taking 460 of the 1920 the two-column pairing #415 introduced
        // no longer fits: at a half-width cell the server line and the Home-screen line both came
        // out ending in an ellipsis in English, which is the one thing a settings row may not do.
        // The PICKER was already one column, because a popover of options is one ground.
        self.table.grid(1);
        self.table.card_grid(mockup_grid());
        self.table.set_sections(sections, list_sel, false);
        if let Some(field) = self.state.picker {
            let current = self.current_value(field);
            let mut section = Section::new("");
            for (label, value) in self.options(field) {
                section = section.row(Row::new(&label).checked(value == current).dim(self.state.busy));
                self.state.values.push(label);
                self.actions.push(Action::Pick(value));
            }
            self.picker_table.set_sections(vec![section], selected, false);
        } else {
            self.state.values = list_values;
            self.actions = list_actions;
        }
        self.state.selected = self.active().sel;
    }

    /// The Apariencia setting a leaf belongs to, as its leaves: the four themes, the six accents,
    /// the two segmented rows and each switch.
    fn app_row(i: usize) -> std::ops::Range<usize> {
        match i {
            0..=3 => 0..4,
            4..=9 => 4..10,
            10..=12 => 10..13,
            13..=15 => 13..16,
            _ => i..i + 1,
        }
    }

    /// Where the cursor lands in a setting: on the value it holds now.
    fn app_seat(row: &std::ops::Range<usize>) -> usize {
        let now = match row.start {
            0 => theme::theme_index() as usize,
            4 => APP_ACCENTS.iter().position(|&a| a == theme::accent_index()).unwrap_or(0),
            10 => crate::route::text_scale() as usize,
            13 => crate::route::card_labels() as usize,
            _ => 0,
        };
        (row.start + now).min(row.end - 1)
    }

    /// The whole area of a setting, wider than its ink so the plate behind it does not touch the
    /// words. The themes have none: each card is already an area of its own.
    fn app_area(a: &AppearanceLayout, i: usize) -> Option<Rect> {
        const PAD_X: f32 = 24.0;
        const PAD_Y: f32 = 20.0;
        let r = match i {
            0..=3 => return None,
            4..=9 => {
                let top = a.accent_label.y - PAD_Y;
                Rect::new(a.accent_label.x, top, a.accent_label.w, a.rects[4].y + a.rects[4].h + PAD_Y - top)
            }
            10..=15 => a.seg_rows[(i - 10) / 3],
            _ => a.toggle_rows[(i - 16).min(2)],
        };
        Some(Rect::new(r.x - PAD_X, r.y, r.w + 2.0 * PAD_X, r.h))
    }

    /// The Apariencia arrows: UP and DOWN go from setting to setting, LEFT and RIGHT between the
    /// values of one.
    fn appearance_step(&self, i: usize, dir: Dir) -> Step<u32> {
        let mv = |to: usize| Step::Move(FocusKey { entry: self.entry, elem: app_elem(to) });
        let row = Self::app_row(i);
        match dir {
            Dir::Left if i > row.start => mv(i - 1),
            Dir::Right if i + 1 < row.end => mv(i + 1),
            Dir::Up if row.start > 0 => mv(Self::app_seat(&Self::app_row(row.start - 1))),
            Dir::Down if row.end < APP_LEN => mv(Self::app_seat(&Self::app_row(row.end))),
            _ => Step::Edge,
        }
    }

    /// The ground of a setting: the plate while the cursor is anywhere in it, and a stop over all
    /// of it, so pointing between its values still picks the setting up.
    fn appearance_area(&self, f: &mut DrawFrame<'_, '_, InnerHost>, a: &AppearanceLayout, i: usize) {
        let Some(r) = Self::app_area(a, i) else { return };
        let rect = Rect::new(r.x, r.y - self.state.app_scroll as f32, r.w, r.h);
        let mut view = Self::main_view();
        view.x = rect.x;
        view.w = rect.w;
        if rect.y + rect.h <= view.y || rect.y >= view.y + view.h {
            return;
        }
        let row = Self::app_row(i);
        let on = f.cx.focus.current.filter(|k| k.entry == self.entry).and_then(|k| app_index(k.elem));
        if on.is_some_and(|i| row.contains(&i)) {
            Self::focus_row(f.painter, rect);
        }
        f.stop(f.painter, Stop {
            key: FocusKey { entry: self.entry, elem: app_elem(Self::app_seat(&row)) },
            rect,
            rest_rect: rect,
            clip: view,
            hover: Hover::Focus,
            activate: Activate::Press,
        });
    }

    /// One Apariencia leaf: the lavender focus treatment when the cursor is on it (a ring on the
    /// round faces, the focus plate on the switch rows), and the stop — only while its rect is
    /// inside the main column's visible box.
    fn appearance_stop(&self, f: &mut DrawFrame<'_, '_, InnerHost>, i: usize, rect: Rect) {
        let view = Self::main_view();
        if rect.y + rect.h <= view.y || rect.y >= view.y + view.h {
            return;
        }
        let key = FocusKey { entry: self.entry, elem: app_elem(i) };
        if f.cx.focus.current == Some(key) {
            // The face each leaf is drawn with: the theme card's 18, the accent disc's 36
            // (72px circle), the segmented option's 12.
            let radius = match i {
                0..=3 => 18.0,
                4..=9 => 36.0,
                _ => 12.0,
            };
            crate::ui::widgets::focus_ring(f.painter, rect, radius);
        }
        f.stop(f.painter, Stop {
            key,
            rect,
            rest_rect: rect,
            clip: view,
            hover: Hover::Focus,
            activate: Activate::Press,
        });
    }

    /// Pressing an Apariencia control: every one of them persists the same way as a picker's value.
    fn activate_appearance(&mut self, i: usize, fx: &mut Effects<'_, InnerHost>) {
        if self.state.busy {
            return;
        }
        let (reply, rx) = mpsc::channel();
        let cmd = match i {
            0..=3 => PreferenceCmd::Theme { index: i as u8, reply },
            4..=9 => PreferenceCmd::Accent { index: APP_ACCENTS[(i - 4).min(5)], reply },
            10..=12 => PreferenceCmd::TextScale { step: (i - 10) as u8, reply },
            13..=15 => PreferenceCmd::CardLabels { mode: (i - 13) as u8, reply },
            16 => PreferenceCmd::BackdropBlur { on: !crate::route::blurred_backdrop(), reply },
            17 => PreferenceCmd::TrailerAutoplay { on: !crate::route::trailer_autoplay(), reply },
            18 => PreferenceCmd::ShowClock { on: !crate::route::show_clock(), reply },
            _ => return,
        };
        self.pending = Some(Pending::Local(rx));
        self.state.busy = true;
        self.state.status = crate::i18n::msg::settings_playback_saving().into();
        fx.push(Fx::App(AppFx::Preferences(cmd)));
        fx.invalidate(crate::ui::present::Provenance::Input);
    }

    /// The accent's display name for a `theme::ACCENTS` index (the mockup's own order).
    fn accent_name(idx: usize) -> String {
        let name = match idx {
            1 => crate::i18n::msg::settings_appearance_accent_blue(),
            2 => crate::i18n::msg::settings_appearance_accent_lime(),
            3 => crate::i18n::msg::settings_appearance_accent_pink(),
            4 => crate::i18n::msg::settings_appearance_accent_amber(),
            5 => crate::i18n::msg::settings_appearance_accent_red(),
            _ => crate::i18n::msg::settings_appearance_accent_purple(),
        };
        let c = theme::ACCENTS[idx.min(5)];
        format!(
            "{name} · #{:02X}{:02X}{:02X}",
            (c[0] * 255.0).round() as u8,
            (c[1] * 255.0).round() as u8,
            (c[2] * 255.0).round() as u8
        )
    }

    /// **The Apariencia panel**, laid out to the mockup's own pixels: the 40px section title,
    /// Tema (four 311-square cards with their 150-high previews), Color de acento (six 72px
    /// discs, a 5px white ring on the selected one and its name beside them), two segmented rows
    /// and three switches, separated by hairlines and scrolling like the mockup's `main`.
    fn draw_appearance(&self, f: &mut DrawFrame<'_, '_, InnerHost>) {
        let layout = Self::layout();
        let scroll = self.state.app_scroll as f32;
        // The clip is the main column, not its content box: the `.h` focus outline is drawn
        // 2+3 px OUTSIDE the control, so clipping at the content margin cuts the first and last
        // column's ring (the same rule `draw_rows` follows).
        let p = f.painter;
        let _clip = f.clip(p, Rect::new(
            RouteLayout::SETTINGS_RAIL_W,
            crate::ui::widgets::TOP_BAR_H,
            crate::ui::consts::SCR_W - RouteLayout::SETTINGS_RAIL_W,
            crate::ui::consts::SCR_H - crate::ui::widgets::TOP_BAR_H,
        ));
        let a = Self::appearance_layout(layout.content);
        let at = |r: Rect| Rect::new(r.x, r.y - scroll, r.w, r.h);
        let dim = theme::with_a(theme::CHROME_TEXT, 0.7);
        Self::draw_run(
            p,
            self.active_section(None).map_or("", |g| g.label()),
            at(a.title),
            40,
            theme::TEXT_PRIMARY,
            true,
        );
        Self::draw_run(
            p,
            crate::i18n::msg::settings_appearance_theme(),
            at(a.theme_label),
            24,
            dim,
            false,
        );
        let themes = [
            (
                crate::i18n::msg::settings_appearance_theme_jellyfin_dark(),
                crate::i18n::msg::settings_appearance_theme_jellyfin_dark_detail(),
            ),
            (
                crate::i18n::msg::settings_appearance_theme_black(),
                crate::i18n::msg::settings_appearance_theme_black_detail(),
            ),
            (
                crate::i18n::msg::settings_appearance_theme_tinted(),
                crate::i18n::msg::settings_appearance_theme_tinted_detail(),
            ),
            (
                crate::i18n::msg::settings_appearance_theme_ambient(),
                crate::i18n::msg::settings_appearance_theme_ambient_detail(),
            ),
        ];
        let sel_theme = theme::theme_index() as usize;
        let card_fill = theme::with_a(theme::CHROME_TEXT, 0.05);
        for k in 0..4 {
            let card = at(a.cards[k]);
            p.rect(card, 18.0, card_fill, card_fill, 0.0);
            if k == sel_theme {
                p.rring(card, 18.0, 3.0, theme::accent());
            }
            Self::draw_theme_swatch(p, at(a.swatches[k]), k);
            Self::draw_run(p, themes[k].0, at(a.theme_names[k]), 24, theme::CHROME_TEXT, true);
            // The reference's second line wraps inside the card (20/30, two lines at most).
            crate::ui::text_view::TextView::new(themes[k].1, 20, dim)
                .with_measure(f.measure)
                .leading(30.0)
                .max_lines(2)
                .draw(p, at(a.theme_descs[k]));
            self.appearance_stop(f, k, card);
        }
        self.appearance_area(f, &a, 4);
        Self::draw_run(
            p,
            crate::i18n::msg::settings_appearance_accent(),
            at(a.accent_label),
            24,
            dim,
            false,
        );
        let sel_acc = theme::accent_index() as usize;
        for k in 0..6 {
            let idx = APP_ACCENTS[k] as usize;
            let r = at(a.rects[4 + k]);
            let col = theme::ACCENTS[idx];
            if idx == sel_acc {
                // The reference's `.h` ring: 5px of white inside the 72px disc.
                p.rect(r, 36.0, theme::CHROME_TEXT, theme::CHROME_TEXT, 0.0);
                p.rect(r.inset(5.0), 31.0, col, col, 0.0);
            } else {
                p.rect(r, 36.0, col, col, 0.0);
            }
            self.appearance_stop(f, 4 + k, r);
        }
        if let Ok(cs) = std::ffi::CString::new(Self::accent_name(sel_acc)) {
            crate::ui::label::Label::new(cs.as_ptr(), 24, theme::CHROME_TEXT)
                .v(crate::ui::label::VAlign::Middle)
                .draw(p, at(a.accent_name));
        }
        let seg_labels = [
            crate::i18n::msg::settings_appearance_text_size(),
            crate::i18n::msg::settings_appearance_card_labels(),
        ];
        let seg_opts = [
            [
                crate::i18n::msg::settings_appearance_text_size_small(),
                crate::i18n::msg::settings_appearance_text_size_normal(),
                crate::i18n::msg::settings_appearance_text_size_large(),
            ],
            [
                crate::i18n::msg::settings_appearance_card_labels_title_year(),
                crate::i18n::msg::settings_appearance_card_labels_title_only(),
                crate::i18n::msg::settings_appearance_card_labels_hidden(),
            ],
        ];
        let seg_sel = [
            crate::route::text_scale() as usize,
            crate::route::card_labels() as usize,
        ];
        let line = theme::with_a(theme::CHROME_TEXT, 0.1);
        let track = theme::with_a(theme::CHROME_TEXT, 0.06);
        for s in 0..2 {
            let row = at(a.seg_rows[s]);
            p.rect(Rect::new(row.x, row.y, row.w, 1.0), 0.0, line, line, 0.0);
            self.appearance_area(f, &a, 10 + s * 3);
            if let Ok(cs) = std::ffi::CString::new(seg_labels[s]) {
                crate::ui::label::Label::new(cs.as_ptr(), 26, theme::CHROME_TEXT)
                    .v(crate::ui::label::VAlign::Middle)
                    .draw(p, Rect::new(row.x, row.y + 19.0, row.w - a.seg_tracks[s].w - 24.0, 64.0));
            }
            let tr = at(a.seg_tracks[s]);
            p.rect(tr, 16.0, track, track, 0.0);
            for o in 0..3 {
                let r = at(a.rects[10 + s * 3 + o]);
                let on = seg_sel[s] == o;
                if on {
                    p.rect(r, 12.0, theme::accent(), theme::accent(), 0.0);
                }
                let ink = if on { theme::ink_on_accent() } else { theme::CHROME_TEXT };
                if let Ok(cs) = std::ffi::CString::new(seg_opts[s][o]) {
                    crate::ui::label::Label::new(cs.as_ptr(), 22, ink)
                        .h(crate::ui::label::HAlign::Center)
                        .v(crate::ui::label::VAlign::Middle)
                        .draw(p, r);
                }
                self.appearance_stop(f, 10 + s * 3 + o, r);
            }
        }
        let toggles = [
            (
                crate::i18n::msg::settings_appearance_blur(),
                crate::i18n::msg::settings_appearance_blur_detail(),
                crate::route::blurred_backdrop(),
            ),
            (
                crate::i18n::msg::settings_appearance_trailer(),
                crate::i18n::msg::settings_appearance_trailer_detail(),
                crate::route::trailer_autoplay(),
            ),
            (
                crate::i18n::msg::settings_appearance_clock(),
                crate::i18n::msg::settings_appearance_clock_detail(),
                crate::route::show_clock(),
            ),
        ];
        let soft = theme::with_a(theme::CHROME_TEXT, 0.65);
        for s in 0..3 {
            let row = at(a.toggle_rows[s]);
            p.rect(Rect::new(row.x, row.y, row.w, 1.0), 0.0, line, line, 0.0);
            // The focus plate goes UNDER the row's own ink: it is the row's ground, the way the
            // hand-drawn rows in `draw_rows` paint their plate before their label.
            self.appearance_area(f, &a, 16 + s);
            Self::draw_run(
                p,
                toggles[s].0,
                Rect::new(row.x, row.y + 29.0, row.w - 108.0, 26.0),
                26,
                theme::CHROME_TEXT,
                false,
            );
            Self::draw_run(p, toggles[s].1, at(a.toggle_descs[s]), 20, soft, false);
            let sw = at(a.toggle_sw[s]);
            let on = toggles[s].2;
            let track_col = if on { theme::accent() } else { theme::with_a(theme::CHROME_TEXT, 0.2) };
            p.rect(sw, 23.0, track_col, track_col, 0.0);
            let kx = sw.x + if on { 43.0 } else { 5.0 };
            p.rect(Rect::new(kx, sw.y + 5.0, 36.0, 36.0), 18.0, theme::CHROME_TEXT, theme::CHROME_TEXT, 0.0);
        }
    }

    fn close_picker(&mut self, fx: &mut Effects<'_, InnerHost>) {
        self.leaving = self.state.picker.take().or(self.leaving);
        self.rebuild(self.parent_row);
        self.focus(fx, GroupId(0));
    }

    /// Whether the page is asking the Desconectar question (test read-out).
    #[cfg(test)]
    pub(super) fn asking_to_disconnect(&self) -> bool {
        self.state.confirming && self.state.alert_kind == AlertKind::Disconnect && self.alert.is_open()
    }

    pub(super) fn activate(&mut self, row: usize, fx: &mut Effects<'_, InnerHost>) {
        if self.state.busy {
            return;
        }
        let Some(action) = self.actions.get(row).cloned() else {
            return;
        };
        match action {
            Action::Open(field) => {
                self.parent_row = row as i32;
                self.state.picker = Some(field);
                self.leaving = None;
                let current = self.current_value(field);
                let selected = self
                    .options(field)
                    .iter()
                    .position(|(_, v)| *v == current)
                    .unwrap_or(0);
                self.rebuild(selected as i32);
                self.focus(fx, GroupId(0));
            }
            Action::Pick(value) => {
                if value == Value::DirectPlay(DirectPlayMode::Forced)
                    && self.state.direct_play != DirectPlayMode::Forced
                {
                    self.state.alert_kind = AlertKind::ForceDirectPlay;
                    self.alert.relabel(crate::i18n::msg::settings_playback_enable_force_c());
                    self.alert.open(
                        crate::i18n::msg::settings_playback_force_question_c(),
                        crate::i18n::msg::settings_playback_force_body(),
                    );
                    self.state.confirming = true;
                    self.state.affirmative = false;
                    self.state.alert_scroll = self.alert.scroll_target_bits();
                    self.focus(fx, ALERT_GROUP);
                    return;
                }
                self.commit(value, fx);
                self.close_picker(fx);
            }
            Action::ToggleCollections => {
                let current = self
                    .pending_collections
                    .as_ref()
                    .map_or_else(crate::route::collections, |(on, _)| *on);
                let on = !current;
                if let Ok(ticket) = crate::server::session::queue_update_ticket(move |current| {
                    (current.collections() != on).then(|| current.with_collections(on))
                }) {
                    self.pending_collections = Some((on, ticket));
                    self.state.busy = true;
                }
                self.rebuild(self.active().sel);
            }
            Action::Servers => fx.push(Fx::Nav(NavOp::Push(SettingsPage::Servers))),
            // **Desconectar asks first** (2026-12-14): it signs this TV out of the server and
            // lands on the sign-in screen, which is too much to happen on one press.
            Action::SignOut => {
                self.state.alert_kind = AlertKind::Disconnect;
                self.alert.open_destructive(
                    crate::i18n::msg::settings_servers_disconnect_question_c(),
                    crate::i18n::msg::settings_servers_disconnect_body(),
                    crate::i18n::msg::settings_servers_disconnect_c(),
                );
                self.state.confirming = true;
                self.state.affirmative = false;
                self.state.alert_scroll = self.alert.scroll_target_bits();
                self.focus(fx, ALERT_GROUP);
                return;
            }
        }
        fx.invalidate(crate::ui::present::Provenance::Input);
    }

    fn commit(&mut self, value: Value, fx: &mut Effects<'_, InnerHost>) {
        match value {
            Value::Quality(_)
            | Value::DirectPlay(_)
            | Value::LipSync(_)
            | Value::UpNext(_)
            | Value::Window(_)
            | Value::StillWatching(_)
            | Value::SubtitleSize(_)
            | Value::SubtitlePosition(_)
            | Value::SubtitleBackground(_)
            | Value::Markers(_) => self.save_local(value, fx),
        }
    }

    fn poll(&mut self) -> bool {
        enum Receipt {
            Local(bool),
            Failed,
        }
        let receipt = match &self.pending {
            Some(Pending::Local(ticket)) => match ticket.try_recv() {
                Ok(result) => Some(Receipt::Local(result)),
                Err(mpsc::TryRecvError::Disconnected) => Some(Receipt::Failed),
                _ => None,
            },
            None => None,
        };
        let Some(receipt) = receipt else {
            return false;
        };
        self.pending = None;
        self.state.busy = false;
        match receipt {
            Receipt::Local(true) => self.state.status.clear(),
            Receipt::Local(false) | Receipt::Failed => {
                self.state.status = crate::i18n::msg::settings_playback_save_failed().into()
            }
        }
        true
    }
}

impl Field {
    /// Whether this field's row belongs to the *Audio & subtitles* group. One half of the ONE
    /// predicate the section split and the row/action pairing share, so a field cannot land in a
    /// group that its own action does not name.
    fn is_subtitle(self) -> bool {
        matches!(
            self,
            Self::SubtitleSize | Self::SubtitlePosition | Self::SubtitleBackground
        )
    }
}

/// **The page's sections, in the order the rail lists them**: Cuenta, Apariencia, Pantalla de
/// inicio, Reproducción, Subtítulos, Servidor. One section is on screen at a time, its name as
/// the main column's `h2`. The mockup's *Acerca de* section is gone (owner, 2026-12-16: "quitar
/// el acerca de").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Group {
    Account,
    Appearance,
    Home,
    Playback,
    Subtitles,
}

impl Group {
    /// Every section, in rail order — the ONE list the rail, the section switch and the flat
    /// row-index walk all read.
    pub(crate) const ALL: [Group; 5] = [
        Group::Account,
        Group::Appearance,
        Group::Home,
        Group::Playback,
        Group::Subtitles,
    ];

    /// The rail stop's label, which is also the main column's section title: one string, two
    /// places.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Group::Account => crate::i18n::msg::settings_rail_account(),
            Group::Appearance => crate::i18n::msg::settings_rail_appearance(),
            Group::Home => crate::i18n::msg::settings_rail_home(),
            Group::Playback => crate::i18n::msg::settings_rail_playback(),
            Group::Subtitles => crate::i18n::msg::settings_rail_subtitles(),
        }
    }

    /// The section's rail stop — which is also its index in [`Self::ALL`], and **not** the
    /// variant's declaration order: the bucket a row is filed under and the order the sections
    /// are drawn in must come from the same list, or a section is drawn with its neighbour's rows
    /// (which is exactly what the first cut of this rail did).
    pub(crate) fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|group| *group == self)
            .unwrap_or_default()
    }
}

/// Which section a row belongs to. **The one predicate the paint order, the section split and the
/// rail's jump share**: a row cannot be built into the list and then land in a section its action
/// does not name, which is the drift #322 introduced when the sections were split by hand.
fn group_of(action: &Action) -> Group {
    match action {
        Action::Servers | Action::SignOut => Group::Account,
        // The reference's *Pantalla de inicio*: this switch decides what the Home screen leads
        // with, so it belongs beside Home and not among the transport knobs.
        Action::ToggleCollections => Group::Home,
        Action::Open(field) if field.is_subtitle() => Group::Subtitles,
        _ => Group::Playback,
    }
}

fn mode_label(mode: DirectPlayMode) -> &'static str {
    match mode {
        DirectPlayMode::Auto => crate::i18n::msg::settings_playback_auto(),
        DirectPlayMode::Forced => crate::i18n::msg::settings_playback_forced(),
        DirectPlayMode::Disabled => crate::i18n::msg::settings_playback_disabled(),
    }
}

/// The next-episode picker's row label. `Auto` is spelled out rather than left as "Automatic":
/// the card counts down and starts the episode on its own, and that is worth saying plainly.
fn up_next_label(policy: crate::server::session::UpNextPolicy) -> &'static str {
    match policy {
        crate::server::session::UpNextPolicy::Auto => crate::i18n::msg::settings_playback_up_next_auto(),
        crate::server::session::UpNextPolicy::Ask => crate::i18n::msg::settings_playback_up_next_ask(),
        crate::server::session::UpNextPolicy::Off => crate::i18n::msg::settings_playback_up_next_off(),
    }
}

fn still_watching_label(episodes: u8) -> String {
    match episodes {
        0 => crate::i18n::msg::settings_playback_still_watching_off().to_string(),
        n => crate::i18n::msg::settings_playback_still_watching_limit(
            n as i64, crate::ui::up_next::Unattended::minutes(n) as i64),
    }
}

/// The skip picker's row label (#370). `Ask` is spelled as the promise it makes: the control
/// appears and waits.
fn marker_label(policy: crate::server::session::MarkerPolicy) -> &'static str {
    match policy {
        crate::server::session::MarkerPolicy::Ask => crate::i18n::msg::settings_playback_skip_markers_ask(),
        crate::server::session::MarkerPolicy::Auto => crate::i18n::msg::settings_playback_skip_markers_auto(),
    }
}

/// The lip-sync picker's row label: `0 ms` at the centre, a signed value off it.
fn lip_sync_label(ms: i64) -> String {
    if ms == 0 {
        "0 ms".to_string()
    } else {
        format!("{ms:+} ms")
    }
}

impl Machine<InnerHost> for RootPage {
    type Ev = ScreenEvent<InnerHost>;
    fn step(
        &mut self,
        ev: &Self::Ev,
        cx: &Cx<'_, InnerHost>,
        fx: &mut Effects<'_, InnerHost>,
    ) -> Handled {
        match self.alert.step(ev, cx) {
            PromptStep::Pass => (),
            PromptStep::Done(handled) => {
                self.state.affirmative = self.alert.choice();
                self.state.alert_scroll = self.alert.scroll_target_bits();
                return handled;
            }
            PromptStep::Answer(yes) if self.state.alert_kind == AlertKind::Disconnect => {
                self.state.confirming = false;
                self.state.alert_kind = AlertKind::ForceDirectPlay;
                self.alert.relabel(crate::i18n::msg::settings_playback_enable_force_c());
                if yes {
                    fx.push(Fx::App(AppFx::Loop(super::super::registry::LoopReq::JfDisconnectServer)));
                }
                self.focus(fx, GroupId(0));
                fx.invalidate(crate::ui::present::Provenance::Input);
                return Handled::Yes;
            }
            PromptStep::Answer(yes) => {
                if yes {
                    self.save_local(Value::DirectPlay(DirectPlayMode::Forced), fx);
                }
                self.state.confirming = false;
                if yes {
                    self.close_picker(fx);
                } else {
                    self.focus(fx, GroupId(0));
                }
                fx.invalidate(crate::ui::present::Provenance::Input);
                return Handled::Yes;
            }
        }
        match ev {
            // The page re-reads the install's own facts (the active server, a translated label)
            // whenever the surface lands on it; the tables' cursors are carried through.
            ScreenEvent::Enter(_) => {
                self.rebuild(self.active().sel);
                Handled::Yes
            }
            ScreenEvent::Tick(t) => {
                self.alert.update(t.dt());
                let had_rows = self.active().n_rows() > 0;
                let mut landed = false;
                let collections_receipt = self.pending_collections.as_ref().and_then(|(_, ticket)| {
                    match ticket.try_recv() {
                        Ok(saved) => Some(saved),
                        Err(mpsc::TryRecvError::Disconnected) => Some(false),
                        Err(mpsc::TryRecvError::Empty) => None,
                    }
                });
                if let Some(saved) = collections_receipt {
                    if let Some(snapshot) = crate::server::session::peek_settled() {
                        crate::route::restore_collections(snapshot.collections());
                    }
                    self.pending_collections = None;
                    self.state.busy = false;
                    if !saved {
                        self.state.status = crate::i18n::msg::settings_playback_save_failed().into();
                    }
                    landed = true;
                }
                if self.poll()
                    || landed
                    || self.state.quality != crate::route::quality()
                    || self.state.direct_play != crate::route::direct_play_mode()
                {
                    self.rebuild(self.active().sel);
                    // An empty loading table had no engine seat. Give its first landing (or
                    // Retry row) one so OK works immediately, without moving an existing cursor
                    // when an ordinary save completes or another page owns focus.
                    if !had_rows && self.active().n_rows() > 0 && cx.focus.current.is_none() {
                        self.focus(fx, GroupId(0));
                    }
                    fx.invalidate(crate::ui::present::Provenance::Landing(MachineId::Session));
                }
                let h = Self::rows_frame().h;
                self.table.update(t.dt(), h);
                self.picker_table.update(t.dt(), self.picker_frame().h);
                let open = self.state.picker.is_some();
                self.submenu.tick(open, *t, &mut fx.present());
                if !open && self.submenu.resting(false) {
                    self.leaving = None;
                }
                Handled::Yes
            }
            ScreenEvent::FocusMoved { to, .. } => {
                table_focus(self.active_mut(), to.elem);
                self.state.selected = self.active().sel;
                if let Some(i) = app_index(to.elem) {
                    self.reveal_appearance(i);
                }
                Handled::Yes
            }
            ScreenEvent::Activate(elem) => {
                if let Some(i) = app_index(*elem) {
                    self.activate_appearance(i, fx);
                    return Handled::Yes;
                }
                match rail_index(*elem) {
                    Some(stop) => self.select_section(stop, fx),
                    None => self.activate(*elem as usize, fx),
                }
                Handled::Yes
            }
            // **OK on a rail stop or an Apariencia leaf**: both are `Control` elements, so the
            // engine arms a press and confirms it with a `PressCommit` instead of an immediate
            // `Activate` (the rows are `Bare` and get the Activate path).
            ScreenEvent::PressCommit(_)
                if self.state.picker.is_none() && !self.alert.is_open() =>
            {
                let Some(key) = cx.focus.current else { return Handled::No };
                if let Some(stop) = rail_index(key.elem) {
                    self.select_section(stop, fx);
                    return Handled::Yes;
                }
                if let Some(i) = app_index(key.elem) {
                    self.activate_appearance(i, fx);
                    return Handled::Yes;
                }
                Handled::No
            }
            // **RIGHT on a rail stop walks into that section.** The engine's own projection
            // would land at the stop's HEIGHT, which is not where a section starts, so this is
            // the page's answer rather than the engine's.
            ScreenEvent::Input(InputEvent {
                kind:
                    InputKind::Key {
                        key: Key::Right,
                        edge: Edge::Down,
                        ..
                    },
                ..
            }) if self.state.picker.is_none()
                && cx
                    .focus
                    .current
                    .is_some_and(|key| rail_index(key.elem).is_some()) =>
            {
                if let Some(stop) = cx.focus.current.and_then(|key| rail_index(key.elem)) {
                    self.enter_section(stop, fx);
                }
                Handled::Yes
            }
            // **LEFT out of a row comes back to its section**, which is what a visible rail
            // promises; LEFT on the rail itself still leaves the page (`EdgeRule::Nav(Back)`).
            ScreenEvent::Input(InputEvent {
                kind:
                    InputKind::Key {
                        key: Key::Left,
                        at_edge: true,
                        ..
                    },
                ..
            }) if self.state.picker.is_none() && !self.alert.is_open() => {
                // Only a ROW or an Apariencia leaf comes back to the rail. LEFT on a stop (or on
                // the band) is not this page's press, so it leaves by the engine's own rule —
                // BACK, as it always was.
                let section = cx.focus.current.and_then(|key| {
                    if app_index(key.elem).is_some() {
                        return Some(Group::Appearance);
                    }
                    (key.elem < crate::screens::registry::BAND)
                        .then(|| self.active_section(None))
                        .flatten()
                });
                match section {
                    Some(group) => {
                        let elem = self.rail_stop_of(group);
                        self.reseat(
                            FocusTarget::Elem(FocusKey {
                                entry: self.entry,
                                elem,
                            }),
                            fx,
                        );
                        Handled::Yes
                    }
                    None => Handled::No,
                }
            }
            ScreenEvent::Input(InputEvent {
                kind:
                    InputKind::Key {
                        key: Key::Back,
                        edge: Edge::Down,
                        ..
                    },
                ..
            }) if self.state.picker.is_some() => {
                self.close_picker(fx);
                Handled::Yes
            }
            // A click anywhere outside the floating picker closes it, exactly like BACK: the
            // Settings surface is opaque, so the miss never reaches an OnMiss::Dismiss rule.
            ScreenEvent::Input(InputEvent {
                kind: InputKind::Click { x, y, .. },
                ..
            }) if self.state.picker.is_some() => {
                let dialog = self.picker_dialog();
                let (x, y) = (*x, *y);
                let inside = x >= dialog.x
                    && x < dialog.x + dialog.w
                    && y >= dialog.y
                    && y < dialog.y + dialog.h;
                // The pointer press that OPENED the picker reaches this arm too (Activate and
                // Input arrive from the same click); a click on the row it hangs from is not
                // "outside" and must not close the panel it just opened.
                let anchor = (self.parent_row >= 0 && self.parent_row < self.table.n_rows())
                    .then(|| Self::row_rect(self.parent_row as usize));
                let on_anchor = anchor.is_some_and(|a| {
                    x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h
                });
                if !inside && !on_anchor {
                    self.close_picker(fx);
                }
                Handled::Yes
            }
            ScreenEvent::Input(InputEvent {
                kind:
                    InputKind::Key {
                        key: Key::Right,
                        at_edge: true,
                        ..
                    },
                ..
            }) if self.state.picker.is_none() => {
                if let Some(key) = cx.focus.current {
                    if app_index(key.elem).is_some() {
                        return Handled::Yes;
                    }
                    // Only a chevron row ENTERS something; a switch changes in place, so RIGHT is
                    // inert on it.
                    if self.active().row_opens(key.elem as i32) {
                        self.activate(key.elem as usize, fx);
                    }
                }
                Handled::Yes
            }
            _ => Handled::No,
        }
    }
}

impl Focusable<InnerHost> for RootPage {
    fn groups(&self, cx: &Cx<'_, InnerHost>, out: &mut Vec<GroupSpec>) {
        if self.alert.groups(out, cx.measure) {
            return;
        }
        // A picker owns the page's only group while it is open.
        if self.state.picker.is_some() {
            Focusable::<InnerHost>::groups(&self.view(), cx, out);
            return;
        }
        // Apariencia is a panel of its own leaves; other sections are the mockup's row column.
        if self.active_section(None) == Some(Group::Appearance) {
            out.push(self.appearance_group());
        } else {
            out.push(self.rows_group());
        }
        out.push(self.rail_group());
    }
    fn group_of(&self, key: &u32, cx: &Cx<'_, InnerHost>) -> Option<GroupId> {
        if app_index(*key).is_some() {
            return Some(APPEARANCE);
        }
        if rail_index(*key).is_some() {
            return Some(RAIL);
        }
        if let Some(answer) = self.alert.group_of(*key) {
            return answer;
        }
        if self.state.picker.is_some() {
            return Focusable::<InnerHost>::group_of(&self.view(), key, cx);
        }
        (*key < self.table.n_rows().max(0) as u32).then_some(GroupId(0))
    }
    fn neighbour(&self, key: FocusKey<u32>, dir: Dir, cx: &Cx<'_, InnerHost>) -> Step<u32> {
        if let Some(i) = app_index(key.elem) {
            return self.appearance_step(i, dir);
        }
        if let Some(stop) = rail_index(key.elem) {
            let last = Group::ALL.len() - 1;
            return match dir {
                Dir::Up if stop > 0 => Step::Move(FocusKey {
                    entry: key.entry,
                    elem: rail_elem(stop - 1),
                }),
                Dir::Down if stop < last => Step::Move(FocusKey {
                    entry: key.entry,
                    elem: rail_elem(stop + 1),
                }),
                _ => Step::Edge,
            };
        }
        if let Some(step) = self.alert.neighbour(key, dir) {
            return step;
        }
        if self.state.picker.is_some() {
            return Focusable::<InnerHost>::neighbour(&self.view(), key, dir, cx);
        }
        // The section's rows: one column, UP/DOWN step a row and stop at the ends.
        let n = self.table.n_rows().max(0) as i32;
        let delta = match dir {
            Dir::Up => -1,
            Dir::Down => 1,
            _ => return Step::Edge,
        };
        let next = key.elem as i32 + delta;
        if next >= 0 && next < n {
            Step::Move(FocusKey { entry: key.entry, elem: next as u32 })
        } else {
            Step::Edge
        }
    }
    fn place(&self, key: &u32, cx: &Cx<'_, InnerHost>, at: At) -> Option<Placed> {
        if let Some(i) = app_index(*key) {
            let raw = Self::appearance_layout(Self::layout().content).rects[i];
            let rect = Rect::new(raw.x, raw.y - self.state.app_scroll as f32, raw.w, raw.h);
            return Some(Placed {
                rect,
                rest_rect: rect,
                clip: Self::main_view(),
                index: Some(i as u32),
            });
        }
        if let Some(stop) = rail_index(*key) {
            let rect = RouteLayout::settings_rail_stop(stop);
            return Some(Placed {
                rect,
                rest_rect: rect,
                clip: RouteLayout::settings_rail(),
                index: Some(stop as u32),
            });
        }
        if let Some(placed) = self.alert.place(*key, cx.measure) {
            return placed;
        }
        if self.state.picker.is_some() {
            return Focusable::<InnerHost>::place(&self.view(), key, cx, at);
        }
        let i = *key as usize;
        if i < self.table.n_rows().max(0) as usize {
            let rect = Self::row_rect(i);
            return Some(Placed { rect, rest_rect: rect, clip: Self::rows_frame(), index: Some(*key) });
        }
        None
    }
    fn reconcile(&self, want: FocusKey<u32>, cx: &Cx<'_, InnerHost>) -> FocusKey<u32> {
        if let Some(i) = app_index(want.elem) {
            return FocusKey { entry: want.entry, elem: app_elem(i.min(APP_LEN - 1)) };
        }
        // The whole stop RANGE is the rail's, not just the stops that exist: a key past the last
        // one clamps INTO the rail instead of falling through to a row it never named.
        if want.elem >= RAIL_ELEM {
            let stop = ((want.elem - RAIL_ELEM) as usize).min(Group::ALL.len() - 1);
            return FocusKey {
                entry: want.entry,
                elem: rail_elem(stop),
            };
        }
        if let Some(key) = self.alert.reconcile(want) {
            return key;
        }
        if self.alert.owns(want.elem) {
            return FocusKey {
                entry: self.entry,
                elem: self.active().sel.max(0) as u32,
            };
        }
        if self.state.picker.is_some() {
            return Focusable::<InnerHost>::reconcile(&self.view(), want, cx);
        }
        let n = self.table.n_rows().max(1) as u32;
        FocusKey { entry: want.entry, elem: want.elem.min(n - 1) }
    }
    fn seat(&self, g: GroupId, from: Placed, cx: &Cx<'_, InnerHost>) -> FocusKey<u32> {
        if g == APPEARANCE {
            return FocusKey { entry: self.entry, elem: app_elem(0) };
        }
        if g == RAIL {
            // Entering the rail from the panel lands on the section that is up: the rail is this
            // page's left column and the content beside it is always that stop's section.
            let stop = self.active_section(None).map_or(0, |group| group.index());
            let _ = from;
            return FocusKey {
                entry: self.entry,
                elem: rail_elem(stop),
            };
        }
        if let Some(key) = self.alert.seat(g, self.entry) {
            return key;
        }
        if self.state.picker.is_some() {
            return Focusable::<InnerHost>::seat(&self.view(), g, from, cx);
        }
        // The row nearest the thing that handed focus over (a row count of 0 answers 0).
        let n = self.table.n_rows().max(0) as usize;
        let row = ((from.rect.cy() - 246.0) / 110.0).floor().clamp(0.0, (n.max(1) - 1) as f32);
        FocusKey { entry: self.entry, elem: row as u32 }
    }
}

impl RootPage {
    /// The section's rows as one column group: the mockup's rows, the page's own group id.
    fn rows_group(&self) -> GroupSpec {
        let frame = Self::rows_frame();
        let n = self.table.n_rows().max(0) as usize;
        GroupSpec {
            id: GroupId(0),
            kind: GroupKind::Column,
            seat: Seat::First,
            reachable: AxisMask::BOTH,
            // LEFT is BACK unless the page's link claims it for the rail; RIGHT is the page's own
            // (a chevron row opens).
            edge: [EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Nav(NavOpKind::Back), EdgeRule::Screen],
            extent: Rect::new(frame.x, 246.0, frame.w, n as f32 * 110.0),
            len: n,
            elem: ElemKind::Bare,
        }
    }

    /// **The section's rows in the mockup's own row language**: full width, separated by white-10%
    /// hairlines, 18px padding, 26px label over a 20px detail, the value / chevron or the 84x46
    /// switch at the right, and the reference's `.h` hover/focus outline. Returns the stops.
    fn draw_rows(&self, f: &mut DrawFrame<'_, '_, InnerHost>) -> Vec<Stop<u32>> {
        let p = f.painter;
        let line = theme::with_a(theme::CHROME_TEXT, 0.1);
        let dim = theme::with_a(theme::CHROME_TEXT, 0.65);
        let rows: Vec<&crate::ui::table::Row> =
            self.table.sections.iter().flat_map(|s| s.rows.iter()).collect();
        let view = Self::rows_frame();
        // The clip is the main column, not the row box: the `.h` focus outline is drawn 2+3 px
        // OUTSIDE the row, so it must not be cut at the content margin.
        let _clip = f.clip(p, Rect::new(460.0, crate::ui::widgets::TOP_BAR_H, 1460.0, 1080.0 - crate::ui::widgets::TOP_BAR_H));
        let mut stops = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let rect = Self::row_rect(i);
            p.rect(Rect::new(rect.x, rect.y, rect.w, 1.0), 0.0, line, line, 0.0);
            let focused = self.state.picker.is_none()
                && f.cx.focus.current == Some(FocusKey { entry: self.entry, elem: i as u32 });
            if focused {
                Self::focus_row(p, rect);
            }
            let ink = if row.dim {
                dim
            } else if row.destructive {
                theme::ACCENTS[5]
            } else {
                // Apariencia's 26px labels ink in the mockup's plain white (`CHROME_TEXT`), not the
                // warm near-white every page title carries.
                theme::CHROME_TEXT
            };
            const ROW_PAD_X: f32 = 24.0;
            Self::draw_run(p, &row.label, Rect::new(rect.x + ROW_PAD_X, rect.y + 29.0, rect.w - 260.0 - ROW_PAD_X, 26.0), 26, ink, false);
            if !row.detail.is_empty() {
                Self::draw_run(p, &row.detail, Rect::new(rect.x + ROW_PAD_X, rect.y + 69.0, rect.w - 260.0 - ROW_PAD_X, 20.0), 20, dim, false);
            }
            if let Some(on) = row.toggle {
                // The mockup's switch, the same 84x46 as Apariencia's.
                let sw = Rect::new(rect.x + rect.w - ROW_PAD_X - 84.0, rect.y + 32.5, 84.0, 46.0);
                let track_col = if on { theme::accent() } else { theme::with_a(theme::CHROME_TEXT, 0.2) };
                p.rect(sw, 23.0, track_col, track_col, 0.0);
                let kx = sw.x + if on { 43.0 } else { 5.0 };
                p.rect(Rect::new(kx, sw.y + 5.0, 36.0, 36.0), 18.0, theme::CHROME_TEXT, theme::CHROME_TEXT, 0.0);
            } else {
                let mid = rect.y + 19.0 + 73.0 * 0.5;
                let mut x = rect.x + rect.w - ROW_PAD_X;
                if let Some(icon) = row.ticon {
                    let isz = 24.0;
                    x -= isz;
                    crate::ui::icons::draw(p, icon, Rect::new(x, mid - isz * 0.5, isz, isz), theme::CHROME_TEXT);
                    x -= 16.0;
                }
                if row.status {
                    let d = 10.0;
                    x -= d;
                    p.rect(Rect::new(x, mid - d * 0.5, d, d), 0.0, theme::STATUS_DOT, theme::STATUS_DOT, 0.0);
                    x -= 10.0;
                }
                if let Some(value) = &row.value {
                    let vink = if row.dim || row.value_dim { dim } else { theme::CHROME_TEXT };
                    if let Ok(cs) = std::ffi::CString::new(value.as_str()) {
                        crate::ui::label::Label::new(cs.as_ptr(), 24, vink)
                            .h(crate::ui::label::HAlign::Right)
                            .v(crate::ui::label::VAlign::Middle)
                            .draw(p, Rect::new(rect.x + ROW_PAD_X, rect.y + 19.0, x - rect.x - ROW_PAD_X, 73.0));
                    }
                }
            }
            stops.push(Stop {
                key: FocusKey { entry: self.entry, elem: i as u32 },
                rect,
                rest_rect: rect,
                clip: view,
                hover: Hover::Focus,
                activate: Activate::Direct,
            });
        }
        stops
    }
}

impl Screen<InnerHost> for RootPage {
    fn name(&self) -> &'static str {
        word::SETTINGS
    }
    fn state(&self) -> &dyn LogicalState {
        &self.state
    }
    fn crumb(&self, _cx: &Cx<'_, InnerHost>) -> Option<Cow<'_, str>> {
        None
    }
    /// Settings opens over whatever page asked for it, so its Back returns there.
    fn wants_back_mark(&self) -> bool {
        true
    }
    /// **UP from the rows is the shared bar, and DOWN comes back.** The same pair Home declares
    /// for its own strip: the bar is drawn above this page, so it is where UP goes, and a viewer
    /// with only a remote can reach the destinations and the avatar from here. Not while a picker
    /// or the decision alert is open — those own the press.
    fn links(&self, out: &mut Vec<Link>) {
        if self.state.picker.is_some() || self.alert.is_open() {
            return;
        }
        const ROWS: GroupId = GroupId(0);
        // The content group is Apariencia's own leaves or the section's rows, whichever is up.
        let content = if self.active_section(None) == Some(Group::Appearance) {
            APPEARANCE
        } else {
            ROWS
        };
        out.push(Link { from: content, dir: Dir::Up, to: crate::ui::containers::tabs::STRIP });
        out.push(Link { from: crate::ui::containers::tabs::STRIP, dir: Dir::Down, to: content });
        // The rail is the page's leftmost column, so UP from its top stop reaches the bar by the
        // same rule the rows use.
        out.push(Link { from: RAIL, dir: Dir::Up, to: crate::ui::containers::tabs::STRIP });
        // **LEFT out of a row or an Apariencia leaf reaches the rail.** The table's own left
        // edge is `Nav(Back)`, so without this link the engine turns LEFT into a BACK and the
        // rail is unreachable with the remote.
        out.push(Link { from: content, dir: Dir::Left, to: RAIL });
    }
    fn prepare(&mut self, _b: &mut Budget, _cx: &Cx<'_, InnerHost>) {}
    fn draw(&mut self, f: &mut DrawFrame<'_, '_, InnerHost>) {
        // The rail first, so the main column paints beside its panel.
        self.draw_rail(f);
        // Apariencia draws its own panel (theme cards, accent discs, segmented controls, switches);
        // every other section shows its 40px title and its rows under it.
        if self.state.picker.is_none()
            && self.active_section(None) == Some(Group::Appearance)
        {
            self.draw_appearance(f);
            self.alert.draw(f, self.entry);
            return;
        }
        {
            // The mockup's `h2`: 40/600, at the top of the main column.
            let title = self.active_section(None).map_or("", |g| g.label());
            Self::draw_run(
                f.painter,
                title,
                Self::section_title_rect(),
                40,
                theme::TEXT_PRIMARY,
                true,
            );
        }
        // The root stays on screen under every picker, as the mockup does.
        let root_stops = self.draw_rows(f);
        let level = self.state.picker.or(self.leaving);
        if let Some(field) = level {
            let open = self.state.picker == Some(field);
            let panel_p = if open { f.painter } else { self.submenu.child(f.painter) };
            let frame = self.picker_frame();
            let dialog = self.picker_dialog();
            // The page recedes behind the dialog at the shared panel weight.
            let [r, g, b] = theme::SCRIM_BLACK_INK;
            panel_p.rrect(Rect::new(0.0, 0.0, crate::ui::consts::SCR_W, crate::ui::consts::SCR_H),
                0.0, 0.0, [r, g, b, theme::underlay::DIM_PANEL]);
            crate::ui::widgets::panel_ground(panel_p, dialog, 24.0, f.underlay);
            let title = std::ffi::CString::new(field.title()).unwrap_or_default();
            let detail = std::ffi::CString::new(field.detail()).unwrap_or_default();
            let x = dialog.x + PICKER_INSET + 24.0;
            let ty = crate::text::text_vcenter_y(theme::size::TITLE, 1, dialog.y + 58.0);
            panel_p.text(title.as_ptr(), x, ty, theme::size::TITLE, theme::TEXT_PRIMARY, 0, 1);
            let dy = crate::text::text_vcenter_y(theme::size::LABEL, 0, dialog.y + 102.0);
            panel_p.text(detail.as_ptr(), x, dy, theme::size::LABEL, theme::TEXT_SECONDARY, 0, 0);
            let mut view = self.picker_view(frame);
            let mut inner = DrawFrame::with_navigation(f.cx, panel_p, f.navigation());
            crate::ui::screen::Part::<InnerHost>::draw(&mut view, &mut inner, Rect::FULL);
            let panel_stops = inner.into_stops();
            for s in if open { panel_stops } else { root_stops } {
                f.stop(Painter::root(), s);
            }
        } else {
            for s in root_stops {
                f.stop(Painter::root(), s);
            }
        }
        self.alert.draw(f, self.entry);
    }
    fn render(&self) -> RenderStrategy {
        RenderStrategy::Page
    }
    fn focus_source(&self) -> FocusSource {
        FocusSource::Engine
    }
    fn hit_source(&self) -> HitSource {
        HitSource::Engine
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fixture::FixtureMeasure;
    use crate::ui::machine::{FocusRead, InputOwner, PressRead, Tick};
    use crate::ui::present::Present;

    fn with_fx(f: impl FnOnce(&mut Effects<'_, InnerHost>)) {
        let mut out = Vec::new();
        let mut present = Present::new();
        f(&mut Effects::new(
            &mut out,
            MachineId::Instance(InstanceId(0)),
            &mut present,
        ));
    }

    fn context(focus: u32) -> Cx<'static, InnerHost> {
        static MEASURE: FixtureMeasure = FixtureMeasure;
        Cx {
            views: crate::stores::browse::DirectoryView::empty_for_test(),
            tick: Tick::default(),
            measure: &MEASURE,
            press: PressRead::default(),
            focus: FocusRead {
                current: Some(FocusKey {
                    entry: EntryId(0),
                    elem: focus,
                }),
                ..Default::default()
            },
            owner: InputOwner::Entry(EntryId(0)),
        }
    }

    fn row_of(page: &RootPage, label: &str) -> i32 {
        page.table
            .sections
            .iter()
            .flat_map(|s| s.rows.iter())
            .position(|r| r.label == label)
            .unwrap_or_else(|| panic!("no row labelled {label}")) as i32
    }

    /// Switch the page to `group`'s section, as a press on its rail stop does.
    fn on_section(page: &mut RootPage, group: Group) {
        page.state.section = group.index() as u8;
        page.state.selected = 0;
        page.parent_row = 0;
        page.rebuild(0);
    }

    #[test]
    fn force_requires_acknowledgement_and_cancel_never_saves() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("force-confirm-cancel");
        crate::route::restore_direct_play_mode(DirectPlayMode::Auto);
        let mut page = RootPage::new(EntryId(0));
        on_section(&mut page, Group::Playback);
        let direct = row_of(&page, crate::i18n::msg::settings_playback_direct_play()) as usize;
        with_fx(|fx| page.activate(direct, fx));
        assert_eq!(page.state.picker, Some(Field::DirectPlay));
        with_fx(|fx| page.activate(1, fx));
        assert!(page.alert.is_open());
        assert!(!page.alert.choice(), "Cancel is the default answer");
        assert!(page.pending.is_none(), "opening the warning must not persist Force");
        assert_eq!(crate::route::direct_play_mode(), DirectPlayMode::Auto);
        let cx = context(ALERT);
        let cancel = ScreenEvent::Input(InputEvent {
            at: Tick::default(),
            source: crate::ui::machine::Source::RemoteFifo,
            kind: InputKind::Key {
                key: Key::Back,
                edge: Edge::Down,
                sym: 0,
                wcode: 0,
                at_edge: false,
            },
        });
        with_fx(|fx| {
            page.step(&cancel, &cx, fx);
        });
        assert!(!page.alert.is_open());
        assert!(page.pending.is_none());
        assert_eq!(crate::route::direct_play_mode(), DirectPlayMode::Auto);
    }

    #[test]
    fn confirming_force_emits_a_preference_effect_without_executing_it() {
        let _serial = crate::testlock::serial();
        let previous = crate::route::direct_play_mode();
        crate::route::restore_direct_play_mode(DirectPlayMode::Auto);
        let mut page = RootPage::new(EntryId(0));
        on_section(&mut page, Group::Playback);
        let direct = row_of(&page, crate::i18n::msg::settings_playback_direct_play()) as usize;
        with_fx(|fx| page.activate(direct, fx));
        with_fx(|fx| page.activate(1, fx));
        let mut emitted = Vec::new();
        let mut present = Present::new();
        let mut fx = Effects::new(
            &mut emitted,
            MachineId::Instance(InstanceId(0)),
            &mut present,
        );
        page.step(
            &ScreenEvent::PressCommit(crate::ui::machine::PressId(1)),
            &context(ALERT + 1),
            &mut fx,
        );
        assert!(page.state.busy);
        assert!(emitted.iter().any(|event| matches!(
            &event.fx,
            Fx::App(AppFx::Preferences(PreferenceCmd::DirectPlay {
                mode: DirectPlayMode::Forced,
                ..
            }))
        )));
        assert_eq!(
            crate::route::direct_play_mode(),
            DirectPlayMode::Auto,
            "only an admitted app executor can persist and activate Force"
        );
        crate::route::restore_direct_play_mode(previous);
    }

    /// Owner report: Direct Play / Default Quality (and every Audio & Subtitles picker) switched
    /// to the next screen instantly. A picker is this page's own submenu, so it must run the
    /// family's push spring — in on open, back out on close with the picker still drawn.
    #[test]
    fn a_picker_slides_in_and_out_on_the_family_push_spring() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("picker-push-spring");
        let mut page = RootPage::new(EntryId(0));
        on_section(&mut page, Group::Playback);
        let quality = row_of(&page, crate::i18n::msg::settings_playback_quality());
        assert!(page.submenu.resting(false), "no picker: the list is at rest");
        with_fx(|fx| page.activate(quality as usize, fx));
        assert_eq!(page.state.picker, Some(Field::Quality));
        assert!(
            page.submenu.amount() < 0.01 && !page.submenu.resting(true),
            "opening a picker starts the push rather than cutting to it"
        );
        let t = Tick {
            ms: 16,
            dt_us: 16_000,
        };
        for _ in 0..120 {
            with_fx(|fx| {
                page.step(&ScreenEvent::Tick(t), &context(0), fx);
            });
        }
        assert!(page.submenu.resting(true), "the push settles open");
        with_fx(|fx| page.close_picker(fx));
        assert_eq!(page.state.picker, None);
        assert!(
            page.submenu.amount() > 0.99 && !page.submenu.resting(false),
            "closing runs the same spring back"
        );
        assert_eq!(
            page.leaving,
            Some(Field::Quality),
            "the picker keeps drawing while it leaves"
        );
        for _ in 0..120 {
            with_fx(|fx| {
                page.step(&ScreenEvent::Tick(t), &context(0), fx);
            });
        }
        assert!(page.submenu.resting(false));
        assert_eq!(page.leaving, None, "…and is released once the spring settles");
    }

    #[test]
    fn picker_back_restores_parent_row_without_saving() {
        let _serial = crate::testlock::serial();
        let mut page = RootPage::new(EntryId(0));
        on_section(&mut page, Group::Playback);
        let quality = row_of(&page, crate::i18n::msg::settings_playback_quality());
        with_fx(|fx| page.activate(quality as usize, fx));
        with_fx(|fx| page.close_picker(fx));
        assert_eq!(page.state.picker, None);
        assert_eq!(page.table.sel, quality);
        assert!(page.pending.is_none());
    }

    #[test]
    fn clicking_outside_an_open_picker_closes_it() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("picker-click-outside");
        let mut page = RootPage::new(EntryId(0));
        on_section(&mut page, Group::Playback);
        let quality = row_of(&page, crate::i18n::msg::settings_playback_quality());
        with_fx(|fx| page.activate(quality as usize, fx));
        assert_eq!(page.state.picker, Some(Field::Quality));
        let frame = page.picker_frame();
        let click = |x: f32, y: f32| ScreenEvent::Input(InputEvent {
            at: Tick::default(),
            source: crate::ui::machine::Source::Sdl,
            kind: InputKind::Click { x, y, hit: None },
        });
        let anchor = RootPage::row_rect(page.parent_row as usize);
        with_fx(|fx| {
            assert_eq!(page.step(&click(anchor.cx(), anchor.cy()), &context(0), fx), Handled::Yes);
        });
        assert_eq!(page.state.picker, Some(Field::Quality),
            "the click on the anchor row that opened it does not close it");
        with_fx(|fx| {
            assert_eq!(
                page.step(&click(frame.x - 40.0, frame.cy()), &context(0), fx),
                Handled::Yes
            );
        });
        assert_eq!(page.state.picker, None, "the outside click closed the picker");
        assert_eq!(page.leaving, Some(Field::Quality), "with the same leaving slide as BACK");
        assert_eq!(page.table.sel, quality, "and the parent row restored");
        assert!(page.pending.is_none(), "nothing was saved");
    }

    /// **The Colecciones switch flips in place** (#545): its face reads the
    /// process copy, its press arms a durable write, and the landing publishes the file's own
    /// answer into the copy `LibView::tabs` reads while the bar builds its row.
    #[test]
    fn the_collections_switch_flips_the_library_tab_in_place() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("prefs-collections");
        crate::route::restore_collections(true);
        let mut page = RootPage::new(EntryId(0));
        on_section(&mut page, Group::Home);
        let at = page
            .actions
            .iter()
            .position(|action| matches!(action, Action::ToggleCollections))
            .expect("the collections switch is an action") as i32;
        let row = page
            .table
            .sections
            .iter()
            .flat_map(|s| s.rows.iter())
            .find(|r| r.label == crate::i18n::msg::settings_library_collections())
            .expect("the switch is in the table");
        assert_eq!(row.toggle, Some(true), "on by default");
        assert!(row.ticon.is_none(), "a switch opens nothing, so RIGHT is inert on it");

        with_fx(|fx| page.activate(at as usize, fx));
        assert!(page.pending_collections.is_some(), "the press arms the durable write");
        assert!(page.state.busy, "the page shows the save in flight");
        let row = page
            .table
            .sections
            .iter()
            .flat_map(|s| s.rows.iter())
            .find(|r| r.label == crate::i18n::msg::settings_library_collections())
            .expect("the switch is in the table");
        assert_eq!(row.toggle, Some(false), "optimistic face");

        let tick = Tick {
            ms: 16,
            dt_us: 16_000,
        };
        for _ in 0..1000 {
            if page.pending_collections.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            with_fx(|fx| {
                page.step(&ScreenEvent::Tick(tick), &context(at as u32), fx);
            });
        }
        assert!(page.pending_collections.is_none(), "the write landed");
        assert!(!page.state.busy);
        assert!(
            !crate::route::collections(),
            "the file says off and the process copy follows"
        );
        let row = page
            .table
            .sections
            .iter()
            .flat_map(|s| s.rows.iter())
            .find(|r| r.label == crate::i18n::msg::settings_library_collections())
            .expect("the switch is in the table");
        assert_eq!(row.toggle, Some(false));
        crate::route::restore_collections(true);
    }

    /// **Every row presses the action it names, and shows that row's own value.** A row's element
    /// is its flattened index across the sections, so the vector `activate` reads must be in paint
    /// order. It was two parallel vectors built in different orders, and from the first switch row
    /// down every press ran somebody else's field. The assertion is per row rather than per field,
    /// so a new row cannot be added without its action.
    #[test]
    fn every_row_presses_the_action_it_names() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("prefs-row-action-pairing");
        let mut page = RootPage::new(EntryId(0));
        for group in Group::ALL {
            on_section(&mut page, group);
            let rows: Vec<&Row> = page.table.sections.iter().flat_map(|s| s.rows.iter()).collect();
            assert_eq!(rows.len(), page.actions.len(), "one action per drawn row in {group:?}");
            if group == Group::Appearance {
                assert!(rows.is_empty(), "Apariencia draws its own panel, not table rows");
                continue;
            }
            for (i, row) in rows.iter().enumerate() {
                match &page.actions[i] {
                    Action::Open(field) => {
                        assert_eq!(row.label, field.title(), "row {i} presses another field");
                        let shown = page.value_label(*field);
                        assert_eq!(
                            row.value.as_deref(),
                            Some(shown.as_str()),
                            "row {i} shows a value that is not the field's own"
                        );
                        assert_eq!(row.detail, field.detail(), "row {i} shows another field's line");
                        assert!(
                            row.ticon == Some(crate::ui::icons::Icon::ChevronDown),
                            "row {i} does not say it opens its own value"
                        );
                    }
                    Action::ToggleCollections => assert_eq!(
                        row.label,
                        crate::i18n::msg::settings_library_collections(),
                        "row {i} is not the switch its action toggles"
                    ),
                    Action::Servers => assert_eq!(row.label, crate::i18n::msg::settings_servers_manage()),
                    Action::SignOut => {
                        assert_eq!(row.label, crate::i18n::msg::settings_servers_disconnect())
                    }
                    Action::Pick(_) => panic!("row {i}: the row list holds no picker option"),
                }
            }
        }
    }

    /// The two presses the owner would have felt: OK (or RIGHT) on *Subtitle size* must open the
    /// subtitle-size picker and touch no switch, and OK on *Show collections* must arm that
    /// switch's own write instead of opening a picker.
    #[test]
    fn the_subtitle_rows_open_their_own_pickers_and_the_switches_flip_themselves() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("prefs-row-action-press");
        crate::route::restore_collections(true);
        let mut page = RootPage::new(EntryId(0));
        on_section(&mut page, Group::Subtitles);
        let size = row_of(&page, crate::i18n::msg::settings_playback_subtitle_size());
        with_fx(|fx| page.activate(size as usize, fx));
        assert_eq!(
            page.state.picker,
            Some(Field::SubtitleSize),
            "OK on the subtitle-size row opens the subtitle-size picker"
        );
        assert!(
            page.pending_collections.is_none(),
            "…and moves no switch"
        );
        with_fx(|fx| page.close_picker(fx));

        on_section(&mut page, Group::Home);
        let switch = row_of(&page, crate::i18n::msg::settings_library_collections());
        with_fx(|fx| page.activate(switch as usize, fx));
        assert!(page.pending_collections.is_some(), "OK on the switch arms the switch's write");
        assert_eq!(page.state.picker, None, "…and opens no picker");
        // Let the storage worker land its write before the next test takes the session, as the
        // switch's own test does.
        let tick = Tick {
            ms: 16,
            dt_us: 16_000,
        };
        for _ in 0..1000 {
            if page.pending_collections.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            with_fx(|fx| {
                page.step(&ScreenEvent::Tick(tick), &context(switch as u32), fx);
            });
        }
        crate::route::restore_collections(true);
    }

    /// **The rail's five sections, in the mockup's order, one section on the page at a time.**
    #[test]
    fn the_page_is_its_five_sections_in_the_rails_order() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("settings-groups");
        let labels: Vec<&str> = Group::ALL.iter().map(|g| g.label()).collect();
        assert_eq!(
            labels,
            vec![
                crate::i18n::msg::settings_rail_account(),
                crate::i18n::msg::settings_rail_appearance(),
                crate::i18n::msg::settings_rail_home(),
                crate::i18n::msg::settings_rail_playback(),
                crate::i18n::msg::settings_rail_subtitles(),
            ],
            "the mockup's rail, in its order"
        );
        let mut page = RootPage::new(EntryId(0));
        let counts = [
            (Group::Account, 2usize, "profile and server, disconnect"),
            (Group::Appearance, 0, "drawn by its own panel"),
            (Group::Home, 1, "the Home screen's own switch"),
            (Group::Playback, 0, "at least five knobs"),
            (Group::Subtitles, 3, "the three subtitle rows"),
        ];
        for (group, want, what) in counts {
            on_section(&mut page, group);
            let rows: usize = page.table.sections.iter().map(|s| s.rows.len()).sum();
            if group == Group::Playback {
                assert!(rows >= 5, "the playback knobs");
            } else {
                assert_eq!(rows, want, "{group:?}: {what}");
            }
            assert_eq!(page.actions.len(), rows, "one action per drawn row");
            assert!(page.table.sections.iter().all(|s| s.header.is_empty()),
                "the section name is the page's h2, never a table header");
        }
        assert_eq!(page.table.cols(), 1, "one column of cards beside the rail");
    }

    /// **The rail: one full-width stop per section, and the content is the selected section's
    /// group** — Apariencia's own leaves or the section's rows.
    #[test]
    fn the_rail_is_one_stop_per_section_after_the_rows() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("settings-rail-groups");
        let mut page = RootPage::new(EntryId(0));
        let mut groups = Vec::new();
        Focusable::<InnerHost>::groups(&page, &context(0), &mut groups);
        assert_eq!(groups.len(), 2, "the rows and the rail");
        assert_eq!(groups[0].id, GroupId(0), "the rows keep the page's own group");
        assert_eq!(groups[1].id, RAIL);
        assert_eq!(groups[1].len, Group::ALL.len(), "one stop per section");
        let first = RouteLayout::settings_rail_stop(0);
        let last = RouteLayout::settings_rail_stop(Group::ALL.len() - 1);
        assert_eq!(
            (groups[1].extent.x, groups[1].extent.y, groups[1].extent.w, groups[1].extent.h),
            (0.0, first.y, RouteLayout::SETTINGS_RAIL_W, last.y + last.h - first.y),
            "the rail's extent is the column its stops occupy"
        );
        for (stop, group) in Group::ALL.into_iter().enumerate() {
            let at = context(rail_elem(stop));
            assert_eq!(
                Focusable::<InnerHost>::group_of(&page, &rail_elem(stop), &at),
                Some(RAIL),
                "{:?}'s stop answers the rail's group",
                group
            );
            let placed = Focusable::<InnerHost>::place(&page, &rail_elem(stop), &at, At::Drawn)
                .expect("a stop has a plate");
            let plate = RouteLayout::settings_rail_stop(stop);
            assert_eq!(
                (placed.rect.x, placed.rect.y, placed.rect.w, placed.rect.h),
                (plate.x, plate.y, plate.w, plate.h),
                "stop {stop} sits where the painter draws it"
            );
            assert_eq!((plate.x, plate.w),
                (RouteLayout::SETTINGS_RAIL_SIDE, RouteLayout::SETTINGS_RAIL_W - 2.0 * RouteLayout::SETTINGS_RAIL_SIDE),
                "the stop keeps a margin at each side, never to the screen edge");
            // Entering the rail lands on the section that is up.
            assert_eq!(
                Focusable::<InnerHost>::seat(&page, RAIL, placed, &at).elem,
                rail_elem(page.state.section as usize)
            );
        }
        // Apariencia's own group replaces the rows while it is the section on screen.
        on_section(&mut page, Group::Appearance);
        let mut groups = Vec::new();
        Focusable::<InnerHost>::groups(&page, &context(0), &mut groups);
        assert_eq!(groups.len(), 2, "Apariencia's controls and the rail");
        assert_eq!(groups[0].id, APPEARANCE);
        assert_eq!(groups[0].len, APP_LEN, "four themes, six accents, two trios, three switches");
        assert_eq!(groups[1].id, RAIL);
        // A ROW still answers the rows' group, and no row's element is a stop.
        on_section(&mut page, Group::Account);
        assert_eq!(
            Focusable::<InnerHost>::group_of(&page, &0, &context(0)),
            Some(GroupId(0))
        );
        assert!(rail_index(0).is_none() && rail_index(0x4000_0000).is_none());
    }

    /// **DOWN and UP walk the stops and stop at the ends** — the rail is a column, so it cannot
    /// hand a press to anything above or below itself.
    #[test]
    fn the_arrows_walk_the_rail_and_stop_at_its_ends() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("settings-rail-arrows");
        let page = RootPage::new(EntryId(0));
        let key = |stop: usize| FocusKey {
            entry: EntryId(0),
            elem: rail_elem(stop),
        };
        for stop in 0..Group::ALL.len() - 1 {
            assert!(
                matches!(
                    Focusable::<InnerHost>::neighbour(&page, key(stop), Dir::Down, &context(0)),
                    Step::Move(k) if k.elem == rail_elem(stop + 1)
                ),
                "DOWN from stop {stop}"
            );
            assert!(
                matches!(
                    Focusable::<InnerHost>::neighbour(&page, key(stop + 1), Dir::Up, &context(0)),
                    Step::Move(k) if k.elem == rail_elem(stop)
                ),
                "UP from stop {}",
                stop + 1
            );
        }
        assert!(
            matches!(
                Focusable::<InnerHost>::neighbour(&page, key(0), Dir::Up, &context(0)),
                Step::Edge
            ),
            "UP at the top leaves the column (the page's Link sends it to the bar)"
        );
        let last = Group::ALL.len() - 1;
        assert!(matches!(
            Focusable::<InnerHost>::neighbour(&page, key(last), Dir::Down, &context(0)),
            Step::Edge
        ));
        assert_eq!(
            Focusable::<InnerHost>::reconcile(
                &page,
                FocusKey {
                    entry: EntryId(0),
                    elem: rail_elem(last + 7)
                },
                &context(0)
            )
            .elem,
            rail_elem(last),
            "an out-of-range stop clamps instead of landing on a row"
        );
    }

    /// **OK on a rail stop selects that section; RIGHT enters it.** The panel changes on the
    /// press and the rail stays lit on the chosen stop; RIGHT seats the cursor on the section's
    /// first control — the first Apariencia leaf, else the section's first row.
    #[test]
    fn ok_on_a_rail_stop_selects_its_section_and_right_enters_it() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("settings-rail-jump");
        let mut page = RootPage::new(EntryId(0));
        let seat_of = |out: &[crate::ui::machine::Stamped<InnerHost>]| {
            out.iter().find_map(|st| match &st.fx {
                Fx::Deliver(_, Delivery::Screen(ScreenEvent::Enter(Enter::Fresh { focus }))) => {
                    Some(*focus)
                }
                _ => None,
            })
        };
        for stop in 0..Group::ALL.len() {
            let want = match Group::ALL[stop] {
                Group::Appearance => app_elem(0),
                _ => 0,
            };
            let mut out = Vec::new();
            let mut present = Present::new();
            let mut fx =
                Effects::new(&mut out, MachineId::Instance(InstanceId(0)), &mut present);
            assert_eq!(
                Machine::step(
                    &mut page,
                    &ScreenEvent::Activate(rail_elem(stop)),
                    &context(rail_elem(stop)),
                    &mut fx
                ),
                Handled::Yes,
                "OK on stop {stop} is the page's press"
            );
            assert_eq!(page.state.section as usize, stop, "OK selects stop {stop}'s section");
            assert!(seat_of(&out).is_none(), "OK keeps the cursor on the rail");

            let mut out = Vec::new();
            let mut present = Present::new();
            let mut fx =
                Effects::new(&mut out, MachineId::Instance(InstanceId(0)), &mut present);
            let right = ScreenEvent::Input(InputEvent {
                at: crate::ui::machine::Tick::default(),
                source: crate::ui::machine::Source::Sdl,
                kind: InputKind::Key {
                    key: Key::Right,
                    sym: 0,
                    wcode: 0,
                    edge: Edge::Down,
                    at_edge: true,
                },
            });
            assert_eq!(
                Machine::step(&mut page, &right, &context(rail_elem(stop)), &mut fx),
                Handled::Yes,
                "RIGHT on stop {stop} is the page's press"
            );
            assert!(
                matches!(seat_of(&out), Some(FocusTarget::Elem(k)) if k.elem == want),
                "RIGHT on stop {stop} seats its first control"
            );
        }
    }

    /// **LEFT out of a row comes back to the section's stop**, which is what a visible rail
    /// promises; LEFT on the rail itself is untouched, so the page still leaves by the same key
    /// it always did.
    #[test]
    fn left_from_a_row_returns_to_its_section() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("settings-rail-left");
        let mut page = RootPage::new(EntryId(0));
        on_section(&mut page, Group::Subtitles);
        let mut out = Vec::new();
        let mut present = Present::new();
        let mut fx = Effects::new(&mut out, MachineId::Instance(InstanceId(0)), &mut present);
        let ev = ScreenEvent::Input(InputEvent {
            at: crate::ui::machine::Tick::default(),
            source: crate::ui::machine::Source::Sdl,
            kind: InputKind::Key {
                key: Key::Left,
                sym: 0,
                wcode: 0,
                edge: Edge::Down,
                at_edge: true,
            },
        });
        assert_eq!(
            Machine::step(&mut page, &ev, &context(0), &mut fx),
            Handled::Yes
        );
        let seat = out.iter().find_map(|st| match &st.fx {
            Fx::Deliver(_, Delivery::Screen(ScreenEvent::Enter(Enter::Fresh { focus }))) => {
                Some(*focus)
            }
            _ => None,
        });
        assert!(
            matches!(seat, Some(FocusTarget::Elem(k)) if k.elem == rail_elem(Group::Subtitles.index())),
            "LEFT from a subtitle row lands on the Subtitles stop"
        );
        // …but LEFT **on** the rail is not the page's press: it is the page's way out.
        let mut out = Vec::new();
        let mut present = Present::new();
        let mut fx = Effects::new(&mut out, MachineId::Instance(InstanceId(0)), &mut present);
        assert_eq!(
            Machine::step(&mut page, &ev, &context(rail_elem(0)), &mut fx),
            Handled::No
        );
    }

    #[test]
    fn a_picker_is_a_centered_dialog_over_the_root_page() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("settings-anchored-picker");
        let mut page = RootPage::new(EntryId(0));
        on_section(&mut page, Group::Playback);
        let quality = row_of(&page, crate::i18n::msg::settings_playback_quality());
        with_fx(|fx| page.activate(quality as usize, fx));
        assert_eq!(page.state.picker, Some(Field::Quality));
        let dialog = page.picker_dialog();
        let frame = page.picker_frame();
        assert_eq!(dialog.w, PICKER_W, "the canvas's selector width, at the 1920 screen");
        // **Centered on the screen** (2026-12-14), whatever row opened it, with the options under
        // the dialog's own title block.
        let (cx, cy) = (dialog.x + dialog.w * 0.5, dialog.y + dialog.h * 0.5);
        assert!((cx - crate::ui::consts::SCR_W * 0.5).abs() <= 0.5, "centered across: {dialog:?}");
        assert!((cy - crate::ui::consts::SCR_H * 0.5).abs() <= 0.5, "centered down: {dialog:?}");
        assert_eq!(frame.y, dialog.y + PICKER_HEAD_H, "the options sit under the title block");
        assert!(frame.x > dialog.x && frame.x + frame.w < dialog.x + dialog.w);
        assert!(page.picker_table.is_radio(), "a one-of-many selector draws radio rows");
        assert_eq!(page.view().table.frame.y, frame.y,
            "focus geometry follows the centered dialog, not the old full-level frame");
        with_fx(|fx| page.close_picker(fx));
    }

    #[test]
    fn the_page_header_uses_the_real_profile_version_and_display_title() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("settings-root-subtitle");
        let page = RootPage::new(EntryId(0));
        let copy = RootPage::root_subtitle("Synthetic owner");
        assert!(copy.contains("Synthetic owner"), "the active profile is the subject");
        assert!(copy.contains(crate::server::identity::VERSION),
            "the running build version is real");
        // The mockup's page has no sub-line and no header block: the rail carries the 48/600
        // "Ajustes" title and the main column its 40/600 section h2, so the table's own header
        // draws neither title nor copy.
        let view = page.view_at(None);
        assert_eq!(view.header.title, "");
        assert_eq!(view.header.copy, "");
        assert_eq!((view.table.frame.x, view.table.frame.y, view.table.frame.w, view.table.frame.h),
            (RootPage::rows_frame().x, RootPage::rows_frame().y, RootPage::rows_frame().w, RootPage::rows_frame().h));
        assert_eq!(RootPage::rows_frame().y, 246.0, "under the 40px section title");
    }

    /// **Every section heading stands in the same box as Apariencia's**: the reference's h2 is
    /// cap-top 167 with a 152 content top. The six hand-rowed sections hard-coded 164 and the
    /// heading hopped 3px every time the rail moved between them and Apariencia.
    #[test]
    fn every_section_heading_shares_the_appearance_title_box() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("settings-heading-box");
        let content = RootPage::layout().content;
        let a = RootPage::appearance_layout(content);
        let shared = RootPage::section_title_rect();
        assert_eq!(
            (shared.x, shared.y, shared.w, shared.h),
            (a.title.x, a.title.y, a.title.w, a.title.h),
            "the six row sections and Apariencia draw their heading in one box"
        );
        assert_eq!(shared.y, content.y + 15.0, "the reference's cap top: 167 at a 152 content top");
    }

    /// **The selected theme card wears the accent as a BORDER, not as its ground**: the mockup's
    /// card is `background: rgba(255,255,255,0.05); border: 3px solid <accent>`. Flooding the
    /// plate with the accent and then painting a 5% white inset over it left the card violet. One
    /// ground fill on the full card and one 3px accent ring on the selected card only.
    #[test]
    fn the_selected_theme_card_is_a_translucent_plate_with_an_accent_ring() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("theme-card-ring");
        let mut page = RootPage::new(EntryId(0));
        on_section(&mut page, Group::Appearance);
        let cx = context(rail_elem(Group::Appearance.index()));
        let log = crate::ui::draw_census::capture(|| {
            let mut f = crate::ui::screen::DrawFrame::new(&cx, crate::ui::Painter::recording());
            crate::gfx::without_frame_clear(|| Screen::<InnerHost>::draw(&mut page, &mut f));
        });
        let cards = RootPage::appearance_layout(RootPage::layout().content).cards;
        let sel = crate::ui::theme::theme_index() as usize;
        let same = |r: &Rect, c: Rect| {
            (r.x - c.x).abs() < 0.01
                && (r.y - c.y).abs() < 0.01
                && (r.w - c.w).abs() < 0.01
                && (r.h - c.h).abs() < 0.01
        };
        for (k, card) in cards.iter().enumerate() {
            let fills = log.iter().filter(|(tag, r)| *tag == 1 && same(r, *card)).count();
            let rings = log.iter().filter(|(tag, r)| *tag == 3 && same(r, *card)).count();
            assert_eq!(fills, 1, "card {k}: one ground fill, no accent plate under an inset plate");
            assert_eq!(
                rings,
                usize::from(k == sel),
                "card {k}: the accent is a 3px ring on the selected card only"
            );
        }
    }

    /// **The focus ring follows the face's border-radius** and is the lavender ring, not a white
    /// box: a theme card, an accent disc and a segmented option wear a rounded ring at 3px + 2px
    /// offset around the face, never a square around a round face (owner, 2026-12-16).
    #[test]
    fn the_focus_outline_follows_each_rounded_control() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("focus-ring-radius");
        let mut page = RootPage::new(EntryId(0));
        on_section(&mut page, Group::Appearance);
        let a = RootPage::appearance_layout(RootPage::layout().content);
        let w = crate::ui::theme::CONTROL_FOCUS_W;
        let off = crate::ui::theme::CONTROL_FOCUS_OFFSET;
        let same = |r: &Rect, c: Rect| {
            (r.x - c.x).abs() < 0.01
                && (r.y - c.y).abs() < 0.01
                && (r.w - c.w).abs() < 0.01
                && (r.h - c.h).abs() < 0.01
        };
        for (i, rect) in [(0usize, a.cards[0]), (4, a.rects[4]), (10, a.rects[10])] {
            let cx = context(app_elem(i));
            let log = crate::ui::draw_census::capture(|| {
                let mut f = crate::ui::screen::DrawFrame::new(&cx, crate::ui::Painter::recording());
                crate::gfx::without_frame_clear(|| Screen::<InnerHost>::draw(&mut page, &mut f));
            });
            let outer = rect.inset(-(off + w));
            let rings = log.iter().filter(|(tag, r)| *tag == 3 && same(r, outer)).count();
            assert_eq!(rings, 1, "leaf {i}: one rounded outline ring at the outer edge");
            let square = log
                .iter()
                .filter(|(tag, r)| *tag == 1 && same(r, Rect::new(outer.x, outer.y, outer.w, w)))
                .count();
            assert_eq!(square, 0, "leaf {i}: no square outline strips");
        }
    }

    /// **A focused row lights as the lavender plate, never the mockup's white outline box**: the
    /// owner's 2026-12-16 complaint ("el hover ese que es un cuadro blanco es horrible") retired
    /// the `.h` outline on the full-width rows of Settings and the servers list. The row's focus is
    /// one plate fill (tag 1) and one rim (tag 3) on `row.inset(2)`, with no outline strips at the
    /// old outer frame.
    #[test]
    fn a_focused_row_lights_as_a_lavender_plate_not_a_white_box() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("row-focus-plate");
        let mut page = RootPage::new(EntryId(0));
        on_section(&mut page, Group::Playback);
        let cx = context(0);
        let log = crate::ui::draw_census::capture(|| {
            let mut f = crate::ui::screen::DrawFrame::new(&cx, crate::ui::Painter::recording());
            crate::gfx::without_frame_clear(|| Screen::<InnerHost>::draw(&mut page, &mut f));
        });
        let row = RootPage::row_rect(0);
        let plate = row.inset(2.0);
        let same = |r: &Rect, c: Rect| {
            (r.x - c.x).abs() < 0.01
                && (r.y - c.y).abs() < 0.01
                && (r.w - c.w).abs() < 0.01
                && (r.h - c.h).abs() < 0.01
        };
        assert_eq!(
            log.iter().filter(|(tag, r)| *tag == 1 && same(r, plate)).count(),
            1,
            "one lavender plate fill on the row"
        );
        assert_eq!(
            log.iter().filter(|(tag, r)| *tag == 3 && same(r, plate)).count(),
            1,
            "one lavender rim on the plate"
        );
        let ring = theme::CONTROL_FOCUS_W;
        let strips = log
            .iter()
            .filter(|(tag, r)| *tag == 1 && (r.w - (row.w + 10.0)).abs() < 0.5 && (r.h - ring).abs() < 0.01)
            .count();
        assert_eq!(strips, 0, "no white outline strips around the row");
    }

    /// **Apariencia draws the mockup's controls and every press persists its own preference.**
    /// The two segmented rows too. And the arrows walk the panel in its own rows.
    #[test]
    fn appearance_persists_each_control_it_draws() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("settings-appearance");
        let mut page = RootPage::new(EntryId(0));
        let mut seen: Vec<&'static str> = Vec::new();
        for i in 0..APP_LEN {
            page.state.busy = false;
            page.pending = None;
            let mut out = Vec::new();
            let mut present = Present::new();
            let mut fx = Effects::new(&mut out, MachineId::Instance(InstanceId(0)), &mut present);
            let handled = Machine::step(
                &mut page,
                &ScreenEvent::Activate(app_elem(i)),
                &context(app_elem(i)),
                &mut fx,
            );
            assert_eq!(handled, Handled::Yes, "leaf {i} is the page's press");
            let kind = out.into_iter().find_map(|st| match &st.fx {
                Fx::App(AppFx::Preferences(cmd)) => Some(match cmd {
                    PreferenceCmd::Theme { .. } => "theme",
                    PreferenceCmd::Accent { .. } => "accent",
                    PreferenceCmd::TextScale { .. } => "text",
                    PreferenceCmd::CardLabels { .. } => "labels",
                    PreferenceCmd::BackdropBlur { .. } => "blur",
                    PreferenceCmd::TrailerAutoplay { .. } => "trailer",
                    PreferenceCmd::ShowClock { .. } => "clock",
                    _ => "other",
                }),
                _ => None,
            });
            seen.push(kind.expect("every appearance control emits a preference command"));
        }
        assert_eq!(&seen[0..4], &["theme", "theme", "theme", "theme"]);
        assert_eq!(&seen[4..10], &["accent", "accent", "accent", "accent", "accent", "accent"]);
        assert_eq!(&seen[10..13], &["text", "text", "text"]);
        assert_eq!(&seen[13..16], &["labels", "labels", "labels"]);
        assert_eq!(&seen[16..19], &["blur", "trailer", "clock"]);
        let moved = |i, dir| page.appearance_step(i, dir);
        assert!(matches!(moved(0, Dir::Right), Step::Move(FocusKey { elem, .. }) if elem == app_elem(1)));
        // Down and Up walk the settings, whatever value the cursor was on.
        for (from, to) in [(3, 4), (9, 10), (12, 13), (15, 16), (16, 17), (17, 18)] {
            let seat = RootPage::app_seat(&RootPage::app_row(to));
            assert!(RootPage::app_row(to).contains(&seat));
            assert!(matches!(moved(from, Dir::Down), Step::Move(k) if k.elem == app_elem(seat)), "{from}");
            let back = RootPage::app_seat(&RootPage::app_row(from));
            assert!(matches!(moved(to, Dir::Up), Step::Move(k) if k.elem == app_elem(back)), "{to}");
        }
        assert!(matches!(moved(9, Dir::Right), Step::Edge), "a setting's last value is an edge");
        assert!(matches!(moved(18, Dir::Down), Step::Edge));
        assert!(matches!(moved(2, Dir::Up), Step::Edge));
    }
}
