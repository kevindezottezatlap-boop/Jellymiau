//! Version selection (issue #453): an explicit pick wins, and without one the first version the
//! set can direct-play is chosen. Pure, so the whole rule is graded without a server or an engine.

use super::*;
use crate::metadata::{Dovi, SourceVersion, Stream};

fn caps_at(width: u32, height: u32) -> crate::devcaps::Caps {
    let mut caps = crate::devcaps::Caps::assumed();
    caps.hevc_max = (width, height);
    caps
}

fn version(id: &str, vcodec: &str, width: i64, height: i64, acodec: &str, container: &str) -> SourceVersion {
    SourceVersion {
        id: id.to_string(),
        name: String::new(),
        container: container.to_string(),
        width,
        height,
        video_fps: 24.0,
        bitrate: 20_000,
        vcodec: vcodec.to_string(),
        acodec: acodec.to_string(),
        dovi: Dovi::NONE,
        audio: vec![Stream {
            codec: acodec.to_string(),
            channels: 2,
            ..Default::default()
        }],
        subs: Vec::new(),
    }
}

#[test]
fn an_explicit_pick_wins_even_when_the_default_would_be_another_version() {
    let versions = vec![
        version("ms-4k", "hevc", 3840, 2160, "aac", "mkv"),
        version("ms-1080", "h264", 1920, 1080, "aac", "mkv"),
    ];
    let picked = pick_version(&versions, "ms-4k", DirectPlayMode::Auto, &caps_at(1920, 1088))
        .expect("a listed id must select its version");
    assert_eq!(picked.id, "ms-4k");
}

#[test]
fn the_default_skips_a_version_the_set_cannot_decode() {
    let versions = vec![
        version("ms-4k", "hevc", 3840, 2160, "aac", "mkv"),
        version("ms-1080", "h264", 1920, 1080, "aac", "mkv"),
    ];
    let picked = pick_version(&versions, "", DirectPlayMode::Auto, &caps_at(1920, 1088))
        .expect("two versions, one decodable");
    assert_eq!(picked.id, "ms-1080", "the 1080p copy is the one this set can direct-play");
}

#[test]
fn a_version_with_no_direct_playable_audio_does_not_win() {
    let versions = vec![
        version("ms-dts", "h264", 1920, 1080, "dts", "mkv"),
        version("ms-aac", "h264", 1920, 1080, "aac", "mkv"),
    ];
    let picked = pick_version(&versions, "", DirectPlayMode::Auto, &caps_at(4096, 2176))
        .expect("two versions");
    assert_eq!(picked.id, "ms-aac", "the assumed cap set direct-plays AAC, not DTS");
}

#[test]
fn with_no_decodable_version_the_primary_is_the_fallback() {
    let versions = vec![
        version("ms-4k-a", "hevc", 3840, 2160, "aac", "mkv"),
        version("ms-4k-b", "hevc", 3840, 2160, "aac", "mkv"),
    ];
    let picked = pick_version(&versions, "", DirectPlayMode::Auto, &caps_at(1920, 1088))
        .expect("a non-empty list always answers");
    assert_eq!(picked.id, "ms-4k-a", "no decodable version: the primary keeps today's behaviour");
}

#[test]
fn a_single_version_is_always_the_answer() {
    let versions = vec![version("ms-only", "hevc", 3840, 2160, "dts", "mkv")];
    let picked = pick_version(&versions, "", DirectPlayMode::Auto, &caps_at(1920, 1088))
        .expect("one version");
    assert_eq!(picked.id, "ms-only");
}

#[test]
fn an_empty_list_asks_for_no_version() {
    assert!(pick_version(&[], "", DirectPlayMode::Auto, &caps_at(4096, 2176)).is_none());
}
