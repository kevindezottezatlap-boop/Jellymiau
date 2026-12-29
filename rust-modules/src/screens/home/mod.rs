//! Owned Home page for restructure phase 8.
//!
//! The instance owns carousel, snap and render motion. The input engine owns the only focus and
//! every group cursor; this module reads them through `Cx::focus` and never mirrors them. Catalog
//! reads come exclusively from the rig-retained `HubsView`, and stable provider/item identities
//! are interned into `HomeMemory` so reorder and eviction preserve meaning rather than position.
//! Shared top chrome is container-owned: Home declares the strip doors and handles semantic strip
//! activation, but neither draws the bar nor stores a bar cursor.
//! The container's first-`Cover`/last-`Uncover` lifecycle pauses hero auto-rotation beneath every
//! modal style and restarts its countdown when the page becomes active again.

use std::borrow::Cow;
use std::ffi::CString;

use crate::catalog::{HeroRef, HubIdentity, HubRef, HubsView, CatalogMovie};
use crate::stores::browse::SecKind;
use crate::stores::hubs::HubsCmd;
use crate::stores::{StoreCmd, StoreId, StoreWork};
use crate::ui::card_row::{self, CardRow, RowStyle};
use crate::ui::consts::*;
use crate::ui::frame::Budget;
use crate::ui::hero_logo::{self, HeroLogo, LogoRung};
use crate::ui::icons::Icon;
use crate::ui::label::{Label, VAlign};

use crate::ui::landing_hero::{
    stack_bottom as hero_stack_bottom, COL_W as HERO_COL_W,
    SYN_W as HERO_SYN_W, TEXT_TOP as HERO_TEXT_TOP,
};
use crate::ui::machine::{
    Canon, Cx, Delivery, Edge, Effects, EntryId, FocusKey, Fx, GroupId, Handled, InputEvent,
    InputKind, InstanceId, Key, LogicalState, Machine, MachineId, Measure, Tick,
};
use crate::ui::present::{PresentEvent, Provenance};
use crate::ui::screen::{
    Activate, At, AxisMask, By, Dir, DrawFrame, EdgeRule, ElemKind, Enter, FocusTarget, Focusable,
    GroupKind, GroupSpec, Hover, Link, Placed, RenderStrategy, Screen, ScreenEvent, Seat, Step,
    Stop,
};
use crate::ui::text_view::TextView;
use crate::ui::theme;
use crate::ui::widgets::{
    AmbientWash, Art, Button, ControlPalette, ControlStyle, CtlPop, PageDots,
    PageGround, StatusKind, StatusOverlay,
};
use crate::ui::{hero_alpha, on_axis, Env, Painter, Rect, Spring, View};
use crate::ui::landing_hero;

use super::plaintext_question::{self, AlertStep, Near, OfferWatch, PlaintextAlert};
use super::registry::{
    AppFx, AppMsg, HomeCmd, HomeGroupKey, HomeHubIdentity, HomeItemIdentity, HomeItemKey, HomeLike,
    HomeMemory, HomeReq, HomeTab, LoopReq, PageMemory,
};

const HERO_GROUP: GroupId = GroupId(0);
/// **"Mis medios"**: the row of real library destinations between the hero card and the shelves.
const LIBRARY_GROUP: GroupId = GroupId(1);
/// Its elements live above the hub groups' `FIRST_HUB_GROUP` space and above the hero's own two.
const LIBRARY_ELEM: u32 = 2;
/// The reference's card radius (`border-radius: 14px` on a library card).
const LIBRARY_RAD: f32 = 14.0;

/// The gradient a library card wears, by KIND: the reference's own four hues, one pair per
/// destination the strip can offer.
fn library_face(tab: HomeTab) -> ([f32; 4], [f32; 4]) {
    match tab {
        HomeTab::Shows => (theme::LIBRARY_SHOW_TOP, theme::LIBRARY_SHOW_BOT),
        HomeTab::Videos => (theme::LIBRARY_VIDEO_TOP, theme::LIBRARY_VIDEO_BOT),
        _ => (theme::LIBRARY_MOVIE_TOP, theme::LIBRARY_MOVIE_BOT),
    }
}

/// The word a library card paints over its face: the library's own name on the gradient
/// fallback, and NOTHING when the server's cover is up (the cover already spells it).
fn library_overlay_label(card: &LibraryCard, drew_art: bool) -> Option<&str> {
    (!drew_art).then_some(card.title.as_str())
}
const FIRST_HUB_GROUP: u32 = 0x100;
const HERO_PLAY_ELEM: u32 = 0;
/// The whole hero card: the pointer's way to the film's page. The arrows never land on it; from
/// Play they hold OK instead.
const HERO_CARD_ELEM: u32 = 1;
const FIRST_ITEM_ELEM: u32 = 0x1000;
const HERO_NBTN: usize = 2;
/// "Connect without encryption?" over the failure read-out (`screens::plaintext_question`): its
/// group sits between the hero's and the first hub's, its two answers below the first item key.
const PLAINTEXT_GROUP: GroupId = GroupId(0xF0);
const PLAINTEXT_CANCEL_ELEM: u32 = 0x0F00;
const PLAINTEXT_CONNECT_ELEM: u32 = 0x0F01;

/// Parent/container semantic strip keys. Positions are deliberately not encoded here.
pub(crate) const STRIP_HOME_ELEM: u32 = crate::ui::dispatch::STRIP_BASE;
pub(crate) const STRIP_MOVIES_ELEM: u32 = crate::ui::dispatch::STRIP_BASE + 1;
pub(crate) const STRIP_SHOWS_ELEM: u32 = crate::ui::dispatch::STRIP_BASE + 2;
pub(crate) const STRIP_VIDEOS_ELEM: u32 = crate::ui::dispatch::STRIP_BASE + 5;
pub(crate) const STRIP_FAVORITES_ELEM: u32 = crate::ui::dispatch::STRIP_BASE + 6;
pub(crate) const STRIP_SEARCH_ELEM: u32 = crate::ui::dispatch::STRIP_BASE + 3;
pub(crate) const STRIP_ACCOUNT_ELEM: u32 = crate::ui::dispatch::STRIP_BASE + 4;

const MAX_HUBS: usize = crate::catalog::MAX_SHELVES;
const MAX_ITEMS: usize = crate::catalog::MAX_SHELF_ITEMS;
const HERO_FLIP_CD: f32 = 0.35;
const HERO_AUTO_S: f32 = 8.0;
const K_SLIDE: f32 = 130.0;
const HERO_SLIDE_REST_PX: f32 = 0.5;
/// How near its target the snap dive has to be, in snap units (0 = hero, 1 = grid), before this
/// page calls the dive over — **together with [`SNAP_REST_VEL`], never alone.** `K_SNAP` is
/// critically damped, so the dive spends its last dozen frames inside any position threshold worth
/// picking while the picture is still visibly moving. Read by the present gate.
const SNAP_REST_POS: f32 = 0.002;
/// The velocity half of [`SNAP_REST_POS`], in snap units per second — the term that sees the
/// critically damped tail the position test is blind to.
const SNAP_REST_VEL: f32 = 0.01;
const HERO_PREFETCH: usize = 1;
const HERO_ART_CULL: f32 = 0.996;
const HERO_WASH_W: [f32; 4] = [0.55, 0.55, 0.40, 0.40];

/// **The air between the hero's text block and its action row** - the ladder's step from
/// information to action (`theme::space::LG`, the same rung the detail hero uses), not the `MD` the
/// block keeps between its own rows.
const HERO_BLOCK_TO_ROW: f32 = theme::space::LG;
/// **The reference's 64px control**: its primary button and its info disc are both 64, and the
/// action row's height is their shared value — one control family, as everywhere else.
const HERO_CTRL_D: f32 = 64.0;
/// The reference's `#hero .meta { gap: 14px }` between the identity row's runs and chips.
const HERO_META_GAP: f32 = 14.0;

/// **Home's shelf pitch**: the tallest shelf of THIS page (the reference's 240x360 poster) plus the
/// heading, the card air and the label band's collapsed share — the same closed form
/// [`crate::ui::consts::ROW_PITCH`] uses for the Library's 300x450 poster. A constant of its own so
/// the two screens' lattices can move independently, which is the whole reason the styles are.
pub(crate) const HOME_PITCH: f32 =
    TITLE_DY + CARD_DY + 360.0 + crate::ui::consts::UNDER_LABEL_AIR;

const HERO_META_R: f32 = 0.60 * SCR_W;
/// **Where the hero's copy starts**: the card's own left edge plus the reference's 80px inset
/// (`#hero`'s block sits `left: 80px`). At the art margin that is 152 — well inside the 5% the
/// panel may crop, so the copy is safe while the card's frame shares the wordmark's edge.
const HERO_COPY_X: f32 = crate::ui::landing_hero::CARD.x + 80.0;
const META_FLOW_W: f32 = HERO_META_R - HERO_COPY_X;
const SOURCE_PAD: f32 = theme::space::XS;
// The same screen-side measurement seam as `screens/detail/hero.rs`. The frame produced here is
// handed to `Button::draw`, so focus geometry and paint share one capability-derived width. The
// widget should eventually expose these two private terms through `Button::pill_w_with`.
const HERO_ICON_RATIO: f32 = 1.15;
const HERO_ICON_GAP: f32 = 12.0;

pub(crate) const SHAPE: &str = "HomeScreen{snap_target:f32,snap:{pos:f32,vel:f32},hero_flip_cd:f32,hero_auto:f32,covered:bool,visible_activation:Option<u32>,cta_available:bool,strip_chosen:bool,next_group:u32,next_elem:u32,groups:[HomeGroupKey{identity:HomeHubIdentity,group:u32}],items:[HomeItemKey{identity:HomeItemIdentity,elem:u32,last_row:u32,last_col:u32}],carousel:Option<(sid:u32,rk:str)>,outgoing:Option<(sid:u32,rk:str)>,hero_slide:{pos:f32,vel:f32},hero_dir:f32,hero_pop:{sp:[Spring{pos:f32,vel:f32};2],focused:Option<u32>},projected_generation:Option<u32>,grid:{scroll_y:{pos:f32,vel:f32},scroll_target:f32,rows:[{identity:HomeHubIdentity,group:u32,elems:[u32],motion:CardRow{scale:[Spring;24],overflow:Spring,scroll_x:Spring,lift:Spring,band:Spring,focus:i32,base_y:f32}}]},restored_scroll:[(group:u32,scroll:f32)],restore_reveal:bool}";

#[derive(Clone)]
struct HubProjection {
    identity: HomeHubIdentity,
    group: GroupId,
    elems: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Located {
    Hero(usize),
    /// A card of the "Mis medios" row, by column.
    Library(usize),
    Item(usize, usize),
}

/// **One card of "Mis medios"**: a real library of this server and the destination its press
/// opens. Derived from the retained directory on every Tick (like the hub projections) and part
/// of the screen's logical state, because it decides focus geometry and what a press does.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct LibraryCard {
    /// The library KIND, which is also the destination: the strip's own vocabulary
    /// (`HomeTab::Movies`/`Shows`/`Videos`), so a card and a pill for one kind cannot disagree.
    tab: HomeTab,
    /// The library's own name from the server, which the card prints when it has no cover.
    title: String,
    /// The library's own cover path (`view_image_path`, the Jellyfin-generated library image the
    /// official client shows), empty when the server has none and the card keeps its gradient.
    thumb: String,
}

impl Located {
    /// On the shelves (a card) rather than the hero.
    fn on_grid(self) -> bool {
        matches!(self, Self::Item(..))
    }
}

struct Grid {
    shelves: [CardRow; MAX_HUBS],
    scroll_y: Spring,
    scroll_target: f32,
}

impl Grid {
    fn new() -> Self {
        Self {
            shelves: [CardRow::new(); MAX_HUBS],
            scroll_y: Spring::at(0.0),
            scroll_target: 0.0,
        }
    }

    fn eff_scroll(&self, row: usize, snap: f32) -> f32 {
        self.shelves[row].scroll_x() * snap
    }
}

struct Backdrop {
    wash: AmbientWash,
    grid_target: [[f32; 4]; 4],
    art: Spring,
    outgoing_art: Spring,
    tex: (u32, f32, f32),
    outgoing_tex: (u32, f32, f32),
    keyed: Option<(crate::registry::ServerId, String)>,
}

impl Backdrop {
    fn new() -> Self {
        Self {
            wash: AmbientWash::flat(theme::surface_app()),
            grid_target: AmbientWash::blue(AmbientWash::BLUE_W),
            art: Spring::at(0.0),
            outgoing_art: Spring::at(0.0),
            tex: (0, 0.0, 0.0),
            outgoing_tex: (0, 0.0, 0.0),
            keyed: None,
        }
    }

    fn update(
        &mut self,
        hero: Option<HeroRef<'_>>,
        outgoing: Option<HeroRef<'_>>,
        grid_item: Option<&CatalogMovie>,
        selected: Option<&(crate::registry::ServerId, String)>,
        snap: f32,
        dt: f32,
    ) {
        let resolve = |h: Option<HeroRef<'_>>| {
            h.map(|h| crate::ui::widgets::resolve_tex_wh_on(h.item.sid, &h.item.art, 1280, 720, 0))
                .unwrap_or((0, 0.0, 0.0))
        };
        // Keep the current hero texture after the dive: the shelves draw it attenuated instead of
        // dropping the backdrop on the floor. The outgoing hero is still only a transition layer.
        self.tex = resolve(hero);
        self.outgoing_tex = resolve(outgoing);

        let changed = match (self.keyed.as_ref(), selected) {
            (Some((a, x)), Some((b, y))) => a != b || x != y,
            (None, None) => false,
            _ => true,
        };
        if changed {
            crate::gfx::control_ground_invalidate();
            self.outgoing_art.jump(self.art.pos);
            self.art.jump(f32::from(self.tex.0 != 0));
            if self.keyed.is_none() {
                self.wash
                    .jump(wash_corners(hero.map(|h| h.item), self.grid_target, snap));
            }
            self.keyed = selected.cloned();
        }
        if self.tex.0 != 0 {
            self.art.step(1.0, AmbientWash::K, dt);
        }
        if self.outgoing_tex.0 != 0 {
            self.outgoing_art.step(1.0, AmbientWash::K, dt);
        }
        if let Some(item) = grid_item.filter(|m| m.has_blur && crate::route::blurred_backdrop()) {
            self.grid_target = AmbientWash::blue_keyed(item.blur, PageGround::CARD_W);
        }
        self.wash.step(
            wash_corners(hero.map(|h| h.item), self.grid_target, snap),
            AmbientWash::K,
            dt,
        );
    }

    /// **The hero is a CARD, not a wash over the panel** (Litefin): a 1776x470 plate on the
    /// page's margin, its 22px corners leaving a 4px accent ring around the photograph, the art
    /// cropped to the card and the atmospheric ramp expressed against the card's own foot.
    ///
    /// The panel ground outside it is FLAT: the reference's page is one `#101010`, and the old
    /// full-bleed wash was the thing that made a photograph reach every edge. The wash still
    /// exists — for the DIVE, where the art hands the panel over to the shelves — so it is drawn
    /// only once the card has started to leave.
    fn draw(&self, p: Painter, env: &Env, slide: Option<(f32, f32)>) {
        let incoming_a = reveal(self.tex.0, &self.art);
        let outgoing_a = reveal(self.outgoing_tex.0, &self.outgoing_art);
        let card_a = (incoming_a * (1.0 - env.sp)).clamp(0.0, 1.0);
        p.rect(Rect::FULL, 0.0, theme::surface_app(), theme::surface_app(), 0.0);
        if card_a > 0.01 {
            let (inner, radius) = (landing_hero::CARD_INNER, landing_hero::CARD_RAD);
            let art = |tex: (u32, f32, f32), a: f32| {
                if tex.0 == 0 || a <= 0.01 {
                    return;
                }
                // **Cropped, never clipped**: `cover_uv` is the window that fills the card at the
                // photograph's own aspect, so the art is one rounded quad exactly the card's
                // size — no scissor to rely on, and the corners are the painter's `rad`.
                p.tex_uv(tex.0, inner.cover_uv(tex.1, tex.2, crate::ui::Crop::Centre), inner, radius - landing_hero::CARD_RING,
                    theme::with_a(theme::TINT_WHITE, a * card_a));
            };
            if let Some((out_x, in_x)) = slide {
                // A FLIP cross-fades inside the card instead of sliding two full-width layers:
                // there is no room in the plate for a photograph to travel through. The slide's
                // own offsets ARE the progress (`in_x` grows from -W to 0), so the incoming art's
                // weight is read off them rather than from a second copy of the spring.
                let t = (1.0 + in_x / SCR_W).clamp(0.0, 1.0);
                let _ = out_x;
                art(self.outgoing_tex, outgoing_a * (1.0 - t));
                art(self.tex, incoming_a * t);
            } else {
                art(self.tex, incoming_a);
            }
            // **The reference's wash**: `linear-gradient(90deg, rgba(10,7,14,.92), … .05)`. Its
            // two right corners carry no ink, so only the art's LEFT corners meet the square edge
            // of a `grad4`, and the accent ring is drawn over them at the end.
            let wash_a = env.hero_a.max(0.0) * card_a;
            let ink = theme::scrim(wash_a);
            let clear = theme::scrim(0.0);
            p.grad4(inner, [ink, clear, clear, ink]);
            // …and the bottom ramp under the copy, which DOES need the card's radius: two
            // full-width bands would square the corners and paint over the ring there.
            let top = landing_hero::CARD.y + 0.72 * landing_hero::CARD_H;
            let foot = landing_hero::base_scrim_bottom_a(env.hero_a);
            p.rect(
                Rect::new(inner.x, top, inner.w, inner.y + inner.h - top),
                radius - landing_hero::CARD_RING,
                theme::scrim(0.0),
                theme::scrim(foot * card_a),
                0.0,
            );
            // The ring LAST, so it survives the two washes: a 4px accent stroke on the card's own
            // radius, which is the reference's `border: 4px solid var(--acc)`.
            p.rring(landing_hero::CARD, radius, landing_hero::CARD_RING,
                theme::with_a(theme::accent(), card_a));
        }
        // The DIVE: the panel takes the wash over as the card leaves, and the shelves rise on it.
        if env.sp > 0.001 {
            let wash = !wash_hidden(env.sp, incoming_a, slide.map(|_| outgoing_a))
                && !self.wash.is_flat(theme::surface_app(), AmbientWash::FLAT_EPS);
            if wash {
                self.wash.draw_ground(p, Rect::FULL, None, None);
            }
            if env.sp >= HERO_ART_CULL {
                let alpha = shelf_art_alpha(self.tex.0, env.sp, incoming_a);
                if alpha > 0.01 {
                    p.tex(
                        self.tex.0,
                        Rect::new(0.0, 0.0, SCR_W, SCR_H).cover(self.tex.1, self.tex.2),
                        0.0,
                        theme::with_a(theme::TINT_WHITE, alpha),
                    );
                }
            }
        }
    }
}

pub(crate) struct HomeScreen {
    entry: EntryId,
    instance: InstanceId,

    groups: Vec<HomeGroupKey>,
    items: Vec<HomeItemKey>,
    next_group: u32,
    next_elem: u32,
    rows: Vec<HubProjection>,
    /// The "Mis medios" row, in column order. Empty when the host publishes no directory (the
    /// fixture hosts) or the server has no libraries to name.
    libraries: Vec<LibraryCard>,
    projected_generation: Option<u32>,
    restored_scroll: Vec<(u32, f32)>,
    restore_reveal: bool,

    /// Selected hero ITEM identity. It is data, not focus.
    carousel: Option<(crate::registry::ServerId, String)>,
    outgoing: Option<(crate::registry::ServerId, String)>,
    hero_flip_cd: f32,
    hero_slide: Spring,
    hero_dir: f32,
    /// Seconds until the carousel auto-advances, hashed as logical state (`SHAPE`'s
    /// `hero_auto:f32`). Deliberately still a raw per-frame decrement (phase 12 D4 did NOT move
    /// this onto `motion::Ramp`): it is hashed across three committed replay fixtures, and a
    /// `Ramp`'s absolute-`Tick.ms` math computes the same real quantity through a different float
    /// operation sequence that measurably diverges the hash. `tick`'s own comment explains why
    /// the timer deliberately reports no `Motion` while it counts.
    hero_auto: f32,
    /// `HomeCmd::PinHero` holds the billboard: the countdown above stops for the life of the page.
    /// A screenshot pin only, never set by the product, and not logical state (no replay sets it).
    hero_pinned: bool,
    /// The container says this page is covered. For modals, `Navigation` emits `Cover` for the
    /// first presentation and `Uncover` only when the last surface is dismissed, independent of
    /// whether that surface's host-update policy is Live or Frozen.
    covered: bool,

    snap_target: f32,
    /// Stable element still visible while the engine has already crossed the hero/grid door.
    /// This is a press landing policy, not current focus, and retires at the visual midpoint.
    visible_activation: Option<u32>,
    cta_available: bool,
    strip_chosen: bool,
    snap: Spring,
    status_ms: f32,
    /// The plaintext-only server the failure read-out speaks about, when discovery offers the
    /// question for one (`grant::offers`) — not logical state: it is the grant table's.
    plaintext: OfferWatch,
    /// The question, asked from the read-out's *Connect*.
    plaintext_alert: PlaintextAlert,
    hero_pop: CtlPop<HERO_NBTN>,
    backdrop: Backdrop,
    grid: Grid,
}

impl HomeScreen {
    pub(crate) fn new(entry: EntryId, id: InstanceId) -> Self {
        Self {
            entry,
            instance: id,
            groups: Vec::new(),
            items: Vec::new(),
            next_group: FIRST_HUB_GROUP,
            next_elem: FIRST_ITEM_ELEM,
            rows: Vec::new(),
            libraries: Vec::new(),
            projected_generation: None,
            restored_scroll: Vec::new(),
            restore_reveal: false,
            carousel: None,
            outgoing: None,
            hero_flip_cd: 0.0,
            hero_slide: Spring::at(1.0),
            hero_dir: 1.0,
            hero_auto: HERO_AUTO_S,
            hero_pinned: false,
            covered: false,
            snap_target: 0.0,
            visible_activation: None,
            cta_available: false,
            strip_chosen: false,
            snap: Spring::at(0.0),
            status_ms: 0.0,
            plaintext: OfferWatch::default(),
            plaintext_alert: PlaintextAlert::new(PLAINTEXT_GROUP, PLAINTEXT_CANCEL_ELEM, PLAINTEXT_CONNECT_ELEM),
            hero_pop: CtlPop::new(),
            backdrop: Backdrop::new(),
            grid: Grid::new(),
        }
    }

    pub(crate) fn restore(&mut self, memory: &HomeMemory) {
        for saved in &memory.groups {
            if !self.groups.iter().any(|k| k.identity == saved.identity) {
                assert!(
                    !self.groups.iter().any(|k| k.group == saved.group),
                    "restored Home group collision"
                );
                self.groups.push(saved.clone());
            }
        }
        for saved in &memory.items {
            if let Some(existing) = self.items.iter_mut().find(|k| k.identity == saved.identity) {
                existing.last_row = saved.last_row;
                existing.last_col = saved.last_col;
            } else {
                assert!(
                    !self.items.iter().any(|k| k.elem == saved.elem),
                    "restored Home element collision"
                );
                self.items.push(saved.clone());
            }
        }
        self.next_group = self.next_group.max(memory.next_group).max(FIRST_HUB_GROUP);
        self.next_elem = self.next_elem.max(memory.next_elem).max(FIRST_ITEM_ELEM);
        self.carousel = memory.carousel.clone();
        self.strip_chosen = memory.strip_chosen;
        self.grid.scroll_y.jump(memory.scroll_y);
        self.grid.scroll_target = memory.scroll_y;
        self.restored_scroll = memory.row_scroll.clone();
        self.restore_reveal = true;
        self.projected_generation = None;
    }

    fn hub_identity(view: HubsView<'_>, row: usize, hub: HubRef<'_>) -> HomeHubIdentity {
        match hub.identity {
            Some(HubIdentity::ContinueWatching) => HomeHubIdentity::ContinueWatching,
            Some(HubIdentity::Identifier { sid, id, key }) => HomeHubIdentity::Identifier {
                sid,
                id: id.to_owned(),
                key: key.to_owned(),
            },
            Some(HubIdentity::Key { sid, key }) => HomeHubIdentity::Key {
                sid,
                key: key.to_owned(),
            },
            None => HomeHubIdentity::Ephemeral {
                generation: view.generation,
                ordinal: row as u32,
            },
        }
    }

    fn group_for(&mut self, identity: &HomeHubIdentity) -> GroupId {
        if let Some(k) = self.groups.iter().find(|k| &k.identity == identity) {
            return GroupId(k.group);
        }
        let group = self.next_group.max(FIRST_HUB_GROUP);
        self.next_group = group
            .checked_add(1)
            .expect("Home group-key space exhausted");
        self.groups.push(HomeGroupKey {
            identity: identity.clone(),
            group,
        });
        GroupId(group)
    }

    fn item_registration(&mut self, identity: HomeItemIdentity) -> &mut HomeItemKey {
        if let Some(index) = self.items.iter().position(|k| k.identity == identity) {
            return &mut self.items[index];
        }
        let elem = self.next_elem.max(FIRST_ITEM_ELEM);
        self.next_elem = elem
            .checked_add(1)
            .expect("Home element-key space exhausted");
        self.items.push(HomeItemKey { identity, elem, last_row: 0, last_col: 0 });
        self.items.last_mut().unwrap()
    }

    #[cfg(test)]
    fn elem_for(&mut self, identity: HomeItemIdentity) -> u32 {
        self.item_registration(identity).elem
    }

    /// **"Mis medios" follows the directory.** One card per library KIND, in the order the server
    /// lists them and named with the library's own title. One card per kind rather than per
    /// section because a card's destination is the kind's — the same vocabulary the strip's pills
    /// speak — and two cards that opened the same section would be a lie about what the row
    /// offers. Recomputed every Tick and assigned only when it CHANGED, so the state hash and the
    /// focus model do not churn on a static directory.
    fn sync_libraries<H: HomeLike>(&mut self, cx: &Cx<'_, H>) {
        let mut cards: Vec<LibraryCard> = Vec::new();
        if let Some(directory) = H::browse_directory(cx) {
            for section in directory.sections() {
                let Some(tab) = Self::tab_of(section.kind) else { continue };
                if cards.iter().any(|card| card.tab == tab) {
                    continue;
                }
                let thumb = (section.sid == Some(crate::jellyfin::SERVER_ID))
                    .then(|| crate::jellyfin::browse::view_image_path(section.key))
                    .flatten()
                    .unwrap_or_default();
                cards.push(LibraryCard { tab, title: section.row.title.clone(), thumb });
                if cards.len() == crate::ui::landing_hero::LIBRARY_MAX {
                    break;
                }
            }
        }
        if cards != self.libraries {
            self.libraries = cards;
        }
    }

    /// The strip's own destination vocabulary, asked of a library kind.
    fn tab_of(kind: SecKind) -> Option<HomeTab> {
        match kind {
            SecKind::Movie => Some(HomeTab::Movies),
            SecKind::Show => Some(HomeTab::Shows),
            SecKind::Video => Some(HomeTab::Videos),
        }
    }

    /// The row exists only while the page is on its head. Once the grid owns the panel the row is
    /// drawn out and must not be a focus stop. (The shared strip is NOT narrowed to this boundary:
    /// it stays drawn and reachable below the hero.)
    fn libraries_visible(&self) -> bool {
        !self.libraries.is_empty() && self.snap.pos < 0.5
    }

    fn sync_catalog<H: HomeLike>(&mut self, cx: &Cx<'_, H>) {
        self.sync_libraries(cx);
        let view = H::hubs(cx);
        if self.projected_generation == Some(view.generation) {
            return;
        }
        let mut rows = Vec::with_capacity(n_hubs_of(view.hub_count()));
        for row in 0..n_hubs_of(view.hub_count()) {
            let Some(hub) = view.hub(row) else { continue };
            let identity = Self::hub_identity(view, row, hub);
            let group = self.group_for(&identity);
            let mut elems = Vec::with_capacity(hub.items.len().min(MAX_ITEMS));
            for (col, item) in hub.items.iter().take(MAX_ITEMS).enumerate() {
                let item_identity = if item.rk.is_empty() {
                    HomeItemIdentity::Slot {
                        hub: identity.clone(),
                        generation: view.generation,
                        ordinal: col as u32,
                    }
                } else {
                    HomeItemIdentity::Item {
                        hub: identity.clone(),
                        sid: item.sid,
                        rk: item.rk.clone(),
                    }
                };
                let key = self.item_registration(item_identity);
                key.last_row = row as u32;
                key.last_col = col as u32;
                elems.push(key.elem);
            }
            // The publishing section, for an identifier whose own section segment does not parse:
            // a hub lists one section's items.
            rows.push(HubProjection {
                identity,
                group,
                elems,
            });
        }
        let old_shelves = self.grid.shelves;
        self.grid.shelves = [CardRow::new(); MAX_HUBS];
        for (index, row) in rows.iter().enumerate() {
            if let Some(old) = self.rows.iter().position(|old| old.identity == row.identity) {
                self.grid.shelves[index] = old_shelves[old];
            }
            if let Some(&(_, scroll)) = self.restored_scroll.iter().find(|(group, _)| *group == row.group.0) {
                let sty = Self::style_of(&row.identity);
                self.grid.shelves[index].restore_scroll(scroll, row.elems.len(), sty);
            }
        }
        self.rows = rows;
        self.restored_scroll.retain(|(group, _)| {
            view.state != crate::catalog::HubState::Ready
                && !self.rows.iter().any(|row| row.group.0 == *group)
        });
        self.projected_generation = Some(view.generation);
        self.reconcile_carousel(view);
    }

    fn identity_of(item: &CatalogMovie) -> Option<(crate::registry::ServerId, String)> {
        (!item.rk.is_empty()).then(|| (item.sid, item.rk.clone()))
    }

    fn same_item(item: &CatalogMovie, identity: &(crate::registry::ServerId, String)) -> bool {
        item.sid == identity.0 && item.rk == identity.1
    }

    fn hero_by_identity<'a>(
        view: HubsView<'a>,
        identity: &(crate::registry::ServerId, String),
    ) -> Option<HeroRef<'a>> {
        (0..view.hero_count())
            .filter_map(|i| view.hero(i))
            .find(|h| Self::same_item(h.item, identity))
    }

    fn first_hero(view: HubsView<'_>) -> Option<HeroRef<'_>> {
        view.hero(0).or_else(|| {
            let hub = view.hub(0)?;
            Some(HeroRef {
                item: hub.items.first()?,
                source: hub.source,
            })
        })
    }

    fn reconcile_carousel(&mut self, view: HubsView<'_>) {
        if self
            .carousel
            .as_ref()
            .and_then(|id| Self::hero_by_identity(view, id))
            .is_some()
        {
            return;
        }
        self.outgoing = None;
        self.hero_slide.jump(1.0);
        self.carousel = Self::first_hero(view).and_then(|h| Self::identity_of(h.item));
    }

    fn selected_hero<'a>(&self, view: HubsView<'a>) -> Option<HeroRef<'a>> {
        self.carousel
            .as_ref()
            .and_then(|id| Self::hero_by_identity(view, id))
            .or_else(|| Self::first_hero(view))
    }

    fn outgoing_hero<'a>(&self, view: HubsView<'a>) -> Option<HeroRef<'a>> {
        self.outgoing
            .as_ref()
            .and_then(|id| Self::hero_by_identity(view, id))
    }

    fn carousel_index(&self, view: HubsView<'_>) -> usize {
        self.carousel
            .as_ref()
            .and_then(|id| {
                (0..view.hero_count())
                    .find(|&i| view.hero(i).is_some_and(|h| Self::same_item(h.item, id)))
            })
            .unwrap_or(0)
    }

    fn flip(&mut self, view: HubsView<'_>, dir: i32) -> bool {
        let n = view.hero_count();
        if n <= 1 || self.hero_flip_cd > 0.0 {
            return false;
        }
        let cur = self.carousel_index(view).min(n - 1);
        let next = (cur as i32 + dir).rem_euclid(n as i32) as usize;
        let Some(current) = view.hero(cur).and_then(|h| Self::identity_of(h.item)) else {
            return false;
        };
        let Some(incoming) = view.hero(next).and_then(|h| Self::identity_of(h.item)) else {
            return false;
        };
        self.outgoing = Some(current);
        self.carousel = Some(incoming);
        self.hero_dir = dir as f32;
        self.hero_slide.jump(0.0);
        self.hero_flip_cd = HERO_FLIP_CD;
        self.hero_auto = HERO_AUTO_S;
        true
    }

    fn slide_offsets(&self) -> Option<(f32, f32)> {
        self.outgoing.as_ref()?;
        Some((
            -self.hero_dir * self.hero_slide.pos * SCR_W,
            self.hero_dir * (1.0 - self.hero_slide.pos) * SCR_W,
        ))
    }

    fn locate(&self, elem: u32) -> Option<Located> {
        match elem {
            HERO_PLAY_ELEM => return Some(Located::Hero(0)),
            HERO_CARD_ELEM => return Some(Located::Hero(1)),
            _ => {}
        }
        if elem >= LIBRARY_ELEM && (elem as usize) < LIBRARY_ELEM as usize + self.libraries.len() {
            return Some(Located::Library((elem - LIBRARY_ELEM) as usize));
        }
        self.rows.iter().enumerate().find_map(|(row, hub)| {
            hub.elems
                .iter()
                .position(|&e| e == elem)
                .map(|col| Located::Item(row, col))
        })
    }

    fn focused_loc(&self, focus: Option<FocusKey<u32>>) -> Option<Located> {
        focus
            .filter(|k| k.entry == self.entry)
            .and_then(|k| self.locate(k.elem))
    }

    fn focused_grid(&self, focus: Option<FocusKey<u32>>) -> Option<(usize, usize)> {
        match self.focused_loc(focus)? {
            Located::Item(row, col) => Some((row, col)),
            Located::Hero(_) | Located::Library(_) => None,
        }
    }

    /// The row whose label band is open (or opening) for `focus` — the focused card's row, and
    /// `fallback` (the row a hero→grid door would open) otherwise.
    fn band_row(&self, focus: Option<FocusKey<u32>>, fallback: usize) -> Option<usize> {
        match self.focused_loc(focus) {
            Some(Located::Item(row, _)) => Some(row),
            Some(Located::Hero(_)) | Some(Located::Library(_)) | None => Some(fallback),
        }
    }

    fn visible_focus(&self, focus: Option<FocusKey<u32>>) -> Option<FocusKey<u32>> {
        focus.map(|key| FocusKey {
            entry: key.entry,
            elem: self.activation_elem(key.elem),
        })
    }

    fn hub<'a>(&self, view: HubsView<'a>, row: usize) -> Option<HubRef<'a>> {
        (row < self.rows.len()).then(|| view.hub(row)).flatten()
    }

    fn item_at<'a>(&self, view: HubsView<'a>, row: usize, col: usize) -> Option<&'a CatalogMovie> {
        self.hub(view, row)?.items.get(col)
    }

    /// **Every hub is the shared poster row, Continue Watching included.**
    ///
    /// It was the app's one LANDSCAPE row (16:9 stills with the resume bar), on the argument that
    /// an episode is not a poster. The owner's 2026-11-10 pass overrules that: the four surfaces
    /// that show a card - Home's shelves, the Library's movies, its series and Continue Watching -
    /// must look the same, and the Library's own Continue Watching shelf has always been posters.
    /// The deck keeps everything that was ever about the DECK rather than the tile: it plays on OK
    /// (`is_continue`), so its focused label leads with the amber ▶ (`TileLabel::played`), and its
    /// tiles carry the resume bar like any in-progress poster.
    /// **The reference's two shelf kinds.** The deck ("Continuar viendo") is the 400x225 landscape
    /// card with its own 8px accent bar; every other shelf is the 240x360 poster. The width, the
    /// height and the gap are the comp's own numbers, and they are keyed on the shelf's IDENTITY so
    /// a deck that arrives late in the catalogue gets the same object as one that opens the page.
    fn row_style(&self, row: usize) -> &'static RowStyle {
        self.rows.get(row).map_or(&RowStyle::HOME_POSTER, |r| Self::style_of(&r.identity))
    }

    /// **The fixed part of shelf `row`'s slot**: its heading, the air over its cards and its own
    /// card height. A per-row value, because this page stacks two card shapes (the reference's
    /// 400x225 deck and its 240x360 posters) and a uniform pitch would leave the difference as a
    /// hole under the shorter row.
    fn slot_fixed(&self, row: usize) -> f32 {
        TITLE_DY + CARD_DY + self.row_style(row).h + crate::ui::consts::UNDER_LABEL_AIR
    }

    /// **The SETTLED top of shelf `row`** — the running sum of the slots above it, plus the open
    /// band when the focused row is above this one. The per-row twin of
    /// [`card_row::settled_top`], which assumes one pitch for the whole column; scroll targets and
    /// the focus placement both read THIS, so a deck and a poster shelf cannot disagree about where
    /// their neighbour begins.
    fn shelf_top(&self, row: usize, focus: Option<usize>) -> f32 {
        let mut top = 0.0;
        for above in 0..row.min(MAX_HUBS) {
            top += self.slot_fixed(above) + card_row::LABEL_BAND_COLLAPSED;
        }
        if focus.is_some_and(|f| f < row) {
            top += card_row::BAND_OPEN;
        }
        top
    }

    /// **The art a shelf's tile wears.** A landscape shelf draws the item's own still (the
    /// reference's Continue Watching cards are 16:9 pictures), a poster shelf its poster — the
    /// same rule the Library's landscape rows already follow, so a wide card is never a poster
    /// squashed into one.
    fn row_art<'a>(&self, row: usize, item: &'a CatalogMovie) -> Art<'a> {
        let sty = self.row_style(row);
        if sty.w > sty.h { Art::Still(Some(item)) } else { Art::Poster(Some(item)) }
    }

    /// The style a shelf's IDENTITY wears — the same rule `row_style` applies, asked of a projection
    /// that is about to be installed rather than one already in `rows`.
    fn style_of(identity: &HomeHubIdentity) -> &'static RowStyle {
        match identity {
            HomeHubIdentity::ContinueWatching => &RowStyle::HOME_CONTINUE,
            _ => &RowStyle::HOME_POSTER,
        }
    }
    fn row_card(&self, row: usize) -> (f32, f32) {
        let sty = self.row_style(row);
        (sty.w, sty.h)
    }
    /// **The vertical stride stays the poster row's even for the wide row.** The replay gate
    /// pins Home's own layout in the state hash, so the wide cards are drawn inside the band a
    /// poster row already owns — bottom-aligned with it — rather than re-flowing the page.
    #[cfg(test)]
    fn row_pitch(&self, row: usize) -> f32 {
        self.slot_fixed(row)
    }
    /// How far a row's art sits below its band's top: a shorter tile is bottom-aligned so its
    /// label lands on the same line as every poster row's.
    /// **Every shelf's art starts at its band's top**, whatever its height: the reference stacks
    /// sections, so a landscape row beginning where a poster row does is the page's rhythm — the
    /// old bottom-alignment existed to put every row's label on one line across a column of
    /// equally-tall posters, which is no longer the shape of this page.
    fn row_card_dy(&self, _row: usize) -> f32 {
        CARD_DY
    }
    fn row_card_x(&self, row: usize, col: usize, scroll: f32) -> f32 {
        let sty = self.row_style(row);
        MARGIN_X + col as f32 * (sty.w + sty.gap) - scroll
    }
    fn shelf_top_settled(&self, row: usize, focus_row: usize) -> f32 {
        self.shelf_top_banded(row, Some(focus_row))
    }
    fn shelf_top_banded(&self, row: usize, band_row: Option<usize>) -> f32 {
        self.shelf_top(row, band_row)
    }
    fn grid_max_scroll(&self) -> f32 {
        let n = self.rows.len().max(1);
        let h = card_row::settled_top(n, Some(n - 1), HOME_PITCH);
        (h - (SCR_H - CONTENT_Y) + 60.0).max(0.0)
    }

    fn env(&self, dt: f32) -> Env {
        let mut env = Env::inert();
        env.dt = dt;
        env.sp = self.snap.pos;
        env.hero_a = hero_alpha(self.snap.pos, 0.55);
        env
    }

    fn layout_grid(&mut self) {
        let top = PEEK_Y + (GRID_TOP_Y - PEEK_Y) * self.snap.pos;
        let mut flow = 0.0;
        for row in 0..MAX_HUBS {
            self.grid.shelves[row].base_y = top + flow - self.grid.scroll_y.pos * self.snap.pos;
            flow += self.slot_fixed(row) + self.grid.shelves[row].under_band();
        }
    }

    fn update_grid<H: HomeLike>(&mut self, view: HubsView<'_>, cx: &Cx<'_, H>, dt: f32) {
        let focused = self.focused_grid(cx.focus.current);
        let grid_live = self.snap.pos > 0.5;
        for row in 0..MAX_HUBS {
            let count = self
                .hub(view, row)
                .map_or(0, |h| h.items.len().min(MAX_ITEMS));
            let col = focused
                .filter(|&(r, _)| grid_live && r == row)
                .map(|(_, c)| c);
            let sty = *self.row_style(row);
            self.grid.shelves[row].update(count, col, &sty, dt);
        }
        let revealed = focused.map(|(row, _)| (row, Some(row)));
        if let Some((row, band_row)) = revealed.filter(|(r, _)| *r < self.rows.len()) {
            let (lo, hi) = row_reveal_band(self.shelf_top_banded(row, band_row), self.row_card(row).1);
            self.grid.scroll_target = card_row::reveal(
                self.grid.scroll_y.pos,
                lo,
                hi,
                self.grid_max_scroll(),
            );
        }
        self.grid
            .scroll_y
            .step(self.grid.scroll_target, K_SCROLL, dt);
        self.layout_grid();
    }

    fn tick<H: HomeLike>(&mut self, t: Tick, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        let dt = t.dt();
        self.sync_catalog(cx);
        let view = H::hubs(cx);
        let cta_available = hero_group_len(view) > 0;
        if cta_available
            && !self.cta_available
            && !self.strip_chosen
            && cx
                .focus
                .current
                .is_none_or(|key| key.elem >= crate::ui::dispatch::STRIP_BASE)
        {
            self.reseat(FocusTarget::ContainerGroup(HERO_GROUP), cx, fx);
        }
        self.cta_available = cta_available;
        if self.rows.is_empty() {
            self.snap_target = 0.0;
            self.snap.jump(0.0);
        }
        // The registry half (`client_for(current())` → the current slot's machine id) went with
        // the client slots (#166): no slot carries a machine any more, so the question's
        // machine subject is always absent and the refresh below only ever withdraws.
        let current = None;
        if self.plaintext.refresh(current, Near::First) {
            fx.invalidate(Provenance::Landing(fx.from()));
        }
        if self.plaintext_alert.is_open()
            && !(status_read(view).is_some_and(|(_, kind, _)| kind == StatusKind::Failed)
                && self.plaintext_alert.subject() == self.plaintext.verdict().map(|v| v.machine_id.as_str())
                && plaintext_question::asks(self.plaintext.verdict()))
        {
            // the read-out it was asked from is gone, or no longer asks about that server
            self.plaintext_alert.withdraw();
        }
        self.plaintext_alert.update(dt);
        self.status_ms = (self.status_ms + dt * 1000.0)
            % (crate::ui::widgets::Spinner::PERIOD_MS as f32 * 1000.0);
        self.hero_flip_cd = (self.hero_flip_cd - dt).max(0.0);
        if self.outgoing.is_some() {
            self.hero_slide.step(1.0, K_SLIDE, dt);
            if (1.0 - self.hero_slide.pos).abs() * SCR_W < HERO_SLIDE_REST_PX {
                self.hero_slide.jump(1.0);
                self.outgoing = None;
            }
        }
        if self.covered {
            // Compact surfaces keep ticking their host page, unlike Sheet/Alert/Opaque surfaces.
            // Cover/Uncover is the shared modal lifecycle across BOTH policies, so retain the
            // countdown here and restart it exactly once when the last surface is dismissed.
        } else if self.hero_pinned {
            // Held by `HomeCmd::PinHero`: no countdown, no flip.
        } else if self.snap.pos < 0.05 && view.hero_count() > 1 {
            // Spelled as an assignment, not `-= dt`: bit-for-bit identical arithmetic to the
            // pre-D4 accumulator, deliberately UNCHANGED — `hero_auto` is HASHED `LogicalState`
            // (`SHAPE`'s `hero_auto:f32`) across three committed replay fixtures, and a
            // `motion::Ramp`'s absolute-`Tick.ms` math computes the same real quantity through a
            // different float operation sequence that measurably diverges the hash (verified:
            // `tests/focusfp.sh --replay` on flow 1 disagreed from frame 7 on, once the arithmetic
            // changed).
            //
            // It reports NO `Motion`, deliberately. Nothing draws `hero_auto`: it is a TIMER, not
            // an animator (the `Timer` class of `docs/retui-invalidation-design.md`, not its
            // `Ramp`), and the dispatcher delivers `Tick` to the page every loop iteration whether or not the
            // frame presents (`ui::idle`, "What this module does NOT do"), so the countdown runs
            // on a closed gate while the page is uncovered and the flip it ends in is what wakes
            // it — `outgoing` is set, and `moving` below reports the slide. Noting `Motion` on
            // every countdown tick made a still billboard present at the full frame rate forever:
            // every modal dismiss and every page pop came back to a Home that never went idle
            // (~24 ms of GPU a frame on the TV), and the next transition's first frame paid that
            // queue in its `glClear`.
            // `a_settled_hero_counting_down_lets_the_gate_close_and_still_flips` holds both halves.
            self.hero_auto = self.hero_auto - dt;
            if self.hero_auto <= 0.0 {
                self.hero_flip_cd = 0.0;
                self.flip(view, 1);
            }
        } else {
            self.hero_auto = HERO_AUTO_S;
        }
        self.snap
            .step(pinned_snap(self.snap_target, self.rows.len()), K_SNAP, dt);
        // ONE answer for "is the dive still running", read by the present gate below. See
        // `SNAP_REST_POS`/`SNAP_REST_VEL` for why both terms are needed.
        let snap_moving = (self.snap.pos - self.snap_target).abs() > SNAP_REST_POS
            || self.snap.vel.abs() > SNAP_REST_VEL;
        let engine_on_grid = self.focused_loc(cx.focus.current).is_some_and(Located::on_grid);
        let picture_is_grid = self.snap.pos >= 0.5;
        if engine_on_grid == picture_is_grid {
            self.visible_activation = None;
        }
        let visible_focus = self.visible_focus(cx.focus.current);
        let hero_focus = match self.focused_loc(visible_focus) {
            Some(Located::Hero(i)) if status_read(view).is_none() => Some(i),
            _ => None,
        };
        self.hero_pop.step(hero_focus, dt);
        let visible_cx: Cx<'_, H> = Cx {
            views: cx.views,
            tick: cx.tick,
            measure: cx.measure,
            press: cx.press,
            focus: crate::ui::machine::FocusRead {
                current: visible_focus,
            ..Default::default() },
            owner: cx.owner,
        };
        self.update_grid(view, &visible_cx, dt);

        let grid_item = self
            .focused_grid(visible_focus)
            .and_then(|(r, c)| self.item_at(view, r, c));
        let selected = self.selected_hero(view);
        let outgoing = self.outgoing_hero(view);
        self.backdrop.update(
            selected,
            outgoing,
            grid_item,
            self.carousel.as_ref(),
            self.snap.pos,
            dt,
        );
        self.prefetch(view);

        let moving = self.outgoing.is_some()
            || snap_moving
            || matches!(status_read(view), Some((_, StatusKind::Working, _)));
        if moving {
            fx.note(PresentEvent::Motion);
        }
        // Route-owned work is queued only after this read-only step has completed.
        fx.push(Fx::App(AppFx::StoreWork(StoreWork::Hubs)));
        fx.push(Fx::App(AppFx::StoreWork(StoreWork::BrowseDiscovery)));
    }

    fn prefetch(&self, view: HubsView<'_>) {
        use crate::ui::tex::Warm;
        if !(prefetch_armed(self.snap.pos, self.outgoing.is_some())
            && crate::ui::tex::source_idle())
        {
            return;
        }
        let mut order = [0i32; 2 * HERO_PREFETCH];
        let count = prefetch_order(
            self.carousel_index(view) as i32,
            view.hero_count() as i32,
            &mut order,
        );
        for &index in &order[..count] {
            let Some(hero) = view.hero(index as usize) else {
                continue;
            };
            if crate::ui::widgets::warm_tex_on(hero.item.sid, &hero.item.art, 1280, 720, 0)
                == Warm::Claimed
            {
                return;
            }
            if crate::ui::tex::logo_warm(hero.item.sid.raw(), hero_logo_rk(hero.item))
                == Warm::Claimed
            {
                return;
            }
        }
    }

    fn request_for_strip(elem: u32) -> Option<HomeReq> {
        Some(match elem {
            STRIP_HOME_ELEM => HomeReq::Tab(HomeTab::Home),
            STRIP_MOVIES_ELEM => HomeReq::Tab(HomeTab::Movies),
            STRIP_SHOWS_ELEM => HomeReq::Tab(HomeTab::Shows),
            STRIP_FAVORITES_ELEM => HomeReq::Tab(HomeTab::Favorites),
            STRIP_VIDEOS_ELEM => HomeReq::Tab(HomeTab::Videos),
            STRIP_SEARCH_ELEM => {
                crate::route::set_search_scope(None);
                HomeReq::Tab(HomeTab::Search)
            }
            STRIP_ACCOUNT_ELEM => HomeReq::Account,
            _ => return None,
        })
    }

    fn reseat<H: HomeLike>(&mut self, focus: FocusTarget<u32>, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        // Enter is queued behind this frame's Tick. Consume the CTA availability observed by
        // this seating request now, so that Tick cannot queue an implicit initial Hero seat
        // over the accepted target while the engine still holds its previous focus.
        self.cta_available = hero_group_len(H::hubs(cx)) > 0;
        fx.push(Fx::Deliver(
            MachineId::Instance(self.instance),
            Delivery::Screen(ScreenEvent::Enter(Enter::Fresh { focus })),
        ));
    }

    fn emit_item_menu<H: HomeLike>(&mut self, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        if self.snap.pos < 0.5 {
            // Holding OK on the hero opens the film's page, where the arrows have no other way to it.
            let view = H::hubs(cx);
            let on_hero = matches!(self.focused_loc(cx.focus.current), Some(Located::Hero(_)));
            if !on_hero || status_read(view).is_some() || self.selected_hero(view).is_none() {
                return Handled::No;
            }
            self.activate(HERO_CARD_ELEM, cx, fx);
            return Handled::Yes;
        }
        let Some((row, col)) = self.focused_grid(cx.focus.current) else {
            return Handled::No;
        };
        let Some(item) = self.item_at(H::hubs(cx), row, col) else {
            return Handled::No;
        };
        if item.rk.is_empty() {
            return Handled::No;
        }
        fx.push(Fx::App(AppFx::Home(HomeReq::ItemMenu {
            sid: item.sid,
            rk: item.rk.clone(),
        })));
        fx.invalidate(Provenance::Input);
        Handled::Yes
    }

    fn command<H: HomeLike>(
        &mut self,
        command: HomeCmd,
        cx: &Cx<'_, H>,
        fx: &mut Effects<'_, H>,
    ) -> Handled {
        match command {
            HomeCmd::FocusGrid { row, col } => {
                let Some(key) = self.dev_focus_key(row, col, cx) else {
                    return Handled::No;
                };
                self.reseat(FocusTarget::Elem(key), cx, fx);
            }
            HomeCmd::Hero => {
                self.strip_chosen = false;
                self.reseat(FocusTarget::ContainerGroup(HERO_GROUP), cx, fx);
            }
            HomeCmd::FocusStrip(tab) => {
                let elem = match tab {
                    HomeTab::Home => STRIP_HOME_ELEM,
                    HomeTab::Movies => STRIP_MOVIES_ELEM,
                    HomeTab::Shows => STRIP_SHOWS_ELEM,
                    HomeTab::Favorites => STRIP_FAVORITES_ELEM,
                    HomeTab::Videos => STRIP_VIDEOS_ELEM,
                    HomeTab::Search => STRIP_SEARCH_ELEM,
                };
                self.strip_chosen = true;
                self.reseat(
                    FocusTarget::Elem(FocusKey {
                        entry: self.entry,
                        elem,
                    }),
                    cx,
                    fx,
                );
            }
            HomeCmd::Flip(direction) => {
                if direction == 0 || !self.flip(H::hubs(cx), direction.signum()) {
                    return Handled::No;
                }
                fx.invalidate(Provenance::Input);
            }
            HomeCmd::SelectHero(index) | HomeCmd::PinHero(index) => {
                let view = H::hubs(cx);
                if view.hero_count() == 0 {
                    return Handled::No;
                }
                let index = (index.max(0) as usize).min(view.hero_count() - 1);
                let Some(hero) = view.hero(index) else {
                    return Handled::No;
                };
                let Some(identity) = Self::identity_of(hero.item) else {
                    return Handled::No;
                };
                self.carousel = Some(identity);
                self.outgoing = None;
                self.hero_slide.jump(1.0);
                if matches!(command, HomeCmd::PinHero(_)) {
                    self.hero_pinned = true;
                    crate::log(&format!("home: hero pinned at slot {index}"));
                }
                fx.invalidate(Provenance::Input);
            }
            HomeCmd::ItemMenu => return self.emit_item_menu(cx, fx),
        }
        Handled::Yes
    }

    fn activate<H: HomeLike>(&mut self, elem: u32, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        if elem == crate::screens::registry::CHROME_SETTINGS_ELEM {
            fx.push(Fx::App(AppFx::Loop(crate::screens::registry::LoopReq::AccountSettings)));
            return;
        }
        if let Some(req) = Self::request_for_strip(elem) {
            fx.push(Fx::App(AppFx::Home(req)));
            return;
        }
        let view = H::hubs(cx);
        if status_read(view).is_some_and(|(_, kind, _)| kind == StatusKind::Failed)
            && elem == HERO_PLAY_ELEM
            && plaintext_question::asks(self.plaintext.verdict())
        {
            // The server is on this network and only answers without encryption: *Connect*
            // asks the shared question rather than retrying what cannot succeed.
            if let Some(v) = self.plaintext.verdict() {
                let machine = v.machine_id.clone();
                let sid = crate::registry::id_of_machine(&machine);
                self.plaintext_alert.open(&machine, sid, MachineId::Instance(self.instance), fx);
                fx.invalidate(Provenance::Input);
            }
            return;
        }
        if status_read(view).is_some() && elem == HERO_PLAY_ELEM {
            fx.push(Fx::App(AppFx::Store(
                StoreId::Hubs,
                StoreCmd::Hubs(HubsCmd::Retry),
            )));
            return;
        }
        let elem = self.activation_elem(elem);
        let Some(located) = self.locate(elem) else {
            return;
        };
        let (item, req) = match located {
            Located::Hero(0) => {
                let Some(item) = self.selected_hero(view).map(|h| h.item) else {
                    return;
                };
                let resume_ns = crate::metadata::resume_ns(item.resume_ms, item.dur_ns / 1_000_000);
                (
                    item,
                    HomeReq::Play {
                        sid: item.sid,
                        rk: item.rk.clone(),
                        resume_ns,
                    },
                )
            }
            Located::Hero(1) => {
                let Some(item) = self.selected_hero(view).map(|h| h.item) else {
                    return;
                };
                (
                    item,
                    HomeReq::Detail {
                        sid: item.sid,
                        rk: item.rk.clone(),
                    },
                )
            }
            Located::Hero(_) => return,
            // A "Mis medios" card IS its destination: the same `HomeTab` the strip's pill for
            // that kind sends, so the card and the pill can never open different pages.
            Located::Library(i) => {
                let Some(card) = self.libraries.get(i) else { return };
                fx.push(Fx::App(AppFx::Home(HomeReq::Tab(card.tab))));
                return;
            }
            Located::Item(row, col) => {
                let Some(item) = self.item_at(view, row, col) else {
                    return;
                };
                if self
                    .rows
                    .get(row)
                    .is_some_and(|h| h.identity == HomeHubIdentity::ContinueWatching)
                {
                    let resume_ns =
                        crate::metadata::resume_ns(item.resume_ms, item.dur_ns / 1_000_000);
                    (
                        item,
                        HomeReq::Play {
                            sid: item.sid,
                            rk: item.rk.clone(),
                            resume_ns,
                        },
                    )
                } else {
                    (
                        item,
                        HomeReq::Detail {
                            sid: item.sid,
                            rk: item.rk.clone(),
                        },
                    )
                }
            }
        };
        if !item.rk.is_empty() {
            fx.push(Fx::App(AppFx::Home(req)));
        }
    }

    fn draw_page<H: HomeLike>(&mut self, f: &mut DrawFrame<'_, '_, H>) {
        crate::gfx::frame_clear_theme();
        // **How far this page has left its head, for the shared bar's brand.** Home's head is the
        // billboard, and two motions leave it: the DIVE (`snap`, 0..1 across the billboard→grid
        // transition, which one wheel tick starts) and the shelf scroll (`scroll_y`, px) once the
        // grid is live. The brand rides the larger of the two, so the dive alone already takes it
        // away and coming back up the shelves brings it back as the page reaches its head.
        f.scrolled_to(
            crate::ui::widgets::brand_scroll(self.grid.scroll_y.pos)
                .max(self.snap.pos.clamp(0.0, 1.0)),
        );
        let view = H::hubs(f.cx);
        let visible_focus = self.visible_focus(f.focus.current);
        let env = self.env(0.0);
        let focus = self.focused_loc(visible_focus);
        let grid_focus = self.focused_grid(visible_focus);
        let p = f.painter.alpha(f.page_alpha);
        let slide = self.slide_offsets();
        crate::ui::profile::phase("hm.backdrop", || self.backdrop.draw(p, &env, slide));
        if env.hero_a > 0.01 {
            crate::ui::profile::phase("hm.hero", || {
                self.draw_hero(
                    view,
                    &env,
                    p.alpha(env.hero_a),
                    f.page_alpha,
                    focus,
                    f.measure,
                    f.press.scale,
                )
            });
        }
        crate::ui::profile::phase("hm.libraries", || {
            self.draw_libraries(&env, p, focus, f.measure)
        });
        crate::ui::profile::phase("hm.grid", || {
            self.draw_grid(view, &env, p, f.press.scale, grid_focus, f.measure)
        });
        crate::ui::profile::phase("hm.status", || self.draw_status(view, &env, p, focus));
        crate::ui::testpat::underlay(p);
        crate::ui::testpat::draw(p);
        if !self.plaintext_alert.visible() {
            // the question owns the pointer while it is up; nothing under it is a target
            self.record_stops(f, view);
        }
        self.plaintext_alert.draw(f, self.entry);
    }

    /// **"Mis medios": the reference's row of library destinations.** A 40px heading, then four
    /// 16:9 cards on a diagonal wash — each one a real library of this server, its own name in the
    /// middle and again as its caption — fading out with the head as the dive takes the panel.
    ///
    /// The card has no artwork: a Jellyfin hub carries none for a library, so the reference's
    /// gradient IS its face, keyed on the KIND so two destinations never look alike.
    fn draw_libraries(
        &self,
        env: &Env,
        p: Painter,
        focus: Option<Located>,
        measure: &dyn Measure,
    ) {
        if self.libraries.is_empty() || env.sp > 0.5 {
            return;
        }
        let a = (1.0 - env.sp / 0.5).clamp(0.0, 1.0);
        let p = p.alpha(a);
        let heading = crate::i18n::msg::browse_home_my_media_c();
        Label::new(heading.as_ptr(), theme::size::TITLE, theme::TEXT_PRIMARY)
            .bold()
            .draw(p, Rect::new(crate::ui::consts::MARGIN_ART_X, crate::ui::landing_hero::libraries_top(), 0.0, 0.0));
        for (index, card) in self.libraries.iter().enumerate() {
            let base = crate::ui::landing_hero::library_card(index);
            // The mockup's `.fc` focus: accent outline at 4px offset AND `transform: scale(1.03)`.
            let r = if focus == Some(Located::Library(index)) {
                base.scaled(theme::CARD_FOCUS_SCALE)
            } else {
                base
            };
            let (top, bottom) = library_face(card.tab);
            let mut drew_art = false;
            if !card.thumb.is_empty() {
                let (tex, tw, th) =
                    crate::ui::widgets::resolve_tex_wh_on(crate::jellyfin::SERVER_ID, &card.thumb, 960, 540, 0);
                if tex != 0 {
                    // The library's own cover, cropped to fill the card exactly as a poster's art
                    // is; the same rounded face as the gradient tile it replaces, under a dim
                    // wash so the library's name centred on it stays legible.
                    let uv = r.cover_uv(tw, th, crate::ui::Crop::Centre);
                    p.tex_uv(tex, uv, r, LIBRARY_RAD, theme::with_a(theme::TINT_WHITE, 1.0));
                    let dim = theme::with_a(theme::CHROME_GROUND, 0.42);
                    p.rect(r, LIBRARY_RAD, dim, dim, 0.0);
                    drew_art = true;
                }
            }
            if !drew_art {
                p.rect(r, LIBRARY_RAD, top, bottom, 0.0);
            }
            // **The label only on the gradient fallback.** The server's library cover already
            // carries the library's own name (owner, 2026-12-16: "películas y series en home
            // están escritas dos veces, una encima de otra"), so painting our 40/600 word over
            // the cover printed it twice. An artless library keeps the label in the card's
            // middle; nothing goes under the card (#508).
            if let Some(label) = library_overlay_label(card, drew_art) {
                if let Ok(text) = std::ffi::CString::new(label) {
                    Label::new(text.as_ptr(), theme::size::TITLE, theme::LIBRARY_LABEL)
                        .bold()
                        .h(crate::ui::label::HAlign::Center)
                        .v(crate::ui::label::VAlign::Middle)
                        .draw(p, r);
                }
            }
            // The reference's focus face: a 4px accent outline at 4px offset — drawn at the
            // card's own radius, and OUTSIDE the plate so it reads as a ring around it.
            if focus == Some(Located::Library(index)) {
                p.rring(r.inset(-4.0), LIBRARY_RAD + 4.0, 4.0, theme::with_a(theme::accent(), a));
            }
        }
        let _ = measure;
    }

    fn draw_hero(
        &self,
        view: HubsView<'_>,
        env: &Env,
        p: Painter,
        page_alpha: f32,
        focus: Option<Located>,
        measure: &dyn Measure,
        press_scale: f32,
    ) {
        let Some(hero) = self.selected_hero(view) else {
            return;
        };
        if let Some((out_x, in_x)) = self.slide_offsets() {
            if let Some(old) = self.outgoing_hero(view) {
                let po = p.translate(out_x, 0.0);
                hero_content(old.item, display_source(old.source), po, out_x, measure);
                self.draw_hero_actions(old.item, env, po, out_x, false, page_alpha, focus, measure, press_scale);
            }
            let pi = p.translate(in_x, 0.0);
            hero_content(hero.item, display_source(hero.source), pi, in_x, measure);
            self.draw_hero_actions(hero.item, env, pi, in_x, true, page_alpha, focus, measure, press_scale);
        } else {
            hero_content(hero.item, display_source(hero.source), p, 0.0, measure);
            self.draw_hero_actions(hero.item, env, p, 0.0, true, page_alpha, focus, measure, press_scale);
        }
        // The pointer on the card: the library cards' own outline, outside the plate.
        if focus == Some(Located::Hero(1)) && status_read(view).is_none() {
            let (gap, w) = (4.0, 4.0);
            p.rring(landing_hero::CARD.inset(-gap - w), landing_hero::CARD_RAD + gap + w, w, theme::accent());
        }
        if view.hero_count() > 1 {
            // Inside the card's bottom-right corner, where the reference puts them: the row's
            // right edge is the ring's inner margin and its foot the art's own.
            let dots = PageDots::new(view.hero_count()).active(self.carousel_index(view));
            let x = landing_hero::CARD_INNER.x + landing_hero::CARD_INNER.w - 36.0 - dots.width();
            let y = landing_hero::CARD_INNER.y + landing_hero::CARD_INNER.h - 28.0 - 10.0;
            dots.at(x, y).draw(env, p);
        }
    }

    fn draw_hero_actions(
        &self,
        hero: &CatalogMovie,
        env: &Env,
        p: Painter,
        dx: f32,
        live: bool,
        page_alpha: f32,
        focus: Option<Located>,
        measure: &dyn Measure,
        press_scale: f32,
    ) {
        let resumes = crate::metadata::resume_ns(hero.resume_ms, hero.dur_ns / 1_000_000) > 0;
        let label = if resumes { crate::i18n::msg::browse_home_continue_c() } else { crate::i18n::msg::browse_detail_play_c() };
        let row_y = hero_row_y(hero);
        let pill = Rect::new(
            HERO_COPY_X,
            row_y,
            hero_pill_w(measure, label),
            HERO_CTRL_D,
        );
        if !on_axis(
            HERO_COPY_X + dx,
            pill.x + pill.w - MARGIN_X,
            SCR_W,
            0.0,
        ) {
            return;
        }
        let may_read = live && dx.abs() < 0.5 && page_alpha >= 0.999;
        let palette = crate::gfx::sample_control_ground(
            [pill.x + dx, pill.y, pill.w, pill.h],
            may_read,
        )
        .map(ControlPalette::ambient)
        .unwrap_or_default();
        let pop = |i| if live { self.hero_pop.scale_with(i, press_scale) } else { 1.0 };
        // **The reference's primary button**: a solid accent plate with the comp's own ink. Focus
        // is the small zoom and the mockup's accent focus ring, never a white repaint (owner,
        // 2026-12-16 and 2026-12-17: the white highlight on Continuar and Info is not the mockup).
        let primary = focus == Some(Located::Hero(0));
        let (fill, ink) = (theme::accent(), theme::ink_on_accent());
        let primary_scale = pop(0);
        Button::new(label.as_ptr(), theme::size::CAPTION, pill)
            .icon(Icon::Play)
            .style(ControlStyle::Custom { fill, ink })
            .focused(false)
            .palette(palette)
            .scale(primary_scale)
            .draw(env, p);
        if primary {
            let w = theme::CONTROL_FOCUS_W;
            let out = theme::CONTROL_FOCUS_OFFSET + w * 0.5;
            let r = pill.scaled(primary_scale);
            let ring = r.inset(-out);
            p.rring(ring, ring.h * 0.5, w, theme::accent());
        }
    }

    fn draw_grid(
        &self,
        view: HubsView<'_>,
        env: &Env,
        p: Painter,
        press_scale: f32,
        focused: Option<(usize, usize)>,
        measure: &dyn Measure,
    ) {
        for row in 0..self.rows.len() {
            let Some(hub) = self.hub(view, row) else {
                continue;
            };
            let row_y = self.grid.shelves[row].base_y;
            // The shelf spans from its heading's line — ABOVE the cards — to the bottom of its
            // label band. Culling by the card rect alone left a heading already on screen undrawn
            // until the first card pixel crossed the bottom edge, so it popped in mid-scroll.
            let top = heading_y(row_y, self.grid.shelves[row].lift());
            let bottom = row_y + self.row_card(row).1 + self.grid.shelves[row].under_band();
            if !on_axis(top, bottom - top, SCR_H, 0.0) {
                continue;
            }
            {
                // **A heading is drawn whenever it is on screen**, not only once the dive starts.
                // It was gated on `sp` while the billboard was full-bleed and the first shelf
                // only PEEKED: its heading would have been a line hanging under the artwork. The
                // hero is a card now and the first section starts below it as a section always
                // should, with its own name — the reference draws it, and the cull above is what
                // keeps an off-screen heading out.
                card_row::draw_heading(
                    p,
                    hub.title,
                    hub.source,
                    MARGIN_X,
                    heading_y(row_y, self.grid.shelves[row].lift()),
                    f32::INFINITY,
                    measure,
                );
            }
            for (col, item) in hub.items.iter().take(MAX_ITEMS).enumerate() {
                if focused == Some((row, col)) && env.sp > 0.5 {
                    continue;
                }
                let x = self.row_card_x(row, col, self.grid.eff_scroll(row, env.sp));
                if !on_axis(x, self.row_card(row).0, SCR_W, GLOW_PAD) {
                    continue;
                }
                let (rect, scale) = self.drawn_card_geometry(row, col, 1.0);
                let art = self.row_art(row, item);
                // A shelf names every card it shows, not only the one the cursor is on: the same
                // block the focused cell wears, in `LabelInk::Rest`'s dimmer ink.
                let cw = self.rows[row].identity == HomeHubIdentity::ContinueWatching;
                let mut caption = if cw {
                    card_row::TileLabel::played(&item.title)
                } else {
                    card_row::TileLabel::title(&item.title)
                };
                caption.caption = card_row::focused_caption(item, cw);
                card_row::draw_tile(p, art, rect, scale, self.row_style(row), item.resume_frac());
                let caption = caption.revealed(self.grid.shelves[row].band_reveal());
                card_row::draw_tile_caption(p, rect, scale, self.row_style(row), &caption, measure);
            }
        }
        self.draw_focused_cell(view, env, p, press_scale, focused, measure);
    }

    fn draw_focused_cell(
        &self,
        view: HubsView<'_>,
        env: &Env,
        p: Painter,
        press_scale: f32,
        focused: Option<(usize, usize)>,
        measure: &dyn Measure,
    ) {
        let Some((row, col)) = focused.filter(|_| env.sp > 0.5) else {
            return;
        };
        let Some(hub) = self.hub(view, row) else {
            return;
        };
        let Some(item) = hub.items.get(col) else {
            return;
        };
        let (rect, scale) = self.drawn_card_geometry(row, col, press_scale);
        let cw = self.rows[row].identity == HomeHubIdentity::ContinueWatching;
        let mut label = if cw {
            card_row::TileLabel::played(&item.title)
        } else {
            card_row::TileLabel::title(&item.title)
        };
        label.caption = card_row::focused_caption(item, cw);
        let count = hub.items.len().min(MAX_ITEMS);
        // The grid draws at `scroll_x * snap` ([`Grid::eff_scroll`]), so the lag it still owes does too.
        let sty = *self.row_style(row);
        let lag = self.grid.shelves[row].settle_lag(count, col, &sty) * self.snap.pos;
        let label = label.revealed(self.grid.shelves[row].band_reveal()).settling(lag);
        let art = self.row_art(row, item);
        card_row::draw_focused(
            p,
            art,
            rect,
            scale,
            self.row_style(row),
            item.resume_frac(),
            &label,
            measure,
        );
    }

    /// One drawn rectangle for the tile painter and the input map, including the press bounce.
    fn drawn_card_geometry(&self, row: usize, col: usize, press_scale: f32) -> (Rect, f32) {
        let scale = self.grid.shelves[row].scale(col)
            * if press_scale > 0.0 { press_scale } else { 1.0 };
        let (w, h) = self.row_card(row);
        let rect = Rect::new(
            self.row_card_x(row, col, self.grid.eff_scroll(row, self.snap.pos)),
            self.grid.shelves[row].base_y + self.row_card_dy(row),
            w,
            h,
        )
        .scaled(scale);
        (rect, scale)
    }

    fn draw_status(&self, view: HubsView<'_>, env: &Env, p: Painter, focus: Option<Located>) {
        let Some(overlay) = status_overlay(view, &self.plaintext) else {
            return;
        };
        overlay
            .phase(self.status_ms as u32)
            .focused(focus == Some(Located::Hero(0)))
            .draw(env, p);
    }

    pub(crate) fn record_stops<H: HomeLike>(&self, f: &mut DrawFrame<'_, '_, H>, view: HubsView<'_>) {
        let focus = f.focus.current;
        let status = status_read(view);
        let hero_len = if status.is_some() {
            usize::from(status.is_some_and(|(_, _, a)| a.is_some()))
        } else {
            HERO_NBTN
        };
        if self.snap.pos < 0.5 {
            // The card first: Play sits on it, and the last stop under the pointer wins.
            for i in (0..hero_len).rev() {
                let elem = if i == 0 {
                    HERO_PLAY_ELEM
                } else {
                    HERO_CARD_ELEM
                };
                // Mid-slide two films share the card, so a click on it could open the wrong one.
                if elem == HERO_CARD_ELEM && self.outgoing.is_some() && self.hero_slide.pos < 0.9 {
                    continue;
                }
                let Some(placed) = Focusable::<H>::place(self, &elem, f.cx, At::Drawn) else {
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
                        activate: Activate::Press,
                    },
                );
            }
            // The row's cards are stops on the same head as the hero's buttons.
            for i in 0..self.libraries.len() {
                let elem = LIBRARY_ELEM + i as u32;
                let Some(placed) = Focusable::<H>::place(self, &elem, f.cx, At::Drawn) else {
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
                        activate: Activate::Press,
                    },
                );
            }
        }
        if self.snap.pos >= 0.5 {
            for row in &self.rows {
                // Keep the whole focused row hoverable while vertical reveal is in flight.
                // Other partially visible rows must not steal focus as they pass the pointer.
                let row_focused = focus.is_some_and(|key| {
                    key.entry == self.entry && row.elems.contains(&key.elem)
                });
                for &elem in &row.elems {
                    let Some(placed) = Focusable::<H>::place(self, &elem, f.cx, At::Drawn) else {
                        continue;
                    };
                    let fully_visible = placed.rest_rect.y >= 40.0
                        && placed.rest_rect.y + placed.rest_rect.h <= SCR_H - 20.0;
                    let hover = if fully_visible || row_focused {
                        Hover::Focus
                    } else {
                        Hover::OnlyIfFocused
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
                            hover,
                            activate: Activate::Press,
                        },
                    );
                }
            }
        }
    }

    pub(crate) fn hero_item<'a, H: HomeLike>(&self, cx: &Cx<'a, H>) -> Option<&'a CatalogMovie> {
        self.selected_hero(H::hubs(cx)).map(|h| h.item)
    }

    pub(crate) fn focused_item<'a, H: HomeLike>(
        &self,
        focus: Option<FocusKey<u32>>,
        cx: &Cx<'a, H>,
    ) -> Option<&'a CatalogMovie> {
        let view = H::hubs(cx);
        match self.focused_loc(focus)? {
            Located::Hero(_) => self.selected_hero(view).map(|h| h.item),
            Located::Item(row, col) => self.item_at(view, row, col),
            // A library card is a DESTINATION, not an item: the probe and the focus read-out
            // report no title for it.
            Located::Library(_) => None,
        }
    }

    pub(crate) fn grid_position<H: HomeLike>(
        &self,
        focus: Option<FocusKey<u32>>,
        _cx: &Cx<'_, H>,
    ) -> Option<(usize, usize)> {
        self.focused_grid(focus)
    }

    /// How many cards shelf `row` holds, once the catalog has projected it.
    #[cfg(feature = "devtriggers")]
    pub(crate) fn shelf_len(&self, row: usize) -> Option<usize> {
        self.rows.get(row).map(|projection| projection.elems.len())
    }

    /// Diagnostic view of the actual animated state: snap, retained shelf offset,
    /// shelf velocity. No second motion owner or stored telemetry state.
    #[cfg(feature = "devtriggers")]
    pub(crate) fn motion_witness(&self, row: usize) -> Option<[f32; 3]> {
        self.rows.get(row)?;
        Some([self.snap.pos, self.grid.shelves[row].scroll_x(), self.grid.shelves[row].scroll_velocity()])
    }

    pub(crate) fn snap_target(&self) -> f32 {
        self.snap_target
    }

    /// Where the hero-to-grid dive actually IS this frame (`snap_target` is where it is going).
    /// The frame-drop line carries both, so a slow frame can be placed on the dive's curve.
    pub(crate) fn snap_pos(&self) -> f32 {
        self.snap.pos
    }

    pub(crate) fn focused_rect<H: HomeLike>(
        &self,
        focus: Option<FocusKey<u32>>,
        cx: &Cx<'_, H>,
        at: At,
    ) -> Option<Rect> {
        let key = focus.filter(|k| k.entry == self.entry)?;
        self.focused_grid(Some(key))?;
        Focusable::<H>::place(self, &key.elem, cx, at).map(|p| p.rect)
    }

    pub(crate) fn redraw_focused<H: HomeLike>(
        &self,
        f: &mut DrawFrame<'_, '_, H>,
        focus: Option<FocusKey<u32>>,
    ) {
        let Some(key) = focus.filter(|k| k.entry == self.entry) else {
            return;
        };
        let Some((row, col)) = self.focused_grid(Some(key)) else {
            return;
        };
        let view = H::hubs(f.cx);
        let env = self.env(0.0);
        let p = f.painter.alpha(f.page_alpha);
        let cut = crate::ui::widgets::TOP_BAR_BOTTOM;
        let _clip = f.clip(p, Rect::new(0.0, cut, SCR_W, SCR_H - cut));
        self.draw_focused_cell(view, &env, p, f.press.scale, Some((row, col)), f.measure);
    }

    pub(crate) fn dev_focus_key<H: HomeLike>(
        &self,
        row: usize,
        col: usize,
        _cx: &Cx<'_, H>,
    ) -> Option<FocusKey<u32>> {
        Some(FocusKey {
            entry: self.entry,
            elem: *self.rows.get(row)?.elems.get(col)?,
        })
    }
}

impl LogicalState for HomeScreen {
    fn write(&self, c: &mut Canon) {
        // Exhaustive field census. Entry/instance identity is encoded by Navigation; spinner
        // phase and backdrop resources only paint. Every motion value queried by input/reveal
        // is encoded below, including velocities that determine the next Tick's answer.
        let Self { entry: _, instance: _, groups: _, items: _, next_group: _, next_elem: _,
            rows: _, libraries: _, projected_generation: _, restored_scroll: _, restore_reveal: _, carousel: _,
            outgoing: _, hero_flip_cd: _, hero_slide: _, hero_dir: _, hero_auto: _, hero_pinned: _, covered: _,
            snap_target: _,
            visible_activation: _, cta_available: _, strip_chosen: _, snap: _, status_ms: _,
            hero_pop: _, backdrop: _, grid: _,
            // The plaintext question is the grant table's (`grant::offers`), which no
            // recording can raise, and its alert only paints over a failed read-out.
            plaintext: _, plaintext_alert: _ } = self;
        c.f32(self.snap_target)
            .f32(self.snap.pos).f32(self.snap.vel)
            .f32(self.hero_flip_cd)
            .f32(self.hero_auto)
            .bool(self.covered)
            .option(self.visible_activation, |c, elem| {
                c.u32(elem);
            })
            .bool(self.cta_available)
            .bool(self.strip_chosen)
            .u32(self.next_group)
            .u32(self.next_elem)
            .seq(self.groups.len());
        for key in &self.groups {
            write_hub_identity(&key.identity, c);
            c.u32(key.group);
        }
        c.seq(self.items.len());
        for key in &self.items {
            write_item_identity(&key.identity, c);
            c.u32(key.elem).u32(key.last_row).u32(key.last_col);
        }
        // "Mis medios": the row decides focus geometry and what a press does, so it is state.
        c.seq(self.libraries.len());
        for card in &self.libraries {
            c.u32(match card.tab {
                HomeTab::Movies => 0,
                HomeTab::Shows => 1,
                HomeTab::Videos => 2,
                HomeTab::Home => 3,
                HomeTab::Favorites => 4,
                HomeTab::Search => 5,
            })
            .str(&card.title);
        }
        c.option(self.carousel.as_ref(), |c, (sid, rk)| {
            c.u32(u32::from(sid.raw())).str(rk);
        });
        c.option(self.outgoing.as_ref(), |c, (sid, rk)| {
            c.u32(u32::from(sid.raw())).str(rk);
        });
        c.f32(self.hero_slide.pos).f32(self.hero_slide.vel).f32(self.hero_dir);
        self.hero_pop.write_motion(c);
        c.option(self.projected_generation, |c, generation| { c.u32(generation); });
        c.f32(self.grid.scroll_y.pos).f32(self.grid.scroll_y.vel)
            .f32(self.grid.scroll_target).seq(self.rows.len());
        for (index, row) in self.rows.iter().enumerate() {
            write_hub_identity(&row.identity, c);
            c.u32(row.group.0).seq(row.elems.len());
            for elem in &row.elems { c.u32(*elem); }
            self.grid.shelves[index].write_motion(c);
        }
        c.seq(self.restored_scroll.len());
        for &(group, scroll) in &self.restored_scroll { c.u32(group).f32(scroll); }
        c.bool(self.restore_reveal);
    }

    fn probe(&self, out: &mut String) {
        out.push_str("home");
    }
}

impl<H: HomeLike> Focusable<H> for HomeScreen {
    fn groups(&self, cx: &Cx<'_, H>, out: &mut Vec<GroupSpec>) {
        if self.plaintext_alert.groups(out) {
            return;
        }
        let view = H::hubs(cx);
        let hero_len = hero_group_len(view);
        let row_y = self
            .selected_hero(view)
            .map_or(HERO_TEXT_TOP, |hero| hero_row_y(hero.item));
        let hero_end = self
            .hero_button_rect(view, 0, cx.measure)
            .unwrap_or(Rect::new(HERO_COPY_X, row_y, 0.0, HERO_CTRL_D));
        out.push(GroupSpec {
            id: HERO_GROUP,
            kind: GroupKind::Row { wrap: false },
            seat: Seat::First,
            // The hero is reached only through declared strip/first-shelf links. Its fixed
            // billboard extent remains on the page while folded and must never win a geometric
            // search from a lower shelf.
            reachable: AxisMask(0),
            edge: [
                EdgeRule::Geometric,
                EdgeRule::Geometric,
                EdgeRule::Screen,
                EdgeRule::Screen,
            ],
            extent: Rect::new(
                HERO_COPY_X,
                row_y,
                hero_end.x + hero_end.w - HERO_COPY_X,
                HERO_CTRL_D,
            ),
            len: hero_len,
            // A film's hero answers a HOLD (its page), so it arms the card's press. The failure
            // read-out has nothing to hold for: a slow press on Retry must still retry.
            elem: if status_read(view).is_some() { ElemKind::Control } else { ElemKind::Card },
        });
        // **"Mis medios" is a focus row of its own**, reached through links like the hero (its
        // cards are the user's libraries, not part of the billboard), and only while the page is
        // on its head — see `libraries_visible`.
        if self.libraries_visible() {
            let first = crate::ui::landing_hero::library_card(0);
            let last = crate::ui::landing_hero::library_card(self.libraries.len() - 1);
            out.push(GroupSpec {
                id: LIBRARY_GROUP,
                kind: GroupKind::Row { wrap: false },
                seat: Seat::First,
                reachable: AxisMask(0),
                edge: [
                    EdgeRule::Geometric,
                    EdgeRule::Geometric,
                    EdgeRule::Screen,
                    EdgeRule::Screen,
                ],
                extent: Rect::new(
                    crate::ui::consts::MARGIN_ART_X,
                    first.y,
                    last.x + last.w - crate::ui::consts::MARGIN_ART_X,
                    first.h,
                ),
                len: self.libraries.len(),
                elem: ElemKind::Control,
            });
        }
        let band_row = self.band_row(cx.focus.current, 0);
        for (row, projection) in self.rows.iter().enumerate() {
            let top = GRID_TOP_Y + self.shelf_top_banded(row, band_row) - self.grid.scroll_target;
            out.push(GroupSpec {
                id: projection.group,
                kind: GroupKind::Row { wrap: false },
                seat: Seat::Nearest,
                reachable: AxisMask::BOTH,
                edge: [
                    EdgeRule::Geometric,
                    EdgeRule::Geometric,
                    EdgeRule::Stop,
                    EdgeRule::Stop,
                ],
                extent: Rect::new(
                    self.row_style(row).margin_x,
                    top + CARD_DY,
                    SCR_W - 2.0 * self.row_style(row).margin_x,
                    self.row_style(row).h + card_row::UNDER_LABEL_H,
                ),
                len: projection.elems.len(),
                elem: ElemKind::Card,
            });
        }
    }

    fn group_of(&self, key: &u32, cx: &Cx<'_, H>) -> Option<GroupId> {
        if let Some(answer) = self.plaintext_alert.group_of(*key) {
            return answer;
        }
        match self.locate(*key)? {
            Located::Hero(index) => (index < hero_group_len(H::hubs(cx))).then_some(HERO_GROUP),
            Located::Library(index) => {
                (index < self.libraries.len()).then_some(LIBRARY_GROUP)
            }
            Located::Item(row, _) => self.rows.get(row).map(|r| r.group),
        }
    }

    fn neighbour(&self, key: FocusKey<u32>, dir: Dir, _cx: &Cx<'_, H>) -> Step<u32> {
        if let Some(step) = self.plaintext_alert.neighbour(key, dir) {
            return step;
        }
        let next = match self.locate(key.elem) {
            Some(Located::Hero(i)) => match dir {
                Dir::Left if i > 0 => Some(HERO_PLAY_ELEM),
                _ => None,
            },
            Some(Located::Library(i)) => match dir {
                Dir::Left if i > 0 => Some(LIBRARY_ELEM + i as u32 - 1),
                Dir::Right if i + 1 < self.libraries.len() => Some(LIBRARY_ELEM + i as u32 + 1),
                _ => None,
            },
            Some(Located::Item(row, col)) => match dir {
                Dir::Left if col > 0 => self
                    .rows
                    .get(row)
                    .and_then(|r| r.elems.get(col - 1))
                    .copied(),
                Dir::Right => self
                    .rows
                    .get(row)
                    .and_then(|r| r.elems.get(col + 1))
                    .copied(),
                _ => None,
            },
            // One element, LEFT/RIGHT inert; UP/DOWN are the group's doors.
            None => None,
        };
        next.map(|elem| {
            Step::Move(FocusKey {
                entry: key.entry,
                elem,
            })
        })
        .unwrap_or(Step::Edge)
    }

    fn place(&self, key: &u32, cx: &Cx<'_, H>, at: At) -> Option<Placed> {
        if let Some(placed) = self.plaintext_alert.place(*key) {
            return placed;
        }
        let view = H::hubs(cx);
        match self.locate(*key)? {
            Located::Hero(index) => {
                let mut base = self.hero_button_rect(view, index, cx.measure)?;
                if status_read(view).is_some() {
                    // StatusOverlay's lone action has no focus pop or press scale by design.
                    return Some(Placed { rect: base, rest_rect: base, clip: Rect::FULL,
                        index: Some(index as u32) });
                }
                if index == 1 {
                    // The card is the pointer's area: it neither pops nor slides with its film.
                    return Some(Placed { rect: base, rest_rect: base, clip: Rect::FULL,
                        index: Some(index as u32) });
                }
                if matches!(at, At::Drawn) {
                    base.x += self.slide_offsets().map_or(0.0, |(_, incoming)| incoming);
                }
                let scale = match at {
                    At::Drawn => self.hero_pop.scale_with(index, cx.press.scale),
                    At::SpringTarget => {
                        if self.focused_loc(cx.focus.current) == Some(Located::Hero(index)) {
                            crate::ui::widgets::CTRL_FOCUS_SCALE
                        } else {
                            1.0
                        }
                    }
                };
                Some(Placed {
                    rect: base.scaled(scale),
                    rest_rect: base.scaled(crate::ui::widgets::CTRL_FOCUS_SCALE),
                    clip: Rect::FULL,
                    index: Some(index as u32),
                })
            }
            // **A library card, at its own rect.** Its frame is a function of its column (the
            // reference's four columns), so the focus group, the hit map and the draw all read
            // one expression. It POPS like the hero's buttons do, which is the reference's
            // `.fc:hover { transform: scale(1.03) }`.
            Located::Library(index) => {
                if index >= self.libraries.len() {
                    return None;
                }
                let base = crate::ui::landing_hero::library_card(index);
                let focused = matches!(at, At::SpringTarget)
                    && self.focused_loc(cx.focus.current) == Some(Located::Library(index));
                let scale = if focused { crate::ui::widgets::CTRL_FOCUS_SCALE } else { 1.0 };
                Some(Placed {
                    rect: base.scaled(scale),
                    rest_rect: base.scaled(crate::ui::widgets::CTRL_FOCUS_SCALE),
                    clip: Rect::FULL,
                    index: Some(index as u32),
                })
            }
            Located::Item(row, col) => {
                let shelf = self.grid.shelves.get(row)?;
                let snap = match at {
                    At::Drawn => self.snap.pos,
                    At::SpringTarget => self.snap_target,
                };
                let y = match at {
                    At::Drawn => shelf.base_y,
                    At::SpringTarget => {
                        let focus_row = self
                            .focused_grid(cx.focus.current)
                            .map(|(r, _)| r)
                            .unwrap_or(row);
                        GRID_TOP_Y + self.shelf_top_settled(row, focus_row) - self.grid.scroll_target
                    }
                };
                let (cw, ch) = self.row_card(row);
                let base = Rect::new(
                    self.row_card_x(row, col, self.grid.eff_scroll(row, snap)),
                    y + CARD_DY,
                    cw,
                    ch,
                );
                let scale = match at {
                    At::Drawn => shelf.scale(col),
                    At::SpringTarget => {
                        if self.focused_grid(cx.focus.current) == Some((row, col)) {
                            self.row_style(row).focus_scale
                        } else {
                            1.0
                        }
                    }
                };
                Some(Placed {
                    rect: if matches!(at, At::Drawn) {
                        let focused = self.snap.pos > 0.5
                            && self.focused_grid(self.visible_focus(cx.focus.current)) == Some((row, col));
                        self.drawn_card_geometry(row, col, if focused { cx.press.scale } else { 1.0 }).0
                    } else { base.scaled(scale) },
                    rest_rect: base.scaled(self.row_style(row).focus_scale),
                    clip: Rect::new(
                        0.0,
                        crate::ui::widgets::TOP_BAR_BOTTOM,
                        SCR_W,
                        SCR_H - crate::ui::widgets::TOP_BAR_BOTTOM,
                    ),
                    index: Some(col as u32),
                })
            }
        }
    }

    fn reconcile(&self, want: FocusKey<u32>, cx: &Cx<'_, H>) -> FocusKey<u32> {
        if let Some(key) = self.plaintext_alert.reconcile(want) {
            return key;
        }
        if let Some(located) = self.locate(want.elem) {
            let valid = match located {
                Located::Hero(index) => index < hero_group_len(H::hubs(cx)),
                // A library card is valid while its column exists AND the row is on the head:
                // the row is not a focus stop once the grid owns the panel.
                Located::Library(index) => self.libraries_visible() && index < self.libraries.len(),
                Located::Item(_, _) => true,
            };
            if valid {
                return want;
            }
        }
        if let Some(saved) = self.items.iter().find(|k| k.elem == want.elem) {
            let hub_identity = match &saved.identity {
                HomeItemIdentity::Item { hub, .. } | HomeItemIdentity::Slot { hub, .. } => hub,
            };
            if let Some(row) = self.rows.iter().find(|r| &r.identity == hub_identity)
                .or_else(|| self.rows.get((saved.last_row as usize).min(self.rows.len().saturating_sub(1)))) {
                let col = (saved.last_col as usize).min(row.elems.len().saturating_sub(1));
                if let Some(&elem) = row.elems.get(col) {
                    return FocusKey {
                        entry: want.entry,
                        elem,
                    };
                }
            }
        }
        self.rows
            .iter()
            .find_map(|r| r.elems.first().copied())
            .map(|elem| FocusKey {
                entry: want.entry,
                elem,
            })
            .unwrap_or(FocusKey {
                entry: want.entry,
                elem: HERO_PLAY_ELEM,
            })
    }

    fn seat(&self, group: GroupId, from: Placed, _cx: &Cx<'_, H>) -> FocusKey<u32> {
        if let Some(key) = self.plaintext_alert.seat(group, self.entry) {
            return key;
        }
        if group == HERO_GROUP {
            return FocusKey {
                entry: self.entry,
                elem: HERO_PLAY_ELEM,
            };
        }
        // **"Mis medios" seats on the card nearest the door that opened it**, or its first one
        // when there is no geometry to read — the row is a strip of destinations, and arriving
        // from the hero's own column should land on the library under it.
        if group == LIBRARY_GROUP {
            let nearest = (0..self.libraries.len())
                .min_by(|&a, &b| {
                    let ca = (crate::ui::landing_hero::library_card(a).cx() - from.rect.cx()).abs();
                    let cb = (crate::ui::landing_hero::library_card(b).cx() - from.rect.cx()).abs();
                    ca.total_cmp(&cb)
                })
                .unwrap_or(0);
            return FocusKey {
                entry: self.entry,
                elem: LIBRARY_ELEM + nearest as u32,
            };
        }
        let Some((row_index, row)) = self.rows.iter().enumerate().find(|(_, r)| r.group == group)
        else {
            return FocusKey {
                entry: self.entry,
                elem: HERO_PLAY_ELEM,
            };
        };
        let sty = self.row_style(row_index);
        let col = card_row::column_near_x(
            from.rect.cx(),
            sty.margin_x,
            sty.w + sty.gap,
            sty.w,
            self.grid.shelves[row_index].scroll_x(),
            row.elems.len(),
            from.index.unwrap_or(0) as usize,
        );
        FocusKey {
            entry: self.entry,
            elem: row.elems.get(col).copied().unwrap_or(HERO_PLAY_ELEM),
        }
    }
}

impl HomeScreen {
    fn activation_elem(&self, engine_elem: u32) -> u32 {
        let engine_grid = self.locate(engine_elem).is_some_and(Located::on_grid);
        let picture_grid = self.snap.pos >= 0.5;
        if engine_grid != picture_grid {
            self.visible_activation.unwrap_or(engine_elem)
        } else {
            engine_elem
        }
    }

    fn hero_button_rect(
        &self,
        view: HubsView<'_>,
        index: usize,
        measure: &dyn Measure,
    ) -> Option<Rect> {
        if let Some((_, _, action)) = status_read(view) {
            if index != 0 || action.is_none() {
                return None;
            }
            return status_overlay(view, &self.plaintext)?.action_frame_measured(measure);
        }
        let hero = self.selected_hero(view)?.item;
        let resumes = crate::metadata::resume_ns(hero.resume_ms, hero.dur_ns / 1_000_000) > 0;
        let label = if resumes { crate::i18n::msg::browse_home_continue_c() } else { crate::i18n::msg::browse_detail_play_c() };
        let row_y = hero_row_y(hero);
        let pill = Rect::new(
            HERO_COPY_X,
            row_y,
            hero_pill_w(measure, label),
            HERO_CTRL_D,
        );
        match index {
            0 => Some(pill),
            1 => Some(landing_hero::CARD),
            _ => None,
        }
    }
}

impl<H: HomeLike> Machine<H> for HomeScreen {
    type Ev = ScreenEvent<H>;

    fn step(&mut self, ev: &Self::Ev, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        match self.plaintext_alert.step(ev, cx) {
            AlertStep::Pass => {}
            AlertStep::Done(handled) => return handled,
            AlertStep::Answer(cmd) => {
                if let Some(cmd) = cmd {
                    fx.push(Fx::App(AppFx::Session(cmd)));
                }
                self.reseat(FocusTarget::ContainerGroup(HERO_GROUP), cx, fx);
                fx.invalidate(Provenance::Input);
                return Handled::Yes;
            }
        }
        match ev {
            ScreenEvent::Mount => {
                self.sync_catalog(cx);
                Handled::Yes
            }
            ScreenEvent::RestoreMemory(PageMemory::Home(memory)) => {
                self.restore(memory);
                self.sync_catalog(cx);
                self.cta_available = hero_group_len(H::hubs(cx)) > 0;
                Handled::Yes
            }
            ScreenEvent::Enter(_) => {
                self.sync_catalog(cx);
                fx.invalidate(Provenance::Nav);
                Handled::Yes
            }
            ScreenEvent::Cover => {
                self.covered = true;
                Handled::Yes
            }
            ScreenEvent::Uncover => {
                self.covered = false;
                self.hero_auto = HERO_AUTO_S;
                self.sync_catalog(cx);
                fx.invalidate(Provenance::Nav);
                Handled::Yes
            }
            ScreenEvent::Tick(tick) => {
                self.tick(*tick, cx, fx);
                Handled::Yes
            }
            ScreenEvent::StoreChanged(ord, _) if *ord == StoreId::Hubs.ord() => {
                self.projected_generation = None;
                self.sync_catalog(cx);
                if self.rows.is_empty() {
                    self.snap_target = 0.0;
                }
                fx.invalidate(Provenance::Landing(fx.from()));
                Handled::Yes
            }
            ScreenEvent::FocusMoved { from, to, by } => {
                let from_loc = from.and_then(|key| self.locate(key.elem));
                let to_loc = self.locate(to.elem);
                if let (Some(a), Some(b)) = (from_loc, to_loc) {
                    if a.on_grid() != b.on_grid() {
                        self.visible_activation = from.map(|key| key.elem);
                    }
                }
                match to_loc {
                    // The row lives on the page's HEAD, beside the hero: focus standing on a
                    // library card keeps the page folded, exactly as the hero's buttons do.
                    Some(Located::Hero(_)) | Some(Located::Library(_)) => self.snap_target = 0.0,
                    Some(Located::Item(_, _)) => self.snap_target = 1.0,
                    None => {}
                }
                if matches!(by, By::Restore) && self.restore_reveal {
                    // A restored page opens at its saved region, rather than replaying the
                    // hero-to-grid door with an invisible engine cursor during the transition.
                    self.restore_reveal = false;
                    self.snap.jump(self.snap_target);
                    self.visible_activation = None;
                    if let Some(Located::Item(row, col)) = to_loc {
                        // The saved viewport is a preference, not an assertion about today's
                        // catalog order. Minimally reveal the reconciled item before first draw.
                        let count = self.rows[row].elems.len();
                        let sty = *self.row_style(row);
                        let shelf = &mut self.grid.shelves[row];
                        let scroll = card_row::scroll_into_view(shelf.scroll_x(), col, count,
                            sty.w, sty.gap, SCR_W - 2.0 * MARGIN_X);
                        shelf.restore_scroll(scroll, count, &sty);
                        let (lo, hi) = row_reveal_band(self.shelf_top_settled(row, row), sty.h);
                        self.grid.scroll_target = card_row::reveal(self.grid.scroll_y.pos,
                            lo, hi, self.grid_max_scroll());
                        self.grid.scroll_y.jump(self.grid.scroll_target);
                    }
                    self.layout_grid();
                }
                if to.elem >= crate::ui::dispatch::STRIP_BASE && matches!(by, By::Dir | By::Pointer)
                {
                    self.strip_chosen = true;
                } else if to_loc.is_some() {
                    self.strip_chosen = false;
                }
                if matches!(by, By::Dir | By::Pointer) {
                    self.hero_auto = HERO_AUTO_S;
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
            ScreenEvent::Activate(elem) => {
                self.activate(*elem, cx, fx);
                Handled::Yes
            }
            ScreenEvent::PressHold(_) => self.emit_item_menu(cx, fx),
            ScreenEvent::App(AppMsg::Home(command)) => {
                self.sync_catalog(cx);
                self.command(*command, cx, fx)
            }
            // A pointer moving over the hero restarts its dwell, so the film cannot change under a
            // click that is about to land.
            ScreenEvent::Input(InputEvent {
                kind: InputKind::Pointer { hit: Some(HERO_PLAY_ELEM | HERO_CARD_ELEM), .. },
                ..
            }) => {
                self.hero_auto = HERO_AUTO_S;
                Handled::No
            }
            ScreenEvent::Input(InputEvent {
                kind:
                    InputKind::Key {
                        key,
                        edge: Edge::Down | Edge::Repeat,
                        at_edge,
                        ..
                    },
                ..
            }) if *at_edge && matches!(key, Key::Left | Key::Right) => {
                let direction = if *key == Key::Left { -1 } else { 1 };
                if matches!(self.focused_loc(cx.focus.current), Some(Located::Hero(_)))
                    && self.flip(H::hubs(cx), direction)
                {
                    fx.invalidate(Provenance::Input);
                    Handled::Yes
                } else {
                    Handled::No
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
            }) => {
                if self.snap_target >= 0.5
                    || self.snap.pos >= 0.5
                    || self.focused_loc(cx.focus.current).is_some_and(Located::on_grid)
                {
                    self.snap_target = 0.0;
                    self.visible_activation = cx
                        .focus
                        .current
                        .filter(|key| key.entry == self.entry)
                        .map(|_| HERO_PLAY_ELEM);
                    fx.push(Fx::App(AppFx::Home(HomeReq::FoldToHero)));
                    fx.invalidate(Provenance::Input);
                } else {
                    fx.push(Fx::App(AppFx::Loop(LoopReq::BackAtRoot)));
                }
                Handled::Yes
            }
            _ => Handled::No,
        }
    }
}

impl<H: HomeLike> Screen<H> for HomeScreen {
    fn redraw_focused(&self, f: &mut DrawFrame<'_, '_, H>, focus: Option<crate::ui::machine::FocusKey<u32>>) {
        HomeScreen::redraw_focused::<H>(self, f, focus)
    }
    fn name(&self) -> &'static str {
        super::registry::word::HOME
    }
    fn state(&self) -> &dyn LogicalState {
        self
    }
    fn crumb(&self, _cx: &Cx<'_, H>) -> Option<Cow<'_, str>> {
        None
    }
    fn prepare(&mut self, _budget: &mut Budget, _cx: &Cx<'_, H>) {}
    fn draw(&mut self, f: &mut DrawFrame<'_, '_, H>) {
        self.draw_page(f);
    }
    fn render(&self) -> RenderStrategy {
        RenderStrategy::Page
    }
    fn strip_reachable(&self) -> bool {
        true
    }
    fn links(&self, out: &mut Vec<Link>) {
        out.push(Link {
            from: crate::ui::containers::tabs::STRIP,
            dir: Dir::Down,
            to: HERO_GROUP,
        });
        out.push(Link {
            from: HERO_GROUP,
            dir: Dir::Up,
            to: crate::ui::containers::tabs::STRIP,
        });
        // **The document order of the page's head**: the hero card, then "Mis medios", then the
        // shelves. The engine takes the FIRST matching link, so the row's own doors are declared
        // before the first shelf's UP door to the hero.
        let libraries = self.libraries_visible();
        if let Some(first) = self.rows.first() {
            out.push(Link {
                from: HERO_GROUP,
                dir: Dir::Down,
                to: if libraries { LIBRARY_GROUP } else { first.group },
            });
            if libraries {
                out.push(Link { from: LIBRARY_GROUP, dir: Dir::Up, to: HERO_GROUP });
                out.push(Link { from: LIBRARY_GROUP, dir: Dir::Down, to: first.group });
                out.push(Link { from: first.group, dir: Dir::Up, to: LIBRARY_GROUP });
            } else {
                out.push(Link { from: first.group, dir: Dir::Up, to: HERO_GROUP });
            }
        } else if libraries {
            // No shelves to dive into: the row is the last stop of the head.
            out.push(Link { from: HERO_GROUP, dir: Dir::Down, to: LIBRARY_GROUP });
            out.push(Link { from: LIBRARY_GROUP, dir: Dir::Up, to: HERO_GROUP });
        }
    }
    fn memory(&self) -> H::Memory {
        PageMemory::Home(HomeMemory {
            groups: self.groups.clone(),
            items: self.items.clone(),
            next_group: self.next_group,
            next_elem: self.next_elem,
            carousel: self.carousel.clone(),
            strip_chosen: self.strip_chosen,
            scroll_y: self.grid.scroll_y.pos,
            row_scroll: self.rows.iter().enumerate()
                .map(|(index, row)| (row.group.0, self.grid.shelves[index].scroll_x()))
                .chain(self.restored_scroll.iter().copied()).collect(),
        })
    }
    fn memory_at(&self, _focus: Option<FocusKey<u32>>) -> H::Memory {
        <HomeScreen as Screen<H>>::memory(self)
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

fn write_hub_identity(identity: &HomeHubIdentity, c: &mut Canon) {
    match identity {
        HomeHubIdentity::ContinueWatching => {
            c.u32(0);
        }
        HomeHubIdentity::Identifier { sid, id, key } => {
            c.u32(1).u32(u32::from(sid.raw())).str(id).str(key);
        }
        HomeHubIdentity::Key { sid, key } => {
            c.u32(2).u32(u32::from(sid.raw())).str(key);
        }
        HomeHubIdentity::Ephemeral {
            generation,
            ordinal,
        } => {
            c.u32(3).u32(*generation).u32(*ordinal);
        }
    }
}

fn write_item_identity(identity: &HomeItemIdentity, c: &mut Canon) {
    match identity {
        HomeItemIdentity::Item { hub, sid, rk } => {
            c.u32(0);
            write_hub_identity(hub, c);
            c.u32(u32::from(sid.raw())).str(rk);
        }
        HomeItemIdentity::Slot {
            hub,
            generation,
            ordinal,
        } => {
            c.u32(1);
            write_hub_identity(hub, c);
            c.u32(*generation).u32(*ordinal);
        }
    }
}

fn n_hubs_of(server_hubs: usize) -> usize {
    server_hubs.min(MAX_HUBS)
}
fn pinned_snap(target: f32, rows: usize) -> f32 {
    if rows == 0 {
        0.0
    } else {
        target
    }
}

fn status_read(
    view: HubsView<'_>,
) -> Option<(
    &'static std::ffi::CStr,
    StatusKind,
    Option<&'static std::ffi::CStr>,
)> {
    if view.hub_count() > 0 {
        return None;
    }
    Some(match view.state {
        crate::catalog::HubState::Loading => {
            (crate::i18n::msg::browse_home_loading_c(), StatusKind::Working, None)
        }
        crate::catalog::HubState::Failed => (
            crate::i18n::msg::browse_home_failed_c(),
            StatusKind::Failed,
            Some(crate::i18n::msg::browse_action_retry_c()),
        ),
        crate::catalog::HubState::Ready => (
            crate::i18n::msg::browse_home_empty_c(),
            StatusKind::Empty,
            Some(crate::i18n::msg::browse_home_refresh_c()),
        ),
    })
}

/// **The hub read-out, built ONCE for its draw and its hit rect** — the same kind, caption and
/// action on both, so the pill a click lands in is the pill on screen. It fills the page, so a
/// failure stands on the shared page lines (`StatusOverlay::page`), level with the sign-in
/// failure's and a Library section's; loading and the empty answer stay centred.
///
/// A failure while discovery offers "Connect without encryption?" for a server (`plaintext`)
/// says why in the reason slot and — until it is answered — makes *Connect* the primary
/// (`screens::plaintext_question`, shared with the sign-in and a Library source's read-out).
fn status_overlay<'a>(view: HubsView<'_>, plaintext: &'a OfferWatch) -> Option<StatusOverlay<'a>> {
    let (caption, kind, action) = status_read(view)?;
    // Home's hub failure carries no typed cause of its own — it is the same untyped "can't reach
    // the server" verdict as the Library's own, so the two share the glyph rather than one
    // inventing a cause the other doesn't have.
    let mut overlay = StatusOverlay::new(Rect::FULL, caption, kind).page(crate::ui::icons::Icon::ServerBadgeMinus);
    let mut action = action;
    if kind == StatusKind::Failed {
        if let (Some(verdict), Some(reason)) = (plaintext.verdict(), plaintext.reason()) {
            overlay = overlay.reason(reason);
            action = Some(plaintext_question::primary(Some(verdict)));
        }
    }
    Some(match action {
        Some(label) => overlay.action(label),
        None => overlay,
    })
}


fn hero_group_len(view: HubsView<'_>) -> usize {
    match status_read(view) {
        Some((_, _, action)) => usize::from(action.is_some()),
        None => HERO_NBTN,
    }
}

fn hero_pill_w(measure: &dyn Measure, label: &std::ffi::CStr) -> f32 {
    theme::size::BODY as f32 * HERO_ICON_RATIO
        + HERO_ICON_GAP
        + measure.width(label, theme::size::BODY, true)
        + crate::ui::widgets::BTN_PILL_AIR
}

#[cfg(test)]
fn card_x(col: usize, scroll: f32) -> f32 {
    MARGIN_X + col as f32 * (CARD_W + GAP) - scroll
}
#[cfg(test)]
fn col_at(x: f32, scroll: f32, count: usize) -> Option<usize> {
    (0..count).find(|&col| {
        let left = card_x(col, scroll);
        x >= left && x <= left + CARD_W
    })
}
fn heading_y(row_y: f32, lift: f32) -> f32 {
    row_y - TITLE_DY - lift
}
/// The uniform-pitch reference the tests compare against; the screen itself goes through
/// [`HomeScreen::shelf_top_settled`], which adds each landscape row's own drift.
#[cfg(test)]
fn shelf_top_settled(row: usize, focus_row: usize) -> f32 {
    card_row::settled_top(row, Some(focus_row), HOME_PITCH)
}
#[cfg(test)]
fn grid_max_scroll(rows: usize) -> f32 {
    let n = rows.max(1);
    let h = card_row::settled_top(n, Some(n - 1), HOME_PITCH);
    (h - (SCR_H - CONTENT_Y) + 60.0).max(0.0)
}
fn row_reveal_band(top: f32, h: f32) -> (f32, f32) {
    let lo = top + GRID_TOP_Y + CARD_DY + h + 96.0 - (SCR_H - MARGIN_Y);
    (lo, top)
}

fn wash_corners(hero: Option<&CatalogMovie>, grid: [[f32; 4]; 4], snap: f32) -> [[f32; 4]; 4] {
    let hero = hero
        .filter(|m| m.has_blur && crate::route::blurred_backdrop())
        .map(|m| AmbientWash::blue_keyed(m.blur, HERO_WASH_W))
        .unwrap_or_else(|| AmbientWash::blue(HERO_WASH_W));
    let t = snap.clamp(0.0, 1.0);
    // A focused tile with no envelope of its own must not erase the backdrop the page already
    // had. Keep the hero's attenuated wash in that case; a real tile wash still takes over.
    let grid = if grid == [theme::surface_app(); 4] { hero } else { grid };
    std::array::from_fn(|i| theme::mix(hero[i], grid[i], t))
}
fn wash_hidden(snap: f32, art: f32, outgoing: Option<f32>) -> bool {
    snap <= 0.005 && art > 0.995 && outgoing.map(|a| a > 0.995).unwrap_or(true)
}
fn reveal(tex: u32, spring: &Spring) -> f32 {
    if tex == 0 {
        0.0
    } else {
        spring.pos
    }
}
fn shelf_art_alpha(tex: u32, snap: f32, reveal: f32) -> f32 {
    if tex == 0 || snap < HERO_ART_CULL { 0.0 } else { reveal * 0.16 }
}
fn hero_logo_rk(item: &CatalogMovie) -> &str {
    if item.kind == 3 && !item.show_rk.is_empty() {
        &item.show_rk
    } else {
        &item.rk
    }
}
fn prefetch_order(cur: i32, n: i32, out: &mut [i32; 2 * HERO_PREFETCH]) -> usize {
    if n <= 1 {
        return 0;
    }
    let cur = cur.rem_euclid(n);
    let mut count = 0;
    for distance in 1..=HERO_PREFETCH as i32 {
        for step in [distance, -distance] {
            let index = (cur + step).rem_euclid(n);
            if index != cur && !out[..count].contains(&index) {
                out[count] = index;
                count += 1;
            }
        }
    }
    count
}
fn prefetch_armed(snap: f32, sliding: bool) -> bool {
    snap < 0.05 && !sliding
}

fn display_source(real: &str) -> &str {
    static OVERRIDE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    OVERRIDE
        .get_or_init(|| crate::dev::read("shared"))
        .as_deref()
        .unwrap_or(real)
}

fn shared_by(source: &str) -> String {
    crate::ui::fmt::shared_by(source).unwrap_or_default()
}
fn meta_source_flow(
    base_w: f32,
    source: &str,
    mut run: impl FnMut(&str, f32, f32, i32, i32, [f32; 4]) -> f32,
) -> f32 {
    if source.is_empty() {
        return base_w;
    }
    let mut dx = base_w + SOURCE_PAD;
    dx += run(
        "\u{b7}",
        dx,
        META_FLOW_W - dx,
        theme::size::BODY,
        0,
        theme::TEXT_SEPARATOR,
    );
    dx += SOURCE_PAD;
    dx += run(
        &shared_by(source),
        dx,
        META_FLOW_W - dx,
        theme::size::BODY,
        0,
        theme::TEXT_TERTIARY,
    );
    dx
}
fn draw_meta_source(p: Painter, source: &str, x: f32, y: f32, base_w: f32, measure: &dyn Measure) {
    meta_source_flow(base_w, source, |text, dx, budget, size, bold, ink| {
        let elided = crate::text::elide_by(text, budget, false, |t| {
            measure.width_str(t, size, bold != 0)
        });
        let Ok(text) = CString::new(elided) else {
            return 0.0;
        };
        let mut label = Label::new(text.as_ptr(), size, ink).v(VAlign::CapTop);
        if bold == 1 {
            label = label.bold();
        }
        label.draw(p, Rect::new(x + dx, y, budget, 0.0))
    });
}
fn meta_drawn_w(view: &TextView<'_>, text: &str, width: f32, measure: &dyn Measure) -> f32 {
    if view.truncates(width) {
        return width;
    }
    measure.width_str(text, theme::size::BODY, false).min(width)
}
/// **The card's title rung.** The reference draws a 64px title inside a 470px card, and a full
/// `Hero` logo (up to 268 tall) cannot share that box with a three-line blurb and an action row.
/// `Compact` is the rung built for exactly this: a 54px band whose tallest paint is ~121, so a
/// square emblem rises 67 above its band and the card's 82px inset keeps it off the ring.
const HERO_TITLE_RUNG: LogoRung = LogoRung::Compact;

fn hero_title_band() -> f32 {
    hero_logo::band_h(HERO_TITLE_RUNG)
}

/// **The three measured heights the hero's text block is built from** - the title band's floor,
/// the identity line and the blurb. One expression, because the block is now TOP-anchored: its rows
/// stack DOWNWARD from [`HERO_TEXT_TOP`], so the action row's y is the block's measured bottom and
/// cannot be a constant. `hero_content` (the draw) and [`hero_row_y`] (placement, hit-testing and
/// the dots) both read this, so a title that wraps differently on another item moves all three
/// together.
fn hero_text_metrics(hero: &CatalogMovie) -> (f32, f32, f32) {
    let title_h = hero_title_band();
    let meta_h = if hero.kind == 3 {
        let meta = hero_meta_text(hero);
        TextView::new(&meta, theme::size::BODY, theme::TEXT_SECONDARY)
            .max_lines(1)
            .measure_h(HERO_COL_W)
    } else {
        HeroMeta::band()
    };
    // **The blurb is measured at the page's measure, not at the title's column** (see
    // `landing_hero::SYN_W`): the width is what decides how many lines it takes, and with it where
    // the action row lands.
    let synopsis_h = (!hero.summary.is_empty())
        .then(|| theme::space::SM + crate::ui::hero_synopsis(&hero.summary, "").measure_h(HERO_SYN_W))
        .unwrap_or(0.0);
    (title_h, meta_h, synopsis_h)
}

/// The identity line: the detail page's own facts, in the same order, for the same item.
fn hero_meta_text(hero: &CatalogMovie) -> String {
    if hero.kind == 3 {
        let mut text = crate::ui::fmt::episode_address(i64::from(hero.season_index), i64::from(hero.ep_index)).to_string();
        if !text.is_empty() && !hero.title.is_empty() {
            text.push_str(" \u{b7} ");
        }
        text.push_str(&hero.title);
        return text;
    }
    let meta = HeroMeta::of(hero);
    let mut parts: Vec<String> = Vec::new();
    parts.extend(meta.year.clone());
    parts.extend(meta.runtime.clone());
    parts.push(meta.rating.unwrap_or_else(|| crate::i18n::msg::browse_detail_unrated().to_string()));
    if let Some(quality) = meta.quality {
        parts.push(quality);
    }
    if let Some(genres) = meta.genres {
        parts.push(genres);
    }
    parts.join(" \u{b7} ")
}

/// **The home hero's identity row, as the reference draws it**: the year and the runtime as text,
/// then a chip each for the age rating, the file's quality and the genres. One struct because the
/// MEASURED block height ([`hero_text_metrics`]) and the draw have to agree, and the row's own
/// width is what decides whether the genres still fit on the line.
struct HeroMeta {
    year: Option<String>,
    runtime: Option<String>,
    rating: Option<String>,
    quality: Option<String>,
    genres: Option<String>,
}

impl HeroMeta {
    fn of(hero: &CatalogMovie) -> Self {
        Self {
            year: (hero.year > 0).then(|| hero.year.to_string()),
            runtime: (hero.dur_ns >= 60_000_000_000)
                .then(|| crate::ui::fmt::dur_long(hero.dur_ns / 1_000_000)),
            rating: (!hero.rating.is_empty()).then(|| hero.rating.clone()),
            // The SAME vocabulary the detail hero and the version picker badge with: a 2.35:1
            // 1080p film is 1918x802, so the fallback reads the frame's WIDTH.
            quality: crate::ui::fmt::resolution("", i64::from(hero.width), i64::from(hero.height)),
            genres: (!hero.genres.is_empty()).then(|| hero.genres.join(" \u{b7} ")),
        }
    }

    /// The band the row occupies: one chip tall, or one line of its text, whichever is taller.
    fn band() -> f32 {
        crate::ui::widgets::BADGE_H.max(theme::size::CAPTION as f32 * 1.45)
    }

    fn texts(&self) -> impl Iterator<Item = &String> {
        self.year.iter().chain(self.runtime.iter())
    }

    fn chips(&self) -> impl Iterator<Item = &String> {
        self.rating.iter().chain(self.quality.iter()).chain(self.genres.iter())
    }

    /// How wide the whole run is, with `genres` left out when `without_genres`.
    fn width(&self, measure: &dyn Measure, without_genres: bool) -> f32 {
        let mut parts = 0;
        let mut w = 0.0;
        for text in self.texts() {
            if parts > 0 {
                w += HERO_META_GAP;
            }
            w += measure.width_str(text, theme::size::CAPTION, false);
            parts += 1;
        }
        for text in self.chips() {
            if without_genres && self.genres.as_deref() == Some(text.as_str()) {
                continue;
            }
            if parts > 0 {
                w += HERO_META_GAP;
            }
            w += crate::ui::widgets::badge_w(text, None, measure);
            parts += 1;
        }
        w
    }

    /// Paint the row with its LEFT edge at `x`, vertically centred on `cy`. Returns its width.
    /// The genres chip is the one part that can be dropped: it is the longest claim and the least
    /// load-bearing, and a row that runs off the panel is worse than one that says two things.
    fn draw(&self, p: Painter, x: f32, cy: f32, measure: &dyn Measure) -> f32 {
        let drop_genres = self.width(measure, false) > META_FLOW_W
            && self.width(measure, true) <= META_FLOW_W;
        let mut bx = x;
        let mut parts = 0;
        let gap = |bx: &mut f32, parts: &mut usize| {
            if *parts > 0 {
                *bx += HERO_META_GAP;
            }
            *parts += 1;
        };
        for text in self.texts() {
            gap(&mut bx, &mut parts);
            if let Ok(cs) = std::ffi::CString::new(text.as_str()) {
                let w = measure.width_str(text, theme::size::CAPTION, false);
                Label::new(cs.as_ptr(), theme::size::CAPTION, theme::TEXT_SECONDARY)
                    .v(crate::ui::label::VAlign::Middle)
                    .draw(p, Rect::new(bx, cy - HeroMeta::band() * 0.5, w, HeroMeta::band()));
                bx += w;
            }
        }
        for text in self.chips() {
            if drop_genres && self.genres.as_deref() == Some(text.as_str()) {
                continue;
            }
            gap(&mut bx, &mut parts);
            bx += crate::ui::widgets::badge(p, bx, cy, text, None,
                crate::ui::widgets::BadgeStyle::Filled, measure);
        }
        bx - x
    }
}

/// The y of the hero's action row: the text block's measured bottom plus the ladder's step from
/// information to action. The ONE expression the pill, the info disc, the pager mark, the page
/// dots, the focus group and the pointer's stops all read - a wrapped blurb moves them together.
fn hero_row_y(hero: &CatalogMovie) -> f32 {
    let (title_h, meta_h, synopsis_h) = hero_text_metrics(hero);
    hero_stack_bottom(title_h, meta_h, synopsis_h) + HERO_BLOCK_TO_ROW
}

fn hero_content(hero: &CatalogMovie, source: &str, p: Painter, dx: f32, measure: &dyn Measure) {
    if !on_axis(
        MARGIN_X + dx,
        if source.is_empty() {
            // The WIDEST thing in the block decides whether it is on the axis: the blurb runs the
            // page's measure, so a flip that has carried the title off still has a blurb to draw.
            HERO_SYN_W
        } else {
            META_FLOW_W
        },
        SCR_W,
        0.0,
    ) {
        return;
    }
    let episode = hero.kind == 3;
    let title = if episode && !hero.show_title.is_empty() {
        &hero.show_title
    } else {
        &hero.title
    };
    let title_h = hero_title_band();
    // **No `Película` kicker and the same facts the detail hero states** (the owner's pass:
    // "igualar la vista de películas en Inicio y en Películas"). The year, the runtime and the age
    // rating are the detail page's identity line, so the billboard of the same film says the same
    // thing instead of a gold word above the title.
    let meta = hero_meta_text(hero);
    let meta_h = if episode {
        let view = TextView::new(&meta, theme::size::BODY, theme::TEXT_SECONDARY).max_lines(1);
        view.measure_h(HERO_COL_W)
    } else {
        HeroMeta::band()
    };
    let synopsis = (!hero.summary.is_empty()).then(|| crate::ui::hero_synopsis(&hero.summary, ""));
    let mut y = HERO_TEXT_TOP;
    HeroLogo::new(hero.sid, hero_logo_rk(hero), title, HERO_TITLE_RUNG)
        .draw(p, Rect::new(HERO_COPY_X, y, HERO_COL_W, title_h), measure);
    y += title_h + theme::space::MD;
    // **The reference's identity row**: year and runtime as text, then the age rating, the
    // file's quality and the genres as chips — the same `badge` the detail hero's facts row uses,
    // so one chip looks like a chip on every page.
    if episode {
        let view = TextView::new(&meta, theme::size::BODY, theme::TEXT_SECONDARY).max_lines(1);
        view.draw(p, Rect::new(HERO_COPY_X, y, HERO_COL_W, 0.0));
        if !source.is_empty() {
            draw_meta_source(p, source, HERO_COPY_X, y,
                meta_drawn_w(&view, &meta, HERO_COL_W, measure), measure);
        }
    } else {
        let row = HeroMeta::of(hero);
        let cy = y + meta_h * 0.5;
        let used = row.draw(p, HERO_COPY_X, cy, measure);
        if !source.is_empty() {
            draw_meta_source(p, source, HERO_COPY_X, y, used, measure);
        }
    }
    y += meta_h;
    if let Some(view) = synopsis {
        // **The blurb runs the whole measure, and the band pays for it.** It is drawn here, before
        // the copy and over the artwork the ground already laid down, because the left wedge is a
        // function of x and is spent long before the copy's right end: past it the blurb would sit
        // on undimmed art. Same trade the detail hero made for its copy column.
        let top = y + theme::space::SM;
        let band_h = view.measure_h(HERO_SYN_W);
        // The copy's own edges: the band feathers OUTSIDE them, so no line of the blurb is ever
        // read through a ramp.
        crate::ui::widgets::hero_text_band(p, top, top + band_h, 1.0);
        view.draw(p, Rect::new(HERO_COPY_X, top, HERO_SYN_W, 0.0));
    }
}

#[cfg(test)]
mod tests;
