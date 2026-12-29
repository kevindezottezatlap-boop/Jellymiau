//! Resolve/seek/route state-machine tests: worker fencing, teardown, encoder cleanup,
//! source probe/preflight and remux-preview detection.

use super::test_support::apply_plan;
#[allow(unused_imports)]
use super::test_support::*;
use super::*;
#[test]
fn progressive_hold_eligibility_reads_the_live_route() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    assert!(progressive_original_hold_eligible(&ps));

    restore_quality(Quality::Auto);
    ps.cur_auto_original_watched = true;
    assert!(!progressive_original_hold_eligible(&ps));

    restore_quality(Quality::Original);
    ps.cur_auto_original_watched = false;
    ps.tsession = "encode".into();
    assert!(!progressive_original_hold_eligible(&ps));

    ps.tsession.clear();
    ps.preview = true;
    assert!(!progressive_original_hold_eligible(&ps));
}

#[allow(unused_imports)]
#[test]
#[cfg(feature = "devtriggers")]
fn a_user_contract_requested_during_resolve_survives_the_landing() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    begin_playback_request();
    request_user_route_intent(&ps, UserRouteIntent::Retranscode);

    assert!(
        claim_route_action().is_none(),
        "pre-roll cannot consume a route rebuild"
    );
    let start = prepare_playback_landing(&ps, true);
    settle_plan_start_in_unit_test(&mut ps, start);

    let action = claim_route_action().expect("the landed Engine inherits the explicit request");
    assert_eq!(
        action.intent,
        RouteIntent::User(UserRouteIntent::Retranscode)
    );
    finish_route_action(&mut ps, &action, RouteApplyResult::Prepared);
}

#[test]
fn a_cancelled_resolve_has_an_explicit_terminal_phase() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    begin_playback_request();
    cancel_playback_request(&mut ps, false);
    assert!(
        claim_route_action().is_none(),
        "an empty cancelled resolve lands Idle"
    );

    reset_player_control_for_test(&ps);
    begin_playback_request();
    request_user_route_intent(&ps, UserRouteIntent::AdaptiveReload);
    cancel_playback_request(&mut ps, true);
    let action = claim_route_action().expect("the retained route lands Stable");
    assert_eq!(
        action.intent,
        RouteIntent::User(UserRouteIntent::AdaptiveReload)
    );
    finish_route_action(&mut ps, &action, RouteApplyResult::Prepared);
}

#[test]
#[cfg(feature = "devtriggers")]
fn cancelling_resolve_restores_failed_even_when_its_projection_has_a_url() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    reset_session(&mut ps);
    {
        let s = &mut ps;
        {
            s.url = "https://example.invalid/failed-candidate.mkv".into();
            s.cur_audio = Some(CarriedAudio::named(17, -1));
        }
    };
    let failed_projection = route_projection(&ps);
    {
        let mut control = PLAYER_CONTROL.lock().unwrap_or_else(|e| e.into_inner());
        control.applied_projection = Some(failed_projection);
        control.phase = ControlPhase::Failed(73);
    }

    begin_playback_request();
    {
        let s = &mut ps;
        {
            s.url = "https://example.invalid/incoming.mkv".into();
            s.cur_audio = None;
        }
    };
    cancel_playback_request(&mut ps, true);

    let control = PLAYER_CONTROL.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(control.phase, ControlPhase::Failed(73));
    assert_eq!(url(&ps), "https://example.invalid/failed-candidate.mkv");
    assert_eq!(cur_audio_sid(&ps), 17);
    drop(control);
    reset_session(&mut ps);
    reset_player_control_for_test(&ps);
}

#[test]
fn a_new_load_attempt_supersedes_the_old_observer_and_rejects_its_late_results() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    reset_player_control_for_test(&ps);
    let transaction = begin_route_start().expect("route start transaction");
    assert!(prepare_route_start(transaction));
    let first = claim_route_start_attempt(transaction).expect("first Load attempt");
    assert_eq!(
        classify_live_engine_start(first),
        LiveEngineStartRelation::CurrentAttempt,
        "rediscovering the Engine for the same Load is idempotent",
    );

    begin_engine_teardown(true);
    let second = claim_route_start_attempt(transaction).expect("replacement Load attempt");
    assert_ne!(first.attempt, second.attempt);
    assert_eq!(
        classify_live_engine_start(first),
        LiveEngineStartRelation::Conflict(transaction),
    );
    assert_eq!(
        classify_live_engine_start(second),
        LiveEngineStartRelation::CurrentAttempt,
    );
    assert_eq!(
        route_start_status(first),
        RouteStartStatus::Superseded(second),
    );
    assert_eq!(route_start_status(second), RouteStartStatus::Pending);

    assert!(!settle_route_start(
        &mut ps,
        first,
        RouteStartResult::Started
    ));
    assert!(!settle_route_start(
        &mut ps,
        first,
        RouteStartResult::StartFailed
    ));
    assert_eq!(route_start_status(second), RouteStartStatus::Pending);
    assert!(settle_route_start(
        &mut ps,
        second,
        RouteStartResult::Started
    ));
    assert_eq!(route_start_status(second), RouteStartStatus::Started);
    assert_eq!(
        PLAYER_CONTROL
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .phase,
        ControlPhase::Stable,
    );
    reset_player_control_for_test(&ps);
}

#[test]
#[cfg(feature = "devtriggers")]
fn backgrounding_an_unproven_original_rearms_frame_proof_on_a_new_load() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    reset_session(&mut ps);
    {
        let s = &mut ps;
        {
            s.url = "http://fixture.invalid/hls/master.m3u8".into();
            s.tsession = "foreground-held-hls".into();
            s.cur_contract.delivery = crate::playback::TranscodeDelivery::FixedHls {
                seconds_per_segment: 2,
            };
            s.cur_contract.ceiling = Some(crate::abr::Rung::P480.ceiling());
        }
    };
    install_active_hls(
        "foreground-held-hls",
        "http://fixture.invalid/hls/master.m3u8",
        crate::abr::Rung::P480,
    );
    reset_player_control_for_test(&ps);
    let pending = snapshot_route(&ps, "foreground-held-hls".into(), 44);
    {
        let s = &mut ps;
        {
            s.url = "https://example.invalid/source.mkv".into();
            s.tsession.clear();
            s.cur_contract.delivery = crate::playback::TranscodeDelivery::ProgressiveMkv;
            s.cur_contract.ceiling = None;
        }
    };
    set_pending_original(&ps, pending, true);

    let first = settle_pending_native_start(&mut ps, RouteStartResult::Started);
    assert!(matches!(
        PLAYER_CONTROL
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .phase,
        ControlPhase::OriginalTrial(OriginalTrialPhase::AwaitingFrame(_)),
    ));
    begin_engine_teardown(true);
    let transaction = pending_route_start().expect("Original transaction re-prepared");
    let second = claim_route_start_attempt(transaction).expect("replacement Original Load");
    assert_ne!(first, second);
    assert_eq!(
        route_start_status(first),
        RouteStartStatus::Superseded(second),
    );
    assert!(!settle_route_start(
        &mut ps,
        first,
        RouteStartResult::Started
    ));
    assert!(settle_route_start(
        &mut ps,
        second,
        RouteStartResult::Started
    ));
    assert!(matches!(
        PLAYER_CONTROL
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .phase,
        ControlPhase::OriginalTrial(OriginalTrialPhase::AwaitingFrame(_)),
    ));

    assert_eq!(rollback_seconds(&mut ps), Some(44));
    settle_pending_native_start(&mut ps, RouteStartResult::Started);
    reset_session(&mut ps);
    install_active_encoder("");
    reset_player_control_for_test(&ps);
}

#[test]
#[cfg(feature = "devtriggers")]
fn resolve_cannot_hide_a_live_start_transaction() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    reset_player_control_for_test(&ps);
    let transaction = begin_route_start().expect("route start transaction");
    assert!(prepare_route_start(transaction));
    let attempt = claim_route_start_attempt(transaction).expect("physical Load attempt");
    let before_revision = desired_contract_revision();

    assert!(!begin_playback_request());
    assert_eq!(desired_contract_revision(), before_revision);
    assert_eq!(route_start_status(attempt), RouteStartStatus::Pending);
    assert!(settle_route_start(
        &mut ps,
        attempt,
        RouteStartResult::Started
    ));
    assert_eq!(route_start_status(attempt), RouteStartStatus::Started);

    reset_player_control_for_test(&ps);
}

#[test]
#[cfg(feature = "devtriggers")]
fn accepted_original_load_stays_in_trial_until_a_frame_or_rollback() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    reset_session(&mut ps);
    {
        let s = &mut ps;
        {
            s.url = "http://fixture.invalid/hls/master.m3u8".into();
            s.tsession = "held-hls".into();
            s.cur_contract.delivery = crate::playback::TranscodeDelivery::FixedHls {
                seconds_per_segment: 2,
            };
            s.cur_contract.ceiling = Some(crate::abr::Rung::P480.ceiling());
        }
    };
    install_active_hls(
        "held-hls",
        "http://fixture.invalid/hls/master.m3u8",
        crate::abr::Rung::P480,
    );
    reset_player_control_for_test(&ps);
    let pending = snapshot_route(&ps, "held-hls".into(), 31);
    {
        let s = &mut ps;
        {
            s.url = "https://example.invalid/source.mkv".into();
            s.tsession.clear();
            s.cur_contract.delivery = crate::playback::TranscodeDelivery::ProgressiveMkv;
            s.cur_contract.ceiling = None;
        }
    };
    set_pending_original(&ps, pending, true);

    let attempt = settle_pending_native_start(&mut ps, RouteStartResult::Started);
    assert_eq!(route_start_status(attempt), RouteStartStatus::Started);
    assert!(matches!(
        PLAYER_CONTROL
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .phase,
        ControlPhase::OriginalTrial(OriginalTrialPhase::AwaitingFrame(_)),
    ));
    assert!(
        claim_route_action().is_none(),
        "Load acceptance is not frame proof"
    );

    assert_eq!(rollback_seconds(&mut ps), Some(31));
    settle_pending_native_start(&mut ps, RouteStartResult::Started);
    reset_session(&mut ps);
    install_active_encoder("");
    reset_player_control_for_test(&ps);
}

#[test]
#[cfg(feature = "devtriggers")]
fn automatic_publication_is_busy_for_the_whole_staged_user_edit() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    reset_player_control_for_test(&ps);
    install_active_encoder("staging-owner");
    let ticket = worker_ticket();
    let edit = begin_user_quality_boundary(Quality::P720);

    let intent = || AutomaticRouteIntent::HlsToOriginal {
        ticket: ticket.clone(),
        evidence_kbps: 40_000,
        position_ns: 12_000_000_000,
    };
    assert_eq!(
        publish_automatic_route_intent(intent()),
        AutomaticIntentResult::Busy,
    );
    drop(edit);
    assert_eq!(
        publish_automatic_route_intent(intent()),
        AutomaticIntentResult::Accepted,
    );
    reset_player_control_for_test(&ps);
}

#[test]
fn a_failed_resolve_spawn_preserves_the_old_playable_route() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    {
        let s = &mut ps;
        s.url = "https://example.invalid/still-playing.mkv".into()
    };
    begin_playback_request();
    request_user_route_intent(&ps, UserRouteIntent::AdaptiveReload);

    settle_failed_resolve_spawn(&mut ps);

    let action = claim_route_action().expect("the retained route must return to Stable");
    assert_eq!(
        action.intent,
        RouteIntent::User(UserRouteIntent::AdaptiveReload),
    );
    finish_route_action(&mut ps, &action, RouteApplyResult::Prepared);
    reset_session(&mut ps);
    reset_player_control_for_test(&ps);
}

#[test]
fn a_failed_resolve_spawn_without_an_old_url_lands_idle() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    PLAYER_CONTROL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .phase = ControlPhase::Idle;
    begin_playback_request();

    settle_failed_resolve_spawn(&mut ps);

    assert!(claim_route_action().is_none());
    assert_eq!(
        PLAYER_CONTROL
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .phase,
        ControlPhase::Idle,
    );
    reset_player_control_for_test(&ps);
}

#[test]
#[cfg(feature = "devtriggers")]
fn quality_changed_during_resolve_cannot_land_the_old_contract() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    reset_session(&mut ps);
    reset_player_control_for_test(&ps);
    begin_playback_request();
    let old_contract = desired_contract_revision();
    let gen = 41;
    PLAY_GEN.store(gen, Ordering::SeqCst);
    PLAY_BUSY.store(true, Ordering::SeqCst);
    *PLAY_SLOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(PlayLanding {
        gen,
        contract_revision: old_contract,
        plan: Plan {
            url: "https://example.invalid/old-contract.mkv".into(),
            contract: crate::playback::EncodeContract {
                delivery: crate::playback::TranscodeDelivery::FixedHls {
                    seconds_per_segment: 2,
                },
                ceiling: Some(crate::abr::Rung::P480.ceiling()),
                ..Default::default()
            },
            ..Default::default()
        },
        rk: "rk-old-contract".into(),
    });

    // This is the reducer half of a quality edit after ResolveEnv was snapshotted.
    begin_user_contract_boundary();
    assert_eq!(
        pump_play(
            &mut ps,
            &mut crate::stores::metadata::MetadataStore::default()
        ),
        None
    );
    assert!(
        url(&ps).is_empty(),
        "the stale plan must never become the applied URL"
    );
    assert_ne!(cur_ceiling(&ps), Some(crate::abr::Rung::P480.ceiling()));

    PLAY_BUSY.store(false, Ordering::SeqCst);
    reset_player_control_for_test(&ps);
    reset_session(&mut ps);
}

#[test]
#[cfg(feature = "devtriggers")]
fn a_seek_revokes_automatic_evidence_without_erasing_the_user_contract() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    install_active_hls(
        "seek-owner",
        "http://fixture.invalid/live.m3u8",
        crate::abr::Rung::P480,
    );
    let before_seek = worker_ticket();
    request_user_route_intent(&ps, UserRouteIntent::AdaptiveReload);
    note_user_seek_intent(90_000_000_000);

    assert!(pending_user_route_intent(UserRouteIntent::AdaptiveReload));
    assert_eq!(
        publish_automatic_route_intent(AutomaticRouteIntent::HlsToOriginal {
            ticket: before_seek.clone(),
            evidence_kbps: 50_000,
            position_ns: 90_000_000_000,
        }),
        AutomaticIntentResult::Busy,
    );
    let action = claim_route_action().expect("seek and quality coalesce into the user action");
    assert_eq!(
        action.intent,
        RouteIntent::User(UserRouteIntent::AdaptiveReload)
    );
    finish_route_action(&mut ps, &action, RouteApplyResult::Prepared);
    assert!(commit_user_seek());
    assert_ne!(worker_ticket(), before_seek);
}

#[test]
#[cfg(feature = "devtriggers")]
fn a_seek_retargets_an_accepted_handoff_instead_of_erasing_its_only_producer() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    install_active_encoder("direct-owner");
    let worker = worker_ticket();
    assert_eq!(
        publish_automatic_route_intent(AutomaticRouteIntent::OriginalToHls {
            ticket: worker,
            conservative_kbps: 4_000,
            position_ns: 12_000_000_000,
        }),
        AutomaticIntentResult::Accepted,
    );

    note_user_seek_intent(90_000_000_000);
    let action = claim_route_action().expect("the accepted handoff still owns the stopped worker");
    assert_eq!(action.ticket, worker_ticket());
    assert!(matches!(
        action.intent,
        RouteIntent::Automatic(AutomaticRouteIntent::OriginalToHls {
            position_ns: 90_000_000_000,
            ..
        })
    ));
    finish_route_action(&mut ps, &action, RouteApplyResult::Prepared);
    assert!(commit_user_seek());
}

#[test]
#[cfg(feature = "devtriggers")]
fn rejected_transcode_seek_preserves_hls_worker_authority() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    install_active_hls(
        "seek-refusal-owner",
        "http://fixture.invalid/live.m3u8",
        crate::abr::Rung::P480,
    );
    let worker = worker_ticket();
    note_user_seek_intent(90_000_000_000);
    assert_eq!(
        publish_automatic_route_intent(AutomaticRouteIntent::HlsToOriginal {
            ticket: worker.clone(),
            evidence_kbps: 50_000,
            position_ns: 12_000_000_000,
        }),
        AutomaticIntentResult::Busy,
    );

    reject_user_seek();
    assert_eq!(worker_ticket(), worker);
    assert_eq!(
        publish_automatic_route_intent(AutomaticRouteIntent::HlsToOriginal {
            ticket: worker,
            evidence_kbps: 50_000,
            position_ns: 12_000_000_000,
        }),
        AutomaticIntentResult::Accepted,
    );
    reset_player_control_for_test(&ps);
}

#[test]
fn a_rejected_user_action_leaves_the_accepted_handoff_owned_for_the_next_tick() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    install_active_encoder("direct-owner");
    assert_eq!(
        publish_automatic_route_intent(AutomaticRouteIntent::OriginalToHls {
            ticket: worker_ticket(),
            conservative_kbps: 4_000,
            position_ns: 12_000_000_000,
        }),
        AutomaticIntentResult::Accepted,
    );
    request_user_route_intent(&ps, UserRouteIntent::Retranscode);

    let user = claim_route_action().expect("user action has priority");
    assert_eq!(user.intent, RouteIntent::User(UserRouteIntent::Retranscode));
    finish_route_action(&mut ps, &user, RouteApplyResult::Rejected);

    let automatic = claim_route_action().expect("the stopped producer's handoff was not lost");
    assert!(matches!(automatic.intent, RouteIntent::Automatic(_)));
    finish_route_action(&mut ps, &automatic, RouteApplyResult::Prepared);
}

#[test]
#[cfg(feature = "devtriggers")]
fn rejected_user_action_preserves_old_applied_auto_handoff_without_rebinding_it_to_desired() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    restore_quality(Quality::Auto);
    reset_player_control_for_test(&ps);
    install_active_encoder("direct-auto-owner");
    let applied = worker_ticket();
    assert_eq!(applied_quality(), Quality::Auto);
    assert_eq!(
        publish_automatic_route_intent(AutomaticRouteIntent::OriginalToHls {
            ticket: applied.clone(),
            conservative_kbps: 4_000,
            position_ns: 12_000_000_000,
        }),
        AutomaticIntentResult::Accepted,
    );

    begin_user_quality_boundary(Quality::P720);
    request_user_route_intent(&ps, UserRouteIntent::Retranscode);
    let user = claim_route_action().expect("the newer explicit contract has priority");
    assert_eq!(user.intent, RouteIntent::User(UserRouteIntent::Retranscode));
    finish_route_action(&mut ps, &user, RouteApplyResult::Rejected);

    assert_eq!(
        applied_quality(),
        Quality::Auto,
        "the server refusal changed the policy which owns the unchanged physical stream",
    );
    let automatic = claim_route_action().expect("the stopped Auto producer retained its handoff");
    assert_eq!(
        automatic.ticket, applied,
        "old Auto evidence was rebound to a desired contract it never observed",
    );
    assert!(matches!(
        automatic.intent,
        RouteIntent::Automatic(AutomaticRouteIntent::OriginalToHls { .. })
    ));
    finish_route_action(&mut ps, &automatic, RouteApplyResult::Prepared);
    assert_eq!(
        applied_quality(),
        Quality::Auto,
        "an automatic route transition must not commit the rejected Fixed preference",
    );
    assert_eq!(
        worker_ticket(),
        applied,
        "automatic completion rebound its worker to the rejected desired revision",
    );

    restore_quality(Quality::Original);
    reset_player_control_for_test(&ps);
}

#[test]
#[cfg(feature = "devtriggers")]
fn rejected_route_effect_restores_the_whole_applied_projection() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    let previous = route_projection(&ps);
    {
        let s = &mut ps;
        {
            s.url = "http://fixture.invalid/applied-480.m3u8".into();
            s.tsession = "applied-480".into();
            s.cur_contract.remux = false;
            s.cur_contract.delivery = crate::playback::TranscodeDelivery::FixedHls {
                seconds_per_segment: 2,
            };
            s.cur_contract.no_video_copy = true;
            s.cur_contract.ceiling = Some(crate::abr::Rung::P480.ceiling());
            s.cur_auto_original_watched = false;
            s.cur_audio = Some(CarriedAudio::named(17, -1));
            s.cur_sub_sid = 23;
            s.stream_vcodec = "h264".into();
            s.stream_acodec = "aac".into();
            s.stream_fps = 0.0;
            s.stream_dovi = crate::metadata::Dovi::NONE;
            s.stream_immersive = false;
        }
    };
    restore_quality(Quality::Auto);
    reset_player_control_for_test(&ps);

    begin_user_quality_boundary(Quality::P1080High);
    {
        let s = &mut ps;
        {
            s.url = "http://fixture.invalid/not-yet-applied-4k.m3u8".into();
            s.tsession = "not-yet-applied-4k".into();
            s.cur_contract.delivery = crate::playback::TranscodeDelivery::ProgressiveMkv;
            s.cur_contract.no_video_copy = false;
            s.cur_contract.ceiling = Some(crate::abr::Rung::Uhd.ceiling());
            s.cur_auto_original_watched = true;
            s.cur_audio = Some(CarriedAudio::named(99, -1));
            s.cur_sub_sid = 101;
            s.stream_vcodec = "hevc".into();
            s.stream_acodec = "eac3".into();
            s.stream_fps = 23.976;
            s.stream_immersive = true;
        }
    };
    request_user_route_intent(&ps, UserRouteIntent::Retranscode);
    let action = claim_route_action().expect("staged user route");
    finish_route_action(&mut ps, &action, RouteApplyResult::Rejected);

    let restored = route_projection(&ps);
    assert_eq!(restored.url, "http://fixture.invalid/applied-480.m3u8");
    assert_eq!(restored.tsession, "applied-480");
    assert_eq!(
        restored.contract.delivery,
        crate::playback::TranscodeDelivery::FixedHls {
            seconds_per_segment: 2,
        },
    );
    assert_eq!(
        restored.contract.ceiling,
        Some(crate::abr::Rung::P480.ceiling())
    );
    assert_eq!(restored.audio.as_ref().map_or(0, |a| a.sid), 17);
    assert_eq!(restored.subtitle_sid, 23);
    assert_eq!(restored.stream_vcodec, "h264");
    assert_eq!(restored.stream_acodec, "aac");
    assert!(!restored.auto_original_watched);
    assert!(!restored.stream_immersive);

    install_route_projection(&mut ps, &previous);
    install_active_encoder("");
    restore_quality(Quality::Original);
    reset_player_control_for_test(&ps);
}

#[test]
#[cfg(feature = "devtriggers")]
fn hls_commit_during_a_staged_user_contract_merges_only_physical_fields() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    let previous = route_projection(&ps);
    {
        let s = &mut ps;
        {
            s.url = "http://fixture.invalid/old-480.m3u8".into();
            s.tsession = "old-480".into();
            s.cur_contract.delivery = crate::playback::TranscodeDelivery::FixedHls {
                seconds_per_segment: 2,
            };
            s.cur_contract.ceiling = Some(crate::abr::Rung::P480.ceiling());
            s.cur_audio = Some(CarriedAudio::named(17, -1));
            s.cur_sub_sid = 23;
            s.stream_vcodec = "h264".into();
            s.stream_acodec = "aac".into();
        }
    };
    restore_quality(Quality::Auto);
    install_active_hls(
        "old-480",
        "http://fixture.invalid/old-480.m3u8",
        crate::abr::Rung::P480,
    );
    reset_player_control_for_test(&ps);
    let worker = worker_ticket();

    begin_user_contract_boundary();
    {
        let s = &mut ps;
        s.cur_audio = Some(CarriedAudio::named(99, -1))
    };
    request_user_route_intent(&ps, UserRouteIntent::Retranscode);
    assert!(replace_active_hls_for(
        &worker,
        "new-720",
        "http://fixture.invalid/new-720.m3u8",
        crate::abr::Rung::P720,
        None,
    )
    .is_some());
    sync_active_hls_to_session(&mut ps).expect("physical HLS commit");

    let action = claim_route_action().expect("staged audio rebuild");
    finish_route_action(&mut ps, &action, RouteApplyResult::Rejected);
    let restored = route_projection(&ps);
    assert_eq!(restored.url, "http://fixture.invalid/new-720.m3u8");
    assert_eq!(restored.tsession, "new-720");
    assert_eq!(
        restored.contract.ceiling,
        Some(crate::abr::Rung::P720.ceiling())
    );
    assert_eq!(
        restored.audio.as_ref().map_or(0, |a| a.sid),
        17,
        "unaccepted track leaked into applied route"
    );
    assert_eq!(restored.subtitle_sid, 23);

    install_route_projection(&mut ps, &previous);
    restore_quality(Quality::Original);
    reset_player_control_for_test(&ps);
}

#[test]
#[cfg(feature = "devtriggers")]
fn rejected_user_retranscode_keeps_the_physical_worker_authorized() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    install_active_hls(
        "still-serving-hls",
        "http://fixture.invalid/live.m3u8",
        crate::abr::Rung::P480,
    );
    let physical_worker = worker_ticket();

    request_user_route_intent(&ps, UserRouteIntent::Retranscode);
    let action = claim_route_action().expect("user application");
    finish_route_action(&mut ps, &action, RouteApplyResult::Rejected);

    assert_eq!(
        worker_ticket(),
        physical_worker,
        "a refused desired route must not revoke the unchanged applied worker"
    );
    assert_eq!(
        publish_automatic_route_intent(AutomaticRouteIntent::HlsToOriginal {
            ticket: physical_worker,
            evidence_kbps: 50_000,
            position_ns: 12_000_000_000,
        }),
        AutomaticIntentResult::Accepted,
        "the retained HLS worker must resume adaptive publication after refusal"
    );
    reset_player_control_for_test(&ps);
}

#[test]
#[cfg(feature = "devtriggers")]
fn pinning_the_live_auto_hls_rung_fences_its_worker_before_projection_changes() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    restore_quality(Quality::Auto);
    apply_plan(
        &mut ps,
        Plan {
            url: "http://fixture.invalid/4000/master.m3u8".into(),
            sess: "logical-auto".into(),
            tsession: "encoder-auto-720".into(),
            contract: crate::playback::EncodeContract {
                delivery: crate::playback::TranscodeDelivery::FixedHls {
                    seconds_per_segment: 2,
                },
                ceiling: Some(crate::abr::Rung::P720.ceiling()),
                ..Default::default()
            },
            src_measure: (22_000, 3_840, 2_160),
            auto_original: Some(test_original_candidate(None)),
            ..Default::default()
        },
        "rk-auto-720",
    );
    let outgoing = worker_ticket();
    assert_eq!(
        publish_automatic_route_intent(AutomaticRouteIntent::HlsToOriginal {
            ticket: outgoing.clone(),
            evidence_kbps: 50_000,
            position_ns: 90_000_000_000,
        }),
        AutomaticIntentResult::Accepted,
    );

    set_quality(&mut ps, Quality::P720);

    assert_eq!(quality(), Quality::P720);
    assert_eq!(
        cur_delivery(&ps),
        crate::playback::TranscodeDelivery::ProgressiveMkv,
    );
    assert_eq!(
        publish_automatic_route_intent(AutomaticRouteIntent::HlsToOriginal {
            ticket: outgoing,
            evidence_kbps: 60_000,
            position_ns: 91_000_000_000,
        }),
        AutomaticIntentResult::Busy,
        "the old Auto worker is paused while the desired pin is applying, but remains the applied owner until commit",
    );
    let user = claim_route_action().expect("pinning HLS queues a manual transcode");
    assert_eq!(user.intent, RouteIntent::User(UserRouteIntent::Retranscode));
    finish_route_action(&mut ps, &user, RouteApplyResult::Rejected);
    let automatic = claim_route_action()
        .expect("the already accepted handoff remains owned after the user action");
    assert!(matches!(automatic.intent, RouteIntent::Automatic(_)));
    finish_route_action(&mut ps, &automatic, RouteApplyResult::Prepared);

    restore_quality(Quality::Original);
    reset_session(&mut ps);
    reset_player_control_for_test(&ps);
}

#[test]
#[cfg(feature = "devtriggers")]
fn reselecting_the_exact_quality_does_not_fence_the_current_worker() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    restore_quality(Quality::Auto);
    apply_plan(
        &mut ps,
        Plan {
            url: "http://fixture.invalid/4000/master.m3u8".into(),
            tsession: "encoder-auto-720".into(),
            contract: crate::playback::EncodeContract {
                delivery: crate::playback::TranscodeDelivery::FixedHls {
                    seconds_per_segment: 2,
                },
                ceiling: Some(crate::abr::Rung::P720.ceiling()),
                ..Default::default()
            },
            src_measure: (22_000, 3_840, 2_160),
            auto_original: Some(test_original_candidate(None)),
            ..Default::default()
        },
        "rk-auto-720",
    );
    let before = worker_ticket();

    set_quality(&mut ps, Quality::Auto);

    assert_eq!(worker_ticket(), before);
    assert!(
        claim_route_action().is_none(),
        "an identical Auto selection must not restart or re-fence its live HLS worker",
    );

    restore_quality(Quality::Original);
    reset_session(&mut ps);
    reset_player_control_for_test(&ps);
}

#[test]
fn a_pending_retranscode_cannot_be_weakened_into_a_native_reload() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    request_user_route_intent(&ps, UserRouteIntent::Retranscode);
    request_user_route_intent(&ps, UserRouteIntent::NativeAudioReload);

    let action = claim_route_action().expect("merged user obligation");
    assert_eq!(
        action.intent,
        RouteIntent::User(UserRouteIntent::Retranscode)
    );
    finish_route_action(&mut ps, &action, RouteApplyResult::Prepared);
}

#[test]
#[cfg(feature = "devtriggers")]
fn subtitle_off_keeps_a_pending_original_recovery() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    restore_quality(Quality::Original);
    apply_plan(
        &mut ps,
        Plan {
            url: "http://fixture.invalid/4000/master.m3u8".into(),
            tsession: "encoder-subtitle-off".into(),
            contract: crate::playback::EncodeContract {
                delivery: crate::playback::TranscodeDelivery::FixedHls {
                    seconds_per_segment: 2,
                },
                ceiling: Some(crate::abr::Rung::P720.ceiling()),
                ..Default::default()
            },
            sub_sid: 77,
            auto_original: Some(test_original_candidate(Some(3))),
            ..Default::default()
        },
        "rk-subtitle-off",
    );
    request_user_route_intent(
        &ps,
        UserRouteIntent::RecoverOriginal(RecoveryCause::ManualOriginal),
    );

    commit_subtitle_selection(&mut ps, -1, 0, false);

    assert_eq!(cur_sub_sid(&ps), 0);
    assert_eq!(
        ps.auto_original
            .as_ref()
            .and_then(|candidate| candidate.subtitle_ordinal),
        None,
        "the retained source declaration must carry subtitles Off",
    );
    let action = claim_route_action().expect("Original recovery remains the owned action");
    assert_eq!(
        action.intent,
        RouteIntent::User(UserRouteIntent::RecoverOriginal(
            RecoveryCause::ManualOriginal
        )),
    );
    finish_route_action(&mut ps, &action, RouteApplyResult::Prepared);

    reset_session(&mut ps);
    reset_player_control_for_test(&ps);
    crate::player::reset_subtitle();
}

#[test]
fn a_direct_subtitle_change_keeps_the_original_watchdog_ticket_current() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    restore_quality(Quality::Auto);
    apply_plan(
        &mut ps,
        Plan {
            url: "https://example.invalid/source.mkv".into(),
            contract: crate::playback::EncodeContract {
                delivery: crate::playback::TranscodeDelivery::ProgressiveMkv,
                ceiling: None,
                ..Default::default()
            },
            transport_kbps: 22_000,
            auto_original_watched: true,
            auto_original: Some(test_original_candidate(None)),
            ..Default::default()
        },
        "rk-direct-subtitle",
    );
    let watchdog = worker_ticket();

    commit_subtitle_selection(&mut ps, 2, 88, true);

    assert_eq!(worker_ticket(), watchdog);
    assert!(auto_original_watch(&ps).is_some());
    assert!(
        claim_route_action().is_none(),
        "client-rendered subtitles do not replace the direct media route",
    );

    reset_session(&mut ps);
    reset_player_control_for_test(&ps);
    restore_quality(Quality::Original);
    crate::player::reset_subtitle();
}

#[test]
#[cfg(feature = "devtriggers")]
fn subtitle_on_invalidates_a_pending_original_recovery() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    restore_quality(Quality::Original);
    apply_plan(
        &mut ps,
        Plan {
            url: "http://fixture.invalid/4000/master.m3u8".into(),
            tsession: "encoder-subtitle-on".into(),
            contract: crate::playback::EncodeContract {
                delivery: crate::playback::TranscodeDelivery::FixedHls {
                    seconds_per_segment: 2,
                },
                ceiling: Some(crate::abr::Rung::P720.ceiling()),
                ..Default::default()
            },
            auto_original: Some(test_original_candidate(None)),
            ..Default::default()
        },
        "rk-subtitle-on",
    );
    request_user_route_intent(
        &ps,
        UserRouteIntent::RecoverOriginal(RecoveryCause::ManualOriginal),
    );

    commit_subtitle_selection(&mut ps, 2, 88, true);

    assert!(ps.auto_original.is_none());
    let action = claim_route_action().expect("the burned subtitle needs HLS retranscode");
    assert_eq!(
        action.intent,
        RouteIntent::User(UserRouteIntent::Retranscode)
    );
    finish_route_action(&mut ps, &action, RouteApplyResult::Prepared);

    reset_session(&mut ps);
    reset_player_control_for_test(&ps);
    crate::player::reset_subtitle();
}

#[test]
#[cfg(feature = "devtriggers")]
fn audio_change_invalidates_a_pending_original_recovery() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    restore_quality(Quality::Original);
    apply_plan(
        &mut ps,
        Plan {
            url: "http://fixture.invalid/4000/master.m3u8".into(),
            tsession: "encoder-audio-change".into(),
            contract: crate::playback::EncodeContract {
                delivery: crate::playback::TranscodeDelivery::FixedHls {
                    seconds_per_segment: 2,
                },
                ceiling: Some(crate::abr::Rung::P720.ceiling()),
                ..Default::default()
            },
            auto_original: Some(test_original_candidate(None)),
            ..Default::default()
        },
        "rk-audio-change",
    );
    request_user_route_intent(
        &ps,
        UserRouteIntent::RecoverOriginal(RecoveryCause::ManualOriginal),
    );

    commit_audio_selection(
        &mut ps,
        CarriedAudio {
            sid: 99,
            ordinal: 1,
            codec: "aac".into(),
            channels: 2,
            can_normalize_loudness: false,
            immersive: false,
        },
    );

    assert!(ps.auto_original.is_none());
    let action = claim_route_action().expect("the new audio track needs HLS retranscode");
    assert_eq!(
        action.intent,
        RouteIntent::User(UserRouteIntent::Retranscode)
    );
    finish_route_action(&mut ps, &action, RouteApplyResult::Prepared);

    reset_session(&mut ps);
    reset_player_control_for_test(&ps);
    crate::player::reset_audio_track();
}

#[test]
#[cfg(feature = "devtriggers")]
fn an_original_trial_is_busy_not_stale_to_its_new_watchdog() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    install_active_encoder("original-owner");
    let ticket = worker_ticket();
    PLAYER_CONTROL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .phase = ControlPhase::OriginalTrial(OriginalTrialPhase::Prepared(1));

    assert_eq!(
        publish_automatic_route_intent(AutomaticRouteIntent::OriginalToHls {
            ticket,
            conservative_kbps: 4_000,
            position_ns: 12_000_000_000,
        }),
        AutomaticIntentResult::Busy,
    );
    reset_player_control_for_test(&ps);
}

#[test]
#[cfg(feature = "devtriggers")]
fn teardown_invalidates_the_worker_before_it_can_publish() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    install_active_hls(
        "teardown-owner",
        "http://fixture.invalid/live.m3u8",
        crate::abr::Rung::P480,
    );
    let outgoing = worker_ticket();
    begin_engine_teardown(false);

    assert_eq!(
        publish_automatic_route_intent(AutomaticRouteIntent::HlsToOriginal {
            ticket: outgoing,
            evidence_kbps: 50_000,
            position_ns: 90_000_000_000,
        }),
        AutomaticIntentResult::Stale,
    );
    assert!(
        claim_route_action().is_none(),
        "Stopping owns the transition boundary"
    );
    reset_player_control_for_test(&ps);
}

/// The other half of the test above: `Stopping` fences the workers for the DURATION of the
/// synchronous teardown, and `finish_engine_teardown` retires that fence when the teardown
/// returns. A latched `Stopping` refused LG App Self Checklist #46's replay outright
/// (`start_bufferfeed: route reducer refused a start owner`), because the dev fixture asks
/// `begin_route_start` for an owner directly rather than through `begin_playback_request`.
///
/// The RED here is structural rather than historical — `finish_engine_teardown` did not exist
/// against the broken build. The failure as reported is reproduced by
/// `player::engine::replay_after_stop_tests::a_completed_stop_grants_the_next_start_a_route_owner`,
/// which drives the real `stop_bufferfeed` and was watched red.
#[test]
fn a_completed_teardown_releases_the_fence_it_raised() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    reset_player_control_for_test(&ps);
    install_active_hls(
        "replay-owner",
        "http://fixture.invalid/live.m3u8",
        crate::abr::Rung::P480,
    );

    begin_engine_teardown(false);
    assert!(
        begin_route_start().is_none(),
        "a start may not be minted while the teardown still owns the loop",
    );

    finish_engine_teardown();

    assert!(
        claim_route_action().is_none(),
        "a completed stop is still not a publishable route",
    );
    assert!(
        pending_route_start().is_none(),
        "a completed stop owns no transaction of its own",
    );
    let start = begin_route_start().expect("a completed stop must grant the next start an owner");
    assert!(
        prepare_route_start(start),
        "the replay owns the transaction it was granted",
    );
    let attempt = claim_route_start_attempt(start)
        .expect("a granted transaction mints one physical Load attempt");
    assert!(settle_route_start(
        &mut ps,
        attempt,
        RouteStartResult::Started
    ));
    assert_eq!(
        PLAYER_CONTROL
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .phase,
        ControlPhase::Stable,
        "the replayed Load settles into an ordinary publishable route",
    );

    reset_player_control_for_test(&ps);
}

#[test]
fn a_route_commit_between_automatic_publication_and_claim_discards_the_stale_action() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    install_active_hls(
        "auto-owner",
        "http://fixture.invalid/live.m3u8",
        crate::abr::Rung::P480,
    );
    let outgoing = worker_ticket();
    assert_eq!(
        publish_automatic_route_intent(AutomaticRouteIntent::HlsToOriginal {
            ticket: outgoing.clone(),
            evidence_kbps: 50_000,
            position_ns: 90_000_000_000,
        }),
        AutomaticIntentResult::Accepted,
    );
    assert!(
        replace_active_encoder_for(&outgoing, "new-owner").is_some(),
        "the candidate wins before the main thread claims the automatic handoff",
    );

    assert!(
        claim_route_action().is_none(),
        "the queued evidence belongs to the retired route and is discarded",
    );
}

#[test]
fn a_claimed_route_action_fences_worker_candidate_commits() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    install_active_hls(
        "action-owner",
        "http://fixture.invalid/live.m3u8",
        crate::abr::Rung::P480,
    );
    let worker = worker_ticket();
    request_user_route_intent(&ps, UserRouteIntent::Retranscode);
    let action = claim_route_action().expect("user action claimed");

    assert_eq!(
        replace_active_hls_with(
            &worker,
            "candidate-owner",
            "http://fixture.invalid/candidate.m3u8",
            crate::abr::Rung::P720Low,
            None,
            || Some(()),
        ),
        Err(ActiveHlsCommitRefusal::RouteMoved),
        "Applying is the exclusive route-mutation phase",
    );
    finish_route_action(&mut ps, &action, RouteApplyResult::Prepared);
}

/// Regression for the worker handoff race: a boolean ownership check followed by a mailbox
/// store let seek replace ACTIVE in between. The callback door must both reject an already
/// moved route without touching the mailbox and hold ACTIVE throughout an accepted store.
#[test]
#[cfg(feature = "devtriggers")]
fn source_recovery_publication_is_atomic_with_route_ownership() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    let owner = "source-recovery-owner";
    install_active_hls(
        owner,
        "http://fixture.invalid/live.m3u8",
        crate::abr::Rung::P480,
    );
    let owner_lease = active_route_lease();
    let superseded = RouteLease {
        epoch: owner_lease.epoch,
        encoder: "superseded-owner".into(),
    };
    let mailbox = std::sync::atomic::AtomicI64::new(0);

    assert_eq!(
        with_active_route(&superseded, || { mailbox.store(49_041, Ordering::Release) }),
        Err(ActiveEncoderRefusal::RouteMoved),
    );
    assert_eq!(
        mailbox.load(Ordering::Acquire),
        0,
        "a superseded worker cannot publish its Original handoff",
    );

    assert_eq!(
        with_active_route(&owner_lease, || {
            assert!(matches!(
                PLAYER_CONTROL.try_lock(),
                Err(std::sync::TryLockError::WouldBlock),
            ));
            mailbox.store(49_041, Ordering::Release);
        }),
        Ok(()),
    );
    assert_eq!(mailbox.load(Ordering::Acquire), 49_041);
    assert!(
        replace_active_encoder(owner, "seek-owner"),
        "the route may move only after the publication callback releases ACTIVE",
    );
    install_active_encoder("");
}

/// A semantic route change can keep the same server resource id: direct Original deliberately
/// retains the HLS Streaming Resource while dropping its HLS projection. Comparing only the
/// **The visible-switch stamp is THIS FRAME'S TICK** (spec §4.1), and the tick has exactly one
/// writer.
///
/// Before phase 9 both readers took `crate::player::vclock_ms()` — a second monotonic clock,
/// read at whatever depth of the call stack happened to need it, so two stamps taken in one
/// frame could differ and the anti-flapping penalty was priced against a clock nothing else in
/// the frame agreed with. `Player::set_now` is now the only writer and the loop calls it once
/// per iteration from the same `fr.now` every other phase reads.
///
/// The second assertion is the part that is easy to break silently: `apply_plan` REPLACES the
/// whole session, and a landing that rewound the stamp would age every subsequent switch
/// against a value from before the film started.
#[test]
fn the_visible_switch_stamp_is_the_frame_tick_and_a_landing_cannot_rewind_it() {
    let _g = crate::testlock::serial();
    let mut player = crate::player::machine::Player::new();

    player.set_now(10_000);
    let stamp = player.session.now_ms;
    note_visible_switch(&mut player.session, stamp);
    player.set_now(12_500);
    assert_eq!(
        auto_history(&player.session, player.session.now_ms).since_last_ms,
        Some(2_500),
        "the age is measured between two frame ticks, not against a private clock",
    );

    player.set_now(20_000);
    apply_plan(
        &mut player.session,
        Plan {
            url: "https://example.invalid/next.mkv".into(),
            ..Default::default()
        },
        "item-1",
    );
    assert_eq!(
        player.session.now_ms, 20_000,
        "a landing replaces the session's contents and must not rewind the frame tick",
    );
    install_active_encoder("");
}

/// Retry, and a quality picked after a failure, resolve the SAME item with the subtitle the viewer
/// had (`RetryContext::sub_sid`), so the timing offset tuned against that subtitle rides along. A
/// genuinely new request (no retry) still starts at 0.
#[test]
fn a_retry_keeps_the_subtitle_offset_a_new_item_does_not() {
    let _g = crate::testlock::serial();
    crate::player::reset_subtitle();
    crate::player::set_subtitle_offset(2_000);
    let retry = RetryContext {
        direct_play_mode: DirectPlayMode::Auto,
        resume_ns: 0,
        audio_sid: 17,
        sub_sid: 23,
        sub_offset_ms: crate::player::subtitle_offset_ms(),
        suppress_enhancement: false,
    };
    reset_track_selection(Some(retry));
    assert_eq!(
        crate::player::subtitle_offset_ms(),
        2_000,
        "a retry of the same item must keep the offset tuned against its subtitle",
    );
    reset_track_selection(None);
    assert_eq!(
        crate::player::subtitle_offset_ms(),
        0,
        "a new item starts at 0"
    );

    // A sidecar's advance survives the reset (which deselects the sidecar) and is held to the
    // range of whatever the landing re-selected: kept for the sidecar, dropped for anything else.
    let advanced = RetryContext {
        sub_offset_ms: -2_000,
        ..retry
    };
    reset_track_selection(Some(advanced));
    assert_eq!(crate::player::subtitle_offset_ms(), -2_000);
    crate::player::sidecar::select_without_fetch_for_test(23);
    crate::player::reclamp_subtitle_offset();
    assert_eq!(
        crate::player::subtitle_offset_ms(),
        -2_000,
        "the sidecar landed again"
    );
    reset_track_selection(Some(advanced));
    crate::player::reclamp_subtitle_offset();
    assert_eq!(
        crate::player::subtitle_offset_ms(),
        0,
        "an advance never outlives the sidecar that allowed it",
    );
    crate::player::reset_audio_track();
    crate::player::reset_subtitle();
}

#[test]
fn a_refused_retry_keeps_its_position_and_full_request_for_the_next_quality() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = crate::testlock::serial();
    reset_session(&mut ps);
    let request = PlaybackRequest {
        sid: ServerId::UNSET,
        rk: "episode-42".into(),
        part: "/library/parts/987/1700000000/file.mkv".into(),
        vcodec: "hevc".into(),
        acodec: "eac3".into(),
        title: "Episode".into(),
        ctx: "S01 E02".into(),
        preview: false,
        start_tracks: StartTracks::NONE,
        media_source_id: None,
    };
    {
        let s = &mut ps;
        {
            s.request = Some(request.clone());
            s.requested_resume_ns = 3_600_000_000_000;
            s.cur_audio = Some(CarriedAudio::named(17, -1));
            s.cur_sub_sid = 23;
        }
    };

    assert_eq!(
        current_retry_context(&ps, 3_600_000_000_000),
        RetryContext {
            direct_play_mode: DirectPlayMode::Auto,
            resume_ns: 3_600_000_000_000,
            audio_sid: 17,
            sub_sid: 23,
            sub_offset_ms: 0,
            suppress_enhancement: false,
        },
        "a rescue must not silently restore the server-default tracks",
    );

    apply_plan(
        &mut ps,
        Plan {
            verdict: Some(PlayVerdict::Server("temporary refusal".into())),
            ..Default::default()
        },
        "episode-42",
    );

    assert_eq!(ps.request.as_ref(), Some(&request));
    assert_eq!(unpresented_resume_ns(&ps), 3_600_000_000_000);
    confirm_resume_presented(&mut ps);
    assert_eq!(unpresented_resume_ns(&ps), 0);
    reset_session(&mut ps);
    install_active_encoder("");
}

/// `part_id_of` gates the server-side stream selection: `put_selection` returns early on
/// `<= 0`, so a parse miss silently disables subtitle suppression and audio selection for
/// the whole item — no error, no log line, just a burned-in subtitle nobody asked for.

// ---- the QUALITY ceiling as a ROUTING policy --------------------------------------------
//
// These grade `flavors_allowed(link_policy(link), quality_policy(q, auto_original, …))`, which is
// the expression `build_stream` itself evaluates — not a re-derivation of it. `build_stream`
// is unreachable from the host (it needs a `Client` and a server), and the composition is the
// half that can silently go wrong, so it is the half that is factored out and pinned.




// ---- the two reads that FEED the ceiling: which detail describes the leaf, and at what rate

// ---- pick_dp_audio: the direct-play audio selection ladder ------------------------------
// Never host-testable before: it read `metadata::playing()`'s `&'static` store. Making it
// take the tracks explicitly (step 6 of docs/async-model-decision.md) turned the ladder into
// a pure function, and these pin the order the comments claim.

// ---- rung 1: the selection the SERVER already holds --------------------------------------
// `Stream.selected` is the part's current pick — what `put_selection` writes and what a pick
// made on a phone / web app / another TV shows up as. We wrote it for a long time and never
// read it, so our own ladder silently overwrote every cross-client choice on the next play.
// The shapes below are the ones the live server actually serves (probed per-identity while
// this landed), which is where the two gates on the rung come from.

// ---- pick_dp_subtitle: the read-back half of put_selection -------------------------------

// ---- video_direct_plays: the local codec + resolution + Dolby Vision direct-play gate ----

// ---- video_direct_plays: the local codec + resolution direct-play gate -------------------

/// The preview's THIRD answer, which is the one the UI hangs the paid-tier claim on.
///
/// While `Preview` had two values, everything that was not a direct play collapsed into
/// `Converts` — and `detail::play_note` read that as "the server re-encodes the picture", which
/// is false for the two cases below: `build_stream` answers both of them with
/// `plan.remux = video_dp`, i.e. ask the server to copy the codecs into MKV. So a 4K HDR HEVC
/// file in a `.mov`, and any mkv whose only fault is an audio track that must be converted, drew
/// "HDR → SDR · tone-mapping needs the paid tier" on a server without it while the picture
/// arrived HDR10 intact. This grades the SPLIT; the truth table it feeds is `detail.rs`'s.
///
/// The device table is `Caps::assumed` here (nothing in the host suite calls `devcaps::probe`),
/// so h264 at 3840×2160 clears the codec and resolution gates and the container/audio halves
/// are what move.
#[test]
fn the_preview_tells_a_container_remux_apart_from_a_re_encode() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    restore_quality(Quality::Original);
    fn item(vcodec: &str, part: &str, acodec: &str) -> crate::metadata::Detail {
        crate::metadata::Detail {
            vcodec: vcodec.to_string(),
            part: part.to_string(),
            width: 3840,
            height: 2160,
            audio: vec![crate::metadata::Stream {
                codec: acodec.to_string(),
                ..Default::default()
            }],
            ..Default::default()
        }
    }
    const MKV: &str = "/library/parts/1/2/file.mkv";
    const MOV: &str = "/library/parts/1/2/file.mov";
    // we pull the file ourselves — nothing on the server touches it
    assert_eq!(
        playback_preview(&item("h264", MKV, "aac")),
        Some(Preview::DirectPlay)
    );
    // the container is one the buffer-feed demuxer cannot stream → the server REPACKAGES it
    assert_eq!(
        playback_preview(&item("h264", MOV, "aac")),
        Some(Preview::Remux)
    );
    // …but a streamable container whose only audio track is converted ON the set (TrueHD ->
    // AC-3, ff_audio_convert.rs) is a plain direct play: nothing on the server moves.
    assert_eq!(
        playback_preview(&item("h264", MKV, "truehd")),
        Some(Preview::DirectPlay)
    );
    // a codec the pipeline cannot decode at all is the only real re-encode
    assert_eq!(
        playback_preview(&item("vp9", MKV, "aac")),
        Some(Preview::Converts)
    );
    // …including when the container and the audio would otherwise have been fine
    assert_eq!(
        playback_preview(&item("vp9", MOV, "truehd")),
        Some(Preview::Converts)
    );
    // nothing playable loaded (a show still resolving its episode) answers nothing at all
    assert_eq!(playback_preview(&item("h264", "", "aac")), None);
}

#[test]
fn on_deck_hevc_p5_preview_uses_the_selected_episodes_codec() {
    // `playback_preview_with_capability_for_test` reads the process-global quality ceiling
    // (`quality()`) and the server registry (`crate::registry::client_for`), same as
    // `the_preview_tells_a_container_remux_apart_from_a_re_encode` above it. Without this guard
    // another thread's test can move either between the two assertions below and flip
    // DirectPlay/Converts out from under this one — see `crate::testlock` for why the lock (not a
    // retry) is the fix.
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    restore_quality(Quality::Original);
    let mut show = crate::metadata::Detail {
        is_show: true,
        part: String::new(),
        vcodec: String::new(),
        width: 3840,
        height: 1602,
        dovi: p5(),
        audio: vec![crate::metadata::Stream {
            codec: "eac3".into(),
            ..Default::default()
        }],
        on_deck: Some(crate::metadata::Episode {
            part: "/library/parts/1/2/on-deck.mkv".into(),
            vcodec: "hevc".into(),
            acodec: "eac3".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    assert!(
        show.vcodec.is_empty(),
        "a show deliberately has no file codec"
    );
    assert_eq!(
        playback_preview_with_capability_for_test(
            &show,
            crate::webos::caps::DvCapability::Supported,
        ),
        Some(Preview::DirectPlay),
    );
    show.on_deck.as_mut().unwrap().vcodec = "h264".into();
    assert_eq!(
        playback_preview_with_capability_for_test(
            &show,
            crate::webos::caps::DvCapability::Supported,
        ),
        Some(Preview::Converts),
        "the test must prove the selected episode codec reaches DV policy",
    );
}

#[test]
fn restored_sidecar_is_part_of_the_route_contract() {
    let mut ps = PlaybackSession::IDLE;
    let _guard = fresh_registry(&mut ps);
    let sid = ServerId::from_raw(0);
    let mut meta = crate::stores::metadata::MetadataStore::default();
    let playing = Some(fourk_item_with_subs(
        sid,
        vec![],
        vec![crate::metadata::Stream {
            id: 77,
            external: true,
            selected: true,
            codec: "srt".into(),
            key: "/library/streams/77".into(),
            ..Default::default()
        }],
    ));
    let start = super::apply_plan(
        &mut ps,
        &mut meta,
        Plan {
            sid,
            playing,
            url: "http://fixture.invalid/movie.mkv".into(),
            ..Default::default()
        },
        "rk-4k",
    );
    settle_plan_start_in_unit_test(&mut ps, start);
    assert_eq!(
        cur_sub_sid(&ps),
        77,
        "timeline and later audio/quality transcodes must retain the restored sidecar"
    );
    crate::player::sidecar::reset();
}
#[test]
#[cfg(feature = "devtriggers")]
fn sidecar_on_invalidates_a_pending_original_recovery() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    restore_quality(Quality::Original);
    apply_plan(
        &mut ps,
        Plan {
            url: "http://fixture.invalid/4000/master.m3u8".into(),
            tsession: "encoder-subtitle-on".into(),
            contract: crate::playback::EncodeContract {
                delivery: crate::playback::TranscodeDelivery::FixedHls {
                    seconds_per_segment: 2,
                },
                ceiling: Some(crate::abr::Rung::P720.ceiling()),
                ..Default::default()
            },
            auto_original: Some(test_original_candidate(None)),
            ..Default::default()
        },
        "rk-subtitle-on",
    );
    request_user_route_intent(
        &ps,
        UserRouteIntent::RecoverOriginal(RecoveryCause::ManualOriginal),
    );

    commit_subtitle_selection(&mut ps, -1, 88, true);

    assert!(ps.auto_original.is_none());
    let action = claim_route_action().expect("the burned subtitle needs HLS retranscode");
    assert_eq!(
        action.intent,
        RouteIntent::User(UserRouteIntent::Retranscode)
    );
    finish_route_action(&mut ps, &action, RouteApplyResult::Prepared);

    reset_session(&mut ps);
    reset_player_control_for_test(&ps);
    crate::player::reset_subtitle();
}

/// **A subtitle timing offset belongs to the track it was tuned against.** Picking a DIFFERENT
/// track (another embedded one, a sidecar, or Off) starts the new one at zero; re-committing the
/// track already showing — the menu republishes a subtitle OK even when nothing changed — keeps
/// the offset the viewer found.
#[test]
fn picking_a_different_subtitle_track_resets_the_offset_and_re_picking_it_keeps_it() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    apply_plan(
        &mut ps,
        Plan {
            url: "https://example.invalid/source.mkv".into(),
            contract: crate::playback::EncodeContract {
                delivery: crate::playback::TranscodeDelivery::ProgressiveMkv,
                ceiling: None,
                ..Default::default()
            },
            transport_kbps: 22_000,
            ..Default::default()
        },
        "rk-subtitle-offset",
    );
    commit_subtitle_selection(&mut ps, 2, 88, true);
    crate::player::set_subtitle_offset(1_500);

    commit_subtitle_selection(&mut ps, 2, 88, true);
    assert_eq!(
        crate::player::subtitle_offset_ms(),
        1_500,
        "the same track keeps its offset"
    );

    commit_subtitle_selection(&mut ps, 3, 89, true);
    assert_eq!(
        crate::player::subtitle_offset_ms(),
        0,
        "another track starts at zero"
    );

    crate::player::set_subtitle_offset(700);
    commit_subtitle_selection(&mut ps, -1, 0, false);
    assert_eq!(
        crate::player::subtitle_offset_ms(),
        0,
        "Off drops the offset too"
    );

    reset_session(&mut ps);
    reset_player_control_for_test(&ps);
    crate::player::reset_subtitle();
    crate::player::set_subtitle_offset(0);
}

/// Issue #266: a START-FAILURE rescue of an enhanced playback resolves the retry WITHOUT the
/// enhancement — an enhanced `start.mkv` that failed to open is the one failure a plain retry
/// repeats verbatim. The in-flight contract-change re-resolve (`current_retry_context`) and a
/// rescue of an UNenhanced playback keep the viewer's preference untouched.
#[test]
fn retry_after_start_failure_suppresses_enhancement() {
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    let enh = crate::playback::AudioEnhancements {
        boost_dialog: true,
        normalize_loudness: true,
    };
    crate::player::restore_audio_enhancements(enh);
    let sid = unregistered_sid();
    let fresh_env = |ps: &PlaybackSession| {
        ResolveEnv::snapshot(
            ps,
            crate::stores::metadata::MetadataStore::default().view(),
            sid,
            "rk-r",
        )
    };
    assert_eq!(
        fresh_env(&ps).audio_enhancements,
        enh,
        "the snapshot carries the preference"
    );

    // The failed route was enhanced.
    ps.cur_contract.audio = enh;
    let rescue = rescue_retry_context(&ps, 5_000);
    assert!(rescue.suppress_enhancement);
    let mut env = fresh_env(&ps);
    apply_retry_enhancement(&mut env, rescue);
    assert_eq!(
        env.audio_enhancements,
        crate::playback::AudioEnhancements::NONE
    );

    // The contract-change re-resolve of the same playback does not suppress.
    let inflight = current_retry_context(&ps, 5_000);
    assert!(!inflight.suppress_enhancement);
    let mut env = fresh_env(&ps);
    apply_retry_enhancement(&mut env, inflight);
    assert_eq!(env.audio_enhancements, enh);

    // Nor does a rescue of a playback that carried no enhancement.
    ps.cur_contract.audio = crate::playback::AudioEnhancements::NONE;
    let plain = rescue_retry_context(&ps, 5_000);
    assert!(!plain.suppress_enhancement);
    let mut env = fresh_env(&ps);
    apply_retry_enhancement(&mut env, plain);
    assert_eq!(
        env.audio_enhancements, enh,
        "the viewer's preference is never rewritten"
    );
    assert_eq!(
        crate::player::audio_enhancements(),
        enh,
        "suppression is per-resolve, not persisted"
    );

    crate::player::restore_audio_enhancements(crate::playback::AudioEnhancements::NONE);
}

#[test]
fn play_on_prepared_item_enters_the_resolve_environment() {
    let request = PlaybackRequest {
        sid: ServerId::UNSET,
        rk: "movie".into(),
        part: "alternate-source".into(),
        vcodec: "hevc".into(),
        acodec: "eac3".into(),
        title: "Remote film".into(),
        ctx: String::new(),
        preview: false,
        start_tracks: StartTracks::NONE,
        media_source_id: Some("alternate-source".into()),
    };
    let mut prepared = crate::metadata::PlayingItem::with_subs(Vec::new());
    prepared.rk = "movie".into();
    prepared.container = "mkv".into();
    let mut env = ResolveEnv::default();
    attach_prepared_item(&mut env, &request, Some(prepared));
    assert_eq!(env.media_source_id.as_deref(), Some("alternate-source"));
    let cached = env.cached_item.unwrap();
    assert_eq!(cached.rk, "movie");
    assert_eq!(cached.container, "mkv");
}

#[test]
fn play_on_retry_source_invalidates_the_default_cached_item() {
    let request = PlaybackRequest {
        sid: ServerId::UNSET,
        rk: "movie".into(),
        part: "alternate-source".into(),
        vcodec: "hevc".into(),
        acodec: "eac3".into(),
        title: "Remote film".into(),
        ctx: String::new(),
        preview: false,
        start_tracks: StartTracks::NONE,
        media_source_id: Some("alternate-source".into()),
    };
    let mut cached = crate::metadata::PlayingItem::with_subs(Vec::new());
    cached.rk = "movie".into();
    cached.container = "mp4".into();
    let mut env = ResolveEnv {
        cached_item: Some(cached),
        ..Default::default()
    };
    attach_prepared_item(&mut env, &request, None);
    assert_eq!(env.media_source_id.as_deref(), Some("alternate-source"));
    assert!(env.cached_item.is_none());
}

#[test]
fn play_on_retry_preserves_audio_and_subtitle_choices() {
    let retry = RetryContext {
        resume_ns: 10,
        audio_sid: 17,
        sub_sid: 23,
        sub_offset_ms: 0,
        direct_play_mode: DirectPlayMode::Auto,
        suppress_enhancement: false,
    };
    assert_eq!(
        retry_start_tracks(&retry),
        StartTracks {
            audio_sid: 17,
            sub_sid: 23,
        }
    );
    assert_eq!(
        retry_start_tracks(&RetryContext {
            sub_sid: 0,
            ..retry
        })
        .subtitle(),
        Some(0)
    );
}

#[test]
fn play_on_explicit_off_blocks_server_sidecar_restore() {
    let plan = Plan {
        subtitle_explicit_off: true,
        ..Default::default()
    };
    assert!(!should_restore_server_sidecar(
        plan.sub_render_ordinal,
        plan.subtitle_explicit_off,
        false,
    ));
    assert!(should_restore_server_sidecar(None, false, false));
    assert!(!should_restore_server_sidecar(None, false, true));
}

/// The timer belongs to the sitting, not to the item: the next episode's plan keeps it, and the
/// screens' copy of the session shows it.
#[test]
fn the_sleep_timer_outlives_the_item_it_was_set_on() {
    use crate::route::{SleepChoice, SleepTimer};
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    let timer = SleepTimer::start(SleepChoice::Minutes(30), 5_000);
    ps.sleep = timer;
    apply_plan(&mut ps, Plan { url: "http://fixture.invalid/next.mkv".into(), ..Default::default() }, "rk-next");
    assert_eq!(ps.sleep, timer);
    assert_eq!(ps.publication().sleep, timer);
    reset_player_control_for_test(&ps);
}

/// "End of current video" keeps the next episode from starting, and is only worth offering where
/// one would start.
#[test]
fn the_end_of_this_video_holds_the_next_episode_back() {
    use crate::route::{SleepChoice, SleepTimer};
    use crate::server::session::UpNextPolicy;
    let mut ps = crate::route::PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    let was = up_next_policy();
    restore_up_next_policy(UpNextPolicy::Auto);
    assert!(!sleep_at_end_offered(&ps), "a film has nothing after it");
    ps.up_next = Some(UpNext::default());
    assert!(sleep_at_end_offered(&ps) && goes_on_by_itself(&ps));
    ps.sleep = SleepTimer::start(SleepChoice::Minutes(15), 0);
    assert!(goes_on_by_itself(&ps));
    ps.sleep = SleepTimer::start(SleepChoice::EndOfVideo, 0);
    assert!(!goes_on_by_itself(&ps));
    restore_up_next_policy(UpNextPolicy::Ask);
    assert!(!sleep_at_end_offered(&ps));
    restore_up_next_policy(was);
}
