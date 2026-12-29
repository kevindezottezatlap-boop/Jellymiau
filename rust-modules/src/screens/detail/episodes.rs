//! Episode-list state, geometry and painting for [`super::DetailScreen`].
//!
//! The owner's #498 pass turned the horizontal filmstrip into a VERTICAL list: each episode is a
//! row (a landscape still on the left, its numbered title, meta line and synopsis on the right,
//! in the reference's order), stacked down
//! the page and scrolled vertically. Issue #449 then moved that list BESIDE the season column: the
//! row's origin is `LIST_X` (the column's width plus the 48px side gap), the still shrank to the
//! reference's 320x180, and the text column plus a trailing play chevron take the rest. A row keeps
//! the two element identities the strip had: the still plays (and may be held for its item menu),
//! while the text block opens the episode's own detail page.

use std::ffi::CString;
use std::os::raw::c_int;

use crate::metadata::{Detail, Episode};
use crate::ui::machine::GroupId;
use crate::ui::text_view::TextView;
use crate::ui::widgets::{self, PosterMark};
use crate::ui::{on_axis, theme, Painter, Rect};

pub(crate) const EPISODES_ELEM_RANGE_START: u32 = 128;
pub(crate) const EPISODES_ELEM_RANGE_END: u32 = 640;
pub(crate) const EPISODES_GROUP: GroupId = GroupId(2);

pub(crate) const MAX_ITEMS: usize =
    ((EPISODES_ELEM_RANGE_END - EPISODES_ELEM_RANGE_START) / 2) as usize;
/// The still's own size (16:9): the reference's `flex: 0 0 320px; height:180px`.
pub(crate) const W: f32 = 320.0;
pub(crate) const H: f32 = 180.0;
/// Air between two rows (the reference's section `gap:14px`).
pub(crate) const GAP: f32 = 14.0;
/// The row's inner padding (the reference's `padding:16px`), above and below the still.
const ROW_PAD: f32 = 16.0;
/// A row's full height: the still plus [`ROW_PAD`] above and below it.
pub(crate) const ROW_H: f32 = H + 2.0 * ROW_PAD;
/// The row's corner radius (the reference's `border-radius:18px`).
const ROW_RAD: f32 = 18.0;
/// The still's corner radius (the reference's `border-radius:12px`).
const STILL_RAD: f32 = 12.0;
/// The still↔text gap (the reference's row `gap:32px`).
const TEXT_GAP: f32 = 32.0;
/// The side-by-side gap between the season column and this list (the reference's `gap:48px`),
/// what the old `TAB_EP_GAP` became once the season tabs turned into a column beside the list.
pub(crate) const SIDE_GAP: f32 = 48.0;
/// The list's left edge: the season column's width plus [`SIDE_GAP`].
pub(crate) const LIST_X: f32 = crate::ui::consts::MARGIN_X + super::season::COL_W + SIDE_GAP;
/// The text column's left edge, right of the still.
pub(crate) const TEXT_X: f32 = LIST_X + ROW_PAD + W + TEXT_GAP;
/// The play chevron's size and right margin (the reference's `flex:0 0 40px; margin-right:16px`).
const CHEV_W: f32 = 40.0;
const CHEV_MARGIN: f32 = 16.0;
/// The chevron's left edge, anchored to the page's safe right edge.
const CHEV_X: f32 = crate::ui::consts::SCR_W - crate::ui::consts::MARGIN_X - CHEV_MARGIN - CHEV_W;
/// The text column's width, from its left edge to the chevron, which it leaves room for.
const TEXT_W: f32 = CHEV_X - TEXT_GAP - TEXT_X;
const TITLE_LEAD: f32 = 34.0;
const SUMMARY_LEAD: f32 = 34.0;
const SUMMARY_MAX_LINES: usize = 3;
/// The air between the three blocks of the text column (the reference's `flex-direction: column;
/// gap: 8px`).
const TEXT_GAP_Y: f32 = theme::space::XS;
/// The meta line's glyphs sit low in their line box, so equal gaps on paper glued the date to the
/// synopsis under it. It moves up by this much and the synopsis down by the same.
const META_LIFT: f32 = 6.0;
const TEXT_PAD_X: f32 = theme::space::XS;
const TEXT_PAD_Y: f32 = theme::space::SM;
pub(crate) const STALE_ALPHA: f32 = 0.35;
/// **The band over the list that says what is in it**: one caption line with how many chapters
/// the season holds and how many are watched. It was two lines while the band repeated the
/// season's title; the season column beside it already names the season (`draw_header`).
pub(crate) const HEAD_H: f32 = 48.0;
/// The heading's left inset: it stands over the first still, not on the page margin.
const HEAD_INSET: f32 = 16.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Row {
    #[default]
    Still,
    Text,
}

pub(crate) fn elem(index: usize, row: Row) -> Option<u32> {
    (index < MAX_ITEMS)
        .then_some(EPISODES_ELEM_RANGE_START + index as u32 * 2 + u32::from(row == Row::Text))
}

pub(crate) fn locate(key: u32) -> Option<(usize, Row)> {
    if !(EPISODES_ELEM_RANGE_START..EPISODES_ELEM_RANGE_END).contains(&key) {
        return None;
    }
    let raw = key - EPISODES_ELEM_RANGE_START;
    Some((
        (raw / 2) as usize,
        if raw & 1 == 0 { Row::Still } else { Row::Text },
    ))
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    None,
    Play(usize),
    OpenDetail(crate::registry::ServerId, String),
}

pub(crate) fn action(d: &Detail, key: u32, loading: bool) -> Action {
    if loading {
        return Action::None;
    }
    let Some((i, row)) = locate(key) else {
        return Action::None;
    };
    let Some(ep) = d.episodes.get(i) else {
        return Action::None;
    };
    match row {
        Row::Still => Action::Play(i),
        Row::Text => Action::OpenDetail(d.sid, ep.rk.clone()),
    }
}

/// The row-relative top of episode `i`'s row, before the heading and the vertical scroll.
pub(crate) fn row_y(i: usize) -> f32 {
    i as f32 * (ROW_H + GAP)
}

pub(crate) fn still_rect(i: usize, top: f32, scroll: f32) -> Rect {
    Rect::new(
        LIST_X + ROW_PAD,
        top + HEAD_H + row_y(i) - scroll + ROW_PAD,
        W,
        H,
    )
}

/// **The heading over the list**: how many chapters the season holds and how many are watched.
///
/// It does NOT repeat the season's title. The season column beside it is a selector whose lit
/// (accent-filled) card already names the season being listed, so printing it again would read as
/// two headings for one list: on a one-season show, the page would say "Season 1" twice with
/// nothing between them.
///
/// **RECORDED DEVIATION (issue #449):** the reference's `Capítulos` heading is a 36px season title
/// (`{{seasonTitle}}`) plus a 22px sub line. That 36px title is deliberately not drawn: it is the
/// one thing the season column already names, so the reference's heading is followed only as far
/// as the sub line, here at `CAPTION`. Were the title ever restored, 36px is equidistant from
/// `size::HEADLINE` (32) and `size::TITLE` (40), and the ROLE (a section header over the list)
/// picks `size::HEADLINE` (32).
fn draw_header(p: Painter, d: &Detail, top: f32, measure: &dyn crate::ui::machine::Measure) {
    let Some(season) = d.seasons.get(d.cur_season) else { return };
    let x = LIST_X + HEAD_INSET;
    // The counts come off the season the server sent, and fall back to what is loaded when it sent
    // none: a heading that states a number nobody can check is worse than the list itself.
    let leaf = if season.leaf_count > 0 { season.leaf_count } else { d.episodes.len() as i64 };
    let seen = season.viewed_leaf_count.clamp(0, leaf);
    let sub = crate::i18n::msg::browse_detail_season_line(
        &crate::i18n::msg::browse_detail_episodes(leaf),
        &crate::i18n::msg::browse_detail_seen(seen),
    );
    if let Ok(text) = CString::new(sub) {
        crate::ui::label::Label::new(text.as_ptr(), theme::size::CAPTION, theme::TEXT_SECONDARY)
            .v(crate::ui::label::VAlign::Middle)
            .draw(p, Rect::new(x, top, crate::ui::consts::SCR_W - x - crate::ui::consts::MARGIN_X, 30.0));
    }
    let _ = measure;
}

/// **An episode's heading: its number and its title on one line.** The reference writes the row as
/// `1. Regreso`, with no separate `EPISODE N` kicker above it. An episode whose number the server
/// never stated keeps the bare title rather than printing a zero.
fn title_line(ep: &Episode) -> String {
    if ep.index > 0 {
        crate::i18n::msg::browse_detail_episode_numbered_title(ep.index, &ep.title)
    } else {
        ep.title.clone()
    }
}

/// Whether the row has a meta line at all: the air date, the rating chip, or both.
fn has_meta(ep: &Episode) -> bool {
    !ep.aired.is_empty() || !ep.rating.is_empty()
}

/// **The text column's own stack**, offset from its top. The reference lays the column out as a
/// flex column with `gap: 8px` over three blocks in this order: the numbered title, the meta line,
/// and the synopsis. The air date therefore sits ABOVE the summary, not under it.
///
/// The stack is bounded by the still's height [`H`], because the list places every row on the
/// CONSTANT pitch `ROW_H + GAP`. The old stack measured itself freely and a three-line synopsis
/// came out 276px tall on a 226px pitch, so the date landed on the next episode's kicker and the
/// two text hit boxes overlapped by 82px (#617). The summary now takes however many lines are left
/// inside the budget, up to [`SUMMARY_MAX_LINES`]: a title that wraps to two lines costs the third
/// line of synopsis rather than the row below it.
pub(crate) struct TextLayout {
    /// The meta line's own top. Meaningless when [`TextLayout::meta`] is false.
    pub(crate) meta_y: f32,
    pub(crate) summary_y: f32,
    /// How many lines of synopsis fit under the blocks above it — zero when there is no synopsis.
    pub(crate) summary_lines: usize,
    pub(crate) meta: bool,
    /// The block's full height, which never exceeds [`H`].
    pub(crate) h: f32,
}

pub(crate) fn meta_layout(ep: &Episode, width: f32, measure: &dyn crate::ui::machine::Measure) -> TextLayout {
    let title_h = TextView::new(&title_line(ep), theme::size::BODY, theme::TEXT_PRIMARY)
        .bold()
        .with_measure(measure)
        .leading(TITLE_LEAD)
        .max_lines(2)
        .measure_h(width)
        .max(TITLE_LEAD);
    let meta = has_meta(ep);
    let meta_y = title_h + TEXT_GAP_Y - META_LIFT;
    let above_summary = if meta {
        meta_y + 2.0 * META_LIFT + theme::size::MICRO as f32
    } else {
        title_h
    };
    let summary_y = above_summary + TEXT_GAP_Y;
    let summary_lines = if ep.summary.is_empty() {
        0
    } else {
        (((H - summary_y) / SUMMARY_LEAD).floor().max(0.0) as usize).min(SUMMARY_MAX_LINES)
    };
    let summary_h = if summary_lines == 0 {
        0.0
    } else {
        TextView::new(&ep.summary, theme::size::CAPTION, theme::TEXT_SECONDARY)
            .with_measure(measure)
            .leading(SUMMARY_LEAD)
            .max_lines(summary_lines)
            .measure_h(width)
    };
    let h = if summary_h > 0.0 {
        summary_y + summary_h
    } else {
        above_summary
    };
    TextLayout { meta_y, summary_y, summary_lines, meta, h }
}

pub(crate) fn meta_rect(ep: &Episode, i: usize, top: f32, scroll: f32, measure: &dyn crate::ui::machine::Measure) -> Rect {
    let h = meta_layout(ep, TEXT_W, measure).h;
    Rect::new(
        TEXT_X - TEXT_PAD_X,
        top + HEAD_H + row_y(i) - scroll + ROW_PAD - TEXT_PAD_Y,
        TEXT_W + 2.0 * TEXT_PAD_X,
        h + 2.0 * TEXT_PAD_Y,
    )
}

pub(crate) fn block_h(d: &Detail, measure: &dyn crate::ui::machine::Measure) -> f32 {
    let _ = measure;
    let n = d.episodes.len().min(MAX_ITEMS);
    HEAD_H + (n as f32 * (ROW_H + GAP) - GAP).max(0.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Glyph {
    Play,
    Watched,
    None,
}

struct State {
    glyph: Glyph,
    label: String,
    progress: Option<f32>,
}

fn state(ep: &Episode) -> State {
    let in_progress = ep.dur_ms > 0 && ep.resume_ms > 0 && ep.resume_ms < ep.dur_ms;
    if in_progress {
        return State {
            glyph: Glyph::None,
            label: crate::ui::fmt::time_left(ep.dur_ms - ep.resume_ms),
            progress: Some((ep.resume_ms as f32 / ep.dur_ms as f32).clamp(0.0, 1.0)),
        };
    }
    State {
        glyph: if ep.watched {
            Glyph::Watched
        } else {
            Glyph::Play
        },
        label: if ep.dur_ms > 0 {
            crate::ui::fmt::dur_long(ep.dur_ms)
        } else {
            String::new()
        },
        progress: None,
    }
}

pub(crate) fn watch_state(ep: &Episode) -> PosterMark {
    let st = state(ep);
    if st.progress.is_some() {
        PosterMark::InProgress
    } else if st.glyph == Glyph::Watched {
        PosterMark::Watched
    } else {
        PosterMark::None
    }
}

pub(crate) fn draw(
    p: Painter,
    d: &Detail,
    top: f32,
    scroll: f32,
    focused: Option<(usize, Row)>,
    scale: impl Fn(usize) -> f32,
    measure: &dyn crate::ui::machine::Measure,
    meta: crate::metadata::MetadataView<'_>,
) {
    let stale = if meta.season_loading() {
        STALE_ALPHA
    } else {
        1.0
    };
    draw_header(p.alpha(stale), d, top, measure);
    let p = p.alpha(stale).translate(0.0, top + HEAD_H - scroll);
    for (i, ep) in d.episodes.iter().take(MAX_ITEMS).enumerate() {
        let y = row_y(i);
        if !on_axis(y, ROW_H, crate::ui::consts::SCR_H, 0.0) {
            continue;
        }
        draw_cell(p, d, i, ep, focused, scale(i), measure);
    }
}

pub(crate) fn draw_focused(
    p: Painter,
    d: &Detail,
    index: usize,
    row: Row,
    top: f32,
    scroll: f32,
    scale: f32,
    measure: &dyn crate::ui::machine::Measure,
    meta: crate::metadata::MetadataView<'_>,
) {
    let Some(episode) = d.episodes.get(index) else {
        return;
    };
    let stale = if meta.season_loading() {
        STALE_ALPHA
    } else {
        1.0
    };
    draw_cell(
        p.alpha(stale).translate(0.0, top + HEAD_H - scroll),
        d,
        index,
        episode,
        Some((index, row)),
        scale,
        measure,
    );
}

fn draw_cell(
    p: Painter,
    d: &Detail,
    i: usize,
    ep: &Episode,
    focused: Option<(usize, Row)>,
    scale: f32,
    measure: &dyn crate::ui::machine::Measure,
) {
    let y = row_y(i);
    let row = focused.filter(|(at, _)| *at == i).map(|(_, row)| row);
    let still_focused = row == Some(Row::Still);
    let st = state(ep);
    // The reference's `.ep` row: a quiet plate behind a partial episode (`{{e.rowBg}}`, white at
    // 0.06), the row's own 18px radius.
    if st.progress.is_some() {
        p.rrect(
            Rect::new(
                LIST_X,
                y,
                crate::ui::consts::SCR_W - LIST_X - crate::ui::consts::MARGIN_X,
                ROW_H,
            ),
            ROW_RAD,
            ROW_RAD,
            theme::SEASON_CARD_FILL,
        );
    }
    let card = Rect::new(LIST_X + ROW_PAD, y + ROW_PAD, W, H);
    widgets::draw_card(
        p,
        card,
        d.sid,
        &ep.thumb,
        (W as c_int, H as c_int),
        STILL_RAD,
        still_focused || scale > 1.001,
        scale,
    );
    let drawn = if still_focused || scale > 1.001 {
        card.scaled(scale)
    } else {
        card
    };
    if still_focused {
        // **The reference's `.ep` row**: a 4px outline in the accent, 2px outside the still.
        let out = crate::ui::theme::ROW_FOCUS_OFFSET + crate::ui::theme::ROW_FOCUS_W * 0.5;
        p.rring(
            drawn.inset(-out),
            STILL_RAD + out,
            crate::ui::theme::ROW_FOCUS_W,
            crate::ui::theme::card_focus_ring(),
        );
    }
    widgets::art_scrim(
        p,
        drawn,
        STILL_RAD,
        widgets::STILL_SCRIM_H_1,
        widgets::STILL_SCRIM_A,
    );
    widgets::still_line(
        p,
        drawn,
        watch_state(ep),
        "",
        &st.label,
        true,
        st.progress.is_some(),
        measure,
    );
    if let Some(frac) = st.progress {
        widgets::progress_bar(p, drawn, STILL_RAD, 5.0, frac, crate::ui::theme::RESUME_FILL, true);
    }

    let text_top = y + ROW_PAD;
    let dim = theme::TEXT_TERTIARY;
    let lay = meta_layout(ep, TEXT_W, measure);
    if row == Some(Row::Text) {
        // The text block's own row-relative frame: `p` is already translated to the list's origin,
        // so the highlight must not re-add the heading or the scroll (`meta_rect` is screen-space).
        widgets::text_block_highlight(
            p,
            Rect::new(
                TEXT_X - TEXT_PAD_X,
                text_top - TEXT_PAD_Y,
                TEXT_W + 2.0 * TEXT_PAD_X,
                lay.h + 2.0 * TEXT_PAD_Y,
            ),
        );
    }
    TextView::new(
        &title_line(ep),
        theme::size::BODY,
        if row.is_some() {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_SECONDARY
        },
    )
    .bold()
    .with_measure(measure)
    .leading(TITLE_LEAD)
    .max_lines(2)
    .draw(p, Rect::new(TEXT_X, text_top, TEXT_W, 0.0));
    if lay.meta {
        let date = crate::ui::fmt::pretty_date(&ep.aired, 0);
        if let Ok(date) = CString::new(date) {
            let width = p.text(
                date.as_ptr(),
                TEXT_X,
                text_top + lay.meta_y,
                theme::size::MICRO,
                dim,
                0,
                0,
            );
            if !ep.rating.is_empty() {
                let (top, baseline) = crate::text::text_cap_band(theme::size::MICRO, 0);
                crate::ui::widgets::keyline_chip(
                    p,
                    TEXT_X + width + if width > 0.0 { theme::space::SM } else { 0.0 },
                    text_top + lay.meta_y + (top + baseline) * 0.5,
                    &ep.rating,
                    dim,
                    measure,
                );
            }
        }
    }
    if lay.summary_lines > 0 {
        TextView::new(
            &ep.summary,
            theme::size::CAPTION,
            if row.is_some() {
                theme::TEXT_SECONDARY
            } else {
                dim
            },
        )
        .with_measure(measure)
        .leading(SUMMARY_LEAD)
        .max_lines(lay.summary_lines)
        .draw(p, Rect::new(TEXT_X, text_top + lay.summary_y, TEXT_W, 0.0));
    }
    // The reference's trailing play chevron (40px, `opacity:.85`), vertically centred in the row.
    crate::ui::icons::draw(
        p.alpha(0.85),
        crate::ui::icons::Icon::Play,
        Rect::new(CHEV_X, y + (ROW_H - CHEV_W) * 0.5, CHEV_W, CHEV_W),
        theme::TEXT_PRIMARY,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A row's text never reaches the pitch the next row is placed on.** The list stacks rows on
    /// a CONSTANT pitch taken from the still, while the text column measures itself, and for a year
    /// nothing reconciled the two: a three-line synopsis measured 276px against a 226px pitch, so
    /// the air date was painted over the next episode's heading and the two text hit boxes
    /// overlapped by 82px, which handed a pointer in that band to whichever episode the hit test
    /// visited first (#617).
    ///
    /// The relation that was wrong is the one asserted here, over the shapes that produce the worst
    /// block: a title that wraps, a synopsis long enough to clamp, and a meta line present. It is a
    /// measurement rather than a capture because no replay fixture opens a show detail at all
    /// (#612), so no graded frame draws this list.
    #[test]
    fn a_rows_text_never_reaches_the_next_rows_pitch() {
        let measure = crate::ui::fixture::FixtureMeasure;
        let long_summary = "A rare antique firearm becomes the center of a theft and murder \
                            investigation that Holmes must untangle from a web of collectors and \
                            forgers, each with a reason of their own to want it kept out of the papers.";
        let cases = [
            ("a title on one line", "The Case of the Pennsylvania Gun", long_summary, "1954-10-25"),
            (
                "a title that wraps to two",
                "The Case of the Pennsylvania Gun and the Several Other Matters That Followed It Home",
                long_summary,
                "1954-10-25",
            ),
            ("no synopsis", "The Case of Lady Beryl", "", "1954-11-01"),
            ("no meta line", "The Belligerent Ghost", long_summary, ""),
        ];
        for (name, title, summary, aired) in cases {
            let ep = Episode {
                index: 2,
                title: title.into(),
                summary: summary.into(),
                aired: aired.into(),
                ..Default::default()
            };
            let lay = meta_layout(&ep, TEXT_W, &measure);
            assert!(
                lay.h <= H,
                "{name}: the text block is {}px against the still's {H}px",
                lay.h
            );
            let this = meta_rect(&ep, 0, 0.0, 0.0, &measure);
            let next = meta_rect(&ep, 1, 0.0, 0.0, &measure);
            assert!(
                this.y + this.h <= next.y,
                "{name}: the hit box runs {}px into the next row",
                this.y + this.h - next.y
            );
            if !summary.is_empty() {
                assert!(lay.summary_lines >= 1, "{name}: the synopsis lost every line");
            }
            // The meta line stands ABOVE the synopsis, which is the reference's order and the half
            // of the defect that made every air date read as the next episode's.
            if lay.meta && lay.summary_lines > 0 {
                assert!(lay.meta_y < lay.summary_y, "{name}: the meta line fell under the synopsis");
            }
        }
    }

    /// **OK on an episode's still plays THAT episode, and OK on its text opens its page.** The
    /// phase's acceptance is that the list resumes the in-progress chapter: the resume itself is
    /// the stored-progress rule both play paths bake in
    /// (`restart_drops_the_resume_both_play_paths_bake_in`), and this is the half that says the
    /// list reaches it - `Action::Play(i)` is dispatched as `play_episode_at(i, false, ..)`, the
    /// non-restarting arm. A row owns two destinations and nothing else in the suite says which
    /// key means which.
    #[test]
    fn ok_on_a_part_watched_still_plays_that_episode_and_its_text_opens_the_page() {
        let mut d = Detail { sid: crate::registry::ServerId::UNSET, ..Default::default() };
        d.episodes = (1..=3)
            .map(|i| Episode {
                index: i,
                rk: format!("ep{i}"),
                dur_ms: 100_000,
                // The second chapter is the part-watched one, as in the demo catalog.
                resume_ms: if i == 2 { 48_000 } else { 0 },
                ..Default::default()
            })
            .collect();
        let still = elem(1, Row::Still).unwrap();
        let text = elem(1, Row::Text).unwrap();
        assert_eq!(state(&d.episodes[1]).progress.map(|f| (f * 100.0) as i32), Some(48));
        assert_eq!(action(&d, still, false), Action::Play(1));
        assert_eq!(
            action(&d, text, false),
            Action::OpenDetail(crate::registry::ServerId::UNSET, "ep2".into())
        );
        // A season still arriving answers neither: the row under the finger is not the row the
        // landed season will put there.
        assert_eq!(action(&d, still, true), Action::None);
    }

    /// **An episode's number is part of its heading**, as `2. The Case of…`, rather than a kicker
    /// line of its own over the title: that fourth stacked line is what the row could not afford.
    #[test]
    fn the_heading_carries_the_episode_number() {
        let ep = Episode { index: 2, title: "The Case of Lady Beryl".into(), ..Default::default() };
        let line = title_line(&ep);
        assert!(line.contains("2"), "the heading dropped the number: {line}");
        assert!(line.ends_with("The Case of Lady Beryl"), "the heading dropped the title: {line}");
        // A server that stated no number prints no zero.
        let unnumbered = Episode { index: 0, title: "Pilot".into(), ..Default::default() };
        assert_eq!(title_line(&unnumbered), "Pilot");
    }

    #[test]
    fn still_and_text_have_distinct_stable_keys() {
        for i in 0..MAX_ITEMS {
            let still = elem(i, Row::Still).unwrap();
            let text = elem(i, Row::Text).unwrap();
            assert_ne!(still, text);
            assert_eq!(locate(still), Some((i, Row::Still)));
            assert_eq!(locate(text), Some((i, Row::Text)));
        }
    }

    #[test]
    fn in_progress_wins_over_watched() {
        let ep = Episode {
            watched: true,
            resume_ms: 30,
            dur_ms: 100,
            ..Default::default()
        };
        assert_eq!(watch_state(&ep), PosterMark::InProgress);
    }

    #[test]
    fn a_resume_at_the_end_is_not_in_progress() {
        let ep = Episode {
            watched: true,
            resume_ms: 100,
            dur_ms: 100,
            ..Default::default()
        };
        assert_eq!(watch_state(&ep), PosterMark::Watched);
    }

    #[test]
    fn an_episode_still_resolves_its_three_states_into_one_mark() {
        let fresh = Episode {
            dur_ms: 100,
            ..Default::default()
        };
        let partial = Episode {
            dur_ms: 100,
            resume_ms: 25,
            ..Default::default()
        };
        let watched = Episode {
            dur_ms: 100,
            watched: true,
            ..Default::default()
        };
        assert_eq!(
            (state(&fresh).glyph, state(&fresh).progress),
            (Glyph::Play, None)
        );
        assert_eq!(state(&partial).glyph, Glyph::None);
        assert_eq!(state(&partial).progress, Some(0.25));
        assert_eq!(
            (state(&watched).glyph, state(&watched).progress),
            (Glyph::Watched, None)
        );
    }

    #[test]
    fn an_episode_resolves_the_same_three_states_for_the_menu_opened_on_it() {
        for (ep, expected) in [
            (
                Episode {
                    dur_ms: 100,
                    ..Default::default()
                },
                PosterMark::None,
            ),
            (
                Episode {
                    dur_ms: 100,
                    resume_ms: 25,
                    ..Default::default()
                },
                PosterMark::InProgress,
            ),
            (
                Episode {
                    dur_ms: 100,
                    watched: true,
                    ..Default::default()
                },
                PosterMark::Watched,
            ),
        ] {
            assert_eq!(watch_state(&ep), expected);
        }
    }

    #[test]
    fn the_state_line_clears_the_full_bleed_bar_at_every_pop_phase() {
        const BAR_H: f32 = 5.0;
        assert!(crate::ui::widgets::STILL_LINE_BOT > BAR_H);
        assert!(
            crate::ui::widgets::STILL_SCRIM_H_1
                > crate::ui::widgets::STILL_LINE_BOT + crate::ui::widgets::STILL_GLYPH_D
        );
        let card = Rect::new(0.0, 0.0, W, H);
        for scale in [1.0, 1.045, crate::ui::widgets::CARD_FOCUS_SCALE] {
            let drawn = card.scaled(scale);
            let bar = Rect::new(drawn.x, drawn.y + drawn.h - BAR_H, drawn.w, BAR_H);
            assert_eq!((bar.x, bar.w), (drawn.x, drawn.w), "the bar is full bleed");
            assert!((bar.y + bar.h - (drawn.y + drawn.h)).abs() < 0.01);
            assert!(crate::ui::widgets::STILL_SCRIM_H_1 < drawn.h);
        }
    }

    #[test]
    fn rows_stack_vertically_at_the_list_pitch() {
        for i in 0..20 {
            assert_eq!(row_y(i), i as f32 * (ROW_H + GAP));
        }
    }

    #[test]
    fn the_text_column_sits_right_of_the_still_and_stays_inside_the_page() {
        assert_eq!(TEXT_X, LIST_X + ROW_PAD + W + TEXT_GAP);
        assert!(
            TEXT_X + TEXT_W <= crate::ui::consts::SCR_W - crate::ui::consts::MARGIN_X,
            "the text column ends before the chevron and the safe edge"
        );
    }

    /// **Issue #449: the row's still and text sit right of the season column, inside the list's own
    /// extent**: the list starts at the column's width plus the 48px side gap, and everything it
    /// draws (still, text, chevron) stays inside `[LIST_X, SCR_W - MARGIN_X]`.
    #[test]
    fn an_episode_rows_still_and_text_sit_right_of_the_column_inside_the_list() {
        let extent_right = crate::ui::consts::SCR_W - crate::ui::consts::MARGIN_X;
        assert_eq!(
            LIST_X,
            crate::ui::consts::MARGIN_X + super::super::season::COL_W + SIDE_GAP,
            "the list clears the whole column plus the side gap"
        );
        let still = still_rect(0, 0.0, 0.0);
        assert!(still.x >= LIST_X, "the still is right of the column");
        assert!(
            still.x + still.w <= extent_right,
            "the still is inside the list extent"
        );
        assert!(TEXT_X >= LIST_X, "the text starts right of the column");
        assert!(
            TEXT_X + TEXT_W <= extent_right,
            "the text ends inside the list extent"
        );
        assert!(
            CHEV_X + CHEV_W <= extent_right,
            "the chevron ends at the page's safe edge"
        );
    }
}
