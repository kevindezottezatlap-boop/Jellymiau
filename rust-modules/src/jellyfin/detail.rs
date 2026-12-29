//! detail — the Jellyfin fetch behind the detail page: one item's full record, its
//! seasons/episodes, its OnDeck, its Related shelf, its intro/credits segments — projected into
//! the ONE `metadata::Detail` the page has always drawn.
//!
//! This is the detail twin of `catalog::fetch_source_jellyfin`: the page, its mailbox, its
//! season-switch worker and every draw site are untouched; what differs is which server answered
//! and how its payload parsed. The orchestration deliberately mirrors `metadata::fetch_full`'s
//! shape — the same sequence (record → show extras → related), the same failure tolerance
//! (a failed extra is an empty shelf, never a failed page) — so the two backends can be read
//! side by side.
//!
//! ## Kinds, spelled the app's way
//!
//! `Detail.kind` is read by the UI in the app's own vocabulary ("movie"/"show"/"season"/"episode"),
//! and so are the fields around it (`is_show`, `show_title`, …). The converter therefore
//! translates Jellyfin's "Series" to "show" etc. at the border — one small table in
//! [`detail_from_dto`] — rather than teaching forty draw sites a second spelling.

use super::client::JfClient;
use super::dto::{BaseItemDto, MediaSourceDto, PersonDto};
use crate::metadata::{Cast, Chapter, Detail, Dovi, Episode, Extra, Rating, RatingArt, Season, Stream};
use crate::registry::ServerId;

/// The whole detail fetch for one item — `metadata::fetch_full`'s Jellyfin arm. `None` is the
/// same contract as there: the page keeps what it had (or, mounted fresh, the catalog row's
/// hero) and the log line below is the only voice the failure gets.
pub(crate) fn fetch_full(c: &JfClient, sid: ServerId, rk: &str) -> Option<Detail> {
    let t0 = std::time::Instant::now();
    let Some(it) = c.item_detail(rk) else {
        crate::log(&format!(
            "detail: rk={rk} sid={sid:?} — no metadata (jellyfin: server unresolved, or it refused)"
        ));
        return None;
    };
    let mut d = detail_from_dto(&it, sid);
    // The extras shelf: the server's special features and this item's own trailers. A failure is
    // an empty shelf, never a failed page, which is the contract the rest of this fetch follows.
    d.extras = extras_from_dto(c.extras(rk));
    if d.is_show {
        d.on_deck = c
            .next_up(rk)
            .and_then(|r| r.items.into_iter().next())
            .map(|e| episode_from_dto(&e));
        d.seasons = c
            .seasons(rk)
            .map(|r| r.items.iter().map(season_from_dto).collect())
            .unwrap_or_default();
        if let Some(s0) = d.seasons.first() {
            d.episodes = fetch_episodes(c, rk, &s0.rk).unwrap_or_else(|| {
                crate::log(&format!(
                    "detail: rk={rk} season rk={} episodes did not answer — the eps= below is that refusal",
                    s0.rk
                ));
                Vec::new()
            });
        }
        // A show carries no streams of its own: borrow the hero episode's — the one Play starts
        // (OnDeck, else the first) — exactly as `fetch_full` does, and with its same caveat:
        // `part`/`vcodec`/`acodec` stay the SHOW's own (empty), because "a show has no playable
        // part" is load-bearing on the play path.
        let hero_ep = d
            .on_deck
            .as_ref()
            .map(|e| e.rk.clone())
            .or_else(|| d.episodes.first().map(|e| e.rk.clone()));
        if let Some(ep_rk) = hero_ep {
            if let Some(ep) = c.item_detail(&ep_rk) {
                fill_streams(&ep, &mut d);
            }
        }
        // A leaf's segments belong to the file; a show's Skip pill is armed per episode at PLAY
        // time, not here.
        d.markers = Vec::new();
    } else {
        d.markers = c
            .media_segments(rk)
            .map(|s| convert_segments(&s))
            .unwrap_or_default();
        // The MDBList plugin's extra named sources ride on top of the two scores the server
        // always has (issue #370). A server without the plugin answers 404 on that route, which
        // the client folds to empty, so the row is exactly what it was before this call existed.
        d.ratings
            .extend(c.mdblist_ratings(rk).map(|m| named_ratings(&m)).unwrap_or_default());
    }
    d.related = c
        .similar(rk, 12)
        .map(|r| {
            r.items
                .iter()
                .filter_map(|i| super::convert::movie_from_dto(i, sid, 0))
                .collect()
        })
        .unwrap_or_default();
    if d.is_show || d.kind == "movie" {
        d.collection = collection_shelf(c, sid, rk);
        if let Some(shelf) = &d.collection {
            // One title, one card: a member is never also a Related tile.
            d.related.retain(|r| shelf.members.iter().all(|m| m.rk != r.rk));
        }
    }
    crate::log(&format!(
        "detail: rk={rk} loaded (jellyfin) — {} seasons, {} eps, {} cast, {} related, {} markers | on_deck={} | ms={}",
        d.seasons.len(),
        d.episodes.len(),
        d.credits_len(),
        d.related.len(),
        d.markers.len(),
        i32::from(d.on_deck.is_some()),
        t0.elapsed().as_millis()
    ));
    Some(d)
}

/// How many of a title's collections are read looking for one with another title in it.
const COLLECTIONS_READ_MAX: usize = 3;

/// The collection shelf: the first of the title's collections, by name, that holds another title.
/// A server older than Jellyfin 12 has no such route and a failed read is no shelf, never a failed
/// page.
fn collection_shelf(c: &JfClient, sid: ServerId, rk: &str) -> Option<crate::metadata::CollectionShelf> {
    let mut sets = c.item_collections(rk)?.items;
    sets.retain(|s| s.kind == "BoxSet" && !s.id.is_empty());
    sets.sort_by_cached_key(|s| s.name.to_lowercase());
    sets.iter().take(COLLECTIONS_READ_MAX).find_map(|set| {
        let max = crate::metadata::COLLECTION_MAX;
        let members: Vec<_> = c
            .collection_children(&set.id, 0, max as i64 + 1)?
            .items
            .iter()
            .filter(|i| i.id != rk)
            .filter_map(|i| super::convert::movie_from_dto(i, sid, 0))
            .take(max)
            .collect();
        (!members.is_empty()).then(|| crate::metadata::CollectionShelf {
            rk: set.id.clone(),
            title: set.name.clone(),
            members,
        })
    })
}

/// One season's episode list — called from the show fetch above AND from `metadata`'s
/// season-switch worker (the tab change refetches one season), which is why it is a function of
/// this module and not a closure in [`fetch_full`].
pub(crate) fn fetch_episodes(c: &JfClient, series_rk: &str, season_rk: &str) -> Option<Vec<Episode>> {
    c.episodes(series_rk, season_rk)
        .map(|r| r.items.iter().map(episode_from_dto).collect())
}

/// The playing-item store's Jellyfin fetch — `metadata::fetch_playing_item`'s other-backend arm.
/// The store feeds PLAYBACK (the track menu, the direct-play gate's frame size, the in-player
/// markers), so unlike the detail page this one is per-LEAF and fetched fresh at every play;
/// markers ride `/MediaSegments` here just as they do on the leaf detail page.
pub(crate) fn playing_item(
    c: &JfClient,
    sid: ServerId,
    rk: &str,
) -> Option<crate::metadata::PlayingItem> {
    playing_item_source(c, sid, rk, None)
}

pub(crate) fn playing_item_source(
    c: &JfClient,
    sid: ServerId,
    rk: &str,
    source_id: Option<&str>,
) -> Option<crate::metadata::PlayingItem> {
    let it = c.item_detail(rk)?;
    let markers = media_markers(c, rk);
    playing_item_from_dto_source(&it, sid, rk, markers, source_id)
}

pub(crate) fn media_markers(c: &JfClient, rk: &str) -> Vec<crate::metadata::Marker> {
    c.media_segments(rk)
        .map(|segments| convert_segments(&segments))
        .unwrap_or_default()
}

/// The mapping half of [`playing_item`], split from the two requests it needs so a test can pin
/// what the plan reads without a server. `show_rk` is the series, not the leaf: the plan asks the
/// server for what follows off exactly that id (`route/plan.rs`, `jellyfin_up_next`), and leaving
/// it empty meant the card only appeared while the episode's own `Detail` happened to be the
/// cached one, which is never the case on the second episode of a run.
pub(crate) fn playing_item_from_dto(
    it: &BaseItemDto,
    sid: ServerId,
    rk: &str,
    markers: Vec<crate::metadata::Marker>,
) -> crate::metadata::PlayingItem {
    playing_item_from_dto_source(it, sid, rk, markers, None)
        .expect("the default source selection is always representable")
}

/// The same record for one named `MediaSource` — Play On's prepare step asks for the version the
/// server told it to play, while a plain play asks for the primary. `None` when the id is not one
/// of the item's sources. Both paths read the same [`crate::metadata::SourceVersion`] list, so the
/// version picker and the receiver cannot disagree about what a source contains.
pub(crate) fn playing_item_from_dto_source(
    it: &BaseItemDto,
    sid: ServerId,
    rk: &str,
    markers: Vec<crate::metadata::Marker>,
    source_id: Option<&str>,
) -> Option<crate::metadata::PlayingItem> {
    let versions = versions_from_dto(it);
    let primary = match source_id {
        Some(id) => versions.iter().find(|v| v.id == id)?.clone(),
        None => versions.first().cloned().unwrap_or_default(),
    };
    Some(crate::metadata::PlayingItem {
        sid,
        rk: rk.to_string(),
        audio: primary.audio.clone(),
        subs: primary.subs.clone(),
        versions,
        video_fps: primary.video_fps,
        width: primary.width,
        height: primary.height,
        blur: None,
        show_rk: it.series_id.clone().unwrap_or_default(),
        // the MediaSource's own container word: a GUID id has no extension, so this field IS
        // the demuxer test on this backend
        container: primary.container.clone(),
        bitrate: primary.bitrate,
        // The server's DV configuration record when it sent one, else derived from
        // `VideoRangeType` (see `dovi_from_stream` / `dovi_from_range`).
        dovi: primary.dovi,
        markers,
        chapters: chapters_from_dto(&it.id, &it.chapters),
    })
}

/// `ChapterDto[]` → the strip's `Chapter[]` — 1-based index, ticks to ms. The server addresses a
/// chapter's still by its 0-based place in the list. A chapter with no `ImageTag` has none, and an
/// empty path draws the placeholder without asking for a picture that would be a 404.
fn chapters_from_dto(item_id: &str, chs: &[super::dto::ChapterDto]) -> Vec<Chapter> {
    chs.iter()
        .enumerate()
        .map(|(i, ch)| Chapter {
            index: (i + 1) as i64,
            start_ms: ch.start_position_ticks / 10_000,
            title: chapter_own_name(ch.name.as_deref().unwrap_or("")),
            thumb: match ch.image_tag.as_deref() {
                Some(tag) if !tag.is_empty() => {
                    format!("/Items/{item_id}/Images/Chapter/{i}?tag={tag}")
                }
                _ => String::new(),
            },
        })
        .collect()
}

/// What files call a chapter that has no name, lowercase. `capã\u{ad}tulo` is `capítulo` read in the
/// wrong encoding with its soft hyphen dropped, as many files carry it.
const CHAPTER_WORDS: [&str; 17] = [
    "chapter", "capítulo", "capitulo", "capãtulo", "capitolo", "chapitre", "kapitel", "hoofdstuk",
    "rozdział", "глава", "раздзел", "bölüm", "chương", "チャプター", "챕터", "scene", "escena",
];

/// A chapter's own name, or empty when the file only numbers it. The player already writes the
/// localized `Chapter N`, so `Chapter 3` would say it twice; `Chapter 3 - Credits` and
/// `3. Credits` leave `Credits`.
fn chapter_own_name(raw: &str) -> String {
    const SEPARATORS: [char; 8] = [' ', '\u{a0}', '.', ':', '-', '–', '·', '_'];
    let clean: String = raw.chars().filter(|c| *c != '\u{ad}').collect();
    let name = clean.trim();
    let after_word = CHAPTER_WORDS.iter().find_map(|word| {
        let end = name.char_indices().nth(word.chars().count()).map_or(name.len(), |(i, _)| i);
        (name[..end].to_lowercase() == *word).then(|| &name[end..])
    });
    let numbered = after_word.unwrap_or(name).trim_start_matches(|c| SEPARATORS.contains(&c) || c == '#');
    let rest = numbered.trim_start_matches(|c: char| c.is_ascii_digit());
    let had_number = rest.len() < numbered.len();
    let own = match after_word {
        Some(_) if rest.is_empty() => "",
        // `Scene of the Crime`, `Chapter 3rd`: words, not a number
        Some(_) if !had_number || !rest.starts_with(SEPARATORS) => name,
        Some(_) => rest.trim_start_matches(SEPARATORS),
        None if had_number && rest.starts_with(". ") => rest.trim_start_matches(SEPARATORS),
        None => name,
    };
    // only a number, a time code (`00:12:34`) or a length (`0 Hr 12 Min`)
    let letters: String = own.chars().filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase).collect();
    if own.chars().any(char::is_alphanumeric) && !matches!(letters.as_str(), "" | "hrmin") {
        own.to_string()
    } else {
        String::new()
    }
}

/// Jellyfin kind → the internal spelling the UI reads. `None` (a kind the app has no page for) is
/// filtered by the caller; [`detail_from_dto`] is only ever asked with a playable kind.
fn item_kind(kind: &str) -> Option<&'static str> {
    match kind {
        "Movie" => Some("movie"),
        "Series" => Some("show"),
        "Season" => Some("season"),
        "Episode" => Some("episode"),
        _ => None,
    }
}

/// An item's extras as the extras shelf's rows. Jellyfin names the kind in `ExtraType`, and a
/// trailer is also its own item kind, so both spellings are read.
fn extras_from_dto(items: Vec<BaseItemDto>) -> Vec<Extra> {
    items
        .into_iter()
        .map(|it| {
            let subtype = match (it.kind.as_str(), it.extra_type.as_deref().unwrap_or("")) {
                ("Trailer", _) | (_, "Trailer") => "trailer",
                (_, "BehindTheScenes") => "behindTheScenes",
                (_, "DeletedScene") => "deletedScene",
                (_, "Interview") => "interview",
                (_, "Scene" | "Sample") => "sceneOrSample",
                (_, "Featurette") => "featurette",
                _ => "",
            }
            .to_string();
            let (vcodec, acodec) = super::convert::codecs(&it);
            let source = it.media_sources.as_ref().and_then(|s| s.first());
            Extra {
                rk: it.id.clone(),
                title: it.name.clone(),
                extra_type: if subtype == "trailer" { 1 } else { 0 },
                subtype,
                // A source that names no part still has the item id, which Jellyfin accepts.
                part: source
                    .map(|s| s.id.clone())
                    .unwrap_or_else(|| it.id.clone()),
                vcodec,
                acodec,
                dur_ms: it.run_time_ticks.unwrap_or(0) / 10_000,
                bitrate: source.and_then(|s| s.bitrate).unwrap_or(0) / 1000,
                thumb: match it.image_tags.get("Primary") {
                    Some(t) => format!("/Items/{}/Images/Primary?tag={t}", it.id),
                    None => String::new(),
                },
            }
        })
        .collect()
}

/// The detail record itself. Field by field the same meaning as `metadata::fetch_detail`'s
/// mapping; where Jellyfin simply does not have the datum the field gets its honest zero and a
/// comment says so.
fn detail_from_dto(it: &BaseItemDto, sid: ServerId) -> Detail {
    let kind = item_kind(&it.kind).unwrap_or("movie");
    let is_show = kind == "show";
    let (resume_ms, watched) = match &it.user_data {
        Some(ud) => {
            let watched = if is_show || kind == "season" {
                // The app's rule (`leaf_count > 0 && viewed >= leaf_count`), with Jellyfin's
                // complement arithmetic: viewed = ChildCount − UnplayedItemCount.
                let leaf = it.child_count.unwrap_or(0);
                let viewed = leaf - ud.unplayed_item_count.unwrap_or(leaf);
                leaf > 0 && viewed >= leaf
            } else {
                ud.played
            };
            (ud.playback_position_ticks / 10_000, watched)
        }
        None => (0, false),
    };

    let is_favorite = it.user_data.as_ref().map(|ud| ud.is_favorite).unwrap_or(false);
    let blur = super::convert::blur_corners(it);
    let mut d = Detail {
        sid,
        rk: it.id.clone(),
        is_favorite,
        extras: Vec::new(),
        trailer_rk: String::new(),
        // One server on this backend: no attribution to draw, and no portable cross-server
        // identity exists on Jellyfin; the item id fills the field so the "Also available"
        // machinery has a well-formed non-answer and no other source to ask.
        guid: it.id.clone(),
        is_show,
        kind: kind.to_string(),
        show_title: it.series_name.clone().unwrap_or_default(),
        show_rk: it.series_id.clone().unwrap_or_default(),
        season: it.parent_index.unwrap_or(0) as i64,
        index: it.index_number.unwrap_or(0) as i64,
        title: it.name.clone(),
        year: it.year.unwrap_or(0) as i64,
        // `EndDate` is the run's other bookend and the server sends it only for a finished show, so
        // an ongoing series lands a zero here and keeps printing a single year.
        end_year: it
            .end_date
            .as_deref()
            .and_then(crate::ui::fmt::year_of)
            .unwrap_or(0),
        rating: it.official_rating.clone().unwrap_or_default(),
        summary: it.overview.clone().unwrap_or_default(),
        tagline: it.taglines.first().cloned().unwrap_or_default(),
        aired: it
            .premiere_date
            .as_deref()
            .map(crate::ui::fmt::day_of)
            .unwrap_or_default(),
        dur_ms: it.run_time_ticks.unwrap_or(0) / 10_000,
        resume_ms,
        watched,
        part: String::new(),     // fill_streams owns the playable fields
        vcodec: String::new(),  //
        acodec: String::new(),  //
        video_fps: 0.0,
        video_resolution: String::new(),
        width: 0,
        height: 0,
        bitrate: 0,
        container: String::new(),
        file: String::new(),
        size: 0,
        aspect_ratio: 0.0,
        video: None,
        hdr: false,
        video_range: String::new(),
        // `fill_streams` derives the DV layering from `VideoRangeType` (like `part`/`vcodec`).
        dovi: Default::default(),
        art: if it.backdrop_tags.is_empty() {
            String::new()
        } else {
            format!("/Items/{}/Images/Backdrop/0", it.id)
        },
        thumb: match it.image_tags.get("Primary") {
            Some(t) => format!("/Items/{}/Images/Primary?tag={t}", it.id),
            None => String::new(),
        },
        blur: blur.unwrap_or([[0.0; 3]; 4]),
        has_blur: blur.is_some(),
        genres: it.genres.clone(),
        countries: it.production_locations.clone(),
        genre_ids: genre_ids(it),
        studios: it.studios.iter().filter(|s| !s.name.is_empty()).map(|s| s.name.clone()).collect(),
        studio_ids: it.studios.iter().filter(|s| !s.name.is_empty()).map(|s| s.id.clone()).collect(),
        tags: it.tags.iter().filter(|t| !t.is_empty()).cloned().collect(),
        cast: cast_from_people(&it.people),
        directors: crew_names(&it.people, "Director"),
        crew: crew_credits(&it.people),
        guest_stars: guest_stars_from_people(&it.people),
        audio: Vec::new(),
        subs: Vec::new(),
        versions: Vec::new(),
        seasons: Vec::new(),
        episodes: Vec::new(),
        sibling_episodes: Vec::new(),
        on_deck: None,
        cur_season: 0,
        related: Vec::new(),
        collection: None,
        chapters: chapters_from_dto(&it.id, &it.chapters),
        markers: Vec::new(), // the caller arms them per kind (see fetch_full)
        // Jellyfin does not name score sources, so the row can only ever hold the one community
        // score the server serves, under a caption that claims no provider (issue #317). No
        // rating means no row: an empty row draws nothing.
        ratings: it
            .community_rating
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| {
                vec![Rating {
                    art: RatingArt::Community,
                    value: f64::from(v),
                    critic: false,
                }]
            })
            .unwrap_or_default(),
        // The critics' axis, kept as the wire's own percentage (see the field's doc). A server
        // without OMDb sends nothing here, and the window then draws no critic score at all rather
        // than repeating the community one under a second name.
        critic_rating: it
            .critic_rating
            .filter(|v| v.is_finite())
            .map(|v| (f64::from(v).round() as i64).clamp(0, 100)),
    };
    if !is_show {
        fill_streams(it, &mut d);
    }
    d
}

/// Every playable `MediaSources[]` entry of an item, primary first (see
/// [`crate::metadata::SourceVersion`]). A source with no streams is skipped: it names no codec and
/// no track, so neither the gate nor a picker could do anything with it.
pub(crate) fn versions_from_dto(it: &BaseItemDto) -> Vec<crate::metadata::SourceVersion> {
    it.media_sources
        .as_ref()
        .map(|sources| sources.iter().filter_map(|src| source_version_from_dto(&it.id, src)).collect())
        .unwrap_or_default()
}

fn source_version_from_dto(
    item: &str, src: &super::dto::MediaSourceDto,
) -> Option<crate::metadata::SourceVersion> {
    if src.streams.is_empty() {
        return None;
    }
    let mut v = crate::metadata::SourceVersion {
        id: src.id.clone(),
        name: src.name.clone().unwrap_or_default(),
        container: src.container.clone().unwrap_or_default(),
        bitrate: src.bitrate.unwrap_or(0) / 1_000,
        ..Default::default()
    };
    for st in &src.streams {
        match st.kind.as_str() {
            "Video" if v.vcodec.is_empty() => {
                v.vcodec = st.codec.clone().unwrap_or_default();
                v.width = st.width.unwrap_or(0) as i64;
                v.height = st.height.unwrap_or(0) as i64;
                v.video_fps = st.real_frame_rate.unwrap_or(0.0) as f64;
                v.dovi = dovi_from_stream(st);
            }
            "Audio" => {
                if v.acodec.is_empty() {
                    v.acodec = st.codec.clone().unwrap_or_default();
                }
                v.audio.push(convert_stream(item, src, st));
            }
            "Subtitle" => v.subs.push(convert_stream(item, src, st)),
            _ => {}
        }
    }
    Some(v)
}

/// The source whose tracks describe the item: the first that names any.
fn described_source(it: &BaseItemDto) -> Option<&super::dto::MediaSourceDto> {
    let sources = it.media_sources.as_ref()?;
    sources.iter().find(|s| !s.streams.is_empty()).or(sources.first())
}

/// What [`fill_streams`] will find in this item, counted for its card. `None` when the payload
/// names no stream at all.
pub(crate) fn stream_counts(it: &BaseItemDto) -> Option<crate::catalog::StreamCounts> {
    let source = described_source(it).filter(|s| !s.streams.is_empty())?;
    let count = |kind: &str| source.streams.iter().filter(|st| st.kind == kind).count() as u32;
    Some(crate::catalog::StreamCounts {
        audio: count("Audio"),
        subtitles: count("Subtitle"),
        versions: it.media_sources.iter().flatten().filter(|s| !s.streams.is_empty()).count() as u32,
    })
}

/// The `Media[0].Part[0].Stream[]` block of [`Detail`], filled from the first MediaSource that
/// carries streams. `part`/`vcodec`/`acodec` move ONLY here — for a leaf this is the item's own
/// record, and a show deliberately never gets them (see [`fetch_full`]).
fn fill_streams(it: &BaseItemDto, d: &mut Detail) {
    d.versions = versions_from_dto(it);
    let Some(src) = described_source(it) else { return };
    d.part = src.id.clone();
    d.container = src.container.clone().unwrap_or_default();
    d.file = src.path.clone().unwrap_or_default();
    d.size = src.size.unwrap_or(0);
    d.bitrate = src.bitrate.unwrap_or(0) / 1_000; // wire is bps, Detail is kbps
    for st in &src.streams {
        let s = convert_stream(&it.id, src, st);
        match st.kind.as_str() {
            "Video" => {
                if d.video.is_none() {
                    d.vcodec = st.codec.clone().unwrap_or_default();
                    d.width = st.width.unwrap_or(0) as i64;
                    d.height = st.height.unwrap_or(0) as i64;
                    d.video_resolution =
                        resolution_class(st.width.unwrap_or(0), st.height.unwrap_or(0));
                    d.video_fps = st.real_frame_rate.unwrap_or(0.0) as f64;
                    d.aspect_ratio = st
                        .aspect_ratio
                        .as_deref()
                        .and_then(parse_aspect)
                        .unwrap_or(0.0);
                    d.hdr = st
                        .video_range_type
                        .as_deref()
                        .is_some_and(|t| !t.eq_ignore_ascii_case("sdr"));
                    // The range's NAME, kept whole: `hdr` and `dovi` below each answer one question
                    // about it and discard which HDR it actually is, which is the one thing the meta
                    // row's badge has to say.
                    d.video_range = st.video_range_type.clone().unwrap_or_default();
                    d.dovi = dovi_from_stream(st);
                    d.video = Some(s);
                }
            }
            "Audio" => {
                if d.acodec.is_empty() {
                    d.acodec = st.codec.clone().unwrap_or_default();
                }
                d.audio.push(s);
            }
            "Subtitle" => d.subs.push(s),
            _ => {}
        }
    }
}

/// The video stream's Dolby Vision layering: the server's own configuration record when it sent
/// one, else [`dovi_from_range`].
///
/// Jellyfin 10.9+ reports the record its probe read (`DvProfile`, `DvBlSignalCompatibilityId`,
/// the present flags, level and version). With a profile in hand a single-layer file (P5, P8.x)
/// can be declared to the panel and plays as Dolby Vision; from the `VideoRangeType` string alone
/// a P8.1 is only "DV with an HDR10 base layer" and plays as HDR10.
///
/// A file with an enhancement layer keeps the string reading (its HDR10 base layer plays, a correct
/// picture), except an eligible Profile 7 with an HDR10-compatible base (id 6): that keeps its full
/// record, the feed converts it to single-layer 8.1 (`ff::DvP7Conversion`) and the panel is told
/// Profile 8.
fn dovi_from_stream(st: &super::dto::MediaStreamDto) -> Dovi {
    let profile = st.dv_profile.unwrap_or(0);
    let el = st.dv_el_present.unwrap_or(0) != 0;
    let bl_compat = st.dv_bl_compat.unwrap_or(0).max(0) as i64;
    // A dual layer keeps the string reading (its HDR10 base plays), EXCEPT the one shape the feed can
    // convert: Profile 7 with an HDR10-compatible base (id 6), which keeps its full record so
    // `Dovi::converts_to_p81` sees it and the panel gets Profile 8.1.
    if profile <= 0 || (el && !(profile == 7 && bl_compat == 6)) {
        return dovi_from_range(st.video_range_type.as_deref());
    }
    Dovi {
        present: true,
        profile: profile as i64,
        bl_compat,
        el_present: el,
        level: st.dv_level.unwrap_or(0).max(0) as i64,
        version: (
            st.dv_version_major.unwrap_or(0).max(0) as i64,
            st.dv_version_minor.unwrap_or(0).max(0) as i64,
        ),
        bl_present: st.dv_bl_present.unwrap_or(0) != 0,
        rpu_present: st.dv_rpu_present.unwrap_or(0) != 0,
    }
}

/// `VideoRangeType` → the Dolby Vision layering the play gate can act on.
///
/// Jellyfin names the base layer's cross-compatibility in the string (`DOVIWithHDR10`,
/// `DOVIWithHLG`, `DOVIWithSDR` → `bl_compat` 1 / 4 / 2) but the string never carries a profile
/// number. This is the FALLBACK for a server that sent no `DvProfile` ([`dovi_from_stream`]). The ONE spelling that does name the profile is bare `DOVI`: it says
/// the file declares NO HDR10, HLG or SDR base layer, which is exactly the shape of a
/// **Profile 5** (a single IPT-PQ layer with nothing an ordinary decoder can fall back on).
/// Reading it as profile 5 is not inventing a profile — it is the only reading consistent with
/// what the string says, and it makes the gate treat the file exactly as a Profile 5 item:
/// declared to the panel when the set supports DV, refused otherwise, never played as a bare
/// base layer.
///
/// **What the assumption costs.** If the file were actually a dual-layer Profile 7 whose base
/// layer Jellyfin failed to name (so it too shows as bare `DOVI`), we would declare it as
/// single-layer P5: the panel reads the base layer as IPT-PQ and shows a wrong picture, where
/// the honest `NotDv` fallback would have degraded to the (HDR10) base layer instead. The
/// `WithHDR10`/`WithHLG`/`WithSDR` spellings do NOT make this assumption: their base layer is
/// named and displayable, so `profile` stays 0 (unknown) and they play through that base layer
/// — the string cannot tell a single-layer P8 from a dual-layer P7, and the base layer is a
/// correct picture either way.
fn dovi_from_range(video_range_type: Option<&str>) -> Dovi {
    let Some(t) = video_range_type else {
        return Dovi::NONE;
    };
    let t = t.trim().to_ascii_uppercase();
    if !t.starts_with("DOVI") {
        return Dovi::NONE;
    }
    let (profile, bl_compat) = match t.as_str() {
        "DOVI" => (5, 0),         // no base layer at all = single-layer IPT-PQ (Profile 5)
        // HDR10 base layer; the HDR10+ and enhancement-layer spellings (Jellyfin 10.10+) still
        // name an HDR10-compatible base layer, which is what plays here.
        "DOVIWITHHDR10" | "DOVIWITHHDR10PLUS" | "DOVIWITHEL" | "DOVIWITHELHDR10PLUS" => (0, 1),
        "DOVIWITHSDR" => (0, 2),   // SDR base layer
        "DOVIWITHHLG" => (0, 4),   // HLG base layer
        _ => (0, 0),               // an unrecognised DOVI spelling: no profile the gate can name
    };
    Dovi {
        present: true,
        profile,
        bl_compat,
        el_present: false,
        ..Dovi::NONE
    }
}

/// `4k` / `1080` / `720` / `sd` — the hero badge's vocabulary, classified by frame height
/// exactly as the retired `Media.videoResolution` was (a 1918-pixel-wide scope film is 1080p).
fn resolution_class(width: i32, height: i32) -> String {
    // The class belongs to the SOURCE, and WIDTH is the half that fixes it: a "1080p" master is
    // 1920 wide whatever it is cropped to, while the height follows the aspect ratio. Reading the
    // height alone labelled every scope film one class low — a 1920x800 1080p came out 720, and a
    // 3840x1608 4K came out 1080 (#363).
    if width > 0 {
        return match width {
            w if w >= 3400 => "4k",
            w if w >= 1700 => "1080",
            w if w >= 1100 => "720",
            _ => "sd",
        }
        .to_string();
    }
    // A stream that does not report a width falls back to the old rule, so nothing that worked
    // stops working.
    match height {
        h if h >= 2000 => "4k",
        h if h >= 1000 => "1080",
        h if h >= 700 => "720",
        _ => "sd",
    }
    .to_string()
}

/// "16:9" or "2.35:1" → 1.78 / 2.35; a bare float string is accepted too. `None` = not said.
fn parse_aspect(s: &str) -> Option<f64> {
    if let Some((w, h)) = s.split_once(':') {
        let (w, h) = (w.parse::<f64>().ok()?, h.parse::<f64>().ok()?);
        (h > 0.0).then_some(w / h)
    } else {
        s.parse::<f64>().ok()
    }
}

/// One `MediaStream` → the app's `Stream`. `id` is the server's `index`, except that stream 0 gets
/// an id of its own ([`crate::metadata::stream_id_of`]): the player reads id 0 as "no track".
fn convert_stream(
    item: &str, src: &super::dto::MediaSourceDto, st: &super::dto::MediaStreamDto,
) -> Stream {
    let server_pick = match st.kind.as_str() {
        "Audio" => src.default_audio,
        "Subtitle" => src.default_subtitle,
        _ => None,
    };
    Stream {
        id: st.index.map_or(0, crate::metadata::stream_id_of),
        index: st.index.unwrap_or(0) as i64,
        key: subtitle_path(item, &src.id, st),
        can_normalize_loudness: false,
        language_tag: st.language.clone().unwrap_or_default(),
        // The Language column is the ISO code on both backends; the human line ("English") is
        // derived from it by the track menu's own naming, as it is for the "eng" language tag.
        lang: st.language.clone().unwrap_or_default(),
        lang_code: st.language.clone().unwrap_or_default(),
        codec: st.codec.clone().unwrap_or_default(),
        channels: st.channels.unwrap_or(0) as i64,
        layout: st.channel_layout.clone().unwrap_or_default(),
        bitrate: st.bit_rate.unwrap_or(0) / 1_000,
        profile: st.profile.clone().unwrap_or_default(),
        bit_depth: st.bit_depth.unwrap_or(0) as i64,
        chroma: String::new(), // Jellyfin does not report chroma subsampling per stream
        title: st.title.clone().unwrap_or_default(),
        sdh: st.is_sdh.unwrap_or(false),
        ad: false, // no standard field; a descriptive track reads as an ordinary one
        forced: st.is_forced,
        default: st.is_default,
        original: st.is_original.unwrap_or(false),
        external: st.is_external,
        selected: st.index.is_some() && st.index == server_pick,
    }
}

/// Where the server hands over a TEXT subtitle as a file of its own, whether it lies beside the film
/// or inside it (the server extracts that one). Empty for everything else. An ASS/SSA script is
/// asked for as itself, because a conversion would lose its styling; the rest come as SubRip.
fn subtitle_path(item: &str, source: &str, st: &super::dto::MediaStreamDto) -> String {
    let (Some(index), Some(codec)) = (st.index, st.codec.as_deref()) else { return String::new() };
    if st.kind != "Subtitle" || item.is_empty() || !crate::metadata::is_text_subtitle(codec) {
        return String::new();
    }
    let source = crate::route::media_source_id_for(item, source);
    let ext = match codec.to_ascii_lowercase().as_str() {
        "ass" => "ass",
        "ssa" => "ssa",
        _ => "srt",
    };
    format!("/Videos/{item}/{source}/Subtitles/{index}/0/Stream.{ext}")
}

/// Actor rows, in server order. The headshot is the person's own Primary image — a
/// server-relative path, so the poster pipeline treats it like any other art (the retired wire's
/// headshots arrived as absolute URLs and took a special path, this backend's never do).
fn cast_from_people(people: &[PersonDto]) -> Vec<Cast> {
    people
        .iter()
        .filter(|p| p.kind == "Actor" && !p.name.is_empty())
        .map(|p| Cast {
            tag: p.name.clone(),
            role: p.role.clone().unwrap_or_default(),
            thumb: person_thumb(p),
            id: 0, // the numeric person id has no counterpart, `tag_key` is the address
            tag_key: p.id.clone(),
        })
        .collect()
}

/// Guest stars, in server order. `People[].Type == "GuestStar"` is the billing distinction Jellyfin
/// uses to keep a per-episode guest apart from a series regular, so the two can sit on their own
/// rows rather than one blended list (issue #500).
fn guest_stars_from_people(people: &[PersonDto]) -> Vec<Cast> {
    people
        .iter()
        .filter(|p| p.kind == "GuestStar" && !p.name.is_empty())
        .map(|p| Cast {
            tag: p.name.clone(),
            role: p.role.clone().unwrap_or_default(),
            thumb: person_thumb(p),
            id: 0,
            tag_key: p.id.clone(),
        })
        .collect()
}

fn person_thumb(p: &PersonDto) -> String {
    match &p.primary_image_tag {
        Some(t) => format!("/Items/{}/Images/Primary?tag={t}", p.id),
        None => String::new(),
    }
}

/// The ids of `Genres`, index for index. Matched by name because the two arrays are separate
/// fields on the wire and nothing promises they share an order. Empty when no genre has one.
fn genre_ids(it: &BaseItemDto) -> Vec<String> {
    let ids: Vec<String> = it.genres.iter()
        .map(|name| it.genre_items.iter().find(|g| g.name == *name).map_or(String::new(), |g| g.id.clone()))
        .collect();
    if ids.iter().all(String::is_empty) { Vec::new() } else { ids }
}

/// The "Directed by …" line: one job's names, in order, deduped.
fn crew_names(people: &[PersonDto], job: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in people.iter().filter(|p| p.kind == job && !p.name.is_empty()) {
        if !out.contains(&p.name) {
            out.push(p.name.clone());
        }
    }
    out
}

/// Director + Writer folded into credits for the shelf's tail — `metadata::crew_credits`' exact
/// rule (one tile per person, jobs joined) over Jellyfin's one-array `People[]`.
fn crew_credits(people: &[PersonDto]) -> Vec<Cast> {
    let mut out: Vec<Cast> = Vec::new();
    for job in ["Director", "Writer"] {
        for p in people.iter().filter(|p| p.kind == job && !p.name.is_empty()) {
            match out.iter_mut().find(|c| c.tag == p.name) {
                Some(c) if !c.role.ends_with(job) => {
                    c.role.push_str(", ");
                    c.role.push_str(job);
                }
                Some(_) => {}
                None => out.push(Cast {
                    tag: p.name.clone(),
                    role: job.to_string(),
                    thumb: person_thumb(p),
                    id: 0,
                    tag_key: p.id.clone(),
                }),
            }
        }
    }
    out
}

fn episode_from_dto(it: &BaseItemDto) -> Episode {
    let (resume_ms, watched) = match &it.user_data {
        Some(ud) => (ud.playback_position_ticks / 10_000, ud.played),
        None => (0, false),
    };
    let (mut vcodec, mut acodec) = (String::new(), String::new());
    let mut part = String::new();
    if let Some(src) = it.media_sources.as_ref().and_then(|ss| ss.first()) {
        part = src.id.clone();
        for st in &src.streams {
            match st.kind.as_str() {
                "Video" if vcodec.is_empty() => vcodec = st.codec.clone().unwrap_or_default(),
                "Audio" if acodec.is_empty() => acodec = st.codec.clone().unwrap_or_default(),
                _ => {}
            }
        }
    }
    Episode {
        rk: it.id.clone(),
        index: it.index_number.unwrap_or(0) as i64,
        season: it.parent_index.unwrap_or(0) as i64,
        title: it.name.clone(),
        summary: it.overview.clone().unwrap_or_default(),
        aired: it
            .premiere_date
            .as_deref()
            .map(crate::ui::fmt::day_of)
            .unwrap_or_default(),
        dur_ms: it.run_time_ticks.unwrap_or(0) / 10_000,
        thumb: match it.image_tags.get("Primary") {
            Some(t) => format!("/Items/{}/Images/Primary?tag={t}", it.id),
            None => String::new(),
        },
        resume_ms,
        watched,
        part,
        rating: it.official_rating.clone().unwrap_or_default(),
        vcodec,
        acodec,
    }
}

pub(crate) fn season_from_dto(it: &BaseItemDto) -> Season {
    let leaf = it.child_count.unwrap_or(0);
    let unplayed = it
        .user_data
        .as_ref()
        .and_then(|ud| ud.unplayed_item_count)
        .unwrap_or(leaf);
    Season {
        rk: it.id.clone(),
        index: it.index_number.unwrap_or(0) as i64,
        title: it.name.clone(),
        leaf_count: leaf,
        viewed_leaf_count: leaf - unplayed,
    }
}

/// `MediaSegments` → the player's intro/credits markers. Only Intro and Outro survive — the
/// Skip pill's vocabulary — and a degenerate range is dropped rather than offered, the rule
/// `metadata::convert_markers` states and its tests pin.
fn convert_segments(s: &super::dto::SegmentsResult) -> Vec<crate::metadata::Marker> {
    s.items
        .iter()
        .filter_map(|seg| {
            let kind = match seg.kind.as_str() {
                "Intro" => crate::metadata::MarkerKind::Intro,
                "Outro" => crate::metadata::MarkerKind::Credits,
                _ => return None,
            };
            let (start_ms, end_ms) = (seg.start_ticks / 10_000, seg.end_ticks / 10_000);
            (end_ms > start_ms && start_ms >= 0).then_some(crate::metadata::Marker {
                kind,
                start_ms,
                end_ms,
                final_seg: false, // Jellyfin does not mark the final segment
            })
        })
        .collect()
}

/// The MDBList plugin's cached ratings → the hero's named sources.
///
/// **Only sources this client can NAME survive**, because the caption is the whole attribution:
/// printing the plugin's raw slug ("myanimelist") as if it were a provider's own spelling is a
/// smaller lie than dropping it, but the row's rule since #317 is that a source is either stated
/// correctly or not stated. An unknown slug is therefore dropped, never guessed at.
///
/// The score is divided by ten because `metadata::Rating` holds every provider on the app's one
/// 0-10 scale (a 91% tomato arrives as 9.1); the plugin's `score` is the normalised 0-100, so 72
/// becomes 7.2 and the formatter prints it back as 72%. Zero is dropped: a provider with no data
/// is what the plugin sends for a source it has nothing for, and "0%" is a verdict, not absence.
fn named_ratings(cached: &super::dto::MdbListCached) -> Vec<Rating> {
    cached
        .ratings
        .iter()
        .filter_map(|r| {
            let (art, critic) = match r.source.trim().to_ascii_lowercase().as_str() {
                "imdb" => (RatingArt::Imdb, false),
                "tmdb" => (RatingArt::Tmdb, false),
                "trakt" => (RatingArt::Trakt, false),
                // The plugin's own slugs for Rotten Tomatoes' two readings. Neither carries a
                // verdict: which tomato a percentage earns is a threshold the plugin computes for
                // its web UI and does not send, so these name the source and state the number.
                "tomatoes" => (RatingArt::TomatoScore, true),
                "popcorn" => (RatingArt::PopcornScore, false),
                "metacritic" => (RatingArt::Metacritic, true),
                "letterboxd" => (RatingArt::Letterboxd, false),
                "rogerebert" => (RatingArt::RogerEbert, true),
                "myanimelist" => (RatingArt::MyAnimeList, false),
                "anilist" => (RatingArt::AniList, false),
                _ => return None,
            };
            let score = r.score.filter(|s| s.is_finite() && *s > 0.0)?;
            Some(Rating {
                art,
                value: (score / 10.0).clamp(0.0, 10.0),
                critic,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A leaf detail record as a 10.11 server sends it (shape verified live; values trimmed).
    const DETAIL_JSON: &str = r#"{
        "Id": "m1", "Name": "Big Buck Bunny", "Type": "Movie", "ProductionYear": 2008,
        "Overview": "A giant rabbit takes revenge.", "Taglines": ["Watch out."],
        "OfficialRating": "PG", "RunTimeTicks": 596000000,
        "PremiereDate": "2008-05-30T00:00:00.0000000Z",
        "Genres": ["Animation", "Comedy"], "ProductionLocations": ["Netherlands"],
        "ImageTags": {"Primary": "ptag"}, "BackdropImageTags": ["btag"],
        "UserData": {"Played": false, "PlayCount": 0, "PlaybackPositionTicks": 150000000},
        "People": [
            {"Name": "Sacha Goedegebure", "Id": "p1", "Type": "Director", "PrimaryImageTag": "dt"},
            {"Name": "Bunny", "Id": "p2", "Role": "Himself", "Type": "Actor", "PrimaryImageTag": "at"}
        ],
        "Chapters": [
            {"Name": "Opening", "StartPositionTicks": 0},
            {"Name": "The rabbit", "StartPositionTicks": 600000000, "ImageTag": "ctag"},
            {"Name": "Credits", "StartPositionTicks": 900000000, "ImageTag": null}
        ],
        "MediaSources": [{
            "Id": "ms1", "Container": "mkv", "Path": "/media/bbb.mkv",
            "Size": 732042240, "Bitrate": 98280000,
            "MediaStreams": [
                {"Type": "Video", "Codec": "hevc", "Index": 0, "Width": 3840, "Height": 1608,
                 "RealFrameRate": 24.0, "AspectRatio": "2.40:1", "VideoRangeType": "HDR10",
                 "BitRate": 95000000, "Profile": "Main 10", "BitDepth": 10},
                {"Type": "Audio", "Codec": "eac3", "Index": 1, "Language": "eng",
                 "DisplayTitle": "English - EAC3 - 5.1 - Default", "Channels": 6,
                 "ChannelLayout": "5.1", "IsDefault": true, "IsForced": false, "IsExternal": false},
                {"Type": "Subtitle", "Codec": "subrip", "Index": 2, "Language": "spa",
                 "DisplayTitle": "Spanish - SUBRIP", "IsDefault": false, "IsForced": false,
                 "IsExternal": true, "IsHearingImpaired": false}
            ]
        }]
    }"#;

    /// An episode as the same server sends it: the leaf plus the series it belongs to.
    const EPISODE_JSON: &str = r#"{
        "Id": "e2", "Name": "Second", "Type": "Episode", "SeriesId": "series9",
        "SeriesName": "The Show", "ParentIndexNumber": 1, "IndexNumber": 2,
        "MediaSources": [{"Id": "ms1", "Container": "mkv", "MediaStreams": [
            {"Type": "Video", "Codec": "h264", "Index": 0, "Width": 1920, "Height": 1080},
            {"Type": "Audio", "Codec": "aac", "Index": 1, "Language": "spa"}
        ]}]
    }"#;

    /// Jellyfin numbers the files beside a film first, so the first external subtitle is stream 0
    /// (#646). It must be a track the player can hold, since id 0 is its "no track", while the file
    /// is still asked for by the server's own number.
    #[test]
    fn a_generic_chapter_title_is_no_title_and_a_real_one_stays() {
        for generic in [
            "Chapter 3", "Capítulo 12", " Capitulo 4", "Cap\u{c3}\u{ad}tulo 5", "Capí\u{ad}tulo 6",
            "CHAPTER 07", "Chapter.8", "Chapter9", "Capitolo 1", "Chapitre 2", "Scene 3", "Escena 4",
            "Chapter 3 - 0 Hr 12 Min", "(03)00:12:34:05", "00:12:34.500", "7", "Chapter", "", "  ",
        ] {
            assert_eq!(chapter_own_name(generic), "", "{generic:?}");
        }
        for (raw, own) in [
            ("End Credits", "End Credits"),
            ("Chapter 8 - Credits", "Credits"),
            ("12. End Credits", "End Credits"),
            ("Scene of the Crime", "Scene of the Crime"),
            ("Chapters of Dune", "Chapters of Dune"),
            ("Chapter 3rd", "Chapter 3rd"),
            ("2 Fast", "2 Fast"),
            ("Глава 3: Лес", "Лес"),
            ("第一章", "第一章"),
        ] {
            assert_eq!(chapter_own_name(raw), own, "{raw:?}");
        }
    }

    #[test]
    fn an_external_subtitle_at_stream_zero_is_a_track_and_not_off() {
        let it: BaseItemDto = serde_json::from_str(
            r#"{"Id": "m1", "Name": "Film", "Type": "Movie", "MediaSources": [{
                "Id": "m1", "Container": "mkv", "DefaultSubtitleStreamIndex": 0, "MediaStreams": [
                    {"Type": "Subtitle", "Codec": "subrip", "Index": 0, "Language": "eng", "IsExternal": true},
                    {"Type": "Video", "Codec": "h264", "Index": 1},
                    {"Type": "Audio", "Codec": "ac3", "Index": 2, "Language": "spa"},
                    {"Type": "Subtitle", "Codec": "subrip", "Index": 3, "Language": "spa"}
                ]}]}"#,
        )
        .unwrap();
        let versions = versions_from_dto(&it);
        let external = &versions[0].subs[0];
        assert!(external.selected, "the server names this one for the user");
        assert!(external.id > 0, "id 0 would read as Off");
        assert_eq!(external.key, "/Videos/m1/m1/Subtitles/0/0/Stream.srt");
        assert_eq!(crate::metadata::stream_index_of(external.id), Some(0));
        assert_eq!((versions[0].audio[0].id, versions[0].subs[1].id), (2, 3), "the rest keep their number");
        assert_eq!(crate::metadata::stream_index_of(0), None, "no track names no stream");
        assert_eq!(crate::metadata::stream_index_of(-1), None);
    }

    /// The extras shelf reads Jellyfin's own kind names into the app's subtypes, and an extra with
    /// no media source still plays by its item id.
    /// Every `MediaSources[]` entry is carried, primary first, with its own codecs and tracks
    /// (issue #453). A source with no streams is skipped: it has nothing a gate could read.
    #[test]
    fn versions_carry_each_media_source() {
        let it: BaseItemDto = serde_json::from_str(
            r#"{
                "Id": "m1", "Name": "Film", "Type": "Movie",
                "MediaSources": [
                    {"Id": "ms-4k", "Name": "4K HDR", "Container": "mkv", "Bitrate": 80000000,
                     "MediaStreams": [
                        {"Type": "Video", "Codec": "hevc", "Width": 3840, "Height": 2160,
                         "RealFrameRate": 23.976, "VideoRangeType": "DOVIWithHDR10"},
                        {"Type": "Audio", "Codec": "truehd", "Channels": 8},
                        {"Type": "Subtitle", "Codec": "pgs"}]},
                    {"Id": "ms-1080", "Container": "mp4", "Bitrate": 8000000,
                     "MediaStreams": [
                        {"Type": "Video", "Codec": "h264", "Width": 1920, "Height": 1080},
                        {"Type": "Audio", "Codec": "aac", "Channels": 2}]},
                    {"Id": "ms-empty", "MediaStreams": []}
                ]
            }"#,
        )
        .unwrap();
        let versions = versions_from_dto(&it);
        assert_eq!(versions.len(), 2, "the empty source names no codec and no track");
        assert_eq!(versions[0].id, "ms-4k");
        assert_eq!(versions[0].name, "4K HDR");
        assert_eq!(versions[0].vcodec, "hevc");
        assert_eq!(versions[0].acodec, "truehd");
        assert_eq!(versions[0].audio.len(), 1);
        assert_eq!(versions[0].subs.len(), 1);
        assert!(versions[0].dovi.present, "DOVIWithHDR10 carries Dolby Vision");
        assert_eq!(versions[0].bitrate, 80_000, "wire bps to kbps");
        assert_eq!(versions[1].id, "ms-1080");
        assert_eq!(versions[1].vcodec, "h264");
        assert_eq!(versions[1].container, "mp4");
    }

    #[test]
    fn extras_carry_their_subtype_part_length_and_rate() {
        let items: Vec<BaseItemDto> = serde_json::from_str(
            r#"[
                {"Id":"sf1","Name":"Making of","Type":"Video","ExtraType":"BehindTheScenes",
                 "RunTimeTicks":600000000,"ImageTags":{"Primary":"p1"},
                 "MediaSources":[{"Id":"ms1","Bitrate":4000000,"MediaStreams":[
                    {"Type":"Video","Codec":"h264"},{"Type":"Audio","Codec":"aac"}]}]},
                {"Id":"t1","Name":"Trailer","Type":"Trailer"},
                {"Id":"d1","Name":"Gag reel","Type":"Video","ExtraType":"DeletedScene"},
                {"Id":"f1","Name":"The shoot","Type":"Video","ExtraType":"Featurette"}
            ]"#,
        )
        .unwrap();
        let extras = extras_from_dto(items);
        assert_eq!(extras.len(), 4);
        assert_eq!(extras[0].subtype, "behindTheScenes");
        assert_eq!(extras[0].part, "ms1");
        assert_eq!(extras[0].dur_ms, 60_000);
        assert_eq!(extras[0].bitrate, 4_000, "bps in, kbps out");
        assert_eq!(extras[0].vcodec, "h264");
        assert_eq!(extras[0].acodec, "aac");
        assert!(extras[0].thumb.ends_with("?tag=p1"));
        assert!(extras[1].is_trailer());
        assert_eq!(extras[1].part, "t1", "no source: the item id is the part");
        assert_eq!(extras[2].subtype, "deletedScene");
        assert_eq!(extras[3].subtype, "featurette");
    }

    /// #370: the plugin's cached sources become the hero's named rows, on the app's one 0-10
    /// scale. A source this client cannot NAME is dropped rather than captioned with the plugin's
    /// raw slug, and a source with no score is dropped rather than printed as 0%.
    #[test]
    fn the_plugins_named_sources_land_on_the_apps_scale_and_unknown_ones_are_dropped() {
        let cached: super::super::dto::MdbListCached = serde_json::from_str(
            r#"{"hasCache":true,"ratings":[
                {"source":"imdb","value":7.2,"score":72},
                {"source":"trakt","score":74},
                {"source":"tomatoes","score":68},
                {"source":"popcorn","score":73},
                {"source":"metacritic","score":"N/A"},
                {"source":"tvdb","score":80},
                {"source":"letterboxd","score":0}
            ]}"#,
        )
        .unwrap();
        let rows = named_ratings(&cached);
        let seen: Vec<(RatingArt, f64)> = rows.iter().map(|r| (r.art, r.value)).collect();
        assert_eq!(
            seen,
            vec![
                (RatingArt::Imdb, 7.2),
                (RatingArt::Trakt, 7.4),
                (RatingArt::TomatoScore, 6.8),
                (RatingArt::PopcornScore, 7.3),
            ],
            "the plugin's 0-100 score halved onto the app's 0-10 scale, named sources only"
        );
        // No art for any of them: the plugin does not send the verdict a mark would state.
        assert!(rows.iter().all(|r| r.art != RatingArt::TomatoFresh));
    }

    /// A server without the plugin: the client folds the 404 to an empty list, so the detail's
    /// ratings are exactly the community score it always had.
    #[test]
    fn no_plugin_adds_no_row_to_the_ratings() {
        let empty = super::super::dto::MdbListCached::default();
        assert!(named_ratings(&empty).is_empty());
    }

    /// The plan asks the server for what follows off `show_rk`, so a leaf resolved cold (which is
    /// every episode after the first of a run) must still name its series.
    #[test]
    fn the_playing_item_names_the_series_the_plan_asks_for_what_follows() {
        let it: BaseItemDto = serde_json::from_str(EPISODE_JSON).unwrap();
        let p = playing_item_from_dto(&it, ServerId::from_raw(0), "e2", Vec::new());
        assert_eq!(p.show_rk, "series9");
        assert_eq!(p.rk, "e2");
        assert_eq!(p.audio.len(), 1);
    }

    /// #363: the class is a property of the source, and width is what fixes it. A scope film
    /// crops its height, so the height alone labelled every one of them a class too low.
    #[test]
    fn the_resolution_class_is_read_off_the_width_not_the_cropped_height() {
        assert_eq!(resolution_class(1920, 800), "1080", "a 1080p scope film is not 720");
        assert_eq!(resolution_class(3840, 1608), "4k", "a 4K scope film is not 1080");
        assert_eq!(resolution_class(1280, 720), "720");
        assert_eq!(resolution_class(720, 480), "sd");
        // A stream that does not report a width keeps the old answer.
        assert_eq!(resolution_class(0, 1080), "1080");
        assert_eq!(resolution_class(0, 720), "720");
        assert_eq!(resolution_class(0, 0), "sd");
    }

    #[test]
    fn a_finished_series_carries_the_year_its_run_ended() {
        // `EndDate` is what a 10.11 server sends for a show whose run is over, in the same ISO shape
        // as `PremiereDate`. Until now the only reader was a person's death date.
        let finished = DETAIL_JSON
            .replace(r#""Type": "Movie""#, r#""Type": "Series""#)
            .replace(
                r#""ProductionYear": 2008,"#,
                r#""ProductionYear": 2021, "EndDate": "2024-11-08T00:00:00.0000000Z","#,
            );
        let it: BaseItemDto = serde_json::from_str(&finished).unwrap();
        let d = detail_from_dto(&it, ServerId::from_raw(0));
        assert!(d.is_show);
        assert_eq!(d.year, 2021);
        assert_eq!(d.end_year, 2024, "EndDate did not reach the detail");

        // A show still running sends no EndDate, which must read as zero and not as the premiere.
        let ongoing = DETAIL_JSON.replace(r#""Type": "Movie""#, r#""Type": "Series""#);
        let it: BaseItemDto = serde_json::from_str(&ongoing).unwrap();
        let d = detail_from_dto(&it, ServerId::from_raw(0));
        assert_eq!(d.end_year, 0);
    }

    #[test]
    fn a_leaf_record_maps_the_whole_detail() {
        let it: BaseItemDto = serde_json::from_str(DETAIL_JSON).unwrap();
        let d = detail_from_dto(&it, ServerId::from_raw(0));
        assert_eq!(d.kind, "movie");
        assert!(!d.is_show);
        assert_eq!(d.title, "Big Buck Bunny");
        assert_eq!(d.year, 2008);
        assert_eq!(d.tagline, "Watch out.");
        assert_eq!(d.aired, "2008-05-30");
        assert_eq!(d.dur_ms, 59_600);
        assert_eq!(d.resume_ms, 15_000);
        assert!(!d.watched);
        assert_eq!(d.genres, vec!["Animation", "Comedy"]);
        assert_eq!(d.countries, vec!["Netherlands"]);
        assert_eq!(d.directors, vec!["Sacha Goedegebure"]);
        assert_eq!(d.cast.len(), 1);
        assert_eq!(d.cast[0].role, "Himself");
        assert_eq!(d.cast[0].thumb, "/Items/p2/Images/Primary?tag=at");
        assert_eq!(d.crew.len(), 1);
        assert_eq!(d.crew[0].role, "Director");
        assert_eq!(d.chapters.len(), 3);
        // Addressed by its 0-based place. One the server extracted nothing for asks for nothing.
        assert_eq!(d.chapters[1].thumb, "/Items/m1/Images/Chapter/1?tag=ctag");
        assert_eq!((d.chapters[0].thumb.as_str(), d.chapters[2].thumb.as_str()), ("", ""));
        assert_eq!(d.thumb, "/Items/m1/Images/Primary?tag=ptag");
        assert_eq!(d.art, "/Items/m1/Images/Backdrop/0");

        // the playable block
        assert_eq!(d.part, "ms1");
        assert_eq!(d.vcodec, "hevc");
        assert_eq!(d.acodec, "eac3");
        assert_eq!(d.container, "mkv");
        assert_eq!(d.file, "/media/bbb.mkv");
        assert_eq!(d.size, 732042240);
        assert_eq!(d.bitrate, 98_280); // bps → kbps
        assert_eq!(d.width, 3840);
        assert_eq!(d.height, 1608);
        assert_eq!(d.video_resolution, "4k"); // 3840 wide; the 1608 lines are the scope crop (#363)
        assert!((d.video_fps - 24.0).abs() < 0.01);
        assert!((d.aspect_ratio - 2.4).abs() < 0.01);
        assert!(d.hdr);
        assert!(!d.dovi.present); // "HDR10" is not a DOVI range
        assert_eq!(d.audio.len(), 1);
        assert_eq!(d.audio[0].index, 1);
        assert!(d.audio[0].default);
        assert_eq!(d.subs.len(), 1);
        assert!(d.subs[0].external);
        assert!(d.subs[0].sidecar_renderable(), "an external text track can be picked on direct play");
        assert_eq!(d.subs[0].key, "/Videos/m1/ms1/Subtitles/2/0/Stream.srt");
        assert!(d.audio[0].key.is_empty());
    }

    #[test]
    fn a_subtitle_path_keeps_a_script_styled_and_skips_what_is_not_text() {
        let path = |json: &str| subtitle_path("m1", "", &serde_json::from_str(json).unwrap());
        assert_eq!(
            path(r#"{"Type":"Subtitle","Codec":"ass","Index":4}"#),
            "/Videos/m1/m1/Subtitles/4/0/Stream.ass"
        );
        assert!(path(r#"{"Type":"Subtitle","Codec":"pgssub","Index":4}"#).is_empty());
        assert!(path(r#"{"Type":"Audio","Codec":"aac","Index":1}"#).is_empty());
    }

    #[test]
    fn a_dovi_range_derives_the_dv_layering() {
        let it: BaseItemDto = serde_json::from_str(
            r#"{"Id":"d1","Name":"DV","Type":"Movie",
                "MediaSources":[{"Id":"ms2","Container":"mkv","MediaStreams":[
                    {"Type":"Video","Codec":"hevc","Index":0,"Width":3840,"Height":2160,
                     "VideoRangeType":"DOVIWithHDR10"}]}]}"#,
        )
        .unwrap();
        let d = detail_from_dto(&it, ServerId::from_raw(0));
        assert!(d.dovi.present);
        assert_eq!(d.dovi.bl_compat, 1); // HDR10 base layer
        assert_eq!(d.dovi.profile, 0); // a named base layer names no profile
        assert!(!d.dovi.el_present);
        assert!(d.hdr);

        // bare DOVI declares no compatible base layer at all — read as Profile 5 (see the note)
        let it: BaseItemDto = serde_json::from_str(
            r#"{"Id":"d2","Name":"DV5","Type":"Movie",
                "MediaSources":[{"Id":"ms3","MediaStreams":[
                    {"Type":"Video","Codec":"hevc","Index":0,"VideoRangeType":"DOVI"}]}]}"#,
        )
        .unwrap();
        let d = detail_from_dto(&it, ServerId::from_raw(0));
        assert!(d.dovi.present);
        assert_eq!(d.dovi.bl_compat, 0);
        assert_eq!(d.dovi.profile, 5);

        // the two other named base layers map to their compat ids, and non-DOVI stays silent
        for (range, compat) in [("DOVIWithHLG", 4), ("DOVIWithSDR", 2)] {
            let it: BaseItemDto = serde_json::from_str(&format!(
                r#"{{"Id":"d3","Name":"DV","Type":"Movie",
                    "MediaSources":[{{"Id":"ms4","MediaStreams":[
                        {{"Type":"Video","Codec":"hevc","Index":0,"VideoRangeType":"{range}"}}]}}]}}"#
            ))
            .unwrap();
            let d = detail_from_dto(&it, ServerId::from_raw(0));
            assert!(d.dovi.present, "range {range}");
            assert_eq!(d.dovi.bl_compat, compat, "range {range}");
        }

        let it: BaseItemDto = serde_json::from_str(
            r#"{"Id":"d4","Name":"SDR","Type":"Movie",
                "MediaSources":[{"Id":"ms5","MediaStreams":[
                    {"Type":"Video","Codec":"hevc","Index":0,"VideoRangeType":"SDR"}]}]}"#,
        )
        .unwrap();
        let d = detail_from_dto(&it, ServerId::from_raw(0));
        assert!(!d.dovi.present);
    }

    /// Bare `DOVI` is the whole point of issue #77: it names no base layer, so it must never
    /// fall through to `NotDv` (feeding IPT-PQ to an ordinary HEVC decoder shows wrong colours).
    /// The converter reads it as Profile 5, so the plan carries it to the same decision a Profile 5
    /// item gets: declared to the panel when we say so, refused otherwise.
    #[test]
    fn a_bare_dovi_range_is_declared_as_profile_5_not_played_as_a_base_layer() {
        use crate::metadata::DvPresentation;
        use crate::webos::caps::DvCapability::Supported;

        let dovi = dovi_from_range(Some("DOVI"));
        assert_eq!((dovi.profile, dovi.bl_compat, dovi.el_present), (5, 0, false));
        assert!(dovi.base_layer_unusable(), "IPT-PQ has no base layer to fall back on");

        // withheld signal (or unconfirmed support): refuse, never NotDv
        assert_eq!(
            dovi.presentation(false, Supported, true),
            DvPresentation::Refuse("no cross-compatible base layer")
        );
        assert_eq!(dovi.presentation(false, Supported, true).declared(), None);

        // signal + confirmed support + hevc: declare Profile 5 to the panel
        let declared = dovi.presentation(true, Supported, true).declared();
        assert_eq!(declared.map(|n| n.profile_id), Some(5));
    }

    fn video_stream(json: &str) -> crate::jellyfin::dto::MediaStreamDto {
        serde_json::from_str(json).expect("stream parses")
    }

    #[test]
    fn the_servers_dv_record_names_the_profile_so_a_p8_declares() {
        use crate::webos::caps::DvCapability::Supported;
        // The video stream a Jellyfin 12.4 server returned for a P8.1 + HDR10+ WEB-DL (#field
        // report): the string alone read as "DV, profile unknown, no base layer named" and the
        // file played as plain HDR10 at best.
        let st = video_stream(
            r#"{"Type":"Video","Codec":"hevc","VideoRangeType":"DOVIWithHDR10Plus",
                "DvVersionMajor":1,"DvVersionMinor":0,"DvProfile":8,"DvLevel":6,
                "RpuPresentFlag":1,"ElPresentFlag":0,"BlPresentFlag":1,
                "DvBlSignalCompatibilityId":1}"#,
        );
        let dovi = dovi_from_stream(&st);
        assert!(dovi.present);
        assert_eq!(dovi.profile, 8);
        assert_eq!(dovi.bl_compat, 1);
        assert_eq!(dovi.level, 6);
        assert_eq!(dovi.version, (1, 0));
        assert!(dovi.bl_present && dovi.rpu_present && !dovi.el_present);
        let declared = dovi.presentation(true, Supported, true).declared();
        assert_eq!(declared.map(|n| n.profile_id), Some(8));
    }

    #[test]
    fn a_profile_7_with_an_hdr10_base_is_declared_as_single_layer_8_1() {
        use crate::webos::caps::DvCapability::Supported;
        // A UHD Blu-ray remux: the feed drops the enhancement layer and converts the RPUs, so the
        // panel is told Profile 8, ONE layer (never "dual", which arms a secure path we cannot meet).
        let st = video_stream(
            r#"{"Type":"Video","Codec":"hevc","VideoRangeType":"DOVIWithEL",
                "DvProfile":7,"ElPresentFlag":1,"BlPresentFlag":1,"RpuPresentFlag":1,
                "DvBlSignalCompatibilityId":6}"#,
        );
        let dovi = dovi_from_stream(&st);
        assert!(dovi.present && dovi.el_present);
        assert_eq!((dovi.profile, dovi.bl_compat), (7, 6));
        assert!(dovi.converts_to_p81());
        assert!(!dovi.base_layer_unusable());
        let declared = dovi.presentation(true, Supported, true).declared().expect("declared");
        assert_eq!((declared.profile_id, declared.track_type), (8, "single"));
        // not HEVC: nothing to convert, so the dual layer stays refused
        assert_eq!(dovi.presentation(true, Supported, false).refusal(), Some("dual-layer"));
    }

    #[test]
    fn any_other_dual_layer_keeps_playing_its_base_layer() {
        use crate::webos::caps::DvCapability::Supported;
        // Profile 7 whose base is not the HDR10 one (id 2): not convertible, so the record must not
        // turn a file that played (as its base layer) into one that is refused.
        let st = video_stream(
            r#"{"Type":"Video","Codec":"hevc","VideoRangeType":"DOVIWithEL",
                "DvProfile":7,"ElPresentFlag":1,"BlPresentFlag":1,"RpuPresentFlag":1,
                "DvBlSignalCompatibilityId":2}"#,
        );
        let dovi = dovi_from_stream(&st);
        assert!(dovi.present && !dovi.el_present);
        assert_eq!(dovi.profile, 0);
        assert!(!dovi.converts_to_p81());
        assert_eq!(dovi.presentation(true, Supported, true).declared(), None);
    }

    #[test]
    fn without_a_record_the_string_reading_is_unchanged() {
        let st = video_stream(r#"{"Type":"Video","Codec":"hevc","VideoRangeType":"DOVIWithHDR10"}"#);
        assert_eq!(dovi_from_stream(&st), dovi_from_range(Some("DOVIWithHDR10")));
        let sdr = video_stream(r#"{"Type":"Video","Codec":"hevc","VideoRangeType":"SDR"}"#);
        assert_eq!(dovi_from_stream(&sdr), Dovi::NONE);
        // The HDR10+ spelling names an HDR10 base layer too.
        assert_eq!(dovi_from_range(Some("DOVIWithHDR10Plus")).bl_compat, 1);
    }

    #[test]
    fn dovi_from_range_pins_the_honest_partial_record() {
        // the detail path above covers the mapping end-to-end; this pins the shared helper the
        // `playing_item` path uses: a named base layer keeps profile 0 (unknown), bare `DOVI`
        // reads as Profile 5, and a non-DOVI or absent range reads as no DV at all.
        assert_eq!(dovi_from_range(Some("DOVIWithHDR10")).bl_compat, 1);
        assert_eq!(dovi_from_range(Some("doviwithhlg")).bl_compat, 4); // case-insensitive
        assert_eq!(dovi_from_range(Some("DOVI")).bl_compat, 0);
        assert_eq!(dovi_from_range(Some("DOVI")).profile, 5);
        assert!(dovi_from_range(Some("DOVIWithHDR10")).present);
        assert_eq!(dovi_from_range(Some("DOVIWithHDR10")).profile, 0);
        assert!(!dovi_from_range(Some("DOVIWithHDR10")).el_present);
        assert_eq!(dovi_from_range(Some("HDR10")), Dovi::NONE);
        assert_eq!(dovi_from_range(Some("HDR10Plus")), Dovi::NONE);
        assert_eq!(dovi_from_range(None), Dovi::NONE);
    }

    #[test]
    fn a_jellyfin_leaf_owns_a_file_so_the_languages_column_is_available() {
        // Issue #33: the Languages MORE panel is gated on `Detail::has_own_file()` (a non-empty
        // `part`). On Jellyfin a leaf's `part` is the MediaSource id, not a path, so a movie with
        // media sources MUST own a file and enable Languages; a show container has no file of its
        // own and hides the column BY DESIGN.
        let it: BaseItemDto = serde_json::from_str(
            r#"{"Id":"m1","Name":"Movie","Type":"Movie",
                "MediaSources":[{"Id":"ms1","MediaStreams":[
                    {"Type":"Video","Codec":"hevc","Index":0}]}]}"#,
        )
        .unwrap();
        let d = detail_from_dto(&it, ServerId::from_raw(0));
        assert!(d.has_own_file(), "a Jellyfin movie with a media source owns a file");

        let show: BaseItemDto = serde_json::from_str(
            r#"{"Id":"s1","Name":"Show","Type":"Series","ChildCount":3}"#,
        )
        .unwrap();
        let d = detail_from_dto(&show, ServerId::from_raw(0));
        assert!(!d.has_own_file(), "a Jellyfin show has no file of its own");
    }

    #[test]
    fn a_show_counts_watched_through_the_complement() {
        let it: BaseItemDto = serde_json::from_str(
            r#"{"Id":"s1","Name":"Show","Type":"Series","ChildCount":10,
                "UserData":{"Played":false,"PlayCount":0,"PlaybackPositionTicks":0,
                            "UnplayedItemCount":3}}"#,
        )
        .unwrap();
        let d = detail_from_dto(&it, ServerId::from_raw(0));
        assert_eq!(d.kind, "show");
        assert!(!d.watched); // 7 of 10 viewed
        // A show's own playable fields stay EMPTY — the play path reads "show" off them.
        assert!(d.part.is_empty());
    }

    #[test]
    fn seasons_and_episodes_map_their_counts_and_units() {
        let season: BaseItemDto = serde_json::from_str(
            r#"{"Id":"se1","Name":"Season 1","Type":"Season","IndexNumber":1,"ChildCount":8,
                "UserData":{"Played":false,"PlayCount":0,"PlaybackPositionTicks":0,
                            "UnplayedItemCount":8}}"#,
        )
        .unwrap();
        let s = season_from_dto(&season);
        assert_eq!((s.index, s.leaf_count, s.viewed_leaf_count), (1, 8, 0));

        let ep: BaseItemDto = serde_json::from_str(
            r#"{"Id":"e1","Name":"Pilot","Type":"Episode","IndexNumber":1,"ParentIndexNumber":1,
                "RunTimeTicks":26400000000,"PremiereDate":"2020-01-01T00:00:00Z",
                "ImageTags":{"Primary":"et"},
                "UserData":{"Played":true,"PlayCount":1,"PlaybackPositionTicks":0},
                "MediaSources":[{"Id":"ms9","MediaStreams":[
                    {"Type":"Video","Codec":"h264"},{"Type":"Audio","Codec":"aac"}]}]}"#,
        )
        .unwrap();
        let e = episode_from_dto(&ep);
        assert_eq!(e.rk, "e1");
        assert_eq!(e.dur_ms, 2_640_000);
        assert!(e.watched);
        assert_eq!(e.part, "ms9");
        assert_eq!(e.vcodec, "h264");
        assert_eq!(e.acodec, "aac");
        assert_eq!(e.thumb, "/Items/e1/Images/Primary?tag=et");
    }

    #[test]
    fn only_intro_and_outro_segments_become_markers() {
        let s: super::super::dto::SegmentsResult = serde_json::from_str(
            r#"{"Items":[
                {"Type":"Intro","StartTicks":50000000,"EndTicks":900000000},
                {"Type":"Commercial","StartTicks":1000000000,"EndTicks":2000000000},
                {"Type":"Outro","StartTicks":50000000000,"EndTicks":54000000000},
                {"Type":"Intro","StartTicks":900,"EndTicks":100}
            ]}"#,
        )
        .unwrap();
        let m = convert_segments(&s);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].kind, crate::metadata::MarkerKind::Intro);
        assert_eq!((m[0].start_ms, m[0].end_ms), (5_000, 90_000));
        assert_eq!(m[1].kind, crate::metadata::MarkerKind::Credits);
    }

    /// #317: Jellyfin names no score source, so the one score it does send is shown as itself.
    /// The row says what the server said (0-10, one decimal) and claims no provider: printing the
    /// same number under an IMDb and a TMDb logo would be inventing an attribution the payload
    /// never carried.
    #[test]
    fn the_community_rating_is_shown_as_the_one_score_the_server_has() {
        let with = DETAIL_JSON.replace(
            "\"OfficialRating\": \"PG\",",
            "\"OfficialRating\": \"PG\", \"CommunityRating\": 7.4,",
        );
        let it: BaseItemDto = serde_json::from_str(&with).unwrap();
        let d = detail_from_dto(&it, ServerId::from_raw(0));
        assert_eq!(d.ratings.len(), 1, "one score, not one per provider");
        assert_eq!(d.ratings[0].art, RatingArt::Community);
        assert!((d.ratings[0].value - 7.4).abs() < 1e-6, "f32 widened, not re-rounded");
        assert!(!d.ratings[0].critic);
        // It is a 0-10 score, so it reads as one and not as a percentage.
        assert_eq!(crate::ui::fmt::rating_score(d.ratings[0].art, d.ratings[0].value), "7.4");
        assert_eq!(crate::ui::fmt::rating_suffix(d.ratings[0].art), "/10");
    }

    #[test]
    fn an_item_the_server_scored_not_at_all_draws_no_rating_row() {
        let it: BaseItemDto = serde_json::from_str(DETAIL_JSON).unwrap();
        let d = detail_from_dto(&it, ServerId::from_raw(0));
        assert!(d.ratings.is_empty());
        assert_eq!(d.critic_rating, None, "and no critic score either");
    }

    /// The critics' axis is a SEPARATE field, carried as the server's own percentage and kept
    /// apart from the audience score: a window that showed one number under both names would be
    /// asserting an attribution the server never made (#317, #368).
    #[test]
    fn the_critic_rating_is_the_servers_percentage_and_never_the_community_score() {
        let with = DETAIL_JSON.replace(
            "\"OfficialRating\": \"PG\",",
            "\"OfficialRating\": \"PG\", \"CommunityRating\": 7.4, \"CriticRating\": 85.0,",
        );
        let it: BaseItemDto = serde_json::from_str(&with).unwrap();
        let d = detail_from_dto(&it, ServerId::from_raw(0));
        assert_eq!(d.critic_rating, Some(85), "the wire's percentage, not rescaled");
        assert_eq!(d.ratings.len(), 1, "the audience score stays the one entry it was");
        assert_eq!(d.ratings[0].art, RatingArt::Community);
    }

    /// #645: the first collection by name that holds another title, without the page's own.
    #[test]
    fn the_collection_shelf_skips_one_the_title_is_alone_in() {
        use crate::jellyfin::mock_server::MockServer;
        let auth = r#"{"User":{"Id":"u-1","Name":"demo"},"AccessToken":"tok-1","ServerId":"srv-1","SessionInfo":null}"#;
        let client = |port: u16| {
            let c = JfClient::new(crate::origin::Origin::http("127.0.0.1", port as i32), "dev-1".into());
            c.authenticate_by_name("demo", "").unwrap();
            c
        };
        let server = MockServer::start(vec![
            (200, auth),
            (200, r#"{"Items":[{"Id":"b2","Type":"BoxSet","Name":"Saga"},{"Id":"b1","Type":"BoxSet","Name":"Alone"}],"TotalRecordCount":2}"#),
            (200, r#"{"Items":[{"Id":"mv","Type":"Movie","Name":"Me"}],"TotalRecordCount":1}"#),
            (200, r#"{"Items":[{"Id":"mv","Type":"Movie","Name":"Me"},{"Id":"m2","Type":"Movie","Name":"Two"}],"TotalRecordCount":2}"#),
        ]);
        let shelf = collection_shelf(&client(server.port), ServerId::UNSET, "mv").expect("a shelf");
        assert_eq!((shelf.rk.as_str(), shelf.title.as_str()), ("b2", "Saga"));
        assert_eq!(shelf.members.iter().map(|m| m.rk.as_str()).collect::<Vec<_>>(), ["m2"]);
        let reqs = server.finish();
        assert!(reqs[1].starts_with("GET /Items/mv/Collections?UserId=u-1"));
        assert!(reqs[2].contains("ParentId=b1"), "by name");

        // Before Jellyfin 12 the route does not exist.
        let server = MockServer::start(vec![(200, auth), (404, "")]);
        assert!(collection_shelf(&client(server.port), ServerId::UNSET, "mv").is_none());
        server.finish();
    }
}
