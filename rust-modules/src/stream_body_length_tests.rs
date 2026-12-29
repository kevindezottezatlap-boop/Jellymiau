//! **A body that owes exactly 4 GiB is not a finished body** — the 32-bit narrowing that stopped a
//! film at 48%.
//!
//! Measured on the television, 2026-12-12, v0.11.0: *Lilo & Stitch*, a 7.7 GB direct-play MKV,
//! stopped at byte 4,018,793,199 of 8,313,760,495 — three times, at the same byte, with a healthy
//! server (a range request from that byte answers 206 from the set and from the LAN) and the film's
//! own bytes readable at that offset on the server's disk.
//!
//! The arithmetic is the tell: `8,313,760,495 - 4,018,793,199 = 4,294,967,296 = 2^32` exactly, and
//! the reopens at that offset had exactly `2^32` bytes left for the same reason (Jellyfin caps one
//! range response at 4 GiB). `(content_length - consumed) as usize` truncates to 0 there on armv7,
//! where `usize` is 32 bits, so the reader's `remain == 0` read "the body is finished".
//!
//! The host suite runs on a 64-bit pointer width and therefore CANNOT reproduce the truncation:
//! these two tests pin the fix instead, one on the helper's arithmetic and one on the source, which
//! is the shape that would have caught it (`ci/check-statics.sh`'s convention for a defect a host
//! test cannot embody).

use super::*;

/// The helper keeps the count in `i64` and saturates only the clamp. A test on a 64-bit host sees
/// the large `usize`; a 32-bit build sees `usize::MAX`. Both must see `left` as `2^32`, never 0.
#[test]
fn a_body_that_owes_exactly_four_gibibytes_owes_something() {
    let mut hs: HttpStream = unsafe { std::mem::zeroed() };
    hs.content_length = 8_313_760_495;
    hs.consumed = 4_018_793_199;
    let (left, room) = remaining_in_body(&hs).expect("a sized body answers");
    assert_eq!(left, 4_294_967_296, "the zero test must see 2^32, not a truncated 0");
    assert_eq!(room, usize::try_from(4_294_967_296i64).unwrap_or(usize::MAX));
    assert!(room > 0, "and the clamp must never narrow it to nothing");
}

/// A finished body still answers zero, in `i64`, and the caller's `remain == 0` finish still runs.
#[test]
fn a_finished_body_still_answers_zero() {
    let mut hs: HttpStream = unsafe { std::mem::zeroed() };
    hs.content_length = 1024;
    hs.consumed = 1024;
    assert_eq!(remaining_in_body(&hs), Some((0, 0)));
    hs.consumed = 2048;
    assert_eq!(remaining_in_body(&hs), Some((0, 0)), "an overrun clamps too, never wraps");
    hs.content_length = -1;
    assert_eq!(remaining_in_body(&hs), None, "an unsized body has no remainder");
}

/// **The source check.** `as usize` on this subtraction is the bug; there is no way to write it
/// that a reader would notice, and no host test that can fail, so the file itself is graded.
#[test]
fn the_remaining_count_is_never_narrowed_by_a_cast() {
    let src = include_str!("stream.rs");
    for (n, line) in src.lines().enumerate() {
        if !line.contains("consumed") || line.trim_start().starts_with("//") {
            continue;
        }
        assert!(
            !line.contains("as usize"),
            "stream.rs:{}: narrowing a remaining-byte count with `as usize` truncates on armv7 \
             and reads a 4 GiB remainder as a finished body: {line}",
            n + 1
        );
    }
}
