//! Session-file backward compatibility: origins, tier, playback quality, and auto-sign-in.

use super::*;
use super::test_support::*;

/// **THE COMPATIBILITY GATE: a session file written by 0.4.1 must still boot.**
///
/// That build knew nothing about origins — it wrote `address` and `port` and no more — and
/// every signed-in television in the world is holding one of these files right now. If
/// `Session::server` failed to carry through, the cost is not a degraded feature: `app.rs`'s
/// boot gate runs on `can_go_local()`, so the app would land on the QR sign-in screen on
/// **every boot for every existing user**, which is a silent sign-out that no test above this
/// one can see (the roster lists are soft-parsed — `de_soft_vec` — but the primary is not a
/// disposable entry, and nothing soft-parses a MISSING field into a different meaning).
///
/// Written as literal 0.4.1-shaped JSON rather than by serialising a `Session`, because the
/// thing under test is precisely that today's struct is not what wrote those bytes.
#[test]
fn a_session_file_written_before_origins_existed_still_boots_as_plain_http() {
    // Byte-for-byte the shape 0.4.1 wrote: no `origin` on the primary, none on any source.
    let v041 = r#"{"client_id":"cid-1","account_token":"acct",
        "server":{"name":"Mac mini","machine_id":"aaaa1111","address":"192.168.0.10",
                  "port":32400,"token":"tok-own"},
        "user":{"id":7,"uuid":"u-7","title":"Gleb","thumb":"","token":"tok-user"},
        "sources":[
          {"machine_id":"aaaa1111","name":"Mac mini","shared_by":"","owned":true,
           "address":"192.168.0.10","port":32400,"token":"tok-own"},
          {"machine_id":"bbbb2222","name":"nas-home","shared_by":"friend","owned":false,
           "address":"203.0.113.9","port":31234,"token":"tok-share"}]}"#;
    let s: Session = serde_json::from_str(v041).expect("a 0.4.1 session file still parses");

    // the boot gate itself — this is the assertion whose failure is the silent sign-out
    assert!(
        s.can_go_local(),
        "a 0.4.1 session must still reach Home without a QR code"
    );

    // …and it boots against exactly the address it always did, as plain http
    let o = s.server.origin();
    assert_eq!(o.base(), "http://192.168.0.10:32400");
    assert_eq!((o.host(), o.port()), ("192.168.0.10", 32400));
    assert!(!o.is_tls(), "nothing in that file ever meant TLS");

    // every roster entry too, including the share on its non-default port
    assert!(
        s.sources.iter().all(|x| x.origin().is_some() && !x.token.is_empty()),
        "{:#?}",
        s.sources.len()
    );
    assert_eq!(
        s.sources.iter().find(|x| x.owned).unwrap().origin().unwrap().base(),
        "http://192.168.0.10:32400"
    );
    assert_eq!(
        s.sources.iter().find(|x| x.machine_id == "bbbb2222").unwrap().origin().unwrap().base(),
        "http://203.0.113.9:31234"
    );
}







/// Tier persistence is additive: old files have no field, and a value written by a future
/// build must not make the PRIMARY fail to parse (which would route a signed-in TV to QR).
#[test]
fn a_stored_tier_round_trips_and_unknown_tiers_degrade_to_unknown() {
    let legacy: Session =
        serde_json::from_str(two_server_json()).expect("the legacy shape parses");
    assert_eq!(legacy.server.tier, None);
    assert!(legacy.sources.iter().all(|s| s.tier.is_none()));

    let json = r#"{"client_id":"c","server":{"address":"192.0.2.10","port":32400,
                  "token":"t","tier":"future-tier"},
                "sources":[{"machine_id":"m","address":"192.0.2.10","port":32400,
                  "token":"t","tier":"relay"}]}"#;
    let s: Session =
        serde_json::from_str(json).expect("an unknown primary tier is soft metadata");
    assert!(
        s.can_go_local(),
        "unknown tier metadata cannot silently sign the device out"
    );
    assert_eq!(s.server.tier, None);
    assert_eq!(
        s.sources[0].tier,
        Some(super::super::probe::Location::Relay)
    );

    let encoded = serde_json::to_value(ServerRef {
        tier: Some(super::super::probe::Location::Remote),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(
        encoded["tier"], "remote",
        "the file stays human-readable and stable"
    );
}

/// A missing quality field is an OLD install, not an invitation to adopt a new default. The
/// literal is deliberately pre-feature JSON; serialising today's `Session` would always write
/// whatever today's struct thinks and could not grade the migration boundary.
#[test]
fn a_legacy_session_with_no_quality_stays_original() {
    let s: Session = serde_json::from_str(two_server_json()).expect("the legacy file parses");
    assert_eq!(
        s.playback_quality, None,
        "absence remains distinguishable on disk"
    );
    assert_eq!(
        s.playback_quality(),
        PlaybackQuality::Original,
        "legacy playback does not become Auto"
    );
}

/// Quality is a preference beside credentials, never a reason to discard them. This is the
/// scalar counterpart of the roster/tier soft parsers: unknown future names, null and the
/// wrong JSON shape all keep the session and conservatively mean Original.
#[test]
fn invalid_or_future_quality_is_soft_and_conservative() {
    for value in [r#""future_auto_v2""#, "null", r#"{"mode":"auto"}"#, "42"] {
        let json = format!(
            r#"{{"client_id":"c","account_token":"acct",
                 "server":{{"address":"192.168.0.10","port":32400,"token":"t"}},
                 "playback_quality":{value}}}"#
        );
        let s: Session = serde_json::from_str(&json)
            .expect("bad preference metadata cannot fail credentials");
        assert_eq!(s.account_token, "acct");
        assert!(s.can_go_local());
        assert_eq!(s.playback_quality(), PlaybackQuality::Original, "{value}");
    }
}

#[test]
fn every_explicit_quality_mode_round_trips_by_stable_name() {
    let cases = [
        (PlaybackQuality::Auto, "auto"),
        (PlaybackQuality::Original, "original"),
        (PlaybackQuality::P1080High, "1080p_20_mbps"),
        (PlaybackQuality::P1080, "1080p_8_mbps"),
        (PlaybackQuality::P720, "720p_4_mbps"),
        (PlaybackQuality::P720Low, "720p_2_mbps"),
        (PlaybackQuality::P480, "480p_720_kbps"),
    ];
    for (quality, wire) in cases {
        let s = Session {
            playback_quality: Some(quality),
            ..Session::default()
        };
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["playback_quality"], wire);
        let again: Session = serde_json::from_value(json).unwrap();
        assert_eq!(again.playback_quality(), quality);
    }
}

#[test]
fn an_absent_trailer_autoplay_field_stays_on() {
    let parsed: Session = serde_json::from_str(r#"{"client_id":"c"}"#).unwrap();
    assert!(parsed.trailer_autoplay());
    let off: Session = serde_json::from_str(r#"{"client_id":"c","trailer_autoplay":false}"#).unwrap();
    assert!(!off.trailer_autoplay());
}

const MINIMAL_PROTECTED_AUTH: &str = r#"{"format":"butaca-session-auth","version":1,"account_token":"tok","server":{},"user":{},"home_users":[],"sources":[],"extensions":{}}"#;

/// #92's contract is "absence is on". `join_canonical` reconstructs a `Session` from a
/// canonical `PublicPayload` + a decrypted protected auth string — a null/absent
/// `preferences` blob must not silently turn the hero trailer off.
#[test]
fn join_canonical_with_null_preferences_keeps_trailer_autoplay_on() {
    let public = crate::storage::state::PublicPayload::default();
    assert_eq!(public.preferences, Value::Null);
    let session = join_canonical(&public, MINIMAL_PROTECTED_AUTH).unwrap();
    assert!(session.trailer_autoplay());
}

#[test]
fn join_canonical_with_explicit_false_keeps_trailer_autoplay_off() {
    let mut public = crate::storage::state::PublicPayload::default();
    public.preferences = serde_json::json!({"trailer_autoplay": false});
    let session = join_canonical(&public, MINIMAL_PROTECTED_AUTH).unwrap();
    assert!(!session.trailer_autoplay());
}

/// `public_session` is the Locked/protected-bundle snapshot constructor — it must surface the
/// same public preference even though it never sees the decrypted credentials.
#[test]
fn public_session_with_null_preferences_keeps_trailer_autoplay_on() {
    let public = crate::storage::state::PublicPayload::default();
    assert_eq!(public.preferences, Value::Null);
    let session = public_session(&public);
    assert!(session.trailer_autoplay());
}

#[test]
fn public_session_with_explicit_false_keeps_trailer_autoplay_off() {
    let mut public = crate::storage::state::PublicPayload::default();
    public.preferences = serde_json::json!({"trailer_autoplay": false});
    let session = public_session(&public);
    assert!(!session.trailer_autoplay());
}

#[test]
fn a_fresh_install_defaults_to_auto_only_after_readiness() {
    assert_eq!(
        PlaybackQuality::fresh_default(false),
        PlaybackQuality::Original
    );
    assert_eq!(PlaybackQuality::fresh_default(true), PlaybackQuality::Auto);

    let mut absent = Session::default();
    seed_fresh_quality(&mut absent, false, true);
    assert_eq!(
        absent.playback_quality,
        Some(PlaybackQuality::Auto),
        "only the no-file path may adopt a newly ready Auto default"
    );

    // Literal legacy JSON with neither field. Its empty client id will be repaired by `load`,
    // but that is not evidence of a fresh install and must not seed Auto even after readiness.
    let mut legacy: Session =
        serde_json::from_str(r#"{"account_token":"still-a-real-file"}"#).unwrap();
    seed_fresh_quality(&mut legacy, true, true);
    assert!(legacy.client_id.is_empty());
    assert_eq!(legacy.playback_quality, None);
    assert_eq!(legacy.playback_quality(), PlaybackQuality::Original);
}

/// A missing Automatically Sign In field is today's picker, not an invitation to skip it.
#[test]
fn a_legacy_session_with_no_auto_sign_in_stays_off() {
    let s: Session = serde_json::from_str(two_server_json()).expect("the legacy file parses");
    assert!(
        !s.auto_sign_in(),
        "absence is off, which is the picker every existing television already knows"
    );
}

/// Garbage on a preference switch must not sign the device out.
#[test]
fn invalid_auto_sign_in_is_soft_and_off() {
    for value in [r#""yes""#, "null", "1", r#"{"on":true}"#] {
        let json = format!(
            r#"{{"client_id":"c","account_token":"acct",
                 "server":{{"address":"192.168.0.10","port":32400,"token":"t"}},
                 "auto_sign_in":{value}}}"#
        );
        let s: Session = serde_json::from_str(&json)
            .expect("bad preference metadata cannot fail credentials");
        assert_eq!(s.account_token, "acct");
        assert!(s.can_go_local());
        assert!(!s.auto_sign_in(), "{value}");
    }
}

/// The subtitle tone's file contract, in both directions: absence is WHITE (every file written
/// before the field existed must keep drawing what it drew), a spelling this build does not know
/// is white rather than a parse failure that would cost the credentials, and every rung survives
/// the wire under its own explicit name.
#[test]
fn the_subtitle_tone_is_white_when_absent_or_unknown_and_round_trips_every_rung() {
    let parsed: Session = serde_json::from_str(r#"{"client_id":"c"}"#).unwrap();
    assert_eq!(parsed.subtitle_tone(), SubtitleTone::White);
    for damaged in [r#""mauve""#, "7", "null", r#"{"a":1}"#] {
        let text = format!(r#"{{"client_id":"c","subtitle_tone":{damaged}}}"#);
        let parsed: Session = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed.client_id, "c", "a bad tone must not cost the session: {damaged}");
        assert_eq!(parsed.subtitle_tone(), SubtitleTone::White, "{damaged}");
    }
    for (tone, wire) in [
        (SubtitleTone::White, "white"),
        (SubtitleTone::Silver, "grey_85"),
        (SubtitleTone::LightGrey, "grey_70"),
        (SubtitleTone::Grey, "grey_55"),
        (SubtitleTone::DarkGrey, "grey_40"),
        (SubtitleTone::Charcoal, "grey_28"),
    ] {
        let json = serde_json::to_value(Session::default().with_subtitle_tone(tone)).unwrap();
        assert_eq!(json["subtitle_tone"], wire);
        let again: Session = serde_json::from_value(json).unwrap();
        assert_eq!(again.subtitle_tone(), tone);
    }
    // the ladder is every rung once, lightest first, and the index is its own inverse
    assert_eq!(SubtitleTone::LADDER[0], SubtitleTone::White);
    for (i, tone) in SubtitleTone::LADDER.iter().enumerate() {
        assert_eq!(tone.index() as usize, i);
        assert_eq!(SubtitleTone::from_index(i as u8), *tone);
    }
    assert_eq!(SubtitleTone::from_index(200), SubtitleTone::White, "out of range is white");
}

/// The tone lives in the PUBLIC preferences half of the canonical split, so it must survive
/// `split_public` → `join_canonical` and the locked-bundle `public_session` snapshot alike.
#[test]
fn the_subtitle_tone_survives_the_canonical_split() {
    let session = Session::default().with_subtitle_tone(SubtitleTone::DarkGrey);
    let public = split_public(&session).unwrap();
    assert_eq!(public.preferences["subtitle_tone"], "grey_40");
    let joined = join_canonical(&public, MINIMAL_PROTECTED_AUTH).unwrap();
    assert_eq!(joined.subtitle_tone(), SubtitleTone::DarkGrey);
    assert_eq!(public_session(&public).subtitle_tone(), SubtitleTone::DarkGrey);
    // …and a null preferences blob is white, not a failure
    let empty = crate::storage::state::PublicPayload::default();
    assert_eq!(public_session(&empty).subtitle_tone(), SubtitleTone::White);
}

/// Remembered library sorts (#278) live in the PUBLIC preferences half too, so the DB8 path —
/// not only the plaintext file the host suite writes — must carry them through `split_public` →
/// `join_canonical` and the locked-bundle snapshot; and a session that never re-sorted anything
/// must not grow the key at all.
#[test]
fn remembered_library_sorts_survive_the_canonical_split() {
    let mut session = Session::default();
    assert!(split_public(&session).unwrap().preferences.get("library_sorts").is_none());
    session.set_sort_for("u-sorter", "machine", 3, Some(("viewCount", true)));
    let public = split_public(&session).unwrap();
    let joined = join_canonical(&public, MINIMAL_PROTECTED_AUTH).unwrap();
    for restored in [&joined, &public_session(&public)] {
        assert_eq!(restored.sorts_for("u-sorter").and_then(|sorts| sorts.get("machine", 3)),
            Some(("viewCount", true)));
        assert!(restored.sorts_for("").is_none(), "another profile's record is its own");
    }
    // a malformed entry costs itself, never the preferences beside it
    let mut public = public;
    public.preferences["library_sorts"][0]["libs"].as_array_mut().unwrap()
        .push(serde_json::json!({"machine_id": 7}));
    public.preferences["library_sorts"].as_array_mut().unwrap().push(serde_json::json!("bad"));
    let joined = join_canonical(&public, MINIMAL_PROTECTED_AUTH).unwrap();
    assert_eq!(joined.library_sorts.len(), 1);
    assert_eq!(joined.sorts_for("u-sorter").map(|sorts| sorts.libs.len()), Some(1));
}

/// Remembered library view modes (#504) ride the PUBLIC preferences beside [`library_sorts`], so
/// they must survive `split_public` → `join_canonical` and the locked-bundle snapshot, and a
/// session that never changed one must not grow the key.
#[test]
fn remembered_library_view_modes_survive_the_canonical_split() {
    let mut session = Session::default();
    assert!(split_public(&session).unwrap().preferences.get("library_view_modes").is_none());
    session.set_view_mode_for("u-viewer", 3, Some(2)); // Thumbnail
    let public = split_public(&session).unwrap();
    let joined = join_canonical(&public, MINIMAL_PROTECTED_AUTH).unwrap();
    for restored in [&joined, &public_session(&public)] {
        assert_eq!(restored.library_view_modes.iter().find(|m| m.user == "u-viewer")
            .and_then(|m| m.get(3)), Some(2));
        assert!(restored.library_view_modes.iter().all(|m| m.user != ""),
            "another profile's record is its own");
    }
    // a malformed entry costs itself, never the preferences beside it
    let mut public = public;
    public.preferences["library_view_modes"][0]["libs"].as_array_mut().unwrap()
        .push(serde_json::json!({"key": "bad"}));
    public.preferences["library_view_modes"].as_array_mut().unwrap()
        .push(serde_json::json!("bad"));
    let joined = join_canonical(&public, MINIMAL_PROTECTED_AUTH).unwrap();
    assert_eq!(joined.library_view_modes.len(), 1);
    assert_eq!(joined.library_view_modes[0].libs.len(), 1);
}

/// **The subtitle timing offset is not in the session file.** A timing error belongs to one
/// subtitle track against one media file, so the offset lives and dies with the playback
/// (`player::set_subtitle_offset`) and a stored one would put the last film's correction on the
/// next film. Neither the flat session nor the DB8 public preferences carry the key.
#[test]
fn the_session_file_carries_no_subtitle_offset() {
    let json = serde_json::to_value(Session::default()).unwrap();
    assert!(json.get("subtitle_offset_ms").is_none(), "the session file names no offset: {json}");
    let public = split_public(&Session::default()).unwrap();
    assert!(
        public.preferences.get("subtitle_offset_ms").is_none(),
        "the public preferences name no offset: {}",
        public.preferences
    );
}

/// **The 0.7.x account token: the field was called `plex_tv_token` then.**
///
/// Renamed when the account service behind it was retired (#223). The alias on
/// [`UserRef::account_token`] is the only thing that keeps an upgraded television's credential
/// alive across that rename: without it the field is absent, `de_soft_nonempty_string` leaves it
/// `None`, and every account-service read that needs it is skipped until the user switches
/// profile online again. Nothing else in the tree mentions the old name, so this fixture is the
/// whole guard.
///
/// Written as literal 0.7.x-shaped JSON, not by serialising today's struct: the thing under test
/// is that today's struct is not what wrote those bytes.
#[test]
fn a_session_file_written_before_the_account_token_was_renamed_still_carries_it() {
    let v070 = r#"{"client_id":"cid-1",
        "server":{"name":"Mac mini","machine_id":"aaaa1111","address":"192.168.0.10",
                  "port":32400,"token":"tok-own"},
        "user":{"id":7,"uuid":"u-7","title":"Ana","thumb":"","token":"tok-user",
                "plex_tv_token":"acct-legacy"},
        "sources":[]}"#;
    let s: Session = serde_json::from_str(v070).expect("a 0.7.x session file still parses");

    assert_eq!(
        s.user.account_token.as_deref(),
        Some("acct-legacy"),
        "the old field name must land in the new one"
    );
    // …and the rename costs nothing else: the file still reaches Home.
    assert!(s.can_go_local(), "a 0.7.x session must still boot to Home");

    // The new spelling is what a current build writes, and it reads back as itself.
    let current = serde_json::to_string(&s).expect("serialize");
    assert!(current.contains("\"account_token\""));
    assert!(!current.contains("plex_tv_token"), "the old name is never written");
}
