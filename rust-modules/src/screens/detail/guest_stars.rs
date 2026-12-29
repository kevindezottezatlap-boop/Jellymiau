//! Guest-star shelf geometry and Person navigation.
//!
//! The owner's #500 pass split guest stars (`People[].Type == "GuestStar"`) off the main cast into
//! their own row with its own heading, so a per-episode guest is not blended with the series
//! regulars. The cards are the same portrait shape the cast row uses, so this module reuses
//! [`super::cast`]'s tile (`RowStyle::CAST`), label and pitch — a guest star IS an actor, only the
//! billing differs.

use crate::metadata::Detail;
use crate::ui::card_row::{self, CardRow, RowStyle};
use crate::ui::machine::{GroupId, Measure};
use crate::ui::widgets::Art;
use crate::ui::{theme, Painter, Rect};

pub(crate) const GUEST_STARS_ELEM_RANGE_START: u32 = 1808;
pub(crate) const GUEST_STARS_ELEM_RANGE_END: u32 = 2048;
pub(crate) const GUEST_STARS_GROUP: GroupId = GroupId(9);
/// Heading cap top to card top — the SHARED shelf pitch, as on [`super::related`] and
/// [`super::extras`], so this row's heading sits exactly where every other shelf's does.
pub(crate) const LABEL_H: f32 = crate::ui::consts::TITLE_DY + crate::ui::consts::CARD_DY;

pub(crate) fn elem(index: usize) -> Option<u32> {
    (index < (GUEST_STARS_ELEM_RANGE_END - GUEST_STARS_ELEM_RANGE_START) as usize)
        .then_some(GUEST_STARS_ELEM_RANGE_START + index as u32)
}

pub(crate) fn locate(key: u32) -> Option<usize> {
    (GUEST_STARS_ELEM_RANGE_START..GUEST_STARS_ELEM_RANGE_END)
        .contains(&key)
        .then(|| (key - GUEST_STARS_ELEM_RANGE_START) as usize)
}

pub(crate) fn action(d: &Detail, key: u32) -> super::cast::Action {
    let Some(c) = locate(key).and_then(|i| d.guest_stars.get(i)) else {
        return super::cast::Action::None;
    };
    let person_key = c.person_key();
    if person_key.is_empty() {
        return super::cast::Action::None;
    }
    super::cast::Action::OpenPerson {
        sid: d.sid,
        key: person_key,
        guid: c.tag_key.clone(),
        name: c.tag.clone(),
        thumb: c.thumb.clone(),
    }
}

pub(crate) fn rect(row: &CardRow, index: usize, top: f32, at_drawn: bool) -> Rect {
    let base = card_row::tile_rect(
        index,
        crate::ui::consts::MARGIN_X,
        super::cast::SLOT,
        row.scroll_x(),
        top + LABEL_H,
        (RowStyle::CAST.w, RowStyle::CAST.h),
    );
    if at_drawn {
        base.scaled(row.scale(index))
    } else {
        base.scaled(RowStyle::CAST.focus_scale)
    }
}

/// The heading band plus the cast tile's own fixed block (the row and its always-drawn name-and-role
/// captions). The guest-star row reserves the same room as the cast row because it prints the same
/// two lines under every card.
pub(crate) fn block_h() -> f32 {
    LABEL_H + super::cast::block_h()
}

pub(crate) fn draw(
    p: Painter,
    d: &Detail,
    row: &CardRow,
    top: f32,
    focused: Option<usize>,
    measure: &dyn Measure,
) {
    if d.guest_stars.is_empty() {
        return;
    }
    let lift = row.lift();
    p.text(
        crate::i18n::msg::browse_detail_guest_stars_c().as_ptr(),
        crate::ui::consts::MARGIN_X,
        top - lift,
        theme::size::HEADLINE,
        theme::TEXT_HEADING,
        0,
        1,
    );
    let row_y = top + LABEL_H;
    card_row::strip(
        p,
        row,
        d.guest_stars.len(),
        focused.map(|i| i as i32).unwrap_or(-1),
        row_y,
        (RowStyle::CAST.w, RowStyle::CAST.h),
        super::cast::SLOT,
        &RowStyle::CAST,
        crate::ui::consts::SCR_W,
        |i| {
            d.guest_stars
                .get(i)
                .map(|c| Art::Person {
                    sid: d.sid,
                    key: c.thumb.as_str(),
                    res: (300, 450),
                })
                .unwrap_or(Art::Person {
                    sid: d.sid,
                    key: "",
                    res: (300, 450),
                })
        },
        |_| None,
        |_| card_row::TileLabel::default(),
        |p, i, x, is_focused| {
            let Some(c) = d.guest_stars.get(i) else { return };
            super::cast::label(
                p,
                &c.tag,
                &c.role,
                x + RowStyle::CAST.w * 0.5,
                row_y,
                is_focused,
                if is_focused {
                    super::cast::pop_drop(row.scale(i))
                } else {
                    0.0
                },
                measure,
            );
        },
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
    measure: &dyn Measure,
) {
    let Some(c) = d.guest_stars.get(index) else {
        return;
    };
    let base = card_row::tile_rect(
        index,
        crate::ui::consts::MARGIN_X,
        super::cast::SLOT,
        row.scroll_x(),
        top + LABEL_H,
        (RowStyle::CAST.w, RowStyle::CAST.h),
    );
    let scale = row.scale(index) * press;
    card_row::draw_focused(
        p,
        Art::Person {
            sid: d.sid,
            key: c.thumb.as_str(),
            res: (300, 450),
        },
        base.scaled(scale),
        scale,
        &RowStyle::CAST,
        None,
        &card_row::TileLabel::default(),
        measure,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_guest_star_key_round_trips() {
        for i in 0..240 {
            assert_eq!(locate(elem(i).unwrap()), Some(i));
        }
        assert!(elem(240).is_none());
    }

    #[test]
    fn the_guest_star_range_is_clear_of_extras_genre_and_the_projection_space() {
        assert!(GUEST_STARS_ELEM_RANGE_START > super::super::extras::EXTRAS_ELEM_RANGE_END);
        assert!(GUEST_STARS_ELEM_RANGE_START >= super::super::GENRE_ELEM_BASE + 16);
        assert!(GUEST_STARS_ELEM_RANGE_END <= 2048);
    }

    #[test]
    fn ok_on_a_guest_star_opens_that_person_page_with_the_role_qualifier_intact() {
        let d = Detail {
            sid: crate::registry::ServerId::UNSET,
            guest_stars: vec![crate::metadata::Cast {
                tag: "Guest".into(),
                role: "Character (voice)".into(),
                thumb: String::new(),
                id: 0,
                tag_key: "p1".into(),
            }],
            ..Default::default()
        };
        assert_eq!(
            action(&d, elem(0).unwrap()),
            super::super::cast::Action::OpenPerson {
                sid: crate::registry::ServerId::UNSET,
                key: "p1".into(),
                guid: "p1".into(),
                name: "Guest".into(),
                thumb: String::new(),
            }
        );
    }
}
