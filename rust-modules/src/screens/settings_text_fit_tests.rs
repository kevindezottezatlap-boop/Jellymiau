//! **Every Settings row's title and sub-line fits its row, in every shipped language.**
//!
//! A table row elides both lines to its label column (`TableView::label_width`), so a translation
//! that is a few characters too long does not break anything a unit test would notice — it just
//! ends in `…` on the television. The Belarusian root shipped exactly that way ("Неабавязковыя
//! справаздачы, звесткі пра прыватнасць і лака…"), invisible in the simulator because its newer
//! SDL_ttf sums fractional advances while the device rounds each glyph to a whole pixel.
//! [`crate::fontcov::advances::ShippedMeasure`] measures the shipped faces the device's way, so
//! these assertions are about the television, not the Mac. The first-run consent pages carry the
//! same guard in their own module (`consent_text_fit_tests.rs`).

use super::*;
use crate::fontcov::advances::{ShippedMeasure, HEADROOM};
use crate::i18n::{language_on_this_thread_for_test, msg, Preference};
use crate::ui::route_screen::RouteLayout;
use crate::ui::table::{Row, Section, TableView};

const LANGUAGES: &[Preference] = Preference::ALL;

/// Every row of `table` whose title or sub-line would be elided at the Settings column's width.
fn overflowing(page: &str, table: &TableView, out: &mut Vec<String>) {
    let frame_w = RouteLayout::screen().sectioned_table().w;
    out.extend(table.elided_rows(frame_w, &ShippedMeasure, HEADROOM).into_iter().map(|e| format!("{page}: {e}")));
}

/// **#297: the root is a two-column grid, so a row is elided to a CELL, not to the page.** The
/// details and labels here are the same rungs every other row uses; what changed is the budget,
/// and a translation that ends in "…" on the television is exactly what this file exists to
/// catch. Measured at the root's own centred frame so a retune of the column moves the test.
#[test]
fn every_root_row_fits_its_grid_cell_in_every_language() {
    let frame_w = RootPage::layout().content.w;
    let mut out = Vec::new();
    for &language in LANGUAGES {
        let _guard = language_on_this_thread_for_test(language);
        let root = RootPage::new(EntryId(0));
        out.extend(
            root.table
                .elided_rows(frame_w, &ShippedMeasure, HEADROOM)
                .into_iter()
                .map(|e| format!("{} root: {e}", language.tag())),
        );
    }
    assert!(out.is_empty(), "root rows the television would end in an ellipsis:\n  {}", out.join("\n  "));
}

/// Owner report (Belarusian UI): a long VALUE squeezed the primary label of the Direct Play row.
/// The row's label is the primary read and keeps its natural width; the value gives way first,
/// ending in an ellipsis. Built exactly as `settings::page`'s `field_row` builds them, with every
/// Direct Play value the picker can set.
#[test]
fn a_long_value_elides_before_the_settings_label_it_trails() {
    use crate::fontcov::advances::ShippedMeasure as M;
    use crate::ui::machine::Measure;
    let frame_w = RouteLayout::screen().sectioned_table().w;
    let mut out = Vec::new();
    let mut squeezed_values = 0;
    for &language in LANGUAGES {
        let _guard = language_on_this_thread_for_test(language);
        for value in [msg::settings_playback_auto(), msg::settings_playback_forced(), msg::settings_playback_disabled()] {
            let mut table = TableView::new();
            table.compact = false;
            let rows = [
                Row::new(msg::settings_playback_quality()).value(msg::settings_audio_not_set()).chevron(true),
                Row::new(msg::settings_playback_direct_play()).value(value).chevron(true),
            ];
            table.set_sections(vec![rows.into_iter().fold(Section::new(""), Section::row)], 0, false);
            overflowing(&format!("{} playback ({value})", language.tag()), &table, &mut out);
            for (i, row) in table.sections[0].rows.iter().enumerate() {
                let cols = table.row_columns(row, frame_w, &M);
                let natural = M.width_str(value, theme::size::LABEL, true);
                if i == 1 && cols.value_w < natural { squeezed_values += 1; }
                assert!(cols.value_w > 0.0, "{}: a value keeps a visible slot", language.tag());
            }
        }
    }
    assert!(out.is_empty(), "labels a long value squeezed into an ellipsis:\n  {}", out.join("\n  "));
    assert!(squeezed_values > 0, "the premise: Belarusian's Force value does not fit beside its label");
}

/// **The Collections switch is one of the page's own rows.** It sits in the page's grid
/// like every other row, so its translated label and detail must fit a CELL — and the grid here is
/// the PAGE's own (one column beside the rail), not a second shape guessed in this test.
#[test]
fn the_collections_row_fits_its_column_in_every_language() {
    let frame_w = RootPage::layout().content.w;
    let mut out = Vec::new();
    for &language in LANGUAGES {
        let _guard = language_on_this_thread_for_test(language);
        let mut table = TableView::new();
        table.compact = false;
        table.grid(1);
        table.set_sections(
            vec![Section::new("").row(
                Row::new(msg::settings_library_collections())
                    .detail(msg::settings_library_collections_detail())
                    .toggle(false),
            )],
            0,
            false,
        );
        out.extend(
            table
                .elided_rows(frame_w, &ShippedMeasure, HEADROOM)
                .into_iter()
                .map(|e| format!("{} collections: {e}", language.tag())),
        );
    }
    assert!(out.is_empty(), "the switch's row would end in an ellipsis:\n  {}", out.join("\n  "));
}

/// The measure itself: whole pixels per glyph from each shipped face's own metrics, and a longer
/// string never measures narrower.
#[test]
fn the_shipped_measure_sums_whole_pixel_advances_like_the_device() {
    use crate::ui::machine::Measure;
    let m = ShippedMeasure;
    let a = m.width_str("Privacy & data", theme::size::CAPTION, false);
    let b = m.width_str("Privacy & data, and more", theme::size::CAPTION, false);
    assert!(a > 0.0 && b > a);
    assert_eq!(a.fract(), 0.0, "whole pixels per glyph");
    assert!(m.width_str("Прыватнасць", theme::size::CAPTION, false) > 0.0, "Cyrillic is mapped");
    assert!(m.width_str("Settings", theme::size::HEADLINE, true) > m.width_str("Settings", theme::size::HEADLINE, false),
        "the bold face is its own metrics");
}

/// A page title wraps between words; a word wider than its column is cut in the middle
/// ("Lieblingsmediath / eken"), which no elision check sees.
#[test]
fn no_page_title_has_a_word_wider_than_its_column() {
    use crate::ui::machine::Measure;
    let column = RouteLayout::screen().narrative.w;
    let mut out = Vec::new();
    for &language in LANGUAGES {
        let _guard = language_on_this_thread_for_test(language);
        for title in [
            msg::settings_libraries_title(),
            msg::settings_onboard_title(),
            msg::settings_profiles_title(),
            msg::settings_consent_crash_title(),
            msg::settings_consent_product_title(),
        ] {
            // Chinese, Japanese and Korean titles are allowed to break between characters.
            for word in title.split_whitespace().filter(|w| w.chars().all(|c| (c as u32) < 0x2E80)) {
                if ShippedMeasure.width_str(word, theme::size::HERO, true) > column {
                    out.push(format!("{}: {word}", language.tag()));
                }
            }
        }
    }
    assert!(out.is_empty(), "titles cut inside a word:\n  {}", out.join("\n  "));
}
