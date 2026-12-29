//! Jellyfin's remote subtitle providers, as the player's subtitle panel reaches them: the languages
//! a search can be run in, the candidates one search offers, and the download of one candidate.
//!
//! Adapted from `sostk/native-jelly` (`rust-modules/src/jf/subtitles.rs`, GPL-3.0-or-later), which
//! solved the same two problems this file is about:
//!
//! * **A download is a request, not a result.** `POST /Items/{id}/RemoteSearch/Subtitles/{id}`
//!   queues a library scan and answers `204` even when the provider itself failed, so the track the
//!   viewer asked for is not there when the POST returns. The honest read-out is the item's own
//!   stream list, taken BEFORE the POST and again while the scan lands: a subtitle index that was
//!   not there before is the one that arrived. [`download`] does that bounded wait on the worker and
//!   reports what it saw rather than what it asked for.
//! * **The search addresses the ITEM, not the file.** `RemoteSearch/Subtitles` has no mediaSourceId
//!   parameter, so a multi-version item's extra versions are not addressable here; the item id is
//!   enough and is what the surface passes. Only the LOOKUP of what arrived pins a source
//!   ([`crate::jellyfin::client`]'s `subtitle_stream_indices`), because a version's own stream list
//!   is the one whose indices the panel compares.
//!
//! Everything here runs on a worker: the functions are blocking on purpose (the wait) and nowhere
//! in this file touches app state. The panel owns the channels; this module owns the wire.
/// One provider result, as the surface lists it. Re-exported from the wire DTO because the DTO
/// module is private to `jellyfin/`: this is the type the panel reads, so it is the type this
/// module hands out.
pub(crate) use crate::jellyfin::dto::RemoteSubtitleDto;
use crate::registry::ServerId;

/// One language the search can be run in, as the panel lists it: Jellyfin's THREE-letter code
/// (what `RemoteSearch/Subtitles/{language}` takes) and the server's own display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Language {
    pub(crate) code: String,
    pub(crate) name: String,
}

/// What a [`download`] found out. `Pending` is not a failure: the POST was accepted and the scan had
/// not landed inside the bounded wait, which is the one answer the panel must not dress up as
/// "ready" (the track is not selectable yet) or as "failed" (it may well still appear).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Download {
    /// The item's stream list grew and this index is the track that arrived.
    Added { index: i32 },
    /// Accepted, but no new subtitle index inside the wait.
    Pending,
}

/// The language list of `/Localization/Cultures`. `None` is the call failing; an empty list is not
/// treated as a failure here, the panel decides what an empty picker means.
pub(crate) fn languages(sid: ServerId) -> Option<Vec<Language>> {
    let client = super::client()?;
    let list = client.subtitle_languages()?;
    crate::log(&format!(
        "subtitles: sid={sid:?} - {} language(s)",
        list.len()
    ));
    Some(
        list.into_iter()
            .map(|(code, name)| Language { code, name })
            .collect(),
    )
}

/// One provider search for one item in one language. Candidates without an id were dropped by the
/// client: the download POST takes that id, and a row that cannot be downloaded is not a result.
pub(crate) fn search(sid: ServerId, item_id: &str, language: &str) -> Option<Vec<RemoteSubtitleDto>> {
    let client = super::client()?;
    let hits = client.remote_subtitles(item_id, language)?;
    crate::log(&format!(
        "subtitles: rk={item_id} sid={sid:?} lang={language} - {} candidate(s)",
        hits.len()
    ));
    Some(hits)
}

/// Queue one candidate and report what the scan did, within a bounded wait. `source` pins the
/// version whose indices are compared (empty takes the item's first source).
///
/// `None` is the POST itself failing (transport, auth, or a refusal from the server); `Pending` is
/// the accepted-but-not-yet-indexed case. The two are different sentences on screen, which is why
/// this does not collapse them.
pub(crate) fn download(
    sid: ServerId,
    item_id: &str,
    source: &str,
    subtitle_id: &str,
) -> Option<Download> {
    let client = super::client()?;
    let before = client.subtitle_stream_indices(item_id, source)?;
    if !client.download_subtitle(item_id, subtitle_id) {
        crate::log(&format!("subtitles: rk={item_id} sid={sid:?} post refused"));
        return None;
    }
    crate::log(&format!(
        "subtitles: rk={item_id} sid={sid:?} post accepted, waiting for the scan"
    ));
    for delay in WAIT_MS {
        std::thread::sleep(std::time::Duration::from_millis(delay));
        let Some(after) = client.subtitle_stream_indices(item_id, source) else {
            continue;
        };
        if let Some(index) = new_index(&before, &after) {
            crate::log(&format!(
                "subtitles: rk={item_id} sid={sid:?} index {index} arrived"
            ));
            return Some(Download::Added { index });
        }
    }
    crate::log(&format!(
        "subtitles: rk={item_id} sid={sid:?} scan outlasted the wait"
    ));
    Some(Download::Pending)
}

/// How long [`download`] watches for the scan: eight reads spread over ~12 s. Jellyfin's own scan
/// covers a single new sidecar in a second or two on a local library, and the last reads are spaced
/// out because the remaining case is a queued scan behind other work — the panel offers a refresh
/// after this, rather than a worker parked for a minute.
const WAIT_MS: [u64; 8] = [250, 500, 750, 1000, 1500, 2000, 2500, 3000];

/// The index that appeared between two reads of the same source's subtitle list: the LOWEST index
/// the previous read did not have, and ONLY when the list actually grew.
///
/// **The growth test is the load-bearing half.** A library scan renumbers a source's streams when
/// it re-sorts an existing sidecar (Stagefright, `.eng.0.srt`), so "an index I did not see before"
/// is not by itself an arrival — a REINDEX produces exactly that answer, and the panel would report
/// a downloaded subtitle for a file that never arrived. A count that grew is the one fact a
/// renumber cannot fake. (Native Jelly goes further and compares sidecar identity; this client's
/// index list carries no paths, so the count is the strongest honest signal available here, and
/// the store re-read that follows is what the track menu actually shows.)
fn new_index(before: &[i32], after: &[i32]) -> Option<i32> {
    if after.len() <= before.len() {
        return None;
    }
    after.iter().filter(|i| !before.contains(i)).min().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arrived_track_is_the_lowest_index_that_was_not_there_before() {
        assert_eq!(new_index(&[0, 1], &[0, 1, 3]), Some(3));
        assert_eq!(new_index(&[], &[4, 2]), Some(2), "lowest, not first in wire order");
        assert_eq!(new_index(&[2], &[2]), None, "no growth, no track");
        assert_eq!(new_index(&[0], &[]), None, "a scan that removed one added none");
    }

    /// **A REINDEX is not a download**, and the count is what tells them apart: the same list with
    /// every index shifted names no arrival, while a shifted list that also GREW names the new tail
    /// (a second sidecar in the same language is exactly this shape).
    #[test]
    fn a_renumbered_list_alone_answers_nothing_new() {
        assert_eq!(new_index(&[2], &[1]), None, "same count: a renumber, not an arrival");
        assert_eq!(new_index(&[0, 1, 2], &[1, 2, 3]), None, "same count again");
        assert_eq!(
            new_index(&[0, 1, 2], &[1, 2, 3, 4]),
            Some(3),
            "renumbered AND grown: the lowest index the previous read did not have"
        );
        assert_eq!(new_index(&[5], &[7, 8]), Some(7));
    }
}
