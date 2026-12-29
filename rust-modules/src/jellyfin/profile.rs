//! profile — the DeviceProfile this television hands to Jellyfin's Media Decision Engine
//! (`POST /Items/{id}/PlaybackInfo`), the Jellyfin counterpart of the profile the retired
//! wire's transcoder built.
//!
//! ## One source of truth, read twice
//!
//! Every capability in the profile is read off [`crate::devcaps::caps`] — the SAME table
//! `route::video_direct_plays` gates on — because a profile that claims more than the local gate
//! is the over-claim bug class in both directions: the server would direct-offer what the
//! pipeline cannot decode, or transcode down what it can. Building the profile from the table
//! (rather than hand-keeping a second list) is what makes "the two cannot drift apart" literal
//! (`Caps::audio`'s own doc makes the same promise for the retired profile).
//!
//! ## What the profile deliberately does not say
//!
//! - **No VP9/AV1 in DirectPlayProfiles even when the panel decodes them** — the buffer-feed
//!   pipeline can only feed H.264/HEVC (the gate's own comment), so the panel's decoder is
//!   unreachable and advertising it would be an over-claim.
//! - **Image subtitle formats ARE claimed, as `External`.** This file used to say the opposite,
//!   on the belief that the renderer had no bitmap path; it has one (`ff.rs`'s
//!   `open_sub_decoder` decodes PGS/VobSub/DVB to pixels and the HUD draws them), and the
//!   embedded-subtitle gate in `route::plan` already listed them. Leaving them out was not
//!   conservative, it was wrong in the expensive direction: the server answered a PGS pick with
//!   a full video re-encode (h264_vaapi + a bitmap overlay at 28 Mbps, nine of them in one
//!   session) for a film that otherwise direct plays. `IMAGE_SUBTITLE_FORMATS` is that same
//!   gate's image half, so the profile cannot drift from what the client can draw.
//! - **Resolution bounds come from `hevc_max`** — the per-axis MIN across both decoder rows,
//!   i.e. the one bound that is true for every codec at once, which is exactly what a
//!   `CodecProfile` with a `*`-style scope must express (see `Caps::hevc_max`'s doc for the
//!   SoC shape that rule exists for).

/// Image subtitle codecs the client decodes ITSELF — `ff.rs`'s `open_sub_decoder` turns PGS,
/// VobSub and DVB packets into pixels and the HUD composites them.
///
/// `External` is Jellyfin's "the client renders this", and declaring them is what keeps a PGS
/// pick from being answered with a full video re-encode. The spellings are the ones a stream's
/// `Codec` arrives as, i.e. the image half of `route::plan`'s embedded-subtitle gate — the test
/// below refuses a profile that claims a format the gate would not draw.
const IMAGE_SUBTITLE_FORMATS: &[&str] = &[
    "pgssub",
    "pgs",
    "hdmv_pgs_subtitle",
    "vobsub",
    "dvdsub",
    "dvd",
    "dvd_subtitle",
    "dvbsub",
    "dvb_subtitle",
];

/// The subtitle half of the profile. Text keeps the two methods it has always had (`External`
/// for the sidecar path, `Embed` for the in-file one); images are `External` only — an image
/// track is never "embedded" in the sense of carrying text the server could hand over.
fn subtitle_profiles() -> Vec<serde_json::Value> {
    let mut profiles: Vec<serde_json::Value> = ["srt", "subrip", "ass", "ssa"]
        .iter()
        .map(|f| serde_json::json!({"Format": f, "Method": "External"}))
        .collect();
    for f in ["srt", "ass", "ssa"] {
        profiles.push(serde_json::json!({"Format": f, "Method": "Embed"}));
    }
    for f in IMAGE_SUBTITLE_FORMATS {
        profiles.push(serde_json::json!({"Format": f, "Method": "External"}));
    }
    profiles
}

/// The DeviceProfile as a JSON body, ready to POST. `ceiling` is the user's quality rung when
/// one is set (`route::Quality::ceiling()`): it becomes `MaxStreamingBitrate`, so a picked rung
/// binds the transcode the same way the retired `maxVideoBitrate` bound its own.
pub(crate) fn device_profile(ceiling: Option<crate::playback::Ceiling>) -> serde_json::Value {
    let caps = crate::devcaps::caps();
    let max_bps = ceiling
        .map(|c| c.max_kbps.saturating_mul(1_000))
        .unwrap_or(120_000_000);
    // The video codec list the pipeline can be FED — `route::video_direct_plays`'s exact
    // vocabulary (h264 always, hevc where the SoC's table lists the decoder).
    let video_codecs = if caps.hevc { "h264,hevc" } else { "h264" };
    let (max_w, max_h) = caps.hevc_max;
    let mut codec_profiles = Vec::new();
    if max_w > 0 && max_h > 0 {
        // One resolution bound applied to BOTH codecs — the per-axis min, per hevc_max's doc.
        for codec in ["h264", "hevc"] {
            codec_profiles.push(serde_json::json!({
                "Type": "Video",
                "Codec": codec,
                "Conditions": [
                    {"Condition": "LessThanEqual", "Property": "Width", "Value": max_w.to_string(), "IsRequired": false},
                    {"Condition": "LessThanEqual", "Property": "Height", "Value": max_h.to_string(), "IsRequired": false}
                ]
            }));
        }
    }
    serde_json::json!({
        "MaxStreamingBitrate": max_bps,
        "MaxStaticBitrate": max_bps,
        // The containers the demuxer actually streams — `route::part_is_streamable`'s list,
        // spelled Jellyfin's way. Anything else (avi, mov, wtv…) must come back as a transcode,
        // where Jellyfin remuxes-or-encodes as its own transcoder decides.
        "DirectPlayProfiles": [
            {"Type": "Video", "Container": "mkv", "VideoCodec": video_codecs, "AudioCodec": caps.dp_audio_profile()},
            {"Type": "Video", "Container": "mp4,m4v", "VideoCodec": video_codecs, "AudioCodec": caps.dp_audio_profile()},
            {"Type": "Audio", "Container": "mp3,aac,flac,ogg", "AudioCodec": "mp3,aac,flac,vorbis"}
        ],
        "TranscodingProfiles": [
            {
                "Type": "Video",
                "Container": "ts",
                "Protocol": "hls",
                // The re-encode TARGET is h264+aac even on an HEVC panel: Jellyfin's HEVC HLS
                // (fMP4, hvc1 tagging, webOS HLS player quirks) is precisely the unvalidated
                // surface the PoC must not depend on — 1080p h264 is the floor every path
                // already trusts. The direct-play gate keeps 4K HEVC OUT of this branch.
                "VideoCodec": "h264",
                "AudioCodec": "aac",
                "Context": "Streaming",
                "BreakOnNonKeyFrames": true,
                "MinSegments": 2,
                "SegmentLength": 6
            }
        ],
        "ContainerProfiles": [],
        "CodecProfiles": codec_profiles,
        // Everything here renders client-side: text through libass, images through the bitmap
        // decoder the HUD draws. `External` is the method that keeps the server from burning.
        "SubtitleProfiles": subtitle_profiles(),
        "ResponseProfiles": []
    })
}

/// The whole `PlaybackInfo` request body for one item. `UserId` is deliberately ABSENT — the
/// client fills it from its own token state at POST time, so this builder never touches
/// credential material. `start_ticks` carries the resume point when this POST decides a
/// RESUME's transcode (the HLS playlist is cut from that position server-side); a fresh start
/// passes 0 and the field simply says so.
pub(crate) fn playback_info_body(
    ceiling: Option<crate::playback::Ceiling>,
    start_ticks: i64,
) -> serde_json::Value {
    serde_json::json!({
        "DeviceProfile": device_profile(ceiling),
        "StartTimeTicks": start_ticks,
        "EnableDirectPlay": true,
        "EnableDirectStream": true,
        "EnableTranscoding": true,
        "AllowVideoStreamCopy": true,
        "AllowAudioStreamCopy": true,
        "AutoOpenLiveStream": false
    })
}

/// [`playback_info_body`] with an explicit track contract, for the re-transcode a mid-playback
/// audio switch starts. `media_source_id` MUST ride the BODY for the indices to be honoured:
/// probed against the live server, a request naming `AudioStreamIndex`/`SubtitleStreamIndex`
/// without it comes back with the DEFAULTS in the `TranscodingUrl` (the indices are silently
/// ignored), and a query-string spelling is ignored too. The plain builder keeps every field it
/// always had, so the resolve path's answer is byte-for-byte what it was.
pub(crate) fn playback_info_body_for(
    ceiling: Option<crate::playback::Ceiling>,
    start_ticks: i64,
    media_source_id: &str,
    audio_index: Option<i32>,
    subtitle_index: Option<i32>,
) -> serde_json::Value {
    let mut body = playback_info_body(ceiling, start_ticks);
    let obj = body.as_object_mut().expect("json! built an object");
    if !media_source_id.is_empty() {
        obj.insert("MediaSourceId".into(), media_source_id.into());
    }
    if let Some(i) = audio_index {
        obj.insert("AudioStreamIndex".into(), i.into());
    }
    if let Some(i) = subtitle_index {
        obj.insert("SubtitleStreamIndex".into(), i.into());
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profile_claims_exactly_what_the_gate_allows() {
        let p = device_profile(None);
        let s = serde_json::to_string(&p).unwrap();
        // direct-play containers are the demuxer's own list — no avi, no mov
        assert!(s.contains("\"Container\":\"mkv\""));
        assert!(s.contains("mp4,m4v"));
        assert!(!s.contains("avi"));
        // image subtitle formats ARE claimed, as External, so a PGS pick never becomes a
        // server-side burn-in — and never as anything the server would have to encode
        for f in IMAGE_SUBTITLE_FORMATS {
            assert!(
                p["SubtitleProfiles"].as_array().unwrap().iter().any(|e| {
                    e["Format"] == *f && e["Method"] == "External"
                }),
                "{f} is not offered as External"
            );
        }
        for e in p["SubtitleProfiles"].as_array().unwrap() {
            if e["Method"] == "Encode" || e["Method"] == "Hls" {
                panic!("the client renders its own subtitles: {e}");
            }
        }
        // the transcode target is the trusted floor, not the panel's best decoder
        assert!(s.contains("\"VideoCodec\":\"h264\""));
        assert!(s.contains("\"Protocol\":\"hls\""));
    }

    /// The profile must not claim an image format the player would not draw. `route::plan`'s
    /// gate is what decides whether an embedded pick renders or turns the session into a burn,
    /// and it is the same list the demuxer picks a bitmap decoder against.
    #[test]
    fn every_image_format_claimed_is_one_the_client_draws() {
        for f in IMAGE_SUBTITLE_FORMATS {
            assert!(
                crate::route::is_dp_subtitle(f),
                "{f} is claimed but the render gate would refuse it"
            );
        }
    }

    #[test]
    fn a_quality_rung_becomes_max_streaming_bitrate() {
        let c = crate::playback::Ceiling { max_kbps: 8_000, max_w: 1920, max_h: 1080 };
        let p = device_profile(Some(c));
        assert_eq!(p["MaxStreamingBitrate"], 8_000_000);
        let p = device_profile(None);
        assert_eq!(p["MaxStreamingBitrate"], 120_000_000);
    }

    /// The track-selecting body is the same object the resolve path sends when no track is named,
    /// plus the fields a mid-playback pick needs. The `MediaSourceId` half is load-bearing and
    /// easy to lose: probed against the live server, a request naming
    /// `AudioStreamIndex`/`SubtitleStreamIndex` WITHOUT it comes back with the DEFAULTS in the
    /// `TranscodingUrl` — the indices are silently ignored, which is exactly the dead end this
    /// builder exists to avoid.
    #[test]
    fn the_track_selecting_body_names_the_source_and_the_streams() {
        let plain = playback_info_body(None, 0);
        let chosen = playback_info_body_for(None, 12_000_000, "ms-1", Some(2), Some(5));
        assert_eq!(chosen["MediaSourceId"], "ms-1");
        assert_eq!(chosen["AudioStreamIndex"], 2);
        assert_eq!(chosen["SubtitleStreamIndex"], 5);
        assert_eq!(chosen["StartTimeTicks"], 12_000_000);
        // Everything the plain builder sends is still there — the track contract is additive.
        for key in [
            "DeviceProfile",
            "EnableDirectPlay",
            "EnableDirectStream",
            "EnableTranscoding",
        ] {
            assert_eq!(chosen[key], plain[key], "{key} moved");
        }
        // No source id → none of the three keys at all (the resolve path's shape).
        let bare = playback_info_body_for(None, 0, "", None, None);
        assert!(bare.get("MediaSourceId").is_none());
        assert!(bare.get("AudioStreamIndex").is_none());
        assert!(bare.get("SubtitleStreamIndex").is_none());
    }
}
