//! Jellyfin's **video playlists**: what playlists the account has, what one of them holds, and the
//! two edits the entries page offers — removing an occurrence and moving it up or down. Creating,
//! renaming and adding are deliberately absent still: those are later pieces of the editor, and
//! this module keeps to the two writes the entries page can already reach.
//!
//! Adapted from `sostk/native-jelly` (`rust-modules/src/jf/playlists.rs`, GPL-3.0-or-later): the
//! routes and the one fact that matters on this server.
//!
//! * **A playlist is an item.** `GET /Items?IncludeItemTypes=Playlist` lists them like any other
//!   library content, with `ChildCount` (how many entries) and `Overview`, and `SortBy=SortName`
//!   already answers in the order a picker reads.
//! * **A playlist's ROWS are not ordinary items.** They come from `GET /Playlists/{id}/Items`, and
//!   each carries a `PlaylistItemId` — the OCCURRENCE id, which is what a move/remove names when
//!   the same film appears twice.
//! * **Some Jellyfin servers give two copies of one film the SAME `PlaylistItemId`.** A remove by
//!   id then takes both copies and a move picks the first. Those occurrences get a LOCAL key
//!   (`#index:stamp`) instead — see [`key_entries`] — and an edit through one re-reads the
//!   playlist's full, ordered id list and REPLACES it, after checking that the order still matches
//!   the stamp the viewer saw ([`positional_edit`]). If the order moved under the edit, the write
//!   is refused and the caller must reload.
use crate::registry::ServerId;
use crate::http::Method;
use std::collections::HashMap;

/// One playlist, as the picker lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Playlist {
    /// Jellyfin's item id (a GUID). The route's address.
    pub(crate) id: String,
    pub(crate) name: String,
    /// `ChildCount` — how many entries the server says it holds, when it says.
    pub(crate) count: Option<u32>,
    pub(crate) overview: String,
    /// The playlist's own Primary image tag, empty when it has none (most have none: a playlist
    /// carries no artwork unless someone set it).
    pub(crate) thumb_tag: String,
}

/// One row of a playlist.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct PlaylistEntry {
    /// The media item's id — what a play addresses.
    pub(crate) id: String,
    /// The OCCURRENCE id (`PlaylistItemId`). Equal to `id` on a server that does not send one, and
    /// a local `#index:stamp` key when the same id appears twice (see the module doc).
    pub(crate) occurrence: String,
    /// The human line: an episode reads "Show · S01E02 · Pilot", a film just its name. Built here
    /// because the row model should not have to know about series numbering.
    pub(crate) line: String,
    pub(crate) overview: String,
    pub(crate) year: Option<i32>,
    pub(crate) runtime_ms: Option<i64>,
    /// The item's Primary image tag (empty when it has none).
    pub(crate) thumb_tag: String,
    pub(crate) series_id: String,
    /// What a play of this row needs beyond its id — the PRIMARY version's MediaSource id and its
    /// source codecs. Resolved HERE, on the worker, from the same GET that lists the rows
    /// (`Fields=MediaSources`): the frame thread must never fetch to answer an OK press, and a row
    /// that carries no source is a row this client opens instead of playing.
    pub(crate) play: Option<PlayTarget>,
}

/// The three fields `PlayIntent::Item` needs that a playlist row does not otherwise have.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct PlayTarget {
    pub(crate) part: String,
    pub(crate) vcodec: String,
    pub(crate) acodec: String,
}

/// The playlists this account can see, in the server's own `SortName` order.
pub(crate) fn playlists(sid: ServerId) -> Option<Vec<Playlist>> {
    let client = super::client()?;
    let page = client.playlists()?;
    let rows: Vec<Playlist> = page
        .items
        .iter()
        .filter(|item| !item.id.is_empty())
        // The list endpoint can return AUDIO playlists; this client plays video, and a music
        // playlist opened here would be a list of rows that cannot be played.
        .filter(|item| item.media_type.as_deref() != Some("Audio"))
        .map(|item| Playlist {
            id: item.id.clone(),
            name: item.name.clone(),
            count: item.child_count.and_then(|n| u32::try_from(n).ok()),
            overview: item.overview.clone().unwrap_or_default(),
            thumb_tag: item.image_tags.get("Primary").cloned().unwrap_or_default(),
        })
        .collect();
    crate::log(&format!(
        "playlists: sid={sid:?} - {} playlist(s)",
        rows.len()
    ));
    Some(rows)
}

/// One playlist's rows, in the server's own order.
pub(crate) fn entries(sid: ServerId, playlist: &str) -> Option<Vec<PlaylistEntry>> {
    let client = super::client()?;
    let page = client.playlist_items(playlist)?;
    let items: Vec<&super::dto::BaseItemDto> =
        page.items.iter().filter(|item| !item.id.is_empty()).collect();
    // The stamp is over the MEDIA ids in the server's own order; a `#`-keyed edit re-reads the
    // membership and checks the same stamp, so a concurrent edit is a rejection, not a silent
    // wrong move.
    let occurrences: Vec<String> = items.iter().map(|item| occurrence_of(item)).collect();
    let keyed = key_entries(&items, &occurrences);
    let rows: Vec<PlaylistEntry> = items
        .into_iter()
        .zip(keyed)
        .map(|(item, occurrence)| PlaylistEntry {
            id: item.id.clone(),
            occurrence,
            line: entry_line(item),
            overview: item.overview.clone().unwrap_or_default(),
            year: item.year.filter(|n| *n > 0),
            runtime_ms: item.run_time_ticks.map(|t| t / 10_000).filter(|ms| *ms > 0),
            thumb_tag: item.image_tags.get("Primary").cloned().unwrap_or_default(),
            series_id: item.series_id.clone().unwrap_or_default(),
            play: play_target(item),
        })
        .collect();
    crate::log(&format!(
        "playlists: sid={sid:?} id={playlist} - {} entr(ies)",
        rows.len()
    ));
    Some(rows)
}

/// The wire occurrence id: the `PlaylistItemId`, or the media id when the server sent none.
fn occurrence_of(item: &super::dto::BaseItemDto) -> String {
    item.playlist_item_id
        .clone()
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| item.id.clone())
}

/// Assign each row its editor key: the wire occurrence id for a unique one, and a local
/// `#index:stamp` positional key for an empty or duplicated one. The stamp is the fingerprint of
/// the MEDIA ids in order ([`order_stamp`]); a `#`-keyed edit re-checks it against a re-read of
/// the playlist, so a row's key names the order the viewer actually saw. Pure so the tests grade
/// it directly.
fn key_entries(items: &[&super::dto::BaseItemDto], occurrences: &[String]) -> Vec<String> {
    let stamp = order_stamp(items.iter().map(|item| item.id.as_str()));
    let mut counts = HashMap::<String, usize>::new();
    for occurrence in occurrences {
        *counts.entry(occurrence.clone()).or_default() += 1;
    }
    occurrences
        .iter()
        .enumerate()
        .map(|(index, occurrence)| {
            if occurrence.is_empty() || counts.get(occurrence).copied().unwrap_or(0) > 1 {
                // Jellyfin wire ids are GUIDs; a '#' prefix is local to this editor.
                format!("#{index}:{stamp}")
            } else {
                occurrence.clone()
            }
        })
        .collect()
}

/// Lower-case, dashes and braces dropped: `36EDF815-07B5-…` and `36edf81507b5…` are one id.
fn normalize(guid: &str) -> String {
    guid.chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The 16-hex order fingerprint a `#`-keyed edit checks: the normalized media ids joined with
/// commas, hashed, first 16 hex digits of the sha256.
fn order_stamp<'a>(ids: impl Iterator<Item = &'a str>) -> String {
    let joined = ids.map(normalize).collect::<Vec<_>>().join(",");
    crate::sha256::sha256(joined.as_bytes())[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The `#index:stamp` edit: given the re-read membership (media ids in the server's own order),
/// produce the replacement id list for a remove (`destination: None`) or a move
/// (`destination: Some(index)`). `None` when the key is malformed, the index or destination is out
/// of range, or the order stamp no longer matches — the caller must then REJECT the write and ask
/// the viewer to reload, never send a half-trusted list.
fn positional_edit(
    membership: &[String],
    key: &str,
    destination: Option<usize>,
) -> Option<Vec<String>> {
    let (index, stamp) = key.split_once(':')?;
    let index: usize = index.parse().ok()?;
    let mut item_ids = membership.to_vec();
    if index >= item_ids.len()
        || destination.is_some_and(|i| i >= item_ids.len())
        || order_stamp(item_ids.iter().map(String::as_str)) != stamp
    {
        return None;
    }
    let selected = item_ids.remove(index);
    if let Some(i) = destination {
        item_ids.insert(i, selected);
    }
    Some(item_ids)
}

/// One playlist write over an injected transport. `send` answers `Some(body)` on a 2xx (the body
/// is empty for a DELETE and for the Move POST) and `None` on transport failure or a refusal; the
/// `#`-keyed path reads the membership back through the SAME closure as a GET whose body parses as
/// `{"ItemIds":[...]}`. `destination` is `Some(index)` for a move and `None` for a remove. The
/// tests grade the exact method/path/body this composes; the shipping wrappers back it with
/// [`super::client`].
fn edit_with(
    send: &mut dyn FnMut(Method, &str, Option<serde_json::Value>) -> Option<Vec<u8>>,
    playlist: &str,
    occurrence: &str,
    destination: Option<usize>,
) -> bool {
    if let Some(key) = occurrence.strip_prefix('#') {
        let path = format!("/Playlists/{playlist}");
        let Some(membership) = membership_with(send, &path) else {
            return false;
        };
        let Some(ids) = positional_edit(&membership, key, destination) else {
            crate::log("playlists: the order changed under the edit; refusing to write");
            return false;
        };
        send(Method::Post, &path, Some(serde_json::json!({"Ids": ids}))).is_some()
    } else if occurrence.is_empty() {
        false
    } else if let Some(index) = destination {
        let path = format!("/Playlists/{playlist}/Items/{occurrence}/Move/{index}");
        send(Method::Post, &path, None).is_some()
    } else {
        let path = format!("/Playlists/{playlist}/Items?entryIds={occurrence}");
        send(Method::Delete, &path, None).is_some()
    }
}

/// Re-read a playlist's full, ordered id list (`GET /Playlists/{id}` → `{"ItemIds":[…]}`).
fn membership_with(
    send: &mut dyn FnMut(Method, &str, Option<serde_json::Value>) -> Option<Vec<u8>>,
    path: &str,
) -> Option<Vec<String>> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Membership {
        item_ids: Vec<String>,
    }
    let bytes = send(Method::Get, path, None)?;
    let membership: Membership = serde_json::from_slice(&bytes).ok()?;
    Some(membership.item_ids)
}

/// Remove one occurrence (`DELETE /Playlists/{playlist}/Items?entryIds={occurrence}`, or the
/// `#`-keyed replacement). `true` when the server took it.
pub(crate) fn remove(sid: ServerId, playlist: &str, occurrence: &str) -> bool {
    let Some(client) = super::client() else {
        return false;
    };
    let ok = edit_with(
        &mut |method, path, body| client.playlist_send(method, path, body.as_ref()),
        playlist,
        occurrence,
        None,
    );
    crate::log(&format!(
        "playlists: sid={sid:?} id={playlist} remove {occurrence} -> {ok}"
    ));
    ok
}

/// Move one occurrence to `index` (0-based destination, `POST /Playlists/{playlist}/Items/\
/// {occurrence}/Move/{index}`, or the `#`-keyed replacement). `true` when the server took it.
pub(crate) fn move_entry(sid: ServerId, playlist: &str, occurrence: &str, index: usize) -> bool {
    let Some(client) = super::client() else {
        return false;
    };
    let ok = edit_with(
        &mut |method, path, body| client.playlist_send(method, path, body.as_ref()),
        playlist,
        occurrence,
        Some(index),
    );
    crate::log(&format!(
        "playlists: sid={sid:?} id={playlist} move {occurrence} -> {index} ({ok})"
    ));
    ok
}

/// `POST /Playlists` with the exact create body: the trimmed name, no ids, `MediaType=Video`, the
/// viewer's id and a private playlist. `Some(id)` on success; `None` on an empty name or a
/// refusal. The tests grade the exact method/path/body; the shipping wrapper backs it with
/// [`super::client`].
fn create_with(
    send: &mut dyn FnMut(Method, &str, Option<serde_json::Value>) -> Option<Vec<u8>>,
    user_id: &str,
    name: &str,
) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let body = serde_json::json!({
        "Name": name, "Ids": [], "MediaType": "Video", "UserId": user_id, "IsPublic": false,
    });
    let bytes = send(Method::Post, "/Playlists", Some(body))?;
    #[derive(serde::Deserialize)]
    struct Created {
        #[serde(rename = "Id")]
        id: String,
    }
    let created: Created = serde_json::from_slice(&bytes).ok()?;
    (!created.id.is_empty()).then_some(created.id)
}

/// `POST /Playlists/{playlist}` with ONLY `{"Name": <trim>}` — the omitted fields preserve the
/// membership, shares and visibility. `true` on a 2xx, `false` on an empty name or a refusal.
fn rename_with(
    send: &mut dyn FnMut(Method, &str, Option<serde_json::Value>) -> Option<Vec<u8>>,
    playlist: &str,
    name: &str,
) -> bool {
    let name = name.trim();
    if name.is_empty() {
        return false;
    }
    send(
        Method::Post,
        &format!("/Playlists/{playlist}"),
        Some(serde_json::json!({"Name": name})),
    )
    .is_some()
}

/// Create a video playlist with `name` (trimmed). Returns the new playlist's id, or `None` on an
/// empty name, a transport failure or a refusal.
pub(crate) fn create(sid: ServerId, name: &str) -> Option<String> {
    let client = super::client()?;
    let user_id = client.user_id()?;
    let id = create_with(
        &mut |method, path, body| client.playlist_send(method, path, body.as_ref()),
        &user_id,
        name,
    );
    crate::log(&format!(
        "playlists: sid={sid:?} create {name:?} -> {}",
        id.as_deref().unwrap_or("(refused)")
    ));
    id
}

/// Rename a playlist to `name` (trimmed). `true` when the server took it.
pub(crate) fn rename(sid: ServerId, playlist: &str, name: &str) -> bool {
    let Some(client) = super::client() else {
        return false;
    };
    let ok = rename_with(
        &mut |method, path, body| client.playlist_send(method, path, body.as_ref()),
        playlist,
        name,
    );
    crate::log(&format!(
        "playlists: sid={sid:?} id={playlist} rename {name:?} -> {ok}"
    ));
    ok
}

/// What adding an item to a playlist resolved to: the write landed, the item was already there (a
/// result, not an error), or the write was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum AddOutcome {
    Added,
    AlreadyPresent,
    Rejected,
}

/// Idempotency first: re-read the playlist's membership and compare NORMALIZED ids; if the item is
/// already there, no write happens. Otherwise `POST /Playlists/{id}/Items?ids={guid}` with the raw
/// id. The tests grade the exact method/path; the shipping wrapper backs it with [`super::client`].
fn add_with(
    send: &mut dyn FnMut(Method, &str, Option<serde_json::Value>) -> Option<Vec<u8>>,
    playlist: &str,
    item: &str,
) -> AddOutcome {
    let path = format!("/Playlists/{playlist}");
    let Some(membership) = membership_with(send, &path) else {
        return AddOutcome::Rejected;
    };
    if membership.iter().any(|id| normalize(id) == normalize(item)) {
        return AddOutcome::AlreadyPresent;
    }
    let add_path = format!("/Playlists/{playlist}/Items?ids={item}");
    if send(Method::Post, &add_path, None).is_some() {
        AddOutcome::Added
    } else {
        AddOutcome::Rejected
    }
}

/// Add `item` (a media id) to `playlist`. `Added` on success, `AlreadyPresent` when it is already a
/// member (no write), `Rejected` on a refusal or transport failure.
pub(crate) fn add(sid: ServerId, playlist: &str, item: &str) -> AddOutcome {
    let Some(client) = super::client() else {
        return AddOutcome::Rejected;
    };
    let outcome = add_with(
        &mut |method, path, body| client.playlist_send(method, path, body.as_ref()),
        playlist,
        item,
    );
    crate::log(&format!(
        "playlists: sid={sid:?} id={playlist} add {item} -> {outcome:?}"
    ));
    outcome
}

/// The PRIMARY version's play fields, when the item has one. `versions_from_dto` is the same
/// reader `route::plan` uses to pick the primary version, so a playlist row and the resolver cannot
/// disagree about which file a press plays.
fn play_target(item: &super::dto::BaseItemDto) -> Option<PlayTarget> {
    let version = super::detail::versions_from_dto(item).into_iter().next()?;
    (!version.id.is_empty()).then(|| PlayTarget {
        part: version.id,
        vcodec: version.vcodec,
        acodec: version.acodec,
    })
}

/// An episode reads "Show · S01E02 · Pilot"; anything else reads as its own name. Season and
/// episode numbers come from the item, and an item that names no numbers keeps its plain name
/// rather than a pair of zeroes.
fn entry_line(item: &super::dto::BaseItemDto) -> String {
    match (
        item.series_name.as_deref().filter(|s| !s.is_empty()),
        item.parent_index,
        item.index_number,
    ) {
        (Some(series), Some(season), Some(episode)) => {
            format!("{series} · S{season:02}E{episode:02} · {}", item.name)
        }
        _ => item.name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(value: serde_json::Value) -> super::super::dto::BaseItemDto {
        serde_json::from_value(value).expect("the fixture parses")
    }

    #[test]
    fn an_episode_names_its_show_and_numbers_and_a_film_does_not() {
        let episode = item(serde_json::json!({
            "Id": "e", "Name": "Pilot", "Type": "Episode",
            "SeriesName": "Show", "ParentIndexNumber": 1, "IndexNumber": 2
        }));
        assert_eq!(entry_line(&episode), "Show · S01E02 · Pilot");
        let film = item(serde_json::json!({"Id": "f", "Name": "Dusk", "Type": "Movie"}));
        assert_eq!(entry_line(&film), "Dusk");
        // A series with a name but no numbers keeps its own name: "Show · S00E00 · Pilot" would
        // be two invented facts.
        let bare = item(serde_json::json!({
            "Id": "e", "Name": "Pilot", "Type": "Episode", "SeriesName": "Show"
        }));
        assert_eq!(entry_line(&bare), "Pilot");
    }

    /// Every field the screen reads comes off the wire it claims to: the occurrence id, the year,
    /// the runtime in MILLISECONDS (the wire is 100 ns ticks) and the image tag.
    #[test]
    fn a_row_reads_the_occurrence_and_the_facts_the_row_draws() {
        let it = item(serde_json::json!({
            "Id": "abc", "Name": "Dusk", "Type": "Movie", "PlaylistItemId": "occ-1",
            "ProductionYear": 2024, "RunTimeTicks": 5_400_000_000i64,
            "ImageTags": {"Primary": "p1"}, "Overview": "Across the mountains."
        }));
        assert_eq!(it.playlist_item_id.as_deref(), Some("occ-1"));
        assert_eq!(it.year, Some(2024));
        assert_eq!(it.run_time_ticks.map(|t| t / 10_000), Some(540_000));
        assert_eq!(it.image_tags.get("Primary").map(String::as_str), Some("p1"));
        assert_eq!(it.overview.as_deref(), Some("Across the mountains."));
    }

    /// An audio playlist is listed by the server and is not one this client can play. `Type` is
    /// "Playlist" for BOTH, so the filter has to read `MediaType` — this is the test that says so.
    #[test]
    fn audio_playlists_are_told_apart_by_media_type_not_by_type() {
        let audio = item(serde_json::json!({
            "Id": "a", "Name": "Mix", "Type": "Playlist", "MediaType": "Audio"
        }));
        let video = item(serde_json::json!({
            "Id": "v", "Name": "Films", "Type": "Playlist", "MediaType": "Video"
        }));
        assert_eq!(audio.kind, video.kind, "Type cannot tell them apart");
        assert_eq!(audio.media_type.as_deref(), Some("Audio"));
        assert_eq!(video.media_type.as_deref(), Some("Video"));
    }

    /// Two copies of one film get the SAME `PlaylistItemId` on some servers: the second one must
    /// not be addressable by id, or a remove would take both and a move would pick the first.
    #[test]
    fn duplicate_occurrences_get_positional_keys_and_unique_ones_keep_the_wire_id() {
        let a = item(serde_json::json!({"Id": "a", "Type": "Movie", "PlaylistItemId": "a", "Name": "a"}));
        let b = item(serde_json::json!({"Id": "b", "Type": "Movie", "PlaylistItemId": "b", "Name": "b"}));
        let items = [&a, &b, &a];
        let occurrences = ["a", "b", "a"].map(str::to_string);
        let keyed = key_entries(&items, &occurrences);
        assert_ne!(keyed[0], keyed[2], "the two copies must address differently");
        assert_eq!(keyed[1], "b", "a unique occurrence keeps its wire id");
        assert!(keyed[0].starts_with("#0:") && keyed[2].starts_with("#2:"));
        // An absent PlaylistItemId is a positional key too: nothing addresses it by id.
        let bare = item(serde_json::json!({"Id": "c", "Type": "Movie", "Name": "c"}));
        let keyed = key_entries(&[&bare], &[String::new()]);
        assert!(keyed[0].starts_with("#0:"));
    }

    /// A `#`-keyed edit re-reads the membership and re-orders or drops exactly the selected
    /// occurrence when the order stamp still matches.
    #[test]
    fn a_positional_edit_moves_or_removes_the_selected_occurrence_when_the_stamp_matches() {
        let ids = ["a", "b", "a"].map(str::to_string);
        let stamp = order_stamp(ids.iter().map(String::as_str));
        let moved = positional_edit(&ids, &format!("2:{stamp}"), Some(0)).unwrap();
        assert_eq!(moved, ["a", "a", "b"]);
        let removed = positional_edit(&ids, &format!("2:{stamp}"), None).unwrap();
        assert_eq!(removed, ["a", "b"]);
    }

    /// A stale order stamp (another client moved the rows under us) refuses the write: the viewer
    /// must reload before a `#`-keyed edit is trusted.
    #[test]
    fn a_stale_order_stamp_rejects_the_edit_without_writing() {
        let ids = ["a", "b", "a"].map(str::to_string);
        let stale = order_stamp(["b", "a", "a"].into_iter());
        assert_eq!(positional_edit(&ids, &format!("1:{stale}"), None), None);
        assert_eq!(positional_edit(&ids, "not-a-key", None), None);
    }

    /// An index or destination outside the list refuses the edit rather than panicking or writing
    /// a nonsense order.
    #[test]
    fn an_index_out_of_range_rejects_the_edit() {
        let ids = ["a", "b"].map(str::to_string);
        let stamp = order_stamp(ids.iter().map(String::as_str));
        assert_eq!(positional_edit(&ids, &format!("2:{stamp}"), None), None, "index == len");
        assert_eq!(positional_edit(&ids, &format!("0:{stamp}"), Some(2)), None, "destination == len");
    }

    /// The id paths: a remove is a DELETE with the entry id in the query, a move is a bodyless
    /// POST to `…/Move/{index}` — the exact routes the server's own contract names.
    #[test]
    fn the_two_id_routes_remove_by_delete_and_move_by_post() {
        let mut remove_calls = Vec::new();
        assert!(edit_with(
            &mut |method, path, body| {
                remove_calls.push((method, path.to_string(), body.clone()));
                Some(Vec::new())
            },
            "p",
            "occ-1",
            None,
        ));
        assert_eq!(
            remove_calls,
            vec![(Method::Delete, "/Playlists/p/Items?entryIds=occ-1".to_string(), None)]
        );

        let mut move_calls = Vec::new();
        assert!(edit_with(
            &mut |method, path, body| {
                move_calls.push((method, path.to_string(), body.clone()));
                Some(Vec::new())
            },
            "p",
            "occ-1",
            Some(2),
        ));
        assert_eq!(
            move_calls,
            vec![(Method::Post, "/Playlists/p/Items/occ-1/Move/2".to_string(), None)]
        );
    }

    /// A `#`-keyed remove re-reads the membership, then POSTs the replacement id list — and a
    /// membership that no longer matches the key's stamp is refused before anything is written.
    #[test]
    fn a_positional_remove_replaces_the_membership_after_rechecking_it() {
        let a = "123456789abcdef00123456789abcdef";
        let b = "abcdef0123456789abcdef0123456789";
        let ids = [a, b, a].map(str::to_string);
        let stamp = order_stamp(ids.iter().map(String::as_str));
        let key = format!("2:{stamp}");
        let mut calls = Vec::new();
        assert!(edit_with(
            &mut |method, path, body| {
                calls.push((method, path.to_string(), body.clone()));
                if calls.len() == 1 {
                    Some(serde_json::json!({"ItemIds": [a, b, a]}).to_string().into_bytes())
                } else {
                    Some(Vec::new())
                }
            },
            "p",
            &format!("#{key}"),
            None,
        ));
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0], (Method::Get, "/Playlists/p".to_string(), None));
        assert_eq!(
            calls[1],
            (
                Method::Post,
                "/Playlists/p".to_string(),
                Some(serde_json::json!({"Ids": [a, b]})),
            )
        );
    }

    /// Create posts the exact body (trimmed name, no ids, Video, the viewer, private) and returns
    /// the id; an empty or whitespace-only name is refused locally without a write.
    #[test]
    fn create_posts_the_exact_body_and_rejects_an_empty_name() {
        let mut calls = Vec::new();
        let id = create_with(
            &mut |method, path, body| {
                calls.push((method, path.to_string(), body.clone()));
                Some(br#"{"Id":"new-guid"}"#.to_vec())
            },
            "user-1",
            "  My list  ",
        );
        assert_eq!(id.as_deref(), Some("new-guid"));
        assert_eq!(
            calls,
            vec![(
                Method::Post,
                "/Playlists".to_string(),
                Some(serde_json::json!({
                    "Name": "My list", "Ids": [], "MediaType": "Video",
                    "UserId": "user-1", "IsPublic": false,
                })),
            )]
        );
        assert_eq!(
            create_with(&mut |_, _, _| panic!("must not write"), "user-1", "   "),
            None,
            "an empty name is refused locally"
        );
    }

    /// Rename posts ONLY the name to the playlist's route, and refuses an empty name locally.
    #[test]
    fn rename_posts_only_the_name_and_rejects_an_empty_name() {
        let mut calls = Vec::new();
        assert!(rename_with(
            &mut |method, path, body| {
                calls.push((method, path.to_string(), body.clone()));
                Some(Vec::new())
            },
            "p",
            "  New name  ",
        ));
        assert_eq!(
            calls,
            vec![(
                Method::Post,
                "/Playlists/p".to_string(),
                Some(serde_json::json!({"Name": "New name"})),
            )]
        );
        assert!(!rename_with(
            &mut |_, _, _| panic!("must not write"),
            "p",
            "  ",
        ));
    }

    /// Add re-reads the membership first: an item already present (normalized comparison) performs
    /// no write; a new item POSTs the exact `?ids={guid}` route; a failed membership rejects.
    #[test]
    fn add_is_idempotent_and_posts_the_guid_once() {
        let guid = "abcdef01-2345-6789-abcd-0123456789ab";
        // Already present: the membership GET answers, no POST follows.
        let mut calls = Vec::new();
        let outcome = add_with(
            &mut |method, path, body| {
                calls.push((method, path.to_string(), body.clone()));
                Some(serde_json::json!({"ItemIds": [guid.to_uppercase()]}).to_string().into_bytes())
            },
            "p",
            guid,
        );
        assert_eq!(outcome, AddOutcome::AlreadyPresent);
        assert_eq!(calls, vec![(Method::Get, "/Playlists/p".to_string(), None)]);

        // New item: GET then POST the raw id.
        let mut calls = Vec::new();
        let outcome = add_with(
            &mut |method, path, body| {
                calls.push((method, path.to_string(), body.clone()));
                if calls.len() == 1 {
                    Some(serde_json::json!({"ItemIds": []}).to_string().into_bytes())
                } else {
                    Some(Vec::new())
                }
            },
            "p",
            guid,
        );
        assert_eq!(outcome, AddOutcome::Added);
        assert_eq!(calls, [
            (Method::Get, "/Playlists/p".to_string(), None),
            (Method::Post, format!("/Playlists/p/Items?ids={guid}"), None),
        ]);

        // A failed membership rejects without a write.
        assert_eq!(add_with(&mut |_, _, _| None, "p", guid), AddOutcome::Rejected);
    }
}
