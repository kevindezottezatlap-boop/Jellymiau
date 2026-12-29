//! Dolby Vision configuration records and H.264/HEVC packet framing: AVCC-to-
//! Annex B conversion, NAL bounds checks, and keyframe detection.

use super::*;
#[allow(unused_imports)]
use super::test_support::*;

/// **Profile 5** — single-layer IPT-PQ. `bl_compat = 0` ("none") is the field that says the
/// base layer is not displayable by a decoder that ignores the RPU, and it is the whole
/// reason this record is read at all.
#[test]
fn a_profile_5_record_parses_with_no_base_layer_compatibility() {
    let d = parse_dovi_conf(&dovi_bytes(5, 6, 1, 0, 1, 0)).expect("nine bytes is a record");
    assert_eq!(d.dv_profile, 5);
    assert_eq!(d.dv_bl_signal_compatibility_id, 0);
    assert_eq!(d.el_present_flag, 0);
    assert_eq!(d.rpu_present_flag, 1);
    assert_eq!(d.bl_present_flag, 1);
    assert_eq!(d.dv_level, 6);
    assert_eq!(d.dv_version_major, 1);
}

/// **Profile 7** — dual layer. The enhancement-layer flag is what identifies it; note the
/// compatibility id is 6 here (the value the dev server reports for its P7 item), so a reader
/// that only looked at `bl_compat == 0` would call this file fine.
#[test]
fn a_profile_7_record_parses_with_an_enhancement_layer() {
    let d = parse_dovi_conf(&dovi_bytes(7, 6, 1, 1, 1, 6)).expect("nine bytes is a record");
    assert_eq!(d.dv_profile, 7);
    assert_eq!(d.el_present_flag, 1);
    assert_eq!(
        d.dv_bl_signal_compatibility_id, 6,
        "NOT 0 — the trap this test exists to hold"
    );
}

/// **Profile 8.1** — the base layer IS HDR10, which `bl_compat = 1` is exactly the statement
/// of. Nothing about this file should change behaviour anywhere.
#[test]
fn a_profile_8_1_record_parses_as_hdr10_compatible() {
    let d = parse_dovi_conf(&dovi_bytes(8, 6, 1, 0, 1, 1)).expect("nine bytes is a record");
    assert_eq!(d.dv_profile, 8);
    assert_eq!(d.dv_bl_signal_compatibility_id, 1);
    assert_eq!(d.el_present_flag, 0);
}

/// The ABSENT case, and the short one. A file with no Dolby Vision has no side-data entry at
/// all, which `dovi_conf` reports as `None` without ever reaching here; what this pins is the
/// other way in — a TRUNCATED payload must not be read as a partial record, because nine
/// bytes taken out of a seven-byte allocation is a heap overread that returns a plausible
/// profile number rather than crashing.
#[test]
fn a_short_record_is_not_a_partial_record() {
    assert_eq!(parse_dovi_conf(&[]), None);
    assert_eq!(
        parse_dovi_conf(&[1, 0, 5, 6, 1, 0, 1, 0]),
        None,
        "eight bytes is not nine"
    );
    // exactly nine is the boundary, and it is inclusive
    assert!(parse_dovi_conf(&dovi_bytes(5, 6, 1, 0, 1, 0)).is_some());
    // a LONGER payload is fine and expected — a future FFmpeg may append fields, and the
    // nine we read keep their meaning
    let mut long = dovi_bytes(8, 6, 1, 0, 1, 1);
    long.extend_from_slice(&[0xAA; 7]);
    assert_eq!(parse_dovi_conf(&long).map(|d| d.dv_profile), Some(8));
}

/// Every field at its own offset: nine distinct byte values in, nine distinct values out.
/// A transposition of any adjacent pair — the one mistake a hand-written record parse is
/// actually prone to — fails here and nowhere else.
#[test]
fn every_field_reads_from_its_own_byte() {
    let d = parse_dovi_conf(&[10, 11, 12, 13, 14, 15, 16, 17, 18]).unwrap();
    assert_eq!(d.dv_version_major, 10);
    assert_eq!(d.dv_version_minor, 11);
    assert_eq!(d.dv_profile, 12);
    assert_eq!(d.dv_level, 13);
    assert_eq!(d.rpu_present_flag, 14);
    assert_eq!(d.el_present_flag, 15);
    assert_eq!(d.bl_present_flag, 16);
    assert_eq!(d.dv_bl_signal_compatibility_id, 17);
    assert_eq!(d.dv_md_compression, 18);
}

// -- nal_end: the 32-bit bounds guard -------------------------------------------------

#[test]
fn nal_end_accepts_a_nal_that_fits() {
    assert_eq!(nal_end(4, 10, 64), Some(14));
    assert_eq!(
        nal_end(4, 60, 64),
        Some(64),
        "a NAL ending exactly at `size` is valid"
    );
}

#[test]
fn nal_end_rejects_empty_and_overrun() {
    assert_eq!(
        nal_end(4, 0, 64),
        None,
        "a zero-length NAL terminates the walk"
    );
    assert_eq!(
        nal_end(4, 61, 64),
        None,
        "one byte past the end is rejected"
    );
}

/// Documents the defect `nal_end` exists to prevent. `usize` is 32 bits on the TV, so the
/// guard that shipped — `i + nl > size` — WRAPPED for a length near u32::MAX, passed its own
/// bounds check, and panicked the demux thread inside the slice. This assertion cannot fail
/// on a 64-bit host (the wrap is unreachable here), so it is a documentation test, not a
/// regression gate: the real gate is that `nal_end` is a named function whose doc says not to
/// inline it back. Both halves are asserted so the delta is unambiguous to a future reader.
#[test]
fn nal_end_rejects_what_the_old_32bit_guard_accepted() {
    let (i, nl, size) = (4usize, 0xFFFF_FFFCusize, 64usize);
    let old_guard_overruns = (i as u32).wrapping_add(nl as u32) > size as u32;
    assert!(
        !old_guard_overruns,
        "on 32-bit the old guard computed 0 and let this through"
    );
    assert_eq!(
        nal_end(i, nl, size),
        None,
        "the width-explicit guard rejects it on every target"
    );
}

// -- packet_to_annexb ------------------------------------------------------------------

#[test]
fn h264_idr_is_a_keyframe_and_gets_the_parameter_set_prepended() {
    // nal_unit_type is the low 5 bits of byte 0; type 5 == IDR.
    let buf = avcc(&[&[0x65, 0xAA, 0xBB]]);
    let param = [0u8, 0, 0, 1, 0x67, 0x42];
    let (key, out) = to_annexb(&buf, false, &param);
    assert!(key, "0x65 & 0x1f == 5 is an IDR");
    assert!(
        out.starts_with(&param),
        "a keyframe AU must carry the SPS/PPS"
    );
    assert_eq!(&out[param.len()..], &[0, 0, 0, 1, 0x65, 0xAA, 0xBB]);
}

#[test]
fn h264_non_idr_is_not_a_keyframe_and_gets_no_parameter_set() {
    let buf = avcc(&[&[0x41, 0x01]]); // type 1, non-IDR slice
    let (key, out) = to_annexb(&buf, false, &[0xDE, 0xAD]);
    assert!(!key);
    assert_eq!(
        out,
        vec![0, 0, 0, 1, 0x41, 0x01],
        "no parameter set on a non-keyframe"
    );
}

/// **An H.264 I-frame that is not an IDR is a keyframe when the container says so.** A Blu-ray
/// remux (Brink of War, 2026-10-26) has one IDR, its first frame; every later random access
/// point is a non-IDR I-slice behind a recovery point, which Matroska flags as a keyframe and its
/// Cues index. With only IDR counted, every seek landed on one of them and the post-seek rebase
/// waited for a keyframe that never came: the player sat on "Buffering…" at the target for good.
#[test]
fn h264_a_flagged_non_idr_i_frame_is_a_keyframe_and_gets_the_parameter_set() {
    // slice header: first_mb_in_slice ue(0) = '1', slice_type ue(7) (I, all slices) = '0001000'
    let i_slice: &[u8] = &[0x21, 0x88, 0xAA, 0xBB];
    let buf = avcc(&[i_slice]);
    let param = [0, 0, 0, 1, 0x67, 0x42];
    let (key, out) = to_annexb_flagged(&buf, &param);
    assert!(key, "a container keyframe whose slice is I is a random access point");
    assert_eq!(&out[..param.len()], &param, "and carries the parameter sets like an IDR");
    // slice_type ue(2) (I) = '011'
    assert!(to_annexb_flagged(&avcc(&[&[0x21, 0xB0, 0x00]]), &[]).0, "slice_type 2 is I too");
}

/// The container's flag alone does not make a P- or B-slice a keyframe (a muxer that flags every
/// block must not let a seek land on a frame that references pictures the decoder never saw),
/// and an unflagged I-slice is not one either: only an IDR needs no flag.
#[test]
fn h264_a_flagged_p_slice_and_an_unflagged_i_slice_are_not_keyframes() {
    // slice_type ue(0) (P) = '1' -> header byte '1' '1' ... = 0xC0
    assert!(!to_annexb_flagged(&avcc(&[&[0x21, 0xC0, 0x00]]), &[]).0, "a flagged P-slice");
    // slice_type ue(6) (B, all slices) = '00111' -> '1' '00111' '00' = 0x9C
    assert!(!to_annexb_flagged(&avcc(&[&[0x01, 0x9C, 0x00]]), &[]).0, "a flagged B-slice");
    assert!(!to_annexb(&avcc(&[&[0x21, 0x88, 0xAA]]), false, &[]).0, "an unflagged I-slice");
}

/// An unflagged I-slice IS a keyframe when its AU repeats the SPS ahead of it: that is how a
/// Blu-ray stream marks a random access point, whatever its muxer flagged.
#[test]
fn h264_an_i_slice_behind_an_in_band_sps_is_a_keyframe() {
    let (sps, pps): (&[u8], &[u8]) = (&[0x67, 0x4D, 0x40, 0x29], &[0x68, 0xEE, 0x3C]);
    assert!(to_annexb(&avcc(&[sps, pps, &[0x21, 0x88, 0xAA]]), false, &[]).0, "SPS + PPS + I-slice");
    assert!(!to_annexb(&avcc(&[sps, pps, &[0x21, 0xC0, 0x00]]), false, &[]).0, "SPS + PPS + P-slice");
}

#[test]
fn hevc_irap_range_is_detected_as_a_keyframe() {
    // HEVC nal type is bits 1..6 of byte 0; IRAP is 16..=23.
    for t in [16u8, 19, 23] {
        let buf = avcc(&[&[t << 1, 0x01, 0x02]]);
        assert!(to_annexb(&buf, true, &[]).0, "HEVC type {t} is IRAP");
    }
    for t in [1u8, 15, 24] {
        let buf = avcc(&[&[t << 1, 0x01, 0x02]]);
        assert!(!to_annexb(&buf, true, &[]).0, "HEVC type {t} is not IRAP");
    }
}

#[test]
fn every_nal_is_emitted_with_a_start_code() {
    let buf = avcc(&[&[0x41, 0x01], &[0x41, 0x02], &[0x41, 0x03]]);
    let (_, out) = to_annexb(&buf, false, &[]);
    assert_eq!(
        out,
        vec![
            0, 0, 0, 1, 0x41, 0x01, 0, 0, 0, 1, 0x41, 0x02, 0, 0, 0, 1, 0x41, 0x03
        ]
    );
}

/// A length field that claims more bytes than the packet holds must truncate cleanly rather
/// than panic — this is the ordinary shape of a corrupt or mid-transfer-truncated AU.
#[test]
fn a_length_past_the_end_truncates_instead_of_panicking() {
    let mut buf = avcc(&[&[0x41, 0x01]]);
    buf.extend_from_slice(&0xFFFF_FF00u32.to_be_bytes()); // absurd length, no payload
    buf.extend_from_slice(&[0x41, 0x02]);
    let (key, out) = to_annexb(&buf, false, &[]);
    assert!(!key);
    assert_eq!(
        out,
        vec![0, 0, 0, 1, 0x41, 0x01],
        "the good NAL survives, the bad one stops the walk"
    );
}

#[test]
fn a_runt_packet_is_rejected_before_any_indexing() {
    let (key, out) = to_annexb(&[0x00, 0x00], false, &[0xFF]);
    assert!(!key);
    assert!(out.is_empty(), "size < nls + 1 must bail before the walk");
}

// -- Dolby Vision Profile 7 -> 8.1 on the feed path (ported from sostk/native-jelly) ---------

fn dv_record(profile: u8, el: u8, bl: u8, rpu: u8, compat: u8) -> AVDOVIDecoderConfigurationRecord {
    AVDOVIDecoderConfigurationRecord {
        dv_version_major: 1,
        dv_version_minor: 0,
        dv_profile: profile,
        dv_level: 6,
        rpu_present_flag: rpu,
        el_present_flag: el,
        bl_present_flag: bl,
        dv_bl_signal_compatibility_id: compat,
        dv_md_compression: 0,
    }
}

/// Only a Profile 7 with an enhancement layer, a base layer, RPUs and the HDR10-compatible base (6)
/// arms the conversion; every other record leaves the feed alone.
#[test]
fn only_an_eligible_profile_7_record_arms_the_conversion() {
    assert!(dovi_converts_to_p81(&dv_record(7, 1, 1, 1, 6)));
    assert!(!dovi_converts_to_p81(&dv_record(8, 0, 1, 1, 1)), "Profile 8.1 needs nothing");
    assert!(!dovi_converts_to_p81(&dv_record(5, 0, 1, 1, 0)), "Profile 5");
    assert!(!dovi_converts_to_p81(&dv_record(7, 1, 1, 1, 2)), "a reserved compatibility id");
    assert!(!dovi_converts_to_p81(&dv_record(7, 0, 1, 1, 6)), "no enhancement layer flag");
    assert!(!dovi_converts_to_p81(&dv_record(7, 1, 0, 1, 6)), "no base layer flag");
    assert!(!dovi_converts_to_p81(&dv_record(7, 1, 1, 0, 6)), "no RPU flag");
}

#[test]
fn the_layer_id_reads_both_halves_of_the_nal_header() {
    assert_eq!(hevc_layer_id(&[0x02, 0x01]), 0);
    assert_eq!(hevc_layer_id(&[0x02, 0x09]), 1);
    assert_eq!(hevc_layer_id(&[0x03, 0x01]), 32, "bit 0 of byte 0 is the HIGH bit");
    assert_eq!(hevc_layer_id(&[0x02]), 0, "a runt NAL is never mistaken for an EL");
}

#[test]
fn an_enhancement_layer_nal_is_recognised_by_either_spelling() {
    assert!(is_dv_enhancement_layer(&[0x7E, 0x01, 0x40, 0x01]), "UNSPEC63 wrapper");
    assert!(is_dv_enhancement_layer(&[0x02, 0x09]), "a layer-1 slice");
    assert!(!is_dv_enhancement_layer(&[0x02, 0x01]), "a base-layer slice");
    assert!(!is_dv_enhancement_layer(&[0x7C, 0x01]), "the RPU is not the enhancement layer");
    assert!(!is_dv_enhancement_layer(&[0x7E]), "a runt NAL");
}

/// Armed, the enhancement layer never reaches the pipeline, whichever way it is carried, and the base
/// layer is emitted byte for byte.
#[test]
fn an_armed_profile_7_feed_drops_the_enhancement_layer() {
    let bl = [0x02u8, 0x01, 0xAA];
    let el_wrapped = [0x7Eu8, 0x01, 0x02, 0x01, 0xBB];
    let el_layer1 = [0x02u8, 0x09, 0xBB];
    let (_, out) = to_annexb_p7(&avcc(&[&bl, &el_wrapped, &el_layer1]), &[]);
    assert_eq!(out, vec![0, 0, 0, 1, 0x02, 0x01, 0xAA]);
}

/// The rewrite is `dovi_tool -m 2`'s, byte for byte: dovi_tool's own MEL test RPU comes out as the
/// 8.1 RPU dovi_tool's suite expects of that conversion, and the packet carries it in the RPU's place.
#[test]
fn an_armed_feed_rewrites_profile_7_rpus_as_dovi_tool_does() {
    let orig = rpu_fixture_nal(include_bytes!("../../tests/fixtures/dovi-p7-mel-rpu.bin"));
    let want = rpu_fixture_nal(include_bytes!("../../tests/fixtures/dovi-p7-mel-to-81-rpu.bin"));
    assert_eq!(rewrite_dv_rpu_p7_to_p81(&orig).as_deref(), Some(&want[..]));
    let bl = [0x02u8, 0x01, 0xAA];
    let (_, out) = to_annexb_p7(&avcc(&[&bl, &orig]), &[]);
    let mut expect = vec![0, 0, 0, 1, 0x02, 0x01, 0xAA, 0, 0, 0, 1];
    expect.extend_from_slice(&want);
    assert_eq!(out, expect);
}

/// A full enhancement layer's RPU converts too; dovi_tool keeps no mode-2 output for its FEL asset, so
/// this holds the profile the result parses back as: what the panel is told is 8 must read as 8.
#[test]
fn a_full_enhancement_layer_rpu_converts_to_profile_8() {
    let orig = rpu_fixture_nal(include_bytes!("../../tests/fixtures/dovi-p7-fel-rpu.bin"));
    let parse = |nal: &[u8]| dolby_vision::rpu::dovi_rpu::DoviRpu::parse_unspec62_nalu(nal).unwrap();
    assert_eq!(parse(&orig).dovi_profile, 7);
    let out = rewrite_dv_rpu_p7_to_p81(&orig).expect("a FEL RPU converts");
    assert_eq!(&out[..2], &[0x7C, 0x01], "still an UNSPEC62 NAL");
    assert_eq!(parse(&out).dovi_profile, 8);
}

/// An RPU that is already single-layer is handed back unchanged, not re-encoded.
#[test]
fn a_profile_8_rpu_is_left_as_it_was() {
    let p8 = rpu_fixture_nal(include_bytes!("../../tests/fixtures/dovi-p7-mel-to-81-rpu.bin"));
    assert_eq!(rewrite_dv_rpu_p7_to_p81(&p8).as_deref(), Some(&p8[..]));
}

/// Flipped bits anywhere in an RPU fail its checksum, so the parser (which panics on syntax it does not
/// implement, before it looks at the checksum) never sees them. Every single-byte corruption is tried.
#[test]
fn a_damaged_rpu_is_refused_before_it_is_parsed() {
    let good = rpu_fixture_nal(include_bytes!("../../tests/fixtures/dovi-p7-mel-rpu.bin"));
    assert!(rpu_checksum_holds(&good));
    for at in 3..good.len() {
        let mut bad = good.clone();
        bad[at] ^= 0x55;
        assert_eq!(rewrite_dv_rpu_p7_to_p81(&bad), None, "byte {at}");
    }
    assert!(!rpu_checksum_holds(&[]));
    assert!(!rpu_checksum_holds(&[0x7C, 0x01, 0x19]));
}

/// An RPU the converter cannot parse is DROPPED, never forwarded as-is: a Profile 8 declaration followed
/// by a Profile 7 RPU is worse than a frame with no RPU at all.
#[test]
fn an_unconvertible_rpu_is_dropped_on_an_armed_feed() {
    let bl = [0x02u8, 0x01, 0xAA];
    let bad_rpu = [0x7Cu8, 0x01, 0x00, 0x00, 0x00];
    let (_, out) = to_annexb_p7(&avcc(&[&bl, &bad_rpu]), &[]);
    assert_eq!(out, vec![0, 0, 0, 1, 0x02, 0x01, 0xAA]);
}

/// The conversion runs before, not instead of, the HDR10+ strip: a converted stream still loses its
/// per-frame HDR10+ SEI (which stalls this TV's decoder), and keeps every other NAL.
#[test]
fn an_armed_feed_still_strips_hdr10plus() {
    let bl = [0x02u8, 0x01, 0xAA];
    let hdr10plus = [0x4Eu8, 0x01, 0x04, 0x05, 0xB5, 0x00, 0x3C, 0x00, 0x01];
    let (_, out) = to_annexb_p7(&avcc(&[&hdr10plus, &bl]), &[]);
    assert_eq!(out, vec![0, 0, 0, 1, 0x02, 0x01, 0xAA]);
}

/// Unarmed (every stream that is not a converted Profile 7) nothing changes: enhancement-layer NALs and
/// RPUs pass through exactly as they always did.
#[test]
fn an_unarmed_feed_is_untouched_by_the_conversion() {
    let el_wrapped = [0x7Eu8, 0x01, 0xBB];
    let el_layer1 = [0x02u8, 0x09, 0xBB];
    let rpu = [0x7Cu8, 0x01, 0x19, 0x08];
    let (_, out) = to_annexb(&avcc(&[&el_wrapped, &el_layer1, &rpu]), true, &[]);
    assert_eq!(
        out,
        vec![0, 0, 0, 1, 0x7E, 0x01, 0xBB, 0, 0, 0, 1, 0x02, 0x09, 0xBB, 0, 0, 0, 1, 0x7C, 0x01, 0x19, 0x08]
    );
}
