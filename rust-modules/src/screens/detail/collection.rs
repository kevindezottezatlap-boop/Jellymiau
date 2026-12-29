//! The collection shelf of [`super::DetailScreen`] (#645): the other titles of the collection this
//! one belongs to. It is headed by the shared linked heading (`ui::linked_heading`), whose own focus
//! group sits above the cards: UP from any card reaches it, DOWN returns to the card the shelf
//! remembered, OK opens the collection page. The cards are Related's, drawn by the same strip.

use crate::catalog::CatalogMovie;
use crate::metadata::{CollectionShelf, Detail};
use crate::ui::card_row::CardRow;
use crate::ui::linked_heading::LinkedHeading;
use crate::ui::machine::{GroupId, Measure};
use crate::ui::{Painter, Rect};

use super::related;

/// **Above the page's own local ranges, which are full.** Every local here is interned by
/// `sync_keys`, the heading included, so none of them is ever an engine key itself.
pub(crate) const HEADING_ELEM: u32 = super::FIRST_ITEM_ELEM;
const MEMBERS_START: u32 = HEADING_ELEM + 1;
const MEMBERS_END: u32 = MEMBERS_START + crate::metadata::COLLECTION_MAX as u32;
pub(crate) const COLLECTION_GROUP: GroupId = GroupId(13);
pub(crate) const HEADING_GROUP: GroupId = GroupId(14);

pub(crate) fn elem(index: usize) -> Option<u32> {
    (index < crate::metadata::COLLECTION_MAX).then_some(MEMBERS_START + index as u32)
}

pub(crate) fn locate(key: u32) -> Option<usize> {
    (MEMBERS_START..MEMBERS_END).contains(&key).then(|| (key - MEMBERS_START) as usize)
}

pub(crate) fn members(d: &Detail) -> &[CatalogMovie] {
    d.collection.as_ref().map_or(&[], |c| &c.members[..c.members.len().min(crate::metadata::COLLECTION_MAX)])
}

pub(crate) fn len(d: &Detail) -> usize {
    members(d).len()
}

pub(crate) fn item(d: &Detail, key: u32) -> Option<&CatalogMovie> {
    members(d).get(locate(key)?)
}

/// OK on a member card: that member's page, exactly as a Related card opens one.
pub(crate) fn action(d: &Detail, key: u32) -> related::Action {
    match item(d, key) {
        Some(m) if !m.rk.is_empty() => related::Action::OpenDetail(m.sid, m.rk.clone()),
        _ => related::Action::None,
    }
}

/// Where OK on the heading goes: the collection's own page.
pub(crate) fn target(d: &Detail) -> Option<crate::screens::registry::ContentArg> {
    let c = d.collection.as_ref()?;
    Some(crate::screens::registry::ContentArg::Collection(crate::collection::CollectionRef {
        sid: d.sid,
        rk: c.rk.clone(),
        sec: 0,
        tag: 0,
        name: c.title.clone(),
    }))
}

fn heading(c: &CollectionShelf) -> LinkedHeading<'_> {
    LinkedHeading::heading(&c.title, "")
        .bounded(crate::ui::consts::SCR_W - 2.0 * crate::ui::consts::MARGIN_X)
}

/// The heading's face at `top` (the section's top on the caller's scroll basis), `lift` being the
/// row's live label lift, 0 on a settled basis.
pub(crate) fn heading_rect(c: &CollectionShelf, top: f32, lift: f32, focused: bool, measure: &dyn Measure) -> Rect {
    let h = heading(c);
    let m = h.measure(measure);
    h.face_rect(crate::ui::consts::MARGIN_X, top - lift, f32::from(focused), &m)
}

pub(crate) fn draw(
    p: Painter,
    d: &Detail,
    row: &CardRow,
    top: f32,
    focused: Option<usize>,
    heading_focused: bool,
    measure: &dyn Measure,
) {
    let Some(c) = d.collection.as_ref() else { return };
    let h = heading(c);
    let m = h.measure(measure);
    h.draw(p, crate::ui::consts::MARGIN_X, top - row.lift(), f32::from(heading_focused), &m, measure);
    related::draw_strip(p, members(d), row, top, focused, measure);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_member_key_round_trips_and_never_names_the_heading() {
        for i in 0..crate::metadata::COLLECTION_MAX {
            assert_eq!(locate(elem(i).unwrap()), Some(i));
        }
        assert_eq!(locate(HEADING_ELEM), None);
        assert_eq!(elem(crate::metadata::COLLECTION_MAX), None);
    }
}
