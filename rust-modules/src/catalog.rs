//! Jellyfin library fetch/parse into the private catalog (was the file that carried the old name), read by the UI
//! via the retained publication (`hubs_snapshot()` → `HubsView`) and movie()/hub_item(), plus
//! urlenc_str (shared by posters/route).
//! The fetch + JSON parse go through the typed `crate::jellyfin` client (serde DTOs), with no
//! hand-built paths or `Value` scraping here.
//!
//! **This is the data module `stores::hubs` (`docs/stores-as-machines.md`) is a machine over** —
//! each production `Bridge` owns a `stores::hubs::HubsStore`, whose `run`/`run_with_directory`
//! forward each `HubsCmd` variant straight into `request_refetch_hubs`/`request_retry`/`reset`/
//! `edit_item` here against its own `CatalogState`/`Arc<CatalogAdapter>`, the same relationship the owned
//! `BrowseStore::run` has to Browse commands against its explicit state. **Those forwarding targets
//! cannot be scoped narrower than `pub(crate)`, and that is a fact about Rust module topology,
//! not an oversight**: `catalog` and `stores` are both top-level children of the crate root, so
//! neither is an ancestor of the other, and `pub(in path)` requires `path` to name an ancestor of
//! the ITEM's own module. There is no visibility keyword that means "visible to `stores::hubs`
//! and nobody else" for an item defined here. What IS enforceable, and is: (1) anything with no
//! caller outside this file at all — `hub_state` — is plain private, not `pub(crate)`; (2) every
//! mutator `stores::hubs` (or a test) can reach — `request_refetch_hubs`, `request_retry`,
//! `edit_item`, `tick`, `apply_landing`, `reset`, and the `_for_test` seeds — asserts
//! `crate::testlock::held()` under `#[cfg(test)]` before it touches the crate-wide test-only
//! state those seeds still share (see `lib.rs::testlock` and D5), which is the runtime half of
//! the same contract a compile-time visibility keyword cannot express across two sibling
//! modules. `ci/allow/mutators.txt`'s `# count: 0` already
//! proves no PRODUCTION line outside `catalog`/`stores::hubs` spells the old direct-call form; this
//! is the part that keyword-level `pub(super)` genuinely cannot add on top of that count.
use crate::registry::ServerId;
use std::os::raw::c_int;
use std::panic::catch_unwind;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

pub(crate) mod record;
pub(crate) mod initial;

/// Catalog rows Home holds at most, across EVERY source. A hard ceiling on the store the whole
/// screen indexes into, not a per-server one — see [`allot`] for how the sources divide it.
const MAX_MOVIES: usize = 256;

/// Shelves Home holds at most, across every source — the number of rows the grid can actually
/// address (the owned Home's `MAX_HUBS` is this constant, so the budget can never quietly stop matching
/// the array it is budgeting for).
///
/// It matters far more with two servers than it ever did with one. The truncation is in SHELF
/// ORDER, so a single greedy source — `/hubs` promotes several rows per library, and four
/// libraries already overrun this — used to be able to spend the entire allowance before the next
/// source got a row. That is starvation, and it is what [`allot`] exists to prevent.
pub(crate) const MAX_SHELVES: usize = 16;

/// Cards one shelf holds at most — the number the grid can address (the owned Home's `MAX_ITEMS` is this
/// constant, for the same reason [`MAX_SHELVES`] is).
///
/// It was unreachable with one server, because `/hubs?count=12` bounds every shelf at 12. The
/// MERGED deck is what reaches it: three sources' Continue Watching is up to 36 cards, and
/// the home grid's focus ring and its OK dispatch clamp differently past this number — the ring stops
/// at the last addressable card while the press opens whatever column the raw index names. Cap the
/// data and the two can never disagree.
pub(crate) const MAX_SHELF_ITEMS: usize = 24;

/// **A leaf the page can hold in full**: a film, or a video the library files as one. Named for the
/// one rule that turns on it: a press on this kind of card asks for the pre-playback window
/// (`app::input::activate_card`), because the page it opens is the item whose Play the window is.
pub(crate) const KIND_MOVIE: c_int = 0;

/// `skip_serializing_if` for a frame the payload never stated: an ABSENT width/height and a zero
/// one are the same fact, and a recording that predates the field must re-encode without it.
fn frame_unknown(value: &c_int) -> bool {
    *value == 0
}

pub(crate) const KIND_COLLECTION: c_int = 4;

/// Items asked of each hub endpoint, per source. `/hubs?count=` is items-per-hub, so this bounds
/// a shelf, never the number of shelves.
const HUB_FETCH_COUNT: i64 = 12;

/// A catalog row — owned strings (the old C-ABI fixed `[u8; N]` buffers are gone; no C
/// consumer remains). Fields pub(crate) so the UI / route / player read them directly.
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogMovie {
    /// WHICH SERVER this row came from. Every other identity on it — `rk`, `show_rk`, `part` — is a
    /// server-local key that a second server reuses from 1 (measured on a household with a shared
    /// server), so the row is only addressable as the PAIR `(sid, rk)`; see
    /// [`crate::registry::same_item`]. Stamped by the parser that produced the row from a value the
    /// SPAWNING thread captured, never from `server::current_server()` inside the worker — the row
    /// is parsed on a worker thread, and by the time it parses, "the current server" may already
    /// be a different machine than the one whose bytes it is holding.
    #[serde(with = "record::server_id")]
    pub(crate) sid: ServerId,
    /// The LIBRARY on `sid` this row came from (`librarySectionID`), 0 when the server sent none.
    /// The pin's grain: a whole-server `/hubs` answers with rows from every library, so this is the
    /// only thing that can keep an UNPINNED library's items off Home without a per-library fetch.
    pub(crate) sec: i64,
    pub(crate) title: String,
    pub(crate) year: c_int,
    pub(crate) rating: String,
    /// The item's GENRES, in the server's order — the home hero's meta row states them as a chip.
    /// Empty when the payload carried none (an old server, or a listing that did not ask).
    ///
    /// **Optional on the wire, and OMITTED when it has nothing to say.** A recording made before
    /// this field existed must still round-trip canonically (`metadata::record::validate`), which
    /// a `#[serde(default)]` alone cannot do: the old reply decodes, then re-encodes WITH the key
    /// and the check calls it drift. Skipping the default is what makes "absent" and "empty" one
    /// value on the wire.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) genres: Vec<String>,
    /// The selected file's video frame, for the quality chip. ZERO when the payload carried no
    /// `MediaSources`; the badge then simply is not drawn, exactly as a missing rating is not.
    /// Optional-and-omitted for the same reason as [`CatalogMovie::genres`].
    #[serde(default, skip_serializing_if = "frame_unknown")]
    pub(crate) width: c_int,
    #[serde(default, skip_serializing_if = "frame_unknown")]
    pub(crate) height: c_int,
    pub(crate) dur_ns: i64,
    pub(crate) part: String,
    pub(crate) thumb: String,
    /// The item's OWN thumb where [`CatalogMovie::thumb`] holds a substitute — i.e. an episode's 16:9
    /// still, empty on everything else. A landscape tile draws this; a portrait card draws `thumb`.
    pub(crate) still: String,
    pub(crate) art: String,
    pub(crate) summary: String,
    pub(crate) rk: String,
    pub(crate) vcodec: String,
    pub(crate) acodec: String,
    #[serde(with = "record::blur_bits")]
    pub(crate) blur: [[f32; 3]; 4],
    pub(crate) has_blur: bool,
    pub(crate) kind: c_int, // 0 = movie, 1 = show, 2 = season, 3 = episode, 4 = collection
    pub(crate) resume_ms: i64,  // viewOffset — drives the Continue Watching resume bar
    pub(crate) show_rk: String, // parent show rk (episode: grandparent; season: parent)
    pub(crate) season_index: c_int, // season number (episode: parentIndex; season: index)
    pub(crate) show_title: String, // episode: grandparentTitle; season: parentTitle
    pub(crate) ep_index: c_int, // episode only: episode number within the season
    /// Fully unwatched (movie/episode: no viewCount; show/season: zero viewed leaves).
    pub(crate) unwatched: bool,
    /// Fully **watched** — and deliberately NOT `!unwatched`, which is the trap this field exists to
    /// close. For a movie or episode the two are the same thing, but for a SHOW or SEASON
    /// `!unwatched` only means "at least one episode has been played", so a series you are three
    /// episodes into satisfies it. The tile mark is a claim of DONE (`ui::widgets::poster_mark`), so
    /// it needs `viewedLeafCount >= leafCount` instead: partly-watched sits with never-started under
    /// "no mark", because the honest statement about a show mid-run is the resume state of its next
    /// episode, which a poster in a grid does not have. Caught by a device capture — a library
    /// filtered to `unwatchedLeaves=1` had five tiles wearing a watched disc.
    ///
    /// The comparison is the house rule, not a new one: it is `metadata::Season::watched`'s, and the
    /// same one `fetch_detail` applies to a show — including the load-bearing `leaf_count > 0` half,
    /// without which a container the server sent no counts for is `0 >= 0` and reads as watched.
    pub(crate) watched: bool,
    /// `originallyAvailableAt`, verbatim (`YYYY-MM-DD`) or empty — the RELEASE DATE an episode
    /// shelf trails under a focused tile (`Library Screens.dc.html` E: "focus adds the episode's
    /// name and its one trailing fact — time left on Continue Watching, release date on Recently
    /// Released"). Formatted by [`crate::ui::fmt::pretty_date`], which already takes `year` as the
    /// fallback for an item the server dated only to a year.
    pub(crate) aired: String,
    /// A collection's member count (`childCount`) — its tile's caption, "12 items". 0 on every
    /// other kind, where the listing's count fields mean leaves rather than members.
    pub(crate) child_count: i64,
    /// `UserData.IsFavorite`. No card draws it; the detail page opens with it.
    /// Optional-and-omitted for the same reason as [`CatalogMovie::genres`], like the next one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) favorite: bool,
    /// What there is to choose between in the item's file. `None` when the listing named no
    /// streams (a show, or a query without `MediaSources`), which is not "nothing to choose".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) streams: Option<StreamCounts>,
}

/// How many tracks and versions an item offers, counted by the detail record's own rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StreamCounts {
    pub(crate) audio: u32,
    pub(crate) subtitles: u32,
    pub(crate) versions: u32,
}

impl CatalogMovie {
    /// Played fraction for the amber resume bar, or None when not in progress — THE one
    /// resume-bar rule, shared by the home shelves and the Library grid (it was copy-pasted
    /// into both screens before), and the definition of `PosterMark::InProgress`.
    ///
    /// **A resume point at or past the end is NOT in progress.** That is a finished item whose
    /// `viewOffset` the server never cleared, and counting it as in-progress drew a 100%-full bar
    /// that read as a rendering bug — and, once the poster's mark became the watched disc
    /// (2026-08-13), also suppressed the disc that item should be wearing, so a finished movie could
    /// end up with a full bar and no check. `ui::detail::ep_state` has always applied this rule to
    /// an episode still; now a poster and the filmstrip beside it cannot describe one item two ways.
    pub(crate) fn resume_frac(&self) -> Option<f32> {
        (self.resume_ms > 0 && self.dur_ns > 0
            && self.resume_ms * 1_000_000 < self.dur_ns)
            .then(|| (self.resume_ms as f32 * 1_000_000.0 / self.dur_ns as f32).clamp(0.0, 1.0))
    }
}

/// The card for `(sid, rk)` among `items`.
pub(crate) fn find_card<'a>(
    items: impl IntoIterator<Item = &'a CatalogMovie>, sid: ServerId, rk: &str,
) -> Option<&'a CatalogMovie> {
    items.into_iter().find(|m| crate::registry::same_item((m.sid, &m.rk), (sid, rk)))
}

// Published as one immutable allocation, on the main thread. Owned readers retain the Arc,
// so a later store commit cannot invalidate their data. Legacy accessors below still have the
// old main-thread/until-next-commit lifetime and are retired with their screens.
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HomeCatalog {
    items: Vec<CatalogMovie>,
    hubs: Vec<HubRow>,
    heroes: Vec<HeroSlot>,
}
static EMPTY_HOME: LazyLock<Arc<HomeCatalog>> = LazyLock::new(|| Arc::new(HomeCatalog::default()));

/// One Hubs owner's main-thread-only logical state (`docs/stores-as-machines.md`). Production
/// gains one through `stores::hubs::HubsStore`; the worker-touched half is [`CatalogAdapter`].
pub(crate) struct CatalogState {
    published: Option<Arc<HomeCatalog>>,
    /// The source table, in display order: our own servers first, then each shared one. Main
    /// thread only, so no lock is needed once this lives per-owner rather than behind a global.
    srcs: Vec<Src>,
    /// What the source table was last built from — the registry's exact roster generation and the
    /// pinned-library set. See the retired `SEEN` static's doc.
    seen: u64,
    /// …and what the roster SAID at the time. See the retired `SEEN_FACTS` static's doc.
    seen_facts: u32,
    /// Bumped by every authoritative fetch. See the retired `HUB_GEN` static's doc.
    hub_gen: u32,
    /// The retained Browse directory's semantic pin fingerprint as of the last merge. See the
    /// retired `LAST_SECTIONS_GEN` static's doc.
    last_sections_gen: u32,
    /// Moves every time the published catalog is replaced. See the retired `CATALOG_GEN` static's
    /// doc.
    pub(crate) catalog_gen: u32,
}

impl Default for CatalogState {
    fn default() -> Self {
        Self {
            published: None,
            srcs: Vec::new(),
            seen: u64::MAX,
            seen_facts: u32::MAX,
            hub_gen: 0,
            last_sections_gen: 0,
            catalog_gen: 0,
        }
    }
}

/// The `Arc`'d worker half of one Hubs owner: the landing mailbox and the request-id minter. A
/// worker captures a clone of the owning `Bridge`'s `Arc<CatalogAdapter>` before it spawns; rotating
/// the store's live `Arc` (on `HubsCmd::Reset`) orphans that clone harmlessly — the old worker can
/// still land, but only into a mailbox nothing reads any more.
pub(crate) struct CatalogAdapter {
    results: Mutex<Vec<Landing>>,
    /// Request-id allocation, shared across sources so an addressed Hubs result has a unique
    /// request id even when two servers are both on their first fetch. Per-adapter (not
    /// process-wide) is enough: a still-running old worker captured the RETIRED adapter and can
    /// only ever mint (or land) into it, never into the one a reset rotated in.
    next_request: AtomicU32,
}

impl Default for CatalogAdapter {
    fn default() -> Self {
        Self { results: Mutex::new(Vec::new()), next_request: AtomicU32::new(1) }
    }
}

fn published_home(state: &CatalogState) -> &Arc<HomeCatalog> {
    state.published.as_ref().unwrap_or(&EMPTY_HOME)
}

#[cfg(test)]
fn catalog(state: &CatalogState) -> &Vec<CatalogMovie> {
    &published_home(state).items
}

/// catalog row `i`, or None. [`commit`] is the one mutation and re-resolves the open surfaces
/// itself.
#[cfg(test)]
pub(crate) fn movie(state: &CatalogState, i: usize) -> Option<&CatalogMovie> {
    catalog(state).get(i)
}
/// Catalog index of the row `(sid, rk)` names, or -1.
///
/// **Server-scoped, and that is the whole point.** This used to scan `m.rk == rk` over one flat
/// catalog, which is unambiguous only while every row comes from one machine. On a Continue
/// Watching shelf merged across servers it is not: a friend's episode and one of ours can carry the
/// same ratingKey, so a bare-key scan returns whichever row is EARLIER — and the caller that
/// exposed it was `detail::mount_rk` (which then mounts the wrong backdrop, blur envelope and
/// selection). -1 stays "not in the hub catalog", which every caller already handles as
/// "off-catalog".
///
/// The item menu's Play-from-Start was the other caller and is not one any more: it carries the row
/// it was opened on (`screens::registry::ItemMenuArg`'s row), because a Library, Search or person-page tile is in no
/// hub at all and this answered -1 for every one of them.
#[cfg(test)]
pub(crate) fn index_of_rk(state: &CatalogState, sid: ServerId, rk: &str) -> c_int {
    catalog(state)
        .iter()
        .position(|m| crate::registry::same_item((m.sid, &m.rk), (sid, rk)))
        .map(|i| i as c_int)
        .unwrap_or(-1)
}

// ---- helpers ----
/// percent-encode into a String (Rust callers, e.g. app::adapters::poster::built_key)
pub(crate) fn urlenc_str(src: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(src.len());
    for &ch in src.as_bytes() {
        if ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_' | b'.' | b'~') {
            out.push(ch as char);
        } else {
            out.push('%');
            out.push(HEX[(ch >> 4) as usize] as char);
            out.push(HEX[(ch & 15) as usize] as char);
        }
    }
    out
}

// The full-library browse path lives in `crate::browse` (the Library screen's per-section
// PAGED catalog — sparse store + off-thread page fetches via `section_items_query`). This
// module stays hub-only.

// ---- home hubs: each hub is a titled slice of the catalog ----
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HubRow {
    title: String,
    hub_id: String, // locale-independent hubIdentifier ("home.continue", "home.movies.recent", …)
    // Provider listing path. Part of an identified hub's identity as well as the fallback when
    // `hubIdentifier` is absent: the old wire reused one identifier for section-specific rows while
    // publishing distinct keys. Kept verbatim — observed keys carry content-defining query terms
    // (`type`, `sectionID`, filters/sort), not the parent `/hubs?count=…` request's page size.
    key: String,
    /// Which SERVER this shelf's items came from, as the owner's handle ("friend") — empty
    /// whenever the row came from the signed-in user's own server, which is every row today.
    /// Empty is the ABSENCE of an annotation, not an empty one: the home shelf heading draws no
    /// separator and no second run at all for it (`ui::card_row::heading_flow`), so the annotation costs
    /// a single-server library nothing — no gap, no dot, no draw call. (The heading's INK changed in
    /// the same pass, which is a separate, deliberate harmonization; `heading_flow`'s doc has it.)
    /// Populated by the multi-server data layer when it lands.
    source: String,
    /// Every item the shelf's listing holds, which `len` caps — a linked collection heading's
    /// "· N" (`HubRef::total`). 0 when the server named no total.
    total: usize,
    start: usize,
    len: usize,
}
fn hubs(state: &CatalogState) -> &Vec<HubRow> {
    &published_home(state).hubs
}

// ---- rotating hero pool: curated catalog indices (Continue Watching then Recently Added) ----
const HERO_MAX: usize = 8;

/// One page of the rotating billboard: a catalog index, plus the handle of the SERVER the shelf it
/// was drawn from came from ("friend") — empty for the signed-in user's own, exactly as
/// [`HubRow::source`] means it.
///
/// The handle is carried on the SLOT rather than looked up from the item's shelf at draw time, and
/// that is the point of the type existing at all: the pool is the one place in the app that lifts
/// items OUT of their shelf order ([`own_items_first`] promotes an owned page to the front), so a
/// pool entry that only knew its catalog index would have to find its way back to a hub through a
/// range scan to answer "whose is this" — for a fact the build already had in its hand.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HeroSlot {
    idx: usize,
    source: String,
}
/// A retained publication, independent of subsequent store commits. Cloning copies one Arc,
/// never a movie or string. The status is captured alongside the catalog, including failed
/// fetches which keep the previous content and therefore do not move its generation.
#[derive(Clone)]
pub(crate) struct HubsSnapshot {
    data: Arc<HomeCatalog>,
    generation: u32,
    state: HubState,
}

pub(crate) fn hubs_snapshot(state: &CatalogState) -> HubsSnapshot {
    HubsSnapshot {
        data: Arc::clone(published_home(state)),
        generation: state.catalog_gen,
        state: hub_state(state),
    }
}

impl HubsSnapshot {
    /// An explicit empty retained publication; fixture construction must not capture globals.
    #[cfg(test)]
    pub(crate) fn empty_for_test() -> Self {
        Self { data: Arc::new(HomeCatalog::default()), generation: 0, state: HubState::Loading }
    }

    /// A publication holding exactly these shelves, each a `(hub_id, rows)` pair.
    #[cfg(test)]
    pub(crate) fn with_shelves_for_test(shelves: Vec<(&str, Vec<CatalogMovie>)>) -> Self {
        let mut data = HomeCatalog::default();
        for (hub_id, rows) in shelves {
            data.hubs.push(HubRow {
                title: hub_id.into(), hub_id: hub_id.into(), key: String::new(), source: String::new(),
                total: rows.len(), start: data.items.len(), len: rows.len(),
            });
            data.items.extend(rows);
        }
        Self { data: Arc::new(data), generation: 1, state: HubState::Ready }
    }

    pub(crate) fn view(&self) -> HubsView<'_> {
        HubsView { data: &self.data, generation: self.generation, state: self.state }
    }
}

/// Frame-borrowed Home data. Every reference is tied to the retained publication, not a static
/// catalog that an effect could replace. The bridge owns the snapshot; screens only get this.
#[derive(Clone, Copy)]
pub(crate) struct HubsView<'a> {
    data: &'a HomeCatalog,
    pub(crate) generation: u32,
    pub(crate) state: HubState,
}

#[derive(Clone, Copy)]
pub(crate) struct HubRef<'a> {
    pub(crate) identity: Option<HubIdentity<'a>>,
    pub(crate) title: &'a str,
    pub(crate) source: &'a str,
    pub(crate) items: &'a [CatalogMovie],
}

/// Provider identities are tagged: a listing key cannot collide with an identifier that
/// happens to contain the same bytes. An identifier is scoped by both server and its
/// provider-published listing key: the old wire reused `home.television.recent` for section rows,
/// while a cross-section row keeps one key even when its leading item's library changes. Neither
/// display text, item content nor position participates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum HubIdentity<'a> {
    ContinueWatching,
    Identifier { sid: ServerId, id: &'a str, key: &'a str },
    Key { sid: ServerId, key: &'a str },
}

/// Which shelves may feed the rotating hero pool, in one place so a backend's hub-id shape
/// cannot drift out of the rule unnoticed. On the old wire: the Continue Watching deck plus every
/// Recently Added variant (home.movies.recent, home.television.recent, promoted
/// <type>.recentlyadded.<id>) all carry "recent". Jellyfin: the per-view Latest shelves stamp
/// `jf.latest.<viewId>` (issue #43, that shape matched neither arm, so the billboard
/// never promoted Recently Added on this backend).
fn hero_eligible(hub_id: &str) -> bool {
    hub_id == "home.continue" || hub_id.contains("recent") || hub_id.starts_with("jf.latest.")
}

fn stable_hub_identity<'a>(row: &'a HubRow, items: &[CatalogMovie]) -> Option<HubIdentity<'a>> {
    if row.len == 0 { return None; }
    let sid = items.get(row.start)?.sid;
    if row.hub_id == "home.continue" { Some(HubIdentity::ContinueWatching) }
    else if !row.hub_id.is_empty() {
        Some(HubIdentity::Identifier { sid, id: &row.hub_id, key: &row.key })
    }
    else if !row.key.is_empty() { Some(HubIdentity::Key { sid, key: &row.key }) }
    else { None }
}

#[derive(Clone, Copy)]
pub(crate) struct HeroRef<'a> {
    pub(crate) item: &'a CatalogMovie,
    pub(crate) source: &'a str,
}

impl<'a> HubsView<'a> {
    pub(crate) fn hub_count(self) -> usize { self.data.hubs.len() }
    pub(crate) fn hero_count(self) -> usize { self.data.heroes.len() }
    pub(crate) fn hub(self, index: usize) -> Option<HubRef<'a>> {
        let row = self.data.hubs.get(index)?;
        let end = row.start.checked_add(row.len)?;
        Some(HubRef {
            identity: stable_hub_identity(row, &self.data.items),
            title: &row.title, source: &row.source,
            items: self.data.items.get(row.start..end)?,
        })
    }
    pub(crate) fn hero(self, index: usize) -> Option<HeroRef<'a>> {
        let slot = self.data.heroes.get(index)?;
        Some(HeroRef { item: self.data.items.get(slot.idx)?, source: &slot.source })
    }

    /// Server-scoped catalog lookup by `(sid, rk)`, over the retained publication rather than a
    /// global — see [`index_of_rk`]'s doc for why the scan must not compare `rk` alone.
    pub(crate) fn find(self, sid: ServerId, rk: &str) -> Option<&'a CatalogMovie> {
        find_card(&self.data.items, sid, rk)
    }

    /// The episode a started show would continue with, as Continue Watching and Next Up state it.
    pub(crate) fn next_episode(self, sid: ServerId, show_rk: &str) -> Option<&'a CatalogMovie> {
        self.data.hubs.iter()
            .filter(|hub| matches!(hub.hub_id.as_str(), "home.continue" | "jf.nextup"))
            .filter_map(|hub| self.data.items.get(hub.start..hub.start.checked_add(hub.len)?))
            .flatten()
            .find(|m| m.kind == 3 && crate::registry::same_item((m.sid, &m.show_rk), (sid, show_rk)))
    }
}

/// **Own items first — an ORDERING, not a filter** (Shared Sources, deliverable C).
///
/// A borrowed item may not hold the FIRST rotation while the owner contributes at least one, so the
/// app's front door opens on your own library and a friend's film arrives one 8-second flip in,
/// attributed. Everything else about the pool is untouched: it stays merged, in the order the
/// shelves produced it, and the promoted page is lifted out and re-inserted rather than sorted, so
/// `[B1, B2, O1, O2, B3]` becomes `[O1, B1, B2, O2, B3]` — one page moves, nothing is dropped and
/// nothing else is reordered.
///
/// Filtering instead would leave a borrowed-only account with **no hero at all**, and would overrule
/// a pin the user made; that is why a pool with nothing of our own in it is left exactly as it is and
/// opens on a borrowed page. This is also why the rule needs no switch of its own: the pool is built
/// from included sources only, so a borrowed hero is always the consequence of a pin.
fn own_items_first(pool: &mut Vec<HeroSlot>) {
    if pool.first().map(|s| s.source.is_empty()).unwrap_or(true) {
        return; // nothing pooled, or one of ours already opens the door
    }
    if let Some(k) = pool.iter().position(|s| s.source.is_empty()) {
        let own = pool.remove(k);
        pool.insert(0, own);
    }
}

/// number of home hubs
pub(crate) fn hub_count(state: &CatalogState) -> usize {
    hubs(state).len()
}
/// Item count in hub `i`, read straight off the published catalog. Test-only: production reads
/// the retained publication ([`HubsView::hub`]), and this is what other modules' store and
/// dispatcher tests assert a landing with.
#[cfg(test)]
pub(crate) fn hub_len(state: &CatalogState, i: usize) -> usize {
    hubs(state).get(i).map(|h| h.len).unwrap_or(0)
}

/// item `col` of hub `hub`, or None
#[cfg(test)]
pub(crate) fn hub_item(state: &CatalogState, hub: usize, col: usize) -> Option<&CatalogMovie> {
    let h = hubs(state).get(hub)?;
    if col < h.len {
        movie(state, h.start + col)
    } else {
        None
    }
}

/// Refetch the home hubs OFF the main thread — every source on a worker, the owned one included,
/// landing through [`pump`] like any other fetch. **MAIN THREAD, NON-BLOCKING.**
///
/// No reconcile call here, and none is owed anywhere: [`commit`] performs the re-selection and the
/// repaint itself, at the only moment the catalog those surfaces index into actually moves.
fn request_refetch_hubs_with_scope(state: &mut CatalogState, adapter: &Arc<CatalogAdapter>, scope: &BrowseScope,
    launch: &mut dyn FnMut(HubRequest) -> bool) {
    // A test reaching this outside `crate::testlock::serial()` races some other module's test — see
    // `lib.rs::testlock`.
    #[cfg(test)]
    crate::testlock::assert_held("the hub catalog (request_refetch_hubs)");
    state.hub_gen = state.hub_gen.wrapping_add(1); // supersede every retry already in flight
    sync_roster_with_scope(state, scope);
    let gen = state.hub_gen;
    let mut srcs = std::mem::take(&mut state.srcs);
    // A superseded worker's landing is dropped on the generation above, so releasing the
    // single-flight latches here cannot double-apply anything — and without it a source whose
    // worker was in flight across this call would stay latched and never fetch again. An
    // authoritative request supersedes any older flight, so release every latch here.
    for s in srcs.iter_mut() {
        s.fetching = false;
        retry_now_with(gen, adapter, s, launch);
    }
    state.srcs = srcs;
}

/// A local, **optimistic** edit to what the shelves say about one item — applied before the write
/// that justifies it has left the machine, so a press lands on the panel at once however far away
/// the item's server is. See [`edit_item_with_scope`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum LocalEdit {
    /// The item is now watched (`true`) or unwatched (`false`), everywhere it appears.
    Watched(bool),
    /// The item's heart, which only the detail page draws and every card carries to it.
    Favorite(bool),
    /// The item has been hidden from Continue Watching (`removeFromContinueWatching`) — it leaves
    /// the deck and NOTHING else about it changes, which is exactly what that endpoint does.
    LeftTheDeck,
}

impl LocalEdit {
    /// The edit's effect on one matching card. Leaving the deck changes no card.
    pub(crate) fn apply(self, m: &mut CatalogMovie) {
        match self {
            LocalEdit::Watched(on) => set_watched(m, on),
            LocalEdit::Favorite(on) => m.favorite = on,
            LocalEdit::LeftTheDeck => {}
        }
    }
}

/// Apply `edit` to every shelf row naming `(sid, rk)` and re-commit Home under the retained Browse
/// scope. Returns whether anything
/// matched. **MAIN THREAD** — it rebuilds the catalog the UI holds `&'static` rows out of.
///
/// It edits each source's own last PROJECTION and re-runs the pure [`merge`], rather than splicing
/// the committed catalog: `HubRow` addresses its cards as a `start`/`len` window into one flat
/// `Vec`, and the hero pool holds indices into the same, so removing a row by hand means fixing up
/// every window behind it and every pool slot — three chances to leave the three statics disagreeing,
/// which is the exact class `commit`'s doc says they move together to avoid. Re-merging is arithmetic
/// the module already trusts, and it also lets a shelf that lost a card refill from the budget.
///
/// This is one half of a pair and is useless alone: it is what the user SEES, and the refetch the
/// write's landing kicks is what the server SAYS. Where they disagree the refetch wins, silently.
#[cfg(test)]
fn edit_item(state: &mut CatalogState, sid: ServerId, rk: &str, edit: LocalEdit) -> bool {
    edit_item_with_scope(state, sid, rk, edit, &BrowseScope::standalone())
}

fn edit_item_with_scope(
    state: &mut CatalogState,
    sid: ServerId,
    rk: &str,
    edit: LocalEdit,
    scope: &BrowseScope,
) -> bool {
    // Same test-only catalog guard as `request_refetch_hubs` — the catalog is `CatalogState`, a
    // field of the per-`Bridge` `HubsStore`, not a crate-global; see `lib.rs::testlock` and D5.
    #[cfg(test)]
    crate::testlock::assert_held("the hub catalog (edit_item)");
    let mut hit = false;
    for s in state.srcs.iter_mut() {
        if let Some(b) = s.last.as_mut() {
            hit |= apply_edit(b, sid, rk, edit);
        }
    }
    if !hit {
        return false; // the item is on no shelf (a Library-grid or Related item): nothing to redraw
    }
    let build = merge_with_scope(&state.srcs, scope);
    adopt_browse_scope(state, scope);
    commit(state, build);
    true
}

/// [`edit_item_with_scope`] on ONE source's projection. Pure — no statics, no I/O — so the rule is
/// graded on the host rather than inferred from a screenshot.
fn apply_edit(b: &mut SourceBuild, sid: ServerId, rk: &str, edit: LocalEdit) -> bool {
    let mine = |m: &CatalogMovie| crate::registry::same_item((m.sid, &m.rk), (sid, rk));
    match edit {
        LocalEdit::Watched(_) | LocalEdit::Favorite(_) => {
            let mut hit = false;
            for c in b.cw.iter_mut() {
                if mine(&c.m) {
                    edit.apply(&mut c.m);
                    hit = true;
                }
            }
            for m in b.shelves.iter_mut().flat_map(|s| s.items.iter_mut()) {
                if mine(m) {
                    edit.apply(m);
                    hit = true;
                }
            }
            hit
        }
        LocalEdit::LeftTheDeck => {
            let before = b.cw.len();
            b.cw.retain(|c| !mine(&c.m));
            b.cw.len() != before
        }
    }
}

/// The three fields one row's watch state is spread over, moved together.
///
/// `resume_ms` goes with them, and it is the half that is easy to miss: [`CatalogMovie::resume_frac`]
/// takes PRECEDENCE over the watched flag at the mark (`ui::widgets::poster_mark` — a re-watch in
/// flight outranks a finished item), so a row left holding its old `viewOffset` would wear the
/// progress bar it had before and show no tick at all — the press would read as having done
/// nothing. An unscrobble genuinely clears `viewOffset` server-side, and a scrobbled item leaves
/// the deck; where the server disagrees, its own refetch is a moment behind this and wins.
///
/// `pub(crate)` because the hub catalog stopped being the only store an optimistic edit reaches:
/// `browse`, `search` and `person` each hold their own rows and each flips them the same way, and
/// three copies of "which three fields" is three chances for one of them to leave the resume bar on.
pub(crate) fn set_watched(m: &mut CatalogMovie, on: bool) {
    m.watched = on;
    m.unwatched = !on;
    m.resume_ms = 0;
}

/// The catalog/hubs/pool triple the merge produces, before it is committed.
type HubBuild = (Vec<CatalogMovie>, Vec<HubRow>, Vec<HeroSlot>);

// ---- one source's contribution -----------------------------------------------------------------

/// A Continue Watching entry, carrying the sort key the MERGE needs. `lastViewedAt` used to be read
/// off the wire DTO and thrown away at parse time, because one server's hub arrived already in the
/// right order; across sources the order has to be re-established after the fact, so the key has to
/// survive the projection.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CwItem {
    last_viewed_at: i64,
    m: CatalogMovie,
}

/// One shelf as a source projected it: rows already parsed, filtered and stamped with the server
/// they came from, so the merge is pure arithmetic over owned data and never touches a wire DTO.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Shelf {
    title: String,
    hub_id: String,
    key: String,
    items: Vec<CatalogMovie>,
    /// Every item the hub's listing holds (`server::Hub::total`) — a collection shelf's "· N".
    #[serde(default)]
    total: usize,
}

/// ONE source's whole contribution to Home — its Continue Watching items (merged with everyone
/// else's into a single shelf) and its own shelves (kept whole, annotated with its owner's handle).
///
/// Owned data only, so a worker can build it and hand it over through the mailbox, and a source can
/// KEEP the last one it answered with across a failure.
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceBuild {
    cw: Vec<CwItem>,
    shelves: Vec<Shelf>,
}

/// GET the Jellyfin home surface and project it into this source's [`SourceBuild`] (flavor
/// `jellyfin`). The same two-piece contract as [`fetch_source`]: `None` is a FAILED fetch
/// (retry on the ladder), `Some` with empty shelves is a server that answered with nothing on
/// it. What Home is built from is Jellyfin's own vocabulary rather than `/hubs`: Continue
/// Watching is `/Items/Resume` (the deck, server-sorted by last-played) and each
/// movies/tvshows view contributes one Recently Added shelf from `/Items/Latest`.
fn fetch_source_jellyfin(c: &'static crate::jellyfin::JfClient, sid: ServerId) -> Option<SourceBuild> {
    // A row earns its card the same way the retired projection's `keep` decided it: a title to
    // name it and a poster to draw. Jellyfin ids are GUIDs, so the catalog pin (`sec`) has no
    // per-library meaning here and stays 0 — listings are scoped at query time instead.
    let keep = |it: &crate::jellyfin::BaseItemDto| {
        let m = crate::jellyfin::movie_from_dto(it, sid, 0)?;
        (!m.title.is_empty() && !m.thumb.is_empty()).then_some(m)
    };

    let resume = c.resume(HUB_FETCH_COUNT)?;
    let mut out = SourceBuild::default();
    out.cw = resume
        .items
        .iter()
        .filter_map(|it| {
            keep(it).map(|m| CwItem {
                // Jellyfin's resume list is already last-played ordered. The retired merge key
                // (`lastViewedAt`) has no counterpart on the row, so 0 keeps that order intact.
                last_viewed_at: 0,
                m,
            })
        })
        .collect();

    // Next Up (issue #44): the next unseen episode of every started series, which Jellyfin's
    // own clients surface as a first-class Home row beside Continue Watching. It leads the
    // shelves for exactly that reason. A failed NextUp fails nothing else: Resume already
    // committed above and the Latest shelves below are independent — the same one-shelf
    // isolation the Latest arm documents.
    if let Some(next) = c.next_up_all(HUB_FETCH_COUNT) {
        let items: Vec<CatalogMovie> = next.items.iter().filter_map(keep).collect();
        if !items.is_empty() {
            out.shelves.push(Shelf {
                title: crate::i18n::msg::browse_jellyfin_next_up().to_string(),
                // Not hero-eligible on purpose: a billboard sells art, and this row sells the
                // next episode of a specific show (hero_eligible names the accepted shapes).
                hub_id: "jf.nextup".to_string(),
                key: String::new(),
                total: items.len(),
                items,
            });
        }
    }

    let views = c.views()?;
    for v in &views.items {
        // Movies and TV shows are the app's honest scope (README's words, still true on this
        // backend); a mixed/music/photos view is skipped rather than half-rendered.
        if !matches!(v.collection_type.as_deref(), Some("movies") | Some("tvshows")) {
            continue;
        }
        // A failed Latest fails the SHELF, not the source: Resume already committed above, and
        // one unreadable library must not blank the deck with it.
        let Some(latest) = c.latest(&v.id, HUB_FETCH_COUNT) else {
            continue;
        };
        let items: Vec<CatalogMovie> = latest.items.iter().filter_map(keep).collect();
        if items.is_empty() {
            continue;
        }
        out.shelves.push(Shelf {
            title: format!("{} - {}", crate::i18n::msg::browse_library_hub_recently_added(), v.name),
            hub_id: format!("jf.latest.{}", v.id),
            // The hub key the old shelves carried (what a click resolves to) has no Jellyfin
            // counterpart — a Latest shelf is a query, not an addressable hub.
            key: String::new(),
            total: items.len(),
            items,
        });
    }
    Some(out)
}

// ---- the merge: every source, one Home ----------------------------------------------------------

/// Divide `budget` between sources that each want `want[i]`, so that **no source can starve
/// another**.
///
/// This is the whole of the multi-server budget rule. Handing the budget out first-come (which is
/// what a single running total does, and what this module did while there was only ever one server)
/// means the first source spends it: `/hubs` promotes several rows per library, so a four-library
/// server alone overruns [`MAX_SHELVES`] and a share behind it draws nothing at all.
///
/// It is water-filling, not a flat `budget / n`: the smallest demand is served first and what it
/// does not use is RE-DIVIDED among the rest, so a modest source costs nobody anything and two
/// greedy ones still split what is left evenly. A leftover pass in source order instead would hand
/// every unclaimed row to whoever came first, which is the starvation this exists to prevent
/// wearing a fairer name. Pure, so the rule is graded on the host rather than inferred from a
/// screenshot.
///
/// `pub(crate)` for `crate::person`, whose Movies/Shows shelves are the same merge one level down:
/// a prolific actor's films on the server you arrived through would otherwise fill the row and
/// leave the share behind it nothing — which is the bug that store exists to fix, re-created inside
/// it. One water-filling rule, not two.
pub(crate) fn allot(budget: usize, want: &[usize]) -> Vec<usize> {
    let n = want.len();
    let mut out = vec![0usize; n];
    let mut left = budget;
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| want[i]); // stable: equal demands keep source order, our own first
    for (k, &i) in order.iter().enumerate() {
        // `.max(1)` so a budget smaller than the source count reaches as many sources as it can
        // rather than nobody; `.min(left)` keeps that honest once it runs out.
        let share = (left / (n - k)).max(1).min(left);
        out[i] = want[i].min(share);
        left -= out[i];
    }
    out
}

/// Merge every source's last good projection into the one catalog/hubs/pool triple the UI reads.
/// PURE — no statics, no I/O — which is what makes the ordering, the annotation and the budget
/// gradeable on the host.
///
/// The shape of Home, in order:
/// 1. **Continue Watching**, merged across every source and sorted by `lastViewedAt` descending, so
///    a borrowed item holds first position exactly when the owner watched it last. It carries NO
///    annotation (see [`HubRow::source`]). This is the official client's own shape: the owner's
///    screenshots show a friend's two films sitting BETWEEN their own three, in one row.
/// 2. **Every other shelf**, source by source in roster order — the owned server's first, then each
///    shared server's, contiguously, because adjacency is the grouping device.
///
/// A source that has never answered contributes nothing at all: no heading, no empty shelf, no
/// placeholder row. One that answered and has since failed keeps the shelves it last had, which is
/// the other half of the same rule — a transient failure must not blank a populated Home, and a
/// source that is really gone leaves the ROSTER, which is what drops its shelves.
#[cfg(test)]
fn merge(srcs: &[Src]) -> HubBuild {
    merge_with_scope(srcs, &BrowseScope::standalone())
}

fn merge_with_scope(srcs: &[Src], scope: &BrowseScope) -> HubBuild {
    let pins = &scope.pins;
    let live: Vec<(&str, &SourceBuild)> = srcs
        .iter()
        .filter_map(|s| s.last.as_ref().map(|b| (s.handle.as_str(), b)))
        .collect();

    let mut new_cat: Vec<CatalogMovie> = Vec::new();
    let mut new_hubs: Vec<HubRow> = Vec::new();
    // Parallel to `new_cat`: the HANDLE of the source each row came from. The hero pool is the only
    // reader, and it needs the fact per ITEM rather than per shelf — the merged deck's own `source`
    // is empty by design, so a slot that took its handle from its shelf would attribute every
    // borrowed film in Continue Watching to nobody, and `own_items_first` would think our own
    // library already opened the door.
    let mut row_handle: Vec<&str> = Vec::new();

    // ---- 1. the merged deck ----
    let mut cw: Vec<(&str, &CwItem)> = live
        .iter()
        .flat_map(|(h, b)| b.cw.iter().map(move |c| (*h, c)))
        .filter(|(_, c)| item_pinned(pins, &c.m))
        .collect();
    // stable: equal timestamps keep source order, so the owned server wins a tie
    cw.sort_by(|a, b| b.1.last_viewed_at.cmp(&a.1.last_viewed_at));
    cw.truncate(MAX_SHELF_ITEMS);
    for (h, c) in &cw {
        new_cat.push(c.m.clone());
        row_handle.push(h);
    }
    if !new_cat.is_empty() {
        new_hubs.push(HubRow {
            // the hub id the rest of the module matches on (hero-pool eligibility,
            // `hub_is_continue`), rather than the dedicated hub's own "continueWatching"
            title: crate::i18n::msg::browse_home_continue_watching().to_string(),
            hub_id: "home.continue".to_string(),
            key: String::new(),
            source: String::new(),
            total: 0,
            start: 0,
            len: new_cat.len(),
        });
    }

    // ---- 2. every other shelf, grouped by source ----
    let shelf_want: Vec<usize> = live.iter().map(|(_, b)| b.shelves.len()).collect();
    let row_want: Vec<usize> = live
        .iter()
        .map(|(_, b)| b.shelves.iter().map(|s| s.items.len()).sum())
        .collect();
    let shelves_for = allot(MAX_SHELVES - new_hubs.len(), &shelf_want);
    let rows_for = allot(MAX_MOVIES - new_cat.len(), &row_want);

    for (i, (handle, b)) in live.iter().enumerate() {
        let mut rows_left = rows_for[i];
        for sh in b.shelves.iter().take(shelves_for[i]) {
            let start = new_cat.len();
            // Filtered BEFORE the take, so an unpinned library cannot spend a pinned one's row
            // budget — and a shelf left with nothing contributes no `HubRow` below, which is how an
            // unpinned library's whole shelf disappears rather than becoming an empty heading.
            for m in sh
                .items
                .iter()
                .filter(|m| item_pinned(&pins, m))
                .take(rows_left.min(MAX_SHELF_ITEMS))
            {
                new_cat.push(m.clone());
                row_handle.push(handle);
            }
            rows_left -= new_cat.len() - start;
            if new_cat.len() > start {
                new_hubs.push(HubRow {
                    title: sh.title.clone(),
                    hub_id: sh.hub_id.clone(),
                    key: sh.key.clone(),
                    source: (*handle).to_string(),
                    total: sh.total,
                    start,
                    len: new_cat.len() - start,
                });
            }
        }
    }

    // ---- 3. the rotating hero pool ----
    // Continue Watching items first, then Recently Added, deduped by the item's IDENTITY. Require
    // landscape `art` (the hero draws a full-bleed backdrop) and skip seasons (a bare "Season 1"
    // makes a poor billboard). Capped at HERO_MAX.
    let mut new_pool: Vec<HeroSlot> = Vec::new();
    for hub in &new_hubs {
        // Match on the locale-independent hubIdentifier, not the localized display title
        // (hero_eligible names every shape).
        let eligible = hero_eligible(&hub.hub_id);
        if !eligible {
            continue;
        }
        for idx in hub.start..hub.start + hub.len {
            if new_pool.len() >= HERO_MAX {
                break;
            }
            let m = &new_cat[idx];
            if m.art.is_empty() || m.kind == 2 {
                continue; // need landscape art; skip seasons
            }
            // dedup by the item's IDENTITY, not by its bare key: two shelves merged from two
            // servers can each contribute a different film numbered 1, and a bare-key dedup would
            // silently drop the second from the hero rotation.
            //
            // NB the pool holds `HeroSlot`s, so the index is `s.idx` — unit 12's hero-ordering work
            // and unit 3's identity work landed in this same expression from opposite directions.
            if new_pool.iter().any(|s| {
                crate::registry::same_item((new_cat[s.idx].sid, &new_cat[s.idx].rk), (m.sid, &m.rk))
            }) {
                continue;
            }
            new_pool.push(HeroSlot {
                idx,
                source: row_handle[idx].to_string(),
            });
        }
    }
    // …and only now is the order decided: the pool is assembled shelf by shelf, so which server
    // opens the door is not knowable until every shelf has contributed.
    own_items_first(&mut new_pool);
    (new_cat, new_hubs, new_pool)
}

// ---- fetch state machine: PER SOURCE loading / ready / failed + the automatic-retry backoff ----
//
// Modelled on `browse.rs`'s page store, deliberately, because it already learned two of the three
// lessons this needed: a FAILED fetch must never overwrite a populated store (one wifi hiccup used
// to blank a whole grid permanently), and a fast-failing network must be held off by a countdown
// rather than re-spawning a worker every frame.
//
// The third only appears with a second server, and every piece of it was process-global before:
// **a verdict belongs to a SOURCE, not to Home.** One `?` chain meant a dead share aborted the whole
// build and nothing committed, so a cold boot said "Can't reach your Jellyfin server" about
// a library that was answering perfectly well. One in-flight latch meant a share that takes eight
// seconds to time out held the owned server's retry behind it. One backoff meant the ladder a dead
// share had climbed to 30 s was the ladder every other source then waited on.

/// What a source's last fetch produced. Home's loading / empty / error read-out is a projection of
/// these ([`hub_state`] folds them): an empty catalog is only an empty *screen* when a fetch
/// actually succeeded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HubState {
    /// a fetch is in flight, or the first one hasn't run yet — nothing to show is not an answer
    Loading,
    /// the server answered; the catalog is whatever it says it is (possibly legitimately empty)
    Ready,
    /// the fetch failed — whatever this source last answered with is untouched and [`pump`] is
    /// counting down to the next automatic attempt for it alone
    Failed,
}

/// A source Home is built from, plus everything the fetch state machine knows about it.
/// Main-thread only, behind [`SRCS`].
struct Src {
    /// The registry slot every fetch for this source is issued through — and the id stamped onto
    /// every row it parses.
    sid: ServerId,
    token_gen: u32,
    /// **The CREDIT** for this source — `server::servers::owner_credit`'s answer, stamped onto every
    /// shelf and hero row this source contributes. `"friend"` for a borrowed server; **empty when
    /// there is nobody to credit**, which is our own server, the household's own server whichever
    /// profile is watching, and a share the account service never named. Read from the registry at
    /// [`sync_roster`] time, never inside a worker.
    ///
    /// [`roster`] groups the uncredited ones first, so an empty string also orders Home. That is
    /// the right answer for the first two cases and the wrong one for the third; it was wrong for
    /// the third before this field held a credit too.
    handle: String,
    state: HubState,
    /// Single flight, PER SOURCE. Cleared only where a landing is taken, where the spawn was
    /// refused, or where an authoritative fetch has invalidated everything in flight — drop one of
    /// those and this source never fetches again for the rest of the session.
    fetching: bool,
    /// Assigned by every [`kick`] from the store-wide request sequence. A landing whose seq is not
    /// the latest is a superseded worker's and
    /// is dropped: [`HUB_GEN`] says "a different account or server set", this says "an older attempt
    /// at the same one", and only the pair rules out both double-applies.
    seq: u32,
    retry_s: f32,
    retry_n: u32,
    /// The projection this source last ANSWERED with, kept across a failure. This is what makes a
    /// failure never blank a populated Home; `None` (never answered) is what makes a dead source
    /// contribute nothing at all — no heading, no empty shelf, no spinner row.
    last: Option<SourceBuild>,
}

impl Src {
    /// The request-state transition, independent of thread creation and network I/O. Mint only
    /// after admission to this source's single flight; the adapter receives the captured value.
    fn begin_request(
        &mut self,
        resource: HubClientRef,
        instance: u32,
        token_gen: u32,
        generation: u32,
        mint: impl FnOnce() -> u32,
    ) -> Option<HubRequest> {
        if self.fetching { return None; }
        let request = HubRequest {
            gen: generation, seq: mint(), sid: self.sid,
            client: LandingClient { instance, resource }, token_gen,
        };
        self.token_gen = request.token_gen;
        self.fetching = true;
        self.state = HubState::Loading;
        self.retry_s = 0.0;
        self.seq = request.seq;
        Some(request)
    }

    fn new(sid: ServerId, handle: String) -> Src {
        Src {
            sid,
            // The single-source app's only source is the Jellyfin server, whose client has no
            // token rotation: the generation is the constant the landing wire carries (0).
            token_gen: 0,
            handle,
            state: HubState::Loading,
            fetching: false,
            seq: 0,
            retry_s: 0.0,
            retry_n: 0,
            last: None,
        }
    }
}

// The source table and the roster fingerprint (SRCS/SEEN/SEEN_FACTS) live as `CatalogState` fields
// now — `state.srcs`/`state.seen`/`state.seen_facts` — rebuilt from the roster by
// `sync_roster_with_scope`; main-thread only, so no lock is needed.

/// The one-fetch resource a request carries to its worker. The Jellyfin flavor's single source
/// holds the installed Jellyfin client, leaked-static precisely so this reference stays valid
/// across a mid-request re-point. The retired per-source arm leaked its registry slot the same way.
#[derive(Clone, Copy)]
enum HubClientRef {
    /// The Jellyfin flavor has ONE source — the server the boot flow authenticated against —
    /// and no registry slot behind it, so no instance/token generation to fingerprint.
    Jellyfin(&'static crate::jellyfin::JfClient),
}

/// One adapter resource and the logical identity under which this arrival knows it.
#[derive(Clone, Copy)]
struct LandingClient {
    /// Logical identity in the recording's process, preserved when replay binds another resource.
    instance: u32,
    resource: HubClientRef,
}

/// Everything a Home fetch needs from the main thread, captured before the adapter runs.
/// Completing it reads no current source, registry, generation or token state.
pub(crate) struct HubRequest {
    gen: u32,
    seq: u32,
    sid: ServerId,
    client: LandingClient,
    token_gen: u32,
}

impl HubRequest {
    pub(crate) fn descriptor(&self) -> (u32, u32, u16, u32, u32) {
        (self.gen, self.seq, self.sid.raw(), self.client.instance, self.token_gen)
    }
    fn complete(self, build: Option<SourceBuild>) -> Landing {
        Landing { gen: self.gen, seq: self.seq, sid: self.sid,
            client: Some(self.client), token_gen: self.token_gen, build }
    }
}

/// One source's finished (or failed) off-thread fetch. `build: None` deliberately carries no data,
/// so a failure can never be mistaken for "the server returned nothing".
#[derive(Clone)]
pub(crate) struct Landing {
    gen: u32,
    seq: u32,
    sid: ServerId,
    client: Option<LandingClient>,
    token_gen: u32,
    build: Option<SourceBuild>,
}
impl Landing {
    pub(crate) fn request_id(&self) -> u32 { self.seq }
}

/// The retained Browse directory's semantic pin fingerprint as of the last merge. The field keeps
/// its historical name because `catalog::initial` records and restores it, but an owner-local section
/// generation alone aliases independent Browse stores. Zero remains the empty standalone scope.
/// The backoff ladder's ends. A TV parked on a sleeping server must keep trying — that IS the
/// feature — without ever becoming a request loop, so the wait doubles from `MIN` to a `MAX`
/// that still recovers within half a minute of the server coming back.
const RETRY_MIN_S: f32 = 2.0;
const RETRY_MAX_S: f32 = 30.0;

/// Wait before attempt `fails + 1`: 2s, 4s, 8s, 16s, then 30s forever. Pure — host-tested.
pub(crate) fn backoff_secs(fails: u32) -> f32 {
    crate::net::backoff(fails.saturating_sub(1),
        std::time::Duration::from_secs_f32(RETRY_MIN_S),
        std::time::Duration::from_secs_f32(RETRY_MAX_S)).as_secs_f32()
}

/// Home's fetch state, folded from every source — what the loading / empty / error read-out reads.
///
/// **Any source answering makes Home answered**, and the total-failure read-out is reserved for the
/// case where every one of them failed. The whole point of the fold: "Can't reach your Jellyfin
/// server", drawn because a friend's machine is asleep, is a lie about the library that works.
/// No source at all (before the first install) is Loading — nothing to show is not an answer.
// Only `hubs_snapshot` and this module's own tests read the fold; nothing outside `catalog.rs` names
// it, so it stays module-private — the D3 hardening this file's other mutators cannot get (a
// sibling of `stores`, not a child of it, so `pub(crate)` is the tightest visibility Rust allows
// them; see the doc above `edit_item`/`reset`/`tick` et al.).
fn hub_state(state: &CatalogState) -> HubState {
    let s = &state.srcs;
    if s.iter().any(|x| x.state == HubState::Ready) {
        HubState::Ready
    } else if !s.is_empty() && s.iter().all(|x| x.state == HubState::Failed) {
        HubState::Failed
    } else {
        HubState::Loading
    }
}

/// The only Browse facts Home consumes. Controlled execution snapshots these from the Bridge's
/// retained directory. Standalone Home fixtures have no Browse owner and therefore no known pin
/// table; the normal unknown-library policy remains in force for them.
struct BrowseScope {
    sections_gen: u32,
    pins: Vec<(ServerId, i64, bool)>,
}

impl BrowseScope {
    fn standalone() -> Self {
        Self { sections_gen: 0, pins: Vec::new() }
    }

    fn retained(directory: crate::stores::browse::DirectoryView<'_>) -> Self {
        Self { sections_gen: directory.sections_gen(), pins: directory.favorite_sections().to_vec() }
    }

    /// Semantic pin-table identity. Browse generations are owner-local, so two independent stores
    /// may both report generation zero while naming different libraries. The replayed cache fields
    /// are fixed-width atomics; fold the actual `(server, section, pin)` input into that existing
    /// shape instead of adding a global owner selector.
    fn cache_key(&self) -> u32 {
        if self.pins.is_empty() {
            return 0;
        }
        let mut hash = 0x811c_9dc5u32;
        let mut fold = |bytes: &[u8]| {
            for byte in bytes {
                hash = (hash ^ u32::from(*byte)).wrapping_mul(0x0100_0193);
            }
        };
        fold(&self.sections_gen.to_le_bytes());
        fold(&(self.pins.len() as u64).to_le_bytes());
        for (sid, section, pinned) in &self.pins {
            fold(&sid.raw().to_le_bytes());
            fold(&section.to_le_bytes());
            fold(&[*pinned as u8]);
        }
        hash
    }
}

/// May this row appear on Home? **Per LIBRARY, which is the grain the switch offers.**
///
/// `/hubs` is a whole-SERVER request and answers with rows from every library on that server, so
/// without this the finest gate available was "does this server feed Home at all" — and unpinning
/// one library of a two-library server changed nothing at all on screen. Owner-reported.
///
/// Unknown is ALLOWED, in both directions: a row whose server sent no `librarySectionID`, and a
/// library the section table has not enumerated yet, both pass. The pin is a decision about
/// libraries we know about, and the alternative — hiding what we cannot classify — empties Home on
/// the frame it boots, which is the same mistake [`feeds_home`] documents one level up.
fn item_pinned(pins: &[(ServerId, i64, bool)], m: &CatalogMovie) -> bool {
    if m.sec == 0 {
        return true; // the server said nothing about this row's library
    }
    match pins
        .iter()
        .find(|(sid, key, _)| *sid == m.sid && *key == m.sec)
    {
        Some((_, _, pinned)) => *pinned,
        None => true, // not enumerated yet
    }
}

/// The sources Home is built from, in display order: our own servers first, then each share, each
/// group keeping registration order. The merge appends shelves in exactly this order and adjacency
/// is the grouping device, so "own first, then each shared server's, contiguously" is true by
/// construction rather than by convention.
///
/// The registry names the servers the app knows, and today the installed Jellyfin client is the
/// one source. [`feeds_home`] is what narrows the grant to a pin. The handle comes from the same
/// place (`ServerFacts`), so nothing here has an opinion about who a server belongs to that the
/// Sources list does not share.
fn roster_with_scope(_scope: &BrowseScope) -> Vec<(ServerId, String)> {
    // Jellyfin is the only backend: one source, the server the boot flow authenticated against.
    // Listed the moment the client exists; before that the roster is empty.
    if crate::jellyfin::client().is_some() {
        return vec![(crate::jellyfin::SERVER_ID, String::new())];
    }
    Vec::new()
}

/// A cheap fingerprint of what [`roster`] would return, so [`sync_roster`] can skip the rebuild on
/// the frames — almost all of them — where nothing has changed.
///
/// **Two atomic loads and no allocation here.** The inputs are the registry's exact roster
/// generation and a semantic fingerprint of the retained pin table. Count was insufficient:
/// replacing active slot 1 with slot 2 leaves the same number and otherwise aliases the old roster
/// forever. A Browse generation was insufficient too: two independent owners legitimately start
/// at the same local generation while naming different libraries. `BrowseScope` already owns the
/// small pin snapshot this function folds, so the per-frame cache gate adds no table walk.
#[allow(dead_code)] // Standalone Home fixtures have no retained Browse directory.
fn roster_key() -> u64 {
    roster_key_with_scope(&BrowseScope::standalone())
}

fn roster_key_with_scope(scope: &BrowseScope) -> u64 {
    // The Jellyfin client's install is an event no registry generation can see, so under
    // the flavor it IS the high bit: boot order (sync first, install second) must still rebuild.
    if crate::jellyfin::client().is_some() {
        return u64::MAX;
    }
    ((crate::registry::roster_gen() as u64) << 32) | u64::from(scope.cache_key())
}

#[cfg(test)]
fn remember_roster(state: &mut CatalogState, scope: &BrowseScope) {
    state.seen = roster_key_with_scope(scope);
}

#[allow(dead_code)] // Retained for symmetry with `remember_roster`; no production caller today.
fn forget_roster(state: &mut CatalogState) {
    state.seen = u64::MAX;
}

fn browse_scope_moved(state: &mut CatalogState, scope: &BrowseScope) -> bool {
    let key = scope.cache_key();
    let moved = state.last_sections_gen != key;
    state.last_sections_gen = key;
    moved
}

fn adopt_browse_scope(state: &mut CatalogState, scope: &BrowseScope) {
    state.last_sections_gen = scope.cache_key();
}

/// The other half of the fingerprint, kept as its OWN counter rather than folded into the 64 bits
/// above — three `u32`s do not fit in one `u64` without a truncation that would eventually alias
/// two states, and this whole mechanism exists to notice a change.
///
/// It is `server::servers`' facts epoch: what the roster SAYS about a server, as opposed to which
/// servers there are. `Src::handle` is a copy of the "Shared by …" credit and `merge` stamps that
/// copy onto every shelf and hero row, so a credit re-graded by a roster refresh is exactly a
/// change this table must rebuild for — and the roster epoch alone cannot see one.
fn facts_key() -> u32 {
    crate::registry::facts_gen()
}

/// Bring the source table in line with the roster: a surviving source keeps everything it has
/// (its state, its backoff, and the build it last answered with), a new one arrives Loading and is
/// picked up by the next [`pump`], and one that has left takes its shelves with it.
#[allow(dead_code)] // Standalone Home fixtures have no retained Browse directory.
fn sync_roster(state: &mut CatalogState) {
    sync_roster_with_scope(state, &BrowseScope::standalone());
}

fn sync_roster_with_scope(state: &mut CatalogState, scope: &BrowseScope) {
    let (k, fk) = (roster_key_with_scope(scope), facts_key());
    let scope_moved = browse_scope_moved(state, scope);
    // Both, and both swapped every time: a frame on which only one moved must still record the
    // other, or the next change to it reads as "unchanged" against a value from two epochs ago.
    let was_k = state.seen;
    let was_fk = state.seen_facts;
    state.seen = k;
    state.seen_facts = fk;
    if was_k == k && was_fk == fk && !scope_moved {
        return;
    }
    let want = roster_with_scope(scope);
    let mut srcs = std::mem::take(&mut state.srcs);
    let mut out: Vec<Src> = Vec::with_capacity(want.len());
    // A retained source whose CREDIT moved — `server::servers::owner_credit`'s answer, which is what
    // the shelves and the hero pool were stamped with. Updating `Src::handle` alone left the built
    // rows saying the old thing until the next successful hub fetch, and an OFFLINE source never
    // has one: "keep the last good shelves" would then have preserved a wrong attribution for good.
    // The order can move with it (`roster` groups uncredited first), which the same re-merge fixes.
    let mut restamped = false;
    for (sid, handle) in want {
        // One slot, one source. The way a roster came to name a slot twice was `server::register`
        // answering with `current()` when the table was full; that now answers `ServerId::UNSET`,
        // which resolves to nothing and never reaches this list. The guard stays because a second
        // `Src` sharing a sid is worse than the mistake that produced it: every landing resolves to
        // the first of them, so the other never un-latches its single flight and silently stops
        // fetching for good.
        if out.iter().any(|x| x.sid == sid) {
            continue;
        }
        match srcs.iter().position(|x| x.sid == sid) {
            Some(i) => {
                let mut keep = srcs.remove(i);
                restamped |= keep.handle != handle && keep.last.is_some();
                keep.handle = handle;
                out.push(keep);
            }
            None => out.push(Src::new(sid, handle)),
        }
    }
    // Whatever is left in `srcs` has left the roster, un-pinned, or a share the account service
    // no longer grants. A worker still out for one of them posts a landing for a sid this table no
    // longer holds, which `pump` drops.
    let dropped = srcs.iter().any(|x| x.last.is_some());
    state.srcs = out;
    if dropped || restamped || scope_moved {
        let build = merge_with_scope(&state.srcs, scope);
        commit(state, build);
    }
}

/// Install a finished merge — the whole post-mutation ritual, not just the stores.
///
/// Catalog, hub ranges and hero slots publish as one immutable snapshot (a half-applied catalog
/// once left a stale hero pool floating over emptied shelves). The generation moves on EVERY
/// publication, including optimistic edits and roster changes, so retained views can refresh.
/// Home's legacy focus self-clamps at its read accessors, and
/// `idle::invalidate` repaints a screen that may have settled — a shelf gaining or losing a card
/// has no spring behind it, so nothing else would report the change to the frame gate.
///
/// Those two used to be the CALLER's to remember, and the five commit sites did not agree: three
/// performed the pair, one legacy synchronous hub path reconciled only through a wrapper its other
/// caller bypassed, and [`reset`] did neither. What kept that last omission from being visible is that
/// `reset`'s one production caller routes away from the detail page first — not any property of
/// `reset`. A ritual every caller must repeat is the defect class, so it lives here, where a new
/// commit site cannot forget it and no site has to be checked against the others.
///
/// MAIN THREAD, and callers release the [`SRCS`] guard first: the re-selection re-enters this
/// module ([`index_of_rk`]) to walk the catalog just replaced.
fn commit(state: &mut CatalogState, build: HubBuild) -> c_int {
    let (new_cat, new_hubs, new_pool) = build;
    let n = new_cat.len();
    state.published = Some(Arc::new(HomeCatalog { items: new_cat, hubs: new_hubs, heroes: new_pool }));
    state.catalog_gen = state.catalog_gen.wrapping_add(1);
    crate::ui::idle::invalidate();
    n as c_int
}

/// Record one source's success: it answers with this build from now on, and the backoff retires so
/// its next failure starts at the bottom of the ladder instead of inheriting a 30 s wait.
fn landed_ok(s: &mut Src, b: SourceBuild) {
    // The success twin of `landed_fail`'s line. Without it a source that fetched and answered was
    // indistinguishable in the log from one still in flight — "hubs: source 1 fetching" with
    // nothing after it says only that the worker started. The SLOT, never the handle (a server
    // username is the friend's, and the event log is what users send us).
    crate::log(&format!(
        "hubs: source {} ok — {} shelves, {} in CW",
        s.sid.raw(),
        b.shelves.len(),
        b.cw.len()
    ));
    s.last = Some(b);
    s.state = HubState::Ready;
    s.retry_n = 0;
    s.retry_s = 0.0;
}

/// Record one source's failure: keep whatever it last answered with and arm ITS next attempt.
fn landed_fail(s: &mut Src) {
    s.retry_n = s.retry_n.saturating_add(1);
    s.retry_s = backoff_secs(s.retry_n);
    s.state = HubState::Failed;
    // the ONE line that says a dead source is dead ON PURPOSE and is coming back — without it the
    // whole recovery is invisible in the event log. The SLOT, never the handle: a server username
    // is the friend's, and the event log is what users send us.
    crate::log(&format!(
        "hubs: source {} FAILED (attempt {}) — retrying in {:.0}s",
        s.sid.raw(),
        s.retry_n,
        s.retry_s
    ));
}

/// Step one source's retry countdown by `dt` seconds; true when its next attempt is due. Split out
/// so the ladder is testable without spawning a worker or touching a socket.
fn retry_due(s: &mut Src, dt: f32) -> bool {
    let left = s.retry_s - dt;
    s.retry_s = left.max(0.0);
    left <= 0.0
}

/// Spawn an off-thread fetch for ONE source (single flight); [`pump`] lands it. Every source takes
/// this path, including the primary during boot/profile activation: a blocking fetch on the SDL
/// loop would draw no frames while the loading spinner is supposed to be visible.
/// Keep request admission/state identical when another adapter holds the request instead of
/// launching a worker. The returned admission decision still controls latch release/backoff.
fn kick_with(gen: u32, adapter: &CatalogAdapter, s: &mut Src, launch: impl FnOnce(HubRequest) -> bool) {
    if s.fetching {
        return; // one in flight already — its spinner is the honest answer
    }
    // CAPTURE AT THE SPAWN SITE. The worker is handed this server's own `&'static Client` and its
    // slot id; it never asks which server is current, and a slot re-pointed mid-request cannot
    // redirect a fetch that is already out (`server::servers` leaks each client precisely so that
    // reference stays live).
    // The Jellyfin flavor's single source is never in the registry, so it is captured
    // from its own client slot (the spawn-site capture rule is the same: the main thread reads
    // the `&'static` here and the worker holds it, never a lookup).
    // The guard is load-bearing, not redundant: the jellyfin slot is 0, which test fixtures also
    // hand to `register_for_test` clients, and an absent jellyfin client fails the fetch closed,
    // rather than shadowing the slot.
    // Jellyfin is the only backend: the spawn site captures its client from the process slot
    // (the main thread reads the `&'static` here and the worker holds it, never a lookup).
    if s.sid != crate::jellyfin::SERVER_ID {
        landed_fail(s);
        return;
    }
    let Some(c) = crate::jellyfin::client() else {
        landed_fail(s);
        return;
    };
    let Some(request) = s.begin_request(HubClientRef::Jellyfin(c), 0, 0, gen,
        || adapter.next_request.fetch_add(1, Ordering::Relaxed)) else { return };
    let sid = request.sid;
    let spawned = launch(request);
    if !spawned {
        s.fetching = false;
        landed_fail(s);
        return;
    }
    crate::log(&format!("hubs: source {} fetching (off-thread, jellyfin)", sid.raw()));
}

/// The live worker adapter. Replay must replace this operation, not skip `begin_request` and
/// thereby leave its recorded result with no matching in-flight state.
pub(crate) fn spawn_fetch(adapter: &Arc<CatalogAdapter>, request: HubRequest) -> bool {
    #[cfg(test)]
    if REFUSE_FETCH_FOR_TEST.with(|flag| flag.get()) { return false; }
    let worker_adapter = Arc::clone(adapter);
    crate::task::spawn_small("hubs", move || {
        let (resource, sid) = (request.client.resource, request.sid);
        let HubClientRef::Jellyfin(client) = resource;
        let build = catch_unwind(move || fetch_source_jellyfin(client, sid)).ok().flatten();
        // Outside the panic guard: every admitted worker answers, including a panicking fetch.
        worker_adapter.results.lock().unwrap_or_else(|e| e.into_inner()).push(request.complete(build));
    })
}

#[cfg(test)]
thread_local! {
    static REFUSE_FETCH_FOR_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn retry_now_with(gen: u32, adapter: &CatalogAdapter, s: &mut Src, launch: &mut dyn FnMut(HubRequest) -> bool) {
    s.retry_n = 0;
    s.retry_s = 0.0;
    kick_with(gen, adapter, s, launch)
}

/// The Retry control's kick: try every source again NOW, from the bottom of the ladder — a person
/// who asks for it should never be made to sit out a 30-second automatic wait. A no-op for any
/// source whose fetch is already in flight.
fn request_retry(state: &mut CatalogState, adapter: &Arc<CatalogAdapter>) {
    // Same test-only catalog guard as `request_refetch_hubs` — the catalog is `CatalogState`, a
    // field of the per-`Bridge` `HubsStore`, not a crate-global; see `lib.rs::testlock` and D5.
    #[cfg(test)]
    crate::testlock::assert_held("the hub catalog (request_retry)");
    let gen = state.hub_gen;
    let mut srcs = std::mem::take(&mut state.srcs);
    let mut launch = |r| spawn_fetch(adapter, r);
    for s in srcs.iter_mut() {
        retry_now_with(gen, adapter, s, &mut launch);
    }
    state.srcs = srcs;
}

/// Move the worker mailbox into one owned batch. No source or catalog state changes here.
pub(crate) fn take_landings(adapter: &CatalogAdapter) -> Vec<Landing> {
    std::mem::take(&mut *adapter.results.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The owned store's tick never consumes the worker mailbox. Arrivals are delivered separately
/// by the dispatcher; a worker finishing during its drain belongs to the next frame's ingest.
pub(crate) fn tick_with_directory(
    state: &mut CatalogState,
    adapter: &Arc<CatalogAdapter>,
    dt: f32,
    directory: crate::stores::browse::DirectoryView<'_>,
) {
    #[cfg(test)]
    crate::testlock::assert_held("the hub catalog (owned tick)");
    let mut launch = |r| spawn_fetch(adapter, r);
    step_landings_with_scope(state, adapter, Some(dt), Vec::new, &BrowseScope::retained(directory),
        &mut launch)
}

/// Apply one addressed landing under the same retained directory policy the frame publishes.
pub(crate) fn land_with_directory(
    state: &mut CatalogState,
    adapter: &Arc<CatalogAdapter>,
    landing: &Landing,
    directory: crate::stores::browse::DirectoryView<'_>,
) -> crate::stores::StoreOutcome {
    let before = state.catalog_gen;
    let mut launch = |r| spawn_fetch(adapter, r);
    step_landings_with_scope(state, adapter, None, || vec![landing.clone()],
        &BrowseScope::retained(directory), &mut launch);
    crate::stores::StoreOutcome { changed: state.catalog_gen != before }
}

/// `stores::hubs::HubsStore`'s one door onto every [`HubsCmd`](crate::stores::hubs::HubsCmd) (D3):
/// the match used to live in `stores/hubs.rs::run`, calling four `pub(crate)` mutators across the
/// module boundary. Relocating the match here is what lets those four go private.
#[cfg(test)]
pub(crate) fn run(state: &mut CatalogState, adapter: &Arc<CatalogAdapter>, cmd: crate::stores::hubs::HubsCmd) -> crate::stores::StoreOutcome {
    use crate::stores::hubs::HubsCmd;
    match cmd {
        HubsCmd::RefetchHubs | HubsCmd::Reset =>
            run_with_scope(state, adapter, cmd, &BrowseScope::standalone()),
        other => run_without_browse(state, adapter, other),
    }
}

pub(crate) fn run_with_directory(
    state: &mut CatalogState,
    adapter: &Arc<CatalogAdapter>,
    cmd: crate::stores::hubs::HubsCmd,
    directory: crate::stores::browse::DirectoryView<'_>,
) -> crate::stores::StoreOutcome {
    run_with_scope(state, adapter, cmd, &BrowseScope::retained(directory))
}

fn run_with_scope(
    state: &mut CatalogState,
    adapter: &Arc<CatalogAdapter>,
    cmd: crate::stores::hubs::HubsCmd,
    scope: &BrowseScope,
) -> crate::stores::StoreOutcome {
    use crate::stores::hubs::HubsCmd;
    match cmd {
        HubsCmd::RefetchHubs => {
            let mut launch = |r| spawn_fetch(adapter, r);
            request_refetch_hubs_with_scope(state, adapter, scope, &mut launch);
            crate::stores::StoreOutcome { changed: true }
        }
        HubsCmd::Retry => run_without_browse(state, adapter, cmd),
        HubsCmd::EditItem { sid, rk, edit } => crate::stores::StoreOutcome::changed(
            edit_item_with_scope(state, sid, &rk, edit, scope)),
        HubsCmd::Reset => {
            reset_with_scope(state, adapter, scope);
            crate::stores::StoreOutcome::changed(true)
        }
    }
}

fn run_without_browse(state: &mut CatalogState, adapter: &Arc<CatalogAdapter>, cmd: crate::stores::hubs::HubsCmd) -> crate::stores::StoreOutcome {
    use crate::stores::hubs::HubsCmd;
    match cmd {
        HubsCmd::Retry => {
            request_retry(state, adapter);
            crate::stores::StoreOutcome { changed: true }
        },
        #[cfg(test)]
        HubsCmd::EditItem { sid, rk, edit } =>
            crate::stores::StoreOutcome::changed(edit_item(state, sid, &rk, edit)),
        #[cfg(not(test))]
        HubsCmd::EditItem { .. } =>
            unreachable!("Hubs EditItem requires a retained Browse directory"),
        HubsCmd::RefetchHubs | HubsCmd::Reset =>
            unreachable!("Browse-scoped Hubs command reached the independent runner"),
    }
}

/// Test-only compatibility shape for bootstrap fixtures that do not retain a directory.
#[cfg(test)]
pub(crate) fn controlled_work(state: &mut CatalogState, adapter: &Arc<CatalogAdapter>, cmd: Option<crate::stores::hubs::HubsCmd>, dt: f32,
    launch: &mut dyn FnMut(HubRequest) -> bool) -> crate::stores::StoreOutcome {
    controlled_work_with_scope(state, adapter, cmd, dt, &BrowseScope::standalone(), launch)
}

pub(crate) fn controlled_work_with_directory(state: &mut CatalogState, adapter: &Arc<CatalogAdapter>, cmd: Option<crate::stores::hubs::HubsCmd>, dt: f32,
    directory: crate::stores::browse::DirectoryView<'_>,
    launch: &mut dyn FnMut(HubRequest) -> bool) -> crate::stores::StoreOutcome {
    controlled_work_with_scope(state, adapter, cmd, dt, &BrowseScope::retained(directory), launch)
}

fn controlled_work_with_scope(state: &mut CatalogState, adapter: &Arc<CatalogAdapter>, cmd: Option<crate::stores::hubs::HubsCmd>, dt: f32,
    scope: &BrowseScope,
    launch: &mut dyn FnMut(HubRequest) -> bool) -> crate::stores::StoreOutcome {
    use crate::stores::hubs::HubsCmd;
    let before = state.catalog_gen;
    let command = cmd.is_some();
    match cmd {
        Some(HubsCmd::RefetchHubs) => request_refetch_hubs_with_scope(state, adapter, scope, launch),
        Some(HubsCmd::Retry) => {
            let gen = state.hub_gen;
            let mut srcs = std::mem::take(&mut state.srcs);
            for source in srcs.iter_mut() {
                retry_now_with(gen, adapter, source, launch);
            }
            state.srcs = srcs;
        }
        Some(HubsCmd::Reset) => {
            reset_with_scope(state, adapter, scope);
        }
        Some(other) => return run_with_scope(state, adapter, other, scope),
        None => step_landings_with_scope(state, adapter, Some(dt), Vec::new, scope, launch),
    };
    crate::stores::StoreOutcome { changed: command || before != state.catalog_gen }
}

fn step_landings_with_scope(state: &mut CatalogState, adapter: &CatalogAdapter, dt: Option<f32>, take: impl FnOnce() -> Vec<Landing>,
    scope: &BrowseScope,
    launch: &mut dyn FnMut(HubRequest) -> bool) {
    sync_roster_with_scope(state, scope);
    let landed = take();
    let any_landed = !landed.is_empty();
    let cur = state.hub_gen;
    let mut srcs = std::mem::take(&mut state.srcs);
    let mut dirty = false;
    for l in landed {
        // A landing from before the last authoritative fetch describes a server (or an account) we
        // have since moved off, and one whose seq has been superseded describes an attempt this
        // source has already replaced. Either is dropped whole — neither committed nor blamed.
        let Some(s) = srcs.iter_mut().find(|s| s.sid == l.sid) else {
            continue; // its source left the roster while it was out
        };
        let lifecycle_matches = l.client.is_none_or(|client| match client.resource {
            // The Jellyfin client is a single leaked-static: it is the same resource for the
            // whole install, and its retirement (uninstall) removes the source from the roster
            // wholesale, so a pointer check against the current slot is the whole lifecycle.
            HubClientRef::Jellyfin(resource) => crate::jellyfin::client()
                .is_some_and(|now| std::ptr::eq(now, resource)),
        });
        if l.gen != cur || l.seq != s.seq || !lifecycle_matches {
            if l.gen == cur && l.seq == s.seq && !lifecycle_matches {
                s.fetching = false;
                s.state = HubState::Loading;
                s.retry_s = 0.0;
            }
            continue;
        }
        s.fetching = false;
        match l.build {
            Some(b) => {
                landed_ok(s, b);
                dirty = true;
            }
            None => landed_fail(s),
        }
    }
    // Anything but Ready with nothing in flight is a state only a fetch can leave: Failed (with a
    // backoff owed) or a Loading whose worker landed stale and was dropped — the latter owes
    // nothing, so it re-kicks on the spot rather than wedging that source on a spinner forever.
    if let Some(dt) = dt {
        for s in srcs.iter_mut() {
            if s.state != HubState::Ready && !s.fetching && retry_due(s, dt) {
                kick_with(cur, adapter, s, &mut *launch);
            }
        }
    }
    // …and re-merge when the SECTION TABLE moves, not only when a build lands. `feeds_home` reads
    // the pinned set, which is derived from that table — so both of the ways the set changes were
    // invisible to Home before this:
    //
    //   * a share's sections are discovered on a WORKER (`browse::maybe_discover`), strictly after
    //     the boot fetch. Until they land the share is in the roster but has no pinned library, so
    //     the merge that ran on its hub landing excluded it — and nothing re-ran.
    //   * a pin toggled by hand (now bumping the same generation).
    //
    // `merge` is pure over the builds each source already answered with: no request, no allocation
    // beyond the rebuilt catalog. Cheap enough to run on a generation change rather than to try to
    // predict which changes matter.
    let scope_moved = browse_scope_moved(state, scope);
    let build = (dirty || scope_moved).then(|| merge_with_scope(&srcs, scope));
    state.srcs = srcs;
    if any_landed {
        // A landing that COMMITS repaints from inside `commit`; this is the one that does not —
        // a failure rewrites no shelf but does change the status caption, under a Home screen that
        // may have gone idle with nothing else on it to move.
        crate::ui::idle::invalidate();
    }
    if let Some(build) = build {
        let n = commit(state, build);
        crate::log(&format!(
            "hubs: landed — {n} items, {} shelves",
            hub_count(state)
        ));
    }
}

/// A source that has answered with `n` placeholder rows in one shelf (test fixture). Only the SHAPE
/// is real — `project` would have dropped these rows for having no title/poster; what the tests
/// using it assert is the landing/merge bookkeeping, which never looks inside a row.
///
/// Two fields ARE filled, and both because the hero pool reads them: `art`, since `merge` skips a
/// row with no landscape artwork (it would make a blank billboard), and a distinct `rk` per row,
/// since the pool dedups by item IDENTITY and n rows sharing the empty key are ONE film to it. A
/// fixture of bare defaults therefore committed shelves with an EMPTY pool — a Home that has
/// content but cannot page — and the Home pager test needs somewhere to page to. A fixture
/// that cannot express the app's ordinary state quietly limits what can be tested through it.
#[cfg(test)]
fn build_test(n: usize) -> SourceBuild {
    SourceBuild {
        cw: Vec::new(),
        shelves: vec![Shelf {
            title: "Continue Watching".into(),
            hub_id: "home.continue".into(),
            key: String::new(),
            items: (0..n)
                .map(|i| CatalogMovie {
                    rk: (i + 1).to_string(),
                    art: "/art".into(),
                    ..CatalogMovie::default()
                })
                .collect(),
            total: 0,
        }],
    }
}

/// Test hook: put the store in a known place — one source in `state`, having answered with `items`
/// rows in one shelf. Home's read-out is a pure projection of that pair, and the states a host test
/// cannot reach for real (a live server answering, or refusing) are exactly the ones worth pinning.
#[cfg(test)]
pub(crate) fn seed_for_test(state: &mut CatalogState, adapter: &Arc<CatalogAdapter>, items: usize, hub_state: HubState) {
    crate::testlock::assert_held("the hub catalog (seed_for_test)");
    seed_with_scope_for_test(state, adapter, ServerId::UNSET, items, hub_state, &BrowseScope::standalone());
}

/// Seed a Hubs source that belongs to a real retained Browse directory. Full Bridge fixtures use
/// this instead of installing an `UNSET` source that owner-scoped roster reconciliation must drop.
#[cfg(test)]
pub(crate) fn seed_for_directory_test(
    state: &mut CatalogState,
    adapter: &Arc<CatalogAdapter>,
    sid: ServerId,
    items: usize,
    hub_state: HubState,
    directory: crate::stores::browse::DirectoryView<'_>,
) {
    crate::testlock::assert_held("the hub catalog (seed_for_directory_test)");
    assert!(directory.sections().iter().any(|section| section.sid == Some(sid)),
        "a directory-scoped Hubs fixture requires its server in the retained Browse directory");
    seed_with_scope_for_test(state, adapter, sid, items, hub_state, &BrowseScope::retained(directory));
}

/// Two-library Home fixture for the application-boundary watch-state regression. Both rows remain
/// in the source projection; the retained directory alone decides which one is published.
#[cfg(test)]
pub(crate) fn seed_two_library_home_for_test(
    state: &mut CatalogState,
    sid: ServerId,
    directory: crate::stores::browse::DirectoryView<'_>,
) {
    crate::testlock::assert_held("the two-library home fixture");
    let sections = directory.sections();
    assert!(
        sections.len() >= 2 && sections[..2].iter().all(|section| section.sid == Some(sid)),
        "the two-library Home fixture requires two sections on its server"
    );
    let item = |section: &crate::stores::browse::SectionView, rk: &str| CatalogMovie {
        sid,
        sec: section.key,
        rk: rk.into(),
        title: rk.into(),
        thumb: "/t.jpg".into(),
        art: "/a.jpg".into(),
        ..Default::default()
    };
    let mut source = Src::new(sid, String::new());
    source.state = HubState::Ready;
    source.last = Some(SourceBuild {
        cw: Vec::new(),
        shelves: vec![Shelf {
            title: "Recent".into(),
            hub_id: "home.movies.recent".into(),
            key: String::new(),
            items: vec![item(&sections[0], "alpha"), item(&sections[1], "beta")],
            total: 0,
        }],
    });
    let scope = BrowseScope::retained(directory);
    let sources = vec![source];
    let build = merge_with_scope(&sources, &scope);
    state.srcs = sources;
    remember_roster(state, &scope);
    state.seen_facts = facts_key();
    adopt_browse_scope(state, &scope);
    commit(state, build);
}

#[cfg(test)]
fn seed_with_scope_for_test(state: &mut CatalogState, adapter: &Arc<CatalogAdapter>, sid: ServerId, items: usize, hub_state: HubState, scope: &BrowseScope) {
    reset_with_scope(state, adapter, scope);
    // The roster credit went with the describers (#166): a fixture source carries no handle.
    let handle = String::new();
    let mut s = Src::new(sid, handle);
    s.state = hub_state;
    if items > 0 {
        let mut build = build_test(items);
        for shelf in &mut build.shelves {
            for item in &mut shelf.items {
                item.sid = sid;
            }
        }
        s.last = Some(build);
    }
    let srcs = vec![s];
    let build = merge_with_scope(&srcs, scope);
    state.srcs = srcs;
    // Leave `sync_roster` believing this exact scope is up to date. For a standalone fixture that
    // preserves the synthetic source against an empty registry; for an owner-bound fixture it
    // preserves the source whose sid and retained directory were supplied together. BOTH halves
    // of the fingerprint matter, or the facts epoch alone reads as a change and rebuilds anyway.
    remember_roster(state, scope);
    state.seen_facts = facts_key();
    commit(state, build);
}

/// Drop everything and re-arm the fetch — the identity-change twin of `BrowseCmd::Reset`, called
/// from the same identity boundary. Now that a failed fetch KEEPS the previous build,
/// a profile switch whose fetch fails would otherwise leave the previous user's shelves on screen;
/// this is the one place that must still wipe them.
///
/// Private since D3's follow-up: `app/bridge.rs` and `app/recorder.rs` (nine `#[cfg(test)] mod
/// tests` call sites between them) were the last two direct callers, both now routed through
/// `HubsStore::run`/`run_with_directory` (`HubsCmd::Reset`) — `HubsCmd` already had the variant
/// and `catalog::run` already matched it, so closing this was a caller-site swap alone, no new enum
/// surface.
#[cfg(test)]
fn reset(state: &mut CatalogState, adapter: &Arc<CatalogAdapter>) {
    reset_with_scope(state, adapter, &BrowseScope::standalone());
}

fn reset_with_scope(state: &mut CatalogState, adapter: &Arc<CatalogAdapter>, scope: &BrowseScope) {
    // Same test-only catalog guard as `request_refetch_hubs` — the catalog is `CatalogState`, a
    // field of the per-`Bridge` `HubsStore`, not a crate-global; see `lib.rs::testlock` and D5.
    #[cfg(test)]
    crate::testlock::assert_held("the hub catalog (reset)");
    let _ = adapter; // every HubsStore command path rotates before applying `HubsCmd::Reset`
    state.hub_gen = state.hub_gen.wrapping_add(1); // a worker still running belongs to the old identity
    state.srcs = Vec::new();
    forget_roster(state);
    state.seen_facts = u32::MAX;
    // Adopt the retained pin semantics with the empty commit below: a change from BEFORE this reset
    // is already reflected in "nothing", so it is not owed a re-merge. Left unadopted, the next
    // `pump` "caught up" on a scope some other era had moved and re-committed — freeing the HUBS
    // strings out from under a shelf-title borrow held across that pump, which is how the test suite
    // read freed memory whenever another module's `browse::reset` ran in between.
    adopt_browse_scope(state, scope);
    commit(state, (Vec::new(), Vec::new(), Vec::new()));
}
// ---------------------------------------------------------------------------------------
#[cfg(test)]
pub(crate) fn queue_test_landing(state: &CatalogState, adapter: &CatalogAdapter, items: Option<usize>) -> u32 {
    crate::testlock::assert_held("the hub catalog (queue_test_landing)");
    let source = &state.srcs[0];
    let seq = source.seq;
    let landing = Landing {
        gen: state.hub_gen, seq, sid: source.sid,
        client: None, token_gen: 0, build: items.map(build_test),
    };
    adapter.results.lock().unwrap_or_else(|e| e.into_inner()).push(landing);
    seq
}

#[cfg(test)]
pub(crate) fn reverse_test_shelves(state: &mut CatalogState) {
    crate::testlock::assert_held("the hub catalog (reverse_test_shelves)");
    for source in state.srcs.iter_mut() {
        if let Some(build) = source.last.as_mut() {
            for shelf in &mut build.shelves { shelf.items.reverse(); }
        }
    }
    let build = merge(&state.srcs);
    commit(state, build);
}

#[cfg(test)]
pub(crate) fn seed_grid_for_test(state: &mut CatalogState, adapter: &Arc<CatalogAdapter>, rows: usize, items: usize) {
    crate::testlock::assert_held("the hub catalog (seed_grid_for_test)");
    seed_for_test(state, adapter, items, HubState::Ready);
    let source = state.srcs[0].last.as_mut().unwrap();
    source.shelves = (0..rows).map(|row| {
        let mut shelf = build_test(items).shelves.remove(0);
        shelf.hub_id = format!("test.row.{row}");
        shelf
    }).collect();
    let build = merge(&state.srcs);
    commit(state, build);
}

#[cfg(test)]
pub(crate) fn reverse_test_hubs(state: &mut CatalogState) {
    crate::testlock::assert_held("the hub catalog (reverse_test_hubs)");
    for source in state.srcs.iter_mut() {
        if let Some(build) = source.last.as_mut() { build.shelves.reverse(); }
    }
    let build = merge(&state.srcs);
    commit(state, build);
}

#[cfg(test)]
pub(crate) fn remove_test_item(state: &mut CatalogState, rk: &str) {
    crate::testlock::assert_held("the hub catalog (remove_test_item)");
    for source in state.srcs.iter_mut() {
        if let Some(build) = source.last.as_mut() {
            for shelf in &mut build.shelves { shelf.items.retain(|item| item.rk != rk); }
        }
    }
    let build = merge(&state.srcs);
    commit(state, build);
}

#[cfg(test)]
#[path = "catalog_test_support.rs"]
mod test_support;

#[cfg(test)]
#[path = "catalog_commit_tests.rs"]
mod catalog_commit_tests;

#[cfg(test)]
#[path = "catalog_local_edit_tests.rs"]
mod local_edit_tests;

#[cfg(test)]
#[path = "catalog_hero_pool_tests.rs"]
mod hero_pool_tests;

#[cfg(test)]
#[path = "catalog_jellyfin_fetch_tests.rs"]
mod jellyfin_fetch_tests;

/// The library's tile abstraction (restructure spec §10) over a catalog row: the one place a
/// `CatalogMovie` becomes a `Tile`, so a widget that draws a tile asks the trait and never this type.
impl crate::ui::tile::Tile for CatalogMovie {
    fn title(&self) -> &str {
        &self.title
    }
    fn poster(&self) -> Option<(u16, &str)> {
        (!self.thumb.is_empty()).then_some((self.sid.raw(), self.thumb.as_str()))
    }
    fn progress(&self) -> Option<f32> {
        self.resume_frac()
    }
    fn watched(&self) -> bool {
        self.watched
    }
    fn unwatched(&self) -> bool {
        self.unwatched
    }
}
