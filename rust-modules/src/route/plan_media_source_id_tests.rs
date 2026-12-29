//! **The `MediaSourceId` contract** — issue #469.
//!
//! Jellyfin ignores `AudioStreamIndex` and `SubtitleStreamIndex` when a `PlaybackInfo` request
//! carries no `MediaSourceId`. Butaca derived the id as "the picked version, or nothing when that
//! version IS the item id", so every film with a single source sent no id at all and the viewer's
//! language pick came back as the default. An item whose only source is its own id still names that
//! id: it is a valid `MediaSourceId`, and it is what the server's own clients send.

use super::*;

#[test]
fn a_single_source_item_names_its_own_id_as_the_media_source() {
    assert_eq!(media_source_id_for("rk-film", ""), "rk-film");
    assert_eq!(media_source_id_for("rk-film", "rk-film"), "rk-film");
    assert_eq!(media_source_id_for("rk-film", "version-2"), "version-2");
}

/// The body the server reads: the id lands in `MediaSourceId`, never as an empty string.
#[test]
fn the_playback_info_body_carries_the_id() {
    let body = crate::jellyfin::profile::playback_info_body_for(
        None,
        0,
        media_source_id_for("rk-film", ""),
        Some(2),
        Some(-1),
    );
    assert_eq!(body["MediaSourceId"], "rk-film");
    assert_eq!(body["AudioStreamIndex"], 2);
}
