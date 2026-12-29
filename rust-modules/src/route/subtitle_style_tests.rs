//! Subtitle appearance: the `ass_set_style_overrides` list the player hands libass for a text
//! track the app composed (#86). AUTHORED ASS/SSA tracks never reach this seam: their own style
//! is the author's, so nothing here can override it.

use super::*;

fn steps(scale: u8, position: u8, background: u8) {
    restore_subtitle_scale_step(scale);
    restore_subtitle_position_step(position);
    restore_subtitle_background_step(background);
}

#[test]
fn the_factory_look_asks_for_no_overrides() {
    let _serial = crate::testlock::serial();
    steps(SUBTITLE_SCALE_FACTORY, 0, 0);
    // An untouched preference must draw exactly what shipped, and an EMPTY list is how libass is
    // told there is nothing to override.
    assert_eq!(subtitle_style_overrides(), "");
}

/// The `FontSize` a size step draws. The factory step asks for no override at all, so the number
/// there is the composed header's own (`Style: Default,Inter,24` in `player/ass/tests.rs`).
fn font_size_at(step: u8) -> u32 {
    steps(step, 0, 0);
    let list = subtitle_style_overrides();
    match list.lines().find_map(|line| line.strip_prefix("FontSize=")) {
        Some(n) => n.parse().expect("the override carries a number"),
        None => 24,
    }
}

#[test]
fn the_size_ladder_climbs_with_the_pickers_labels() {
    let _serial = crate::testlock::serial();
    let sizes: Vec<u32> = (0..SUBTITLE_SCALE_STEPS).map(font_size_at).collect();
    assert!(
        sizes.windows(2).all(|pair| pair[1] > pair[0]),
        "the steps must climb in the labels' order (smaller, small, normal, large, larger): {sizes:?}"
    );
    assert_eq!(
        sizes[usize::from(SUBTITLE_SCALE_FACTORY)],
        24,
        "the factory step is the composed header's Inter 24, and the picker calls it Normal"
    );
}

#[test]
fn a_size_step_moves_the_font_size_and_leaves_the_rest_alone() {
    let _serial = crate::testlock::serial();
    steps(3, 0, 0);
    let list = subtitle_style_overrides();
    assert!(list.contains("FontSize=30"), "{list}");
    assert!(list.contains("MarginV=0"), "{list}");
    assert!(list.contains("BorderStyle=1"), "{list}");
}

#[test]
fn a_position_step_walks_the_vertical_margin() {
    let _serial = crate::testlock::serial();
    steps(0, 4, 0);
    assert!(subtitle_style_overrides().contains("MarginV=90"));
}

#[test]
fn a_background_step_boxes_the_line() {
    let _serial = crate::testlock::serial();
    steps(0, 0, 1);
    let half = subtitle_style_overrides();
    assert!(half.contains("BorderStyle=4"), "{half}");
    assert!(half.contains("BackColour=&H80000000"), "{half}");
    steps(0, 0, 2);
    let solid = subtitle_style_overrides();
    assert!(solid.contains("BorderStyle=4"), "{solid}");
    assert!(solid.contains("BackColour=&H00000000"), "{solid}");
}

#[test]
fn every_step_clamps_to_the_top_of_its_scale() {
    let _serial = crate::testlock::serial();
    steps(9, 9, 9);
    assert_eq!(subtitle_scale_step(), 4);
    assert_eq!(subtitle_position_step(), 4);
    assert_eq!(subtitle_background_step(), 2);
    assert!(subtitle_style_overrides().contains("FontSize=38"));
}
