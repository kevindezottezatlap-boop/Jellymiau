//! The owned person page for restructure phase 7: a measured header over the person's films and
//! shows, which are the whole filmography the server holds. Shelves, biography panel and animation share
//! the UI system, while navigation and focus are explicit contracts:
//! the engine is the only cursor, card keys preserve item identity across store reshapes, and page
//! changes leave through `ContentReq` effects. The Person owner observes the
//! visible session generation and retires credential-bound metadata on identity changes; its
//! normal store landing rebuilds this page without reopening it.
//!
//! **The biography sheet left in phase 10** (`screens::person_bio`, `ContentPanel::Bio`): it is a
//! `Style::Alert` surface on the container tree, so its input, its phase and its teardown are the
//! container's and this page neither intercepts keys for it nor hides it. What stays here is the
//! GATE — the panel is offered exactly when the `MORE` mark is drawn, and both read
//! [`PersonScreen::bio_more`]: the answer `header_flow` measured over this header's own column
//! width, never a fresh wrap per frame.

use std::ffi::CString;

use crate::person::{Person, NSHELF};
use crate::registry::ServerId;
use crate::catalog::CatalogMovie;
use crate::stores::person::PersonCmd;
use crate::ui::card_row::{self, CardRow, RowStyle};
use crate::ui::consts::*;
use crate::ui::label::{Label, VAlign};
use crate::ui::machine::{
    Canon, Cx, Edge, Effects, EntryId, GroupId, Handled, InputEvent, InputKind, Key, Leave,
    LogicalState, Machine, Measure, Tick,
};
use crate::ui::present::{PresentEvent, Provenance};
use crate::ui::screen::{
    Activate, At, AxisMask, By, Dir, DrawFrame, EdgeRule, ElemKind, FocusSource, Focusable,
    GroupKind, GroupSpec, HitSource, Hover, Link, Placed, RenderStrategy, Screen, ScreenEvent,
    Seat, Step, Stop,
};
#[cfg(test)]
use crate::ui::screen::Enter;
use crate::ui::text_view::TextView;
use crate::ui::theme;
use crate::ui::widgets::{Art, PageGround, StatusKind, StatusOverlay};
use crate::ui::{Column, Env, Painter, Rect, ScrollColumn, View};

use super::registry::{
    AppFx, CardIdentity, CardKeys, CardPageMemory, ContentArg, ContentLike, ContentReq, PageMemory, PersonLike,
};

// -------------------------------------------------------------------------------------------
// element-key + group-id namespace (module doc: "Element-key namespace")
// -------------------------------------------------------------------------------------------

const HEADER_ELEM: u32 = 0;
/// The cursor's place while the shelves are still on their way: nothing is drawn for it.
const ENTRY_ELEM: u32 = 1;
const FIRST_CARD_ELEM: u32 = 0x1000;

const HEADER_GROUP: GroupId = GroupId(1);
/// `GroupId(0)`, the container's own fresh-mount target: the page opens here and hands the cursor to
/// the first card when a shelf lands, so a landing cannot leave it on the wrong thing.
const ENTRY_GROUP: GroupId = GroupId(0);
const SHELF_GROUP: [GroupId; NSHELF] = [GroupId(2), GroupId(3)];

/// Where an element key falls in this screen's own row model — the one place the `u32` namespace
/// is decoded, so `on_header`/`focus_pos`'s legacy jobs (deriving "which row" from a struct field)
/// become "which row" derived from the key the engine handed back instead.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Located {
    Header,
    Entry,
    Shelf(usize, usize),
}

// -------------------------------------------------------------------------------------------
// geometry constants — the shared person header, biography
// -------------------------------------------------------------------------------------------

/// The portrait's HEIGHT. 320 until the header moved below Back (#629): at 264 the first shelf
/// still fits at rest.
const PORTRAIT_EXP: f32 = 264.0;
const PORTRAIT_BARE: f32 = 220.0;
/// The cast card's own request, so arriving from one finds its picture already decoded.
const PORTRAIT_RES: (std::os::raw::c_int, std::os::raw::c_int) = (300, 450);
/// The portrait wears the cast card's 2:3 shape: the photos are 2:3, and the circle it used to be
/// cut a third of each one away, which read as zoomed in on the face.
const fn portrait_w(h: f32) -> f32 {
    h * RowStyle::CAST.w / RowStyle::CAST.h
}
// Clear of the Back disc, which stands in the same corner. The mock of 2026-09-19 put the portrait
// on the page's top margin, before the page drew a Back of its own, and the disc covered it (#629).
const HEADER_TOP: f32 = crate::ui::consts::MARGIN_Y + crate::ui::widgets::BACK_DISC_D + theme::space::SM;
const BAND_GAP: f32 = theme::space::XL;
// The owner's reference mock, 2026-09-19: name→roles measures one rung tighter than the shipped
// `LG` — the header reads as one tight block rather than a loose stack.
const META_GAP: f32 = theme::space::MD;
// The owner's reference mock, 2026-09-19: roles→Born/Died measures the SAME rung as the line
// above it (`MD`), not the tighter `SM` the two lines shipped with — they no longer read as one
// fact split across two lines, so they no longer sit closer than the gap above them.
const LIFE_GAP: f32 = theme::space::MD;
// The highlight BOX, not the prose, keeps `space::MD` (24) from the facts line above it (design:
// the bio highlight sits `--space-md` below the dates line) — and the box itself pads the prose by
// `HL_PAD_Y` on every side, so the cap-to-prose gap this measures to has to carry both.
const BIO_GAP: f32 = theme::space::MD + HL_PAD_Y;
const SHELF_COUNT_GAP: f32 = theme::space::SM;
const fn text_w_const(d: f32) -> f32 {
    SCR_W - MARGIN_X - (MARGIN_X + portrait_w(d) + BAND_GAP)
}
const BIO_W: f32 = text_w_const(PORTRAIT_EXP);
/// **The header shows the WHOLE biography** (the owner's 2026-11-10 pass: "la bio completa sin
/// botón más"). It used to be cut to three lines behind a pinned `MORE` mark; the mark is gone with
/// it, because a page that scrolls does not need an accordion — and a mark that only exists to undo
/// a truncation is furniture. The alert panel behind that mark is retired with it.
const BIO_LINES: usize = 0;
const BIO_LEAD: f32 = 40.0;
/// A biography too long for the first shelf to fit under it is set one size smaller.
const BIO_SMALL_LEAD: f32 = 34.0;
/// The tallest header that still leaves room for the whole first shelf at rest.
fn header_room() -> f32 {
    SCR_H - BOTTOM_PAD - HEADER_TOP - BAND_GAP_TO_SHELF - shelf_block_h_at(card_row::under_band(1.0))
}
const HL_PAD_X: f32 = 26.0;
const HL_PAD_Y: f32 = 24.0;
#[allow(dead_code)] // The mark it spaced is retired with the truncation (`BIO_LINES = 0`).
const BIO_MORE_GAP: f32 = theme::space::LG;
const BAND_GAP_TO_SHELF: f32 = theme::space::MD;
const SHELF_GAP: f32 = UNDER_LABEL_AIR;
const SHELF_LABEL_H: f32 = TITLE_DY + CARD_DY;
/// About the cast's own size, so the header, a whole shelf and its titles fit one screen, and so do both
/// shelves once the header has scrolled away.
const SHELF_STYLE: RowStyle = RowStyle { w: 188.0, h: 282.0, ..RowStyle::HOME };
const TOP_MARGIN: f32 = HEADER_TOP;
const BOTTOM_PAD: f32 = crate::ui::consts::MARGIN_Y;



// -------------------------------------------------------------------------------------------
// pure store-shape predicates (ported from `ui/person.rs`, `Scene`-independent already there)
// -------------------------------------------------------------------------------------------

/// The shelf kinds that have content, in flow order, and how many.
fn present(p: &Person) -> ([usize; NSHELF], usize) {
    let mut v = [0usize; NSHELF];
    let mut n = 0;
    for k in 0..NSHELF {
        if !p.shelf(k).is_empty() {
            v[n] = k;
            n += 1;
        }
    }
    (v, n)
}

fn nshelves(p: &Person) -> usize {
    present(p).1
}

/// Still waiting for the first shelf?
fn awaiting_shelves(p: &Person) -> bool {
    nshelves(p) == 0 && !p.landed
}

// -------------------------------------------------------------------------------------------
// Header measurement uses explicit meta/life presence flags, so the pure layout remains
// testable without a PersonScreen or server data.
// -------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct HeaderFlow {
    bio_truncated: bool,
    exp_h: f32,
    exp_d: f32,
    portrait_y: f32,
    name_y: f32,
    meta_y: Option<f32>,
    life_y: Option<f32>,
    bio_y: Option<f32>,
    /// The biography is set at the smaller size (`BIO_SMALL_LEAD`).
    bio_small: bool,
}

/// Pure over the facts it needs, so it is testable with no `Person`/`PersonScreen` in scope.
fn header_flow(
    pending: bool,
    bio: &str,
    has_roles: bool,
    has_life: bool,
    measure: &dyn Measure,
) -> HeaderFlow {
    let mut f = HeaderFlow::default();
    let mut y = measure.cap_h(theme::size::DISPLAY);
    if pending || has_roles {
        y += META_GAP;
        f.meta_y = Some(y);
        y += measure.cap_h(theme::size::LABEL);
    }
    if pending || has_life {
        y += if f.meta_y.is_some() {
            LIFE_GAP
        } else {
            META_GAP
        };
        f.life_y = Some(y);
        // The life line draws at `CAPTION` (see `draw_header`'s loop), not `LABEL` — advancing by
        // the wrong rung's cap height left a few px of drift between the pending skeleton's
        // reserved band and the loaded line's actual one.
        y += measure.cap_h(theme::size::CAPTION);
    }
    if pending || !bio.is_empty() {
        y += BIO_GAP;
        f.bio_y = Some(y);
        y += if pending && bio.is_empty() {
            BIO_LEAD * BIO_LINES as f32
        } else {
            f.bio_small = y + bio_view(bio, false, measure).measure_h(BIO_W) > header_room();
            let view = bio_view(bio, f.bio_small, measure);
            f.bio_truncated = view.truncates(BIO_W);
            view.measure_h(BIO_W)
        };
    }
    let bare = !pending && f.meta_y.is_none() && f.life_y.is_none() && f.bio_y.is_none();
    f.exp_d = if bare { PORTRAIT_BARE } else { PORTRAIT_EXP };
    f.exp_h = y.max(f.exp_d);
    if bare {
        f.portrait_y = (f.exp_h - f.exp_d) * 0.5;
        let ty = (f.exp_h - y) * 0.5;
        f.name_y = ty;
        for v in [&mut f.meta_y, &mut f.life_y, &mut f.bio_y]
            .into_iter()
            .flatten()
        {
            *v += ty;
        }
    }
    f
}

fn bio_view<'a>(bio: &'a str, small: bool, measure: &'a dyn Measure) -> TextView<'a> {
    TextView::new(
        bio,
        if small { theme::size::LABEL } else { theme::size::BODY },
        theme::TEXT_READING,
    )
    .with_measure(measure)
    .leading(if small { BIO_SMALL_LEAD } else { BIO_LEAD })
    .max_lines(BIO_LINES)
}

fn text_w(d: f32) -> f32 {
    SCR_W - MARGIN_X - col_x(d)
}

fn col_x(d: f32) -> f32 {
    MARGIN_X + portrait_w(d) + BAND_GAP
}

fn cstr_elide(s: &str, w: f32, sz: std::os::raw::c_int, bold: std::os::raw::c_int, measure: &dyn Measure) -> CString {
    if s.is_empty() {
        return CString::default();
    }
    let elided = crate::text::elide_by(s, w, false, |t| measure.width_str(t, sz, bold != 0));
    CString::new(elided).unwrap_or_default()
}

fn shelf_block_h_at(band: f32) -> f32 {
    SHELF_LABEL_H + SHELF_STYLE.h + band
}

fn reveal_block(cur: f32, top: f32, h: f32, content: f32) -> f32 {
    let lo = top + h - (SCR_H - BOTTOM_PAD);
    let hi = top - TOP_MARGIN;
    card_row::reveal(cur, lo, hi, (content - SCR_H).max(0.0))
}

// -------------------------------------------------------------------------------------------
// the scroll flow — a `Column` view parameterised by the frame's own `focus_child`, since focus
// is the engine's rather than a `Scene` field (module doc)
// -------------------------------------------------------------------------------------------

/// Flow child 0 = the band (header + entry pill); 1.. = the present shelves — mirrors
/// `ui/person.rs`'s `impl Column for Scene`, with the live-vs-destination band split retained as
/// the `settled` flag (`Settled` there, folded into one type here since the only thing that ever
/// differed between them was which `under_band` a shelf reports).
struct Flow<'a> {
    screen: &'a PersonScreen,
    person: &'a Person,
    /// Which flow child holds focus THIS FRAME (0 = band, i+1 = the i'th present shelf), derived
    /// once by the caller from `cx.focus.current` — see [`PersonScreen::flow_child`].
    focus_child: Option<usize>,
    /// The engine's current element, kept only in this stack-lived draw view so the band can tell
    /// its header and entry controls apart without storing a cursor on the screen.
    focus_elem: Option<u32>,
    /// `true` measures every shelf's band at its DESTINATION (open on the focused shelf, closed on
    /// the rest) rather than wherever its spring has it — what a scroll TARGET must be computed
    /// against (`ui/person.rs`'s `Settled`/`scroll_target` doc has the full argument).
    settled: bool,
}

impl Column for Flow<'_> {
    fn len(&self) -> usize {
        1 + nshelves(self.person)
    }
    fn height(&self, i: usize) -> f32 {
        if i == 0 {
            return self.screen.header.exp_h;
        }
        let band = if self.settled {
            card_row::under_band((self.focus_child == Some(i)) as i32 as f32)
        } else {
            let (kinds, n) = present(self.person);
            match kinds[..n].get(i - 1) {
                Some(&kind) => self.screen.shelves[kind].under_band(),
                None => 0.0,
            }
        };
        shelf_block_h_at(band)
    }
    fn gap_before(&self, i: usize) -> f32 {
        if i == 1 {
            BAND_GAP_TO_SHELF
        } else {
            SHELF_GAP
        }
    }
    fn focus_child(&self) -> Option<usize> {
        self.focus_child
    }
    fn draw_child(&self, i: usize, env: &Env, p: Painter, measure: &dyn crate::ui::machine::Measure) {
        debug_assert!(
            !self.settled,
            "the settled flow is a measurement, never a draw"
        );
        if i == 0 {
            self.screen.draw_header(p, self.person, self.focus_elem, measure);
            return;
        }
        let (kinds, n) = present(self.person);
        if let Some(&kind) = kinds[..n].get(i - 1) {
            self.screen
                .draw_shelf(p, env, self.person, kind, self.focus_child == Some(i), measure);
        }
    }
}

fn content_h(col: &ScrollColumn, c: &impl Column) -> f32 {
    let last = c.len().saturating_sub(1);
    col.child_top(c, last) + c.height(last) + BOTTOM_PAD
}

fn scroll_target(col: &ScrollColumn, live: &Flow<'_>, settled: &Flow<'_>) -> f32 {
    let Some(fi) = live.focus_child else {
        return 0.0;
    };
    // The first shelf rests under the header whenever both fit, so going back up brings it back.
    if fi == 1 && !live.screen.header_reachable(live.person) {
        return 0.0;
    }
    reveal_block(
        col.scroll.pos,
        col.child_top(settled, fi),
        settled.height(fi),
        content_h(col, settled),
    )
}

// -------------------------------------------------------------------------------------------
// the stable-key shelf `Focusable`
// -------------------------------------------------------------------------------------------

/// One shelf's `Focusable` geometry. `keys[col]` is stable for the catalog item's identity, so a
/// landing may move an item between shelves without moving the engine cursor off that item.
struct OffsetShelf<'a> {
    row: &'a CardRow,
    keys: Vec<u32>,
    row_y: f32,
    group: GroupId,
    entry: EntryId,
    extent: Rect,
}

impl<'a> OffsetShelf<'a> {
    fn col_of(&self, elem: u32) -> Option<usize> {
        self.keys.iter().position(|&key| key == elem)
    }
}

impl<H: ContentLike> Focusable<H> for OffsetShelf<'_> {
    fn groups(&self, _cx: &Cx<'_, H>, out: &mut Vec<GroupSpec>) {
        out.push(GroupSpec {
            id: self.group,
            kind: GroupKind::Row { wrap: false },
            seat: Seat::Remembered,
            reachable: AxisMask::BOTH,
            edge: [EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Stop, EdgeRule::Stop],
            extent: self.extent,
            len: self.keys.len(),
            elem: ElemKind::Card,
        });
    }
    fn group_of(&self, key: &u32, _cx: &Cx<'_, H>) -> Option<GroupId> {
        self.col_of(*key).map(|_| self.group)
    }
    fn neighbour(
        &self,
        key: crate::ui::machine::FocusKey<u32>,
        dir: Dir,
        _cx: &Cx<'_, H>,
    ) -> Step<u32> {
        let Some(i) = self.col_of(key.elem) else {
            return Step::Edge;
        };
        match dir {
            Dir::Left if i > 0 => Step::Move(shelf_key_from(self, i - 1)),
            Dir::Right if i + 1 < self.keys.len() => Step::Move(shelf_key_from(self, i + 1)),
            _ => Step::Edge,
        }
    }
    fn place(&self, key: &u32, _cx: &Cx<'_, H>, at: At) -> Option<Placed> {
        let i = self.col_of(*key)?;
        let pitch = SHELF_STYLE.w + SHELF_STYLE.gap;
        let rest = card_row::tile_rect(
            i,
            SHELF_STYLE.margin_x,
            pitch,
            self.row.scroll_x(),
            self.row_y,
            (SHELF_STYLE.w, SHELF_STYLE.h),
        );
        let s = match at {
            At::Drawn => self.row.scale(i),
            At::SpringTarget => {
                if self.row.focus() == i as i32 {
                    SHELF_STYLE.focus_scale
                } else {
                    1.0
                }
            }
        };
        Some(Placed {
            rect: rest.scaled(s),
            rest_rect: rest,
            clip: self.extent,
            index: Some(i as u32),
        })
    }
    fn reconcile(
        &self,
        want: crate::ui::machine::FocusKey<u32>,
        _cx: &Cx<'_, H>,
    ) -> crate::ui::machine::FocusKey<u32> {
        let i = self.col_of(want.elem).unwrap_or(0);
        shelf_key_from(self, i.min(self.keys.len().saturating_sub(1)))
    }
    fn seat(
        &self,
        _g: GroupId,
        from: Placed,
        _cx: &Cx<'_, H>,
    ) -> crate::ui::machine::FocusKey<u32> {
        let pitch = SHELF_STYLE.w + SHELF_STYLE.gap;
        let cx_ = from.rect.x + from.rect.w * 0.5;
        let guess = ((cx_ - SHELF_STYLE.margin_x + self.row.scroll_x()) / pitch).max(0.0) as usize;
        let from_i = from.index.map_or(guess, |i| i as usize);
        let i = card_row::column_near_x(
            cx_,
            SHELF_STYLE.margin_x,
            pitch,
            SHELF_STYLE.w,
            self.row.scroll_x(),
            self.keys.len(),
            from_i,
        );
        shelf_key_from(self, i)
    }
}

fn shelf_key_from(s: &OffsetShelf<'_>, col: usize) -> crate::ui::machine::FocusKey<u32> {
    crate::ui::machine::FocusKey {
        entry: s.entry,
        elem: s.keys.get(col).copied().unwrap_or(HEADER_ELEM),
    }
}

// -------------------------------------------------------------------------------------------
// the screen
// -------------------------------------------------------------------------------------------

/// The person / actor page (restructure spec §13, phase 7).
pub(crate) struct PersonScreen {
    entry: EntryId,
    // ---- identity, fixed at construction; re-issued to the store on `Enter` (module doc: "an
    // Enter, fresh or restored, re-opens" — this Bridge's PersonStore holds one person, so
    // returning to a covered instance must re-claim it through an addressed effect) ----
    sid: ServerId,
    key: String,
    guid: String,
    name: String,
    thumb: String,

    // ---- logical state the engine cannot derive ----
    /// Set the moment an explicit D-pad press lands on (or stays on) the header — never by a data
    /// landing that merely leaves the header as the only row. See [`bio_mark_visible`].
    header_marked: bool,
    /// Stable item-key interning. This maps identities to engine elements; it never stores which
    /// element is focused.
    cards: CardKeys,
    /// One-shot return hydration. While set, a known engine card key may remain unpublished until
    /// that card's own source answers; the engine remains the sole owner of the key itself.
    return_pending: bool,
    /// This page has already asked the Person store to close the slot it owned. §3.4's
    /// `pop_sequence` delivers `WillLeave(ForGood)` AND `Unmount` to the same body, and both land
    /// in the teardown arm below; an un-latched `self.person(cx).is_some()` guard there reads a
    /// slot this page has already disclaimed by the time the second event arrives, because the
    /// first `Close` crosses `AppFx::Store` and is still queued rather than applied — and so
    /// emits a SECOND non-idempotent `Close`. Not hashed: it is teardown bookkeeping for one
    /// event pair, never a property of the page's logical shape. Mirrors
    /// `screens/detail/mod.rs`'s `teardown_cleared` exactly (#119, #126).
    teardown_closed: bool,

    // ---- render cache: animation (never hashed; a spring position is not logical state) ----
    shelves: [CardRow; NSHELF],
    scroll: ScrollColumn,
    amb: PageGround,
    amb_seeded: bool,
    /// Skeleton spinner clock, in ms — cached each tick from [`spin_phase`](Self::spin_phase)'s
    /// `advance`.
    spin_ms: f32,
    /// The underlying clock for [`spin_ms`](Self::spin_ms) (`motion::Phase`, phase 12 D4): reports
    /// `Motion` from inside its own `advance` rather than the raw `+= dt` this used to be, with
    /// `fx.note(Motion)` a separate line further down `tick`.
    spin_phase: crate::ui::motion::Phase,

    // ---- render cache: baked text runs + measured flow, rebuilt only when the store lands ----
    name_c: CString,
    /// The life line's parts, in flow order (`Born …`, the birthplace, `Died …`, each absent
    /// rather than blank) — drawn through `widgets::dotted_run`, which owns the `·` ink itself, so
    /// this is never joined into one string the way `name_c`/the shelf-count runs are.
    life_parts: Vec<String>,
    shelf_count_c: [CString; NSHELF],
    header: HeaderFlow,
    header_dirty: bool,
    links_c: Vec<Link>,
    covered_ready_c: bool,
}

impl LogicalState for PersonScreen {
    fn write(&self, w: &mut Canon) {
        w.u32(self.entry.0)
            .u32(self.sid.raw() as u32)
            .str(&self.key)
            .str(&self.guid)
            .str(&self.name)
            .str(&self.thumb)
            .bool(self.header_marked)
            .bool(self.return_pending)
            .u32(self.cards.next)
            .u32(self.cards.len() as u32);
        for card in &self.cards.keys {
            w.u32(card.sid.raw() as u32).str(&card.rk).u32(card.elem);
        }
    }

    fn probe(&self, out: &mut String) {
        out.push_str(&format!(
            "person sid={} key={} marked={} return_pending={} card_keys={} next_elem={}",
            self.sid.raw(),
            self.key,
            self.header_marked,
            self.return_pending,
            self.cards.len(),
            self.cards.next
        ));
    }
}


/// A person's age in whole years, from the two ISO dates the server sends (`""` when unknown).
/// `None` when the birth date cannot be read: no birth, no age — the page simply does not say it.
///
/// `now` is the calendar's own year taken from `today_iso`, which the caller does not have to pass:
/// this is display arithmetic on a biography, not a domain clock.
fn person_age(born: &str, died: &str) -> Option<i64> {
    let birth_year = crate::ui::fmt::year_of(born)?;
    let end_year = if died.trim().is_empty() {
        crate::ui::fmt::current_year()?
    } else {
        crate::ui::fmt::year_of(died)?
    };
    (end_year >= birth_year).then_some(end_year - birth_year)
}

impl PersonScreen {
    pub(crate) const SHAPE: &'static str = "PersonScreen{entry:EntryId,sid:ServerId,key:String,guid:String,name:String,thumb:String,header_marked:bool,return_pending:bool,next_card_elem:u32,card_keys:[{sid:ServerId,rk:String,elem:u32}]}";

    /// Mount a person from the header a cast row handed in —
    /// mirrors `PersonCmd::Open`'s fields exactly. Issues the store command directly; see the
    /// module doc for why an `Enter` (fresh OR restored) does so again rather than assuming the
    /// single-slot store still holds this instance's data.
    pub(crate) fn new(
        entry: EntryId,
        sid: ServerId,
        key: String,
        guid: String,
        name: String,
        thumb: String,
    ) -> Self {
        Self {
            entry,
            sid,
            key,
            guid,
            name,
            thumb,
            header_marked: false,
            cards: CardKeys::new(FIRST_CARD_ELEM),
            return_pending: false,
            teardown_closed: false,
            shelves: [CardRow::new(); NSHELF],
            scroll: ScrollColumn::new(HEADER_TOP, TOP_MARGIN),
            amb: PageGround::new(),
            amb_seeded: false,
            spin_ms: 0.0,
            spin_phase: crate::ui::motion::Phase::default(),
            name_c: CString::default(),
            life_parts: Vec::new(),
            shelf_count_c: [CString::default(), CString::default()],
            header: HeaderFlow::default(),
            header_dirty: true,
            links_c: Vec::new(),
            covered_ready_c: false,
        }
    }

    /// Claim this Bridge's Person owner for this identity through the addressed store effect.
    fn request_store<H: ContentLike + PersonLike>(&mut self, fx: &mut Effects<'_, H>) {
        fx.push(crate::ui::machine::Fx::App(AppFx::Store(
            crate::stores::StoreId::Person,
            crate::stores::StoreCmd::Person(PersonCmd::Open {
            sid: self.sid,
            key: self.key.clone(),
            guid: self.guid.clone(),
            name: self.name.clone(),
            thumb: self.thumb.clone(),
            }),
        )));
        self.header_dirty = true;
        self.amb_seeded = false;
    }

    fn person<'a, H: PersonLike>(&self, cx: &Cx<'a, H>) -> Option<&'a Person> {
        H::person(cx).current().filter(|p| {
            crate::registry::same_item((p.sid, p.key.as_str()), (self.sid, self.key.as_str()))
        })
    }

    fn sync_card_keys<H: PersonLike>(&mut self, cx: &Cx<'_, H>) {
        let Some(p) = self.person(cx) else {
            return;
        };
        let shelved = (0..NSHELF).flat_map(|kind| p.shelf(kind).iter());
        self.cards.intern_all(shelved.map(|item| (item.sid, item.rk.as_str())), "person");
    }

    fn refresh_store_cache<H: PersonLike>(&mut self, cx: &Cx<'_, H>) {
        self.sync_card_keys(cx);
        self.links_c.clear();
        self.covered_ready_c = false;
        let Some(person) = self.person(cx) else { return };
        self.covered_ready_c = !H::person(cx).loading();
        let (kinds, n) = present(person);
        if let Some(&first) = kinds[..n].first().filter(|_| self.header_reachable(person)) {
            self.links_c.push(Link { from: HEADER_GROUP, dir: Dir::Down, to: SHELF_GROUP[first] });
            self.links_c.push(Link { from: SHELF_GROUP[first], dir: Dir::Up, to: HEADER_GROUP });
        }
        for pair in kinds[..n].windows(2) {
            self.links_c.push(Link { from: SHELF_GROUP[pair[0]], dir: Dir::Down, to: SHELF_GROUP[pair[1]] });
            self.links_c.push(Link { from: SHELF_GROUP[pair[1]], dir: Dir::Up, to: SHELF_GROUP[pair[0]] });
        }
    }

    pub(crate) fn restore(&mut self, memory: &CardPageMemory) {
        self.cards.merge(&memory.cards, FIRST_CARD_ELEM, "person");
        self.header_marked |= memory.header_marked;
    }

    fn memory(&self) -> CardPageMemory {
        CardPageMemory { cards: self.cards.clone(), header_marked: self.header_marked }
    }

    fn elem_for(&self, item: &CatalogMovie) -> Option<u32> {
        self.cards.elem_for(item.sid, &item.rk)
    }

    fn card_for_elem(&self, elem: u32) -> Option<&CardIdentity> {
        self.cards.get(elem)
    }

    /// Retire return hydration only after the engine's saved card has an answer from its own
    /// source. A page-level `landed` is intentionally not consulted: another server may already
    /// have populated a shelf while this card's server is still resolving or retrying.
    fn settle_return_pending<H: ContentLike + PersonLike>(&mut self, cx: &Cx<'_, H>) {
        if !self.return_pending {
            return;
        }
        let Some(elem) = cx
            .focus
            .current
            .filter(|focus| focus.entry == self.entry)
            .map(|focus| focus.elem)
        else {
            return;
        };
        let Some(sid) = self.card_for_elem(elem).map(|card| card.sid) else {
            self.return_pending = false;
            return;
        };
        let Some(person) = self.person(cx) else {
            return;
        };
        if self.locate(person, elem).is_some() || !crate::person::media_resolving(person, sid) {
            self.return_pending = false;
        }
    }

    fn locate(&self, p: &Person, elem: u32) -> Option<Located> {
        if elem == HEADER_ELEM {
            return Some(Located::Header);
        }
        if elem == ENTRY_ELEM {
            return Some(Located::Entry);
        }
        let id = self.cards.get(elem)?;
        for kind in 0..NSHELF {
            if let Some(col) = p.shelf(kind).iter().position(|m| {
                crate::registry::same_item((m.sid, m.rk.as_str()), (id.sid, id.rk.as_str()))
            }) {
                return Some(Located::Shelf(kind, col));
            }
        }
        None
    }

    fn shelf_key(&self, p: &Person, kind: usize, col: usize) -> crate::ui::machine::FocusKey<u32> {
        let elem = p
            .shelf(kind)
            .get(col)
            .and_then(|m| self.elem_for(m))
            .unwrap_or(HEADER_ELEM);
        crate::ui::machine::FocusKey {
            entry: self.entry,
            elem,
        }
    }

    fn refresh_runs(&mut self, p: &Person, measure: &dyn Measure) {
        let w = text_w(PORTRAIT_EXP);
        self.name_c = cstr_elide(&p.name, w, theme::size::DISPLAY, 1, measure);

        // Roles and life are drawn through `widgets::dotted_run` now (see `draw_header`), which
        // owns the `·` ink itself and elides nothing — `MAX_ROLES`/the fixed life-fact count are
        // this line's width safety, the way the cap on any other fixed-vocabulary run is, so the
        // per-character `cstr_elide` this used to run is no longer needed. Birthplace is its own
        // part now (design: "Born …" · birthplace · "Died …"), not glued onto Born with a comma —
        // it no longer depends on a birth date being known.
        self.life_parts = Vec::new();
        let born = crate::ui::fmt::pretty_date(&p.born, 0);
        if !born.is_empty() {
            self.life_parts.push(crate::i18n::msg::browse_person_born(&born));
        }
        if !p.birthplace.is_empty() {
            self.life_parts.push(p.birthplace.clone());
        }
        let died = crate::ui::fmt::pretty_date(&p.died, 0);
        if !died.is_empty() {
            self.life_parts.push(crate::i18n::msg::browse_person_died(&died));
        }
        // **The age** (the owner's 2026-11-10 pass: "edad, nacimiento"). Computed from the birth and
        // death dates the server already sends, so it needs no new field: a living person's age is
        // today minus the birth, a late one's is the span between the two.
        if let Some(age) = person_age(&p.born, &p.died) {
            self.life_parts.push(crate::i18n::msg::browse_person_age(age));
        }

        for k in 0..NSHELF {
            self.shelf_count_c[k] = match p.total(k) {
                0 => CString::default(),
                n => CString::new(crate::i18n::current().number(n as i64)).unwrap_or_default(),
            };
        }
    }

    fn remeasure_header(&mut self, p: &Person, measure: &dyn Measure) {
        self.refresh_runs(p, measure);
        self.header = header_flow(
            crate::person::facts_pending(p),
            &p.bio,
            !p.roles.is_empty(),
            !self.life_parts.is_empty(),
            measure,
        );
        self.header_dirty = false;
    }

    /// Which flow child (0 = band, i+1 = the i'th present shelf) the given element sits in — the
    /// engine-driven replacement for `on_header`/`focus_pos`'s job of deriving "which row" from a
    /// struct field.
    fn flow_child(&self, p: &Person, elem: Option<u32>) -> Option<usize> {
        match elem.and_then(|e| self.locate(p, e))? {
            Located::Header | Located::Entry => Some(0),
            Located::Shelf(kind, _) => {
                let (kinds, n) = present(p);
                kinds[..n]
                    .iter()
                    .position(|&k| k == kind)
                    .map(|pos| pos + 1)
            }
        }
    }

    fn focused_movie_in<'a>(&self, p: &'a Person, elem: Option<u32>) -> Option<&'a CatalogMovie> {
        match elem.and_then(|e| self.locate(p, e))? {
            Located::Shelf(kind, col) => p.shelf(kind).get(col),
            _ => None,
        }
    }

    pub(crate) fn focused_item<'a, H: PersonLike>(
        &self,
        focus: Option<crate::ui::machine::FocusKey<u32>>,
        cx: &Cx<'a, H>,
    ) -> Option<&'a CatalogMovie> {
        let p = self.person(cx)?;
        self.focused_movie_in(p, focus.filter(|k| k.entry == self.entry).map(|k| k.elem))
    }

    /// The zero-area geometric anchor. Keeping this separate from [`Self::header_rect`] lets DOWN
    /// project to the first shelf tile without making the drawn biography impossible to click.
    fn header_anchor(&self) -> Rect {
        Rect::new(MARGIN_X, HEADER_TOP, 0.0, self.header.exp_h.max(1.0))
    }

    /// The actual drawn/clickable header band. `place` and the hit-map stop both return this exact
    /// rectangle.
    fn header_rect(&self) -> Rect {
        Rect::new(
            MARGIN_X,
            HEADER_TOP,
            SCR_W - 2.0 * MARGIN_X,
            self.header.exp_h.max(1.0),
        )
    }

    /// **Is the header a stop?** Only when it has to be: with nothing under it yet, or when it is so
    /// tall that the first shelf scrolls it away and UP is how the biography comes back. Otherwise
    /// it is all in view, does nothing, and would swallow a press of UP on the way to Back.
    fn header_reachable(&self, p: &Person) -> bool {
        nshelves(p) == 0 || self.header.exp_h > header_room()
    }

    /// A shelf's absolute SCREEN-space row-y, given its flow position among the present shelves —
    /// `ui/person.rs`'s `shelf_row_y`, ported: the one vertical geometry the layout and the focus
    /// engine's `place`/`groups` must share.
    fn shelf_row_y(&self, p: &Person, pos: usize) -> f32 {
        self.scroll.child_top(&self.live_flow(p, None), pos + 1) - self.scroll.scroll.pos
            + SHELF_LABEL_H
    }

    fn live_flow<'a>(&'a self, p: &'a Person, focus_elem: Option<u32>) -> Flow<'a> {
        Flow {
            screen: self,
            person: p,
            focus_child: self.flow_child(p, focus_elem),
            focus_elem,
            settled: false,
        }
    }

    fn settled_flow<'a>(&'a self, p: &'a Person, focus_elem: Option<u32>) -> Flow<'a> {
        Flow {
            screen: self,
            person: p,
            focus_child: self.flow_child(p, focus_elem),
            focus_elem,
            settled: true,
        }
    }

    fn offset_shelf<'a>(&'a self, p: &'a Person, kind: usize) -> Option<OffsetShelf<'a>> {
        let keys: Vec<u32> = p
            .shelf(kind)
            .iter()
            .filter_map(|m| self.elem_for(m))
            .collect();
        if keys.is_empty() {
            return None;
        }
        let (kinds, tot) = present(p);
        let pos = kinds[..tot].iter().position(|&k| k == kind)?;
        Some(OffsetShelf {
            row: &self.shelves[kind],
            keys,
            row_y: self.shelf_row_y(p, pos),
            group: SHELF_GROUP[kind],
            entry: self.entry,
            extent: Rect::new(0.0, self.shelf_row_y(p, pos), SCR_W, SHELF_STYLE.h),
        })
    }

    fn tick<H: ContentLike + PersonLike>(&mut self, t: Tick, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        let dt = t.dt();
        let cur = cx.focus.current.map(|k| k.elem);
        self.refresh_store_cache(cx);
        let Some(p) = self.person(cx) else {
            // Nothing is drawn while `person()` is `None` (`Screen::draw` returns before touching
            // the skeleton), so there is nothing on screen for the clock to animate — freeze
            // rather than advance-and-report for no visible reason.
            return;
        };
        if self.header_dirty {
            self.remeasure_header(p, cx.measure);
        }

        let focused_movie = self.focused_movie_in(p, cur);
        let k = PageGround::page_target(focused_movie);
        if self.amb_seeded {
            self.amb.key_target(k, dt);
        } else {
            self.amb.jump_target(k);
            self.amb_seeded = true;
        }

        let focus_child = self.flow_child(p, cur);
        for kind in 0..NSHELF {
            let n = p.shelf(kind).len();
            let (kinds, tot) = present(p);
            let pos = kinds[..tot].iter().position(|&kk| kk == kind);
            let shelf_focus = pos
                .filter(|&pos| focus_child == Some(pos + 1))
                .and_then(|_| self.locate(p, cur.unwrap_or(u32::MAX)))
                .and_then(|l| match l {
                    Located::Shelf(kk, col) if kk == kind => Some(col),
                    _ => None,
                });
            self.shelves[kind].update(n, shelf_focus, &SHELF_STYLE, dt);
        }

        let live = self.live_flow(p, cur);
        let settled = self.settled_flow(p, cur);
        let want = scroll_target(&self.scroll, &live, &settled);
        self.scroll.scroll.step(want, K_SCROLL, dt);

        let settling =
            (self.scroll.scroll.pos - want).abs() > 0.25 || self.scroll.scroll.vel.abs() > 0.5;
        if crate::person::facts_pending(p) || H::person(cx).loading() {
            self.spin_ms = self.spin_phase.advance(t, &mut fx.present());
        }
        if settling {
            fx.note(PresentEvent::Motion);
        }
    }

    /// OK on the header: opens the biography panel when the bio is truncated. Mirrors
    /// `header_ok`'s tail (the overlay guard lives in `step`'s `Input` arm now — see the module
    /// doc for why the raw key is intercepted before the engine ever turns it into `Activate`).
    fn activate_header<H: ContentLike + PersonLike>(&mut self, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        self.header_marked = true;
        if self.person(cx).is_some() && self.bio_more() {
            // The GATE is the page's, and stays the page's: the panel exists exactly when the
            // `MORE` mark is drawn, and both read `bio_more` — which depends on this
            // header's own column width. A surface asked to re-derive it would be how the mark and
            // the sheet came to disagree about whether there is more to read.
            fx.push(crate::ui::machine::Fx::App(AppFx::Content(ContentReq::Panel(
                crate::screens::registry::ContentPanel::Bio,
            ))));
            fx.invalidate(Provenance::Input);
        }
    }

    /// **Can the biography sheet be offered at all?** The page's answer about the page's own
    /// person, and the same predicate the `MORE` mark is drawn from — so the mark and the sheet
    /// cannot disagree about whether there is more to read.
    ///
    /// `pub(crate)` for one caller, `dev::scenarios`' `/tmp/butaca-bio`: a headless boot presents
    /// the sheet through the same door the OK press uses, and asking the page first is what stops
    /// the trigger opening a panel an interactive press would have refused. `DetailScreen::
    /// tracks_available` is the precedent and the reason.
    /// The scenario has no frame capability; it reads the header's last measured answer and
    /// waits for the next measure after a store invalidation, just as the painted header does.
    pub(crate) fn bio_available(&self, view: crate::person::PersonView<'_>) -> bool {
        view.current().is_some_and(|person| crate::registry::same_item(
            (person.sid, person.key.as_str()), (self.sid, self.key.as_str())))
            && self.bio_more()
    }

    /// **Is there more biography than the header shows?** The one predicate the `MORE` mark, the
    /// OK gate and `bio_available` read. It is the answer `header_flow` measured when the header
    /// was last laid out — not a fresh wrap: the set's person-page stack profile (2026-09-19)
    /// caught the draw path re-wrapping the whole bio (`TTF_SizeUTF8` per word) every frame to
    /// ask this. A header awaiting its remeasure answers `false` until it has one.
    fn bio_more(&self) -> bool {
        !self.header_dirty && self.header.bio_truncated
    }

    fn commit_card<H: ContentLike + PersonLike>(&mut self, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        if let Some(m) = self.focused_item(cx.focus.current, cx) {
            fx.push(crate::ui::machine::Fx::App(AppFx::Content(
                ContentReq::Push(ContentArg::Detail {
                    sid: m.sid,
                    rk: m.rk.clone(),
                }),
            )));
        }
    }

    pub(crate) fn focused_rect<H: ContentLike + PersonLike>(
        &self,
        focus: Option<crate::ui::machine::FocusKey<u32>>,
        cx: &Cx<'_, H>,
        at: At,
    ) -> Option<Rect> {
        let key = focus.filter(|k| k.entry == self.entry)?;
        self.focused_item(Some(key), cx)?;
        Focusable::<H>::place(self, &key.elem, cx, at).map(|p| p.rect)
    }

    /// Repaint the focused poster above an item-menu scrim. The current engine key is an explicit
    /// argument so this migration query cannot revive the old screen-local cursor.
    pub(crate) fn redraw_focused<H: ContentLike + PersonLike>(
        &self,
        f: &mut DrawFrame<'_, '_, H>,
        focus: Option<crate::ui::machine::FocusKey<u32>>,
    ) {
        let Some(key) = focus.filter(|k| k.entry == self.entry) else {
            return;
        };
        let Some(person) = self.person(f.cx) else {
            return;
        };
        let Some(Located::Shelf(kind, col)) = self.locate(person, key.elem) else {
            return;
        };
        let Some(item) = person.shelf(kind).get(col) else {
            return;
        };
        let Some(shelf) = self.offset_shelf(person, kind) else {
            return;
        };
        let Some(placed) = Focusable::<H>::place(&shelf, &key.elem, f.cx, At::Drawn) else {
            return;
        };
        let press_scale = if f.press.scale > 0.0 {
            f.press.scale
        } else {
            1.0
        };
        let scale = self.shelves[kind].scale(col) * press_scale;
        let label = card_row::TileLabel::titled(&item.title, person.role(kind, col))
            .settling(self.shelves[kind].settle_lag(person.shelf(kind).len(), col, &SHELF_STYLE));
        card_row::draw_focused(
            f.painter.alpha(f.page_alpha),
            Art::Poster(Some(item)),
            placed.rest_rect.scaled(scale),
            scale,
            &SHELF_STYLE,
            item.resume_frac(),
            &label,
            f.measure,
        );
    }

    // ---- draw ----

    fn draw_header(&self, p: Painter, person: &Person, focus_elem: Option<u32>, measure: &dyn crate::ui::machine::Measure) {
        let flow = self.header;
        let d = flow.exp_d;
        let portrait = Rect::new(MARGIN_X, flow.portrait_y, portrait_w(d), d);
        crate::ui::widgets::card(
            p,
            portrait,
            Art::Person {
                sid: person.sid,
                key: &person.thumb,
                res: PORTRAIT_RES,
            },
            RowStyle::CAST.radius,
            false,
            1.0,
            0.0,
        );

        let col_x_ = col_x(d);
        let truncated = self.bio_more();
        let marked = focus_elem == Some(HEADER_ELEM) && self.header_marked && truncated;
        let mark = flow
            .bio_y
            .filter(|_| marked && !person.bio.is_empty())
            .map(|by| {
                let bio = bio_view(&person.bio, flow.bio_small, measure);
                let bh = bio.measure_h(BIO_W);
                let ink =
                    bio.last_line_cap_y(by, bh) - by + measure.cap_h(theme::size::BODY);
                Rect::new(
                    col_x_ - HL_PAD_X,
                    by - HL_PAD_Y,
                    BIO_W + 2.0 * HL_PAD_X,
                    ink + 2.0 * HL_PAD_Y,
                )
            });
        if let Some(r) = mark {
            crate::ui::widgets::text_block_highlight(p, r);
        }

        Label::new(
            self.name_c.as_ptr(),
            theme::size::DISPLAY,
            theme::TEXT_PRIMARY,
        )
        .bold()
        .v(VAlign::CapTop)
        .draw(p, Rect::new(col_x_, flow.name_y, 0.0, 0.0));

        let pending = crate::person::facts_pending(person);
        let phase = crate::ui::widgets::skeleton_phase(self.spin_ms as u32);
        // Roles and life-facts both draw through `widgets::dotted_run` — words in
        // `TEXT_SECONDARY`, the `·` in `TEXT_SEPARATOR` — rather than one pre-joined `Label`, so
        // the dot can carry its own ink (design: "Actor · Writer · Producer",
        // "Born … · <birthplace> · Died …"). `theme::space::XS` is the same pad idiom
        // `person_bio.rs`'s identity line and `detail.rs`'s facts row already pass it.
        for (y, parts, sz, w) in [
            (flow.meta_y, &person.roles, theme::size::LABEL, 0.42),
            (flow.life_y, &self.life_parts, theme::size::CAPTION, 0.68),
        ] {
            let Some(y) = y else { continue };
            if pending {
                let h = measure.cap_h(sz);
                crate::ui::widgets::skeleton_bar(p, Rect::new(col_x_, y, BIO_W * w, h), phase);
            } else {
                let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
                let (cap_top, _) = crate::text::text_cap_band(sz, 0);
                crate::ui::widgets::dotted_run(
                    p,
                    &refs,
                    col_x_,
                    y - cap_top,
                    sz,
                    theme::TEXT_SECONDARY,
                    theme::space::XS,
                );
            }
        }
        if pending {
            if let Some(by) = flow.bio_y {
                let h = measure.cap_h(theme::size::BODY);
                for (i, w) in [1.0, 1.0, 0.58].into_iter().enumerate() {
                    let ly = by + i as f32 * BIO_LEAD;
                    crate::ui::widgets::skeleton_bar(p, Rect::new(col_x_, ly, BIO_W * w, h), phase);
                }
            }
        } else if let Some(by) = flow.bio_y {
            let bio = bio_view(&person.bio, flow.bio_small, measure);
            let bh = bio.measure_h(BIO_W);
            bio.draw(p, Rect::new(col_x_, by, BIO_W, 0.0));
            if truncated {
                bio.draw_more(p, col_x_, by, BIO_W, bh, mark.is_some());
            }
        }
    }

    fn draw_shelf(&self, p: Painter, _env: &Env, person: &Person, kind: usize, focused: bool, measure: &dyn crate::ui::machine::Measure) {
        let items = person.shelf(kind);
        let row = &self.shelves[kind];
        let cur_col = if focused { row.focus() } else { -1 };
        let hy = -row.lift();
        Label::new(
            shelf_title()[kind].as_ptr(),
            theme::size::HEADLINE,
            theme::TEXT_HEADING,
        )
        .bold()
        .v(VAlign::CapTop)
        .draw(p, Rect::new(MARGIN_X, hy, SCR_W, 0.0));
        if !self.shelf_count_c[kind].as_bytes().is_empty() {
            let tw = measure.width(shelf_title()[kind], theme::size::HEADLINE, true);
            Label::new(
                self.shelf_count_c[kind].as_ptr(),
                theme::size::CAPTION,
                theme::TEXT_TERTIARY,
            )
            .v(VAlign::Baseline)
            .draw(
                p,
                Rect::new(
                    MARGIN_X + tw + SHELF_COUNT_GAP,
                    hy,
                    0.0,
                    measure.cap_h(theme::size::HEADLINE),
                ),
            );
        }
        let pitch = SHELF_STYLE.w + SHELF_STYLE.gap;
        card_row::strip(
            p,
            row,
            items.len(),
            cur_col,
            SHELF_LABEL_H,
            (SHELF_STYLE.w, SHELF_STYLE.h),
            pitch,
            &SHELF_STYLE,
            SCR_W,
            |i| Art::Poster(items.get(i)),
            |i| items.get(i).and_then(|m| m.resume_frac()),
            |i| match items.get(i) {
                Some(m) => card_row::TileLabel::titled(&m.title, person.role(kind, i)),
                None => card_row::TileLabel::default(),
            },
            |_, _, _, _| {},
            measure,
        );
    }

    fn draw_shelf_state(&self, p: Painter, env: &Env, person: &Person) {
        if present(person).1 > 0 {
            return;
        }
        let y = self.scroll.child_top(&self.live_flow(person, None), 1) - self.scroll.scroll.pos;
        let band = Rect::new(0.0, y, SCR_W, SHELF_STYLE.h);
        if !person.landed {
            let phase = crate::ui::widgets::skeleton_phase(self.spin_ms as u32);
            crate::ui::widgets::skeleton_bar(
                p,
                Rect::new(MARGIN_X, y + TITLE_DY - 32.0, 214.0, 32.0),
                phase,
            );
            let cy = y + TITLE_DY + CARD_DY;
            for i in 0..7 {
                let cx_ = MARGIN_X + i as f32 * (SHELF_STYLE.w + SHELF_STYLE.gap);
                crate::ui::widgets::skeleton_sheet(
                    p,
                    Rect::new(cx_, cy, SHELF_STYLE.w, SHELF_STYLE.h),
                    theme::CARD_RING_RAD,
                    phase,
                );
            }
            return;
        }
        StatusOverlay::new(
            band,
            crate::i18n::msg::browse_person_empty_c(),
            StatusKind::Empty,
        )
        .draw(env, p);
    }

}

/// Shelves, in flow order. Kind 0 = Movies, 1 = Shows.
fn shelf_title() -> [&'static std::ffi::CStr; NSHELF] { [crate::i18n::msg::browse_kind_movies_c(), crate::i18n::msg::browse_kind_shows_c()] }

// -------------------------------------------------------------------------------------------
// Focusable / Machine / Screen
// -------------------------------------------------------------------------------------------

impl<H: ContentLike + PersonLike> Focusable<H> for PersonScreen {
    fn groups(&self, cx: &Cx<'_, H>, out: &mut Vec<GroupSpec>) {
        let Some(p) = self.person(cx) else {
            return;
        };
        let mut bare = |id, extent| out.push(GroupSpec {
            id,
            kind: GroupKind::Free,
            seat: Seat::First,
            reachable: AxisMask::VERTICAL,
            edge: [
                EdgeRule::Stop,
                EdgeRule::Geometric,
                EdgeRule::Stop,
                EdgeRule::Stop,
            ],
            extent,
            len: 1,
            elem: ElemKind::Bare,
        });
        if self.header_reachable(p) {
            bare(HEADER_GROUP, self.header_anchor());
        }
        if awaiting_shelves(p) {
            bare(ENTRY_GROUP, self.header_anchor());
        }
        for kind in 0..NSHELF {
            if let Some(shelf) = self.offset_shelf(p, kind) {
                Focusable::<H>::groups(&shelf, cx, out);
            }
        }
    }

    fn group_of(&self, key: &u32, cx: &Cx<'_, H>) -> Option<GroupId> {
        let p = self.person(cx)?;
        match self.locate(p, *key)? {
            Located::Header => self.header_reachable(p).then_some(HEADER_GROUP),
            Located::Entry => awaiting_shelves(p).then_some(ENTRY_GROUP),
            Located::Shelf(kind, _) => self
                .offset_shelf(p, kind)
                .and_then(|s| Focusable::<H>::group_of(&s, key, cx)),
        }
    }

    fn neighbour(
        &self,
        key: crate::ui::machine::FocusKey<u32>,
        dir: Dir,
        cx: &Cx<'_, H>,
    ) -> Step<u32> {
        let Some(p) = self.person(cx) else {
            return Step::Edge;
        };
        match self.locate(p, key.elem) {
            Some(Located::Shelf(kind, _)) => self
                .offset_shelf(p, kind)
                .map(|s| Focusable::<H>::neighbour(&s, key, dir, cx))
                .unwrap_or(Step::Edge),
            _ => Step::Edge,
        }
    }

    fn place(&self, key: &u32, cx: &Cx<'_, H>, at: At) -> Option<Placed> {
        let p = self.person(cx)?;
        match self.locate(p, *key)? {
            Located::Header => {
                let r = self.header_rect();
                Some(Placed {
                    rect: r,
                    rest_rect: r,
                    clip: Rect::FULL,
                    index: Some(0),
                })
            }
            Located::Entry => awaiting_shelves(p).then(|| {
                let r = self.header_anchor();
                Placed { rect: r, rest_rect: r, clip: Rect::FULL, index: Some(0) }
            }),
            Located::Shelf(kind, _) => self
                .offset_shelf(p, kind)
                .and_then(|s| Focusable::<H>::place(&s, key, cx, at)),
        }
    }

    /// Keep the focus inside whatever the store currently holds — `ui/person.rs`'s `clamp_focus`,
    /// run every frame by the engine (§7.3 step 6) rather than only after a landing, and made pure
    /// by making the engine element itself a stable item identity rather than storing a cursor.
    fn reconcile(
        &self,
        want: crate::ui::machine::FocusKey<u32>,
        cx: &Cx<'_, H>,
    ) -> crate::ui::machine::FocusKey<u32> {
        let header_key = crate::ui::machine::FocusKey {
            entry: self.entry,
            elem: HEADER_ELEM,
        };
        let returning_card = if self.return_pending {
            self.card_for_elem(want.elem)
        } else {
            None
        };
        let Some(p) = self.person(cx) else {
            return if returning_card.is_some() {
                want
            } else {
                header_key
            };
        };
        match self.locate(p, want.elem) {
            Some(Located::Header) if self.header_reachable(p) => header_key,
            Some(Located::Entry) if awaiting_shelves(p) => want,
            // The page opens at its top: a header too tall for one screen is read first.
            Some(Located::Entry) if self.header_reachable(p) => header_key,
            Some(Located::Header | Located::Entry) => self.fallback(p),
            Some(Located::Shelf(_, _)) => crate::ui::machine::FocusKey {
                entry: self.entry,
                elem: want.elem,
            },
            None if returning_card
                .is_some_and(|card| crate::person::media_resolving(p, card.sid)) =>
            {
                want
            }
            None if self.card_for_elem(want.elem).is_some() => self.fallback(p),
            None if self.header_reachable(p) => header_key,
            None => self.fallback(p),
        }
    }

    fn seat(&self, g: GroupId, from: Placed, cx: &Cx<'_, H>) -> crate::ui::machine::FocusKey<u32> {
        let Some(p) = self.person(cx) else {
            return crate::ui::machine::FocusKey {
                entry: self.entry,
                elem: HEADER_ELEM,
            };
        };
        if g == HEADER_GROUP {
            return crate::ui::machine::FocusKey {
                entry: self.entry,
                elem: HEADER_ELEM,
            };
        }
        if g == ENTRY_GROUP {
            return crate::ui::machine::FocusKey {
                entry: self.entry,
                elem: ENTRY_ELEM,
            };
        }
        for kind in 0..NSHELF {
            if SHELF_GROUP[kind] == g {
                return self
                    .offset_shelf(p, kind)
                    .map(|s| Focusable::<H>::seat(&s, g, from, cx))
                    .unwrap_or(crate::ui::machine::FocusKey {
                        entry: self.entry,
                        elem: HEADER_ELEM,
                    });
            }
        }
        crate::ui::machine::FocusKey {
            entry: self.entry,
            elem: HEADER_ELEM,
        }
    }
}

impl PersonScreen {
    /// The first card there is, else the header.
    fn fallback(&self, p: &Person) -> crate::ui::machine::FocusKey<u32> {
        for kind in 0..NSHELF {
            if !p.shelf(kind).is_empty() {
                return self.shelf_key(p, kind, 0);
            }
        }
        crate::ui::machine::FocusKey {
            entry: self.entry,
            elem: HEADER_ELEM,
        }
    }
}

impl<H: ContentLike + PersonLike> Machine<H> for PersonScreen {
    type Ev = ScreenEvent<H>;
    fn step(&mut self, ev: &Self::Ev, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        match ev {
            ScreenEvent::RestoreMemory(PageMemory::Person(memory)) => {
                self.restore(memory);
                self.return_pending = true;
                Handled::Yes
            }
            ScreenEvent::Tick(t) => {
                self.tick(*t, cx, fx);
                Handled::Yes
            }
            ScreenEvent::Enter(_) | ScreenEvent::Uncover => {
                // Unconditional, not gated on `self.person(cx).is_none()` (review round 1, P1):
                // `Close` and `Open` are both deferred `AppFx::Store` effects applied AFTER this
                // event is delivered, so a same-identity `Close` queued by an evicted/left body
                // earlier in this SAME drain (e.g. a stack eviction's `Unmount`, or a `PopTo`
                // that leaves a same-identity page) can land after this `Enter`/`Uncover` — and a
                // guard reading the store NOW would see the about-to-be-closed identity and skip
                // `Open`, leaving the store empty under a page with no pending re-request.
                // `person::open` is idempotent on the identity it already holds (an early return
                // before any generation bump / fetch-claim clear / rebuild — see its doc), so
                // requesting it every time is a genuine no-op whenever the store is already
                // correctly settled on `(self.sid, self.key)`, and issues the real request
                // whenever it is not.
                self.request_store(fx);
                fx.invalidate(Provenance::Nav);
                self.settle_return_pending(cx);
                Handled::Yes
            }
            ScreenEvent::FocusMoved { to, by, .. } => {
                if matches!(by, By::Dir | By::Pointer)
                    || self
                        .person(cx)
                        .is_some_and(|person| self.locate(person, to.elem).is_some())
                {
                    self.return_pending = false;
                }
                if matches!(
                    self.person(cx).and_then(|p| self.locate(p, to.elem)),
                    Some(Located::Header)
                ) && matches!(by, By::Dir | By::Pointer)
                {
                    self.header_marked = true;
                }
                fx.invalidate(Provenance::Input);
                Handled::Yes
            }
            ScreenEvent::Activate(e) if *e == crate::screens::registry::HEADER_CRUMB => {
                fx.push(crate::ui::machine::Fx::App(AppFx::Content(ContentReq::Back)));
                Handled::Yes
            }
            ScreenEvent::Activate(e) if *e == crate::screens::registry::CHROME_SETTINGS_ELEM => {
                fx.push(crate::ui::machine::Fx::App(AppFx::Loop(
                    crate::screens::registry::LoopReq::AccountSettings)));
                Handled::Yes
            }
            ScreenEvent::Activate(e) => {
                match self.person(cx).and_then(|p| self.locate(p, *e)) {
                    Some(Located::Header) => self.activate_header(cx, fx),
                    _ => {}
                }
                Handled::Yes
            }
            ScreenEvent::PressCommit(_) => {
                self.commit_card(cx, fx);
                Handled::Yes
            }
            ScreenEvent::PressHold(_) => {
                if self.focused_item(cx.focus.current, cx).is_some() {
                    fx.push(crate::ui::machine::Fx::App(AppFx::Content(
                        ContentReq::ItemMenu,
                    )));
                    return Handled::Yes;
                }
                Handled::No
            }
            ScreenEvent::Input(InputEvent {
                kind:
                    InputKind::Key {
                        key,
                        edge: Edge::Down,
                        ..
                    },
                ..
            }) => {
                if matches!(key, Key::Up | Key::Down | Key::Left | Key::Right) {
                    self.return_pending = false;
                }
                if *key == Key::Back {
                    fx.push(crate::ui::machine::Fx::App(AppFx::Content(
                        ContentReq::Back,
                    )));
                    return Handled::Yes;
                }
                Handled::No
            }
            ScreenEvent::Input(InputEvent {
                kind: InputKind::Click { .. },
                ..
            }) => {
                self.return_pending = false;
                Handled::No
            }
            ScreenEvent::Input(InputEvent {
                kind: InputKind::Pointer { .. },
                ..
            }) => {
                Handled::No
            }
            ScreenEvent::StoreChanged(ord, _) if *ord == crate::stores::StoreId::Person.ord() => {
                self.header_dirty = true;
                self.refresh_store_cache(cx);
                self.settle_return_pending(cx);
                Handled::Yes
            }
            ScreenEvent::WillLeave(Leave::ForGood) | ScreenEvent::Unmount => {
                // `&& !self.teardown_closed`: see the field. One teardown, one `Close`, even
                // though §3.4 delivers this arm twice and the queued command has not run yet.
                if self.person(cx).is_some() && !self.teardown_closed {
                    self.teardown_closed = true;
                    fx.push(crate::ui::machine::Fx::App(AppFx::Store(
                        crate::stores::StoreId::Person,
                        crate::stores::StoreCmd::Person(PersonCmd::Close),
                    )));
                }
                Handled::Yes
            }
            _ => Handled::No,
        }
    }
}

impl<H: ContentLike + PersonLike> Screen<H> for PersonScreen {
    fn redraw_focused(&self, f: &mut DrawFrame<'_, '_, H>, focus: Option<crate::ui::machine::FocusKey<u32>>) {
        PersonScreen::redraw_focused::<H>(self, f, focus)
    }
    fn name(&self) -> &'static str {
        super::registry::word::PERSON
    }
    fn state(&self) -> &dyn LogicalState {
        self
    }
    fn crumb(&self, _cx: &Cx<'_, H>) -> Option<std::borrow::Cow<'_, str>> {
        None
    }
    fn back_control(&self, _cx: &Cx<'_, H>) -> Option<crate::ui::Rect> {
        // The disc is drawn on both arms of `draw`, so it is always a stop here.
        Some(crate::ui::widgets::back_control_frame())
    }
    fn settings_control(&self) -> Option<crate::ui::Rect> {
        Some(crate::ui::detail_layout::SETTINGS_DISC)
    }
    fn prepare(&mut self, _b: &mut crate::ui::frame::Budget, _cx: &Cx<'_, H>) {}
    fn draw(&mut self, f: &mut DrawFrame<'_, '_, H>) {
        let p = f.painter.alpha(f.page_alpha);
        let cur = f.focus.current.map(|k| k.elem);
        let env = Env::inert();
        let Some(person) = self.person(f.cx) else {
            self.draw_settings_disc(f, p);
            crate::ui::widgets::draw_back_control(p, crate::ui::widgets::back_control_focused(f));
            crate::ui::widgets::back_control_stop(f, self.entry, crate::screens::registry::HEADER_CRUMB);
            return;
        };
        self.amb.draw(p, Rect::FULL);
        let col = self.scroll;
        let live = self.live_flow(person, cur);
        col.draw(&live, &env, p, f.measure);
        self.draw_shelf_state(p, &env, person);
        self.draw_settings_disc(f, p);
        crate::ui::widgets::draw_back_control(p, crate::ui::widgets::back_control_focused(f));

        self.record_stops(f, person, cur);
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
    fn covered_surfaces_ready(&self) -> bool {
        self.covered_ready_c
    }
    fn links(&self, out: &mut Vec<Link>) {
        out.extend(self.links_c.iter().copied());
    }
    fn memory_at(&self, _focus: Option<crate::ui::machine::FocusKey<u32>>) -> PageMemory {
        PageMemory::Person(self.memory())
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

impl PersonScreen {
    /// **The Settings disc, top-right on every barless page** (owner, 2026-12-16: "botón ajustes
    /// ... esté donde esté ... siempre a la derecha"). Same frame as Detail's own right-hand disc.
    fn draw_settings_disc<H: ContentLike + PersonLike>(&self, f: &mut DrawFrame<'_, '_, H>, p: Painter) {
        let focused = f.focus.current.is_some_and(|k| k.entry == self.entry
            && k.elem == crate::screens::registry::CHROME_SETTINGS_ELEM);
        crate::ui::widgets::draw_own_disc(p, focused, crate::ui::icons::Icon::Settings,
            crate::ui::detail_layout::SETTINGS_DISC);
        crate::ui::widgets::back_control_stop_at(f, self.entry,
            crate::screens::registry::CHROME_SETTINGS_ELEM,
            crate::ui::detail_layout::SETTINGS_DISC);
    }

    /// Register this frame's hit-map stops for the header/entry Bare rows — the shelves' own
    /// stops are the engine's ordinary `Card` hit-testing over [`OffsetShelf::place`], which needs
    /// no separate registration; only the two Bare rows (no drawn tile the strip already stops)
    /// need one, mirroring `screens::login::LoginScreen::draw_readout`'s single `f.stop(...)`.
    fn record_stops<H: ContentLike + PersonLike>(
        &self,
        f: &mut DrawFrame<'_, '_, H>,
        person: &Person,
        cur: Option<u32>,
    ) {
        let hp = f.painter;
        if self.header_reachable(person) {
            f.stop(
                hp,
                Stop {
                    key: crate::ui::machine::FocusKey {
                        entry: self.entry,
                        elem: HEADER_ELEM,
                    },
                    rect: self.header_rect(),
                    rest_rect: self.header_rect(),
                    clip: Rect::FULL,
                    hover: Hover::Focus,
                    activate: Activate::Direct,
                },
            );
        }
        for kind in 0..NSHELF {
            let Some(shelf) = self.offset_shelf(person, kind) else {
                continue;
            };
            for elem in shelf.keys.iter().copied() {
                let Some(placed) = Focusable::<H>::place(&shelf, &elem, f.cx, At::Drawn) else {
                    continue;
                };
                f.stop(
                    hp,
                    Stop {
                        key: crate::ui::machine::FocusKey {
                            entry: self.entry,
                            elem,
                        },
                        rect: placed.rect,
                        rest_rect: placed.rest_rect,
                        clip: placed.clip,
                        hover: Hover::Focus,
                        activate: Activate::Press,
                    },
                );
            }
        }
        crate::ui::widgets::back_control_stop(f, self.entry, crate::screens::registry::HEADER_CRUMB);
        let _ = cur;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fixture::FixtureMeasure;
    use crate::ui::machine::{FocusRead, Host, InputOwner, PressRead, Tick};

    struct PersonHost;

    impl Host for PersonHost {
        type Arg = super::super::family::SettingsPage;
        type Fx = AppFx;
        type Msg = super::super::registry::AppMsg;
        type Elem = u32;
        type Views<'a> = crate::person::PersonView<'a>;
        type Init = super::super::family::NoInit;
        type Memory = PageMemory;
    }

    impl PersonLike for PersonHost {
        fn person<'a>(cx: &Cx<'a, Self>) -> crate::person::PersonView<'a> { cx.views }
    }

    fn item(rk: &str) -> CatalogMovie {
        item_on(ServerId::UNSET, rk)
    }

    fn item_on(sid: ServerId, rk: &str) -> CatalogMovie {
        CatalogMovie {
            sid,
            rk: rk.to_string(),
            ..Default::default()
        }
    }

    fn cx<'a>(m: &'a dyn Measure, person: crate::person::PersonView<'a>) -> Cx<'a, PersonHost> {
        Cx {
            views: person,
            tick: Tick::default(),
            measure: m,
            press: PressRead::default(),
            focus: FocusRead::default(),
            owner: InputOwner::Entry(EntryId(0)),
        }
    }

    fn cx_at<'a>(m: &'a FixtureMeasure, person: crate::person::PersonView<'a>, focus: crate::ui::machine::FocusKey<u32>) -> Cx<'a, PersonHost> {
        Cx {
            focus: FocusRead {
                current: Some(focus),
            ..Default::default() },
            ..cx(m, person)
        }
    }

    /// Mounts through [`PersonScreen::new`] (which issues the real `PersonCmd::Open`) and then
    /// seeds the shelves the way a landing does.
    fn seed(movies: usize, shows: usize) -> (crate::stores::person::PersonStore, PersonScreen) {
        let mut store = crate::stores::person::PersonStore::default();
        store.run(PersonCmd::Open {
            sid: ServerId::UNSET,
            key: "161".into(),
            guid: "5d77682aeb5d26001f1de4b0".into(),
            name: "Idina Menzel".into(),
            thumb: String::new(),
        });
        let mut s = PersonScreen::new(
            EntryId(0),
            ServerId::UNSET,
            "161".to_string(),
            "5d77682aeb5d26001f1de4b0".to_string(),
            "Idina Menzel".to_string(),
            String::new(),
        );
        store.install_for_test(
            (0..movies).map(|i| item(&format!("m{i}"))).collect(),
            (0..shows).map(|i| item(&format!("s{i}"))).collect(),
        );
        s.refresh_store_cache(&cx(&FixtureMeasure, store.view()));
        (store, s)
    }

    fn focus_of(s: &PersonScreen, store: &crate::stores::person::PersonStore, kind: usize, col: usize) -> crate::ui::machine::FocusKey<u32> {
        s.shelf_key(store.view().current().unwrap(), kind, col)
    }

    #[test]
    #[cfg(feature = "devtriggers")]
    fn populated_person_geometry_uses_recorded_metrics() {
        let _serial = crate::testlock::serial();
        let path = crate::paths::in_runtime_dir("butaca-personbio");
        assert!(!path.exists(), "this test needs an isolated runtime root");
        std::fs::write(&path, "A populated biography whose words must pass through the recorded measurement capability. ".repeat(60)).unwrap();
        let (mut store, mut s) = seed(3, 2);
        std::fs::remove_file(path).unwrap();
        assert!(!store.view().current().unwrap().bio.is_empty());
        crate::ui::rec::assert_measured_geometry(|measure| {
            s.remeasure_header(store.view().current().unwrap(), measure);
            let context = cx(measure, store.view());
            let mut groups = Vec::new();
            Focusable::<PersonHost>::groups(&s, &context, &mut groups);
            let header = s.header_reachable(store.view().current().unwrap());
            assert_eq!(groups.len(), 2 + usize::from(header));
            let mut bits = Vec::new();
            for g in groups {
                bits.extend([g.extent.x, g.extent.y, g.extent.w, g.extent.h].map(f32::to_bits));
            }
            for key in [HEADER_ELEM, focus_of(&s, &store, 0, 0).elem, focus_of(&s, &store, 1, 0).elem] {
                for at in [At::Drawn, At::SpringTarget] {
                    let p = Focusable::<PersonHost>::place(&s, &key, &context, at).unwrap();
                    bits.extend([p.rect.x, p.rect.y, p.rect.w, p.rect.h].map(f32::to_bits));
                }
            }
            bits
        });
        store.run(PersonCmd::Close);
    }

    /// **The frozen-animator regression class, closed for the header skeleton's spinner (phase 12
    /// D4).** `spin_ms` used to be a raw `+= dt` accumulator with a separate, easy-to-forget
    /// `fx.note(Motion)` a few lines below it. Now it is `motion::Phase`, which reports from
    /// inside its own `advance`. A screen fresh off `PersonScreen::new` (no `install_for_test`,
    /// unlike `seed`) has `person()` answering `Some` with `profiled`/`profile_tried` both false —
    /// `facts_pending` — which is exactly the header-skeleton state the spinner animates, so this
    /// drives it through the real `Machine::step` `Tick` path.
    #[test]
    fn the_header_skeleton_spinner_reports_motion_while_facts_are_pending() {
        let _serial = crate::testlock::serial();
        let mut store = crate::stores::person::PersonStore::default();
        store.run(PersonCmd::Open {
            sid: ServerId::UNSET, key: "161".into(),
            guid: "5d77682aeb5d26001f1de4b0".into(), name: "Idina Menzel".into(),
            thumb: String::new(),
        });
        let mut s = PersonScreen::new(
            EntryId(0),
            ServerId::UNSET,
            "161".to_string(),
            "5d77682aeb5d26001f1de4b0".to_string(),
            "Idina Menzel".to_string(),
            String::new(),
        );
        let p = store.view().current().expect("Open seeds a pending Person synchronously");
        assert!(
            crate::person::facts_pending(p),
            "a fresh mount must start pending, or this test is not exercising the skeleton clock"
        );
        let m = FixtureMeasure;
        let cxv = cx(&m, store.view());
        let mut present = crate::ui::present::Present::new();
        let _ = present.take(0);
        let mut buf: Vec<crate::ui::machine::Stamped<PersonHost>> = Vec::new();
        for ms in [16, 32, 48] {
            let mut fx = Effects::new(
                &mut buf,
                crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(0)),
                &mut present,
            );
            let ev = ScreenEvent::Tick(Tick { ms, dt_us: 16_667 });
            Machine::<PersonHost>::step(&mut s, &ev, &cxv, &mut fx);
            assert!(
                present.take(ms),
                "a pending header skeleton must present every frame it is on screen (ms={ms})"
            );
        }
        store.run(PersonCmd::Close);
    }

    #[test]
    fn enter_and_leave_emit_addressed_person_store_commands() {
        let mut screen = PersonScreen::new(
            EntryId(0), ServerId::from_raw(2), "161".into(), "person-guid".into(),
            "Person Name".into(), "thumb".into());
        let measure = FixtureMeasure;
        let mut present = crate::ui::present::Present::new();
        let mut out = Vec::new();
        {
            let context = cx(&measure, crate::person::PersonView::default());
            let mut fx = Effects::new(&mut out, crate::ui::machine::MachineId::Instance(
                crate::ui::machine::InstanceId(0)), &mut present);
            Machine::<PersonHost>::step(
                &mut screen, &ScreenEvent::Enter(Enter::Restored), &context, &mut fx);
        }
        assert!(matches!(&out[0].fx,
            crate::ui::machine::Fx::App(AppFx::Store(crate::stores::StoreId::Person,
                crate::stores::StoreCmd::Person(PersonCmd::Open { sid, key, guid, name, thumb })))
                if *sid == ServerId::from_raw(2) && key == "161" && guid == "person-guid"
                    && name == "Person Name" && thumb == "thumb"));

        let mut store = crate::stores::person::PersonStore::default();
        store.run(PersonCmd::Open { sid: ServerId::from_raw(2), key: "161".into(),
            guid: "person-guid".into(), name: "Person Name".into(), thumb: "thumb".into() });
        out.clear();
        {
            let context = cx(&measure, store.view());
            let mut fx = Effects::new(&mut out, crate::ui::machine::MachineId::Instance(
                crate::ui::machine::InstanceId(0)), &mut present);
            Machine::<PersonHost>::step(
                &mut screen, &ScreenEvent::WillLeave(Leave::ForGood), &context, &mut fx);
        }
        assert!(matches!(&out[0].fx,
            crate::ui::machine::Fx::App(AppFx::Store(crate::stores::StoreId::Person,
                crate::stores::StoreCmd::Person(PersonCmd::Close)))));
        assert!(store.view().current().is_some(),
            "the screen emits; only the addressed Bridge is allowed to apply the command");
    }

    /// §3.4's `pop_sequence` delivers `WillLeave(ForGood)` AND `Unmount` to the same body before
    /// either event's queued effects have run (`AppFx::Store` is deferred to the addressed
    /// Bridge). Mirrors the `#119`/`teardown_cleared` regression in `screens/detail/mod.rs`: an
    /// un-latched `self.person(cx).is_some()` guard reads the store as still populated on the
    /// second event and emits a SECOND non-idempotent `Close` (#126).
    #[test]
    fn teardown_closes_the_person_store_exactly_once() {
        let mut screen = PersonScreen::new(
            EntryId(0), ServerId::from_raw(2), "161".into(), "person-guid".into(),
            "Person Name".into(), "thumb".into());
        let measure = FixtureMeasure;
        let mut store = crate::stores::person::PersonStore::default();
        store.run(PersonCmd::Open { sid: ServerId::from_raw(2), key: "161".into(),
            guid: "person-guid".into(), name: "Person Name".into(), thumb: "thumb".into() });
        let mut present = crate::ui::present::Present::new();
        let mut out = Vec::new();
        let context = cx(&measure, store.view());
        {
            let mut fx = Effects::new(&mut out, crate::ui::machine::MachineId::Instance(
                crate::ui::machine::InstanceId(0)), &mut present);
            Machine::<PersonHost>::step(
                &mut screen, &ScreenEvent::WillLeave(Leave::ForGood), &context, &mut fx);
            // The queued Close has not been applied to `store` yet — it is still populated when
            // Unmount arrives, exactly as `pop_sequence` delivers it.
            Machine::<PersonHost>::step(
                &mut screen, &ScreenEvent::Unmount, &context, &mut fx);
        }
        let closes = out.iter().filter(|s| matches!(&s.fx,
            crate::ui::machine::Fx::App(AppFx::Store(crate::stores::StoreId::Person,
                crate::stores::StoreCmd::Person(PersonCmd::Close))))).count();
        assert_eq!(closes, 1,
            "WillLeave(ForGood) then Unmount must close the Person store exactly once, not twice");
    }

    /// A bare `Unmount` (no preceding `WillLeave`) must also close the store exactly once — the
    /// latch must not suppress the only teardown event when there is no pair.
    #[test]
    fn unmount_alone_closes_the_person_store_once() {
        let mut screen = PersonScreen::new(
            EntryId(0), ServerId::from_raw(2), "161".into(), "person-guid".into(),
            "Person Name".into(), "thumb".into());
        let measure = FixtureMeasure;
        let mut store = crate::stores::person::PersonStore::default();
        store.run(PersonCmd::Open { sid: ServerId::from_raw(2), key: "161".into(),
            guid: "person-guid".into(), name: "Person Name".into(), thumb: "thumb".into() });
        let mut present = crate::ui::present::Present::new();
        let mut out = Vec::new();
        let context = cx(&measure, store.view());
        {
            let mut fx = Effects::new(&mut out, crate::ui::machine::MachineId::Instance(
                crate::ui::machine::InstanceId(0)), &mut present);
            Machine::<PersonHost>::step(
                &mut screen, &ScreenEvent::Unmount, &context, &mut fx);
        }
        let closes = out.iter().filter(|s| matches!(&s.fx,
            crate::ui::machine::Fx::App(AppFx::Store(crate::stores::StoreId::Person,
                crate::stores::StoreCmd::Person(PersonCmd::Close))))).count();
        assert_eq!(closes, 1, "a bare Unmount must close the Person store exactly once");
    }

    /// Until a shelf lands the cursor waits on a place of its own, and then goes to the first card.
    #[test]
    fn a_fresh_mount_waits_for_the_first_shelf_and_opens_on_its_first_card() {
        let _serial = crate::testlock::serial();
        let want = crate::ui::machine::FocusKey { entry: EntryId(0), elem: ENTRY_ELEM };
        let m = FixtureMeasure;
        // A server that has not answered yet; with none registered nothing would be pending.
        crate::registry::reset_for_test();
        let sid = ServerId::from_raw(0);
        let mut store = crate::stores::person::PersonStore::default();
        store.run(PersonCmd::Open { sid, key: "161".into(), guid: "g".into(),
            name: "Idina Menzel".into(), thumb: String::new() });
        let s = PersonScreen::new(EntryId(0), sid, "161".into(), "g".into(),
            "Idina Menzel".into(), String::new());
        assert!(awaiting_shelves(store.view().current().unwrap()));
        assert_eq!(Focusable::<PersonHost>::reconcile(&s, want, &cx(&m, store.view())), want);
        store.run(PersonCmd::Close);
        crate::registry::reset_for_test();

        let (mut store, s) = seed(1, 0);
        assert_eq!(Focusable::<PersonHost>::reconcile(&s, want, &cx(&m, store.view())),
            focus_of(&s, &store, 0, 0));
        store.run(PersonCmd::Close);
    }

    /// A header that is all in view does nothing, so UP from the first card must not stop on it.
    /// One too tall for the screen is where the page opens, and UP is how it comes back.
    #[test]
    fn the_header_is_a_stop_only_when_the_first_shelf_scrolls_it_away() {
        let _serial = crate::testlock::serial();
        let (mut store, mut s) = seed(1, 0);
        let m = FixtureMeasure;
        let want = crate::ui::machine::FocusKey { entry: EntryId(0), elem: ENTRY_ELEM };
        for tall in [false, true] {
            s.header.exp_h = header_room() + if tall { 1.0 } else { 0.0 };
            s.refresh_store_cache(&cx(&m, store.view()));
            let context = cx(&m, store.view());
            let mut groups = Vec::new();
            Focusable::<PersonHost>::groups(&s, &context, &mut groups);
            assert_eq!(groups.iter().any(|g| g.id == HEADER_GROUP), tall);
            assert_eq!(s.links_c.iter().any(|l| l.to == HEADER_GROUP), tall);
            let mut frame = crate::ui::screen::DrawFrame::new(&context, crate::ui::Painter::root());
            s.record_stops(&mut frame, store.view().current().unwrap(), None);
            assert_eq!(frame.stops().iter().any(|stop| stop.key.elem == HEADER_ELEM), tall);
            let opens = Focusable::<PersonHost>::reconcile(&s, want, &context).elem;
            assert_eq!(opens == HEADER_ELEM, tall);
        }
        store.run(PersonCmd::Close);
    }

    /// The owner's rule: the header, the first shelf and its titles on one screen. A biography that
    /// would push them out is set smaller first.
    #[test]
    fn a_longer_biography_goes_smaller_before_it_pushes_the_shelf_off_screen() {
        let m = FixtureMeasure;
        let sentence = "A biography that takes its time to say who this is. ";
        let flows: Vec<HeaderFlow> =
            (0..40).map(|n| header_flow(false, &sentence.repeat(n), true, true, &m)).collect();
        assert!(!flows[1].bio_small && flows[1].exp_h <= header_room());
        assert!(flows.iter().any(|f| f.bio_small && f.exp_h <= header_room()));
        assert!(flows.iter().all(|f| f.bio_small || f.exp_h <= header_room()));
    }

    /// **`focused_item`/`focused_target` split** — mining `ui/person.rs`'s own regression: the
    /// header/entry rows hold no card at all, so a shelf tile's identity is the only thing OK
    /// should ever navigate to.
    #[test]
    fn focused_movie_answers_only_for_a_shelf_row() {
        let _serial = crate::testlock::serial();
        let (mut store, mut s) = seed(2, 0);
        assert!(s
            .focused_item(Some(crate::ui::machine::FocusKey {
                entry: s.entry,
                elem: HEADER_ELEM
            }), &cx(&FixtureMeasure, store.view()))
            .is_none());
        assert!(s
            .focused_item(Some(crate::ui::machine::FocusKey {
                entry: s.entry,
                elem: ENTRY_ELEM
            }), &cx(&FixtureMeasure, store.view()))
            .is_none());
        assert_eq!(
            s.focused_item(Some(focus_of(&s, &store, 0, 0)), &cx(&FixtureMeasure, store.view()))
                .map(|m| m.rk.as_str()),
            Some("m0")
        );
        assert_eq!(
            s.focused_item(Some(focus_of(&s, &store, 0, 1)), &cx(&FixtureMeasure, store.view()))
                .map(|m| m.rk.as_str()),
            Some("m1")
        );
        let _ = &mut s;
        store.run(PersonCmd::Close);
    }

    /// A shelf that has vanished under the focus re-seats by IDENTITY first (the merge-redivide
    /// case), and only falls back to a plain index clamp when no identity is held — the two-step
    /// order `reconcile` must keep (module doc's worked trace).
    #[test]
    fn reconcile_reseats_by_identity_before_falling_back_to_index_clamp() {
        let _serial = crate::testlock::serial();
        let (mut store, mut s) = seed(4, 0);
        let want = focus_of(&s, &store, 0, 2);
        // the row is rebuilt with two items inserted ahead — "m2" is now at index 4
        let rebuilt: Vec<CatalogMovie> = ["x0", "x1", "m0", "m1", "m2", "m3"]
            .iter()
            .map(|rk| item(rk))
            .collect();
        store.install_for_test(rebuilt, Vec::new());
        let m = FixtureMeasure;
        let got = Focusable::<PersonHost>::reconcile(&s, want, &cx(&m, store.view()));
        assert_eq!(
            got, want,
            "the engine key follows the card without a screen-owned cursor"
        );
        assert_eq!(
            s.locate(store.view().current().unwrap(), got.elem),
            Some(Located::Shelf(0, 4))
        );

        // the identity is gone entirely: falls back to clamping the SAME kind's own bounds
        store.install_for_test(vec![item("only")], Vec::new());
        let got = Focusable::<PersonHost>::reconcile(&s, want, &cx(&m, store.view()));
        assert_eq!(got, focus_of(&s, &store, 0, 0));
        let _ = &mut s;
        store.run(PersonCmd::Close);
    }

    /// A shelf that disappears ENTIRELY (not merely shrinks) hands focus to the other present
    /// shelf, never leaving it pointed at a kind with nothing in it.
    #[test]
    fn a_vanished_shelf_kind_falls_back_to_the_other_present_shelf() {
        let _serial = crate::testlock::serial();
        let (mut store, mut s) = seed(2, 3);
        let want = focus_of(&s, &store, 1, 2);
        store.install_for_test(vec![item("m0")], Vec::new()); // shows vanished
        let m = FixtureMeasure;
        let got = Focusable::<PersonHost>::reconcile(&s, want, &cx(&m, store.view()));
        assert_eq!(
            got,
            focus_of(&s, &store, 0, 0),
            "movies is the only present shelf left"
        );
        let _ = &mut s;
        store.run(PersonCmd::Close);
    }

    /// **Header pending vs answered-with-nothing vs answered-fully** — `header_flow`'s three
    /// states, mined from `ui/person.rs`'s own module doc ("Every header line below the name is
    /// optional… a header line is drawn only when it has content").
    #[test]
    fn header_flow_distinguishes_pending_from_answered_empty_from_answered_full() {
        let m = FixtureMeasure;
        // answered, with nothing: no reserved space for the meta/life/bio lines at all.
        let flow = header_flow(false, "", false, false, &m);
        assert!(flow.meta_y.is_none() && flow.life_y.is_none() && flow.bio_y.is_none());

        // pending: not yet asked at all — reserves the full placeholder stack even though every
        // cached run is still empty.
        let pending_flow = header_flow(true, "", false, false, &m);
        assert!(
            pending_flow.meta_y.is_some()
                && pending_flow.life_y.is_some()
                && pending_flow.bio_y.is_some()
        );
        assert!(
            pending_flow.exp_h > flow.exp_h,
            "the placeholder reserves real room, not the bare header's"
        );

        // answered, WITH content: the runs actually drive the reserved space.
        let full_flow = header_flow(false, "", true, false, &m);
        assert!(full_flow.meta_y.is_some());
        assert!(full_flow.life_y.is_none(), "no life facts were given");
    }

    /// **The `MORE` gate is the header's measured answer, not a per-frame wrap.** The set's
    /// person-page stack profile (2026-09-19) caught `draw_header` asking `bio_is_truncated` —
    /// a fresh `TextView` wrap of the whole bio, `TTF_SizeUTF8` per word — on every frame. The
    /// mark, OK's gate and `bio_available` now all read `bio_more`, which is `header_flow`'s
    /// `bio.truncates(BIO_W)` from the last remeasure, and it takes no measure capability at all.
    #[test]
    fn the_more_gate_reads_the_header_measure_not_a_fresh_wrap() {
        let _serial = crate::testlock::serial();
        let (mut store, mut s) = seed(1, 0);
        let m = FixtureMeasure;
        // The header shows the WHOLE biography now (the owner's pass: "la bio completa sin botón
        // más"), so nothing is ever truncated and the mark's gate never opens — however long the
        // text is. What this test still pins is the SEAM: the gate reads the header's own measured
        // flag, not a fresh wrap.
        let long = "A biography far longer than the header's three lines can hold. ".repeat(40);
        for bio in [long.as_str(), "One short line."] {
            let flow = header_flow(false, bio, false, false, &m);
            assert_eq!(flow.bio_truncated, bio_view(bio, flow.bio_small, &m).truncates(BIO_W));
            assert!(!flow.bio_truncated, "the header never truncates now: {:.20}", bio);
            s.header = flow;
            s.header_dirty = false;
            assert!(!s.bio_more());
        }
        s.header = header_flow(false, &long, false, false, &m);
        s.header_dirty = true;
        assert!(!s.bio_more(), "a header awaiting its remeasure offers no panel yet");
        store.run(PersonCmd::Close);
    }

    /// A page with NO shelves at all still walks header ↔ entry, and OK on either does nothing to
    /// the (nonexistent) catalog focus — `focused_movie` must answer `None` throughout.
    #[test]
    fn a_page_with_no_shelves_answers_no_focused_movie_anywhere() {
        let _serial = crate::testlock::serial();
        let (mut store, s) = seed(0, 0);
        assert!(s
            .focused_item(Some(crate::ui::machine::FocusKey {
                entry: s.entry,
                elem: HEADER_ELEM
            }), &cx(&FixtureMeasure, store.view()))
            .is_none());
        assert!(s
            .focused_item(Some(crate::ui::machine::FocusKey {
                entry: s.entry,
                elem: ENTRY_ELEM
            }), &cx(&FixtureMeasure, store.view()))
            .is_none());
        assert!(s
            .focused_item(Some(crate::ui::machine::FocusKey {
                entry: s.entry,
                elem: FIRST_CARD_ELEM
            }), &cx(&FixtureMeasure, store.view()))
            .is_none());
        let _ = &s;
        store.run(PersonCmd::Close);
    }

    /// `PressCommit` leaves immediately through the content contract; there is no pending latch.
    #[test]
    fn press_commit_on_a_card_pushes_detail_as_an_effect() {
        let _serial = crate::testlock::serial();
        let (mut store, mut s) = seed(2, 0);
        let m = FixtureMeasure;
        let cxv = cx(&m, store.view());
        let mut present = crate::ui::present::Present::new();
        let mut buf: Vec<crate::ui::machine::Stamped<PersonHost>> = Vec::new();
        {
            let mut fx = Effects::new(
                &mut buf,
                crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(0)),
                &mut present,
            );
            s.commit_card(&cxv, &mut fx);
        }
        assert!(buf.is_empty(), "no focus means no navigation effect");
        // Feed the identical `Cx` shape but with focus parked on the first movie tile.
        let cxv2 = Cx {
            views: store.view(),
            tick: Tick::default(),
            measure: &m,
            press: PressRead::default(),
            focus: FocusRead {
                current: Some(focus_of(&s, &store, 0, 0)),
            ..Default::default() },
            owner: InputOwner::Entry(EntryId(0)),
        };
        {
            let mut fx = Effects::new(
                &mut buf,
                crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(0)),
                &mut present,
            );
            s.commit_card(&cxv2, &mut fx);
        }
        assert!(buf.iter().any(|st| matches!(
            &st.fx,
            crate::ui::machine::Fx::App(AppFx::Content(ContentReq::Push(ContentArg::Detail { sid, rk })))
                if *sid == ServerId::UNSET && rk == "m0"
        )));
        store.run(PersonCmd::Close);
    }

    /// An explicit D-pad/pointer arrival on the header marks it (the bio truncation mark may show
    /// from then on); a landing that merely leaves the header as the resolved position (`Restore`)
    /// must not.
    #[test]
    fn focus_moved_marks_the_header_only_on_an_explicit_arrival() {
        let _serial = crate::testlock::serial();
        let (mut store, mut s) = seed(1, 0);
        let header_key = crate::ui::machine::FocusKey {
            entry: EntryId(0),
            elem: HEADER_ELEM,
        };
        let m = FixtureMeasure;
        let cxv = cx(&m, store.view());
        let mut present = crate::ui::present::Present::new();
        let mut buf: Vec<crate::ui::machine::Stamped<PersonHost>> = Vec::new();
        let mut fx = Effects::new(
            &mut buf,
            crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(0)),
            &mut present,
        );
        assert!(!s.header_marked);
        Machine::<PersonHost>::step(
            &mut s,
            &ScreenEvent::FocusMoved {
                from: None,
                to: header_key,
                by: By::Restore,
            },
            &cxv,
            &mut fx,
        );
        assert!(
            !s.header_marked,
            "a restore/landing is not an explicit arrival"
        );
        Machine::<PersonHost>::step(
            &mut s,
            &ScreenEvent::FocusMoved {
                from: None,
                to: header_key,
                by: By::Dir,
            },
            &cxv,
            &mut fx,
        );
        assert!(
            s.header_marked,
            "an explicit D-pad press onto the header marks it"
        );
        store.run(PersonCmd::Close);
    }

    fn hash(s: &PersonScreen) -> u64 {
        let mut canon = Canon::new();
        LogicalState::write(s, &mut canon);
        canon.finish()
    }

    /// The interner and its future allocation point are machine decisions, even when two pages
    /// currently draw the same person. A summary-only hash would miss both differences.
    #[test]
    fn logical_state_hash_includes_the_full_card_registry_and_counter() {
        let _serial = crate::testlock::serial();
        let (mut store, mut a) = seed(1, 0);
        let mut b = PersonScreen::new(
            EntryId(0),
            ServerId::UNSET,
            "161".to_string(),
            "5d77682aeb5d26001f1de4b0".to_string(),
            "Idina Menzel".to_string(),
            String::new(),
        );
        b.cards = a.cards.clone();
        assert_eq!(
            hash(&a),
            hash(&b),
            "identical machine state hashes identically"
        );

        b.cards.next += 1;
        assert_ne!(hash(&a), hash(&b), "the future allocator is part of state");
        b.cards.next = a.cards.next;
        b.cards.keys[0].elem += 1;
        assert_ne!(hash(&a), hash(&b), "the identity registry is part of state");
        b.cards = a.cards.clone();
        b.return_pending = true;
        assert_ne!(
            hash(&a),
            hash(&b),
            "return hydration changes future reconciliation even when the page draws identically"
        );
        let _ = &mut a;
        store.run(PersonCmd::Close);
    }

    /// Entry eviction preserves the identity interner in PageMemory. A reordered landing after
    /// remount therefore resolves the old engine element to the same movie, not merely the same
    /// numeric slot.
    #[test]
    fn evict_remount_with_reordered_shelf_preserves_movie_identity() {
        let _serial = crate::testlock::serial();
        let (mut store, original) = seed(2, 0);
        let old_focus = focus_of(&original, &store, 0, 1);
        assert_eq!(
            original
                .focused_item(Some(old_focus), &cx(&FixtureMeasure, store.view()))
                .map(|m| m.rk.as_str()),
            Some("m1")
        );
        let PageMemory::Person(memory) =
            Screen::<PersonHost>::memory_at(&original, Some(old_focus))
        else {
            panic!("Person must persist its interner through PageMemory::Person");
        };

        let mut remounted = PersonScreen::new(
            EntryId(0),
            ServerId::UNSET,
            "161".to_string(),
            "5d77682aeb5d26001f1de4b0".to_string(),
            "Idina Menzel".to_string(),
            String::new(),
        );
        remounted.restore(&memory);
        store.install_for_test(vec![item("m1"), item("m0")], Vec::new());
        remounted.sync_card_keys(&cx(&FixtureMeasure, store.view()));
        let measure = FixtureMeasure;
        let restored = Focusable::<PersonHost>::reconcile(
            &remounted, old_focus, &cx(&measure, store.view()));
        assert_eq!(restored.elem, old_focus.elem);
        assert_eq!(
            remounted
                .focused_item(Some(restored), &cx(&FixtureMeasure, store.view()))
                .map(|m| m.rk.as_str()),
            Some("m1")
        );
        store.run(PersonCmd::Close);
    }

    #[test]
    fn restoring_a_frozen_registry_never_rewinds_keys_minted_after_the_snapshot() {
        let _serial = crate::testlock::serial();
        let (mut store, mut screen) = seed(1, 0);
        let frozen = screen.memory();
        store.install_for_test(vec![item("m0"), item("newer")], Vec::new());
        screen.sync_card_keys(&cx(&FixtureMeasure, store.view()));
        let newer_elem = screen
            .elem_for(&store.view().current().unwrap().shelf(0)[1])
            .expect("the live body interned the later landing");
        let live_next = screen.cards.next;

        screen.restore(&frozen);

        assert_eq!(
            screen.elem_for(&store.view().current().unwrap().shelf(0)[1]),
            Some(newer_elem),
            "request-time memory merges into a live interner instead of replacing it"
        );
        assert_eq!(screen.cards.next, live_next);
        store.run(PersonCmd::Close);
    }

    /// The return-hydration fixture, single-source: the saved card is the ORIGIN's own, and the
    /// page is reopened WITHOUT its landing, so the card sits in the one resolving interval that
    /// still exists (the origin's own media fetch). The old share-source variant of this fixture
    /// retired with the old read layer: a non-origin source is born settled and never enters
    /// this interval at all.
    fn pending_return(
        measure: &FixtureMeasure,
    ) -> (
        crate::stores::person::PersonStore,
        PersonScreen,
        crate::ui::machine::FocusKey<u32>,
        ServerId,
    ) {
        crate::registry::reset_for_test();
        let origin =
            crate::registry::ServerId::from_raw(0);
        let mut store = crate::stores::person::PersonStore::default();
        store.run(PersonCmd::Open { sid: origin, key: "161".into(),
            guid: "5d77682aeb5d26001f1de4b0".into(), name: "Idina Menzel".into(),
            thumb: String::new() });
        let mut original = PersonScreen::new(
            EntryId(0),
            origin,
            "161".to_string(),
            "5d77682aeb5d26001f1de4b0".to_string(),
            "Idina Menzel".to_string(),
            String::new(),
        );
        store.install_source_for_test(origin, vec![item_on(origin, "wanted")], Vec::new());
        original.sync_card_keys(&cx(measure, store.view()));
        let old_focus = focus_of(&original, &store, 0, 0);
        let PageMemory::Person(memory) =
            Screen::<PersonHost>::memory_at(&original, Some(old_focus))
        else {
            panic!("Person must persist its interner through PageMemory::Person");
        };

        store.run(PersonCmd::Close);
        let mut returned = PersonScreen::new(
            EntryId(0),
            origin,
            "161".to_string(),
            "5d77682aeb5d26001f1de4b0".to_string(),
            "Idina Menzel".to_string(),
            String::new(),
        );
        returned.restore(&memory);
        let mut present = crate::ui::present::Present::new();
        let mut out = Vec::new();
        let mut fx = Effects::new(
            &mut out,
            crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(0)),
            &mut present,
        );
        Machine::<PersonHost>::step(
            &mut returned,
            &ScreenEvent::RestoreMemory(PageMemory::Person(memory)),
            &cx_at(measure, store.view(), old_focus),
            &mut fx,
        );
        Machine::<PersonHost>::step(
            &mut returned,
            &ScreenEvent::Enter(Enter::Restored),
            &cx_at(measure, store.view(), old_focus),
            &mut fx,
        );
        store.run(PersonCmd::Open { sid: origin, key: "161".into(),
            guid: "5d77682aeb5d26001f1de4b0".into(), name: "Idina Menzel".into(),
            thumb: String::new() });
        (store, returned, old_focus, origin)
    }

    #[test]
    fn a_direction_abandons_an_unavailable_return_card_and_allows_fallback() {
        let _serial = crate::testlock::serial();
        let measure = FixtureMeasure;
        let (mut store, mut returned, old_focus, origin) = pending_return(&measure);
        let mut present = crate::ui::present::Present::new();
        let mut out = Vec::new();
        let mut fx = Effects::new(
            &mut out,
            crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(0)),
            &mut present,
        );
        Machine::<PersonHost>::step(
            &mut returned,
            &ScreenEvent::StoreChanged(crate::stores::StoreId::Person.ord(), 1),
            &cx_at(&measure, store.view(), old_focus),
            &mut fx,
        );
        assert!(
            returned.return_pending,
            "the origin's own unlanded fetch is the interval that holds the return card"
        );
        let right = ScreenEvent::Input(InputEvent {
            at: Tick::default(),
            source: crate::ui::machine::Source::Replay,
            kind: InputKind::Key {
                key: Key::Right,
                sym: 0,
                wcode: 0,
                edge: Edge::Down,
                at_edge: false,
            },
        });
        assert_eq!(
            Machine::<PersonHost>::step(
                &mut returned,
                &right,
                &cx_at(&measure, store.view(), old_focus),
                &mut fx,
            ),
            Handled::No,
            "the engine still owns directional movement"
        );
        assert!(!returned.return_pending);
        store.install_source_for_test(origin, vec![item_on(origin, "available")], Vec::new());
        Machine::<PersonHost>::step(
            &mut returned,
            &ScreenEvent::StoreChanged(crate::stores::StoreId::Person.ord(), 2),
            &cx_at(&measure, store.view(), old_focus),
            &mut fx,
        );
        assert_eq!(
            Focusable::<PersonHost>::reconcile(&returned, old_focus, &cx_at(&measure, store.view(), old_focus)),
            focus_of(&returned, &store, 0, 0),
            "once the fetch lands, the dispatcher's reconcile seats the available card"
        );
        store.run(PersonCmd::Close);
        crate::registry::reset_for_test();
    }

    #[test]
    fn a_successful_empty_source_answer_releases_the_return_card_to_fallback() {
        let _serial = crate::testlock::serial();
        let measure = FixtureMeasure;
        let (mut store, mut returned, old_focus, origin) = pending_return(&measure);
        store.install_source_for_test(origin, Vec::new(), Vec::new());
        let mut present = crate::ui::present::Present::new();
        let mut out = Vec::new();
        let mut fx = Effects::new(
            &mut out,
            crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(0)),
            &mut present,
        );
        Machine::<PersonHost>::step(
            &mut returned,
            &ScreenEvent::StoreChanged(crate::stores::StoreId::Person.ord(), 1),
            &cx_at(&measure, store.view(), old_focus),
            &mut fx,
        );
        assert!(
            !returned.return_pending,
            "a successful empty media answer is terminal for this saved source"
        );
        store.run(PersonCmd::Close);
        crate::registry::reset_for_test();
    }

    /// Returning to a retained Person A first reclaims the single-slot store from Person B. That
    /// request is asynchronous: until A's own shelves land, the old engine key is deliberately
    /// absent from the published rows. Reconciliation must hold that known identity instead of
    /// rewriting the engine cursor to Header; the reordered landing can then resolve the same key
    /// back to the same movie without a screen-local focus copy.
    #[test]
    fn retained_back_holds_the_known_card_key_until_the_requested_person_lands() {
        let _serial = crate::testlock::serial();
        crate::registry::reset_for_test();
        let origin =
            crate::registry::ServerId::from_raw(1);
        let mut store = crate::stores::person::PersonStore::default();
        store.run(PersonCmd::Open { sid: origin, key: "161".into(),
            guid: "5d77682aeb5d26001f1de4b0".into(), name: "Idina Menzel".into(),
            thumb: String::new() });
        let mut first = PersonScreen::new(
            EntryId(0),
            origin,
            "161".to_string(),
            "5d77682aeb5d26001f1de4b0".to_string(),
            "Idina Menzel".to_string(),
            String::new(),
        );
        store.install_source_for_test(
            origin,
            vec![item_on(origin, "m0"), item_on(origin, "m1")],
            Vec::new(),
        );
        first.sync_card_keys(&cx(&FixtureMeasure, store.view()));
        let old_focus = focus_of(&first, &store, 0, 1);
        assert_eq!(
            first
                .focused_item(Some(old_focus), &cx(&FixtureMeasure, store.view()))
                .map(|movie| movie.rk.as_str()),
            Some("m1")
        );
        let PageMemory::Person(memory) = Screen::<PersonHost>::memory_at(&first, Some(old_focus))
        else {
            panic!("Person must persist its interner through PageMemory::Person");
        };

        let _other = PersonScreen::new(
            EntryId(8),
            origin,
            "other".to_string(),
            "other-guid".to_string(),
            "Other Person".to_string(),
            String::new(),
        );
        store.run(PersonCmd::Open { sid: origin, key: "other".into(), guid: "other-guid".into(),
            name: "Other Person".into(), thumb: String::new() });
        assert!(first.person(&cx(&FixtureMeasure, store.view())).is_none(), "Person B displaced Person A");

        let measure = FixtureMeasure;
        let mut present = crate::ui::present::Present::new();
        let mut out = Vec::new();
        let mut fx = Effects::new(
            &mut out,
            crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(0)),
            &mut present,
        );
        Machine::<PersonHost>::step(
            &mut first,
            &ScreenEvent::RestoreMemory(PageMemory::Person(memory)),
            &cx_at(&measure, store.view(), old_focus),
            &mut fx,
        );
        Machine::<PersonHost>::step(
            &mut first,
            &ScreenEvent::StoreChanged(crate::stores::StoreId::Person.ord(), 1),
            &cx_at(&measure, store.view(), old_focus),
            &mut fx,
        );
        assert!(
            first.return_pending,
            "Person B's store notice is not an answer about A"
        );
        assert_eq!(
            Focusable::<PersonHost>::reconcile(&first, old_focus, &cx_at(&measure, store.view(), old_focus)),
            old_focus,
            "a wrong-person notice cannot consume return hydration"
        );
        Machine::<PersonHost>::step(
            &mut first,
            &ScreenEvent::Enter(Enter::Restored),
            &cx_at(&measure, store.view(), old_focus),
            &mut fx,
        );
        store.run(PersonCmd::Open { sid: origin, key: "161".into(),
            guid: "5d77682aeb5d26001f1de4b0".into(), name: "Idina Menzel".into(),
            thumb: String::new() });
        assert!(first.person(&cx(&FixtureMeasure, store.view())).is_some(), "return reclaims Person A's store");
        assert!(
            first.person(&cx(&FixtureMeasure, store.view())).unwrap().shelf(0).is_empty(),
            "the addressed shelves have not landed yet"
        );
        assert_eq!(
            Focusable::<PersonHost>::reconcile(&first, old_focus, &cx_at(&measure, store.view(), old_focus)),
            old_focus,
            "a known return identity must survive the empty resolving interval"
        );

        store.install_source_for_test(
            origin,
            vec![item_on(origin, "m1"), item_on(origin, "m0")],
            Vec::new(),
        );
        Machine::<PersonHost>::step(
            &mut first,
            &ScreenEvent::StoreChanged(crate::stores::StoreId::Person.ord(), 2),
            &cx_at(&measure, store.view(), old_focus),
            &mut fx,
        );
        assert!(
            !first.return_pending,
            "the matching card landing retires hydration"
        );
        let restored =
            Focusable::<PersonHost>::reconcile(&first, old_focus, &cx_at(&measure, store.view(), old_focus));
        assert_eq!(restored, old_focus);
        assert_eq!(
            first
                .focused_item(Some(restored), &cx(&FixtureMeasure, store.view()))
                .map(|movie| movie.rk.as_str()),
            Some("m1"),
            "the reordered landing resolves the preserved identity"
        );
        store.run(PersonCmd::Close);
        crate::registry::reset_for_test();
    }
    /// The same delayed interval exists after the dispatcher's body cap evicts the Person screen:
    /// PageMemory restores the interner before `Enter(Restored)`, while the new body has already
    /// opened an empty A store. The saved engine key must remain intact until A's shelves arrive.
    #[test]
    fn cold_remount_holds_the_memory_interner_key_until_reordered_shelves_land() {
        let _serial = crate::testlock::serial();
        crate::registry::reset_for_test();
        let sid = crate::registry::ServerId::from_raw(2);
        let mut store = crate::stores::person::PersonStore::default();
        store.run(PersonCmd::Open { sid, key: "161".into(),
            guid: "5d77682aeb5d26001f1de4b0".into(), name: "Idina Menzel".into(),
            thumb: String::new() });
        let mut original = PersonScreen::new(
            EntryId(0),
            sid,
            "161".to_string(),
            "5d77682aeb5d26001f1de4b0".to_string(),
            "Idina Menzel".to_string(),
            String::new(),
        );
        store.install_source_for_test(
            sid,
            vec![item_on(sid, "m0"), item_on(sid, "m1")],
            Vec::new(),
        );
        original.sync_card_keys(&cx(&FixtureMeasure, store.view()));
        let old_focus = focus_of(&original, &store, 0, 1);
        let PageMemory::Person(memory) =
            Screen::<PersonHost>::memory_at(&original, Some(old_focus))
        else {
            panic!("Person must persist its interner through PageMemory::Person");
        };

        store.run(PersonCmd::Close);
        let mut remounted = PersonScreen::new(
            EntryId(0),
            sid,
            "161".to_string(),
            "5d77682aeb5d26001f1de4b0".to_string(),
            "Idina Menzel".to_string(),
            String::new(),
        );
        remounted.restore(&memory);

        let measure = FixtureMeasure;
        let mut present = crate::ui::present::Present::new();
        let mut out = Vec::new();
        let mut fx = Effects::new(
            &mut out,
            crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(0)),
            &mut present,
        );
        Machine::<PersonHost>::step(
            &mut remounted,
            &ScreenEvent::RestoreMemory(PageMemory::Person(memory)),
            &cx_at(&measure, store.view(), old_focus),
            &mut fx,
        );
        Machine::<PersonHost>::step(
            &mut remounted,
            &ScreenEvent::Enter(Enter::Restored),
            &cx_at(&measure, store.view(), old_focus),
            &mut fx,
        );
        store.run(PersonCmd::Open { sid, key: "161".into(),
            guid: "5d77682aeb5d26001f1de4b0".into(), name: "Idina Menzel".into(),
            thumb: String::new() });
        assert!(remounted.person(&cx(&FixtureMeasure, store.view())).unwrap().shelf(0).is_empty());
        assert_eq!(
            Focusable::<PersonHost>::reconcile(&remounted, old_focus, &cx_at(&measure, store.view(), old_focus)),
            old_focus,
            "CAP eviction must not turn the saved card identity into Header while A reloads"
        );

        store.install_source_for_test(
            sid,
            vec![item_on(sid, "m1"), item_on(sid, "m0")],
            Vec::new(),
        );
        Machine::<PersonHost>::step(
            &mut remounted,
            &ScreenEvent::StoreChanged(crate::stores::StoreId::Person.ord(), 2),
            &cx_at(&measure, store.view(), old_focus),
            &mut fx,
        );
        assert!(!remounted.return_pending);
        let restored =
            Focusable::<PersonHost>::reconcile(&remounted, old_focus, &cx_at(&measure, store.view(), old_focus));
        assert_eq!(restored, old_focus);
        assert_eq!(
            remounted
                .focused_item(Some(restored), &cx(&FixtureMeasure, store.view()))
                .map(|movie| movie.rk.as_str()),
            Some("m1")
        );
        store.run(PersonCmd::Close);
        crate::registry::reset_for_test();
    }

    #[test]
    fn restore_reclaims_only_a_displaced_store_and_preserves_shell_scroll() {
        let _serial = crate::testlock::serial();
        let (mut store, mut first) = seed(2, 0);
        first.scroll.scroll.jump(173.0);
        let _other = PersonScreen::new(
            EntryId(8),
            ServerId::UNSET,
            "other".to_string(),
            "other-guid".to_string(),
            "Other Person".to_string(),
            String::new(),
        );
        store.run(PersonCmd::Open { sid: ServerId::UNSET, key: "other".into(),
            guid: "other-guid".into(), name: "Other Person".into(), thumb: String::new() });
        assert!(first.person(&cx(&FixtureMeasure, store.view())).is_none());

        let measure = FixtureMeasure;
        let mut present = crate::ui::present::Present::new();
        let mut out = Vec::new();
        let mut fx = Effects::new(
            &mut out,
            crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(0)),
            &mut present,
        );
        Machine::<PersonHost>::step(
            &mut first,
            &ScreenEvent::Enter(Enter::Restored),
            &cx(&measure, store.view()),
            &mut fx,
        );
        store.run(PersonCmd::Open { sid: ServerId::UNSET, key: "161".into(),
            guid: "5d77682aeb5d26001f1de4b0".into(), name: "Idina Menzel".into(),
            thumb: String::new() });
        assert!(first.person(&cx(&FixtureMeasure, store.view())).is_some());
        assert_eq!(first.scroll.scroll.pos, 173.0);

        // A second restore while the matching store is already current is a true no-op.
        let before_gen = store.gen();
        Machine::<PersonHost>::step(
            &mut first,
            &ScreenEvent::Enter(Enter::Restored),
            &cx(&measure, store.view()),
            &mut fx,
        );
        assert_eq!(
            store.gen(),
            before_gen
        );
        assert_eq!(first.scroll.scroll.pos, 173.0);
        store.run(PersonCmd::Close);
    }

    #[test]
    fn back_and_hold_emit_their_content_effects_without_latches() {
        let _serial = crate::testlock::serial();
        let (mut store, mut s) = seed(1, 0);
        let measure = FixtureMeasure;
        let mut present = crate::ui::present::Present::new();
        let mut out = Vec::new();

        let mut run = |screen: &mut PersonScreen,
                       event: ScreenEvent<PersonHost>,
                       focus: Option<crate::ui::machine::FocusKey<u32>>| {
            let context = Cx {
                views: store.view(),
                tick: Tick::default(),
                measure: &measure,
                press: PressRead::default(),
                focus: FocusRead { current: focus , ..Default::default() },
                owner: InputOwner::Entry(screen.entry),
            };
            let mut fx = Effects::new(
                &mut out,
                crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(0)),
                &mut present,
            );
            Machine::<PersonHost>::step(screen, &event, &context, &mut fx)
        };

        let card = focus_of(&s, &store, 0, 0);
        assert_eq!(
            run(
                &mut s,
                ScreenEvent::PressHold(crate::ui::machine::PressId(2)),
                Some(card)
            ),
            Handled::Yes
        );
        let back = ScreenEvent::Input(InputEvent {
            at: Tick::default(),
            source: crate::ui::machine::Source::Replay,
            kind: InputKind::Key {
                key: Key::Back,
                sym: 0,
                wcode: 0,
                edge: Edge::Down,
                at_edge: false,
            },
        });
        assert_eq!(run(&mut s, back, Some(card)), Handled::Yes);
        drop(run);

        assert!(out.iter().any(|st| matches!(
            &st.fx,
            crate::ui::machine::Fx::App(AppFx::Content(ContentReq::ItemMenu))
        )));
        assert!(out.iter().any(|st| matches!(
            &st.fx,
            crate::ui::machine::Fx::App(AppFx::Content(ContentReq::Back))
        )));
        store.run(PersonCmd::Close);
    }

    #[test]
    fn the_loaded_back_control_paints_above_the_opaque_wash_and_content() {
        let _serial = crate::testlock::serial();
        let (mut store, mut s) = seed(2, 1);
        let measure = FixtureMeasure;
        let context = cx(&measure, store.view());
        let mut out = Vec::new();
        let mut present = crate::ui::present::Present::new();
        let mut fx = Effects::new(
            &mut out,
            crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(0)),
            &mut present,
        );
        Machine::<PersonHost>::step(
            &mut s,
            &ScreenEvent::Tick(Tick { ms: 16, dt_us: 16_667 }),
            &context,
            &mut fx,
        );
        drop(fx);
        assert!(!s.amb.is_flat(), "the loaded page must exercise a covering blue wash");

        let mut frame = crate::ui::screen::DrawFrame::new(&context, crate::ui::Painter::recording());
        let ops = crate::ui::draw_census::capture(|| {
            crate::gfx::without_frame_clear(|| Screen::<PersonHost>::draw(&mut s, &mut frame));
        });
        let wash = ops.iter().position(|(tag, rect)| {
            *tag == 16 && [rect.x, rect.y, rect.w, rect.h] == [0.0, 0.0, SCR_W, SCR_H]
        }).expect("the loaded draw paints its opaque ambient wash");
        let origin = crate::ui::widgets::back_control_frame();
        let back = ops.iter().rposition(|(tag, rect)| {
            *tag == 10 && [rect.x, rect.y, rect.w, rect.h] == [origin.x, origin.y, origin.w, origin.h]
        }).expect("the loaded draw paints the shared Back disc");
        assert!(back > wash, "the opaque wash must not paint over Back: {ops:?}");
        assert_eq!(back, ops.len() - 1, "no later page content may cover Back: {ops:?}");
        store.run(PersonCmd::Close);
    }

    #[test]
    fn the_visible_back_control_is_available_before_the_person_lands() {
        let _serial = crate::testlock::serial();
        let store = crate::stores::person::PersonStore::default();
        let mut s = PersonScreen::new(EntryId(9), ServerId::UNSET, "pending".into(), String::new(), "Pending".into(), String::new());
        let measure = FixtureMeasure;
        let context = cx(&measure, store.view());
        let mut frame = crate::ui::screen::DrawFrame::new(&context, crate::ui::Painter::root());
        crate::gfx::without_frame_clear(|| Screen::<PersonHost>::draw(&mut s, &mut frame));
        let stop = frame.stops().iter().find(|stop| stop.key.elem == crate::screens::registry::HEADER_CRUMB)
            .expect("the loading state keeps a way back");
        let origin = crate::ui::widgets::back_control_frame();
        assert_eq!([stop.rect.x, stop.rect.y, stop.rect.w, stop.rect.h],
            [origin.x, origin.y, origin.w, origin.h]);
        let mut out = Vec::new();
        let mut present = crate::ui::present::Present::new();
        let mut fx = Effects::new(&mut out, crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(0)), &mut present);
        let handled = Machine::<PersonHost>::step(&mut s,
            &ScreenEvent::Activate(crate::screens::registry::HEADER_CRUMB), &context, &mut fx);
        assert_eq!(handled, Handled::Yes);
        assert!(out.iter().any(|event| matches!(event.fx,
            crate::ui::machine::Fx::App(AppFx::Content(ContentReq::Back)))));
    }

    #[test]
    fn the_visible_back_control_registers_and_navigates() {
        let _serial = crate::testlock::serial();
        let (mut store, mut s) = seed(1, 0);
        let measure = FixtureMeasure;
        let context = cx(&measure, store.view());
        let person = s.person(&context).expect("seeded person");
        let mut frame = crate::ui::screen::DrawFrame::new(&context, crate::ui::Painter::root());
        s.record_stops(&mut frame, &person, None);
        let origin = crate::ui::widgets::back_control_frame();
        let stop = frame.stops().iter().find(|stop| stop.key.elem == crate::screens::registry::HEADER_CRUMB)
            .expect("Person publishes its visible Back control");
        assert_eq!([stop.rect.x, stop.rect.y, stop.rect.w, stop.rect.h],
            [origin.x, origin.y, origin.w, origin.h]);

        let mut out = Vec::new();
        let mut present = crate::ui::present::Present::new();
        let mut fx = Effects::new(&mut out, crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(0)), &mut present);
        let handled = Machine::<PersonHost>::step(&mut s,
            &ScreenEvent::Activate(crate::screens::registry::HEADER_CRUMB), &context, &mut fx);
        assert_eq!(handled, Handled::Yes);
        assert!(out.iter().any(|st| matches!(st.fx,
            crate::ui::machine::Fx::App(AppFx::Content(ContentReq::Back)))));
        store.run(PersonCmd::Close);
    }

    #[test]
    fn header_geometric_anchor_is_not_its_pointer_hit_rectangle() {
        let _serial = crate::testlock::serial();
        let (mut store, s) = seed(1, 0);
        let anchor = s.header_anchor();
        let hit = s.header_rect();
        assert_eq!(anchor.x, MARGIN_X);
        assert_eq!(anchor.w, 0.0, "the navigation projection stays left-pinned");
        assert!(
            hit.w > 0.0 && hit.h > 0.0,
            "the drawn biography band is clickable"
        );

        let measure = FixtureMeasure;
        let placed = Focusable::<PersonHost>::place(
            &s, &HEADER_ELEM, &cx(&measure, store.view()), At::Drawn)
            .expect("the header is a real engine element");
        assert_eq!(
            (placed.rect.x, placed.rect.y, placed.rect.w, placed.rect.h),
            (hit.x, hit.y, hit.w, hit.h),
            "place and the recorded stop share the hit geometry"
        );
        store.run(PersonCmd::Close);
    }

    #[test]
    fn focus_walks_only_the_shelves_that_exist() {
        let _serial = crate::testlock::serial();
        let (mut store, s) = seed(3, 0);
        let measure = FixtureMeasure;
        let context = cx(&measure, store.view());
        let mut groups = Vec::new();
        Focusable::<PersonHost>::groups(&s, &context, &mut groups);
        assert!(groups.iter().any(|g| g.id == SHELF_GROUP[0] && g.len == 3));
        assert!(!groups.iter().any(|g| g.id == SHELF_GROUP[1]));
        let last = focus_of(&s, &store, 0, 2);
        assert!(matches!(
            Focusable::<PersonHost>::neighbour(&s, last, Dir::Right, &context),
            Step::Edge
        ));
        store.run(PersonCmd::Close);
    }

    /// A shelf ends where its tiles end, as on Home, Search and Detail: LEFT and RIGHT past either
    /// end stay put. The show shelf used to hand RIGHT to the wider film shelf above it.
    #[test]
    fn a_shelf_stops_at_both_ends_instead_of_jumping_to_the_other_one() {
        use crate::ui::focus::{FocusEngine, Outcome};
        let _serial = crate::testlock::serial();
        let (mut store, s) = seed(3, 1);
        let measure = FixtureMeasure;
        let context = cx(&measure, store.view());
        let show = focus_of(&s, &store, 1, 0);
        let owner = InputOwner::Entry(show.entry);
        for dir in [Dir::Left, Dir::Right] {
            let mut engine: FocusEngine<u32> = FocusEngine::new();
            engine.set(owner, show, Some(SHELF_GROUP[1]), crate::ui::screen::By::Restore);
            let moved = engine.move_dir::<PersonHost>(owner, &s, &[], dir, &context);
            assert!(matches!(moved, Outcome::Nothing), "{dir:?} left the shelf: {moved:?}");
            assert_eq!(engine.current(owner), Some(show));
        }
        store.run(PersonCmd::Close);
    }

    #[test]
    fn the_portrait_stands_clear_of_the_back_disc() {
        let back = crate::ui::widgets::back_control_frame();
        assert!(HEADER_TOP >= back.y + back.h);
    }

    /// A 2:3 photo is drawn whole, at both header sizes.
    #[test]
    fn the_portrait_shows_the_whole_photo() {
        for h in [PORTRAIT_BARE, PORTRAIT_EXP] {
            let uv = Rect::new(0.0, 0.0, portrait_w(h), h).cover_uv(
                PORTRAIT_RES.0 as f32, PORTRAIT_RES.1 as f32, crate::ui::Crop::Headshot);
            for (got, want) in uv.iter().zip(crate::gfx::UV_FULL) {
                assert!((got - want).abs() < 1e-3, "{uv:?} crops the photo at height {h}");
            }
        }
    }

    #[test]
    fn the_first_shelf_fits_at_rest() {
        let h = shelf_block_h_at(card_row::under_band(1.0));
        for band in [PORTRAIT_BARE, PORTRAIT_EXP] {
            let top = HEADER_TOP + band + BAND_GAP_TO_SHELF;
            assert_eq!(reveal_block(0.0, top, h, top + h + BOTTOM_PAD), 0.0);
        }
    }

    #[test]
    fn both_shelves_fit_under_the_back_disc() {
        let open = shelf_block_h_at(card_row::under_band(1.0));
        let rest = shelf_block_h_at(card_row::under_band(0.0));
        assert!(rest + SHELF_GAP + open <= SCR_H - BOTTOM_PAD - TOP_MARGIN);
    }

    /// Leaving the first shelf scrolls the header away; returning to it brings the header back.
    #[test]
    fn going_back_to_the_first_shelf_returns_to_the_top() {
        let _serial = crate::testlock::serial();
        let (mut store, mut s) = seed(1, 1);
        s.header.exp_h = PORTRAIT_EXP;
        s.scroll.scroll.jump(200.0);
        let person = store.view().current().unwrap();
        let at = |kind| Some(focus_of(&s, &store, kind, 0).elem);
        let want = |kind| scroll_target(&s.scroll, &s.live_flow(person, at(kind)), &s.settled_flow(person, at(kind)));
        assert_eq!(want(0), 0.0);
        assert!(want(1) > 0.0);
        store.run(PersonCmd::Close);
    }

    #[test]
    fn reaching_the_second_shelf_scrolls_it_fully_into_view_and_no_further() {
        let h = shelf_block_h_at(card_row::under_band(1.0));
        let top = HEADER_TOP + PORTRAIT_EXP + BAND_GAP_TO_SHELF + h + SHELF_GAP;
        let content = top + h + BOTTOM_PAD;
        let want = reveal_block(0.0, top, h, content);
        assert!(want > 0.0);
        assert!(top + h - want <= SCR_H);
        assert!(top - want >= TOP_MARGIN);
    }

    #[test]
    fn a_shelf_here_pitches_like_a_shelf_on_home() {
        assert_eq!(
            SHELF_GAP + shelf_block_h_at(card_row::under_band(1.0)) - SHELF_STYLE.h,
            crate::ui::consts::ROW_PITCH - CARD_H,
            "only the card's own height differs"
        );
        assert_eq!(SHELF_LABEL_H, TITLE_DY + CARD_DY);
    }

}
