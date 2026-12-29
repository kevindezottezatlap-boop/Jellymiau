//! "More from season X" rail — an episode's siblings, reachable from its own detail page.
//!
//! The owner's #499 pass: an episode page gives no way to reach its neighbours, so the leaf's own
//! season rides as a horizontal rail under the hero, headed "More from season N", centred on the
//! episode being viewed. Selecting another entry opens that episode's page.

use crate::metadata::Detail;
use crate::registry::ServerId;
use crate::ui::card_row::{self, CardRow, RowStyle};
use crate::ui::machine::GroupId;
use crate::ui::widgets::Art;
use crate::ui::{theme, Painter, Rect};

pub(crate) const SEASON_RAIL_ELEM_RANGE_START: u32 = 1664;
pub(crate) const SEASON_RAIL_ELEM_RANGE_END: u32 = 1728;
pub(crate) const SEASON_RAIL_GROUP: GroupId = GroupId(10);
/// Heading cap top to card top — the SHARED shelf pitch, as on [`super::related`].
pub(crate) const LABEL_H: f32 = crate::ui::consts::TITLE_DY + crate::ui::consts::CARD_DY;
const STYLE: RowStyle = RowStyle::EPISODE;

pub(crate) fn elem(index: usize) -> Option<u32> {
    (index < (SEASON_RAIL_ELEM_RANGE_END - SEASON_RAIL_ELEM_RANGE_START) as usize)
        .then_some(SEASON_RAIL_ELEM_RANGE_START + index as u32)
}

pub(crate) fn locate(key: u32) -> Option<usize> {
    (SEASON_RAIL_ELEM_RANGE_START..SEASON_RAIL_ELEM_RANGE_END)
        .contains(&key)
        .then(|| (key - SEASON_RAIL_ELEM_RANGE_START) as usize)
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    None,
    OpenDetail(ServerId, String),
}

pub(crate) fn action(d: &Detail, key: u32) -> Action {
    let Some(ep) = locate(key).and_then(|i| d.sibling_episodes.get(i)) else {
        return Action::None;
    };
    if ep.rk.is_empty() {
        return Action::None;
    }
    Action::OpenDetail(d.sid, ep.rk.clone())
}

/// The current episode's position in the sibling list, for the initial centring and mark.
pub(crate) fn current_index(d: &Detail) -> Option<usize> {
    d.sibling_episodes.iter().position(|e| e.index == d.index)
}

pub(crate) fn rect(row: &CardRow, index: usize, top: f32, at_drawn: bool) -> Rect {
    let base = card_row::tile_rect(
        index,
        crate::ui::consts::MARGIN_X,
        STYLE.w + STYLE.gap,
        row.scroll_x(),
        top + LABEL_H,
        (STYLE.w, STYLE.h),
    );
    if at_drawn {
        base.scaled(row.scale(index))
    } else {
        base.scaled(STYLE.focus_scale)
    }
}

/// The rail's block: heading + a landscape row (the label band collapses when nothing is focused).
pub(crate) fn block_h(band: f32) -> f32 {
    LABEL_H + STYLE.h + card_row::under_band(band)
}

/// The scroll that puts episode `index` at the centre of the rail's viewport.
pub(crate) fn center_scroll(index: usize) -> f32 {
    let center = crate::ui::consts::MARGIN_X + index as f32 * (STYLE.w + STYLE.gap) + STYLE.w * 0.5;
    (center - crate::ui::consts::SCR_W * 0.5).max(0.0)
}

pub(crate) fn draw(
    p: Painter,
    d: &Detail,
    row: &CardRow,
    top: f32,
    focused: Option<usize>,
    measure: &dyn crate::ui::machine::Measure,
) {
    let lift = row.lift();
    if let Ok(heading) = std::ffi::CString::new(crate::i18n::msg::browse_detail_more_from_season(d.season)) {
        p.text(
            heading.as_ptr(),
            crate::ui::consts::MARGIN_X,
            top - lift,
            theme::size::HEADLINE,
            theme::TEXT_HEADING,
            0,
            1,
        );
    }
    // **Every tile here carries its label, so no label may be wider than its card.** Eliding to the card's
    // own width keeps one label per card.
    let titles: Vec<String> = d
        .sibling_episodes
        .iter()
        .map(|ep| {
            crate::text::elide_by(&ep.title, STYLE.w, false, |s| {
                measure.width_str(s, theme::size::LABEL, true)
            })
        })
        .collect();
    let current = current_index(d);
    card_row::strip(
        p,
        row,
        d.sibling_episodes.len(),
        focused.map(|i| i as i32).unwrap_or(-1),
        top + LABEL_H,
        (STYLE.w, STYLE.h),
        STYLE.w + STYLE.gap,
        &STYLE,
        crate::ui::consts::SCR_W,
        |i| {
            d.sibling_episodes
                .get(i)
                .map(|ep| Art::Thumb {
                    sid: d.sid,
                    key: ep.thumb.as_str(),
                    res: (640, 360),
                })
                .unwrap_or(Art::Thumb {
                    sid: d.sid,
                    key: "",
                    res: (640, 360),
                })
        },
        |_| None,
        |i| {
            // The card the viewer is ON wears a caption, so the rail still says where they are
            // once focus has walked away from it.
            if Some(i) == current {
                card_row::TileLabel::titled(&titles[i], crate::i18n::msg::browse_detail_this_episode())
            } else {
                card_row::TileLabel::title(&titles[i])
            }
        },
        |_, _, _, _| {},
        measure,
    );
}

pub(crate) fn draw_focused(
    p: Painter,
    d: &Detail,
    row: &CardRow,
    index: usize,
    top: f32,
    press: f32,
    measure: &dyn crate::ui::machine::Measure,
) {
    let Some(ep) = d.sibling_episodes.get(index) else {
        return;
    };
    let base = card_row::tile_rect(
        index,
        crate::ui::consts::MARGIN_X,
        STYLE.w + STYLE.gap,
        row.scroll_x(),
        top + LABEL_H,
        (STYLE.w, STYLE.h),
    );
    let scale = row.scale(index) * press;
    card_row::draw_focused(
        p,
        Art::Thumb {
            sid: d.sid,
            key: ep.thumb.as_str(),
            res: (640, 360),
        },
        base.scaled(scale),
        scale,
        &STYLE,
        None,
        &card_row::TileLabel::title(&ep.title).settling(row.settle_lag(d.sibling_episodes.len(), index, &STYLE)),
        measure,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_season_rail_key_round_trips() {
        for i in 0..64 {
            assert_eq!(locate(elem(i).unwrap()), Some(i));
        }
        assert!(elem(64).is_none());
    }

    #[test]
    fn the_rail_range_sits_between_cast_and_extras() {
        assert!(SEASON_RAIL_ELEM_RANGE_START >= super::super::cast::CAST_ELEM_RANGE_END);
        assert!(SEASON_RAIL_ELEM_RANGE_END <= super::super::extras::EXTRAS_ELEM_RANGE_START);
    }

    #[test]
    fn center_scroll_lands_the_episode_at_the_midpoint_and_clamps_at_the_head() {
        assert_eq!(center_scroll(0), 0.0, "the first episode never scrolls back");
        let c = center_scroll(5);
        assert!(c > 0.0, "a later episode scrolls the rail");
        let first_x = crate::ui::consts::MARGIN_X + 5.0 * (STYLE.w + STYLE.gap) + STYLE.w * 0.5 - c;
        assert!((first_x - crate::ui::consts::SCR_W * 0.5).abs() < 0.5, "the episode lands centred");
    }
}
