//! Owned Detail page (restructure phase 7).
//!
//! The focus groups are composed here; section modules own their geometry and paint. Focus and
//! remembered group cursors belong exclusively to the input engine. This instance stores only
//! content decisions (season debounce/restoration and server reconciliation) and render state
//! (springs, metrics and caches). User input cancels restoration, never the reconciliation owed.

mod cast;
mod collection;
mod episodes;
mod extras;
mod guest_stars;
mod hero;
mod related;
mod season;
mod season_rail;
mod section;
mod table;
mod trailer;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod geometry_tests;
#[cfg(test)]
mod first_frame_tests;
#[cfg(test)]
mod identity_tests;

use crate::metadata::{Detail, Extra, Spot};
use crate::screens::registry::PlayIntent;
use crate::registry::ServerId;
use crate::stores::metadata::MetadataCmd;
use crate::stores::viewstate::ViewStateCmd;
use crate::stores::{StoreCmd, StoreId};
use crate::ui::card_row::{self, CardRow, RowStyle};
use crate::ui::frame::Budget;
use crate::ui::hero_logo::{HeroLogo, LogoRung};
use crate::ui::label::HAlign;
use crate::ui::machine::{
    Canon, Cx, Edge, Effects, EntryId, FocusKey, Fx, GroupId, Handled, InputKind, Key,
    Leave, LogicalState, Machine, Tick,
};
use crate::ui::present::{PresentEvent, Provenance};
use crate::ui::screen::{
    Activate, At, AxisMask, By, Dir, DrawFrame, EdgeRule, ElemKind, Enter, FocusSource, Focusable,
    GroupKind, GroupSpec, HitSource, Hover, Link, Placed, RenderStrategy, Screen, ScreenEvent,
    Seat, Step, Stop,
};
use crate::ui::widgets::{
    AmbientWash, Button, CircleButton, ControlGround, ControlPalette, CtlPop, PosterMark,
};
use crate::ui::{hero_alpha, theme, Env, Painter, Rect, Spring, View};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};

use super::registry::{AppFx, AppMsg, ContentArg, ContentLike, ContentReq, PageMemory, DetailIdentity, DetailKey, DetailMemory, ContentPanel, DetailRefreshPhase};

const FIRST_ITEM_ELEM: u32 = 2048;

const SECTION_GAP: f32 = theme::space::XL;
// The season column and the episode list are ONE side-by-side block now (issue #449): the old
// `TAB_EP_GAP` (the tabs hugging their episodes) is no longer a vertical gap; it became the
// 48px horizontal gap between the column and the list, `episodes::SIDE_GAP`, folded into
// `episodes::LIST_X`.
/// How present the pinned compact title is: the hero's own fade brings it IN, and the first block
/// below the hero taking its first stretch of travel takes it out again.
///
/// `first_top` is the SETTLED top of that block, so `first_top - TOP_MARGIN` is the scroll at which
/// it has come to rest under the title — every pixel past that is the block moving up THROUGH the
/// title's band, which is the moment the owner asked for it to be gone. Pure, and separate from the
/// draw, because the direction of this ramp is the whole rule and both wrong directions shipped to
/// the panel once each.
/// Does the poster column belong on screen this frame? It rides the page CHROME, not the backdrop
/// fade: the poster is part of the hero's furniture and recedes with it when a trailer preview
/// takes the frame.
fn preview_art_visible(chrome: f32) -> bool {
    chrome > 0.01
}

/// How present the veil under the pinned header is. Absent until the first block below the hero has
/// come to rest, then whole within a few pixels of its travel: nothing of the page is in that band
/// before, and everything that enters it after is on its way out.
fn header_veil_alpha(scroll: f32, first_top: f32) -> f32 {
    let rest = (first_top - crate::ui::detail_layout::TOP_MARGIN).max(0.0);
    ((scroll - rest) / HEADER_VEIL_TRAVEL).clamp(0.0, 1.0)
}
const HEADER_VEIL_TRAVEL: f32 = 24.0;

fn compact_title_alpha(scroll: f32, first_top: f32, hero_visible: f32) -> f32 {
    let hide_at = (first_top - crate::ui::detail_layout::TOP_MARGIN).max(0.0);
    let travelled = ((scroll - hide_at) / COMPACT_TITLE_FADE).clamp(0.0, 1.0);
    ((1.0 - hero_visible) * (1.0 - travelled)).clamp(0.0, 1.0)
}

const HERO_FADE: f32 = 400.0;
/// Over how much scroll the pinned compact title leaves once the first below-hero block starts to
/// travel. Half the hero's own fade: the title is chrome the page has already handed over, so it
/// should be gone by the time the block above it is properly on its way.
const COMPACT_TITLE_FADE: f32 = 200.0;
const EP_SCALE_MAX: usize = 40;
const K_SCROLL: f32 = crate::ui::consts::K_SCROLL;
const K_STRIP_SCROLL: f32 = 240.0;


/// **The linked facts' elems** - one per chip, in a range of their own so the hero's identities,
/// the sections' and these cannot collide. The genres open the range and `table` carves the
/// directors, writers and studios out of the rest of its sixteen slots; the tags take the free
/// slots just below it.
///
/// **Below `FIRST_ITEM_ELEM`, in the slot the sections leave free.** The range was `0x2000`, which
/// is inside the projection space (`FIRST_ITEM_ELEM..`): the page's own locator reads anything up
/// there as a PROJECTED key and looks it up in `local_by_key`, so a chip's element resolved to
/// nothing and could not be placed. It only ever worked as a hit rect, which is exactly the gap
/// this table closes. `cast` ends at 1664, `extras` occupies 1728..1760, and the space up to 2048
/// is unclaimed.
pub(crate) const GENRE_ELEM_BASE: u32 = 1792;

pub(crate) const SHAPE: &str = "DetailScreen{return_pending:bool,next_elem:u32,keys:[DetailKey{identity:DetailIdentity,elem:u32}],sid:u32,rk:str,pending_season:opt<u32>,season_settle:f32,refresh:u32,restore:opt<RestoreIntent{spot:Spot{section:u32,col:u32,ep_text:bool,saved_col:[u32;8],season:opt<u64>},episode:opt<str>,season_requested:bool}>}";

const _: () = assert!(hero::HERO_ELEM_RANGE_END == season::SEASON_ELEM_RANGE_START);
const _: () = assert!(season::SEASON_ELEM_RANGE_END == episodes::EPISODES_ELEM_RANGE_START);
const _: () = assert!(episodes::EPISODES_ELEM_RANGE_END == related::RELATED_ELEM_RANGE_START);
const _: () = assert!(related::RELATED_ELEM_RANGE_END == cast::CAST_ELEM_RANGE_START);
/// The season rail fills the free slot between cast and extras.
const _: () = assert!(cast::CAST_ELEM_RANGE_END == season_rail::SEASON_RAIL_ELEM_RANGE_START);
const _: () = assert!(season_rail::SEASON_RAIL_ELEM_RANGE_END == extras::EXTRAS_ELEM_RANGE_START);
const _: () = assert!(extras::EXTRAS_ELEM_RANGE_END <= FIRST_ITEM_ELEM);
/// The genre chips live in the free slot above `extras` and below the projection space.
const _: () = assert!(GENRE_ELEM_BASE > extras::EXTRAS_ELEM_RANGE_END
    && GENRE_ELEM_BASE + 16 <= FIRST_ITEM_ELEM);
/// The guest stars occupy the tail of the same free slot, clear of the genre chips.
const _: () = assert!(guest_stars::GUEST_STARS_ELEM_RANGE_START >= GENRE_ELEM_BASE + 16
    && guest_stars::GUEST_STARS_ELEM_RANGE_END <= FIRST_ITEM_ELEM);

#[derive(Clone)]
struct RestoreIntent {
    spot: Spot,
    episode: Option<String>,
    season_requested: bool,
}

pub(crate) struct DetailScreen {
    entry: EntryId,
    sid: ServerId,
    rk: String,
    keys: Vec<DetailKey>,
    next_elem: u32,
    // Published identity projections, rebuilt only at mount/landings, never while drawing.
    key_by_local: std::collections::HashMap<u32, u32>,
    local_by_key: std::collections::HashMap<u32, u32>,
    return_pending: bool,

    // Logical decisions. None is a focus cursor.
    pending_season: Option<usize>,
    /// Elapsed seconds of the current settle, hashed as part of logical state (`LogicalState::
    /// write`). Deliberately still a raw per-frame increment (phase 12 D4 did NOT move this onto
    /// `motion::Ramp`): a `Ramp`'s absolute-`Tick.ms` math computes the same real quantity through
    /// a different float operation sequence that measurably diverges the hash against the
    /// committed replay fixtures. The `tick` arm that advances it explains the fix that DID land —
    /// the dwell timer now reports `Motion`, which it never did before.
    season_settle: f32,
    /// Presentation only. Not hashed: a `SHAPE` bump would invalidate every detail fixture for a
    /// timer that is not a logical decision.
    preview_dwell: f32,
    preview_promoted: bool,
    preview_art: f32,
    /// Identity line, ratings, facts and people — everything the hero's meta says EXCEPT the
    /// synopsis, which keeps its own [`preview_synopsis`](Self::preview_synopsis) so it can stay
    /// visible through background autoplay while the rest of the meta clears.
    preview_prose: f32,
    preview_synopsis: f32,
    preview_chrome: f32,
    /// The hero scrim/wedge strength — chases `view.field` (1.0 idle, `PREVIEW_FIELD` once a
    /// picture is up) and eases to 0.0 once full-trailer mode owns the screen, where the page has
    /// no ink left up there to protect and the transport brings its own scrim at the bottom.
    preview_field: f32,
    /// The bottom-anchored base scrim's own alpha multiplier — 1.0 normal (leaves
    /// `detail_layout::base_scrim_a`'s own scroll-driven value untouched), eased to 0.0 in
    /// full-trailer mode for the same reason as the wedge above.
    /// A separate scalar from [`preview_field`](Self::preview_field): that one drives the corner
    /// wedge, this one the bottom gradient — distinct layers per `draw_backdrop`.
    preview_base_scrim: f32,
    /// 0 = full hero position/size, 1 = fully collapsed to the top-left compact spot while a
    /// trailer plays in the background. A geometric transform, so it is a critically-damped
    /// [`Spring`] rather than the linear [`ease`] the alpha scalars above use — `ui::idle` sees it
    /// for free through `Spring::step`'s own `note_spring` call.
    preview_logo: Spring,
    /// The `preview_cache_rk()` this hero already autoplayed a trailer to COMPLETION for, this
    /// visit. Single slot, not a history — bouncing between two items and back within one visit can
    /// re-arm each once more per return, which is accepted as reasonable rather than a gap (eng
    /// review, `docs/trailer-ux-plan.md` §8.2 issue 1B). Reset on `WillLeave`/`Unmount` alongside
    /// `preview_dwell`/`preview_promoted`, so re-entering the same item's page autoplays again.
    preview_played_for: Option<String>,
    /// The `preview_cache_rk()` captured at the MOMENT [`request_preview`](Self::request_preview)
    /// actually starts a Load — never re-resolved later. Marking `preview_played_for` from this
    /// captured value (rather than a fresh `preview_cache_rk()` read at EOS time) is what keeps an
    /// item swap underneath a live full-trailer session from attributing "played" to the wrong item.
    preview_started_for: Option<String>,
    /// Last tick's `view.picture`, so `preview_tick` can detect the true→false edge that means a
    /// trailer just stopped — the only way to tell "it finished" from "nothing is playing yet".
    preview_had_picture: bool,
    /// Full-trailer mode's transport (auto-hide timer, its fade, and the UP hint's fade) and the
    /// UP hint that leads to it — [`trailer`]. Presentation only, like the `preview_*` scalars
    /// above, so it is not hashed into `SHAPE`.
    trailer_ctl: trailer::Transport,
    /// Server reconciliation owed by this item, independent of cancellable focus restoration.
    /// Navigation memory cannot rewind it; only a new refresh or its terminal request changes it.
    refresh: DetailRefreshPhase,
    /// The detail-store generation (`MetadataView::detail_generation`) observed the instant
    /// BEFORE `refresh` was last promoted to `Requested` — i.e. the newest generation that
    /// already existed and so cannot be OUR request's own terminal. T2: `pump_restore` may only
    /// retire the obligation on a terminal whose current generation is strictly newer than this,
    /// never on a bare `Some(false)`, which carries no identity and can belong to a stale request
    /// for the same (sid, rk) that predates this promotion's own admission.
    refresh_gen: u32,
    restore_intent: Option<RestoreIntent>,
    /// This page has already asked the Metadata store to drop the slot it owned. §3.4's
    /// `pop_sequence` delivers `WillLeave(ForGood)` AND `Unmount` to the same body, and both land
    /// in the teardown arm below; the `self.detail(meta).is_some()` guard there used to disarm
    /// itself because the first `Clear` had already run against the process-wide slot by the time
    /// the second event arrived. With the store owned per `Bridge` the `Clear` crosses
    /// `AppFx::Store` and is still queued, so the guard reads a slot this page has already
    /// disclaimed and emits a SECOND non-idempotent `Clear` — a second `supersede_detail`
    /// generation against an item nobody is looking at. Not hashed: it is teardown bookkeeping for
    /// one event pair, never a property of the page's logical shape.
    /// (`screens/person.rs`'s `PersonCmd::Close` has the identical un-latched shape; reported
    /// separately rather than fixed here.)
    teardown_cleared: bool,
    /// **A poster press is waiting for this page's item to land** (issue #355): armed at mount by
    /// `AppMounter::poster_preplay`, spent once on the first landing that actually IS this page's
    /// item, and cleared whether or not a window could be opened. Never hashed: it is one-shot
    /// mount bookkeeping, not a decision the viewer made.
    preplay_on_land: bool,
    /// The action row until the item is in the store. Presentation, never hashed.
    opening: hero::Opening,
    /// A control pressed before the item it needs had landed: done on the landing, forgotten when
    /// the viewer moves on. Never hashed, like the arm above.
    press_on_land: Option<hero::HeroCtl>,

    // Render state.
    scroll: Spring,
    scroll_target: f32,
    episode_scroll: Spring,
    episode_scale: [Spring; EP_SCALE_MAX],
    related: CardRow,
    collection: CardRow,
    extras: CardRow,
    cast: CardRow,
    guest_stars: CardRow,
    season_rail: CardRow,
    /// Whether the season rail has already been centred on the episode being viewed. Presentation
    /// only (not hashed): the rail opens centred once, then the viewer's own scrolling wins.
    rail_seated: bool,
    ctl_pop: CtlPop<8>,
    /// The focused disc's verb caption - a spring on the word's alpha, not on any control's
    /// geometry: the discs are fixed (`ui::widgets::CircleButton`), and this is where the label
    /// went when the owner ended the unfurl.
    disc_verb_a: Spring,
    season_metrics: season::Metrics,
    /// The page's own keyed ground. Deliberately a bare [`AmbientWash`] and not the shared
    /// `PageGround`, which is the browsing screens' policy: that type draws itself whenever it is
    /// not flat and dithers unconditionally, and both are wrong here. This wash must not be laid
    /// over a live video plane at all ([`keyed_ground_over_plane`]), which is a per-frame answer
    /// `PageGround` does not offer and should not. (Its dither is not a question: every wash
    /// dithers, the photograph sliding over it included — `gfx::draw_ambient`.)
    ground: AmbientWash,
    /// The catalog row for this item, captured ONCE at [`new`](Self::new) — the same
    /// construction-time-only snapshot [`ground`](Self::ground)'s blur envelope takes. This is a
    /// fallback used only before/if `metadata::current()` has a `Detail` for this item (see
    /// [`selected`](Self::selected)'s callers); it is never re-read from the catalog afterward, so
    /// a hub republish while this page is open does not change what it reports.
    selected: Option<crate::catalog::CatalogMovie>,
    /// Skeleton spinner clock, in ms — cached each tick from [`spin_phase`](Self::spin_phase)'s
    /// `advance`. Render-only, never hashed.
    spin_ms: f32,
    /// The underlying clock for [`spin_ms`](Self::spin_ms) (`motion::Phase`, phase 12 D4).
    spin_phase: crate::ui::motion::Phase,
    /// Vertical section geometry for this frame. Synopsis height and the episode strip's
    /// `block_h` are O(text) and used to be re-asked from every `place` in `record_stops`.
    /// Cleared at the start of `tick` so a present reuses one walk; missed when
    /// [`LayoutStamp`] no longer matches the live item (in-place season landings rewrite
    /// `CURRENT` at a stable address). Never hashed.
    layout: Cell<Option<LayoutCache>>,
    /// The linked facts and the tags as [`Self::layout`] placed them: rebuilt with it, under the
    /// same stamp.
    links: RefCell<std::rc::Rc<table::Links>>,
    /// Set while ONE walk of this page ([`LayoutPin`]) holds the metadata borrow: the item cannot
    /// change under it, so [`ensure_layout`](Self::ensure_layout) serves the cache without
    /// re-deriving [`LayoutStamp`]. That derivation hashes every episode's text, and a walk asks
    /// for the layout once per registered stop — two per episode — so without the pin a show's
    /// walk cost O(episodes²) (issue 18: a one-season show held the TV at 27 fps, and the frame
    /// walks the page up to three times: backdrop discovery, blur sources, visible). Never hashed.
    layout_pinned: Cell<bool>,
    /// Cached answer to every metadata read `spot()` needs, refreshed only where a real
    /// [`crate::metadata::MetadataView`] is in hand (`tick`, `draw`, end of `sync_keys`). See
    /// Opus decision D7: `memory_at` runs with no store in reach at all, so this is the only way
    /// it can answer without constructing a throwaway empty owner. Derived, not logical state —
    /// deliberately absent from [`SHAPE`].
    spot_facts: SpotFacts,
    /// **The synopsis' accordion**, one-way: the owner's pass caps the hero at five lines and the
    /// `MORE` mark opens the whole blurb in place. Presentation only, deliberately absent from
    /// [`SHAPE`]: no recorded flow presses the mark, and a `SHAPE` bump would invalidate every
    /// detail fixture for a boolean that starts false on every mount.
    synopsis_open: bool,
    /// **The audio and subtitle track the play will start with**, chosen from the hero's two discs
    /// (`ELEM_AUDIO`/`ELEM_SUBTITLES`). `None` is "let the ladder pick", which is what every mount
    /// starts at; a `Some(sid)` is the file's own stream id and is handed to
    /// [`crate::route::StartTracks`] on the press. Not hashed, for [`Self::synopsis_open`]'s
    /// reason: nothing in the replay domain opens a picker, and the default is the ladder's.
    audio_sid: Option<i64>,
    sub_sid: Option<i64>,
}

/// Snapshot of every metadata-dependent read [`DetailScreen::spot`] needs, taken while a real
/// [`crate::metadata::MetadataView`] is in hand. See Opus decision D7.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct SpotFacts {
    detail: bool,
    hero: hero::HeroSet,
    season: Option<i64>,
}

impl SpotFacts {
    fn of(screen: &DetailScreen, meta: crate::metadata::MetadataView<'_>) -> SpotFacts {
        SpotFacts {
            detail: screen.detail(meta).is_some(),
            hero: screen.hero_set(meta),
            season: screen
                .detail(meta)
                .and_then(|d| d.seasons.get(d.cur_season))
                .map(|s| s.index),
        }
    }
}

#[derive(Clone, Copy)]
struct LayoutCache {
    stamp: LayoutStamp,
    chain: crate::ui::detail_layout::HeroChain,
    content_top: f32,
    top: [f32; section::SLOTS],
    block: [f32; section::SLOTS],
    seen: u8,
    end: f32,
}

// How many episodes [`LayoutStamp::of`] has hashed on this thread: the per-walk cost a test
// can read without a clock.
#[cfg(test)]
thread_local! {
    pub(super) static STAMPED_EPISODES: Cell<usize> = const { Cell::new(0) };
}

/// Cheap identity of the values [`LayoutCache`] was measured from. `current()` (via
/// `MetadataView`) hands out a `&'a` borrow of one field in the owner's `MetadataState`, so
/// pointer equality on `Detail` cannot see a replacement or an in-place `episodes =` from
/// [`crate::metadata::pump_season`].
///
/// `content_hash` carries the actual episode/summary/hero-episode TEXT rather than a summed
/// length: two different seasons with the same episode count and the same *aggregate*
/// title+summary+aired length (plausible with patterned titles like "Episode N", or fixed-width
/// aired dates dominating the sum) used to hash to the same `ep_chars`, serving the previous
/// season's cached geometry under the new one. A `DefaultHasher` over the real strings makes that
/// coincidence practically impossible instead of merely unlikely.
#[derive(Clone, Copy, PartialEq, Eq)]
struct LayoutStamp {
    episodes: usize,
    n_ep: u32,
    summary: usize,
    hero_ep: usize,
    content_hash: u64,
    n_cast: u32,
    n_col: u32,
    n_rel: u32,
    n_extras: u32,
    n_sea: u32,
    flags: u8,
}

impl LayoutStamp {
    fn of(d: &Detail, synopsis_open: bool) -> Self {
        use std::hash::{Hash, Hasher};
        let hero = hero::hero_episode(d);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for e in &d.episodes {
            e.title.hash(&mut hasher);
            e.summary.hash(&mut hasher);
            e.aired.hash(&mut hasher);
        }
        d.summary.hash(&mut hasher);
        // The linked facts and the motto are laid out with the chain, so what they say is part of
        // what the cached layout answers for.
        d.tagline.hash(&mut hasher);
        (&d.genres, &d.genre_ids, &d.studios, &d.studio_ids, &d.tags).hash(&mut hasher);
        for c in &d.crew {
            (&c.tag, &c.role, &c.tag_key, c.id).hash(&mut hasher);
        }
        if let Some(e) = hero {
            e.title.hash(&mut hasher);
            e.summary.hash(&mut hasher);
        }
        let content_hash = hasher.finish();
        #[cfg(test)]
        STAMPED_EPISODES.with(|n| n.set(n.get() + d.episodes.len()));
        let mut flags = 0u8;
        if d.is_show {
            flags |= 1;
        }
        if !d.ratings.is_empty() {
            flags |= 2;
        }
        // The accordion's open state changes the synopsis' measured height, so it is part of the
        // stamp: a cached layout measured at five lines must not be served after the press.
        if synopsis_open {
            flags |= 128;
        }
        Self {
            episodes: d.episodes.as_ptr() as usize,
            n_ep: d.episodes.len() as u32,
            summary: d.summary.as_ptr() as usize,
            hero_ep: hero.map(|e| std::ptr::from_ref(e) as usize).unwrap_or(0),
            content_hash,
            n_cast: d.credits_len() as u32,
            n_rel: d.related.len() as u32,
            n_col: collection::len(d) as u32,
            n_extras: d.extras.len() as u32,
            n_sea: d.seasons.len() as u32,
            flags,
        }
    }
}

/// One walk's hold on [`DetailScreen::layout`] (see [`DetailScreen::layout_pinned`]): the cache is
/// validated against the live item ONCE, on entry, and every read inside the walk is then served
/// without re-deriving the stamp. Pins nest — `record_stops` pins inside `draw`'s pin, and a test
/// may call it alone — and each restores what it found on drop, panics included.
struct LayoutPin<'a> {
    screen: &'a DetailScreen,
    was: bool,
}

impl Drop for LayoutPin<'_> {
    fn drop(&mut self) {
        self.screen.layout_pinned.set(self.was);
    }
}

/// Lines of blurb the DETAIL hero shows before its `MORE` mark: five, the owner's own number.
///
/// The shared [`crate::ui::HERO_SYN_MAXLINES`] stays at three because the Home billboard draws the
/// same role over a peeking shelf and has no accordion to open: past three lines it would walk its
/// pinned row into that shelf. The detail page has the room (its hero top moved up to pay for
/// exactly these two lines) and the mark that gives them back.
/// The detail synopsis is shown in FULL (the owner's 2026-11-10 pass: "sinopsis completa,
/// tenemos espacio"). The hero now has ~810px of copy height beside the 75% poster, which pays for
/// most real synopses; the cap stays only as a guard against a pathological one, and the MÁS mark
/// still exists for the rare item that exceeds it.
const DETAIL_SYN_MAXLINES: usize = 14;

/// The CLOSED synopsis view: one builder for the chain's measure, the paint and the mark's own
/// rect, so the three cannot disagree about where the block ends.
fn closed_synopsis<'a>(
    summary: &'a str,
    lead: &'a str,
    measure: &'a dyn crate::ui::machine::Measure,
) -> crate::ui::text_view::TextView<'a> {
    crate::ui::hero_synopsis(summary, lead)
        .with_measure(measure)
        .max_lines(DETAIL_SYN_MAXLINES)
}

impl DetailScreen {
    pub(crate) fn new(entry: EntryId, sid: ServerId, rk: String, hubs: crate::catalog::HubsView<'_>) -> Self {
        let selected = hubs.find(sid, &rk).cloned();
        let opening = hero::Opening::of_card(selected.as_ref(), hubs.next_episode(sid, &rk));
        let mut ground = AmbientWash::flat(theme::surface_app());
        if let Some(m) = selected.as_ref().filter(|m| m.has_blur && crate::route::blurred_backdrop()) {
            ground.jump(AmbientWash::keyed(m.blur, [AmbientWash::GROUND_W; 4]));
        }
        Self {
            entry,
            sid,
            rk,
            keys: Vec::new(),
            next_elem: FIRST_ITEM_ELEM,
            key_by_local: Default::default(),
            local_by_key: Default::default(),
            return_pending: false,
            pending_season: None,
            season_settle: 0.0,
            preview_dwell: 0.0,
            preview_promoted: false,
            preview_art: 1.0,
            preview_prose: 1.0,
            preview_synopsis: 1.0,
            preview_chrome: 1.0,
            preview_field: 1.0,
            preview_base_scrim: 1.0,
            preview_logo: Spring::at(0.0),
            preview_played_for: None,
            preview_started_for: None,
            preview_had_picture: false,
            trailer_ctl: trailer::Transport::IDLE,
            refresh: DetailRefreshPhase::None,
            refresh_gen: 0,
            restore_intent: None,
            teardown_cleared: false,
            preplay_on_land: false,
            opening,
            press_on_land: None,
            scroll: Spring::at(0.0),
            scroll_target: 0.0,
            episode_scroll: Spring::at(0.0),
            episode_scale: [Spring::at(1.0); EP_SCALE_MAX],
            related: CardRow::new(),
            collection: CardRow::new(),
            extras: CardRow::new(),
            cast: CardRow::new(),
            guest_stars: CardRow::new(),
            season_rail: CardRow::new(),
            rail_seated: false,
            ctl_pop: CtlPop::new(),
            disc_verb_a: Spring::at(0.0),
            season_metrics: season::Metrics::new(),
            ground,
            selected,
            spin_ms: 0.0,
            spin_phase: crate::ui::motion::Phase::default(),
            layout: Cell::new(None),
            links: RefCell::default(),
            layout_pinned: Cell::new(false),
            spot_facts: SpotFacts::default(),
            synopsis_open: false,
            audio_sid: None,
            sub_sid: None,
        }
    }

    /// Open the action row from wherever the pressed card lives, for an item Home does not hold
    /// ([`new`](Self::new) has already asked Home).
    pub(crate) fn open_row(&mut self, card: &crate::catalog::CatalogMovie, hubs: crate::catalog::HubsView<'_>) {
        self.opening = hero::Opening::of_card(Some(card), hubs.next_episode(self.sid, &self.rk));
    }

    /// The same for an episode reached from its show's page, whose rows are not cards.
    pub(crate) fn open_row_from_episode(&mut self, ep: &crate::metadata::Episode) {
        self.opening = hero::Opening::of_episode(ep);
    }

    pub(crate) fn needs_row(&self) -> bool {
        !self.opening.mark_known
    }

    pub(crate) fn restore_memory(&mut self, memory: &DetailMemory, meta: crate::metadata::MetadataView<'_>) {
        // A covered live body may have interned a landing after the request snapshot. Never
        // rewind its registry/counter: those integers still belong to the identities it minted.
        for saved in &memory.keys {
            if !self.keys.iter().any(|key| key.identity == saved.identity) {
                assert!(!self.keys.iter().any(|key| key.elem == saved.elem), "restored key collision");
                self.keys.push(saved.clone());
            }
        }
        self.next_elem = self.next_elem.max(memory.next_elem).max(FIRST_ITEM_ELEM).max(
            self.keys.iter().map(|key| key.elem).max().and_then(|n| n.checked_add(1)).unwrap_or(FIRST_ITEM_ELEM));
        let newer_restore = self.restore_intent.take()
            .filter(|_| self.refresh != DetailRefreshPhase::None);
        self.restore(&memory.spot, meta);
        if let Some(newer_restore) = newer_restore {
            // The entry memory is the request-time navigation snapshot. A ViewState completion
            // delivered while covered is newer and carries the episode whose write just settled.
            self.restore_intent = Some(newer_restore);
        }
        self.return_pending = true;
        self.sync_keys(meta);
    }

    fn engine_key(&self, local: u32) -> Option<u32> {
        // **Two windows are LOCAL: the element the page draws IS the element the engine
        // addresses.** Below the seasons that is the hero's controls and the synopsis mark; above
        // `extras` it is the free slot the genre chips and the guest-star tiles were carved out of
        // (`GENRE_ELEM_BASE` .. `FIRST_ITEM_ELEM`). Everything between belongs to CARDS, whose
        // identity has to survive a content refresh because the same item can come back at a new
        // index — so those are interned by `sync_keys` and looked up here.
        //
        // The genre chips were in neither window, which is why they had pointer stops, `place`
        // frames and no key at all: `seat` could not name one, and the D-pad could not land on one
        // (#445). The local window is what their `place` and their stops already spoke.
        if HeaderCtl::of_elem(local).is_some()
            || local < season::SEASON_ELEM_RANGE_START
            || local >= extras::EXTRAS_ELEM_RANGE_END && local < FIRST_ITEM_ELEM
        {
            Some(local)
        } else {
            self.key_by_local.get(&local).copied()
        }
    }

    fn key_of(&self, located: Located) -> Option<u32> {
        self.engine_key(located.local_key()?)
    }

    fn sync_keys(&mut self, meta: crate::metadata::MetadataView<'_>) {
        self.layout.set(None);
        let pending_key = self.pending_season.and_then(season::elem).and_then(|local| self.engine_key(local));
        let mut identities = Vec::new();
        if let Some(d) = self.detail(meta) {
            self.opening = hero::Opening::of_detail(d);
            for (i, season) in d.seasons.iter().enumerate() {
                if let Some(local) = season::elem(i) {
                    identities.push((local, DetailIdentity::Season { sid: d.sid, show: d.rk.clone(), rk: season.rk.clone() }));
                }
            }
            for (i, episode) in d.episodes.iter().enumerate() {
                for row in [episodes::Row::Still, episodes::Row::Text] {
                    if let Some(local) = episodes::elem(i, row) {
                        identities.push((local, DetailIdentity::Episode { sid: d.sid, rk: episode.rk.clone(), text: row == episodes::Row::Text }));
                    }
                }
            }
            for (i, extra) in d.extras.iter().enumerate().take(extras::EXTRAS_ELEM_RANGE_END.saturating_sub(extras::EXTRAS_ELEM_RANGE_START) as usize) {
                if let Some(local) = extras::elem(i) {
                    identities.push((local, DetailIdentity::Extra { sid: d.sid, rk: extra.rk.clone() }));
                }
            }
            for (i, related) in d.related.iter().enumerate() {
                if let Some(local) = related::elem(i) {
                    identities.push((local, DetailIdentity::Related { sid: related.sid, rk: related.rk.clone() }));
                }
            }
            // A member is never a Related tile too, so the two shelves share one identity.
            for (i, m) in collection::members(d).iter().enumerate() {
                if let Some(local) = collection::elem(i) {
                    identities.push((local, DetailIdentity::Related { sid: m.sid, rk: m.rk.clone() }));
                }
            }
            if collection::len(d) > 0 {
                identities.push((collection::HEADING_ELEM, DetailIdentity::Slot(collection::HEADING_ELEM)));
            }
            for i in 0..d.credits_len() {
                if let (Some(local), Some(cast)) = (cast::elem(i), d.credit(i)) {
                    let key = cast.person_key();
                    let name = if key.is_empty() && cast.tag_key.is_empty() { cast.tag.clone() } else { String::new() };
                    identities.push((local, DetailIdentity::Cast { sid: d.sid, key, guid: cast.tag_key.clone(), name, role: cast.role.clone() }));
                }
            }
            for (i, episode) in d.sibling_episodes.iter().enumerate() {
                if let Some(local) = season_rail::elem(i) {
                    identities.push((local, DetailIdentity::Episode { sid: d.sid, rk: episode.rk.clone(), text: false }));
                }
            }
        }
        let mut interned: std::collections::HashMap<DetailIdentity, u32> = self.keys.iter().map(|key| (key.identity.clone(), key.elem)).collect();
        self.key_by_local.clear();
        self.local_by_key.clear();
        for (local, identity) in identities {
            let identity = match &identity {
                DetailIdentity::Season { rk, .. } | DetailIdentity::Episode { rk, .. } | DetailIdentity::Related { rk, .. } | DetailIdentity::Extra { rk, .. }
                if rk.is_empty() => DetailIdentity::Slot(local),
                _ => identity,
            };
            let elem = *interned.entry(identity.clone()).or_insert_with(|| {
                let elem = self.next_elem;
                self.next_elem = elem.checked_add(1).expect("detail element-key space exhausted");
                assert!(self.next_elem < crate::ui::dispatch::STRIP_BASE, "detail keys must not overlap chrome");
                self.keys.push(DetailKey { identity, elem });
                elem
            });
            self.key_by_local.insert(local, elem);
            self.local_by_key.insert(elem, local);
        }
        if let Some(key) = pending_key {
            self.pending_season = self.local_by_key.get(&key).and_then(|local| season::locate(*local));
        }
        self.spot_facts = SpotFacts::of(self, meta);
        // The season rail opens centred on the episode being viewed (issue #499), once per visit.
        if !self.rail_seated {
            if let Some(d) = self.detail(meta) {
                if d.kind == "episode" && !d.sibling_episodes.is_empty() {
                    if let Some(cur) = season_rail::current_index(d) {
                        self.season_rail.restore_scroll(
                            season_rail::center_scroll(cur),
                            d.sibling_episodes.len(),
                            &RowStyle::EPISODE,
                        );
                        self.rail_seated = true;
                    }
                }
            }
        }
    }

    pub(crate) fn restore(&mut self, spot: &Spot, meta: crate::metadata::MetadataView<'_>) {
        self.restore_episode(spot, None, meta);
    }

    pub(crate) fn restore_episode(&mut self, spot: &Spot, episode: Option<&str>, meta: crate::metadata::MetadataView<'_>) {
        self.sync_keys(meta);
        self.return_pending = false;
        self.restore_intent = Some(RestoreIntent {
            spot: spot.clone(),
            episode: episode.map(str::to_owned),
            season_requested: false,
        });
        self.scroll_target = 0.0;
    }

    pub(crate) fn spot(&self, focus: Option<FocusKey<u32>>, facts: SpotFacts) -> Spot {
        let (section, col, ep_text) = focus
            .filter(|k| k.entry == self.entry)
            .and_then(|k| self.locate_with(k.elem, facts.detail))
            .map(|l| {
                let col = match l {
                    Located::Hero(control) => hero::index_of(facts.hero, control).unwrap_or(0) as i32,
                    // The heading shares its section with the cards; -1 is the slot no card has.
                    Located::CollectionHeading => -1,
                    _ => l.index() as i32,
                };
                (
                    l.section(),
                    col,
                    matches!(l, Located::Episode(_, episodes::Row::Text)),
                )
            })
            .unwrap_or((0, 0, false));
        Spot {
            section,
            col,
            ep_text,
            // Engine-owned remembered group cursors ride ReturnState separately. These fields stay
            // for legacy focusprobe/trail serialization only and are not a second authority.
            saved_col: [0; crate::metadata::SPOT_SECTION_SLOTS],
            season: facts.season,
        }
    }

    pub(crate) fn focused_episode(
        &self,
        focus: Option<FocusKey<u32>>,
        meta: crate::metadata::MetadataView<'_>,
    ) -> Option<(String, PosterMark)> {
        if meta.season_loading() {
            return None;
        }
        let (i, row) = self.focused_episode_index(focus, meta)?;
        if row != episodes::Row::Still {
            return None;
        }
        let ep = self.detail(meta)?.episodes.get(i)?;
        Some((ep.rk.clone(), episodes::watch_state(ep)))
    }

    pub(crate) fn focused_season(
        &self,
        focus: Option<FocusKey<u32>>,
        meta: crate::metadata::MetadataView<'_>,
    ) -> Option<(String, PosterMark)> {
        if meta.season_loading() {
            return None;
        }
        let i = self.focused_index(focus, season::SEASON_GROUP, meta)?;
        let s = self.detail(meta)?.seasons.get(i)?;
        (!s.rk.is_empty()).then(|| (s.rk.clone(), season::watch_state(s)))
    }

    /// The focused card of a shelf of other titles (Related or the collection), for the press-and-hold item menu.
    pub(crate) fn focused_related<'a>(
        &self,
        focus: Option<FocusKey<u32>>,
        meta: crate::metadata::MetadataView<'a>,
    ) -> Option<&'a crate::catalog::CatalogMovie> {
        let key = focus.filter(|k| k.entry == self.entry)?.elem;
        let d = self.detail(meta)?;
        match self.locate(key, meta)? {
            located @ Located::Related(_) => related::item(d, located.local_key()?),
            located @ Located::Collection(_) => collection::item(d, located.local_key()?),
            _ => None,
        }
    }

    pub(crate) fn focused_rect<H: ContentLike + crate::screens::registry::MetadataLike>(
        &self,
        focus: Option<FocusKey<u32>>,
        cx: &Cx<'_, H>,
        at: At,
    ) -> Option<Rect> {
        let key = focus.filter(|k| k.entry == self.entry)?;
        self.place(&key.elem, cx, at).map(|p| p.rect)
    }

    pub(crate) fn redraw_focused<H: ContentLike + crate::screens::registry::MetadataLike>(
        &self,
        f: &mut DrawFrame<'_, '_, H>,
        focus: Option<FocusKey<u32>>,
    ) {
        let meta = H::metadata(f.cx);
        let measure = f.cx.measure;
        let Some(d) = self.detail(meta) else { return };
        match focus.and_then(|k| self.locate(k.elem, meta)) {
            Some(Located::Season(i)) => season::draw(
                f.painter
                    .translate(0.0, self.section_top(1, d, measure) - self.scroll.pos),
                &self.season_metrics,
                d.cur_season,
                Some(i),
                measure,
            ),
            Some(Located::Episode(i, row)) => episodes::draw_focused(
                f.painter,
                d,
                i,
                row,
                self.section_top(2, d, measure) - self.scroll.pos,
                self.episode_scroll.pos,
                self.episode_scale.get(i).map(|s| s.pos).unwrap_or(1.0) * f.press.scale,
                f.measure,
                meta,
            ),
            Some(Located::Related(i)) => related::draw_focused(

                f.painter,
                d,
                &self.related,
                i,
                self.section_top(3, d, measure) - self.scroll.pos,
                f.press.scale,
                f.measure,
            ),
            Some(Located::Collection(i)) => related::draw_focused_in(
                f.painter,
                collection::members(d),
                &self.collection,
                i,
                self.section_top(8, d, measure) - self.scroll.pos,
                f.press.scale,
                f.measure,
            ),
            Some(Located::Extras(i)) => extras::draw_focused(
                f.painter,
                d,
                &self.extras,
                i,
                self.section_top(6, d, measure) - self.scroll.pos,
                f.press.scale,
                f.measure,
            ),
            Some(Located::GuestStars(i)) => guest_stars::draw_focused(
                f.painter,
                d,
                &self.guest_stars,
                i,
                self.section_top(5, d, measure) - self.scroll.pos,
                f.press.scale,
                f.measure,
            ),
            Some(Located::SeasonRail(i)) => season_rail::draw_focused(
                f.painter,
                d,
                &self.season_rail,
                i,
                self.section_top(7, d, measure) - self.scroll.pos,
                f.press.scale,
                f.measure,
            ),
            _ => {}
        }
    }

    fn detail<'a>(&self, meta: crate::metadata::MetadataView<'a>) -> Option<&'a Detail> {
        meta.current().filter(|d| {
            crate::registry::same_item((d.sid, d.rk.as_str()), (self.sid, self.rk.as_str()))
        })
    }

    fn selected(&self) -> Option<&crate::catalog::CatalogMovie> {
        self.selected.as_ref()
    }

    fn hero_chain(&self, measure: &dyn crate::ui::machine::Measure, meta: crate::metadata::MetadataView<'_>) -> crate::ui::detail_layout::HeroChain {
        if let Some(d) = self.detail(meta) {
            return self.ensure_layout(d, measure).chain;
        }
        self.compute_hero_chain(None, measure)
    }

    fn compute_hero_chain(
        &self,
        d: Option<&Detail>,
        measure: &dyn crate::ui::machine::Measure,
    ) -> crate::ui::detail_layout::HeroChain {
        let (lead, synopsis) = hero_blurb(d, self.selected());
        // The height is the view the page is DRAWING: the closed one, or the whole blurb once the
        // accordion is open. Only the truncation question is asked of the closed view, because
        // that is the view the mark belongs to.
        let view = self.synopsis_view(&synopsis, &lead, measure);
        let mut synopsis_h = view.measure_h(crate::ui::detail_layout::HERO_TEXT_W)
            + d.map_or(0.0, |d| motto_block_h(d, measure));
        // **The `MORE` mark owns a row of its own.** It hangs one `SM` under the block, and the
        // facts band starts one `MD` under whatever this chain is told the synopsis ends at: the
        // mark used to land INSIDE that gap and printed straight through the first line under
        // it (measured on the panel, 2026-11-09). Reserving its cap band here is what gives it
        // room without moving the mark itself.
        if !self.synopsis_open && view.truncates(crate::ui::detail_layout::HERO_TEXT_W) {
            synopsis_h += theme::space::SM + measure.cap_h(theme::size::CAPTION);
        }
        crate::ui::detail_layout::hero_chain(
            synopsis_h,
            // The audience score moved into the identity line beside the age rating, so the
            // separate marks row is reserved only for a provider score the Jellyfin flavor cannot
            // send today. Filtering it here is what keeps an empty band from opening the gap.
            d.is_some_and(|detail| {
                detail
                    .ratings
                    .iter()
                    .any(|r| r.art != crate::metadata::RatingArt::Community)
            }),
            d.map_or(0.0, |detail| table::facts_h(detail, measure)),
            d.map_or(0.0, |detail| {
                table::tags_h(detail, measure)
            }),
            measure,
        )
    }

    /// The hero's synopsis view, in ONE place for the chain's measure and the paint: five lines
    /// until the viewer opens the accordion, the whole blurb after (`max_lines(0)` is "no cap").
    fn synopsis_view<'a>(
        &self,
        summary: &'a str,
        lead: &'a str,
        measure: &'a dyn crate::ui::machine::Measure,
    ) -> crate::ui::text_view::TextView<'a> {
        let view = closed_synopsis(summary, lead, measure);
        if self.synopsis_open {
            view.max_lines(0)
        } else {
            view
        }
    }

    /// **Where the `MORE` mark sits**, or `None` when there is nothing to open. One expression for
    /// the drawn mark, its pointer stop and its focus group, so the three cannot disagree about
    /// whether the affordance exists. It hangs [`theme::space::SM`] under the synopsis block, in the
    /// copy column's leading edge, and takes the `CAPTION` line's own height.
    fn synopsis_more_rect(
        &self,
        measure: &dyn crate::ui::machine::Measure,
        meta: crate::metadata::MetadataView<'_>,
    ) -> Option<Rect> {
        let d = self.detail(meta)?;
        let (lead, summary) = hero_blurb(Some(d), self.selected());
        if summary.is_empty() {
            return None;
        }
        let view = closed_synopsis(&summary, &lead, measure);
        if self.synopsis_open || !view.truncates(crate::ui::detail_layout::HERO_TEXT_W) {
            return None;
        }
        let h = view.measure_h(crate::ui::detail_layout::HERO_TEXT_W);
        let chain = self.hero_chain(measure, meta);
        let cy = chain.syn_y + motto_block_h(d, measure) + h + theme::space::SM;
        let w = measure.width(crate::ui::text_view::more_mark(), theme::size::CAPTION, true);
        Some(Rect::new(
            crate::ui::detail_layout::HERO_TEXT_X,
            cy,
            w.max(1.0),
            measure.cap_h(theme::size::CAPTION),
        ))
    }

    /// Pin [`layout`](Self::layout) for one walk ([`LayoutPin`]). Validates first, so a pinned
    /// read can never serve geometry measured from an item the walk is not drawing.
    fn pin_layout(&self, meta: crate::metadata::MetadataView<'_>, measure: &dyn crate::ui::machine::Measure) -> LayoutPin<'_> {
        let was = self.layout_pinned.get();
        if !was {
            if let Some(d) = self.detail(meta) {
                self.ensure_layout(d, measure);
            }
        }
        self.layout_pinned.set(true);
        LayoutPin { screen: self, was }
    }

    fn ensure_layout(&self, d: &Detail, measure: &dyn crate::ui::machine::Measure) -> LayoutCache {
        if self.layout_pinned.get() {
            if let Some(c) = self.layout.get() {
                return c;
            }
        }
        let stamp = LayoutStamp::of(d, self.synopsis_open);
        if let Some(c) = self.layout.get() {
            if c.stamp == stamp {
                return c;
            }
        }
        let c = self.build_layout(d, measure, stamp);
        *self.links.borrow_mut() = std::rc::Rc::new(table::Links::of(d, c.chain.facts_y, c.chain.table_y, measure));
        self.layout.set(Some(c));
        c
    }

    /// The SETTLED height of a section — every shelf's label band COLLAPSED, which is the flow as
    /// it stands when focus is anywhere else. The live expansion is deliberately not in here:
    /// it is a spring, and folding it into [`LayoutStamp`] would rebuild the whole flow — episode
    /// text measurement included — on every frame of every focus move. [`DetailScreen::band_open`]
    /// is what the cached number is lifted by at read time.
    fn section_block_h(
        section: i32,
        d: &Detail,
        measure: &dyn crate::ui::machine::Measure,
    ) -> f32 {
        match section {
            1 => season::block_h(d, measure),
            2 => episodes::block_h(d, measure),
            3 => related::block_h(0.0),
            4 => cast::block_h(),
            5 => guest_stars::block_h(),
            6 => extras::block_h(0.0),
            7 => season_rail::block_h(0.0),
            8 => related::block_h(0.0),
            _ => 0.0,
        }
    }

    /// How much room a shelf section is holding open RIGHT NOW above its settled, collapsed block —
    /// the shared `card_row` collapse driven by that shelf's own live spring, so Detail gives its
    /// inter-section room back exactly as Home, the Library, Search and the person page do. Before
    /// this, each section reserved a fixed band whether or not it drew a label, which is what the
    /// owner saw as the gap between Extras and Related refusing to close.
    fn band_open(&self, section: i32) -> f32 {
        // Cast is deliberately absent: it prints a name under every headshot, so its band is
        // occupied whether or not it holds focus (`cast::block_h`).
        let row = match section {
            3 => &self.related,
            6 => &self.extras,
            8 => &self.collection,
            _ => return 0.0,
        };
        card_row::BAND_OPEN * row.band_expand().clamp(0.0, 1.0)
    }

    /// Sum of [`DetailScreen::band_open`] over every section that flows ABOVE `section` — the whole
    /// document when it is `None`. This is the one place the live flow differs from the cached one.
    fn band_lift(&self, d: &Detail, section: Option<i32>) -> f32 {
        let (sections, n) = self.sections(Some(d));
        let mut lift = 0.0;
        for &sec in &sections[1..n] {
            if Some(sec) == section {
                break;
            }
            lift += self.band_open(sec);
        }
        lift
    }

    /// A shelf carries its own label band, so what follows it is the SHARED shelf pitch's air —
    /// `consts::UNDER_LABEL_AIR`, exactly what Home and the Library put between two rows — and not
    /// this page's `SECTION_GAP` on top of it. Stacking the two is what made every gap below the
    /// hero read as a hole: 18px of collapsed band plus 64 of region gap, 42px looser than the same
    /// two objects anywhere else in the app.
    fn section_gap(section: i32) -> f32 {
        match section {
            3 | 4 | 5 | 6 | 7 => crate::ui::consts::UNDER_LABEL_AIR,
            _ => SECTION_GAP,
        }
    }

    fn build_layout(
        &self,
        d: &Detail,
        measure: &dyn crate::ui::machine::Measure,
        stamp: LayoutStamp,
    ) -> LayoutCache {
        let chain = self.compute_hero_chain(Some(d), measure);
        // The section flow starts UNDER the hero's own foot, not merely under the action row. With
        // the 75% poster the row is a single line near the top of the column, so anchoring the
        // flow to `btn_y` put the cast shelf INSIDE the hero (the owner's 2026-11-10 report: "el
        // cast se monta encima de la carátula y de la landing"), and on a phone-shaped column it
        // could even land above it. The hero owns everything down to the poster's foot, so that is
        // where the page hands over.
        // **The hero's own foot**, not merely the poster's or the action row's: the reference's
        // column puts the buttons above the prose, so the last hero row can be the synopsis or the
        // cast line. `HeroChain::foot` is that answer, in one place.
        let hero_foot = chain.foot();
        // And never above the fold: the page opens on the hero alone, with no slice of the first
        // shelf cut off along the bottom edge.
        let content_top = (hero_foot + theme::space::XL).max(crate::ui::consts::SCR_H);
        let (sections, n) = self.sections(Some(d));
        let live = &sections[..n];
        let mut top = [0.0f32; section::SLOTS];
        let mut block = [0.0f32; section::SLOTS];
        let mut seen = 0u8;
        let mut y = content_top;
        let mut pos = 1;
        while pos < n {
            let sec = live[pos];
            // **Issue #449: the season column and the episode list are ONE side-by-side block.** A
            // show with both draws them on a shared `top`; the flow advances by the TALLER of the
            // two, then takes the ordinary gap after the pair. Both keep their own slots, so the
            // spot memory and every `Spot` walk stay indexed by the discriminant.
            if sec == section::SectionId::Season.raw()
                && live.get(pos + 1) == Some(&section::SectionId::Episode.raw())
            {
                let h1 = Self::section_block_h(section::SectionId::Season.raw(), d, measure);
                let h2 = Self::section_block_h(section::SectionId::Episode.raw(), d, measure);
                top[section::SectionId::Season.raw() as usize] = y;
                top[section::SectionId::Episode.raw() as usize] = y;
                seen |= 1 << section::SectionId::Season.raw() as usize;
                seen |= 1 << section::SectionId::Episode.raw() as usize;
                block[section::SectionId::Season.raw() as usize] = h1;
                block[section::SectionId::Episode.raw() as usize] = h2;
                y += h1.max(h2) + Self::section_gap(section::SectionId::Episode.raw());
                pos += 2;
                continue;
            }
            let si = sec as usize;
            if si < section::SLOTS {
                top[si] = y;
                seen |= 1 << si;
            }
            let h = Self::section_block_h(sec, d, measure);
            if si < section::SLOTS {
                block[si] = h;
            }
            y += h + Self::section_gap(sec);
            pos += 1;
        }
        LayoutCache {
            stamp,
            chain,
            content_top,
            top,
            block,
            seen,
            end: y,
        }
    }

    fn content_top(&self, measure: &dyn crate::ui::machine::Measure, meta: crate::metadata::MetadataView<'_>) -> f32 {
        if let Some(d) = self.detail(meta) {
            self.ensure_layout(d, measure).content_top
        } else {
            // No item yet: nothing to anchor the flow to but the hero's own scaffolding.
            self.compute_hero_chain(None, measure).foot() + theme::space::XL
        }
    }

    fn sections(&self, d: Option<&Detail>) -> ([i32; section::SLOTS], usize) {
        let mut out = [0; section::SLOTS];
        let mut n = 1;
        if let Some(d) = d {
            if d.is_show && !d.seasons.is_empty() {
                out[n] = section::SectionId::Season.raw();
                n += 1;
            }
            if d.is_show && !d.episodes.is_empty() {
                out[n] = section::SectionId::Episode.raw();
                n += 1;
            }
            if d.kind == "episode" && !d.sibling_episodes.is_empty() {
                out[n] = section::SectionId::SeasonRail.raw();
                n += 1;
            }
            if d.credits_len() > 0 {
                out[n] = section::SectionId::Cast.raw();
                n += 1;
            }
            if !d.guest_stars.is_empty() {
                out[n] = section::SectionId::GuestStars.raw();
                n += 1;
            }
            if !d.extras.is_empty() {
                out[n] = section::SectionId::Extras.raw();
                n += 1;
            }
            if collection::len(d) > 0 {
                out[n] = section::SectionId::Collection.raw();
                n += 1;
            }
            if !d.related.is_empty() {
                out[n] = section::SectionId::Related.raw();
                n += 1;
            }
        }
        (out, n)
    }

    /// Where a section sits THIS FRAME — the settled flow plus whatever the shelves above it are
    /// still holding open.
    fn section_top(&self, section: i32, d: &Detail, measure: &dyn crate::ui::machine::Measure) -> f32 {
        self.section_top_settled(section, d, measure) + self.band_lift(d, Some(section))
    }

    /// Where a section comes to REST, with every band collapsed behind it. A scroll target must be
    /// measured against this and never against the live column: the band and the scroll are two
    /// springs at one rate, so a target taken from the live flow moves every frame while the column
    /// chases it and the row arrives and then drifts (`card_row::settled_top` is the same rule).
    fn section_top_settled(
        &self,
        section: i32,
        d: &Detail,
        measure: &dyn crate::ui::machine::Measure,
    ) -> f32 {
        let c = self.ensure_layout(d, measure);
        let si = section as usize;
        if (1..section::SLOTS).contains(&si) && c.seen & (1 << si) != 0 {
            return c.top[si];
        }
        c.end
    }

    /// [`DetailScreen::section_top`] or [`DetailScreen::section_top_settled`], whichever matches the
    /// scroll basis the caller is measuring against — mixing the two is how a rect ends up a band
    /// out of place on exactly the frames a shelf is opening.
    fn section_top_at(
        &self,
        section: i32,
        d: &Detail,
        measure: &dyn crate::ui::machine::Measure,
        at: At,
    ) -> f32 {
        match at {
            At::Drawn => self.section_top(section, d, measure),
            At::SpringTarget => self.section_top_settled(section, d, measure),
        }
    }

    fn block_h(&self, section: i32, d: &Detail, measure: &dyn crate::ui::machine::Measure) -> f32 {
        let c = self.ensure_layout(d, measure);
        let si = section as usize;
        if (1..section::SLOTS).contains(&si) && c.seen & (1 << si) != 0 {
            return c.block[si] + self.band_open(section);
        }
        Self::section_block_h(section, d, measure) + self.band_open(section)
    }

    /// The page's linked facts and tags, placed. The ONE place their geometry is asked for, so
    /// `groups`, `seat`, `neighbour`, `place` and the stops cannot disagree about a chip.
    fn links(
        &self,
        meta: crate::metadata::MetadataView<'_>,
        measure: &dyn crate::ui::machine::Measure,
    ) -> std::rc::Rc<table::Links> {
        match self.detail(meta) {
            Some(d) => {
                self.ensure_layout(d, measure);
                self.links.borrow().clone()
            }
            None => Default::default(),
        }
    }

    /// The focus group of the page's FIRST section below the table, if it has one. `UP` from its
    /// head is the step that reaches the linked facts (`neighbour`), so this is the one piece of the
    /// page's own order the walk needs.
    fn first_section_group(&self, meta: crate::metadata::MetadataView<'_>) -> Option<GroupId> {
        let (sections, n) = self.sections(self.detail(meta));
        let first = sections.get(1..n)?.first().copied()?;
        match first {
            x if x == section::SectionId::Season.raw() => Some(season::SEASON_GROUP),
            x if x == section::SectionId::Episode.raw() => Some(episodes::EPISODES_GROUP),
            x if x == section::SectionId::Related.raw() => Some(related::RELATED_GROUP),
            x if x == section::SectionId::Collection.raw() => Some(collection::HEADING_GROUP),
            x if x == section::SectionId::Cast.raw() => Some(cast::CAST_GROUP),
            x if x == section::SectionId::GuestStars.raw() => Some(guest_stars::GUEST_STARS_GROUP),
            x if x == section::SectionId::Extras.raw() => Some(extras::EXTRAS_GROUP),
            x if x == section::SectionId::SeasonRail.raw() => Some(season_rail::SEASON_RAIL_GROUP),
            _ => None,
        }
    }

    fn locate(&self, elem: u32, meta: crate::metadata::MetadataView<'_>) -> Option<Located> {
        self.locate_with(elem, self.detail(meta).is_some())
    }

    fn locate_with(&self, elem: u32, detail: bool) -> Option<Located> {
        if let Some(ctl) = HeaderCtl::of_elem(elem) {
            return Some(Located::Header(ctl));
        }
        let local = if elem >= FIRST_ITEM_ELEM {
            // The projections describe only our currently published item.
            if !detail {
                return None;
            }
            *self.local_by_key.get(&elem)?
        } else if elem < season::SEASON_ELEM_RANGE_START || elem >= extras::EXTRAS_ELEM_RANGE_START {
            elem
        } else {
            return None;
        };
        Self::locate_local(local)
    }

    fn locate_local(elem: u32) -> Option<Located> {
        if let Some(c) = hero::HeroCtl::of_elem(elem) {
            return Some(Located::Hero(c));
        }
        if elem == hero::ELEM_SYNOPSIS_MORE {
            return Some(Located::Synopsis);
        }
        if table::is_link(elem) {
            return Some(Located::Link(elem));
        }
        if let Some(i) = season::locate(elem) {
            return Some(Located::Season(i));
        }
        if let Some((i, row)) = episodes::locate(elem) {
            return Some(Located::Episode(i, row));
        }
        if let Some(i) = related::locate(elem) {
            return Some(Located::Related(i));
        }
        if elem == collection::HEADING_ELEM {
            return Some(Located::CollectionHeading);
        }
        if let Some(i) = collection::locate(elem) {
            return Some(Located::Collection(i));
        }
        if let Some(i) = extras::locate(elem) {
            return Some(Located::Extras(i));
        }
        if let Some(i) = guest_stars::locate(elem) {
            return Some(Located::GuestStars(i));
        }
        if let Some(i) = season_rail::locate(elem) {
            return Some(Located::SeasonRail(i));
        }
        cast::locate(elem).map(Located::Cast)
    }

    fn focused_index(&self, focus: Option<FocusKey<u32>>, group: GroupId, meta: crate::metadata::MetadataView<'_>) -> Option<usize> {
        let key = focus.filter(|k| k.entry == self.entry)?;
        let located = self.locate(key.elem, meta)?;
        (located.group() == group).then(|| located.index())
    }

    fn focused_episode_index(
        &self,
        focus: Option<FocusKey<u32>>,
        meta: crate::metadata::MetadataView<'_>,
    ) -> Option<(usize, episodes::Row)> {
        match focus
            .filter(|k| k.entry == self.entry)
            .and_then(|k| self.locate(k.elem, meta))?
        {
            Located::Episode(i, row) => Some((i, row)),
            _ => None,
        }
    }

    fn restore_focus(&self, meta: crate::metadata::MetadataView<'_>) -> Option<u32> {
        if self.return_pending { return None; }
        let intent = self.restore_intent.as_ref()?;
        let d = self.detail(meta)?;
        if season::restore_step(
            Some(d),
            intent.spot.season,
            intent.season_requested,
            meta.season_loading(),
        ) != season::RestoreStep::Ready
        {
            return None;
        }
        let clamp = |col: i32, len: usize| (col.max(0) as usize).min(len.saturating_sub(1));
        let local = match intent.spot.section {
            0 => {
                let set = self.hero_set(meta);
                let (_, n) = hero::hero_ctls(set);
                hero::ctl_at(set, clamp(intent.spot.col, n)).map(hero::HeroCtl::elem)
            }
            1 if !d.seasons.is_empty() => season::elem(d.cur_season.min(d.seasons.len() - 1)),
            2 if !d.episodes.is_empty() => {
                let index = match &intent.episode {
                    Some(rk) => d
                        .episodes
                        .iter()
                        .position(|episode| &episode.rk == rk)
                        .unwrap_or(0),
                    None => clamp(intent.spot.col, d.episodes.len()),
                };
                episodes::elem(
                    index,
                    if intent.spot.ep_text {
                        episodes::Row::Text
                    } else {
                        episodes::Row::Still
                    },
                )
            }
            3 if !d.related.is_empty() => related::elem(clamp(intent.spot.col, d.related.len())),
            8 if collection::len(d) > 0 && intent.spot.col < 0 => Some(collection::HEADING_ELEM),
            8 if collection::len(d) > 0 => collection::elem(clamp(intent.spot.col, collection::len(d))),
            6 if !d.extras.is_empty() => extras::elem(clamp(intent.spot.col, extras::len(d))),
            4 if d.credits_len() > 0 => cast::elem(clamp(intent.spot.col, d.credits_len())),
            _ => Some(hero::ELEM_PLAY),
        }?;
        self.engine_key(local)
    }
}

impl<H: ContentLike + crate::screens::registry::MetadataLike> Focusable<H> for DetailScreen {
    fn groups(&self, cx: &Cx<'_, H>, out: &mut Vec<GroupSpec>) {
        let meta = H::metadata(cx);
        let measure = cx.measure;
        let set = self.hero_set(meta);
        let widths = hero::hero_widths(cx.measure, &self.play_label(meta));
        let (_, hero_n) = hero::visible_ctls(set, self.full_trailer());
        let hero_y = self.hero_chain(measure, meta).btn_y;
        let hero_last = hero::hero_btn_rect_at(set, hero_n.saturating_sub(1), hero_y, widths);
        // The `MORE` mark lives ABOVE the action row, so the hero row's UP edge is geometric:
        // that is the only way the arrows reach the accordion from the row they start on.
        if let Some(rect) = self.synopsis_more_rect(measure, meta) {
            out.push(GroupSpec {
                id: SYNOPSIS_GROUP,
                kind: GroupKind::Free,
                seat: Seat::First,
                reachable: AxisMask::BOTH,
                edge: [EdgeRule::Geometric; 4],
                extent: Rect::new(
                    rect.x,
                    rect.y - self.scroll_target,
                    rect.w,
                    rect.h,
                ),
                len: 1,
                elem: ElemKind::Control,
            });
        }
        out.push(GroupSpec {
            id: hero::HERO_GROUP,
            kind: GroupKind::Row { wrap: false },
            seat: Seat::First,
            reachable: AxisMask::BOTH,
            edge: [
                EdgeRule::Geometric,
                EdgeRule::Geometric,
                EdgeRule::Stop,
                EdgeRule::Stop,
            ],
            // **The row's extent starts where the row STARTS**, the copy column's own left edge:
            // the group's rectangle is what a vertical move resolves against, so a band reaching
            // back over the poster would describe controls that are not there. WHERE the row starts
            // is also what decides which card a DOWN from it lands on (`seat` scores by column), so
            // moving the row moved that answer with it — the fixture records the new one.
            extent: Rect::new(
                crate::ui::detail_layout::HERO_TEXT_X,
                hero_y - self.scroll_target,
                hero_last.x + hero_last.w - crate::ui::detail_layout::HERO_TEXT_X,
                hero::CD,
            ),
            len: hero_n,
            elem: ElemKind::Control,
        });

        let Some(d) = self.detail(meta) else { return };
        // **The linked facts walk.** A link the cursor cannot land on is a link only a pointer can
        // use, so each band is a group with its chips' field as the extent.
        //
        // **HORIZONTAL, so the geometric search never LANDS here going up or down**: both ways in
        // are answered by `neighbour`, which knows which chip each of them means. Leaving is an
        // edge rule like any other row's.
        let links = self.links(meta, measure);
        for id in [table::FACTS_GROUP, table::TAGS_GROUP] {
            let Some((field, len)) = links.extent(id) else { continue };
            out.push(GroupSpec {
                id,
                kind: GroupKind::Free,
                seat: Seat::Nearest,
                reachable: AxisMask::HORIZONTAL,
                edge: [EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Stop, EdgeRule::Stop],
                extent: Rect::new(field.x, field.y - self.scroll_target, field.w, field.h),
                len,
                elem: ElemKind::Control,
            });
        }
        let (sections, n) = self.sections(Some(d));
        for &section in &sections[1..n] {
            let top = self.section_top_settled(section, d, measure) - self.scroll_target;
            match section {
                1 => out.push(GroupSpec {
                    id: season::SEASON_GROUP,
                    // **Issue #449: a vertical COLUMN of cards.** Up/Down walk the seasons; the
                    // sides stop: RIGHT reaches the episode list through the `Link` in `links`.
                    kind: GroupKind::Column,
                    seat: Seat::Nearest,
                    reachable: AxisMask::BOTH,
                    edge: [EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Stop, EdgeRule::Stop],
                    // The extent IS the drawn column: `MARGIN_X`, `COL_W` wide, the column's full
                    // block height, so the pointer hit column and the drawn cards cannot disagree.
                    extent: Rect::new(
                        crate::ui::consts::MARGIN_X,
                        top,
                        season::COL_W,
                        self.block_h(1, d, measure),
                    ),
                    len: d.seasons.len().min(64),
                    elem: ElemKind::Card,
                }),
                2 => out.push(GroupSpec {
                    id: episodes::EPISODES_GROUP,
                    kind: GroupKind::Grid {
                        cols: 2,
                        holes: &[],
                    },
                    seat: Seat::Nearest,
                    reachable: AxisMask::BOTH,
                    // **Issue #449:** LEFT reaches the season column beside it, through a `Link`.
                    edge: [EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Stop, EdgeRule::Stop],
                    // The extent IS the drawn list: from `LIST_X` to the safe right edge.
                    extent: Rect::new(
                        episodes::LIST_X,
                        top,
                        crate::ui::consts::SCR_W - episodes::LIST_X - crate::ui::consts::MARGIN_X,
                        self.block_h(2, d, measure),
                    ),
                    len: d.episodes.len().min(episodes::MAX_ITEMS) * 2,
                    elem: ElemKind::Card,
                }),
                6 => out.push(GroupSpec {
                    id: extras::EXTRAS_GROUP,
                    kind: GroupKind::Row { wrap: false },
                    seat: Seat::Remembered,
                    reachable: AxisMask::BOTH,
                    edge: [EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Stop, EdgeRule::Stop],
                    extent: Rect::new(
                        crate::ui::consts::MARGIN_X,
                        top,
                        crate::ui::consts::SCR_W - 2.0 * crate::ui::consts::MARGIN_X,
                        self.block_h(6, d, measure),
                    ),
                    len: extras::len(d),
                    elem: ElemKind::Card,
                }),
                3 => out.push(GroupSpec {
                    id: related::RELATED_GROUP,
                    kind: GroupKind::Row { wrap: false },
                    seat: Seat::Remembered,
                    reachable: AxisMask::BOTH,
                    edge: [EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Stop, EdgeRule::Stop],
                    extent: Rect::new(
                        crate::ui::consts::MARGIN_X,
                        top,
                        crate::ui::consts::SCR_W - 2.0 * crate::ui::consts::MARGIN_X,
                        self.block_h(3, d, measure),
                    ),
                    len: d.related.len().min(512),
                    elem: ElemKind::Card,
                }),
                8 => {
                    if let Some(c) = d.collection.as_ref() {
                        let face = collection::heading_rect(c, top, 0.0, false, measure);
                        out.push(crate::ui::linked_heading::group_spec(collection::HEADING_GROUP, face));
                    }
                    // A shelf whose heading has no key yet has no heading to come down from.
                    let seat = self.key_of(Located::CollectionHeading).map_or(Seat::Remembered, |heading| {
                        crate::ui::linked_heading::shelf_seat(
                            &cx.focus, heading, collection::COLLECTION_GROUP, Seat::Remembered)
                    });
                    out.push(GroupSpec {
                        id: collection::COLLECTION_GROUP,
                        kind: GroupKind::Row { wrap: false },
                        seat,
                        reachable: AxisMask::BOTH,
                        edge: [EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Stop, EdgeRule::Stop],
                        extent: Rect::new(
                            crate::ui::consts::MARGIN_X,
                            top + related::LABEL_H,
                            crate::ui::consts::SCR_W - 2.0 * crate::ui::consts::MARGIN_X,
                            self.block_h(8, d, measure) - related::LABEL_H,
                        ),
                        len: collection::len(d),
                        elem: ElemKind::Card,
                    });
                }
                4 => out.push(GroupSpec {
                    id: cast::CAST_GROUP,
                    kind: GroupKind::Row { wrap: false },
                    seat: Seat::Remembered,
                    reachable: AxisMask::BOTH,
                    edge: [EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Stop, EdgeRule::Stop],
                    extent: Rect::new(
                        crate::ui::consts::MARGIN_X,
                        top,
                        crate::ui::consts::SCR_W - 2.0 * crate::ui::consts::MARGIN_X,
                        self.block_h(4, d, measure),
                    ),
                    len: d.credits_len().min(512),
                    elem: ElemKind::Card,
                }),
                5 => out.push(GroupSpec {
                    id: guest_stars::GUEST_STARS_GROUP,
                    kind: GroupKind::Row { wrap: false },
                    seat: Seat::Remembered,
                    reachable: AxisMask::BOTH,
                    edge: [EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Stop, EdgeRule::Stop],
                    extent: Rect::new(
                        crate::ui::consts::MARGIN_X,
                        top,
                        crate::ui::consts::SCR_W - 2.0 * crate::ui::consts::MARGIN_X,
                        self.block_h(5, d, measure),
                    ),
                    len: d.guest_stars.len().min(240),
                    elem: ElemKind::Card,
                }),
                7 => out.push(GroupSpec {
                    id: season_rail::SEASON_RAIL_GROUP,
                    kind: GroupKind::Row { wrap: false },
                    seat: Seat::Nearest,
                    reachable: AxisMask::BOTH,
                    edge: [EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Stop, EdgeRule::Stop],
                    extent: Rect::new(
                        crate::ui::consts::MARGIN_X,
                        top,
                        crate::ui::consts::SCR_W - 2.0 * crate::ui::consts::MARGIN_X,
                        self.block_h(7, d, measure),
                    ),
                    len: d.sibling_episodes.len().min(64),
                    elem: ElemKind::Card,
                }),
                _ => {}
            }
        }
        // The header discs are the page's own top group: appended LAST so the page still seats on
        // its first content group (the hero), reached by UP through the Link in `links` and left
        // by DOWN.
        if !self.full_trailer() {
            out.push(GroupSpec {
                id: HEADER_GROUP,
                kind: GroupKind::Row { wrap: false },
                seat: Seat::First,
                reachable: AxisMask::BOTH,
                edge: [EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Stop, EdgeRule::Stop],
                extent: Rect::new(
                    crate::ui::detail_layout::HOME_DISC.x,
                    crate::ui::detail_layout::HOME_DISC.y,
                    crate::ui::detail_layout::SETTINGS_DISC.x
                        + crate::ui::detail_layout::SETTINGS_DISC.w
                        - crate::ui::detail_layout::HOME_DISC.x,
                    crate::ui::detail_layout::HOME_DISC.h,
                ),
                len: HeaderCtl::ALL.len(),
                elem: ElemKind::Control,
            });
        }
    }

    fn group_of(&self, key: &u32, cx: &Cx<'_, H>) -> Option<GroupId> {
        let meta = H::metadata(cx);
        let located = self.locate(*key, meta)?;
        self.valid(located, meta, cx.measure).then(|| located.group())
    }

    fn neighbour(&self, key: FocusKey<u32>, dir: Dir, cx: &Cx<'_, H>) -> Step<u32> {
        let meta = H::metadata(cx);
        let Some(located) = self.locate(key.elem, meta).filter(|l| self.valid(*l, meta, cx.measure)) else {
            return Step::Edge;
        };
        // **The ways onto the linked facts.** UP from any card of the first shelf lands on the line
        // right above it. DOWN from the action row scrolls the page to that shelf and does not stop
        // at the links, unless there is no shelf to go to. Answered here rather than as a `Link`
        // because this is the only place with a `Cx` to ask the item.
        let links = self.links(meta, cx.measure);
        let first_shelf = self.first_section_group(meta);
        // The season column and the episode list are vertical and side by side: UP inside either is
        // its own, and the first row of BOTH stands right under the facts.
        let under_the_facts = match located {
            Located::Season(i) => i == 0,
            Located::Episode(i, _) => i == 0,
            _ => Some(located.group()) == first_shelf,
        };
        let onto = if dir == Dir::Up && under_the_facts {
            links.last_line_head()
        } else if dir == Dir::Down
            && matches!(located, Located::Hero(_))
            && first_shelf.is_none()
        {
            links.first()
        } else {
            None
        };
        if let Some(elem) = onto {
            return Step::Move(FocusKey { entry: key.entry, elem });
        }
        let moved = match located {
            // Along its line, or to the nearest chip of the next one; off either end the group's
            // geometric edges answer, back to the action row or on to the first shelf.
            Located::Link(elem) => links.step(elem, dir),
            Located::Hero(ctl) => {
                let set = self.hero_set(meta);
                let Some(i) = hero::index_of(set, ctl) else {
                    return Step::Edge;
                };
                let (controls, n) = hero::hero_ctls(set);
                match dir {
                    Dir::Left if i > 0 => Some(controls[i - 1].elem()),
                    Dir::Right if i + 1 < n => Some(controls[i + 1].elem()),
                    _ => None,
                }
            }
            Located::Season(i) => {
                // A COLUMN walks up/down (issue #449); left/right fall through to the
                // `Link` that joins it to the episode list.
                let n = self.detail(meta).map(|d| d.seasons.len()).unwrap_or(0);
                match dir {
                    Dir::Up if i > 0 => season::elem(i - 1),
                    Dir::Down if i + 1 < n => season::elem(i + 1),
                    _ => None,
                }
            }
            Located::Episode(i, row) => match dir {
                Dir::Right if row == episodes::Row::Still => episodes::elem(i, episodes::Row::Text),
                Dir::Left if row == episodes::Row::Text => episodes::elem(i, episodes::Row::Still),
                Dir::Down if self.detail(meta).is_some_and(|d| i + 1 < d.episodes.len()) => {
                    episodes::elem(i + 1, row)
                }
                Dir::Up if i > 0 => episodes::elem(i - 1, row),
                _ => None,
            },
            Located::Related(i) => {
                row_move(i, self.detail(meta).map(|d| d.related.len()).unwrap_or(0), dir)
                    .and_then(related::elem)
            }
            Located::Collection(i) => {
                row_move(i, self.detail(meta).map(collection::len).unwrap_or(0), dir)
                    .and_then(collection::elem)
            }
            // A lone stop: UP leaves by the group's own edge, DOWN by the shelf link.
            Located::CollectionHeading => None,
            Located::Extras(i) => {
                row_move(i, self.detail(meta).map(extras::len).unwrap_or(0), dir)
                    .and_then(extras::elem)
            }
            Located::Cast(i) => {
                row_move(i, self.detail(meta).map(|d| d.credits_len()).unwrap_or(0), dir)
                    .and_then(cast::elem)
            }
            Located::GuestStars(i) => {
                row_move(i, self.detail(meta).map(|d| d.guest_stars.len()).unwrap_or(0), dir)
                    .and_then(guest_stars::elem)
            }
            Located::SeasonRail(i) => {
                row_move(i, self.detail(meta).map(|d| d.sibling_episodes.len()).unwrap_or(0), dir)
                    .and_then(season_rail::elem)
            }
            Located::Header(ctl) => {
                row_move(ctl.index(), HeaderCtl::ALL.len(), dir).map(|i| HeaderCtl::ALL[i].elem())
            }
            // One element: every side is the group's own geometric edge rule, so a key from the
            // mark answers `Edge` and the engine resolves the nearest stop in that direction.
            Located::Synopsis => None,
        };
        moved
            .and_then(|local| self.engine_key(local))
            .map(|elem| {
                Step::Move(FocusKey {
                    entry: key.entry,
                    elem,
                })
            })
            .unwrap_or(Step::Edge)
    }

    fn place(&self, key: &u32, cx: &Cx<'_, H>, at: At) -> Option<Placed> {
        let meta = H::metadata(cx);
        let measure = cx.measure;
        let located = self.locate(*key, meta).filter(|l| self.valid(*l, meta, cx.measure))?;
        let d = self.detail(meta);
        let vertical = if at == At::Drawn {
            self.scroll.pos
        } else {
            self.scroll_target
        };
        let (rect, rest_rect, index) = match located {
            // The header discs are pinned: no scroll term.
            Located::Header(ctl) => {
                let r = ctl.rect();
                (r, r, Some(ctl.index() as u32))
            }
            Located::Hero(ctl) => {
                let set = self.hero_set(meta);
                let i = hero::index_of(set, ctl)?;
                let widths = hero::hero_widths(cx.measure, &self.play_label(meta));
                let base =
                    hero::hero_btn_rect_at(set, i, self.hero_chain(measure, meta).btn_y - vertical, widths);
                (
                    base.scaled(self.ctl_pop.scale(i)),
                    base.scaled(crate::ui::widgets::CTRL_FOCUS_SCALE),
                    Some(i as u32),
                )
            }
            Located::Synopsis => {
                let base = self.synopsis_more_rect(measure, meta)?;
                let base = Rect::new(base.x, base.y - vertical, base.w, base.h);
                (base, base, Some(0))
            }
            Located::Link(elem) => {
                let r = self.links(meta, measure).chip(elem)?.rect;
                let base = Rect::new(r.x, r.y - vertical, r.w, r.h);
                (base, base, Some(0))
            }
            Located::Season(i) => {
                let base = self.season_metrics.rect(
                    i,
                    self.section_top_at(1, d?, measure, at) - vertical,
                )?;
                // The column card does not scale on focus: its focus is a rim drawn in
                // `season::draw`, so the drawn and rest rects are the same card frame.
                (base, base, Some(i as u32))
            }
            Located::Episode(i, row) => {
                let d = d?;
                let top = self.section_top_at(2, d, measure, at) - vertical;
                let base = match row {
                    episodes::Row::Still => episodes::still_rect(i, top, self.episode_scroll.pos),
                    episodes::Row::Text => {
                        episodes::meta_rect(d.episodes.get(i)?, i, top, self.episode_scroll.pos, measure)
                    }
                };
                let drawn = if row == episodes::Row::Still {
                    base.scaled(self.episode_scale.get(i).map(|s| s.pos).unwrap_or(1.0))
                } else {
                    base
                };
                let rest = if row == episodes::Row::Still {
                    base.scaled(crate::ui::widgets::CARD_FOCUS_SCALE)
                } else {
                    base
                };
                (drawn, rest, Some(i as u32))
            }
            Located::Related(i) => {
                let top = self.section_top_at(3, d?, measure, at) - vertical;
                (
                    related::rect(&self.related, i, top, at == At::Drawn),
                    related::rect(&self.related, i, top, false),
                    Some(i as u32),
                )
            }
            Located::Collection(i) => {
                let top = self.section_top_at(8, d?, measure, at) - vertical;
                (
                    related::rect(&self.collection, i, top, at == At::Drawn),
                    related::rect(&self.collection, i, top, false),
                    Some(i as u32),
                )
            }
            Located::CollectionHeading => {
                let d = d?;
                let c = d.collection.as_ref()?;
                let top = self.section_top_at(8, d, measure, at) - vertical;
                let lift = if at == At::Drawn { self.collection.lift() } else { 0.0 };
                let focused = cx.focus.current.is_some_and(|k| {
                    k.entry == self.entry && Some(k.elem) == self.key_of(Located::CollectionHeading)
                });
                (
                    collection::heading_rect(c, top, lift, focused, measure),
                    collection::heading_rect(c, top, 0.0, true, measure),
                    Some(0),
                )
            }
            Located::Extras(i) => {
                let top = self.section_top_at(6, d?, measure, at) - vertical;
                (
                    extras::rect(&self.extras, i, top, at == At::Drawn),
                    extras::rect(&self.extras, i, top, false),
                    Some(i as u32),
                )
            }
            Located::Cast(i) => {
                let top = self.section_top_at(4, d?, measure, at) - vertical;
                (
                    cast::rect(&self.cast, i, top, at == At::Drawn),
                    cast::rect(&self.cast, i, top, false),
                    Some(i as u32),
                )
            }
            Located::GuestStars(i) => {
                let top = self.section_top_at(5, d?, measure, at) - vertical;
                (
                    guest_stars::rect(&self.guest_stars, i, top, at == At::Drawn),
                    guest_stars::rect(&self.guest_stars, i, top, false),
                    Some(i as u32),
                )
            }
            Located::SeasonRail(i) => {
                let top = self.section_top_at(7, d?, measure, at) - vertical;
                (
                    season_rail::rect(&self.season_rail, i, top, at == At::Drawn),
                    season_rail::rect(&self.season_rail, i, top, false),
                    Some(i as u32),
                )
            }
        };
        Some(Placed {
            rect,
            rest_rect,
            clip: Rect::FULL,
            index,
        })
    }

    fn reconcile(&self, want: FocusKey<u32>, cx: &Cx<'_, H>) -> FocusKey<u32> {
        let meta = H::metadata(cx);
        // Full-trailer mode narrows the hero row to its Play anchor, and this must be the
        // FIRST check in the function: the return_pending/restore_intent short-circuit below and
        // restore_focus() can each hand back a hero elem without knowing about full-trailer mode,
        // so gating only the dedicated hero branch further down let a restored or
        // return-pending focus land on a control the row no longer offers.
        if self.full_trailer() {
            if let Some(Located::Hero(ctl)) = self.locate(want.elem, meta) {
                if !hero::focusable(ctl, true) {
                    return FocusKey {
                        entry: want.entry,
                        elem: hero::HeroCtl::Play.elem(),
                    };
                }
            }
        }
        let known = self.keys.iter().any(|key| key.elem == want.elem);
        // `self.refresh != None` is the page's OWN outstanding server obligation, and it belongs
        // beside the store's answer rather than behind it. The store's `Some(true)` only reports a
        // request that has already been ADMITTED; a reconciliation this page started on the
        // `Enter(Restored)` that Back just delivered has not been, because the command crosses
        // `AppFx::Store` and the engine's `after_step` runs before the drain reaches that effect
        // (`ui/dispatch.rs`: `execute_deliver` calls `after_step` immediately after `screen.step`,
        // and `absorb` queues `Fx::App` at the BACK). Reading the store alone there answers "no
        // request" for a page that is holding one, and the restored episode key — still in
        // `self.keys`, still `known` — loses to the hero fallback for exactly one frame, after
        // which `want.elem` is 0 and unrecoverable. This is not the phase standing in for the
        // store (trap T2): T2 forbids treating an unadmitted `Requested` as a COMPLETED or
        // in-flight request, which `pump_restore` above still asks the store about. Here the only
        // question is whether this page is still waiting for something, and an obligation it has
        // not discharged is precisely that.
        if known && (self.return_pending || self.restore_intent.is_some())
            && (self.refresh != DetailRefreshPhase::None
                || meta.detail_request_status(self.sid, &self.rk) == Some(true)
                // The same gap for the plain refetch `Enter(Restored)` queues when another title
                // took the store while this page was covered: nothing on record yet (#658).
                || self.detail(meta).is_none() && meta.detail_request_status(self.sid, &self.rk).is_none()
                || self.detail(meta).is_some() && (meta.season_loading() || self.return_waiting(meta))) {
            return want;
        }
        if self.detail(meta).is_some() {
            if let Some(DetailIdentity::Slot(local)) = self.keys.iter().find(|key| key.elem == want.elem).map(|key| &key.identity) {
                if let Some(elem) = self.engine_key(*local) {
                    return FocusKey { entry: want.entry, elem };
                }
            }
        }
        if let Some(elem) = self.restore_focus(meta) {
            return FocusKey {
                entry: want.entry,
                elem,
            };
        }
        // Full-trailer mode narrows the row to its Play anchor (`hero::visible_ctls`) — a
        // control that was focused the instant UP promoted must not be reconciled back onto
        // itself here just because the ITEM's facts still offer it. `hero::focusable` is the same
        // predicate `visible_ctls` and `valid` gate on, so this cannot silently drift from either.
        if let Some(Located::Hero(ctl)) = self.locate(want.elem, meta) {
            if hero::focusable(ctl, self.full_trailer()) {
                let set = self.hero_set(meta);
                if hero::index_of(set, ctl).is_some() {
                    return want;
                }
                if ctl.is_watch() {
                    let (controls, _) = hero::hero_ctls(set);
                    return FocusKey {
                        entry: want.entry,
                        elem: controls[hero::watch_index(set).unwrap()].elem(),
                    };
                }
            }
        }
        if self
            .locate(want.elem, meta)
            .is_some_and(|located| self.valid(located, meta, cx.measure))
        {
            return want;
        }
        FocusKey {
            entry: want.entry,
            elem: hero::HeroCtl::Play.elem(),
        }
    }

    fn seat(&self, group: GroupId, from: Placed, cx: &Cx<'_, H>) -> FocusKey<u32> {
        let measure = cx.measure;
        let meta = H::metadata(cx);
        let d = self.detail(meta);
        let from_i = from.index.unwrap_or(0) as usize;
        let elem = if group == HEADER_GROUP {
            HeaderCtl::Home.elem()
        } else if group == hero::HERO_GROUP {
            hero::HeroCtl::Play.elem()
        } else if group == season::SEASON_GROUP {
            // Land on the SELECTED season, not whichever tab happens to be geometrically nearest
            // `from`: `Placed` carries no source group, so this fires from every entry into the
            // strip (episodes below, hero above) alike, which is what a season tab strip means by
            // "current".
            let n = d.map(|d| d.seasons.len()).unwrap_or(0).min(64);
            let i = d.map(|d| d.cur_season.min(n.saturating_sub(1)));
            i.and_then(season::elem).unwrap_or(season::SEASON_ELEM_RANGE_START)
        } else if group == episodes::EPISODES_GROUP {
            let n = d
                .map(|d| d.episodes.len())
                .unwrap_or(0)
                .min(episodes::MAX_ITEMS);
            let i = card_row::column_near_x(
                from.rect.cy(),
                d.map(|d| {
                    self.section_top_settled(2, d, measure) - self.scroll_target + episodes::HEAD_H
                })
                .unwrap_or(0.0),
                episodes::ROW_H + episodes::GAP,
                episodes::ROW_H,
                self.episode_scroll.pos,
                n,
                from_i,
            );
            let row = if from.rect.cx() > episodes::TEXT_X {
                episodes::Row::Text
            } else {
                episodes::Row::Still
            };
            episodes::elem(i, row).unwrap_or(episodes::EPISODES_ELEM_RANGE_START)
        } else if group == extras::EXTRAS_GROUP {
            let n = d.map(extras::len).unwrap_or(0);
            extras::elem(card_row::column_near_x(
                from.rect.cx(),
                crate::ui::consts::MARGIN_X,
                RowStyle::EPISODE.w + RowStyle::EPISODE.gap,
                RowStyle::EPISODE.w,
                self.extras.scroll_x(),
                n,
                from_i,
            ))
            .unwrap_or(extras::EXTRAS_ELEM_RANGE_START)
        } else if group == related::RELATED_GROUP {
            let n = d.map(|d| d.related.len()).unwrap_or(0).min(512);
            related::elem(card_row::column_near_x(
                from.rect.cx(),
                crate::ui::consts::MARGIN_X,
                related::STYLE.w + related::STYLE.gap,
                related::STYLE.w,
                self.related.scroll_x(),
                n,
                from_i,
            ))
            .unwrap_or(related::RELATED_ELEM_RANGE_START)
        } else if group == collection::HEADING_GROUP {
            collection::HEADING_ELEM
        } else if group == collection::COLLECTION_GROUP {
            collection::elem(card_row::column_near_x(
                from.rect.cx(),
                crate::ui::consts::MARGIN_X,
                RowStyle::EPISODE.w + RowStyle::EPISODE.gap,
                RowStyle::EPISODE.w,
                self.collection.scroll_x(),
                d.map(collection::len).unwrap_or(0),
                from_i,
            ))
            .unwrap_or(collection::HEADING_ELEM)
        } else if group == cast::CAST_GROUP {
            let n = d.map(|d| d.credits_len()).unwrap_or(0).min(512);
            cast::elem(card_row::column_near_x(
                from.rect.cx(),
                crate::ui::consts::MARGIN_X,
                RowStyle::CAST.w + RowStyle::CAST.gap,
                RowStyle::CAST.w,
                self.cast.scroll_x(),
                n,
                from_i,
            ))
            .unwrap_or(cast::CAST_ELEM_RANGE_START)
        } else if group == guest_stars::GUEST_STARS_GROUP {
            let n = d.map(|d| d.guest_stars.len()).unwrap_or(0).min(240);
            guest_stars::elem(card_row::column_near_x(
                from.rect.cx(),
                crate::ui::consts::MARGIN_X,
                RowStyle::CAST.w + RowStyle::CAST.gap,
                RowStyle::CAST.w,
                self.guest_stars.scroll_x(),
                n,
                from_i,
            ))
            .unwrap_or(guest_stars::GUEST_STARS_ELEM_RANGE_START)
        } else if group == season_rail::SEASON_RAIL_GROUP {
            // Seat on the episode being viewed, not the geometrically nearest tile: the rail opens
            // centred on it (issue #499), so entering it must land on the current episode.
            let n = d.map(|d| d.sibling_episodes.len()).unwrap_or(0).min(64);
            let cur = d
                .and_then(season_rail::current_index)
                .unwrap_or(0)
                .min(n.saturating_sub(1));
            season_rail::elem(cur).unwrap_or(season_rail::SEASON_RAIL_ELEM_RANGE_START)
        } else if group == table::FACTS_GROUP || group == table::TAGS_GROUP {
            // The band's head, and not the column projection: entering a line of links should land
            // on its first one. (Without an arm at all, the group fell through to Play.)
            let links = self.links(meta, cx.measure);
            let head = links.stops().find(|e| table::group_of(*e) == group);
            head.unwrap_or(hero::ELEM_PLAY)
        } else if group == SYNOPSIS_GROUP {
            // One element, so there is nothing to pick: the landing IS the mark. Without this
            // arm the group fell through to Play and UP from the action row was a no-op.
            hero::ELEM_SYNOPSIS_MORE
        } else {
            hero::ELEM_PLAY
        };
        FocusKey {
            entry: self.entry,
            elem: Self::locate_local(elem)
                .and_then(|located| self.key_of(located))
                .unwrap_or(hero::ELEM_PLAY),
        }
    }
}

impl DetailScreen {
    fn valid(&self, located: Located, meta: crate::metadata::MetadataView<'_>, measure: &dyn crate::ui::machine::Measure) -> bool {
        let d = self.detail(meta);
        match located {
            // A control other than Play is never valid while full-trailer mode has narrowed the
            // row to its anchor — `hero::focusable` is the same predicate `reconcile` and
            // `hero::visible_ctls` gate on.
            Located::Hero(c) => {
                hero::focusable(c, self.full_trailer()) && hero::index_of(self.hero_set(meta), c).is_some()
            }
            Located::Synopsis => self.synopsis_more_rect(measure, meta).is_some(),
            Located::Link(elem) => self.links(meta, measure).chip(elem).is_some(),
            Located::Season(i) => d.is_some_and(|d| i < d.seasons.len().min(64)),
            Located::Episode(i, _) => {
                d.is_some_and(|d| i < d.episodes.len().min(episodes::MAX_ITEMS))
            }
            Located::Related(i) => d.is_some_and(|d| i < d.related.len().min(512)),
            Located::Collection(i) => d.is_some_and(|d| i < collection::len(d)),
            Located::CollectionHeading => d.is_some_and(|d| collection::len(d) > 0),
            Located::Extras(i) => d.is_some_and(|d| i < extras::len(d)),
            Located::Cast(i) => d.is_some_and(|d| i < d.credits_len().min(512)),
            Located::GuestStars(i) => d.is_some_and(|d| i < d.guest_stars.len().min(240)),
            Located::SeasonRail(i) => d.is_some_and(|d| i < d.sibling_episodes.len().min(64)),
            // The header row is the ordinary page's chrome: full-trailer mode takes the whole
            // page off screen, so none of its discs is a stop there.
            Located::Header(_) => !self.full_trailer(),
        }
    }
}

fn row_move(index: usize, len: usize, dir: Dir) -> Option<usize> {
    match dir {
        Dir::Left if index > 0 => Some(index - 1),
        Dir::Right if index + 1 < len => Some(index + 1),
        _ => None,
    }
}

impl<H: ContentLike + crate::screens::registry::MetadataLike> Machine<H> for DetailScreen {
    type Ev = ScreenEvent<H>;

    fn step(&mut self, ev: &Self::Ev, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        let meta = H::metadata(cx);
        match ev {
            ScreenEvent::Mount => {
                self.sync_keys(meta);
                Handled::Yes
            }
            ScreenEvent::RestoreMemory(PageMemory::Detail(memory)) => {
                self.restore_memory(memory, meta);
                Handled::Yes
            }
            ScreenEvent::Tick(t) => {
                self.tick(*t, cx, fx);
                Handled::Yes
            }
            ScreenEvent::Enter(kind) => {
                let refresh = self.refresh;
                let request_status = meta.detail_request_status(self.sid, &self.rk);
                // Deferred is newer than every request that could already occupy this address:
                // it was armed only after the ViewState write completed. Always supersede that
                // pre-write generation when the page becomes visible. Requested normally reuses
                // its live reconciliation, but another Detail may have superseded that shared
                // request while this page was covered; that is the None case. Some(false) is a
                // completed reconciliation to consume, not a request to repeat.
                // A fresh open (a new push, not a restore-on-uncover) always refetches so Back
                // then reopening the same item picks up whatever changed while it was away —
                // watched state, progress — instead of showing the stale store entry the item's
                // identity still matches. The only thing that suppresses it is a fetch for this
                // item already in flight. Restored enters (and every other case) keep reusing the
                // cached detail instead of duplicating a request.
                let fresh_open = matches!(kind, Enter::Fresh { .. });
                let request = refresh == DetailRefreshPhase::Deferred
                    || refresh == DetailRefreshPhase::Requested && request_status.is_none()
                    || refresh == DetailRefreshPhase::None
                        && request_status != Some(true)
                        && (fresh_open || self.detail(meta).is_none());
                if request && refresh == DetailRefreshPhase::None {
                    fx.push(Fx::App(AppFx::Store(
                        StoreId::Metadata,
                        StoreCmd::Metadata(MetadataCmd::RequestDetail {
                            sid: self.sid,
                            rk: self.rk.clone(),
                        }),
                    )));
                }
                if request && refresh != DetailRefreshPhase::None {
                    self.start_reconciliation(fx, meta);
                }
                self.reveal_focus(cx.focus.current, cx.measure, meta);
                fx.invalidate(Provenance::Input);
                Handled::Yes
            }
            ScreenEvent::StoreChanged(ord, _) => {
                self.layout.set(None);
                if *ord == StoreId::Metadata.ord() {
                    self.sync_keys(meta);
                    self.season_metrics.invalidate();
                    if let Some(detail) = self.detail(meta) {
                        self.season_metrics.update(detail, cx.measure);
                    }
                }
                self.pump_restore(meta, fx);
                self.land_preplay(fx, cx, meta);
                self.land_press(fx, cx, meta);
                self.reveal_focus(cx.focus.current, cx.measure, meta);
                fx.invalidate(Provenance::Landing(fx.from()));
                Handled::Yes
            }
            ScreenEvent::FocusMoved { to, by, .. } => {
                if matches!(by, By::Dir | By::Pointer) {
                    self.return_pending = false;
                    self.restore_intent = None;
                    self.press_on_land = None;
                }
                self.reveal_focus(Some(*to), cx.measure, meta);
                if let Some(located) = self.locate(to.elem, meta) {
                    if let Located::Season(i) = located {
                        if matches!(by, By::Dir | By::Pointer) {
                            self.pending_season = Some(i);
                            self.season_settle = 0.0;
                        }
                    }
                }
                fx.invalidate(Provenance::Input);
                Handled::Yes
            }
            ScreenEvent::PressCommit(_) => {
                if let Some(elem) = cx
                    .focus
                    .current
                    .filter(|k| k.entry == self.entry)
                    .map(|k| k.elem)
                {
                    self.activate(elem, cx, fx);
                }
                Handled::Yes
            }
            ScreenEvent::Activate(elem) if *elem == crate::screens::registry::HEADER_CRUMB => {
                if self.collapse_full_trailer(fx) {
                    return Handled::Yes;
                }
                if self.collapse_background_preview(fx) {
                    return Handled::Yes;
                }
                self.content(fx, ContentReq::Back);
                Handled::Yes
            }
            // The shared bar's destinations and profile chip, drawn over Detail. A pill becomes
            // `LoopReq::ChromeTab`, the chip `LoopReq::ChromeAccount` — the page itself has no
            // `AppArg` to flip, so the request rides the loop exactly as the top pages' do.
            ScreenEvent::Activate(elem) if HeaderCtl::of_elem(*elem).is_some() => {
                use crate::screens::registry::{HomeTab, LoopReq};
                let req = match HeaderCtl::of_elem(*elem).unwrap_or(HeaderCtl::Home) {
                    HeaderCtl::Home => LoopReq::GoHome,
                    HeaderCtl::Search => LoopReq::ChromeTab(HomeTab::Search),
                    HeaderCtl::Settings => LoopReq::AccountSettings,
                };
                fx.push(Fx::App(AppFx::Loop(req)));
                Handled::Yes
            }
            ScreenEvent::Activate(elem) if *elem >= crate::ui::dispatch::STRIP_BASE => {
                if let Some(req) = crate::screens::registry::chrome_element_request(*elem) {
                    fx.push(Fx::App(AppFx::Loop(req)));
                }
                Handled::Yes
            }
            ScreenEvent::Activate(elem) => {
                self.activate(*elem, cx, fx);
                Handled::Yes
            }
            ScreenEvent::PressHold(_) => {
                let supported = cx
                    .focus
                    .current
                    .filter(|k| k.entry == self.entry)
                    .and_then(|k| self.locate(k.elem, meta))
                    .is_some_and(|located| {
                        matches!(
                            located,
                            Located::Season(_)
                                | Located::Episode(_, episodes::Row::Still)
                                | Located::Related(_)
                                | Located::Collection(_)
                        )
                    });
                if supported {
                    self.content(fx, ContentReq::ItemMenu);
                    fx.invalidate(Provenance::Input);
                    Handled::Yes
                } else {
                    Handled::No
                }
            }
            ScreenEvent::Input(input) => {
                // **Full-trailer mode answers the keys itself, before every arm below.** The page
                // is not on screen in that state — its chrome is at zero and the trailer's own
                // transport is what the viewer is looking at — so an OK that fell through to the
                // engine's press machine would start the FEATURE from a control nobody can see.
                // Every edge of a key the mode owns (`trailer::trailer_key` decides which) now
                // reaches `trailer_act`, which itself decides which edges each variant answers:
                // `Scrub` needs all three (`Down`/`Repeat` for the gesture, `Up` to commit), while
                // every other variant still only acts on `Down` — the Up edge of a swallowed OK
                // must not toggle the pause a second time, and a held direction must not arm a
                // press.
                if self.full_trailer() {
                    if let InputKind::Key { key, sym, wcode, edge, .. } = input.kind {
                        if let Some(act) = trailer::trailer_key(key, sym, wcode) {
                            self.trailer_act(act, edge, input.at.ms, fx);
                            return Handled::Yes;
                        }
                    }
                }
                if matches!(input.kind, InputKind::Key { key: Key::Up | Key::Down | Key::Left | Key::Right, edge: Edge::Down, .. }) {
                    self.restore_intent = None;
                    self.return_pending = false;
                }
                if matches!(
                    input.kind,
                    InputKind::Key {
                        key: Key::Ok,
                        edge: Edge::Down,
                        ..
                    }
                ) {
                    if let Some(elem) = cx
                        .focus
                        .current
                        .filter(|key| key.entry == self.entry)
                        .and_then(|key| {
                            matches!(
                                self.locate(key.elem, meta),
                                Some(Located::Episode(_, episodes::Row::Text))
                            )
                            .then_some(key.elem)
                        })
                    {
                        // The text block is a link, not a holdable still. Spend OK on its DOWN edge
                        // before the engine can arm the episode group's Card press.
                        self.activate(elem, cx, fx);
                        return Handled::Yes;
                    }
                }
                if matches!(
                    input.kind,
                    InputKind::Key {
                        key: Key::Back,
                        edge: Edge::Down,
                        ..
                    }
                ) {
                    if self.collapse_full_trailer(fx) {
                        return Handled::Yes;
                    }
                    if self.collapse_background_preview(fx) {
                        return Handled::Yes;
                    }
                    self.content(fx, ContentReq::Back);
                    return Handled::Yes;
                }
                // DOWN is BACK's twin for leaving full-trailer mode (design decision: either key
                // returns to background autoplay). Consumed only while full-trailer mode was
                // actually active, so ordinary DOWN-into-episodes/seasons navigation is untouched
                // otherwise — this arm must run before the generic focus-engine DOWN resolution,
                // exactly like the BACK arm above.
                if matches!(
                    input.kind,
                    InputKind::Key {
                        key: Key::Down,
                        edge: Edge::Down,
                        ..
                    }
                ) && self.collapse_full_trailer(fx)
                {
                    return Handled::Yes;
                }
                if matches!(
                    input.kind,
                    InputKind::Key {
                        key: Key::Up,
                        edge: Edge::Down,
                        ..
                    }
                ) && crate::player::preview::view().picture
                    && cx.focus.current.filter(|k| k.entry == self.entry).and_then(|k| self.locate(k.elem, meta)).is_some_and(|located| matches!(located, Located::Hero(_)))
                {
                    // UP fades ALL of this page's chrome to zero — the action row included —
                    // and raises the trailer's own transport in its place (`trailer`). The page
                    // stays mounted and the route never moves. The transport starts REVEALED: the
                    // key that entered the mode is the key that asked to see it.
                    self.preview_promoted = true;
                    self.trailer_ctl.reveal();
                    fx.invalidate(Provenance::Input);
                    return Handled::Yes;
                }
                Handled::No
            }
            ScreenEvent::App(AppMsg::DetailRestore { spot, episode, refresh }) => {
                self.restore_episode(spot, episode.as_deref(), meta);
                // A focus-only restore (including navigation memory) cannot discharge a newer
                // write's server obligation. `Requested` on this message means the sender ALREADY
                // admitted the request: `app::content::refresh_content` runs `RequestDetail`
                // through `Bridge::metadata_run` in the same synchronous step that emits this
                // effect, so recording the phase here is a pure observation, not a start. Issuing
                // the command again from this arm would run the non-idempotent request twice — a
                // second `begin_detail_request` generation — and reopen the very T2 window the
                // caller closed. A covered page keeps Deferred until Enter gives it ownership of
                // the shared Metadata slot.
                match refresh {
                    DetailRefreshPhase::None => {}
                    DetailRefreshPhase::Deferred => self.refresh = DetailRefreshPhase::Deferred,
                    DetailRefreshPhase::Requested => {
                        // T2: the sender already admitted this request synchronously (see the
                        // comment above), so `meta.detail_generation()` here IS our own request's
                        // generation. The threshold must be the generation that existed before
                        // that admission, or our own real terminal (landing at this same,
                        // unchanged generation number) would never look "newer" than itself.
                        self.refresh_gen = meta.detail_generation().saturating_sub(1);
                        self.refresh = DetailRefreshPhase::Requested;
                    }
                }
                fx.invalidate(Provenance::Landing(fx.from()));
                Handled::Yes
            }
            // The *Also available* surface committed a row. It names the destination; this page
            // performs the navigation, exactly as it did while the panel reported an `Action`.
            ScreenEvent::App(AppMsg::DetailTracks { audio_sid, sub_sid }) => {
                // The hero's two discs committed a language. The page keeps it until Play, which
                // hands it to `StartTracks`; nothing else in the app moves.
                if let Some(sid) = *audio_sid {
                    self.audio_sid = Some(sid);
                }
                if let Some(sid) = *sub_sid {
                    self.sub_sid = Some(sid);
                }
                fx.invalidate(Provenance::Input);
                Handled::Yes
            }
            // **The pre-playback window committed its one control** (issue #355): start the film
            // exactly as this page's own Play disc does, so the window cannot promise a start the
            // page would not give.
            ScreenEvent::App(AppMsg::PrePlayGo { audio_sid, sub_sid }) => {
                // The window's two answers become this page's, which is what `play_hero` hands to
                // `StartTracks` — so the first `PlaybackInfo` carries them and nothing has to be
                // re-selected on top of a running picture.
                self.audio_sid = Some(*audio_sid);
                self.sub_sid = Some(*sub_sid);
                self.play_hero(false, fx, meta);
                Handled::Yes
            }
            ScreenEvent::App(AppMsg::AltSourceOpen(arg)) => {
                self.content(fx, ContentReq::Present(arg.clone()));
                Handled::Yes
            }
            // **The versions picker committed a row**: start that MediaSource as this page's Play
            // would, from the same resume point. The pre-playback track ids are dropped: they name
            // streams of the version the page was showing, and a stream id means nothing on another
            // version. The plan picks that version's own defaults.
            ScreenEvent::App(AppMsg::DetailPlayVersion(part)) => {
                let Some(d) = self.detail(meta) else { return Handled::Yes };
                let Some(v) = d.versions.iter().find(|v| &v.id == part) else {
                    return Handled::Yes;
                };
                let play = PlayIntent::Item {
                    sid: crate::route::item_sid(d.sid),
                    rk: d.rk.clone(),
                    part: v.id.clone(),
                    vcodec: v.vcodec.clone(),
                    acodec: v.acodec.clone(),
                    title: d.title.clone(),
                    context: String::new(),
                };
                let resume_ns = play_resume_ns(false, d.resume_ms, d.dur_ms);
                self.content(fx, ContentReq::Play { play, resume_ns, tracks: crate::route::StartTracks::NONE });
                Handled::Yes
            }
            ScreenEvent::WillLeave(Leave::ForGood) | ScreenEvent::Unmount => {
                self.pending_season = None;
                self.season_settle = 0.0;
                self.preview_dwell = 0.0;
                self.preview_promoted = false;
                self.trailer_ctl.dismiss();
                self.preview_played_for = None;
                self.preview_started_for = None;
                self.content(fx, ContentReq::PreviewStop);
                self.restore_intent = None;
                self.press_on_land = None;
                self.refresh = DetailRefreshPhase::None;
                self.return_pending = false;
                // `&& !self.teardown_cleared`: see the field. One teardown, one `Clear`, even
                // though §3.4 delivers this arm twice and the queued command has not run yet.
                if self.detail(meta).is_some() && !self.teardown_cleared {
                    self.teardown_cleared = true;
                    fx.push(Fx::App(AppFx::Store(
                        StoreId::Metadata,
                        StoreCmd::Metadata(MetadataCmd::Clear),
                    )));
                }
                Handled::Yes
            }
            _ => Handled::No,
        }
    }
}

impl DetailScreen {
    /// **T2**: the addressed Metadata request must be (re)admitted in the same step that
    /// publishes `Requested` — never announce the phase before the command that backs it has
    /// been queued. Metadata crosses the same `AppFx::Store` boundary every other owned store's
    /// commands do (compare `ViewStateCmd::Request` a few hundred lines below), so the admission
    /// itself happens when Bridge drains this frame's effects, not inline here; this function's
    /// obligation is only ever to enqueue the request before flipping the phase, so the two can
    /// never observably reorder.
    ///
    /// **A screen cannot close that window itself**: `Cx` publishes stores as VIEWS, so there is
    /// no `&mut` here by construction, and the engine's `after_step` reconcile runs before the
    /// drain reaches this effect. The one caller that IS a same-turn application boundary —
    /// `app::content::refresh_content`, which holds the `Bridge` — therefore does not come
    /// through here at all: it runs `RequestDetail` through `Bridge::metadata_run` and hands this
    /// screen an already-backed `Requested` (see the `DetailRestore` arm). What is left on this
    /// path is the `Enter` promotion of an obligation the page has carried while covered, whose
    /// one observable consequence — the restored focus key — `reconcile` holds on `self.refresh`.
    fn start_reconciliation<H: crate::screens::registry::MetadataLike>(
        &mut self,
        fx: &mut Effects<'_, H>,
        meta: crate::metadata::MetadataView<'_>,
    ) {
        // T2: record the generation that already exists BEFORE this request is admitted (the
        // queued `RequestDetail` below is only admitted later, when the drain reaches it). Any
        // terminal `pump_restore` observes at this generation or older is not ours to consume.
        self.refresh_gen = meta.detail_generation();
        fx.push(Fx::App(AppFx::Store(
            StoreId::Metadata,
            StoreCmd::Metadata(MetadataCmd::RequestDetail {
                sid: self.sid,
                rk: self.rk.clone(),
            }),
        )));
        self.refresh = DetailRefreshPhase::Requested;
    }

    fn restore_target_matches(&self, located: Located, meta: crate::metadata::MetadataView<'_>) -> bool {
        self.restore_focus(meta).and_then(|elem| self.locate(elem, meta)) == Some(located)
    }
}

impl<H: ContentLike + crate::screens::registry::MetadataLike> Screen<H> for DetailScreen {
    fn redraw_focused(&self, f: &mut DrawFrame<'_, '_, H>, focus: Option<crate::ui::machine::FocusKey<u32>>) {
        DetailScreen::redraw_focused::<H>(self, f, focus)
    }
    fn name(&self) -> &'static str {
        "detail"
    }

    fn state(&self) -> &dyn LogicalState {
        self
    }

    fn crumb(&self, _cx: &Cx<'_, H>) -> Option<Cow<'_, str>> {
        None
    }

    /// **This page has no bar** (the reference strips it and keeps the clock): UP from the hero
    /// has nothing to reach, and BACK — the key or the page's own disc — is the way out.
    fn strip_reachable(&self) -> bool {
        false
    }

    /// No strip, so no link to one. (The hero's own DOWN/UP are geometric; the page's groups follow
    /// each other by extent.)
    fn links(&self, out: &mut Vec<Link>) {
        if self.full_trailer() {
            return;
        }
        // The header row sits above the hero: UP from the action row lands on it (Home first),
        // DOWN from any header disc comes back to the hero.
        out.push(Link { from: hero::HERO_GROUP, dir: Dir::Up, to: HEADER_GROUP });
        out.push(Link { from: HEADER_GROUP, dir: Dir::Down, to: hero::HERO_GROUP });
        // The column and the list are each other's sideways neighbour, by name. The header row spans
        // almost the whole width, so a geometric search sideways found it zero away.
        out.push(Link { from: season::SEASON_GROUP, dir: Dir::Right, to: episodes::EPISODES_GROUP });
        out.push(Link { from: episodes::EPISODES_GROUP, dir: Dir::Left, to: season::SEASON_GROUP });
        // Inert on a page with no collection: a link to an undeclared group resolves nothing.
        out.extend(crate::ui::linked_heading::links(collection::HEADING_GROUP, collection::COLLECTION_GROUP));
    }

    /// **The page's own back disc**, at the header's top-left corner — the reference's 64px circle.
    /// The dispatcher turns this rectangle into a real Back group (a press is
    /// `Activate(CRUMB_ELEM)` → `NavOp::Back`), which is what makes it reachable with the remote and
    /// clickable with the pointer, not just drawn.
    fn back_control(&self, _cx: &Cx<'_, H>) -> Option<crate::ui::Rect> {
        // A full trailer owns the whole frame and its transport carries its own back icon.
        (!self.full_trailer()).then_some(crate::ui::detail_layout::BACK_DISC)
    }

    /// The page draws that disc itself (`draw`) — see [`detail_layout::BACK_DISC`].
    fn back_chrome(&self) -> crate::ui::screen::BackChrome {
        crate::ui::screen::BackChrome::Existing
    }

    fn prepare(&mut self, _budget: &mut Budget, _cx: &Cx<'_, H>) {}

    fn draw(&mut self, f: &mut DrawFrame<'_, '_, H>) {
        let meta = H::metadata(f.cx);
        self.spot_facts = SpotFacts::of(self, meta);
        let measure = f.cx.measure;
        let _layout = self.pin_layout(meta, measure);
        let preview = crate::player::preview::view();
        if preview_punch_through(preview.picture) {
            crate::gfx::frame_clear_through();
        } else {
            crate::gfx::frame_clear_theme();
        }
        let p = f.painter;
        let nav_page_alpha = f.nav_page_alpha;
        let d = self.detail(meta);
        self.draw_backdrop(p, d, f.measure, preview, meta);
        let hero_vis = hero_alpha(self.scroll.pos, HERO_FADE);
        if hero_vis > 0.01 {
            self.draw_hero(p.translate(0.0, -self.scroll.pos).alpha(hero_vis), f, d, nav_page_alpha);
        }
        if let Some(d) = d {
            let focus = f
                .focus
                .current
                .filter(|k| k.entry == self.entry)
                .and_then(|k| self.locate(k.elem, meta));
            let (sections, n) = self.sections(Some(d));
            // Full-trailer mode takes the WHOLE page off screen, not just the hero: the viewer
            // asked for the trailer and the transport drawn over it is the only thing that state
            // shows. `preview_chrome` is already the one scalar the hero's own chrome fades
            // through (`draw_hero`'s `chrome`), so every section below it rides the SAME fade
            // rather than a second predicate — one mechanism, no section (Cast & Crew included)
            // special-cased to hide on its own.
            let below_hero = p.alpha(self.preview_chrome);
            for &section in &sections[1..n] {
                let top = self.section_top(section, d, measure) - self.scroll.pos;
                if top > crate::ui::consts::SCR_H || top + self.block_h(section, d, measure) < 0.0 {
                    continue;
                }
                match section {
                    1 => season::draw(
                        below_hero.translate(0.0, top),
                        &self.season_metrics,
                        d.cur_season,
                        match focus {
                            Some(Located::Season(i)) => Some(i),
                            _ => None,
                        },
                        f.measure,
                    ),
                    2 => {
                        episodes::draw(
                            below_hero,
                            d,
                            top,
                            self.episode_scroll.pos,
                            match focus {
                                Some(Located::Episode(i, row)) => Some((i, row)),
                                _ => None,
                            },
                            |i| self.episode_scale.get(i).map(|s| s.pos).unwrap_or(1.0),
                            f.measure,
                            meta,
                        );
                        if meta.season_loading() {
                            crate::ui::widgets::Spinner::new(
                                crate::ui::consts::SCR_W * 0.5,
                                top + episodes::H * 0.5,
                                26.0,
                            )
                            .phase(self.spin_ms as u32)
                            .tint(theme::TEXT_PRIMARY)
                            .draw(&Env::inert(), below_hero);
                        }
                    }
                    6 => extras::draw(
                        below_hero,
                        d,
                        &self.extras,
                        top,
                        match focus {
                            Some(Located::Extras(i)) => Some(i),
                            _ => None,
                        },
                        f.measure,
                    ),
                    3 => related::draw(
                        below_hero,
                        d,
                        &self.related,
                        top,
                        match focus {
                            Some(Located::Related(i)) => Some(i),
                            _ => None,
                        },
                        f.measure,
                    ),
                    8 => collection::draw(
                        below_hero,
                        d,
                        &self.collection,
                        top,
                        match focus {
                            Some(Located::Collection(i)) => Some(i),
                            _ => None,
                        },
                        focus == Some(Located::CollectionHeading),
                        f.measure,
                    ),
                    4 => cast::draw(
                        below_hero,
                        d,
                        &self.cast,
                        top,
                        match focus {
                            Some(Located::Cast(i)) => Some(i),
                            _ => None,
                        },
                        f.measure,
                    ),
                    5 => guest_stars::draw(
                        below_hero,
                        d,
                        &self.guest_stars,
                        top,
                        match focus {
                            Some(Located::GuestStars(i)) => Some(i),
                            _ => None,
                        },
                        f.measure,
                    ),
                    7 => season_rail::draw(
                        below_hero,
                        d,
                        &self.season_rail,
                        top,
                        match focus {
                            Some(Located::SeasonRail(i)) => Some(i),
                            _ => None,
                        },
                        f.measure,
                    ),
                    _ => {}
                }
            }
            // The header stays put while the blocks scroll, so they go UNDER it (#652): the veil
            // melts them away before they reach the discs, and the title and discs draw over it.
            self.draw_header_veil(below_hero, d, f.measure, preview.picture);
            self.draw_compact_title(p, d, hero_vis, f.measure);
        } else if meta.detail_loading() {
            crate::ui::widgets::Spinner::new(
                crate::ui::consts::SCR_W * 0.5,
                (self.content_top(measure, meta) + crate::ui::consts::SCR_H) * 0.5 - self.scroll.pos,
                26.0,
            )
            .phase(self.spin_ms as u32)
            .tint(theme::TEXT_SECONDARY)
            .draw(&Env::inert(), p);
        }

        // **The page's own way back**: the reference's disc at the header's corner, pinned (it does
        // not scroll) and carried by the page's own chrome fade. Its press is the dispatcher's Back
        // group, so this is the DRAWING half of `back_control`.
        if !self.full_trailer() {
            let chrome_alpha = p.alpha(nav_page_alpha * self.preview_chrome);
            crate::ui::widgets::draw_back_control_at(
                chrome_alpha,
                crate::ui::widgets::back_control_focused(f),
                crate::ui::detail_layout::BACK_DISC,
            );
            // The page's own header discs: Home beside Back, Search and Settings ahead of the
            // clock (which the dispatcher paints at `HEADER_CLOCK_X`).
            for ctl in HeaderCtl::ALL {
                let focused = f
                    .focus
                    .current
                    .is_some_and(|k| k.entry == self.entry && k.elem == ctl.elem());
                crate::ui::widgets::draw_own_disc(chrome_alpha, focused, ctl.icon(), ctl.rect());
            }
        }

        // Full-trailer mode's transport, last and unscrolled: it is the page's topmost layer in
        // that state and the only one of its surfaces that is NOT part of the hero's scrolled
        // flow. Its own alpha draws nothing while it is hidden, so this costs a branch the rest of
        // the time.
        self.trailer_ctl.draw(
            p,
            d.map(|d| d.title.as_str())
                .or_else(|| self.selected().map(|m| m.title.as_str()))
                .unwrap_or_default(),
            self.preview_extra(meta).map(|e| e.title.as_str()).unwrap_or_default(),
            crate::player::preview::paused(),
            measure,
            crate::ui::widgets::back_control_focused(f),
        );

        self.record_stops(f);
        // **This page draws no panel at all any more.** All three of its own — *Also available*,
        // *Track information* and *About* — are `ModalStack` surfaces since phase 10, so the
        // container draws each after this page, with its scrim, on its own appear spring.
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

    fn memory_at(&self, focus: Option<FocusKey<u32>>) -> PageMemory {
        // `memory_at` is a fixed `Screen<H>` trait signature shared by every screen (called
        // through `dyn Screen<H>` from `ui/dispatch.rs` and `app/bridge.rs`, neither of which
        // carries a `MetadataView`), so there is no owner to thread down without widening that
        // trait across every screen — out of this layer's scope. Read the cached `SpotFacts`
        // instead (Opus decision D7): it is refreshed everywhere a real view is in hand and
        // answers for an arbitrary elem exactly, since every metadata read behind `spot()` is
        // elem-independent.
        PageMemory::Detail(DetailMemory {
            spot: self.restore_intent.as_ref().filter(|_| self.return_pending).map(|intent| intent.spot.clone()).unwrap_or_else(|| self.spot(focus, self.spot_facts)),
            keys: self.keys.clone(), next_elem: self.next_elem,
        })
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

impl DetailScreen {
    #[cfg(test)]
    pub(crate) fn restore_target_for_test(&self) -> Option<(Spot, Option<String>)> {
        self.restore_intent.as_ref().map(|intent| (
            intent.spot.clone(),
            intent.episode.clone(),
        ))
    }

    #[cfg(test)]
    pub(crate) fn refresh_for_test(&self) -> DetailRefreshPhase {
        self.refresh
    }

    #[cfg(test)]
    pub(crate) fn return_waiting_for_test(&self) -> bool {
        self.return_waiting(crate::stores::metadata::MetadataStore::default().view())
    }

    fn art_identity(&self, d: Option<&Detail>) -> (ServerId, String, String) {
        if let Some(d) = d {
            let path = if d.is_show {
                hero::hero_episode(d)
                    .map(|ep| ep.thumb.clone())
                    .filter(|path| !path.is_empty())
                    .unwrap_or_else(|| d.art.clone())
            } else if d.kind == "episode" {
                if d.thumb.is_empty() {
                    d.art.clone()
                } else {
                    d.thumb.clone()
                }
            } else {
                d.art.clone()
            };
            return (d.sid, d.rk.clone(), path);
        }
        self.selected()
            .map(|m| (m.sid, m.rk.clone(), m.art.clone()))
            .unwrap_or((self.sid, self.rk.clone(), String::new()))
    }

    fn draw_backdrop(
        &self,
        p: Painter,
        d: Option<&Detail>,
        measure: &dyn crate::ui::machine::Measure,
        preview: crate::player::preview::View,
        meta: crate::metadata::MetadataView<'_>,
    ) {
        let sf = (self.scroll.pos / (self.content_top(measure, meta) - crate::ui::detail_layout::TOP_MARGIN))
            .clamp(0.0, 1.0);
        let art_alpha = (1.0 - sf) * self.preview_art;
        let (sid, _, path) = self.art_identity(d);
        let (texture, width, height) = if art_alpha > 0.01 {
            crate::ui::widgets::resolve_tex_wh_on(sid, &path, 1920, 1080, 0)
        } else {
            (0, 0.0, 0.0)
        };
        let ground_flat = self
            .ground
            .is_flat(theme::surface_app(), AmbientWash::FLAT_EPS);
        let art = crate::ui::widgets::WashArt {
            tex: texture,
            rect: Rect::FULL.cover(width, height),
            uv: crate::gfx::UV_FULL,
            tint: theme::with_a(theme::dim(theme::TINT_WHITE, 1.0 - sf * 0.55), art_alpha),
        };
        let visible = hero_alpha(self.scroll.pos, HERO_FADE);
        // The atmospheric ramp: nothing above the scrim's top, one straight stop to its foot.
        let ramp = (visible > 0.01).then(|| {
            let y0 = crate::ui::widgets::HERO_BASE_SCRIM_Y0;
            let foot = crate::ui::detail_layout::base_scrim_a(crate::ui::consts::SCR_H, visible)
                * self.preview_base_scrim;
            let h = crate::ui::consts::SCR_H;
            crate::ui::widgets::WashRamp { ink: theme::scrim(1.0), stops: [(y0, 0.0), (h, foot), (h, foot)] }
        });
        // The still dissolves over its ground while the page scrolls, so where the ground is drawn
        // the ground, the still and the ramp are one pass (`AmbientWash::draw_ground`).
        let ramp_in_ground = if keyed_ground_over_plane(preview.picture, texture, art_alpha, ground_flat) {
            self.ground.draw_ground(p, Rect::FULL, Some(art), ramp)
        } else {
            if texture != 0 {
                p.tex_uv(art.tex, art.uv, art.rect, 0.0, art.tint);
            }
            false
        };
        if let Some(ramp) = ramp.filter(|_| !ramp_in_ground) {
            let y0 = ramp.stops[0].0;
            p.rect(
                Rect::new(0.0, y0, crate::ui::consts::SCR_W, crate::ui::consts::SCR_H - y0),
                0.0,
                theme::scrim(0.0),
                theme::scrim(ramp.stops[1].1),
                0.0,
            );
        }
        if visible > 0.01 {
            crate::ui::widgets::hero_scrim(
                p,
                visible * self.preview_field,
                d.is_some_and(table::has_facts),
            );
        }
        if self.scroll.pos > 0.0 && preview.picture {
            let a = (self.scroll.pos / crate::player::preview::COVER_SCROLL).clamp(0.0, 1.0);
            let cover = theme::with_a(theme::PLANE_COVER, a);
            p.rect(Rect::FULL, 0.0, cover, cover, 0.0);
        }
    }

    fn draw_hero<H: ContentLike + crate::screens::registry::MetadataLike>(&self, p: Painter, cx: &Cx<'_, H>, d: Option<&Detail>, nav_page_alpha: f32) {
        let meta = H::metadata(cx);
        let measure = cx.measure;
        use crate::ui::detail_layout::HERO_TEXT_W;

        let title = d
            .map(|d| d.title.as_str())
            .or_else(|| self.selected().map(|m| m.title.as_str()))
            .unwrap_or(crate::i18n::msg::browse_library_loading());
        let chrome = p.alpha(self.preview_chrome);
        // NOT `self.preview_chrome * self.preview_synopsis`: synopsis_target already tracks
        // chrome_target exactly (both states — background autoplay, full-trailer — target the
        // same 1.0/0.0), so multiplying the two eased values together would fade the synopsis
        // along the SQUARE of the intended curve instead of the same rate as the logo/title.
        let synopsis_alpha = p.alpha(self.preview_synopsis);

        // **The title is PLAIN BOLD TYPE, aligned on the poster's head** (the owner's 2026-11-10
        // pass, asked three times: "quita el nombre de la peli en logo y ponlo en negrita",
        // "alinea el texto arriba"). There is no `HeroLogo` here any more: a clearLogo arrived
        // asynchronously and its band height depended on a texture, which is exactly what kept the
        // copy from starting on a known line. Now the band is one `size::HERO` line whose HEAD is
        // the poster's head, so the title and the identity row hang from a constant.
        let title_band = Rect::new(
            crate::ui::detail_layout::HERO_TEXT_X,
            crate::ui::detail_layout::TITLE_BOTTOM - crate::ui::detail_layout::TITLE_BAND_H,
            HERO_TEXT_W,
            crate::ui::detail_layout::TITLE_BAND_H,
        );
        // **A title that does not fit its band is elided, not spilled.** `Label` draws the run it
        // is given from the band's leading edge and nothing clips it, so an episode title at
        // `size::HERO` ran off the right edge of the screen ("The Case of the Cunningham Heritag").
        // The band is one line by construction (`TITLE_BAND_H`), and the whole title is in the
        // page's own copy below, so the head elides.
        let title = crate::text::elide_by(title, HERO_TEXT_W, false, |s| {
            measure.width_str(s, theme::size::HERO, true)
        });
        if let Ok(cs) = std::ffi::CString::new(title) {
            crate::ui::label::Label::new(cs.as_ptr(), theme::size::HERO, theme::TEXT_PRIMARY)
                .bold()
                .v(crate::ui::label::VAlign::Baseline)
                .draw(chrome, title_band);
        }

        // **The poster column.** 540x810, bottom-aligned under the top bar (the owner's pass:
        // "que ocupe el 75% de la pantalla"). It steps aside for a playing trailer preview, which
        // owns the whole frame, and it draws from whatever the page actually has: the loaded
        // item's Primary (the poster for a film and a show, a 16:9 still for an episode, so an
        // episode falls back to the shelf's series poster), resolved at the tile's own size so a
        // 4K library is not upscaled into it.
        if preview_art_visible(self.preview_chrome) {
            // The box follows the ART's own kind, not the page's: an episode's still is drawn
            // 16:9 (`hero_art`), because squeezing it into the 2:3 column cut the frame (#509).
            if let Some(d) = d.filter(|d| d.kind != "episode" && !d.thumb.is_empty()) {
                // This branch excludes episodes, so the art is always poster-shaped.
                crate::ui::card_row::draw_tile(
                    chrome,
                    crate::ui::widgets::Art::Thumb {
                        sid: d.sid,
                        key: &d.thumb,
                        res: (440, 660),
                    },
                    crate::ui::detail_layout::hero_art(0),
                    1.0,
                    &crate::ui::card_row::RowStyle::HOME,
                    None,
                );
            } else if let Some(m) = self.selected() {
                crate::ui::card_row::draw_tile(
                    chrome,
                    crate::ui::widgets::Art::Thumb {
                        sid: m.sid,
                        key: &m.thumb,
                        res: (440, 660),
                    },
                    crate::ui::detail_layout::hero_art(m.kind),
                    1.0,
                    &crate::ui::card_row::RowStyle::HOME,
                    None,
                );
            } else if let Some(d) = d.filter(|d| d.kind == "episode" && !d.thumb.is_empty()) {
                crate::ui::card_row::draw_tile(
                    chrome,
                    crate::ui::widgets::Art::Thumb {
                        sid: d.sid,
                        key: &d.thumb,
                        res: (440, 660),
                    },
                    crate::ui::detail_layout::hero_art(3),
                    1.0,
                    &crate::ui::card_row::RowStyle::HOME,
                    None,
                );
            }
        }

        let (lead, synopsis) = hero_blurb(d, self.selected());
        let synopsis_view = self.synopsis_view(&synopsis, &lead, measure);
        let chain = self.hero_chain(measure, meta);
        // Two gates, and the difference is the whole behaviour. `prose` recedes the moment a
        // picture is up: the identity line and the rating marks are how you decide whether to
        // watch, and once the trailer itself is answering that question they are in the way.
        // `chrome` only reaches 0 in full-trailer mode, and the rows below (facts, people) hold
        // it — they are what the viewer reads WHILE the trailer plays, and the owner asked that
        // nothing there vanish and come back under a playing preview.
        let prose = p.alpha(self.preview_chrome * self.preview_prose);
        let focus_now = cx.focus.current.filter(|k| k.entry == self.entry).map(|k| k.elem);
        if let Some(d) = d {
            self.draw_identity_line(prose, d, chain.meta_y, cx.measure);
            self.draw_ratings(prose, d, chain.ratings_y, cx.measure);
        }
        // **The motto opens the prose**: the title's own one-liner, over the synopsis it introduces.
        let motto_h = d.map_or(0.0, |d| motto_block_h(d, measure));
        if let Some(d) = d.filter(|_| motto_h > 0.0) {
            motto_view(d, measure).draw(
                synopsis_alpha,
                Rect::new(crate::ui::detail_layout::HERO_TEXT_X, chain.syn_y, HERO_TEXT_W, 0.0),
            );
        }
        if !synopsis.is_empty() {
            synopsis_view.draw(
                synopsis_alpha,
                Rect::new(crate::ui::detail_layout::HERO_TEXT_X, chain.syn_y + motto_h, HERO_TEXT_W, 0.0),
            );
            // The accordion's mark, in the synopsis' own ink family: pressable text is a text
            // MARK in this app (`text_view::more_mark`), and it is drawn only while the blurb is
            // cut — a short one draws nothing at all, which is what makes the mark mean
            // "there is more" rather than "press here".
            if let Some(rect) = self.synopsis_more_rect(measure, meta) {
                let ink = if cx.focus.current.is_some_and(|k| {
                    k.entry == self.entry && k.elem == hero::ELEM_SYNOPSIS_MORE
                }) {
                    theme::accent_text()
                } else {
                    theme::TEXT_TERTIARY
                };
                crate::ui::label::Label::new(
                    crate::ui::text_view::more_mark().as_ptr(),
                    theme::size::CAPTION,
                    ink,
                )
                .bold()
                .draw(synopsis_alpha, rect);
            }
        }
        // The linked facts under the prose and the tags across the page (`table`): the cast is not
        // repeated here, its shelf is right below.
        if d.is_some() {
            table::draw(chrome, &self.links(meta, measure), focus_now);
        }
        // Full-trailer mode takes the action row with the rest of the page: the viewer asked for
        // the trailer and nothing else, and the transport drawn over the top
        // (`trailer::Transport::draw`) is the only control that state has. The row still ANCHORS
        // focus there — `hero::focusable` keeps Play legitimate, so the engine has somewhere to
        // stand and the page does not scroll itself into the sections below — it simply fades out
        // with `chrome`, like everything else the page owns.
        self.draw_buttons(chrome, cx, chain.btn_y, nav_page_alpha);
        // The hint that UP is there — since 2026-09-18 a third element on the HEADER line rather
        // than page furniture under the action row: centred on the screen, vertically centred on
        // the same row the preview-shrunk logo/title occupies (`PREVIEW_LOGO_Y`/`compact_band`),
        // so it neither reserves space in the hero's own stack nor grows down over the video. Its
        // own fade (`trailer::hint_shown`) already leaves on promotion; drawing it through `chrome`
        // as well keeps it honest if the two ever disagree for a frame.
        self.trailer_ctl.draw_hint(
            chrome,
            trailer::hint_cy(
                crate::ui::detail_layout::PREVIEW_LOGO_Y,
                crate::ui::hero_logo::band_h(LogoRung::Compact),
            ),
            measure,
        );
    }

    fn draw_identity_line(&self, p: Painter, d: &Detail, y: f32, measure: &dyn crate::ui::machine::Measure) {
        let ordinal = (d.kind == "episode" && d.season > 0 && d.index > 0)
            .then(|| crate::ui::fmt::episode_ordinal(d.season, d.index))
            .unwrap_or_default();
        // **One line says what the item is and how long it runs.** The year (never the full
        // release date) and the runtime moved up here from the facts row the owner's pass removed,
        // so the identity line reads `2012 · 1 h 52 min · 12` instead of a record under a heading.
        // **The kind word is gone too** (the owner's pass: "igualar vista de películas en Inicio y
        // en Películas"): the Home billboard of the same film states `year · runtime · age`, and a
        // page that opened with `Película` said one thing more than the shelf that sent the viewer
        // there. An episode keeps its show and address, which is the only way to tell two of them
        // apart.
        let year = hero::hero_year(d);
        let extent = hero::hero_extent(d).unwrap_or_default();
        let mut parts: Vec<&str> = Vec::new();
        if d.kind == "episode" {
            if !d.show_title.is_empty() {
                parts.push(&d.show_title);
            }
            if !ordinal.is_empty() {
                parts.push(&ordinal);
            }
        }
        if !year.is_empty() {
            parts.push(&year);
        }
        if !extent.is_empty() {
            parts.push(&extent);
        }
        if !d.rating.is_empty() {
            parts.push(&d.rating);
        }
        let mut x = crate::ui::detail_layout::HERO_TEXT_X
            + crate::ui::widgets::dotted_run(
                p,
                &parts,
                crate::ui::detail_layout::HERO_TEXT_X,
                y,
                theme::size::BODY,
                theme::TEXT_SECONDARY,
                theme::space::SM,
            );
        if x > crate::ui::detail_layout::HERO_TEXT_X {
            x += theme::space::SM;
        }
        let (top, base) = crate::text::text_cap_band(theme::size::BODY, 0);
        let cy = y + (top + base) * 0.5;
        // **The audience score beside the age rating** (the owner's pass): a star and the number,
        // with no `SCORE` caption anywhere. It is the same mark the pre-playback window used for
        // this number, so the vocabulary did not change with its home.
        if let Some(score) = hero::community_score(d) {
            let d_px = 24.0;
            let star = Rect::new(x, cy - d_px * 0.5, d_px, d_px);
            crate::ui::icons::draw(p, crate::ui::icons::Icon::StarFill, star, theme::TEXT_PRIMARY);
            x += d_px + theme::space::XS;
            if let Ok(text) = std::ffi::CString::new(crate::ui::fmt::rating_score(
                crate::metadata::RatingArt::Community,
                score,
            )) {
                let ty = crate::text::text_vcenter_y(theme::size::LABEL, 1, cy);
                x += p.text(text.as_ptr(), x, ty, theme::size::LABEL, theme::TEXT_PRIMARY, 0, 1);
            }
            x += theme::space::SM;
        }
        // **One tag style per meta line**, and one list: the resolution, the dynamic range, and the
        // accessibility tags are all `hero::meta_badges`, measured by the width gate from the same
        // function that is drawn here.
        for label in hero::meta_badges(d) {
            x += crate::ui::widgets::badge(
                p,
                x,
                cy,
                &label,
                None,
                crate::ui::widgets::BadgeStyle::Filled,
                measure,
            ) + theme::space::XS;
        }
        // **The genres and the studios are NOT here any more.** The reference puts them in the
        // details table under the hero (`table`), with a key per row, and that move is what gives
        // them a focus group: in this line they were pointer-only stops that the remote could see
        // and never reach.
    }

    fn draw_ratings(
        &self,
        p: Painter,
        d: &Detail,
        y: f32,
        measure: &dyn crate::ui::machine::Measure,
    ) {
        let (top, base) = crate::text::text_cap_band(theme::size::LABEL, 1);
        let cy = y + (top + base) * 0.5;
        let mut x = crate::ui::detail_layout::HERO_TEXT_X;
        let mut i = 0;
        while i < d.ratings.len() {
            // The audience score is drawn beside the age rating, not in this row (the owner's
            // pass). Skipping it here is what removes the `SCORE` caption: it was this entry's
            // provider name and nothing else ever carried it.
            if d.ratings[i].art == crate::metadata::RatingArt::Community {
                i += 1;
                continue;
            }
            let provider = d.ratings[i].art.provider();
            let end = i + d.ratings[i..].partition_point(|r| r.art.provider() == provider);
            let scores: Vec<String> = d.ratings[i..end]
                .iter()
                .map(|r| crate::ui::fmt::rating_score(r.art, r.value))
                .collect();
            let lead = crate::ui::widgets::rating_source_mark(d.ratings[i].art);
            let cells: Vec<crate::ui::widgets::RatingCell<'_>> = d.ratings[i..end]
                .iter()
                .zip(scores.iter())
                .map(|(r, score)| crate::ui::widgets::RatingCell {
                    mark: crate::ui::widgets::rating_verdict_mark(r.art),
                    value: score,
                    suffix: crate::ui::fmt::rating_suffix(r.art),
                })
                .collect();
            let width = crate::ui::widgets::rating_group_w(provider, lead, &cells, measure);
            if x + width > crate::ui::consts::SCR_W - crate::ui::consts::MARGIN_X {
                break;
            }
            x += crate::ui::widgets::rating_group(p, x, cy, lead, provider, &cells, measure) + 32.0;
            i = end;
        }
    }

    fn draw_buttons<H: ContentLike + crate::screens::registry::MetadataLike>(&self, p: Painter, cx: &Cx<'_, H>, y: f32, nav_page_alpha: f32) {
        let meta = H::metadata(cx);
        let set = self.hero_set(meta);
        let widths = hero::hero_widths(cx.measure, &self.play_label(meta));
        let current = cx.focus.current.map(|k| k.elem);
        // Deliberately `hero_ctls`, not `hero::visible_ctls`: the row's FOCUSABLE extent narrows
        // to Play the instant `full_trailer()` flips (that gate lives in `valid`/`focusable` and
        // is unchanged), but what's DRAWN must not narrow in the same frame — the caller already
        // fades every button through `chrome`'s `preview_chrome` alpha (`draw_hero`), and cutting
        // four of the five pills here a frame early defeats that fade before it can be seen.
        let (controls, n) = hero::hero_ctls(set);
        let last = hero::hero_btn_rect_at(set, n.saturating_sub(1), y, widths);
        let row = [
            crate::ui::detail_layout::HERO_TEXT_X,
            y - self.scroll.pos,
            last.x + last.w - crate::ui::detail_layout::HERO_TEXT_X,
            hero::CD,
        ];
        let picture = crate::player::preview::view().picture;
        // A text-recording pass (the transition's prewarm, or a headless sweep) drew no pixels
        // under this row, so a read-back there would sample some other page's ground.
        let may_read = !picture
            && !p.is_recording()
            && may_sample_control_ground(nav_page_alpha, hero_alpha(self.scroll.pos, HERO_FADE));
        // **The lit face is the ONE chrome tone, not an ambient derivation** (the owner's
        // 2026-11-10 pass names it: "#7373CB"). Sampling the artwork used to tint the focused
        // control with whatever poster was behind it, which is why the colour never matched the
        // one that was asked for. The ground is still sampled for the idle/spent roles.
        let _ = (row, may_read);
        let palette = ControlPalette::lit();
        let ground = if picture {
            ControlGround::Unkeyed
        } else {
            ControlGround::Keyed
        };
        for (i, ctl) in controls[..n].iter().copied().enumerate() {
            let rect = hero::hero_btn_rect_at(set, i, y, widths);
            let focused = current == Some(ctl.elem());
            let scale = self.ctl_pop.scale(i);
            // The owner's 2026-11-10 pass gives the whole row a resting translucency, lifted on
            // focus so the row recedes into the artwork until the remote reaches for it.
            let row_alpha = if focused { 1.0 } else { 0.82 };
            match ctl {
                hero::HeroCtl::Play => {
                    // The capsule carries, INSIDE it, the one thing the primary control is for:
                    // the elapsed minutes of a film ("46m") or the episode a started show would
                    // resume ("T2:E3"). With nothing to say it is a plain disc with only its icon
                    // ("quitamos el texto reproducir"). This asks the SAME function the width came
                    // from - `hero_widths` is measured from `play_label` too - so the capsule can
                    // never be sized for one string and drawn with another.
                    let Ok(label) = std::ffi::CString::new(self.play_label(meta)) else { return };
                    Button::new(label.as_ptr(), theme::size::CAPTION, rect)
                        .icon(crate::ui::icons::Icon::Play)
                        .focused(focused)
                        .palette(palette)
                        .ground(ground)
                        .scale(scale)
                        .draw(&Env::inert(), p.alpha(row_alpha))
                }
                hero::HeroCtl::Alt => {
                    Button::new(hero::alt_label().as_ptr(), theme::size::BODY, rect)
                        .trailing_icon(crate::ui::icons::Icon::ChevronDown)
                        .focused(focused)
                        .palette(palette)
                        .ground(ground)
                        .scale(scale)
                        .draw(&Env::inert(), p.alpha(row_alpha))
                }
                ctl => {
                    let icon = match ctl {
                        hero::HeroCtl::Restart => crate::ui::icons::Icon::Restart,
                        hero::HeroCtl::Trailer => crate::ui::icons::Icon::Trailer,
                        hero::HeroCtl::MarkWatched => crate::ui::icons::Icon::Check,
                        hero::HeroCtl::Favorite => {
                            // One identity, two faces: the disc wears the filled heart while the
                            // loaded item IS favorited (the verb label already follows the flag).
                            if set.favorite == Some(true) {
                                crate::ui::icons::Icon::HeartFill
                            } else {
                                crate::ui::icons::Icon::Heart
                            }
                        }
                        hero::HeroCtl::MarkUnwatched => crate::ui::icons::Icon::Minus,
                        // The language pair the owner asked for: ONE note for the audio (the
                        // library's `audio.svg` is a double one and read as a stereo mark, not a
                        // language one) and the caption box for the subtitles.
                        hero::HeroCtl::Audio => crate::ui::icons::Icon::Note,
                        hero::HeroCtl::Subtitles => crate::ui::icons::Icon::Cc,
                        // The artwork disc: the picture frame the item menu's own *Edit images*
                        // row wears, so the two entries read as one action.
                        hero::HeroCtl::Artwork => crate::ui::icons::Icon::Image,
                        hero::HeroCtl::Version => crate::ui::icons::Icon::Collection,
                        _ => unreachable!(),
                    };
                    let mut disc = CircleButton::new(c"".as_ptr());
                    if self.knows(ctl, meta) {
                        disc = disc.icon(icon);
                    }
                    disc.frame(rect)
                        .focused(focused)
                        .palette(palette)
                        .ground(ground)
                        .scale(scale)
                        .draw(&Env::inert(), p.alpha(row_alpha));
                }
            }
        }
    }

    /// The settled top of the first block below the hero, or `MAX` on a page that has none.
    fn first_block_top(&self, d: &Detail, measure: &dyn crate::ui::machine::Measure) -> f32 {
        let (sections, n) = self.sections(Some(d));
        (n > 1).then(|| self.section_top_settled(sections[1], d, measure)).unwrap_or(f32::MAX)
    }

    /// The page's own ground over the header band, solid behind the discs and gone by the line
    /// where a block rests, so the flow melts under the header and never stops at an edge.
    fn draw_header_veil(&self, p: Painter, d: &Detail, measure: &dyn crate::ui::machine::Measure, picture: bool) {
        use crate::ui::{consts::SCR_W, detail_layout::{BACK_DISC, TOP_MARGIN}};
        let alpha = header_veil_alpha(self.scroll.pos, self.first_block_top(d, measure));
        if alpha <= 0.0 {
            return;
        }
        let solid = BACK_DISC.y + BACK_DISC.h;
        // The ground's own colour at each corner, so the band is not a tint of its own.
        let at = |x: f32, y: f32, a: f32| {
            if picture {
                return theme::with_a(theme::PLANE_COVER, a);
            }
            let [r, g, b] = self.ground.sample(Rect::FULL, x, y);
            [r, g, b, a]
        };
        let p = p.alpha(alpha);
        for (y0, y1, foot) in [(0.0, solid, 1.0), (solid, TOP_MARGIN, 0.0)] {
            p.grad4(
                Rect::new(0.0, y0, SCR_W, y1 - y0),
                [at(0.0, y0, 1.0), at(SCR_W, y0, 1.0), at(SCR_W, y1, foot), at(0.0, y1, foot)],
            );
        }
    }

    fn draw_compact_title(&self, p: Painter, d: &Detail, hero_visible: f32, measure: &dyn crate::ui::machine::Measure) {
        if hero_visible >= 0.99 {
            return;
        }
        // The title holds the band the hero left, and it goes as soon as the FIRST block below the
        // hero starts to TRAVEL — the scroll at which that block has reached its resting top margin
        // and everything beyond is it moving up past the title (owner directive, 2026-09-18).
        //
        // The direction is the whole rule and both wrong answers have been on the panel. Fading on
        // the APPROACH to that scroll (`(hide_at - scroll) / ramp`) never shows the title at all:
        // the hero has barely finished fading when the ramp is already through. Hiding at a named
        // ANCHOR two sections further down showed it for the whole cast row — with the wordmark
        // drawn straight through the headshots' names, since the flow is not clipped and must not
        // be: content stopping dead at a line is not what the page does anywhere else.
        let alpha = compact_title_alpha(self.scroll.pos, self.first_block_top(d, measure), hero_visible);
        if alpha <= 0.01 {
            return;
        }
        HeroLogo::new(d.sid, &d.rk, &d.title, LogoRung::Compact)
            .align(HAlign::Center)
            .middle()
            .draw(p.alpha(alpha), crate::ui::detail_layout::COMPACT_TITLE, measure);
    }

    fn record_stops<H: ContentLike + crate::screens::registry::MetadataLike>(&self, f: &mut DrawFrame<'_, '_, H>) {
        let meta = H::metadata(f.cx);
        // Two placements per episode, each reading the section flow: one validation for all.
        let _layout = self.pin_layout(meta, f.cx.measure);
        let mut elems = Vec::new();
        let set = self.hero_set(meta);
        // Full-trailer mode draws none of the row, Play included (`draw_buttons` fades it to
        // alpha 0 with the rest of the chrome) — Play only stays `valid()` so the engine has a
        // legitimate keyboard anchor to stand on. That legitimacy must not reach the pointer: a
        // Stop is a hit-testable rect, so registering Play's here would let a magic-remote click
        // land on a pill nobody can see and start the FEATURE from a screen showing only a
        // trailer. Skip the whole hero group rather than filtering by `valid()`/`focusable`, so
        // hover and click both go away together.
        if !self.full_trailer() {
            let (controls, n) = hero::hero_ctls(set);
            elems.extend(controls[..n].iter().map(|c| (c.elem(), Activate::Press)));
        }
        // **The `MÁS` mark is pressable text, so the pointer must be able to press it.** It was a
        // keyboard-only stop: the D-pad could not reach it (see `SYNOPSIS_GROUP`) and a click
        // resolved nothing, which left the accordion with no way in at all. Registered on the
        // same condition that draws it, so a short blurb offers neither.
        if self.synopsis_more_rect(f.cx.measure, meta).is_some() {
            elems.push((hero::ELEM_SYNOPSIS_MORE, Activate::Press));
        }
        // Every linked fact and tag, for the pointer: the same list the focus groups walk. Not in
        // full-trailer mode, which draws none of them.
        if !self.full_trailer() {
            elems.extend(self.links(meta, f.cx.measure).stops().map(|e| (e, Activate::Press)));
        }
        if let Some(d) = self.detail(meta) {
            elems.extend(
                (0..d.seasons.len().min(64))
                    .filter_map(|i| season::elem(i).map(|e| (e, Activate::Press))),
            );
            for i in 0..d.episodes.len().min(episodes::MAX_ITEMS) {
                if let Some(e) = episodes::elem(i, episodes::Row::Still) {
                    elems.push((e, Activate::Press));
                }
                if let Some(e) = episodes::elem(i, episodes::Row::Text) {
                    elems.push((e, Activate::Immediate));
                }
            }
            elems.extend(
                (0..extras::len(d))
                    .filter_map(|i| extras::elem(i).map(|e| (e, Activate::Press))),
            );
            elems.extend(
                (0..d.related.len().min(512))
                    .filter_map(|i| related::elem(i).map(|e| (e, Activate::Press))),
            );
            elems.extend(
                (0..collection::len(d))
                    .filter_map(|i| collection::elem(i).map(|e| (e, Activate::Press))),
            );
            // After the cards, so the heading wins wherever its focused face overlaps them.
            if collection::len(d) > 0 {
                elems.push((collection::HEADING_ELEM, Activate::Direct));
            }
            elems.extend(
                (0..d.credits_len().min(512))
                    .filter_map(|i| cast::elem(i).map(|e| (e, Activate::Press))),
            );
            elems.extend(
                (0..d.guest_stars.len().min(240))
                    .filter_map(|i| guest_stars::elem(i).map(|e| (e, Activate::Press))),
            );
            elems.extend(
                (0..d.sibling_episodes.len().min(64))
                    .filter_map(|i| season_rail::elem(i).map(|e| (e, Activate::Press))),
            );
        }
        for (elem, activate) in elems {
            let Some(elem) = self.engine_key(elem) else { continue };
            let Some(placed) = self.place(&elem, f, At::Drawn) else {
                continue;
            };
            f.stop(
                f.painter,
                Stop {
                    key: FocusKey {
                        entry: self.entry,
                        elem,
                    },
                    rect: placed.rect,
                    rest_rect: placed.rest_rect,
                    clip: placed.clip,
                    hover: Hover::Focus,
                    activate,
                },
            );
        }
        // The union of the two sites that DRAW it: this page's own disc, and the full-trailer
        // transport's scrim (`player_hud::draw_scrim`, under `trailer_ctl`). The page's own disc
        // is a stop in ordinary mode too (owner, 2026-12-16: "el botón de back no funciona"):
        // the dispatcher's BACK group is only the keyboard half, and without this stop the drawn
        // disc answered no pointer press at all.
        if self.full_trailer() {
            if self.trailer_ctl.visible() {
                crate::ui::widgets::back_control_stop_at(
                    f,
                    self.entry,
                    crate::screens::registry::HEADER_CRUMB,
                    crate::ui::widgets::detail_back_frame(),
                );
            }
        } else {
            crate::ui::widgets::back_control_stop_at(
                f,
                self.entry,
                crate::screens::registry::HEADER_CRUMB,
                crate::ui::detail_layout::BACK_DISC,
            );
            for ctl in HeaderCtl::ALL {
                crate::ui::widgets::back_control_stop_at(f, self.entry, ctl.elem(), ctl.rect());
            }
        }
    }
}

/// Whether a `view.picture` true→false transition this tick means the trailer finished on its own
/// (play-once suppression, `docs/trailer-ux-plan.md` §8.2) — pure, so it is unit-testable without
/// the live `player::preview` singleton. `had_picture`/`has_picture` are `preview_had_picture` and
/// `view.picture`; `promoted` is `self.preview_promoted`'s value from the END of last tick (read
/// BEFORE `preview_tick`'s own end-of-function clear); `hero_active` is `hero && !scrolled_off`.
fn preview_completed_naturally(had_picture: bool, has_picture: bool, promoted: bool, hero_active: bool) -> bool {
    had_picture && !has_picture && (promoted || hero_active)
}

/// Whether this item's trailer already autoplayed to completion this visit — pure string
/// comparison, split out so `can_dwell`'s gate is testable independent of `preview_cache_rk`'s own
/// item-resolution logic.
fn preview_already_played(played_for: Option<&str>, current_cache_rk: &str) -> bool {
    played_for == Some(current_cache_rk)
}

/// The preview-shrunk logo's own extra scroll fade, multiplied onto `chrome` in `draw_hero`.
/// `t` is `preview_logo.pos` (0 = full hero position, 1 = pinned in the top-left corner while a
/// trailer plays) and `hero_extent` is the scroll distance the caller already uses to fully reveal

fn play_resume_ns(from_start: bool, resume_ms: i64, duration_ms: i64) -> i64 {
    if from_start {
        0
    } else {
        crate::metadata::resume_ns(resume_ms, duration_ms)
    }
}

/// **The box the focused disc's verb is right-aligned in.** The whole air between the content's
/// two margins, at the action row's own height - NOT the control row's width.
///
/// That distinction is the whole reason this is a function: the row is only as wide as its discs,
/// so a caption right-aligned to `last.x + last.w` lands ON them. Measured in the simulator before
/// this existed: "Reproducir desde el inicio" was painted across the heart and the two mode discs.
/// The row's right end is where the CONTROLS stop; the air the caption is meant to occupy is the
/// page's, which is what the safe margin names.
///
/// The vertical offset centres one CAPTION cap band on the row, so the word sits on the discs'
/// optical line rather than on their box's.

/// Is it safe to sample the panel behind the hero buttons for the ambient control palette this
/// frame (spec §14 phase 8)? Only once BOTH the route-level nav dip (`nav_page_alpha`,
/// `DrawFrame::nav_page_alpha` — replaces the old live `ui::nav::page_alpha()` read) and the
/// hero's own scroll fade have fully settled — a frame either is still fading through is not a
/// stable backdrop to sample: `sample_control_ground` caches its result across frames
/// (`CONTROL_GROUND_SAMPLE_EVERY`), so a sample taken mid-transition would be read back for
/// several frames after the transition ends, on a real device screen this cannot be tested on.
fn may_sample_control_ground(nav_page_alpha: f32, hero_alpha: f32) -> bool {
    nav_page_alpha >= 0.999 && hero_alpha > 0.99
}

fn ease(value: &mut f32, target: f32, dt: f32) -> bool {
    let next = *value + (target - *value) * (dt / 0.35).clamp(0.0, 1.0);
    let moved = (next - *value).abs() > 0.001;
    *value = next;
    moved
}

#[cfg(test)]
mod may_sample_control_ground_tests {
    use super::may_sample_control_ground;

    #[test]
    fn requires_both_the_route_dip_and_the_hero_fade_to_have_settled() {
        assert!(may_sample_control_ground(1.0, 1.0), "fully settled: safe to sample");
        assert!(!may_sample_control_ground(0.5, 1.0), "a route change in flight must not sample");
        assert!(!may_sample_control_ground(1.0, 0.5), "a scrolling hero must not sample either");
        assert!(!may_sample_control_ground(0.5, 0.5), "neither settled: must not sample");
        // the exact thresholds this frame's caller passes in, at their boundary
        assert!(!may_sample_control_ground(0.998, 1.0));
        assert!(may_sample_control_ground(0.999, 1.0));
        assert!(!may_sample_control_ground(1.0, 0.99));
    }
}

fn hero_blurb<'a>(
    d: Option<&'a Detail>,
    row: Option<&'a crate::catalog::CatalogMovie>,
) -> (String, String) {
    if let Some(d) = d {
        if d.is_show {
            if let Some(ep) = hero::hero_episode(d) {
                let ordinal = crate::ui::fmt::episode_ordinal(ep.season, ep.index);
                let lead = if ep.title.is_empty() {
                    format!("{ordinal}: ")
                } else {
                    format!("{ordinal} \u{b7} {}: ", ep.title)
                };
                return (lead, ep.summary.clone());
            }
        }
        return (String::new(), d.summary.clone());
    }
    (
        String::new(),
        row.map(|m| m.summary.clone()).unwrap_or_default(),
    )
}

/// The motto over the synopsis: the prose's own size in the bold cut, two lines at most.
fn motto_view<'a>(d: &'a Detail, measure: &'a dyn crate::ui::machine::Measure) -> crate::ui::text_view::TextView<'a> {
    crate::ui::hero_synopsis(&d.tagline, "").with_measure(measure).bold().max_lines(2)
}

/// The motto's height and the air under it: what the synopsis moves down by. `0` without one.
fn motto_block_h(d: &Detail, measure: &dyn crate::ui::machine::Measure) -> f32 {
    if d.tagline.trim().is_empty() {
        return 0.0;
    }
    motto_view(d, measure).measure_h(crate::ui::detail_layout::HERO_TEXT_W) + theme::space::SM
}

/// The synopsis accordion's own focus group: ONE element, the `MORE` mark under the prose. Its
/// own group rather than a slot on the action row, because it is not a control in that row: it
/// sits above it, in the copy column, and only exists while the blurb is cut.
///
/// **7, not 6.** It was 6, which is `extras::EXTRAS_GROUP`'s id: two groups answering to one id
/// made the engine's `find(|g| g.id == cur)` ambiguous, and `seat()` below had no branch for it at
/// all, so UP from the action row reseated on Play and the mark could not be reached by the D-pad
/// at any point (measured on the panel with `butaca-focus`, 2026-11-09). 5 belonged to the retired
/// About footer's group and is not reused.
pub(crate) const SYNOPSIS_GROUP: GroupId = GroupId(7);

/// The group of the page's own header discs (Home beside Back, Search and Settings ahead of the
/// clock). Its id is free above the section groups (0..10).
pub(crate) const HEADER_GROUP: GroupId = GroupId(11);

/// **A page-own header disc** (owner, #545: "añadir icono de inicio al lado y a la derecha
/// buscador, ajustes y hora"). The Back disc is the dispatcher's BACK group at `HEADER_CRUMB`;
/// these three are the page's own, hung in [`HEADER_GROUP`] so the remote reaches them with UP
/// from the hero and the pointer reaches them like the Back disc.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HeaderCtl {
    Home,
    Search,
    Settings,
}

impl HeaderCtl {
    const ALL: [Self; 3] = [Self::Home, Self::Search, Self::Settings];

    fn elem(self) -> u32 {
        match self {
            Self::Home => crate::screens::registry::HEADER_HOME,
            Self::Search => crate::screens::registry::HEADER_SEARCH,
            Self::Settings => crate::screens::registry::HEADER_SETTINGS,
        }
    }

    fn of_elem(elem: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.elem() == elem)
    }

    fn rect(self) -> Rect {
        match self {
            Self::Home => crate::ui::detail_layout::HOME_DISC,
            Self::Search => crate::ui::detail_layout::SEARCH_DISC,
            Self::Settings => crate::ui::detail_layout::SETTINGS_DISC,
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Home => 0,
            Self::Search => 1,
            Self::Settings => 2,
        }
    }

    fn icon(self) -> crate::ui::icons::Icon {
        match self {
            Self::Home => crate::ui::icons::Icon::Home,
            Self::Search => crate::ui::icons::Icon::Search,
            Self::Settings => crate::ui::icons::Icon::Settings,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Located {
    Hero(hero::HeroCtl),
    /// One of the page's own header discs (Home, Search, Settings).
    Header(HeaderCtl),
    Synopsis,
    /// A chip of the linked facts or the tags, by its element (see `table`).
    Link(u32),
    Season(usize),
    Episode(usize, episodes::Row),
    Related(usize),
    Collection(usize),
    CollectionHeading,
    Extras(usize),
    Cast(usize),
    GuestStars(usize),
    SeasonRail(usize),
}

impl Located {
    fn local_key(self) -> Option<u32> {
        match self {
            Self::Hero(control) => Some(control.elem()),
            Self::Header(control) => Some(control.elem()),
            Self::Synopsis => Some(hero::ELEM_SYNOPSIS_MORE),
            Self::Link(elem) => Some(elem),
            Self::Season(index) => season::elem(index),
            Self::Episode(index, row) => episodes::elem(index, row),
            Self::Related(index) => related::elem(index),
            Self::Collection(index) => collection::elem(index),
            Self::CollectionHeading => Some(collection::HEADING_ELEM),
            Self::Extras(index) => extras::elem(index),
            Self::Cast(index) => cast::elem(index),
            Self::GuestStars(index) => guest_stars::elem(index),
            Self::SeasonRail(index) => season_rail::elem(index),
        }
    }
    fn section(self) -> i32 {
        match self {
            Self::Hero(_) | Self::Synopsis | Self::Link(_) | Self::Header(_) => 0,
            Self::Season(_) => 1,
            Self::Episode(_, _) => 2,
            Self::Related(_) => 3,
            Self::Collection(_) | Self::CollectionHeading => 8,
            Self::Extras(_) => 6,
            Self::Cast(_) => 4,
            Self::GuestStars(_) => 5,
            Self::SeasonRail(_) => 7,
        }
    }

    fn group(self) -> GroupId {
        match self {
            Self::Hero(_) => hero::HERO_GROUP,
            Self::Header(_) => HEADER_GROUP,
            Self::Synopsis => SYNOPSIS_GROUP,
            Self::Link(elem) => table::group_of(elem),
            Self::Season(_) => season::SEASON_GROUP,
            Self::Episode(_, _) => episodes::EPISODES_GROUP,
            Self::Related(_) => related::RELATED_GROUP,
            Self::Collection(_) => collection::COLLECTION_GROUP,
            Self::CollectionHeading => collection::HEADING_GROUP,
            Self::Extras(_) => extras::EXTRAS_GROUP,
            Self::Cast(_) => cast::CAST_GROUP,
            Self::GuestStars(_) => guest_stars::GUEST_STARS_GROUP,
            Self::SeasonRail(_) => season_rail::SEASON_RAIL_GROUP,
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Hero(c) => c.elem() as usize,
            Self::Header(c) => c.index(),
            Self::Synopsis | Self::Link(_) | Self::CollectionHeading => 0,
            Self::Collection(i) | Self::Season(i) | Self::Episode(i, _) | Self::Related(i) | Self::Extras(i) | Self::Cast(i)
            | Self::GuestStars(i) | Self::SeasonRail(i) => i,
        }
    }
}

impl LogicalState for DetailScreen {
    fn write(&self, w: &mut Canon) {
        debug_assert!(!SHAPE.is_empty());
        w.bool(self.return_pending).u32(self.next_elem).seq(self.keys.len());
        for key in &self.keys { key.identity.write(w); w.u32(key.elem); }
        w.u32(u32::from(self.sid.raw())).str(&self.rk);
        match self.pending_season {
            Some(index) => {
                w.bool(true).u32(index as u32);
            }
            None => {
                w.bool(false).u32(0);
            }
        }
        w.f32(self.season_settle);
        w.u32(match self.refresh {
            DetailRefreshPhase::None => 0,
            DetailRefreshPhase::Deferred => 1,
            DetailRefreshPhase::Requested => 2,
        });
        match &self.restore_intent {
            Some(intent) => {
                w.bool(true)
                    .u32(intent.spot.section as u32)
                    .u32(intent.spot.col as u32)
                    .bool(intent.spot.ep_text);
                for col in intent.spot.saved_col {
                    w.u32(col as u32);
                }
                match intent.spot.season {
                    Some(number) => {
                        w.bool(true).u64(number as u64);
                    }
                    None => {
                        w.bool(false).u64(0);
                    }
                }
                match &intent.episode {
                    Some(rk) => {
                        w.bool(true).str(rk);
                    }
                    None => {
                        w.bool(false).str("");
                    }
                }
                w.bool(intent.season_requested);
            }
            None => {
                w.bool(false);
            }
        }
        // **No panel byte at all any more.** All three of this page's panels are `ModalStack`
        // surfaces since phase 10, so which one is up — its argument, its `Phase` and its own
        // instance's hash — is written by `Navigation::write` for the whole tree, and a second
        // record here would be two producers of one fact (§16.2). The `about_panel_open:u8` this
        // line held was the last of them, kept explicitly so its retirement would be one deletion.
    }

    fn probe(&self, out: &mut String) {
        out.push_str(&format!(
            "detail sid={} pending_season={} settle_us={} restore={} restore_season_sent={} refresh={:?}",
            self.sid.raw(),
            self.pending_season
                .map(|index| index.to_string())
                .unwrap_or_else(|| "-".into()),
            (self.season_settle * 1_000_000.0).round() as u64,
            self.restore_intent.is_some(),
            // No `panel=` field: every surface names itself through `Screen::name` (the
            // heartbeat's `overlay=` and `Dispatcher::top_surface_name`), and this page owns the
            // phase of none of them.
            self.restore_intent
                .as_ref()
                .is_some_and(|intent| intent.season_requested),
            self.refresh,
        ));
    }
}

impl DetailScreen {
    fn reveal_focus(&mut self, focus: Option<FocusKey<u32>>, measure: &dyn crate::ui::machine::Measure, meta: crate::metadata::MetadataView<'_>) {
        if self.return_waiting(meta) { return; }
        let Some(located) = focus.filter(|key| key.entry == self.entry).and_then(|key| self.locate(key.elem, meta)) else { return };
        let Some(detail) = self.detail(meta) else { return };
        self.scroll_target = if let Located::Link(elem) = located {
            // The hero rests at the top; a chip past the safe foot (a long synopsis pushes the
            // facts down, and the tags sit under the poster) brings the page up just enough.
            let foot = self.links(meta, measure).chip(elem).map_or(0.0, |c| c.rect.y + c.rect.h);
            (foot + crate::ui::consts::MARGIN_Y - crate::ui::consts::SCR_H).max(0.0)
        } else if located.section() == 0 { 0.0 } else {
            // An episode reveals its own ROW, not just the section top: the list is vertical now
            // (issue #498), so walking up/down must keep the focused row in view. The season COLUMN
            // (issue #449) is the same shape: reveal the focused CARD, not merely the column's top.
            let top = match located {
                Located::Episode(i, _) => {
                    self.section_top_settled(2, detail, measure) + episodes::row_y(i)
                }
                Located::Season(i) => self
                    .season_metrics
                    .rect(i, self.section_top_settled(1, detail, measure))
                    .map(|r| r.y)
                    .unwrap_or_else(|| self.section_top_settled(1, detail, measure)),
                _ => self.section_top_settled(located.section(), detail, measure),
            };
            let want = (top - crate::ui::detail_layout::TOP_MARGIN).max(0.0);
            // **The scroll ends with the document** (owner, #545: "terminar scroll con último
            // capítulo"): the last row never rides above the foot. `end` is the settled content
            // foot, trailing gap included, so at the clamp the last section keeps that gap of air
            // under it instead of the page scrolling past the end into empty ground.
            let foot = self.ensure_layout(detail, measure).end;
            let max = (foot - crate::ui::consts::SCR_H).max(0.0);
            want.min(max)
        };
    }

    fn return_waiting(&self, meta: crate::metadata::MetadataView<'_>) -> bool {
        self.return_pending && self.restore_intent.as_ref().is_some_and(|intent| {
            self.refresh != DetailRefreshPhase::None || self.detail(meta).is_none()
                || season::restore_step(self.detail(meta), intent.spot.season,
                intent.season_requested, meta.season_loading()) != season::RestoreStep::Ready
        })
    }

    fn pump_restore<H: crate::screens::registry::MetadataLike>(
        &mut self,
        meta: crate::metadata::MetadataView<'_>,
        fx: &mut Effects<'_, H>,
    ) {
        // Consume terminal reconciliation even after directional input cancelled restoration.
        match (self.refresh, meta.detail_request_status(self.sid, &self.rk)) {
            (DetailRefreshPhase::Deferred, _) | (DetailRefreshPhase::Requested, None | Some(true)) => return,
            (DetailRefreshPhase::Requested, Some(false)) => {
                // T2: a bare `Some(false)` has no identity — it may be a stale terminal for an
                // OLDER request at this same (sid, rk) that predates the admission of the
                // request this promotion queued. Only retire once the store's generation counter
                // has moved past what existed when `refresh` was promoted to `Requested`.
                if meta.detail_generation() > self.refresh_gen {
                    self.refresh = DetailRefreshPhase::None;
                }
            }
            (DetailRefreshPhase::None, _) => {}
        }
        if self.detail(meta).is_none() && meta.detail_request_status(self.sid, &self.rk) == Some(false) {
            self.restore_intent = None;
            self.return_pending = false;
            return;
        }
        let Some(d) = self.detail(meta) else { return };
        let step = self
            .restore_intent
            .as_ref()
            .map(|intent| {
                season::restore_step(
                    Some(d),
                    intent.spot.season,
                    intent.season_requested,
                    meta.season_loading(),
                )
            })
            .unwrap_or(season::RestoreStep::Ready);
        match step {
            season::RestoreStep::Request(index) => {
                if let Some(intent) = self.restore_intent.as_mut() {
                    intent.season_requested = true;
                }
                fx.push(Fx::App(AppFx::Store(
                    StoreId::Metadata,
                    StoreCmd::Metadata(MetadataCmd::LoadSeason(index)),
                )));
            }
            season::RestoreStep::Retire => {
                self.restore_intent = None;
                self.return_pending = false;
            }
            season::RestoreStep::Wait | season::RestoreStep::Ready => {}
        }
    }

    fn tick<H: ContentLike + crate::screens::registry::MetadataLike>(&mut self, t: Tick, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        let meta = H::metadata(cx);
        self.spot_facts = SpotFacts::of(self, meta);
        self.layout.set(None);
        let dt = t.dt();
        self.pump_restore(meta, fx);
        let d = self.detail(meta);
        let loaded = d.is_some();
        if let Some(d) = d {
            self.season_metrics.update(d, cx.measure);
        }

        let focused = cx
            .focus
            .current
            .filter(|k| k.entry == self.entry)
            .and_then(|k| self.locate(k.elem, meta));
        let hero_set = self.hero_set(meta);
        let hero_index = match focused {
            Some(Located::Hero(c)) => hero::index_of(hero_set, c),
            _ => None,
        };
        self.ctl_pop.step(hero_index, dt);
        let named = match focused {
            Some(Located::Hero(c)) => {
                self.knows(c, meta)
                    && hero::disc_verb(c, self.named_show(meta), hero_set.favorite == Some(true)).is_some()
            }
            _ => false,
        };
        self.disc_verb_a
            .step(f32::from(named), hero::K_DISC_VERB, dt);

        let episode_focus = match focused {
            Some(Located::Episode(i, episodes::Row::Still)) => Some(i),
            _ => None,
        };
        for (i, spring) in self.episode_scale.iter_mut().enumerate() {
            spring.step(
                if episode_focus == Some(i) {
                    crate::ui::widgets::CARD_FOCUS_SCALE
                } else {
                    1.0
                },
                300.0,
                dt,
            );
        }

        if let Some(d) = d {
            let related_focus = match focused {
                Some(Located::Related(i)) => Some(i),
                _ => None,
            };
            self.related
                .update(d.related.len(), related_focus, &related::STYLE, dt);
            let collection_focus = match focused {
                Some(Located::Collection(i)) => Some(i),
                _ => None,
            };
            self.collection
                .update(collection::len(d), collection_focus, &RowStyle::EPISODE, dt);
            let extras_focus = match focused {
                Some(Located::Extras(i)) => Some(i),
                _ => None,
            };
            self.extras
                .update(extras::len(d), extras_focus, &RowStyle::EPISODE, dt);
            let cast_focus = match focused {
                Some(Located::Cast(i)) => Some(i),
                _ => None,
            };
            self.cast
                .update(d.credits_len(), cast_focus, &RowStyle::CAST, dt);
            let guest_focus = match focused {
                Some(Located::GuestStars(i)) => Some(i),
                _ => None,
            };
            self.guest_stars
                .update(d.guest_stars.len(), guest_focus, &RowStyle::CAST, dt);
            let rail_focus = match focused {
                Some(Located::SeasonRail(i)) => Some(i),
                _ => None,
            };
            self.season_rail
                .update(d.sibling_episodes.len(), rail_focus, &RowStyle::EPISODE, dt);

            // The episode list is VERTICAL now (issue #498): its rows ride the page's own scroll,
            // so `reveal_focus` keeps the focused row in view and `episode_scroll` stays parked at 0.
            // The season COLUMN (issue #449) rides the same page scroll and needs no strip scroll.
            self.episode_scroll.step(0.0, K_STRIP_SCROLL, dt);
            let target = if d.has_blur && crate::route::blurred_backdrop() {
                AmbientWash::blue_keyed(d.blur, [AmbientWash::GROUND_W; 4])
            } else {
                AmbientWash::blue([AmbientWash::GROUND_W; 4])
            };
            self.ground.step(target, AmbientWash::K, dt);
        }

        self.scroll.step(self.scroll_target, K_SCROLL, dt);

        if self.pending_season.is_some() {
            // Spelled as an assignment, not `+= dt`: bit-for-bit identical arithmetic to the
            // pre-D4 accumulator, deliberately UNCHANGED — `season_settle` is HASHED
            // `LogicalState` (`SHAPE`'s `season_settle:f32`), and a `motion::Ramp`'s absolute-
            // `Tick.ms` math computes the same real quantity through a different float operation
            // sequence that measurably diverges the hash (verified against the committed replay
            // fixtures). What WAS a real bug — this dwell timer never reported `Motion` — is
            // fixed by the explicit `note` below, with no change to the number itself.
            // The helper is the add plus the Motion note. It stays a raw f32 so the hashed
            // sequence does not drift. See `ui/dwell.rs`.
            crate::ui::dwell::accumulate(&mut self.season_settle, dt, &mut |event| {
                fx.note(event);
            });
            if self.season_settle >= season::SETTLE_S {
                let index = self.pending_season.take().unwrap_or(0);
                self.season_settle = 0.0;
                if self
                    .detail(meta)
                    .is_some_and(|d| d.cur_season != index && index < d.seasons.len())
                {
                    fx.push(Fx::App(AppFx::Store(
                        StoreId::Metadata,
                        StoreCmd::Metadata(MetadataCmd::LoadSeason(index)),
                    )));
                }
            }
        }

        let moving = self.scroll.vel.abs() > 0.01
            || self.episode_scroll.vel.abs() > 0.01
            || self.disc_verb_a.vel.abs() > 0.01;
        if !meta.detail_loading()
            && !meta.season_loading()
            && focused.is_some_and(|located| self.return_pending && !self.return_waiting(meta) || self.restore_target_matches(located, meta))
        {
            self.restore_intent = None;
            self.return_pending = false;
        }
        if !loaded {
            self.spin_ms = self.spin_phase.advance(t, &mut fx.present());
        }
        if moving || meta.season_loading() {
            fx.note(PresentEvent::Motion);
        }
        self.preview_tick(t.ms, dt, focused, fx, meta);
    }

    fn preview_tick<H: ContentLike>(
        &mut self,
        now: u32,
        dt: f32,
        focused: Option<Located>,
        fx: &mut Effects<'_, H>,
        meta: crate::metadata::MetadataView<'_>,
    ) {
        let hero = matches!(focused, Some(Located::Hero(_)));
        let view = crate::player::preview::view();
        let scrolled_off = self.scroll.pos >= crate::player::preview::COVER_SCROLL;
        // "Is the viewer still actively engaged with this hero" — shared by the abandon trigger,
        // `can_dwell` and the natural-completion check below, which all used to repeat this same
        // two-term condition independently (eng review, `docs/trailer-ux-plan.md` §8.2 issue 2A).
        let hero_active = hero && !scrolled_off;
        if crate::player::preview::occupies() && !hero_active && !self.preview_promoted {
            self.preview_dwell = 0.0;
            self.content(fx, ContentReq::PreviewStop);
        }
        // Natural-completion detection for play-once suppression (`docs/trailer-ux-plan.md` §8.2).
        // `preview_completed_naturally` is a pure function precisely so it is unit-testable
        // without driving the live, process-wide `player::preview` singleton (the original plan's
        // §5 rejected a live-Machine integration test for exactly the fragility that would bring —
        // session-file coupling and shared global state — and this extraction gets the same
        // regression coverage without either). Must read `self.preview_promoted`'s value from the
        // END of last tick — i.e. BEFORE this tick's own clear further down — which is exactly "was
        // full-trailer mode active". While promoted, the abandon trigger above can never fire (it
        // requires `!preview_promoted`), so ANY picture-loss while promoted can only be natural EOS
        // or an item swap underneath, and `preview_started_for`'s captured-at-start key (set in
        // `request_preview`) makes even that swap case attribute to the right item rather than
        // whatever is current by the time EOS is observed here.
        if preview_completed_naturally(self.preview_had_picture, view.picture, self.preview_promoted, hero_active) {
            if let Some(started_for) = self.preview_started_for.take() {
                self.preview_played_for = Some(started_for);
            }
        }
        self.preview_had_picture = view.picture;
        let blocked = crate::player::preview::blocked(self.sid, &self.preview_cache_rk(meta));
        let already_played = preview_already_played(self.preview_played_for.as_deref(), &self.preview_cache_rk(meta));
        let can_dwell = hero_active
            && !self.preview_promoted
            && !view.playing
            && !crate::player::preview::occupies()
            && !already_played
            && !blocked;
        if can_dwell {
            crate::ui::dwell::accumulate(&mut self.preview_dwell, dt, &mut |event| {
                fx.note(event);
            });
            if self.preview_dwell >= crate::player::preview::DWELL_S {
                self.preview_dwell = 0.0;
                self.request_preview(fx, meta);
            }
        } else if !view.playing {
            self.preview_dwell = 0.0;
        }
        let full_trailer = self.preview_promoted && view.picture;
        let chrome_target = if full_trailer { 0.0 } else { 1.0 };
        // Synopsis stays through background autoplay and only fades once full-trailer mode takes
        // the whole page off the screen.
        let synopsis_target = if full_trailer { 0.0 } else { 1.0 };
        // The scrim/wedge strength: `view.field` normally (1.0 idle, `PREVIEW_FIELD` once a
        // picture is up, protecting the logo+synopsis), and NOTHING in full-trailer mode — the
        // page keeps no ink up there to protect, and the trailer's own transport brings the only
        // scrim the state needs (`player_hud::draw_scrim`, at the bottom, under the playbar).
        let field_target = if full_trailer { 0.0 } else { view.field };
        // The bottom base scrim goes with it, for the same reason
        // (`docs/trailer-ux-plan.md` §8.3).
        let base_scrim_target = if full_trailer { 0.0 } else { 1.0 };
        // The scrub gesture's own per-frame stepping: the accelerating hold-ramp advance plus its
        // lost-keyup safety net (`step_scrub_hold`), and the tap-commit debounce
        // (`step_tap_commit`) that lets a rapid burst of taps coalesce into one seek. Either can
        // hand back a commit target on any given tick, which reaches `player::preview::seek`
        // through `ContentReq::PreviewSeek` — never `route::request_seek`'s user-intent
        // bookkeeping, per the watch-state promise `player/preview.rs`'s module doc restates.
        if let Some(target_ns) = self.trailer_ctl.step_scrub_hold(now, crate::player::duration_ns()) {
            self.content(fx, ContentReq::PreviewSeek(target_ns));
        }
        if let Some(target_ns) = self.trailer_ctl.step_tap_commit(now) {
            self.content(fx, ContentReq::PreviewSeek(target_ns));
        }
        // The transport's own timers and fades, and the UP hint's. `update` reports its motion the
        // same way the `ease` block below does — a visible transport over a running trailer is a
        // moving clock every frame, and a hidden one goes quiet.
        if self.trailer_ctl.update(
            now,
            dt,
            full_trailer,
            crate::player::preview::paused(),
            trailer::hint_shown(view.picture, self.preview_promoted, hero_active),
        ) {
            fx.note(PresentEvent::Motion);
        }
        if ease(&mut self.preview_art, view.art, dt)
            | ease(&mut self.preview_prose, view.prose, dt)
            | ease(&mut self.preview_synopsis, synopsis_target, dt)
            | ease(&mut self.preview_chrome, chrome_target, dt)
            | ease(&mut self.preview_field, field_target, dt)
            | ease(&mut self.preview_base_scrim, base_scrim_target, dt)
        {
            fx.note(PresentEvent::Motion);
        }
        // Collapsed to the top-left compact spot for the whole time a picture is up (background
        // AND full-trailer alike — full-trailer fades the logo's alpha via `chrome`, from wherever
        // this transform already left it, rather than animating it back toward the hero position
        // while also fading). `Spring::step` reports its own motion to `ui::idle` — no `fx.note`
        // needed here, unlike the linear `ease()` scalars above.
        self.preview_logo
            .step(f32::from(view.picture), crate::ui::consts::K_SCALE, dt);
        if !view.picture {
            self.preview_promoted = false;
            // A refused/failed seek (or the item swapping under a live gesture) can drop the
            // picture out from under an in-flight scrub; leaving it armed would fire a stale
            // `PreviewSeek` at whatever session starts next.
            self.trailer_ctl.cancel_scrub();
        }
    }

    /// The item's currently playable trailer, if it has one — the ONE resolution both
    /// `request_preview` (what to actually start) and `preview_cache_rk` (what key the started
    /// session's facts get recorded under) must agree on, or the negative-fact cache writes under
    /// one rk and reads under another and never actually blocks a known-bad trailer.
    fn preview_extra<'a>(&self, meta: crate::metadata::MetadataView<'a>) -> Option<&'a Extra> {
        self.detail(meta).and_then(|d| d.trailer()).filter(|e| e.playable())
    }

    /// The rk `player::preview`'s cache/breaker keys THIS item's facts on — the extra's own rk
    /// when a trailer exists (matching `note_refused_direct`'s `route::cur_rk(ps)`, which is set
    /// from that same extra's rk once the Load starts), else `self.rk` (matching `note_no_extra`,
    /// which fires before any extra-specific session exists). `preview_tick`'s dwell gate must
    /// check `blocked` against this, not `self.rk` unconditionally, or a refused trailer's cache
    /// entry is written under a key nothing ever looks up again.
    fn preview_cache_rk(&self, meta: crate::metadata::MetadataView<'_>) -> String {
        self.preview_extra(meta).map(|e| e.rk.clone()).unwrap_or_else(|| self.rk.clone())
    }

    fn request_preview<H: ContentLike>(&mut self, fx: &mut Effects<'_, H>, meta: crate::metadata::MetadataView<'_>) {
        self.preview_started_for = Some(self.preview_cache_rk(meta));
        let extra = self.preview_extra(meta);
        let (rk, part, vcodec, acodec, title) = match extra {
            Some(e) => (
                e.rk.clone(),
                e.part.clone(),
                e.vcodec.clone(),
                e.acodec.clone(),
                e.title.clone(),
            ),
            None => (self.rk.clone(), String::new(), String::new(), String::new(), String::new()),
        };
        self.content(
            fx,
            ContentReq::PreviewStart {
                // Normalized the same way every other play path in this file resolves the
                // server (mod.rs's hero/related/extras presses): `item_sid` falls back to the
                // browsed surface whenever `self.sid` is still `ServerId::UNSET`.
                sid: crate::route::item_sid(self.sid),
                rk,
                part,
                vcodec,
                acodec,
                title,
            },
        );
    }

    /// Is full-trailer mode (UP-promoted, trailer picture up) running right now? The one
    /// predicate every site that enumerates or resolves hero focus must agree on — `groups` (via
    /// [`hero::visible_ctls`]) for the row's extent, `reconcile`/`valid` for what is FOCUSABLE,
    /// `record_stops` for what is pointer-reachable, and the input arm for who owns the keys.
    /// `draw_buttons` deliberately does NOT gate on this: it draws every hero control regardless
    /// and lets the eased `preview_chrome` alpha (set from this same predicate in `preview_tick`)
    /// fade the row, so a control losing focus does not also lose its paint on the same frame.
    /// Computed fresh rather than cached: reading
    /// `crate::player::preview::view()` live means a frame where `preview_promoted` is still true
    /// but the machine has already dropped `picture` (EOS/failure) self-corrects immediately,
    /// rather than depending on `preview_tick` having already cleared the flag this same frame.
    fn full_trailer(&self) -> bool {
        self.preview_promoted && crate::player::preview::view().picture
    }

    /// Un-promotes full-trailer mode if it was active — shared by the BACK and DOWN key arms and
    /// by the mode's own key ladder ([`Self::trailer_act`]), so the collapse itself has exactly one
    /// body. Returns whether it fired, so a caller can decide whether to also consume the key.
    fn collapse_full_trailer<H: ContentLike>(&mut self, fx: &mut Effects<'_, H>) -> bool {
        if !self.preview_promoted {
            return false;
        }
        self.preview_promoted = false;
        // The transport goes with the mode, and a trailer PAUSED from it is resumed on the way
        // out: background autoplay has no control that could ever start it again, so leaving the
        // pause behind would strand a frozen picture under the restored chrome.
        self.trailer_ctl.dismiss();
        if crate::player::preview::paused() {
            self.content(fx, ContentReq::PreviewTransport(Some(true)));
        }
        fx.invalidate(Provenance::Input);
        true
    }

    /// Perform one full-trailer key ([`trailer::trailer_key`]'s answer). The mapping is pure and
    /// tested there; what is here is the effect each one has on this page.
    ///
    /// **`Scrub` is the one variant this acts on for every edge**, not just `Down`: `Down` hops
    /// the fixed step, `Repeat` engages the hold ramp, and `Up` commits — the same three-edge
    /// ladder `screens::player::input::Scrub` drives, ported onto `trailer_ctl` because the
    /// `sibling` dependency gate (`ci/check-deps.sh`) forbids `screens::detail` from naming
    /// `crate::screens::player` at all. A commit is routed through `ContentReq::PreviewSeek`,
    /// which reaches `player::preview::seek` — never `PlayerReq::SeekTo`/`request_seek`, which
    /// would write user-seek intent and a report trace generation a preview does not have (see
    /// `ContentReq::PreviewSeek`'s own doc). Every other variant still only answers `Down`, exactly
    /// as before `Scrub` existed.
    fn trailer_act<H: ContentLike>(
        &mut self,
        act: trailer::TrailerKey,
        edge: Edge,
        now: u32,
        fx: &mut Effects<'_, H>,
    ) {
        use trailer::TrailerKey;
        if let TrailerKey::Scrub(fwd) = act {
            let commit = match edge {
                Edge::Down => {
                    self.trailer_ctl.scrub_fresh(
                        fwd,
                        now,
                        crate::player::duration_ns(),
                        crate::player::playpos_ns(),
                    );
                    None
                }
                Edge::Repeat => {
                    self.trailer_ctl.scrub_repeat(now);
                    None
                }
                Edge::Up => self.trailer_ctl.scrub_release(now),
            };
            if let Some(target_ns) = commit {
                self.content(fx, ContentReq::PreviewSeek(target_ns));
            }
            self.trailer_ctl.reveal();
            fx.invalidate(Provenance::Input);
            return;
        }
        if edge != Edge::Down {
            return;
        }
        match act {
            // Both collapse keys go through the one collapse body, exactly as the BACK/DOWN arms
            // do outside the mode.
            TrailerKey::Collapse => {
                self.collapse_full_trailer(fx);
                return;
            }
            TrailerKey::Toggle => self.content(fx, ContentReq::PreviewTransport(None)),
            TrailerKey::Play => self.content(fx, ContentReq::PreviewTransport(Some(true))),
            TrailerKey::Pause => self.content(fx, ContentReq::PreviewTransport(Some(false))),
            TrailerKey::Reveal => {}
            TrailerKey::Scrub(_) => unreachable!("handled above, on every edge"),
        }
        // Any key the mode kept puts the controls back on screen for a fresh linger — the player
        // HUD's rule, and the reason LEFT/RIGHT are worth consuming at all.
        self.trailer_ctl.reveal();
        fx.invalidate(Provenance::Input);
    }

    /// BACK's second stage, after `collapse_full_trailer`: while a trailer is autoplaying in the
    /// background (picture up, not promoted), BACK stops the preview so `preview_tick` animates
    /// the logo, identity line and ratings back to their normal resting position — staying on the
    /// page rather than leaving it. A second BACK press, with no preview left to collapse, falls
    /// through to the ordinary `ContentReq::Back` navigation below. Returns whether it fired.
    fn collapse_background_preview<H: ContentLike>(&mut self, fx: &mut Effects<'_, H>) -> bool {
        if !crate::player::preview::view().picture {
            return false;
        }
        self.preview_dwell = 0.0;
        self.content(fx, ContentReq::PreviewStop);
        true
    }

    /// How far into the item the Play control's resume point is, in ms — 0 when there is none. The
    /// Play disc widens to carry the elapsed minutes when there is.
    /// What the Play capsule says, asked ONCE per pass: the measuring path and the drawing path
    /// both call this, so the capsule cannot be a different width from the string inside it.
    fn play_label(&self, meta: crate::metadata::MetadataView<'_>) -> String {
        self.detail(meta).map_or_else(|| self.opening.label.clone(), hero::play_label)
    }

    fn hero_set(&self, meta: crate::metadata::MetadataView<'_>) -> hero::HeroSet {
        let set = self.detail(meta).map_or(self.opening.set, hero::hero_set);
        hero::HeroSet { alt: self.alt_available(meta), ..set }
    }

    /// Whether the row can say what state `ctl` is in: the landed item always can.
    fn knows(&self, ctl: hero::HeroCtl, meta: crate::metadata::MetadataView<'_>) -> bool {
        self.detail(meta).is_some() || self.opening.knows(ctl)
    }

    /// **Is a second pinned source holding THIS page's item?** — the *Also available* pill's gate,
    /// answered by the page from the store, never by asking whether the panel exists.
    ///
    /// It is a derived read rather than a cached field on purpose: one owner. The addressed store
    /// (`metadata::alt_available`) is where the answer lives, a landing raises `StoreChanged` and
    /// the next layout pass simply asks again — where a copy of the bit here would be a second
    /// thing to keep in step with the same landing, and the failure mode of that (a hero row with
    /// four controls' worth of geometry and three drawn) is exactly the class of bug this
    /// publication exists to remove.
    pub(crate) fn alt_available(&self, meta: crate::metadata::MetadataView<'_>) -> bool {
        meta.alt_available(self.sid, &self.rk)
    }

    /// **Is there a file for the *Track information* sheet to describe?** — the Languages column's
    /// press gate, and the page's own answer about the page's own item.
    ///
    fn named_show(&self, meta: crate::metadata::MetadataView<'_>) -> bool {
        self.detail(meta).map_or(self.opening.names_show, hero::watch_names_show)
    }

    fn activate<H: ContentLike + crate::screens::registry::MetadataLike>(&mut self, elem: u32, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        // **A shared-bar element is the bar's press, whatever delivered it.** The pointer answers
        // it through `ScreenEvent::Activate` directly; the remote's OK commits a `PressCommit`,
        // which lands in this function via the current focus. Without this arm an OK on a pill
        // from the couch asked the page's own locator about an element it has never had, and the
        // press died (`LoopReq` never emitted) — found on the simulator, 2026-12-06.
        if elem >= crate::ui::dispatch::STRIP_BASE {
            if let Some(req) = crate::screens::registry::chrome_element_request(elem) {
                fx.push(Fx::App(AppFx::Loop(req)));
            }
            return;
        }
        let meta = H::metadata(cx);
        let local = self.locate(elem, meta).and_then(Located::local_key).unwrap_or(elem);
        match self.locate(elem, meta) {
            Some(Located::Hero(ctl)) => self.activate_hero(ctl, cx, fx, meta),
            Some(Located::Link(elem)) => {
                if let Some(arg) = self.detail(meta).and_then(|d| table::target(d, elem)) {
                    self.content(fx, ContentReq::Push(arg));
                }
            }
            // The accordion is one-way: the press opens the whole blurb and the mark leaves with
            // it, so there is no second state to word or to return to.
            Some(Located::Synopsis) => {
                self.synopsis_open = true;
                fx.invalidate(Provenance::Input);
            }
            Some(Located::Season(i)) => {
                // A direct press skips the dwell entirely — pre-loading `season_settle` past the
                // threshold fires on the very NEXT `tick` rather than after a full `SETTLE_S`.
                self.pending_season = Some(i);
                self.season_settle = season::SETTLE_S;
            }
            Some(Located::Episode(_, _)) => {
                let action = self
                    .detail(meta)
                    .map(|d| episodes::action(d, local, meta.season_loading()))
                    .unwrap_or(episodes::Action::None);
                match action {
                    episodes::Action::Play(i) => {
                        self.play_episode_at(i, false, fx, meta);
                    }
                    episodes::Action::OpenDetail(sid, rk) => {
                        self.content(fx, ContentReq::Push(ContentArg::Detail { sid, rk }))
                    }
                    episodes::Action::None => {}
                }
            }
            Some(Located::Related(_)) => {
                let action = self
                    .detail(meta)
                    .map(|d| related::action(d, local))
                    .unwrap_or(related::Action::None);
                if let related::Action::OpenDetail(sid, rk) = action {
                    self.content(fx, ContentReq::Push(ContentArg::Detail { sid, rk }));
                }
            }
            Some(Located::Collection(_)) => {
                let action = self
                    .detail(meta)
                    .map(|d| collection::action(d, local))
                    .unwrap_or(related::Action::None);
                if let related::Action::OpenDetail(sid, rk) = action {
                    self.content(fx, ContentReq::Push(ContentArg::Detail { sid, rk }));
                }
            }
            Some(Located::CollectionHeading) => {
                if let Some(target) = self.detail(meta).and_then(collection::target) {
                    self.content(fx, ContentReq::Push(target));
                }
            }
            Some(Located::Extras(_)) => {
                let Some(d) = self.detail(meta) else { return };
                let Some(play) = extras::play(d, local) else { return };
                self.content(fx, ContentReq::Play { play, resume_ns: 0, tracks: crate::route::StartTracks::NONE });
            }
            Some(Located::Cast(_)) => {
                let action = self
                    .detail(meta)
                    .map(|d| cast::action(d, local))
                    .unwrap_or(cast::Action::None);
                if let cast::Action::OpenPerson {
                    sid,
                    key,
                    guid,
                    name,
                    thumb,
                } = action
                {
                    self.content(
                        fx,
                        ContentReq::Push(ContentArg::Person {
                            sid,
                            key,
                            guid,
                            name,
                            thumb,
                        }),
                    );
                }
            }
            Some(Located::GuestStars(_)) => {
                let action = self
                    .detail(meta)
                    .map(|d| guest_stars::action(d, local))
                    .unwrap_or(cast::Action::None);
                if let cast::Action::OpenPerson {
                    sid,
                    key,
                    guid,
                    name,
                    thumb,
                } = action
                {
                    self.content(
                        fx,
                        ContentReq::Push(ContentArg::Person {
                            sid,
                            key,
                            guid,
                            name,
                            thumb,
                        }),
                    );
                }
            }
            Some(Located::SeasonRail(_)) => {
                let action = self
                    .detail(meta)
                    .map(|d| season_rail::action(d, local))
                    .unwrap_or(season_rail::Action::None);
                if let season_rail::Action::OpenDetail(sid, rk) = action {
                    self.content(fx, ContentReq::Push(ContentArg::Detail { sid, rk }));
                }
            }
            _ => {}
        }
        fx.invalidate(Provenance::Input);
    }

    fn activate_hero<H: ContentLike>(
        &mut self,
        ctl: hero::HeroCtl,
        cx: &Cx<'_, H>,
        fx: &mut Effects<'_, H>,
        meta: crate::metadata::MetadataView<'_>,
    ) {
        let measure = cx.measure;
        if self.detail(meta).is_none() && !ctl.is_watch() && ctl != hero::HeroCtl::Favorite {
            // Everything else needs the item: its file, its tracks, its pictures. The press is
            // kept rather than dropped, and it outranks the window a poster press asked for.
            self.preplay_on_land = false;
            self.press_on_land = Some(ctl);
            return;
        }
        match ctl {
            hero::HeroCtl::Play => {
                self.play_hero(false, fx, meta);
            }
            hero::HeroCtl::Restart => {
                self.play_hero(true, fx, meta);
            }
            hero::HeroCtl::Trailer => {
                // Do not touch `NowPlaying` here. Extra/Detail live in `current()`, and a
                // no-op (no playable extra) or a later `request_play` refusal must not wipe a
                // leftover episode descriptor. The Play drain installs the trailer card after
                // the session is accepted.
                let Some(d) = self.detail(meta) else { return };
                let Some((extra, title)) = hero::trailer_play(d) else { return };
                let play = PlayIntent::Item {
                    sid: crate::route::item_sid(d.sid),
                    rk: extra.rk.clone(),
                    part: extra.part.clone(),
                    vcodec: extra.vcodec.clone(),
                    acodec: extra.acodec.clone(),
                    title: title.to_string(),
                    context: crate::metadata::TRAILER_CONTEXT.into(),
                };
                self.content(fx, ContentReq::Play { play, resume_ns: 0, tracks: crate::route::StartTracks::NONE });
            }
            hero::HeroCtl::Alt | hero::HeroCtl::Version => {
                let versions = ctl == hero::HeroCtl::Version;
                let set = self.hero_set(meta);
                if let Some(i) = hero::index_of(set, ctl) {
                    let widths = hero::hero_widths(cx.measure, &self.play_label(meta));
                    let mut rect = hero::hero_btn_rect_at(set, i, self.hero_chain(measure, meta).btn_y, widths);
                    rect.y -= self.scroll.pos;
                    // The ANCHOR travels on the argument, bit for bit, so the surface places
                    // itself off the pill without the page or a static holding a `Rect` for it.
                    self.content(
                        fx,
                        ContentReq::Panel(ContentPanel::AltSources {
                            anchor: [rect.x, rect.y, rect.w, rect.h].map(f32::to_bits),
                            versions,
                        }),
                    );
                }
            }
            // **The two language discs** (the owner's pass): each opens the track picker under
            // itself, with the id the play would use today so the menu can check it.
            hero::HeroCtl::Audio | hero::HeroCtl::Subtitles => {
                let audio = ctl == hero::HeroCtl::Audio;
                let set = self.hero_set(meta);
                let Some(i) = hero::index_of(set, ctl) else { return };
                let widths = hero::hero_widths(cx.measure, &self.play_label(meta));
                let mut rect = hero::hero_btn_rect_at(set, i, self.hero_chain(measure, meta).btn_y, widths);
                rect.y -= self.scroll.pos;
                let chosen = if audio {
                    self.audio_sid.unwrap_or(0)
                } else {
                    self.sub_sid.unwrap_or(-1)
                };
                self.content(
                    fx,
                    ContentReq::Panel(ContentPanel::TrackPick {
                        audio,
                        chosen,
                        anchor: [rect.x, rect.y, rect.w, rect.h].map(f32::to_bits),
                    }),
                );
            }
            // **The artwork disc**: the provider pictures this item may wear instead of the one it
            // has. It opens the Edit-images grid anchored under itself, the same surface #369 built
            // for the pre-playback window's menu; the SERVER fetches the chosen picture.
            hero::HeroCtl::Artwork => {
                let set = self.hero_set(meta);
                let Some(i) = hero::index_of(set, ctl) else { return };
                let widths = hero::hero_widths(cx.measure, &self.play_label(meta));
                let mut rect = hero::hero_btn_rect_at(set, i, self.hero_chain(measure, meta).btn_y, widths);
                rect.y -= self.scroll.pos;
                self.content(
                    fx,
                    ContentReq::Panel(ContentPanel::Images {
                        anchor: [rect.x, rect.y, rect.w, rect.h].map(f32::to_bits),
                    }),
                );
            }
            hero::HeroCtl::Favorite => {
                if !self.knows(ctl, meta) {
                    return;
                }
                let on = self.hero_set(meta).favorite != Some(true);
                self.opening.set.favorite = Some(on);
                self.write_state(crate::viewstate::Write::Favorite(on), fx);
            }
            hero::HeroCtl::MarkWatched | hero::HeroCtl::MarkUnwatched => {
                if !self.knows(ctl, meta) {
                    return;
                }
                let on = ctl == hero::HeroCtl::MarkWatched;
                self.opening.press_watched(on);
                self.write_state(
                    if on { crate::viewstate::Write::Watched } else { crate::viewstate::Write::Unwatched },
                    fx,
                );
            }
        }
    }

    /// Write the item's state, asking for its record again once the server has answered.
    fn write_state<H: ContentLike>(&self, write: crate::viewstate::Write, fx: &mut Effects<'_, H>) {
        fx.push(Fx::App(AppFx::Store(
            StoreId::ViewState,
            StoreCmd::ViewState(ViewStateCmd::Request {
                sid: self.sid,
                rk: self.rk.clone(),
                write,
                detail: Some(crate::stores::viewstate::DetailRefresh {
                    sid: self.sid,
                    rk: self.rk.clone(),
                    keep: None,
                }),
            }),
        )));
    }

    /// Do the press that was waiting for the item. A fetch that failed forgets it: a retry minutes
    /// later must not start playing by itself.
    fn land_press<H: ContentLike + crate::screens::registry::MetadataLike>(
        &mut self,
        fx: &mut Effects<'_, H>,
        cx: &Cx<'_, H>,
        meta: crate::metadata::MetadataView<'_>,
    ) {
        if self.detail(meta).is_none() {
            if meta.detail_request_status(self.sid, &self.rk) == Some(false) {
                self.press_on_land = None;
            }
            return;
        }
        let Some(ctl) = self.press_on_land.take() else { return };
        if hero::index_of(self.hero_set(meta), ctl).is_some() {
            self.activate_hero(ctl, cx, fx, meta);
        }
    }

    /// **Arm the pre-playback window for a press that lands on this page** (issue #355): a film's
    /// poster asks for the page, the page fetches the item, and the window opens over it the moment
    /// that item lands, instead of the viewer having to find Play and then a second Play.
    ///
    /// What arms it is the PRESS, not the page (`AppMounter::poster_preplay`), so a press that
    /// already plays, a resume tile that promises to resume, a show, a season, an episode and a page
    /// that already holds its item all keep behaving exactly as they did.
    pub(crate) fn open_preplay_when_loaded(&mut self) {
        self.preplay_on_land = true;
    }

    /// Spend the arm: open the window over this page once its item is in the store.
    ///
    /// It stays armed while the store holds nothing for this item — a press that lands on a page
    /// whose fetch has not returned yet is still the press that asked for the window. It is spent
    /// on the FIRST item that arrives, whether or not a window can be opened for it, because an arm
    /// that outlived its press would open a window over a page the viewer reached another way.
    fn land_preplay<H: ContentLike + crate::screens::registry::MetadataLike>(
        &mut self,
        fx: &mut Effects<'_, H>,
        cx: &Cx<'_, H>,
        meta: crate::metadata::MetadataView<'_>,
    ) {
        if !self.preplay_on_land {
            return;
        }
        let Some(d) = self.detail(meta) else { return };
        // The store can be holding another item while this page waits (a neighbour's fetch landed
        // first): the arm is about THIS page's film, so it waits for its own.
        if d.sid != self.sid || d.rk != self.rk {
            return;
        }
        self.preplay_on_land = false;
        // A show's page plays its on-deck episode, which is not the item the page holds, so there is
        // no file to describe and no window to open.
        if d.is_show {
            return;
        }
        let set = self.hero_set(meta);
        let Some(i) = hero::index_of(set, hero::HeroCtl::Play) else { return };
        let widths = hero::hero_widths(cx.measure, &self.play_label(meta));
        let mut rect = hero::hero_btn_rect_at(set, i, self.hero_chain(cx.measure, meta).btn_y, widths);
        rect.y -= self.scroll.pos;
        self.content(
            fx,
            ContentReq::Panel(ContentPanel::PrePlay {
                anchor: [rect.x, rect.y, rect.w, rect.h].map(f32::to_bits),
                // The page's own answers travel with the panel, so the window opens stating what
                // this press would play instead of an empty choice.
                audio_sid: self.audio_sid.unwrap_or(0),
                sub_sid: self.sub_sid.unwrap_or(-1),
            }),
        );
    }

    fn play_hero<H: ContentLike>(&mut self, from_start: bool, fx: &mut Effects<'_, H>, meta: crate::metadata::MetadataView<'_>) -> bool {
        let Some(d) = self.detail(meta) else { return false };
        if d.is_show {
            let i = hero::hero_episode(d).and_then(|ep| {
                d.episodes
                    .iter()
                    .position(|candidate| candidate.rk == ep.rk)
            });
            match i {
                Some(i) => self.play_episode_at(i, from_start, fx, meta),
                None => self.play_episode_value(
                    hero::hero_episode(d).or_else(|| d.episodes.first()),
                    d,
                    from_start,
                    fx,
                ),
            }
        } else {
            let play = self.selected().map_or_else(
                || PlayIntent::Item {
                    sid: crate::route::item_sid(d.sid),
                    rk: d.rk.clone(),
                    part: d.part.clone(),
                    vcodec: d.vcodec.clone(),
                    acodec: d.acodec.clone(),
                    title: d.title.clone(),
                    context: String::new(),
                },
                |m| PlayIntent::Movie(m.clone()),
            );
            let resume_ns = play_resume_ns(from_start, d.resume_ms, d.dur_ms);
            // **The hero's two discs decided this**, if they were used at all: `None` on either
            // half is the ladder's own answer, which is what every play before the picker did.
            let tracks = crate::route::StartTracks {
                audio_sid: self.audio_sid.unwrap_or(0),
                sub_sid: self.sub_sid.unwrap_or(-1),
            };
            self.content(fx, ContentReq::Play { play, resume_ns, tracks });
            true
        }
    }

    fn play_episode_at<H: ContentLike>(
        &mut self,
        index: usize,
        from_start: bool,
        fx: &mut Effects<'_, H>,
        meta: crate::metadata::MetadataView<'_>,
    ) -> bool {
        if meta.season_loading() {
            return false;
        }
        let Some(d) = self.detail(meta) else { return false };
        self.play_episode_value(d.episodes.get(index), d, from_start, fx)
    }

    fn play_episode_value<H: ContentLike>(
        &mut self,
        episode: Option<&crate::metadata::Episode>,
        d: &Detail,
        from_start: bool,
        fx: &mut Effects<'_, H>,
    ) -> bool {
        let Some(ep) = episode else { return false };
        // Clone the complete command/request payload before the store write. `Detail` and
        // `Episode` live in the metadata store's replaceable slot; no borrow of either may cross a
        // mutation, even when this particular command currently replaces only NowPlaying.
        let sid = d.sid;
        let play_rk = ep.rk.clone();
        let part = ep.part.clone();
        let vcodec = ep.vcodec.clone();
        let acodec = ep.acodec.clone();
        let title = if ep.title.is_empty() {
            d.title.clone()
        } else {
            ep.title.clone()
        };
        let context = format!("{}  \u{b7}  {}", d.title, crate::ui::fmt::episode_ordinal(ep.season, ep.index));
        let resume_ns = play_resume_ns(from_start, ep.resume_ms, ep.dur_ms);
        let now_playing = crate::metadata::NowPlaying {
            is_episode: true,
            is_real_episode: true,
            title: d.title.clone(),
            ep_title: ep.title.clone(),
            season: ep.season,
            index: ep.index,
            summary: ep.summary.clone(),
            year: ep
                .aired
                .get(0..4)
                .and_then(|year| year.parse::<i64>().ok())
                .unwrap_or(0),
            dur_ms: ep.dur_ms,
            rating: ep.rating.clone(),
            thumb: ep.thumb.clone(),
            detail_rk: d.rk.clone(),
        };
        fx.push(Fx::App(AppFx::Store(
            StoreId::Metadata,
            StoreCmd::Metadata(MetadataCmd::SetNowPlaying(Some(now_playing))),
        )));
        let play = PlayIntent::Item {
            sid: crate::route::item_sid(sid),
            rk: play_rk,
            part,
            vcodec,
            acodec,
            title,
            context,
        };
        self.content(fx, ContentReq::Play { play, resume_ns, tracks: crate::route::StartTracks::NONE });
        true
    }

    fn content<H: ContentLike>(&self, fx: &mut Effects<'_, H>, req: ContentReq) {
        fx.push(Fx::App(AppFx::Content(req)));
    }

}

/// A presented preview must leave the framebuffer transparent. The player route punches this
/// hole from the loop; this page stays mounted, so an opaque [`crate::gfx::frame_clear`] is a
/// full-screen sheet over the plane (sound, no picture).
fn preview_punch_through(picture: bool) -> bool {
    picture
}

/// The keyed ambient wash is an opaque stand-in for the clear. Over a live plane it is the same
/// sheet as an opaque clear: skip it and let the still fade over punch-through alpha instead.
fn keyed_ground_over_plane(picture: bool, texture: u32, art_alpha: f32, ground_flat: bool) -> bool {
    !picture && (texture == 0 || art_alpha < 0.99) && !ground_flat
}

#[cfg(test)]
mod preview_plane_tests {
    use super::{keyed_ground_over_plane, preview_punch_through};

    #[test]
    fn a_preview_picture_clears_through_to_the_plane() {
        assert!(
            preview_punch_through(true),
            "a presented trailer must punch a hole in the UI surface"
        );
        assert!(
            !preview_punch_through(false),
            "a still page keeps the opaque app ground"
        );
    }

    #[test]
    fn a_preview_picture_does_not_paint_an_opaque_ground_over_the_plane() {
        assert!(
            !keyed_ground_over_plane(true, 0, 0.0, false),
            "missing art over a live plane must not lay an opaque wash"
        );
        assert!(
            !keyed_ground_over_plane(true, 1, 0.5, false),
            "fading art over a live plane must not lay an opaque wash under the fade"
        );
        assert!(
            keyed_ground_over_plane(false, 0, 1.0, false),
            "a still page with no art still needs the keyed wash"
        );
        assert!(
            !keyed_ground_over_plane(false, 0, 1.0, true),
            "a wash that has resolved to the clear is skipped"
        );
        assert!(
            keyed_ground_over_plane(false, 1, 0.5, false),
            "fading art on a still page still shows the wash"
        );
        assert!(
            !keyed_ground_over_plane(false, 1, 1.0, false),
            "opaque art covers the wash"
        );
    }
}
