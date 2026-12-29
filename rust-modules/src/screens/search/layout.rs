//! Search's document geometry. Both engine placement and rendering use these expressions.
use crate::search::Kind;
use crate::ui::card_row::{self, RowStyle};
use crate::ui::consts::{CARD_H, CARD_W, MARGIN_Y, SCR_H, SCR_W};
use crate::ui::machine::GroupId;
use crate::ui::Rect;

/// `pub(crate)`, alongside this module itself (`screens/search/mod.rs`'s `pub(crate) mod layout`)
/// so `ui::consts`'s overscan-rects audit can reach it as `crate::screens::search::layout::FIELD`
/// — the deleted legacy Search renderer's own `FIELD`/`CONTENT_TOP` this replaces.
///
/// **#297 moved the box down 64px (124 → 188).** It sat just under the shared top bar and, with
/// the on-screen keyboard raised, read as pinned there rather than as the page's own field. 188
/// keeps the document head's air above `CONTENT_TOP` (300): the box ends at 284, leaving 16px
/// before the first recents/shelf line. The measure (1200 wide) and height are unchanged.
/// **The aside's width** — the reference's 600px column that holds the field and the recents, with
/// the results document to its right. The system keyboard is what this page has for typing (the
/// owner's decision of 2026-12-08), so the aside holds no key grid: field, RECENTES, nothing else.
pub(crate) const ASIDE_W: f32 = 600.0;
/// The field's inset from the aside's left edge and from its right edge. The reference's aside
/// padding is `32px 40px 32px 72px`, but 72 is INSIDE the 5% overscan frame — the horizontal safe
/// edge is `MARGIN_X` (96) — and a text control is what that rule protects (`MARGIN_ART_X`'s 72 is
/// for decorative frames only). `ui::consts`' safe-area audit caught this on the first build.
const ASIDE_PAD_L: f32 = crate::ui::consts::MARGIN_X;
const ASIDE_PAD_R: f32 = 40.0;
/// **The search box, in the aside and FIXED** — it does not scroll with the results, because it is
/// not part of the results document any more.
pub(crate) const FIELD: Rect = Rect {
    x: ASIDE_PAD_L,
    y: crate::ui::widgets::TOP_BAR_H + 32.0,
    w: ASIDE_W - ASIDE_PAD_L - ASIDE_PAD_R,
    h: 76.0,
};
/// Where the aside's RECENTES block starts: under the field with the reference's 28px of air.
pub(crate) const CONTENT_TOP: f32 = FIELD.y + FIELD.h + 28.0;
/// **Where the results column starts**, to the right of the aside (the reference's 56px of air),
/// and its width up to the app's right margin.
pub(crate) const MAIN_X: f32 = ASIDE_W + 56.0;
pub(crate) const MAIN_W: f32 = SCR_W - MAIN_X - crate::ui::consts::MARGIN_X;
/// The summary line's top, and where the first shelf's block begins under it (the reference's
/// `gap: 36px` under a 26px line).
pub(crate) const SUMMARY_TOP: f32 = crate::ui::widgets::TOP_BAR_H + 32.0;
pub(crate) const RESULTS_TOP: f32 = SUMMARY_TOP + 26.0 + 36.0;
pub(super) const HEAD_TO_ROW: f32 = 60.0;
pub(super) const KEYBOARD_H: f32 = 324.0;
pub(super) const CLEAR_H: f32 = 60.0;
pub(super) const RECENT_CAP: usize = crate::search::recents::CAP;

pub(super) fn ordinal(kind: Kind) -> u32 {
    match kind {
        Kind::Movie => 0,
        Kind::Show => 1,
        Kind::Episode => 2,
        Kind::Person => 3,
        Kind::Collection => 4,
    }
}
pub(super) fn group(kind: Kind) -> GroupId {
    GroupId(0x5345_4200 + ordinal(kind))
}
pub(super) fn style(kind: Kind) -> RowStyle {
    let (w, h, circular) = match kind {
        Kind::Episode => (420.0, 236.0, false),
        // The photos are 2:3; a circle cut a third of each one away.
        Kind::Person => (200.0, 300.0, false),
        _ => (CARD_W, CARD_H, false),
    };
    RowStyle {
        w,
        h,
        circular,
        // **The results column**, not the page: its left edge is right of the aside and its
        // viewport ends at the right margin. Both numbers, or `margin_x` alone would centre a row
        // that has to start at x 656.
        margin_x: MAIN_X,
        viewport_w: MAIN_W,
        ..RowStyle::HOME
    }
}
pub(super) fn block_h(kind: Kind, expansion: f32) -> f32 {
    HEAD_TO_ROW + style(kind).h + caption_band(expansion)
}
pub(super) fn caption_band(expansion: f32) -> f32 {
    crate::ui::consts::UNDER_LABEL_AIR + card_row::under_band(expansion)
}
pub(super) fn top(kinds: &[Kind], index: usize, expansion: impl Fn(usize) -> f32) -> f32 {
    RESULTS_TOP
        + kinds
            .iter()
            .take(index)
            .enumerate()
            .map(|(i, kind)| block_h(*kind, expansion(i)))
            .sum::<f32>()
}
pub(super) fn reveal(scroll: f32, kinds: &[Kind], focused: usize) -> f32 {
    if focused >= kinds.len() {
        return 0.0;
    }
    let expansion = |i| if i == focused { 1.0 } else { 0.0 };
    let origin = top(kinds, focused, expansion);
    let height = block_h(kinds[focused], 1.0);
    let content = top(kinds, kinds.len(), expansion) + MARGIN_Y;
    card_row::reveal(
        scroll,
        origin + height - (SCR_H - MARGIN_Y),
        origin - RESULTS_TOP,
        (content - SCR_H).max(0.0),
    )
}
pub(super) fn recent(slot: usize) -> Rect {
    Rect::new(
        ASIDE_PAD_L,
        CONTENT_TOP + crate::ui::table::HDR_H + slot as f32 * crate::ui::table::ROW_H,
        ASIDE_W - ASIDE_PAD_L - ASIDE_PAD_R,
        crate::ui::table::ROW_H,
    )
}
pub(super) fn clear(terms: usize, measure: &dyn crate::ui::machine::Measure) -> Rect {
    let width = crate::ui::widgets::Button::pill_w_measured(
        crate::i18n::msg::browse_search_clear_c(),
        crate::ui::theme::size::BODY,
        false,
        false,
        measure,
    );
    Rect::new(
        ASIDE_PAD_L + crate::ui::table::CONTENT_X,
        recent_block_bottom(terms) - CLEAR_H,
        width,
        CLEAR_H,
    )
}

pub(super) fn recent_block_bottom(terms: usize) -> f32 {
    recent(terms.min(RECENT_CAP)).y + crate::ui::theme::space::MD + CLEAR_H
}

pub(super) fn empty_band(editing: bool) -> Rect {
    let bottom = if editing { SCR_H - KEYBOARD_H } else { SCR_H };
    Rect::new(MAIN_X, RESULTS_TOP, MAIN_W, bottom - RESULTS_TOP)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Measure;
    impl crate::ui::machine::Measure for Measure {
        fn width(&self, _: &std::ffi::CStr, _: i32, _: bool) -> f32 {
            0.0
        }
        fn cap_h(&self, _: i32) -> f32 {
            0.0
        }
        fn line_h(&self, _: i32) -> f32 {
            0.0
        }
    }

    #[test]
    fn clear_geometry_stays_at_the_recents_cap() {
        let measure = Measure;
        let capped = clear(RECENT_CAP, &measure);
        let overlong = clear(RECENT_CAP + 1, &measure);
        assert_eq!(overlong.y, capped.y);
    }

    const OPEN: fn(usize) -> f32 = |_| 1.0;
    const ALL: [Kind; 5] = crate::search::KINDS;

    #[test]
    fn the_reserved_caption_band_holds_the_block_the_shared_component_draws() {
        let drawn = crate::ui::card_row::TileLabel::height(true);
        assert!(
            drawn <= caption_band(1.0),
            "the label block draws {drawn}px into a band of {}px",
            caption_band(1.0)
        );
    }

    #[test]
    fn shelves_stack_by_their_own_block_heights_from_the_content_top() {
        assert_eq!(top(&ALL, 0, OPEN), RESULTS_TOP);
        for i in 1..ALL.len() {
            assert_eq!(
                top(&ALL, i, OPEN) - top(&ALL, i - 1, OPEN),
                block_h(ALL[i - 1], 1.0),
                "shelf {i} did not start one block below shelf {}",
                i - 1
            );
        }
        assert_eq!(block_h(Kind::Movie, 1.0), crate::ui::consts::ROW_PITCH);
        assert_eq!(block_h(Kind::Show, 1.0), crate::ui::consts::ROW_PITCH);
        assert_eq!(block_h(Kind::Collection, 1.0), crate::ui::consts::ROW_PITCH);
        assert_eq!(
            block_h(Kind::Episode, 1.0),
            HEAD_TO_ROW + 236.0 + caption_band(1.0)
        );
        assert_eq!(
            block_h(Kind::Person, 1.0),
            HEAD_TO_ROW + 300.0 + caption_band(1.0)
        );
        assert_eq!(
            block_h(Kind::Movie, 1.0) - block_h(Kind::Episode, 1.0),
            CARD_H - 236.0
        );
        assert_eq!(
            top(&[Kind::Episode, Kind::Movie], 1, OPEN),
            RESULTS_TOP + block_h(Kind::Episode, 1.0)
        );
        assert_eq!(top(&[], 99, OPEN), RESULTS_TOP);
        assert_eq!(top(&ALL, 99, OPEN), top(&ALL, ALL.len(), OPEN));
    }

    /// **The first shelf's HEAD clears the raised keyboard, and the row is what pays for it.**
    ///
    /// The contract used to be the whole row, and it was satisfiable while a poster was 375 tall
    /// (300 + 60 + 375 = 735 under a keyboard top at 756). At the shared 450px poster the row ends
    /// at 810 and no layout of this page can fit it: the keyboard takes 324 of 1080. So the
    /// guarantee is the one that is still true and still worth having - the reader sees the shelf's
    /// heading and the top of its cards above the keyboard, which is what says "there are results",
    /// and the rest is revealed by the document's own scroll as the reader moves.
    #[test]
    fn the_first_shelfs_head_clears_the_raised_keyboard() {
        let floor = SCR_H - KEYBOARD_H;
        for kind in ALL {
            let head = top(&[kind], 0, OPEN) + HEAD_TO_ROW;
            assert!(
                head <= floor,
                "{kind:?}: the first row starts at {head}, under the keyboard at {floor}"
            );
            // …and enough of the card shows above the floor to read as a card, not a sliver.
            assert!(floor - head >= 0.5 * style(kind).h,
                "{kind:?}: only {}px of the first row shows", floor - head);
        }
        assert_eq!(top(&[Kind::Movie], 0, OPEN), RESULTS_TOP);
        assert_eq!(floor, 756.0);
    }

    #[test]
    fn a_shelf_scrolls_only_as_far_as_its_own_block_needs() {
        assert_eq!(
            reveal(0.0, &ALL, 0),
            0.0,
            "the first shelf is already on screen"
        );
        let want = reveal(0.0, &ALL, 2);
        assert!(
            want > 0.0,
            "the third shelf is below the fold and must be revealed"
        );
        let e = |i| (i == 2) as i32 as f32;
        let shelf_top = top(&ALL, 2, e);
        assert!(
            shelf_top + block_h(ALL[2], 1.0) - want <= SCR_H,
            "its block bottom is still off screen"
        );
        assert!(
            shelf_top - want >= RESULTS_TOP,
            "it scrolled past the minimum — the shelf overshot upward"
        );
        assert_eq!(reveal(want, &ALL, 2), want);
        let one = reveal(0.0, &ALL, 1);
        let one_top = top(&ALL, 1, |i| (i == 1) as i32 as f32);
        assert!(
            one < one_top - RESULTS_TOP,
            "the reveal must undercut the pin, or it IS the pin"
        );
        assert_eq!(one, one_top + block_h(ALL[1], 1.0) - (SCR_H - MARGIN_Y));
        let last = ALL.len() - 1;
        let end = reveal(0.0, &ALL, last);
        let last_top = top(&ALL, last, |i| (i == last) as i32 as f32);
        let content = last_top + block_h(ALL[last], 1.0) + MARGIN_Y;
        assert_eq!(
            content - end,
            SCR_H,
            "the last block rests one panel above the flow's end"
        );
        assert_eq!(last_top + block_h(ALL[last], 1.0) - end, SCR_H - MARGIN_Y);
        assert_eq!(
            reveal(0.0, &ALL, 99),
            0.0,
            "a shelf that is not there cannot scroll the page"
        );
    }

    #[test]
    fn a_full_block_finishes_clear_of_the_raised_keyboard() {
        let kbd_top = SCR_H - KEYBOARD_H;
        let clearance = kbd_top - recent_block_bottom(RECENT_CAP);
        assert!(
            clearance >= crate::ui::theme::space::LG,
            "a full block ends at {} and the keyboard starts at {kbd_top} — {clearance}px",
            recent_block_bottom(RECENT_CAP)
        );
    }
}
