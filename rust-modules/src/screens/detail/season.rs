//! Season-column layout and delayed loading for [`super::DetailScreen`].
//!
//! The Litefin reference draws the seasons as a fixed 320px COLUMN of cards beside the episode
//! list, not the horizontal `TabStrip` this module used to be (issue #449): each card is the
//! season's name over its `N capítulos · M vistos` line, the ACTIVE card filled with the accent,
//! stacked 10px apart under a `TEMPORADAS` eyebrow. The strip's travelling capsules are gone with
//! it: selection is a fill, focus is a rim, and the column rides the page's own scroll.

use std::ffi::CString;
use std::hash::{Hash, Hasher};

use crate::metadata::Detail;
use crate::ui::machine::{GroupId, Measure};
use crate::ui::{theme, Painter, Rect};

pub(crate) const SEASON_ELEM_RANGE_START: u32 = 64;
pub(crate) const SEASON_ELEM_RANGE_END: u32 = 128;
pub(crate) const SEASON_GROUP: GroupId = GroupId(1);
pub(crate) const SETTLE_S: f32 = 0.2;

/// The column's own width (the reference's `flex: 0 0 320px`).
pub(crate) const COL_W: f32 = 320.0;
/// Air between two cards (the reference's `gap:10px`).
pub(crate) const CARD_GAP: f32 = 10.0;
/// A card's padding (the reference's `padding:18px 24px`).
pub(crate) const CARD_PAD_X: f32 = 24.0;
pub(crate) const CARD_PAD_Y: f32 = 18.0;
/// Air between the BASELINE of a card's name and the cap top of its sub line. The reference's
/// `gap:4px` is between line boxes, which already hold the name's descenders; these are measured
/// from the capitals, so the descender's room has to be said here or a "p" lands on the count.
pub(crate) const CARD_INNER_GAP: f32 = 16.0;
/// A card's corner radius (the reference's `border-radius:16px`).
pub(crate) const CARD_RAD: f32 = 16.0;
/// The eyebrow's insets: the reference's `0 0 6px 24px`, the bottom one from the capitals' baseline.
pub(crate) const HEAD_INSET_X: f32 = 24.0;
pub(crate) const HEAD_INSET_BOT: f32 = 14.0;

/// The eyebrow band's height: one line of [`theme::size::MICRO`] plus its bottom inset.
fn head_h(measure: &dyn Measure) -> f32 {
    measure.cap_h(theme::size::MICRO) + HEAD_INSET_BOT
}

/// One card's height: the vertical padding plus a [`theme::size::LABEL`] name, the inner gap and a
/// [`theme::size::MICRO`] sub line.
fn card_h(measure: &dyn Measure) -> f32 {
    2.0 * CARD_PAD_Y
        + measure.cap_h(theme::size::LABEL)
        + CARD_INNER_GAP
        + measure.cap_h(theme::size::MICRO)
}

/// The column's settled block height: the eyebrow plus every card and the gaps between them. This
/// is the number the side-by-side flow takes the taller of against the episode list.
pub(crate) fn block_h(d: &Detail, measure: &dyn Measure) -> f32 {
    let n = d.seasons.len().min(64);
    if n == 0 {
        0.0
    } else {
        head_h(measure) + n as f32 * card_h(measure) + (n - 1) as f32 * CARD_GAP
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RestoreStep {
    Wait,
    Request(usize),
    Ready,
    Retire,
}

pub(crate) fn restore_step(
    detail: Option<&Detail>,
    season_number: Option<i64>,
    requested: bool,
    loading: bool,
) -> RestoreStep {
    let Some(number) = season_number else {
        return RestoreStep::Ready;
    };
    let Some(detail) = detail else {
        return RestoreStep::Wait;
    };
    let Some(index) = detail
        .seasons
        .iter()
        .position(|season| season.index == number)
    else {
        return RestoreStep::Retire;
    };
    if detail.cur_season == index && !loading {
        RestoreStep::Ready
    } else if !requested {
        RestoreStep::Request(index)
    } else if loading {
        RestoreStep::Wait
    } else {
        RestoreStep::Retire
    }
}

pub(crate) fn elem(index: usize) -> Option<u32> {
    (index < (SEASON_ELEM_RANGE_END - SEASON_ELEM_RANGE_START) as usize)
        .then_some(SEASON_ELEM_RANGE_START + index as u32)
}

pub(crate) fn locate(key: u32) -> Option<usize> {
    (SEASON_ELEM_RANGE_START..SEASON_ELEM_RANGE_END)
        .contains(&key)
        .then(|| (key - SEASON_ELEM_RANGE_START) as usize)
}

pub(crate) fn watch_state(season: &crate::metadata::Season) -> crate::ui::widgets::PosterMark {
    if season.watched() {
        crate::ui::widgets::PosterMark::Watched
    } else if season.viewed_leaf_count > 0 {
        crate::ui::widgets::PosterMark::InProgress
    } else {
        crate::ui::widgets::PosterMark::None
    }
}

/// ONE card's resolved content: the name and its sub line as `CString`s, ready to draw.
struct CardLay {
    label: CString,
    sub: CString,
}

pub(crate) struct Metrics {
    dirty: bool,
    fingerprint: u64,
    cards: Vec<CardLay>,
    head_h: f32,
    card_h: f32,
}

impl Metrics {
    pub(crate) fn new() -> Self {
        Self {
            dirty: true,
            fingerprint: 0,
            cards: Vec::new(),
            head_h: 0.0,
            card_h: 0.0,
        }
    }

    pub(crate) fn invalidate(&mut self) {
        self.dirty = true;
    }

    pub(crate) fn update(&mut self, d: &Detail, measure: &dyn Measure) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        d.sid.raw().hash(&mut h);
        d.rk.hash(&mut h);
        for s in &d.seasons {
            s.index.hash(&mut h);
            s.title.hash(&mut h);
            s.leaf_count.hash(&mut h);
            s.viewed_leaf_count.hash(&mut h);
        }
        let fp = h.finish().max(1);
        if fp == self.fingerprint {
            return;
        }
        self.fingerprint = fp;
        // A film has no column, so it must not pay for one. `sections()` only makes the Season
        // section live when `is_show && !seasons.is_empty()`, yet this runs on EVERY landed detail,
        // so measuring the eyebrow and the card body here charges `Cap 22` and `Cap 26` to a film
        // whose screen never reads either. That is not merely waste: a replay fixture recorded on a
        // film refuses with `replay measurement table miss`, because its ledger never saw a `Cap 22`.
        if d.seasons.is_empty() {
            self.head_h = 0.0;
            self.card_h = 0.0;
            self.cards.clear();
            return;
        }
        self.head_h = head_h(measure);
        self.card_h = card_h(measure);
        self.cards = d
            .seasons
            .iter()
            // The season range addresses 64 cards (`SEASON_ELEM_RANGE`), the same cap `block_h`
            // counts, so the drawn column never outgrows its addressable extent.
            .take(64)
            .map(|season| {
                let label = if season.title.is_empty() {
                    crate::i18n::msg::browse_detail_season_number(season.index as i64)
                } else {
                    season.title.clone()
                };
                // The sub line states a count nobody can check if the server sent none; fall back to
                // what is loaded (`episodes::draw_header` is the same rule).
                let leaf = if season.leaf_count > 0 {
                    season.leaf_count
                } else {
                    d.episodes.len() as i64
                };
                let seen = season.viewed_leaf_count.clamp(0, leaf);
                let sub = crate::i18n::msg::browse_detail_season_line(
                    &crate::i18n::msg::browse_detail_episodes(leaf),
                    &crate::i18n::msg::browse_detail_seen(seen),
                );
                CardLay {
                    label: CString::new(label).unwrap_or_default(),
                    sub: CString::new(sub).unwrap_or_default(),
                }
            })
            .collect();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.cards.len()
    }

    #[cfg(test)]
    fn card(&self, index: usize) -> Option<&CardLay> {
        self.cards.get(index)
    }

    /// Card `i`'s frame in the painter's space: `top` is the column's own top (the caller already
    /// folded in the page scroll), so this is vertical and needs no scroll term of its own.
    pub(crate) fn rect(&self, index: usize, top: f32) -> Option<Rect> {
        self.cards.get(index).map(|_| {
            Rect::new(
                crate::ui::consts::MARGIN_X,
                top + self.head_h + index as f32 * (self.card_h + CARD_GAP),
                COL_W,
                self.card_h,
            )
        })
    }
}

pub(crate) fn draw(
    p: Painter,
    metrics: &Metrics,
    selected: usize,
    focused: Option<usize>,
    measure: &dyn Measure,
) {
    // The eyebrow over the cards: the reference's `TEMPORADAS`, a one-line de-emphasized label.
    if let Ok(heading) = CString::new(crate::i18n::msg::browse_detail_seasons_heading()) {
        crate::ui::label::Label::new(
            heading.as_ptr(),
            theme::size::MICRO,
            theme::TEXT_TERTIARY,
        )
        .v(crate::ui::label::VAlign::CapTop)
        .draw(
            p,
            Rect::new(
                crate::ui::consts::MARGIN_X + HEAD_INSET_X,
                0.0,
                COL_W - HEAD_INSET_X,
                metrics.head_h,
            ),
        );
    }
    for (i, card) in metrics.cards.iter().enumerate() {
        let Some(r) = metrics.rect(i, 0.0) else {
            continue;
        };
        if !crate::ui::on_axis(r.y, r.h, crate::ui::consts::SCR_H, 0.0) {
            continue;
        }
        let active = i == selected;
        // The ACTIVE card is filled with the accent; the rest sit on the quiet idle plate.
        p.rrect(
            r,
            CARD_RAD,
            CARD_RAD,
            if active {
                theme::accent()
            } else {
                theme::SEASON_CARD_FILL
            },
        );
        let (ink, sub_ink) = if active {
            (theme::ink_on_accent(), theme::ink_on_accent())
        } else {
            (theme::TEXT_PRIMARY, theme::TEXT_SECONDARY)
        };
        let lx = r.x + CARD_PAD_X;
        let ly = r.y + CARD_PAD_Y;
        crate::ui::label::Label::new(card.label.as_ptr(), theme::size::LABEL, ink)
            .bold()
            .v(crate::ui::label::VAlign::CapTop)
            .draw(p, Rect::new(lx, ly, r.w - 2.0 * CARD_PAD_X, metrics.card_h));
        let sub_y = ly + measure.cap_h(theme::size::LABEL) + CARD_INNER_GAP;
        crate::ui::label::Label::new(card.sub.as_ptr(), theme::size::MICRO, sub_ink)
            .v(crate::ui::label::VAlign::CapTop)
            .draw(p, Rect::new(lx, sub_y, r.w - 2.0 * CARD_PAD_X, metrics.card_h));
        if focused == Some(i) {
            // The reference's `.ss:hover` outline, on the shared control rim.
            let out = crate::ui::theme::ROW_FOCUS_OFFSET + crate::ui::theme::ROW_FOCUS_W * 0.5;
            p.rring(
                r.inset(-out),
                CARD_RAD + out,
                crate::ui::theme::ROW_FOCUS_W,
                crate::ui::theme::card_focus_ring(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Counts every question put to a measurement capability. That count is exactly what a replay
    /// fixture's ledger has to contain: a key the recording never saw refuses the whole replay.
    struct CountingMeasure(std::cell::Cell<u32>);

    impl Measure for CountingMeasure {
        fn width(&self, s: &std::ffi::CStr, sz: i32, bold: bool) -> f32 {
            self.0.set(self.0.get() + 1);
            crate::ui::fixture::FixtureMeasure.width(s, sz, bold)
        }
        fn cap_h(&self, sz: i32) -> f32 {
            self.0.set(self.0.get() + 1);
            crate::ui::fixture::FixtureMeasure.cap_h(sz)
        }
        fn line_h(&self, sz: i32) -> f32 {
            self.0.set(self.0.get() + 1);
            crate::ui::fixture::FixtureMeasure.line_h(sz)
        }
    }

    #[test]
    fn a_detail_with_no_seasons_asks_the_measure_nothing() {
        let counter = CountingMeasure(std::cell::Cell::new(0));
        let mut film = detail();
        film.seasons.clear();

        let mut metrics = Metrics::new();
        metrics.update(&film, &counter);
        assert_eq!(
            counter.0.get(),
            0,
            "a film has no column, so it must not charge the column's metrics to a ledger that \
             never recorded them"
        );
        assert_eq!(metrics.len(), 0);
        assert!(metrics.rect(0, 0.0).is_none());
        assert_eq!(block_h(&film, &counter), 0.0);
        assert_eq!(counter.0.get(), 0, "an empty block is 0 without measuring either");

        // The same capability still answers once there IS a column, so this cannot be satisfied by
        // a guard that simply never measures.
        let mut metrics = Metrics::new();
        metrics.update(&detail(), &counter);
        assert!(
            counter.0.get() > 0,
            "a show still measures its eyebrow and card body"
        );
    }

    #[test]
    fn all_frozen_season_keys_round_trip() {
        for i in 0..64 {
            assert_eq!(locate(elem(i).unwrap()), Some(i));
        }
        assert_eq!(elem(64), None);
    }

    fn detail() -> Detail {
        Detail {
            seasons: vec![
                crate::metadata::Season {
                    rk: "s1".into(),
                    index: 1,
                    title: "Season 1".into(),
                    leaf_count: 1,
                    viewed_leaf_count: 0,
                },
                crate::metadata::Season {
                    rk: "s3".into(),
                    index: 3,
                    title: "Season 3".into(),
                    leaf_count: 1,
                    viewed_leaf_count: 0,
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn the_latch_waits_for_the_show_then_asks_once_and_retires_on_the_season() {
        let d = detail();
        assert_eq!(restore_step(None, Some(3), false, false), RestoreStep::Wait);
        assert_eq!(
            restore_step(Some(&d), Some(3), false, false),
            RestoreStep::Request(1)
        );
        assert_eq!(
            restore_step(Some(&d), Some(3), true, true),
            RestoreStep::Wait
        );
        let mut landed = d;
        landed.cur_season = 1;
        assert_eq!(
            restore_step(Some(&landed), Some(3), true, false),
            RestoreStep::Ready
        );
    }

    #[test]
    fn a_failed_season_fetch_retires_the_latch_instead_of_asking_again() {
        assert_eq!(
            restore_step(Some(&detail()), Some(3), true, false),
            RestoreStep::Retire
        );
    }

    #[test]
    fn a_superseding_open_and_a_missing_season_both_retire_it() {
        assert_eq!(
            restore_step(Some(&detail()), Some(99), false, false),
            RestoreStep::Retire
        );
        assert_eq!(
            restore_step(Some(&detail()), None, false, false),
            RestoreStep::Ready
        );
    }

    #[test]
    fn season_watch_state_uses_both_container_endpoints() {
        let mut season = detail().seasons.remove(0);
        season.leaf_count = 2;
        assert_eq!(watch_state(&season), crate::ui::widgets::PosterMark::None);
        season.viewed_leaf_count = 1;
        assert_eq!(
            watch_state(&season),
            crate::ui::widgets::PosterMark::InProgress
        );
        season.viewed_leaf_count = season.leaf_count;
        assert_eq!(
            watch_state(&season),
            crate::ui::widgets::PosterMark::Watched
        );
    }

    #[test]
    fn season_metrics_rebuild_once_after_a_same_identity_landing() {
        let measure = crate::ui::fixture::FixtureMeasure;
        let mut metrics = Metrics::new();
        let mut d = detail();
        metrics.update(&d, &measure);
        let before = metrics.card(0).unwrap().label.to_str().unwrap().to_string();
        d.seasons[0].title = "Specials".into();
        metrics.update(&d, &measure);
        assert_eq!(metrics.card(0).unwrap().label.to_str().unwrap(), before);
        metrics.invalidate();
        metrics.update(&d, &measure);
        assert_eq!(metrics.card(0).unwrap().label.to_str().unwrap(), "Specials");
    }

    /// **Issue #449: the column's cards stack without overlapping.** Each card sits at the content
    /// edge, `COL_W` wide, its top `CARD_GAP` below the previous card's foot.
    #[test]
    fn the_season_column_stacks_its_cards_without_overlap() {
        let mut d = detail();
        for i in 0..8 {
            d.seasons.push(crate::metadata::Season {
                rk: format!("s{i}"),
                index: i,
                title: format!("Season {i}"),
                leaf_count: 1,
                viewed_leaf_count: 0,
            });
        }
        let measure = crate::ui::fixture::FixtureMeasure;
        let mut metrics = Metrics::new();
        metrics.update(&d, &measure);
        assert_eq!(metrics.len(), d.seasons.len());
        for pair in metrics.cards.iter().enumerate().collect::<Vec<_>>().windows(2) {
            let a = metrics.rect(pair[0].0, 0.0).unwrap();
            let b = metrics.rect(pair[1].0, 0.0).unwrap();
            assert!(a.x >= crate::ui::consts::MARGIN_X, "a card starts at the content edge");
            assert!((a.w - COL_W).abs() < 0.01, "a card is the column's width");
            assert!(
                a.y + a.h + CARD_GAP <= b.y + 0.01,
                "cards are separated by CARD_GAP, never overlapping"
            );
        }
    }

    /// The column's settled block height accounts for the eyebrow and every card plus its gaps.
    #[test]
    fn the_column_block_height_grows_with_its_cards() {
        let mut d = detail();
        let measure = crate::ui::fixture::FixtureMeasure;
        let one = block_h(&d, &measure);
        d.seasons.push(crate::metadata::Season {
            rk: "s9".into(),
            index: 9,
            title: "Season 9".into(),
            leaf_count: 1,
            viewed_leaf_count: 0,
        });
        let two = block_h(&d, &measure);
        assert!(two > one, "a second season grows the column");
    }
}
