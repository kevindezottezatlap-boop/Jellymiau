//! The PURE half of the route split (spec §9, §15.2): functions of their arguments alone, plus
//! the plain data types they need. Nothing here reads a `static mut`, touches [`super::decision`]'s
//! `SESSION`/`PLAYER_CONTROL`/`PLAY_SLOT`/`ENCODER_CLEANUP`/`SCROBBLE_JOIN`/`TIMELINE_STOP_FENCE`/
//! `QUALITY`, or calls `task::spawn*` — that is what makes [`build_stream`] safe to run on the
//! resolve worker. Everything else in the former `route.rs` (session state, the synchronized
//! `PlayerControl`, server/native I/O, the encoder/scrobble/timeline machinery) lives in
//! [`super::decision`]. `ci/check-deps.sh`'s `wall` gate holds this file to zero
//! `Instant::now`/`SystemTime::now`/`.elapsed()`; a function that needs wall time is not pure and
//! belongs in `decision.rs`.

use crate::metadata::lang_matches;
use crate::registry::ServerId;
use std::sync::atomic::Ordering;

use super::decision::{
    ActiveEncoderState, AutomaticRouteIntent, PlayerControl, ENCODER_GENERATION,
};

/// One worker's right to observe or replace the active route. Both fields are required: `encoder`
/// addresses server, while `epoch` distinguishes semantic routes which intentionally reuse that
/// exact Streaming Resource.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RouteLease {
    pub(super) epoch: u64,
    pub(super) encoder: String,
}


impl RouteLease {
    pub(crate) fn encoder(&self) -> &str {
        &self.encoder
    }
}


/// Everything a media worker must still own before it may publish a route-affecting result.
/// `route` rejects same-id ABA, `engine_epoch` rejects a worker from an earlier Load,
/// `media_epoch` rejects evidence collected before an applied seek, and `applied_revision`
/// names the physical route contract this worker actually serves. Desired user edits deliberately
/// do not change this ticket until their server/native effect commits: a refusal must leave the
/// unchanged worker authorized.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkerTicket {
    pub(super) route: RouteLease,
    pub(super) engine_epoch: u64,
    pub(super) media_epoch: u64,
    pub(super) applied_revision: u64,
}


impl WorkerTicket {
    pub(crate) fn encoder(&self) -> &str {
        self.route.encoder()
    }
}


/// Identity of one physical `sf_load` attempt inside a prepared route transaction. Attempts are
/// never reused: a late result from A cannot settle retry B even though both open the same URL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RouteStartAttempt {
    pub(super) serial: u64,
    pub(super) attempt: u64,
}


impl RouteStartAttempt {
    #[cfg(all(test, feature = "hostsim"))]
    pub(crate) const fn fixture() -> Self {
        Self {
            serial: 1,
            attempt: 1,
        }
    }
}


pub(super) fn next_route_epoch(epoch: u64) -> u64 {
    let next = epoch.wrapping_add(1);
    if next == 0 {
        1
    } else {
        next
    }
}


pub(super) fn lease_of(active: &ActiveEncoderState) -> RouteLease {
    RouteLease {
        epoch: active.epoch,
        encoder: active.id.clone(),
    }
}


pub(super) fn next_generation(value: u64) -> u64 {
    let next = value.wrapping_add(1);
    if next == 0 {
        1
    } else {
        next
    }
}


pub(super) fn worker_ticket_of(control: &PlayerControl) -> WorkerTicket {
    WorkerTicket {
        route: lease_of(&control.active),
        engine_epoch: control.engine_epoch,
        media_epoch: control.media_epoch,
        applied_revision: control.applied_revision,
    }
}


pub(super) fn ticket_is_current(control: &PlayerControl, ticket: &WorkerTicket) -> bool {
    ticket == &worker_ticket_of(control)
}


pub(super) fn automatic_ticket(intent: &AutomaticRouteIntent) -> &WorkerTicket {
    match intent {
        AutomaticRouteIntent::OriginalToHls { ticket, .. }
        | AutomaticRouteIntent::HlsToOriginal { ticket, .. } => ticket,
    }
}


pub(super) fn next_encoder_generation() -> u64 {
    ENCODER_GENERATION.fetch_add(1, Ordering::Relaxed) + 1
}


/// The audio track a route has decided to carry, frozen at the moment of decision (issue #266's
/// vocabulary). Used as `Option<CarriedAudio>` everywhere: `None` means "server default, facts
/// unknown", and every reader fails CLOSED on it — an unknown track is never treated as
/// loudness-capable or immersive just because nobody has said otherwise.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct CarriedAudio {
    /// Server `Stream.id` — the id this track is selected/burned by (`audioStreamID`,
    /// `PUT /library/parts`).
    pub(crate) sid: i64,
    /// The demuxer-facing ordinal (`metadata::Stream.index` order) — what `set_audio_track` feeds
    /// on a direct play. `-1` mirrors the pre-refactor "unknown" sentinel.
    pub(crate) ordinal: i32,
    pub(crate) codec: String,
    pub(crate) channels: i64,
    /// Whether the server can honor `boostDialog`/`normalizeLoudness` for this track (issue #266,
    /// wire field is `server::Stream::can_normalize_loudness`).
    pub(crate) can_normalize_loudness: bool,
    /// Dolby Atmos (`metadata::Stream::has_atmos`) — the Load payload's `contents.immersive`.
    pub(crate) immersive: bool,
}

impl CarriedAudio {
    /// The constructor for a track whose facts were read: a copy of a `metadata::Stream` this
    /// resolve actually fetched and looked at, never assembled field-by-field, so nothing can hand
    /// out capability facts for a track nobody read. (The other is [`named`](Self::named).)
    pub(crate) fn from_stream(s: &crate::metadata::Stream, ordinal: i32) -> Self {
        CarriedAudio {
            sid: s.id,
            ordinal,
            // Lowercased like every other codec this module compares (`audio_sel`, the payload):
            // Server ids are lowercase already, and a stray capital must not make a recovery's Load
            // payload disagree with the direct play it restores.
            codec: s.codec.to_lowercase(),
            channels: s.channels,
            can_normalize_loudness: s.can_normalize_loudness,
            immersive: s.has_atmos(),
        }
    }

    /// A track the route NAMES (`sid`, e.g. a retry's or the session's earlier pick) whose stream
    /// this resolve never read — its track list was not fetched or does not contain it. Only the
    /// id is known: no codec, no channels, and every capability fact false, so every reader still
    /// fails closed. It exists so the playing session keeps reporting the id it asked for (the
    /// timeline's `audioStreamID`, a later rebuild's pick) exactly as before issue #266.
    pub(crate) fn named(sid: i64, ordinal: i32) -> Self {
        CarriedAudio {
            sid,
            ordinal,
            codec: String::new(),
            channels: 0,
            can_normalize_loudness: false,
            immersive: false,
        }
    }
}

/// Everything needed to restore Auto's zero-video-encode state after HLS. `url` is the cold-start
/// playback target; `probe_part` is the raw Part key used to bind runtime measurement and direct
/// playback to the exact live HLS Streaming Resource. `direct` says whether the Part itself is
/// playable or whether the server must container-remux it while copying the video.
#[derive(Clone)]
pub(super) struct AutoOriginalCandidate {
    pub(super) url: String,
    pub(super) probe_part: String,
    pub(super) direct: bool,
    pub(super) vcodec: String,
    pub(super) fps: f64,
    pub(super) dovi: crate::metadata::Dovi,
    pub(super) dv_decision: crate::metadata::DvDecision,
    /// The audio track this candidate carries. `None` = server default, facts unknown (issue
    /// #266 fails closed on it: no enhancement is ever offered without a known, capable track).
    pub(super) audio: Option<CarriedAudio>,
    pub(super) subtitle_ordinal: Option<i32>,
}

impl AutoOriginalCandidate {
    /// Follow a mid-play audio pick on a Direct or Remux route (issue #266). These two methods are
    /// the ONLY writers of the candidate's audio and subtitle halves once it is installed.
    ///
    /// Why retarget instead of dropping, as the HLS family does: on Direct/Remux the candidate is
    /// also the way BACK from an enhanced remux (`EnhancementReleased`), so it must describe the
    /// track the viewer is hearing now — a release that restored the capture-time track would
    /// undo their pick. On HLS the candidate is only a recovery target and the old drop stays.
    ///
    /// The track is taken as a unit (sid, ordinal, codec, channels, capability, immersive), so the
    /// release's Load payload can never pair one track's ordinal with another's codec. `immersive`
    /// survives only on a direct candidate, for `carried_track`'s reason. `false` means the pick
    /// cannot be carried by this candidate — a direct candidate cannot feed a track the TV cannot
    /// decode — and the caller drops the candidate.
    pub(super) fn retarget_audio(&mut self, a: &CarriedAudio, direct_plays: bool) -> bool {
        if self.direct && !direct_plays {
            return false;
        }
        let mut carried = a.clone();
        carried.immersive &= self.direct;
        self.audio = Some(carried);
        true
    }

    /// Follow a mid-play subtitle pick (see [`retarget_audio`](Self::retarget_audio)). `ordinal`
    /// is `None` for Off and `Some(render ordinal)` for a pick; an external sidecar pick has no
    /// demuxer ordinal (`-1`), which is stored as `None` because `player::sidecar` draws it once
    /// the route is direct and `request_subtitle(-1)` never touches that renderer. A pick the
    /// client cannot draw would need a burn, which the Original route by definition does not do:
    /// `false`, and the caller drops the candidate.
    pub(super) fn retarget_subtitle(&mut self, ordinal: Option<i32>, client_renderable: bool) -> bool {
        if ordinal.is_some() && !client_renderable {
            return false;
        }
        self.subtitle_ordinal = ordinal.filter(|o| *o >= 0);
        true
    }
}




/// **Why [`HlsAbrControl::prime`] would not register a candidate encoder**, in the one distinction
/// the caller's backoff turns on. It maps straight onto `crate::abr::RejectCause` and is a
/// separate type only because `route` must not decide an ABR policy question — it reports which
/// exit it took, and `ff.rs` translates.
///
/// One variant remains: the wire half of priming (the `/decision` call that could answer
/// `Control`, `Deadline` or `Rung`) is gone with the transcoder, so a non-fixture prime can
/// now only refuse because the session moved or the server client is gone, both `Session`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrimeRefusal {
    /// The session moved underneath the request: the active encoder changed or the server client
    /// vanished. **Says nothing about the rung**, so it must not arm N11's backoff — the same
    /// reading `origin_changed` already gets one branch later.
    Session,
}


pub(crate) use crate::server::session::{PlaybackQuality as Quality, DirectPlayMode};


pub(crate) const QUALITY_LADDER: [Quality; 7] = [
    Quality::Auto,
    Quality::Original,
    Quality::P1080High,
    Quality::P1080,
    Quality::P720,
    Quality::P720Low,
    Quality::P480,
];


/// The explicit support/readiness gate for automatic playback. The measured server contract,
/// segmented demux, per-encoder wire identity, prime/commit transaction and single-Load LG
/// resolution gate are all present. Keeping this named (instead of deleting it after launch)
/// preserves one fail-closed switch should a future protocol change invalidate that evidence.
pub(crate) const fn auto_quality_ready() -> bool {
    true
}


pub(super) fn quality_ladder_for(auto_ready: bool) -> &'static [Quality] {
    if auto_ready {
        &QUALITY_LADDER
    } else {
        &QUALITY_LADDER[1..]
    }
}


pub(super) fn supported_quality(q: Quality) -> Quality {
    if q == Quality::Auto && !auto_quality_ready() {
        Quality::Original
    } else {
        q
    }
}


/// **What the user's chosen ceiling allows a plan to ask for** — the same two flags
/// [`crate::server::link_policy`] returns, deliberately, so [`build_stream`] can compose the two by
/// AND and the stricter always wins. A relay link cannot be loosened by picking a high rung, and a
/// low rung is not rescued by a fast link.
///
/// PURE, and the whole routing half of this feature is here:
///
/// * **Original restricts nothing** — the migration regression gate.
/// * **Auto includes Original as its top state.** `auto_original` is true immediately on a
///   verified LAN and only after a bounded file-throughput measurement on a direct Remote. A
///   relay, an unknown link, or an inconclusive/slow Remote measurement selects encoded HLS.
/// * A source MEASURED under the rung keeps both fast paths. Picking "1080p · 8 Mbps" must not
///   send a 3 Mbit/s 720p episode to an encoder; there is nothing there to fix.
/// * Anything else loses BOTH — direct play *and* the remux, for the one reason `link_policy`
///   already states twice: they ship the same bytes at the same rate, one container apart, and
///   neither carries a cap the server could come in under. What survives is the re-encode, which
///   is the only flavor that can honour the ask at all.
///
/// **Unmeasured fails CLOSED** ([`crate::playback::Ceiling::admits`] holds the full argument): `0` is
/// "the server did not say", and the only way to honour an explicit ask about a file you have not
/// measured is to route it where the server applies the bound for you. That is the opposite of
/// [`video_direct_plays`]'s unknown-passes rule, and deliberately so: a device bound is a
/// capability, a user ceiling is an instruction.
pub(crate) fn effective_source_kbps(
    snapshot_kbps: i64,
    playing: Option<&crate::metadata::PlayingItem>,
    remote_source_selected: bool,
) -> i64 {
    if !remote_source_selected {
        return snapshot_kbps;
    }
    playing
        .map(|item| item.bitrate)
        .filter(|bitrate| *bitrate > 0)
        .unwrap_or(snapshot_kbps)
}

pub(super) fn quality_policy(
    q: Quality,
    auto_original: bool,
    src_kbps: i64,
    src_w: i64,
    src_h: i64,
) -> crate::playback::LinkPolicy {
    if q == Quality::Auto {
        return if auto_uses_hls(q, auto_original) {
            crate::playback::LinkPolicy {
                direct_play: false,
                remux: false,
            }
        } else {
            crate::playback::LinkPolicy::UNRESTRICTED
        };
    }
    match q.ceiling() {
        None => crate::playback::LinkPolicy::UNRESTRICTED,
        Some(c) if c.admits(src_kbps, src_w, src_h) => crate::playback::LinkPolicy::UNRESTRICTED,
        Some(_) => crate::playback::LinkPolicy {
            direct_play: false,
            remux: false,
        },
    }
}


pub(super) fn auto_uses_hls(q: Quality, auto_original: bool) -> bool {
    q == Quality::Auto && !auto_original
}



/// **Two ceilings mean the stricter one**, per flavor, and this is the only place the two are put
/// together. A ceiling can only ever REMOVE a flavor: a fast link cannot restore what a low rung
/// denied, and a high rung cannot restore what a relay denied.
///
/// A named function rather than two `&&`s inline at the decision site, so the composition the
/// tests grade is literally the composition [`build_stream`] runs — a re-implementation in a test
/// would agree with itself forever while the shipped path drifted.
pub(super) fn flavors_allowed(
    link: crate::playback::LinkPolicy,
    quality: crate::playback::LinkPolicy,
) -> crate::playback::LinkPolicy {
    crate::playback::LinkPolicy {
        direct_play: link.direct_play && quality.direct_play,
        remux: link.remux && quality.remux,
    }
}

/// The family of route a caller is BUILDING (or, mid-play, is on) — the only shape question the
/// audio enhancement (issue #266) asks. `Direct` = the raw Part, `Remux` = the
/// codec-preserving progressive-MKV copy, `Other` = every encoder rung, fixed quality, HLS and
/// relay. The enhancement decorates the Original route and nothing else (I5): M3 measured that on
/// a re-encode shape the params change nothing observable, because the audio is transcoded there
/// at baseline anyway.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum RouteFamily {
    Direct,
    Remux,
    Other,
}

/// Everything [`enhancements_offered`] reads, gathered by the caller from whichever side of the
/// playback it stands on (the resolve worker's locals, or the live session). Borrowed so the
/// predicate can never be handed a copy that has drifted from the thing it describes.
#[derive(Clone, Copy)]
pub(super) struct EnhancementFacts<'a> {
    /// The server's subscription state (`serverinfo::subscription_of`), captured at the request.
    pub(super) pass: crate::server::serverinfo::Subscription,
    /// The frozen non-enhanced Original route. `None` = Original was never feasible here (forced
    /// direct play, a fixed rung, relay, a non-Original MDE…), which is I5's whole exclusion list.
    pub(super) base: Option<&'a AutoOriginalCandidate>,
    /// The audio track the route carries. `None` = server default, facts unknown: fails closed.
    pub(super) carried: Option<&'a CarriedAudio>,
    /// A subtitle will be on screen — embedded pick, server-selected sidecar, or a burn (I6).
    pub(super) subtitle_shown: bool,
    /// This playback's server already refused or ignored the params once.
    pub(super) refused: bool,
}

/// **Is the audio enhancement OFFERED for a route of family `target`?** One predicate for
/// every caller — the resolve, recovery, and (later) the menu — so "the toggle is visible" and
/// "the resolve asks for it" can never disagree.
///
/// - **A subscription `Yes` only (I1).** `Unknown` fails closed exactly like `No`: an unknown
///   server is not assumed to hold a subscription it may not have, and with it hidden the app's
///   URLs are byte-identical to a build without the feature.
/// - **A known, capable carried track.** `canNormalizeLoudness` is the server's own per-stream
///   statement that it has the loudness analysis the DSP needs; absent = no.
/// - **No Dolby Vision on the base route (I7).** A declared DV direct play needs its payload's
///   `DolbyHdrInfo` node, which rides the direct play and would be lost in a remux; an unusable
///   base layer is never copied at all (`EncodeContract::no_video_copy`).
/// - **No subtitle on screen (I6).** M4: an enhanced remux never carries a text subtitle into the
///   progressive MKV, the server answers "unavailable" or re-encodes the video to burn it.
/// - **Not already refused** by this playback's server, and **Direct or Remux only (I5)**.
pub(super) fn enhancements_offered(f: &EnhancementFacts, target: RouteFamily) -> bool {
    use crate::server::serverinfo::Subscription;
    f.pass == Subscription::Yes
        && f.base.is_some_and(|b| {
            b.dv_decision.presentation.declared().is_none() && !b.dovi.base_layer_unusable()
        })
        && f.carried.is_some_and(|a| a.can_normalize_loudness)
        && !f.subtitle_shown
        && !f.refused
        && matches!(target, RouteFamily::Direct | RouteFamily::Remux)
}

/// The ONLY source of `EncodeContract::audio`: the viewer's preference where the enhancement is
/// offered, `NONE` everywhere else. Every contract that reaches the wire passes through here, so
/// a preference can never leak onto a route the predicate refused.
pub(super) fn desired_audio(
    pref: crate::playback::AudioEnhancements,
    offered: bool,
) -> crate::playback::AudioEnhancements {
    if offered {
        pref
    } else {
        crate::playback::AudioEnhancements::NONE
    }
}

/// **Why a plan leaves without a URL on purpose**, as a typed verdict rather than a sentence.
///
/// The server's own refusal is quoted verbatim ([`PlayVerdict::Server`]: server wrote it, in the
/// server's language, and it may be empty). Every other arm is the APP's policy decision, so it is
/// stored as a variant and worded only where it is read ([`PlayVerdict::text`]) — a stored sentence
/// would freeze one language into playback state that tests, logs and replays also read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PlayVerdict {
    /// `/decision`'s own sentence, quoted and never translated. `""` when it gave none.
    Server(String),
    /// Direct Play is Disabled, and this stream can only be played as the original.
    DirectPlayDisabled,
    /// Force Direct Play is on, and this is why the original cannot play.
    Forced(ForcedFailure),
}

/// The limitation a Force Direct Play verdict names. Each one carries the same recovery step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ForcedFailure {
    Video,
    /// A later audio-track pick needs conversion.
    AudioNeedsConversion,
}

impl PlayVerdict {
    /// The read-out's sentence: the server's verbatim, or the app's own from the catalog.
    pub(crate) fn text(&self) -> &str {
        use crate::i18n::msg;
        match self {
            Self::Server(sentence) => sentence,
            Self::DirectPlayDisabled => msg::widgets_verdict_direct_play_disabled(),
            Self::Forced(why) => match why {
                ForcedFailure::Video => msg::widgets_verdict_forced_video(),
                ForcedFailure::AudioNeedsConversion => msg::widgets_verdict_forced_audio_conversion(),
            },
        }
    }
}

/// Fresh opaque session id per playback. Reads the kernel UUID (the TV is Linux); falls
/// back to a ratingKey + monotonic-counter token if that read fails.
pub(super) fn new_sess(rk: &str) -> String {
    if let Ok(u) = std::fs::read_to_string("/proc/sys/kernel/random/uuid") {
        let t = u.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    use std::sync::atomic::{AtomicU64, Ordering};
    static CTR: AtomicU64 = AtomicU64::new(1);
    format!("butaca-{rk}-{}", CTR.fetch_add(1, Ordering::Relaxed))
}


/// The episode queued after the one now playing — everything the Up Next control draws AND
/// everything [`request_play`] needs to start it, so playing it costs no server round trip either.
///
/// It comes free with the `continuous=1` PlayQueue every playback already creates (see
/// [`crate::server::Client::create_play_queue`]); nothing here asks the server "what's next".
#[derive(Clone, Default)]
pub(crate) struct UpNext {
    pub(crate) rk: String,
    pub(crate) part: String,
    pub(crate) vcodec: String,
    pub(crate) acodec: String,
    pub(crate) show_title: String, // grandparentTitle
    pub(crate) ep_title: String,
    pub(crate) season: i64,
    pub(crate) index: i64,
    pub(crate) thumb: String,
    pub(crate) dur_ms: i64,
    pub(crate) resume_ms: i64,
}



/// Build the Up Next descriptor from Jellyfin's `GET /Shows/NextUp` answer (issues #41/#42) —
/// the episode the server says follows the one now playing, the shape the old lane got free
/// from its `continuous=1` PlayQueue. Episodes only, the same rule as
/// [`up_next_of`]: "up next" is a show idea.
fn up_next_from_dto(it: &crate::jellyfin::BaseItemDto) -> Option<UpNext> {
    let m = crate::jellyfin::movie_from_dto(it, crate::jellyfin::SERVER_ID, 0)?;
    if m.kind != 3 {
        return None;
    }
    Some(UpNext {
        rk: m.rk,
        part: m.part,
        vcodec: m.vcodec,
        acodec: m.acodec,
        show_title: m.show_title,
        ep_title: m.title,
        season: m.season_index as i64,
        index: m.ep_index as i64,
        thumb: m.thumb,
        // UpNext speaks milliseconds; the converter's dur_ns is ticks x 100
        dur_ms: m.dur_ns / 1_000_000,
        resume_ms: m.resume_ms,
    })
}

/// Ask the show for what follows the playing episode and project it, never offering the playing
/// item to itself (#490).
///
/// `NextUp` cannot answer this while the episode is unwatched: the server counts the in-progress
/// episode as that show's next up and returns it, so the overlay offered the episode that had
/// just ended. The successor is read from the show's own episode list starting AT the playing
/// item, which crosses the season boundary on its own. `NextUp` stays as the fallback for a
/// server that does not know `startItemId`, and [`pick_after`] anchors on the playing item, so a
/// server that ignores the parameter answers nothing rather than the wrong row.
fn jellyfin_up_next(
    c: &crate::jellyfin::JfClient,
    series_id: &str,
    playing_rk: &str,
) -> Option<UpNext> {
    c.episodes_from(series_id, playing_rk)
        .and_then(|r| pick_after(&r.items, playing_rk))
        .or_else(|| {
            c.next_up(series_id)
                .and_then(|r| pick_after(&r.items, playing_rk))
        })
}

/// The first episode AFTER `playing_rk` in a server-ordered window. The window must contain the
/// playing item: without it the answer did not start where it was asked to, and the row after it
/// is not the successor of anything.
///
/// A regular season never continues into the specials. The server orders season 0 first, so the
/// row after the last episode of, say, season 4 is a special that precedes the whole show —
/// offering it as "next" would be a leap backwards, not a continuation. Specials may still follow
/// specials.
fn pick_after(items: &[crate::jellyfin::BaseItemDto], playing_rk: &str) -> Option<UpNext> {
    let rows: Vec<UpNext> = items.iter().filter_map(up_next_from_dto).collect();
    let anchor = rows.iter().position(|u| u.rk == playing_rk)?;
    let playing_season = rows[anchor].season;
    rows.into_iter()
        .skip(anchor + 1)
        .find(|u| !(u.season == 0 && playing_season > 0))
}

/// Every piece of [`Session`] the resolve used to READ, captured on the main thread and passed by
/// value.
///
/// Making the worker WRITE-pure was not enough: it still cloned `machine_id` and `sess` — Strings
/// that `apply_plan` reassigns on every landing — so a superseded worker could clone a buffer as
/// it was being dropped (heap corruption on a device with no debugger), and read the two sids as
/// non-atomic i64s, which on armv7 is a tearable two-word load.
///
/// The `sid` is the same idea one step further out: it is not a static the worker could read, it is
/// a *function call* — `server::client_opt()` — which is worse, because `Send` cannot see a function
/// call and a worker that resolves its own server therefore compiles clean and passes every test.
/// It is captured here, at the request, and every server call the worker makes is `client_for(sid)`.

/// **The tracks the pre-playback window chose, carried into the resolve that starts the film**
/// (issue #367). Every other play leaves this out and the ladder picks as it always has.
///
/// `audio_sid` is a server stream id — Jellyfin's `Stream.id`, which this client mirrors from the
/// stream `Index` — so it names the same track the window drew. `sub_sid` has THREE states and they
/// are deliberately not collapsed: `-1` means "no pick, the ladder decides" (subtitles start off
/// unless the server or the series says otherwise), `0` means the viewer chose **Off** in the
/// window, and a positive id names the track to start with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct StartTracks {
    pub(crate) audio_sid: i64,
    pub(crate) sub_sid: i64,
}

impl StartTracks {
    /// Nothing was chosen: the ladder's own answer stands, exactly as before this type existed.
    pub(crate) const NONE: Self = Self {
        audio_sid: 0,
        sub_sid: -1,
    };

    /// The audio track the viewer named, if any.
    pub(crate) fn audio(&self) -> Option<i64> {
        (self.audio_sid > 0).then_some(self.audio_sid)
    }

    /// The subtitle answer the viewer gave: `Some(0)` is an explicit Off, `Some(id)` a track.
    pub(crate) fn subtitle(&self) -> Option<i64> {
        (self.sub_sid >= 0).then_some(self.sub_sid)
    }
}

impl Default for StartTracks {
    fn default() -> Self {
        Self::NONE
    }
}

#[derive(Clone, Default)]
pub(crate) struct ResolveEnv {
    /// WHICH SERVER this playback's item lives on — the scope for every server-local key the
    /// resolve then uses (`rk`, `Part.key`, `Stream.id`). Not "the current server" (see
    /// [`Session::cur_sid`]): captured on the main thread with everything else here, because the
    /// resolve worker must not read the current server itself.
    pub sid: ServerId,
    /// The pre-playback window's explicit track choice (issue #367), or [`StartTracks::NONE`].
    ///
    /// A field of its own rather than the `audio_sid`/`sub_sid` pair below: those two are the
    /// RETRY contract and mean "this item was already playing with these", while this is "this item
    /// has never played and the viewer picked before the picture". Collapsing them would make a
    /// retry inherit a window choice it never made, and the window inherit a retry's.
    pub start_tracks: StartTracks,
    pub audio_sid: i64,
    pub sub_sid: i64,
    /// A retry carries the viewer's explicit Off as well as a positive subtitle id.
    pub subtitle_override: Option<i64>,
    /// the loaded detail's streams when it IS this item — saves the worker a GET
    pub cached_item: Option<crate::metadata::PlayingItem>,
    /// The remote-selected Jellyfin source, retained for a retry after the prepared item is gone.
    pub media_source_id: Option<String>,
    /// The user's pick off the quality ladder, captured at the press like everything else here.
    /// The worker must not call [`quality`] itself for the reason this struct exists: it reads a
    /// process-global the main thread can move while the resolve is in flight.
    pub quality: Quality,
    /// Captured with the quality preference; never re-read by a worker.
    pub direct_play_mode: DirectPlayMode,
    /// The SOURCE's whole-stream bitrate in **kbps**, or `0` when nobody has measured it — the
    /// other half of what [`quality_policy`] needs, beside the frame size the playing-item store
    /// already carries.
    ///
    /// It comes off the LOADED DETAIL (`metadata::current().bitrate`, `Media[0]`) when that detail
    /// is this item, which is the ordinary path: a card's OK opens the detail page and Play is
    /// pressed there. **Playing straight from a shelf leaves it `0`**, and `0` fails closed (see
    /// [`crate::playback::Ceiling::admits`]) — so with a rung selected, such a play routes to the
    /// re-encode rather than guessing the file is small enough. Carrying the bitrate on
    /// `PlayingItem` instead would measure every path, and is named as the follow-up in this
    /// unit's PR: that store is `metadata.rs`'s, not this lane's.
    pub src_kbps: i64,
    /// Trailer sessions omit `continuous=1` so EOS cannot Up-Next into a sibling extra.
    pub omit_queue_continuous: bool,
    /// Hero preview. Skip the PlayQueue entirely, and refuse anything that is not a direct play.
    pub preview: bool,
    /// The viewer's audio-DSP preference (`player::audio_enhancements`), captured at the
    /// request like the quality: the worker must not read the atomic the main thread moves. Only
    /// ever reaches the wire through [`desired_audio`]. A preview and a start-failure retry
    /// capture `NONE` (`request_play_inner`).
    pub audio_enhancements: crate::playback::AudioEnhancements,
}


/// Does the loaded detail describe the leaf `rk` is about to play?
///
/// **Its own ratingKey, OR its on-deck episode's** — and the second half is not an optimisation.
/// A SHOW's `Detail.rk` is the show's key while the play `rk` is the EPISODE's, so an rk-only test
/// (which is all `cached_playing` needs, because it is fetching stream lists a show container does
/// not have) never matches on the commonest path in the app: press Play on a show page. With a
/// rung selected that put every episode in the library into the "unmeasured, fail closed" bucket
/// while [`playback_preview`] — which reads the same `Detail`'s numbers directly — still promised
/// Direct Play for it. Two answers to one question, which is the mismatch that preview exists to
/// prevent.
///
/// The show's technical fields ARE the on-deck episode's: the backend's own detail fetch backfills
/// them from exactly the leaf `playback_preview` answers for. An episode reached some OTHER way (a
/// season list, Up Next) still measures 0 and still fails closed — honest, and the residue that
/// `PlayingItem` carrying its own bitrate would close (`ResolveEnv::src_kbps`).
///
/// The SERVER half of the test is load-bearing on both arms: a ratingKey names an item only within
/// one server, so a bare-rk match against a colliding item on the other machine would hand the
/// ceiling the wrong file's bitrate.
pub(super) fn detail_describes(d: &crate::metadata::Detail, sid: ServerId, rk: &str) -> bool {
    crate::registry::same_item((d.sid, &d.rk), (sid, rk))
        || d.on_deck
            .as_ref()
            .is_some_and(|ep| crate::registry::same_item((d.sid, &ep.rk), (sid, rk)))
}


/// The source rate to judge against a ceiling, in kbps: **the VIDEO stream's own**, falling back
/// to the whole-file figure.
///
/// The distinction is the units the ceiling is spent in. `Ceiling::max_kbps` ships as
/// `maxVideoBitrate`, which bounds the VIDEO lane alone, while `Detail::bitrate` is `Media[0]`'s
/// whole-stream number — video plus every audio track. Comparing the second against the first
/// makes each rung bite about one AC-3 track early: a 7.9 Mbit/s video beside a 640 kbit/s track
/// measures 8.5 and loses direct play to the "1080p · 8 Mbps" rung, for an encode that would then
/// be capped at a rate its video already met.
///
/// `Detail::video` is the stream's own record and carries its own bitrate; it is `None` for a show
/// that never got an episode backfill and for an audio-only part, and server omits the field often
/// enough that the whole-file fallback has to stay. Falling back is the conservative direction,
/// which is the right one here — see [`crate::playback::Ceiling::admits`].
pub(super) fn source_kbps(d: &crate::metadata::Detail) -> i64 {
    match d.video.as_ref().map(|v| v.bitrate) {
        Some(b) if b > 0 => b,
        _ => d.bitrate,
    }
}

/// Rate the quality ceiling judges for this play. A trailer extra is a different file from the
/// loaded parent: using the movie's 4K figure (or 0, which [`crate::playback::Ceiling::admits`]
/// fails closed on) would force every non-Auto rung through the encoder.
pub(super) fn resolve_src_kbps(
    d: Option<&crate::metadata::Detail>,
    sid: ServerId,
    rk: &str,
) -> i64 {
    let Some(d) = d else {
        return 0;
    };
    if let Some(extra) = d
        .extras
        .iter()
        .find(|e| crate::registry::same_item((d.sid, e.rk.as_str()), (sid, rk)))
    {
        return extra.bitrate;
    }
    if detail_describes(d, sid, rk) {
        source_kbps(d)
    } else {
        0
    }
}


/// Everything `resolve` DECIDES, as owned data. No `static mut`, no `SHARED`, no ACB/Starfish —
/// so it is `Send` and the resolve can run on a worker. `apply_plan` (main thread) is the ONLY
/// code that installs it. Adding a field here is how you add a resolve output; writing a static
/// from the worker is how you reintroduce the races the audit found.
#[derive(Default)]
pub(crate) struct Plan {
    pub direct_play_mode: DirectPlayMode,
    /// The server this plan was resolved against — copied straight from [`ResolveEnv::sid`], so
    /// what `apply_plan` installs as `cur_sid` is the id the request captured and not a re-read of
    /// whatever became current while the worker ran. `UNSET` only on the default `Plan` a panicking
    /// resolve lands, which carries no URL either and so never starts an engine.
    pub sid: ServerId,
    /// The MediaSource id this plan PLAYS — the chosen version, after issue #453's version pick, and
    /// the id the server's own URLs are built for. Empty on a plan that never resolved one. Installed
    /// as [`crate::route::cur_media_source`]; the subtitle provider's AFTER read needs it, because
    /// one item's versions carry separate stream lists and therefore separate index spaces.
    pub part: String,
    pub url: String,
    pub tsession: String,
    pub sess: String,
    pub machine_id: String, // "" = leave the cached one alone
    pub vcodec: String,
    pub acodec: String,
    /// The SOURCE file's codecs, kept beside the ones above because on a transcode those are the
    /// server's OUTPUT. "hevc → h264" is the whole server-side transform, and it is invisible if
    /// only one half is recorded. Equal to `vcodec`/`acodec` for a direct play and for a remux.
    pub src_vcodec: String,
    pub src_acodec: String,
    pub fps: f64,
    /// The direct-played file's Dolby Vision layering, for the Load payload's `DolbyHdrInfo`
    /// node. Set on the DIRECT-PLAY branch only, beside `fps` and for the same reason: the
    /// transcode branch's payload describes the server's OUTPUT, which is not this file.
    pub dovi: crate::metadata::Dovi,
    /// The direct-play declaration resolved from one cached capability snapshot. Payload builds,
    /// reloads and recovery consume this stored answer; remux/transcode leave it at `NONE`.
    pub dv_decision: crate::metadata::DvDecision,
    /// Does the direct-played audio track carry Dolby Atmos, for the Load payload's
    /// `contents.immersive` node. Set on the DIRECT-PLAY branch only, for the same reason `dovi`
    /// is: it describes the FILE's own elementary stream.
    pub immersive: bool,
    /// The encode's flavor/delivery/ceiling/audio-DSP shape — see [`crate::playback::EncodeContract`].
    /// Was four independent fields (`remux`, `delivery`, `no_video_copy`, `ceiling`) until issue
    /// #266 needed a fifth that only ever means anything alongside `remux == true`; one value
    /// installed as [`Session::cur_contract`] is what lets a seek or a track switch rebuild the
    /// exact same query instead of four/five fields that could drift out of the coupling that
    /// matters (`no_video_copy` only under re-encode, `ceiling` only under re-encode, `audio` only
    /// under remux — see the field docs on `EncodeContract` itself).
    pub contract: crate::playback::EncodeContract,
    /// The audio track this plan carries, installed as `Session::cur_audio` (the one source of the
    /// timeline's `audioStreamID`). `CarriedAudio::from_stream` of the fetched stream the route
    /// names; [`CarriedAudio::named`] (id only, every fact unknown) when the route names an id
    /// whose stream was never read; `None` when it names no track (server default).
    pub audio: Option<CarriedAudio>,
    /// What the server did with the requested audio enhancement (`contract.audio`), installed as
    /// `Session::cur_enhancement`: `Off` unless an enhanced decision was asked for.
    pub(super) enhancement: super::decision::EnhancementOutcome,
    /// What this plan MEASURED the source at — `(kbps, w, h)`, any of them `0` for "nobody said".
    /// Carried so [`set_quality`] can re-ask [`quality_policy`] for the item already playing when
    /// the user picks a different rung, instead of guessing. See [`Session::cur_src`].
    pub src_measure: (i64, i64, i64),
    /// Whole-file wire rate used by Auto's runtime Original watchdog (video + audio).
    pub transport_kbps: i64,
    /// `video_direct_plays` for this source — see [`Session::cur_source_decodable`].
    ///
    /// **`bool::default()` is the wrong default and it is not a style point.** `false` is the
    /// claim "this television cannot decode the source", which the quality menu renders as a line
    /// of copy; `build_stream` has an exit that returns before the gate runs at all. So the
    /// initializer sets `true` explicitly and the gate overwrites it, which makes every exit carry
    /// something that was either measured or honestly absent.
    pub source_decodable: bool,
    /// This plan admitted Original specifically on a measured direct Remote link.
    pub auto_original_watched: bool,
    /// What the startup probe measured, kept so the live estimator can be SEEDED with it instead
    /// of starting from nothing — and so a later mode transition can hand the next worker the same
    /// evidence. `0` when this plan never probed (Local, Relay, a fixed rung, or Original).
    pub auto_prior_kbps: u32,
    /// Bootstrap's already-decided HLS contingency, retained even when the immediate route is
    /// Original. See [`Session::auto_bootstrap_rung`].
    pub auto_bootstrap_rung: Option<crate::abr::Rung>,
    /// A measured Remote can begin on HLS and later recover. Preserve the exact no-video-encode
    /// source declaration even when this plan's immediate output is H264/AAC HLS.
    pub(super) auto_original: Option<AutoOriginalCandidate>,
    /// demuxer stream ordinal to feed (direct-play, non-default track). None = leave as-is.
    pub feed_audio_ordinal: Option<i32>,
    /// the subtitle selected for this part or by the show preference (0 = none/off), so the
    /// menu checkmark and the timeline report agree with what is on screen — and a later
    /// transcode of this item burns the subtitle the user was already watching.
    pub sub_sid: i64,
    /// client-renderer ordinal for that subtitle (`metadata::sub_render_ordinal`). None = subs off.
    pub sub_render_ordinal: Option<i32>,
    /// The controller explicitly selected Off. This blocks the server sidecar default on landing.
    pub subtitle_explicit_off: bool,
    /// The subtitle-language preference this play resolved under — the SHOW's own pref if it set
    /// one, else the ACCOUNT's — as a BCP-47 code, for the Subtitles menu's "yours" grouping
    /// (`metadata::sub_layout::sub_sections`). `ui/` sees only this code, never an account type.
    pub sub_pref_lang: Option<String>,
    /// the playing item's track store, fetched off-thread and installed by apply_plan
    pub playing: Option<crate::metadata::PlayingItem>,
    /// The server's PRE-FLIGHT refusal (see [`refusal`]), when `/decision` said it can neither
    /// direct play nor convert this item. A plan carrying one has an EMPTY `url` by construction —
    /// that is how it fails, on the same path as every other unresolvable plan — and the sentence
    /// rides along so the read-out can quote the server instead of guessing. `None` on every other
    /// plan, including one that simply failed to reach the server.
    pub verdict: Option<PlayVerdict>,
    /// Why the PlaybackInfo request itself had nothing to answer with — distinct from `verdict`,
    /// which is the server ANSWERING with a refusal. `Some` only on the transcode branch's own
    /// request, and only when `verdict` is `None` and `url` is empty by the same construction.
    /// `apply_plan` carries it onto the session so the failure read-out can name an HTTP status
    /// instead of the generic "something went wrong" every url-less plan used to show.
    pub no_answer: Option<crate::jellyfin::client::PlaybackInfoFailure>,
    /// the episode queued after this one, straight off the `continuous=1` PlayQueue
    pub up_next: Option<UpNext>,
}


/// Pick the stream URL for an item: direct-play only what the pipeline decodes natively (H264/
/// HEVC + a direct-playable audio track); else ask the server to remux or transcode into
/// progressive MKV. On the transcode path this also runs the /decision handshake.
///
/// PURE: runs on the resolve worker. It must neither WRITE nor READ any `static mut` — every
/// input arrives in `ResolveEnv`, every output leaves in `Plan`, and `apply_plan` installs both
/// on the main thread. Write-purity alone is not enough: `apply_plan` reassigns the `machine_id`
/// and `sess` Strings, so a still-running superseded worker reading them is a use-after-free.
///
/// **And it must not ask which server is current.** `server::client_opt()` / `server::current_server()`
/// are not statics, they are calls, so nothing in the type system stops a worker making one — but
/// the answer is "whatever the user is looking at NOW", which for an item from a shared source is
/// the wrong authority for every id in this function. The server arrives in `env.sid` and the only
/// client here is `client_for` of it.
impl Plan {
    /// The direct-play branch's Dolby Vision facts, set TOGETHER. `dovi` alone is only the
    /// layering; the Load payload's `DolbyHdrInfo` node is driven by `dv_decision`
    /// (`route::stream_dv_presentation`). The Jellyfin builder used to set `dovi` and leave
    /// `dv_decision` at its `NONE` default, so no direct-played file was ever declared to the
    /// panel and every Dolby Vision title played as its base layer.
    pub(super) fn set_direct_dv(
        &mut self,
        dovi: crate::metadata::Dovi,
        decision: crate::metadata::DvDecision,
    ) {
        self.dovi = dovi;
        self.dv_decision = decision;
    }
}

/// The declaration for a direct-played file, from one read of the cached platform answer —
/// exactly what [`crate::metadata::Dovi::presentation_now`] computes, with the capability it used
/// kept beside it so reloads and recovery replay this answer instead of re-deciding.
pub(super) fn direct_play_dv_decision(
    dovi: &crate::metadata::Dovi,
    video_is_hevc: bool,
) -> crate::metadata::DvDecision {
    let capability = crate::webos::caps::capability();
    crate::metadata::DvDecision {
        capability,
        presentation: dovi.presentation(!crate::metadata::dv_withheld(), capability, video_is_hevc),
    }
}

pub(super) fn build_stream(rk: &str, part: &str, vcodec: &str, acodec: &str, env: &ResolveEnv) -> Plan {
    // The part id is derived from THIS call's `part`, before anything else runs, and published
    // here rather than by the caller after we return. It used to be written by play_movie /
    // play_episode *after* build_stream finished, so `put_selection` — which runs inside this
    // function — read the PREVIOUS item's part (or 0, and silently skipped, on the first play
    // of the process). Every non-MKV item takes the remux branch, so that mis-targeted PUT
    // failed to suppress a server-default subtitle and burned it into the transcode.
    // The arguments ARE the source codecs, whatever this function goes on to choose — captured
    // once, here, so no later branch has to remember to.
    let mut plan = Plan {
        // carried through every exit below, the failing ones included: a plan without a server is
        // a plan `apply_plan` cannot install an honest `cur_sid` from.
        sid: env.sid,
        direct_play_mode: env.direct_play_mode,
        src_vcodec: vcodec.to_string(),
        src_acodec: acodec.to_string(),
        // **`bool::default()` is `false` and `false` here is a CLAIM** — "this television cannot
        // decode the source" — which the quality menu turns into a line of copy. The exit two lines
        // below returns this plan without ever reaching the gate, so an unresolvable playback would
        // assert something nobody looked at. Every exit therefore carries `true` ("nobody has said
        // otherwise") until the gate says otherwise.
        source_decodable: true,
        ..Default::default()
    };
    if env.direct_play_mode == DirectPlayMode::Disabled && rk.is_empty() {
        plan.verdict = Some(PlayVerdict::DirectPlayDisabled);
        return plan;
    }
    // Jellyfin is the only backend: it resolves its own route (no PlayQueue, no MDE decision,
    // a GUID MediaSource instead of a numeric Part id). Same Plan shape out, so everything from
    // apply_plan down cannot tell the two apart. Any other slot leaves with the plan it has.
    if env.sid != crate::jellyfin::SERVER_ID {
        return plan;
    }
    build_stream_jellyfin(rk, part, vcodec, acodec, env)
}



/// **The Load declares the codec of the bytes the demuxer will actually feed** — the rule upstream
/// plx-native states in `62354d903`, whose failure is worth carrying: a server that reports a track
/// as `eac3` over a file whose bytes are AAC (a remux of a different codec) made the app declare
/// `eac3`, the audio ES was configured for the wrong decoder, and with audioSync the video sink
/// slaved to a dead audio clock and **stalled**. A picture that stops on one title, with no error.
///
/// * **A pick** (`aidx >= 0`): the demuxer is told to feed THAT stream, so the codec to declare is
///   that track's.
/// * **No pick** (`aidx < 0`): the file's own DEFAULT is fed, and its ground truth is the media's
///   `src_acodec` — not any track the server lists, which can describe the source rather than the
///   bytes.
///
/// On this backend the no-pick branch cannot be reached today: a direct play requires a decodable
/// audio pick ([`directplay`]'s gate includes `audio_sel.is_some()`), and anything else is a
/// transcode, whose declaration is the profile's pinned `aac` ([`build_stream_jellyfin`]). The
/// fallback is written down anyway, because it is the branch that is WRONG if that gate ever
/// widens, and a wrong declaration here is a stalled picture rather than a cosmetic error.
pub(super) fn audio_declaration(aidx: i32, picked: &str, src_acodec: &str) -> String {
    if aidx >= 0 {
        picked.to_string()
    } else {
        src_acodec.to_string()
    }
}

/// The language preferences an audio pick honours: the SHOW's `audioLanguage` (its
/// Advanced dialog, #160). There is deliberately no built-in language: one used to sit here as a
/// hard-coded English, and it opened a French user's French-default MKVs in English whenever an
/// English track existed (#202). The account rung (the active profile's
/// `defaultAudioLanguage`, #203) went with the account service.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct AudioLangPrefs<'a> {
    /// `audioLanguage`, e.g. `"hu-HU"`. `""` / `"-1"` mean "Account default", i.e. unset here.
    pub show: Option<&'a str>,
}

impl<'a> AudioLangPrefs<'a> {
    /// The preferences in precedence order, the unset ones dropped.
    fn in_order(self) -> impl Iterator<Item = &'a str> {
        self.show
            .into_iter()
            .map(str::trim)
            .filter(|l| !l.is_empty() && *l != "-1")
    }
}

/// One thing an audio pick may honour. [`audio_intents`] ranks them — THE precedence, decided
/// once, here, for every path that names an audio track: the direct-play pick
/// ([`pick_dp_audio_pref`]) and the remux / re-encode pick ([`encode_audio_id`]) each walk that
/// same ranking and take the first entry they can carry, so the two cannot rank the same inputs
/// differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AudioIntent<'a> {
    /// Server's selection (`Stream.selected` on a stream that is NOT the file's `default`). It may be
    /// a manual pick OR server's automatic account-language pick; the wire cannot distinguish them.
    Selection(usize),
    /// A language preference the item has a track in.
    Language(&'a str),
    /// Nothing to honour: the file's own default track, then any direct-playable one.
    FileDefault,
}

/// Order: the server's per-part selection > the language preferences in [`AudioLangPrefs`] order (a
/// preference with no track in it is left out) > the file's default. A path that cannot carry an
/// entry moves on to the NEXT one — a French DTS pick with no direct-playable French sibling
/// falls to the show's language before the file's default, not straight to the default.
///
/// A selection must differ from the file's `default` flag, because the server reports a selected
/// AUDIO stream on essentially every part. Live measurement also showed it applying the requesting
/// profile's `defaultAudioLanguage` to `Stream.selected`: that auto-choice and a manual choice were
/// indistinguishable, so a selected non-default stream deliberately outranks the show preference.
/// A selected stream that is ALSO the file default carries no extra intent and resolves through
/// [`AudioIntent::FileDefault`] unless a more specific readable preference points elsewhere.
///
/// A server selection ranks first whatever its codec: the paths differ only in how they CARRY it
/// (direct play takes a direct-playable sibling in its language, a re-encode encodes the track). A
/// preference below it therefore never wins just because the pick is a DTS.
fn audio_intents<'a>(tracks: &[crate::metadata::Stream], prefs: AudioLangPrefs<'a>) -> Vec<AudioIntent<'a>> {
    let selection = tracks.iter().position(|s| s.selected && !s.default)
        .map(AudioIntent::Selection);
    let langs = prefs
        .in_order()
        .filter(|l| tracks.iter().any(|s| lang_matches(l, &s.lang_code)))
        .map(AudioIntent::Language);
    selection.into_iter().chain(langs).chain(std::iter::once(AudioIntent::FileDefault)).collect()
}


/// Pick the audio track to DIRECT-PLAY from the playing item's track store
/// (metadata::playing(), loaded by build_stream), returning (list_idx, codec, stream_id):
/// list_idx -1 = codec-default (demuxer matches by payload codec — only when the track list is
/// unavailable), else the index into `playing().audio`, with that track's wire stream id so the
/// timeline can report the truth. [`audio_intents`] ranks what to honour; this takes the first
/// entry it can carry:
///   - [`AudioIntent::Selection`]: that track when it is direct-playable, else a direct-playable track
///     in ITS language (an unsupported English DTS pick plays as the English AC3 beside it, not
///     as the default dub) — the Load payload uses THAT track's codec so there is no mismatch;
///   - [`AudioIntent::Language`]: the first direct-playable track in it;
///   - [`AudioIntent::FileDefault`]: the file's flagged default track if its codec
///     is direct-playable — by EXPLICIT index (matching by codec alone fed the first same-codec
///     stream, not the flagged default, when another track of that codec preceded it);
///   - then any other direct-playable track (TrueHD/DTS-default item with an AC3 sibling —
///     smart-DP).
/// None when NO audio track is direct-playable (→ transcode).
///
/// An intent this path cannot carry falls through to the default rather than forcing a transcode
/// to obey it, which would drop the whole smart-direct-play class (a TrueHD/DTS pick with an AC3
/// sibling) onto the server's video-downscaling encoder for one audio track.
///
/// PURE: takes the playing item's audio tracks explicitly instead of reaching into
/// `metadata::playing()`. That matters twice over. (a) `playing()` (via `MetadataView`) hands out
/// a `&'a PlayingItem` whose `Vec`s `ui/track_menu.rs` and `ui/info_panel.rs` hold slices into
/// during playback — a worker replacing the store would drop those out from under the draw path,
/// so the resolve must never touch it. (b) Being pure makes the selection ladder host-testable,
/// which it has never been; see the tests at the foot of this file.
#[cfg(test)]
pub(super) fn pick_dp_audio(
    tracks: &[crate::metadata::Stream],
    default_acodec: &str,
) -> Option<(i32, String, i64)> {
    pick_dp_audio_pref(tracks, default_acodec, AudioLangPrefs::default())
}

/// [`pick_dp_audio`] with the item's language preferences. The SHOW's setting mattered
/// first: it lives on the SHOW, an episode's part carries nothing of it, and when the preferred
/// dub is the file's default flag the server's selection cannot tell it from no choice — so a
/// series set to Hungarian opened in English (#160).
pub(super) fn pick_dp_audio_pref(
    tracks: &[crate::metadata::Stream],
    default_acodec: &str,
    prefs: AudioLangPrefs<'_>,
) -> Option<(i32, String, i64)> {
    pick_dp_audio_mode(tracks, default_acodec, prefs, DirectPlayMode::Auto)
}

/// The audio track a series was last watched with, in the picker's own vocabulary.
///
/// The language tag outranks the index because stream ids belong to the FILE: a remux or the next
/// season renumbers them, and only the tag survives that. The remembered track still has to
/// direct-play, or remembering it would quietly force a transcode nobody asked for.
fn remembered_audio(
    tracks: &[crate::metadata::Stream],
    memory: &crate::server::session::SeriesTracks,
) -> Option<(i32, String, i64)> {
    let hit = tracks
        .iter()
        .position(|a| !memory.audio_lang.is_empty() && lang_matches(&memory.audio_lang, &a.lang_code))
        .or_else(|| tracks.iter().position(|a| a.id == memory.audio_index))?;
    let track = &tracks[hit];
    audio_direct_plays(DirectPlayMode::Auto, &track.codec, track.channels)
        .then(|| (hit as i32, track.codec.to_lowercase(), track.id))
}

/// The subtitle track a series was last watched with. The same tag-then-index rule as
/// [`remembered_audio`], and the same usability rule as [`pick_dp_subtitle`]: an id the menu
/// cannot name is not a subtitle worth turning on.
fn remembered_subtitle(
    subs: &[crate::metadata::Stream],
    memory: &crate::server::session::SeriesTracks,
) -> Option<(i64, i32)> {
    let hit = subs
        .iter()
        .position(|s| !s.external && !memory.sub_lang.is_empty() && lang_matches(&memory.sub_lang, &s.lang_code))
        .or_else(|| subs.iter().position(|s| !s.external && s.id == memory.sub_index))?;
    let ord = crate::metadata::sub_render_ordinal(subs, hit);
    if ord < 0 || subs[hit].id <= 0 || !embedded_subtitle_renderable(&subs[hit].codec) {
        return None;
    }
    Some((subs[hit].id, ord))
}

/// Did the viewer say no to subtitles, in the window before playback or the last time they watched
/// this show? Off is a choice as much as a language is, so neither the server's embedded pick nor
/// the sidecar `apply_plan` restores gets to bring them back.
pub(super) fn starts_without_subtitles(
    start: StartTracks, remembered: Option<&crate::server::session::SeriesTracks>,
) -> bool {
    match start.subtitle() {
        Some(sid) => sid == 0,
        None => remembered.is_some_and(|m| m.sub_index == 0 && m.sub_lang.is_empty()),
    }
}

/// The subtitle the pre-playback window chose, as `(stream id, render ordinal)` — or `None` for an
/// explicit Off and for a pick the client renderer cannot draw (a sidecar: it has no container
/// ordinal, and a transcode is the only way to show it).
///
/// The window offers the same tracks this can carry, so the `None` arm is the Off answer rather
/// than a silent substitution: starting a different subtitle than the one named would be worse than
/// starting none.
fn chosen_subtitle(subs: &[crate::metadata::Stream], sid: i64) -> Option<(i64, i32)> {
    if sid <= 0 {
        return None;
    }
    let i = subs.iter().position(|s| s.id == sid && !s.external)?;
    let ord = crate::metadata::sub_render_ordinal(subs, i);
    if ord < 0 || !embedded_subtitle_renderable(&subs[i].codec) {
        return None;
    }
    Some((subs[i].id, ord))
}

pub(crate) fn playback_info_subtitle_index(tracks: StartTracks) -> Option<i32> {
    tracks.subtitle().map(|sid| crate::metadata::stream_index_of(sid).unwrap_or(-1))
}

pub(crate) fn requested_subtitle_requires_transcode(
    subs: &[crate::metadata::Stream],
    tracks: StartTracks,
) -> bool {
    match tracks.subtitle() {
        Some(sid) if sid > 0 => chosen_subtitle(subs, sid).is_none(),
        _ => false,
    }
}

pub(super) fn audio_direct_plays(mode: DirectPlayMode, codec: &str, channels: i64) -> bool {
    if mode == DirectPlayMode::Forced {
        crate::devcaps::DP_AUDIO_CODECS.split(',').any(|c| c.eq_ignore_ascii_case(codec))
    } else {
        crate::devcaps::is_dp_audio_track(codec, channels)
    }
}

fn pick_dp_audio_mode(
    tracks: &[crate::metadata::Stream], default_acodec: &str,
    prefs: AudioLangPrefs<'_>, mode: DirectPlayMode,
) -> Option<(i32, String, i64)> {
    pick_dp_audio_eligible(tracks, default_acodec, prefs,
        |codec, channels| audio_direct_plays(mode, codec, channels))
}

fn pick_dp_audio_eligible(
    tracks: &[crate::metadata::Stream], default_acodec: &str, prefs: AudioLangPrefs<'_>,
    eligible: impl Fn(&str, i64) -> bool,
) -> Option<(i32, String, i64)> {
    let dp = |codec: &str| eligible(codec, 0);
    if tracks.is_empty() {
        // no track info — fall back to the codec-default (or transcode if that isn't DP)
        return if dp(default_acodec) {
            Some((-1, default_acodec.to_string(), 0))
        } else {
            None
        };
    }
    let pick = |i: usize| (i as i32, tracks[i].codec.to_lowercase(), tracks[i].id);
    let dp_at = |s: &crate::metadata::Stream| eligible(&s.codec, s.channels);
    let honoured = audio_intents(tracks, prefs).into_iter().find_map(|intent| match intent {
        AudioIntent::Selection(i) if dp_at(&tracks[i]) => Some(i),
        AudioIntent::Selection(i) => tracks
            .iter()
            .position(|s| dp_at(s) && lang_matches(&tracks[i].lang_code, &s.lang_code)),
        AudioIntent::Language(l) => tracks
            .iter()
            .position(|s| dp_at(s) && lang_matches(l, &s.lang_code)),
        // the file's flagged default track, if direct-playable (explicit index)
        AudioIntent::FileDefault => tracks.iter().position(|s| s.default && dp_at(s)),
    });
    if let Some(i) = honoured {
        return Some(pick(i));
    }
    if !tracks.iter().any(|s| s.default) {
        // Once server supplied tracks, their concrete channel count outranks the codec-only
        // Media default. Never erase a known 8-channel refusal by rechecking it as unknown/0.
        if let Some(i) = tracks.iter().position(|s| s.codec.eq_ignore_ascii_case(default_acodec) && dp_at(s)) {
            return Some(pick(i));
        }
    }
    // any direct-playable track (smart direct-play over a non-DP default)
    tracks.iter().position(dp_at).map(pick)
}


/// Subtitle codecs the client Original-renders (`ff.rs` / the track menu) and a selected track
/// may therefore be advertised with. This was `server::is_dp_subtitle` (the `subtitleCodec=` list
/// on the direct-play profile and the gate on MDE's `subtitleStreamID`), both gone with the wire
/// layer, but the RENDER half of the list is still what decides
/// whether an embedded pick can be drawn instead of triggering a burn. Spellings are the FFmpeg/
/// Stream.codec aliases tracks arrive as (`movtext` as in Roku; `dvd` beside `vobsub` /
/// `dvd_subtitle`; `pgssub`, which is the spelling Jellyfin 12 actually sends for a PGS
/// track — measured on the house library, 2731 of them). Obscure `ff.rs` Plain aliases (`vplayer`, `jacosub`, ...) stay off this list
/// on purpose — unknown selected codecs take the client-render fallback below rather than a
/// full re-encode.
const DP_SUBTITLE_CODECS: &str = "srt,subrip,ass,ssa,mov_text,movtext,webvtt,text,pgs,pgssub,hdmv_pgs_subtitle,vobsub,dvd,dvd_subtitle,dvdsub,dvb_subtitle,dvbsub";

pub(crate) fn is_dp_subtitle(codec: &str) -> bool {
    let codec = codec.to_ascii_lowercase();
    DP_SUBTITLE_CODECS.split(',').any(|c| c == codec)
}

/// Whether the client can render this embedded subtitle codec.
fn embedded_subtitle_renderable(codec: &str) -> bool {
    // Advertised bitmap/ASS/text codecs plus ff::sub_kind's raw UTF-8 packet formats.
    is_dp_subtitle(codec) || matches!(codec,
        "vplayer" | "pjs" | "jacosub" | "microdvd" | "sami" | "realtext" |
        "subviewer" | "subviewer1" | "stl" | "mpl2")
}

/// The subtitle to turn ON at the start of a DIRECT-PLAY, from the server's own per-part
/// selection — returning (stream id, embedded-subtitle ordinal for the client renderer), or
/// None to start with subtitles off (the shipped behaviour when the server has no selection).
///
/// This is the read-back half of `put_selection`: we have always written the user's pick to
/// `/library/parts/…` and never consulted the one already there, so a subtitle enabled from
/// another client was dropped on the floor at every play. The ordinal is
/// `metadata::sub_render_ordinal`, i.e. the SAME identifier space the track menu commits and the
/// demuxer enumerates (embedded streams only, sorted on the server's `Stream.index`) not a list
/// position.
///
/// Unlike the audio rung this carries no "is it a real pick?" gate, because subtitles do have a
/// "nothing selected" state and use it: probed against the live server, parts carrying a
/// `default`-flagged subtitle come back with no selection at all, so a selection is a choice even
/// when it lands on the container default. The case that would blur it is an ACCOUNT-level
/// subtitle mode (always-show / auto-select forced), which makes the server select a stream nobody
/// picked on this part — subtitles would then come up on every direct play of a foreign-audio
/// item. That is self-correcting (turning them off PUTs `subtitleStreamID=0`, which is a real
/// per-part override) and it is arguably the account setting working, but if it ever needs
/// suppressing, the gate belongs here — not on the flag itself.
///
/// Two deliberate limits of this embedded-track selection:
///   - an EXTERNAL (sidecar) selection returns None because it has no container ordinal.
///     Renderable text sidecars are restored separately by `apply_plan`; image sidecars
///     still require a server burn.
///   - this is the direct-play path only. The transcode path keeps PUTting `subtitleStreamID=0`
///     (subs off) as before: honouring a selection there means a server-side BURN, i.e. a
///     re-encode carrying a picture-quality cost, which is a trade to put behind the settings
///     surface explicitly rather than to make silently at every play. Once a
///     direct-played item DOES go to the transcoder mid-session (an unsupported DTS/TrueHD audio pick), the
///     seeded `cur_sub_sid` rides along, so the subtitle already on screen keeps burning. Note the
///     read-back is therefore ONE-WAY on that path: an item that starts as a transcode still PUTs
///     `subtitleStreamID=0`, which not only suppresses the burn but CLEARS the server's selection
///     for everyone. That predates this change; honouring it instead is the same burn decision.
pub(super) fn pick_dp_subtitle(subs: &[crate::metadata::Stream]) -> Option<(i64, i32)> {
    let i = subs.iter().position(|s| s.selected && !s.external)?;
    let ord = crate::metadata::sub_render_ordinal(subs, i);
    // Both halves must be usable or neither is: the id is what the menu checkmark and the
    // timeline report key on, so rendering a stream we cannot NAME would show a subtitle while
    // the menu says Off. (`ord < 0` is unreachable through the `!external` filter above — it is
    // kept so a change on either side degrades to "off" instead of feeding the renderer a -1.)
    if ord < 0 || subs[i].id <= 0 || !embedded_subtitle_renderable(&subs[i].codec) {
        return None;
    }
    Some((subs[i].id, ord))
}

fn pick_dp_subtitle_account(
    subs: &[crate::metadata::Stream], prefs: &crate::media::ShowLangPrefs,
    audio_lang: &str,
) -> Option<(i64, i32)> {
    if let Some(pick) = pick_dp_subtitle(subs) {
        return Some(pick);
    }
    if subs.iter().any(|s| s.selected) {
        return None;
    }
    let mode = i64::from(prefs.subtitle_mode);
    let lang = prefs.subtitle.as_deref()?;
    let want = match mode {
        2 => true,
        1 => !audio_lang.is_empty() && !lang_matches(lang, audio_lang),
        _ => false,
    };
    if !want {
        return None;
    }
    let embedded = |i: usize| {
        let ord = crate::metadata::sub_render_ordinal(subs, i);
        (ord >= 0 && subs[i].id > 0).then_some((subs[i].id, ord))
    };
    let tiers: [&dyn Fn(&crate::metadata::Stream) -> bool; 2] = [
        &|s| !s.sdh,
        &|_| true,
    ];
    tiers.iter().find_map(|tier| {
        (0..subs.len())
            .filter(|&i| !subs[i].external && embedded_subtitle_renderable(&subs[i].codec)
                && lang_matches(lang, &subs[i].lang_code)
                && tier(&subs[i]))
            .find_map(embedded)
    })
}

/// Software feed formats and Dolby Vision declaration support, independent of device limits.
pub(super) fn video_feed_supported(vcodec: &str, dv: crate::metadata::DvPresentation) -> bool {
    matches!(vcodec, "h264" | "hevc") && dv.refusal().is_none()
}

pub(super) fn direct_play_policy(mode: DirectPlayMode, policy: crate::playback::LinkPolicy) -> crate::playback::LinkPolicy {
    match mode {
        DirectPlayMode::Auto => policy,
        DirectPlayMode::Forced => crate::playback::LinkPolicy { direct_play: true, remux: false },
        DirectPlayMode::Disabled => crate::playback::LinkPolicy { direct_play: false, remux: policy.remux },
    }
}

/// PURE: the local direct-play VIDEO test — the codec, the source's stated frame size and its
/// Dolby Vision layering must ALL clear what this device and this pipeline can actually show.
///
/// The codec half: h264 unconditionally (every webOS SoC decodes it), hevc only when the table
/// lists the decoder — anything else the pipeline cannot feed at all. The resolution half is the
/// local agreement with the profile's `*`-scoped `video.width`/`video.height` limitation: the
/// profile makes server transcode a 4K source down for a 1080p-bounded SoC, but when `/decision` is
/// unreachable the fallback never asks server, so without this test a 4K file with one
/// direct-playable audio track was fed verbatim to a decoder whose table says 1920x1088 — the
/// wrong-side failure devcaps' own doc names (issue #22's over-claim class), invisible on the
/// dev TV, whose bound is 4096x2176.
///
/// **The Dolby Vision half is the same shape of bug, found the same way, and it is NOT about the
/// decoder.** Every profile's base layer is ordinary HEVC and every one of them decodes here — so
/// a codec-name gate cannot see the difference, which is exactly why this one is needed. What
/// differs is whether the base layer MEANS anything on its own: Profile 8.1's does (it is HDR10,
/// and dropping the RPU costs only the dynamic metadata), Profile 5's does not (single-layer
/// IPT-PQ, no fallback — it decodes cleanly and displays in visibly wrong colours), and Profile
/// 7's is only half the picture.
///
/// **That half arrives here already DECIDED**, as a [`DvPresentation`] rather than as the raw
/// record, and that is the point: the same value the caller passes here is the value the Load
/// payload reads for its `DolbyHdrInfo` node. A stream we DECLARE is one the pipeline puts in
/// Dolby Vision mode, so Profile 5 direct-plays correctly and this gate must let it through; a
/// stream we do not declare falls back to `Dovi::base_layer_unusable`, the pre-declaration rule,
/// which carries the never-convict-on-silence reasoning. Taking the decision as an argument is
/// what makes "the gate and the payload can never disagree" checkable in one place —
/// [`Dovi::presentation`] — instead of being a coincidence between two functions.
///
/// **Refusing here is only half the work, and the other half is not in this function.** A refusal
/// sends the item down the transcode branch — but that branch's query grants server `directStream=1`,
/// permission to COPY the video rather than encode it, and the server takes it whenever the source
/// fits the caps: resolution, bitrate, and the profile's own limitation axes. None of those can say
/// "Dolby Vision", so a refused Profile 5 came back `Part.decision=transcode` with the video's own
/// decision `copy` — the same bitstream, the same wrong colours, one container down. `build_stream`
/// therefore also sets [`crate::playback::EncodeContract::no_video_copy`], off `base_layer_unusable` and
/// never off this gate: a COPY carries no declaration, so it stays wrong even for a profile we are
/// happy to direct-play. That was measured against a real server rather than read from a spec: it
/// answered with a copy decision and the bitstream unchanged. A server that cannot encode the
/// result is then allowed to say so —
/// this the server answers general code 2000, *"File is unplayable. DoVi (Profile 5) color space is not
/// supported."*, which [`DvPresentation::Refuse`] turns into the player's read-out. A read-out that
/// names the reason is the honest end of that road; a picture in the wrong colours is not.
///
/// Unknown dimensions (0) PASS: server omitting a Media attribute is not evidence of 4K, and
/// failing open is yesterday's behavior for every file the server never measured — the same
/// misread-degrades-to-assumed rule `devcaps::parse` applies, and `Dovi` applies it too.
pub(super) fn video_direct_plays(
    vcodec: &str,
    src_w: i64,
    src_h: i64,
    dv: crate::metadata::DvPresentation,
    caps: &crate::devcaps::Caps,
) -> bool {
    let codec_ok = vcodec == "h264" || (vcodec == "hevc" && caps.hevc);
    let (bw, bh) = caps.hevc_max;
    codec_ok && src_w <= bw as i64 && src_h <= bh as i64 && dv.refusal().is_none()
}


/// The detail page's "how this plays" answer, BEFORE anything is played — the same FOUR gates
/// `build_stream` will apply (codec+resolution via [`video_direct_plays`], container via
/// [`part_is_streamable`], one direct-playable audio track, and the user's quality ceiling via
/// [`quality_policy`] — applied last and able only to downgrade), asked of the loaded `Detail`.
/// The ceiling is the one a reader debugging "why does this ordinary h264/AC-3 MKV say Converts"
/// will not think of, which is why it is named in the list rather than left to the code.
/// An approximation by design: the real decision can still consult the server (`server_decision`
/// when no DP audio track is found), so this leans the same way that fallback usually lands.
/// It exists for `Details Screen.dc.html`'s facts row and must stay a READ-ONLY preview —
/// nothing in the playback path may branch on it (the path re-derives for itself).
///
/// **THREE answers, not two, and the third is the one a two-valued preview got wrong.** "The
/// server has to do something" and "the server has to re-encode the picture" are different facts
/// (`is_remux`'s doc says so for the LIVE session; this is the same distinction before Play), and
/// the UI hangs a subscription claim on the difference: hardware conversion and HDR tone mapping
/// are both properties of an ENCODE, so naming either one for a stream where no encoder runs points
/// the user at a purchase that would fix nothing — `player::error_shape`'s own rule, and the
/// polarity issue #22 is about.
#[derive(PartialEq, Clone, Copy, Debug)]
pub(crate) enum Preview {
    DirectPlay,
    /// Container-only REMUX, the old wire's "Direct Stream". The video (and usually the audio) is
    /// COPIED into progressive MKV because the container is not one the demuxer streams, or
    /// because no audio track direct-plays; the pixels arrive untouched, 4K and HDR10 intact.
    /// `build_stream` spells this exact case `plan.contract.remux = video_dp` on the transcode
    /// branch.
    Remux,
    /// A real re-encode: the server decodes and re-encodes the video.
    Converts,
}

/// [`playback_preview`]'s pure core — the three-way answer from the fields it actually needs, so
/// a caller holding an EPISODE's file and a show's stream list can ask the same question.
pub(crate) fn playback_preview_of(
    part: &str,
    vcodec: &str,
    width: i64,
    height: i64,
    dv: crate::metadata::DvPresentation,
    audio_streams: &[crate::metadata::Stream],
) -> Option<Preview> {
    if part.is_empty() {
        return None; // nothing playable loaded (a show still resolving its episode)
    }
    let video = video_direct_plays(vcodec, width, height, dv, crate::devcaps::caps());
    let audio = audio_streams
        .iter()
        .any(|a| crate::devcaps::is_dp_audio_track(&a.codec, a.channels));
    // Mirrors `build_stream`'s own ladder: the video gate decides whether an ENCODER runs at all,
    // and only once it has passed do the container and the audio decide between pulling the file
    // ourselves and asking the server to repackage it.
    Some(if !video {
        Preview::Converts
    } else if part_is_streamable(part) && audio {
        Preview::DirectPlay
    } else {
        Preview::Remux
    })
}


/// True when the part's container is one the buffer-feed demuxer streams over HTTP: MKV, or
/// MP4/M4V since the AVIO became seekable (see the `streamable` note at the decision site — the
/// old mkv-only gate was measured obsolete on-device 2026-08-11). Other containers (mov/avi/…)
/// are sent to the server for a container remux instead of direct-play. Matches the container
/// extension in the part-key filename, the m4v spelling is the same mov demuxer and the same
/// `container=mp4` in the server's metadata.
/// The Jellyfin flavor's whole resolve, the twin of [`build_stream`] below: no
/// PlayQueue, no MDE handshake, one server by construction. Direct play streams the raw file,
/// anything else asks the server's transcoder with this set's pinned profile (H264/AAC in
/// MPEG-TS HLS), and the PlaybackInfo answer carries the transcode URL, the kill handle and
/// the progress quote.
/// **Which version of the item this play uses.** An explicit `part` that names one of the item's
/// MediaSources wins: the viewer picked it, and the picker is allowed to choose a version this set
/// cannot direct-play (the server then converts it, exactly as the track pickers may name a track
/// the set cannot decode). Otherwise the first version this set can direct-play wins: video codec
/// and frame size, Dolby Vision layering, a container the demuxer streams, and at least one audio
/// track that direct-plays. With none, the primary version is the honest fallback and the play
/// transcodes as it always did.
///
/// Pure, so the whole rule is graded without a server or an engine. `part.is_empty()` means "no
/// explicit pick": a URL-override play and a row that never named a MediaSource both land here.

/// **The `MediaSourceId` a `PlaybackInfo` request must carry.** An explicit version's own id when
/// one was picked, else the ITEM's id — an item whose only source is its own id still names that
/// id, because the server ignores `AudioStreamIndex` and `SubtitleStreamIndex` when the field is
/// absent. Sending nothing there is what dropped the viewer's language pick on every single-source
/// film (#469); Jellyfin's own clients name the id in exactly this case.
#[inline]
pub(crate) fn media_source_id_for<'a>(rk: &'a str, part: &'a str) -> &'a str {
    if part.is_empty() {
        rk
    } else {
        part
    }
}

pub(crate) fn pick_version<'a>(
    versions: &'a [crate::metadata::SourceVersion],
    part: &str,
    mode: DirectPlayMode,
    caps: &crate::devcaps::Caps,
) -> Option<&'a crate::metadata::SourceVersion> {
    if versions.is_empty() {
        return None;
    }
    if !part.is_empty() {
        if let Some(picked) = versions.iter().find(|v| v.id == part) {
            return Some(picked);
        }
    }
    versions
        .iter()
        .find(|v| {
            let dv = v.dovi.presentation_now(v.vcodec == "hevc");
            video_direct_plays(&v.vcodec, v.width, v.height, dv, caps)
                && streamable_container(&v.container, &v.id)
                && v.audio
                    .iter()
                    .any(|a| audio_direct_plays(mode, &a.codec, a.channels))
        })
        .or_else(|| versions.first())
}

fn build_stream_jellyfin(
    rk: &str,
    part: &str,
    vcodec: &str,
    acodec: &str,
    env: &ResolveEnv,
) -> Plan {
    let Some(c) = crate::jellyfin::client() else {
        // unreachable through build_stream's guard; an early, url-less plan keeps this total anyway
        return Plan {
            sid: env.sid,
            direct_play_mode: env.direct_play_mode,
            source_decodable: true,
            ..Default::default()
        };
    };
    let mut plan = Plan {
        sid: env.sid,
        direct_play_mode: env.direct_play_mode,
        src_vcodec: vcodec.to_string(),
        src_acodec: acodec.to_string(),
        source_decodable: true,
        ..Default::default()
    };
    // The playback session id doubles as Jellyfin's PlaySessionId on a DIRECT play — the server
    // mints one only for a transcode, so progress reporting quotes `tsession` when it is set and
    // this one otherwise (the viewstate arm's rule).
    plan.sess = new_sess(rk);
    plan.playing = env
        .cached_item
        .clone()
        .or_else(|| match env.media_source_id.as_deref() {
            None => crate::metadata::fetch_playing_item(env.sid, rk),
            Some(_) => crate::metadata::fetch_playing_item_for_source(
                env.sid,
                rk,
                env.media_source_id.as_deref(),
            ),
        });
    // Up Next (#41/#42): what follows this episode, off the show's own NextUp answer. The old
    // lane got the same fact free from its continuous PlayQueue, here it costs one query per
    // episode resolve, skipped for movies (no show_rk) and previews. Everything downstream —
    // the HUD control and the auto-advance countdown — reads `plan.up_next`, backend-agnostic.
    if !env.preview {
        plan.up_next = plan
            .playing
            .as_ref()
            .filter(|p| !p.show_rk.is_empty())
            .and_then(|p| jellyfin_up_next(c, &p.show_rk, &p.rk));
    }
    // **Which version this play uses** (issue #453). An explicit pick travels as `part`; without
    // one, the first version this set can direct-play wins, so a 4K source the set cannot decode
    // no longer hides a 1080p copy that it can. Everything below reads the chosen version's own
    // facts: its tracks, frame size, container, codecs and URL.
    let chosen = plan
        .playing
        .as_ref()
        .and_then(|p| pick_version(&p.versions, part, env.direct_play_mode, crate::devcaps::caps()))
        .cloned();
    // The player's track menu and info panel read the item INSTALLED at play time, so a version
    // that is not the primary must replace those fields too. `cached_playing` builds the record
    // from `Detail`'s primary fields, and nothing downstream knows an id was chosen.
    if let (Some(item), Some(version)) = (plan.playing.as_mut(), chosen.as_ref()) {
        item.audio = version.audio.clone();
        item.subs = version.subs.clone();
        item.video_fps = version.video_fps;
        item.width = version.width;
        item.height = version.height;
        item.bitrate = version.bitrate;
        item.container = version.container.clone();
        item.dovi = version.dovi;
    }
    let part = chosen
        .as_ref()
        .map(|v| v.id.clone())
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| part.to_string());
    // Published for the session's own readers (the subtitle provider's AFTER read): this IS the
    // version the URLs below are built for, so it is the version whose stream list a download changes.
    plan.part = part.clone();
    let vcodec = chosen
        .as_ref()
        .map(|v| v.vcodec.clone())
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| vcodec.to_string());
    let acodec = chosen
        .as_ref()
        .map(|v| v.acodec.clone())
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| acodec.to_string());
    plan.src_vcodec = vcodec.clone();
    plan.src_acodec = acodec.clone();
    let (src_w, src_h) = chosen
        .as_ref()
        .map(|v| (v.width, v.height))
        .or_else(|| plan.playing.as_ref().map(|p| (p.width, p.height)))
        .unwrap_or((0, 0));
    let fallback_kbps = effective_source_kbps(
        env.src_kbps,
        plan.playing.as_ref(),
        env.media_source_id.is_some() || !part.is_empty(),
    );
    let src_kbps = chosen
        .as_ref()
        .map(|v| v.bitrate)
        .filter(|b| *b > 0)
        .unwrap_or(fallback_kbps);
    plan.src_measure = (src_kbps, src_w, src_h);
    plan.transport_kbps = chosen
        .as_ref()
        .map(|v| v.bitrate)
        .filter(|&v| v > 0)
        .or_else(|| plan.playing.as_ref().map(|p| p.bitrate))
        .filter(|&v| v > 0)
        .unwrap_or(src_kbps);
    plan.contract.ceiling = env.quality.ceiling();
    let dovi = chosen
        .as_ref()
        .map(|v| v.dovi)
        .or_else(|| plan.playing.as_ref().map(|p| p.dovi))
        .unwrap_or_default();
    // ONE capability snapshot for the gate below AND the stored decision the Load payload reads.
    let dv_decision = direct_play_dv_decision(&dovi, vcodec == "hevc");
    let dv = dv_decision.presentation;
    let video_dp = video_direct_plays(&vcodec, src_w, src_h, dv, crate::devcaps::caps());
    plan.source_decodable = video_dp;
    let tracks: &[crate::metadata::Stream] = chosen
        .as_ref()
        .map(|v| v.audio.as_slice())
        .or_else(|| plan.playing.as_ref().map(|p| p.audio.as_slice()))
        .unwrap_or(&[]);
    let subs: &[crate::metadata::Stream] = chosen
        .as_ref()
        .map(|v| v.subs.as_slice())
        .or_else(|| plan.playing.as_ref().map(|p| p.subs.as_slice()))
        .unwrap_or(&[]);
    // What this series was last watched with, when the viewer chose from the track menu. It
    // outranks the backend's language ladder below, and a show nobody has picked a track for
    // plans exactly as it did before the table existed.
    let remembered = plan
        .playing
        .as_ref()
        .and_then(|p| crate::route::series_tracks(&p.show_rk));
    plan.subtitle_explicit_off = starts_without_subtitles(env.start_tracks, remembered.as_ref());
    // **The pre-playback window's pick outranks everything** (issue #367): the viewer named this
    // track on a surface whose whole point is that the film has not started yet. A pick this TV
    // cannot decode still wins, and costs a transcode — the alternative is starting with a track
    // the viewer did not choose.
    let chosen_audio = env
        .start_tracks
        .audio()
        .and_then(|sid| tracks.iter().position(|s| s.id == sid));
    let audio_sel = match chosen_audio {
        Some(i) if audio_direct_plays(DirectPlayMode::Auto, &tracks[i].codec, tracks[i].channels) => {
            Some((i as i32, tracks[i].codec.to_lowercase(), tracks[i].id))
        }
        Some(_) => None,
        None => remembered
            .as_ref()
            .and_then(|m| remembered_audio(tracks, m))
            .or_else(|| pick_dp_audio_pref(tracks, &acodec, AudioLangPrefs::default())),
    };
    // The demuxer's own container list: the DTO's container name is the same fact the old lane
    // read off a part-key extension (`streamable_container` owns the one list, so the two
    // backends cannot disagree).
    let container = chosen
        .as_ref()
        .map(|v| v.container.as_str())
        .or_else(|| plan.playing.as_ref().map(|p| p.container.as_str()))
        .unwrap_or("");
    let streamable = streamable_container(container, &part);
    // A fixed quality rung denies direct play exactly as on the retired branch, the user's ceiling
    // is an ask, and the only way to honour it is the branch where the server applies the bound.
    let quality = quality_policy(env.quality, true, src_kbps, src_w, src_h);
    let subtitle_transcode = requested_subtitle_requires_transcode(subs, env.start_tracks);
    let directplay = quality.direct_play && video_dp && streamable && audio_sel.is_some()
        && !subtitle_transcode;
    crate::player::log(&format!(
        "route(jellyfin): {vcodec}/{acodec} {src_w}x{src_h} {container} — video_dp={video_dp} audio_dp={} streamable={streamable} quality_dp={} → {}",
        audio_sel.is_some(),
        quality.direct_play,
        if directplay { "direct play" } else { "transcode" },
    ));
    if directplay {
        // Mirror of the retired direct-play branch: source codecs on the Load payload, fps off the
        // store, the picked track fed by CONTAINER ordinal. The subtitle is the one the server names
        // for this user on the media source (`DefaultSubtitleStreamIndex`).
        let (aidx, achosen, asid) = audio_sel.unwrap_or((-1, acodec.to_string(), 0));
        plan.fps = chosen
            .as_ref()
            .map(|v| v.video_fps)
            .or_else(|| plan.playing.as_ref().map(|p| p.video_fps))
            .unwrap_or(0.0);
        plan.vcodec = vcodec.clone();
        plan.acodec = audio_declaration(aidx, &achosen, &acodec);
        plan.immersive = if aidx >= 0 {
            tracks.get(aidx as usize)
        } else {
            tracks.iter().find(|a| a.selected)
        }
        .is_some_and(|a| a.has_atmos());
        plan.audio = Some(crate::route::CarriedAudio::named(asid, -1));
        if aidx >= 0 {
            plan.feed_audio_ordinal = Some(crate::metadata::audio_ordinal(
                tracks,
                aidx as usize,
            ));
        }
        // The server's own pick for this user (`Stream::selected`): its profile's subtitle mode and
        // language, or the selection it remembered. `apply_plan` installs it on the main thread, the
        // client renderer takes the embedded-subtitle ordinal.
        //
        // **The pre-playback window answers for this item when it was open** (#367), and its
        // answer is final in both directions: a named track wins, and an explicit Off is not
        // overruled by the series memory or the file's own default — the viewer said no on the
        // frame before the picture.
        let sub_pick = match env.start_tracks.subtitle() {
            Some(sid) => chosen_subtitle(subs, sid),
            None => {
                let fallback = || {
                    pick_dp_subtitle_account(
                        subs,
                        &crate::media::ShowLangPrefs::default(),
                        "",
                    )
                };
                match remembered.as_ref() {
                    _ if plan.subtitle_explicit_off => None,
                    Some(m) => remembered_subtitle(subs, m).or_else(fallback),
                    None => fallback(),
                }
            }
        };
        if let Some((ssid, ord)) = sub_pick {
            plan.sub_sid = ssid;
            plan.sub_render_ordinal = Some(ord);
        }
        // Down here because it takes the whole plan, and `tracks`/`subs` borrow from it until now.
        plan.set_direct_dv(dovi, dv_decision);
        // `part` carries the MediaSource id — but `convert` falls back to the ITEM id when a row
        // has no MediaSources, and passing that back as MediaSourceId would 404 the stream.
        let msid = crate::route::media_source_id_for(rk, &part);
        match c.direct_stream_url(rk, msid) {
            Some(url) => plan.url = url,
            None => return plan, // no token — the url-less plan fails like any unresolvable one
        }
        return plan;
    }
    // ---- transcode: ask the server to decide with this set's profile -------------------------
    let msid = if part == rk { "" } else { part.as_str() };
    // the client fills UserId itself — it owns the token state
    //
    // **A pre-playback pick is named in the BODY** (#367), the same `MediaSourceId` +
    // `AudioStreamIndex`/`SubtitleStreamIndex` contract a mid-playback switch uses
    // (`playback_info_body_for`): without the source id the server answers with the DEFAULTS and
    // silently ignores the indices. No pick sends exactly the object the resolve path always has.
    let pick = env.start_tracks;
    let subtitle_index = playback_info_subtitle_index(pick);
    let body = match (pick.audio(), pick.subtitle()) {
        (None, None) => crate::jellyfin::profile::playback_info_body(plan.contract.ceiling, 0),
        (audio, _) => crate::jellyfin::profile::playback_info_body_for(
            plan.contract.ceiling,
            0,
            msid,
            audio.and_then(crate::metadata::stream_index_of),
            subtitle_index,
        ),
    };
    let info = match c.playback_info(rk, msid, &body) {
        Ok(info) => info,
        Err(e) => {
            plan.no_answer = Some(e);
            return plan; // url-less plan, resolve_failed tells the page
        }
    };
    if let Some(code) = info.error_code.as_deref() {
        plan.verdict = Some(crate::route::PlayVerdict::Server(
            crate::i18n::msg::browse_jellyfin_verdict_refused(code).into()));
        return plan;
    }
    let source = info
        .media_sources
        .iter()
        .find(|s| s.id == part)
        .or_else(|| info.media_sources.first());
    let Some(source) = source else {
        return plan;
    };
    match source.transcoding_url.as_deref().and_then(|t| c.transcode_url(t)) {
        Some(url) => {
            // The profile's transcode target is pinned h264+aac in MPEG-TS HLS (see
            // `jellyfin::profile`), so the Load payload's guess is not a guess.
            plan.url = url;
            plan.vcodec = "h264".into();
            plan.acodec = "aac".into();
            plan.contract.delivery = crate::playback::TranscodeDelivery::FixedHls {
                seconds_per_segment: 6,
            };
            // The SERVER's session id — the transcode's kill handle and the progress quote.
            plan.tsession = info.play_session_id.clone().unwrap_or_default();
            // **What the server was told to cut** (#367). `apply_plan` installs `sub_sid` as the
            // live selection, so the track menu's checkmark and a later re-transcode both keep the
            // viewer's pick instead of reading 0 as "nothing was chosen".
            if let Some(sid) = pick.audio() {
                plan.audio = Some(crate::route::CarriedAudio::named(sid, -1));
            }
            if let Some(sid) = pick.subtitle().filter(|sid| *sid > 0) {
                plan.sub_sid = sid;
            }
        }
        None => {
            if !source.supports_transcoding {
                plan.verdict = Some(
                    crate::route::PlayVerdict::Server(
                        crate::i18n::msg::browse_jellyfin_verdict_unplayable().into()),
                );
            }
            // else: the server said transcoding is possible but offered no URL — the url-less
            // plan fails on the shared resolve_failed path, and the log above names the gate.
        }
    }
    plan
}

pub(super) fn part_is_streamable(part_key: &str) -> bool {
    let name = part_key.rsplit('/').next().unwrap_or(part_key);
    let name = name.split('?').next().unwrap_or(name);
    name.ends_with(".mkv") || name.ends_with(".mp4") || name.ends_with(".m4v")
}

/// The demuxer's own container test, one list for both backends: a Jellyfin MediaSource has no
/// path extension to read — the DTO's container word IS the same fact (`part_is_streamable`
/// stays the fallback for a row that named no container, its original role when a
/// part key was all there was to read).
pub(super) fn streamable_container(container: &str, part_key: &str) -> bool {
    if !container.is_empty() {
        return matches!(container, "mkv" | "mp4" | "m4v");
    }
    part_is_streamable(part_key)
}


// ---- async resolve: worker computes an owned Plan, main thread installs it ------------------
// The house idiom (metadata::load_season / browse.rs): generation counter + single-flight +
// a monotone one-slot mailbox + a per-frame pump that applies on the MAIN thread.
//
// Cancellation is FLAG-ONLY by design: `cancel_play` bumps the generation so a landing is
// discarded, but it cannot wake a worker blocked in recv(2) — publishing the socket fd to make
// that possible broke the seek path and was reverted (docs/async-model-decision.md). That costs
// nothing here: the freeze is fixed by getting the resolve OFF the loop, and a worker lingering
// in the background is invisible once the UI has already moved on.

pub(super) fn take_resume_for(pending: &mut Option<(u32, i64)>, gen: u32) -> i64 {
    match pending.take() {
        Some((owner, ns)) if owner == gen => ns,
        Some(other) => {
            // A later request already owns this value. Put it back; this landing cannot steal
            // another generation's position.
            *pending = Some(other);
            0
        }
        None => 0,
    }
}

#[cfg(test)]
#[path = "plan_test_support.rs"]
mod test_support;


#[cfg(test)]
#[path = "plan_quality_ceiling_tests.rs"]
mod quality_ceiling_tests;

#[cfg(test)]
#[path = "plan_track_selection_tests.rs"]
mod track_selection_tests;

#[cfg(test)]
#[path = "plan_dolby_vision_tests.rs"]
mod dolby_vision_tests;

#[cfg(test)]
#[path = "plan_mde_decision_tests.rs"]
mod mde_decision_tests;

#[cfg(test)]
#[path = "plan_up_next_tests.rs"]
mod up_next_tests;

#[cfg(test)]
#[path = "plan_audio_declaration_tests.rs"]
mod audio_declaration_tests;

#[cfg(test)]
#[path = "plan_media_source_id_tests.rs"]
mod media_source_id_tests;

#[cfg(test)]
#[path = "plan_version_tests.rs"]
mod version_tests;
