//! Main-thread execution of validated Jellyfin Play On commands.

use super::App;
use crate::jellyfin::play_on::protocol::Playstate;
use crate::jellyfin::play_on::{PreparedPlay, RemoteCommand};
use crate::screens::registry::PlayerReq;

/// Where the session is, read once by the loop and handed to the mapping below so that every
/// command that needs a position stays a pure function of it. Four of the nine Playstate commands
/// are relative to the playhead, and none of them can be answered from the command alone.
pub(crate) struct Cursor<'a> {
    pub(crate) pos_ns: i64,
    pub(crate) duration_ns: i64,
    pub(crate) chapters: &'a [crate::metadata::Chapter],
}

/// **A remote command becomes the request the local control for that job already makes.** That is
/// the whole rule here, and it is what decides the two seek flavours: a phone's Seek is the scrub
/// bar, so it commits and leaves a paused film paused (`CommitSeek`), while its FastForward is the
/// seek disc, which resumes (`SeekTo`). Each remote command behaves like the button on the handset
/// that means the same thing.
pub(crate) fn playstate_request(state: Playstate, cur: Cursor<'_>) -> Option<PlayerReq> {
    use crate::ui::player_hud::{SEEK_NUDGE_NS, chapter_target, scrub_clamp_target};
    match state {
        Playstate::Pause => Some(PlayerReq::Transport(Some(false))),
        Playstate::Unpause => Some(PlayerReq::Transport(Some(true))),
        Playstate::PlayPause => Some(PlayerReq::Transport(None)),
        Playstate::Stop => Some(PlayerReq::Exit),
        // Clamping belongs here rather than at the call site: the scrubber's own rule (never
        // before zero, never inside the last three seconds) is what keeps a remote seek from
        // asking for a position the pipeline cannot prime, and all three position commands want
        // it. A duration of zero means nothing is primed yet, so there is nothing to clamp
        // against and the command is dropped rather than aimed at a guess.
        Playstate::Seek(position) => {
            if cur.duration_ns <= 0 {
                return None;
            }
            let position = i64::try_from(position).ok()?;
            Some(PlayerReq::CommitSeek(scrub_clamp_target(
                position,
                cur.duration_ns,
            )))
        }
        Playstate::Rewind | Playstate::FastForward => {
            if cur.duration_ns <= 0 {
                return None;
            }
            let delta = if matches!(state, Playstate::Rewind) {
                -SEEK_NUDGE_NS
            } else {
                SEEK_NUDGE_NS
            };
            Some(PlayerReq::SeekTo(scrub_clamp_target(
                cur.pos_ns.saturating_add(delta),
                cur.duration_ns,
            )))
        }
        // No chapter in that direction is *no request*, which is the chapter discs' own answer
        // and the reason the last chapter's skip does not seek to zero. An item with no chapter
        // list at all takes the same path: both ends of it are honestly nothing to do.
        Playstate::PreviousTrack | Playstate::NextTrack => {
            let forward = matches!(state, Playstate::NextTrack);
            chapter_target(cur.chapters, cur.pos_ns, forward).map(PlayerReq::SeekTo)
        }
    }
}

pub(crate) fn should_defer_playstate(
    player_mounted: bool,
    resolve_pending: bool,
    remote_play_pending: bool,
) -> bool {
    !player_mounted && (resolve_pending || remote_play_pending)
}

pub(crate) fn pump(app: &mut App, now: u32) {
    app.adapters.play_on.sync(
        crate::jellyfin::client(),
        app.boot_initial.is_none(),
    );
    let commands = app.adapters.play_on.drain();
    if commands.is_empty() {
        return;
    }
    for command in commands {
        match command {
            RemoteCommand::Playstate(state) => execute_playstate(app, now, state),
            RemoteCommand::Play(prepared) => execute_play(app, prepared),
        }
    }
    crate::ui::idle::invalidate();
}

fn execute_playstate(app: &mut App, now: u32, state: Playstate) {
    let player_mounted = super::bridge::player(&app.pages).is_some();
    if !player_mounted {
        let defer = should_defer_playstate(
            false,
            crate::route::play_pending(),
            app.adapters.play_on.has_pending_play(),
        );
        if defer {
            app.adapters
                .play_on
                .defer(RemoteCommand::Playstate(state));
        }
        return;
    }
    if !matches!(state, Playstate::Stop)
        && crate::ui::player_hud::transport_hidden(&app.player.session)
    {
        return;
    }
    let Some(request) = playstate_request(
        state,
        Cursor {
            pos_ns: super::playback::intended_pos(&app.player.session),
            duration_ns: crate::player::duration_ns(),
            chapters: app.bridge.metadata_view().playing_chapters(),
        },
    ) else {
        return;
    };
    super::playback::player_requests(
        &mut app.player.repair,
        &mut app.player.session,
        &mut app.adapters.player,
        vec![request],
        now,
        &mut app.refresh_hubs_at,
        &mut app.pages,
        &mut app.bridge,
        &mut app.ok_armed,
        &mut app.input.press,
        &mut app.repause_at,
    );
}

fn execute_play(app: &mut App, prepared: PreparedPlay) {
    let mounted = super::bridge::player(&app.pages).is_some();
    let origin = if mounted {
        crate::route::cancel_play(&mut app.player.session);
        super::playback::close_player_overlays(&mut app.pages);
        crate::player::stop_bufferfeed(&mut app.player.session, &mut app.adapters.player);
        super::playback::Origin::Unchanged
    } else {
        if !super::content::clear_engine_for_play(
            &mut app.player.session,
            &mut app.adapters.player,
            false,
        ) {
            app.adapters.play_on.defer(RemoteCommand::Play(prepared));
            return;
        }
        super::playback::Origin::Here
    };
    let PreparedPlay {
        movie,
        playing,
        start_position_ns,
        tracks,
    } = prepared;
    let rk = movie.rk.clone();
    let started = crate::route::request_play_prepared(
        &mut app.player.session,
        app.bridge.metadata_mut(),
        movie.sid,
        &movie.rk,
        &movie.part,
        &movie.vcodec,
        &movie.acodec,
        &movie.title,
        "",
        tracks,
        playing,
    );
    if !started {
        crate::log("play on: PlayNow refused by the playback route");
        return;
    }
    app.bridge
        .metadata_mut()
        .run(crate::stores::metadata::MetadataCmd::RetirePlaying);
    app.bridge.metadata_mut().run(
        crate::stores::metadata::MetadataCmd::RequestDetail {
            sid: movie.sid,
            rk,
        },
    );
    super::playback::start_playback(
        &mut app.player.session,
        &mut app.adapters.player,
        i64::try_from(start_position_ns).unwrap_or(i64::MAX),
        origin,
        crate::ui::player_hud::LINGER_MS,
        None,
        &mut app.pages,
        &mut app.bridge,
    );
}
