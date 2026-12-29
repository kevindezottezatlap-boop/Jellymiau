//! Shared geometry and atmospheric curve for a TOP-anchored hero: the home billboard's title,
//! synopsis and action row. Keeping these pure lets the renderer, route narrative and legibility
//! tests use one definition.

use super::{consts::{SCR_H, SCR_W}, theme, widgets::{HERO_BASE_SCRIM_Y0, TOP_BAR_H}, Rect};

// ---- the Litefin hero CARD --------------------------------------------------------------------
//
// The reference insets the billboard: a 1776x470 plate on the page's 72px margin, 40 below the
// bar, its 22px corners carrying a 4px accent ring, with the photograph inside. Everything the
// hero draws — the art, its atmospheric ramp, the copy block and the action row — is placed from
// these four values, so the card and its contents cannot disagree about where it is.

/// Air between the shared bar's foot and the card's top edge.
pub(crate) const CARD_TOP_AIR: f32 = 40.0;
/// The reference's own height.
pub(crate) const CARD_H: f32 = 470.0;
/// …and its corner radius.
pub(crate) const CARD_RAD: f32 = 22.0;
/// The ring the plate leaves around the art: `border: 4px solid var(--acc)`.
pub(crate) const CARD_RING: f32 = 4.0;
/// **The card's frame** — the one rect the plate, the art, the ramp and the hit tests share.
pub(crate) const CARD: Rect = Rect::new(
    super::consts::MARGIN_ART_X,
    TOP_BAR_H + CARD_TOP_AIR,
    SCR_W - 2.0 * super::consts::MARGIN_ART_X,
    CARD_H,
);
/// The art's rect: the card inside its ring, which is what makes the plate read as a ring.
pub(crate) const CARD_INNER: Rect = Rect::new(
    CARD.x + CARD_RING,
    CARD.y + CARD_RING,
    CARD.w - 2.0 * CARD_RING,
    CARD.h - 2.0 * CARD_RING,
);
/// Where the title band's head sits inside the card. The reference's own 82, and it is ALSO the
/// clearance the compact rung's tallest paint needs: a square logo at that rung rises 67 above its
/// band's head, so the band may not start any higher without the mark crossing the ring.
pub(crate) const TITLE_INSET_TOP: f32 = 82.0;

/// **The hero text block's HEAD - the top edge of the title band, and the owner's "título y
/// sinopsis arriba" (2026-11-10).**
///
/// It is not a taste number: it is the highest line a hero title can be placed on, and the term
/// that binds it is the CLEARLOGO's own spill. A logo is placed by its band's FOOT and paints
/// UPWARD out of it (`hero_logo`'s layout-vs-paint rule), up to
/// [`theme::logo::HERO_H_MAX`] tall against the band's [`theme::logo::HERO_H_MIN`] - so the band's
/// foot may not rise above the top chrome by more than that difference. Below that line a square
/// emblem would paint over the tab track, which is one of the three things LG's overscan item #2
/// names.
///
/// The block used to be bottom-anchored at 692, which put the title at 390 with the whole upper
/// third of the panel empty and the shelves paying for it. Anchoring it here moves the title up
/// 112px and the first shelf with it.
pub(crate) const TEXT_TOP: f32 = CARD.y + TITLE_INSET_TOP;
/// The copy column's width. Wide enough for a three-line blurb at the hero's rung, and it stops
/// well short of the panel's centre so the artwork keeps its side.
pub(crate) const COL_W: f32 = 660.0;

/// **The billboard's blurb runs the whole measure** (the owner, 2026-11-12: "en el hero la
/// descripción aparece cortada, debería ocupar todo el ancho de la pantalla").
///
/// The TITLE and the identity line keep [`COL_W`]: a logo band and one line of facts belong on the
/// artwork's left, and the picture's own side is theirs. The blurb does not, because it is the one
/// run whose job is to be READ, and at 660 it elided a summary it could have shown. At the page's
/// measure a long summary fits in two lines instead of eliding at three narrow ones, and the block
/// it occupies is shorter, which moves the action row UP rather than down.
///
/// It is paid for in scrim, not in ink: past the wedge's reach the blurb is read through
/// [`crate::ui::widgets::hero_text_band`], the same trade the detail hero made for its copy column.
/// **1180 since the hero became a card** (Litefin): the reference caps the blurb at
/// `max-width: 1180px` so a long summary stays a paragraph beside the picture rather than running
/// to the plate's right edge. Wider than [`COL_W`], which is what it was for: the blurb is still
/// the one run that gets more room than the title's column.
pub(crate) const SYN_W: f32 = 1180.0;
pub(crate) const KNEE_Y: f32 = 0.65 * SCR_H;
pub(crate) const MID_WEIGHT: f32 = 0.55;
/// How much a bound preview multiplies the hero scrim curve. The shape stays the wedge, the
/// bottom ramp and the feathered corner. 1.35 is the video-bound row the legibility table grades.
pub(crate) const PREVIEW_FIELD: f32 = 1.35;

/// The block's measured BOTTOM: its head plus the three rows it stacks and the rungs between them
/// (`MD` inside the identity group, `SM` before the blurb). The action row hangs off this by
/// [`theme::space::LG`] - the ladder's step from information to action - and it is a function
/// rather than a constant because the blurb's height is measured, not quoted.
pub(crate) fn stack_bottom(title_h: f32, meta_h: f32, synopsis_h: f32) -> f32 {
    TEXT_TOP + title_h + theme::space::MD + meta_h + theme::space::SM + synopsis_h
}

pub(crate) fn base_scrim_bottom_a(hero_a: f32) -> f32 { 0.30 + 0.64 * hero_a.clamp(0.0, 1.0) }

pub(crate) fn base_scrim_ramp(hero_a: f32) -> [f32; 4] {
    let foot = base_scrim_bottom_a(hero_a);
    [HERO_BASE_SCRIM_Y0, KNEE_Y, foot * MID_WEIGHT, foot]
}

pub(crate) fn base_scrim_a(y: f32, hero_a: f32) -> f32 {
    let foot = base_scrim_bottom_a(hero_a);
    let mid = foot * MID_WEIGHT;
    if y <= HERO_BASE_SCRIM_Y0 { 0.0 }
    else if y < KNEE_Y { mid * (y - HERO_BASE_SCRIM_Y0) / (KNEE_Y - HERO_BASE_SCRIM_Y0) }
    else { mid + (foot - mid) * ((y - KNEE_Y) / (SCR_H - KNEE_Y)).clamp(0.0, 1.0) }
}

// ---- the "Mis medios" row ---------------------------------------------------------------------
//
// The reference's second block: a 40px heading and a four-column grid of 16:9 library cards, each
// with a centred label and a caption under it, `gap: 56px` from the card above and 28 between the
// heading and its grid. A card is a DESTINATION (a real library), not decoration.

/// Air between the hero card's foot and this block.
pub(crate) const LIBRARIES_TOP_GAP: f32 = 56.0;
/// The reference's four columns.
pub(crate) const LIBRARY_MAX: usize = 4;
/// `gap: 36px` between the columns.
pub(crate) const LIBRARY_GAP: f32 = 36.0;
/// A 40px heading's own band — the rung `theme::size::TITLE` with the ladder's leading.
pub(crate) const LIBRARY_HEADING_BAND: f32 = 58.0;
/// `gap: 28px` between the heading and the cards.
pub(crate) const LIBRARY_HEADING_GAP: f32 = 28.0;
/// `gap: 16px` between a card and its caption.
pub(crate) const LIBRARY_CAPTION_GAP: f32 = 16.0;
/// The caption's band: `theme::size::CAPTION` with the same leading. A band rather than a measured
/// height because the block's foot is what the first shelf's position derives from, and that is a
/// `const`.
pub(crate) const LIBRARY_CAPTION_BAND: f32 = 36.0;
/// One column of the four, with the page's margins and the gaps taken out.
pub(crate) const LIBRARY_W: f32 =
    (SCR_W - 2.0 * super::consts::MARGIN_ART_X - (LIBRARY_MAX - 1) as f32 * LIBRARY_GAP)
        / LIBRARY_MAX as f32;
/// The reference's 16:9 card.
pub(crate) const LIBRARY_H: f32 = LIBRARY_W * 9.0 / 16.0;
/// The row's heading line — the block's own head.
pub(crate) const fn libraries_top() -> f32 {
    CARD.y + CARD_H + LIBRARIES_TOP_GAP
}
pub(crate) const fn libraries_cards_top() -> f32 {
    libraries_top() + LIBRARY_HEADING_BAND + LIBRARY_HEADING_GAP
}
/// The block's foot, which is where the first shelf's heading hangs from.
pub(crate) const fn libraries_bottom() -> f32 {
    libraries_cards_top() + LIBRARY_H + LIBRARY_CAPTION_GAP + LIBRARY_CAPTION_BAND
}
/// Card `i`'s frame. One expression for the draw, the hit map and the focus group.
pub(crate) fn library_card(i: usize) -> Rect {
    Rect::new(
        super::consts::MARGIN_ART_X + i as f32 * (LIBRARY_W + LIBRARY_GAP),
        libraries_cards_top(),
        LIBRARY_W,
        LIBRARY_H,
    )
}

/// **The card's atmospheric ramp** — the same ink and the same shape as the billboard's, expressed
/// against the CARD's foot instead of the panel's. Inside a 470px plate the panel-wide stops would
/// put the knee at `0.65 * 1080 = 702`, i.e. 80px BELOW the card, and the ramp would be a flat
/// wash from top to bottom: the copy would lose the feathering that makes it readable over art.
pub(crate) fn card_scrim_ramp(hero_a: f32) -> [f32; 4] {
    let foot = base_scrim_bottom_a(hero_a);
    let knee = CARD.y + 0.62 * CARD_H;
    [CARD.y + 0.22 * CARD_H, knee, foot * MID_WEIGHT, foot]
}

/// [`base_scrim_a`]'s curve, against the card's stops.
pub(crate) fn card_scrim_a(y: f32, hero_a: f32) -> f32 {
    let [y0, knee, mid, foot] = card_scrim_ramp(hero_a);
    if y <= y0 {
        0.0
    } else if y < knee {
        mid * (y - y0) / (knee - y0)
    } else {
        mid + (foot - mid) * ((y - knee) / (CARD.y + CARD_H - knee)).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The head is exactly the clearance the tallest logo needs, so the band cannot drift into the
    /// tab track - and the text's own cap top lands UNDER the wedge's knee, which is what lets
    /// `hero_scrim_a` grade it as a function of x alone.
    /// **The card is the frame the block lives in**, and this pins the three facts that make it
    /// fit: the plate sits on the page's margin under the bar, the copy's head is the reference's
    /// 82px inset, and the stack's own foot keeps 40px clear of the plate's bottom edge.
    #[test]
    fn the_card_frames_the_block_and_the_stack_fits_inside_it() {
        assert_eq!(TEXT_TOP, CARD.y + TITLE_INSET_TOP);
        assert!(CARD.y > crate::ui::widgets::TOP_BAR_BOTTOM);
        assert_eq!(CARD.w, SCR_W - 2.0 * crate::ui::consts::MARGIN_ART_X);
        assert_eq!(CARD_INNER.w, CARD.w - 2.0 * CARD_RING);
        // the reference's own block: a compact title band, one meta line, three lines of blurb
        // and the 64px action row.
        let band = crate::ui::hero_logo::band_h(crate::ui::hero_logo::LogoRung::Compact);
        let block = TEXT_TOP + band + theme::space::MD + 34.0 + theme::space::SM
            + 3.0 * crate::ui::HERO_SYN_LEAD + theme::space::LG + 64.0;
        assert!(
            block <= CARD.y + CARD_H - 40.0,
            "the block's foot {block} must keep clear of the card's foot {}",
            CARD.y + CARD_H - 40.0
        );
        // …and the ramp's knee is inside the card, which is the reason it is card-relative.
        assert!(card_scrim_ramp(1.0)[1] < CARD.y + CARD_H);
        assert_eq!(card_scrim_a(CARD.y, 1.0), 0.0);
        assert!(card_scrim_a(CARD.y + CARD_H, 1.0) > 0.5);
    }

    #[test]
    fn the_stack_bottom_adds_the_three_rows_and_their_rungs() {
        let (t, m, s) = (120.0, 34.0, 108.0);
        assert_eq!(
            stack_bottom(t, m, s),
            TEXT_TOP + t + theme::space::MD + m + theme::space::SM + s
        );
    }

    #[test]
    fn base_scrim_preserves_the_legacy_foot_and_clamps_inputs() {
        assert_eq!(base_scrim_a(0.0, 1.0), 0.0);
        assert_eq!(base_scrim_a(SCR_H, 1.0), 0.94);
        assert_eq!(base_scrim_a(SCR_H + 100.0, 2.0), 0.94);
        // a fully faded hero still stands on the page's own ground: the curve's foot is
        // `0.30 + 0.64 * hero_a`, so zero hero is a third of a scrim and never none.
        assert_eq!(base_scrim_a(SCR_H, -1.0), 0.30);
    }
}
