//! Reusable retui leaves + shared helpers. These are the "reusable UI elements":
//! Button, CircleButton, TabPill, TransportButton, PageDots, Badge, plus the shared art-card
//! core (`card`/`draw_card`) and the poster-resolve helper. (Multi-line text wrapping
//! now lives in the `TextView` primitive in `text_view.rs`.)
use crate::registry::ServerId;
use crate::catalog::CatalogMovie;
use crate::ui::label::{HAlign, Label, VAlign};
use crate::ui::text_view::TextView;
use crate::ui::theme;
use crate::ui::{Env, Painter, Rect, Spring, View};
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// A small set of leaves in this file have no `Measure` in their draw call chain: generic retui
/// `View::draw(&self, env: &Env, p: Painter)` leaves (`TabPill`, `Button`) take no capability, and
/// tab paint receives captured labels but no measurement capability. These leaves can also be
/// exercised by host tests before a font loads, where `TtfMeasure`'s boot-order assertion would be
/// a false alarm. This wraps the same free functions without that assertion. Application
/// vocabulary and profile data are always supplied explicitly by their owner.
///
/// `pub(crate)`, not private: `ui::mod`'s recording `Painter` (the text-prewarm layout pass run
/// ahead of a page push, spec's warming turn) is the same shape of leaf — `Painter` is `Copy` and
/// threaded through hundreds of draw calls with no room to grow a capability field — and reaches
/// for this rather than a second, parallel `impl Measure for` that would only teach the
/// `textmeasure` gate to look somewhere new for the exact call it already forbids.
pub(crate) struct LegacyMeasure;

impl LegacyMeasure {
    pub(crate) fn bounds(&self, s: &CStr, sz: c_int, bold: bool) -> (f32,f32) {
        crate::text::text_bounds(s.as_ptr(),sz,bold as c_int)
    }
    pub(crate) fn bounds_role(&self, role: crate::text::FontRole, s: &CStr, sz: c_int, bold: bool) -> (f32,f32) {
        crate::text::text_bounds_role(role, s.as_ptr(), sz, bold as c_int)
    }
}

impl crate::ui::machine::Measure for LegacyMeasure {
    fn width(&self, s: &CStr, sz: c_int, bold: bool) -> f32 {
        crate::text::text_width(s.as_ptr(), sz, bold as c_int)
    }
    fn width_role(&self, s: &CStr, sz: c_int, bold: bool, role: crate::text::FontRole) -> f32 {
        crate::text::text_width_role(role, s.as_ptr(), sz, bold as c_int)
    }
    fn cap_h(&self, sz: c_int) -> f32 {
        crate::text::cap_h(sz, 0)
    }
    fn cap_h_role(&self, sz: c_int, role: crate::text::FontRole) -> f32 {
        crate::text::cap_h_role(role, sz, 0)
    }
    fn line_h(&self, sz: c_int) -> f32 {
        crate::text::text_height(sz, 0)
    }
    fn line_h_role(&self, sz: c_int, role: crate::text::FontRole) -> f32 {
        crate::text::text_height_role(role, sz, 0)
    }
    fn live_font(&self) -> bool {
        true
    }
}

// ---- backdrop glass -------------------------------------------------------------------------

/// Live glass declares its sampling rectangle through the ordinary painter. Source lifetime,
/// layering, geometric occlusion and damage are owned solely by `ui::frame::backdrop`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Glass;
impl Glass {
    pub(crate) const DYNAMIC_BACKDROP: Self = Self;

    /// Draw the captured backdrop only. The caller owns the material layered over it, which is
    /// what lets the same policy serve a frosted panel and the sheened tab-track capsule.
    #[must_use]
    pub(crate) fn backdrop(
        self,
        p: Painter,
        r: Rect,
        rest_dy: f32,
        radius: f32,
        tint: [f32; 4],
        rim: crate::gfx::GlassRim,
        face: crate::gfx::GlassFace,
        mat: theme::Material,
    ) -> bool {
        // A bare painter outside a frame cannot name an underlay. Never silently fall through
        // to the synthetic load dial's independent scratch-cache policy.
        if !crate::ui::frame::backdrop::active() || !crate::gfx::live_blur_available() { return false; }
        p.backdrop_blur(r, rest_dy, radius, tint, rim, face, mat.deep())
    }
}

/// **A popover panel's GROUND — the page under it, carried into it, WHERE it is.**
///
/// Every popover in the app stands on this: the menus, the alert panels, the person bio, the
/// decision alert. It used to be a real backdrop blur of the host (`Glass::CACHED.panel`, and the
/// bio's `DYNAMIC_BACKDROP`) tinted by a fixed frost — ~11% of a frame's GPU cycles on the
/// account panel (`docs/backdrop-blur-profiling.md`), for a picture the frost then covered all but
/// 15% of. What survives a frost that dense is the page's COLOUR and where it is, which is exactly
/// what the underlay field already holds: the 15x8 grid the modal dim latched from the undimmed
/// page (`containers::modal::ModalUnderlay`). So the panel draws the field's own window at its
/// screen rect ([`crate::ui::underlay::UnderlayField::draw_panel`] — green under the panel's
/// bottom-left stays under its bottom-left), multiplied by `theme::underlay::PANEL_TINT` and held
/// under `PANEL_LUMA_MAX`, and then the SAME frost and the same rim the glass panel wore.
///
/// **The edge is not part of the material's identity**, and it did not change: the rim is
/// [`theme::GLASS_RIM`] with the boost to [`theme::GLASS_RIM_LIGHT`] on the side facing the light —
/// the standing track's two weights, the same lamp, the same one pixel — so a panel and the glass
/// bar above it still read as one family of object.
///
/// `field` is `None`, or not latched yet (the first frame, a refused sample, a panel over the video
/// plane): the flat near-opaque sheet ([`theme::panel_top()`]/[`theme::panel_bot()`]) with the same rim.
/// Never a blank, and never the frost alone — [`theme::PANEL_FROST_TOP`] is only legal over the
/// field it is frosting.
///
/// **Glass is chrome-only now**: the top bar's standing track and the profile chip's capsule still
/// sample a live blur, because the page under them moves; nothing that is a popover does.
pub(crate) fn panel_ground(
    p: Painter,
    r: Rect,
    radius: f32,
    field: Option<&crate::ui::underlay::UnderlayField>,
) {
    let boost = theme::GLASS_RIM_LIGHT[3] - theme::GLASS_RIM[3];
    let weight = panel_tint_sweep().unwrap_or(theme::underlay::PANEL_TINT);
    let drew = crate::ui::profile::phase("panel.field", || {
        field.is_some_and(|f| f.draw_panel(p, r, radius, weight))
    });
    let (top, bot) = if drew {
        panel_frost()
    } else {
        (theme::panel_top(), theme::panel_bot())
    };
    crate::ui::profile::phase("panel.frost", || {
        p.rect_rimmed(r, radius, top, bot, theme::GLASS_RIM, boost);
    });
}

#[cfg(feature = "devtriggers")]
fn panel_tint_sweep() -> Option<f32> {
    static SEEN: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *SEEN.get_or_init(|| {
        let v = crate::dev::read("paneltint")?.trim().parse::<f32>().ok()?;
        crate::log(&format!("panel: field tint swept to {v}"));
        Some(v.clamp(0.0, 1.0))
    })
}
#[cfg(not(feature = "devtriggers"))]
fn panel_tint_sweep() -> Option<f32> {
    None
}

/// **What a popover is made of — both halves, from one name.** See [`theme::Material`].
///
/// A panel is HEAVIER and SOFTER than the bar on purpose, and both halves come from the same place
/// so they cannot drift apart. The reference is unambiguous: in one screenshot of iOS 26's TV app
/// the posters behind the tab BAR are readable and behind the context MENU above it almost nothing
/// is. A menu is a surface you read and act on; a bar is chrome you look past.
///
/// Laddered on the television over one ground (.72/.55/.42/.30 frost): at .42 the menu's own rows go
/// soft against the page coming through, and by .30 the panel has stopped reading as a surface. So
/// the density does not come DOWN toward the bar, which is the obvious "unification" and the wrong
/// move; what changed instead is that the panel now also gets the extra sample the bar declines,
/// because lightening the shared snapshot for the bar had lightened the menus with it.
///
/// `/tmp/butaca-material=<ultrathin|thin|regular|thick|ultrathick>` swaps the whole material,
/// and `/tmp/butaca-panelfrost=<a>` still overrides the density alone for a finer sweep.
fn panel_material() -> theme::Material {
    material_sweep().unwrap_or(theme::PANEL_MATERIAL)
}

fn panel_frost() -> ([f32; 4], [f32; 4]) {
    let a = frost_sweep().unwrap_or(panel_material().frost());
    (
        theme::with_a(theme::PANEL_FROST_TOP, a),
        theme::with_a(theme::PANEL_FROST_BOT, a),
    )
}

#[cfg(feature = "devtriggers")]
fn material_sweep() -> Option<theme::Material> {
    static SEEN: std::sync::OnceLock<Option<theme::Material>> = std::sync::OnceLock::new();
    *SEEN.get_or_init(|| {
        let m = theme::Material::parse(&crate::dev::read("material")?)?;
        crate::log(&format!("glass: panel material swept to {m:?}"));
        Some(m)
    })
}
#[cfg(not(feature = "devtriggers"))]
fn material_sweep() -> Option<theme::Material> {
    None
}

#[cfg(feature = "devtriggers")]
fn frost_sweep() -> Option<f32> {
    static SEEN: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *SEEN.get_or_init(|| {
        let v = crate::dev::read("panelfrost")?.trim().parse::<f32>().ok()?;
        crate::log(&format!("glass: panel frost swept to {v}"));
        Some(v.clamp(0.0, 1.0))
    })
}
#[cfg(not(feature = "devtriggers"))]
fn frost_sweep() -> Option<f32> {
    None
}


/// Build the transcode key on the stack and resolve it to a GL texture AND its decoded pixel
/// size — `(0, 0.0, 0.0)` until it is ready. The size is the store's own answer about the slot it
/// just probed for the texture, so knowing the source aspect is free: no second lock or key scan.
///
/// **The size is not optional, which is why this is the only resolver.** Every image is fetched as
/// a `minSize=1` transcode, which COVERS the requested box rather than fitting it, so a texture's
/// aspect is the SOURCE's and not the box's; a picture drawn into its frame without it is
/// stretched. [`card`] turns it into a crop ([`art_uv`]), a backdrop into an overflow
/// ([`Rect::cover`](crate::ui::Rect::cover)). There was an id-only `resolve_tex_on` beside this,
/// and every art tile in the app went through it and drew squashed.
///
/// **A thumb path is only meaningful on the server that issued it** — rating keys are server-local
/// integers from 1, so the same `/library/metadata/42/thumb/…` names a different film on a
/// friend's share — so the server is always NAMED. There is deliberately no current-server twin of
/// this or of [`warm_tex_on`]: a bare form would be the shorter name autocomplete offers for the
/// case where getting it wrong is another item's picture. Art that genuinely belongs to the
/// browsed server (the profile chip's avatar) passes `server::current_server()` and says so.
pub(crate) fn resolve_tex_wh_on(
    srv: ServerId,
    path: &str,
    w: c_int,
    h: c_int,
    png: c_int,
) -> (u32, f32, f32) {
    crate::ui::tex::resolve_wh_on(srv.raw(), path, w, h, png != 0)
}

/// The prefetch twin of [`resolve_tex_wh_on`]: the same key through `ui::tex::warm_on` — start the
/// fetch, take no texture, take no LRU protection. Same arguments on purpose, so a screen warms EXACTLY the key it will later
/// resolve; a warm at a different size — or on a different server — is a different slot and buys
/// nothing.
pub(crate) fn warm_tex_on(
    srv: ServerId,
    path: &str,
    w: c_int,
    h: c_int,
    png: c_int,
) -> crate::ui::tex::Warm {
    crate::ui::tex::warm_on(srv.raw(), path, w, h, png != 0)
}

/// Source art for a [`card`]: a catalog poster (resolved 250×375, dark gradient skeleton), any
/// keyed thumbnail at an explicit resolution (flat placeholder skeleton), or a person's headshot
/// (the same thumbnail, but its EMPTY case draws a person glyph rather than a blank tile).
pub(crate) enum Art<'a> {
    Poster(Option<&'a CatalogMovie>),
    /// **A landscape tile of a real catalog row** — an episode's own still, with the watched disc
    /// and (through `card_row::resume_bar`) the resume bar a poster wears.
    ///
    /// Carries the ROW rather than a path, which is the whole difference from [`Art::Thumb`] and is
    /// what lets it wear the state marks at all. The artwork it resolves is a FALLBACK CHAIN, and
    /// the order matters: the episode's own still, then the show's backdrop, then the show poster.
    /// A shelf of recently released episodes is exactly where "then the show poster" must be the
    /// LAST resort — several episodes of one show all substituting the same poster is the picture
    /// this variant exists to stop drawing.
    Still(Option<&'a CatalogMovie>),
    /// `sid` is the server `key` is a path on — an image-transcode path embeds a server-local
    /// ratingKey, so a still or a poster fetched from another machine is a 404 or, worse, a
    /// different item's picture. Every variant here carries one for that reason.
    Thumb {
        sid: ServerId,
        key: &'a str,
        res: (c_int, c_int),
    },
    /// A credit's headshot (the Cast & Crew shelf). Distinct from [`Art::Thumb`] because a
    /// missing headshot is ROUTINE here — the server has one for most actors and for few crew —
    /// and an empty circle beside named circles reads as a broken image rather than as a person
    /// the metadata agent has no photo of.
    Person {
        sid: ServerId,
        key: &'a str,
        res: (c_int, c_int),
    },
    /// A LANDSCAPE tile of a real catalog row that is NOT an episode — the detail page's Related
    /// shelf. Resolves the item's backdrop first, its poster as the fallback ([`backdrop_key`]),
    /// so a title with no landscape image still draws something readable. Wears the resume bar the
    /// caller asks for and, like [`Art::Still`], no watched disc: one mark per landscape tile.
    Landscape(Option<&'a CatalogMovie>),
}

impl Art<'_> {
    fn motion_identity(&self) -> Option<crate::ui::card_motion::Identity> {
        use std::hash::{Hash, Hasher};
        let (owner, sid, key, kind) = match self {
            Self::Poster(Some(m)) => (*m as *const CatalogMovie as usize, m.sid, m.thumb.as_str(), 0u8),
            Self::Still(Some(m)) => (*m as *const CatalogMovie as usize, m.sid, still_key(m), 1),
            Self::Landscape(Some(m)) => (*m as *const CatalogMovie as usize, m.sid, backdrop_key(m), 4),
            // A path's ADDRESS is not an identity. The player republishes its whole session every
            // frame (`Bridge::publish_playback`), so the `String` behind this `&str` is a fresh
            // allocation each time and an address-keyed identity never matches twice: the placement
            // stays `Unknown`, every miss is declined, and the decline's own "present the next
            // sample" request repaints the page forever at the loop rate. Two placements of one art
            // are told apart by `History::observe`'s occurrence counter instead, which is exactly
            // what two draws of the same object in one frame are.
            Self::Thumb { sid, key, .. } => (0, *sid, *key, 2),
            Self::Person { sid, key, .. } => (0, *sid, *key, 3),
            Self::Poster(None) | Self::Still(None) | Self::Landscape(None) => return None,
        };
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        (sid.raw(), key, kind).hash(&mut hash);
        Some(crate::ui::card_motion::Identity { owner, asset: hash.finish() })
    }
}

/// The one art-tile draw op. Resolves `art` to a texture (or a dark skeleton) and draws it at `frame`,
/// scaled about its centre when `focused`. Textured tiles share the CARD COMPOSITE
/// ([`Painter::tex_carded`], with [`Painter::tex_carded_still`] folding a still's label ground):
/// texture + 1px edge-sheen + the soft drop-shadow that GROWS with the pop
/// factor `f` (0 = resting/close to the shelf, 1 = fully lifted), all in ONE pass. The caller supplies
/// `f` (the shelves compute it from their per-cell spring; the episode/chapters strips from `scale`).
/// The size a landscape still is transcoded at — [`crate::ui::card_row::RowStyle::EPISODE`]'s tile,
/// so the server scales once and the texture is 1:1 on the panel.
const STILL_RES: (c_int, c_int) = (420, 236);
/// The box a portrait poster card asks the transcoder for. The collection fan baker requests its
/// members at this box too, so a member already fetched for a card is a disk hit, not a refetch.
pub(crate) const POSTER_RES: (c_int, c_int) = (300, 450);

/// **Which artwork a landscape tile draws, in order of preference.** The episode's own still, the
/// show's backdrop, then the show's poster.
///
/// `CatalogMovie::still` is empty on anything that is not an episode and on an episode whose server
/// sent no thumb of its own, and BOTH of those must fall through to something 16:9-ish before they
/// reach `thumb` — which for an episode is the SHOW POSTER, i.e. the identical-tiles picture this
/// whole tile exists to replace. Falling back to it at all is still right for the last resort: a
/// poster, cover-cropped to the tile ([`art_uv`]), answers "which show" even when it cannot answer
/// "which episode".
pub(crate) fn still_key(m: &CatalogMovie) -> &str {
    if !m.still.is_empty() {
        &m.still
    } else if !m.thumb.is_empty() {
        // **The show's POSTER before its backdrop** (`Library Screens.dc.html` E): "where an
        // episode has no still, the tile falls back to the show's poster in the same frame,
        // cover-fitted, label and all — a crop is better than a row of mixed tile shapes." For an
        // episode `thumb` IS `grandparentThumb`, the show poster (the row conversion's
        // substitution rule); for anything
        // else it is the item's own artwork, which also outranks a shared backdrop. `art` stays as
        // the last resort rather than the second.
        &m.thumb
    } else {
        &m.art
    }
}

/// **Which artwork a LANDSCAPE tile of a non-episode row draws, in order of preference.** The
/// item's own backdrop (16:9), then its poster as the last resort — a title with no landscape
/// image still draws something readable, cover-cropped to the tile. The mirror of [`still_key`]'s
/// episode-first order: a movie or show has no `still`, so this leads with `art` instead of the
/// poster `still_key` would substitute first.
pub(crate) fn backdrop_key(m: &CatalogMovie) -> &str {
    if !m.art.is_empty() {
        &m.art
    } else {
        &m.thumb
    }
}

/// **The state label a landscape STILL wears on its scrim** — up to TWO lines, drawn directly on
/// the artwork with no capsule behind it. Draw [`art_scrim`] first; that is what makes text on a
/// picture safe.
///
/// `label` is the upper line (`size::LABEL` bold, primary) and `sub` the lower one
/// (`size::CAPTION`, `TEXT_SECONDARY`) with the action glyph at its head. **The hierarchy is size
/// and ink rather than position**, which is what makes the pair read as one label instead of two
/// things — `Library Screens.dc.html` E, revised 2026-09-05, and secondary rather than tertiary
/// because 24px at ten feet needs the contrast.
///
/// An empty `label` collapses the pair to the sub line alone, which is not a degenerate case but
/// the detail filmstrip's own shape: it is inside one season of one show, in order, under the
/// show's name in 72px type, so it has nothing to disambiguate and prints only its runtime.
///
/// `has_bar` lifts the whole block from 14px off the bottom to 22 so a resume bar keeps its own
/// band clear. It is a parameter and not a look at the item, because [`still_overlay`] is the one
/// place that knows whether a bar is about to be drawn.
///
/// It was `detail::ep_state_line`, private to the episode filmstrip, until the Library grew a shelf
/// of the same object. Promoted rather than copied — `ui/CLAUDE.md`'s improve-don't-fork rule, and
/// the same reasoning that made the resume bar `card_row::resume_bar`'s: two screens drawing "how
/// far into this am I" as two different objects is exactly the drift this system exists to kill.
///
/// **The callers pass different LABELS by SURFACE and that is the design, not drift** — name the
/// rule rather than counting them, because the count has already gone stale once. The detail
/// filmstrip's line carries the runtime (`▶ 48 min`), because on a page that already names the show
/// in 72px type the missing fact is how long the episode is. Every SHELF surface — the Library's
/// episode shelves and Search's episode tiles — carries the SHOW NAME instead, because there a
/// still is the one tile in the app with no title of its own: a poster prints its show's name inside
/// the artwork, so the still must too, or the shelf is a row of anonymous frames of television
/// (`Library Screens.dc.html` E).
///
/// `card` is the rect actually DRAWN — the scaled one while the tile is popped — so the line rides
/// the focus pop without resizing.
///
/// **`press_plays` is the whole of the app's play-indicator rule, at this one draw**, and
/// [`still_glyph`] is the rule itself: the amber ▶ is a PROMISE — this press starts the video — so
/// it is drawn on a surface whose press does that and on no other. A Continue Watching deck and the
/// detail page's episode filmstrip play; a discovery shelf ("Recently Released Episodes", "Recently
/// Added…") and a Search result NAVIGATE to the episode, so they draw no triangle and the line is
/// the show's name alone.
///
/// The other two marks are not promises. `✓` is a STATE — this episode is finished — and the resume
/// BAR is a fact about how far in you are, drawn wherever there is progress to report, on a shelf
/// that plays and a shelf that does not: hiding it would hide something true, and it was never the
/// thing that read as "this will play". The triangle beside it was. Which is exactly why the bar
/// cannot stand IN for the triangle either — see [`still_glyph`] for the cell where it tried to.
/// The leading glyph on a [`still_line`], as a pure decision — one slot, two things that want it.
///
/// Both are plain masks in ONE box, and the tick takes the line's own ink rather than a hue:
/// a watched line is a statement about the past while an unstarted one is an invitation, and only
/// the invitation earns the amber.
///
/// **The ACTION wins the slot when there is one**, which is the rule the owner asked for on
/// 2026-09-05 stated as a biconditional: *a play indicator means the press plays, a progress bar
/// means progress, and a card with no play indicator navigates.* This function used to hand the
/// slot to `PosterMark` first and consult `press_plays` only in the `None` arm — so an IN-PROGRESS
/// tile drew no glyph at all, and on a shelf that plays (the Library's Continue Watching deck,
/// where nearly every tile is in progress) that is a card announcing nothing and then playing. The
/// resume bar under it is not the announcement: that bar is drawn on shelves that navigate too,
/// which is exactly the conflation being removed.
///
/// **`Watched` is the one exception and it is bounded rather than forgotten.** The tick is the only
/// carrier of "you have seen this" — the bar is absent by definition and the dimmed run is a hint,
/// not a statement — so it keeps the slot even where the press plays. The residual is a watched
/// tile on a playing shelf showing no ▶, and it is reachable on exactly one surface: the detail /
/// season episode filmstrip, where EVERY row plays and no navigating card is drawn beside it, so
/// there is no pair for a viewer to confuse. On the surface that does mix the two kinds — the
/// Library, deck shelf above discovery shelf — a watched item in Continue Watching is not a state
/// the server produces.
fn still_glyph(mark: PosterMark, press_plays: bool) -> Option<(crate::ui::icons::Icon, [f32; 4])> {
    match mark {
        // the bounded exception, above the action: see the note above
        PosterMark::Watched => Some((crate::ui::icons::Icon::Check, theme::TEXT_SECONDARY)),
        // the invitation, wherever the press accepts it — progress does not withdraw it
        _ if press_plays => Some((crate::ui::icons::Icon::Play, theme::RESUME_FILL)),
        PosterMark::None | PosterMark::InProgress => None,
    }
}

pub(crate) fn still_line(
    p: Painter,
    card: Rect,
    mark: PosterMark,
    label: &str,
    sub: &str,
    press_plays: bool,
    has_bar: bool,
    measure: &dyn crate::ui::machine::Measure,
) {
    // The pair is authored from the BOTTOM up, because that is what the two insets are about: the
    // sub line's baseline sits at the tile's own bottom inset and the label stacks above it.
    let (lsz, ssz) = (theme::size::LABEL, theme::size::CAPTION);
    let (sct, scb) = crate::text::text_cap_band(ssz, 0);
    let (_, lcb) = crate::text::text_cap_band(lsz, 1);
    let bot = if has_bar {
        STILL_LINE_BOT_BAR
    } else {
        STILL_LINE_BOT
    };
    let sy = card.y + card.h - bot - scb;
    let x0 = card.x + STILL_LINE_INSET;
    let right = card.x + card.w - STILL_LINE_INSET;

    // The SHOW, above: LABEL bold in primary ink, elided to the tile's own right inset.
    if !label.is_empty() {
        // `line-height: 1.15` on the sub, then the design's 2px gap, then this run's own descent —
        // measured through the cap bands rather than a literal, so a font swap cannot silently
        // close the pair up.
        let ly = sy - sct - STILL_PAIR_GAP - lcb;
        let run = measure.fit_line(label, right - x0, lsz, true);
        p.text(run.as_ptr(), x0, ly, lsz, theme::TEXT_PRIMARY, 0, 1);
    }

    // …and the IDENTIFIER under it, with the action glyph at its head.
    let mut lx = x0;
    if let Some((icon, tint)) = still_glyph(mark, press_plays) {
        let cy = sy + (sct + scb) * 0.5;
        crate::ui::icons::draw(
            p,
            icon,
            Rect::new(lx, cy - STILL_GLYPH_D * 0.5, STILL_GLYPH_D, STILL_GLYPH_D),
            tint,
        );
        lx += STILL_GLYPH_D + STILL_LINE_GAP;
    }
    if sub.is_empty() {
        return;
    }
    let run = measure.fit_line(sub, right - lx, ssz, false);
    p.text(run.as_ptr(), lx, sy, ssz, theme::TEXT_SECONDARY, 0, 0);
}

/// A landscape still's labels and resume bar. [`Art::Still`] supplies their ground as part of the
/// artwork, using a fused pass when possible. Every catalog still calls this after its card.
///
/// The order is `detail.rs`'s and is load-bearing: the bar belongs to the card's own bottom EDGE
/// rather than to the scrim above it, so it goes LAST or the 78%-black gradient darkens it. That is
/// also why a caller passes `None` for `card_row::strip`'s own `resume` closure and lets this draw
/// the bar — `strip` runs the `extra` hook after the tile is complete, so a shelf that let
/// `card_row` draw the bar and then painted the scrim from the hook had them the wrong way round.
///
/// **It exists because the composition had already drifted twice, and both times in the same
/// place**: a screen draws its shelf through one path and re-draws the FOCUSED tile through another
/// when a modal opens over it (`popover::Opener`), and the second path is the one that forgets.
/// The Library lost the show name and the tick off its lifted tile that way, and Search lost them
/// the same way one commit later — neither visible to a host test, which cannot observe a painter,
/// nor to an FPS scene, which never opens the popover. One function is the fix that generalises;
/// remembering harder is not.
///
/// `rad` is the tile's OWN radius at its current scale (`RowStyle::tile_radius`), not a constant:
/// `card_row` scales the corner with the focus pop, so a fixed 14 clips the scrim to a different
/// silhouette than the artwork under it at 1.09.
///
/// The label is the SHOW's name, falling back to the item's own title when the server sent none —
/// see [`still_line`] for why a shelf surface names the show rather than the episode.
pub(crate) fn still_overlay(
    p: Painter,
    m: &crate::catalog::CatalogMovie,
    card: Rect,
    rad: f32,
    press_plays: bool,
    measure: &dyn crate::ui::machine::Measure,
) {
    let show = if m.show_title.is_empty() {
        m.title.as_str()
    } else {
        m.show_title.as_str()
    };
    let bar = m.resume_frac();
    still_line(
        p,
        card,
        poster_mark(m),
        show,
        &crate::ui::fmt::episode_address(m.season_index as i64, m.ep_index as i64),
        press_plays,
        bar.is_some(),
        measure,
    );
    if let Some(frac) = bar {
        crate::ui::card_row::resume_bar(p, card, frac, rad, None);
    }
}

/// A persistent categorical LABEL on portrait artwork. This is deliberately separate from the
/// three watch-state marks: it describes what the item is (for example `SEASON 3` or `S3 · E4`),
/// while the disc/bar vocabulary describes viewing state. The label stands directly on the
/// artwork's shared bottom scrim, never in a badge or a fourth corner mark.
pub(crate) fn poster_label(
    p: Painter,
    card: Rect,
    rad: f32,
    text: &str,
    measure: &dyn crate::ui::machine::Measure,
) {
    if text.is_empty() || crate::route::card_labels() == 2 { return; }
    const INSET_X: f32 = 16.0;
    const INSET_BOT: f32 = 14.0;
    const SCRIM_H: f32 = 72.0;
    art_scrim(p, card, rad, SCRIM_H, STILL_SCRIM_A);
    let run = measure.fit_line(text, (card.w - 2.0 * INSET_X).max(0.0), theme::size::LABEL, true);
    let cap_h = measure.cap_h(theme::size::LABEL);
    Label::new(run.as_ptr(), theme::size::LABEL, theme::TEXT_PRIMARY)
        .bold()
        .v(VAlign::CapTop)
        .draw(p, Rect::new(card.x + INSET_X, card.y + card.h - INSET_BOT - cap_h,
            card.w - 2.0 * INSET_X, cap_h));
}

/// The gradient a [`still_line`] is read against — height and peak alpha.
///
/// **112 for the PAIR since 2026-09-05**, and the revision states its own reason: "the system's
/// 88px was measured for ONE line; two lines need the extra band, and the density is what the
/// contract was actually about". The peak is unchanged, which is the half that WAS the contract —
/// still a gradient, still full width, still never a pill.
///
/// [`STILL_SCRIM_H_1`] is the one-line band, kept rather than folded into the bigger number: the
/// detail filmstrip prints its runtime alone, and giving it the pair's gradient would darken a
/// third of every still to clear a line that is not there. [`Art::Still`] chooses the band from
/// the same show/title fallback as [`still_overlay`].
pub(crate) const STILL_SCRIM_H: f32 = 112.0;
pub(crate) const STILL_SCRIM_H_1: f32 = 88.0;
pub(crate) const STILL_SCRIM_A: f32 = 0.78;
/// The pair's left inset, and the SUB line's baseline distance from the tile's bottom edge.
pub(crate) const STILL_LINE_INSET: f32 = 16.0;
pub(crate) const STILL_LINE_BOT: f32 = 14.0;
/// …and the same distance on a tile that also carries a resume BAR. `Library Screens.dc.html` E:
/// "the label sits 22 from the bottom instead of 14 so the bar keeps its own 5px band clear".
/// Two numbers rather than a conditional at each call site, because the lift is a property of the
/// tile's contents and every surface that draws one owes it.
pub(crate) const STILL_LINE_BOT_BAR: f32 = 22.0;
/// The air between the show's line and the identifier under it — the design's 2px, on top of what
/// the two cap bands already leave.
pub(crate) const STILL_PAIR_GAP: f32 = 2.0;
/// The leading glyph's box, and the air between it and the run.
pub(crate) const STILL_GLYPH_D: f32 = 20.0;
pub(crate) const STILL_LINE_GAP: f32 = 8.0;

/// **The window of a resolved `tw × th` texture that [`card`] shows in `r`** — a cover crop, so a
/// picture is never stretched to its tile's aspect. Every image the app fetches is a
/// `/photo/:/transcode` with `minSize=1`, which COVERS the requested box rather than fitting it
/// (`img.rs`'s decode-budget note): a 2:3 headshot asked for at 300×300 comes back 300×450, and
/// sampling all of it into a 190-px circle squashed every portrait-shot actor to two-thirds of
/// their height. The crop's placement is the art's ([`art_crop`]); an undecoded texture is
/// [`crate::gfx::UV_FULL`], as `Rect::cover_uv` documents.
///
/// Pure, and the seam every art tile goes through — the shelf, the Library grid, Search, the
/// person page's portrait, the profile picker, extras, cast — so no one of them can draw a picture
/// at the wrong aspect by forgetting to ask.
pub(crate) fn art_uv(art: &Art, tw: f32, th: f32, r: Rect) -> [f32; 4] {
    r.cover_uv(tw, th, art_crop(art))
}

/// Where [`art_uv`]'s crop keeps the picture: a person's photo rides high so the face survives a
/// portrait source going into a circle; every other variant is even.
pub(crate) fn art_crop(art: &Art) -> crate::ui::Crop {
    match art {
        Art::Person { .. } => crate::ui::Crop::Headshot,
        Art::Poster(_) | Art::Still(_) | Art::Landscape(_) | Art::Thumb { .. } => crate::ui::Crop::Centre,
    }
}

/// A not-yet-loaded skeleton falls back to a rimmed fill (no shadow until the art arrives).
/// The source-facing half of the card primitive, also exercised without a GPU in
/// host admission tests. The same final rect then goes to the card composite below.
/// Text-only prewarming neither observes placement nor starts image work.
pub(crate) fn resolve_card_art(p: Painter, rect: Rect, art: &Art<'_>) -> (u32, f32, f32) {
    if p.is_recording() { return (0, 0.0, 0.0); }
    let _admission = art.motion_identity()
        .map(|id| crate::ui::card_motion::Scope::card(id, p.to_screen(rect).0));
    let image = match art {
        Art::Poster(m) => m.map(|m| resolve_tex_wh_on(m.sid, &m.thumb, POSTER_RES.0, POSTER_RES.1, 0)).unwrap_or((0, 0.0, 0.0)),
        Art::Still(m) => m.map(|m| resolve_tex_wh_on(m.sid, still_key(m), STILL_RES.0, STILL_RES.1, 0)).unwrap_or((0, 0.0, 0.0)),
        Art::Landscape(m) => m.map(|m| resolve_tex_wh_on(m.sid, backdrop_key(m), STILL_RES.0, STILL_RES.1, 0)).unwrap_or((0, 0.0, 0.0)),
        Art::Thumb { sid, key, res } | Art::Person { sid, key, res } => resolve_tex_wh_on(*sid, key, res.0, res.1, 0),
    };
    #[cfg(feature = "devtriggers")]
    crate::ui::card_motion_metrics::draw(image.0 != 0);
    image
}

/// The name a poster card draws on the neutral collection tile, when it draws one: a collection
/// row whose server sent no `thumb`. A composite or custom thumb is artwork and draws as a poster.
fn neutral_collection_name(m: Option<&crate::catalog::CatalogMovie>) -> Option<&str> {
    m.filter(|m| m.kind == crate::catalog::KIND_COLLECTION && m.thumb.is_empty()).map(|m| m.title.as_str())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn card(p: Painter, frame: Rect, art: Art, rad: f32, focused: bool, scale: f32, f: f32) {
    // Text prewarming visits an offscreen page. This leaf has no text: starting
    // image work here would bypass on-screen admission, and pollute its history.
    if p.is_recording() { return; }
    let r = if focused { frame.scaled(scale) } else { frame };
    // All card variants resolve inside their final placement scope. Neither the
    // screen nor its springs can forget to report a new positional expression.
    let image = resolve_card_art(p, r, &art);
    match art {
        Art::Poster(m) => {
            // **The ROW's server, not the current one.** A `thumb` path is a key on the server that
            // issued it — image-transcode paths embed a server-local ratingKey — so a bare
            // current-server `resolve_tex` (since removed) fetched every tile's art from
            // whichever server was current. That was invisible only while browsing a shared library
            // also re-pointed `current`; the moment that stopped, the Library grid of a friend's
            // library drew skeletons for most tiles and OUR films for the few ratingKeys that
            // happen to collide — both servers number from 1, so collisions are the normal case.
            let (t, tw, th) = image;
            if let Some(name) = neutral_collection_name(m) {
                // A collection with no artwork of its own: nothing will ever resolve, so a skeleton
                // would read as loading forever. It wears its mark and name instead, and no state
                // mark — a collection has no watch state (`poster_mark`).
                crate::ui::collection_tile::draw(p, frame, r, rad, name);
                return;
            }
            if t != 0 {
                p.tex_carded(t, art_uv(&art, tw, th, r), r, rad, theme::TINT_WHITE, f);
            } else {
                p.rect_sheened(r, rad, theme::SKELETON_TOP, theme::SKELETON_BOT);
            }
            // The ONE state language on every poster, drawn in this shared composite so Home
            // shelves + the Library grid + Search + the person page + the detail page's Related
            // shelf all inherit it: the amber WATCHED disc here (finished), the amber resume BAR
            // (`card_row::resume_bar`) for in progress, and — deliberately — NOTHING for never
            // started.
            //
            // **Inheriting it is a property of the ART VARIANT, not of the shelf**, and this line
            // claimed Related had it for months while Related passed `Art::Thumb` and so wore no
            // mark at all. A `Thumb` is a path and a size; only `Poster` carries the row the mark is
            // derived from, so a shelf that wants the state language must hand over a `CatalogMovie` —
            // which is what putting a real catalog row behind Related's tiles bought (2026-08-21,
            // `metadata::Related`).
            //
            // **Amber means "you have watched this"**, one hue for one vocabulary. Until 2026-08-13
            // this corner carried the opposite claim (an amber ANGLE marking a fully UNWATCHED
            // item), and the inversion is the design system's (`ArtTile`: "most of the server is
            // unwatched, so only a finished tile is marked — a bare tile means nothing has been
            // seen"). The old polarity made a freshly-added library a wall of amber where the mark
            // said nothing you could act on, and left the one item you had actually finished as the
            // only clean tile on the shelf; it also made the poster disagree with the episode
            // still beside it, whose `✓` has always meant watched.
            //
            // Never both marks. **In progress WINS over watched**, because the server keeps a
            // resume point on a finished-then-restarted item, so the wire says both. Being
            // part-way through a re-watch is what the viewer is actually doing (`detail::ep_state`
            // resolves the same three states for a still, and its table is the authority for all
            // of them).
            if let Some(m) = m {
                if poster_mark(m) == PosterMark::Watched {
                    draw_watched_disc(p, r, if focused { scale } else { 1.0 });
                }
            }
        }
        Art::Thumb { key: _, .. } => {
            let (t, tw, th) = image;
            if t != 0 {
                p.tex_carded(t, art_uv(&art, tw, th, r), r, rad, theme::TINT_WHITE, f);
            } else {
                p.rrect_sheened(r, rad, theme::CARD_PLACEHOLDER);
            }
        }
        // A LANDSCAPE tile of a real catalog row: the item's own 16:9 art, and the same state
        // language every poster wears. It is `Poster`'s twin and deliberately not `Thumb` — see
        // the paragraph in the `Poster` arm above, which says exactly this: a `Thumb` is a path and
        // a size, so only a variant carrying the ROW can derive a mark from it, and Related wore no
        // mark for months for precisely that reason. A shelf of episodes needs the mark as much as
        // a shelf of films does.
        Art::Still(m) => {
            let (t, tw, th) = image;
            let band = m.map_or(STILL_SCRIM_H_1, |m| {
                if m.show_title.is_empty() && m.title.is_empty() { STILL_SCRIM_H_1 } else { STILL_SCRIM_H }
            });
            let fused = !tile_glass_armed()
                && p.tex_carded_still(t, art_uv(&art, tw, th, r), r, rad, f, band, theme::scrim(STILL_SCRIM_A));
            if !fused {
                if t != 0 {
                    p.tex_carded(t, art_uv(&art, tw, th, r), r, rad, theme::TINT_WHITE, f);
                } else {
                    p.rect_sheened(r, rad, theme::SKELETON_TOP, theme::SKELETON_BOT);
                }
                if m.is_some() { still_ground(p, r, rad, band, STILL_SCRIM_A); }
            }
            // **No watched DISC.** `Library Screens.dc.html` E: "the watched disc is suppressed
            // whenever a stateLine is present — one mark per tile, and the line is it." Every
            // landscape still in the app wears one (the filmstrip's runtime, the Library shelf's
            // show name), and its tick sits inside that line, so a disc in the corner would be the
            // same fact twice — in two different vocabularies, on a tile with room for neither.
            //
            // The row is still carried rather than dropped back to `Art::Thumb`: `still_key`'s
            // fallback chain is a property of the ITEM, and the resume bar the caller draws needs
            // it too.
            let _ = m;
        }
        // A LANDSCAPE tile of a non-episode row (the detail page's Related shelf): the item's
        // backdrop, its poster as the fallback. Like `Still` it wears no watched disc — one mark per
        // landscape tile, and the resume bar the caller draws is the in-progress one. Unlike `Still`
        // it draws no on-tile scrim ground: the shelf's label hangs BELOW the tile, not on it.
        Art::Landscape(m) => {
            let (t, tw, th) = image;
            if t != 0 {
                p.tex_carded(t, art_uv(&art, tw, th, r), r, rad, theme::TINT_WHITE, f);
            } else {
                p.rect_sheened(r, rad, theme::SKELETON_TOP, theme::SKELETON_BOT);
            }
            let _ = m;
        }
        Art::Person { key, .. } => {
            let (t, tw, th) = image;
            if t != 0 {
                p.tex_carded(t, art_uv(&art, tw, th, r), r, rad, theme::TINT_WHITE, f);
            } else {
                p.rrect_sheened(r, rad, theme::CARD_PLACEHOLDER);
                // Only for a person the server has NO headshot of — an unresolved texture with a
                // key behind it is merely still loading, and glyphing that would flash a "no
                // photo" mark on every tile of every page for the length of its fetch.
                if key.is_empty() {
                    // quantize the glyph box to 4px so the focus-pop animation reuses a handful of
                    // cached icon masks instead of rasterizing + uploading one per rounded pixel
                    // (same discipline as the unwatched angle above)
                    let d = ((r.w * PERSON_GLYPH_RATIO) / 4.0).round() * 4.0;
                    crate::ui::icons::draw(
                        p,
                        crate::ui::icons::Icon::User,
                        Rect::new(r.cx() - d * 0.5, r.cy() - d * 0.5, d, d),
                        theme::TEXT_TERTIARY,
                    );
                }
            }
        }
    }
}

/// Which state mark a poster wears — the pure half of [`card`]'s corner, split out for exactly the
/// reason `detail::ep_state` is: the CHOICE is the behaviour, while drawing it needs a GL context no
/// host test has. Source-admission tests additionally exercise `card` with the host GL stubs.
///
/// | state | mark | drawn by |
/// |---|---|---|
/// | never started | nothing — and most of a server is here | — |
/// | in progress | the full-bleed resume BAR | the CALLER (`card_row::draw_tile`/`draw_focused`) |
/// | watched | the amber corner DISC | [`card`] |
///
/// [`PosterMark::InProgress`] is *defined* as "[`CatalogMovie::resume_frac`] has a value" — precisely
/// when the caller draws the bar — so the two halves cannot disagree and put two marks on one tile.
/// That is also the precedence: a re-watch in flight outranks the watched flag, because the
/// server reports both on a finished-then-restarted item and being part-way through the re-watch
/// is what the viewer is doing. Same answer as the still's resolver, on the same item.
///
/// The three states are the app's ONE watch-state vocabulary, not the poster's alone: the detail
/// hero's watch controls ([`crate::ui::detail`]'s `hero_watch_state`) and the tile context menu's
/// state rows ([`row_watch_state`], and `detail::ep_watch_state` for one episode of a loaded season)
/// all resolve into this same enum, so "what state is this item in" has one answer and one set of
/// names wherever it is asked.
///
/// There are four resolvers rather than one because the INPUTS differ — a catalog row, a loaded
/// `metadata::Detail`, one `metadata::Episode` — and, in exactly one place, because the QUESTION
/// does: a MARK describes while a CONTROL promises what its press delivers, so a container mid-run
/// wears no mark ([`poster_mark`]) and still offers both write verbs ([`row_watch_state`],
/// `hero_watch_state`). Each of the three names the other it departs from.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum PosterMark {
    /// never started — and the `Default`, because most of a server is here
    #[default]
    None,
    InProgress,
    Watched,
}

/// Resolve [`PosterMark`] from a catalog row. Total and mutually exclusive by construction.
///
/// Keyed on `CatalogMovie::watched` — **not** on `!unwatched`, which is a weaker claim for a container:
/// a SHOW with one episode played is `!unwatched` but nowhere near done, and marking it watched is a
/// statement the viewer can see is false. Partly-watched shows therefore land on [`PosterMark::None`]
/// beside never-started ones; the true statement about a series mid-run is where its next episode
/// stands, which a poster in a grid is not the place for. **That is this function's rule and not the
/// enum's** — a MENU asking which verbs are reachable gets a different answer for the same show, and
/// asks [`row_watch_state`] instead.
pub(crate) fn poster_mark<T: crate::ui::tile::Tile + ?Sized>(m: &T) -> PosterMark {
    if m.progress().is_some() {
        return PosterMark::InProgress;
    }
    if m.watched() {
        PosterMark::Watched
    } else {
        PosterMark::None
    }
}

/// **The watched disc a poster wears** — the reference's 40px accent circle with a dark tick, in
/// its top-right corner (`position: absolute; top: 12px; right: 12px`).
///
/// A STATEMENT, not a control: it says the item is DONE, which is why it is
/// [`PosterMark::Watched`] and not "not unwatched" (see [`poster_mark`]). The caller decides
/// whether the tile earns it; this only draws it, at the scale the tile was built with so it
/// rides a focus pop instead of sliding out of its corner.
pub(crate) fn draw_watched_disc(p: Painter, card: Rect, s: f32) {
    let d = 40.0 * s;
    let inset = 12.0 * s;
    let disc = Rect::new(card.x + card.w - d - inset, card.y + inset, d, d);
    p.rect(disc, d * 0.5, theme::accent(), theme::accent(), 0.0);
    let glyph = d * 0.56;
    crate::ui::icons::draw(p, crate::ui::icons::Icon::Check,
        Rect::new(disc.x + (d - glyph) * 0.5, disc.y + (d - glyph) * 0.5, glyph, glyph),
        theme::ink_on_accent());
}

/// The same three states asked as the **write-verb** question: which ends of the watch range can
/// this row still be sent to — i.e. whether a menu offers *Mark as Watched*, *Mark as Unwatched*, or
/// BOTH ([`crate::screens::item_menu`]'s state group).
///
/// It is [`poster_mark`] plus one rule, and the split is the same one the detail hero draws
/// ([`crate::ui::detail`]'s `hero_watch_state`): **a mark DESCRIBES, a control PROMISES.** A poster
/// says nothing about a show three episodes into ten, because "where its next episode stands" is not
/// a statement a tile in a grid can make — so `poster_mark` sends a container mid-run to
/// [`PosterMark::None`], beside the never-started. A menu is asking something else entirely, and for
/// a show in the middle both verbs are reachable and both are true, so it is [`PosterMark::InProgress`]
/// and gets the pair. Anything else and the two surfaces the owner reaches this item through — the
/// hero's discs and the tile's menu — would disagree about one item.
///
/// The extra rule is exactly "**neither end**", which needs no `kind` test: for a leaf `unwatched`
/// and `watched` are complements (`viewCount == 0` vs `> 0`), so only a CONTAINER can be neither, and
/// a container that is neither is one with some leaves viewed and some not (the row conversion's
/// own comparison). The
/// one other row that lands here is a container the server sent no leaf counts for, where both flags
/// are false: that item's state is unknown, both verbs are legitimate, and neither LABEL claims a
/// state — each names the outcome its press produces.
///
/// Leaves are delegated rather than re-derived, so the resume-point edge cases (`resume_frac`'s "at
/// or past the end is finished, not in progress") stay in one place.
pub(crate) fn row_watch_state<T: crate::ui::tile::Tile + ?Sized>(m: &T) -> PosterMark {
    if !m.unwatched() && !m.watched() {
        return PosterMark::InProgress;
    }
    poster_mark(m)
}

/// The app's **two watch-state verbs**, written down once.
///
/// Two surfaces offer this pair of writes — the press-and-hold card menu's state group
/// ([`crate::screens::item_menu`]) and the detail hero's discs, whose focused verb the hero names
/// at the row's right end - and they are the same two actions on the same item.
/// A menu row reading *Mark as Watched* beside a control reading *Watched* would read as two
/// different writes, so both take the words from here. They sit beside [`row_watch_state`] because
/// that function is the other half of the same vocabulary: it decides WHICH of these a surface may
/// offer, and these are what it offers.
///
/// Each names the OUTCOME its press produces, never the state the item is in — which is what lets
/// a part-watched item show both at once without either being a lie.
pub(crate) fn mark_watched_verb() -> &'static str { crate::i18n::msg::widgets_action_mark_watched() }
pub(crate) fn mark_unwatched_verb() -> &'static str { crate::i18n::msg::widgets_action_mark_unwatched() }

/// …and the third verb the same two surfaces share: **play this from 00:00, ignoring the resume
/// point.** The detail hero's disc and the card menu's row are one action, so they carry one WORD —
/// this one. Before 2026-08-21 they did not even do that: the row said this and the disc said
/// nothing at all, which is what the row's own verb caption fixed.
///
/// **They deliberately carry two GLYPHS, and that is not the same mistake.** The row draws
/// [`crate::ui::icons::Icon::PlayStart`], the hero disc draws `Icon::Restart` — because the disc is
/// icon-only at rest and stands beside the Play pill, where a play-triangle-with-a-bar is that
/// pill's own mark plus a 3px stem, while the row's glyph sits next to the words above and nothing
/// resembling a play mark. The two were reconciled onto one glyph for a day and it was wrong;
/// `Icon::Restart`'s doc is the argument. One action, one word, and the mark chosen per surface for
/// what that surface has to tell apart.
pub(crate) fn play_from_start_verb() -> &'static str { crate::i18n::msg::widgets_action_play_start() }
pub(crate) fn play_trailer_verb() -> &'static str { crate::i18n::msg::widgets_action_play_trailer() }

/// Person-glyph box as a fraction of a headshot tile — the [`Art::Person`] fallback's one ratio.
/// Deliberately TIGHTER than [`DISC_ICON_RATIO`] (0.54, the ratio every disc *control* glyph uses,
/// and what the profile chip's own fallback works out to): a headshot tile is 190px, and 0.54 of it
/// is past `icons::tex_for`'s 96px rasterization clamp — the mask would be upscaled and soft. At
/// 0.44 the box lands at 84-88px across the whole focus pop, inside the clamp and crisp.
const PERSON_GLYPH_RATIO: f32 = 0.44;

/// The scale a focused card pops to (shared by every animated card row).
pub(crate) const CARD_FOCUS_SCALE: f32 = 1.07;

/// The scale a focused CONTROL face pops to — the design system's `--focus-scale-control`.
///
/// Every control face takes it: [`Button`], [`CircleButton`] and [`TransportButton`]. It is
/// deliberately the generic tile's number and no larger — the FILL already carries focus here, so
/// the pop is the second half of a signal rather than the whole of one, and a control that popped
/// like a poster (1.09) would out-shout the artwork it sits on.
///
/// **A control inside a TRACK does not take it.** The top tab bar's pills and the profile chip are
/// focused by their row's own motion — the capsule travelling, the chip unfurling — and a pill that
/// also grew would be two answers to one question. The season strip's BARE pills are not in a track
/// and do pop — through [`TabGround::Plated`], which carries the factor to the focus capsule that IS
/// the focused pill's face. That last sentence was here for months while nothing in the draw scaled
/// anything: a claim about another module cannot be compiled, so it read as a description and was
/// a specification nobody had executed.
///
/// Written as its own constant rather than an alias of [`CARD_FOCUS_SCALE`] because the two are
/// separate design decisions that happen to have landed on one number; either may move alone.
pub(crate) const CTRL_FOCUS_SCALE: f32 = 1.07;

/// The gap between two controls that form ONE GROUP — the design system's `--control-gap`, which
/// sits in `tokens/layout.css` under *Controls* rather than on the `theme::space` ladder, because
/// it is a property of the control family and not a rung of the vertical rhythm (20 is not on that
/// ladder at all: `SM` is 16 and `MD` is 24).
///
/// **It is deliberately smaller than a `space` rung, and that is the whole distinction.** A
/// spacing rung separates two things you read as SEPARATE — a primary action and a hint beside it,
/// a heading and its body. Two peer answers are one object with two faces, so they sit closer than
/// any block gap would put them; at `space::LG` 40 the pair reads as two unrelated controls that
/// happen to share a row. The decision alert's `Cancel`/`Delete` pair has always used this
/// distance (`decision_alert::BUTTON_GAP`, the design's `--alert-btn-gap`); the two are separate
/// tokens in the design system that happen to have landed on one number, so either may move alone.
pub(crate) const CONTROL_GAP: f32 = 20.0;

/// One control ROW's focus pop — a spring per control, so the arriving face grows while the one
/// being left behind shrinks.
///
/// A row rather than a widget owns this for the reason every animated row in this app does
/// ([`crate::ui::card_row`]): the pop is a property of a control's place in a row, the widgets are
/// immediate-mode and keep nothing between frames, and the leaving control still needs a value after
/// it has stopped being the focused one. A single global spring cannot express that — it would have
/// to snap the outgoing face to 1.0 the instant focus moved, which is the 4px jump this exists to
/// avoid.
///
/// The spring is **critically damped**, on [`K_SCALE`](crate::ui::consts::K_SCALE) — a control face
/// arriving at focus is the SAME motion a poster's focus pop is, and neither bounces. The design
/// system is explicit and states it twice: `tokens/motion.css` opens with "the only thing that
/// BOUNCES is the press release: focus ARRIVING is a calm grow, the CLICK is what rings", and the
/// `--ease-bounce` token's own comment says to use it "for the press spring-back and NOTHING else —
/// never a focus pop, a fade, a slide, or anything that carries text". `Button.jsx` spends the two
/// curves accordingly: `--ease-spring` on arrival, `--ease-bounce` only while `releasing`.
///
/// **This was underdamped until 2026-08-22**, on `press`'s own release constants, under a comment
/// claiming the design system named two bouncing things. It names one. The pop is the tile's spring
/// now — the same `K_SCALE` `card_row` steps every shelf with — so a capsule and a poster answer the
/// same event at the same rate, which is the thing that was actually worth sharing. What still
/// belongs to `press` is the click, and that is folded in by [`scale`](Self::scale) below.
///
/// [`scale`](Self::scale) folds in [`press::scale`](crate::ui::press::scale) for the focused control
/// only. The dip is a FACTOR on top of the focus scale — that is what makes a press read the same on
/// a 1.07 capsule as on a 1.09 poster — and it belongs to the control being pressed, which is always
/// the focused one.
pub struct CtlPop<const N: usize> {
    sp: [Spring; N],
    focused: Option<usize>,
}
impl<const N: usize> CtlPop<N> {
    /// Captured geometry needs the spring velocity as well as its current scale: the next
    /// input may land after another Tick. GPU resources and paint palettes are not encoded.
    pub(crate) fn write_motion(&self, c: &mut crate::ui::machine::Canon) {
        let Self { sp, focused } = self;
        c.seq(sp.len());
        for spring in sp { c.f32(spring.pos).f32(spring.vel); }
        c.option(*focused, |c, i| { c.u32(i as u32); });
    }

    /// **At REST, not growing in.** Every control starts at its drawn scale, so a row that has just
    /// mounted paints all its controls on its first frame instead of popping them in one after
    /// another (the owner's 2026-11-10 pass: "deben renderizarse todos a la vez"). The pop belongs
    /// to the FOCUSED control only, and this is the size everything else rests at.
    pub const fn new() -> Self {
        Self {
            sp: [Spring::at(1.0); N],
            focused: None,
        }
    }
    /// Advance every control's spring toward its target for this frame. `focused` is the index of
    /// the control holding focus, or `None` when the row has none at all (the page scrolled away
    /// from it, a panel took over), which closes every pop.
    pub fn step(&mut self, focused: Option<usize>, dt: f32) {
        self.focused = focused;
        for (i, sp) in self.sp.iter_mut().enumerate() {
            let target = if focused == Some(i) {
                CTRL_FOCUS_SCALE
            } else {
                1.0
            };
            sp.step(target, crate::ui::consts::K_SCALE, dt);
        }
    }
    /// Control `i`'s drawn scale this frame, press dip included. Out-of-range asks answer 1.0 rather
    /// than panicking: a row whose control COUNT changes with the item (`detail::hero_ctls`) indexes
    /// this by a position that can outrun `N` for a frame while the set is being rebuilt.
    pub fn scale(&self, i: usize) -> f32 {
        self.scale_with(i, crate::ui::press::scale())
    }
    /// Captured-input counterpart for owned screens: paint and placement use the same frame's
    /// press value, without consulting the legacy global press machine. Zero means no press read.
    pub fn scale_with(&self, i: usize, press_scale: f32) -> f32 {
        let s = self.sp.get(i).map(|sp| sp.pos).unwrap_or(1.0);
        if self.focused == Some(i) {
            s * if press_scale > 0.0 { press_scale } else { 1.0 }
        } else {
            s
        }
    }
    /// Drop every pop to rest with no motion in between — for a page being torn down or re-mounted,
    /// so the next mount does not open on a control already popped (`detail::reset_view_state`).
    pub fn reset(&mut self) {
        self.focused = None;
        for sp in self.sp.iter_mut() {
            sp.jump(1.0);
        }
    }
}
impl<const N: usize> Default for CtlPop<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// Icon box as a fraction of a round control's diameter — the ONE ratio every disc glyph uses
/// (transport CC/Audio buttons, CircleButton vector icons, the Continue-Watching play badge).
pub(crate) const DISC_ICON_RATIO: f32 = 0.54;

/// The air between one control of an ACTION ROW and the next, edge to edge — the sibling of
/// [`StatusOverlay::CTRL_H`] on the other axis, and the second half of what makes the home hero's
/// row and the detail hero's row one object rather than two that agree by inspection. Both wrote
/// out a private `20.0` (Home's `HERO_CTRL_GAP`, `detail::CGAP`), so the rhythm those rows are meant
/// to share was a number two files happened to hold the same copy of.
///
/// Deliberately NOT a [`theme::space`] rung: that ladder is the gap between stacked BLOCKS in a
/// page's vertical flow, and this is the air inside one horizontal control row, measured against
/// the 60px control it separates. Adding a 20 to the ladder to launder it would put a rung on the
/// scale that no block spacing may use, which is worse than an honest constant with a home.
pub(crate) const CTRL_GAP: f32 = 20.0;

/// A media card shared by the episode picker and the chapters strip so they resolve + animate
/// identically: the thumbnail (at `res`, or a dark placeholder), a focus scale-pop about the centre +
/// the focus treatment (soft drop-shadow + top sheen) when `focused` (the caller owns the `scale`
/// spring).
pub(crate) fn draw_card(
    p: Painter,
    frame: Rect,
    sid: ServerId,
    thumb: &str,
    res: (c_int, c_int),
    radius: f32,
    focused: bool,
    scale: f32,
) {
    // pop factor from the caller's scale spring (0 at rest → 1 at full focus scale) drives the folded shadow
    let f = if focused {
        ((scale - 1.0) / (CARD_FOCUS_SCALE - 1.0)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    card(
        p,
        frame,
        Art::Thumb {
            sid,
            key: thumb,
            res,
        },
        radius,
        focused,
        scale,
        f,
    );
}

/// How many flat bands [`art_scrim`]'s shader-failure fallback uses for its corner region. 3 is
/// enough that the step between them is ~0.03 alpha, well under a visible edge.
const SCRIM_CORNER_BANDS: usize = 3;

/// **THE progress bar** — the app's one "how far into this am I" mark, on every tile shape: the bottom
/// band of the artwork itself, full-bleed edge to edge, square-ended fill, clipped to the card's own
/// rounded silhouette so the amber visibly wraps the bottom corner arcs (the mock draws two square
/// strips under a `overflow:hidden`, which is what that clip reproduces).
///
/// One function for the Continue Watching poster and the episode still, because it is meant to be the
/// SAME bar: the still used to draw an inset rounded capsule 16px up while a CW card drew this, so
/// "how far in am I" was two different objects on two screens of one app.
///
/// Two details are load-bearing, both learned on the panel:
///
/// * **The band is snapped to whole composited pixels.** `gfx::clip_set` truncates its scissor to
///   integer rows while the fill is antialiased at fractional coordinates, so an unsnapped band leaves
///   a hairline of either unscrimmed artwork or double-darkened scrim (see [`art_scrim`], same cause).
/// * **Track and fill never share a pixel.** They used to be drawn as full-width track, then fill over
///   it — two translucent fills (α .22 and α .95), each with its own antialiased edge, compositing on
///   the same pixels where the card's SDF coverage is partial. Along the bottom-LEFT corner arc that
///   sum came out brighter than either one alone: a 1–2px light fleck at the corner, which pulsed as
///   the focus pop moved the geometry. Splitting the band at the played fraction removes the overlap
///   rather than trying to tune around it.
pub(crate) fn progress_bar(p: Painter, card: Rect, rad: f32, h: f32, frac: f32, ink: [f32; 4],
    track: bool) {
    let snap = |y: f32| crate::gfx::snap(y + p.dy) - p.dy;
    let bottom = card.y + card.h;
    let top = snap(bottom - h.min(card.h));
    if bottom <= top {
        return;
    }
    let right = card.x + card.w;
    // the split is a whole pixel too, so the fill's square end is a clean edge rather than a column
    // of half-covered amber
    let split = (card.x + card.w * frac.clamp(0.0, 1.0))
        .round()
        .clamp(card.x, right);
    if split > card.x {
        p.clip(Rect::new(card.x, top, split - card.x, bottom - top));
        p.rrect(card, rad, rad, ink);
    }
    if track && split < right {
        p.clip(Rect::new(split, top, right - split, bottom - top));
        p.rrect(card, rad, rad, theme::RESUME_TRACK);
    }
    p.clip_clear();
}

/// The corner radius of [`text_block_highlight`] — the detail page's About columns and its episode
/// filmstrip both drew an 18 here, independently, and it is one object doing one job.
pub(crate) const TEXT_BLOCK_HL_RAD: f32 = 18.0;

/// **THE "this block of text is the thing you are on" panel** — the focus mark for a run of prose
/// that is not a card: the detail page's four About columns and its episode filmstrip's metadata
/// row. One function, because `ui/CLAUDE.md` names those two call sites as one idiom and they had
/// already drifted once (the About footer wrote a bare `18.0` while the filmstrip named a const).
///
/// It is a very quiet wash ([`theme::OVERLAY_FOCUS_SOFT`], 7% white) and that is the whole reason
/// it needs the **shadow** rather than a heavier fill: over the detail page's ambient ground a 7%
/// panel has almost no edge of its own, so it reads as a smudge rather than as a raised surface,
/// and lifting the wash instead would put a bright rectangle over the prose it exists to point at.
/// **No stroke, no rim, no glass** — the mark is a wash plus a lift, and nothing else. (The owner
/// ruled all three out for a selection on 2026-08-21, on seeing what the previous shadow drew.)
///
/// **Both halves of the shadow are here because the panel is SEE-THROUGH, and neither of them can
/// be borrowed from the card family.**
/// - [`Painter::shadow_outside`], not [`Painter::shadow`]: the tile path throws away a BOX-shaped
///   interior inset by `radius + 1` px, which leaves a full-strength band of ink under the
///   occluder's own rim ending in a hard step. A card hides that band; a 7% wash shows it, and it
///   reads as a dark rounded FRAME with the wash inset inside it — which is exactly what was
///   shipping. The `_outside` cut is the panel's own rounded shape, so no ink lands under it.
/// - [`theme::TEXT_BLOCK_SHADOW_BLUR`]/`_DY`/`_A`, not the `CARD_SHADOW_REST_*` triple: a contact
///   shadow tuned to be seen only where it escapes past an opaque poster is fully visible here, and
///   at 11px/0.34 its falloff has a readable boundary on a wide straight edge. That token block
///   carries the reasoning.
pub(crate) fn text_block_highlight(p: Painter, r: Rect) {
    p.shadow_outside(
        r,
        TEXT_BLOCK_HL_RAD,
        theme::TEXT_BLOCK_SHADOW_BLUR,
        theme::TEXT_BLOCK_SHADOW_DY,
        theme::with_a(theme::CARD_SHADOW, theme::TEXT_BLOCK_SHADOW_A),
    );
    p.rrect(
        r,
        TEXT_BLOCK_HL_RAD,
        TEXT_BLOCK_HL_RAD,
        theme::OVERLAY_FOCUS_SOFT,
    );
}

// ---- Keyline chip: the FINE-PRINT outlined chip — a hairline box round a very short label, sized to
// hug it. Its one job is the content rating beside an episode's air date (`18+` / `TV-MA`).
//
// Deliberately NOT `badge` + `BadgeStyle::Outlined`, which is the same shape two rungs up: that chip
// is built on `BADGE_H` (34) with 12px padding, a 2px keyline and a BOLD `CAPTION` label, because it
// exists to sit in a row of metadata chips and hold its own. Down here it has to sit beside a 22px
// air date as the dimmest thing on the tile, and at badge's weight it outweighed the episode TITLE
// above it. `BADGE_H` stays one band for every `BadgeStyle`, as documented — this is a different leaf,
// not a resized one.
const KEYLINE_PAD_X: f32 = 7.0;
const KEYLINE_PAD_Y: f32 = 6.0;
const KEYLINE_RAD: f32 = 5.0;
const KEYLINE_W: f32 = 1.5;
/// The chip's label weight — the mock's `font-weight:600`. See [`keyline_chip`] for why it is bold.
const KEYLINE_BOLD: std::os::raw::c_int = 1;

/// The width [`keyline_chip`] will occupy for `text` — the measure-first companion.
pub(crate) fn keyline_chip_w(text: &str, measure: &dyn crate::ui::machine::Measure) -> f32 {
    measure.width_str(text, theme::size::CAPTION, KEYLINE_BOLD != 0) + 2.0 * KEYLINE_PAD_X
}

/// Draw a fine-print keyline chip with its LEFT edge at `x`, centred on `cy`; returns its width.
///
/// **A real hollow ring** ([`Painter::rring`]), so whatever is behind it shows through the middle —
/// the mock's `box-shadow: inset 0 0 0 1.5px …` with no `background`. It used to be a KNOCKOUT
/// (stroke colour, then the interior repainted in a `bg` the caller named), which is exact on a
/// flat panel and wrong over artwork: on the detail hero's identity line the ground is a backdrop
/// plus two scrim ramps, so a chip claiming `SURFACE_APP` read as a dark box over a bright still
/// instead of a hairline. The parameter is gone rather than defaulted — there was no honest value
/// for it, which is the point.
/// The ring takes the LABEL'S OWN INK, and the mock's `rgba(255,255,255,.34)` deliberately does
/// not port — it cannot. `Painter::rring` is the SDF's rim band, whose coverage is the product of
/// two 1.5px-wide smoothsteps (`fs_src.frag`); at [`KEYLINE_W`] the window where both reach 1 is
/// about a QUARTER of a pixel, so no pixel centre lands in it and a thin rim never resolves to
/// more than a fraction of its stated alpha. Measured on the panel: `white .34` came out ~12
/// levels above the ground where the arithmetic says ~87 — an outline nobody can see. The opaque
/// ink is what makes a 1.5px ring exist at all here, and it is what shipped before this was
/// briefly "corrected" to the mock's literal value.
///
/// The label is BOLD for the same reason the mock sets `font-weight:600` on it: two or three caps
/// at `CAPTION` inside a ring have to hold their own against it, and regular weight is what made
/// this chip read as an empty frame in the first device photograph of the identity line.
pub(crate) fn keyline_chip(p: Painter, x: f32, cy: f32, text: &str, col: [f32; 4], measure: &dyn crate::ui::machine::Measure) -> f32 {
    let lc = match std::ffi::CString::new(text) {
        Ok(c) => c,
        Err(_) => return 0.0,
    };
    let w = keyline_chip_w(text, measure);
    let h = measure.cap_h(theme::size::CAPTION) + 2.0 * KEYLINE_PAD_Y; // hugs the label's cap band, not a fixed band
    p.rring(
        Rect::new(x, cy - h * 0.5, w, h),
        KEYLINE_RAD,
        KEYLINE_W,
        col,
    );
    p.text(
        lc.as_ptr(),
        x + KEYLINE_PAD_X,
        crate::text::text_vcenter_y(theme::size::CAPTION, KEYLINE_BOLD, cy),
        theme::size::CAPTION,
        col,
        0,
        KEYLINE_BOLD,
    );
    w
}

// ---- Key cap + key hint: a REMOTE BUTTON named in running prose --------------------------------
//
// "Press [BACK] to return" — the line every read-only alert panel closes with (`Alert Views.dc.html`
// 1A/1B/1C all carry it, 1E states the rule: the panels that hold no control close on BACK, so the
// line IS the whole affordance) and the line the player's failure read-out already carried.
//
// **The cap is the point, not decoration.** `BACK` set in the same prose as the words around it
// reads as a word; the same three letters inside a keyline read as the thing under your thumb. That
// distinction has to survive a PHOTOGRAPH of a television in an issue thread, which is the failure
// read-out's whole output format, and a keyline survives a phone camera's chroma subsampling where
// a colour or weight change does not.
//
// The idiom was written first as a private `draw_hint_with_keycap` in `player_hud.rs`, screen-local
// and centred on `SCR_W`. It is here because the alert panels want the same object RIGHT-aligned
// inside a panel, and the guide's rule 4 answers that: promote the widget, don't fork it. Three
// alert lanes reached for it independently and all three rejected the HUD's CONSTRUCTION for the
// same reason, below.
//
// **The cap is a genuinely hollow ring in the LABEL'S OWN INK**, which is `keyline_chip`'s
// construction and its measured reason — read that one before retuning either. The HUD's original
// drew the ring as a knockout (a white-at-.34 rounded rect, then the interior repainted OPAQUE
// BLACK) and got away with it because the video plane behind the read-out is black by construction.
// On a glass panel that interior is a black hole punched through the frost. Going hollow is
// therefore forced — and the alpha cannot come with it: at [`KEYCAP_W`] 1.5 the SDF's rim coverage
// is the product of two 1.5px smoothsteps, whose overlap is about a quarter of a pixel, so a
// stated `.34` resolves to roughly a tenth of that on screen. `keyline_chip` measured it (~12
// levels above ground where the arithmetic says ~87). Opaque ink is what makes a 1.5px ring exist.
//
// The player's failure read-out no longer draws a key cap at all: its actions are real buttons
// (`StatusOverlay`'s row, `player::failure_actions`), so this is the one cap construction left.
/// The cap's outer height — a fixed band, unlike [`keyline_chip`], which hugs its label's cap band.
/// A key cap stands for a physical button, so every cap in the app is the same size whatever word
/// is on it; only the WIDTH grows.
pub(crate) const KEYCAP_H: f32 = 36.0;
/// The narrowest a cap is ever drawn. `BACK` sets it; `OK` would otherwise come out as a stub, and
/// two caps of different widths on one line read as two different objects.
const KEYCAP_MIN_W: f32 = 74.0;
const KEYCAP_PAD_X: f32 = 12.0;
const KEYCAP_RAD: f32 = 8.0;
/// Stroke width — the design's 1.5, the same weight as [`keyline_chip`]'s and `ControlStyle::Keyline`'s.
const KEYCAP_W: f32 = 1.5;
/// A cap's label is BOLD [`theme::size::MICRO`]: it is a one-line de-emphasised LABEL in the rung's
/// own terms, and it must hold its own inside a ring at a size below the reading floor.
const KEYCAP_BOLD: c_int = 1;
/// Legacy-fragment spacing around a cap. Complete translated sentences retain their own spaces
/// and use no added gap. The design's `gap:12`, which every
/// alert footer in `Alert Views.dc.html` sets (§1A's and both of §1B's runs). It shipped at a
/// hand-tuned 14 in all three lanes that built one of these panels, none of which could read the
/// spec; two pixels either side of one cap is not a thing anyone would have found by looking.
const KEYCAP_GAP: f32 = 12.0;

/// The glyph box inside a [`CapFace::Glyph`] cap. A remote's arrow keys carry an arrow, not a
/// word, so their cap wears the design system's chevron; 20px lands the chevron's ink at about the
/// cap height of the bold `MICRO` label a word cap carries, so the two kinds of cap read as one family.
const KEYCAP_GLYPH: f32 = 20.0;

/// What is printed on a [`key_cap`]: the key's NAME (`BACK`, `OK`) or, for a key whose face is a
/// symbol (the remote's arrows), the design system's glyph for it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum CapFace<'a> {
    Label(&'a std::ffi::CStr),
    Glyph(crate::ui::icons::Icon),
}

/// The width [`key_cap`] will occupy for `face` — the measure-first companion, so a caller can
/// right-align or centre the whole line before drawing any of it.
pub(crate) fn key_cap_w(face: CapFace<'_>, measure: &dyn crate::ui::machine::Measure) -> f32 {
    let inner = match face {
        CapFace::Label(label) => measure.width(label, theme::size::MICRO, KEYCAP_BOLD != 0),
        CapFace::Glyph(_) => KEYCAP_GLYPH,
    };
    (inner + 2.0 * KEYCAP_PAD_X).max(KEYCAP_MIN_W)
}

/// Draw one key cap with its LEFT edge at `x`, centred on `cy`; returns its width.
pub(crate) fn key_cap(
    p: Painter,
    x: f32,
    cy: f32,
    face: CapFace<'_>,
    ink: [f32; 4],
    measure: &dyn crate::ui::machine::Measure,
) -> f32 {
    let w = key_cap_w(face, measure);
    p.rring(
        Rect::new(x, cy - KEYCAP_H * 0.5, w, KEYCAP_H),
        KEYCAP_RAD,
        KEYCAP_W,
        ink,
    );
    match face {
        CapFace::Label(label) => {
            let tw = measure.width(label, theme::size::MICRO, KEYCAP_BOLD != 0);
            p.text(
                label.as_ptr(),
                x + (w - tw) * 0.5,
                crate::text::text_vcenter_y(theme::size::MICRO, KEYCAP_BOLD, cy),
                theme::size::MICRO,
                ink,
                0,
                KEYCAP_BOLD,
            );
        }
        CapFace::Glyph(icon) => crate::ui::icons::draw(
            p,
            icon,
            Rect::new(
                x + (w - KEYCAP_GLYPH) * 0.5,
                cy - KEYCAP_GLYPH * 0.5,
                KEYCAP_GLYPH,
                KEYCAP_GLYPH,
            ),
            ink,
        ),
    }
    w
}

/// `{pre} [KEY] {post}` — one line of fine print with a [`key_cap`] set into the middle of it.
///
/// Measure-then-place, because a caller needs the width before it knows the x: an alert panel
/// right-aligns the line against its own padding edge (`right - hint.width()`), and the same
/// arithmetic centres it (`(w - hint.width()) * 0.5`) for whoever wants that. It places by x rather
/// than centring itself precisely so that both are the caller's to choose — the alignment is the
/// half that belongs to the screen, the assembled line is the half that does not.
///
/// `new` borrows the three C strings for the draw lifetime. `translated` owns its surrounding
/// prose so a whole sentence can move the borrowed keycap without risking a dangling string.
pub(crate) struct KeyHint<'a> {
    pre: std::borrow::Cow<'a, std::ffi::CStr>,
    key: CapFace<'a>,
    post: std::borrow::Cow<'a, std::ffi::CStr>,
    /// Legacy fragment callers supply no whitespace; complete translated sentences supply it.
    fragment_gap: f32,
}

#[derive(Debug, PartialEq)]
struct KeyHintLayout {
    key_x: f32,
    post_x: f32,
    width: f32,
}

impl<'a> KeyHint<'a> {
    pub(crate) fn new(
        pre: &'a std::ffi::CStr,
        key: &'a std::ffi::CStr,
        post: &'a std::ffi::CStr,
    ) -> Self {
        Self { pre: pre.into(), key: CapFace::Label(key), post: post.into(), fragment_gap: KEYCAP_GAP }
    }

    /// A complete translated sentence containing one object-replacement character for the key.
    /// Translators may move that placeholder to either end of the sentence without changing the
    /// layout code. The owned runs keep their UTF-8 C strings alive for the entire draw.
    pub(crate) fn translated(message: String, key: &'a std::ffi::CStr) -> Self {
        let (pre, post) = key_hint_parts(&message);
        Self { pre: pre.into(), key: CapFace::Label(key), post: post.into(), fragment_gap: 0.0 }
    }

    /// A legacy-fragment hint whose physical key is drawn as an icon.
    pub(crate) fn glyph(pre: &'a std::ffi::CStr, key: crate::ui::icons::Icon, post: &'a std::ffi::CStr) -> Self {
        Self { pre: pre.into(), key: CapFace::Glyph(key), post: post.into(), fragment_gap: KEYCAP_GAP }
    }

    /// A complete localized sentence around a physical key glyph, preserving punctuation.
    pub(crate) fn translated_glyph(message: String, key: crate::ui::icons::Icon) -> Self {
        let (pre, post) = key_hint_parts(&message);
        Self { pre: pre.into(), key: CapFace::Glyph(key), post: post.into(), fragment_gap: 0.0 }
    }

    /// Total width of the assembled line.
    pub(crate) fn width(&self, measure: &dyn crate::ui::machine::Measure) -> f32 {
        self.layout(measure).width
    }

    /// One set of advances for measuring and painting, including the catalog's own spaces.
    fn layout(&self, measure: &dyn crate::ui::machine::Measure) -> KeyHintLayout {
        let sz = theme::size::CAPTION;
        let key_x = measure.width(&self.pre, sz, false)
            + if self.pre.is_empty() { 0.0 } else { self.fragment_gap };
        let post_x = key_x + key_cap_w(self.key, measure)
            + if self.post.is_empty() { 0.0 } else { self.fragment_gap };
        KeyHintLayout { key_x, post_x, width: post_x + measure.width(&self.post, sz, false) }
    }

    /// The band the line occupies — the cap is taller than the prose's cap band, so a caller
    /// reserving flow for this must reserve the CAP's height, not the text's.
    pub(crate) const fn height() -> f32 {
        KEYCAP_H
    }

    /// **The air a panel leaves BELOW this line, which is deliberately not that panel's own
    /// padding.** One rung ([`theme::space::MD`]), matching the `space::MD` step every alert in the
    /// family puts between its closing hairline and this line — so the hint sits centred in the band
    /// the rule opens, instead of riding high in it.
    ///
    /// All three read-only alerts drew `PAD` 48 here, which is what the design states
    /// (`Alert Views.dc.html`'s content div is `padding:48px` all round, and nothing follows the
    /// footer row). Against the PANEL FRAME that is exactly symmetric — the eyebrow's cap top is 48
    /// below the top edge and the key cap's ring is 48 above the bottom one. Against the HAIRLINE,
    /// which is the edge the eye actually measures this line from, it is 24 over and 48 under.
    ///
    /// And it is worse than 2:1 on the ink, which is the number that settles it: the reserved band
    /// is the CAP's 36px, while the words either side are `size::CAPTION` with a ~17px cap band
    /// centred in it. Only the 1.5px keycap ring ever reaches the band's edges, so the READ line
    /// runs 33.5px below the hairline and 56.5px above the panel's floor. Half the visible air is
    /// under three words nobody is meant to look at twice.
    pub(crate) const fn pad_below() -> f32 {
        theme::space::MD
    }

    /// Draw with the line's LEFT edge at `x`, its cap band vertically centred on `cy`. The prose
    /// sits on its own cap band (rule 3 — never a magic y), the cap on the same centre line.
    pub(crate) fn draw(
        &self,
        p: Painter,
        x: f32,
        cy: f32,
        measure: &dyn crate::ui::machine::Measure,
    ) {
        let sz = theme::size::CAPTION;
        let ty = crate::text::text_vcenter_y(sz, 0, cy);
        let layout = self.layout(measure);
        p.text(self.pre.as_ptr(), x, ty, sz, theme::TEXT_TERTIARY, 0, 0);
        key_cap(p, x + layout.key_x, cy, self.key, theme::TEXT_SECONDARY, measure);
        p.text(
            self.post.as_ptr(),
            x + layout.post_x,
            ty,
            sz,
            theme::TEXT_TERTIARY,
            0,
            0,
        );
    }
}

/// Split the marked key from a localized sentence, keeping text order and UTF-8 intact.
pub(crate) fn key_hint_parts(message: &str) -> (std::ffi::CString, std::ffi::CString) {
    let (pre, post) = message.split_once('\u{fffc}').unwrap_or((message, ""));
    let run = |s: &str| std::ffi::CString::new(s).unwrap_or_default();
    (run(pre), run(post))
}

// ---- Dotted run: fine-print facts separated by `·` ----------------------------------------------

/// Draw `parts` left to right from `x` on the cap-band y `y`, joined by a **`·` in
/// [`theme::TEXT_SEPARATOR`]** with `pad` either side of it. Returns the total drawn width.
///
/// **Empty parts are ABSENT, not blank**: a run with no content contributes neither a draw nor a
/// separator, so a person with no birthplace gets "Actor · 1987" and never "Actor · 1987 · ". That
/// is the whole reason this is a component and not a `join(" · ")` — the dot is a *different ink*
/// from the runs it divides ([`theme::TEXT_SEPARATOR`], .45 of the words' own, which is what every
/// mock in the design project sets a separator to). A dot sharing the ink of the words either side
/// JOINS them instead of punctuating them, and one `p.text` call cannot express the difference.
///
/// Promoted out of `detail.rs`, where it was `dotted_run` and private; the detail facts row and the
/// bio panel's identity line are the same idiom one screen apart, and the second copy is where the
/// separator ink would have drifted.
/// The hairline divider's height. Published because a panel's flow has to MEASURE the rule as
/// well as draw it, and the two files that made it a private constant each called it something
/// else (`RULE_H`, `HAIRLINE_H`) while holding the same 1.0.
pub(crate) const HAIRLINE_H: f32 = 1.0;

/// One full-width HAIRLINE divider — the alert family's rule, in one place.
///
/// **A `theme::HAIRLINE` rect, never a 1px `rrect` with a radius nobody can see.** That sentence
/// was already written down, in `screens::tracks_panel`'s private copy of this function, while a third
/// panel drew exactly the `rrect` it forbids — which is what three private drawers of one line
/// buy you. The height is 1.0 and is not a parameter: a divider that is two pixels somewhere is a
/// different object, and both files that made it a named constant gave it the same value.
pub(crate) fn hairline(p: Painter, x: f32, y: f32, w: f32) {
    p.rect(
        Rect::new(x, y, w, HAIRLINE_H),
        0.0,
        theme::HAIRLINE,
        theme::HAIRLINE,
        0.0,
    );
}

pub(crate) fn dotted_run(
    p: Painter,
    parts: &[&str],
    x: f32,
    y: f32,
    sz: c_int,
    col: [f32; 4],
    pad: f32,
) -> f32 {
    let mut bx = x;
    for part in parts.iter().filter(|s| !s.is_empty()) {
        if bx > x {
            bx += pad;
            // `c"·"`, not `CString::new` — the separator is a compile-time constant, and this runs
            // once per gap per frame on the detail facts row and the bio identity line.
            bx += p.text(c"\u{b7}".as_ptr(), bx, y, sz, theme::TEXT_SEPARATOR, 0, 0);
            bx += pad;
        }
        if let Ok(pc) = CString::new(*part) {
            bx += p.text(pc.as_ptr(), bx, y, sz, col, 0, 0);
        }
    }
    bx - x
}

// ---- Scroll rail: how far through a paged viewport you are --------------------------------------

/// The rail's bar width, and the corner that makes it a pill. A **6px** bar is the design's, and the
/// radius is simply half of it — a "pill radius" is not a number to choose, it is the constraint
/// that the ends are semicircles.
pub(crate) const RAIL_W: f32 = 6.0;
const RAIL_RAD: f32 = RAIL_W * 0.5;

/// Where the rail's fill sits inside its track, as `(top, height)` FRACTIONS of the track — the
/// pure half of [`scroll_rail`], so the arithmetic is host-testable without a GL context.
///
/// **It is quantised to PAGES, not to pixels, and that is the design.** The viewport it indexes
/// moves a page at a time (there is no continuous scroll to track), so a fill sized by
/// `viewport/content` would sit at fractions the content can never rest at and would stop short of
/// the bottom on the last page. One page of travel moves the fill by exactly its own height, which
/// is what makes the rail readable as "3 of 5" rather than as an approximate position.
///
/// `pages == 0` cannot happen from [`scroll_rail`] (a viewport that fits is not railed at all), and
/// is folded to the full track rather than dividing by zero. `page` is 1-based and clamped, so a
/// caller that has not yet re-clamped after a resize draws a rail that is merely stale, never one
/// hanging off the end of its track.
pub(crate) fn rail_geom(page: usize, pages: usize) -> (f32, f32) {
    if pages <= 1 {
        return (0.0, 1.0);
    }
    let h = 1.0 / pages as f32;
    let page = page.clamp(1, pages);
    ((page - 1) as f32 * h, h)
}

/// Draw the paged scroll rail in `track` (the caller's 6px-wide column beside its viewport): the
/// full-height dim track, then the fill at [`rail_geom`]'s offset. Both are pill-ended.
///
/// Drawn only when there is more than one page — a rail on content that fits is a control saying
/// there is somewhere else to go when there is not.
pub(crate) fn scroll_rail(p: Painter, track: Rect, page: usize, pages: usize) {
    if pages <= 1 {
        return;
    }
    p.rrect(track, RAIL_RAD, RAIL_RAD, theme::RAIL_TRACK);
    let (top, h) = rail_geom(page, pages);
    p.rrect(
        Rect::new(track.x, track.y + top * track.h, track.w, h * track.h),
        RAIL_RAD,
        RAIL_RAD,
        theme::RAIL_FILL,
    );
}

/// Geometry for a continuously scrolling document.  Unlike [`rail_geom`], the thumb represents
/// the visible/content ratio and its travel represents the exact scroll range.
pub(crate) fn continuous_rail_geom(
    scroll: f32,
    content_h: f32,
    viewport_h: f32,
) -> Option<(f32, f32)> {
    if content_h <= viewport_h || content_h <= 0.0 || viewport_h <= 0.0 {
        return None;
    }
    let thumb = (viewport_h / content_h).clamp(0.08, 1.0);
    let max_scroll = (content_h - viewport_h).max(1.0);
    let top = (scroll / max_scroll).clamp(0.0, 1.0) * (1.0 - thumb);
    Some((top, thumb))
}

pub(crate) fn continuous_scroll_rail(
    p: Painter,
    track: Rect,
    scroll: f32,
    content_h: f32,
    viewport_h: f32,
) {
    let Some((top, h)) = continuous_rail_geom(scroll, content_h, viewport_h) else {
        return;
    };
    p.rrect(track, RAIL_RAD, RAIL_RAD, theme::RAIL_TRACK);
    p.rrect(
        Rect::new(track.x, track.y + top * track.h, track.w, h * track.h),
        RAIL_RAD,
        RAIL_RAD,
        theme::RAIL_FILL,
    );
}

// ---- Pending placeholders --------------------------------------------------------------------

/// **One light pass across a placeholder** — the pending sweep, and a deliberate addition to this
/// product's motion set (`Person Screen.dc.html`: "it does not pulse, scale or move the block
/// itself"). Nothing here pulses; arrival is the dip, which is `Xfade`'s job, not this one's.
pub const SKELETON_PERIOD_MS: u32 = 1500;
/// The resting fill of a TEXT-line placeholder, and the peak the sweep lifts it to.
const SKEL_BAR_A: f32 = 0.08;
const SKEL_SHEEN_A: f32 = 0.06;
/// How wide the moving highlight is, as a fraction of the block it crosses.
const SKEL_BAND: f32 = 0.35;
/// The sweep is drawn as a few flat strips rather than one interpolated quad. At six per cent alpha
/// the steps are invisible on the panel, and it keeps the whole thing on `Painter::rect` — no
/// `grad4` corner convention to get wrong, and no scissor to pair.
const SKEL_STRIPS: usize = 6;

/// Phase 0..1 from a millisecond clock, for a caller accumulating its own — [`Spinner::phase`]'s
/// pattern. Stepping the clock itself needs no `ui::idle` report (see that module: the six phase
/// accumulators tick unconditionally); the report is [`skeleton_sheen`]'s, from the draw, exactly
/// as [`Spinner::draw`] does it and for the same reason recorded there.
pub(crate) fn skeleton_phase(ms: u32) -> f32 {
    (ms % SKELETON_PERIOD_MS) as f32 / SKELETON_PERIOD_MS as f32
}

/// The sweep, over whatever ground the caller has already laid down.
///
/// Reports to `ui::idle` from HERE, not from the clock that feeds it — `Spinner::draw`'s rule:
/// only a placeholder actually ON SCREEN should hold the loop awake, and reporting from draw can
/// only latch the gate on for the next frame, never off, so it self-sustains for exactly as long as
/// something keeps drawing one.
fn skeleton_sheen(p: Painter, r: Rect, rad: f32, phase: f32) {
    crate::ui::idle::invalidate();
    let band = (r.w * SKEL_BAND).max(1.0);
    // travel from fully off the left edge to fully off the right, so the block is clean at both
    // ends of the cycle rather than starting mid-flash
    let centre = r.x - band * 0.5 + phase * (r.w + band);
    let step = band / SKEL_STRIPS as f32;
    for k in 0..SKEL_STRIPS {
        let sx = centre - band * 0.5 + step * k as f32;
        let (x0, x1) = (sx.max(r.x), (sx + step).min(r.x + r.w));
        if x1 <= x0 {
            continue;
        }
        // a linear tent, peaking at the band's centre
        let t = 1.0 - ((sx + step * 0.5 - centre).abs() / (band * 0.5)).clamp(0.0, 1.0);
        let c = theme::white(SKEL_SHEEN_A * t);
        p.rect(Rect::new(x0, r.y, x1 - x0, r.h), rad, c, c, 0.0);
    }
}

/// **A line of text that has not arrived** — a chip-radius bar at the run's own measured height, so
/// the block it stands in keeps its height and nothing reflows when the words land.
pub(crate) fn skeleton_bar(p: Painter, r: Rect, phase: f32) {
    let rad = r.h * 0.5; // a chip radius on a text-line bar IS its half height
    let base = theme::white(SKEL_BAR_A);
    p.rect(r, rad, base, base, 0.0);
    skeleton_sheen(p, r, rad, phase);
}

/// **Artwork that has not arrived** — the structural top→bottom sheet [`Art`] already draws for a
/// missing poster, plus the sweep. Same geometry and same resting card edge as the real tile, which
/// is the whole point: the placeholder is the card, without the picture.
pub(crate) fn skeleton_sheet(p: Painter, r: Rect, rad: f32, phase: f32) {
    p.rect(r, rad, theme::SKELETON_TOP, theme::SKELETON_BOT, 0.0);
    skeleton_sheen(p, r, rad, phase);
    // the resting card edge, so the placeholder holds its own boundary exactly as the real tile does
    p.rring(r, rad, theme::CARD_SHEEN_W, theme::CARD_SHEEN);
}

// ---- Tracked caps: a kicker drawn letter by letter -----------------------------------------------

/// Draw a letter-tracked kicker. The text backend has no letter-spacing, so tracking is always a
/// per-character pen advance, and the label is pre-split into `&CStr` literals so a kicker that
/// draws every frame costs no allocation — deliberately awkward, and only worth it for a CONSTANT
/// word, which every tracked kicker in this app is. Returns the run's width, so nothing has to
/// measure ahead (a measure-only half existed and never had a caller).
pub(crate) fn tracked_run(
    p: Painter,
    chars: &[&std::ffi::CStr],
    x: f32,
    y: f32,
    sz: c_int,
    col: [f32; 4],
    bold: c_int,
    track: f32,
) -> f32 {
    let mut bx = x;
    for c in chars {
        bx += p.text(c.as_ptr(), bx, y, sz, col, 0, bold);
        bx += track;
    }
    (bx - track - x).max(0.0)
}

crate::dev::latched_flag!(
    /// **`/tmp/butaca-tileglass` — an episode still's label band as a frosted MATERIAL instead
    /// of a black gradient.** An EXPERIMENT, default off, and it exists to be measured rather than
    /// to be shipped by whoever finds it.
    ///
    /// The idea is the reference client's (owner, 2026-09-05, with a photograph of Apple TV's
    /// Continue Watching row): a blurred strip across the bottom of the card instead of a scrim, so
    /// the label can sit lower and the artwork it stands on is dimmed rather than hidden. The band
    /// carries the same two lines and the same glyph; only its GROUND changes.
    ///
    /// **The arithmetic says this is the worst shape this hardware has** — see
    /// `docs/glass-hardware-budget.md` §8: a glass surface is charged for its rect grown 88px a
    /// side and UNIONED across every glass surface in the frame, a wide thin strip pays for a
    /// region far larger than itself, and a row of them spread across the panel unions into one
    /// full-width band. §8's own measurement puts a single 1148x76 bar at 46 fps once its backdrop
    /// refreshes, and this band's backdrop is artwork that MOVES with the shelf, so it cannot be
    /// cached at all.
    ///
    /// **And the arithmetic has already been wrong here once, by a lot** (§11: predicted 45,
    /// measured 58), which is exactly why this is a trigger and not a rejection. Arm it, run the
    /// fps scenes with a control leg, and put the number in §12.
    pub(crate) fn tile_glass_armed = "tileglass";
);

// Tile bands enter the same live-backdrop walk as chrome. Their inline draw position is a
// distinct z boundary, so subsequent artwork or glass cannot enter their source.

/// **The GROUND a still's state label is read against** — the black gradient by default, and the
/// frosted band when [`tile_glass_armed`] is armed.
///
/// One function so the A/B is a ground swap and nothing else: the same band height, the same label
/// above it, the same bar below it, so an fps difference between two runs is this material and not
/// a second layout. The `bool` it returns is unused by design — a caller draws its label either
/// way — and the fallback when the driver has no render target is the gradient, which is what every
/// other glass surface in this app does.
pub(crate) fn still_ground(p: Painter, card: Rect, rad: f32, h: f32, a: f32) {
    if !tile_glass_armed() {
        art_scrim(p, card, rad, h, a);
        return;
    }
    let h = h.min(card.h);
    if h <= 0.0 {
        return;
    }
    let band = Rect::new(card.x, card.y + card.h - h, card.w, h);
    // `Standing` and `UltraThin` are the cheapest container the material has — one fetch, no
    // widened re-sample. If the measurement fails at this weight it fails at every weight.
    if Glass::DYNAMIC_BACKDROP.backdrop(
        p,
        band,
        0.0,
        rad,
        [1.0, 1.0, 1.0, 1.0],
        crate::gfx::GlassRim::Standing,
        crate::gfx::GlassFace::NONE,
        theme::Material::UltraThin,
    ) {
        // The frost the LABEL is read against. A blur alone is not legibility — a bright still
        // blurred is still bright — so the band keeps a fraction of the gradient's own ink,
        // flat rather than ramped because the band has a hard top edge of its own now.
        p.rect(band, rad, theme::scrim(a * 0.45), theme::scrim(a * 0.55), 0.0);
    } else {
        art_scrim(p, card, rad, h, a);
    }
}

/// The **bottom scrim** on a piece of artwork: `h` px of near-black fading upward to nothing, clipped
/// to the card's own rounded silhouette. This is what lets text sit directly ON a still with no chip
/// or capsule behind it (`Details Screen.dc.html`'s episode tiles) — a plain label over an arbitrary
/// video frame is a coin flip for legibility, and a capsule per label was the alternative the design
/// deliberately drops.
///
/// One band-sized quad clips the continuous gradient to the full card's rounded silhouette,
/// retaining the parent's scissor. Only a shader-link failure uses the older straight gradient
/// plus three scissored corner bands below.
pub(crate) fn art_scrim(p: Painter, card: Rect, rad: f32, h: f32, a: f32) {
    let h = h.min(card.h);
    if h <= 0.0 {
        return;
    }
    if p.art_scrim(card, rad, h, theme::scrim(a)) {
        return;
    }
    // Snap every internal boundary to a whole COMPOSITED pixel (fold the painter translate, snap,
    // unfold — the same contract text and icon masks use, see `gfx::snap`).
    //
    // This is load-bearing, not tidiness. The gradient quad below is a HARD fill edge — `gfx::draw_rect`
    // takes its no-AA fast path at radius 0, deliberately, so scrims stay exactly their bounds — while
    // `gfx::clip_set` TRUNCATES its scissor box to integer rows. At a fractional seam those two
    // disagree by up to a pixel, and the row between them is covered by neither the gradient nor the
    // first band: the artwork shows through it as a bright hairline across the whole tile. It only
    // appears once the strip's scroll spring settles somewhere fractional, which is nearly always.
    let snap = |y: f32| crate::gfx::snap(y + p.dy) - p.dy;
    let bottom = card.y + card.h;
    let top = snap(bottom - h);
    let seam = snap(bottom - rad).max(top);
    if seam > top {
        p.rect(
            Rect::new(card.x, top, card.w, seam - top),
            0.0,
            theme::scrim(0.0),
            theme::scrim(a * (seam - top) / h),
            0.0,
        );
    }
    let end = snap(bottom);
    if end <= seam {
        return;
    }
    // Internal boundaries ABUT EXACTLY — every edge above is snapped, so `clip_set`'s integer
    // truncation tiles the boxes with neither gap nor overlap. Both failure modes are visible as a
    // hairline across the whole tile and they look nothing alike: a gap leaves one row of unscrimmed
    // artwork (BRIGHT), while an overlap makes two translucent scrims composite on one row —
    // 1-(1-.7)(1-.7) ≈ .91 against ~.7 either side — which is a BLACK one. Do not add slop here.
    let bh = (end - seam) / SCRIM_CORNER_BANDS as f32;
    for i in 0..SCRIM_CORNER_BANDS {
        let y0 = if i == 0 {
            seam
        } else {
            snap(seam + i as f32 * bh)
        };
        let y1 = if i + 1 == SCRIM_CORNER_BANDS {
            end
        } else {
            snap(seam + (i + 1) as f32 * bh)
        };
        if y1 <= y0 {
            continue;
        }
        let t = ((y0 + y1) * 0.5 - top) / h;
        // …with ONE exception: the last band runs a pixel past the card's own edge. The rounded rect
        // it fills ends there regardless, so it costs nothing, and it guarantees the final row is
        // covered even though the card's true bottom is fractional.
        let tail = if i + 1 == SCRIM_CORNER_BANDS {
            1.0
        } else {
            0.0
        };
        p.clip(Rect::new(card.x, y0, card.w, y1 - y0 + tail));
        p.rrect(card, rad, rad, theme::scrim(a * t));
    }
    p.clip_clear();
}

// ---- The hero corner scrim: the wedge that makes hero copy legible over ARTWORK ---------------
//
// A **sibling** of `art_scrim`, deliberately not a direction flag on it: the rounded card's
// bottom band and the full-bleed hero have different geometry and axes. What they share is
// the rule: a label sits directly on
// artwork only where something has bought it the contrast to.

/// How far the hero wedge reaches before it is gone entirely: it peaks at x=0 and is exactly 0
/// here. Four fifths of the panel, because it has to still be carrying weight under the RIGHT END
/// of the longest lines, not just at the margin — detail's synopsis column runs to x=990
/// (`MARGIN_X` + its `HERO_TEXT_W`) and its facts line to ~1270. A tighter falloff strands exactly
/// the ends of the lines a long title or blurb produces. The last fifth of the frame is left
/// completely alone: that is the side of the picture the composition is usually about.
const HERO_SCRIM_W: f32 = 0.98 * crate::ui::consts::SCR_W; // 1882 — the copy column now starts right of a 540px poster, so the wedge has to reach the right edge

/// Where the wedge starts feathering in. It now begins at the top edge of the frame (0): the
/// owner's #497 pass wants the scrim to cover the hero art all the way up, so the raw backdrop no
/// longer shows through behind the top chrome. The wedge feathers from nothing at y=0 to full at
/// [`HERO_SCRIM_KNEE`], which is what lets it stay a pure function of x for every row at or below
/// the knee — the legibility contract is graded on exactly that shape.
const HERO_SCRIM_TOP: f32 = 0.0;
/// Where the wedge reaches full strength — and the seam between its two quads, named once so the
/// pair is watertight by construction. It sits above every hero TEXT anchor, which is what lets
/// [`hero_scrim_a`] be a function of x alone.
///
/// **It moved up from 0.39 (421.2) to 0.31 (334.8) with the home billboard's 2026-11-10 pass**, and
/// the two numbers are one decision: the owner asked for the title and the synopsis at the TOP, so
/// the text block's head is now 278 and its title's cap top 346 - above the old knee, where the
/// wedge is still feathering in and the ink would have been graded by a field the paint does not
/// deliver. The knee is the line that keeps the closed form honest, so it moved with the text.
///
/// What DOES cross this line is a clearLogo, which is art: the band is a layout floor and a squarer
/// mark spills upward out of it as paint, to y=130 on home (the top chrome's own bottom edge, which
/// is exactly what [`crate::ui::landing_hero::TEXT_TOP`] is derived from). Up there the wedge is
/// still feathering in rather than absent, which is the reason nit 2's taller logos were sequenced
/// AFTER this component; the clearance that binds them is the top chrome's
/// ([`TOP_BAR_BOTTOM`]), asserted in `home.rs`, not this knee.
pub(crate) const HERO_SCRIM_KNEE: f32 = crate::ui::widgets::TOP_BAR_BOTTOM + theme::space::SM; // 146 — the detail copy's first line sits on the top bar's foot

/// The mirrored RIGHT wedge — for a hero with a right-aligned column, which today means detail's
/// "Starring" block at x 1270..1830, the one piece of hero copy the left wedge by definition cannot
/// reach. Weaker and shorter than the left one because the bottom-up ramp is already ~0.65 across
/// that band: this closes the gap, it does not carry the load. It is also the component's banding
/// risk (`GL_DITHER` is deliberately off) — ~1 8-bit code per 4–5px near its origin. If it bands,
/// make these SMALLER (steeper = fewer codes per pixel); never re-enable dithering.
const HERO_SCRIM_R_W: f32 = 700.0;
const HERO_SCRIM_R_TOP: f32 = 0.65 * crate::ui::consts::SCR_H; // 702
const HERO_SCRIM_R_A: f32 = 0.50;

/// Where the TEXT BAND starts horizontally, and where it is at full strength: the wedge has already
/// given up by the first stop (`hero_scrim_a` keeps ~0.02 of its peak there), so the band can begin
/// at zero without drawing a seam, and it reaches full weight exactly where a widened detail column
/// ends its longest line. Past that it stays at full: the band is about the copy, and the copy does
/// not get lighter at its last character.
const HERO_SCRIM_BAND_X: f32 = 600.0;
const HERO_SCRIM_BAND_FULL_X: f32 = 760.0;
/// How far the blurb band's ends feather: long enough that neither end reads as a line over the
/// artwork, short enough that a two-line blurb still has a flat core to be read on.
const HERO_SCRIM_BAND_FEATHER: f32 = 64.0;
/// The vertical band the band-scrim darkens: the detail hero's whole copy column, from the top of
/// its text block (`TITLE_BOTTOM - 200`) to below the facts row, with a flat middle and a feather at
/// each end. It is not the title alone: the synopsis and the facts row are the same column of text
/// and are graded by the same contract, so a band that stopped at the title would just move the
/// failure down the page.
const HERO_SCRIM_BAND_TOP: f32 = 120.0;
const HERO_SCRIM_BAND_FLAT_TOP: f32 = 146.0;
const HERO_SCRIM_BAND_FLAT_BOT: f32 = 1080.0;
const HERO_SCRIM_BAND_BOT: f32 = 1140.0;
/// The band's alpha. Measured against the 3:1 floor: a widened column needs ~0.21 of extra alpha at
/// (1520, 514) over 0.85 artwork, so 0.34 leaves margin without turning the band into a bar.
const HERO_SCRIM_BAND_A: f32 = 0.46;

/// Where the frame-wide ATMOSPHERIC ramp starts — the treatment's other half, which both heroes
/// paint under this wedge (`screens::home`'s `Backdrop::draw` / `detail::draw_backdrop`): nothing above this
/// line, running to the foot of the panel. It sits here with the wedge's own stops because it is
/// one treatment's first stop, and it was declared verbatim, under the same name, in two screens.
///
/// The two screens' CURVES below it are deliberately **not** unified — home's is a two-stop ramp
/// with a midpoint knee, detail's a single linear stop, and they land within ~0.05 alpha of each
/// other everywhere. Retuning the atmospheric floor is a different decision from sharing its
/// origin, and only the panel can judge it; the curves stay as `ui::landing_hero::base_scrim_a` /
/// `detail::base_scrim_a`, which is also what the legibility table below grades.
///
/// **It starts at 0.30 (324) since 2026-11-10**, up from 0.34 (367.2): the home billboard's text
/// block moved to the top of the panel, so the blurb's first line now sits at 472 instead of 584 and
/// the bottom-up curve had less of itself left to give it. Graded over blown-white artwork that row
/// came back 2.47:1 against a 2.5 floor; the earlier start is worth 0.04 of alpha there and leaves
/// the foot where it was.
pub(crate) const HERO_BASE_SCRIM_Y0: f32 = crate::ui::widgets::TOP_BAR_BOTTOM + theme::space::SM; // 146 — the detail copy starts on the top bar's foot now

/// The hero wedge's alpha at `x`, at or below [`HERO_SCRIM_KNEE`] — which is where every hero text
/// anchor sits, by construction (see that const). Pure, because the legibility contract is graded
/// on it: this is the arithmetic the anchor table in this module's tests reads, so the promise and
/// the paint cannot come from two different curves.
///
/// `strength` is the screen's own hero fade (home's `env.hero_a`, detail's
/// `hero_alpha(scroll, HERO_FADE)`), multiplied by [`crate::ui::landing_hero::PREVIEW_FIELD`]
/// while a preview picture is bound. Everything scales by it, so the wedge leaves with the hero
/// rather than lingering over the shelves. The clamp is that video-bound ceiling, not 1, so the
/// raised row stays on this curve.
pub(crate) fn hero_scrim_a(x: f32, strength: f32) -> f32 {
    let u = (x.max(0.0) / HERO_SCRIM_W).min(1.0);
    theme::SCRIM_TEXT_A
        * (1.0 - u)
        * strength.clamp(0.0, crate::ui::landing_hero::PREVIEW_FIELD)
}

/// The mirrored right wedge's alpha at `(x, y)` — [`hero_scrim_a`]'s sibling, and the only part of
/// the field that is two-dimensional, since it feathers in from its left edge AND from its top and
/// peaks only in the bottom-right corner. Pure for the same reason.
pub(crate) fn hero_scrim_right_a(x: f32, y: f32, strength: f32) -> f32 {
    let u = ((x - (crate::ui::consts::SCR_W - HERO_SCRIM_R_W)).max(0.0) / HERO_SCRIM_R_W).min(1.0);
    let v =
        ((y - HERO_SCRIM_R_TOP).max(0.0) / (crate::ui::consts::SCR_H - HERO_SCRIM_R_TOP)).min(1.0);
    HERO_SCRIM_R_A * strength.clamp(0.0, crate::ui::landing_hero::PREVIEW_FIELD) * u * v
}

/// The wedge's quads as `(rect, [tl, tr, br, bl])`, built pure so the seam between quad 0 and
/// quad 1 — the one structural bug this component can have — is host-gradeable. `n` is how many
/// entries are live: 2, or 3 when `right`.
///
/// The whole field is **one ink at four alphas** ([`theme::scrim`]), which is [`Painter::grad4`]'s
/// stated precondition: straight (non-premultiplied) rgba only interpolates exactly across a quad
/// when the corners share an rgb.
///
/// | # | rect | field it produces |
/// |---|---|---|
/// | 0 | `(0, TOP, W, KNEE−TOP)` | feather-in: 0 along the whole top edge, the full wedge along the bottom |
/// | 1 | `(0, KNEE, W, SCR_H−KNEE)` | constant in y → a pure horizontal ramp to the frame's foot |
/// | 2 | `(SCR_W−R_W, R_TOP, R_W, SCR_H−R_TOP)` | feathers in from the top AND the left, peaking bottom-right |
/// | 3 | `(BAND_X, BAND_TOP, W−BAND_X, FLAT_TOP−BAND_TOP)` | the text band's entry: zero on its top edge, full on the flat line |
/// | 4 | `(BAND_X, FLAT_TOP, W−BAND_X, FLAT_BOT−FLAT_TOP)` | the text band's body: constant in y, a pure horizontal ramp |
/// | 5 | `(BAND_X, FLAT_BOT, W−BAND_X, BAND_BOT−FLAT_BOT)` | the text band's exit: full on the flat line, zero on its bottom edge |
///
/// **Quad 0 and quad 1 abut exactly**, and must keep doing so: quad 0's bottom pair (`bl→br` =
/// edge→none) is identical to quad 1's top pair (`tl→tr` = edge→none) at every x, and the two share
/// one float y. The reflex here is to reach for [`crate::gfx::snap`] — don't. [`art_scrim`]'s fallback snaps
/// because an integer-truncated *scissor* meets a float *fill*; these are fill-to-fill quads
/// sharing an edge, where the rasterizer's own fill rule already guarantees neither a gap (one row
/// of unscrimmed BRIGHT artwork) nor a double-cover (one row of doubled scrim). Snapping would be
/// cargo cult, and it would move the seam off the shared float.
///
/// **The corners are the closed forms EVALUATED AT THE CORNERS**, not a second hand-written copy of
/// them: a quad's corner alpha is exactly what [`hero_scrim_a`] / [`hero_scrim_right_a`] say at that
/// `(x, y)`, so at the corners the field the legibility contract is graded on and the field that is
/// painted cannot drift — the tests below no longer assert that agreement, only the part
/// construction cannot pin (that the closed forms are affine / bilinear in BETWEEN the corners,
/// which is the shape `grad4` can actually interpolate). It also gives the two closed forms the
/// production caller they otherwise lacked. Both clamp `strength` themselves, so it is passed raw.
/// The TEXT BAND scrim: a second, narrow field over the detail hero's title block, for the copy a
/// widened text column puts past the left wedge's reach (issue #315/#323). The left wedge is a
/// function of x alone and stops at [`HERO_SCRIM_W`] by design, because the last fifth of the frame
/// is the side of the picture the composition is about. Widening the column therefore cannot be
/// paid for by stretching that wedge: it is paid for here, in a band that exists only where there
/// is text to read.
///
/// The profile is a tent in y (zero at both edges of the band, peak at its middle) and a ramp in x
/// (zero at [`HERO_SCRIM_BAND_X`], full at [`HERO_SCRIM_BAND_FULL_X`], full to the frame's edge).
/// Two linear factors, which is exactly what [`Painter::grad4`] can reproduce: the band is painted
/// as two bilinear quads, entry and exit, because a single quad cannot feather BOTH of its
/// horizontal edges — its corners interpolate straight from one edge to the other, which would put
/// a hard line under the title, the one place it would show.
pub(crate) fn hero_scrim_band_a(x: f32, y: f32, strength: f32) -> f32 {
    let across = ((x - HERO_SCRIM_BAND_X) / (HERO_SCRIM_BAND_FULL_X - HERO_SCRIM_BAND_X))
        .clamp(0.0, 1.0);
    let down = if y < HERO_SCRIM_BAND_FLAT_TOP {
        (y - HERO_SCRIM_BAND_TOP) / (HERO_SCRIM_BAND_FLAT_TOP - HERO_SCRIM_BAND_TOP)
    } else if y > HERO_SCRIM_BAND_FLAT_BOT {
        (HERO_SCRIM_BAND_BOT - y) / (HERO_SCRIM_BAND_BOT - HERO_SCRIM_BAND_FLAT_BOT)
    } else {
        1.0
    };
    HERO_SCRIM_BAND_A * strength.clamp(0.0, crate::ui::landing_hero::PREVIEW_FIELD) * across
        * down.clamp(0.0, 1.0)
}

/// **The blurb's text band, over the y range its copy occupies** — [`hero_scrim_band_a`]'s field,
/// with the band's own geometry supplied by the caller instead of the detail hero's fixed title
/// block.
///
/// Home needs it the moment its summary runs the full measure
/// ([`crate::ui::landing_hero::SYN_W`]): the left wedge is a function of x and is spent long before
/// the copy's right end, so the last third of a two-line blurb would sit on undimmed artwork.
///
/// The profile is a flat field over the TEXT, feathered INTO THE AIR AROUND IT: `f` above the first
/// line and `f` below the last, never over a line. That is the difference from the detail hero's
/// band, whose fixed block also holds a title and a facts row; here the copy is the only judged
/// thing inside it, so it must sit at full alpha rather than inside a ramp.
///
/// Pure for the same reason the wedge is: the legibility contract is graded on this arithmetic, so
/// the promise and the paint cannot come from two different curves.
pub(crate) fn hero_text_band_a(x: f32, y: f32, top: f32, bot: f32, strength: f32) -> f32 {
    if bot - top < 1.0 {
        return 0.0;
    }
    let f = HERO_SCRIM_BAND_FEATHER.min((bot - top) * 0.5);
    let across = ((x - HERO_SCRIM_BAND_X) / (HERO_SCRIM_BAND_FULL_X - HERO_SCRIM_BAND_X))
        .clamp(0.0, 1.0);
    let down = if y < top {
        (y - (top - f)) / f
    } else if y > bot {
        ((bot + f) - y) / f
    } else {
        1.0
    };
    HERO_SCRIM_BAND_A
        * strength.clamp(0.0, crate::ui::landing_hero::PREVIEW_FIELD)
        * across
        * down.clamp(0.0, 1.0)
}

/// Paint [`hero_text_band_a`]: three quads, because a single bilinear quad cannot feather BOTH of
/// its horizontal edges — its corners interpolate straight from one edge to the other, which would
/// draw a hard line exactly above the first line and below the last.
///
/// `top`/`bot` are the COPY's own edges, not the band's: the feather lives outside them.
pub(crate) fn hero_text_band(p: Painter, top: f32, bot: f32, strength: f32) {
    if strength <= 0.0 || bot - top < 1.0 {
        return;
    }
    let sw = crate::ui::consts::SCR_W;
    let x0 = HERO_SCRIM_BAND_X;
    let w = sw - x0;
    let f = HERO_SCRIM_BAND_FEATHER.min((bot - top) * 0.5);
    let corner = |x: f32, y: f32| theme::scrim(hero_text_band_a(x, y, top, bot, strength));
    let (el, er) = (corner(x0, top), corner(sw, top));
    let (fl, fr) = (corner(x0, bot), corner(sw, bot));
    let (gl, gr) = (corner(x0, top - f), corner(sw, top - f));
    let (hl, hr) = (corner(x0, bot + f), corner(sw, bot + f));
    // entry: nothing on its top edge, full on the copy's first line
    p.grad4(Rect::new(x0, top - f, w, f), [gl, gr, er, el]);
    // body: constant in y, over the copy itself
    p.grad4(Rect::new(x0, top, w, bot - top), [el, er, fr, fl]);
    // exit: full on the last line, nothing on its bottom edge
    p.grad4(Rect::new(x0, bot, w, f), [fl, fr, hr, hl]);
}

pub(crate) fn hero_scrim_quads(strength: f32, right: bool) -> ([(Rect, [[f32; 4]; 4]); 6], usize) {
    let (sw, sh) = (crate::ui::consts::SCR_W, crate::ui::consts::SCR_H);
    // the wedge peaks at its left margin and is gone by `HERO_SCRIM_W`; the right one peaks in the
    // bottom-right corner of the panel, which is the corner it is anchored to
    let none = theme::scrim(hero_scrim_a(HERO_SCRIM_W, strength));
    let edge = theme::scrim(hero_scrim_a(0.0, strength));
    let redge = theme::scrim(hero_scrim_right_a(sw, sh, strength));
    let mut q = [(Rect::new(0.0, 0.0, 0.0, 0.0), [none; 4]); 6];
    q[0] = (
        Rect::new(
            0.0,
            HERO_SCRIM_TOP,
            HERO_SCRIM_W,
            HERO_SCRIM_KNEE - HERO_SCRIM_TOP,
        ),
        [none, none, none, edge],
    );
    q[1] = (
        Rect::new(0.0, HERO_SCRIM_KNEE, HERO_SCRIM_W, sh - HERO_SCRIM_KNEE),
        [edge, none, none, edge],
    );
    if right {
        q[2] = (
            Rect::new(
                sw - HERO_SCRIM_R_W,
                HERO_SCRIM_R_TOP,
                HERO_SCRIM_R_W,
                sh - HERO_SCRIM_R_TOP,
            ),
            [none, none, redge, none],
        );
        // The text band: entry, flat body, exit. Three quads, not one, because a single bilinear
        // quad cannot feather BOTH of its horizontal edges — its corners interpolate straight from
        // one edge to the other, which would put a hard line at the top or the bottom of the band,
        // exactly where the title and the facts row sit.
        let bw = sw - HERO_SCRIM_BAND_X;
        let corner = |x: f32, y: f32| theme::scrim(hero_scrim_band_a(x, y, strength));
        let (bl, br) = (corner(HERO_SCRIM_BAND_X, HERO_SCRIM_BAND_TOP), corner(sw, HERO_SCRIM_BAND_TOP));
        let (fl, fr) = (corner(HERO_SCRIM_BAND_X, HERO_SCRIM_BAND_FLAT_TOP), corner(sw, HERO_SCRIM_BAND_FLAT_TOP));
        let (gl, gr) = (corner(HERO_SCRIM_BAND_X, HERO_SCRIM_BAND_FLAT_BOT), corner(sw, HERO_SCRIM_BAND_FLAT_BOT));
        let (el, er) = (corner(HERO_SCRIM_BAND_X, HERO_SCRIM_BAND_BOT), corner(sw, HERO_SCRIM_BAND_BOT));
        q[3] = (
            Rect::new(HERO_SCRIM_BAND_X, HERO_SCRIM_BAND_TOP, bw, HERO_SCRIM_BAND_FLAT_TOP - HERO_SCRIM_BAND_TOP),
            [bl, br, fr, fl],
        );
        q[4] = (
            Rect::new(HERO_SCRIM_BAND_X, HERO_SCRIM_BAND_FLAT_TOP, bw, HERO_SCRIM_BAND_FLAT_BOT - HERO_SCRIM_BAND_FLAT_TOP),
            [fl, fr, gr, gl],
        );
        q[5] = (
            Rect::new(HERO_SCRIM_BAND_X, HERO_SCRIM_BAND_FLAT_BOT, bw, HERO_SCRIM_BAND_BOT - HERO_SCRIM_BAND_FLAT_BOT),
            [gl, gr, er, el],
        );
    }
    (q, if right { 6 } else { 2 })
}

/// Draw the hero corner scrim: the darkening for copy that sits directly on a full-bleed backdrop,
/// along the one axis a bottom-up ramp has nothing to say about.
///
/// Both heroes already paint a frame-wide atmospheric ramp, and both bottom-anchor their text
/// column well ABOVE the band where that ramp reaches strength — the HERO-72 title's cap top gets
/// ~0.11 of it. The ramp cannot simply be raised, because at any given y it is uniform across all
/// 1920px: enough alpha to rescue the title would put 60% black over the whole picture at the
/// title's y. So the corner the text is IN gets its own field instead, and the ramp goes on doing
/// the job it is good at (mood, and the depth under the shelf line).
///
/// `strength` is the screen's own hero fade — see [`hero_scrim_a`]. `right` adds the mirrored wedge
/// for a hero with a RIGHT-aligned column (detail's "Starring"); home has none and passes `false`.
///
/// Call it INSIDE the backdrop, before any hero content is drawn: it exists to darken artwork, and
/// a wedge over the text would be a dimmer, not a scrim.
pub(crate) fn hero_scrim(p: Painter, strength: f32, right: bool) {
    if strength <= 0.0 {
        return;
    }
    let (q, n) = hero_scrim_quads(strength, right);
    for (r, k) in q.iter().take(n) {
        p.grad4(*r, *k);
    }
}

/// Is the one-pass hero ground armed? `/tmp/butaca-heroground`, read once at boot.
///
/// EXPERIMENT, not a default. The shipped path is the four blended quads, and it stays reachable
/// on one binary so the two are an A/B rather than a replacement.
static HERO_GROUND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Arm the one-pass hero ground (`app.rs`, from the dev trigger).
pub(crate) fn set_hero_ground(on: bool) {
    HERO_GROUND.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// May a hero draw its ground in one pass? Both halves must hold: the trigger, and a program that
/// actually linked (`gfx::hero_ground_ok`) — a driver that refused it keeps the shipped picture.
pub(crate) fn hero_ground_armed() -> bool {
    HERO_GROUND.load(std::sync::atomic::Ordering::Relaxed) && crate::gfx::hero_ground_ok()
}

/// The one-pass ground's WEDGE field, exactly as `fs_hero.frag` evaluates it from the same four
/// numbers. Pure, and written twice on purpose: a GLSL expression cannot be graded by `make check`,
/// so this is the copy the tests pin against [`hero_scrim_quads`] — the shipped picture — at every
/// corner of both its quads. If the shader and this ever disagree, the test is the one that is
/// right and the shader is the bug.
pub(crate) fn hero_ground_wedge_a(wedge: [f32; 4], x: f32, y: f32) -> f32 {
    let u = (x / wedge[1]).clamp(0.0, 1.0);
    let v = ((y - wedge[2]) / (wedge[3] - wedge[2])).clamp(0.0, 1.0);
    wedge[0] * (1.0 - u) * v
}

/// The one-pass ground's atmospheric RAMP field, as `fs_hero.frag` evaluates it — two linear
/// segments meeting at `ramp[1]`, from `(ramp[0], 0)` through `(ramp[1], ramp[2])` to
/// `(SCR_H, ramp[3])`. Same contract as [`hero_ground_wedge_a`]: the tests pin it against the
/// screen's own curve.
pub(crate) fn hero_ground_ramp_a(ramp: [f32; 4], y: f32) -> f32 {
    let t0 = ((y - ramp[0]) / (ramp[1] - ramp[0])).clamp(0.0, 1.0);
    let t1 = ((y - ramp[1]) / (crate::ui::consts::SCR_H - ramp[1])).clamp(0.0, 1.0);
    ramp[2] * t0 + (ramp[3] - ramp[2]) * t1
}

/// The wedge's four shader parameters for a hero at `strength` — the ONE place they are derived,
/// so the draw and the test cannot read two different geometries.
pub(crate) fn hero_ground_wedge(strength: f32) -> [f32; 4] {
    [
        hero_scrim_a(0.0, strength),
        HERO_SCRIM_W,
        HERO_SCRIM_TOP,
        HERO_SCRIM_KNEE,
    ]
}

/// THE HERO GROUND IN ONE PASS — the backdrop art carrying both scrim fields, instead of the art
/// plus [`hero_scrim`]'s two quads plus the screen's own two atmospheric-ramp bands.
///
/// **This is the same picture by construction, not a cheaper approximation of it.** Both fields are
/// closed forms of the authored pixel position, both are [`theme::SCRIM_INK`], and two straight-alpha
/// layers of one ink compose exactly as `a1 + a2 - a1*a2`; `fs_hero.frag` carries the algebra and
/// the one thing that does differ (the shipped path quantises the framebuffer three times where
/// this quantises once).
///
/// **Why it is worth a program of its own.** Measured on the dev television with
/// `/tmp/butaca-overdraw`: Home's hero submits 5.39M authored pixels against a 2.07M-pixel panel
/// — 2.60x — and the ramp (1,368,576 px) plus the wedge (1,410,048 px) are 52% of it, for fields
/// that are three ALU operations each. Their cost is not their shading, it is that they are 2.78M
/// more fragments through the blender landing on pixels the art has already written.
///
/// `art` is the resolved texture and the rect [`crate::screens::home`] would have drawn it at; `art_a`
/// its tint alpha; `ramp` is the screen's atmospheric curve as `(y0, knee, a_knee, a_foot)` —
/// **the screen's, not this module's**, because home's is a two-stop curve with a midpoint knee and
/// detail's a single linear stop, and unifying them is a design decision nobody has taken.
/// `strength` is the hero fade the wedge scales with, exactly as [`hero_scrim`] takes it.
///
/// The CALLER owns the preconditions, because they are all facts about the screen's own state: the
/// art must be there and be the only layer (a hero FLIP slides two of them, and one quad cannot
/// carry a scrim over both), and the wedge must actually be wanted. Anything else falls back.
pub(crate) fn hero_ground(
    p: Painter,
    tex: u32,
    r: Rect,
    art_a: f32,
    ramp: [f32; 4],
    strength: f32,
) {
    // The wedge's own geometry, in the same authored units [`hero_scrim_quads`] builds its corners
    // from — and its peak through the very function the legibility table is graded on, so the one
    // pass and the four quads cannot be two different curves.
    p.hero_ground(tex, r, art_a, ramp, hero_ground_wedge(strength));
}

/// **The Jellymiau wordmark, uploaded once.**
///
/// The Litefin bar leads with the brand: the supplied `butaca-name.png` (1760x400, the wordmark
/// with its violet-to-blue gradient) at [`WORDMARK_H`], on the header's 72px margin. The asset is
/// decoded here rather than through `ui::tex`, which is keyed by server and reserved for the
/// server's own artwork.
///
/// One decode of 17 KB on the first frame that draws the bar, and never again: the login screen
/// does the same in its `prepare`, and a bar drawn later must not stat a file per paint. A missing
/// asset answers `None` and the bar simply leads with the pill group, which is the same failure the
/// login degrades to.
pub(crate) fn wordmark_tex() -> Option<(u32, f32, f32)> {
    use std::sync::OnceLock;
    static TEX: OnceLock<Option<(u32, f32, f32)>> = OnceLock::new();
    *TEX.get_or_init(|| {
        let png = std::fs::read(crate::paths::in_app_dir("butaca-name.png")).ok()?;
        let (mut w, mut h): (std::os::raw::c_int, std::os::raw::c_int) = (0, 0);
        let px = crate::img::img_decode_rgba(png.as_ptr(), png.len() as _, None, &mut w, &mut h);
        if px.is_null() {
            return None;
        }
        let tex = crate::img::img_upload_rgba(px, w, h);
        crate::img::img_free(px);
        (tex != 0).then(|| (tex, w.max(0) as f32, h.max(0) as f32))
    })
}

/// The wordmark's drawn height: the reference's 44px brand mark, with the name inside it.
pub(crate) const WORDMARK_H: f32 = 40.0;
/// The supplied `butaca-name.png` aspect ratio (1760x400), so the bar can reserve the brand's
/// real width instead of an oversized box.
const WORDMARK_ASPECT: f32 = 1760.0 / 400.0;
/// The logo's drawn width at [`WORDMARK_H`].
pub(crate) const WORDMARK_W: f32 = WORDMARK_H * WORDMARK_ASPECT;

/// Paint the wordmark on the bar's left margin, centred on its line.
pub(crate) fn draw_wordmark(p: Painter) {
    let Some((tex, w, h)) = wordmark_tex() else { return };
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let width = WORDMARK_H * w / h;
    let r = Rect::new(
        CHROME_MARGIN_X,
        (TOP_BAR_H - WORDMARK_H) * 0.5,
        width,
        WORDMARK_H,
    );
    p.tex(tex, r, 0.0, theme::TEXT_PRIMARY);
}

/// The profile chip's diameter: ONE control height with the tab pills and the circle-button
/// family, so the focused chip's capsule — the avatar plus [`TAB_TRACK_PAD`] all round — is
/// exactly the tab-bar track's band, and the two sit concentric on the top chrome line.
pub(crate) const CHIP_D: f32 = 56.0;
/// Avatar → name air inside the expanded chip, and the capsule's tail past the name. The tail is
/// bigger so the name isn't crowded against the round end (the tab track reads the same: its own
/// 8px inset plus the end pill's 18px label padding).
const CHIP_NAME_GAP: f32 = 14.0;
const CHIP_NAME_TAIL: f32 = 24.0;
/// Name budget — a long profile name elides rather than growing the capsule into the CENTERED tab
/// track sitting a few hundred px to its right.
const CHIP_NAME_MAX: f32 = 320.0;
/// **The chip's frame — one rect, owned here, for all three screens that wear the bar.**
///
/// A CONSTANT rather than a rect recorded at draw the way [`tab_pill_at`]'s are, and the asymmetry
/// is the geometry rather than an oversight: the pills SCROLL inside their track, so where one was
/// drawn is a fact only that draw knows, while the chip sits at the margin on the top-bar line and
/// never moves. `Rect::new(MARGIN_X, TOP_BAR_Y, CHIP_D, CHIP_D)` used to be written out in
/// `home.rs`, `library.rs` and `search/mod.rs` — and only the first of the three also recorded it
/// for a hit test, which is exactly how a control drawn on three screens came to be clickable on
/// one.
/// **It is the CAPSULE that lands on the margin, not the avatar** — the chip is a control in the
/// top BAND, and the band's own material (the tab track) is inset the same [`TAB_TRACK_PAD`] from
/// its pills. Written as `MARGIN_X` flat until 2026-08-23, which put the focused capsule's left edge
/// at 88, i.e. 8px into the overscan exclusion zone, on the three screens that wear this bar.
/// The back disc's diameter on a page that draws its own (`screens::detail`): the reference's
/// 64px circle at the top-left corner of a barless header.
pub(crate) const BACK_DISC_D: f32 = 64.0;

/// See [`BACK_DISC_D`].
pub(crate) const fn back_disc_h() -> f32 { BACK_DISC_D }

pub(crate) const CHIP_FRAME: Rect = Rect::new(
    crate::ui::consts::SCR_W - CHROME_MARGIN_X - CLOCK_W - CLOCK_GAP - CHIP_D,
    TOP_BAR_LINE_Y,
    CHIP_D,
    CHIP_D,
);

/// The bar's right-hand action discs — Settings and, to its left, Search (owner, 2026-12-16:
/// "buscador junto con ajustes"). Same 56px circle and 16px gap as the mockup's right group
/// (`#topbar` discs 56, gap 16), on the bar's own line, left of the profile chip.
pub(crate) const TOP_DISC_D: f32 = CHIP_D;
pub(crate) const TOP_DISC_GAP: f32 = CLOCK_GAP;
pub(crate) const SEARCH_DISC_FRAME: Rect = Rect::new(
    CHIP_FRAME.x - TOP_DISC_GAP - TOP_DISC_D,
    TOP_BAR_LINE_Y,
    TOP_DISC_D,
    TOP_DISC_D,
);

/// **The focused capsule's rect — the ONE expression, drawn and priced from the same place.**
///
/// [`profile_chip_with`] draws this and [`CHIP_CAP_MAX_R`] prices it, and until 2026-08-21 they were two
/// arithmetics that happened to agree: the draw built the rect inline and the constant restated the
/// same seven terms by hand, in a different file position, so a pad added to one would have left the
/// other quietly describing a capsule nobody draws. That constant is what [`GLASS_TRACK_MAX`] is
/// solved against, i.e. what keeps the band's two translucent faces from touching — the design-system
/// rule for a graded field applies with more force here than it does to a scrim: the drawn shape and
/// the shape a test grades must be one expression, not two that agree.
///
/// `e` is the unfurl, 0..1; `name_w` the elided name's measured width ([`CHIP_NAME_MAX`] is its
/// budget, so `chip_cap(1.0, CHIP_NAME_MAX)` is the widest capsule the control can ever draw).
/// Only the WIDTH moves — the capsule grows rightward off a fixed left edge.
const fn chip_cap(e: f32, name_w: f32) -> Rect {
    let closed = CHIP_D + 2.0 * TAB_TRACK_PAD;
    let open = closed + CHIP_NAME_GAP + name_w + CHIP_NAME_TAIL;
    Rect::new(
        CHIP_FRAME.x - TAB_TRACK_PAD,
        CHIP_FRAME.y - TAB_TRACK_PAD,
        closed + (open - closed) * e,
        CHIP_D + 2.0 * TAB_TRACK_PAD,
    )
}

/// The chip unfurl's stiffness — brisk, a touch stiffer than the hero slide.
const K_CHIP: f32 = 300.0;

/// **What in the shared top bar holds the remote.** The bar is ONE control across Home, the Library
/// and Search, and it has exactly two kinds of stop — the chip at the margin and a pill of the
/// centred strip — so a screen answers with one value instead of with two booleans that could both
/// say yes. [`StripRender::update`] takes it, which is what makes every screen animate both stops
/// by construction (the same argument that put the strip's scroll and its capsules there).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TopFocus {
    /// focus is somewhere else on the page — or on no page at all
    Away,
    /// the profile chip
    Chip,
    /// a pill of the strip, by index (0 = Home)
    Pill(usize),
}
impl TopFocus {
    /// The pill index the strip's own machinery wants, or -1. The strip predates [`TopFocus`] and
    /// speaks `c_int`; converting here keeps that one encoding in one place.
    fn pill(self) -> c_int {
        match self {
            TopFocus::Pill(i) => i as c_int,
            _ => -1,
        }
    }
}

/// Is the pointer on the profile chip? The chip's half of [`tab_pill_at`] — the shared bar's two
/// kinds of stop, hit-tested in the one module that draws them.
///
/// The target is the AVATAR, never the unfurled name capsule beside it: the capsule is a focus
/// read-out that only exists while the remote is already on the chip, so a pointer that could
/// activate it would be clicking a shape that is not there for the user who reached the chip with
/// a mouse. That was Home's rule when Home owned this test, and it is unchanged.
pub(crate) fn profile_chip_at(mx: f32, my: f32) -> bool {
    CHIP_FRAME.contains(mx, my)
}

// ---- the navigation bar's scrim: RETIRED 2026-09-05 -------------------------------------------
//
// `nav_scrim` was the shared treatment for a scrolling column dissolving under FIXED top chrome —
// the design system's `route-screen` card. It had two callers and has none: the Library became one
// continuous document on 2026-09-05 and Search followed it the same day, and a screen whose head
// scrolls with its content has nothing for a veil to stand on. Deleted rather than kept warm,
// because a shared element with no consumer is a second, unexercised opinion about a problem the
// document shape no longer has; `git log -S nav_scrim` is the recipe if a route ever grows a fixed
// bar again.
//
// It took `/tmp/butaca-navglass` with it — the frosted-material prototype of the same band. The
// idea (content should FROST under the top chrome rather than dissolve into flat grey) keeps coming
// back, and the reason it lost is a television measurement, not a taste: both screens held a
// flawless 60 fps with nothing over 20.6 ms, and the material put every second's worst frame at
// ~26. **That measurement is `docs/glass-hardware-budget.md` §11**, which is where it always lived
// — this comment only says the trigger is gone, so the reproduction now needs the surface rebuilt
// rather than a flag armed.


/// The band's face, weighted by how far the chip has unfurled — every alpha, not just the tint's.
///
/// Pure, because the shader is where it would be caught late: `fs_glass.frag` writes
/// `max(u_tint.a * cov, rimw)`, so the rim is deliberately allowed to exceed its surface's own
/// coverage and a tint faded to nothing leaves a full-strength hairline behind. At `e == 1` this is
/// the track's face to the bit — the band is ONE material at rest, which is the whole claim.
fn chip_face(face: crate::gfx::GlassFace, e: f32) -> crate::gfx::GlassFace {
    let fade = |c: [f32; 4]| [c[0], c[1], c[2], c[3] * e];
    crate::gfx::GlassFace {
        scrim_top: fade(face.scrim_top),
        scrim_bot: fade(face.scrim_bot),
        rim: fade(face.rim),
        rim_lit: fade(face.rim_lit),
        rim_w: face.rim_w,
    }
}

/// **The focused chip's capsule, in the BAR's material** — the band's second glass surface.
///
/// Returns whether it drew. `false` is the flat capsule's cue, and it is the answer in every case
/// the track is also flat: `bar_material` (this frame's
/// [`GlassPlan::tab_face`](crate::ui::frame::glass::GlassPlan::tab_face)) says so,
/// or the chain refuses (no render target, or a blur SOURCE pass, where `draw_blur_backdrop`
/// declines before it records anything). The two halves of the band therefore change material
/// together, always, because only one of them decides.
///
/// **The unfurl fades the whole FACE, not the tint alone**, and that is the one thing this could
/// not borrow from the flat capsule. `fs_glass.frag` emits
/// `max(u_tint.a * cov, rimw)` — the rim deliberately EXCEEDS the surface's coverage, so that a 1px
/// line survives its own antialiased edge — which means a tint faded toward zero leaves the rim at
/// full strength: a bright empty hairline capsule snapping on around the avatar at the first
/// millisecond of the unfurl. Scaling the scrim's two stops and both rim weights by `e` as well
/// fades the material as one object, and at `e = 1` it is the track's face to the bit.
///
/// The tint's alpha carries the same `e`, which cross-fades the blurred backdrop against the sharp
/// page under it — the material arriving rather than the shape appearing.
///
/// The tab band publishes the shared face on `GlassPlan`; both surfaces automatically declare
/// their current rectangles in the same chrome layer. The planner captures their union once,
/// and separates their z bands automatically if their sampling regions overlap.
fn chip_capsule(p: Painter, cap: Rect, e: f32, bar_material: Option<crate::gfx::GlassFace>) -> bool {
    let face = match bar_material {
        None => return false,
        Some(f) => chip_face(f, e),
    };
    Glass::DYNAMIC_BACKDROP.backdrop(
        p,
        cap,
        0.0,
        cap.h * 0.5,
        [1.0, 1.0, 1.0, e],
        // A container, exactly as the track is one — same lamp, same 12px chamfer, same 24px lens.
        // The two capsules are the same object seen twice, so nothing about the edge may differ.
        crate::gfx::GlassRim::Standing,
        face,
        theme::Material::UltraThin,
    )
}

/// **The top-left profile chip** — the whole control, not just its picture: the avatar texture (or
/// an initial / person-glyph fallback) with the shared tile shadow + sheen, at [`CHIP_FRAME`], with
/// `StripRender`'s `chip_expand` focus unfurl. Drawn verbatim by Home, the Library and Search, which is what a
/// piece of SHARED chrome should mean. The session lookup (mutex + UserRef clone) is snapshotted
/// per profile GENERATION, not per frame.
///
/// It used to take the rect and the focus amount from its caller, which is how the three screens
/// came to disagree about it: each wrote out the same rect, Home alone recorded one for a hit test,
/// and the other two hard-coded `0.0` for the expand because the chip could not be focused there.
/// A control drawn on three screens and activatable on one is a bug, not a design — the frame, the
/// hit test ([`profile_chip_at`]) and the spring all live here now, and a screen's only remaining
/// say is where its own focus is, through [`TopFocus`].
///
/// The unfurl is deliberately a scalar and not a bool: at 1 the chip grows the **tab bar's own
/// track capsule** around itself and unfurls the profile name to its right. A lifted shadow alone
/// was far too quiet to read as focus against bright hero art — and the name is what the stop is
/// actually *for*.
///
/// **That capsule is the bar's MATERIAL, not a copy of its weights** ([`chip_capsule`]). The track
/// became solved glass on 2026-08-19 and the chip went on wearing the flat stops it used to share
/// with it, which is one band drawn in two materials — so it takes the face [`StripRender::draw`]
/// published this frame ([`BarMaterial`]) and is glass exactly when the track is. Neither surface
/// solves its own ground: `gfx::sample_ground` has one latch and one rate counter, and two solves
/// over a non-uniform hero land on two densities with a seam between them.
///
/// **Draw it AFTER [`StripRender::draw`], never before**, and there are two reasons now. The unfurled
/// name reaches right, toward the CENTRED strip; drawn first it is painted over by the track's own
/// scrim. And the material has to be published before it can be read — drawn first, the chip would
/// wear the PREVIOUS frame's face, which on the frame a popover opens or a route settles is the
/// face of a bar that is no longer there. Home has always drawn the two in this order; the Library
/// and Search drew them the other way round and got away with it only while the chip could not be
/// focused there, which is the class of bug that made this a shared control in the first place.
///
/// The two can no longer MEET, which is the third thing that changed: [`GLASS_TRACK_MAX`] is solved
/// so the widest capsule clears the widest glass track by [`BAND_AIR`]. Overlap had to become
/// impossible for the bar's design: although the layer mechanism supports stacked glass,
/// overlapping two halves of one chrome band would still double its material.
/// Application-owned profile data supplied to the bar. Rendering this view never opens the
/// session file or asks which profile is current.
#[derive(Clone, Copy)]
pub(crate) struct ProfileChipRead<'a> {
    pub(crate) thumb: &'a str,
    pub(crate) initial: &'a CStr,
    pub(crate) name: &'a CStr,
    pub(crate) name_w: f32,
}

/// The borrowed shared-chrome publication used by both its normal paint and a scrim lift.
#[derive(Clone, Copy)]
pub(crate) struct ChromeRead<'a> {
    pub(crate) profile: ProfileChipRead<'a>,
    pub(crate) labels: TabLabels<'a>,
    pub(crate) chip_expand: f32,
}

/// Measure and own the chip's two glyph runs when the application's captured profile changes.
/// The result belongs to that captured chrome owner; drawing performs no session read, elision or
/// global cache lookup.
pub(crate) fn profile_chip_text(
    label: &str,
    initial: &str,
    measure: &dyn crate::ui::machine::Measure,
) -> (CString, CString, f32) {
    let name = CString::new(crate::text::elide_by(label, CHIP_NAME_MAX, false, |t| {
        measure.width_str(t, theme::size::BODY, true)
    }))
    .unwrap_or_default();
    let name_w = measure.width(&name, theme::size::BODY, true);
    (CString::new(initial).unwrap_or_default(), name, name_w)
}

/// Draw a profile chip from captured data and the bar's material decision for this frame.
///
/// `chip_expand` comes from this frame's borrowed [`ChromeRead`] (`StripRender` motion owned by the
/// `Bridge`), while `bar_material` comes from the application-owned `GlassPlan`. Normal chrome and
/// its bare-`fn` lift receive those same owner publications rather than recovering either through
/// a static.
pub(crate) fn profile_chip_with(p: Painter, data: ProfileChipRead<'_>, chip_expand: f32, bar_material: Option<crate::gfx::GlassFace>) {
    let r = CHIP_FRAME;
    let expand = chip_expand;
    let d = r.w;
    let thumb_s = data.thumb;
    let initial_c = data.initial;
    let name_c = data.name;
    let name_w = data.name_w;
    // ---- the capsule UNDER the avatar, ALWAYS: the tab track's material, inset and radius — a
    // round surround at rest (the control is contained before it is focused, as the track's pills
    // are), widening rightward with the unfurl to hold the name. The face is at full strength at
    // every `e`; only the WIDTH moves, which is what `chip_cap` expresses. It was drawn only while
    // focused, faded in with `e`, until 2026-09-01; the resting surround is the design since, and
    // it is real glass again since 2026-09-02 (a flat copy of the face stood in for one day). The
    // band is priced as the union of both surfaces at rest — `band_region`, `BAND_REGION_X0` —
    // and measured on the set with the surround up: `home-hero` and `home-fold` both clear 50.
    let e = expand.clamp(0.0, 1.0);
    // **At rest the avatar stands bare**, which is what the mockup draws: `#avatar` is a 46px disc
    // with a 2px rim and no surround. The capsule is the FOCUSED control's own material, so it
    // arrives with the unfurl instead of always being there — see `chip_cap`.
    if e > 0.002 {
        // The rect comes from [`chip_cap`] rather than being built here, because it is also what
        // [`GLASS_TRACK_MAX`] is solved against — see there.
        let cap = chip_cap(e, name_w);
        // the tab track's own material — literally the same material: glass when the track
        // resolved glass this frame, the flat capsule when it did not.
        // **The second comp's `#avatar` has no focus face at all**: no capsule to widen into, no
        // ring, no lift — the disc IS the control, and the comp gives it no `:hover` rule to wear.
        // What used to be drawn here was the first comp's unfurling name capsule.
        let _ = (cap, bar_material);
        // **The second comp's avatar is a bare disc: no unfurl, no name.** The first comp grew a
        // capsule carrying the profile name on focus; this one keeps the row to one 46px circle and
        // lets the nav start 20px to its right, so there is nothing here to widen into.
        let _ = (name_c, CHIP_NAME_GAP);
    }
    // The comp gives the avatar no focus face, which left the cursor invisible on it. It wears the
    // ring every other round control does.
    if e > 0.002 {
        focus_ring(p.alpha(e), r, d * 0.5);
    }
    let mut drew = false;
    if !thumb_s.is_empty() {
        let (t, tw, th) = resolve_tex_wh_on(crate::registry::current(), thumb_s, 128, 128, 0);
        if t != 0 {
            // the same crop the profile picker's `Art::Thumb` avatars take, so one person's
            // picture is framed alike on the chip and on the picker
            let uv = r.cover_uv(tw, th, crate::ui::Crop::Centre);
            p.tex_stroked(t, uv, r, d * 0.5, theme::TINT_WHITE, e);
            drew = true;
        }
    }
    if !drew {
        // The mockup's `#avatar`: a 135deg red→plum disc under a 2px 25% peach rim.
        p.rect_rimmed_w(
            r,
            d * 0.5,
            theme::CHROME_AVATAR_TOP,
            theme::CHROME_AVATAR_BOT,
            theme::CHROME_AVATAR_RIM,
            0.0,
            theme::CHROME_AVATAR_RIM_W,
        );
        if initial_c.to_bytes().is_empty() {
            // nobody to name — signed out, or signed in with no roster landed yet. A generic
            // person glyph either way; the unfurled label above is what tells the two apart.
            crate::ui::icons::draw(
                p,
                crate::ui::icons::Icon::User,
                r.inset(14.0),
                theme::TEXT_SECONDARY,
            );
        } else {
            let ty = crate::text::text_vcenter_y(theme::CHROME_AVATAR_SZ, 1, r.y + d * 0.5);
            // The reference's initial is Manrope **800** at 19px (`#avatar { font-weight: 800 }`),
            // not the interface bold: the ExtraBold cut has a role of its own so the disc's one
            // letter is its own weight rather than a notch light.
            p.text_role(
                crate::text::FontRole::Avatar,
                initial_c.as_ptr(),
                r.x + d * 0.5,
                ty,
                theme::CHROME_AVATAR_SZ,
                theme::CHROME_AVATAR_INK,
                1,
                0,
            );
        }
    }
}

// ---- CircleButton: circular disc + centered glyph, same keyed/unkeyed ControlStyle family as
// Button / TransportButton. The hero + detail +/i/> circles. ----

/// **A DISC IS A DISC - it does not grow a label on focus.**
///
/// It used to: a focused disc grew rightward into a capsule carrying the verb its press performs,
/// on the argument that a bare tick teaches nobody and a television has no hover to hint with. The
/// owner's 2026-11-10 pass ended it ("los iconos de reproducir, audio, etc. que no se expandan con
/// texto"): the row's controls MOVED every time focus walked across them, so the thing the viewer
/// was aiming at ran away from the pointer, and the row's total width was a function of which disc
/// happened to be lit.
///
/// **The label is not lost, it is moved**: the detail hero draws the focused disc's verb at the
/// row's right end (`screens::detail`'s `draw_buttons`), where it names the control without being
/// part of it. That is the rule this widget now states - an icon control's BOX is the design
/// system's, never its label's - and it is why there is no builder here for one.
pub struct CircleButton {
    pub frame: Rect,
    pub glyph: *const c_char,
    pub icon: Option<crate::ui::icons::Icon>, // vector glyph; overrides the text glyph when set
    pub focused: bool,
    pub style: ControlStyle,
    /// WHICH GROUND this disc stands on — see [`ControlGround`].
    pub ground: ControlGround,
    /// Local page palette. It is copied in by a Hero row and ignored on an unkeyed ground.
    pub palette: ControlPalette,
    /// The FOCUS POP, as a factor on the frame — see [`CircleButton::scale`].
    pub scale: f32,
}
impl CircleButton {
    pub fn new(glyph: *const c_char) -> Self {
        Self {
            frame: Rect::new(0.0, 0.0, 60.0, 60.0),
            glyph,
            icon: None,
            focused: false,
            style: ControlStyle::Accent,
            ground: ControlGround::Keyed,
            palette: ControlPalette::default(),
            scale: 1.0,
        }
    }
    /// Move the disc, keeping its own diameter.
    pub fn at(mut self, x: f32, y: f32) -> Self {
        self.frame.x = x;
        self.frame.y = y;
        self
    }
    /// Place AND size the control from a frame the caller already owns - the row's own accumulated
    /// advance, so the shape drawn is by construction the shape that row reserved and the pointer
    /// grades against.
    pub fn frame(mut self, r: Rect) -> Self {
        self.frame = r;
        self
    }
    /// Render a vector icon centred on the disc instead of the text glyph (e.g. a real
    /// chevron rather than a ">" character). Pass a bare-stroke icon — one that carries its
    /// own outline circle (Info) would double-ring against the disc face.
    pub fn icon(mut self, i: crate::ui::icons::Icon) -> Self {
        self.icon = Some(i);
        self
    }
    pub fn focused(mut self, f: bool) -> Self {
        self.focused = f;
        self
    }
    /// The [FOCUS POP](CTRL_FOCUS_SCALE), about the control's centre — normally
    /// [`CtlPop::scale`], which already folds the press dip in. `1.0` is the resting control, which
    /// is what every caller that has not opted in still gets.
    ///
    /// It scales the PLATE and the glyph box. It does not scale the unfurled label's TYPE: text in
    /// this app is sized off `theme::size`'s rungs and nothing may sit between them, so the word
    /// keeps its `BODY` 28 through the pop and only its placement moves. At 1.07 on a 60px control
    /// that is a two-pixel relative difference seen from three metres — the rung rule is worth more.
    pub fn scale(mut self, s: f32) -> Self {
        self.scale = s;
        self
    }
    pub fn style(mut self, s: ControlStyle) -> Self {
        self.style = s;
        self
    }
    /// Stand this disc on a named [`ControlGround`] — see [`Button::ground`].
    pub fn ground(mut self, g: ControlGround) -> Self {
        self.ground = g;
        self
    }
    /// Answer to a page-drawn ground with the palette it published for this control row.
    pub fn palette(mut self, palette: ControlPalette) -> Self {
        self.palette = palette;
        self
    }
}
impl View for CircleButton {
    fn draw(&self, _e: &Env, p: Painter) {
        let base = self.frame;
        let r = base.scaled(self.scale);
        // **A disc's FACE only changes over video.** The reference's `.cb` (a disc on a page)
        // marks focus with an outline and nothing else — its background is the resting one — while
        // `.ob` (a transport disc over video) does take a white 16% film. Asking for the focused
        // face on a page would paint the `.btn` plate on a control the reference never fills.
        let plate_focused = self.focused && self.ground == ControlGround::Unkeyed;
        let face = self.style.face(plate_focused, self.ground, self.palette);
        let ink = face.ink;
        // The DISC is the frame's HEIGHT, not its width: an unfurled control is a capsule, and
        // taking the radius and the glyph box off `w` would swell both as it opened. At rest the
        // two are the same number, which is why every plain caller is unaffected.
        let d = r.h;
        // At REST the edge holds it; FOCUS lifts it (`control_cast`). An unfurled disc is a
        // capsule, and `face_box`/`face_outline` pick that up from the shape rather than from a
        // flag — at rest both are no-ops on a circle.
        let plate = face_box(r);
        if self.focused {
            control_cast(p, plate, plate.h * 0.5);
        }
        control_rim(
            p,
            plate,
            plate.h * 0.5,
            face.top,
            face.body,
            plate_focused,
            self.ground,
        );
        // Focus is a ring in the accent: clear of the disc on a page, on its edge over video.
        if self.focused {
            let (w, off) = if self.ground == ControlGround::Unkeyed {
                (theme::DISC_FOCUS_W, 0.0)
            } else {
                (theme::DISC_FOCUS_W, theme::DISC_FOCUS_OFFSET)
            };
            let col = theme::control_focus_ring();
            let out = off + w * 0.5;
            let ring = plate.inset(-out);
            p.rring(ring, ring.h * 0.5, w, col);
        }
        if let Some(icon) = self.icon {
            // vector glyph at the shared DISC_ICON_RATIO box, centred on the DISC: one ratio for
            // every round control in the app, and no state in which it moves.
            let isz = (d * DISC_ICON_RATIO).round();
            crate::ui::icons::draw(
                p,
                icon,
                Rect::new(r.x + (d - isz) * 0.5, r.y + (r.h - isz) * 0.5, isz, isz),
                ink,
            );
        } else {
            // text glyph centred on the disc by its cap band (layout ≠ paint), not a hand-tuned y
            crate::ui::label::Label::new(self.glyph, crate::ui::theme::size::HEADLINE, ink)
                .h(crate::ui::label::HAlign::Center)
                .draw(p, Rect::new(r.x, r.y, d, d));
        }
    }
}

/// The shared top-left Back control for a non-root page or a visible playback HUD.
///
/// It draws the same 64px disc the player and the Detail page draw at the top-left safe-area corner
/// ([`back_control_frame`]), so every menu-less surface leaves the app from ONE spot (issue #496).
/// Root tab pages keep the profile chip in the bar instead, so the two controls never compete.
/// `focused` is the D-pad's, not the pointer's: the control is a focus stop (the dispatcher composes
/// it as a chrome group, `dispatch::BACK`), so a viewer whose remote's BACK key is broken can still
/// leave the page with the arrows, and it lights up in the circle-button family's own focus face
/// rather than in a treatment invented for it.
/// The DETAIL page's Back disc sits at the very top of the safe area, level with the chrome's own
/// row, since the poster now starts on the top bar's foot (the owner's 2026-11-10 pass). A pure
/// geometry helper so the draw, the pointer stop and the focus ring share one box.
pub(crate) fn detail_back_frame() -> Rect {
    Rect::new(crate::ui::consts::MARGIN_X, crate::ui::consts::MARGIN_Y, CHIP_D, CHIP_D)
}

pub(crate) fn draw_back_control(p: Painter, focused: bool) {
    draw_back_control_at(p, focused, back_control_frame());
}

/// [`draw_back_control`] in an explicit box — the detail page's Back sits at the very top of the
/// safe area (`detail_back_frame`), since the poster now starts on the top bar's foot.
pub(crate) fn draw_back_control_at(p: Painter, focused: bool, frame: Rect) {
    draw_own_disc(p, focused, crate::ui::icons::Icon::ChevronLeft, frame);
}

/// **A page's own header disc** — the round mark that stands in the shared bar's place on a page
/// without it (Detail's Back, Home, Search and Settings): the lit one is a FILLED #7373CB plate
/// with a white glyph, the same treatment a focused control wears (the owner's 2026-11-10 pass:
/// hover and Back share one tone); at rest it is the unkeyed dark disc.
/// **A right-hand action disc of the shared bar** (Search, Settings): the mockup's 56px circle at
/// `rgba(255,255,255,0.08)` with a white glyph; the accent plate when it is focused, and an accent
/// glyph at rest when it names the page that is up, so the pointer still has something to light.
pub(crate) fn draw_bar_disc(p: Painter, lit: bool, current: bool, icon: crate::ui::icons::Icon, frame: Rect) {
    let fill = if lit { theme::accent() } else { theme::with_a(theme::CHROME_TEXT, 0.08) };
    let ink = if lit { theme::ink_on_accent() } else if current { theme::accent() } else { theme::CHROME_TEXT };
    p.rect(frame, frame.w * 0.5, fill, fill, 0.0);
    let isz = 26.0f32;
    crate::ui::icons::draw(
        p,
        icon,
        Rect::new(frame.x + (frame.w - isz) * 0.5, frame.y + (frame.h - isz) * 0.5, isz, isz),
        ink,
    );
}

pub(crate) fn draw_own_disc(p: Painter, focused: bool, icon: crate::ui::icons::Icon, frame: Rect) {
    let lit = focused;
    let button = CircleButton::new(std::ptr::null())
        .frame(frame)
        .icon(icon)
        .ground(ControlGround::Unkeyed)
        .style(if lit {
            ControlStyle::Custom {
                fill: theme::accent(),
                ink: theme::ink_on_accent(),
            }
        } else {
            ControlStyle::Accent
        })
        .focused(lit);
    button.draw(&Env::inert(), p);
}

/// Where [`draw_back_control`] paints - the box the keyboard lands on and the pointer clicks.
/// One expression for the drawn control and its stop, the same top-left corner the player and the
/// Detail page put their own disc in (`player_hud::back_disc_rect`, `detail_layout::BACK_DISC`).
pub(crate) fn back_control_frame() -> Rect {
    Rect::new(crate::ui::consts::MARGIN_X, crate::ui::consts::MARGIN_Y, BACK_DISC_D, BACK_DISC_D)
}

/// Does this frame's focus sit on the shared Back control? The one test the disc's draw sites use,
/// so "is it drawn lit" and "is it the stop the engine is on" cannot drift apart.
pub(crate) fn back_control_focused<H: crate::ui::machine::Host>(
    f: &crate::ui::screen::DrawFrame<'_, '_, H>,
) -> bool
where
    H::Elem: crate::ui::geom::IndexElem,
{
    use crate::ui::geom::IndexElem as _;
    f.focus.current.and_then(|k| k.elem.index()) == Some(crate::ui::table_screen::CRUMB_ELEM)
}

/// **The lavender focus plate a full-width row lights with** when the cursor is on it (Settings,
/// the servers list): the `FOCUS_PLATE` body under its lit top stop and the `FOCUS_RIM` edge, the
/// same material the A-Z rail, the login rows and the season strip wear. The mockup's white `.h`
/// outline around a 1316px row read as a hard white box from the couch (owner, 2026-12-16: "el
/// hover ese que es un cuadro blanco es horrible"); a plate names the row without boxing it. The
/// 2px inset keeps the row's own hairline edge visible instead of covering it.
pub(crate) fn focus_plate(p: Painter, rect: Rect, radius: f32) {
    let r = rect.inset(2.0);
    p.rect(r, radius, theme::FOCUS_PLATE_TOP, theme::FOCUS_PLATE, 0.0);
    p.rring(r, radius, theme::FOCUS_RIM_W, theme::FOCUS_RIM);
}

/// **The accent ring a rounded control wears** when the cursor is on it (a theme card, an
/// accent disc, a segment option): 3px stroke, 2px offset.
pub(crate) fn focus_ring(p: Painter, rect: Rect, radius: f32) {
    const RING: f32 = theme::CONTROL_FOCUS_W;
    const OFFSET: f32 = theme::CONTROL_FOCUS_OFFSET;
    let f = rect.inset(-(OFFSET + RING));
    p.rring(f, radius + OFFSET + RING, RING, theme::control_focus_ring());
}

/// Register the visible Back control as a pointer stop at its drawn frame.
pub(crate) fn back_control_stop<H: crate::ui::machine::Host>(
    f: &mut crate::ui::screen::DrawFrame<'_, '_, H>,
    entry: crate::ui::machine::EntryId,
    elem: H::Elem,
) {
    back_control_stop_at(f, entry, elem, back_control_frame());
}

/// The pointer stop of a Back control at an existing crumb's measured rectangle.
pub(crate) fn back_control_stop_at<H: crate::ui::machine::Host>(
    f: &mut crate::ui::screen::DrawFrame<'_, '_, H>,
    entry: crate::ui::machine::EntryId,
    elem: H::Elem,
    rect: Rect,
) {
    f.stop(
        f.painter,
        crate::ui::screen::Stop {
            key: crate::ui::machine::FocusKey { entry, elem },
            rect,
            rest_rect: rect,
            clip: Rect::FULL,
            // A stop the arrows can land on hovers like every other one: the pointer parks focus
            // on it and a click activates it, exactly as it does on a row.
            hover: crate::ui::screen::Hover::Focus,
            activate: crate::ui::screen::Activate::Direct,
        },
    );
}

// ---- PageDots: page indicators; active dot elongated ----
pub struct PageDots {
    pub count: usize,
    pub active: usize,
    pub x: f32,
    pub y: f32,
}
impl PageDots {
    const GAP: f32 = 10.0; // equal edge-gap between every element (dot↔dot and dot↔pill)
    const DOT: f32 = 10.0; // inactive diameter (also the pill height)
    /// The active pill's width — the Litefin reference's 34 (`w: 34px` on the current dot), long
    /// enough to read as "this one, and it is a bar" beside a row of circles.
    const PILL: f32 = 34.0;

    pub fn new(count: usize) -> Self {
        Self {
            count,
            active: 0,
            x: 0.0,
            y: 0.0,
        }
    }
    /// the lit dot (0-based); clamped into range so a stale index degrades to the last dot.
    pub fn active(mut self, i: usize) -> Self {
        self.active = if self.count == 0 {
            0
        } else {
            i.min(self.count - 1)
        };
        self
    }
    pub fn at(mut self, x: f32, y: f32) -> Self {
        self.x = x;
        self.y = y;
        self
    }
    /// Place the row so it is CENTRED on `cx` — the billboard pager idiom, where the dots belong to
    /// the screen rather than to the control they sit under. Resolves to a left origin through
    /// [`width`](Self::width), so `draw` stays one left-to-right walk.
    pub fn centered_at(self, cx: f32, y: f32) -> Self {
        let w = self.width();
        self.at(cx - w * 0.5, y)
    }
    /// The row's drawn width — the SAME advance `draw` walks (each element's own width plus one
    /// gap between neighbours), so a centred row can't drift from the pixels.
    pub fn width(&self) -> f32 {
        if self.count == 0 {
            return 0.0;
        }
        (self.count - 1) as f32 * (Self::DOT + Self::GAP) + Self::PILL
    }
}
impl View for PageDots {
    fn draw(&self, _e: &Env, p: Painter) {
        // Advance by each element's own width + a fixed gap, so the gaps are equal even around the
        // wider active pill (equal centre-pitch would squeeze the pill's neighbours). The pill just
        // takes more width and nudges the trailing dots along.
        let mut x = self.x;
        for d in 0..self.count {
            let active = d == self.active;
            let w = if active { Self::PILL } else { Self::DOT };
            // tokens, not a raw literal: full-strength white for the current page, dimmed for the rest
            // The current page is the ACCENT (the reference's own rule: the active dot is the
            // accent, the rest `rgba(255,255,255,.45)`), so the pager reads as part of the page's
            // colour story rather than as a fourth white mark on the bar.
            let col = if active {
                theme::accent()
            } else {
                crate::ui::theme::with_a(crate::ui::theme::TEXT_PRIMARY, 0.45)
            };
            p.rect(
                Rect::new(x, self.y, w, Self::DOT),
                Self::DOT * 0.5,
                col,
                col,
                0.0,
            );
            x += w + Self::GAP;
        }
    }
}

// ---- Spinner: dots around a circle, the leading one bright and trailing into a fade. A loading/
// buffering indicator (e.g. the player HUD while a seek resolves). `phase` (ms) drives rotation. ----
pub struct Spinner {
    pub cx: f32,
    pub cy: f32,
    pub r: f32,
    pub phase: u32,
    pub col: [f32; 4],
    pub dots: usize,
    pub dot_r: f32,
}
impl Spinner {
    /// One full revolution, in ms. Public because a caller that accumulates its own phase clock
    /// can only wrap it losslessly on a whole period (see `home.rs`'s `status_ms`).
    pub const PERIOD_MS: u32 = 760;
    /// The **page** radius — a wait that owns a whole surface: the [`StatusOverlay`] read-out, and
    /// any screen whose content is simply not there yet. Sized to be read from the couch.
    ///
    /// Associated consts on the widget are the house pattern ([`PageDots::DOT`]/`PILL`/`GAP`): a
    /// spinner radius is neither a text size nor a gap, so it does not belong in `theme.rs`.
    pub const R_PAGE: f32 = 22.0;
    /// The **inline** radius — a mark that belongs to one line of text or one control, sized to sit
    /// on a `size::CAPTION` cap band. Anything that must sit *beside* something rather than *over*
    /// everything uses this.
    pub const R_INLINE: f32 = 12.0;
    /// Dot radius for a ring of radius `r` — the ONE place the ratio lives, so a layout can measure
    /// a spinner's real extent without re-deriving it (0.28·r ≈ the HUD spinner's original 3.4 at
    /// r=12, floored so a tiny ring still has visible dots).
    pub fn dot_r(r: f32) -> f32 {
        (r * 0.28).max(3.0)
    }
    /// The leading GUTTER an inline spinner takes before the line of text it belongs to — the
    /// ring's full extent (dots included) and an `XS` gap — so a line that is "on its way" moves
    /// over by this and nothing else. Read by [`StatusOverlay`]'s busy note and by any column of
    /// fine print that marks a line the same way.
    pub fn inline_gutter() -> f32 {
        2.0 * (Self::R_INLINE + Self::dot_r(Self::R_INLINE)) + theme::space::XS
    }
    /// An inline spinner in the leading gutter that starts at `x`, centred on `cy` — the middle
    /// of the cap band of the line it marks.
    pub fn leading(x: f32, cy: f32) -> Self {
        Self::new(x + Self::R_INLINE + Self::dot_r(Self::R_INLINE), cy, Self::R_INLINE)
    }
    pub fn new(cx: f32, cy: f32, r: f32) -> Self {
        // dot size scales WITH the ring radius, so a big spinner reads as a bigger spinner, not the
        // same tiny dots on a wider circle.
        Self {
            cx,
            cy,
            r,
            phase: 0,
            col: [1.0, 1.0, 1.0, 1.0],
            dots: 10,
            dot_r: Self::dot_r(r),
        }
    }
    pub fn phase(mut self, ms: u32) -> Self {
        self.phase = ms;
        self
    }
    pub fn tint(mut self, c: [f32; 4]) -> Self {
        self.col = c;
        self
    }
}
impl View for Spinner {
    fn draw(&self, _e: &Env, p: Painter) {
        // A spinner is driven by a CLOCK, not a spring, so `ui::idle`'s spring instrumentation
        // cannot see it: before this line, a Home waiting on /hubs — the exact state the read-out
        // exists for — drew a STOPPED spinner. Reported here, in `draw`, and that is deliberate:
        // only a spinner actually ON SCREEN should hold the loop awake, whereas the six phase
        // accumulators that feed it tick unconditionally at the top of their screens' update.
        //
        // Reporting from a draw is sound in exactly one direction — it can only latch the gate ON
        // for the next frame, never off — and it self-sustains: the landing that started the load
        // presents frame 1, whose draw reports and so buys frame 2, until nothing draws a spinner.
        // It relies on `should_present` taking-and-clearing rather than `note_present` clearing
        // after the draw, which would destroy this report on the frame it is raised.
        //
        // Not while the screenshot pipeline holds the clocks (`stillclock`): the phase this draws
        // from is then a constant, so the next frame would be identical and a waiting screen
        // (the sign-in QR's "Waiting for you to sign in…") could never come to rest.
        if !crate::ui::motion::phase_clocks_held() {
            crate::ui::idle::invalidate();
        }
        let t = (self.phase % Self::PERIOD_MS) as f32 / Self::PERIOD_MS as f32;
        for i in 0..self.dots {
            let ang =
                i as f32 / self.dots as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let lead = (t - i as f32 / self.dots as f32).rem_euclid(1.0);
            let a = (1.0 - lead) * 0.85 + 0.12; // bright at the leading dot, fading behind it
            let c = [self.col[0], self.col[1], self.col[2], self.col[3] * a];
            let (dx, dy) = (self.cx + self.r * ang.cos(), self.cy + self.r * ang.sin());
            let d = self.dot_r;
            p.rect(Rect::new(dx - d, dy - d, 2.0 * d, 2.0 * d), d, c, c, 0.0);
        }
    }
}

// ---- AmbientWash: the full-screen four-corner colour wash keyed to an item's artwork. ----

/// The **ambient wash**: a page-wide bilinear gradient taken from an item's `UltraBlurColors`
/// corners, which is how home's backdrop, detail's below-hero ground and the person page all say
/// "this screen is about *this* artwork" without paying for a full-bleed image.
///
/// It exists as a component because the non-obvious part is not the gradient, it is the FADE.
/// [`Painter::ambient`](crate::ui::Painter::ambient) writes opaque pixels (its `dim` scales the
/// corners toward BLACK, which is a different thing), so a wash cannot be cross-faded from ONE
/// ITEM'S colours to ANOTHER'S by alpha at all — the only way is to spring each corner channel
/// toward its target and keep drawing at full strength. That is twelve springs, and a screen that
/// hand-rolls them ends up doing index arithmetic over a flat array. Fading a wash toward the app's
/// own GROUND is the one case the cascade *does* handle, and it belongs to the cascade: an alpha
/// below 1 mixes the corners toward [`theme::surface_app()`] inside `Painter::ambient`, which is what
/// lets a whole page — wash included — dip for [`ui::nav`](crate::ui::nav)'s route transition.
///
/// Blend the corners toward a base surface with [`theme::mix`] before handing them over: a wash
/// keyed at full strength is a photograph, not a wash, and mixing toward [`theme::surface_app()`]
/// means "no artwork" is simply the app's own flat ground with no special case.
#[derive(Clone, Copy)]
pub(crate) struct AmbientWash {
    /// corner-major, `Painter::ambient`'s order: top-left, top-right, bottom-right, bottom-left.
    corners: [[Spring; 3]; 4],
}

/// The luminance ceiling a GROUND colour is held to before it is mixed toward the surface.
/// UltraBlur corners are SAMPLED FROM THE ARTWORK, so a white poster hands us a near-white corner:
/// at any weight strong enough to see, that lifts the page off the palette's dark end and takes the
/// [`theme::TEXT_TERTIARY`] fine print sitting on it along — an uncapped white corner at
/// [`AmbientWash::GROUND_W`] puts `TEXT_TERTIARY`/`size::CAPTION` at **2.10:1**, under the 3:1
/// large-text floor; capped here the worst source (saturated green) is **3.67:1** and a white poster
/// **3.83:1**. A hard ceiling, not a tone map: only brightness is spent, the corner's hue and its
/// channel balance survive untouched, which is all a wash is saying. Rec.709 weights over the stored
/// display-encoded values — a ground-brightness knob, not colour management.
///
/// Why 0.42 and not higher: the legibility constraint only binds near **0.59** (green hits 3.0:1
/// there), so this is chosen design-first — a ceiling that let a white poster produce a mid-grey
/// page would betray the word "dark", and the contrast margin then falls out for free. Every number
/// above is MEASURED, by `a_ground_never_outshines_the_fine_print_that_sits_on_it`.
const GROUND_LUMA: f32 = 0.42;

/// One artwork corner, held under [`GROUND_LUMA`]. A scalar multiply (via [`theme::dim`]) rather
/// than a per-channel clamp, which would desaturate the corner instead of dimming it.
fn ground_capped(c: [f32; 3]) -> [f32; 4] {
    let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    theme::dim(
        [c[0], c[1], c[2], 1.0],
        if y > GROUND_LUMA {
            GROUND_LUMA / y
        } else {
            1.0
        },
    )
}

impl AmbientWash {
    /// The dissolve rate every page wash shares — deliberately slower than any focus spring (the
    /// person mock's `.5s ease`): the wash is atmosphere, and snapping it with the focus pop reads
    /// as the SCREEN changing rather than the subject. One rate, because two pages dissolving at two
    /// speeds are two different products.
    pub(crate) const K: f32 = 80.0;

    /// How far a GROUND leans from the app surface toward an item's own colour — the strength every
    /// item-keyed wash shares (the person page's focused-card state, the detail page's whole page).
    /// One value, because "this screen is about THIS artwork" should be the same statement wherever
    /// it is made; the per-corner SHAPE stays each screen's business (person tapers its bottom
    /// corners toward its shelves, detail keeps the artwork's own corner arrangement).
    ///
    /// The bound is what makes it safe to be the page's ground everywhere: with the source capped at
    /// [`GROUND_LUMA`], the brightest ground is ≈60/255 and the darkest (black corners) ≈33/255 —
    /// clear of the near-black 25/255 that [`theme::surface_app()`]'s own doc rejects as too dark for
    /// a card shadow to read against. No floor constant is needed; `GROUND_W ≤ 0.26` IS the floor.
    pub(crate) const GROUND_W: f32 = 0.26;

    /// How close a wash must be to the colour it is drawn over before a screen stops drawing it —
    /// [`is_flat`](Self::is_flat)'s epsilon, ONE 8-bit code, below which the panel cannot show a
    /// difference. ([`theme::surface_app()`] is snapped to exact 8-bit codes for the `GL_DITHER`
    /// reason in its own doc, so that is the unit this is reasoned in.)
    ///
    /// It lives beside the type rather than in a screen because the skip is worth ~2.07M fragments
    /// a frame on two different pages, and it was a private `home.rs` constant while `detail.rs`
    /// simply lacked the test — one value here is what stops the two from drifting apart again.
    pub(crate) const FLAT_EPS: f32 = 1.0 / 255.0;

    /// A dissolve target: corner `i` mixed from [`theme::surface_app()`] toward `src[i]` by `w[i]`
    /// ("how much of this source shows through at that corner"). The mix is the TYPE's contract (see
    /// the docs above) rather than a loop each screen writes, so "no artwork" is the app's own flat
    /// ground on every page **by construction** — `w = 0` returns exactly the surface. Colours that
    /// came from ARTWORK go through [`keyed`](Self::keyed), which caps them first.
    pub(crate) fn target(src: [[f32; 4]; 4], w: [f32; 4]) -> [[f32; 4]; 4] {
        [
            theme::mix(theme::surface_app(), src[0], w[0]),
            theme::mix(theme::surface_app(), src[1], w[1]),
            theme::mix(theme::surface_app(), src[2], w[2]),
            theme::mix(theme::surface_app(), src[3], w[3]),
        ]
    }

    /// The shared blue envelope at a four-corner strength. No runtime blur is involved: the
    /// existing bilinear ambient pass supplies the soft edges for one deterministic draw.
    pub(crate) const BLUE_W: [f32; 4] = theme::AMBIENT_BLUE_W;

    /// [`target`](Self::target) for the artwork-less blue ground.
    pub(crate) fn blue(w: [f32; 4]) -> [[f32; 4]; 4] {
        Self::target(theme::WASH_BLUE_CORNERS, w)
    }

    /// An artwork-keyed wash carrying the shared blue atmosphere. The original keyed target
    /// remains dominant, so the artwork's own colours still identify the focused item.
    pub(crate) fn blue_keyed(blur: [[f32; 3]; 4], w: [f32; 4]) -> [[f32; 4]; 4] {
        let keyed = Self::keyed(blur, w);
        let blue = Self::blue(w);
        std::array::from_fn(|i| theme::mix(keyed[i], blue[i], theme::AMBIENT_BLUE_MIX))
    }

    /// [`target`](Self::target) for corners taken from an item's `UltraBlurColors` envelope
    /// (`CatalogMovie::blur` / `metadata::Detail::blur`), each held under [`GROUND_LUMA`] first. Every
    /// artwork-keyed wash goes through here; a palette token does not need
    /// it, because we chose that value.
    pub(crate) fn keyed(blur: [[f32; 3]; 4], w: [f32; 4]) -> [[f32; 4]; 4] {
        std::array::from_fn(|i| Self::keyed_one(blur[i], w[i]))
    }

    /// **ONE artwork colour graded into a ground** — [`keyed`](Self::keyed) for a single sample,
    /// and the function `keyed` is now four of.
    ///
    /// It exists because the four-corner envelope is no longer the only shape a ground can have:
    /// [`ui::underlay`](crate::ui::underlay) grades 120 cells the same way, and "the same way" has
    /// to mean the same CODE or the two shapes drift into two palettes. The cap and the lean are
    /// the legibility contract `widgets_ambient_ground_tests.rs` grades; nothing may reach them by
    /// re-writing this line.
    pub(crate) fn keyed_one(c: [f32; 3], w: f32) -> [f32; 4] {
        theme::mix(theme::surface_app(), ground_capped(c), w)
    }

    /// A wash resting flat on one colour — what a page opens as before any item keys it.
    pub(crate) fn flat(c: [f32; 4]) -> Self {
        AmbientWash {
            corners: [[Spring::at(c[0]), Spring::at(c[1]), Spring::at(c[2])]; 4],
        }
    }
    /// Jump straight to `target` (no dissolve) — on mount, so the PREVIOUS item's colours never
    /// dissolve across a page that has just changed subject.
    pub(crate) fn jump(&mut self, target: [[f32; 4]; 4]) {
        for (c, t) in self.corners.iter_mut().zip(target) {
            for (sp, v) in c.iter_mut().zip(t) {
                sp.jump(v);
            }
        }
    }
    /// Dissolve toward `target` at rate `k`. Every channel shares one rate, so the corners move as
    /// one wash rather than twelve independent fades.
    pub(crate) fn step(&mut self, target: [[f32; 4]; 4], k: f32, dt: f32) {
        for (c, t) in self.corners.iter_mut().zip(target) {
            for (sp, v) in c.iter_mut().zip(t) {
                sp.step(v, k, dt);
            }
        }
    }
    /// Is this wash within `eps` of the flat colour `c` on every corner channel? A wash that has
    /// resolved to the app's own clear colour is a ~2M-fragment full-screen fill that changes
    /// nothing, and a screen must be able to skip it. (`eps` is naturally one 8-bit code —
    /// [`theme::surface_app()`] is snapped to exact codes for the `GL_DITHER` reason in its own doc,
    /// so that is the unit this value is reasoned in.) Its own method because the corner springs are
    /// private.
    pub(crate) fn is_flat(&self, c: [f32; 4], eps: f32) -> bool {
        self.corners
            .iter()
            .all(|q| q.iter().zip(c).all(|(s, v)| (s.pos - v).abs() <= eps))
    }
    /// **The colour this wash puts at one point of `r`** — the same bilinear the shader evaluates
    /// (`fs_ambient.frag`: `mix(mix(tl,tr,u), mix(bl,br,u), v)`), on the CPU, for a caller that has
    /// to paint something the exact colour of the ground it is standing on.
    ///
    /// Its one caller is an EDGE FADE: a scissor-clipped strip is cut at a hard line, and the only
    /// way to dissolve that cut rather than disguise it is to lay the ground's own colour over it
    /// at a falling alpha. A guessed constant cannot do that here — this ground is keyed to the
    /// host's artwork and is a different colour on every page.
    pub(crate) fn sample(&self, r: Rect, x: f32, y: f32) -> [f32; 3] {
        let u = if r.w > 0.0 { ((x - r.x) / r.w).clamp(0.0, 1.0) } else { 0.0 };
        let v = if r.h > 0.0 { ((y - r.y) / r.h).clamp(0.0, 1.0) } else { 0.0 };
        let c = |i: usize, q: usize| self.corners[q][i].pos;
        std::array::from_fn(|i| {
            let top = c(i, 0) + (c(i, 1) - c(i, 0)) * u; // tl -> tr
            let bot = c(i, 3) + (c(i, 2) - c(i, 3)) * u; // bl -> br
            top + (bot - top) * v
        })
    }
    /// Paint it over `r`. Opaque — this REPLACES what is under it (see the type docs), so it belongs
    /// at the bottom of a screen's draw, standing in for the flat clear.
    ///
    /// Always dithered, on every screen and every frame — including under Home's diving hero and
    /// Detail's scrolling still (`gfx::draw_ambient` records the three gates that were tried and
    /// why each came back out).
    pub(crate) fn draw(&self, p: Painter, r: Rect) {
        p.ambient(r, 1.0, self.corners.map(|c| [c[0].pos, c[1].pos, c[2].pos]));
    }
    /// **Paint the whole GROUND over `r`: this wash, the photograph dissolving over it, and the
    /// screen's atmospheric ramp of scrim ink over both** — the same picture as
    /// [`draw`](Self::draw), then `p.tex_uv(art…)` at radius 0, then the ramp's full-width `rect`s,
    /// in as few passes as the geometry allows: ONE per pixel. Where the art covers the wash, wash,
    /// art and ramp are one fragment ([`Painter::ambient_art`]); everywhere else the wash carries
    /// the ramp per vertex ([`Painter::ambient_inked`]), which costs its fragment nothing.
    ///
    /// **Why.** Home's snap dive and Detail's scroll both fade their photograph while it moves, so
    /// on every frame of the motion the wash shows through it — and the layered ground was the
    /// wash, the art and the ramp as three full-width passes over most of the panel. On the dev
    /// television (Mali-T820, arithmetic-bound) Home's dive ran 17–24 ms a frame across its whole
    /// curve; `gfx::draw_art_wash` records what each fold was worth.
    ///
    /// The art is always drawn — in the wash's pass when it can be, as its own layer over the wash
    /// otherwise (a driver that refused the program, or art that misses `r`). Returns whether it
    /// TOOK THE RAMP: when it did not, the ramp is the caller's to draw as before, over all of
    /// this — which is also the answer whenever the ramp would have had to go UNDER an art that
    /// stayed a layer of its own. Every fallback is the layered picture, never a different one.
    pub(crate) fn draw_ground(
        &self,
        p: Painter,
        r: Rect,
        art: Option<WashArt>,
        ramp: Option<WashRamp>,
    ) -> bool {
        let art = art.filter(|a| a.tex != 0);
        let split = art.and_then(|a| art_wash_split(r, a.rect)).filter(|_| crate::gfx::art_wash_ok());
        let art_taken = split.is_some();
        // The ramp sits over the art: it can only join the wash if the art did (or there is none).
        let ramp = ramp.filter(|_| crate::gfx::wash_ink_ok() && (art.is_none() || art_taken));
        let (over, bands) = match split {
            Some((over, bands)) => (Some(over), bands),
            None => (None, [Some(r), None, None, None]),
        };
        let corners = |b: Rect| {
            [(b.x, b.y), (b.x + b.w, b.y), (b.x + b.w, b.y + b.h), (b.x, b.y + b.h)]
                .map(|(x, y)| self.sample(r, x, y))
        };
        let knees = ramp.map_or([None, None], |q| [Some(q.stops[0].0), Some(q.stops[1].0)]);
        let ink = |b: Rect| {
            ramp.map_or(([0.0; 4], [0.0; 2]), |q| (q.ink, [q.alpha(b.y), q.alpha(b.y + b.h)]))
        };
        for band in bands.into_iter().flatten() {
            for b in cut_at(band, knees) {
                if ramp.is_some() {
                    p.ambient_inked(b, corners(b), ink(b));
                } else {
                    p.ambient(b, 1.0, corners(b));
                }
            }
        }
        if let (Some(over), Some(a)) = (over, art) {
            for b in cut_at(over, knees) {
                p.ambient_art(b, corners(b), a.tex, a.rect, a.uv, a.tint, ink(b));
            }
        }
        if !art_taken {
            if let Some(a) = art {
                p.tex_uv(a.tex, a.uv, a.rect, 0.0, a.tint);
            }
        }
        ramp.is_some()
    }
}

/// A screen's ATMOSPHERIC RAMP as [`AmbientWash::draw_ground`] carries it: `ink` (a scrim colour;
/// its alpha is ignored) at no alpha above `stops[0].0`, then linear through the three
/// `(y, alpha)` stops, holding the last below it. Home's is two segments with a midpoint knee;
/// Detail's is one, which it writes by repeating its foot.
#[derive(Clone, Copy)]
pub(crate) struct WashRamp {
    pub ink: [f32; 4],
    pub stops: [(f32, f32); 3],
}

impl WashRamp {
    /// The ramp's alpha at `y` — the curve the layered `rect`s drew, stop to stop.
    pub(crate) fn alpha(&self, y: f32) -> f32 {
        let [s0, s1, s2] = self.stops;
        let seg = |(y0, a0): (f32, f32), (y1, a1): (f32, f32)| {
            if y1 - y0 <= 0.0 { a1 } else { a0 + (a1 - a0) * ((y - y0) / (y1 - y0)).clamp(0.0, 1.0) }
        };
        if y <= s0.0 {
            0.0
        } else if y <= s1.0 {
            seg(s0, s1)
        } else {
            seg(s1, s2)
        }
    }
}

/// `r` cut into horizontal strips at the ramp's knees, each on a pixel row (the same
/// `ceil(y - 0.5)` rule as [`art_wash_split`]), so the ramp is ONE straight segment within every
/// strip — which is what lets a strip carry it per vertex exactly.
pub(crate) fn cut_at(r: Rect, knees: [Option<f32>; 2]) -> impl Iterator<Item = Rect> {
    let (top, bottom) = (r.y, r.y + r.h);
    let mut ys = [top, bottom, bottom, bottom];
    for (i, k) in knees.into_iter().enumerate() {
        if let Some(k) = k {
            ys[i + 1] = (k - 0.5).ceil().clamp(top, bottom);
        }
    }
    ys[3] = bottom;
    ys.sort_by(f32::total_cmp);
    (0..3).filter_map(move |i| {
        (ys[i + 1] > ys[i]).then(|| Rect::new(r.x, ys[i], r.w, ys[i + 1] - ys[i]))
    })
}

/// The photograph [`AmbientWash::draw_ground`] lays over its wash: exactly the arguments the
/// layered path hands `Painter::tex_uv` (at radius 0).
#[derive(Clone, Copy)]
pub(crate) struct WashArt {
    pub tex: u32,
    /// The quad the art is drawn at — a `Rect::cover` of the panel, typically, so larger than it.
    pub rect: Rect,
    /// The texture window it samples (`gfx::UV_FULL` for the whole picture).
    pub uv: [f32; 4],
    /// Its tint, alpha included: the dissolve.
    pub tint: [f32; 4],
}

/// **Where the wash over `r` meets art at `art`**: the overlap, which [`AmbientWash::draw_ground`]
/// paints as one pass, and the up-to-four bands of `r` the art does not reach (above, below, then
/// left and right of the overlap's own rows), which it paints as wash alone. `None` when the art
/// misses `r` entirely.
///
/// **Every edge is on a PIXEL boundary**, at the row or column where the art's own quad would have
/// started or stopped covering pixel centres (`ceil(edge - 0.5)`) — so the one-pass region holds
/// exactly the pixels the layered art covered, and the bands and the overlap share their edges
/// as identical integer vertices, which a rasteriser fills with neither a crack nor a double row.
pub(crate) fn art_wash_split(r: Rect, art: Rect) -> Option<(Rect, [Option<Rect>; 4])> {
    let px = |v: f32| (v - 0.5).ceil();
    let (rx0, ry0, rx1, ry1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let x0 = px(art.x).clamp(rx0, rx1);
    let y0 = px(art.y).clamp(ry0, ry1);
    let x1 = px(art.x + art.w).clamp(rx0, rx1);
    let y1 = px(art.y + art.h).clamp(ry0, ry1);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let band = |x: f32, y: f32, x_end: f32, y_end: f32| {
        (x_end > x && y_end > y).then(|| Rect::new(x, y, x_end - x, y_end - y))
    };
    Some((
        Rect::new(x0, y0, x1 - x0, y1 - y0),
        [
            band(rx0, ry0, rx1, y0),
            band(rx0, y1, rx1, ry1),
            band(rx0, y0, x0, y1),
            band(x1, y0, rx1, y1),
        ],
    ))
}

// ---- PageGround: the item-keyed ground a BROWSING screen stands on. ----

/// **The page ground under a browsing surface** — one [`AmbientWash`] dissolving toward the colours
/// of whatever item is under the focus ring, so a screen full of other people's artwork says which
/// one you are standing on without drawing anything extra to say it.
///
/// [`AmbientWash`] is the gradient and the dissolve; this is the POLICY three screens were about to
/// write three times over. It owns exactly the parts that are not obvious and that a screen gets
/// wrong quietly:
///
/// * **An item with no `UltraBlurColors` envelope HOLDS the ground where it is** rather than
///   dissolving to the flat surface. One artless poster in a row of colour would otherwise flash the
///   whole page grey and back on the way past — the person page states this rule in prose and this
///   is it as code, which is why that screen now shares this type.
/// * **A ground that has resolved to the app's own clear colour is not drawn.** It is a
///   ~2M-fragment full-screen pass that changes nothing; `AmbientWash::is_flat` is the test and
///   forgetting it costs a whole screen's fill-rate headroom for an invisible gradient.
/// * **This ground always dithers** — as every wash does now, the two with artwork sliding over
///   them included (`gfx::draw_ambient`). A browsing ground has nothing over it, so there is no
///   frame on which it is not the thing being looked at. [`draw`](Self::draw) takes no flag.
///
/// What stays the screen's business is the per-corner SHAPE — how far each corner leans — for the
/// reason [`AmbientWash::GROUND_W`] gives: one strength, many arrangements. [`CARD_W`](Self::CARD_W)
/// is the arrangement every item-keyed page ground shares.
pub(crate) struct PageGround {
    wash: AmbientWash,
    /// The last target actually keyed from artwork — what [`key`](Self::key) holds when the item
    /// under the ring carries no envelope. Starts at the app's own surface, so a page whose first
    /// item has no colours is simply the flat ground it already was.
    target: [[f32; 4]; 4],
}

impl PageGround {
    pub(crate) const SHAPE: &'static str = "PageGround{target:[[f32;4];4],corners:[[Spring{pos:f32,vel:f32};3];4]}";

    /// Canonical animation state, not GL resources. A held target and spring velocity influence
    /// subsequent frames even when two grounds currently draw the same colours.
    pub(crate) fn write_motion(&self, c: &mut crate::ui::machine::Canon) {
        let Self { wash, target } = self;
        let AmbientWash { corners } = wash;
        for corner in target {
            for component in corner { c.f32(*component); }
        }
        for corner in corners {
            for spring in corner { c.f32(spring.pos).f32(spring.vel); }
        }
    }

    /// The corner arrangement every item-keyed page ground leans by: [`AmbientWash::GROUND_W`]
    /// across the top, nearly gone by the bottom. Strongest where the page's own subject is and
    /// faint under the content rows, which is what keeps it atmosphere rather than a tint.
    ///
    /// One constant rather than one per screen: the STRENGTH is already shared
    /// ([`AmbientWash::GROUND_W`]), and two browsing screens leaning it in two different directions
    /// would read as two products. Home's billboard has its own, deliberately stronger arrangement
    /// (`screens::home`'s `HERO_WASH_W`) because there the wash stands in for a missing photograph rather than
    /// grounding body text.
    pub(crate) const CARD_W: [f32; 4] = [
        AmbientWash::GROUND_W,
        AmbientWash::GROUND_W,
        0.08,
        0.08,
    ];

    /// A header-and-cards page's ground target: `focused`'s `UltraBlurColors` along
    /// [`CARD_W`](Self::CARD_W) when it carries any, else the shared blue fallback. The Person
    /// and Collection pages share it.
    pub(crate) fn page_target(focused: Option<&crate::catalog::CatalogMovie>) -> [[f32; 4]; 4] {
        match focused.filter(|m| m.has_blur) {
            Some(m) => AmbientWash::blue_keyed(m.blur, Self::CARD_W),
            None => AmbientWash::blue(AmbientWash::BLUE_W),
        }
    }

    /// A ground resting on the app's own surface, dissolving toward the shared blue fallback
    /// until something focused hands it colours.
    pub(crate) fn new() -> Self {
        PageGround {
            wash: AmbientWash::flat(theme::surface_app()),
            target: AmbientWash::blue(AmbientWash::BLUE_W),
        }
    }

    /// Dissolve toward the focused item's colours. `src` is that item's `UltraBlurColors` corners
    /// (`CatalogMovie::blur`) or `None` when nothing focused carries any — **which holds the ground
    /// rather than clearing it**, per the type's doc.
    ///
    /// Called once per frame from a screen's update, before anything reads the ground.
    pub(crate) fn key(&mut self, src: Option<[[f32; 3]; 4]>, w: [f32; 4], dt: f32) {
        if let Some(b) = src {
            self.target = AmbientWash::blue_keyed(b, w);
        }
        self.wash.step(self.target, AmbientWash::K, dt);
    }

    /// Dissolve toward an ALREADY-MIXED target — for a screen whose no-artwork state is a palette
    /// token rather than the flat surface (the person page's warm header tint), so "hold the last
    /// colour" is not the right answer there and the screen resolves both states itself. Takes an
    /// [`AmbientWash::target`] / [`AmbientWash::keyed`] result.
    pub(crate) fn key_target(&mut self, target: [[f32; 4]; 4], dt: f32) {
        self.target = target;
        self.wash.step(self.target, AmbientWash::K, dt);
    }

    /// [`key_target`](Self::key_target) without the dissolve — for a page that has just changed
    /// SUBJECT, where the previous subject's colours must not wash across the new one. Mount-time
    /// only; a jump on a page already on screen is a hard colour cut.
    pub(crate) fn jump_target(&mut self, target: [[f32; 4]; 4]) {
        self.target = target;
        self.wash.jump(self.target);
    }

    /// Paint the ground under everything, standing in for the flat clear — **skipped when it has
    /// resolved to that clear anyway**, which is the whole fill-rate argument in the type's doc.
    ///
    /// **Dithered on every frame, unconditionally**, like every wash. A browsing screen's ground is
    /// directly visible in every gutter of the grid standing on it, at rest and while it dissolves,
    /// and an undithered gradient there bands in slow diagonal treads that CRAWL as the ground
    /// moves. The fill-rate answer
    /// this type DOES keep is the one above it: a ground that has resolved to the clear colour is
    /// not drawn at all, so the frames it costs nothing are the frames it shows nothing.
    pub(crate) fn draw(&self, p: Painter, r: Rect) {
        if self.wash.is_flat(theme::surface_app(), AmbientWash::FLAT_EPS) {
            return;
        }
        self.wash.draw(p, r);
    }

    /// Has the ground resolved to the app's own surface? The screens' own tests ask this; the draw
    /// path asks it for itself.
    #[cfg(test)]
    pub(crate) fn is_flat(&self) -> bool {
        self.wash.is_flat(theme::surface_app(), AmbientWash::FLAT_EPS)
    }

    /// The ground's live corners, for a test that wants to see WHERE it got to.
    #[cfg(test)]
    pub(crate) fn corners(&self) -> [[f32; 3]; 4] {
        self.wash.corners.map(|c| [c[0].pos, c[1].pos, c[2].pos])
    }
}

// ---- StatusOverlay: a centred "something is happening / something failed" read-out — a Spinner
// (or nothing, for a terminal state) above one line of copy, optionally a REASON under it and the
// ONE action that answers it. The player HUD renders it for the
// states where NO PICTURE IS ON THE PANEL (Resolving/Connecting/Buffering/Seeking before this
// session's first frame, and Error, which is what a black screen used to be) — a seek over a live
// picture belongs to the transport's inline spinner instead, and `player_hud::busy_surface` is the
// ONE place that division is written down. `kind` picks the treatment, not the words: the caller
// supplies the caption so the state machine stays the single source of that string.
//
// The `frame` is THE AREA THE WAIT IS ABOUT, and the read-out centres on it — pass the region whose
// content is missing, not a region carved out to dodge other chrome. Home's catalog is the whole
// screen (`Rect::FULL`); the person page's shelves are one band, so it passes the band; the player's
// picture is the whole panel, so it passes `Rect::FULL` too. Carving the frame down to "avoid"
// nearby chrome pushes the read-out OFF the optical centre, which is exactly what the player's
// deleted `OVERLAY_BOTTOM` did — it centred the block at y=370 on a 1080 panel. A `Failed`
// read-out that FILLS THE PAGE — the sign-in failure, Home's, a Library section's — is the other
// case: it says so with [`StatusOverlay::page`], which hangs its verdict from
// [`StatusOverlay::FULL_ANCHOR_TOP`] in screen space with the reason and the row stacked under it,
// so all three share one verdict line (and one row line when they carry the same copy). The Library's still leaves its chrome
// live above it (a section failing is not the app failing, `Shared Sources.dc.html` D); it just no
// longer centres in the region under that chrome, which dropped its block well below Home's.
//
// **Up to three blocks, and each answers one question**: the verdict (what happened), the reason
// (why, and what is NOT broken), the action (the one thing to press). Two of the three are
// optional, and an absent one is ABSENT — no gap, no empty band, no draw call — so the read-outs
// that carry only a caption are laid out exactly as they were before the other two existed. ----
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StatusKind {
    /// in flight — spinner + secondary copy
    Working,
    /// terminal failure — no spinner, and **no warning colour**: the design system's
    /// `StatusOverlay` contract ("the app does not scold") draws a failed verdict bold at
    /// `size::TITLE` in `TEXT_SECONDARY`, the reason regular at `size::BODY` in `TEXT_SECONDARY`.
    /// See [`StatusOverlay::verdict_face`].
    Failed,
    /// nothing to show, and that is the server's honest ANSWER rather than a fault — no spinner,
    /// de-emphasized copy. Distinct from `Failed` on purpose: an empty library is not an error, so
    /// it reads a rung quieter (tertiary ink) than a failure does.
    ///
    /// The TINT is this kind's; the ACTION is the caller's, and the two callers differ for a
    /// reason. The Library's empty section offers none — the server answered, and asking it the
    /// same question again gets the same answer. Home's empty hub offers *Refresh*, because there
    /// the honest reading of "nothing yet" is a server still scanning its first library, and a
    /// second look is what finds it. Neither is a retry of a failure.
    Empty,
}
/// The read-out's own type sizes. A `Working`/`Empty` verdict is reading text; its reason is one
/// rung down because it EXPLAINS rather than states. The action carries a control label, which is
/// `Button`'s rung everywhere else in the product — `STATUS_CAP_SZ`, and a `Failed` verdict's
/// larger rung never resizes a pill.
const STATUS_CAP_SZ: c_int = theme::size::BODY;
const STATUS_REASON_SZ: c_int = theme::size::CAPTION;
/// A `Failed` read-out's verdict and reason rungs (`StatusOverlay.jsx`: bold `--size-title`, then
/// regular `--size-body` in a reserved two-line slot).
const STATUS_FAILED_VERDICT_SZ: c_int = theme::size::TITLE;
const STATUS_FAILED_REASON_SZ: c_int = theme::size::BODY;
pub struct StatusOverlay<'a> {
    pub frame: Rect,
    /// The VERDICT — one line naming what happened.
    ///
    /// Borrowed rather than `&'static`: a section read-out interpolates a machine name ("Can’t
    /// reach &lt;machine&gt;"), which no `c"…"` literal can carry. `&'static CStr` still coerces, so the
    /// state-machine captions (`PlaybackState::caption()`, Home's hub states) are unchanged. The
    /// `Label` rule applies to a runtime one — keep the `CString` alive for the whole draw frame.
    pub caption: &'a core::ffi::CStr,
    /// The line UNDER the verdict, in de-emphasized ink: why it happened, and — the job it exists
    /// for — what is still fine. `None` = absent, not empty.
    pub reason: Option<&'a core::ffi::CStr>,
    /// The read-out's PRIMARY control, drawn below the copy and hit-tested by the screen through
    /// [`StatusOverlay::action_frame`], so the drawn pill and the rect a click lands in are one
    /// expression. `None` = no control: while a fetch is in flight the spinner IS the state, and an
    /// [`StatusKind::Empty`] answer has nothing to retry.
    pub action: Option<&'a core::ffi::CStr>,
    /// The SECONDARY control on the primary's row, after it — the sign-in failure's *Details*. It
    /// exists only beside a primary: a read-out whose one thing to press is secondary has no
    /// primary to be secondary to. `None` = absent, not empty. Frame slot 1.
    pub secondary: Option<&'a core::ffi::CStr>,
    /// Further controls on the same row, after the secondary — frame slots 2 and up. Like the
    /// secondary they exist only beside a primary. The player's failure read-out is the caller
    /// that needs them: its row is derived from `player::failure_actions`, which can offer a fix,
    /// a second recovery, *Details* and *Back* together. `None` = absent.
    pub extra: [Option<&'a core::ffi::CStr>; STATUS_ROW_MAX - 2],
    /// ONE line of fine print UNDER the control row, centred at `CAPTION` in `TEXT_TERTIARY` — the
    /// sign-in report's quiet status ("Sending report…", "Report sent"). It wraps (at most two
    /// lines, never shrinking) inside [`Self::REASON_W`], is absent when `None`, and cannot move
    /// the blocks above it. Anything longer than one quiet line — a Report ID, a support line —
    /// belongs in a card the screen opens, not on the read-out.
    pub note: Option<&'a core::ffi::CStr>,
    /// The note is still ON ITS WAY — a report being sent. It is drawn with an inline [`Spinner`]
    /// in a leading gutter, the pair centred together, turning on [`phase`](Self::phase).
    pub note_busy: bool,
    /// Placed on the PAGE rather than in its frame — see [`StatusOverlay::page`].
    pub page: bool,
    /// The glyph a page-placed `Failed` read-out draws above its verdict — see
    /// [`StatusOverlay::page`], the only way this is ever set. `None` for every read-out that is
    /// not page-placed AND `Failed`, which is exactly the set the design says carries no glyph
    /// (a container read-out, `Working`, `Empty`).
    pub glyph: Option<crate::ui::icons::Icon>,
    /// The lowest y some OTHER chrome already occupies on this page, if any — see
    /// [`StatusOverlay::glyph_ceiling`]. `None` (the default, and what Home and sign-in pass)
    /// means the glyph is free to draw at its natural size; the Library passes its live tab
    /// strip's bottom only while that strip is on screen.
    pub glyph_ceiling: Option<f32>,
    pub kind: StatusKind,
    pub phase: u32,
    /// which pill of the row holds focus — 0 the primary, 1 the `secondary`, 2.. the `extra`
    /// slots; `None` when focus is elsewhere. Ignored for a slot with no pill.
    pub focus: Option<usize>,
    /// the per-pill [FOCUS POP](CTRL_FOCUS_SCALE) the CALLER's `CtlPop` supplies — see the draw
    /// for why a lone action takes none.
    pub scales: [f32; STATUS_ROW_MAX],
}

/// The most controls one read-out row carries: a primary, a secondary and two `extra` slots.
pub const STATUS_ROW_MAX: usize = 4;

/// The stacked read-out's geometry — the ONE place its bands are placed, read by the draw and by
/// [`StatusOverlay::action_frames_measured`] so a screen's hit test cannot drift from the pills it
/// sees.
struct StatusBands {
    cap: Rect,
    reason: Option<Rect>,
    /// top of the action row (whether or not there is one)
    action_y: f32,
}

impl<'a> StatusOverlay<'a> {
    /// The action pill's height. The app's one action-control size — the hero rows' pill/disc
    /// diameter, which `home.rs` aliases rather than restating.
    pub const CTRL_H: f32 = 60.0;
    /// The fine print's rung — one step under the verdict, the reason's own rung.
    const NOTE_SZ: c_int = theme::size::CAPTION;
    /// The measure a reason in the two-line slot — and the note — wraps at: a centred line of
    /// reading text wider than this is a scan across the room rather than a sentence.
    pub const REASON_W: f32 = 960.0;
    /// The FULL-SCREEN top anchor: the player's failure glyph, and the verdict band of a
    /// [page-filling](Self::page) `Failed` read-out. Anchored from the top so the verdict stays
    /// put whatever grows below it.
    pub const FULL_ANCHOR_TOP: f32 = 540.0;
    /// A [page-placed](Self::page) `Failed` read-out's glyph — square, this side.
    pub const GLYPH_SIZE: f32 = 112.0;
    /// The air between the glyph's bottom edge and [`Self::FULL_ANCHOR_TOP`] — the verdict's cap
    /// top, so the glyph box's own top sits at `FULL_ANCHOR_TOP - GLYPH_GAP - GLYPH_SIZE` (384 on
    /// the 1920×1080 screen space every page-filling read-out shares).
    pub const GLYPH_GAP: f32 = 44.0;
    /// The air kept between the (possibly shrunk) glyph box's top edge and
    /// [`Self::glyph_ceiling`], when one is set. Chrome touching the glyph reads as crowded even
    /// where the two rects do not literally overlap, so the box stops short of the ceiling by
    /// this much rather than right at it.
    pub const GLYPH_CEILING_MARGIN: f32 = 12.0;
    /// The smallest square a page glyph is still drawn at. A mark shrunk past this reads as a
    /// blurry thumbnail rather than a considered smaller glyph, so [`Self::glyph_rect`] omits it
    /// entirely below this size instead of drawing one — half the natural [`Self::GLYPH_SIZE`],
    /// rounded to a size nanosvg still rasterizes cleanly.
    pub const GLYPH_MIN_SIZE: f32 = 56.0;

    pub fn new(frame: Rect, caption: &'a core::ffi::CStr, kind: StatusKind) -> Self {
        Self {
            frame,
            caption,
            reason: None,
            action: None,
            secondary: None,
            extra: [None; STATUS_ROW_MAX - 2],
            note: None,
            note_busy: false,
            page: false,
            glyph: None,
            glyph_ceiling: None,
            kind,
            phase: 0,
            focus: None,
            scales: [1.0; STATUS_ROW_MAX],
        }
    }
    /// ms clock driving the spinner's rotation (ignored by `Failed`)
    pub fn phase(mut self, ms: u32) -> Self {
        self.phase = ms;
        self
    }
    /// The line under the verdict — see [`StatusOverlay::reason`].
    pub fn reason(mut self, r: &'a core::ffi::CStr) -> Self {
        self.reason = Some(r);
        self
    }
    /// **This read-out FILLS THE PAGE** — a `Failed` one hangs its verdict from
    /// [`Self::FULL_ANCHOR_TOP`] in screen space, centred on the panel, with the reason and the
    /// control row stacked under it, rather than centring in `frame`. The sign-in failure, Home's
    /// hub failure and a Library section's source failure all say so, which is what puts them on
    /// one verdict line (and one row line whenever their copy is the same shape); a read-out bounded by a panel or a list region (the
    /// onboarding list, Search's results, the person page's shelves) does not, and keeps its
    /// container's centred layout. `Working` and `Empty` are unaffected: a spinner and a quiet
    /// answer stay centred in the region they are about.
    ///
    /// **Takes the glyph, not an optional builder** — a page-placed `Failed` read-out cannot be
    /// built without saying what failed (spec "1A"). Every caller reads it off the SAME typed
    /// cause its copy came from (`telemetry::incident::IncidentContext::readout_glyph`, or the
    /// fixed `Icon::ServerBadgeMinus` Home and the Library share for their own untyped "can't
    /// reach" verdict), so the glyph and the caption can never disagree. `Working`/`Empty` callers
    /// still pass one (the read-out is built once and shared across kinds in more than one
    /// screen), but it is discarded here: only a `Failed` verdict ever draws it.
    pub fn page(mut self, glyph: crate::ui::icons::Icon) -> Self {
        if self.kind == StatusKind::Failed {
            self.page = true;
            self.frame = Rect::FULL;
            self.glyph = Some(glyph);
        }
        self
    }
    /// **Some OTHER chrome on this page already occupies down to this y — shrink the glyph to
    /// clear it, rather than let the two overlap.** The Library keeps its tab strip live above a
    /// failed section's read-out (a section failing is not the app failing). That strip reaches
    /// y 254 and the glyph's natural box starts at 384, so today nothing collides; the ceiling is
    /// the guard for chrome that grows down into the box (at anchor 372 it was an ~38px overlap). Only the glyph box (and the air above the verdict it sits in)
    /// shrinks; [`Self::FULL_ANCHOR_TOP`] never moves, so the verdict, reason and action row are
    /// unaffected. Below [`Self::GLYPH_MIN_SIZE`] the glyph is dropped rather than drawn as a
    /// thumbnail. Home and sign-in pass no ceiling — they own the whole page above the verdict —
    /// so this is a no-op for both.
    pub fn glyph_ceiling(mut self, y: f32) -> Self {
        self.glyph_ceiling = Some(y);
        self
    }
    /// **The verdict's face — rung, weight and ink — by kind**, the design system's
    /// `StatusOverlay` contract in one place: a `Failed` verdict is bold `size::TITLE` in
    /// `TEXT_SECONDARY` ("the app does not scold": a failure is never tinted a warning colour);
    /// `Working` is `size::BODY` secondary and `Empty` `size::BODY` tertiary, as they always were.
    /// Every `Failed` read-out uses this face, the player's full-screen failure included: it is a
    /// page-placed read-out (`page`, spec "1A") like Home's and sign-in's, with the same 112px
    /// `TEXT_SECONDARY` glyph drawn by this widget.
    pub(crate) fn verdict_face(kind: StatusKind) -> (c_int, bool, [f32; 4]) {
        match kind {
            StatusKind::Working => (STATUS_CAP_SZ, false, theme::TEXT_SECONDARY),
            StatusKind::Failed => (STATUS_FAILED_VERDICT_SZ, true, theme::TEXT_SECONDARY),
            StatusKind::Empty => (STATUS_CAP_SZ, false, theme::TEXT_TERTIARY),
        }
    }
    /// The reason's rung and ink by kind: a `Failed` reason is regular `size::BODY` in
    /// `TEXT_SECONDARY` (the design system's), the others keep the quiet caption line.
    pub(crate) fn reason_face(kind: StatusKind) -> (c_int, [f32; 4]) {
        match kind {
            StatusKind::Failed => (STATUS_FAILED_REASON_SZ, theme::TEXT_SECONDARY),
            StatusKind::Working | StatusKind::Empty => (STATUS_REASON_SZ, theme::TEXT_TERTIARY),
        }
    }
    /// Whether the reason sits in the design system's RESERVED TWO-LINE slot — every `Failed`
    /// read-out's (`StatusOverlay.jsx`: "a one-line and a two-line reason leave everything below
    /// them in the same place"). The slot is two lines tall whatever the reason says, and the
    /// reason wraps inside it at [`Self::REASON_W`].
    fn reason_slotted(&self) -> bool {
        self.kind == StatusKind::Failed
    }
    /// The reason's view in the two-line slot: centred, wrapped, never more than two lines.
    fn reason_view(&self, r: &'a core::ffi::CStr) -> TextView<'a> {
        let (sz, ink) = Self::reason_face(self.kind);
        TextView::new(r.to_str().unwrap_or(""), sz, ink).h(HAlign::Center).max_lines(2)
    }
    /// Whether `reason` would be cut short in a `Failed` read-out's two-line slot [`Self::REASON_W`]
    /// wide, measured through the slot's own view, with `headroom` of the width to spare.
    #[cfg(test)]
    pub(crate) fn failed_reason_truncates(reason: &core::ffi::CStr, measure: &dyn crate::ui::machine::Measure, headroom: f32) -> bool {
        let o = StatusOverlay::new(Rect::FULL, c"", StatusKind::Failed);
        o.reason_view(reason).with_measure(measure).truncates(Self::REASON_W * headroom)
    }
    /// The two-line slot's height from one measured line: one line pitch plus the last line's box.
    fn reason_slot_h(&self, line_h: f32) -> f32 {
        self.reason_view(c"").line_h() + line_h
    }
    /// **The ONE place a page-placed `Failed` read-out's glyph box is computed** — square,
    /// centred horizontally on `frame`, its bottom edge above [`Self::FULL_ANCHOR_TOP`] by a gap,
    /// with no `ceiling`: [`Self::GLYPH_SIZE`] and [`Self::GLYPH_GAP`] exactly (384 on the shared
    /// 1920×1080 screen space `frame` is `Rect::FULL` for every page-placed read-out).
    ///
    /// With a `ceiling` (`glyph_ceiling`'s y), the size and the gap shrink TOGETHER by whatever
    /// factor makes the box's top edge land [`Self::GLYPH_CEILING_MARGIN`] below it, so the
    /// verdict never moves and the glyph keeps its proportions rather than the gap alone
    /// collapsing. Below [`Self::GLYPH_MIN_SIZE`] this returns `None` rather than a box — the
    /// caller draws nothing for it. A test asks this directly rather than re-deriving it, the
    /// same reason [`StatusBands`] exists for the blocks below it.
    fn glyph_rect(frame: Rect, ceiling: Option<f32>) -> Option<Rect> {
        let natural_span = Self::GLYPH_GAP + Self::GLYPH_SIZE;
        let (gap, size) = match ceiling {
            None => (Self::GLYPH_GAP, Self::GLYPH_SIZE),
            Some(ceiling) => {
                let available = Self::FULL_ANCHOR_TOP - (ceiling + Self::GLYPH_CEILING_MARGIN);
                if available >= natural_span {
                    (Self::GLYPH_GAP, Self::GLYPH_SIZE)
                } else {
                    let factor = (available / natural_span).max(0.0);
                    // `size` is quantized to a whole pixel — `icons.rs::icon_raster_px` rasterizes
                    // at an integer size, so a fractional box here would draw the exact right
                    // float rect over a texture rasterized at a ROUNDED size, forcing a rescale
                    // and going soft exactly where this shrink exists to stay crisp (`draw`'s own
                    // `r.w.max(r.h).round()` already floors/rounds `px` before `tex_for`, but the
                    // draw RECT itself stayed fractional). `floor`, not `round`: shrinking `size`
                    // alone, without also shrinking `gap`, only ever gives the ceiling MORE
                    // clearance than the un-quantized box already had, never less — `gap` stays
                    // at its exact proportional value.
                    (Self::GLYPH_GAP * factor, (Self::GLYPH_SIZE * factor).floor())
                }
            }
        };
        if size < Self::GLYPH_MIN_SIZE {
            return None;
        }
        Some(Rect::new(
            frame.cx() - size * 0.5,
            Self::FULL_ANCHOR_TOP - gap - size,
            size,
            size,
        ))
    }
    /// The glyph box a page-placed `Failed` read-out draws, or `None` — for a screen's own layout
    /// test (the Library's chrome-collision check) without duplicating the geometry.
    #[cfg(test)]
    pub(crate) fn glyph_frame(&self) -> Option<Rect> {
        self.glyph.filter(|_| self.page_placed()).and_then(|_| Self::glyph_rect(self.frame, self.glyph_ceiling))
    }
    /// Whether this read-out hangs from [`Self::FULL_ANCHOR_TOP`] — a `Failed` one its caller
    /// declared page-filling with [`Self::page`].
    fn page_placed(&self) -> bool {
        self.page && self.kind == StatusKind::Failed
    }
    /// The note's view: centred `CAPTION` tertiary, wrapping to two lines rather than shrinking.
    fn note_view(&self, line: &'a core::ffi::CStr) -> TextView<'a> {
        TextView::new(line.to_str().unwrap_or(""), Self::NOTE_SZ, theme::TEXT_TERTIARY)
            .h(HAlign::Center)
            .max_lines(2)
    }
    /// The read-out's primary control — see [`StatusOverlay::action`].
    pub fn action(mut self, label: &'a core::ffi::CStr) -> Self {
        self.action = Some(label);
        self
    }
    /// The row's secondary control — see [`StatusOverlay::secondary`].
    pub fn secondary(mut self, label: Option<&'a core::ffi::CStr>) -> Self {
        self.secondary = label;
        self
    }
    /// **The whole row at once**, in order: the first label is the primary, the second the
    /// secondary, the rest the [`extra`](Self::extra) slots. Labels past [`STATUS_ROW_MAX`] are a
    /// caller bug and are dropped (debug builds assert).
    pub fn row(mut self, labels: &[&'a core::ffi::CStr]) -> Self {
        debug_assert!(labels.len() <= STATUS_ROW_MAX, "a read-out row holds at most {STATUS_ROW_MAX} controls");
        let mut it = labels.iter().copied();
        self.action = it.next();
        self.secondary = it.next();
        for slot in self.extra.iter_mut() {
            *slot = it.next();
        }
        self
    }
    /// The quiet line under the row — see [`StatusOverlay::note`].
    pub fn note(mut self, line: Option<&'a core::ffi::CStr>) -> Self {
        self.note = line;
        self
    }
    /// Mark the note as on its way — see [`StatusOverlay::note_busy`].
    pub fn note_busy(mut self, busy: bool) -> Self {
        self.note_busy = busy;
        self
    }
    /// Focus on the PRIMARY, or on nothing — the lone-action read-outs' whole vocabulary.
    pub fn focused(mut self, f: bool) -> Self {
        self.focus = f.then_some(0);
        self
    }
    /// Focus on control `i` (0 the primary, 1 the secondary), or on nothing.
    pub fn focus(mut self, i: Option<usize>) -> Self {
        self.focus = i;
        self
    }
    /// The first two controls' focus pop, normally `[pop.scale(0), pop.scale(1)]`; any `extra`
    /// control keeps 1.0.
    pub fn scales(mut self, s: [f32; 2]) -> Self {
        self.scales[..2].copy_from_slice(&s);
        self
    }
    /// How far the read-out's ink reaches ABOVE the frame centre: the spinner ring plus its dots
    /// plus the `space::XS` that separates it from the caption. The caption half is deliberately NOT
    /// here — it needs `text::text_height`, which the host suite cannot link — and it is the SMALLER
    /// half, so this doubles as the conservative bound a layout test can assert against.
    pub fn above() -> f32 {
        Spinner::R_PAGE + theme::space::XS + Spinner::R_PAGE + Spinner::dot_r(Spinner::R_PAGE)
    }

    /// Where the blocks sit. Everything hangs off ONE anchor — the caption band, which keeps
    /// the exact position it has always had (`Working` straddles the frame centre with the spinner
    /// above it; a terminal state owns the centre alone) — and the optional blocks stack BELOW it on
    /// `theme::space` rungs. That ordering is deliberate: adding a reason or an action cannot move
    /// the read-outs that carry neither, so the player's and the person page's are untouched. A
    /// [page-placed](Self::page) `Failed` read-out is the exception: its verdict hangs from
    /// [`Self::FULL_ANCHOR_TOP`] in screen space, and the rest stacks under it as usual.
    fn bands(&self) -> StatusBands {
        self.bands_measured(&LegacyMeasure)
    }

    fn bands_measured(&self, measure: &dyn crate::ui::machine::Measure) -> StatusBands {
        let (cap_sz, _, _) = Self::verdict_face(self.kind);
        let (reason_sz, _) = Self::reason_face(self.kind);
        self.bands_from_heights(measure.line_h(cap_sz), self.reason_h(measure.line_h(reason_sz)))
    }

    /// The reason band's height from one reason line: absent, one line, or the reserved slot.
    fn reason_h(&self, line_h: f32) -> f32 {
        match (self.reason, self.reason_slotted()) {
            (None, _) => 0.0,
            (Some(_), false) => line_h,
            (Some(_), true) => self.reason_slot_h(line_h),
        }
    }

    fn bands_from_heights(&self, cap_h: f32, reason_h: f32) -> StatusBands {
        let cy = self.frame.cy();
        let cap_y = if self.kind == StatusKind::Working {
            cy + theme::space::XS
        } else if self.page_placed() {
            Self::FULL_ANCHOR_TOP
        } else {
            cy - cap_h * 0.5
        };
        let cap = Rect::new(self.frame.x, cap_y, self.frame.w, cap_h);
        let mut below = cap_y + cap_h;
        let reason = self.reason.map(|_| {
            let h = reason_h;
            let r = Rect::new(self.frame.x, below + theme::space::SM, self.frame.w, h);
            below = r.y + h;
            r
        });
        let action_y = below + theme::space::LG;
        StatusBands { cap, reason, action_y }
    }

    /// The ROW's labels in draw order — the primary, then the secondary, then the `extra` slots —
    /// each with the slot index focus and the scales address it by. Empty without a primary.
    fn row_labels(&self) -> impl Iterator<Item = (usize, &'a core::ffi::CStr)> + '_ {
        let rest = core::iter::once(self.secondary)
            .chain(self.extra.iter().copied())
            .enumerate()
            .filter_map(|(i, l)| l.map(|l| (i + 1, l)))
            .filter(move |_| self.action.is_some());
        self.action.into_iter().map(|l| (0, l)).chain(rest)
    }

    /// Lay the row out from its pill widths: one centred run, `CONTROL_GAP` apart — the
    /// control-group distance a pair of answers uses everywhere else. A lone primary is exactly
    /// the centred pill it always was.
    fn row_rects(&self, widths: [Option<f32>; STATUS_ROW_MAX], bands: &StatusBands) -> [Option<Rect>; STATUS_ROW_MAX] {
        let present = widths.iter().flatten().count();
        let total = widths.iter().flatten().sum::<f32>()
            + CONTROL_GAP * present.saturating_sub(1) as f32;
        let mut x = self.frame.cx() - total * 0.5;
        let mut out = [None; STATUS_ROW_MAX];
        for (i, w) in widths.iter().enumerate() {
            if let Some(w) = w {
                out[i] = Some(Rect::new(x, bands.action_y, *w, Self::CTRL_H));
                x += w + CONTROL_GAP;
            }
        }
        out
    }

    /// The note's band: `space::MD` under the row when there is one, in the row's place when not.
    /// A note on its way is one line (its spinner sits on it); a settled one is its wrapped view's
    /// height inside [`Self::REASON_W`].
    fn note_band(&self, bands: &StatusBands, measure: &dyn crate::ui::machine::Measure) -> Option<Rect> {
        let line = self.note?;
        let top = if self.action.is_some() {
            bands.action_y + Self::CTRL_H + theme::space::MD
        } else {
            bands.action_y
        };
        let h = if self.note_busy {
            self.note_view(c"").line_h()
        } else {
            self.note_view(line).with_measure(measure).measure_h(Self::REASON_W.min(self.frame.w))
        };
        Some(Rect::new(self.frame.x, top, self.frame.w, h))
    }

    /// The primary pill's frame, or `None` when there is no action. The screen records this for its
    /// pointer hit test; the draw builds its `Button` from the same call.
    pub fn action_frame(&self) -> Option<Rect> {
        self.frames_live(&self.bands())[0]
    }

    /// The row through the live font — the legacy `View` path's twin of `action_frames_measured`.
    fn frames_live(&self, bands: &StatusBands) -> [Option<Rect>; STATUS_ROW_MAX] {
        let mut widths = [None; STATUS_ROW_MAX];
        for (i, l) in self.row_labels() {
            widths[i] = Some(Button::pill_w(l.as_ptr(), STATUS_CAP_SZ, false));
        }
        self.row_rects(widths, bands)
    }

    /// Owned-screen placement uses the same metrics capability as its draw, including replay.
    pub(crate) fn action_frame_measured(&self, measure: &dyn crate::ui::machine::Measure) -> Option<Rect> {
        self.action_frames_measured(measure)[0]
    }

    /// Every control, by slot (0 the primary, 1 the secondary), through the geometry the draw uses.
    pub(crate) fn action_frames_measured(&self, measure: &dyn crate::ui::machine::Measure) -> [Option<Rect>; 2] {
        let row = self.row_frames_measured(measure);
        [row[0], row[1]]
    }

    /// Every control of the row, by slot (0 the primary, 1 the secondary, 2.. the `extra`
    /// slots), through the geometry the draw uses.
    pub(crate) fn row_frames_measured(&self, measure: &dyn crate::ui::machine::Measure) -> [Option<Rect>; STATUS_ROW_MAX] {
        if self.action.is_none() {
            return [None; STATUS_ROW_MAX];
        }
        let mut widths = [None; STATUS_ROW_MAX];
        for (i, l) in self.row_labels() {
            widths[i] = Some(Button::pill_w_measured(l, STATUS_CAP_SZ, false, false, measure));
        }
        self.row_rects(widths, &self.bands_measured(measure))
    }

    /// The verdict band through the draw's own geometry — for a screen's test that two read-outs
    /// stand on one line.
    #[cfg(test)]
    pub(crate) fn verdict_band_measured(&self, measure: &dyn crate::ui::machine::Measure) -> Rect {
        self.bands_measured(measure).cap
    }

    #[cfg(test)]
    fn action_rect(&self, width: f32, bands: &StatusBands) -> Rect {
        self.row_rects([Some(width), None, None, None], bands)[0].expect("one pill")
    }

    /// Render through the very geometry used by `action_frames_measured`, without live font
    /// measurements deciding the hit target behind the host's measurement capability.
    pub(crate) fn draw_measured(&self, e: &Env, p: Painter, measure: &dyn crate::ui::machine::Measure) {
        let bands = self.bands_measured(measure);
        let frames = self.row_frames_measured(measure);
        self.draw_geometry(e, p, bands, frames, measure);
    }

    /// A busy note's band split into the spinner's gutter and the text: the pair — gutter, then
    /// `text_w` of text — centred on `band` as one group, so the line reads as centred as a
    /// settled one. Returns the gutter's left edge and the text's rect.
    fn busy_note_split(band: Rect, text_w: f32) -> (f32, Rect) {
        let gutter = Spinner::inline_gutter();
        let left = band.cx() - (gutter + text_w) / 2.0;
        (left, Rect::new(left + gutter, band.y, text_w, band.h))
    }

    fn draw_geometry(
        &self,
        e: &Env,
        p: Painter,
        b: StatusBands,
        frames: [Option<Rect>; STATUS_ROW_MAX],
        measure: &dyn crate::ui::machine::Measure,
    ) {
        // spinner above, caption below, the pair centred on the frame
        let cy = self.frame.cy();
        let (cap_sz, cap_bold, tint) = Self::verdict_face(self.kind);
        let working = self.kind == StatusKind::Working;
        // Both branches centre the caption the same way — by Label's cap band (VAlign::Middle,
        // the default). Working straddles the frame centre with the spinner above it; Failed owns
        // the centre alone. Using the cap band for one and a line-box metric for the other put the
        // two states on different baselines in the same frame.
        if working {
            Spinner::new(
                self.frame.cx(),
                cy - Spinner::R_PAGE - theme::space::XS,
                Spinner::R_PAGE,
            )
            .phase(self.phase)
            .tint(tint)
            .draw(e, p);
        }
        if let Some(icon) = self.glyph.filter(|_| self.page_placed()) {
            if let Some(rect) = Self::glyph_rect(self.frame, self.glyph_ceiling) {
                crate::ui::icons::draw(p, icon, rect, theme::TEXT_SECONDARY);
            }
        }
        let verdict = Label::new(self.caption.as_ptr(), cap_sz, tint).h(HAlign::Center);
        if cap_bold { verdict.bold() } else { verdict }.draw(p, b.cap);
        // The reason is in its own face (`reason_face`), never a severity colour: its job is to say
        // why, and what is still working.
        if let (Some(r), Some(band)) = (self.reason, b.reason) {
            if self.reason_slotted() {
                // Top-aligned in the slot: a one-line reason leaves the second line empty, and
                // nothing below the slot moves either way.
                let w = Self::REASON_W.min(band.w);
                self.reason_view(r)
                    .with_measure(measure)
                    .draw(p, Rect::new(band.cx() - w * 0.5, band.y, w, band.h));
            } else {
                let (sz, ink) = Self::reason_face(self.kind);
                Label::new(r.as_ptr(), sz, ink).h(HAlign::Center).draw(p, band);
            }
        }
        // **A lone action takes no [`CTRL_FOCUS_SCALE`] pop, deliberately**, and a row does. A
        // read-out's single action is the ONLY focusable thing on the region it owns —
        // `library::sync_readout_focus` lands the ring on it the moment the read-out appears and
        // there is nowhere else for it to go — so a pop would have no sibling to distinguish the
        // control from and would resolve to a constant 1.07, a slightly larger button with no
        // signal in it. The pop is a ROW's affordance: once the read-out offers two actions (the
        // sign-in failure's *Try again* / *Details*), the caller's `CtlPop` scales reach the pills.
        let row = self.row_labels().count();
        for (i, label) in self.row_labels() {
            if let Some(f) = frames[i] {
                let scale = if row > 1 { self.scales[i] } else { 1.0 };
                Button::new(label.as_ptr(), STATUS_CAP_SZ, f)
                    .focused(self.focus == Some(i))
                    .scale(scale)
                    .draw(e, p);
            }
        }
        if let (Some(line), Some(band)) = (self.note, self.note_band(&b, measure)) {
            let ink = theme::TEXT_TERTIARY;
            if self.note_busy {
                // Cap-top on the band's top edge, exactly where the settled note's `TextView` puts
                // its first line, so a report that lands does not hop; the ring sits on the cap band.
                let (gutter_x, text) = Self::busy_note_split(band, measure.width(line, Self::NOTE_SZ, false));
                Spinner::leading(gutter_x, band.y + measure.cap_h(Self::NOTE_SZ) * 0.5)
                    .phase(self.phase)
                    .tint(ink)
                    .draw(e, p);
                Label::new(line.as_ptr(), Self::NOTE_SZ, ink)
                    .h(HAlign::Left)
                    .v(VAlign::CapTop)
                    .draw(p, text);
            } else {
                let w = Self::REASON_W.min(band.w);
                self.note_view(line)
                    .with_measure(measure)
                    .draw(p, Rect::new(band.cx() - w * 0.5, band.y, w, band.h));
            }
        }
    }
}

impl View for StatusOverlay<'_> {
    fn draw(&self, e: &Env, p: Painter) {
        let bands = self.bands();
        let frames = self.frames_live(&bands);
        self.draw_geometry(e, p, bands, frames, &LegacyMeasure);
    }
}

// ---- TransportButton: circular control button with a runtime-rasterized SVG glyph
// (0 = subtitles/CC, 1 = audio, 2 = more/overflow). The player supplies Unkeyed, so focused is a
// flat accent + dark icon and idle is a light film + white icon. ----
pub struct TransportButton {
    pub frame: Rect,
    pub which: i32,
    /// The glyph, when the caller knows better than the index does.
    ///
    /// The row used to be three fixed discs whose mark was a function of their position, so
    /// `which` was enough. It is not any more: the Play/Pause disc wears a different mark per
    /// frame, and the Next disc is not drawn at all on a movie. `which` stays because it is the
    /// row's IDENTITY (what a click and the focus cursor address), not its appearance.
    pub icon: Option<crate::ui::icons::Icon>,
    pub focused: bool,
    /// **The pointer is over this disc, without focus having followed it** (#493). The transport's
    /// discs register `Hover::Ignore` (a pointer over them does not park the D-pad focus), so a bare
    /// `focused` flag leaves them with no feedback at all while pointed at. This third state gives
    /// them a face distinct from focus: a brighter film + the pure-white rim, never the violet
    /// [`ACCENT`] plate focus paints.
    pub pointed: bool,
    /// WHICH GROUND this disc stands on — see [`ControlGround`]. It defaults to
    /// [`Keyed`](ControlGround::Keyed) like every other control face, even though this family's one
    /// caller is the player HUD: the default belongs to the WIDGET, and a widget that assumed its
    /// caller's ground would be the one control in the app whose look depends on where it happens
    /// to be used rather than on what it was told.
    pub ground: ControlGround,
    pub palette: ControlPalette,
    /// The FOCUS POP, as a factor on the frame — see [`CircleButton::scale`], whose contract this
    /// shares (these discs are that same face at 64px).
    pub scale: f32,
}
impl TransportButton {
    pub fn new(which: i32, frame: Rect) -> Self {
        Self {
            frame,
            which,
            icon: None,
            focused: false,
            pointed: false,
            ground: ControlGround::Keyed,
            palette: ControlPalette::default(),
            scale: 1.0,
        }
    }
    pub fn focused(mut self, f: bool) -> Self {
        self.focused = f;
        self
    }
    /// Mark the disc as pointed-at by the pointer, with no focus change - see [`Self::pointed`].
    pub fn pointed(mut self, f: bool) -> Self {
        self.pointed = f;
        self
    }
    /// Wear this glyph instead of the one this position implies — see [`Self::icon`].
    pub fn icon(mut self, id: crate::ui::icons::Icon) -> Self {
        self.icon = Some(id);
        self
    }
    /// Stand this disc on a named [`ControlGround`] — see [`Button::ground`].
    pub fn ground(mut self, g: ControlGround) -> Self {
        self.ground = g;
        self
    }
    pub fn palette(mut self, palette: ControlPalette) -> Self {
        self.palette = palette;
        self
    }
    pub fn scale(mut self, s: f32) -> Self {
        self.scale = s;
        self
    }
}
impl View for TransportButton {
    fn draw(&self, _e: &Env, p: Painter) {
        use crate::ui::icons::Icon;
        let pointed = self.pointed && !self.focused;
        let s = if pointed { self.scale * theme::DISC_FOCUS_SCALE } else { self.scale };
        let r = self.frame.scaled(s);
        // The design system builds this disc AS a `CircleButton` at 64px, so it takes the shared
        // control face rather than spelling one of its own: the two used to be the same three
        // tokens written twice, which is how a ground (or a palette) reaches one and not the other.
        let face = ControlStyle::Accent.face(self.focused, self.ground, self.palette);
        let ink = face.ink;
        // **The same edge every other control wears** — [`control_rim`], not a bare `rect`. This was
        // the one control family the rim missed: `Button` and `CircleButton` both took it and these
        // discs kept a plain fill, so the transport read as a different material from the disc pair
        // on the hero it is modelled on. Nothing about the player route argues against it — the rim
        // is SDF geometry and samples no framebuffer, so it is as safe over the punch-through alpha
        // of the video plane as the fill it rides on.
        //
        // The idle FILL is what the GROUND decides. It was a solid near-opaque dark disc on the
        // argument that a white glyph then reads the same over any scene — true, and it bought that
        // with the failure the design system names: over a bright frame the plate is a hole punched
        // in the picture. `ControlGround::Unkeyed` is the answer the HUD passes in, and it holds
        // because the HUD's own ramp is under the disc — the glyph's contrast comes from the ramp
        // plus the film, not from the plate alone.
        //
        // **Pointed (#493) is a THIRD state, distinct from focus.** The discs ignore pointer hover
        // (`Hover::Ignore`, so a pointer never parks focus on them), which left them with no feedback
        // at all while pointed at. A pointed disc takes the brighter `CONTROL_POINTED_FILL_UNKEYED`
        // film and the focused rim, so the pointer's nearness is visible without the
        // violet plate and cast that say "the remote is here". Focus outranks it: a focused disc
        // never draws pointed.
        let pointed = self.pointed && !self.focused;
        let (top, body) = (face.top, face.body);
        if self.focused {
            control_cast(p, r, r.w * 0.5);
        }
        control_rim(
            p,
            r,
            r.w * 0.5,
            top,
            body,
            self.focused || pointed,
            self.ground,
        );
        let id = self.icon.unwrap_or(match self.which {
            1 => Icon::Stop,
            2 => Icon::SkipNext,
            3 => Icon::Cc,
            4 => Icon::Audio,
            5 => Icon::More,
            _ => Icon::Play,
        });
        let s = (r.w * DISC_ICON_RATIO).round();
        let ir = Rect::new(r.x + (r.w - s) * 0.5, r.y + (r.h - s) * 0.5, s, s);
        // **On its OPTICAL centre, in the transport family's band.** Two things the plain box
        // centring gets wrong for this row: `play.svg` stands taller than a pause (16 units to the
        // family's 14, so it is scaled into that band and the state does not shift weight as it
        // flips), and a mark whose optical centre is not its ink's middle is placed by
        // [`centred_on_ink`]'s own table rather than by this disc. Everything that is not a
        // transport mark comes back from the helper exactly as it went in.
        let ir = crate::ui::icons::centred_on_ink(id, ir, crate::ui::icons::band(Icon::Pause));
        crate::ui::icons::draw(p, id, ir, ink);
    }
}

// ---- FieldList: a NON-INTERACTIVE key/value read-out ---------------------------------------
//
// The diagnostics overlay's list primitive (`app/diagnostics.rs`), and the reason it is not a
// `TableView`: that is a SELECTION widget. It paints an accent pill under row `sel` on every draw
// with no "nothing selected" mode, its rows are 60px so ~25 of them measure 1540 against a 1080
// panel and SCROLL behind a scissor, and a row is `label` + optional sub-line + badges — there is
// no right-hand value column at all. A read-out needs the opposite of all three: no selection, no
// scrolling (a panel the user must scroll is two photographs and a chance of missing the line that
// mattered), and a fixed value column. Nothing here was close, which is the condition ui/CLAUDE.md
// sets for a new component.
//
// It owns no state, no focus and no springs: hand it a slice and a frame and it draws.

/// A read-out value's severity. Carried by a WORD in the value text as well as by this tint —
/// a phone photograph of a television chroma-subsamples, so hue alone must never be the signal.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Normal,
    /// something is wrong here, and this is the row to read first
    Fault,
}

/// One line of a [`FieldList`]. `val: None` makes it a SECTION heading rather than a pair.
///
/// Diagnostics are the one FieldList consumer that deliberately opts out of elision: its values
/// are support evidence, so they wrap to as many measured lines as they need. The diagnostic panel
/// owns the resulting height; every other FieldList caller continues to pass fixed frames.
pub struct Field {
    pub key: &'static str,
    pub val: Option<String>,
    pub tone: Tone,
    // Laid out ONCE when the 2 Hz diagnostics snapshot is built.  Pixel wrapping in `draw` would
    // turn ~20 values into hundreds of uncached TTF metric walks every second of playback.
    lines: Vec<String>,
}

impl Field {
    pub fn new(key: &'static str, val: impl Into<String>) -> Self {
        let val = val.into();
        let lines = value_lines(&val, FIELD_COL_W);
        Self {
            key,
            val: Some(val),
            tone: Tone::Normal,
            lines,
        }
    }
    /// mark the row as the fault — see [`Tone`]
    pub fn fault(mut self, bad: bool) -> Self {
        if bad {
            self.tone = Tone::Fault;
        }
        self
    }
    /// a group heading, drawn as a quiet caption above its rows
    pub fn section(key: &'static str) -> Self {
        Self {
            key,
            val: None,
            tone: Tone::Normal,
            lines: Vec::new(),
        }
    }
}

/// Row pitch. Values are [`FIELD_VAL_SZ`]; this is that plus air, and it is what bounds how many
/// fields the overlay may carry — see `app::diagnostics`'s `LEFT_ROWS`/`RIGHT_ROWS`.
pub const FIELD_ROW_H: f32 = 26.0;
/// The diagnostics instrument's dense type.  It is intentionally smaller than product copy: a
/// fixed two-column schema is more useful than one large sentence wrapping under another, and the
/// owner explicitly prefers density as long as every run remains present and readable.
pub const FIELD_VAL_SZ: i32 = theme::size::DIAGNOSTIC;
/// Width of the key column inside a [`FieldList`] frame. Keys are right-aligned against it and
/// values start one `space::SM` later, so every value in a column shares an x — which, with the
/// font's tabular digits (all ten share one advance), is what makes the numbers line up.
pub const FIELD_KEY_W: f32 = 132.0;
/// The value column used by [`FieldList`]. Exposed so an owner can measure wrapped rows against
/// exactly the width the list draws. Each diagnostics column is wide enough that every bounded
/// composed value normally stays on one row; exact wrapping remains the no-clipping fallback.
pub const FIELD_VAL_W: f32 = 676.0;
/// Width a [`FieldList`] column needs: the key gutter plus room for the longest value.
pub const FIELD_COL_W: f32 = FIELD_KEY_W + theme::space::SM + FIELD_VAL_W;

pub struct FieldList<'a> {
    pub fields: &'a [Field],
    pub frame: Rect,
}

impl<'a> FieldList<'a> {
    pub fn new(fields: &'a [Field], frame: Rect) -> Self {
        Self { fields, frame }
    }
    /// How tall this list draws — so a caller can size or split its columns without re-deriving
    /// the pitch.
    pub fn height(n: usize) -> f32 {
        n as f32 * FIELD_ROW_H
    }

    /// How many wrapped lines each value needs — the SUM of what [`value_lines`] would produce,
    /// so a measured height and a drawn one can never disagree.
    pub fn wrapped_line_count(fields: &[Field]) -> usize {
        fields
            .iter()
            .map(|field| match &field.val {
                None => 1,
                Some(_) => field.lines.len().max(1),
            })
            .sum()
    }
}

/// A value split into the exact lines this list will draw. Simulator/device builds use live glyph
/// advances; host tests, which deliberately do not link SDL_ttf, use a conservative character
/// budget. Both paths wrap rather than elide and split even an oversized opaque word, so no suffix
/// can disappear outside the value frame.
///
/// **It is shared by the measure and the paint, and that is the whole point.** The measure existed
/// alone until 2026-08-26 while `draw` emitted ONE `Label` per field and then advanced y by the
/// measured line COUNT — so any value long enough to wrap left a blank band the height of the lines
/// nobody drew, and pushed every row below it down until the last ones fell outside the panel
/// entirely, over the transport. Both halves of that were visible on screen and neither was visible
/// to a test, because the two rules were never compared.
pub fn value_lines(value: &str, width: f32) -> Vec<String> {
    diagnostic_lines(value, width - FIELD_KEY_W - theme::space::SM, false)
}

/// Full-width diagnostic prose, using the same no-elision wrapping as field values. The owner
/// caches these lines with its sampled data and uses their count to position every later block.
/// `width` is the actual text width, with no field-key gutter; `bold` matches the painted face.
pub(crate) fn diagnostic_lines(value: &str, width: f32, bold: bool) -> Vec<String> {
    let value_w = width.max(1.0);
    #[cfg(test)]
    let _ = bold;
    // Once SDL_ttf is live, use the exact same glyph metrics the draw path advances by.  Host
    // tests have no text runtime (`text_width` returns 0), so they fall back to a deliberately
    // conservative character budget.  Both paths preserve every character; neither elides.
    // `value_lines` is called from `Field::new`, which the diagnostics module runs while building
    // its 2 Hz snapshot — off the draw path entirely, so there is no `Cx`/`DrawFrame` in scope to
    // thread a real `Measure` from. `TtfMeasure` wraps the identical `text_width` this closure
    // called directly before, so the measured widths are unchanged.
    #[cfg(not(test))]
    let measure = |s: &str| {
        use crate::ui::machine::Measure;
        CString::new(s)
            .ok()
            .map(|c| crate::text::TtfMeasure.width(&c, FIELD_VAL_SZ, bold))
            .filter(|w| *w > 0.0)
    };
    // The library unit-test target deliberately does not link SDL_ttf.  Its conservative fallback
    // still proves that no byte is elided or dropped; simulator/device runs exercise exact glyph
    // advances once the live text runtime is present.
    #[cfg(test)]
    let measure = |_s: &str| -> Option<f32> { None };
    if measure(value).is_some() {
        let mut out: Vec<String> = Vec::new();
        for word in value.split_whitespace() {
            let joined = out.last().map(|line| format!("{line} {word}"));
            if joined
                .as_deref()
                .and_then(measure)
                .is_some_and(|w| w <= value_w)
            {
                let line = out.last_mut().expect("joined implies a line");
                line.push(' ');
                line.push_str(word);
                continue;
            }
            if measure(word).is_some_and(|w| w <= value_w) {
                out.push(word.to_string());
                continue;
            }
            // A long opaque token is still support evidence.  Split it on character boundaries
            // instead of cutting or ellipsising its suffix.
            let mut part = String::new();
            for ch in word.chars() {
                let mut candidate = part.clone();
                candidate.push(ch);
                if !part.is_empty() && measure(&candidate).is_some_and(|w| w > value_w) {
                    out.push(std::mem::take(&mut part));
                }
                part.push(ch);
            }
            if !part.is_empty() {
                out.push(part);
            }
        }
        return out;
    }

    let budget = (value_w / VAL_AVG_ADVANCE).max(1.0).floor() as usize;
    let mut out: Vec<String> = Vec::new();
    for word in value.split_whitespace() {
        let word_len = word.chars().count();
        if word_len > budget {
            // The normal formatter emits bounded words, but keeping this total makes FieldList safe
            // for an unexpected codec/tag as well.  Do not let one opaque token bypass wrapping.
            let chars: Vec<char> = word.chars().collect();
            for chunk in chars.chunks(budget) {
                out.push(chunk.iter().collect());
            }
            continue;
        }
        match out.last_mut() {
            // `+ 1` for the space this word would be joined with.
            Some(line) if line.chars().count() + 1 + word.chars().count() <= budget => {
                line.push(' ');
                line.push_str(word);
            }
            _ => out.push(word.to_string()),
        }
    }
    out
}

/// Conservative mean glyph advance at [`FIELD_VAL_SZ`], for [`value_lines`]' character budget. It
/// tracks the value size and nothing else: 15.0 was measured for `size::BODY` 28, and the dense
/// 20px diagnostic face keeps the same conservative ratio.
const VAL_AVG_ADVANCE: f32 = 11.0;

impl View for FieldList<'_> {
    fn draw(&self, _e: &Env, p: Painter) {
        let vx = self.frame.x + FIELD_KEY_W + theme::space::SM;
        let vw = (self.frame.w - FIELD_KEY_W - theme::space::SM).max(0.0);
        let mut y = self.frame.y;
        for f in self.fields.iter() {
            match &f.val {
                // a section heading spans the whole width and carries no value
                None => {
                    // A heading differs from a key by POSITION (full width, left-aligned, where a
                    // key is right-aligned into its gutter) and by weight — not by a separate size.
                    if let Ok(cs) = CString::new(f.key) {
                        Label::new(cs.as_ptr(), FIELD_VAL_SZ, theme::TEXT_SECONDARY)
                            .bold()
                            .draw(p, Rect::new(self.frame.x, y, self.frame.w, FIELD_ROW_H));
                    }
                }
                Some(_) => {
                    if let Ok(cs) = CString::new(f.key) {
                        Label::new(cs.as_ptr(), FIELD_VAL_SZ, theme::TEXT_TERTIARY)
                            .h(HAlign::Right)
                            .draw(p, Rect::new(self.frame.x, y, FIELD_KEY_W, FIELD_ROW_H));
                    }
                    let ink = if f.tone == Tone::Fault {
                        theme::DANGER
                    } else {
                        theme::TEXT_PRIMARY
                    };
                    // WRAP, never elide: this read-out is support evidence, and a hidden suffix
                    // can be the exact fact the photograph was taken to capture. Every line the
                    // measure reserved is drawn — see `value_lines`.
                    for (n, line) in f.lines.iter().enumerate() {
                        if let Ok(cs) = CString::new(line.as_str()) {
                            let mut l = Label::new(cs.as_ptr(), FIELD_VAL_SZ, ink);
                            if f.tone == Tone::Fault {
                                l = l.bold();
                            }
                            l.draw(
                                p,
                                Rect::new(vx, y + n as f32 * FIELD_ROW_H, vw, FIELD_ROW_H),
                            );
                        }
                    }
                }
            }
            y += match &f.val {
                None => FIELD_ROW_H,
                Some(_) => f.lines.len().max(1) as f32 * FIELD_ROW_H,
            };
        }
    }
}

// ---- TabPill: a rounded pill with a centered label. Focused = light pill + dark ink; idle =
// faint fill + dim ink. `TabPill::width_measured` sizes it from glyph advances — NOT `Button::pill_w`, which
// budgets a Button's icon box and air. ----
/// How a `TabPill` reads. The player Info/Chapters tabs are always-filled buttons; the detail season
/// tabs are a segmented control with two *independent* states — a **selected** segment (the active
/// one, whose content shows) and a **highlighted** one (where the remote focus is).
#[derive(Clone, Copy)]
enum TabStyle {
    /// Always a pill — focused → ACCENT, selected → quiet tint, idle → the ground's dark face
    /// (player Info/Chapters).
    Button,
    /// segmented control (detail season tabs): the focused segment is a bright ACCENT pill; the
    /// selected segment gets a subtle pill while focus is elsewhere; the rest are plain dim text.
    Segment { selected: bool },
}

/// The quiet annotation a [`TabPill`] can carry after its label — the detail page's season tabs use
/// it for "you have watched everything behind this tab". It is deliberately subordinate to the
/// label: it stands one type rung down and a step of alpha under the label's own ink, so a tab
/// still reads as its name first and its state second.
///
/// It carried an episode COUNT too, and no longer does (owner call, 2026-07-29: *"I don't like
/// unwatched episodes count in season tab selector. I think it's ok to leave just marks that we
/// watched."*). A count is filing data the season's own episode row already answers by simply
/// existing, and it made every tab wider for a number nobody was reading. The tick is the one fact
/// a tab strip can state that its content cannot: which seasons are behind you.
#[derive(Clone, Copy, Default)]
pub enum TabNote {
    #[default]
    None,
    /// everything behind this tab is watched — a small tick after the label.
    Done,
}

/// Type rung the trailing note is measured against: one below the label, at the couch legibility
/// floor. The tick is a glyph rather than text, but it stands in the same band a label at this rung
/// would, so the note reads as a peer of the name it follows.
const NOTE_SZ: c_int = theme::size::CAPTION;
/// Label → note air inside the pill.
const NOTE_GAP: f32 = theme::space::SM;
/// The watched tick stands as tall as the note's own rung.
const NOTE_TICK_D: f32 = NOTE_SZ as f32;
/// The note's ink is the pill's own ink one alpha step down — de-emphasis without a second colour
/// role, so it stays legible in every one of [`TabStyle`]'s ink states (including the already-dim
/// unselected segment) while never competing with the label.
const NOTE_INK_A: f32 = 0.75;

/// The three inks a strip inks its pills with, in the order selection and focus compose them.
/// The DEFAULT trio is the app's design-system one; [`StripInks::MOCKUP`] is the supplied
/// mockup's own, which the shared top bar wears because the owner holds that bar against the
/// reference. A strip passes its trio down, so the two rows cannot borrow each other's inks.
#[derive(Clone, Copy)]
pub(crate) struct StripInks {
    pub idle: [f32; 4],
    pub selected: [f32; 4],
    pub focused: [f32; 4],
}

impl StripInks {
    pub(crate) const DEFAULT: Self = Self {
        idle: theme::TEXT_READING,
        selected: theme::TEXT_PRIMARY,
        focused: theme::ACCENT_INK,
    };
    /// `#mainnav button` idle `--muted`, `.current` `--text-hi`, `.is-focused` `#2a160c`.
    pub(crate) const MOCKUP: Self = Self {
        idle: theme::CHROME_MUTED,
        selected: theme::CHROME_INK_ON_LIT,
        focused: theme::CHROME_INK_ON_LIT,
    };
    /// The pill's ink at mixes `(focus, selected)`.
    ///
    /// **`cross`, not `mix`** — and that was the bug behind a bar whose current tab kept the idle
    /// grey. `theme::mix` deliberately keeps the FIRST colour's alpha ("a tint has one opacity and
    /// two hues"), and these three roles have three different ones: `--muted` is white at .55,
    /// `--text-hi` is white, and the focused ink is opaque. Mixing toward the selected role with
    /// `mix` therefore moved the hue and left the opacity at .55, so `ACTIVO`-white arrived on screen
    /// as the same grey it was supposed to leave. A cross-fade between two ROLES is exactly what
    /// `theme::cross` is documented for.
    fn ink(self, focus: f32, selected: f32) -> [f32; 4] {
        theme::cross(
            theme::cross(self.idle, self.selected, selected.clamp(0.0, 1.0)),
            self.focused,
            focus.clamp(0.0, 1.0),
        )
    }
}


// ---- TabPill: a rounded pill with a centered label, in one of two state models (TabStyle). ----
pub struct TabPill {
    pub frame: Rect,
    pub label: *const c_char,
    pub sz: c_int,
    pub focused: bool,
    /// A standalone tab can name the open panel while that panel owns actionable focus.
    selected: bool,
    /// The pointer is over it while focus is elsewhere — see [`TransportButton::pointed`].
    pointed: bool,
    style: TabStyle,
    note: TabNote,
    /// see [`TabPill::plated`]
    plated: bool,
    /// see [`TabPill::mix`] — `None` = this pill owns its own state fill (the boolean model).
    mix: Option<(f32, f32)>,
    /// see [`TabPill::ground`] — reaches [`TabStyle::Button`] and nothing else.
    ground: ControlGround,
    /// The face the label is measured and drawn in. The shared top bar's labels are the mockup's
    /// Manrope 600 ([`crate::text::FontRole::InterfaceMedium`]); every other strip keeps the
    /// interface regular the rest of the app draws in.
    role: crate::text::FontRole,
    inks: StripInks,
    /// Paint this pill's label one glyph at a time at its KERNED origins — see
    /// [`TabPill::draw_kerned`]. Set by the shared top bar, whose row is laid out from the same
    /// kerned advances the reference uses.
    kerned: bool,
    /// When set the pill is a MARK: the icon stands centred in it and no label is painted. The
    /// library toolbar's controls (sort, favorites, view) are icon-only pills.
    icon: Option<crate::ui::icons::Icon>,
}
impl TabPill {
    /// Width from the actual bold glyph advances, shared by paint and hit geometry.
    pub(crate) fn width_measured(label: &str, sz: c_int, measure: &dyn crate::ui::machine::Measure) -> f32 {
        measure.width_str(label, sz, true) + 44.0
    }
    pub fn new(label: *const c_char, sz: c_int, frame: Rect) -> Self {
        Self {
            frame,
            label,
            sz,
            focused: false,
            selected: false,
            pointed: false,
            style: TabStyle::Button,
            note: TabNote::None,
            plated: false,
            mix: None,
            ground: ControlGround::Keyed,
            role: crate::text::FontRole::Interface,
            inks: StripInks::DEFAULT,
            kerned: false,
            icon: None,
        }
    }
    /// Draw `icon` centred in place of the label (an icon-only pill).
    pub fn icon(mut self, icon: crate::ui::icons::Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn focused(mut self, f: bool) -> Self {
        self.focused = f;
        self
    }
    /// Mark a standalone pill as pointed at, with no focus change.
    pub(crate) fn pointed(mut self, on: bool) -> Self {
        self.pointed = on;
        self
    }
    /// Keep the active standalone tab visible without borrowing its input-focus treatment.
    pub(crate) fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    /// Stand a STANDALONE pill ([`TabStyle::Button`]) on a named [`ControlGround`] — the player
    /// HUD's Info/Chapters, which is that style's only caller and stands on the video plane.
    ///
    /// It reaches no other style, and the omission is the argument: a SEGMENT is a tab inside a
    /// row, inked by its strip's travelling capsules and standing on that row's own ground (the
    /// tab-bar track, or the detail page's controlled one). Neither is video, and a segment has no
    /// control face to swap.
    pub fn ground(mut self, g: ControlGround) -> Self {
        self.ground = g;
        self
    }
    /// switch to the segmented-control look (detail season tabs); `selected` = the active segment.
    /// Give every segment its own faint plate, and the selected one a stronger plate
    /// (`Details Screen.dc.html`'s season tabs). **Opt-in**, because the TOP tab row draws its segments
    /// inside the tab-bar TRACK — that track already is the ground, and plating there would stack two.
    /// The detail page's season tabs have no track, so without this an unselected season was bare text
    /// with no indication it could be pressed.
    pub fn plated(mut self) -> Self {
        self.plated = true;
        self
    }
    /// The BOOLEAN segmented model. It has **no caller today**: both of the app's segmented rows —
    /// the shared top tab bar and the detail season tabs — are [`TabStrip`]s now, and a strip inks its
    /// pills through [`mix`](Self::mix) so the highlight can travel between them. It is kept, with its
    /// four arms below, because it is the right answer for a segmented control that is NOT in a strip
    /// (nothing there to travel), and because deleting it would take [`TabStyle::Segment`] with it and
    /// leave a one-variant enum. Do not reach for it inside a strip: two pills would each paint their
    /// own fill and the capsules would have nothing left to do.
    pub fn segment(mut self, selected: bool) -> Self {
        self.style = TabStyle::Segment { selected };
        self
    }
    /// Strip-driven ink: `focus`/`selected` as 0..1 **mixes** rather than booleans, because the fills
    /// they used to imply are now travelling capsules the STRIP draws ([`TabStrip`]). A mixed pill
    /// paints no state fill of its own — only a plated strip's idle ground, which is a constant per
    /// pill and not a state (and which retires as the opaque focus capsule arrives under it, so the
    /// composite at full focus is exactly the `ACCENT` it always was).
    ///
    /// Leave it unset for a STANDALONE pill — [`TabStyle::Button`], the player HUD's Info/Chapters —
    /// which owns its fill and has no strip to travel in; those keep the boolean model verbatim.
    pub fn mix(mut self, focus: f32, selected: f32) -> Self {
        self.mix = Some((focus, selected));
        self
    }
    /// The ink a strip-driven pill wears at mixes `(focus, selected)` — `TEXT_TERTIARY` →
    /// `TEXT_PRIMARY` as the selection capsule arrives, then all the way to `ACCENT_INK` as the focus
    /// capsule covers it. Nested in that order because focus OUTRANKS selection, which is the order
    /// the boolean arms below are written in.
    ///
    /// Pure and split out of the draw so the states no STILL capture can catch — the mid-travel ones,
    /// where a partly covered pill is inking its whole label — are an executable contract rather than
    /// an eyeball. It is linear in coverage on purpose: [`cap_cover`] is the one rule both the fill
    /// and the ink read, so they cannot disagree about where the capsule is. If a device capture ever
    /// says the labels "dim when I move", shaping this one call (`focus.powi(2)`, a smoothstep) is the
    /// whole fix — but do it HERE, not with a second spring, or the ink starts leading the fill.
    pub(crate) fn mixed_ink(focus: f32, selected: f32) -> [f32; 4] {
        StripInks::DEFAULT.ink(focus, selected)
    }
    /// [`mixed_ink`](Self::mixed_ink) in a named trio (the shared top bar's mockup inks).
    pub(crate) fn mixed_ink_with(inks: StripInks, focus: f32, selected: f32) -> [f32; 4] {
        inks.ink(focus, selected)
    }
    /// The old body, kept as the expression the two wrappers above share.
    #[allow(dead_code)]
    fn mixed_ink_body(focus: f32, selected: f32) -> [f32; 4] {
        // **The idle ink is `TEXT_READING`, one rung brighter than the `TEXT_TERTIARY` this row wore
        // for most of its life, and it is what pays for the whole material.** The scrim is solved so
        // this ink clears [`TRACK_INK_CONTRAST`]: a muted grey needs .61 of black over the Office
        // hero and .56 over a cyan sky, which is a band laid across the picture, while this one needs
        // the floor for both. The row is louder for it — idle and selected are now two rungs apart
        // rather than the full span — and the plate carries the difference, which is what the
        // reference does too.
        theme::mix(
            theme::mix(
                theme::TEXT_READING,
                theme::TEXT_PRIMARY,
                selected.clamp(0.0, 1.0),
            ),
            theme::ACCENT_INK,
            focus.clamp(0.0, 1.0),
        )
    }
    /// Draw and measure this pill's label in an explicit face — the top bar's mockup 600.
    pub(crate) fn role(mut self, role: crate::text::FontRole) -> Self {
        self.role = role;
        self
    }
    /// Paint the label glyph by glyph at its kerned origins ([`Self::draw_kerned`]).
    pub(crate) fn kerned(mut self, on: bool) -> Self {
        self.kerned = on;
        self
    }
    /// Ink this pill through a named trio rather than the design system's own.
    pub(crate) fn inks(mut self, inks: StripInks) -> Self {
        self.inks = inks;
        self
    }
    /// attach a trailing [`TabNote`] (the watched tick).
    pub fn note(mut self, note: TabNote) -> Self {
        self.note = note;
        self
    }
    /// What the note adds to a pill's CONTENT width, gap included (0 for [`TabNote::None`]). The
    /// caller lays its tab strip out with this, so pill widths, the strip's x-advance and the note
    /// itself can never disagree about how wide a tab is.
    pub fn note_w(note: TabNote) -> f32 {
        match note {
            TabNote::None => 0.0,
            TabNote::Done => NOTE_GAP + NOTE_TICK_D,
        }
    }
    /// The pill's `(fill, ink, weight 0..1)` for its current state, with no painter in it — so
    /// both state models, and the GROUND the standalone pill answers to, can be graded on the host.
    ///
    /// Two state models, and the strip-driven one lerps between exactly
    /// the same three ink roles the boolean match picks from, so a mixed pill at 0/1 is the old
    /// look to the bit (see `the_ink_a_pill_wears_is_exactly_the_capsule_over_it`).
    ///
    /// Boolean model: a highlighted (focused) tab is a bright ACCENT pill; a selected-but-
    /// unfocused segment is a subtle pill; a plain segment is dim text with no pill at all.
    /// Legibility over art is the CONTAINER's job (the tab-bar track in `draw_tab_row`), not
    /// the segment's — the detail season tabs use this element bare on a controlled ground.
    fn face(&self) -> (Option<[f32; 4]>, [f32; 4], f32) {
        match self.mix {
            Some((fm, sm)) => {
                let (fm, sm) = (fm.clamp(0.0, 1.0), sm.clamp(0.0, 1.0));
                let ink = self.inks.ink(fm, sm);
                // The plated strip's idle ground stays the PILL's, because it is a constant per pill
                // rather than a state — but it must not lie on top of the OPAQUE focus capsule the
                // strip drew under it (0.08 of white over `ACCENT` is a ~2/255 lift and a bright rim
                // exactly where the capsule is brightest), so it retires as that capsule arrives. The
                // SELECTION capsule needs no such treatment: two whites composite to `a + b − ab`
                // whichever way round they are stacked, which is how `TAB_PLATE_SELECTED_OVER` lands
                // back on `TAB_PLATE_SELECTED`'s .20 from underneath.
                let plate_a = theme::TAB_PLATE_IDLE[3] * (1.0 - fm);
                let fill = (self.plated && plate_a > 0.002)
                    .then(|| theme::with_a(theme::TAB_PLATE_IDLE, plate_a));
                (fill, ink, sm.max(fm))
            }
            None => match self.style {
                // Focus is the accent ring [`control_rim`] draws; the face stays at rest (#629), so
                // an ON toggle still says so while the remote is on it.
                TabStyle::Button if self.focused && !self.selected => {
                    (Some(self.ground.idle_fill()), theme::TEXT_PRIMARY, 1.0)
                }
                TabStyle::Button if self.selected && self.ground == ControlGround::Unkeyed => {
                    // Over video the selected tab keeps the quiet plated tint: accent ink on a
                    // film would be the one coloured word over a moving picture.
                    (Some(theme::TAB_PLATE_SELECTED), theme::TEXT_PRIMARY, 1.0)
                }
                TabStyle::Button if self.selected => {
                    // An ON toggle (Favoritos) keeps the idle plate and says so in the accent's
                    // ink (2026-12-14): the same "active value" mark a filter chip uses, so a
                    // filled violet pill never has to mean both "on" and "focused".
                    (Some(self.ground.idle_fill()), theme::accent_text(), 1.0)
                }
                // The standalone pill is a CONTROL FACE, so its idle fill is the one the GROUND
                // supplies — the light film over video, the dark plate on a page. See
                // [`ControlGround`], and the rim it is drawn with below.
                TabStyle::Button => (Some(self.ground.idle_fill()), theme::CONTROL_IDLE_INK, 1.0),
                TabStyle::Segment { .. } if self.focused => {
                    (Some(theme::FOCUS_PLATE), theme::TEXT_PRIMARY, 1.0)
                }
                TabStyle::Segment { selected: true } if self.plated => {
                    (Some(theme::TAB_PLATE_SELECTED), theme::TEXT_PRIMARY, 1.0)
                }
                TabStyle::Segment { .. } if self.plated => {
                    (Some(theme::TAB_PLATE_IDLE), theme::TEXT_TERTIARY, 0.0)
                }
                TabStyle::Segment { selected: true } => {
                    (Some(theme::OVERLAY_FOCUS_PILL), theme::TEXT_PRIMARY, 1.0)
                }
                // `TEXT_TERTIARY` and not the standing track's brighter `TEXT_READING`, on purpose:
                // this arm draws on a CONTROLLED ground (the detail page's season row) where nothing
                // is solved, so the muted idle ink costs nothing and is the design-system default.
                // See `a_settled_mixed_pill_is_the_boolean_look_it_replaced`.
                TabStyle::Segment { .. } => (None, theme::TEXT_TERTIARY, 0.0),
            },
        }
    }
}
impl TabPill {
    /// **The label, painted one glyph at a time at its KERNED origins.**
    ///
    /// The reference is a browser: it lays a run out with the font's kerned metric and puts each
    /// glyph on a whole pixel. SDL_ttf advances a whole STRING by the unkerned metric and snaps each
    /// glyph, which inside a pill laid out from the kerned width pulled the run ~1.6px wide and put
    /// every gap a pixel off (`Favoritos`/`Buscar` measured +3px of ink against the reference).
    /// Splitting the run — each glyph its own one-glyph run, at the offset [`crate::kern::glyphs`]
    /// gives — makes the painting agree with the box it stands in.
    ///
    /// `None` when the face cannot draw every character of the string (a script that needs the
    /// Inter/CJK fallback): then the rasterizer's own shaping is the only correct one, and the
    /// caller draws the run whole.
    fn draw_kerned(&self, p: Painter, ink: [f32; 4], bold: bool, frame: Rect) -> Option<f32> {
        if self.label.is_null() {
            return None;
        }
        let text = unsafe { std::ffi::CStr::from_ptr(self.label) }.to_str().ok()?;
        let (total, glyphs) = crate::kern::glyphs(self.role, text, self.sz)?;
        let x0 = frame.x + (frame.w - total) * 0.5;
        for g in glyphs {
            let bytes = text.as_bytes().get(g.at..g.at + g.len)?;
            // One UTF-8 scalar at most; the buffer is the C string the painter needs, alive for
            // the length of this call and never handed anywhere that outlives it.
            let mut buf = [0u8; 8];
            if bytes.len() >= buf.len() {
                return None;
            }
            buf.get_mut(..bytes.len())?.copy_from_slice(bytes);
            let mut lab = Label::new(buf.as_ptr() as *const c_char, self.sz, ink)
                .face(self.role)
                .h(HAlign::Left)
                .v(VAlign::Middle);
            if bold {
                lab = lab.bold();
            }
            lab.draw(p, Rect::new(x0 + g.dx, frame.y, frame.w, frame.h));
        }
        Some(total)
    }
}
impl View for TabPill {
    fn draw(&self, _e: &Env, p: Painter) {
        let pointed = self.pointed && !self.focused;
        let r = if pointed { self.frame.scaled(theme::DISC_FOCUS_SCALE) } else { self.frame };
        let (fill, ink, bold_mix) = self.face();
        if let Some(bg) = fill {
            let rad = r.h * 0.5;
            if matches!(self.style, TabStyle::Button) {
                let r = face_box(r);
                let rad = r.h * 0.5;
                if self.focused {
                    control_cast(p, r, rad);
                }
                // A STANDALONE pill is one of the app's control faces — the same object as the
                // transport disc beside it on the HUD — so it wears the same edge, [`control_rim`],
                // rather than a bare fill. That is not cosmetic on the unkeyed ground: the idle face
                // there is a 10% film, and the rim is the only thing separating it from what it
                // stands on. A SEGMENT keeps the bare fill: its edge is its strip's business.
                control_rim(p, r, rad, bg, bg, self.focused || pointed, self.ground);
            } else {
                p.rrect(r, rad, rad, bg);
            }
        }
        if let Some(icon) = self.icon {
            let d = (r.h * 0.5).min(TAB_ICON_D);
            crate::ui::icons::draw(
                p,
                icon,
                Rect::new(r.x + (r.w - d) * 0.5, r.y + (r.h - d) * 0.5, d, d),
                ink,
            );
            return;
        }
        // The label centres in the pill MINUS the note group, so a tab carrying a note keeps
        // label+note centred as one unit rather than shoving the label off-centre. The note then
        // hugs the label's own PAINTED right edge (the width `Label::draw` hands back), which is
        // why this needs no knowledge of the caller's pill padding.
        //
        // Painted, deliberately, not the width the caller measured: a strip that sizes its tabs
        // with the BOLD label (as the season tabs and `draw_tab_row` both do, so an advance can't
        // move with focus) paints a NON-bold label a couple of px narrower. Anchoring off the
        // caller's number instead would pin the note while the label's right edge slid under it,
        // i.e. it would trade a constant label→note gap for a variable one. The gap is the
        // relationship the eye reads here; the few px of slack left inside the pill's own padding
        // on an unbolded tab is the same slack the label alone already had. The one exception is the
        // crossfade below, which has two painted widths and so no single answer — it falls back to
        // the caller's own bold advance rather than letting the tick slide as the weights swap.
        let nw = Self::note_w(self.note);
        let frame = Rect::new(r.x, r.y, r.w - nw, r.h);
        let run = |p: Painter, bold: bool| {
            if self.kerned {
                if let Some(w) = self.draw_kerned(p, ink, bold, frame) {
                    return w;
                }
            }
            let mut lab = Label::new(self.label, self.sz, ink).h(HAlign::Center).face(self.role);
            if bold {
                lab = lab.bold();
            }
            lab.draw(p, frame)
        };
        // WEIGHT crossfades; it does not tween. A bold run and a regular run are two rasterizations
        // — the same reason `theme.rs`'s size ladder says a SIZE is crossfaded rather than animated,
        // and the way `detail.rs` spells its hero → compact title. (`person.rs`'s band condense was
        // the other worked example until that band stopped condensing.) Two draws happen only while a capsule is
        // genuinely mid-travel over THIS pill: at most two pills, for ~200 ms. Both boolean states
        // land squarely in the single-draw branches, so nothing that exists today pays for this.
        let lw = if bold_mix > 0.98 {
            run(p, true)
        } else if bold_mix < 0.02 {
            run(p, false)
        } else {
            run(p.alpha(1.0 - bold_mix), false);
            run(p.alpha(bold_mix), true);
            // `TabPill` draws through the generic retui `View::draw(&self, env: &Env, p: Painter)`
            // — no `Measure` parameter, and that trait is the whole retained-leaf contract, not
            // something this lane's scope covers reshaping. `TtfMeasure` wraps the identical
            // `text_width` this line called directly.
            {
                use crate::ui::machine::Measure as _;
                LegacyMeasure.width_role(
                    unsafe { std::ffi::CStr::from_ptr(self.label) },
                    self.sz,
                    true,
                    self.role,
                )
            }
        };
        let nx = r.x + (r.w - nw) * 0.5 + lw * 0.5 + NOTE_GAP;
        let note_ink = theme::with_a(ink, NOTE_INK_A);
        match self.note {
            TabNote::None => {}
            TabNote::Done => {
                let d = NOTE_TICK_D;
                crate::ui::icons::draw(
                    p,
                    crate::ui::icons::Icon::Check,
                    Rect::new(nx, r.y + (r.h - d) * 0.5, d, d),
                    note_ink,
                );
            }
        }
    }
}

// ---- Tab strip MOTION: the travelling capsules. ----
// A `TabPill` is a retui LEAF: it has no idea its neighbours exist, so it structurally cannot
// animate *between* pills — which is why the selection used to vanish from one pill and reappear on
// the next in a single frame. The highlight is therefore hoisted out of the pill and into the STRIP,
// which knows every pill's span and can carry one fill from one to another. The pill keeps only its
// label, its constant ground, and the ink it derives from how covered it is.
//
// Shared by the top tab bar (`draw_tab_row`) and the detail page's season tabs, per the owner
// directive recorded above [`TAB_PILL_H`]: the two rows are ONE control, and one control has one
// motion. The stiffnesses below are matched to springs that already exist rather than invented.

/// Stiffness of a tab strip's travelling capsules. Deliberately IDENTICAL to [`K_TAB_SCROLL`]: the
/// capsule rides *inside* the strip it marks, and a highlight that settles at a different rate from
/// the row under it reads as two objects instead of one control. (The detail season row springs its
/// own scroll at the same 240 — the directive above [`TAB_PILL_H`] covers their motion too.)
const K_TAB_CAP: f32 = K_TAB_SCROLL;
/// Stiffness of a capsule's ALPHA — the app's shared appear spring
/// ([`crate::ui::popover::K_APPEAR`]), because entering or leaving a row is a FADE, not a journey.
const K_TAB_CAP_A: f32 = crate::ui::popover::K_APPEAR;
/// Below this alpha a capsule is not on screen, so it LANDS on its next pill instead of gliding to
/// it (see [`Capsule::step`]). 0.02 is picked to be *invisibly* small rather than merely small: the
/// faintest capsule is [`theme::OVERLAY_FOCUS_PILL`] at .14, so at this alpha it composites to
/// .0028 of white — under one display code on the panel's 8-bit framebuffer — and a jump there
/// cannot be seen however far it travels.
const CAP_LAND_A: f32 = 0.02;

/// How much of pill `pill` (content-space `(x, w)`) a capsule spanning `cap` covers, 0..1 — a 1-D
/// [`Rect::intersect`]. This is the ONE rule a pill's ink is derived from, so the ink can never
/// disagree with the fill sliding under it: a dark label left behind on a pill the capsule has
/// already left is unreadable, and that is exactly what a separate per-pill ink spring would
/// produce. A zero-width pill covers nothing (and, more to the point, does not divide by zero).
fn cap_cover(pill: (f32, f32), cap: (f32, f32)) -> f32 {
    if pill.1 <= 0.0 {
        return 0.0;
    }
    let lo = pill.0.max(cap.0);
    let hi = (pill.0 + pill.1).min(cap.0 + cap.1);
    ((hi - lo) / pill.1).clamp(0.0, 1.0)
}

/// A tab highlight that TRAVELS between pills instead of being repainted onto a new one. Two springs
/// for its content-space geometry — left edge AND width, so a wide pill *morphs* into a narrow one
/// rather than teleporting — plus one for alpha, which is how it enters and leaves a row without
/// streaking across the strip from wherever it was last parked.
#[derive(Clone, Copy)]
pub(crate) struct Capsule {
    x: Spring,
    w: Spring,
    a: Spring,
    /// The pill index this capsule is bound to, or -1 for "nothing to mark". Tracked so a capsule
    /// that has never been placed can tell that apart from one resting at content x = 0 (which is a
    /// real position: it is pill 0).
    at: i32,
}

impl Capsule {
    pub(crate) const fn new() -> Self {
        Capsule {
            x: Spring::at(0.0),
            w: Spring::at(0.0),
            a: Spring::at(0.0),
            at: -1,
        }
    }
    /// One frame toward pill `i`'s content-space `(x, w)`. `None` = nothing to mark (focus left the
    /// row, or the index went stale after a section refetch): HOLD the position and fade out, so
    /// focus leaving and returning to the SAME pill is a fade, not a round trip.
    ///
    /// A capsule that is not on screen ([`CAP_LAND_A`]) LANDS rather than glides. Without this, the
    /// first frame of the Library screen — and every return of focus to the row — would start with a
    /// bright capsule flying in from the pill the user was on two screens ago.
    ///
    /// `land` forces that on every move, for a mark whose job is to say WHICH and not to draw a path
    /// between two answers — see [`SelMark::Lands`].
    fn step(&mut self, target: Option<(usize, (f32, f32))>, land: bool, dt: f32) {
        match target {
            Some((i, (x, w))) => {
                if land || self.at < 0 || self.a.pos < CAP_LAND_A {
                    self.x.jump(x);
                    self.w.jump(w);
                }
                self.at = i as i32;
                self.x.step(x, K_TAB_CAP, dt);
                self.w.step(w, K_TAB_CAP, dt);
                self.a.step(1.0, K_TAB_CAP_A, dt);
            }
            None => {
                self.at = -1;
                self.a.step(0.0, K_TAB_CAP_A, dt);
            }
        }
    }
    /// Content-space `(x, w)` as drawn this frame.
    #[inline]
    fn span(&self) -> (f32, f32) {
        (self.x.pos, self.w.pos)
    }
    #[inline]
    fn alpha(&self) -> f32 {
        self.a.pos.clamp(0.0, 1.0)
    }
    /// How strongly pill `pill` is wearing this capsule right now — coverage × alpha.
    #[inline]
    fn mix(&self, pill: (f32, f32)) -> f32 {
        self.alpha() * cap_cover(pill, self.span())
    }
}

// ---- a strip's PILL GEOMETRY, shared by every strip a [`TabStrip`] drives ---------------------
//
// **These lived in `ui/detail.rs`, private to the season strip, until the Library grew a strip of
// its own.** `TabStrip` and `TabPill` were already shared; the numbers that PLACE their pills were
// not, so a second consumer's only options were to import private constants or to hand-author a
// copy — and a copy is the fork the directive above [`TAB_PILL_H`] forbids, arrived at from
// underneath. One padding, one gap, one advance, one pill rect, one span function.
//
// The row HEIGHT stays the caller's, because the two strips genuinely differ there: the season
// strip stands as tall as the hero buttons beside it, and the Library's head as tall as the
// control row it heads.

/// A strip pill's padding either side of its CONTENT (`Details Screen.dc.html`'s `padding: 0 26px`,
/// up from 18). A 60px-tall pill wrapped on 18 read as a tall thin lozenge; at 26 the pill is the
/// capsule the mock draws, and it matches the Play pill's own label inset beside it.
pub(crate) const STRIP_PAD: f32 = 26.0;
/// Air BETWEEN two pills of a strip — the tight rung, for a strip of SHORT labels.
pub(crate) const STRIP_GAP: f32 = theme::space::SM;
/// …and the wide rung, for a strip whose pills carry PHRASES rather than words.
///
/// Owner call from the panel, on the Library's library row. The padding is a property of the pill and never changes; the air between two
/// of them is a property of the ROW, and at `SM` two adjacent plates carrying several words each
/// read as one long run with a seam in it rather than as two controls. The season strip keeps
/// [`STRIP_GAP`]: "Season 3" is a word and a number, and it separates cleanly at the tight rung.
pub(crate) const STRIP_GAP_WIDE: f32 = theme::space::MD;
/// Per-pill horizontal advance past the CONTENT width — derived from the two above rather than
/// spelled, so a change to the padding cannot silently change the gap (which is what 52 vs 18 used
/// to hide).
pub(crate) const STRIP_ADVANCE: f32 = 2.0 * STRIP_PAD + STRIP_GAP;

/// ONE strip pill's resolved layout: its index, content-space label x, the pill's CONTENT width
/// (the label plus whatever trailing note it carries) and the label CString.
pub(crate) struct StripLay {
    pub(crate) i: usize,
    pub(crate) x: f32,
    pub(crate) w: f32,
    pub(crate) label: CString,
}

/// A strip pill's frame: padded [`STRIP_PAD`] either side of its content, standing the full row
/// height so the pills read as one control family with whatever sits beside them. `top` is the
/// row's local y for the draw and its screen y for the hit-test; any horizontal scroll is applied
/// by the caller, which is why this takes the layout entry rather than reaching for one.
pub(crate) fn strip_pill_rect(lay: &StripLay, top: f32, h: f32) -> Rect {
    Rect::new(lay.x - STRIP_PAD, top, lay.w + 2.0 * STRIP_PAD, h)
}

/// Content-space `(x, w)` of pill `i` — **the frame, not the label inside it.** The one span
/// function a [`TabStrip`] is placed from, so a capsule can only ever come to rest exactly on a
/// pill; `TabStrip::update`'s contract is that this IS the function the caller laid out with.
pub(crate) fn strip_span(lays: &[StripLay], i: usize, h: f32) -> Option<(f32, f32)> {
    lays.get(i).map(|l| {
        let r = strip_pill_rect(l, 0.0, h);
        (r.x, r.w)
    })
}

/// **Draw a whole strip — both capsules, then every on-screen pill — through ONE scroll offset.**
///
/// This is the one draw path every [`TabStrip`] consumer uses (the detail page's season tabs and
/// the Library's library row), because the capsules and the pills
/// are two halves of one picture and must never be placed by two offsets. A retired
/// route drew them with two: its pills were laid out already scrolled while its capsules were drawn in
/// content space through an UN-translated painter, so the moment the row scrolled the focus plate
/// slid off its own label by exactly the scroll (issue 14). Here the translate is applied once and
/// both halves are drawn through it.
///
/// Pills wholly outside the screen are CULLED against the painter's own screen x (the scroll and
/// any page slide already folded in), so a long strip costs its visible pills, not its length.
/// `top` is the row's y in the painter's space; `scroll` is the strip's horizontal scroll.
pub(crate) fn draw_strip(
    p: Painter,
    strip: &TabStrip,
    lays: &[StripLay],
    top: f32,
    h: f32,
    scroll: f32,
    ground: TabGround,
) {
    let p = p.translate(-scroll, 0.0);
    strip.draw(p, top, h, ground);
    let env = Env::inert();
    for lay in lays {
        let pill = strip_pill_rect(lay, top, h);
        if !crate::ui::on_axis(pill.x + p.dx(), pill.w, crate::ui::consts::SCR_W, 0.0) {
            continue;
        }
        let (fm, sm) = strip.mixes((pill.x, pill.w));
        TabPill::new(lay.label.as_ptr(), TAB_TEXT_SZ, pill)
            .plated()
            .mix(fm, sm)
            .draw(&env, p);
    }
}

/// The same strip geometry using an owned screen's measurement capability.
///
/// **`gap` is a parameter and [`STRIP_GAP`] is its default**, not its only value. The padding is a
/// property of the PILL and is shared unconditionally; the air between two of them is a property of
/// the ROW, and the two strips want different amounts of it — a strip of two or three long library
/// names reads as one run at the season strip's 16px, where a row of short department names does
/// not. Pass [`STRIP_GAP`] to keep the shared rhythm.
///
/// A label that cannot be a `CString` (an interior NUL — never in practice) is skipped entirely:
/// not drawn, and no advance, so the gap it would have left cannot desynchronise the span function
/// from the draw.
///
/// This is the ONLY strip-layout entry point (phase 12, P8-H): a raw-`text_width` twin,
/// `strip_layout`, used to sit beside it and had acquired zero callers of its own — every caller
/// had already migrated to a threaded `Measure` — so it was deleted rather than converted.
pub(crate) fn strip_layout_measured(
    labels: impl Iterator<Item = String>,
    x0: f32,
    sz: c_int,
    gap: f32,
    measure: &dyn crate::ui::machine::Measure,
) -> Vec<StripLay> {
    strip_layout_by(labels, x0, gap, |label| measure.width(label, sz, true))
}

fn strip_layout_by(
    labels: impl Iterator<Item = String>,
    x0: f32,
    gap: f32,
    mut width: impl FnMut(&CStr) -> f32,
) -> Vec<StripLay> {
    let mut x = x0;
    let mut out = Vec::new();
    for (i, label) in labels.enumerate() {
        let Ok(lc) = CString::new(label) else { continue };
        let w = width(&lc);
        out.push(StripLay { i, x, w, label: lc });
        x += w + 2.0 * STRIP_PAD + gap;
    }
    out
}

/// The motion state of ONE tab strip: the subtle capsule marking the SELECTED tab and the bright one
/// marking the FOCUSED tab, both travelling. Two, not one, because they are independently placed —
/// on the Library screen the selected tab is the section you are browsing while focus walks the row
/// — and one capsule cannot be in two places. Held as a value, not a global: the top row keeps one
/// static instance, the detail page keeps one per `DetailView` (so a new item's strip starts clean).
#[derive(Clone, Copy)]
pub(crate) struct TabStrip {
    sel: Capsule,
    foc: Capsule,
}

/// How a strip's SELECTION plate answers a change of selection. The FOCUS capsule always travels —
/// it is the ring following your thumb, and the path between two pills is the information.
///
/// Selection is a different statement, and on one of the two strips the path is noise.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SelMark {
    /// **It travels**, as the focus capsule does: the shared top tab bar and the sources popover's
    /// segmented control, where the plate marks a page you are ON and sliding it reads as the row
    /// re-pointing itself.
    Travels,
    /// **It lands** on the newly selected pill with no path in between — the detail page's season
    /// strip (owner, 2026-08-22: the sliding grey pill "does not fit").
    ///
    /// The case is worth stating because it is the one where the travel was invisible AND ugly at
    /// the same time. Selection only ever changes here by pressing a season, and the press leaves
    /// the bright focus capsule sitting on that very pill — so the grey plate's whole journey
    /// happens UNDER an accent capsule that has already answered the question, and the only part of
    /// it anyone sees is a grey edge crawling out from behind the white one. A mark that says
    /// "this one" has nothing to gain from drawing the route it took.
    Lands,
}

/// Which of the app's two tab strips a [`TabStrip`] is drawing, and everything that differs between
/// them. One value rather than the `(plated, glass)` pair it replaces, because that pair could spell
/// a combination that does not exist — a plated strip has no track to be glass — and because the
/// focus POP belongs to exactly one of the two and now cannot be handed to the other by mistake.
///
/// The split is the design system's own (`components/chrome/TabStrip.jsx`), which gates every
/// press and transform handler it writes on `plated`.
#[derive(Clone, Copy)]
pub(crate) enum TabGround {
    /// **The shared top tab bar**, inside its own track. The pills have no ground of their own and
    /// nothing here scales: the capsule TRAVELLING under a row that encloses it is the whole focus
    /// mark, and a pill that also grew would be two answers to one question. `glass` is whether that
    /// track is drawn as the standing glass container this frame (it goes flat behind a panel and
    /// past `GLASS_TRACK_MAX`), which decides whether the selection plate wears the material's own
    /// perimeter or is a plain wash.
    Tracked { glass: bool },
    /// **The detail page's season strip**, bare on artwork with each pill laying its own ground. Its
    /// focused pill is a CONTROL FACE and wears the whole of one: the `CTRL_FOCUS_SCALE` pop and the
    /// press dip, both folded into `pop` (normally a `CtlPop<1>`'s [`scale`](CtlPop::scale), which is
    /// what puts `press::scale()` in it), plus the control rim. The selection capsule still does not
    /// scale — see [`TabStrip::draw`].
    Plated { pop: f32 },
}

impl TabStrip {
    pub(crate) const SHAPE: &'static str = "TabStrip{sel:Capsule{x:Spring{pos:f32,vel:f32},w:Spring{pos:f32,vel:f32},a:Spring{pos:f32,vel:f32},at:u32},foc:Capsule{x:Spring{pos:f32,vel:f32},w:Spring{pos:f32,vel:f32},a:Spring{pos:f32,vel:f32},at:u32}}";

    /// Held capsule geometry and velocity determine the next frame even before a new target.
    pub(crate) fn write_motion(&self, c: &mut crate::ui::machine::Canon) {
        let Self { sel, foc } = self;
        for capsule in [sel, foc] {
            let Capsule { x, w, a, at } = capsule;
            for spring in [x, w, a] { c.f32(spring.pos).f32(spring.vel); }
            c.u32(*at as u32);
        }
    }

    pub(crate) const fn new() -> Self {
        TabStrip {
            sel: Capsule::new(),
            foc: Capsule::new(),
        }
    }
    /// Step both capsules. `span(i)` resolves pill `i`'s content-space `(x, w)` and MUST be the same
    /// function the caller lays its pills out with — that is what keeps a capsule from ever landing
    /// off a pill. A negative or out-of-range index resolves to `None` (nothing to mark).
    pub(crate) fn update(
        &mut self,
        selected: c_int,
        focused: c_int,
        span: impl Fn(usize) -> Option<(f32, f32)>,
        sel: SelMark,
        dt: f32,
    ) {
        let pick = |i: c_int| -> Option<(usize, (f32, f32))> {
            let i = usize::try_from(i).ok()?;
            span(i).map(|s| (i, s))
        };
        let (sel_t, foc_t) = (pick(selected), pick(focused));
        // The focus capsule's REAL spring target, read before the step. Every other probe site
        // passes one, and it is the whole of what the diagnostic measures: with `pos` handed in as
        // its own target the overshoot and settle-frame numbers degenerate to nothing on every
        // frame, including the travelling ones the probe exists to look at. `None` means "hold
        // where you are" (see [`Capsule::step`]), so on those frames the target IS the position.
        let foc_x = foc_t.map(|(_, (x, _))| x).unwrap_or(self.foc.x.pos);
        self.sel.step(sel_t, sel == SelMark::Lands, dt);
        self.foc.step(foc_t, false, dt);
        crate::ui::anim::probe("tabstrip.foc", self.foc.x.pos, self.foc.x.vel, foc_x, dt);
    }
    /// Draw both capsules in the painter's own (already scroll-translated) CONTENT space, for a strip
    /// whose pills stand `h` tall at `top`. Selection first, focus over it — when they are on the same
    /// pill the bright one wins, exactly as the boolean match ordered its arms. [`TabGround`] says
    /// which of the two strips this is, and carries everything that differs between them.
    ///
    /// Call this BEFORE the pill loop: the capsules are the pills' ground, and a label drawn under an
    /// opaque focus capsule is a label nobody can read.
    pub(crate) fn draw(&self, p: Painter, top: f32, h: f32, ground: TabGround) {
        let plated_now = matches!(ground, TabGround::Plated { .. });
        let cap = |c: &Capsule, col: [f32; 4], rim: Option<[f32; 4]>, scale: f32, cast: bool| {
            let (x, w) = c.span();
            let a = c.alpha();
            // sub-code alpha or a sub-pixel width is nothing on screen but still a full rrect pass
            if a > 0.004 && w > 0.5 {
                // The pop + press dip, about the capsule's own centre — 1.0 for a tracked strip,
                // which never scales. The RADIUS stays keyed to the drawn height so a scaled capsule
                // is still a capsule rather than a rounded rectangle.
                // **The second comp's tab plates are rounded SQUARES, not capsules**: its
                // `#mainnav button` is a 45x39 box at `border-radius:10px` inside a 43px row, so a
                // tracked strip insets the plate 2px vertically and pins its radius. The season
                // strip (plated) keeps the capsule it has always drawn.
                let (r, rad) = if plated_now {
                    (Rect::new(x, top, w, h).scaled(scale), h * 0.5)
                } else {
                    let r = Rect::new(x, top + 2.0, w, (h - 4.0).max(1.0)).scaled(scale);
                    (r, TAB_PILL_RAD)
                };
                // The lift every other focused control face wears (`control_cast`, via
                // `Button::plate`) — owner correction, 2026-09-06: a plated strip's focused pill IS
                // a control face (this fn's own doc says so, two paragraphs down) and a control face
                // that never casts reads as a sticker pasted on the artwork rather than a pressable
                // button, exactly the defect `linked_heading::Entry` had before its own fix. Never
                // for a TRACKED pill or the selection plate — see the call sites' own comments for
                // why each of those stays flat.
                if cast {
                    control_cast(p, r, rad);
                }
                match rim {
                    // On a GLASS track the selection plate is a piece of the same material, not a
                    // white wash: its own perimeter line and its own brighter top edge, exactly as
                    // the track wears them. Without an edge a translucent plate over a translucent
                    // band has nothing to be bounded BY — it lands differently on each side of
                    // itself and reads as a smudge, which is what the first device photograph of
                    // this bar showed and what no amount of fill alpha fixes.
                    // …and the boost to the shared lamp on the side facing it, derived from the
                    // perimeter's OWN alpha rather than named: the two callers pass two different
                    // perimeters (a glass track's `GLASS_RIM`, a control face's `CARD_SHEEN`) and
                    // both want the crown at `GLASS_RIM_LIGHT`. Written as one subtraction, that is
                    // the same expression `control_rim` makes.
                    Some(rc) => p.alpha(a).rect_rimmed(
                        r,
                        rad,
                        col,
                        col,
                        rc,
                        theme::GLASS_RIM_LIGHT[3] - rc[3],
                    ),
                    None => p.alpha(a).rrect(r, rad, rad, col),
                }
            }
        };
        let plated = matches!(ground, TabGround::Plated { .. });
        // A TRACKED strip is the shared top bar, and its two capsules are the mockup's own:
        // `button.current` is a 12% --text wash, `button.is-focused` a solid --text with dark ink.
        // A PLATED strip stands bare on artwork and keeps the design system's plate story.
        // **The Litefin bar marks the ACTIVE tab in the accent** (`button.current` is a solid
        // violet pill with dark ink), where the previous comp used a 12% white wash. The focus
        // capsule stays white, so "where I am" and "where the remote is" never read as one state.
        let sel_col = if plated {
            theme::TAB_PLATE_SELECTED_OVER
        } else {
            theme::accent()
        };
        // The SELECTION capsule never scales, on either strip. It marks which season you are
        // browsing, which is a fact about the page and not about the control under your thumb — and
        // a plate that dipped with the press would say the selection had moved when it had not.
        if plated {
            cap(
                &self.sel,
                sel_col,
                None,
                1.0,
                // No cast: it marks a PAGE fact (which department you are browsing), not the
                // control under your thumb, and only the thing focus is actually on lifts off the
                // page.
                false,
            );
        } else {
            // **2026-12-14: the shared bar marks the ACTIVE tab with an accent bar under its word,
            // not a filled pill.** A violet pill read as "focused" from the couch, and when focus
            // and selection sat on the same tab one of them disappeared. The bar travels with the
            // same capsule spring the pill did, inset by the pill's own padding so it underlines
            // the word rather than the whole plate.
            let (x, w) = self.sel.span();
            let a = self.sel.alpha();
            let inset = TAB_PILL_PAD.min(w * 0.25);
            if a > 0.004 && w > 2.0 * inset + 0.5 {
                let bar_h = theme::SELECTION_UNDERLINE_H;
                let r = Rect::new(x + inset, top + h - 2.0 - bar_h - 4.0, w - 2.0 * inset, bar_h);
                p.alpha(a).rrect(r, bar_h * 0.5, bar_h * 0.5, sel_col);
            }
        }
        // The FOCUS capsule keeps its near-white fill: it is the one thing on this row that must not
        // read as a material, because the material is what everything else here is and focus has to
        // be the exception. On a TRACKED strip it wore two stops of shadow for a while — near-white
        // on a near-white LIGHT track has no separation and had to be lifted instead — and that
        // went with the light track it was drawn for: the capsule TRAVELLING under a row that
        // encloses it is already the whole focus mark, so `cast: false` below.
        //
        // On the PLATED strip it is additionally a control FACE, which the design system states in
        // one sentence (`components/chrome/TabStrip.jsx`): a season pill "sits bare on artwork and
        // provides its own ground, and because nothing encloses it its focused pill wears the
        // control face: edge-sheen, top hairline, the `--focus-scale-control` pop, and a Button's
        // press — dip on the way down, ring on release." **Owner correction, 2026-09-06: that list
        // was missing the fifth thing a control face wears, the CAST** — `Button::plate`'s own
        // `control_cast` before the fill, which is what turns a flat coloured shape sitting flush
        // against the artwork into something that reads as a pressable control lifted off it. This
        // pill sits bare on artwork exactly the way `linked_heading::Entry` sits bare on the page,
        // and it had the identical defect for the identical reason, so `cast: true` below.
        match ground {
            TabGround::Plated { pop } => {
                cap(&self.foc, theme::FOCUS_PLATE, Some(theme::FOCUS_RIM), pop, true)
            }
            // **The second comp's focused tab is the ACCENT**, not a white wash: `#mainnav
            // button.is-focused { background: var(--accent); color:#fff; transform:scale(1.07);
            // box-shadow:0 6px 24px -6px rgba(170,92,195,.6) }`. The white at 16% is the MENUS'
            // focus face (server cards, settings cards); the bar's row lights in its accent.
            TabGround::Tracked { .. } => {
                // `box-shadow: 0 6px 24px -6px rgba(170,92,195,.6)` — the comp lifts its focused
                // tab on a violet penumbra, which is what makes the plate read as sitting OVER the
                // bar rather than being a flat swatch of it.
                let (fx, fw) = self.foc.span();
                let a = self.foc.alpha();
                if a > 0.004 && fw > 0.5 {
                    let r = Rect::new(fx, top + 2.0, fw, (h - 4.0).max(1.0)).scaled(TAB_FOCUS_SCALE);
                    p.alpha(a).shadow(
                        r,
                        TAB_PILL_RAD,
                        TAB_FOCUS_GLOW_BLUR,
                        TAB_FOCUS_GLOW_DY,
                        theme::with_a(theme::TAB_FOCUS_FILL, TAB_FOCUS_GLOW_A),
                    );
                }
                cap(&self.foc, theme::FOCUS_PLATE, Some(theme::FOCUS_RIM), TAB_FOCUS_SCALE, false)
            }
        }
    }
    /// The `(focus, selected)` mixes pill `pill` (content-space `(x, w)`) should ink itself with —
    /// hand straight to [`TabPill::mix`].
    pub(crate) fn mixes(&self, pill: (f32, f32)) -> (f32, f32) {
        (self.foc.mix(pill), self.sel.mix(pill))
    }
}

// ---- The shared top tab row: profile chip leads at the margin, the global destinations
// (Home | Movies | TV Shows | Search) sit CENTERED — the tvOS tab-bar idiom. Drawn by BOTH the Home screen and the
// Library screen so they read as one global tab bar; the pill rects live here so both
// screens' pointer paths share [`tab_pill_at`]. ----
/// The global destinations: **Home, then a pill per type that HAS a favourite library, then
/// Search** — two to four of them.
///
/// Movies and TV Shows are still TYPE pills rather than server-discovered sections, so discovery,
/// failure and roster changes never REORDER navigation and a friend's tenth film library never adds
/// a stop. **What changed on 2026-09-05 is that they can be REMOVED**: the Favorite libraries
/// switch governs the strip, so a type left with no favourite draws no pill at all
/// (`browse::tab_has_favorite`). This doc said "never remove or reorder"; half of it is still the
/// deliverable and half of it is now the opposite, which is why [`Pill::Section`] carries a
/// `SecKind` — a bare index means something different once a pill can vanish.
/// The Search pill is SQUARE: 60×60, the icon's own air rather than a word's, so a mark does not
/// wear the padding a label needs (`ui_kits/tv-app/SearchScreen.jsx`). Every other pill keeps
/// [`TAB_PILL_PAD`].
/// The second comp's icon buttons are 45 wide in a 39px-tall box inside the 43px row
/// (`#mainnav button.icon-only { padding: 10px 13px }`), and that 45 is what puts the labelled
/// items where its DOM has them.
const TAB_ICON_PILL_W: f32 = 51.0;
/// Icon → label air inside a named pill, the reference's `#mainnav a { gap: 12px }`. Litefin gives
/// every destination BOTH a mark and its word, where the previous comp drew a mark alone.
const TAB_ICON_GAP: f32 = 12.0;
/// A bare mark's square pill (the library row's Back, Home and Search, 2026-12-14): the glyph and
/// the same air either side that a word gets from [`TAB_PILL_PAD`], halved, because a glyph has no
/// side bearings of its own to stand in for the rest.
const TAB_ICON_ONLY_W: f32 = TAB_ICON_D + TAB_PILL_PAD;
/// The mark inside it, at 1.15× the strip's own type rung (BODY 28 → 32) — the design system's
/// `--btn-icon-ratio`, the same ratio every icon-and-label control in the app uses.
/// The mark's own box: the comp draws a 24px viewBox at 18px inside that button (its ink measures
/// 17x15 on the capture), not the 32 the app's icon ratio would give a 60px pill.
const TAB_ICON_D: f32 = 26.0;
/// The top chrome band's y — the chip and the pills sit on it (Home and Library alike).
///
/// **Derived from the overscan safe area, not chosen.** It was a bare `44.0` until 2026-08-23, which
/// put the pills 10px and the track behind them ([`TAB_TRACK_PAD`] higher still) 18px inside the top
/// exclusion zone — on the three screens that wear this bar, i.e. exactly the "main page" LG's
/// checklist item #2 names. The band is measured from its OUTERMOST ink (the track, not the pills),
/// so the whole control clears the frame rather than only the part you press.
/// The supplied mockup's top chrome line. The owner explicitly authorized this literal mockup
/// position on 2026-11-23; page content keeps the LG safe area.
pub(crate) const TOP_BAR_Y: f32 = 28.0;
/// **The bar's own inline margin — 56px, the mockup's `#topbar { padding: 28px 56px 22px }`.**
/// It is NOT the page's [`crate::ui::consts::MARGIN_X`] (96): the reference pulls the chrome out to
/// 56 while its page copy keeps the wider gutter, and reading the page margin here put the avatar
/// 40px inboard of the reference and the clock over its own gear.
pub(crate) const CHROME_MARGIN_X: f32 = 72.0;
/// **The bar's own plate height** — the mockup's `#topbar` is 109 tall (`28 + 59 + 22`) and wears a
/// full-width `linear-gradient(180deg, rgba(19,11,7,.85), transparent)` behind everything in it, the
/// nav track included. That plate is what makes the reference's chrome read as a band over the
/// artwork rather than as three objects floating on it, and nothing in this app drew it until
/// 2026-11-25.
pub(crate) const TOP_BAR_BAND_H: f32 = 109.0;

/// **The line the bar's 46px controls stand on**, centred in the mockup's 59px content band
/// (`#topbar` is 109 tall, 28 top + 22 bottom): 28 + (59 - 46)/2. The avatar, the wordmark's box and
/// the gear all sit on it; the pills sit [`TAB_PILL_Y`] down because they live inside the track.
pub(crate) const TOP_BAR_LINE_Y: f32 = 28.0;
/// **The second comp's bar height** — `#topbar { height: 79px }`, one slab with a 1px hairline under
/// it. The first comp's 109px gradient band is gone.
pub(crate) const TOP_BAR_H: f32 = 112.0;
/// **The mockup's `#mainnav` content box, left edge** — measured off its DOM at 1920x1080
/// (`nav.x` 700.84 + 1px border + 6px padding). The reference places the row with
/// `justify-content: space-between`, so this number IS the brand group's width against the clock
/// group's; it is written down rather than re-derived because the app's two sides are measured at
/// draw and a 0.5px drift there would move the whole row.
/// The mockup's `#clock` box — 48 wide (its `21:34` at 17px/700 with tabular figures) and
/// right-aligned on the 56px margin, 18px left of the gear.
pub(crate) const CLOCK_W: f32 = 86.0;
/// `#topbar`'s right group `gap: 18px`, between the clock and the disc beside it.
pub(crate) const CLOCK_GAP: f32 = 16.0;
/// SAME element, SAME geometry as the detail season tabs (user directive): one control height
/// (the 60px circle-button CD family) and the season tabs' ±18 label padding — the two rows
/// must be indistinguishable as a control.
/// The mockup's `#mainnav button`: `padding: 11px 24px` around a 17px/600 label, i.e. 45 tall.
pub(crate) const TAB_PILL_H: f32 = 60.0;
/// The mockup's button row begins inside the track's 6px padding and 1px border.
pub(crate) const TAB_PILL_Y: f32 = 26.0;
/// The supplied mockup's own navigation type rung and control padding.
pub(crate) const TAB_TEXT_SZ: std::os::raw::c_int = 24;
/// …and the face it is set in: the mockup's `font: 600 17px Manrope`. Manrope 700 (the interface
/// bold) is a notch too heavy and ~1.5px wider per label, which walks the pill row and the track
/// that encloses it off the reference, so the 600 cut has a role of its own.
pub(crate) const TAB_TEXT_ROLE: crate::text::FontRole = crate::text::FontRole::InterfaceSub;
const TAB_PILL_PAD: f32 = 26.0;
/// UNIFORM inset from the tab-bar track to the pills inside it, on every side: the pill (r=30) and
/// the track (r=38) stay CONCENTRIC (outer radius = inner radius + gap), so an end pill's corner
/// gap reads even all the way around — 16px ends against 8px verticals looked lopsided on the
/// selected Home pill. The focused [`profile_chip_with`] wraps itself in the same inset, which is what
/// makes its capsule and this track one band.
/// 6px of `#mainnav` padding plus its 1px border: the track's outer edge sits 7px from a pill.
pub(crate) const TAB_TRACK_PAD: f32 = 6.0;
/// Whether the shared bar draws the rounded TRACK behind its destination pills at all. The owner
/// dropped it on 2026-12-16 ("quita el recuadro ese del menú, color blanco blanquecino"): the
/// reference's `rgba(255,255,255,.06)` capsule and its 1px white rim read as a faint white box
/// around the menu. `TAB_TRACK_PAD` stays 6 so the pills and the profile chip keep their place —
/// only the material is dropped, not the geometry.
pub(crate) const DRAW_TAB_TRACK: bool = false;

/// `#mainnav button { border-radius: 10px }` — the second comp's tab plates are rounded squares, and
/// this is the radius the tracked strip draws them at (the season strip keeps its capsule).
pub(crate) const TAB_PILL_RAD: f32 = 16.0;
/// `#mainnav button.is-focused { transform: scale(1.07) }`.
const TAB_FOCUS_SCALE: f32 = 1.07;
/// …and its `box-shadow: 0 6px 24px -6px rgba(170,92,195,.6)`, as one soft violet penumbra.
const TAB_FOCUS_GLOW_BLUR: f32 = 24.0;
const TAB_FOCUS_GLOW_DY: f32 = 6.0;
const TAB_FOCUS_GLOW_A: f32 = 0.6;
/// The y below which a screen's content is clear of the shared top chrome — the tab track's bottom
/// edge ([`TOP_BAR_Y`] + the pill height + the track's inset). Exposed so a screen that lets art
/// overflow UPWARD out of its layout band ([`crate::ui::hero_logo`]) can ASSERT its clearance in a
/// host test instead of leaving it to a device capture.
/// The content clearance stays the television's original band even though the owner explicitly
/// moved the VISIBLE mockup bar upward. Page copy keeps its legibility and safe-area contract.
pub(crate) const TOP_BAR_BOTTOM: f32 = 130.0;
/// The visible bar's own foot, for renderer regions that follow the ink rather than page content.
const TOP_BAR_VISUAL_BOTTOM: f32 = TAB_PILL_Y + TAB_PILL_H + TAB_TRACK_PAD;

/// **How far a page scrolls before the shared bar's brand has left it** - the owner's "el logo de
/// Butaca que desaparezca en cuanto hacemos scroll" (2026-11-10).
///
/// One notch of a wheel and a little air: the brand is gone within the first ~50px of travel, so
/// it reads as "it left with the page" rather than as a slow dissolve, and it is back the moment
/// the page is at its head again. The scroll amount itself is published by the page
/// ([`crate::ui::nav::publish_page_scroll`]), continuous rather than a threshold, so a spring
/// settling across it cannot blink.
pub(crate) const BRAND_SCROLL_FADE: f32 = 48.0;

/// A page's scroll offset in px, as the 0..1 amount the shared bar's brand rides
/// ([`BRAND_SCROLL_FADE`]). The one place the conversion is written down, so Home's dive, the
/// Library's document and Search's results cannot fade the brand at three different rates.
pub(crate) fn brand_scroll(px: f32) -> f32 {
    if px.is_nan() {
        return 0.0;
    }
    (px / BRAND_SCROLL_FADE).clamp(0.0, 1.0)
}

/// …and the brand's own alpha: full at the head, gone once the page has left it. Linear in the
/// published amount, which is what makes the return at the top the exact inverse of the exit.
pub(crate) fn brand_alpha(scroll: f32) -> f32 {
    if scroll.is_nan() {
        return 1.0;
    }
    1.0 - scroll.clamp(0.0, 1.0)
}
/// Inter-pill air ≈ the season tabs' rhythm (their `TAB_ADVANCE` 52 minus the 2×18 pad the pills
/// here already carry — pill edge to pill edge reads the same). Doubles as the scroll-into-view
/// context margin, exactly as the season tabs use their advance.
/// The second comp's `#mainnav { gap: 4px }`.
const TAB_GAP: f32 = 6.0;
/// How wide the pill strip may grow before it starts scrolling. The row stays CENTERED, but it
/// must never reach the profile chip (a focus stop of its own at `MARGIN_X`), so the viewport is
/// the screen less a symmetric chip-clearing margin, less the track's own inset on both ends.
/// The two flex slots the pill group lives between: the wordmark's real width plus the header's
/// 40px gap on the left, and the clock plus the three discs on the right, both on the 72px margin.
const TAB_SLOT_LEFT: f32 = CHROME_MARGIN_X + WORDMARK_W + 40.0;
const TAB_SLOT_RIGHT: f32 =
    CHROME_MARGIN_X + CLOCK_W + 3.0 * CHIP_D + 3.0 * CLOCK_GAP;
const TAB_VIEW_MAX: f32 = crate::ui::consts::SCR_W - TAB_SLOT_LEFT - TAB_SLOT_RIGHT - 2.0 * TAB_TRACK_PAD;
/// **The shared top bar's outermost drawn chrome, for the overscan audit**
/// ([`crate::ui::consts::SAFE`]) — the one band Home, the Library and Search all wear, i.e. the
/// "main page" LG's checklist item #2 is about.
///
/// Each rect is the widest/tallest state the thing can be in: the track at [`TAB_VIEW_MAX`] (past
/// which the strip scrolls rather than growing), and the chip at full unfurl with a name at its
/// budget. The chip's own capsule is the rect that matters rather than the avatar — it is the
/// focused control's visible edge, and it sits [`TAB_TRACK_PAD`] outside the avatar on every side.
#[cfg(test)]
pub(crate) fn overscan_rects(out: &mut Vec<(&'static str, Rect)>) {
    let tw = TAB_VIEW_MAX + 2.0 * TAB_TRACK_PAD;
    out.push((
        "top tab track (widest)",
        Rect::new(
            TAB_SLOT_LEFT,
            TAB_PILL_Y - TAB_TRACK_PAD,
            tw,
            TAB_PILL_H + 2.0 * TAB_TRACK_PAD,
        ),
    ));
    out.push((
        "top tab pill row",
        Rect::new(
            TAB_SLOT_LEFT + TAB_TRACK_PAD,
            TAB_PILL_Y,
            TAB_VIEW_MAX,
            TAB_PILL_H,
        ),
    ));
    out.push(("search disc", SEARCH_DISC_FRAME));
    out.push(("profile chip", CHIP_FRAME));
    out.push(("profile chip, focused capsule", CHIP_CAP_MAX));
}

/// The strip's scroll stiffness. The detail page's season-tab row springs at the same 240 — same
/// control, same overflow problem, so the two rows must move alike (the user directive that keeps
/// the tab pills and the season tabs in step covers their motion, not just their geometry).
const K_TAB_SCROLL: f32 = 240.0;
/// **The shared top bar's motion state — owned by the application bridge, never a static**
/// (restructure phase 12, PX-WIDGETS). The one `Bridge` that implements `Rig::draw_chrome` owns
/// this scroll, capsule motion and chip unfurl across Home/Library/Search route changes. Captured
/// profile/label resources live beside it in `ChromeSnapshot`; tab glass cadence, density and the
/// material published by paint live in the application's per-frame `GlassPlan::tab` owner.
///
/// Paint and input geometry both call [`tab_geometry`], so there is no retained pill-rect model.
/// The account-menu lift borrows [`ChromeRead`] from the same bridge snapshot and receives the
/// published tab face through [`crate::ui::screen::ScrimLiftRead`]; it does not reach back into
/// this renderer or a process-global ownership path. None of these render fields is logical/hashed
/// state (§5.3).
pub(crate) struct StripRender {
    /// Horizontal scroll of the strip inside its track; 0 whenever the whole row fits.
    tab_scroll: crate::ui::Spring,
    /// The top row's travelling capsules ([`TabStrip`]). Owned here for the same reason
    /// `tab_scroll` is: ONE tab bar is drawn by three screens, and the capsule must carry ACROSS a
    /// Home/Library/Search route flip — that carry IS the transition. Stepped from
    /// [`StripRender::update`], so it moves on the PRESS frame: Library hands its *pending* section
    /// down here (`library::view_section`), which is what puts the capsule on the new pill while
    /// the grid is still dissolving under it.
    top_strip: TabStrip,
    /// How far the chip is into its focused face, 0..1. Owned here for the same reason `tab_scroll`
    /// is: ONE bar is drawn by three screens, and the unfurl has to carry ACROSS a
    /// Home↔Library↔Search route flip rather than restart on the far side. It lived in `home.rs`
    /// while Home was the only screen the chip could be focused on.
    chip_expand: crate::ui::Spring,
}

impl StripRender {
    pub(crate) fn new() -> Self {
        Self {
            tab_scroll: crate::ui::Spring::at(0.0),
            top_strip: TabStrip::new(),
            chip_expand: crate::ui::Spring::at(0.0),
        }
    }

    /// The strip's current scroll offset — what [`tab_members`] needs to place `StripMember`s in
    /// the same content space the draw uses (`app::chrome::ChromeSnapshot::members`).
    pub(crate) fn scroll_pos(&self) -> f32 {
        self.tab_scroll.pos
    }

    /// This frame's chip unfurl amount. `Bridge::scrim_chrome_read` includes it in the borrowed
    /// [`ChromeRead`] passed to a bare-`fn` scrim lift.
    pub(crate) fn chip_expand_pos(&self) -> f32 {
        self.chip_expand.pos
    }


}

impl Default for StripRender {
    fn default() -> Self {
        Self::new()
    }
}

impl StripRender {
    /// The pill the SELECTION capsule is bound to this frame, or -1. Test-only: the whole point of
    /// a travelling mark is that its target is not something the app can be asked about, so the
    /// regression tests read it here rather than reconstructing it from published geometry.
    #[cfg(test)]
    pub(crate) fn selection_pill(&self) -> i32 {
        self.top_strip.sel.at
    }
    /// …and the FOCUS capsule's.
    #[cfg(test)]
    pub(crate) fn focus_pill(&self) -> i32 {
        self.top_strip.foc.at
    }
}

/// **What the shared top bar is made of, THIS frame** — published by [`StripRender::draw`] and
/// consumed by [`profile_chip_with`], the band's other surface.
///
/// The selected policy is one solve, one backdrop owner, and a local face for the remote capsule.
/// The rejected alternatives are worth recording because each is the obvious answer from one angle:
///
/// * **Each surface solves its own ground.** The chip sits ~800px left of the track over different
///   hero artwork, and `track_alpha_for` is a function of what is under a surface — so over any
///   non-uniform hero the two land on different alphas and different rim weights. One band, drawn
///   in two densities, with the step at the point the eye is least able to excuse it. It also puts
///   a second caller on `gfx::sample_ground`, which has one latch and one rate counter: the two
///   would halve each other's sampling rate and clobber each other's answer.
/// * **The chip suppresses the track's glass while it is expanded.** Focusing the chip would then
///   strip the material off a control the focus never touched — the "material that steps reads as
///   broken" failure `K_TRACK_DENSITY_ATTACK` exists to keep out, at the largest scale available.
/// * **Merge the two into one surface whose rect is their union.** The union spans the ~300px of
///   bare hero BETWEEN them; drawing it as one capsule paints material over a gap the design shows
///   the picture through. It is the right answer only in the case the geometry now forbids.
///
/// So: one solve, one backdrop publisher, one local consumer. The track samples the ground because
/// it is the surface the ground question was posed about; the chip takes the answer without joining
/// the blur region. The band cannot be two densities because there is only one face value.
///
/// # What the shared face still costs — the chip's ink is not solved for its own ground
///
/// This is the half the four bullets above do not price, and it is not small. `track_alpha_for` is
/// not a look; it is a CONTRACT — it searches for the lightest scrim on which `theme::TEXT_READING`
/// still clears `TRACK_INK_CONTRAST` over **the ground under `r`**. The chip is 800px outside `r`,
/// so the density it now wears carries no promise about the pixels it is actually sitting on, and
/// the unfurled capsule's whole content is a NAME.
///
/// Through this module's own `track_alpha_for`/`contrast` and `theme`'s tokens, for a neutral chip
/// ground at L\* 92 with the track's worst tap at or below L\* 50 (where the solve rests on its
/// floor, `theme::TAB_GLASS_TOP`'s .18):
///
/// | what the chip's name sits on | face | `TEXT_PRIMARY` contrast |
/// |---|---|---|
/// | the flat capsule this replaced (`TAB_TRACK_A_TOP` .72) | L\* 27.5 | **9.74:1** |
/// | the band's face, solved for a dark track | L\* 77.1 | **1.77:1** |
///
/// At L\* 80 it is 2.42:1. Nothing in the app darkens the top band before this — `home`'s
/// atmospheric ramp starts at `HERO_BASE_SCRIM_Y0` (367) and the hero wedge at `HERO_SCRIM_TOP`
/// (162) — so those are raw backdrop pixels, and `gfx::sample_ground`'s own note records a census
/// finding a MEDIAN 26.8 L\* span across five taps of the track alone, a third of heroes over 40.
/// The band is half again as wide as the track.
///
/// **It is not settled, and the shape of the answer is not obvious**, which is why it is written
/// down here rather than fixed in passing. Widening `r` to the band spreads the same five taps over
/// ~1.4x the span with ~300px of it dead — on the narrowest strip that leaves the TRACK one tap,
/// which trades this failure for its mirror image. Making the rect follow the unfurl re-solves the
/// whole bar when focus lands on the chip. Keying `sample_ground` per caller costs far less than
/// its doc used to claim (see there) but puts two densities on one line — which the lane's own
/// geometry change makes less dangerous than it was, since `GLASS_TRACK_MAX` now guarantees the two
/// can never be nearer than `BAND_AIR` and are usually ~300px apart. Settle it by LOOKING, with a
/// ground that varies in luminance ACROSS the band: `pat:ramp`, `pat:edge`, `pat:orient`. Every
/// pattern this was verified on (`flat:*`, `hbars`, `rainbow:70`) is uniform across x or uniform in
/// L\*, and so is structurally unable to show it.
///
/// Reset to `Flat` at the top of every [`StripRender::draw`], so a frame that returns early leaves the
/// chip on the flat material rather than on the previous frame's stops. In a blur source pass the
/// row is absent and the chip draws that flat page face; because the chip never samples the source,
/// this is ordinary backdrop content rather than a self-reference.
#[derive(Clone, Copy)]
enum BarMaterial {
    /// the flat dark capsule: `flattabs`, a popover open, a strip past [`GLASS_TRACK_MAX`], a
    /// driver with no render target, or a source pass
    Flat,
    /// the glass track's solved face; the chip reproduces it locally without sampling the backdrop
    Glass(crate::gfx::GlassFace),
}

/// **How fast the drawn weight follows the solve, and why the two rates are not the same number.**
///
/// [`track_alpha_for`] is exact and it is also a STEP. The ground can only be read twice a second
/// (a hero holds for seconds — [`crate::gfx::sample_ground`] holds that reasoning) and the answer
/// is one of 25 rungs, so applied straight to the draw the bar's weight changes in visible jumps as
/// artwork moves under it. Reported from the panel as the bar "glitching", which is the right word
/// for it: a material that steps does not read as responding to the picture, it reads as broken.
/// So the solve stays a step and the DRAWN weight is a spring — the same answer, and for the same
/// reason, that [`AmbientWash::K`] gives the page wash this bar shares its ground with.
///
/// The asymmetry is the contrast contract rather than taste. [`TRACK_INK_CONTRAST`] is a FLOOR the
/// labels may not dip below, so the direction that protects them — getting darker — arrives at the
/// pace of the page's own scrolling, while letting the scrim back off is purely cosmetic and can
/// take almost twice as long. A ground that flickers therefore ratchets toward legible and releases
/// lazily, which is the safe way round; a symmetric rate would spend half of every flicker under the
/// floor the whole feature exists to hold.
const K_TRACK_DENSITY_ATTACK: f32 = 220.0; // toward opaque — ~0.44 s, near the page's scroll rate
const K_TRACK_DENSITY_RELEASE: f32 = 55.0; // back toward clear — ~0.89 s, slower than the wash

/// Which of the two rates applies. Pure, so the asymmetry is host-testable without a framebuffer to
/// read a ground out of.
fn density_k(drawn: f32, want: f32) -> f32 {
    if want > drawn {
        K_TRACK_DENSITY_ATTACK
    } else {
        K_TRACK_DENSITY_RELEASE
    }
}

/// The weight being drawn, and the one the ground last asked for.
///
/// `want` is published by the DRAW because the ground is framebuffer 0 and only the draw can read
/// it; [`TabBand::step`] consumes it on the next frame. That one frame of lag is nothing against a
/// value that eases over hundreds of milliseconds, and it is the only ordering that does not put a
/// readback in the update phase.
///
/// `seeded` is what stops the bar dissolving in from nothing the first time it is drawn: a screen
/// entry has no previous weight to travel from, so the first solve is taken whole. Every solve after
/// it is travelled to.
struct TrackDensity {
    drawn: crate::ui::Spring,
    want: f32,
    seeded: bool,
}

impl TrackDensity {
    const fn new() -> Self {
        Self { drawn: crate::ui::Spring::at(0.0), want: 0.0, seeded: false }
    }
}

/// The tab track's persistent glass state. `GlassPlan` owns one; the strip borrows it only for
/// update/prepare/draw, keeping the renderer and the frame scheduler on one state instance.
pub(crate) struct TabBand {
    material: BarMaterial,
    density: TrackDensity,
}

impl TabBand {
    pub(crate) const fn new() -> Self {
        Self {
            material: BarMaterial::Flat,
            density: TrackDensity::new(),
        }
    }

    pub(crate) fn step(&mut self, dt: f32) {
        track_density_step(dt, &mut self.density);
    }

    pub(crate) fn face(&self) -> Option<crate::gfx::GlassFace> {
        match self.material {
            BarMaterial::Flat => None,
            BarMaterial::Glass(face) => Some(face),
        }
    }

    #[cfg(test)]
    pub(crate) fn seed_density(&mut self, value: f32) {
        self.density = TrackDensity { drawn: crate::ui::Spring::at(value), want: value, seeded: true };
    }

    #[cfg(test)]
    pub(crate) fn density(&self) -> f32 {
        self.density.drawn.pos
    }

    #[cfg(test)]
    pub(crate) fn set_face(&mut self, face: crate::gfx::GlassFace) {
        self.material = BarMaterial::Glass(face);
    }
}

/// The weight to draw for `ground` this frame, publishing the weight it asked for into `d` — the
/// caller's own `TabBand::density` field (or, in a test, a value with no wider scope at all — `d`
/// used to be a process-wide static and is a plain `&mut` argument now, which is what let the two
/// tests below stop restoring a global they no longer share).
fn track_density(ground: [f32; 3], d: &mut TrackDensity) -> f32 {
    let want = track_alpha_for(ground);
    d.want = want;
    if !d.seeded {
        d.seeded = true;
        // `Spring::at`, not `jump`: there is no motion to report on a value that has never been
        // drawn, and `jump`'s invalidate would repaint a screen that has nothing new on it.
        d.drawn = crate::ui::Spring::at(want);
    }
    d.drawn.pos
}

/// Step the drawn weight toward the last solve.
///
/// Called from [`StripRender::update`] — the one function all three screens wearing this bar go
/// through, and the same reason the strip's scroll and its capsules are stepped there rather than
/// in each screen. On a still screen the readback returns the same bytes, so the solve is
/// bit-identical, the spring is already on it, and `ui::idle` hears nothing: the present gate is
/// not defeated by a bar that adapts.
fn track_density_step(dt: f32, d: &mut TrackDensity) {
    if d.seeded {
        let k = density_k(d.drawn.pos, d.want);
        d.drawn.step(d.want, k, dt);
        // The whole point of this spring is that the weight is CONTINUOUS where the solve is
        // not, and that is a per-frame claim — a twice-a-second `groundlog` line cannot show it.
        crate::ui::anim::probe("tabtrack.density", d.drawn.pos, d.drawn.vel, d.want, dt);
    }
}

/// The glass track's two scrim stops, with a dev override on the DENSITY.
///
/// The weight is [`track_density`]'s — [`track_alpha_for`]'s solve after the attack/release spring,
/// never the raw solve. The override bypasses both, which is what makes it a fixed-weight leg.
///
/// `/tmp/butaca-tabglassdim=<0..1>` replaces [`theme::TAB_GLASS_TOP`]'s alpha and keeps the
/// authored spread to the bottom stop, so a sweep moves ONE variable. Absent, the theme's own
/// values are returned and the draw is byte-identical.
///
/// **That spread is 0.16, not the 0.08 this paragraph claimed until a judging panel checked it** —
/// the tokens are [`theme::TAB_GLASS_TOP`]'s .18 and [`theme::TAB_GLASS_BOT`]'s .34. (They were .34
/// and .50 when this was written, and both this paragraph and the one below went on quoting the old
/// pair after the tokens moved. The SPREAD is what the arithmetic here needs, and it survived the
/// move at 0.16 — which is exactly why nothing broke and nobody noticed. It survived #297's move to
/// .18/.34 for the same reason.) It matters because the
/// bottom stop is `a + spread` and nothing bounds it at
/// [`theme::TAB_TRACK_A_TOP`]: a solve of .633 draws .793, past the point where there is anything
/// left to see through, which is what makes a heavy bar read as paint rather than as glass.
///
/// It exists because the shipped values are the one thing in this material nobody had graded. The
/// flat track is `scrim_black(0.72..0.82)` and is sized to make the pills legible over ARBITRARY
/// artwork; the glass track roughly halves that — [`theme::TAB_GLASS_TOP`]/`BOT`, .18/.34 — on the
/// argument that a real backdrop behind it does the work the flat material had to do alone. It does
/// not, and [`theme::TAB_GLASS_TOP`] holds the contrast table that says why: a blur removes DETAIL,
/// not brightness, so the first density at which the tertiary labels clear 3:1 over white artwork is
/// the flat track's own .72.
///
/// (This paragraph said "0.38/0.46" until 2026-08-19, then ".34/.50" until the tokens moved again.
/// Three stale pairs in one comment is the argument for naming the TOKENS and not their values;
/// the spread, which is what the arithmetic above actually consumes, is derived from them.)
/// **How much of ITSELF the glass shows — the diffuse component, as a neutral level 0..1.**
///
/// Returns 0 — a pure black scrim, everything this material did before — for every ground brighter
/// than the floor itself. See [`theme::TAB_GLASS_LIFT_FLOOR`] for what was measured.
///
/// The rule is one line, and it is a floor rather than a target: **the glass never goes darker than
/// `floor`, whatever the page does.** A black scrim gives `lum·(1-a)`, which approaches nothing as
/// the page does; the lift is the shortfall, so
///
/// ```text
/// face = max(lum·(1 - a), floor)     g = max(0, (floor - lum·(1 - a)) / a)
/// ```
///
/// That form was chosen over the two obvious alternatives, both of which were tried:
///
/// * A **proportional** target ("the face should sit N% off the page") degenerates at zero, which
///   is the one ground that actually fails.
/// * **Blending** between a light target and the dark one crosses the page's own level on the way
///   — measured, it passed within 0.4 of a code at a ground of .14, i.e. it moved the invisible bar
///   from an almost-black page to a dark grey one and called it a fix.
///
/// A floor still meets the page exactly once, at `lum = floor`, but that is a page at L\*3 and the
/// band around it is a couple of codes wide. Everywhere above it the scrim is doing the separating,
/// which is what it was sized for.
///
/// The answer is finally walked back until the idle label still clears [`TRACK_INK_CONTRAST`]: the
/// density solve sized the scrim against a BLACK tint, and a lighter face spends contrast it bought.
/// On the near-black grounds this touches there is a great deal of room and the clamp does not bind
/// — it is here so the rule can be stated as a rule.
fn track_lift(ground: [f32; 3], a: f32) -> f32 {
    let floor = lift_floor();
    // The ground as one level. `sample_ground` has already taken the WORST tap across the bar, so
    // this is the bright end of what the bar sits on — the right end to size a floor against.
    let lum = (ground[0] + ground[1] + ground[2]) / 3.0;
    let want = ((floor - lum * (1.0 - a)) / a.max(1e-4)).clamp(0.0, 1.0);
    if want <= 0.0 {
        return 0.0;
    }
    let steps = 8;
    for i in 0..=steps {
        let g = want * (1.0 - i as f32 / steps as f32);
        let face = [
            ground[0] * (1.0 - a) + g * a,
            ground[1] * (1.0 - a) + g * a,
            ground[2] * (1.0 - a) + g * a,
            1.0,
        ];
        if contrast(theme::TEXT_READING, face) >= TRACK_INK_CONTRAST {
            return g;
        }
    }
    0.0
}

/// The lift's floor, swept by `/tmp/butaca-tracklift=<floor>`.
///
/// `0` is the material as it was before the floor existed, which is what makes an A/B one launch
/// rather than one build. Read once per process, like every other material sweep here.
#[cfg(feature = "devtriggers")]
fn lift_floor() -> f32 {
    static SEEN: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *SEEN.get_or_init(|| {
        let Some(v) = crate::dev::read("tracklift").and_then(|v| v.trim().parse::<f32>().ok())
        else {
            return theme::TAB_GLASS_LIFT_FLOOR;
        };
        crate::log(&format!("glass: track lift swept to floor={v}"));
        v.clamp(0.0, 1.0)
    })
}
#[cfg(not(feature = "devtriggers"))]
fn lift_floor() -> f32 {
    theme::TAB_GLASS_LIFT_FLOOR
}

fn tab_glass_stops(ground: [f32; 3], density: &mut TrackDensity) -> ([f32; 4], [f32; 4]) {
    let lo = theme::TAB_GLASS_TOP[3];
    let hi = density_max_sweep().unwrap_or(theme::TAB_TRACK_A_TOP);
    let spread = theme::TAB_GLASS_BOT[3] - lo;
    let a = match tab_glass_dim_sweep() {
        Some(a) => a,
        None => track_density(ground, density),
    };
    // **THE SPREAD TAPERS AS THE SOLVE RISES, and it did not until a judging panel checked the
    // arithmetic.** The bottom stop is `a + spread` and nothing bounded it: the solve is sized so the
    // labels clear their contrast against the TOP stop, which is the lightest, and the bottom was
    // free to run wherever it liked. On a near-white hero a solve of .633 drew a bottom stop of .793
    // — past [`theme::TAB_TRACK_A_TOP`], the weight at which there is nothing left to see through,
    // i.e. the flat capsule this material exists to replace, at the bottom of every heavy bar.
    //
    // Tapering costs nothing and takes nothing away from legibility, because the solve stays on the
    // top stop either way. What goes is the opaque lower third, which is the thing that actually
    // makes a heavy bar read as paint rather than as glass.
    let k = ((a - lo) / (hi - lo).max(1e-4)).clamp(0.0, 1.0);
    let heavy = (a + spread * (1.0 - k)).min(hi);
    // The diffuse component contributes the SAME AMOUNT OF LIGHT at both stops — `g·a` — so the
    // bottom stop's extra alpha still only removes more ground and the gradient keeps its
    // direction. Tint both stops with `g` and the heavier one would come out LIGHTER than the top,
    // which is a lamp under the floor again.
    let g = track_lift(ground, a);
    let g_bot = if heavy > 1e-4 { g * a / heavy } else { g };
    (
        theme::with_a([g, g, g, 1.0], a),
        theme::with_a([g_bot, g_bot, g_bot, 1.0], heavy),
    )
}

/// sRGB -> linear, the WCAG transfer function.
fn linearize(c: f32) -> f32 {
    if c <= 0.03928 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
/// WCAG relative luminance of an rgba token (alpha ignored — a ground is opaque).
fn rel_luma(c: [f32; 4]) -> f32 {
    0.2126 * linearize(c[0]) + 0.7152 * linearize(c[1]) + 0.0722 * linearize(c[2])
}
/// **Which ink a control plate can be read against.** The focused face is not one colour: the
/// chrome's violet (`JELLYFIN_VIOLET`, where the owner chose white at ~3.8:1) and the ambient
/// palettes' `CONTROL_FOCUS_FACE_L` 0.972 plate, which is nearly white and needs the near-black.
/// So the light ink is kept while it clears the large-text floor and the dark one takes over when
/// it does not — the case a fixed token made invisible (the failure read-out's *Cambiar calidad*
/// pill was white on white, measured on the simulator).
fn ink_on_plate(plate: [f32; 4]) -> [f32; 4] {
    /// WCAG AA for large text, which a control label at `CAPTION` bold is.
    const LARGE_TEXT: f32 = 3.0;
    if contrast(plate, theme::TEXT_PRIMARY) >= LARGE_TEXT {
        theme::TEXT_PRIMARY
    } else {
        theme::INK_ON_LIGHT_PLATE
    }
}

/// WCAG contrast ratio between two opaque colours, brighter over darker.
pub(crate) fn contrast(a: [f32; 4], b: [f32; 4]) -> f32 {
    let (x, y) = (rel_luma(a), rel_luma(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// The bar the track's idle labels have to clear — the same 3:1 the ambient-ground test holds a
/// wash to, for the same ink.
const TRACK_INK_CONTRAST: f32 = 4.0;

/// **The scrim weight this ground needs, solved per frame.** This is the answer to the one thing
/// that kept defeating the material: a blur removes DETAIL, not brightness, so a fixed density is
/// either too light over a bright hero — where [`theme::TEXT_TERTIARY`] labels wash out, reported
/// from the panel over a cyan sky — or too heavy over a dark one, where it throws away the whole
/// effect. Neither is a tuning problem. The density is a FUNCTION of the ground and always was.
///
/// So the ink stops moving and the material moves instead: a dark backdrop gets a nearly
/// transparent bar, a white one gets an opaque bar, and the labels sit at the same contrast on
/// both. The floor is the design system's own `--glass-track-top` and the ceiling is the flat
/// track's [`theme::TAB_TRACK_A_TOP`] — past that there would be nothing left to see through, which
/// is the flat capsule this replaces.
///
/// A search rather than a closed form because the transfer function is not invertible in anything
/// worth reading: 24 steps of 1/50 across the legal span, each one two multiplies and a compare,
/// once per frame. It is also why the ground is an rgb and not a luminance — the ink is cool grey
/// and the contrast is computed against the actual colour, not against a brightness that would call
/// a saturated blue and a neutral grey the same ground.
fn track_alpha_for(ground: [f32; 3]) -> f32 {
    let lo = theme::TAB_GLASS_TOP[3];
    let hi = density_max_sweep()
        .unwrap_or(theme::TAB_TRACK_A_TOP)
        .max(lo);
    let steps = 24;
    for i in 0..=steps {
        let a = lo + (hi - lo) * (i as f32 / steps as f32);
        let k = 1.0 - a;
        let face = [ground[0] * k, ground[1] * k, ground[2] * k, 1.0];
        if contrast(theme::TEXT_READING, face) >= TRACK_INK_CONTRAST {
            return a;
        }
    }
    hi
}

/// `/tmp/butaca-trackmax=<a>` — the density CEILING, swept.
///
/// The ceiling is what decides how dark this bar is allowed to get over bright artwork, and it is
/// the one remaining number between our material and the reference. Measured on a stripe ground:
/// the Apple 26 tab bar's face sits at 89 against a page of 127 (−27% Weber) and, over four
/// different grounds, its face barely moves at all — 92, 94, 92, 96 — while ours swings 47…84 and
/// reaches −60%. Their material has ONE density and converges every backdrop toward a fixed grey;
/// ours re-solves per frame against [`TRACK_INK_CONTRAST`] and, over a bright hero, spends the
/// whole span to get there.
///
/// **This is the continuous lever, and it is here instead of the obvious one.** The obvious one is
/// a second, LIGHT polarity with flipped ink — Apple's own answer — and this repo had it and
/// deleted it: `theme.rs`'s note where that polarity's tokens used to stand records four bugs in one week
/// from a discrete state that has to be re-decided every time the ground moves, and a judging panel
/// that measured the light material landing 34.9 L\* off the local ground on the median MIXED hero
/// where the dark one lands 3.4. Do not re-add it from this note. Lowering a ceiling adds no state,
/// no hysteresis and no decision — it only changes how far one existing solve may travel.
///
/// What it COSTS is stated plainly, because it is the whole trade: below the ceiling the solve
/// needs, the idle labels stop clearing [`TRACK_INK_CONTRAST`] over the brightest grounds. That is
/// also exactly the trade the reference makes, and the criticism it takes for it.
/// The fixed-weight leg's density, read ONCE at boot like every other sweep here.
///
/// It was `crate::dev::read("tabglassdim")` inline in [`tab_glass_stops`], i.e. a `read_to_string`
/// of a `/tmp` path on **every drawn frame** of every screen that wears the bar — a syscall on the
/// 60 fps path, in every dev and harness build, which is what the fps scenes measure.
///
/// **No `#[cfg]` pair**, unlike the sweeps around it: `dev::read` is already `None` at COMPILE time
/// without the `devtriggers` feature, so a second gate here only re-derives what the one door
/// guarantees — and a hand-written pair is how this file broke the `RELEASE=1` build once already,
/// by swallowing a neighbour's attribute when a new function was spliced between them.
fn tab_glass_dim_sweep() -> Option<f32> {
    static SEEN: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *SEEN.get_or_init(|| {
        let v = crate::dev::read("tabglassdim")?
            .trim()
            .parse::<f32>()
            .ok()?;
        if !(0.0..=1.0).contains(&v) {
            crate::log("glass: tabglassdim ignored (want 0..1)");
            return None;
        }
        crate::log(&format!("glass: track density pinned to {v}"));
        Some(v)
    })
}

#[cfg(feature = "devtriggers")]
fn density_max_sweep() -> Option<f32> {
    static SEEN: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *SEEN.get_or_init(|| {
        let v = crate::dev::read("trackmax")?.trim().parse::<f32>().ok()?;
        crate::log(&format!("glass: density ceiling swept to {v}"));
        Some(v.clamp(0.0, 1.0))
    })
}
#[cfg(not(feature = "devtriggers"))]
fn density_max_sweep() -> Option<f32> {
    None
}

/// **The lit edge's weight for a bar already drawn at `density`.**
///
/// The rim rides the density rather than sampling the ground a second time, and that is the whole
/// design: [`track_alpha_for`] is already a monotone function of how bright the ground is, so the
/// drawn density IS the ground's brightness, in the one form this bar has already eased. Deriving
/// the edge from it means the two halves of the material cannot disagree again — which is the bug
/// this fixes. Half of it followed the ground and half of it was a constant, so over bright artwork
/// the bar darkened correctly and then wore an edge drawn for a ground it was no longer on.
///
/// `t` is where the density sits between its floor and its ceiling, so a dark ground (density
/// pinned at the floor) returns [`theme::GLASS_RIM`] and [`theme::GLASS_RIM_LIGHT`] unchanged, to
/// the bit. Every ground brighter than that travels toward [`theme::GLASS_RIM_MAX`], and the top
/// keeps exactly twice the perimeter's weight the whole way — the one lamp does not move because
/// the room got brighter.
///
/// Returns `(perimeter, lit)` — the ring and, over it, the edge facing the light.
fn track_rim(density: f32) -> ([f32; 4], [f32; 4]) {
    let lo = theme::TAB_GLASS_TOP[3];
    let hi = density_max_sweep().unwrap_or(theme::TAB_TRACK_A_TOP);
    let k = ((density - lo) / (hi - lo).max(1e-4)).clamp(0.0, 1.0);
    let ceil = rim_max_sweep().unwrap_or(theme::GLASS_RIM_MAX);
    // The ring travels: a white line runs out of room as the ground brightens, so it climbs the ramp
    // toward `GLASS_RIM_MAX`, and the highlight keeps exactly twice the perimeter's weight the whole
    // way — the one lamp does not move because the room got brighter.
    let top = theme::GLASS_RIM_LIGHT[3] + (ceil - theme::GLASS_RIM_LIGHT[3]).max(0.0) * k;
    (
        theme::with_a(theme::GLASS_RIM, top * 0.5),
        theme::with_a(theme::GLASS_RIM, top),
    )
}

/// `/tmp/butaca-rimmax=<a>` — the ceiling that ramp climbs toward, swept.
///
/// It exists because the ramp's ceiling is the one number that decides whether the edge reads as a
/// LIT EDGE or as a drawn white outline, and it had never been held against the reference. Measured
/// on a stripe ground: how much of the ground's swing the top rim carries is 0.23 for us and 0.25
/// for the Apple tab bar — i.e. ours is not flat and never was, which was the standing suspicion.
/// What differs is the LEVEL. Their rim sits at 124 against a page of 127 and a face of 89; ours at
/// 212 against a page of 124 and a face of 53. Relative to its own brightness their edge varies by
/// 24% and ours by 10%, which is the whole of why theirs reads as the material catching a lamp and
/// ours as a stroke drawn round a shape.
#[cfg(feature = "devtriggers")]
fn rim_max_sweep() -> Option<f32> {
    static SEEN: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *SEEN.get_or_init(|| {
        let v = crate::dev::read("rimmax")?.trim().parse::<f32>().ok()?;
        crate::log(&format!("glass: rim ceiling swept to {v}"));
        Some(v.clamp(0.0, 1.0))
    })
}
#[cfg(not(feature = "devtriggers"))]
fn rim_max_sweep() -> Option<f32> {
    None
}

/// **Which way the standing track answers the contrast question, and how far along it is.**
///
/// [`track_alpha_for`] puts black between the labels and the picture, and over bright artwork that
/// answer runs out at .69 — the flat capsule this material was built to replace. The other answer is
/// to go LIGHT and flip the ink, which clears the same 3:1 while leaving a bright scene looking
/// bright. Both are the same rule; only the sign differs, and the row carries a 0..1 blend between
/// them rather than an enum, because the way from one to the other has to be a fade.
///
/// The polarity follows the ENVIRONMENT — the room decides, and then the alpha inside that polarity
/// is solved exactly as before. The alternative rule, "pick whichever needs less material", turns
/// out to AGREE with it everywhere, and that agreement is worth recording rather than relying on: it
/// holds only because the two inks were muted by the same amount (the light track's idle ink was
/// `COOL_600` against [`theme::TEXT_TERTIARY`]'s `COOL_400` — one ramp, opposite sides of mid; both
/// that ink and the token naming it went with the polarity, so this is history, not a live pair).
/// Measured over a dark grid the light polarity wants **.652** where the dark one wants its **.340**
/// floor, and over bright artwork the two swap to .300 against .688. Swap either ink for a
/// near-black one and the cost rule starts putting a light bar over a dark grid; the lightness rule
/// does not depend on the ink at all, which is why it is the one written down.
/// CIE L\* of an opaque colour — how LIGHT it looks, on the axis a person judges it on.
///
/// Not [`contrast`]'s WCAG ratio, and the difference decided the rim: that ratio carries a +0.05
/// flare term built for text legibility, which compresses hard at the dark end and says a rim over
/// a dark ground has LESS contrast than the same rim over a bright one — the opposite of what the
/// panel shows. For "how visible is this edge" and "is this room bright", L\* is the instrument.
fn lstar(c: [f32; 4]) -> f32 {
    let y = rel_luma(c);
    if y > 0.008856 {
        116.0 * y.cbrt() - 16.0
    } else {
        903.3 * y
    }
}

/// The air between the unfurled chip's capsule and the track, at the point they come closest.
///
/// Sixteen is the bar's own rung — [`TAB_GAP`], the air between two pills inside the track. It is
/// not decoration: the two capsules are one band in one material, and a band whose halves TOUCH
/// draws its two 1px rims side by side, which reads as a bright seam exactly where the design has
/// a continuous edge. See [`GLASS_TRACK_MAX`].
const BAND_AIR: f32 = theme::space::SM;

/// **The widest box the profile chip ever draws** — [`chip_cap`] at full unfurl with a name at its
/// budget, i.e. **the rect the control DRAWS**, not a hand-copy of the terms that build it. The
/// name is elided to [`CHIP_NAME_MAX`] before it is measured, so this is arithmetic on constants
/// and needs no font to evaluate, which is what makes every clearance solved against it a host test
/// rather than a device capture.
///
/// Two of those clearances are HORIZONTAL and live here ([`CHIP_CAP_MAX_R`], and through it
/// [`GLASS_TRACK_TOUCH_MAX`]). The third is VERTICAL and belongs to another screen: Home's shelf
/// headings begin at the very margin this capsule sits on, so the grid's vertical reveal is bounded
/// by this rect's bottom edge (the home grid's `row_reveal_band`). Exported whole rather than as a
/// second edge constant, for the same reason the `_R` form exists at all — one expression, drawn
/// and graded from the same place.
pub(crate) const CHIP_CAP_MAX: Rect = chip_cap(1.0, CHIP_NAME_MAX);

/// **Where the unfurled [`profile_chip_with`] capsule's right edge can reach, at its widest** — the one
/// edge of [`CHIP_CAP_MAX`] the band's own arithmetic asks for, named because the reader there
/// wants a position rather than a projection.
const CHIP_CAP_MAX_R: f32 = CHIP_CAP_MAX.x + CHIP_CAP_MAX.w;

/// The widest a track may be and still wear glass — the design system's `--glass-track-max`.
///
/// A track is charged by its LENGTH: what a glass surface costs is the blurred RECTANGLE, the
/// surface grown 88px a side, so a 940-wide one priced at `(940 + 176) x (76 + 176)` = 281k px^2 —
/// inside the ~300k a MOVING host holds 60 fps under (`docs/glass-hardware-budget.md`) — while a
/// 1050-wide one was not. It is the one limit here a section table can trip on its own: enough
/// libraries and the strip outgrows the budget, so the material has to come off by arithmetic
/// rather than by anyone remembering.
///
/// **It is no longer the track's own arithmetic, because the track is no longer the only surface in
/// the band.** [`profile_chip_with`] wears the same material now, and the two are priced and placed
/// together:
///
/// * **The BUDGET is the UNION.** Two glass surfaces in a frame converge on one grab
///   (`gfx::blur_region_union`), so the bar costs one snapshot — but that snapshot spans both. Its
///   left edge is the capsule's ([`BAND_REGION_X0`]) and its right is the track's, over
///   [`BAND_REGION_H`]; solving that for the width is [`GLASS_TRACK_BUDGET_MAX`].
/// * **And the two must not TOUCH.** The track is centred, so its left edge is `(SCR_W - w) / 2`;
///   the capsule's right edge stops at [`CHIP_CAP_MAX_R`]. Solving for [`BAND_AIR`] between them is
///   [`GLASS_TRACK_TOUCH_MAX`] — **848** — written as the expression so that raising
///   [`CHIP_NAME_MAX`] tightens the cap instead of silently letting the two meet.
///
/// **Which of the two BINDS moved on 2026-08-23, and this constant is now the `min` rather than the
/// touch rule alone.** It was written as the touch expression with a comment saying the budget
/// reached at 904 — true while the band's blurred region was 200px tall, i.e. while `TOP_BAR_Y` was
/// 44. Dropping the bar 18px so its track clears the overscan frame (`consts::MARGIN_Y`) makes that
/// region 218 tall, and 18 more rows of a ~1470-wide grab is 26k px², enough to put the touch width
/// outside the budget. The two constraints were only ever ordered by coincidence; asserting one and
/// documenting the other is what let that go unnoticed until the test caught it.
///
/// Overlap is what had to be made impossible, rather than handled. There is ONE blur cache: a
/// second surface over the first gets no second blur, only a second frost and a second rim
/// composited over material that already carries both — the double-darkening `draw_tab_row`'s
/// source-pass note measures from the other direction. Nothing in the shader can undo that, so the
/// geometry has to keep them apart, and the test below is what keeps them apart.
///
/// What it costs is stated plainly: the product's own strip is 572px, so the material survives
/// today's bar with room for one more library and not two. What it buys is that the band is never
/// two materials and never a doubled one, and never over the budget a measurement set.
const GLASS_TRACK_MAX: f32 = if GLASS_TRACK_TOUCH_MAX < GLASS_TRACK_BUDGET_MAX {
    GLASS_TRACK_TOUCH_MAX
} else {
    GLASS_TRACK_BUDGET_MAX
};

/// The widest track that still leaves [`BAND_AIR`] between the unfurled chip and the centred strip.
const GLASS_TRACK_TOUCH_MAX: f32 = crate::ui::consts::SCR_W - 2.0 * (CHIP_CAP_MAX_R + BAND_AIR);

/// The track's blurred region HEIGHT, in authored px.
///
/// The top clamps to 0 — the track's own top edge (`TOP_BAR_Y - TAB_TRACK_PAD` = 54) is inside
/// [`crate::gfx::BLUR_MARGIN`] 88 of the panel edge — so the whole region is
/// `0 .. TOP_BAR_BOTTOM + BLUR_MARGIN`. If the bar ever drops far enough that the top stops
/// clamping, this over-states the region and [`the_whole_bands_glass_fits_one_region_budget`] (which
/// asks `gfx::blur_region` itself, not this) is what will say so.
const BAND_REGION_H: f32 = TOP_BAR_VISUAL_BOTTOM + crate::gfx::BLUR_MARGIN;

/// [`crate::gfx::GLASS_REGION_BUDGET`], restated here because that constant is `cfg(test)` on a
/// deliberate argument — *"a number the shipping build never reads should not pretend to"* — and
/// this one IS read by the shipping build, through [`GLASS_TRACK_MAX`]. The duplication is closed by
/// an equality ([`tests::the_band_budget_restated_here_is_the_measured_one`]) rather than by a
/// comment, which is the same trade `CHIP_CAP_MAX_R` makes against the rect `chip_cap` draws.
const BAND_REGION_BUDGET: f32 = 300_000.0;

/// The band's blurred region LEFT edge — the chip capsule's own left grown [`crate::gfx::BLUR_MARGIN`],
/// clamped to the panel. It used to clamp to 0 and no longer does: the capsule starts at `MARGIN_X`
/// 96 (it was 82 when the chip sat at a 90px margin with no [`TAB_TRACK_PAD`] inset), so the grab
/// begins at 8. Written out because [`GLASS_TRACK_BUDGET_MAX`] is a closed form of what
/// `gfx::blur_region_union` computes, and an assumed-0 left edge silently overcharges it by 16px of
/// track — which is safe but wrong, and wrong in a constant the shipping build reads.
const BAND_REGION_X0: f32 = {
    let x = CHIP_FRAME.x - TAB_TRACK_PAD - crate::gfx::BLUR_MARGIN;
    if x > 0.0 {
        x
    } else {
        0.0
    }
};

/// [`BAND_REGION_BUDGET`] solved for the track width, over the union
/// `[BAND_REGION_X0, (SCR_W + w) / 2 + BLUR_MARGIN] x BAND_REGION_H`.
const GLASS_TRACK_BUDGET_MAX: f32 = 2.0
    * (BAND_REGION_BUDGET / BAND_REGION_H + BAND_REGION_X0
        - (crate::ui::consts::SCR_W * 0.5 + crate::gfx::BLUR_MARGIN));

/// Is the shared tab track wearing glass this frame?
///
/// **Glass is the material.** `/tmp/butaca-flattabs` takes it away, which is how the two are
/// compared on one television without a second binary — and the one thing that made the flat track
/// the answer for a while is gone: the density is no longer a constant that had to be legible over
/// every possible hero at once, so it is not forced up to the flat capsule's own weight. See
/// [`track_alpha_for`].
///
/// The track's geometry budget and the explicit flat-material experiment are the only material
/// refusals. Occlusion and source eligibility are handled by the frame's layer walk.
fn tab_glass_on(track_w: f32) -> bool {
    // **The Litefin bar is a PLATE, not a lens** (owner decision, 2026-12-06). The reference draws
    // `rgba(16,16,16,.88)` across the whole 112px header with a `rgba(255,255,255,.06)` fill on
    // the pill track: at 88% opacity there is nothing left worth blurring, and the blur of a
    // 1920-wide band costs the Mali more per frame than anything else on this screen. The track
    // therefore never takes the material again. `GLASS_TRACK_MAX` and the band arithmetic below
    // stay for the gear, which is still glass, and for the day the owner wants the A/B back:
    // `/tmp/butaca-flattabs` already toggles it without a second binary.
    let _ = track_w;
    false
}

/// Trigger probes are latched; paint must not perform a filesystem stat per surface.
use crate::dev::latched_flag;

latched_flag!(
    /// `/tmp/butaca-flattabs` — the material off, for an A/B against the flat capsule.
    fn flat_tabs_armed = "flattabs";
);
latched_flag!(
    /// `/tmp/butaca-groundlog` — what the sampler read and what density it chose.
    fn ground_log_armed = "groundlog";
);

/// Width/material policy only. Source eligibility belongs to the layer walk.

// Pure glyph-metric memo keyed by the full captured vocabulary: generation, label count and every
// label byte. A PERMANENT entry in `ci/allow/statics.txt`, not an ownership path: every caller
// supplies Bridge-owned `TabLabels`, and a key mismatch deterministically replaces the memo. Like
// `text_view.rs`'s `WRAP_CACHE`, it is never read as logical state.
static mut TAB_CACHE: Option<(u32, Vec<std::ffi::CString>, Vec<f32>, Vec<Option<crate::ui::icons::Icon>>)> = None;

/// The shared strip's captured vocabulary: one entry per pill, in strip order. Supplied by the
/// application. No Browse type is part of the renderer's vocabulary.
///
/// **A destination may be a WORD or a MARK, and `icons` is which** (owner's 2026-11-10 pass: "el
/// menú principal: cambiar Inicio y Favoritos por iconos"). `labels[i]` is the pill's word when
/// `icons[i]` is `None`; when it is `Some(icon)` the pill draws that mark in a square pill and the
/// label is empty - one slot, two kinds of face, and the widths follow the face (`TAB_ICON_PILL_W`
/// for a mark, the measured word plus its padding for a label).
///
/// The Search pill used to be the ONLY mark and it was spelled as an EMPTY LABEL with the icon
/// chosen by position (`i + 1 == n`). That convention could hold exactly one mark, at exactly one
/// place, so the two destinations the owner asked to convert had nowhere to go. The icon is data
/// now: same length as `labels`, so the draw, the hit test and the widths walk one array.
#[derive(Clone, Copy)]
pub(crate) struct TabLabels<'a> {
    pub(crate) generation: u32,
    pub(crate) labels: &'a [String],
    pub(crate) icons: &'a [Option<crate::ui::icons::Icon>],
}

impl TabLabels<'_> {
    /// Is pill `i` a MARK rather than a word? An `icons` slice shorter than `labels` (every
    /// fixture) simply answers "no" past its end.
    fn mark(&self, i: usize) -> Option<crate::ui::icons::Icon> {
        self.icons.get(i).copied().flatten()
    }
}

/// Build glyph runs and widths from an explicitly supplied vocabulary. The application's
/// `ChromeSnapshot` owns those labels; both normal chrome and its scrim lift borrow the same
/// snapshot, so this renderer never reconstructs vocabulary from app globals.
fn tab_metrics_from(labels: &[String], icons: &[Option<crate::ui::icons::Icon>],
    measure: impl Fn(&std::ffi::CStr) -> f32) -> (Vec<CString>, Vec<f32>) {
    let words: Vec<CString> = labels.iter().map(|label| CString::new(label.as_str()).unwrap_or_default()).collect();
    let widths = words.iter().enumerate().map(|(i, word)| {
        // a MARK is a square at the control family's height, because a mark is not measured like
        // a word - the same rule the Search pill has always carried, now keyed on the face.
        if icons.get(i).copied().flatten().is_some() && word.as_bytes().is_empty() {
            // A BARE mark (a library row's Back, Home and Search): the glyph alone, square.
            TAB_ICON_ONLY_W
        } else if icons.get(i).copied().flatten().is_some() {
            TAB_ICON_D + TAB_ICON_GAP + measure(word) + 2.0 * TAB_PILL_PAD
        } else { measure(word) + 2.0 * TAB_PILL_PAD }
    }).collect();
    (words, widths)
}

/// Measure a published vocabulary once when it changes. The same metric rule feeds paint and
/// input geometry; the capability keeps host fixtures independent of a loaded SDL font.
pub(crate) fn tab_widths(labels: &[String], icons: &[Option<crate::ui::icons::Icon>],
    measure: &dyn crate::ui::machine::Measure) -> Vec<f32> {
    tab_metrics_from(labels, icons, |word| {
        crate::kern::layout_width(TAB_TEXT_ROLE, word, TAB_TEXT_SZ, || {
            measure.width_role(word, TAB_TEXT_SZ, false, TAB_TEXT_ROLE)
        })
    })
    .1
}

/// Publish control geometry from the strip's actual scroll and its current destination. Keys
/// come from the container's vocabulary, never from their positions in the width array.
///
/// `scroll` is the strip's current offset (`StripRender::scroll_pos`) — a parameter rather than a
/// static read, since the caller (`app::chrome::ChromeSnapshot::members`) has no `StripRender` of
/// its own to reach into; `app::bridge::Bridge` is the one place both live, and it threads the
/// value through.
pub(crate) fn tab_members(widths: &[f32], keys: &[u32], selected: c_int, focus: TopFocus,
    scroll: f32, out: &mut Vec<crate::ui::containers::tabs::StripMember<u32>>) {
    let index = if focus.pill() >= 0 { focus.pill() } else { selected.max(0) } as usize;
    let target = tab_scroll_target(widths, index, scroll);
    tab_members_at(widths, keys, scroll, target, out);
}

fn tab_members_at(widths: &[f32], keys: &[u32], scroll: f32, target: f32,
    out: &mut Vec<crate::ui::containers::tabs::StripMember<u32>>) {
    debug_assert_eq!(widths.len(), keys.len());
    let drawn = tab_geometry(widths, scroll);
    let resting = tab_geometry(widths, target);
    for (i, (_, &elem)) in widths.iter().zip(keys).enumerate() {
        out.push(crate::ui::containers::tabs::StripMember {
            elem,
            drawn: drawn.pill(i),
            target: resting.pill(i),
            clip: drawn.clip,
        });
    }
}

fn tab_cache_matches(cache: &(u32, Vec<CString>, Vec<f32>, Vec<Option<crate::ui::icons::Icon>>),
    data: TabLabels<'_>) -> bool {
    cache.0 == data.generation && cache.1.len() == data.labels.len()
        && cache.1.iter().zip(data.labels).all(|(a, b)| a.to_bytes() == b.as_bytes())
        && cache.3.len() == data.labels.len()
        && cache.3.iter().zip(data.icons.iter().chain(std::iter::repeat(&None)))
            .all(|(a, b)| *a == *b)
}

/// Run `f` with the tab row's labels + pill widths, rebuilding them when the full vocabulary key
/// changes. Shared by the per-frame scroll step and the draw, so the two cannot measure the strip
/// differently.
///
/// Deliberately a closure and not a `&'static` getter: the borrow points into `TAB_CACHE`, and a
/// nested rebuild would free the `CString`s a caller is still handing to `TabPill` as a raw
/// `*const c_char`. Scoping it here makes that impossible to write by accident — so do NOT call
/// this again from inside `f`.
fn with_tab_metrics_for<R>(data: TabLabels<'_>, f: impl FnOnce(&[CString], &[f32]) -> R) -> R {
    use std::ptr::addr_of_mut;
    let cache = unsafe { &mut *addr_of_mut!(TAB_CACHE) };
    if cache.as_ref().is_none_or(|c| !tab_cache_matches(c, data)) {
        // measure bold (the widest state) so pill widths don't change with focus; pill =
        // label + the season tabs' ±18 padding
        //
        // The `Measure`-threaded twin is `tab_widths`, used while `ChromeSnapshot` publishes input
        // geometry. Paint receives the same captured labels but no `Measure` capability, so these
        // renderer entry points use `LegacyMeasure`; it wraps the same `text_width`, preserving
        // identical glyph widths on both paths.
        use crate::ui::machine::Measure as _;
        let measure = LegacyMeasure;
        let (labels, widths) = tab_metrics_from(data.labels, data.icons, |l| {
            crate::kern::layout_width(TAB_TEXT_ROLE, l, TAB_TEXT_SZ, || {
                measure.width_role(l, TAB_TEXT_SZ, false, TAB_TEXT_ROLE)
            })
        });
        // The Search pill, last. It carries an EMPTY label so nothing here has to special-case a
        // missing entry — `labels.len()` stays the pill count, which is what the draw and the hit
        // test both walk — and a fixed square width, because a mark is not measured like a word.
        let icons = (0..data.labels.len()).map(|i| data.mark(i)).collect();
        *cache = Some((data.generation, labels, widths, icons));
    }
    let (_, labels, widths, _) = cache.as_ref().unwrap();
    f(labels, widths)
}

/// Content width of the whole pill strip: the pills plus the air between them.
fn tab_content_w(widths: &[f32]) -> f32 {
    widths.iter().sum::<f32>() + TAB_GAP * (widths.len() as f32 - 1.0).max(0.0)
}
/// The VISIBLE pill area: the strip's own width until it outgrows [`TAB_VIEW_MAX`], then that.
fn tab_view_w(widths: &[f32]) -> f32 {
    tab_content_w(widths).min(TAB_VIEW_MAX).max(0.0)
}
/// The TRACK's own width — the pill area plus its uniform inset on both sides. What the glass
/// budget is charged against ([`GLASS_TRACK_MAX`]), and what `draw_tab_row` builds its rect from.
fn tab_track_w(widths: &[f32]) -> f32 {
    tab_view_w(widths) + 2.0 * TAB_TRACK_PAD
}

#[derive(Clone, Copy)]
struct TabGeometry<'a> {
    widths: &'a [f32],
    scroll: f32,
    clip: Rect,
    track: Rect,
}

impl TabGeometry<'_> {
    fn pill(&self, i: usize) -> Rect {
        Rect::new(
            self.clip.x + tab_pill_x(self.widths, i) - self.scroll,
            TAB_PILL_Y,
            self.widths.get(i).copied().unwrap_or(0.0),
            TAB_PILL_H,
        )
    }
}

/// The one geometry expression consumed by both paint and the container's keyed members.
fn tab_geometry(widths: &[f32], scroll: f32) -> TabGeometry<'_> {
    let view_w = tab_view_w(widths);
    // **The pill group is LEFT-aligned after the brand** (owner, 2026-12-16: "falta alinear menu a
    // la izquierda"): it starts at the reference's own left slot (`TAB_SLOT_LEFT`, the wordmark's
    // 260 box plus the header's 40 gap) and grows right, scrolling once it reaches `TAB_VIEW_MAX`.
    let x0 = TAB_SLOT_LEFT + TAB_TRACK_PAD;
    let clip = Rect::new(x0, TAB_PILL_Y, view_w, TAB_PILL_H);
    TabGeometry {
        widths,
        scroll,
        clip,
        track: Rect::new(
            x0 - TAB_TRACK_PAD,
            TAB_PILL_Y - TAB_TRACK_PAD,
            view_w + 2.0 * TAB_TRACK_PAD,
            TAB_PILL_H + 2.0 * TAB_TRACK_PAD,
        ),
    }
}
/// Content-space x of pill `i`'s left edge (0 = the strip's start).
fn tab_pill_x(widths: &[f32], i: usize) -> f32 {
    let i = i.min(widths.len());
    widths[..i].iter().sum::<f32>() + TAB_GAP * i as f32
}
/// Scroll offset that brings pill `idx` into the strip's viewport: the minimal scroll-into-view
/// rule the season tabs and every shelf share ([`card_row::reveal`]) — move only when the pill
/// (± one gap of context) would clip, and never past the content ends. Pure, so the "every pill
/// is reachable" invariant is host-testable without a font.
fn tab_scroll_target(widths: &[f32], idx: usize, cur: f32) -> f32 {
    let view_w = tab_view_w(widths);
    let max = (tab_content_w(widths) - view_w).max(0.0);
    if idx >= widths.len() {
        return cur.clamp(0.0, max);
    }
    let x = tab_pill_x(widths, idx);
    let lo = x + widths[idx] + TAB_GAP - view_w; // right edge (+ context) on screen
    let hi = x - TAB_GAP; // left edge (− context) on screen
    crate::ui::card_row::reveal(cur, lo, hi, max)
}

/// Step the strip's horizontal scroll — called once per frame from every bar-wearing screen's
/// update (the draw runs at dt=0, like the profile chip's unfurl). `focused` = the pill holding
/// remote focus or -1, `selected` = the tab whose screen is showing.
///
/// Off the row it tracks the SELECTED pill, and on Home that means the strip returns to the start
/// when focus leaves the band. That is deliberate, and it is where this differs from the season
/// tabs (which HOLD): the way back INTO the band is the profile chip and then the Home pill — its
/// left end — so a strip parked far to the right would be showing pills that the next keypress
/// cannot reach without scrolling back anyway, under a row with no selected tab visible. Reveal
/// is minimal-scroll, so this is a no-op whenever the selected pill is already on screen, which is
/// the whole of the Library screen's life after [`tab_row_reveal_with`] placed it.
///
/// It also steps the row's travelling capsules (`top_strip`) and the profile chip's unfurl
/// (`chip_expand`), off the very same `focus` the scroll reads — so every caller of the shared
/// row gets the motion by construction rather than by remembering to call a second thing.
///
/// The caller resolves the pending destination from its navigation snapshot, not live nav state
/// (no bare `tab_row_update(selected, …)` any more — it used to apply `nav::view_tab` itself
/// before falling to `with_legacy_tab_labels`; `Bridge::update_home_chrome` already reads the
/// pending tab off its own `navigation_presentation()` before calling this).
impl StripRender {
    pub(crate) fn update(&mut self, data: TabLabels<'_>, selected: c_int, focus: TopFocus, dt: f32) {
        let focused = focus.pill();
        // The chip is the bar's other stop, so its unfurl is stepped here rather than by whichever
        // screen happens to own the focus this frame — the same reason the capsules and the track's
        // weight are. It is also why [`TopFocus`] is one value: with a separate `chip: bool` beside
        // `focused`, a screen could hand down a lit chip AND a lit pill.
        self.chip_expand.step(
            if matches!(focus, TopFocus::Chip) { 1.0 } else { 0.0 },
            K_CHIP,
            dt,
        );
        // The bar is CONTINUOUS chrome across the Home↔Library route change and the capsule has to
        // start travelling on the PRESS frame, before the route flips — so the selection is the
        // NAV's pending one whenever there is one, exactly as `library::view_section` is the
        // pending one for that screen's own chips. Resolved HERE, in the one function both screens
        // call, so neither can forget it and the two can never disagree about which pill is lit.
        // (It also carries into `idx` below, so a strip that must SCROLL to reach the destination
        // starts scrolling on the press frame too.)
        let idx = if focused >= 0 { focused } else { selected.max(0) } as usize;
        let cur = self.tab_scroll;
        // Both reads happen inside the ONE `with_tab_metrics` closure — its doc forbids nesting, and
        // the capsules must be placed from the SAME widths the pills are laid out with, so a capsule
        // can never come to rest somewhere no pill is.
        let t = with_tab_metrics_for(data, |_, w| {
            let target = tab_scroll_target(w, idx, cur.pos);
            let span = |i: usize| (i < w.len()).then(|| (tab_pill_x(w, i), w[i]));
            self.top_strip.update(selected, focused, span, SelMark::Travels, dt);
            target
        });
        self.tab_scroll.step(t, K_TAB_SCROLL, dt);
        crate::ui::anim::probe("tabrow.scroll", self.tab_scroll.pos, self.tab_scroll.vel, t, dt);
    }
}

/// Put pill `idx` on screen at once (no glide). For a cut directly into a permanent destination,
/// a long slide on arrival would be motion the user never asked for. Mirrors `detail.rs`'s
/// `tab_hscroll.jump` on a fresh detail page.
///
/// It deliberately does NOT place the capsules. Their own landing rule ([`Capsule::step`]) already
/// jumps an *unplaced* one, which covers the cut-straight-into-a-destination case; leaving a placed
/// case to glide is exactly what makes OK on Home's `Movies` pill read as the selection travelling
/// there rather than blinking there.
///
/// No bare `tab_row_reveal(idx)` any more (it used to jump the legacy Library screen's strip
/// through `with_legacy_tab_labels`): every caller is an owned screen with its own captured
/// `TabLabels`, so every call site already has `data` in hand and goes straight to `_with`.
impl StripRender {
    pub(crate) fn reveal(&mut self, data: TabLabels<'_>, idx: usize) {
        let cur = self.tab_scroll;
        let t = with_tab_metrics_for(data, |_, w| tab_scroll_target(w, idx, cur.pos));
        self.tab_scroll.jump(t);
    }
}

/// Draw the centered pill row. Its [`tab_geometry`] expression is also used by [`tab_members`], so
/// paint, hit clipping and resting pill geometry cannot drift into parallel rect models.
///
/// It takes no `selected`/`focused`: both states are now the strip's travelling capsules, placed
/// once per frame by [`StripRender::update`] from exactly those two values. Passing them here as
/// well would let a screen's draw and its update disagree about which tab is lit — which is
/// precisely the class of bug a single source of the row's state removes.
///
/// No bare `draw_tab_row(p)` any more (it used to draw off `with_legacy_tab_labels`'s cache for
/// the legacy Library screen); every caller now owns its captured `TabLabels` and draws through
/// `Bridge::draw` -> `self.strip.draw(self.chrome.labels(), …)` directly.
impl StripRender {
    pub(crate) fn draw(&mut self, data: TabLabels<'_>, p: Painter, band: &mut TabBand) {
                   // The band's material resets first: every early
                   // return below must leave [`profile_chip_with`] on the flat capsule rather than on the stops some
                   // previous frame solved. See [`BarMaterial`].
    band.material = BarMaterial::Flat;
    with_tab_metrics_for(data, |labels, widths| {
        let n = labels.len();
        if n == 0 {
            return;
        }
        let content_w = tab_content_w(widths);
        let geometry = tab_geometry(widths, self.tab_scroll.pos);
        let view_w = geometry.clip.w;
        // ONE translucent dark capsule contains the whole row — the tvOS tab-bar track. It (not the
        // segments) owns legibility over bright hero art: inside it the segments keep their clean
        // season-tab looks (plain = bare dim text). Sheened for the 1px glass rim. The uniform inset
        // (and so the concentric radii) is [`TAB_TRACK_PAD`], shared with the focused profile chip.
        // The track is the strip's width until the strip outgrows the screen, then it caps and the
        // pills scroll inside it — the track itself never moves.
        let x0 = geometry.clip.x;
        // **No track.** The second comp dropped the capsule the first one wrapped this row in
        // (`#mainnav` has no background, border or padding): its items stand straight on the bar's
        // slab, and only the CURRENT one wears a plate of its own, which the selection capsule
        // below already draws. `TAB_TRACK_PAD` is 0 so the geometry has no inset left to give.
        let track = geometry.track;
        // The dispatcher owns the whole chrome band as one z layer. This widget has no
        // source-pass or modal exclusion: declaration, source and visible walks share this draw.
        // consumed unconditionally: the publisher writes every frame and the reset is what stops a
        // hero standing behind the Library's bar after a route change
        // The PIXELS, sampled at a low rate; the flat app grey when the readback is refused, which
        // is also the honest answer on the two screens that really do have it up there.
        // …and never DURING a route transition: `nav` dips the page under this bar while the bar
        // itself holds still, so those pixels are the app ground fading, not the screen's colour.
        let settled = crate::ui::nav::page_alpha() >= 0.999;
        // **Decided BEFORE the ground is sampled, because it decides whether to sample at all.**
        // `sample_ground` queues five framebuffer copies and reads them back later — so a track
        // that is about to draw FLAT (a popover is up, `flattabs` is armed, or the strip is wider
        // than `GLASS_TRACK_MAX`) must not pay for a number only the glass path consumes. It did,
        // on every screen wearing the bar, for as long as the app was open.
        // **The second comp has no track**, so nothing is solved, sampled or glass-plated for one:
        // the row's items are its only surface. `TAB_TRACK_PAD` is the flag (`0` = no track).
        let glass_on = DRAW_TAB_TRACK && TAB_TRACK_PAD > 0.0 && tab_glass_on(track.w);
        let groundlog = ground_log_armed();
        // …and FASTER while a polarity is being decided: the decision is gated on two independent
        // readings, so the sampler's rate is the decision's rate, and every frame of it is spent
        // showing the material the bar is about to stop being.
        let (cr, cg, cb) = theme::CLEAR_RGB; // the app ground, as the token that names it
        let flat_ground = [cr, cg, cb];
        let ground = if glass_on || groundlog {
            crate::gfx::sample_ground([track.x, track.y, track.w, track.h], settled)
                .unwrap_or(flat_ground)
        } else {
            flat_ground
        };
        // `/tmp/butaca-groundlog` — the density is now a FUNCTION of something invisible, so the
        // instrument that says what it read and what it chose is not optional. It is how the first
        // version of this was caught reading an item's `UltraBlurColors`, which gave
        // (0.30,0.23,0.18)
        // for a hero whose top edge is (0.00,0.68,0.91) and left the bar at its floor.
        if groundlog {
            // A safe atomic rather than `static mut`: a plain sample counter, same shape as
            // the diagnostic counters.
            static LAST: AtomicU32 = AtomicU32::new(0);
            let n = LAST.load(Relaxed);
            if n % 20 == 0 {
                // BOTH weights: the solve is a step twice a second and the drawn one eases to
                // it, so a single number could not tell "the ground moved" from "the bar is still
                // travelling" — which is the whole question this instrument now has to answer.
                // through `track_density` rather than off a static: it is idempotent within a
                // frame, and reading the raw field printed the seed value 0.000 on the one frame
                // the bar had never been drawn — an instrument's first line reading as a bug in the
                // thing it was armed to watch.
                let drawn = track_density(ground, &mut band.density);
                crate::log(&format!(
                    "track_ground rgb={:.3},{:.3},{:.3} L*={:.1} span={:.1} want={:.3} drawn={:.3} rect={:.0},{:.0},{:.0},{:.0}",
                    ground[0], ground[1], ground[2],
                    lstar([ground[0], ground[1], ground[2], 1.0]),
                    crate::gfx::ground_span(),
                    track_alpha_for(ground), drawn,
                    track.x, track.y, track.w, track.h,
                ));
            }
            LAST.store(n.wrapping_add(1), Relaxed);
        }
        if glass_on {
            // The track never moves, so its drawn rect IS its rest rect — no slide to correct for.
            // Hoisted out of the call, because it is now the BAND's face and not just this
            // surface's: [`profile_chip_with`] draws the other half of it from this same `bar_material`
            // field, at the same stops and the same rim weight, off this one solve. See [`BarMaterial`].
            // **The mockup's INKS, at the solver's weight — not a different material.**
            // `#mainnav` is `rgba(19,11,7,.55)` behind a 1px `rgba(255,206,163,.09)` rim with a
            // 14px backdrop blur. Two things in the old face were wrong against the reference:
            // the ink was `g = track_lift(...)` — a LIGHT grey over a light ground, which is what
            // washed this bar out over the demo library's sunset — and the rim was white.
            //
            // So the ink is the reference's warm brown and the rim is its peach, while the ALPHA
            // keeps the solve with the reference's .55 as its floor: over the reference's own dark
            // art the bar is .55 to the bit, and over a bright hero it darkens a touch further,
            // which is the legibility floor this app has always kept (`TRACK_INK_CONTRAST`) and
            // the reference never had to.
            let face = {
                // **The bar's weight is the reference's, full stop** (owner's decision, 2026-11-25,
                // recorded rather than implied). The solve is still stepped — it owns the band's
                // density spring and the groundlog — but its span is now the reference's own .55 at
                // both ends (`TAB_GLASS_TOP`, `TAB_TRACK_A_TOP/BOT`), so what it returns IS .55 and
                // the bar cannot darken with the artwork.
                //
                // What that costs is measured and accepted: the reference's `--muted` ink over a
                // white ground sits at ~3.9:1, and no alpha short of ~0.97 (a black slab) would
                // reach the app's old 4.5:1 floor against an ink this mid-toned. The old floor was
                // reachable only because the old material paired a LIGHT ink with a light lift —
                // the light lift is what washed this bar out against the reference. The mockup is
                // the contract for this bar; contrast over a bright hero is the mockup's own.
                let (gt, _gb) = tab_glass_stops(ground, &mut band.density);
                let a = gt[3];
                let ink = theme::with_a(theme::CHROME_GROUND, a);
                crate::gfx::GlassFace {
                    scrim_top: ink,
                    scrim_bot: ink,
                    rim: theme::CHROME_TRACK_RIM,
                    rim_lit: theme::with_a(
                        theme::CHROME_TEXT,
                        theme::CHROME_TRACK_RIM[3].max(track_rim(gt[3]).1[3]),
                    ),
                    rim_w: 1.0,
                }
            };
            // Material choice is independent of capture success. Both members must visit the
            // same live-source slots even when the renderer falls back for this band.
            band.material = BarMaterial::Glass(face);
            if Glass::DYNAMIC_BACKDROP.backdrop(
                p,
                track,
                0.0,
                track.h * 0.5,
                [1.0, 1.0, 1.0, 1.0],
                // The line and the hairline, no ramp — the design system's rule for this container,
                // and the one the panel treatment gets wrong here: 76px tall has 20px of interior
                // left once a 28px chamfer has run in from both edges, so the "rim" stops being an
                // edge and becomes most of the object.
                crate::gfx::GlassRim::Standing,
                face,
                // The bar is UltraThin by construction: it takes no extra sample, so the page comes
                // through as sharp as the chain left it. Its FROST is not read from the scale at all
                // — `tab_glass_stops` above solves it against the ground every frame.
                theme::Material::UltraThin,
            ) {
                // NOTHING IS DRAWN HERE ANY MORE, and that is the fix. The darkening and the edge —
                // `inset 0 0 0 1px var(--glass-rim), inset 0 1px 0 var(--glass-rim-light)`, the whole
                // of what the design system puts on this container — used to be a SECOND rounded rect
                // over the backdrop, and two surfaces of one shape means two antialiased edges, each
                // blending its own colour against the page. They ride inside the surface now, as its
                // `GlassFace`; `fs_glass.frag` composites scrim then rim then coverage, in that order.
                //
                // The two weights are still one ring: `theme::GLASS_RIM` .14 the whole way round plus
                // the difference up to `theme::GLASS_RIM_LIGHT` .28 on the edge facing the light,
                // boosted by the surface NORMAL so it dies out along each cap's arc. It was a second
                // ring scissored to the top half for one build, and the scissor lands exactly on the
                // widest point of a cap — a hard step from .28 to .14 in the middle of a curve, which
                // reads as the outline snapping off. Reported from a screenshot before it was measured.
                //
                // And the weight TRAVELS with the ground (`track_rim`), because a lit edge is a
                // relationship and not a colour — `theme::GLASS_RIM_MAX` carries that measurement.
                // The ring is white in both weights: it was a PAIR while the track had two
                // polarities, an ink line for the light one and a light line for the dark, and the
                // ink half went with the polarity.
            } else if DRAW_TAB_TRACK {
                // …and the same here: the chain refused, so the flat dark material is what draws —
                // said to the spring, not to the value the spring publishes. See the note below.
                p.rect_rimmed(
                    track,
                    track.h * 0.5,
                    theme::with_a(theme::CHROME_GROUND, theme::CHROME_GROUND_A),
                    theme::with_a(theme::CHROME_GROUND, theme::CHROME_GROUND_A),
                    theme::CHROME_TRACK_RIM,
                    0.0,
                );
            }
        } else {
            // NOT during a blur source pass. `tab_glass_on` is false there by design — the flat
            // track is the right source pixel — but deactivating on that basis makes the NEXT
            // frame's `prepare` see an inactive state, call `activate`, and invalidate the
            // backdrop. The cadence then resets on every source pass instead of following the
            // configured refresh period. The old every-third experiment measured 50 refreshes/s
            // against its intended 20 and an 11% whole-frame regression; the shipping period is
            // now every changed present, but this guard is still what makes the configured policy
            // authoritative rather than an accidental reactivation loop.
            // The flat capsule, which is the same material at its ceiling — there is nothing for
            // this path to say about ink any more. It once wrote the row's POLARITY here, and that
            // was a reported bug twice over: the write clobbered a value the spring owned, so the
            // next frame cut it back, and the hysteresis read the same clobbered value and walked
            // the committed polarity across with it. Both are gone with the polarity itself.
            if DRAW_TAB_TRACK && TAB_TRACK_PAD > 0.0 {
                p.rect_rimmed(
                    track,
                    track.h * 0.5,
                    theme::with_a(theme::CHROME_GROUND, theme::CHROME_GROUND_A),
                    theme::with_a(theme::CHROME_GROUND, theme::CHROME_GROUND_A),
                    theme::CHROME_TRACK_RIM,
                    0.0,
                );
            }
        }
        // A strip wider than its track is a bounded panel, not a scrolling document, so this is the
        // scissor case (see the ui/CLAUDE.md clipping rule): a pill leaving the row is cut at the
        // pill area's edge — which is also the "there is more over there" affordance. Paired below.
        // A non-zero scroll clips too even when the strip fits: the viewport can shrink
        // (sign-out, server switch) and the spring takes a few frames to unwind, and those frames
        // must not paint pills outside the track.
        let view = geometry.clip;
        let sx = self.tab_scroll.pos;
        let scrolls = content_w > view_w + 0.5 || sx.abs() > 0.5;
        if scrolls {
            p.clip(view);
        }
        let env = Env::inert();
        // The selection/focus fills, as ONE travelling capsule each (`top_strip`) rather than a
        // boolean fill per pill. They were placed in content space with `tab_pill_x`, so a single
        // translate puts them and the pills on the same ruler; drawn first, because they are the
        // pills' ground. This strip is NOT plated — it sits inside the tab-bar track above, which
        // already is the ground, so the pills paint no fill of their own at all here.
        let cp = p.translate(x0 - sx, 0.0);
        self.top_strip.draw(
            cp,
            TAB_PILL_Y,
            TAB_PILL_H,
            TabGround::Tracked { glass: glass_on },
        );
        for i in 0..n {
            // ONE prefix sum per pill: `tab_pill_x` is O(i), and it was walked twice here — once for
            // the rect and again for the capsule coverage — so the row re-summed its own width every
            // frame for nothing.
            let px = tab_pill_x(widths, i);
            let r = geometry.pill(i);
            // ONE rule for "is this pill on screen": its rect clipped to the viewport. The clipped
            // rect is what gets recorded for the hit test AND what decides whether to draw at all
            // (a 12-library server would otherwise lay out three rows' worth of text the scissor
            // throws away), so the two can never disagree about a sliver at the edge.
            let vis = r.intersect(view);
            if vis.w > 0.5 {
                // ink comes from how covered this pill is by the capsules above — never from its own
                // booleans, or a mid-travel label could darken toward ACCENT_INK with nothing bright
                // under it (`cap_cover` is the one rule both sides read).
                let (fm, sm) = self.top_strip.mixes((px, widths[i]));
                if let (Some(icon), true) = (data.mark(i), labels[i].as_bytes().is_empty()) {
                    // A bare mark, centred in its square pill.
                    let d = TAB_ICON_D;
                    let ir = Rect::new(r.x + (r.w - d) * 0.5, r.y + (r.h - d) * 0.5, d, d);
                    crate::ui::icons::draw(
                        p,
                        icon,
                        ir,
                        TabPill::mixed_ink_with(StripInks::MOCKUP, fm, sm),
                    );
                } else if let Some(icon) = data.mark(i) {
                    // **A mark AND its word** (Litefin): the glyph leads at the pill's padding edge
                    // and the label follows [`TAB_ICON_GAP`] later, both inked from the same
                    // `mixed_ink` so the pair darkens under the focus capsule as one object.
                    let d = TAB_ICON_D;
                    let ir = Rect::new(r.x + TAB_PILL_PAD, r.y + (r.h - d) * 0.5, d, d);
                    crate::ui::icons::draw(
                        p,
                        icon,
                        ir,
                        TabPill::mixed_ink_with(StripInks::MOCKUP, fm, sm),
                    );
                    let lead = TAB_PILL_PAD + d + TAB_ICON_GAP;
                    let lr = Rect::new(
                        r.x + lead,
                        r.y,
                        (r.w - lead - TAB_PILL_PAD).max(1.0),
                        r.h,
                    );
                    TabPill::new(labels[i].as_ptr(), TAB_TEXT_SZ, lr)
                        .role(TAB_TEXT_ROLE)
                        .kerned(true)
                        .inks(StripInks::MOCKUP)
                        .mix(fm, sm)
                        .draw(&env, p);
                } else {
                    TabPill::new(labels[i].as_ptr(), TAB_TEXT_SZ, r)
                        .role(TAB_TEXT_ROLE)
                        .kerned(true)
                        .inks(StripInks::MOCKUP)
                        .mix(fm, sm)
                        .draw(&env, p);
                }
            }
        }
        if scrolls {
            p.clip_clear();
        }
    })
    }
}

/// Which colour treatment a control (Button / CircleButton) wears. One control widget, four looks —
/// the focus-driven default (every pill and disc in the app, the hero Play button included), a
/// caller-coloured one-off, the keyline pill for a secondary action over video, and the
/// destructive face.
///
/// There used to be a fourth, `Primary`: an always-filled cool-white CTA. It went with
/// `theme::FILL_PRIMARY` in the 2026-08-13 palette sync — **nothing is filled by rank, only by
/// focus**, so a control that lights up while the remote is elsewhere is a lie about where you are,
/// and at ten feet its white was indistinguishable from [`theme::accent()`] anyway. It had no callers
/// by then; the hero Play pill has been `Accent` for months.
#[derive(Clone, Copy)]
pub enum ControlStyle {
    /// Focus-driven: on a keyed page both states take the local [`ControlPalette`] hue (a bright
    /// two-stop focused face and a dark idle face); over video focus is flat ACCENT and idle is a
    /// white film. Dark ink on focus, white ink at rest in both cases.
    Accent,
    /// caller supplies the exact fill + ink.
    Custom { fill: [f32; 4], ink: [f32; 4] },
    /// The **keyline** pill — idle, a hairline outline ([`theme::PILL_KEYLINE`]) knocked out over
    /// a translucent near-black interior ([`theme::PILL_KEYLINE_BG`]), for a secondary action
    /// sitting on SCRIMMED VIDEO, where the KEYED [`Accent`] idle plate reads as a hole in the
    /// picture. Focused it takes the standard Accent treatment, so focus reads identically across
    /// every control in the family.
    ///
    /// **It has no caller, and the problem it was built for is now solved one level up.** Its one
    /// user was the post-play card's *Watch credits*, which lost it at `123cfd89` when that card
    /// was rebuilt as a corner tile; the doc line naming that call site outlived it. The hole in
    /// the picture is what [`ControlGround::Unkeyed`] answers, and it answers it the other way
    /// round — a light FILM over the HUD's ramp rather than a darker plate cut into the frame — for
    /// every control on that ground rather than for one style a call site has to remember to ask
    /// for. Kept because it is the one construction in this family that draws a stroke, and
    /// deleting it would take `Button::plate`'s knockout branch with it; reach for the ground, not
    /// for this, when a control lands on video.
    Keyline,
    /// The **destructive** face — the control that ends something (a decision alert's destructive
    /// answer, e.g. consent's *Delete all local data*).
    ///
    /// Idle it states the hue TWICE: the plate is [`Accent`]'s local idle face carrying
    /// [`theme::DANGER_IDLE_TINT`] of [`theme::DANGER`] (the static fallback is
    /// [`theme::CONTROL_DANGER_IDLE_FILL`]) and
    /// the label is drawn in the danger ink itself. That is not belt-and-braces — at ten feet a
    /// 16% tint on a dark plate is a shade of grey, and the point of the pair is that the action
    /// is NAMED as destructive before the remote ever reaches it. Focused, the hue takes the whole
    /// face: [`theme::DANGER`] fill under [`theme::TEXT_PRIMARY`] ink.
    ///
    /// **There is no keyline, and that is a decision rather than an omission.** A danger-tinted
    /// perimeter was a third signal saying what the plate and the label already say, and the
    /// perimeter sheen every control wears ([`control_rim`]) is a card CONSTANT, not a state — a
    /// style that made it a state would be the one control in the app whose edge means something.
    ///
    /// The invariant to preserve: **the colour is a property of the ACTION, the FILL is still a
    /// property of FOCUS.** Every other control in this family lights up for exactly one reason,
    /// and this one must not become a button that is filled by rank (the reason `Primary` went).
    Danger,
}
/// WHICH GROUND a control is standing on — the second axis beside [`ControlStyle`], and the one
/// thing about a control that the widget itself cannot work out.
///
/// Everything [`ControlStyle`] does assumes the ground can be SAMPLED: the page drew its own
/// artwork, so a control knows what it is sitting on and can be solved against it. The player
/// cannot. The picture lives on the hardware VIDEO PLANE — it never enters our framebuffer, no
/// scrim of ours can dim it, and it is a different image every frame — so nothing about the ground
/// under a HUD control is knowable at draw time except one fact the HUD itself supplies: it laid a
/// black ramp over the video first, so that ground is DARK.
///
/// The design system states this as a CSS scope (`[data-ground="unkeyed"]`, `tokens/colors.css`):
/// a surface standing on video sets it and every control inside switches. There is no scope to
/// inherit through here, so it rides the widget as a builder — [`Button::ground`],
/// [`CircleButton::ground`], [`TransportButton::ground`] — and the player HUD is the only caller
/// that sets it.
///
/// It changes the parts that require KNOWING the ground: `Keyed` accepts a [`ControlPalette`] for
/// both face levels, while `Unkeyed` drops that palette, uses the HUD's light film and stronger
/// idle edge at rest, flattens focus back to [`theme::accent()`] and draws its rim in the accent.
/// Focus still means the same
/// thing on both grounds — bright face, dark ink, pop and cast — but video cannot borrow a hue from
/// pixels this process never sees.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ControlGround {
    /// The app's own pages — a ground we drew and can therefore answer to. Every control that is
    /// not in the player HUD, and the default.
    Keyed,
    /// The VIDEO PLANE, under the HUD's own ramp: ambient tint is disabled, idle becomes the light
    /// film ([`theme::CONTROL_IDLE_FILL_UNKEYED`]) with its visible idle edge
    /// ([`theme::CONTROL_RIM_IDLE_UNKEYED`]); focus keeps that film and its edge is
    /// the accent ring ([`theme::control_focus_ring`]).
    Unkeyed,
}

/// The colours a keyed control derives from its page's local ground sample.
///
/// Home and Detail read the pixels they already rendered under the row — artwork AFTER its scrims,
/// not the server's artwork envelope. The sample's LIGHTNESS never reaches the control: it
/// contributes only OKLCH hue and a fraction of chroma. That is the difference between a white
/// object catching the scene's light and a white chip averaged toward a dark photograph, which
/// turns muddy. A screen computes this once for its control row and copies it into every face.
/// The player may receive one accidentally, but [`ControlGround::Unkeyed`] ignores it by
/// construction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlPalette {
    focus_top: [f32; 4],
    focus_body: [f32; 4],
    idle: [f32; 4],
    spent: [f32; 4],
}

/// How much of the chrome tone an IDLE control carries: enough to read as the same family as the
/// focused one, quiet enough that the focused control still leads.
const IDLE_TINT: f32 = 0.62;
/// The same, over a video plane: a touch more film, since the picture moves under it.
const UNKEYED_IDLE_TINT: f32 = 0.55;


impl ControlPalette {
    /// **The chrome's one lit tone**, fixed rather than derived from artwork: the owner's
    /// 2026-11-10 pass names the colour ("#7373CB"), so the focused face is that colour and the
    /// renderer must not re-derive it from a poster's ambient key. Idle and spent keep the
    /// palette's own roles — this changes the LIT state only.
    pub fn lit() -> Self {
        // **2026-12-14: one focus face for the whole app.** The violet-everywhere pass (2026-11-10,
        // "todos los botones #7373CB") made every control in Ajustes read as selected; the lavender
        // plate replaces it, so this is now the default palette under its old name, kept so
        // callers that ask for "the chrome's lit tone" still compile to the shared face.
        let _ = IDLE_TINT;
        Self::default()
    }
}

impl Default for ControlPalette {
    fn default() -> Self {
        Self::ambient([
            theme::surface_app()[0],
            theme::surface_app()[1],
            theme::surface_app()[2],
        ])
    }
}

impl ControlPalette {
    /// Resolve the design system's local `--ambient-key` into the focused top/body, idle face and
    /// countdown-spent roles. `key` is display-encoded sRGB, matching the renderer's plain 888
    /// framebuffer.
    pub fn ambient(key: [f32; 3]) -> Self {
        let lab = srgb_to_oklab([key[0], key[1], key[2], 1.0]);
        let chroma = lab[1].hypot(lab[2]);
        let (ha, hb) = if chroma > 1e-6 {
            (lab[1] / chroma, lab[2] / chroma)
        } else {
            (0.0, 0.0)
        };
        let keyed = |l: f32, scale: f32, alpha: f32| {
            oklab_to_srgb([l, ha * chroma * scale, hb * chroma * scale], alpha)
        };
        // **The focused face is the lavender plate on every ground** (2026-12-14). It used to be
        // a near-white face tinted by the page's key (`CONTROL_FOCUS_FACE_L` 0.972), which the
        // owner rejected on sight ("no me gusta el blanco de fondo"). The ambient key still tints
        // the IDLE face, so a row at rest keeps belonging to its artwork; focus is one fixed,
        // quieter colour the eye learns once.
        let focus_top = theme::FOCUS_PLATE_TOP;
        let focus_body = theme::FOCUS_PLATE;
        let idle = keyed(
            theme::CONTROL_IDLE_FACE_L,
            theme::CONTROL_IDLE_AMBIENT_C,
            theme::CONTROL_IDLE_FACE_A,
        );
        let spent = theme::mix(
            focus_top,
            theme::surface_app(),
            1.0 - theme::CONTROL_SPENT_FOCUS_W,
        );
        Self {
            focus_top,
            focus_body,
            idle,
            spent,
        }
    }

    fn focus_face(self) -> ([f32; 4], [f32; 4]) {
        (self.focus_top, self.focus_body)
    }
}

/// sRGB → OKLab, following the CSS Color 4 matrices used by relative `oklch(from …)` colors.
fn srgb_to_oklab(c: [f32; 4]) -> [f32; 3] {
    let lin = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(c[0]), lin(c[1]), lin(c[2]));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// OKLab → display-encoded sRGB. If the requested tint falls outside sRGB, reduce CHROMA along the
/// same hue until it fits instead of clipping a channel: clipping would also move the authored
/// lightness, precisely the part of the focus contract artwork is not allowed to change.
fn oklab_to_srgb(c: [f32; 3], alpha: f32) -> [f32; 4] {
    let linear = |lab: [f32; 3]| {
        let l = lab[0] + 0.396_337_78 * lab[1] + 0.215_803_76 * lab[2];
        let m = lab[0] - 0.105_561_346 * lab[1] - 0.063_854_17 * lab[2];
        let s = lab[0] - 0.089_484_18 * lab[1] - 1.291_485_5 * lab[2];
        let (l, m, s) = (l * l * l, m * m * m, s * s * s);
        [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ]
    };
    let in_gamut = |rgb: [f32; 3]| rgb.iter().all(|v| *v >= 0.0 && *v <= 1.0);
    let mut rgb = linear(c);
    if !in_gamut(rgb) {
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..12 {
            let k = (lo + hi) * 0.5;
            let candidate = linear([c[0], c[1] * k, c[2] * k]);
            if in_gamut(candidate) {
                lo = k;
                rgb = candidate;
            } else {
                hi = k;
            }
        }
    }
    let encode = |v: f32| {
        (if v <= 0.003_130_8 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        })
        .clamp(0.0, 1.0)
    };
    [encode(rgb[0]), encode(rgb[1]), encode(rgb[2]), alpha]
}

impl ControlGround {
    /// The idle control face on this ground. The ONE place the two fills are chosen between, so a
    /// widget can never hand-pick the wrong one.
    fn idle_fill(self) -> [f32; 4] {
        match self {
            ControlGround::Keyed => theme::CONTROL_IDLE_FILL,
            ControlGround::Unkeyed => theme::CONTROL_IDLE_FILL_UNKEYED,
        }
    }
}

#[derive(Clone, Copy)]
struct ControlFace {
    top: [f32; 4],
    body: [f32; 4],
    ink: [f32; 4],
    spent: [f32; 4],
}

/// A control's EDGE — the 1px perimeter the design system has always asked every control to wear
/// and which none of them wore.
///
/// **It is a rim and nothing else: no blur, no region, no budget.** A glass FACE was built and
/// looked at on the panel first, and it is not worth its price here — the app's controls sit in the
/// darkest quarter of the frame by construction (the hero wedge is what buys their labels their
/// contrast), so there is nothing behind them to bend. Measured on the dev set's own Home: the
/// blurred face moves a control's pixels by at most 7/255 while this rim moves them by up to 74.
/// Dropping the backdrop also drops the thing that made controls unaffordable — a glass surface is
/// charged for its rectangle unioned with every other, and Home's action row unioned with a glass
/// tab track priced at 3.8x the frame budget. A rim costs one extra fragment op on the perimeter.
///
/// **The weights are the TILE's, plus the container's lamp**: [`theme::CARD_SHEEN`] .22 round the
/// whole perimeter — a card's own edge, because a control face has a card's problem, it sits over
/// artwork nobody chose — and the boost to [`theme::GLASS_RIM_LIGHT`] .28 on the side facing the
/// light, weighted by the surface normal, so a disc's highlight sits on its crown and fades to
/// nothing at its equator. One lamp, the one every card shadow in this app is already cast from.
///
/// The perimeter used to be [`theme::GLASS_RIM`] .14, the GLASS container's line, which was a
/// category error by the design system's own rule: `tokens/glass.css` scopes that pair to a surface
/// you read THROUGH and says in the same breath that every control is flat. A flat control wears the
/// card constant. The crown stays the glass hairline because that is what it is — a specular line
/// from the shared lamp, not a second perimeter — so the edge now runs .22 → .28 instead of
/// .14 → .28, and this rim is the ONLY thing separating a control from its ground since the drop
/// shadow went (`Button::draw`).
///
/// Unconditional on focus, which is the point: the design's rule is that the card constants are not
/// states and the FILL is what focus owns. On the focused near-white `ACCENT` face a white rim is
/// invisible by construction, which is the sign it is an edge and not a fill.
///
/// **[`ControlGround::Unkeyed`] is the one exception, and it is the ground asking, not the state.**
/// Over the video plane both states use the 1.25px unkeyed geometry. Idle takes
/// [`theme::CONTROL_RIM_IDLE_UNKEYED`] because the keyed 1px/.22 card edge disappeared between the
/// light film and the panel's video composition; focus takes
/// [`theme::control_focus_ring`] at the page control's own width. Keyed controls do the same.
fn control_rim(
    p: Painter,
    r: Rect,
    rad: f32,
    top_face: [f32; 4],
    body_face: [f32; 4],
    focused: bool,
    ground: ControlGround,
) {
    let (rim, top, w) = control_rim_spec(focused, ground);
    let outline = face_outline(r);
    if focused {
        // Two passes: the shader ADDS a rim to its fill, which is right for a white sheen and wrong
        // for a hue. Over the video film (translucent white) the accent saturated to white.
        const NONE: [f32; 4] = [0.0; 4];
        p.face_rimmed(r, rad, outline.as_ref(), top_face, body_face, NONE, 0.0, 0.0, None);
        p.face_rimmed(r, rad, outline.as_ref(), NONE, NONE, rim, top, w, None);
        return;
    }
    p.face_rimmed(
        r,
        rad,
        outline.as_ref(),
        top_face,
        body_face,
        rim,
        top,
        w,
        None,
    );
}

/// **The outline a control face of this shape draws to** — the blended capsule
/// ([`crate::ui::pill`]) for anything wider than it is tall, and `None` for a DISC, which this
/// design keeps a circle.
///
/// The test is the SHAPE and not the widget, which is what makes an unfurled [`CircleButton`] come
/// out right for free: at rest it is a circle and takes none of this, and as it opens into a capsule
/// carrying its verb it becomes the same object a [`Button`] is. `None` is also the honest answer
/// for a box that cannot carry the outline at all — the caller has already been handed the stadium
/// radius, which is the design's own fallback.
fn face_outline(r: Rect) -> Option<crate::ui::pill::Pill> {
    (r.w > r.h + 0.5)
        .then(|| crate::ui::pill::solve(r.w, r.h))
        .flatten()
}

/// **The BOX a control face is drawn in, which is not the frame it was laid out with.**
///
/// A capsule's end circle is under half its box ([`theme::PILL_END_R`]), so a box the size of the
/// frame would draw its ends smaller than the control's stated height and a capsule would stop
/// matching a disc beside it. The box carries that deficit instead: every layout number in the app
/// stays exactly what it was, the ends come out at the frame's own height, and the only thing that
/// leaves the frame is the middle of the top and bottom edges — by a quarter of a pixel at this
/// app's control sizes ([`crate::ui::pill`]'s note has the measurement). A DISC is returned
/// untouched.
fn face_box(r: Rect) -> Rect {
    if r.w <= r.h + 0.5 {
        return r;
    }
    let h = crate::ui::pill::box_h(r.h);
    Rect::new(r.x, r.y - (h - r.h) * 0.5, r.w, h)
}

/// **THE FOCUS CAST** — the soft lift a control face takes once the remote is on it, and nothing it
/// wears at rest.
///
/// This file argued for a long time that a control face casts nothing at all, and half of that
/// argument stands: it is held by its EDGE, and two elevations for one control family is what the
/// design system removed. What it got wrong is that FOCUS is an elevation. A fill alone cannot say
/// "the remote is here" over a ground nobody chose — the measured case is an `ACCENT` capsule over
/// a white frame at ~1.2:1 — and the design's answer is [`theme::CONTROL_CAST_FOCUS`], two stops of
/// black under the focused face only. Drawn to the stadium radius rather than to the solved
/// capsule: at a 32px blur the half pixel between the two outlines is far below anything the
/// penumbra resolves.
fn control_cast(p: Painter, r: Rect, rad: f32) {
    for (dy, blur, a) in theme::CONTROL_CAST_FOCUS {
        p.shadow(r, rad, blur, dy, theme::with_a(theme::CARD_SHADOW, a));
    }
}

/// [`control_rim`]'s decision, as `(colour, extra weight on the up-facing edge, stroke width)` and
/// with no painter in it — the one place the two edges are chosen between, so a test can grade the
/// choice without a GL context (nothing on the host draws a pixel).
fn control_rim_spec(focused: bool, ground: ControlGround) -> ([f32; 4], f32, f32) {
    if focused {
        return (theme::control_focus_ring(), 0.0, theme::CONTROL_FOCUS_W);
    }
    if ground == ControlGround::Unkeyed {
        // Preserve the shared lamp's .06 crown step while giving the film enough base edge to
        // survive the TV's separate-plane video composition.
        return (
            theme::CONTROL_RIM_IDLE_UNKEYED,
            theme::GLASS_RIM_LIGHT[3] - theme::CARD_SHEEN[3],
            theme::CONTROL_RIM_IDLE_UNKEYED_W,
        );
    }
    (
        theme::CARD_SHEEN,
        theme::GLASS_RIM_LIGHT[3] - theme::CARD_SHEEN[3],
        theme::CARD_SHEEN_W,
    )
}

impl ControlStyle {
    /// Full face material for this style and ground. A keyed Accent has two focused stops and a
    /// palette-derived idle stop; an unkeyed Accent deliberately flattens back to the fixed video
    /// treatment because no colour can be sampled from that plane.
    fn face(self, focused: bool, ground: ControlGround, palette: ControlPalette) -> ControlFace {
        let flat = |fill, ink, spent| ControlFace {
            top: fill,
            body: fill,
            ink,
            spent,
        };
        match self {
            // Over video focus keeps the idle film and marks itself with the pop and the
            // accent ring: the mockup's hover effect is the small scale, not a white face
            // (owner, 2026-12-16).
            ControlStyle::Accent if ground == ControlGround::Unkeyed && focused => flat(
                theme::CONTROL_IDLE_FILL_UNKEYED,
                theme::CONTROL_IDLE_INK,
                theme::CONTROL_SPENT_FILL,
            ),
            ControlStyle::Accent if ground == ControlGround::Unkeyed => flat(
                // The idle face over video is the light film the unkeyed tokens describe; the
                // violet tint it wore made every transport disc read as already selected.
                { let _ = UNKEYED_IDLE_TINT; theme::CONTROL_IDLE_FILL_UNKEYED },
                theme::CONTROL_IDLE_INK,
                theme::CONTROL_SPENT_FILL,
            ),
            // **`.btn` focus is a small zoom, not a white repaint** (owner, 2026-12-16: "el hover
            // de color blanco ... debería ser un pequeño zoom, no un cambio de color tan radical").
            // The face stays the palette's idle one; the pop and the control edge say "here".
            ControlStyle::Accent => flat(palette.idle, theme::CONTROL_IDLE_INK, palette.spent),
            ControlStyle::Custom { fill, ink } => flat(fill, ink, theme::CONTROL_SPENT_FILL),
            // **`.pill`: the border goes white and nothing else moves.** The pill's own fill is
            // its resting one, which is why both grounds answer the idle face here; the white
            // edge is drawn by `control_rim` from `focused`.
            ControlStyle::Keyline if focused && ground == ControlGround::Keyed => flat(
                theme::PILL_KEYLINE_BG,
                theme::TEXT_HEADING,
                theme::CONTROL_SPENT_FILL,
            ),
            ControlStyle::Keyline if focused => flat(
                theme::PILL_KEYLINE_BG,
                theme::TEXT_HEADING,
                theme::CONTROL_SPENT_FILL,
            ),
            ControlStyle::Keyline => flat(
                theme::PILL_KEYLINE_BG,
                theme::TEXT_HEADING,
                theme::CONTROL_SPENT_FILL,
            ),
            ControlStyle::Danger if focused => {
                flat(theme::DANGER, theme::TEXT_PRIMARY, theme::DANGER)
            }
            ControlStyle::Danger => {
                let idle = if ground == ControlGround::Keyed {
                    theme::mix(palette.idle, theme::DANGER, theme::DANGER_IDLE_TINT)
                } else {
                    theme::CONTROL_DANGER_IDLE_FILL
                };
                flat(idle, theme::CONTROL_DANGER_IDLE_INK, theme::DANGER)
            }
        }
    }

    /// Compatibility projection of the default shelf palette to one `(top fill, ink)` pair. New
    /// painting code uses [`ControlStyle::face`] so it cannot silently discard the focused body's
    /// second stop; this remains for pure state tests and callers that genuinely need one colour.
    pub(crate) fn colors(self, focused: bool, ground: ControlGround) -> ([f32; 4], [f32; 4]) {
        let f = self.face(focused, ground, ControlPalette::default());
        (f.top, f.ink)
    }
}

// ---- Button: a pill with a label, an optional leading icon and an optional TRAILING accessory,
// centered together as one group (icon + gap + label + gap + accessory is centered in the pill).
// Colour per `ControlStyle` (default Accent). The one reusable action button — hero Play (Primary),
// detail/info actions (Accent), etc. ----
pub struct Button {
    pub frame: Rect,
    pub label: *const c_char,
    pub sz: c_int,
    pub icon: Option<crate::ui::icons::Icon>,
    /// The TRAILING accessory glyph — a chevron saying the press opens a list rather than acting
    /// ([`crate::screens::alt_sources`]'s *Also available*). Deliberately its own slot rather than a
    /// second use of [`Button::icon`]: the leading icon is part of the label's own statement (the
    /// Play triangle IS "play"), while this one is a disclosure mark about what the control DOES,
    /// and the two are read in opposite directions. It is the same `›`-family mark
    /// [`crate::ui::table::Row::ticon`] puts at a row's trailing edge, for the same reason.
    pub trailing: Option<crate::ui::icons::Icon>,
    pub focused: bool,
    pub style: ControlStyle,
    /// WHICH GROUND this pill stands on — see [`ControlGround`]. [`Keyed`](ControlGround::Keyed)
    /// unless the caller says otherwise, which is every screen but the player HUD.
    pub ground: ControlGround,
    /// Local page palette. Hero rows publish one from their artwork; flat pages keep the default
    /// shelf key and the video ground ignores it.
    pub palette: ControlPalette,
    /// The FOCUS POP, as a factor on the frame — see [`Button::scale`].
    pub scale: f32,
    /// 0..1 left-to-right FILL sweep across the pill; None = an ordinary button.
    pub progress: Option<f32>,
}
/// [`Button`]'s icon box, as a multiple of its type size, and the icon→label gap. Named because
/// [`Button::pill_w`] measures the same run `Button::draw` lays out — a literal in each would let
/// the two drift.
const BTN_ICON_RATIO: f32 = 1.15;
const BTN_ICON_GAP: f32 = 12.0;
/// Total horizontal air a pill carries around its icon+label run.
pub(crate) const BTN_PILL_AIR: f32 = 68.0;
/// [`ControlStyle::Keyline`]'s stroke width (the design's 1.5 — same weight as [`keyline_chip`]'s).
const BTN_KEYLINE_W: f32 = 1.5;

/// **A pill's content run**: where each present slot of its `[icon] [label] [trailing]` row sits,
/// measured from the run's own left edge, plus the run's total width. The ONE description of that
/// row — `draw` places by it, and both width formulas measure by it.
///
/// **A gap is earned by two things standing on BOTH sides of it.** That rule is the fix for the
/// owner's "el triángulo de play no está centrado": this row used to award the icon→label gap to
/// every pill that had an icon, label or not, so the icon-only Play disc on the detail hero — the
/// one control whose label is empty unless the item has a resume point — centred a run 12px wider
/// than the thing it drew and sat its glyph **6px left of the disc's centre** (measured on the
/// simulator: glyph box centre 5.4px left of the disc's, centroid 7.4px). Nothing else moved: an
/// icon beside a word, two icons with no word, a word with a trailing chevron all keep exactly the
/// spacing they had.
pub(crate) struct ContentRun {
    /// `(offset from the run's left edge, box size)` of the leading icon.
    pub(crate) icon: Option<(f32, f32)>,
    /// Offset of the label's own left edge.
    pub(crate) label: f32,
    /// `(offset from the run's left edge, box size)` of the trailing accessory.
    pub(crate) trailing: Option<(f32, f32)>,
    /// The run's total width — what [`Button::pill_w`] adds [`BTN_PILL_AIR`] to.
    pub(crate) w: f32,
}

pub(crate) fn content_run(sz: c_int, icon: bool, advance: f32, trailing: bool) -> ContentRun {
    let box_sz = sz as f32 * BTN_ICON_RATIO;
    let has_label = advance > 0.0;
    let mut x = 0.0;
    let icon = icon.then(|| {
        let at = x;
        x += box_sz;
        if has_label || trailing {
            x += BTN_ICON_GAP;
        }
        (at, box_sz)
    });
    let label = x;
    x += advance;
    let trailing = trailing.then(|| {
        if has_label {
            x += BTN_ICON_GAP;
        }
        let at = x;
        x += box_sz;
        (at, box_sz)
    });
    ContentRun { icon, label, trailing, w: x }
}

impl Button {
    pub fn new(label: *const c_char, sz: c_int, frame: Rect) -> Self {
        Self {
            frame,
            label,
            sz,
            icon: None,
            trailing: None,
            focused: false,
            style: ControlStyle::Accent,
            ground: ControlGround::Keyed,
            palette: ControlPalette::default(),
            scale: 1.0,
            progress: None,
        }
    }
    /// The [FOCUS POP](CTRL_FOCUS_SCALE), about the capsule's centre — normally [`CtlPop::scale`],
    /// which already folds the press dip in. `1.0` is the resting control.
    ///
    /// The pill's TYPE does not scale with it, for the reason [`CircleButton::scale`] gives: the
    /// size ladder has no rung between 28 and 32 and text may not sit between rungs. So the plate
    /// and its icon grow and the label keeps its measured width, which is also what keeps the
    /// centred `[icon + gap + label]` run centred through the pop.
    pub fn scale(mut self, s: f32) -> Self {
        self.scale = s;
        self
    }
    pub fn icon(mut self, i: crate::ui::icons::Icon) -> Self {
        self.icon = Some(i);
        self
    }
    /// Give this pill a trailing accessory — see [`Button::trailing`].
    pub fn trailing_icon(mut self, i: crate::ui::icons::Icon) -> Self {
        self.trailing = Some(i);
        self
    }
    pub fn focused(mut self, f: bool) -> Self {
        self.focused = f;
        self
    }
    pub fn style(mut self, s: ControlStyle) -> Self {
        self.style = s;
        self
    }
    /// Stand this pill on a named [`ControlGround`] — [`Unkeyed`](ControlGround::Unkeyed) for the
    /// player HUD, whose ground is the video plane and cannot be sampled. Nothing else needs it.
    pub fn ground(mut self, g: ControlGround) -> Self {
        self.ground = g;
        self
    }
    /// Answer to a page-drawn ground with the palette it published for this control row.
    pub fn palette(mut self, palette: ControlPalette) -> Self {
        self.palette = palette;
        self
    }

    /// The width this button wants for `label` at type size `sz`: its own content run (icon box +
    /// gap + label, per [`BTN_ICON_RATIO`]/[`BTN_ICON_GAP`]) plus one air budget. The LAYOUT
    /// companion to `draw`, which only ever centres that same run in the frame it is handed — so
    /// the two read the same constants and cannot drift.
    ///
    /// ONE formula for every pill in the product, because they all relabel from state and a fixed
    /// frame that fits the short word crams the long one against its own capsule ends: both hero
    /// rows ("Play"/"Continue", "Play"/"Resume") pass `icon: true`, and Home's status-screen Retry
    /// control passes `false`. That flag is the whole reason this takes one — an icon-less pill
    /// measured with an icon box gets a slug of air it never fills, which is why the earlier
    /// icon-only version had to send such callers off to `text::text_width` on their own. A second
    /// sizing path is exactly the drift this file exists to prevent.
    pub fn pill_w(label: *const c_char, sz: c_int, icon: bool) -> f32 {
        Self::pill_w_full(label, sz, icon, false)
    }

    /// [`Button::pill_w`] with the TRAILING accessory counted too — the same one formula, taking
    /// both of the button's optional slots rather than growing a second sizing path beside it (the
    /// drift this file exists to prevent, and the exact reason `pill_w` gained its `icon` flag).
    /// An accessory occupies one more icon box and one more gap, which is what [`Button::draw`]
    /// lays out below.
    pub fn pill_w_full(label: *const c_char, sz: c_int, icon: bool, trailing: bool) -> f32 {
        // The `Measure`-threaded twin is `pill_w_measured`, just below. This raw form has to stay
        // measure-less: its own caller `StatusOverlay::action_frame` is reached from
        // `impl View for StatusOverlay` (`View::draw` takes no `Measure`, and reshaping that shared
        // retained-leaf trait is out of this lane's scope) as well as from a host test that
        // deliberately compares this exact formula against `RawTextMeasure`. `TtfMeasure` wraps the
        // identical `text_width` this line called directly.
        use crate::ui::machine::Measure as _;
        let advance = LegacyMeasure.width(
            unsafe { std::ffi::CStr::from_ptr(label) },
            sz,
            true,
        );
        Self::pill_w_from_advance(advance, sz, icon, trailing)
    }

    pub(crate) fn pill_w_measured(label: &core::ffi::CStr, sz: c_int, icon: bool, trailing: bool,
        measure: &dyn crate::ui::machine::Measure) -> f32 {
        Self::pill_w_from_advance(measure.width(label, sz, true), sz, icon, trailing)
    }

    fn pill_w_from_advance(advance: f32, sz: c_int, icon: bool, trailing: bool) -> f32 {
        content_run(sz, icon, advance, trailing).w + BTN_PILL_AIR
    }

    /// Turn the pill into its own countdown: `frac` of its width is filled with the accent the
    /// install picked, the rest with the button's normal face, so time reads as a sweep across the
    /// control itself instead of a separate rail beside it.
    ///
    /// **Progress and focus are separate channels, deliberately.** The first version drew the
    /// filled part as the FOCUSED face and the rest as the idle one, which collapsed the two: a
    /// focused counting button was pixel-identical to an unfocused idle one at t=0, and the label's
    /// ink flipped at the sweep line — bisecting a word with a hard edge, which from a couch reads
    /// as a torn glyph atlas rather than a timer. Now the face is drawn once, at its true focus
    /// state, and only the FILL BEHIND the label changes. The ink holds too, except over the light
    /// accents (lime, amber), where white cannot be read: see [`Button::sweep`].
    pub fn progress(mut self, frac: f32) -> Self {
        self.progress = Some(frac);
        self
    }

    /// The countdown sweep's `(fill, ink)`: the accent, and the ink that reads on it.
    fn sweep() -> ([f32; 4], [f32; 4]) {
        (theme::accent(), theme::ink_on_accent())
    }

    /// The pill's filled background, including the countdown sweep when one is set. Takes the rect
    /// rather than reading `self.frame`, because the drawn plate is the POPPED one
    /// ([`Button::scale`]) and the sweep has to ride it.
    fn plate(&self, p: Painter, r: Rect, face: ControlFace) {
        // The DRAWN box, which is not the laid-out frame: a capsule's ends are under half its box,
        // so the box carries the deficit and the ends come out at the frame's own height
        // (`face_box`). A stadium and a disc are returned untouched.
        let b = face_box(r);
        let rad = b.h * 0.5;
        if matches!(self.style, ControlStyle::Keyline) && !self.focused {
            let rad = r.h * 0.5;
            // the knockout: stroke colour first, then the interior inset by it — the SDF has no
            // stroke-only mode (`keyline_chip`'s construction); `bg` here is
            // `colors()`'s translucent interior, not a repaint of the ground (there is none over
            // live video — see `theme::PILL_KEYLINE_BG`)
            p.rrect(r, rad, rad, theme::PILL_KEYLINE);
            let s = BTN_KEYLINE_W;
            p.rrect(
                Rect::new(r.x + s, r.y + s, r.w - 2.0 * s, r.h - 2.0 * s),
                rad - s,
                rad - s,
                face.top,
            );
        } else {
            // FOCUS is an elevation as well as a fill — see `control_cast`. Under the face, so the
            // near-opaque focused plate covers everything the shadow's own interior cut leaves.
            if self.focused {
                control_cast(p, b, rad);
            }
            control_rim(p, b, rad, face.top, face.body, self.focused, self.ground);
        }
        let Some(frac) = self.progress else { return };
        let w = b.w * frac.clamp(0.0, 1.0);
        if w <= 0.0 {
            return;
        }
        // Scissor so the sweep inherits the capsule's rounded ends instead of a square edge; it is
        // GLOBAL GL state, so it is set and cleared inside this one draw and never left armed. The
        // sweep is drawn to the same OUTLINE with no edge of its own: a stadium here would spill
        // outside the capsule at the ends, which is precisely where a countdown is watched.
        p.clip(Rect::new(b.x, b.y, w, b.h));
        let (spent, _) = Self::sweep();
        p.face_rimmed(
            b,
            rad,
            face_outline(b).as_ref(),
            spent,
            spent,
            [0.0; 4],
            0.0,
            0.0,
            None,
        );
        p.clip_clear();
    }
}
/// **A standalone control face for a caller outside this module** — the same plate
/// [`Button::plate`] draws (the capsule outline, the edge sheen, and the focus cast), for a control
/// whose layout does not fit `Button`'s one-label-two-icons shape and so cannot be a `Button`
/// itself. [`super::linked_heading`] uses it for its entry and heading presentations: independent
/// text runs (label, separator, count) and a trailing chevron, drawn by hand rather than through
/// `Button::icon`/`label`/`trailing_icon`. It used to fill itself with a bare `Painter::rrect`/
/// `rrect_sheened` — a plain rounded rect with no capsule outline, no edge sheen and no focus cast,
/// the one pill-shaped control in the app that skipped the construction [`control_rim`] gives every
/// other one (`CircleButton`, `TransportButton`, `TabPill`'s standalone `ground()` style, `Button`
/// itself). Flat fill only — `top` and `body` the same colour — because that caller has never
/// needed the gradient the two-tone [`ControlFace`] exists for; hand it a real `ControlFace` if one
/// ever does.
pub(crate) fn draw_control_face(
    p: Painter,
    r: Rect,
    fill: [f32; 4],
    focused: bool,
    ground: ControlGround,
) {
    let b = face_box(r);
    let rad = b.h * 0.5;
    if focused {
        control_cast(p, b, rad);
    }
    control_rim(p, b, rad, fill, fill, focused, ground);
}
impl View for Button {
    fn draw(&self, _e: &Env, p: Painter) {
        let r = self.frame.scaled(self.scale);
        let face = self.style.face(self.focused, self.ground, self.palette);
        let ink = face.ink;
        // **Nothing at REST, a lift on FOCUS** — `plate` draws [`control_cast`] under the face and
        // only when the remote is on it. A control face is held by its EDGE ([`control_rim`], the
        // card's own .22 sheen) and that is the whole of its resting elevation; what it wears when
        // focused is fill, pop AND cast.
        //
        // This file used to argue for neither, and the measured case it kept written down is the one
        // that decided it: an ACCENT capsule over a WHITE frame measures ~1.2:1 against its
        // surround, so the plate disappears and only the dark label is left floating. The rim's own
        // weight was the answer offered, and a rim cannot be one — a near-white line on a near-white
        // ground has nothing to separate. `theme::CONTROL_CAST_FOCUS` is what the design system
        // asks for, and it is still ONE elevation for the family: the resting control casts
        // nothing, which is the half of that rule worth keeping.
        self.plate(p, r, face);
        // center the [icon + gap + label] group in the pill; the label sits on the pill centre by
        // its cap band, so descenders (the g's in "From Beginning") don't drag the caps upward
        let ty = crate::text::text_vcenter_y(self.sz, 1, r.y + r.h * 0.5);
        // `Button` draws through the generic retui `View::draw` (no `Measure` parameter; see the
        // identical note on `TabPill::draw` above). `TtfMeasure` wraps the same `text_width`.
        let tw = {
            use crate::ui::machine::Measure as _;
            LegacyMeasure.width(
                unsafe { std::ffi::CStr::from_ptr(self.label) },
                self.sz,
                true,
            )
        };
        // the WHOLE run is centred — accessory included — which is why `pill_w_full` measures it:
        // sizing the pill without the chevron and then drawing one would push the label off-centre
        let run = content_run(self.sz, self.icon.is_some(), tw, self.trailing.is_some());
        let gl = r.cx() - run.w * 0.5;
        if let (Some(icon), Some((at, sz))) = (self.icon, run.icon) {
            crate::ui::icons::draw(
                p,
                icon,
                Rect::new(gl + at, r.y + (r.h - sz) * 0.5, sz, sz),
                ink,
            );
        }
        let (_, sweep_ink) = Self::sweep();
        match self.progress {
            Some(frac) if sweep_ink != ink => {
                // Split at the same x the plate splits at, so each half stands on its own fill.
                let b = face_box(r);
                let w = b.w * frac.clamp(0.0, 1.0);
                for (x, w, ink) in [(b.x, w, sweep_ink), (b.x + w, b.w - w, ink)] {
                    if w > 0.0 {
                        p.clip(Rect::new(x, b.y, w, b.h));
                        p.text(self.label, gl + run.label, ty, self.sz, ink, 0, 1);
                        p.clip_clear();
                    }
                }
            }
            _ => {
                p.text(self.label, gl + run.label, ty, self.sz, ink, 0, 1); // left-aligned after the icon
            }
        }
        if let (Some(acc), Some((at, sz))) = (self.trailing, run.trailing) {
            crate::ui::icons::draw(
                p,
                acc,
                Rect::new(gl + at, r.y + (r.h - sz) * 0.5, sz, sz),
                ink,
            );
        }
    }
}

// ---- Badge: the small rounded metadata chip (CC / SDH / AD / FORCED / codec tags), with an
// OPTIONAL leading glyph. ONE leaf for the track-menu rows, the Info card meta line, the detail
// About column and the episode filmstrip's duration pill, so the chip look can't drift. Cap-band-
// centred bold CAPTION label; width hugs the label with a floor so short tags (CC) still read as a
// chip. Returns the drawn width so callers can flow chips inline. ----
pub(crate) enum BadgeStyle {
    /// 2px border + knockout interior: label in `col`, ring in `border`, interior filled `bg` (the
    /// surface behind the chip — keeps the outline clean over a light focus pill or a dark panel).
    ///
    /// The ring is its OWN colour because the design system makes it one: a table row's chip is
    /// `border: 2px solid (focused ? --accent-ink : --overlay-border)` with `color: ink`, i.e. the
    /// stroke is a keyline and only the label carries the row's ink. Both callers passed `col` for
    /// both, so every chip off a focus pill outlined at full [`theme::TEXT_PRIMARY`] — nearly twice
    /// the ink the contract gives it, which is what made a FORCED/SDH tag read as loud as the track
    /// name beside it. [`theme::OVERLAY_BORDER`] is the value, and its own doc has said
    /// "outlined-badge / meta-badge border" the whole time it had no consumer.
    Outlined {
        col: [f32; 4],
        border: [f32; 4],
        bg: [f32; 4],
    },
    /// solid translucent fill ([`theme::BADGE_FILL`]), label in [`theme::TEXT_HEADING`] — the
    /// About column's accessibility chips.
    Filled,
    /// A CAPSULE that rides on ARTWORK: the idle-control pair ([`theme::CONTROL_IDLE_FILL`] face,
    /// [`theme::CONTROL_IDLE_INK`] ink) and fully rounded ends — the same surface
    /// [`watched_badge`]'s disc wears, so a chip and a disc laid over the same still read as one
    /// family. Deliberately NOT [`BadgeStyle::Filled`]: that chip's translucent light fill is
    /// legible in a dark text column and disappears over a bright thumbnail.
    ///
    /// Its ink is NEUTRAL on purpose. Amber (`RESUME_*`) is the app's one watched-STATE hue, and a
    /// chip in that hue over a tile that already carries a state mark would be a second, competing
    /// claim about the same item (see `ui/CLAUDE.md`'s one-vocabulary rule).
    OverArt,
}
/// The chip's height — one band for every style, so a row mixing them stays on one line. Public
/// because a caller that pins a chip to an edge (the episode still's duration pill) needs to know
/// how tall the thing it is placing is.
pub(crate) const BADGE_H: f32 = 34.0;
/// A leading glyph's box, at the label's own type size — a touch over its cap height, the same
/// relationship [`rating_group`]'s verdict mark has to its score. Deliberately smaller than
/// [`Button`]'s `sz * BTN_ICON_RATIO`: this chip is half a button's height, so a button-proportioned
/// glyph would fill it edge to edge.
const BADGE_ICON: f32 = theme::size::CAPTION as f32;
/// Glyph → label air. They are one run, so the tightest rung (as in [`rating_group`]).
const BADGE_ICON_GAP: f32 = theme::space::XS;

/// pixel width [`badge`] will occupy for `text` (+ `icon`) — the layout companion (e.g. reserving
/// the inline-chip run so a row label elides before it). The icon's band is added OUTSIDE the
/// short-tag floor, so a bare "CC" still measures its minimum and a glyphed chip still fits both.
pub(crate) fn badge_w(
    text: &str,
    icon: Option<crate::ui::icons::Icon>,
    measure: &dyn crate::ui::machine::Measure,
) -> f32 {
    const PAD: f32 = 12.0;
    const MIN_W: f32 = 56.0;
    let lead = if icon.is_some() {
        BADGE_ICON + BADGE_ICON_GAP
    } else {
        0.0
    };
    (measure.width_str(text, theme::size::CAPTION, true) + 2.0 * PAD).max(MIN_W) + lead
}
/// Draw one chip with its LEFT edge at `x`, vertically centred on `cy`; returns its width.
pub(crate) fn badge(
    p: Painter,
    x: f32,
    cy: f32,
    text: &str,
    icon: Option<crate::ui::icons::Icon>,
    style: BadgeStyle,
    measure: &dyn crate::ui::machine::Measure,
) -> f32 {
    let lc = match std::ffi::CString::new(text) {
        Ok(c) => c,
        Err(_) => return 0.0,
    };
    let sz = theme::size::CAPTION;
    let w = badge_w(text, icon, measure);
    let r = Rect::new(x, cy - BADGE_H * 0.5, w, BADGE_H);
    let ink = match style {
        BadgeStyle::Outlined { col, border, bg } => {
            let bw = 2.0f32;
            p.rrect(r, 6.0, 6.0, border); // keyline
            p.rrect(
                Rect::new(r.x + bw, r.y + bw, r.w - 2.0 * bw, r.h - 2.0 * bw),
                5.0,
                5.0,
                bg,
            );
            col
        }
        BadgeStyle::Filled => {
            // Drawn as the shared OUTLINE tag since 2026-12-14 (see [`theme::BADGE_RIM`]); the
            // variant keeps its name so callers that ask for "a meta tag" are unchanged.
            p.rring(r, 7.0, theme::BADGE_RIM_W, theme::BADGE_RIM);
            theme::TEXT_HEADING
        }
        BadgeStyle::OverArt => {
            let rad = r.h * 0.5;
            p.rrect(r, rad, rad, theme::CONTROL_IDLE_FILL);
            theme::CONTROL_IDLE_INK
        }
    };
    let ty = crate::text::text_vcenter_y(sz, 1, cy);
    // [glyph + gap + label] centred in the chip as ONE run — the same composition `Button::draw`
    // uses, so a chip and a pill put their icon in the same optical place. With no icon `lead` is 0
    // and this collapses to the label centred on its own, which is what it always did.
    let lead = if icon.is_some() {
        BADGE_ICON + BADGE_ICON_GAP
    } else {
        0.0
    };
    let tw = measure.width(&lc, sz, true);
    let gl = r.cx() - (lead + tw) * 0.5;
    if let Some(i) = icon {
        crate::ui::icons::draw(
            p,
            i,
            Rect::new(gl, cy - BADGE_ICON * 0.5, BADGE_ICON, BADGE_ICON),
            ink,
        );
    }
    p.text(lc.as_ptr(), gl + lead, ty, sz, ink, 0, 1); // left-aligned after the glyph
    w
}

// ---------------------------------------------------------------------------------------
// ---- Rating row: one PROVIDER's scores under the provider's name in words.
//
// Rewritten 2026-08-02 from `Details Screen.dc.html`. It used to draw one badge per score, each
// behind that provider's own brand mark — Rotten Tomatoes' fruit and popcorn tub as tinted
// silhouettes, IMDb and TMDB as logotype chips in their brand colours. All of that is gone:
//
//   * the RT marks had no licensing route (see `ui/icons.rs`), and
//   * the chips were reproducing two more brands' logotypes to solve a problem — "whose score is
//     this?" — that a WORD solves for free, and that naming the provider solves *lawfully*, since
//     referential use needs no licence where a mark does.
//
// So a group is: the provider's name as a quiet MICRO caption in TEXT_TERTIARY, then its score or
// scores. That inverts what carried the colour. Before, four saturated brand marks competed with
// the hero art and with each other; now the captions recede to caption weight and the ONLY colour
// left in the row is the verdict — a red or gold or hollow tomato, a green or drained crowd. The
// row reads as one rhythm instead of four logos.
//
// Rotten Tomatoes is ONE group with two scores under one caption, because critics and audience are
// two readings from one source; IMDb and TMDB are one score each. That is also why this draws a
// GROUP rather than a badge: the caption is shared, so the unit that knows how to lay itself out
// is the provider, not the score.
// ----

/// Mark box (px). A little over the meta line's cap height so a 26-unit silhouette still resolves
/// at couch distance — these marks carry the VERDICT, and a source glyph has to be legible enough to
/// be read as a mark rather than as ornament.
pub(crate) const RATING_MARK_D: f32 = 30.0;
/// Glyph → its score. They are one unit, so it stays tight.
const RATING_GAP: f32 = 10.0;
/// Provider caption → the first score under it.
const RATING_CAPTION_GAP: f32 = 12.0;
/// Score → the next glyph in the SAME group (Rotten Tomatoes' critic → audience). Wider than
/// [`RATING_GAP`] so the two pairs read as two readings rather than one run of four things.
const RATING_PAIR_GAP: f32 = 14.0;

/// One colour layer of a rating mark — a mask and the tint it is painted in. Marks are two-tone
/// (body + calyx), and the rasterizer renders a MASK, so a mark is a slice rather than one icon.
pub(crate) type MarkLayer = (crate::ui::icons::Icon, [f32; 4]);

/// **The mark a score wears for its VERDICT** — the tomato's three readings for Rotten Tomatoes'
/// critics (ripe, certified, drained) and the crowd for its audience. Empty where the server sends
/// no verdict: IMDb and TMDB have one mark each and their number is the whole statement, and the
/// undecided percentages (`Critic`, the plugin's two) are named in words instead (issues #317,
/// #368, #370).
///
/// This is the ONE place the art-to-glyph mapping lives: both the detail hero's strip and the
/// pre-playback window read it, so the same score cannot wear two different marks.
pub(crate) fn rating_verdict_mark(art: crate::metadata::RatingArt) -> &'static [MarkLayer] {
    use crate::metadata::RatingArt as A;
    use crate::ui::icons::Icon;
    static FRESH: &[MarkLayer] = &[
        (Icon::Tomato, theme::RATING_FRESH),
        (Icon::TomatoCalyx, theme::RATING_LEAF),
    ];
    static CERTIFIED: &[MarkLayer] = &[
        (Icon::Tomato, theme::RATING_CERTIFIED),
        (Icon::TomatoCalyx, theme::RATING_LEAF),
    ];
    static ROTTEN: &[MarkLayer] = &[
        (Icon::TomatoHollow, theme::RATING_MUTED),
        (Icon::TomatoCalyx, theme::RATING_MUTED),
    ];
    static CROWD_UP: &[MarkLayer] = &[(Icon::Crowd, theme::RATING_AUDIENCE)];
    static CROWD_DOWN: &[MarkLayer] = &[(Icon::Crowd, theme::RATING_MUTED)];
    match art {
        A::TomatoFresh => FRESH,
        A::TomatoCertified => CERTIFIED,
        A::TomatoRotten => ROTTEN,
        A::PopcornUpright => CROWD_UP,
        A::PopcornSpilled => CROWD_DOWN,
        A::Imdb | A::Tmdb | A::Community => &[],
        // The critics' percentage has no mark and no verdict: which tomato it earns is a threshold
        // the server never sends on that field, and inventing one is what #317 refused. The
        // pre-playback window draws it as the number it is (#368).
        A::Critic => &[],
        // The plugin's named sources send a number and name the provider, never a badge (#370);
        // they take [`rating_source_mark`]'s glyph at the head of their group instead of a verdict
        // mark beside the number.
        A::TomatoScore | A::PopcornScore | A::Trakt | A::Metacritic | A::Letterboxd
        | A::RogerEbert | A::MyAnimeList | A::AniList => &[],
    }
}

/// **The glyph that NAMES a rating's source**, drawn at the head of its group — before the caption,
/// because it is the caption's subject rather than a statement about the number under it.
///
/// Rotten Tomatoes' two percentages get their two words as marks, the tomato for the critics and the
/// popcorn for the audience. Every other named source keeps a text-only row: a glyph nobody can read
/// without a key is worse than the name it would stand in for, and the plugin's other providers are
/// not household shapes.
///
/// It is the same fruit as [`rating_verdict_mark`]'s and deliberately not the same ink: this is
/// [`theme::RATING_SOURCE`], because fresh or rotten is a threshold the plugin does not send and a
/// verdict tint here would state one.
pub(crate) fn rating_source_mark(art: crate::metadata::RatingArt) -> &'static [MarkLayer] {
    use crate::metadata::RatingArt as A;
    use crate::ui::icons::Icon;
    static TOMATO: &[MarkLayer] = &[
        (Icon::Tomato, theme::RATING_SOURCE),
        (Icon::TomatoCalyx, theme::RATING_SOURCE),
    ];
    static POPCORN: &[MarkLayer] = &[(Icon::Popcorn, theme::RATING_SOURCE)];
    match art {
        A::TomatoScore => TOMATO,
        A::PopcornScore => POPCORN,
        _ => &[],
    }
}

/// One score inside a provider group: the mark that carries its verdict, and the score as text.
/// `mark` is empty for a provider that has no verdict to draw (IMDb, TMDB), their number IS the
/// whole statement, and inventing a glyph for them is what put a meaningless star here before.
///
/// A glyph that names the SOURCE rather than judging the score is not a cell mark: it heads the
/// group, see [`rating_group`]'s `lead` and [`rating_source_mark`].
pub(crate) struct RatingCell<'a> {
    pub(crate) mark: &'a [MarkLayer],
    pub(crate) value: &'a str,
    /// Trailing unit set a rung down in tertiary ink — IMDb's "/10". A percentage carries its own
    /// "%" inside `value`, because there the unit is part of the number rather than a scale note.
    pub(crate) suffix: &'a str,
}

/// Width [`rating_group`] will occupy. Measure before drawing so a row can stop at a margin
/// instead of running a group off the panel (same contract as `badge`/`badge_w`).
pub(crate) fn rating_group_w(
    caption: &str,
    lead: &[MarkLayer],
    cells: &[RatingCell],
    measure: &dyn crate::ui::machine::Measure,
) -> f32 {
    if caption.contains('\0') {
        return 0.0;
    }
    let mut w = if lead.is_empty() {
        0.0
    } else {
        RATING_MARK_D + RATING_GAP
    };
    w += measure.width_str(caption, theme::size::MICRO, true) + RATING_CAPTION_GAP;
    for (i, cell) in cells.iter().enumerate() {
        if i > 0 {
            w += RATING_PAIR_GAP;
        }
        if !cell.mark.is_empty() {
            w += RATING_MARK_D + RATING_GAP;
        }
        if !cell.value.contains('\0') {
            w += measure.width_str(cell.value, theme::size::LABEL, true);
        }
        if !cell.suffix.contains('\0') {
            w += measure.width_str(cell.suffix, theme::size::MICRO, true);
        }
    }
    w
}

/// The provider caption that heads a score, drawn with its LEFT edge at `x` and **on the SCORE's
/// baseline** rather than on its own centre: the design aligns the row by baseline
/// (`align-items:baseline`), so a MICRO caption beside a LABEL number must share the number's
/// baseline or it floats. Returns the advance INCLUDING the gap to the first score, so a caller
/// that heads a score of its own (the star row) lands on the same rhythm.
pub(crate) fn rating_caption(
    p: Painter,
    x: f32,
    cy: f32,
    caption: &str,
    measure: &dyn crate::ui::machine::Measure,
) -> f32 {
    let Ok(cap) = std::ffi::CString::new(caption) else {
        return 0.0;
    };
    let base = crate::text::baseline_y(
        theme::size::MICRO,
        1,
        theme::size::LABEL,
        1,
        crate::text::text_vcenter_y(theme::size::LABEL, 1, cy),
    );
    p.text(cap.as_ptr(), x, base, theme::size::MICRO, theme::TEXT_TERTIARY, 0, 1);
    measure.width(&cap, theme::size::MICRO, true) + RATING_CAPTION_GAP
}

/// Draw one provider's group with its LEFT edge at `x`, centred on `cy`; returns its width.
///
/// `lead` is the glyph that names the SOURCE, drawn before the caption and consuming the same gap a
/// cell mark does. It is empty for every provider that has no such glyph, which is every one but
/// Rotten Tomatoes (see [`rating_source_mark`]).
pub(crate) fn rating_group(
    p: Painter,
    x: f32,
    cy: f32,
    lead: &[MarkLayer],
    caption: &str,
    cells: &[RatingCell],
    measure: &dyn crate::ui::machine::Measure,
) -> f32 {
    if caption.contains('\0') {
        return 0.0;
    }
    let mut bx = x;
    if !lead.is_empty() {
        let r = Rect::new(bx, cy - RATING_MARK_D * 0.5, RATING_MARK_D, RATING_MARK_D);
        for (mask, tint) in lead.iter() {
            crate::ui::icons::draw(p, *mask, r, *tint);
        }
        bx += RATING_MARK_D + RATING_GAP;
    }
    bx += rating_caption(p, bx, cy, caption, measure);
    let base = crate::text::baseline_y(
        theme::size::MICRO,
        1,
        theme::size::LABEL,
        1,
        crate::text::text_vcenter_y(theme::size::LABEL, 1, cy),
    );

    for (i, cell) in cells.iter().enumerate() {
        if i > 0 {
            bx += RATING_PAIR_GAP;
        }
        if !cell.mark.is_empty() {
            // every layer rides the SAME rect, so all of them rasterize at one size from one
            // viewBox and register exactly — see `ui/icons.rs`'s note on the layered marks
            let r = Rect::new(bx, cy - RATING_MARK_D * 0.5, RATING_MARK_D, RATING_MARK_D);
            for (mask, tint) in cell.mark.iter() {
                crate::ui::icons::draw(p, *mask, r, *tint);
            }
            bx += RATING_MARK_D + RATING_GAP;
        }
        if let Ok(v) = std::ffi::CString::new(cell.value) {
            let ty = crate::text::text_vcenter_y(theme::size::LABEL, 1, cy);
            p.text(
                v.as_ptr(),
                bx,
                ty,
                theme::size::LABEL,
                theme::TEXT_PRIMARY,
                0,
                1,
            );
            bx += measure.width(&v, theme::size::LABEL, true);
        }
        if let Ok(s) = std::ffi::CString::new(cell.suffix) {
            p.text(
                s.as_ptr(),
                bx,
                base,
                theme::size::MICRO,
                theme::TEXT_TERTIARY,
                0,
                1,
            );
            bx += measure.width(&s, theme::size::MICRO, true);
        }
    }
    // Every advance above already used the supplied metric source. Return that extent rather
    // than measuring every run a second time; the host test compares it with rating_group_w.
    bx - x
}

// ---------------------------------------------------------------------------------------
// ---- The audience score's stars: five marks for a 0-10 score.
//
// Issue #368. The star is the universal vocabulary for a score out of five, so unlike the provider
// marks above it names nobody and needs no caption to be read. The one choice it makes is
// HALF-PRECISION: the wire carries a tenth and the window draws the stars instead of the number,
// so rounding 7.4 down to three whole stars would throw away a visible amount of the fact. A
// verdict colour is deliberately not used either: `theme::RATING_*` belongs to a provider's
// judgement, and a star score is a measurement.
// ----

/// Star box (px). A touch under [`RATING_MARK_D`] so five of them read as ONE run rather than as
/// five badges, and small enough for the pre-playback window's text column.
pub(crate) const STAR_D: f32 = 26.0;
/// Star -> star. They are one run, so it stays tight.
const STAR_GAP: f32 = 6.0;

/// Each of five stars' fill, `1.0` full, `0.5` half, `0.0` empty, for a 0-10 score.
///
/// Each star is worth two points, so the score is first rounded to the nearest HALF star and then
/// dealt out from the left. PURE, because this is the row's only decision and the host suite can
/// grade it without a painter: 7.4 is seven half-units, i.e. three full stars and a half.
pub(crate) fn star_fills(value_0_10: f64) -> [f32; 5] {
    let halves = if value_0_10.is_finite() {
        value_0_10.round().clamp(0.0, 10.0) as i64
    } else {
        0
    };
    let mut out = [0.0f32; 5];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = (halves - 2 * i as i64).clamp(0, 2) as f32 * 0.5;
    }
    out
}

/// The width [`star_score`] draws: five boxes and four gaps.
pub(crate) fn star_score_w() -> f32 {
    STAR_D * 5.0 + STAR_GAP * 4.0
}

/// Draw the five stars for `value_0_10` with their LEFT edge at `x`, centred on `cy`; returns the
/// width drawn.
///
/// `clip` is the clip the CALLER has already set, and it is passed rather than inferred because a
/// half star needs a scissor of its own and the scissor is global GL state: this restores `clip`
/// before returning, so a caller mid-column keeps its own bound. (There is no `Painter` query for
/// "what is clipped now", see [`Painter::clip`]'s own note.)
pub(crate) fn star_score(p: Painter, clip: Rect, x: f32, cy: f32, value_0_10: f64) -> f32 {
    let fills = star_fills(value_0_10);
    let mut bx = x;
    for (i, fill) in fills.iter().enumerate() {
        let r = Rect::new(bx, cy - STAR_D * 0.5, STAR_D, STAR_D);
        // The EMPTY star is always drawn: it is the scale the filled part is read against, and a
        // row of only the filled ones would not say "out of five".
        crate::ui::icons::draw(p, crate::ui::icons::Icon::Star, r, theme::TEXT_TERTIARY);
        if *fill >= 1.0 {
            crate::ui::icons::draw(p, crate::ui::icons::Icon::StarFill, r, theme::TEXT_PRIMARY);
        } else if *fill > 0.0 {
            // A HALF star is the filled mask clipped to the left of the box: one asset registered
            // against another rather than a third drawing that could drift out of alignment.
            p.clip(Rect::new(r.x, r.y, r.w * fill, r.h));
            crate::ui::icons::draw(p, crate::ui::icons::Icon::StarFill, r, theme::TEXT_PRIMARY);
            p.clip(clip);
        }
        bx += STAR_D + if i == 4 { 0.0 } else { STAR_GAP };
    }
    bx - x
}

// ---------------------------------------------------------------------------------------
// ---- Where an anchored menu hangs.
//
// The two anchored-menu families in the app each wrote this rule for themselves (`item_menu` beside
// a card, `alt_sources` under a chip) because their anchors differ in SHAPE. A control in a panel
// corner is the third shape and the first one two surfaces share (#369's three-dot menu and its
// Identify list), so it is one function here rather than a third and fourth copy.
// ----

/// **An anchored menu's frame**: under `anchor` when the screen has room below it, above it when it
/// does not, and never over it, the control that opened a panel stays readable beside its own list.
/// `align_right` puts the panel's right edge on the anchor's, for a control in a corner; otherwise
/// the left edges line up, for a chip in a row. `w` is the panel's own width; the height is the
/// content's, clamped to the screen's keep-out. Pure (geometry in, rect out).
pub(crate) fn anchored_menu(anchor: Rect, w: f32, content_h: f32, align_right: bool) -> Rect {
    // Per AXIS, for `item_menu::EDGE`'s reason: `space::XL` clears the vertical margin and misses
    // the horizontal one, so the horizontal keep-out is the screen's own `MARGIN_X`.
    use crate::ui::consts::{SCR_H, SCR_W};
    const EDGE: f32 = theme::space::XL;
    const EDGE_X: f32 = crate::ui::consts::MARGIN_X;
    let h = content_h.clamp(120.0, SCR_H - 2.0 * EDGE);
    let below = anchor.y + anchor.h + theme::space::MD;
    let y = if below + h <= SCR_H - EDGE {
        below
    } else {
        (anchor.y - theme::space::MD - h).max(EDGE)
    };
    let x = if align_right {
        anchor.x + anchor.w - w
    } else {
        anchor.x
    }
    .clamp(EDGE_X, (SCR_W - EDGE_X - w).max(EDGE_X));
    Rect::new(x, y, w, h)
}

#[cfg(test)]
#[test]
fn rating_group_measures_each_run_once_and_returns_its_drawn_width() {
    use crate::ui::machine::Measure;
    use std::cell::Cell;
    let _serial = crate::testlock::serial();
    struct Counting(Cell<usize>);
    impl Measure for Counting {
        fn width(&self, s: &CStr, sz: i32, _: bool) -> f32 {
            self.0.set(self.0.get() + 1);
            s.to_bytes().len() as f32 * sz as f32 * 0.5
        }
        fn cap_h(&self, sz: i32) -> f32 { sz as f32 }
        fn line_h(&self, sz: i32) -> f32 { sz as f32 }
    }
    let measure = Counting(Cell::new(0));
    let cells = [
        RatingCell { mark: &[], value: "8.1", suffix: "/10" },
        RatingCell { mark: &[], value: "92%", suffix: "" },
    ];
    let expected = rating_group_w("Provider", &[], &cells, &measure);
    let runs = measure.0.replace(0);
    let drawn = rating_group(Painter::recording(), 64.0, 100.0, &[], "Provider", &cells, &measure);
    assert!((drawn - expected).abs() < 0.001);
    assert_eq!(measure.0.get(), runs, "the draw must not repeat its entire measurement walk");
    crate::text::take_measure_fault();
}

/// The source glyph heads the group, so it costs its box AND its gap before the caption — and a
/// group without one is unchanged, which is every provider but Rotten Tomatoes.
#[test]
fn a_source_glyph_widens_the_group_before_its_caption() {
    use crate::metadata::RatingArt;
    use crate::ui::machine::Measure;
    let _serial = crate::testlock::serial();
    struct Plain;
    impl Measure for Plain {
        fn width(&self, s: &CStr, sz: i32, _: bool) -> f32 {
            s.to_bytes().len() as f32 * sz as f32 * 0.5
        }
        fn cap_h(&self, sz: i32) -> f32 { sz as f32 }
        fn line_h(&self, sz: i32) -> f32 { sz as f32 }
    }
    let measure = Plain;
    let cells = [RatingCell { mark: &[], value: "91%", suffix: "" }];
    let bare = rating_group_w("ROTTEN TOMATOES", &[], &cells, &measure);
    let led = rating_group_w("ROTTEN TOMATOES", rating_source_mark(RatingArt::TomatoScore), &cells, &measure);
    assert!((led - bare - (RATING_MARK_D + RATING_GAP)).abs() < 0.001);
    // The two percentages are the only providers we mark by name, and each gets its own glyph.
    assert!(!rating_source_mark(RatingArt::TomatoScore).is_empty());
    assert!(!rating_source_mark(RatingArt::PopcornScore).is_empty());
    assert_ne!(
        rating_source_mark(RatingArt::TomatoScore),
        rating_source_mark(RatingArt::PopcornScore),
        "critics and audience are two sources, not one mark drawn twice"
    );
    for art in [
        RatingArt::Imdb,
        RatingArt::Tmdb,
        RatingArt::Community,
        RatingArt::Critic,
        RatingArt::Trakt,
        RatingArt::Metacritic,
        RatingArt::Letterboxd,
        RatingArt::RogerEbert,
        RatingArt::MyAnimeList,
        RatingArt::AniList,
    ] {
        assert!(rating_source_mark(art).is_empty(), "{art:?} keeps a text-only row");
    }
    crate::text::take_measure_fault();
}

/// The star row's ONE decision: a 0-10 score rounds to the nearest HALF star and is dealt out from
/// the left. A score the server did not send never reaches this function, but a nonsense one must
/// not fill anything either, five full stars for a NaN would be a claim.
#[test]
fn the_star_row_rounds_to_half_stars_from_the_left() {
    assert_eq!(star_fills(10.0), [1.0, 1.0, 1.0, 1.0, 1.0]);
    assert_eq!(star_fills(0.0), [0.0; 5]);
    assert_eq!(star_fills(7.4), [1.0, 1.0, 1.0, 0.5, 0.0], "7.4 is seven half-units");
    assert_eq!(star_fills(7.6), [1.0, 1.0, 1.0, 1.0, 0.0], "and 7.6 rounds up to eight");
    assert_eq!(star_fills(-3.0), [0.0; 5]);
    assert_eq!(star_fills(f64::NAN), [0.0; 5]);
    assert_eq!(star_score_w(), STAR_D * 5.0 + STAR_GAP * 4.0);
}

/// The row draws five boxes and four gaps whatever the score, and answers that width: the EMPTY
/// stars are part of the scale, so a 3.0 is three filled boxes among five rather than a shorter
/// run.
#[test]
fn the_star_row_keeps_five_boxes_whatever_the_score() {
    let _serial = crate::testlock::serial();
    let clip = Rect::new(0.0, 0.0, 1920.0, 1080.0);
    for value in [0.0, 3.0, 7.4, 10.0] {
        let drawn = star_score(Painter::recording(), clip, 64.0, 100.0, value);
        assert!((drawn - star_score_w()).abs() < 0.001, "value {value}");
    }
}

#[cfg(test)]
#[path = "widgets_test_support.rs"]
mod test_support;

#[cfg(test)]
#[path = "widgets_tab_strip_geometry_tests.rs"]
mod tab_strip_geometry_tests;

#[cfg(test)]
#[path = "widgets_control_face_tests.rs"]
mod control_face_tests;

#[cfg(test)]
#[path = "widgets_measure_tests.rs"]
mod measure_tests;

#[cfg(test)]
#[path = "widgets_glass_budget_tests.rs"]
mod glass_budget_tests;

#[cfg(test)]
#[path = "widgets_tab_capsule_motion_tests.rs"]
mod tab_capsule_motion_tests;

#[cfg(test)]
#[path = "widgets_poster_mark_tests.rs"]
mod poster_mark_tests;

#[cfg(test)]
#[path = "widgets_ambient_ground_tests.rs"]
mod ambient_ground_tests;

#[cfg(test)]
#[path = "widgets_ground_tests.rs"]
mod ground_tests;

#[cfg(test)]
#[path = "widgets_hero_scrim_tests.rs"]
mod hero_scrim_tests;

#[cfg(test)]
#[path = "widgets_art_crop_tests.rs"]
mod art_crop_tests;
