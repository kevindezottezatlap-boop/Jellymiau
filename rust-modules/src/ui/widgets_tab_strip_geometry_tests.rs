//! Top tab bar / season strip pill geometry, label measuring + caching, document rail, and the profile chip's hit test and viewport scrolling.

use super::*;
#[allow(unused_imports)]
use super::test_support::*;

/// **The bar's numbers ARE the Litefin comp's, measured off its DOM at 1920x1080.**
///
/// `header { height:112px; padding:0 72px; gap:40px }` with the pill group in a `padding:6px`
/// track of `border-radius:22`, its buttons 60 tall at `padding:0 26px` around a 24px/500 label
/// and a 26px icon, and the right group's discs 56px with a 16px gap and the clock on the 72px
/// margin. The second comp's numbers (79 / 48 / 49 / no track) are gone on purpose: the owner
/// replaced the comp, and this is the one place that says so.
#[test]
fn the_top_bar_is_the_supplied_mockups_own_geometry() {
    assert_eq!(CHROME_MARGIN_X, 72.0);
    assert_eq!(TOP_BAR_H, 112.0);
    assert_eq!(TOP_BAR_LINE_Y, 28.0);
    assert_eq!(TAB_PILL_Y, 26.0);
    assert_eq!(TAB_PILL_H, 60.0);
    assert_eq!(TAB_TRACK_PAD, 6.0);
    assert_eq!(TAB_GAP, 6.0);
    assert_eq!(CHIP_D, 56.0);

    // The right group, from the margin inwards: clock, profile.
    let clock_right = crate::ui::consts::SCR_W - CHROME_MARGIN_X;
    assert_eq!(clock_right, 1848.0);
    assert_eq!(clock_right - CLOCK_W, 1762.0);
    assert_eq!(CHIP_FRAME.x + CHIP_D + CLOCK_GAP, 1762.0);
    assert_eq!(CHIP_FRAME.y, TOP_BAR_LINE_Y);
    assert_eq!(CHIP_FRAME.h, CHIP_D);

    // The pill group is LEFT-aligned after the wordmark (owner, 2026-12-16: "falta alinear menu a
    // la izquierda"): the track starts at TAB_SLOT_LEFT (72 + logo width + 40) and grows right.
    let widths = [178.0, 214.0, 178.0, 240.0];
    let g = tab_geometry(&widths, 0.0);
    assert!((g.track.x - TAB_SLOT_LEFT).abs() < 0.01, "track at {}", g.track.x);
    assert!((g.clip.x - (TAB_SLOT_LEFT + TAB_TRACK_PAD)).abs() < 0.01);
    assert!((g.clip.y - 26.0).abs() < 0.01);
    assert!((g.track.y - 20.0).abs() < 0.01);
    assert!((g.track.h - 72.0).abs() < 0.01);

    // The bar's right-hand Search disc sits beside the profile chip (the profile chip opens the
    // server/profile menu and the settings row); the separate settings disc is gone.
    assert_eq!(SEARCH_DISC_FRAME.x, 1618.0);
    assert_eq!(SEARCH_DISC_FRAME.x + SEARCH_DISC_FRAME.w + 16.0, CHIP_FRAME.x);
    assert_eq!(SEARCH_DISC_FRAME.y, TOP_BAR_LINE_Y);
    assert_eq!(SEARCH_DISC_FRAME.w, 56.0);
}

#[test]
fn keyed_tab_geometry_uses_the_same_centered_lattice_for_draw_and_target() {
    use super::*;
    let widths = [140.0, 220.0, TAB_ICON_PILL_W];
    let keys = [7, 2, 9];
    let mut members = Vec::new();
    tab_members_at(&widths, &keys, 17.0, 43.0, &mut members);
    assert_eq!(members.iter().map(|m| m.elem).collect::<Vec<_>>(), keys);
    let content = widths.iter().sum::<f32>() + 2.0 * TAB_GAP;
    let left = tab_geometry(&widths, 0.0).clip.x;
    assert_eq!(members[0].drawn.x, left - 17.0);
    assert_eq!(members[0].target.x, left - 43.0);
    for (i, member) in members.iter().enumerate() {
        assert_eq!(member.drawn.w, widths[i]);
        assert_eq!(member.target.w, widths[i]);
        assert_eq!(member.clip.x, left);
        assert_eq!(member.clip.w, content);
        assert_eq!(member.drawn.x - member.target.x, 26.0);
    }
    assert_eq!(members[1].drawn.x - members[0].drawn.x, widths[0] + TAB_GAP);
}

/// Paint and container input consume the SAME geometry object. The clipped visible rect is
/// derived from the member's drawn rect and clip, never recorded into a parallel pill model.
#[test]
fn tab_geometry_is_shared_by_paint_members_and_clipping() {
    let widths = [900.0, 700.0, TAB_ICON_PILL_W];
    let keys = [7, 2, 9];
    let scroll = 411.0;
    let geometry = tab_geometry(&widths, scroll);
    let mut members = Vec::new();
    tab_members_at(&widths, &keys, scroll, scroll, &mut members);
    assert_eq!(widths.len(), members.len());
    let same = |a: Rect, b: Rect| (a.x, a.y, a.w, a.h) == (b.x, b.y, b.w, b.h);
    for (i, member) in members.iter().enumerate() {
        let pill = geometry.pill(i);
        assert!(same(pill, member.drawn));
        assert!(same(geometry.clip, member.clip));
        assert!(same(pill.intersect(geometry.clip), member.drawn.intersect(member.clip)));
    }
    assert_eq!(geometry.track.w, geometry.clip.w + 2.0 * TAB_TRACK_PAD);
}

/// **A pill's width follows its FACE**: a word is measured and padded, a mark is the square the
/// control family draws its icons in. The owner's 2026-11-10 pass made Inicio and Favoritos marks
/// too, so this is no longer "the last pill is the Search icon".
#[test]
fn captured_tab_labels_measure_words_and_a_mark_widens_its_pill_by_the_glyph() {
    use super::*;
    let labels = vec!["Inicio".to_string(), "Фильмы".into(), "Movies".into(), "Buscar".to_string()];
    let icons = [Some(crate::ui::icons::Icon::Home), None, None, Some(crate::ui::icons::Icon::Search)];
    let (words, widths) = tab_metrics_from(&labels, &icons, |s| s.to_bytes().len() as f32 * 7.0);
    assert_eq!(words.len(), labels.len());
    // **Litefin gives every destination a mark AND its word** (the previous comp drew the mark
    // alone), so a marked pill is the glyph, the 12px air and the label, plus the same padding as
    // an unmarked one.
    let marked = |n: usize| TAB_ICON_D + TAB_ICON_GAP + n as f32 * 7.0 + 2.0 * TAB_PILL_PAD;
    assert_eq!(widths[0], marked(6), "Inicio: house + word");
    assert_eq!(widths[1], "Фильмы".len() as f32 * 7.0 + 2.0 * TAB_PILL_PAD);
    assert_eq!(widths[2], 6.0 * 7.0 + 2.0 * TAB_PILL_PAD);
    assert_eq!(widths[3], marked(6), "Buscar: magnifier + word");
    assert_eq!(words[1].to_bytes(), "Фильмы".as_bytes());
}

#[test]
fn tab_metrics_cache_rejects_different_captured_labels_even_at_the_same_generation() {
    use super::*;
    let labels = vec!["Home".into(), "Movies".into(), String::new()];
    let icons = [None, None, Some(crate::ui::icons::Icon::Search)];
    let (words, widths) = tab_metrics_from(&labels, &icons, |_| 42.0);
    let cache = (7, words, widths, icons.to_vec());
    assert!(tab_cache_matches(&cache, TabLabels { generation: 7, labels: &labels, icons: &icons }));
    assert!(!tab_cache_matches(&cache, TabLabels { generation: 8, labels: &labels, icons: &icons }));
    let changed = vec!["Home".into(), "TV Shows".into(), String::new()];
    assert!(!tab_cache_matches(&cache, TabLabels { generation: 7, labels: &changed, icons: &icons }));
    assert!(!tab_cache_matches(&cache, TabLabels { generation: 7, labels: &labels[..2], icons: &icons }));
    // …and the same words with a different FACE are a different vocabulary too.
    let other = [Some(crate::ui::icons::Icon::Home), None, None];
    assert!(!tab_cache_matches(&cache, TabLabels { generation: 7, labels: &labels, icons: &other }));
}

#[test]
fn measured_strip_reuses_shared_padding_gap_and_source_indices() {
    let measure = crate::ui::fixture::FixtureMeasure;
    let size = theme::size::BODY;
    let gap = 37.0;
    let lays = strip_layout_measured(
        ["A".into(), "bad\0label".into(), "Longer".into()].into_iter(),
        96.0, size, gap, &measure,
    );
    assert_eq!(lays.len(), 2);
    assert_eq!((lays[0].i, lays[1].i), (0, 2));
    assert_eq!(lays[0].x, 96.0);
    for lay in &lays {
        assert_eq!(lay.w, crate::ui::machine::Measure::width(&measure, &lay.label, size, true));
    }
    let first = strip_pill_rect(&lays[0], 10.0, 60.0);
    let second = strip_pill_rect(&lays[1], 10.0, 60.0);
    assert_eq!(second.x, first.x + first.w + gap);
}

#[test]
fn continuous_document_rail_tracks_both_ends_and_disappears_when_content_fits() {
    assert_eq!(
        continuous_rail_geom(0.0, 900.0, 300.0),
        Some((0.0, 1.0 / 3.0))
    );
    let (top, h) = continuous_rail_geom(600.0, 900.0, 300.0).unwrap();
    assert!((top + h - 1.0).abs() < 0.0001);
    assert_eq!(continuous_rail_geom(0.0, 300.0, 300.0), None);
}

/// **The chip's frame and its hit test are one rect, and it is the bar's RIGHTMOST stop.**
///
/// Both halves matter and neither is visible in a diff. The hit test is what makes the chip
/// clickable on all three screens that draw it, so it must address exactly the rect the draw uses.
/// Litefin moved the profile from the left end to the right group, so the walk that used to run
/// "◀ off the first pill reaches the chip" now ends at the last pill and the arrows carry on into
/// the discs.
#[test]
fn the_profile_chip_is_hit_where_it_is_drawn_and_is_the_rightmost_stop() {
    let r = CHIP_FRAME;
    assert!(
        profile_chip_at(r.cx(), r.cy()),
        "the middle of the avatar is the chip"
    );
    assert!(
        !profile_chip_at(r.x - 1.0, r.cy()),
        "…and a pixel outside it is not"
    );
    assert!(!profile_chip_at(r.cx(), r.y + r.h + 1.0), "…on either axis");
    assert_eq!(r.y, TOP_BAR_LINE_Y);
    assert_eq!(r.h, CHIP_D);
    // clock, then the margin, to its right.
    assert_eq!(
        r.x + r.w + CLOCK_GAP + CLOCK_W,
        crate::ui::consts::SCR_W - CHROME_MARGIN_X
    );

    // The widest strip the row will ever lay out still ends left of the chip.
    for n in 1..=16usize {
        let widths = widths_for(n);
        let g = tab_geometry(&widths, 0.0);
        let track_right = g.track.x + g.track.w;
        assert!(
            track_right <= r.x,
            "n={n}: the track reaches x={track_right}, over a chip starting at {}",
            r.x
        );
    }
}

/// The unit-10 invariant, stated the way the [`tab_count`] doc states it: EVERY pill can be
/// drawn, because the strip scrolls to it. For any section count, and from any starting
/// scroll, the target for pill `i` puts that whole pill inside the visible strip — so no
/// focusable index can lack a drawn rect, which is what the old `MAX_TABS` cap used to buy
/// by refusing to focus the pills it could not reach.
#[test]
fn every_pill_scrolls_fully_into_the_strips_viewport() {
    for n in 1..=16usize {
        let w = widths_for(n);
        let view_w = tab_view_w(&w);
        let max = (tab_content_w(&w) - view_w).max(0.0);
        for &start in &[0.0f32, 400.0, -900.0, 9000.0] {
            for i in 0..n {
                let t = tab_scroll_target(&w, i, start);
                assert!(
                    t >= -0.01 && t <= max + 0.01,
                    "n={n} i={i}: scroll {t} outside 0..={max}"
                );
                let x = tab_pill_x(&w, i) - t; // the pill's left edge in viewport space
                assert!(
                    x >= -0.01 && x + w[i] <= view_w + 0.01,
                    "n={n} i={i} (start {start}): pill spans {x}..{} of a {view_w}-wide strip",
                    x + w[i]
                );
            }
        }
    }
}

/// A row that fits must keep its centered, unscrolled tvOS look — the track IS the content and
/// there is nowhere to scroll to. Past that the scroll is minimal, not eager: asking for a
/// pill that is already on screen must leave the strip exactly where it is, wherever that is.
#[test]
fn the_strip_scrolls_only_once_it_outgrows_the_row_and_only_as_far_as_it_must() {
    let fits = widths_for(4);
    assert!(
        tab_content_w(&fits) <= TAB_VIEW_MAX,
        "4 pills of this size must still fit"
    );
    assert_eq!(
        tab_view_w(&fits),
        tab_content_w(&fits),
        "the track is the content"
    );
    assert_eq!(
        tab_content_w(&fits) - tab_view_w(&fits),
        0.0,
        "…so there is no scroll range"
    );

    let over = widths_for(12);
    assert!(
        tab_content_w(&over) > TAB_VIEW_MAX,
        "12 pills of this size must overflow"
    );
    assert_eq!(
        tab_view_w(&over),
        TAB_VIEW_MAX,
        "the track caps at the viewport"
    );
    assert!(
        tab_scroll_target(&over, 11, 0.0) > 0.0,
        "the last pill must be scrolled to"
    );
    assert_eq!(
        tab_scroll_target(&over, 0, 0.0),
        0.0,
        "the first pill is already at the start"
    );
    assert_eq!(
        tab_scroll_target(&over, 1, 0.0),
        0.0,
        "a pill in view does not move the strip"
    );
    // and the same rule part-way along: pill 5 sits inside the viewport at scroll 800, so the
    // strip HOLDS there rather than re-centering on it
    assert_eq!(
        tab_scroll_target(&over, 5, 800.0),
        800.0,
        "a mid-strip pill in view holds"
    );
}

/// A focus index left over from a bigger section table (the table is refetched on sign-in or
/// a server switch) must clamp, not index out of bounds — the strip is drawn from these same
/// widths every frame, so a panic here would be a panic in the frame loop. Graded on an
/// OVERFLOWING row so the clamp has a non-zero range to be wrong about.
#[test]
fn a_stale_pill_index_clamps_instead_of_panicking() {
    let w = widths_for(12);
    let max = tab_content_w(&w) - tab_view_w(&w);
    assert!(
        max > 0.0,
        "the fixture must actually have somewhere to scroll"
    );
    assert_eq!(
        tab_scroll_target(&w, 99, 500.0),
        500.0,
        "an in-range scroll is left alone"
    );
    assert_eq!(
        tab_scroll_target(&w, 99, 9e3),
        max,
        "an over-scroll is pulled back to the end"
    );
    assert_eq!(
        tab_scroll_target(&w, 99, -5.0),
        0.0,
        "a negative scroll is pulled to the start"
    );
    assert_eq!(
        tab_pill_x(&w, 99),
        tab_pill_x(&w, 12),
        "past the end reads as the strip's end"
    );
    assert_eq!(
        tab_content_w(&[]),
        0.0,
        "an empty strip has no width and no gaps"
    );
    assert_eq!(tab_scroll_target(&[], 0, 12.0), 0.0);
}

/// **The bar's brand leaves with the page and comes back at its head** - one linear ramp, written
/// once, so Home's dive, the Library's document and Search's results cannot fade it at three
/// different rates. Linear on purpose: a threshold would blink while a scroll spring settles
/// across it, and the owner's complaint about a logo that "disappears when we scroll" is exactly
/// the case where an appearing/disappearing control reads as a fault.
#[test]
fn the_bar_brand_rides_one_linear_ramp_from_head_to_gone() {
    assert_eq!(super::brand_scroll(0.0), 0.0);
    assert_eq!(super::brand_alpha(super::brand_scroll(0.0)), 1.0, "at the head it is there");
    assert_eq!(super::brand_alpha(super::brand_scroll(super::BRAND_SCROLL_FADE)), 0.0,
        "one fade's worth of travel and it is gone");
    assert_eq!(super::brand_alpha(super::brand_scroll(super::BRAND_SCROLL_FADE * 3.0)), 0.0,
        "and it stays gone, however far the page goes");
    let half = super::brand_alpha(super::brand_scroll(super::BRAND_SCROLL_FADE * 0.5));
    assert!((half - 0.5).abs() < 1e-6, "half the travel is half the brand");
    // a negative scroll (an overshooting spring) is the head, never a brand brighter than solid
    assert_eq!(super::brand_alpha(super::brand_scroll(-20.0)), 1.0);
    // …and a bad frame hides nothing
    assert_eq!(super::brand_alpha(f32::NAN), 1.0);
    assert_eq!(super::brand_scroll(f32::NAN), 0.0);
}

/// **The current pill's ink is its own.** A tracked strip binds two capsules; the pill they cover
/// wears `selected`/`focused` ink, and a MARK (the second comp's Inicio, Favoritos and Buscar) reads
/// the same mix the labels do. This pins the coverage the draw depends on: with the selection on
/// pill 0, `mixes` must answer ~1 for it — the failure mode otherwise is a plate drawn on the pill
/// while its glyph keeps the idle muted ink, which is exactly what a device capture showed.
#[test]
fn the_selected_pill_wears_the_selected_ink() {
    use crate::ui::icons::Icon;
    let widths = [TAB_ICON_PILL_W, 120.0, 100.0];
    let mut strip = TabStrip::new();
    let span = |i: usize| widths.get(i).map(|w| (tab_pill_x(&widths, i), *w));
    for _ in 0..120 {
        strip.update(0, -1, span, SelMark::Travels, 1.0 / 60.0);
    }
    let (focus, selected) = strip.mixes((tab_pill_x(&widths, 0), widths[0]));
    assert!(selected > 0.95, "selection coverage on the current pill: {selected}");
    assert!(focus < 0.05, "focus is off the row, so its mix stays quiet: {focus}");
    let ink = TabPill::mixed_ink_with(StripInks::MOCKUP, focus, selected);
    assert_eq!(ink, theme::CHROME_INK, "the current pill's label and mark read white");
    let _ = Icon::Home;
}

