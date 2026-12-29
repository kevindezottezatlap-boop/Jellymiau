//! What the shipped faces actually carry, and what the bar measures with it.
//!
//! Until 2026-12-06 these tests asserted Manrope's and Fraunces' own GPOS pairs, baked into their
//! cuts, against the reference's `getBoundingClientRect()` numbers. The Litefin redesign ships
//! Poppins, which carries no `kern` table and no `tnum` feature: the module still lays a run out
//! from the face's own `hmtx` advances (that is what makes per-glyph offsets available at all), but
//! no pair adjusts them. These tests pin that reality, so a face that starts carrying pairs again
//! shows up as a failure here rather than as a bar that quietly moved.
use super::*;

#[test]
fn the_parsed_faces_carry_no_pairs() {
    for role in [
        FontRole::Interface,
        FontRole::InterfaceMedium,
        FontRole::InterfaceSub,
        FontRole::Brand,
        FontRole::Clock,
    ] {
        let k = table(role).unwrap_or_else(|| panic!("{role:?} is not parsed at all"));
        assert!(
            k.pairs.is_empty(),
            "{role:?} carries {} kern pairs: Poppins has none, so a table appeared in the cut",
            k.pairs.len()
        );
    }
}

#[test]
fn the_bar_lays_a_label_out_from_its_own_advances() {
    let (total, glyphs) = glyphs(FontRole::InterfaceSub, "Favoritos", 24)
        .expect("the pill face is parsed");
    // Nine glyphs, one offset each, strictly advancing left to right.
    assert_eq!(glyphs.len(), "Favoritos".chars().count());
    assert_eq!(glyphs[0].dx, 0.0);
    for pair in glyphs.windows(2) {
        assert!(pair[1].dx > pair[0].dx, "offsets must advance: {pair:?}");
    }
    // Poppins Medium, 1000 upem: the nine advances sum to 4599 units, 110.376px at 24.
    assert!((total - 110.376).abs() < 0.05, "laid out {total}");
}

#[test]
fn layout_width_answers_from_the_face_not_from_the_fallback() {
    let word = std::ffi::CString::new("Favoritos").unwrap();
    let measured = layout_width(FontRole::InterfaceSub, word.as_c_str(), 24, || 999.0);
    assert!((measured - 110.376).abs() < 0.05, "measured {measured}");
}
