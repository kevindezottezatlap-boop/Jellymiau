//! browse — the Library screen's per-section paged catalog.
//!
//! Production ownership is in `stores::browse::BrowseStore`, one instance per app Bridge. This
//! module supplies the core state transitions and immutable publication types; every stateful
//! operation requires an explicit `BrowseState` or `BrowseStore` receiver.
//!
//! Sibling of `catalog.rs`'s hub catalog, which stays hub-only (256-cap, rebuilt wholesale by
//! `catalog`'s worker-driven hub catalog); this store pages arbitrarily large sections without blocking the
//! main loop. Data model: one [`SecItems`] per section — a PAGE-CHUNKED table sized to the
//! listing's `totalSize`, a page (`PAGE` items) allocated only when it lands (restructure phase
//! 4's O(result) rule) — filled page-by-page by ONE background fetch at a
//! time using the season-switch idiom from `metadata.rs` — [`crate::task::spawn_small`] + a
//! `Mutex` mailbox + generation atomics (a re-query supersedes in-flight landings), applied
//! on the main thread by [`pump`] once a frame while the Library screen is up.
//!
//! The sort/filter MENUS are server-shaped but arrive with the section's data: Jellyfin's
//! `SortBy` vocabulary is fixed (`jellyfin::browse::sorts`, landed with the first page) and the
//! genre value list is fetched lazily (`kick_genres`) when the filter menu first opens. The
//! Server-side menu discovery (`includeMeta=1`), its client-side Plays entry and the remembered-sort
//! page re-ask went with the server browse arm (#166 pass 3).
//!
//! The CHOSEN sort of a library's own listing is remembered across restarts, per profile, by
//! (machine id, section key) and by the sort's KEY, never its menu position
//! (`server::session::Session::library_sorts`, issue #278). The server page worker that re-asked the
//! first page in a remembered order is gone with the server arm; the recording side
//! ([`BrowseState::note_sort_choice`]) stays, because the persisted session shapes are shared.
//!
//! [`BrowseState`] is main-thread-only; worker threads touch only their owning store adapter's
//! mailboxes + atomics and the client captured at the spawn site.
//!
//! ## The table addresses (SOURCE, section), not a section
//!
//! A section key is only unique within one server: measured 2026-08-11 against a real share, our
//! own server's section `1` and the friend's section `1` are different libraries, and each server
//! answers 401 to the other's token. So the table is a flat `Vec<BrowseSection>` whose every entry
//! names its [`BrowseSource`], and every fetch is issued through `client_for(source.sid)` captured
//! AT THE SPAWN SITE — never `client()` read inside a worker, which would dial whichever server
//! happened to be current when the thread got scheduled.
//!
//! **It grows by APPEND and never by rebuild**, which is what keeps the page mailbox sound. A page
//! landing is blamed on a section INDEX (`PageResult.sec`), so an index that moved under an
//! in-flight fetch would splice one library's items into another's store. The old
//! the old synchronous discovery's early-return was the only thing preventing that; appending is the property
//! that replaces it, and it holds for every source that lands later rather than only for the
//! second call.
use crate::registry::ServerId;
use crate::catalog::CatalogMovie;
use std::panic::catch_unwind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Page size for section listings. Two grid screens' worth (10 rows × 6) — big enough that a
/// full-screen scroll rarely waits, small enough that a page parse stays invisible on-frame.
const PAGE: usize = 60;

/// Frames between attempts to reach a source whose discovery failed. Far longer than the page
/// retry (`RETRY_CD`, ~2 s): a page retry is racing a user looking at a spinner, while an
/// unreachable SHARE is a state the Sources list states in words and nobody is waiting on. Each
/// attempt can also park a worker in `connect(2)` for its full timeout, so a short backoff would
/// keep one thread permanently occupied for a server that is simply switched off.

const SRC_RETRY_CD: u32 = 600; // ~10 s at 60 fps

// ---- the granted roster: the SOURCE dimension of the table ----------------------------------

/// **How a source's last dial ended** — the widened form of what used to be one `bool`.
///
/// A bool could say "answered" or "did not", and the Sources list said exactly those two things.
/// It could not say the three things a user needs told apart, and which the prober already
/// distinguishes ([`crate::server::probe::Outcome`]): nobody has dialled yet, the server answered but
/// refused our token, and the server did not answer at all. Those want different words and, for the
/// middle one, a different remedy — a 401 is a sharing-grant problem that re-fetching
/// `/api/v2/resources` fixes, and telling the user their friend's server is unreachable sends them
/// to look at a router for something that was never a network fault.
///
/// Auth's server-race settlement populates all four states through the registry. Ordinary browse
/// requests still carry only the old answered/did-not-answer bit; they may clear a failure with a
/// success, but cannot erase the more specific 401 without another identity probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum SourceState {
    /// Registered, never dialled. Distinct from [`Self::Unreachable`]: a source nobody has tried is
    /// not a source that failed, and the group must not open dimmed. This is the DEFAULT for the
    /// same reason the old `reachable: true` seed was optimistic.
    #[default]
    NotProbed,
    /// Answered, and it was the machine we asked for.
    Reachable,
    /// Did not answer: refused, timed out, or unresolvable.
    Unreachable,
}

/// One SOURCE the table is addressed by. The roster is exactly one source — the Jellyfin
/// install — adopted by [`BrowseState::sync_roster_owned`] when its client is installed.
#[derive(Clone)]
pub(crate) struct BrowseSource {
    /// The source's fixed slot; for the one roster entry it is [`crate::jellyfin::SERVER_ID`].
    pub(crate) sid: ServerId,
    /// The server's `machineIdentifier` key for Home-selection persistence (`server::pins`).
    /// `""` — Jellyfin's ServerId is not wired into `server::pins`, so its Home selection lives
    /// for the run only.
    pub(crate) machine_id: String,
    /// **Is this OUR HOUSEHOLD'S server?** The login IS the grant on the one roster source, so
    /// this is `true` by construction.
    ///
    /// **Who reads it**: the first-run/Settings pin default (`BrowseState::lib_refs` →
    /// `server::pins`) and the tab destination's tiebreak ([`BrowseState::section_of_kind`]).
    pub(crate) household: bool,
    /// The MACHINE name ("nas-home") — the Sources list's group header, and the only place in the
    /// app a machine is named. Arrives with discovery, off `/System/Info/Public`; `""` until it
    /// lands.
    pub(crate) name: String,
    /// The owner's account handle ("friend"), **empty on your own server**, where the absence of an
    /// owner is drawn as the absence of a run rather than as an empty one.
    pub(crate) handle: String,
    /// How its last dial ended. One of the design's three orthogonal states — *granted* (the
    /// roster's answer), *pinned* (the only control), *reachable* (a fact about now). A source that
    /// has stopped answering keeps every section it had learned and every pin on them: its group
    /// dims whole and still reads `On`, because nothing was unpinned. Hiding it would read as a
    /// revoked share.
    pub(crate) state: SourceState,
    /// Which tier of connection actually won: local, remote, or a relay tunnel. The Sources
    /// list only renders it beside [`SourceState::Reachable`], so an offline source retains the
    /// route metadata needed for retry/playback policy without claiming that route works now.
    pub(crate) tier: Option<crate::server::probe::Location>,
    /// its `/library/sections` has landed — sections are appended exactly once per source
    sections_done: bool,
    /// its per-library item counts have landed (the row sub-line's "185 films")
    counts_done: bool,
    /// frames before the next discovery attempt after a failure (main-thread; [`pump`] counts down)
    retry_cd: u32,
}

impl BrowseSource {
    /// Did the last dial succeed? The old `bool`, preserved as a QUESTION so that widening the
    /// field did not have to become a behaviour change at the same time.
    ///
    /// **`NotProbed` answers `true`**, which looks generous and is the behaviour being preserved
    /// exactly: the field it replaced was seeded `reachable: true` on registration, with the
    /// comment *"a source nobody has dialled yet is not a source that failed, and the whole group
    /// would otherwise open dimmed"*. Anything that needs to tell "not yet" from "yes" must read
    /// [`BrowseSource::state`] and say so, which is the entire reason the state exists.
    pub(crate) fn reachable(&self) -> bool {
        !matches!(self.state, SourceState::Unreachable)
    }
    /// Record a generic server request that answered or did not. A failed request cannot distinguish
    /// HTTP status from transport/parse failure.
    #[cfg(test)]
    pub(crate) fn set_reachable(&mut self, ok: bool) {
        if ok {
            self.state = SourceState::Reachable;
        } else {
            self.state = SourceState::Unreachable;
        }
    }
}

// ---- section table (discovered per source) ---------------------------------------------------

/// One browsable library section (movie or show), from one source's `GET /library/sections`.
#[derive(Clone)]
pub(crate) struct BrowseSection {
    /// index into [`BrowseState`]'s source table — the server half of this row's address. A bare `key` names two
    /// different libraries the moment a second server is granted.
    pub(crate) src: usize,
    pub(crate) key: i64,
    pub(crate) title: String,
    /// The library's TYPE. A real type and not the `is_show: bool` this replaced, because the tab
    /// projection asks "does any owned library have this KIND" ([`tabs`]) — and with two values that
    /// question cannot tell Music from Movies, so a friend's music library would fold onto your
    /// *Movies* pill, which is the one case the projection exists to get right.
    pub(crate) kind: SecKind,
    /// The library's own item count, unfiltered — the Sources row's "185 films". `-1` until the
    /// count probe lands. Deliberately NOT [`SecState::total`], which is the count of the CURRENT
    /// QUERY: with an unwatched filter on, that number describes what you are looking at and would
    /// misdescribe the library in a list whose whole job is naming libraries.
    pub(crate) count: i64,
    /// **Is this library a FAVOURITE?** The user's one control — *Favorite libraries* in the words
    /// they read, `pinned` in the identifiers, which were deliberately not renamed with it (the
    /// persisted `home_pins` key is a ROLLBACK hazard, not an upgrade one).
    ///
    /// **It governed Home ALONE until 2026-09-05 and this comment said so.** It now governs every
    /// browsing surface: Home's shelves, whether this library's TYPE gets a tab pill at all
    /// ([`tab_has_favorite`], so a type whose last favourite is switched off is out of the strip),
    /// and the Library's own Sources picker ([`source_rows`]). What still comes from the GRANT and
    /// not from this bit: access itself, the grid, sort and the A–Z rail — all downstream of a
    /// library you have already chosen — and Search, which stays grant-wide and only RANKS
    /// favourite-library hits first.
    ///
    /// Your HOUSEHOLD's libraries start favourite and a friend's start favourite only where the
    /// household has no library of that type ([`crate::server::pins::default_on`]); the last
    /// favourite cannot be turned off, or the app has nothing. The household and not the account.
    /// See [`BrowseSource::household`] and [`BrowseState::lib_refs`] for why the account
    /// service's raw `owned` could not answer this for a managed profile.
    pub(crate) pinned: bool,
}

/// **What a library lists** — the TYPE menu's value. Separate from the section's kind: choosing
/// episodes or collections changes the query, while the section stays a movie or TV library in
/// the tab strip.
///
/// [`LibraryType::Primary`] is the section's own metadata type — films in a movie library, shows
/// in a TV library — and the only type the user's Unwatched/Genre filters and the client-side
/// Plays sort apply to without qualification. Which values a section offers is
/// [`LibraryType::offered`]: a movie library lists its films or its collections, a TV library its
/// shows, seasons, episodes or collections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LibraryType {
    #[default]
    Primary,
    Seasons,
    Episodes,
    /// The section's collections — `all?type=18`, measured on server to page with `totalSize`, to
    /// answer `firstCharacter?type=18` and to declare `titleSort` as its only sort.
    Collections,
}

impl LibraryType {
    /// The TYPE menu's rows for a section of `kind`, in menu order.
    pub(crate) fn offered(kind: SecKind) -> &'static [LibraryType] {
        // The Jellyfin flavor wires BoxSets as the Collections type for MOVIE sections only: the
        // server keeps box sets under a movies view, and a TV library has no collections concept
        // to list (issue #59). Seasons/Episodes work on both kinds as before.
        if crate::jellyfin::client().is_some() {
            return match kind {
                SecKind::Movie | SecKind::Video => &[Self::Primary, Self::Collections],
                SecKind::Show => &[Self::Primary, Self::Seasons, Self::Episodes],
            };
        }
        match kind {
            SecKind::Movie | SecKind::Video => &[Self::Primary, Self::Collections],
            SecKind::Show => &[Self::Primary, Self::Seasons, Self::Episodes, Self::Collections],
        }
    }

    /// The empty read-out for this type in the library titled `library` ("No collections in
    /// Films"): one whole catalog phrase per type, because the noun's case and the phrase's word
    /// order differ by language.
    pub(crate) fn empty_readout(self, kind: SecKind, library: &str) -> String {
        match (self, kind) {
            (Self::Primary, SecKind::Movie) => crate::i18n::msg::browse_library_no_movies(library),
            (Self::Primary, SecKind::Show) => crate::i18n::msg::browse_library_no_shows(library),
            (Self::Primary, SecKind::Video) => crate::i18n::msg::browse_library_no_videos(library),
            (Self::Seasons, _) => crate::i18n::msg::browse_library_no_seasons(library),
            (Self::Episodes, _) => crate::i18n::msg::browse_library_no_episodes(library),
            (Self::Collections, _) => crate::i18n::msg::browse_library_no_collections(library),
        }
    }

    /// Do the Unwatched and Genre filters apply? A collection has no watch state of its own and
    /// no genre, so both are hidden — and not sent — while collections are listed. The section's
    /// Unwatched switch is kept for when its own type is listed again (a genre never survives a
    /// type change: it names one type's menu).
    pub(crate) fn filters(self) -> bool {
        self != Self::Collections
    }

    /// A kind-independent code for canonical encodings and menu identities.
    pub(crate) fn code(self) -> u32 {
        match self {
            Self::Primary => 0,
            Self::Seasons => 1,
            Self::Episodes => 2,
            Self::Collections => 3,
        }
    }
}

/// One sort-menu entry. The menu itself is the backend's: Jellyfin's `SortBy` vocabulary is
/// fixed (`jellyfin::browse::sorts`) and lands with the first page; the server-driven menu
/// (`Meta.Type[].Sort`) and its query-token machinery went with the server browse arm (#166 pass 3).
#[derive(Clone)]
pub(crate) struct SortEntry {
    pub(crate) key: String,   // "SortName"
    pub(crate) title: String, // "Title"
    pub(crate) default_desc: bool,
}

/// The filter combination a letters probe describes (issue #37): Jellyfin's per-letter counts
/// are computed WITH the active filter, so a landed table is only valid for the unwatched/genre
/// state it was kicked under. The old backend's `firstCharacter` counts were query-independent and
/// never carried one of these.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub(crate) struct LettersFilter {
    pub(crate) unwatched: bool,
    /// The active genre ids (GUIDs), empty when unfiltered. **A set**: the reference's Géneros
    /// panel lets several be on at once, and Jellyfin takes a comma-separated `GenreIds`.
    pub(crate) genres: Vec<String>,
}

/// One genre value (tag id + display title), from the section's `/genre` value list.
#[derive(Clone)]
pub(crate) struct GenreEntry {
    pub(crate) id: String,
    pub(crate) title: String,
}

/// What the last page fetch for a section produced — Loading / Ready / **Failed**, per SECTION
/// because that is the grain this store's state already has.
///
/// The irony is worth recording once: `catalog.rs`'s hub fetch runs this same three-state machine and
/// its own doc says it was "Modelled on `browse.rs`'s page store, deliberately, because it already
/// learned both lessons this needed" — the copy took the two lessons (a failed fetch must never
/// overwrite a populated store; a fast-failing network is held off by a countdown) and then added
/// the state the ORIGINAL never had. Without it a failed first page left [`SecState::total`] at -1
/// and armed nothing but the cooldown, so [`loading_initial`] stayed true forever and the Library
/// grid spun with no way out — on the user's own server, for any failed fetch.
///
/// `Failed` describes the last FETCH, not the store: a mid-scroll page failure on a populated
/// section is Failed with items still on screen, which is why the screen's read-out projects this
/// state and the store TOGETHER (`screens::library`'s `readout`, where that whole decision lives as
/// one pure function) rather than reading the state alone — the same rule `catalog::HubState` and
/// `StatusKind::Empty` state, that an empty answer is an answer and only a fault is a fault.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SecFetch {
    /// no page fetch for this section's current query has produced an ANSWER yet.
    ///
    /// Not "a fetch is in flight": once a query has failed the state stays `Failed` while
    /// `RETRY_CD` counts down AND while the retry itself is out, so the user reads one steady
    /// "couldn't load this" rather than a spinner blinking back every two seconds. `Loading` is
    /// therefore the FIRST attempt only, and a query returns to it exactly once — at `requery`.
    Loading,
    /// the server answered — the store is whatever it says, possibly legitimately empty
    Ready,
    /// the fetch failed (network/parse/panic); whatever was already in the store is untouched
    /// and [`maybe_spawn`] is counting `RETRY_CD` down to the next automatic attempt
    Failed,
}

pub(crate) mod record;
pub(crate) mod section_hubs;
pub(crate) mod view;

/// A tier-three application bookmark, frozen only at navigation boundaries. It is not
/// current focus; a live Library entry keeps its authoritative memory in FocusEngine.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cursor {
    pub at: CursorAt,
    pub scroll: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CursorAt {
    ItemKey {
        sid: ServerId,
        rk: String,
        slot: usize,
    },
    SlotIndex(usize),
}

/// Per-section browse state: the current query, the server-driven menus, the sparse item
/// store, the library's own published shelves, and the remembered view (focus/scroll survive
/// leaving the screen — state amnesia is the official app's loudest complaint).
#[derive(Clone)]
struct SecState {
    // query
    library_type: LibraryType,
    sort_idx: usize,
    sort_desc: bool,
    unwatched: bool,
    /// The Favoritos filter: lists only the viewer's hearted items (`Filters=IsFavorite`).
    favorites: bool,
    /// **The active genres, as a set** — the reference's Géneros panel is combinable. Order is the
    /// order they were turned on, which is the order the chips were pressed in; Jellyfin does not
    /// care, but a stable order keeps the query key stable too.
    genre_filter: Vec<Arc<GenreEntry>>,
    // menus (kept across re-queries)
    sorts: Arc<Vec<SortEntry>>,
    genres: Arc<Vec<GenreEntry>>,
    genres_done: bool, // a genre fetch LANDED (even empty) — kick_genres won't re-spawn
    /// The viewer's suggestions (`/Users/{id}/Suggestions`), fetched for the popover — user-level,
    /// so the same list whatever section is listed.
    suggestions: Arc<Vec<CatalogMovie>>,
    suggestions_done: bool,
    /// per-letter (label, count) in titleSort order, from `/firstCharacter` — the letter rail.
    /// Counts describe the UNFILTERED title listing, so the rail only shows in that state.
    letters: Arc<Vec<(String, i64)>>,
    letters_done: bool,
    /// The filter combination the landed `letters` describe: Jellyfin only (issue #37), the old
    /// backend never set this. `kick_letters` refetches whenever the current state disagrees.
    letters_filter: Option<crate::browse::LettersFilter>,
    /// **The library's OWN shelves** — `Library Recommended`, as its server's owner arranged it.
    /// A field here rather than a store of its own because this struct is already the per-section
    /// aggregate; `section_hubs`' module doc argues it, and `reset()` clearing it on a profile
    /// switch is the consequence that matters most.
    hubs: section_hubs::SecHubs,
    // data
    fetch: SecFetch, // what the last page fetch for this section did
    total: i64,      // -1 = unknown (first fetch of this query still out)
    items: SecItems,
    cursor: Option<Arc<Cursor>>,
}

/// A section's items, CHUNKED BY PAGE (restructure phase 4, the O(result) rule of spec §5.2 —
/// `docs/stores-as-machines.md` §2.6). The outer vector holds one slot per page of `PAGE`
/// items and a page is allocated only when its items land, so sizing the store to a listing's
/// `totalSize` on the main thread costs `total / PAGE` words rather than an `Option<CatalogMovie>`
/// per item in the library — the previous shape allocated every slot of a 20 000-title section
/// in the drain, on the first page's landing. `get`/`set` index by absolute item index exactly
/// as the flat vector did; `page_missing` is the fetch scan, over pages.
/// Cloning retains the page table in O(1). Writes copy only the table of page handles and
/// changed pages, never the whole loaded catalog. This is the Library read-view backing.
#[derive(Clone, Default)]
struct SecItems {
    pages: Arc<Vec<Option<Arc<Vec<Option<CatalogMovie>>>>>>,
    len: usize,
}

impl SecItems {
    #[cfg(test)]
    fn len(&self) -> usize {
        self.len
    }
    fn clear(&mut self) {
        self.pages = Arc::default();
        self.len = 0;
    }
    /// Size to the listing: pages are kept where they still fit, dropped past the new end.
    /// Only the Jellyfin page landing calls these; dead (and expected) without the feature.
    fn resize(&mut self, total: usize) {
        if total == self.len {
            return;
        }
        self.len = total;
        let pages = Arc::make_mut(&mut self.pages);
        pages.resize_with(total.div_ceil(PAGE), || None);
        // Forget a truncated tail, even when the listing later grows in the same page.
        if !total.is_multiple_of(PAGE) {
            if let Some(Some(page)) = pages.last_mut() {
                if page.len() > total % PAGE {
                    Arc::make_mut(page).truncate(total % PAGE);
                }
            }
        }
    }
    fn get(&self, i: usize) -> Option<&CatalogMovie> {
        if i >= self.len {
            return None;
        }
        self.pages.get(i / PAGE)?.as_ref()?.get(i % PAGE)?.as_ref()
    }
    /// Place `m` at `i`; a page is allocated on its first item. Out of range is ignored (the
    /// listing shrank under a fetch, which the next page reconciles).
    fn set(&mut self, i: usize, m: CatalogMovie) {
        if i >= self.len {
            return;
        }
        let Some(slot) = Arc::make_mut(&mut self.pages).get_mut(i / PAGE) else {
            return;
        };
        let n = PAGE.min(self.len - (i / PAGE) * PAGE);
        let page = slot.get_or_insert_with(|| Arc::new((0..n).map(|_| None).collect()));
        let page = Arc::make_mut(page);
        page.resize_with(n, || None);
        if let Some(cell) = page.get_mut(i % PAGE) {
            *cell = Some(m);
        }
    }
    /// Does page `p` (items `p*PAGE ..`) have a slot not yet filled?
    fn page_missing(&self, p: usize) -> bool {
        match self.pages.get(p) {
            None => false,
            Some(None) => true,
            Some(Some(page)) => {
                page.len() < PAGE.min(self.len - p * PAGE) || page.iter().any(|o| o.is_none())
            }
        }
    }
    /// A read scan first: an optimistic edit must not clone unrelated retained pages.
    fn edit(&mut self, sid: ServerId, rk: &str, edit: crate::catalog::LocalEdit) -> bool {
        let matches = |m: &CatalogMovie| crate::registry::same_item((m.sid, &m.rk), (sid, rk));
        let mut hit = false;
        for p in 0..self.pages.len() {
            if !self.pages[p]
                .as_ref()
                .is_some_and(|page| page.iter().flatten().any(matches))
            {
                continue;
            }
            let page = Arc::make_mut(&mut self.pages)[p].as_mut().unwrap();
            for m in Arc::make_mut(page)
                .iter_mut()
                .flatten()
                .filter(|m| matches(m))
            {
                edit.apply(m);
                hit = true;
            }
        }
        hit
    }
    #[cfg(test)]
    fn from_vec(v: Vec<Option<CatalogMovie>>) -> Self {
        let mut s = SecItems::default();
        s.resize(v.len());
        for (i, m) in v.into_iter().enumerate() {
            if let Some(m) = m {
                s.set(i, m);
            }
        }
        s
    }
}

impl Default for SecState {
    fn default() -> Self {
        SecState {
            library_type: LibraryType::default(),
            sort_idx: 0,
            sort_desc: false,
            unwatched: false,
            favorites: false,
            genre_filter: Vec::new(),
            sorts: Arc::default(),
            genres: Arc::default(),
            genres_done: false,
            suggestions: Arc::default(),
            suggestions_done: false,
            letters: Arc::default(),
            letters_done: false,
        letters_filter: None,
            hubs: Default::default(),
            fetch: SecFetch::Loading,
            total: -1,
            items: SecItems::default(),
            cursor: None,
        }
    }
}

/// The main-thread state of Browse. Worker mailboxes and their single-flight atomics live in the
/// sibling [`BrowseAdapter`]; everything whose identity belongs to a Browse instance lives here.
#[derive(Clone)]
pub(crate) struct BrowseState {
    session_generation: u64,
    sources: Vec<BrowseSource>,
    sections: Vec<BrowseSection>,
    states: Vec<SecState>,
    cur: usize,
    /// Wanted item-index range (inclusive lo, exclusive hi) — set by the grid each frame from its
    /// visible rows + lookahead; [`pump`] fetches the first missing page inside it.
    want: (usize, usize),
    gen: u32,
    sections_gen: u32,
    epoch: u32,
    src_facts_gen: u32,
    tabs_gen: u32,
    tab_shape: u32,
    retry_cd: u32,
    remembered: Vec<(SecKind, String, i64)>,
    /// This profile's remembered library sorts ([`crate::server::session::Session::library_sorts`]),
    /// loaded beside [`remembered`](Self::remembered) and cleared with it on a reset, so a
    /// profile switch can never open one person's library in another's order.
    sort_memory: crate::server::session::LibrarySorts,
    recorded: Option<crate::server::session::HomePins>,
    pending_pins: Option<(String, std::sync::Arc<std::sync::Mutex<PinWrite>>)>,
}

/// Shared by a cloned Browse snapshot, so consuming a receipt never makes another clone
/// mistake a successful write for a disconnected worker. Failed writes keep the local choice.
struct PinWrite {
    ticket: crate::storage_worker::TypedTicket<bool>,
    saved: Option<bool>,
}
impl PinWrite {
    fn saved(&mut self) -> bool {
        if self.saved.is_none() {
            self.saved = match self.ticket.try_recv() {
                Ok(saved) => Some(saved),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(false),
            };
        }
        self.saved == Some(true)
    }
}

/// Worker-facing half of one Browse store. Every spawned job captures this adapter, so a result
/// can only land in the store that admitted the job even when another Bridge is alive.
pub(crate) struct BrowseAdapter {
    fetching: AtomicBool,
    genre_fetching: AtomicBool,
    letters_fetching: AtomicBool,
    src_fetching: AtomicBool,
    suggestions_fetching: AtomicBool,
    page_result: Mutex<Option<PageResult>>,
    genre_result: Mutex<Option<DirectoryResult<GenreEntry>>>,
    letter_result: Mutex<Option<DirectoryResult<(String, i64)>>>,
    src_result: Mutex<Option<(u32, usize, SrcLanding)>>,
    suggestions_result: Mutex<Option<Option<Vec<CatalogMovie>>>>,
}

pub(crate) struct RosterSync {
    pub(crate) changed: bool,
    pub(crate) retire_adapter: bool,
}

impl Default for BrowseAdapter {
    fn default() -> Self {
        Self {
            fetching: AtomicBool::new(false),
            genre_fetching: AtomicBool::new(false),
            letters_fetching: AtomicBool::new(false),
            src_fetching: AtomicBool::new(false),
            suggestions_fetching: AtomicBool::new(false),
            page_result: Mutex::new(None),
            genre_result: Mutex::new(None),
            letter_result: Mutex::new(None),
            src_result: Mutex::new(None),
            suggestions_result: Mutex::new(None),
        }
    }
}

impl BrowseAdapter {
    fn clear(&self) {
        *self.page_result.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.genre_result.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.letter_result.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.src_result.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.suggestions_result.lock().unwrap_or_else(|e| e.into_inner()) = None;
        for flag in [&self.fetching, &self.genre_fetching, &self.letters_fetching,
            &self.src_fetching, &self.suggestions_fetching] {
            flag.store(false, Ordering::SeqCst);
        }
    }
}

impl Default for BrowseState {
    fn default() -> Self {
        Self {
            sources: Vec::new(),
            sections: Vec::new(),
            states: Vec::new(),
            cur: 0,
            want: (0, 0),
            gen: 0,
            sections_gen: 0,
            epoch: 0,
            src_facts_gen: 0,
            tabs_gen: 1,
            tab_shape: u32::MAX,
            retry_cd: 0,
            remembered: Vec::new(),
            sort_memory: Default::default(),
            recorded: None,
            pending_pins: None,
            session_generation: crate::server::session::visible_generation(),
        }
    }
}

impl BrowseState {
    pub(crate) fn discovery_needs_pump(&self, adapter: &BrowseAdapter) -> bool {
        if self.session_generation != crate::server::session::visible_generation() { return true; }
        if adapter.src_result.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            return true;
        }
        // An installed-but-unadopted Jellyfin client IS discovery work, and only this gate can
        // say so: the roster diff below reads the server registry (empty in this flavour), so
        // without the arm a client installed after the first sync — boot order, or a mid-session
        // sign-in — is never adopted, and the empty table above reads "nothing to do" forever.
        // The reverse edge (client gone, source still present) needs no arm: the length diff
        // below already opens the gate, and the sync retires the source.
        if crate::jellyfin::client().is_some()
            && !self.sources.iter().any(|s| s.sid == crate::jellyfin::SERVER_ID) {
            return true;
        }
        // The registry diff that used to open this gate for share arrivals went with the old
        // roster (#166): the roster has exactly one source, the Jellyfin install, and both
        // of its edges (installed-but-unadopted above, gone-but-listed via the length diff) are
        // covered by the checks that remain.
        !adapter.src_fetching.load(Ordering::SeqCst)
            && self.sources.iter().any(|source| !source.sections_done || !source.counts_done)
    }

    pub(crate) fn pump_needs_work(&self, adapter: &BrowseAdapter) -> bool {
        if self.discovery_needs_pump(adapter)
            || self.retry_cd > 0
            || adapter.page_result.lock().unwrap_or_else(|e| e.into_inner()).is_some()
            || adapter.genre_result.lock().unwrap_or_else(|e| e.into_inner()).is_some()
            || adapter.letter_result.lock().unwrap_or_else(|e| e.into_inner()).is_some()
            || adapter.suggestions_result.lock().unwrap_or_else(|e| e.into_inner()).is_some()
            || self.states.iter().any(|state| state.hubs.needs_tick()) {
            return true;
        }
        if adapter.fetching.load(Ordering::SeqCst) {
            return false;
        }
        let current = self.cur();
        let Some(state) = self.states.get(current) else { return false };
        if state.total < 0 {
            return true;
        }
        let (lo, hi) = self.want;
        let first = lo / PAGE;
        let last = hi.saturating_sub(1) / PAGE;
        (first..=last).any(|page| state.items.page_missing(page))
    }

    fn sources(&self) -> &[BrowseSource] {
        &self.sources
    }
    fn sections(&self) -> &[BrowseSection] {
        &self.sections
    }
    fn states(&self) -> &[SecState] {
        &self.states
    }
    fn states_mut(&mut self) -> &mut Vec<SecState> {
        &mut self.states
    }
    fn source_mut(&mut self, i: usize) -> Option<&mut BrowseSource> {
        self.sources.get_mut(i)
    }
    fn state_mut(&mut self, i: usize) -> Option<&mut SecState> {
        self.states.get_mut(i)
    }
    fn cur_state(&self) -> Option<&SecState> {
        self.states.get(self.cur())
    }
    pub(crate) fn cur(&self) -> usize {
        self.cur.min(self.sections.len().saturating_sub(1))
    }
    fn section_sid(&self, i: usize) -> Option<ServerId> {
        let section = self.sections.get(i)?;
        self.sources.get(section.src).map(|source| source.sid)
    }
    fn section_kind(&self, i: usize) -> Option<SecKind> {
        self.sections.get(i).map(|s| s.kind)
    }
    fn query_gen(&self) -> u32 {
        self.gen
    }
    fn sections_gen(&self) -> u32 {
        self.sections_gen
    }
    pub(crate) fn table_epoch(&self) -> u32 {
        self.epoch
    }
    pub(crate) fn source_list_gen(&self) -> u32 {
        self.sections_gen.wrapping_add(self.src_facts_gen)
    }
    fn bump_sections_gen(&mut self) {
        self.sections_gen = self.sections_gen.wrapping_add(1);
        self.refresh_tab_shape();
    }
    fn bump_source_facts_gen(&mut self) {
        self.src_facts_gen = self.src_facts_gen.wrapping_add(1);
    }
    fn bump_gen(&mut self) -> u32 {
        self.gen = self.gen.wrapping_add(1);
        self.gen
    }
    fn requery(&mut self) {
        self.bump_gen();
        let current = self.cur();
        if let Some(state) = self.states.get_mut(current) {
            state.fetch = SecFetch::Loading;
            state.total = -1;
            state.items.clear();
            state.cursor = None;
        }
    }
    fn set_cur(&mut self, i: usize) {
        if i >= self.sections.len() || i == self.cur() {
            return;
        }
        self.cur = i;
        self.bump_gen();
        activate_source_of(i);
    }
    fn want(&mut self, lo: usize, hi: usize) {
        self.want = (lo, hi);
    }
    pub(crate) fn resolve_section(&self, epoch: u32, sid: ServerId, key: i64) -> Option<usize> {
        if epoch != self.table_epoch() {
            return None;
        }
        self.sections.iter().enumerate().find_map(|(i, section)| {
            (section.key == key && self.section_sid(i) == Some(sid)).then_some(i)
        })
    }
    fn save_cursor(&mut self, index: usize, cursor: Cursor) -> bool {
        let Some(state) = self.states.get_mut(index) else {
            return false;
        };
        if state.cursor.as_deref() == Some(&cursor) {
            return false;
        }
        state.cursor = Some(Arc::new(cursor));
        true
    }
    fn sorts(&self) -> &[SortEntry] {
        self.cur_state()
            .map(|state| state.sorts.as_slice())
            .unwrap_or(&[])
    }
    fn genres(&self) -> &[GenreEntry] {
        self.cur_state()
            .map(|state| state.genres.as_slice())
            .unwrap_or(&[])
    }
    fn set_sort(&mut self, index: usize) {
        let current = self.cur();
        let Some(state) = self.states.get_mut(current) else {
            return;
        };
        if index >= state.sorts.len() {
            return;
        }
        if index == state.sort_idx {
            state.sort_desc = !state.sort_desc;
        } else {
            state.sort_idx = index;
            state.sort_desc = state.sorts[index].default_desc;
        }
        self.requery();
    }
    fn set_sort_by_key(&mut self, key: &str, desc: bool) -> bool {
        let Some(index) = self.sorts().iter().position(|sort| sort.key == key) else {
            return false;
        };
        self.set_sort(index);
        let current = self.cur();
        if let Some(state) = self.states.get_mut(current) {
            state.sort_desc = desc;
        }
        true
    }
    fn set_unwatched(&mut self, on: bool) -> bool {
        let current = self.cur();
        let Some(state) = self.states.get_mut(current) else {
            return false;
        };
        if state.unwatched == on {
            return true;
        }
        state.unwatched = on;
        if state.sorts.iter().any(|s| s.key == "SortName") {
            // Issue #37: the landed letters describe the OLD filter combination.
            state.letters_done = false;
        }
        self.requery();
        true
    }
    fn set_favorites(&mut self, on: bool) -> bool {
        let current = self.cur();
        let Some(state) = self.states.get_mut(current) else {
            return false;
        };
        if state.favorites == on {
            return true;
        }
        state.favorites = on;
        // The letters describe the unfiltered listing, so a Favoritos filter hides the rail.
        state.letters_done = false;
        self.requery();
        true
    }
    fn set_library_type(&mut self, library_type: LibraryType) -> bool {
        let current = self.cur();
        if !self.section_kind(current).is_some_and(|kind| LibraryType::offered(kind).contains(&library_type)) {
            return false;
        }
        let Some(state) = self.states.get_mut(current) else { return false };
        if state.library_type == library_type {
            return true;
        }
        state.library_type = library_type;
        // Menus and letter counts describe a metadata type. Never reuse the show's menus
        // or offsets for episodes, and never send a sort key the new type hasn't advertised.
        state.sorts = Arc::default();
        state.sort_idx = 0;
        state.sort_desc = false;
        state.genre_filter.clear();
        state.genres = Arc::default();
        state.genres_done = false;
        state.letters = Arc::default();
        state.letters_done = false;
        self.requery();
        true
    }
    /// **Replace the whole genre filter with one genre, or with none.** This is the Géneros
    /// popover's semantics: its rows are a radio, so choosing one drops whatever else was on.
    fn set_genre_by_id(&mut self, id: Option<&str>) -> bool {
        if id.is_some() && self.cur_state().is_some_and(|state| {
            state.library_type != LibraryType::Primary
        }) {
            return false;
        }
        match id {
            None => {
                self.replace_genres(Vec::new());
                true
            }
            Some(id) => match self.genres().iter().find(|genre| genre.id == id).cloned() {
                Some(genre) => {
                    self.replace_genres(vec![Arc::new(genre)]);
                    true
                }
                None => false,
            },
        }
    }
    /// Install a new genre set and re-query: the letters describe the old filter combination
    /// (issue #37), so they go too.
    fn replace_genres(&mut self, next: Vec<Arc<GenreEntry>>) {
        let current = self.cur();
        let Some(state) = self.states.get_mut(current) else { return };
        if state.genre_filter.len() == next.len()
            && state.genre_filter.iter().zip(&next).all(|(a, b)| a.id == b.id)
        {
            return;
        }
        state.genre_filter = next;
        if state.sorts.iter().any(|s| s.key == "SortName") {
            state.letters_done = false;
        }
        self.requery();
    }
    fn edit_local(&mut self, sid: ServerId, rk: &str, edit: crate::catalog::LocalEdit) -> bool {
        let mut hit = false;
        for state in &mut self.states {
            hit |= state.items.edit(sid, rk, edit);
        }
        hit
    }
    fn note_library_choice(&mut self, i: usize) {
        let (Some(kind), Some(section)) = (self.section_kind(i), self.sections.get(i)) else {
            return;
        };
        let Some(machine) = self
            .sources
            .get(section.src)
            .map(|source| source.machine_id.clone())
        else {
            return;
        };
        let key = section.key;
        self.remembered
            .retain(|(remembered, _, _)| *remembered != kind);
        if !machine.is_empty() {
            self.remembered.push((kind, machine.clone(), key));
        }
        let user = crate::server::session::current_profile_key();
        let wire = kind.wire();
        crate::server::session::queue_update(move |current| {
            let mut next = current.clone();
            let slot = match next
                .last_library
                .iter_mut()
                .find(|library| library.user == user)
            {
                Some(library) => library,
                None => {
                    next.last_library.push(crate::server::session::LastLibrary {
                        user: user.clone(),
                        libs: Vec::new(),
                        extensions: Default::default(),
                    });
                    next.last_library.last_mut()?
                }
            };
            slot.set(wire, &machine, key);
            Some(next)
        });
    }
    /// Remember section `i`'s sort across restarts (GitHub #278) — the viewer just chose it.
    ///
    /// Only the library's own listing (`LibraryType::Primary`) is remembered: the Seasons /
    /// Episodes / Collections views are not themselves restored on a launch, and their menus are
    /// another metadata type's. The DEFAULT order (the menu's first entry, ascending — what a
    /// section with no record lands on) forgets the entry instead of recording it.
    fn note_sort_choice(&mut self, i: usize) {
        let Some(state) = self.states.get(i) else { return };
        if state.library_type != LibraryType::Primary {
            return;
        }
        let Some(chosen) = state.sorts.get(state.sort_idx) else { return };
        let is_default = state.sort_idx == 0 && !state.sort_desc;
        let choice = (!is_default).then(|| (chosen.key.clone(), state.sort_desc));
        let Some(section) = self.sections.get(i) else { return };
        let Some(machine) = self.sources.get(section.src).map(|s| s.machine_id.clone()) else {
            return;
        };
        let key = section.key;
        fn wanted(choice: &Option<(String, bool)>) -> Option<(&str, bool)> {
            choice.as_ref().map(|(sort, desc)| (sort.as_str(), *desc))
        }
        self.sort_memory.set(&machine, key, wanted(&choice));
        // Deduplicated against the STORED record, under the worker's read — never against
        // `sort_memory`, which a pin reconcile may have just reloaded from an older snapshot.
        let user = crate::server::session::current_profile_key();
        crate::server::session::queue_update(move |current| {
            if current.sorts_for(&user).and_then(|sorts| sorts.get(&machine, key))
                == wanted(&choice) {
                return None;
            }
            let mut next = current.clone();
            next.set_sort_for(&user, &machine, key, wanted(&choice));
            Some(next)
        });
    }
    fn cur_source_idx(&self) -> Option<usize> {
        self.sections
            .get(self.cur())
            .map(|section| section.src)
            .or_else(|| {
                let sid = crate::registry::current();
                self.sources.iter().position(|source| source.sid == sid)
            })
            .filter(|&index| index < self.sources.len())
    }
    fn retry_cur_source(&mut self) {
        self.retry_cd = 0;
        if let Some(index) = self.cur_source_idx() {
            if let Some(source) = self.sources.get_mut(index) {
                source.retry_cd = 0;
            }
        }
    }
    fn retry_source(&mut self, epoch: u32, sid: ServerId) -> bool {
        if self.table_epoch() != epoch {
            return false;
        }
        let Some(index) = self.sources.iter().position(|source| source.sid == sid) else {
            return false;
        };
        if self.cur_source_idx() == Some(index) {
            self.retry_cd = 0;
        }
        self.sources[index].retry_cd = 0;
        true
    }
    /// The current section's source is the Jellyfin server AND its client is installed. The
    /// installed-client guard is load-bearing on every arm that keys on the slot alone: slot 0
    /// is also a valid server slot in this build (every host fixture).
    fn cur_is_jellyfin(&self) -> bool {
        self.section_sid(self.cur()) == Some(crate::jellyfin::SERVER_ID)
            && crate::jellyfin::client().is_some()
    }

    /// The section-directory fetch: same single-flight, epoch and mailbox discipline,
    /// but the list arrives ALREADY projected (`jellyfin::browse` owns the mapping) and the
    /// landing carries the process-lifetime client instead of a registry slot.
    fn jf_kick_directory<T: Send + 'static>(
        &self,
        adapter: &Arc<BrowseAdapter>,
        done: bool,
        flag: fn(&BrowseAdapter) -> &AtomicBool,
        mail: fn(&BrowseAdapter) -> &Mutex<Option<DirectoryResult<T>>>,
        letters_filter: Option<LettersFilter>,
        fetch: impl Fn(&'static crate::jellyfin::JfClient, i64, SecKind) -> Vec<T> + Send + 'static,
    ) {
        let current = self.cur();
        if self.states.get(current).is_none() || done {
            return;
        }
        let Some(jc) = crate::jellyfin::client() else { return };
        if flag(&adapter).swap(true, Ordering::SeqCst) {
            return;
        }
        let key = self.sections[current].key;
        let kind = self.sections[current].kind;
        let library_type = self.states[current].library_type;
        let epoch = self.table_epoch();
        let worker_adapter = Arc::clone(&adapter);
        let spawned = crate::task::spawn_small("directory", move || {
            // a panicking fetch lands as EMPTY, the same refusal the retired arm posted
            let list = catch_unwind(std::panic::AssertUnwindSafe(|| fetch(jc, key, kind)))
                .unwrap_or_default();
            *mail(&worker_adapter).lock().unwrap_or_else(|e| e.into_inner()) = Some(DirectoryResult {
                epoch,
                sec: current,
                client: DiscClient::Jellyfin(jc),
                library_type,
                letters_filter,
                list,
            });
        });
        if !spawned {
            flag(&adapter).store(false, Ordering::SeqCst);
        }
    }

    fn kick_genres(&self, adapter: &Arc<BrowseAdapter>) {
        let done = self
            .cur_state()
            .map(|state| state.genres_done)
            .unwrap_or(true);
        // The Jellyfin lane asks its own client for the same directory and lands it through
        // the same mailbox.
        if self.cur_is_jellyfin() {
            self.jf_kick_directory(adapter, done, |a| &a.genre_fetching, |a| &a.genre_result, None,
                |jc, key, _kind| crate::jellyfin::browse::fetch_genres(jc, key).unwrap_or_default());
            return;
        }
        // The old section-directory lane went with the retired browse arm (#166 pass 3).
        #[cfg(any())]
        let _ = (done, adapter);
    }
    fn kick_suggestions(&self, adapter: &Arc<BrowseAdapter>) {
        let done = self.cur_state().map(|state| state.suggestions_done).unwrap_or(true);
        if done || adapter.suggestions_fetching.load(Ordering::SeqCst) {
            return;
        }
        // Suggestions are user-level, so no section key: the Jellyfin lane asks its client for
        // `GET /Users/{id}/Suggestions` and lands the list through the dedicated mailbox.
        if !self.cur_is_jellyfin() { return; }
        let Some(jc) = crate::jellyfin::client() else { return };
        adapter.suggestions_fetching.store(true, Ordering::SeqCst);
        let worker_adapter = Arc::clone(adapter);
        let spawned = crate::task::spawn_small("suggestions", move || {
            let what = catch_unwind(|| {
                crate::jellyfin::browse::fetch_suggestions(&jc, 24)
            }).unwrap_or(None);
            *worker_adapter.suggestions_result.lock().unwrap_or_else(|e| e.into_inner()) = Some(what);
        });
        if !spawned {
            adapter.suggestions_fetching.store(false, Ordering::SeqCst);
        }
    }
    fn kick_letters(&self, adapter: &Arc<BrowseAdapter>) {
        let done = self
            .cur_state()
            .map(|state| state.letters_done)
            .unwrap_or(true);
        // The Jellyfin lane: the per-letter runs are read off the listing's own SortName order
        // (`JfClient::letter_counts`; the rail is this fork's issue #31 feature, ported onto the
        // new store's directory mailbox). The read carries the ACTIVE filter (issue #37) —
        // IsPlayed and GenreIds ride every page — so `done` is only true when the landed table
        // describes the current filter state;
        // changing unwatched/genre makes the next frame kick a fresh combination.
        if self.cur_is_jellyfin() {
            let state = self.cur_state();
            let library_type = state.map(|state| state.library_type).unwrap_or_default();
            let filter = LettersFilter {
                unwatched: state.is_some_and(|state| state.unwatched),
                genres: state.map(|state| {
                    state.genre_filter.iter().map(|genre| genre.id.clone()).collect()
                }).unwrap_or_default(),
            };
            let done = done
                && state.is_some_and(|state| {
                    state.letters_filter.as_ref() == Some(&filter)
                });
            self.jf_kick_directory(adapter, done, |a| &a.letters_fetching, |a| &a.letter_result,
                Some(filter.clone()),
                move |jc, key, kind| {
                    crate::jellyfin::browse::fetch_letters(jc, key, kind, library_type, &filter)
                        .unwrap_or_default()
                });
            return;
        }
        // The old firstCharacter lane went with the retired browse arm (#166 pass 3).
        #[cfg(any())]
        let _ = (done, adapter);
    }
    pub(crate) fn addressed_with_adapter(
        &mut self,
        adapter: &Arc<BrowseAdapter>,
        target: crate::stores::browse::SectionAddress,
        work: crate::stores::browse::LibraryWork,
    ) -> bool {
        use crate::stores::browse::{LibraryWork, QueryEdit};
        let Some(index) = self.resolve_section(target.epoch, target.sid, target.section) else {
            return false;
        };
        match work {
            LibraryWork::SaveCursor { query, cursor } => {
                query == self.query_gen() && self.save_cursor(index, cursor)
            }
            LibraryWork::Commit {
                select,
                choice,
                query,
            } => {
                let switched = self.cur() != index;
                if select {
                    self.set_cur(index);
                }
                if self.cur() != index {
                    return false;
                }
                if choice {
                    self.note_library_choice(index);
                    if switched {
                                            }
                }
                match query {
                    Some(QueryEdit::Sort { key, desc }) => {
                        let landed = self.set_sort_by_key(&key, desc);
                        if landed {
                            self.note_sort_choice(index);
                        }
                        landed
                    }
                    Some(QueryEdit::Unwatched(on)) => self.set_unwatched(on),
                    Some(QueryEdit::Favorites(on)) => self.set_favorites(on),
                    Some(QueryEdit::Genre(id)) => self.set_genre_by_id(id.as_deref()),
                    Some(QueryEdit::LibraryType(library_type)) => self.set_library_type(library_type),
                    None => true,
                }
            }
            LibraryWork::Hubs { may_publish } => {
                self.hubs_kick(index);
                self.hubs_commit_staged(index, may_publish)
            }
            work => {
                if self.cur() != index {
                    return false;
                }
                match work {
                    LibraryWork::Want { lo, hi } => self.want(lo, hi),
                    LibraryWork::Letters => self.kick_letters(adapter),
                    LibraryWork::Genres => self.kick_genres(adapter),
                    LibraryWork::Suggestions => self.kick_suggestions(adapter),
                    LibraryWork::Retry => self.retry_cur_source(),
                    LibraryWork::Commit { .. }
                    | LibraryWork::Hubs { .. }
                    | LibraryWork::SaveCursor { .. } => unreachable!(),
                }
                true
            }
        }
    }
    fn pinned_count(&self) -> usize {
        self.sections.iter().filter(|s| s.pinned).count()
    }
    #[cfg(test)]
    pub(crate) fn pinned_for_test(&self, index: usize) -> bool {
        self.sections.get(index).is_some_and(|section| section.pinned)
    }
    #[cfg(test)]
    fn toggle_pin(&mut self, index: usize) -> bool {
        if self.pinned_for_test(index) && self.pinned_count() == 1 {
            return false;
        }
        let Some(section) = self.sections.get_mut(index) else {
            return false;
        };
        section.pinned = !section.pinned;
        let mut touched = vec![false; self.sections.len()];
        touched[index] = true;
        self.record_pins(true, &touched);
        self.bump_sections_gen();
        crate::ui::idle::invalidate();
        true
    }
    fn library_pins(&self) -> Vec<(usize, i64, bool)> {
        let mut out: Vec<(usize, i64, bool)> = self.sections
            .iter()
            .map(|s| (s.src, s.key, s.pinned))
            .collect();
        let Some(rec) = self.recorded.as_ref() else { return out };
        for (si, src) in self.sources.iter().enumerate() {
            if src.machine_id.is_empty() || self.sections.iter().any(|s| s.src == si) {
                continue;
            }
            for (lib, on) in rec.on.iter().map(|lib| (lib, true))
                .chain(rec.off.iter().map(|lib| (lib, false))) {
                if lib.machine_id == src.machine_id {
                    out.push((si, lib.key, on));
                }
            }
        }
        out
    }
    fn favorite_sections(&self) -> Vec<(ServerId, i64, bool)> {
        self.library_pins().into_iter().filter_map(|(source, key, favorite)| {
            self.sources.get(source).map(|row| (row.sid, key, favorite))
        }).collect()
    }
    fn tab_has_favorite(&self, kind: SecKind) -> bool {
        self.sections.iter().any(|s| s.kind == kind && s.pinned)
    }
    fn tab_kinds(&self) -> impl Iterator<Item = SecKind> + '_ {
        TAB_KINDS.into_iter().filter(|&kind| self.tab_has_favorite(kind))
    }
    fn tab_of_kind(&self, kind: SecKind) -> Option<usize> {
        self.tab_kinds().position(|candidate| candidate == kind)
    }
    fn tab_kind(&self, tab: usize) -> Option<SecKind> {
        self.tab_kinds().nth(tab)
    }
    fn remembered_section(&self, kind: SecKind) -> Option<usize> {
        let want = self.remembered.iter().find(|(candidate, _, _)| *candidate == kind)?;
        self.sections.iter().position(|section| {
            section.kind == kind && section.pinned && section.key == want.2
                && self.sources.get(section.src).map(|source| source.machine_id.as_str())
                    == Some(want.1.as_str())
        })
    }
    /// **Where a tab press lands for a content type**, when the profile has not already chosen.
    ///
    /// [`remembered_section`](Self::remembered_section) wins first and unconditionally — a person
    /// who picked a library from the Sources panel gets that library back, and no rule here may
    /// second-guess it. What follows is only the tiebreak among the *pinned* libraries of the
    /// type, and it prefers the HOUSEHOLD's over an outsider's.
    ///
    /// The tiebreak is issue #68's mechanism, one household wider. 0.6.x's `tab_section` sorted on
    /// raw `!owned` with no `pinned` filter at all, so two equally-graded libraries tied and the
    /// section table's arrival order decided permanently — *"I have two TV Shows libraries … only
    /// my Animes are being displayed"*. 0.7's `pinned` filter and the remembered choice closed that
    /// for an owner. They did not close it for a managed profile, because the account service
    /// graded that profile's own family server `owned:false` exactly like a friend's share: NOTHING
    /// owned, so everything tied again and the tab could land on a stranger's shelf. Grading on
    /// the household is what makes the tiebreak able to separate them.
    fn section_of_kind(&self, kind: SecKind) -> Option<usize> {
        if let Some(section) = self.remembered_section(kind) {
            return Some(section);
        }
        self.sections.iter().enumerate()
            .filter(|(_, section)| section.kind == kind && section.pinned)
            .min_by_key(|(_, section)| {
                !self.sources.get(section.src).map(|source| source.household).unwrap_or(false)
            })
            .map(|(index, _)| index)
    }
    fn tab_section(&self, tab: usize) -> Option<usize> {
        self.section_of_kind(self.tab_kind(tab)?)
    }
    fn kind_state(&self, kind: SecKind) -> SecFetch {
        if let Some(index) = self.sections.iter().position(|section| section.kind == kind) {
            return self.states.get(index).map(|state| state.fetch).unwrap_or(SecFetch::Loading);
        }
        if self.sources.iter().any(|source| source.reachable() && !source.sections_done)
            || self.sources.is_empty() {
            SecFetch::Loading
        } else if self.sources.iter().any(|source| !source.sections_done) {
            SecFetch::Failed
        } else {
            SecFetch::Ready
        }
    }
    fn source_groups(&self) -> Vec<SrcGroup> {
        self.sources.iter().map(|source| SrcGroup {
            name: source.name.clone(), handle: source.handle.clone(), state: source.state,
            tier: source.tier,
        }).collect()
    }
    fn rows_where(&self, keep: impl Fn(&BrowseSection) -> bool) -> Vec<SrcRow> {
        let last = self.pinned_count() == 1;
        let current = self.cur();
        self.sections.iter().enumerate().filter(|(_, section)| keep(section))
            .map(|(index, section)| SrcRow {
                src: section.src, section: index, title: section.title.clone(),
                count_line: count_line(section.count, section.kind), pinned: section.pinned,
                last_pinned: last && section.pinned, current: index == current,
            }).collect()
    }
    fn all_source_rows(&self) -> Vec<SrcRow> {
        self.rows_where(|_| true)
    }
    #[cfg(test)]
    fn source_rows_for(&self, index: usize) -> Vec<SrcRow> {
        let Some(kind) = self.section_kind(index) else {
            return Vec::new();
        };
        self.rows_where(|section| section.kind == kind && section.pinned)
    }
    #[cfg(test)]
    fn rail_available(&self) -> bool {
        let Some(state) = self.cur_state() else {
            return false;
        };
        let title_asc = match state.sorts.get(state.sort_idx) {
            // Jellyfin's fixed sort vocabulary names the title token "SortName" (see the view's
            // rail_available); the two tokens never appear on the other backend.
            Some(sort) => (sort.key == "titleSort" || sort.key == "SortName") && !state.sort_desc,
            #[cfg(any())]
            Some(sort) => sort.key == "titleSort" && !state.sort_desc,
            None => true,
        };
        // Issue #37: on Jellyfin the per-letter counts are recomputed WITH the active filter,
        // so the rail may stay for unwatched-only and per-genre listings. The backend test is
        // the fixed sort vocabulary ("SortName" never appears on the old backend). Its counts were
        // query-independent and would index the wrong rows, which is why its lane kept the gate.
        let filter_ok = state.sorts.iter().any(|s| s.key == "SortName")
            || (!state.unwatched && state.genre_filter.is_empty());
        #[cfg(any())]
        let filter_ok = !state.unwatched && state.genre_filter.is_empty();
        title_asc && filter_ok && state.letters.len() > 1
    }
    fn discovery_state(&self) -> SecFetch {
        if !self.sections.is_empty() || self.sources.iter().all(|source| source.sections_done) {
            SecFetch::Ready
        } else if self.sources.iter().any(|source| source.reachable() && !source.sections_done)
            || self.sources.is_empty() {
            SecFetch::Loading
        } else {
            SecFetch::Failed
        }
    }
    fn cur_source_state(&self) -> SecFetch {
        let Some(source) = self.cur_source_idx().and_then(|index| self.sources.get(index)) else {
            return SecFetch::Loading;
        };
        if !source.reachable() {
            SecFetch::Failed
        } else if source.sections_done {
            SecFetch::Ready
        } else {
            SecFetch::Loading
        }
    }
    fn load_remembered(&mut self, session: &crate::server::session::Session, user: &str) {
        self.remembered = session.last_library.iter().find(|library| library.user == user)
            .map(|library| library.libs.iter().filter_map(|target| {
                SecKind::from_wire(&target.kind)
                    .map(|kind| (kind, target.machine_id.clone(), target.key))
            }).collect()).unwrap_or_default();
        self.sort_memory = session.sorts_for(user).cloned().unwrap_or_default();
    }
    /// The pin rules' view of the section table.
    ///
    /// **Both bits are the HOUSEHOLD's, not this account's.** `server::pins` is a pure leaf that
    /// takes bools, so the whole of `is_household` (the grant, the account service's `home` flag
    /// and the profile roster) is resolved on this side and handed down already decided
    /// ([`BrowseSource::household`]). Reading `owned` here is what gave a managed profile's own
    /// family server a stranger's defaults: the account service answered `owned:false` on such
    /// a profile, and `owns_type` then found nothing of the household's either, so EVERY library
    /// defaulted On, a genuine friend's share included.
    fn lib_refs(&self) -> Vec<crate::server::pins::LibRef<'_>> {
        let household_type = |kind: SecKind| self.sections.iter().any(|section| {
            section.kind == kind
                && self.sources.get(section.src).map(|source| source.household).unwrap_or(true)
        });
        self.sections.iter().map(|section| {
            let (machine_id, household) = self.sources.get(section.src)
                .map(|source| (source.machine_id.as_str(), source.household)).unwrap_or(("", true));
            crate::server::pins::LibRef {
                machine_id, key: section.key, household,
                household_type: household_type(section.kind),
            }
        }).collect()
    }
    fn repoint_cur(&mut self) {
        let current = self.cur();
        if self.sections.get(current).map(|section| section.pinned).unwrap_or(false) {
            return;
        }
        let want = self.section_kind(current).and_then(|kind| self.section_of_kind(kind))
            .or_else(|| self.sections.iter().position(|section| section.pinned));
        if let Some(index) = want {
            self.set_cur(index);
        }
    }
    /// A directory refresh must not replace the pending (or failed) local choice with the
    /// older persisted snapshot. Successful receipts recapture the cache after the worker fill.
    fn pin_record_for(&mut self, session: &crate::server::session::Session, user: &str)
        -> Option<crate::server::session::HomePins> {
        if let Some((pending_user, write)) = &self.pending_pins {
            if pending_user == user && !write.lock().unwrap_or_else(|e| e.into_inner()).saved() {
                return self.recorded.clone();
            }
            self.pending_pins = None;
            return crate::server::session::peek().pins_for(user).cloned();
        }
        session.pins_for(user).cloned()
    }

    fn resolve_pins_from(&mut self, session: &crate::server::session::Session, user: &str) -> bool {
        self.load_remembered(session, user);
        let record = self.pin_record_for(session, user);
        self.resolve_pins_with(record)
    }
    /// Re-derive every row from `record` and the never-empty floor, and report whether the table
    /// actually MOVED — `pins::resolve` is a whole-table function (its own doc says why the floor
    /// cannot be decided per row), so this is the only shape a re-resolve comes in.
    fn resolve_pins_with(&mut self, record: Option<crate::server::session::HomePins>) -> bool {
        let want = {
            let libraries = self.lib_refs();
            crate::server::pins::resolve(&libraries, record.as_ref())
        };
        self.recorded = record;
        let mut moved = false;
        for (index, on) in want.into_iter().enumerate() {
            if let Some(section) = self.sections.get_mut(index) {
                moved |= section.pinned != on;
                section.pinned = on;
            }
        }
        if moved {
            self.repoint_cur();
        }
        moved
    }
    /// **The whole-table reconcile, plus the publication a moved row owes** — the one path for
    /// "something happened that can invalidate an already-resolved table".
    ///
    /// Two callers reach it, and they are the two ways that can happen: a profile roster landing
    /// or session-cache recovery refreshes a SOURCE/record (`sync_roster_owned`), and the Home editor's commit replaces this
    /// profile's RECORD (`apply_pins`). Both end in the same question — what does
    /// `pins::resolve` say about every row now — so they ask it the same way rather than each
    /// keeping a version of the answer. A row that moves without `bump_sections_gen` +
    /// `ui::idle::invalidate` is a table nothing republishes, which is a pill strip and a set of
    /// shelves still drawing the previous resolve.
    fn reconcile_pins(&mut self, record: Option<crate::server::session::HomePins>) -> bool {
        let moved = self.resolve_pins_with(record);
        if moved {
            self.bump_sections_gen();
            crate::ui::idle::invalidate();
        }
        moved
    }
    /// [`reconcile_pins`](Self::reconcile_pins) against the record a session holds.
    fn reconcile_pins_from(
        &mut self,
        session: &crate::server::session::Session,
        user: &str,
    ) -> bool {
        self.load_remembered(session, user);
        let record = self.pin_record_for(session, user);
        self.reconcile_pins(record)
    }
    fn resolve_pins(&mut self) {
        let session = crate::server::session::peek();
        let user = crate::server::session::current_profile_key();
        self.resolve_pins_from(&session, &user);
    }
    fn append_sections_with(&mut self, source: usize, list: Vec<(i64, String, SecKind)>,
        preferences: Option<&crate::server::session::Session>) {
        let fresh: Vec<_> = list.into_iter().filter(|(key, _, _)| {
            !self.sections.iter().any(|section| section.src == source && section.key == *key)
        }).collect();
        if fresh.is_empty() {
            return;
        }
        for (key, title, kind) in fresh {
            self.sections.push(BrowseSection {
                src: source, key, title, kind, count: -1, pinned: false,
            });
            self.states.push(SecState::default());
        }
        if let Some(session) = preferences {
            self.resolve_pins_from(session, "");
        } else {
            self.resolve_pins();
        }
        self.bump_sections_gen();
        crate::ui::idle::invalidate();
    }
    /// Write this profile's answer down. `touched` is indexed like the section table and marks
    /// the rows the VIEWER answered — as the editor reported them, never as a comparison against
    /// the live pins; everything else keeps whatever it had already answered and is otherwise
    /// left unrecorded, to go on re-deriving (`server::pins::answers`).
    ///
    /// The returned record is the local pending selection. The worker recomputes the merge
    /// against the current authority under IO, so unrelated edits made while it was queued
    /// survive. A missing session or a refused queue returns `None`; the visible selection
    /// still stands for this run, without claiming it was saved.
    fn record_pins(&mut self, asked: bool, touched: &[bool])
        -> Option<crate::server::session::HomePins> {
        let libraries = self.lib_refs();
        let on: Vec<bool> = self.sections.iter().map(|section| section.pinned).collect();
        let user = crate::server::session::current_profile_key();
        let snapshot = crate::server::session::peek();
        if snapshot.client_id.is_empty() { return None; }
        let previous = self.recorded.as_ref().or_else(|| snapshot.pins_for(&user));
        let answers = crate::server::pins::answers(&libraries, &on, touched, previous);
        let fresh = crate::server::pins::record(&user, asked, &libraries, &answers);
        let record = crate::server::pins::carry_forward(fresh, previous, &libraries);
        let owned: Vec<_> = libraries.iter().map(|lib|
            (lib.machine_id.to_owned(), lib.key, lib.household, lib.household_type)).collect();
        let touched = touched.to_vec();
        let pending_user = user.clone();
        let ticket = crate::server::session::queue_update_ticket(move |session| {
            let libraries: Vec<_> = owned.iter().map(|(machine_id, key, household, household_type)|
                crate::server::pins::LibRef { machine_id, key: *key, household: *household, household_type: *household_type }).collect();
            let previous = session.pins_for(&user);
            let answers = crate::server::pins::answers(&libraries, &on, &touched, previous);
            let fresh = crate::server::pins::record(&user, asked, &libraries, &answers);
            let merged = crate::server::pins::carry_forward(fresh, previous, &libraries);
            let mut next = session.clone();
            next.set_pins_for(&user, merged);
            Some(next)
        }).ok()?;
        self.pending_pins = Some((pending_user, std::sync::Arc::new(std::sync::Mutex::new(PinWrite { ticket, saved: None }))));
        self.recorded = Some(record.clone());
        Some(record)
    }
    /// The editor's one commit: apply the rows it ANSWERED, and record exactly those.
    ///
    /// Recording the rest would freeze defaults nobody chose; `server::pins::answers` has the
    /// argument.
    ///
    /// **The provenance arrives with the command; it is not reconstructed here.** This used to
    /// take the whole visible draft and infer "the viewer moved this row" from "it disagrees with
    /// the live pin" — which cannot see the one case that matters: a row the viewer toggled to a
    /// value a roster correction then moved the LIVE pin to as well, before the commit, arrives
    /// agreeing with the table and reads as untouched. Left unrecorded it goes on re-deriving, so
    /// the day the default moves again (the household loses its last library of that type) an
    /// explicit Off comes back On with nothing to appeal to. `screens::onboard` holds the draft,
    /// so it is the one place that can record which rows a press moved (its `touched`), and it
    /// sends that.
    ///
    /// An answer that agrees with the live pin therefore still moves nothing on screen and is
    /// still written down; an empty batch is still a commit (`asked`, no answers).
    ///
    /// **And the table is reconciled with the record THIS COMMIT PRODUCED**, through the same
    /// [`reconcile_pins`](Self::reconcile_pins) a reclassification uses. Recording only the
    /// answered rows means the unanswered ones keep re-deriving — including one the never-empty
    /// floor had RAISED, which would otherwise keep its raised value on screen while the record
    /// says otherwise, and go back down at the next resolve with no user action behind it.
    ///
    /// **A commit that produced no record is not reconciled**, and the difference is the whole of
    /// it: [`record_pins`](Self::record_pins) answers `None` when `session::update` refused the
    /// cycle, and the record still standing then is the one this commit meant to replace.
    fn apply_pins(&mut self, answers: &[(usize, bool)]) {
        let mut touched = vec![false; self.sections.len()];
        let mut changed = false;
        for &(index, on) in answers {
            let Some(section) = self.sections.get_mut(index) else {
                continue;
            };
            if section.pinned != on {
                section.pinned = on;
                changed = true;
            }
            if let Some(slot) = touched.get_mut(index) {
                *slot = true;
            }
        }
        let produced = self.record_pins(true, &touched);
        if changed {
            self.repoint_cur();
            self.bump_sections_gen();
            crate::ui::idle::invalidate();
        }
        // Reconcile the pending selection immediately. Until its receipt lands, a captured
        // older session must not undo the viewer's edits. This is not a durability claim.
        match produced {
            Some(record) => {
                self.reconcile_pins(Some(record));
            }
            // A missing identity or full queue cannot justify undoing the visible selection.
            None => crate::log(
                "browse: the session refused this commit — the selection stands for this run, \
                 and nothing was recorded",
            ),
        }
    }
    fn retry_discovery(&mut self) {
        for source in &mut self.sources {
            if !source.sections_done {
                source.retry_cd = 0;
            }
        }
        crate::ui::idle::invalidate();
    }
    fn apply_discovery(
        &mut self,
        epoch: u32,
        source_index: usize,
        landing: SrcLanding,
        preferences: Option<&crate::server::session::Session>,
        adapter: &BrowseAdapter,
    ) -> crate::stores::StoreOutcome {
        crate::ui::idle::invalidate();
        if epoch != self.table_epoch() {
            return Default::default();
        }
        adapter.src_fetching.store(false, Ordering::SeqCst);
        #[cfg(any())]
        {
            // No roster exists without the Jellyfin world, so nothing can land here.
            let _ = (source_index, landing, preferences);
            return Default::default();
        }
        {
            // The Jellyfin client is a process-lifetime install with no registry reachability
            // to merge into: the landing applies straight to its source slot, the same shape
            // 0.6.x's separate mailbox committed, and its retirement is the roster rebuild that
            // removes the source wholesale. It is also the only roster there is: the old share
            // rows and their registry commit went with the retired arm (#166).
            let SrcLanding { name, what, .. } = landing;
            let ok = match &what {
                SrcWhat::Sections(list) => list.is_some(),
                SrcWhat::Counts(counts) => !counts.is_empty(),
            };
            let (prior, name_was_empty) = self.sources.get(source_index)
                .map(|source| (source.state, source.name.is_empty()))
                .unzip();
            let next = if ok { SourceState::Reachable } else { SourceState::Unreachable };
            if prior != Some(next) {
                if let Some(source) = self.source_mut(source_index) {
                    source.state = next;
                }
                self.bump_source_facts_gen(); // the group dims, or comes back
            }
            if !name.is_empty() && name_was_empty == Some(true) {
                if let Some(source) = self.source_mut(source_index) {
                    source.name = name.clone();
                }
                self.bump_source_facts_gen(); // the group's header exists now
            }
            match what {
                SrcWhat::Sections(list) => {
                    let answered = list.is_some();
                    crate::log(&format!(
                        "browse: jellyfin sections landed: {:?} (answered={answered})",
                        list.as_ref().map(|l| l.len())
                    ));
                    self.append_sections_with(
                        source_index, list.unwrap_or_default(), preferences);
                    // The sort menu is Jellyfin's fixed vocabulary, handed to each of this
                    // source's section states at the first landing.
                    for index in 0..self.sections.len() {
                        if self.sections[index].src != source_index {
                            continue;
                        }
                        if let Some(state) = self.state_mut(index) {
                            if state.sorts.is_empty() {
                                state.sorts = std::sync::Arc::new(
                                    crate::jellyfin::browse::sorts());
                            }
                        }
                    }
                    if let Some(source) = self.source_mut(source_index) {
                        source.sections_done = answered;
                        source.retry_cd = if answered { 0 } else { SRC_RETRY_CD };
                    }
                    if !answered {
                        crate::log(
                            "browse: jellyfin source did not answer — its group reads unreachable");
                    }
                }
                SrcWhat::Counts(counts) => {
                    // EMPTY is a failure, not an answer: the worker pushes one entry per
                    // request that succeeded, so a server that stopped answering mid-probe
                    // yields nothing.
                    let answered = !counts.is_empty();
                    for section in self.sections.iter_mut()
                        .filter(|section| section.src == source_index) {
                        if let Some((_, count)) =
                            counts.iter().find(|(key, _)| *key == section.key) {
                            section.count = *count;
                        }
                    }
                    if answered {
                        self.bump_source_facts_gen();
                    }
                    if let Some(source) = self.source_mut(source_index) {
                        source.counts_done = answered;
                        source.retry_cd = if answered { 0 } else { SRC_RETRY_CD };
                    }
                }
            }
            crate::stores::StoreOutcome { changed: true }
        }
    }
    fn refresh_tab_shape(&mut self) {
        let mask = TAB_KINDS.iter().enumerate().fold(0u32, |mask, (i, &kind)| {
            if self.tab_has_favorite(kind) {
                mask | (1 << i)
            } else {
                mask
            }
        });
        if mask != self.tab_shape {
            self.tab_shape = mask;
            self.tabs_gen = self.tabs_gen.wrapping_add(1);
        }
    }
    fn tabs_gen(&self) -> u32 {
        self.tabs_gen
    }
    #[cfg(test)]
    fn reset(&mut self) {
        self.reset_with(|| {});
    }
    fn reset_with(&mut self, clear_adapters: impl FnOnce()) {
        self.bump_gen();
        self.sections_gen = self.sections_gen.wrapping_add(1);
        self.epoch = self.epoch.wrapping_add(1);
        // Preserve the legacy reset's ordering: identities retire first, then adapter mailboxes
        // and claims, then the visible tables/profile memory are cleared.
        clear_adapters();
        self.sources = Vec::new();
        self.sections = Vec::new();
        self.states = Vec::new();
        self.recorded = None;
        self.remembered = Vec::new();
        self.sort_memory = Default::default();
        self.tab_shape = u32::MAX;
        self.cur = 0;
        self.retry_cd = 0;
        self.refresh_tab_shape();
    }
    fn reset_owned(&mut self, adapter: &BrowseAdapter) {
        self.reset_with(|| adapter.clear());
    }
    pub(crate) fn sync_roster_owned(&mut self) -> RosterSync {
        let generation = crate::server::session::visible_generation();
        let session_changed = self.session_generation != generation;
        self.session_generation = generation;
        // The share roster that used to drive this sync went with the retired discovery arm
        // (#166): the roster is now exactly one source, the Jellyfin install, so the whole
        // ingest reduces to its two edges — retire on sign-out, adopt on install. Everything
        // else this loop used to reconcile (registry lifecycles, probe states, ServerFacts,
        // household verdicts) belonged to the share rows and is gone with them.
        // Without that world there is no install to sign out of, so nothing ever retires.
        #[cfg(any())]
        let retire_adapter = false;
        let retire_adapter = self.sources.iter().any(|source| {
            // The Jellyfin source is not in any fetched roster — it is live for exactly as long
            // as its client is installed; sign-out retires it through this arm.
            if source.sid == crate::jellyfin::SERVER_ID && crate::jellyfin::client().is_some() {
                return false;
            }
            true
        });
        let mut changed = retire_adapter;
        if retire_adapter {
            self.reset_with(|| {});
        }
        let known = self.sources.len();
        // The Jellyfin source: one server, adopted once, owned by definition (the login IS the
        // grant, and there is no account service to describe it). `machine_id` stays empty because
        // Jellyfin's ServerId is not wired into `server::pins`, so its Home selection lives for
        // the run only; `name` arrives with discovery, off `/System/Info/Public`. Lifecycle
        // fields are zero: there is no registry lifecycle to read them from. `household` is
        // `true` by the same "the login is the grant" reasoning.
        if crate::jellyfin::client().is_some()
            && !self.sources.iter().any(|s| s.sid == crate::jellyfin::SERVER_ID)
        {
            self.sources.push(BrowseSource {
                sid: crate::jellyfin::SERVER_ID,
                machine_id: String::new(),
                household: true,
                name: String::new(),
                handle: String::new(),
                state: SourceState::NotProbed,
                tier: None,
                sections_done: false, counts_done: false, retry_cd: 0,
            });
            self.bump_source_facts_gen();
            changed = true;
            crate::ui::idle::invalidate();
        }
        if self.sources.len() != known {
            crate::log(&format!("browse: roster now {} source(s)", self.sources.len()));
        }
        if session_changed {
            // **The session moved under the table, so the WHOLE pin table is re-resolved** —
            // `pins::resolve` is a whole-table function on purpose (its own doc: the
            // never-empty floor is a question about the table, not about a row).
            //
            // Only the rows nobody has answered about actually move: a recorded answer beats the
            // default in both directions, which is exactly what makes a late roster able to
            // correct a default it arrived too late to inform and unable to overrule a decision.
            // `reconcile_pins_from`'s `bump_sections_gen` republishes through the same generation
            // a pin toggle does, and carries the tab strip's pill mask with it; the tab
            // DESTINATION is derived live by `section_of_kind`, so it follows the same bump
            // without a cache of its own. It bumps only when a row actually MOVED — a
            // reclassification that moves none publishes nothing new to the section table, and
            // the source facts it did move have their own generation.
            if crate::server::session::peek_settled().is_some() {
                self.reconcile_pins_from(&crate::server::session::peek(),
                    &crate::server::session::current_profile_key());
            }
            changed = true;
        }
        RosterSync { changed, retire_adapter }
    }
    fn recheck_shares(&mut self) {
        for source in &mut self.sources {
            source.retry_cd = 0;
            source.sections_done = false;
            source.counts_done = false;
        }
        crate::ui::idle::invalidate();
    }
    pub(crate) fn run_owned(
        &mut self,
        adapter: &Arc<BrowseAdapter>,
        cmd: crate::stores::browse::BrowseCmd,
    ) -> bool {
        use crate::stores::browse::BrowseCmd;
        match cmd {
            BrowseCmd::Discovery(result) => {
                record::apply_to(self, adapter, &result, None).changed
            }
            BrowseCmd::Addressed { target, work } => {
                self.addressed_with_adapter(adapter, target, work)
            }
            BrowseCmd::RetrySource { epoch, sid } => self.retry_source(epoch, sid),
            #[cfg(test)]
            BrowseCmd::SetCur(index) => {
                self.set_cur(index);
                true
            }
            BrowseCmd::RecheckShares => {
                self.recheck_shares();
                true
            }
            BrowseCmd::ApplyPins(edits) => {
                self.apply_pins(&edits);
                true
            }
            BrowseCmd::RetryDiscovery => {
                self.retry_discovery();
                true
            }
            BrowseCmd::Reset => {
                self.reset_owned(adapter);
                true
            }
            BrowseCmd::HubsInvalidateAll => {
                self.hubs_invalidate_all();
                true
            }
            BrowseCmd::EditLocal { sid, rk, edit } => {
                let listing = self.edit_local(sid, &rk, edit);
                let hubs = self.hubs_edit_local(sid, &rk, edit);
                listing || hubs
            }
            BrowseCmd::LeftTheDeck { sid, rk } => self.hubs_left_the_deck(sid, &rk),
        }
    }
    fn maybe_discover_owned(
        &mut self,
        adapter: &Arc<BrowseAdapter>,
        launch: &mut dyn FnMut(DiscoveryRequest) -> bool,
    ) {
        for source in &mut self.sources {
            source.retry_cd = source.retry_cd.saturating_sub(1);
        }
        if adapter.src_fetching.load(Ordering::SeqCst) {
            return;
        }
        {
            // The roster has exactly one source — the Jellyfin install — so this pick is the
            // whole story; a build without that world has no sources and never launches
            // anything.
            let ready = |source: &BrowseSource| source.retry_cd == 0;
            let mut pick = self.sources.iter().enumerate().find_map(|(index, source)| {
                (ready(source) && !source.sections_done).then(|| {
                    if source.sid == crate::jellyfin::SERVER_ID {
                        crate::log("browse: jellyfin sections fetch picked");
                    }
                    (index, source.sid, SrcJob::Sections, source.name.is_empty())
                })
            });
            if pick.is_none() {
                for index in 0..self.sources.len() {
                    if !ready(&self.sources[index]) || self.sources[index].counts_done {
                        continue;
                    }
                    let keys: Vec<i64> = self.sections.iter()
                        .filter(|section| section.src == index).map(|section| section.key).collect();
                    if keys.is_empty() {
                        self.sources[index].counts_done = true;
                        continue;
                    }
                    pick = Some((index, self.sources[index].sid, SrcJob::Counts(keys),
                        self.sources[index].name.is_empty()));
                    break;
                }
            }
            let Some((source, sid, job, want_name)) = pick else { return };
            // The Jellyfin source's count probe needs each library's KIND beside its key (that
            // backend filters counts by item type), so the job is re-packed with the kinds the
            // table already holds before the request is built.
            if sid == crate::jellyfin::SERVER_ID && crate::jellyfin::client().is_some() {
                let jc = crate::jellyfin::client().expect("guarded above");
                let job = match job {
                    SrcJob::Counts(keys) => SrcJob::JfCounts(
                        keys.iter()
                            .filter_map(|k| self.sections.iter()
                                .find(|s| s.src == source && s.key == *k)
                                .map(|s| (*k, s.kind)))
                            .collect(),
                    ),
                    other => other,
                };
                let request = DiscoveryRequest {
                    epoch: self.table_epoch(), si: source, client: DiscClient::Jellyfin(jc),
                    token_gen: 0, job, want_name, adapter: Arc::clone(adapter),
                };
                adapter.src_fetching.store(true, Ordering::SeqCst);
                if !launch(request) {
                    self.discovery_spawn_refused_owned(adapter, source);
                }
            }
        }
        #[cfg(any())]
        let _ = launch;
    }
    
    fn discovery_spawn_refused_owned(&mut self, adapter: &BrowseAdapter, source: usize) {
        adapter.src_fetching.store(false, Ordering::SeqCst);
        if let Some(source) = self.source_mut(source) {
            source.retry_cd = SRC_RETRY_CD;
        }
    }
    fn land_discovery_owned_with_gate(
        &mut self,
        adapter: &Arc<BrowseAdapter>,
        gate: &crate::ui::landgate::Gate,
    ) -> crate::stores::StoreOutcome {
        let taken = crate::stores::take_landing(gate, crate::stores::StoreId::Browse, || {
            adapter.src_result.lock().unwrap_or_else(|e| e.into_inner()).take()
        });
        let Some((epoch, source, landing)) = taken else { return Default::default() };
        self.apply_discovery(epoch, source, landing, None, adapter)
    }

    fn land_directory_owned_with_gate<T>(
        &mut self,
        gate: &crate::ui::landgate::Gate,
        flag: &AtomicBool,
        mail: &Mutex<Option<DirectoryResult<T>>>,
        apply: impl FnOnce(&mut SecState, Vec<T>, Option<LettersFilter>),
    ) -> bool {
        let taken = crate::stores::take_landing(gate, crate::stores::StoreId::Browse, || {
            mail.lock().unwrap_or_else(|e| e.into_inner()).take()
        });
        let Some(result) = taken else { return false };
        crate::ui::idle::invalidate();
        flag.store(false, Ordering::SeqCst);
        if result.epoch != self.table_epoch() {
            return false;
        }
        // The Jellyfin landing applies straight to its section state, a process-lifetime
        // install has no registry lifecycle to validate against. The old arm went with the
        // retired browse path (#166 pass 3), so without the feature no lane can land here.
        {
            let DirectoryResult { epoch: _, sec, client, library_type, letters_filter, list } = result;
            if matches!(client, DiscClient::Jellyfin(_)) {
                let applied = if self.section_sid(sec) == Some(crate::jellyfin::SERVER_ID) {
                    match self.state_mut(sec) {
                        Some(state) if state.library_type == library_type => {
                            apply(state, list, letters_filter);
                            true
                        }
                        _ => false,
                    }
                } else {
                    false
                };
                return applied;
            }
            false
        }
        #[cfg(any())]
        {
            let _ = (result, apply);
            false
        }
    }
    fn maybe_spawn_owned(&mut self, adapter: &Arc<BrowseAdapter>) {
        if adapter.fetching.load(Ordering::SeqCst) || self.retry_cd > 0 {
            return;
        }
        let current = self.cur();
        if self.states.get(current).is_none() || self.sections.get(current).is_none() {
            return;
        }
        // The Jellyfin lane reads through its own client and menu vocabulary: the sort menu is
        // this backend's fixed list (`jellyfin::browse::sorts`), landed with the first page, so
        // the query takes the RAW sort key and the descending flag separately. The guard is
        // load-bearing: the jellyfin slot is 0, which test fixtures also use, so an absent
        // jellyfin client must fall THROUGH (into nothing: the server page worker went with the
        // retired browse arm, #166 pass 3).
        {
            let Some(state) = self.states.get(current) else { return };
            let Some(section) = self.sections.get(current) else { return };
            let start = if state.total < 0 {
                0
            } else {
                let (lo, hi) = self.want;
                let hi = hi.min(state.total as usize);
                let mut page = (lo / PAGE) * PAGE;
                let mut found = None;
                while page < hi {
                    if state.items.page_missing(page / PAGE) {
                        found = Some(page);
                        break;
                    }
                    page += PAGE;
                }
                let Some(found) = found else { return };
                found
            };
            let gen = self.query_gen();
            let key = section.key;
            let Some(sid) = self.section_sid(current) else { return };
            if sid != crate::jellyfin::SERVER_ID { return; }
            let Some(jc) = crate::jellyfin::client() else { return };
            let sort_key = state.sorts.get(state.sort_idx)
                .map(|sort| sort.key.clone())
                .unwrap_or_default();
            let sort_desc = state.sort_desc;
            let unwatched = state.unwatched;
            let favorites = state.favorites;
            // Jellyfin takes a comma-separated list, which is what makes the panel combinable.
            let genre_ids = state.genre_filter.iter()
                .map(|genre| genre.id.as_str()).collect::<Vec<_>>().join(",");
            let kind = section.kind;
            let library_type = state.library_type;
            adapter.fetching.store(true, Ordering::SeqCst);
            let worker_adapter = Arc::clone(adapter);
            let spawned = crate::task::spawn_small("page", move || {
                let (items, total) = catch_unwind(|| {
                    crate::jellyfin::browse::fetch_page(
                        jc, key, kind, library_type, start as i64, PAGE as i64,
                        &sort_key, sort_desc, unwatched, favorites, &genre_ids,
                    ).unwrap_or_else(|| (Vec::new(), -1))
                }).unwrap_or((Vec::new(), -1));
                *worker_adapter.page_result.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some(PageResult {
                        gen, sec: current, start, items, total,
                    });
            });
            if !spawned {
                adapter.fetching.store(false, Ordering::SeqCst);
            }
        }
        #[cfg(any())]
        let _ = adapter;
    }
    pub(crate) fn controlled_discover_owned(
        &mut self,
        adapter: &Arc<BrowseAdapter>,
        launch: &mut dyn FnMut(DiscoveryRequest) -> bool,
    ) {
        self.maybe_discover_owned(adapter, launch);
    }
    pub(crate) fn discover_pump_owned_with_gate(
        &mut self,
        adapter: &Arc<BrowseAdapter>,
        gate: &crate::ui::landgate::Gate,
    ) -> crate::stores::StoreOutcome {
        let outcome = self.land_discovery_owned_with_gate(adapter, gate);
        self.maybe_discover_owned(adapter, &mut execute_discovery);
        outcome
    }
    pub(crate) fn pump_owned_with_gate(
        &mut self,
        adapter: &Arc<BrowseAdapter>,
        gate: &crate::ui::landgate::Gate,
    ) -> crate::stores::StoreOutcome {
        let mut changed = false;
        self.retry_cd = self.retry_cd.saturating_sub(1);
        let discovery = self.land_discovery_owned_with_gate(adapter, gate);
        changed |= discovery.changed;
        self.maybe_discover_owned(adapter, &mut execute_discovery);
        changed |= self.hubs_tick_all();
        changed |= self.land_directory_owned_with_gate(
            gate,
            &adapter.genre_fetching, &adapter.genre_result, |state, list, _filter| {
            state.genres_done = true;
            if state.genres.is_empty() {
                state.genres = Arc::new(list);
            }
        });
        changed |= self.land_directory_owned_with_gate(
            gate,
            &adapter.letters_fetching, &adapter.letter_result, |state, list, filter| {
                state.letters_done = true;
                // Jellyfin's counts describe one filter combination (issue #37): the new table
                // REPLACES the old, and the combination it ran under is stamped so a later
                // filter change can tell stale from fresh. The old backend landed here with `None`
                // because its query-independent counts replaced identically.
                state.letters = Arc::new(list);
                {
                    state.letters_filter = filter;
                }
                #[cfg(any())]
                let _ = filter;
            });
        // The page landing is the Jellyfin lane's alone now (the server page worker went with the
        // Server browse arm, #166 pass 3): the same store splice, minus the registry-lifecycle
        // validation (a process-lifetime install has none) and plus the static sort menu, which
        // is this backend's includeMeta — it lands with the first page. A page fetch is also
        // EVIDENCE ABOUT THE SERVER: with one source it is the only reachability evidence after
        // discovery at all.
        // Suggestions land through their own mailbox; user-level, so applied to the current section
        // (the popover reads them off the listing). A failed fetch keeps the list empty.
        if let Some(result) = crate::stores::take_landing(gate, crate::stores::StoreId::Browse, || {
            adapter.suggestions_result.lock().unwrap_or_else(|e| e.into_inner()).take()
        }) {
            adapter.suggestions_fetching.store(false, Ordering::SeqCst);
            if let Some(state) = self.state_mut(self.cur()) {
                state.suggestions_done = true;
                if let Some(list) = result {
                    state.suggestions = Arc::new(list);
                }
            }
            changed = true;
        }
        if let Some(result) = crate::stores::take_landing(gate, crate::stores::StoreId::Browse, || {
            adapter.page_result.lock().unwrap_or_else(|e| e.into_inner()).take()
        }) {
            crate::ui::idle::invalidate();
            adapter.fetching.store(false, Ordering::SeqCst);
            if let Some(src) = self.sections.get(result.sec).map(|section| section.src) {
                let next = if result.total >= 0 {
                    SourceState::Reachable
                } else {
                    SourceState::Unreachable
                };
                let moved = self.sources.get(src)
                    .is_some_and(|source| source.sid == crate::jellyfin::SERVER_ID
                        && source.state != next);
                if moved {
                    if let Some(source) = self.source_mut(src) {
                        source.state = next;
                    }
                    self.bump_source_facts_gen();
                }
            }
            if result.total < 0 {
                // the fetch FAILED — leave the store exactly as it was and back off before
                // retrying; one wifi hiccup must not blank a populated grid
                self.retry_cd = 120; // ~2s at 60fps
                if result.gen == self.query_gen() {
                    if let Some(state) = self.state_mut(result.sec) {
                        if state.fetch != SecFetch::Failed {
                            state.fetch = SecFetch::Failed;
                            changed = true;
                        }
                    }
                }
            } else if result.gen == self.query_gen() {
                if let Some(state) = self.state_mut(result.sec) {
                    // the server answered: Ready even at total 0 — an empty library is an
                    // answer, never a fault
                    state.fetch = SecFetch::Ready;
                    if state.sorts.is_empty() {
                        // Collections lands the one-sort menu (box sets sort by name alone);
                        // every other type lands the backend's full fixed vocabulary.
                        state.sorts = std::sync::Arc::new(
                            if state.library_type == LibraryType::Collections {
                                crate::jellyfin::browse::collection_sorts()
                            } else {
                                crate::jellyfin::browse::sorts()
                            });
                    }
                    if state.total != result.total {
                        state.total = result.total;
                        state.items.resize(result.total as usize);
                    }
                    for (offset, item) in result.items.into_iter().enumerate() {
                        state.items.set(result.start + offset, item);
                    }
                    changed = true;
                }
            }
        }
        self.maybe_spawn_owned(adapter);
        crate::stores::StoreOutcome { changed }
    }
}

// ---- fetch plumbing (generation + single-flight + mailboxes) --------------------------------

/// Bumped whenever the section table's SHAPE changes — a source's sections appended, or the whole
/// table wiped by [`reset`]. Label/measurement caches keyed on the table (the tab strip's pill
/// widths, the rail's letters) invalidate on it. Because the table only ever GROWS, a cache keyed
/// on this is complete: no existing entry can have changed under it.
/// The table's IDENTITY epoch — bumped by [`reset`] and by nothing else, i.e. exactly when the
/// signed-in account changes and every index in the table stops meaning what it meant.
///
/// Landings blamed on a section INDEX gate on this rather than on the section-shape generation: an APPEND from
/// one source must not discard a landing in flight for another, and it cannot invalidate one
/// either, because appending never moves an existing index.
/// Frames left before another page fetch may spawn after a FAILED one (main-thread; pump
/// decrements). Stops a fast-failing network from spawning a worker per frame.

/// Dead without the feature: no lane fills the page mailbox, but the Jellyfin build's
/// landing shape is this struct, so it is frozen rather than made `#[cfg]`.

struct PageResult {
    gen: u32,
    sec: usize,
    start: usize,
    items: Vec<CatalogMovie>,
    /// totalSize of the listing; **negative = the fetch FAILED** — pump must not touch the
    /// store (a transient network error once wiped a whole populated section to "empty").
    total: i64,
}
// menu-data landings carry the table EPOCH so a landing spawned before a [`reset`] (profile
// switch) can never populate the NEW user's state at the same index. Dead without the feature
// (no lane lands a directory), frozen for the same reason as [`PageResult`].

struct DirectoryResult<T> {
    epoch: u32,
    sec: usize,
    /// The builder's client arm; the landing's validator matches on it. Only the Jellyfin arm
    /// builds one since the old fetch went (#166).
    
    client: DiscClient,
    library_type: LibraryType,
    /// Letters flights only (issue #37): the filter combination the probe ran under, stamped on
    /// the landing so the store can tell a stale table from a fresh one.
    letters_filter: Option<crate::browse::LettersFilter>,
    list: Vec<T>,
}

/// What a source-discovery worker brings back, per SOURCE — named by its index, which appending
/// can never move.
///
/// `name` rides EVERY landing because either worker phase may be the first response that teaches
/// us the server's own display name.
#[derive(Clone)]
struct SrcLanding {
    /// The request's token generation, carried through to the encoded wire verbatim.
    token_gen: u32,
    /// `/System/Info/Public`'s `ServerName`, or "" when it was already known or the server did
    /// not answer
    name: String,
    what: SrcWhat,
}
#[derive(Clone)]
enum SrcWhat {
    /// `GET /library/sections`. `None` is the FAILURE sentinel — the source is marked unreachable
    /// and whatever sections it had already contributed are left exactly where they are.
    Sections(Option<Vec<(i64, String, SecKind)>>),
    /// The unfiltered item count per library, **by section KEY** rather than by index: the table
    /// may have grown between the spawn and the landing, and a key is stable inside one source.
    
    Counts(Vec<(i64, i64)>),
}

/// A library section's TYPE — the product's closed type list, and the unit the tab projection
/// ([`tabs`]) compares by.
///
/// It replaced an `is_show: bool`, and the reason is the projection rather than tidiness: "does any
/// owned library have this kind" is the test that decides whether a friend's library gets its own
/// pill, and with one value a second type would silently ride the *Movies* pill and its content
/// would be unreachable from the strip.
///
/// **Movies, shows and Other Videos are the whole list, deliberately.** `artist` and `photo` briefly appeared
/// here — the reasoning was that a friend sharing a type you do not own is the growth case the tab
/// projection exists for, and dropping those at the wire made that case unreachable. It shipped, and
/// a *Music* tab duly appeared on the dev set (owner verdict, 2026-08-14: "Music was just a tab in a
/// mockup — remove it completely"). The reasoning was sound and the conclusion was still wrong,
/// because the growth case is only worth reaching for a type the app can actually PLAY: below the
/// grid an artist opens the movie detail page, which has nothing to play, so the pill led to a dead
/// end that looked like a feature. Re-add a variant here in the commit that builds its level, not
/// before — the projection is ready for it and needs no change.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SecKind {
    Movie,
    Show,
    /// Other Videos: a movie-typed section filed without a metadata agent.
    Video,
}

impl SecKind {
    /// The app's own persisted code for a kind, not the wire `Directory.type`. Other Videos is
    /// classified by [`of_section`](Self::of_section) because its wire type is `movie` too.
    pub(crate) fn from_wire(s: &str) -> Option<SecKind> {
        match s {
            "movie" => Some(SecKind::Movie),
            "show" => Some(SecKind::Show),
            "video" => Some(SecKind::Video),
            _ => None,
        }
    }
    /// The inverse of [`from_wire`](Self::from_wire), and the key `crate::librecord::TypedLib`
    /// records a remembered library under. A new string for Video keeps old Movie and Show records
    /// on their original libraries.
    pub(crate) fn wire(self) -> &'static str {
        match self {
            SecKind::Movie => "movie",
            SecKind::Show => "show",
            SecKind::Video => "video",
        }
    }
    /// The same thing as a standalone label ("Films"), for a row whose count has not landed yet.
    pub(crate) fn plural(self) -> &'static str {
        match self {
            SecKind::Movie => crate::i18n::msg::browse_kind_films(),
            SecKind::Show => crate::i18n::msg::browse_kind_tv_shows_sentence(),
            SecKind::Video => crate::i18n::msg::browse_kind_videos(),
        }
    }
    /// This kind's stable position in `TAB_KINDS` and the per-kind snapshot arrays.
    pub(crate) const fn slot(self) -> usize {
        match self {
            SecKind::Movie => 0,
            SecKind::Show => 1,
            SecKind::Video => 2,
        }
    }
    /// The number written to canonical replay state. Existing Movie and Show values stay pinned.
    pub(crate) const fn canon(self) -> u32 {
        match self {
            SecKind::Movie => 0,
            SecKind::Show => 1,
            SecKind::Video => 2,
        }
    }
}

/// Point the app's CURRENT server at the source of section `i`, and drop the per-server state that
/// belonged to the old one.
///
/// **This is the seam that per-item `ServerId` retires**,
/// and it is here because without it the Sources list is a trap rather than a feature. The grid
/// itself is fetched through `client_for(sid)`, but a `CatalogMovie` carries no server: `posters` fetch
/// from `client()`, and OK on a card resolves its ratingKey through `client()` too — and ratingKeys
/// are server-local, so a friend's card would quietly open, and play, a DIFFERENT title of yours
/// with the same number. Moving `current` with the browsed library makes every one of those agree
/// again, which is the named "cheap variant": one active server at a time.
///
/// What it costs is stated rather than hidden: Home's catalog belongs to the server it was fetched
/// from, so it is dropped and re-armed (`catalog::reset` — `catalog::pump` refetches on the next frames,
/// asynchronously, so nothing blocks), and the person page's shelves with it. The poster memo needs
/// no help: it compares a token generation, and two servers never share one (`server::servers`).
fn activate_source_of(_i: usize) {
    // **Browsing a friend's library does NOT re-point the app.** This used to `set_current` to that
    // section's server and then wipe Home's catalog, the person store and the PlayQueue identity —
    // which is exactly what the owner hit on the device (2026-08-14): opening a shared library
    // replaced the whole Home page with the friend's content, and once left the tab strip showing
    // only their library, because `ensure_sections` discovers the CURRENT server and the strip had
    // just been re-pointed at theirs.
    //
    // It was a deliberate stopgap and it said so: `CatalogMovie` carried no `ServerId`, so OK on a
    // borrowed card would have opened one of OUR films with the same ratingKey, and re-pointing was
    // the cheap way to make the ids line up. Threading `ServerId` through the stored rows retired
    // it — the promise its own comment made. Every consumer now addresses the server by DATA:
    // the page fetch dials `client_for(section_sid(..))`, rows are stamped at parse, and
    // `open_library_card` opens `to_detail(mm.sid, &mm.rk)`.
    //
    // "Current" is the SESSION's server — whose Home you are on, whose PlayQueue identity is in
    // play. Browsing is not a session change, and the two only looked like one thing while there
    // was a single server. Kept as a named no-op rather than deleted at the call site so the next
    // person to reach for a re-point here finds this note first.
}
// ---- the TAB projection: which sections get a pill in the shared top strip -------------------
//
// **A pill is a TYPE, never a person.** Discovery resolves each type to an owned library first,
// then the first shared library of that type.
//
// The consequence is the property B was written for: the strip is a constant width at one friend
// or at ten. Put source in the strip instead and three friends measure 2133px against a 1540 track.
// Source rides inside the library pill's own label instead, so adding people never reshapes this strip.
//
// **What DOES reshape it is the favourite switch, and that is the change of 2026-09-05.** Movies
// and TV Shows were permanent destinations — `tab_count` was a constant 2 and `tabs_gen` a
// constant 1 — because the switch governed Home alone. It governs the whole app now, so a type
// whose last favourite library is switched off draws no pill: keeping the pill and drawing an
// empty screen behind it is the "tab that leads to nothing" the design rejects, arrived at from
// the other direction, and the switch is the user's own instruction not to be shown that content.
//
// The cost is that a strip POSITION is no longer a stable name for a destination. That is why
// `ui::widgets::Pill::Section` carries a `SecKind` and not a tab index, and why anything holding a
// strip cursor across frames must hold a `Pill` rather than a `usize`.

/// Every type this product has a pill for, in strip order. A pill is only DRAWN when the
/// favourite set can fill it — see [`tab_kinds`] — so this is the vocabulary, not the strip.
pub(crate) const TAB_KINDS: [SecKind; 3] = [SecKind::Movie, SecKind::Show, SecKind::Video];

// ---- favourites: the ONE control, it governs the WHOLE APP, and it is PER PROFILE ------------
//
// The user reads it as **Favorite libraries**; the identifier here stays `pinned` and the persisted
// key stays `home_pins`, deliberately — renaming the key would break ROLLBACK rather than upgrade
// (a serde alias reads the old name, but the next whole-`Session` write emits only the new one and
// an older build then silently applies defaults).
//
// **It governed Home ALONE until 2026-09-05 and this header said so.** Owner's direction: the
// setting affects the whole app. Three browsing surfaces read it now — Home's shelves
// (`catalog::item_pinned`), the top tab STRIP (`tab_has_favorite`: a type with no favourite draws no
// pill at all) and the Library's own Sources picker (`source_rows`). `all_source_rows` stays
// unscoped and is the Favorite libraries editor's list, which is the one way a non-favourite comes
// back. Search deliberately stays GRANT-scoped and only RANKS by this: a browsing preference is not
// an authorization boundary, and removing results would turn "I don't browse this often" into
// "this does not exist".
//
// The rules are `server::pins` — pure, host-graded, and deliberately holding no store. This half is
// the plumbing: project the section table into what those rules take, apply what they answer, and
// persist an answer against the profile that gave it.
//
// **Per profile is the whole shape.** The persisted selection used to hang off the `Session`,
// which is one per INSTALL, so a household could hold exactly one opinion about a friend's films.
// Owner's ruling, 2026-08-21: "it is separate for each profile." A switch needs no code of its own
// to honour it — `install_server` calls [`reset`], discovery re-runs, and [`resolve_pins`] reads the
// NEW profile's record — which is exactly why the resolve is a whole-table function rather than a
// per-row default applied once at append.

/// **The current profile's persisted answer, as last read from disk** — the half of the selection
/// the section table cannot express.
///
/// The table only ever holds sources that have answered, while Home/Library/Search/Onboard
/// enumerate the granted roster asynchronously. During that window a share can have no row here;
/// `catalog::feeds_home` must still recover its recorded answer by machine identity.
/// Their answer is on disk keyed by machine, which is exactly the join that settles it.
///
/// `None` means "nothing has been read yet", never "nothing was recorded" — the same distinction
/// [`library_pins`] and `Session::home_pins` both turn on. Written by [`resolve_pins`] and
/// [`record_pins`], cleared by [`reset`]; never read from the file per frame.

/// The section table as the pin rules see it, in table order.
// ---- the Sources list's data, projected ------------------------------------------------------
//
// Two plain owned types rather than borrows of the statics, for one reason worth stating: the
// panel's ROW MODEL — which level draws a tick and which draws a word — is the part that must be
// host-tested, and a test can build these by hand. Handing out `&BrowseSource` would make that
// impossible without a live section table.

/// One server's group in the Sources list.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct SrcGroup {
    /// the MACHINE name — the header
    pub(crate) name: String,
    /// the owner's handle — the header's accessory; empty on your own server, where the header
    /// carries no accessory at all
    pub(crate) handle: String,
    /// How its last dial ended — [`SourceState::Unreachable`] dims the WHOLE group, header
    /// included, and states it there.
    ///
    /// Was `reachable: bool`. The renderer still asks the old question through
    /// [`SrcGroup::reachable`]; widening what it can be told is what lets that renderer grow a
    /// third and fourth word without this projection changing again.
    pub(crate) state: SourceState,
    /// Which tier won — local, remote or relay. The Sources list is the surface that should say it:
    /// "relay" explains a 2 Mbit/s ceiling that otherwise reads as a broken server.
    pub(crate) tier: Option<crate::server::probe::Location>,
}

impl SrcGroup {
    /// The old two-state question. See [`BrowseSource::reachable`] — `NotProbed` answers `true`
    /// here too, and for the same reason: a group nobody has dialled must not open dimmed.
    pub(crate) fn reachable(&self) -> bool {
        !matches!(self.state, SourceState::Unreachable)
    }
}

/// One library row in the Sources list.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct SrcRow {
    /// which group it belongs to
    pub(crate) src: usize,
    /// the section it opens
    pub(crate) section: usize,
    pub(crate) title: String,
    /// "185 films" once the count has landed, else the library's type word
    pub(crate) count_line: String,
    pub(crate) pinned: bool,
    /// the only pinned library left — its value dims and its sub-line states the rule
    pub(crate) last_pinned: bool,
    /// the library being browsed — the Browse level's single tick
    pub(crate) current: bool,
}

fn count_line(count: i64, kind: SecKind) -> String {
    if count >= 0 {
        match kind {
            SecKind::Movie => crate::i18n::msg::browse_person_films(count),
            SecKind::Show => crate::i18n::msg::browse_person_shows(count),
            SecKind::Video => crate::i18n::msg::browse_library_videos(count),
        }
    } else {
        kind.plural().to_string()
    }
}

/// Re-check the roster: adopt anything newly registered, and re-arm discovery for every source
/// that failed. The Sources list's last row.
///
/// It cannot ask the account service for shares the app was never granted: that fetch belongs to
/// whoever owns the roster ingest, and this is where it hooks in. What it does today is the half
/// that is ours: a friend who has switched their server back on stops being unreachable on the
/// next pump instead of after the ten-second backoff.
// ---- source discovery, off the main thread ---------------------------------------------------

/// What a discovery worker is being asked for. Two phases per source, one worker at a time within
/// the owning BrowseStore: the roster is a handful of servers and none of it is on a user's
/// critical path.
/// Which backend a discovery request dials. The Jellyfin client lives outside the server
/// registry, so its slot is captured here at the spawn site (the route that handed a `&'static
/// Client` per slot went with the retired discovery arm, #166).
#[derive(Clone, Copy)]
enum DiscClient {
    Jellyfin(&'static crate::jellyfin::JfClient),
}

enum SrcJob {
    /// its section list
    
    Sections,
    /// the unfiltered item count of each of its libraries, by section key
    
    Counts(Vec<i64>),
    /// The Jellyfin count probe: each library's key WITH its kind, which that backend's
    /// include_types vocabulary needs (the old probe filtered by section key alone).
    JfCounts(Vec<(i64, SecKind)>),
}

pub(crate) struct DiscoveryRequest {
    epoch: u32,
    si: usize,
    /// The one roster arm's client; the request can only be built when that world is installed.
    
    client: DiscClient,
    token_gen: u32,
    job: SrcJob,
    want_name: bool,
    
    adapter: Arc<BrowseAdapter>,
}

impl DiscoveryRequest {
    pub(crate) fn descriptor(&self) -> serde_json::Value {
        serde_json::json!({
            "epoch": self.epoch,
            "source": self.si,
            "sid": crate::jellyfin::SERVER_ID.raw(),
            "client": 0,
            "token_gen": self.token_gen,
            "name": self.want_name,
            "sections": matches!(self.job, SrcJob::Sections),
            "counts": match &self.job {
                SrcJob::Sections => Vec::new(),
                SrcJob::Counts(keys) => keys.clone(),
                SrcJob::JfCounts(keys) => keys.iter().map(|(k, _)| *k).collect(),
            },
        })
    }
}

pub(crate) fn execute_discovery(request: DiscoveryRequest) -> bool {
    let DiscoveryRequest {
        epoch,
        si,
        client,
        token_gen,
        job,
        want_name,
        adapter,
    } = request;
    let is_sections = matches!(job, SrcJob::Sections);
    spawn_discovery(move || {
        let landing = catch_unwind(move || {
            let DiscClient::Jellyfin(jc) = client;
            // the server naming ITSELF, so a roster that never reached the network still heads its
            // group with a machine name. One request, once, per source.
            let name = if want_name { jc.server_name().unwrap_or_default() } else { String::new() };
            let what = match job {
                SrcJob::Sections => {
                    SrcWhat::Sections(crate::jellyfin::browse::fetch_sections(jc))
                }
                SrcJob::JfCounts(keys) => {
                    SrcWhat::Counts(crate::jellyfin::browse::fetch_counts(jc, &keys))
                }
                SrcJob::Counts(_) => unreachable!(
                    "the pick re-packs a Jellyfin count job as JfCounts before launch"),
            };
            SrcLanding {
                token_gen,
                name,
                what,
            }
        })
        .unwrap_or_else(|_| {
            // a panicking fetch is a FAILURE of the job it was doing, never a success of another:
            // reporting a panicked count probe as a failed section list would drop the source's
            // whole library list on the floor.
            let what = if is_sections {
                SrcWhat::Sections(None)
            } else {
                SrcWhat::Counts(Vec::new())
            };
            SrcLanding {
                token_gen,
                name: String::new(),
                what,
            }
        });
        *adapter.src_result.lock().unwrap_or_else(|e| e.into_inner()) = Some((epoch, si, landing));
    })
}

#[cfg(any())]
pub(crate) fn execute_discovery(_request: DiscoveryRequest) -> bool {
    // No roster exists without the Jellyfin world, so nothing can build a request to launch.
    false
}

fn spawn_discovery(job: impl FnOnce() + Send + 'static) -> bool {
    #[cfg(test)]
    if REFUSE_DISCOVERY_FOR_TEST.with(|flag| flag.get()) {
        return false;
    }
    crate::task::spawn_small("sources", job)
}

#[cfg(test)]
thread_local! {
    static REFUSE_DISCOVERY_FOR_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Supply a discovery observation. The roster only ever carries the Jellyfin install now, so a
/// test that names a synthetic slot seeds the row itself instead of asking a registry to adopt
/// it (the registry-ingest fixture went with the retired arm, #166).
#[cfg(test)]
pub(crate) fn queue_discovery_for_owner_test(
    state: &mut BrowseState,
    adapter: &Arc<BrowseAdapter>,
    sid: ServerId,
    ok: bool,
) {
    crate::testlock::assert_held("discovery observation fixture");
    let _ = state.sync_roster_owned();
    let si = match state.sources.iter().position(|source| source.sid == sid) {
        Some(index) => index,
        None => {
            seed_source_for_owner_test(state, sid);
            state.sources.len() - 1
        }
    };
    let what = SrcWhat::Sections(ok.then(Vec::new));
    *adapter.src_result.lock().unwrap_or_else(|e| e.into_inner()) = Some((
        state.table_epoch(),
        si,
        SrcLanding {
            token_gen: 0,
            name: String::new(),
            what,
        },
    ));
}

/// Seed one synthetic source row, discovery still owed.
#[cfg(test)]
pub(crate) fn seed_source_for_owner_test(state: &mut BrowseState, sid: ServerId) {
    crate::testlock::assert_held("a synthetic browse source row");
    state.sources.push(BrowseSource {
        sid,
        machine_id: String::new(),
        household: true,
        name: String::new(),
        handle: String::new(),
        state: SourceState::NotProbed,
        tier: None,
        sections_done: false,
        counts_done: false,
        retry_cd: 0,
    });
    state.bump_source_facts_gen();
}

#[cfg(test)]
pub(crate) fn seed_items_for_owner_test(state: &mut BrowseState, n: usize) {
    crate::testlock::assert_held("browse's section table (seed_items_for_test)");
    let c = state.cur();
    let sid = state.section_sid(c).unwrap_or_default();
    if let Some(st) = state.state_mut(c) {
        st.total = n as i64;
        st.items = SecItems::from_vec(
            (0..n)
                .map(|i| {
                    Some(crate::catalog::CatalogMovie {
                        sid,
                        rk: format!("{}", i + 1),
                        title: format!("Item {i}"),
                        thumb: format!("/t/{i}"),
                        ..Default::default()
                    })
                })
                .collect(),
        );
        st.fetch = SecFetch::Ready;
    }
}

#[cfg(test)]
pub(crate) fn seed_sources_for_owner_test(
    state: &mut BrowseState,
    n: usize,
    reachable: bool,
) {
    crate::testlock::assert_held("an owned browse section table (seed_sources_for_test)");
    state.reset_with(|| {});
    let current = crate::registry::current();
    state.sources = (0..n)
        .map(|index| BrowseSource {
            sid: if index == 0 {
                current
            } else {
                ServerId::from_raw(index as u16)
            },
            machine_id: format!("mach-{index}"),
            household: index == 0,
            name: if index == 0 {
                "nas-home".into()
            } else {
                "film-club".into()
            },
            handle: if index == 0 {
                String::new()
            } else {
                "friend".into()
            },
            state: if reachable {
                SourceState::Reachable
            } else {
                SourceState::Unreachable
            },
            tier: None,
            sections_done: reachable,
            counts_done: true,
            retry_cd: 0,
        })
        .collect();
}

#[cfg(test)]
pub(crate) fn seed_pins_for_owner_test(state: &mut BrowseState, pinned: &[bool]) {
    crate::testlock::assert_held("an owned browse section table (seed_pins_for_test)");
    state.reset_with(|| {});
    state.sources = vec![BrowseSource {
        sid: crate::registry::current(),
        machine_id: "mach-test".into(),
        household: true,
        name: "nas-home".into(),
        handle: String::new(),
        state: SourceState::Reachable,
        tier: None,
        sections_done: true,
        counts_done: true,
        retry_cd: 0,
    }];
    state.sections = pinned
        .iter()
        .enumerate()
        .map(|(index, &on)| BrowseSection {
            src: 0,
            key: index as i64 + 1,
            title: format!("Library {index}"),
            kind: SecKind::Movie,
            count: -1,
            pinned: on,
        })
        .collect();
    state.states.resize_with(state.sections.len(), SecState::default);
    state.bump_sections_gen();
}

#[cfg(test)]
pub(crate) fn set_pinned_for_owner_test(state: &mut BrowseState, index: usize, on: bool) {
    crate::testlock::assert_held("an owned browse section table (set_pinned_for_test)");
    if let Some(section) = state.sections.get_mut(index) {
        section.pinned = on;
    }
}

#[cfg(test)]
pub(crate) fn land_pin_for_owner_test(state: &mut BrowseState, pinned: bool) {
    crate::testlock::assert_held("an owned browse section table (land_pin_for_test)");
    let key = state.sections.len() as i64 + 1;
    state.sections.push(BrowseSection {
        src: 0,
        key,
        title: format!("Library {}", state.sections.len()),
        kind: SecKind::Movie,
        count: -1,
        pinned,
    });
    state.states.push(SecState::default());
    state.bump_sections_gen();
}

#[cfg(test)]
pub(crate) fn seed_two_source_table_for_owner_test(state: &mut BrowseState) {
    crate::testlock::assert_held("an owned browse section table (seed_two_source_table_for_test)");
    crate::server::session::forget_pins_for_test(&crate::server::session::current_profile_key());
    state.reset_with(|| {});
    state.sources = vec![
        test_support::a_source("mac-mini", "", true),
        test_support::a_source("nas-home", "friend", true),
    ];
    state.append_sections_with(
        0,
        vec![
            (1, "Movies".into(), SecKind::Movie),
            (2, "TV Shows".into(), SecKind::Show),
        ],
        None,
    );
    state.append_sections_with(
        1,
        vec![
            (1, "Film Club".into(), SecKind::Movie),
            (2, "Film Club".into(), SecKind::Show),
        ],
        None,
    );
}

#[cfg(test)]
pub(crate) fn seed_registered_table_for_owner_test(
    state: &mut BrowseState,
    sids: [ServerId; 2],
) {
    crate::testlock::assert_held("an owned browse section table (seed_registered_table_for_test)");
    seed_two_source_table_for_owner_test(state);
    for (index, sid) in sids.into_iter().enumerate() {
        let source = state.source_mut(index).unwrap();
        source.sid = sid;
    }
    for section in &mut state.states {
        section.letters_done = true;
    }
}

#[cfg(test)]
pub(crate) fn append_section_for_owner_test(
    state: &mut BrowseState,
    source: usize,
    key: i64,
    title: &str,
    kind: SecKind,
) {
    crate::testlock::assert_held("an owned browse section table (append_section_for_test)");
    state.append_sections_with(source, vec![(key, title.into(), kind)], None);
}

#[cfg(test)]
pub(crate) fn seed_letter_counts_for_owner_test(
    state: &mut BrowseState,
    letters: &[(&str, i64)],
) {
    crate::testlock::assert_held("an owned browse section table (seed_letter_counts_for_test)");
    let current = state.cur();
    if let Some(section) = state.state_mut(current) {
        section.letters = Arc::new(
            letters
                .iter()
                .map(|(label, count)| ((*label).into(), *count))
                .collect(),
        );
        section.letters_done = true;
    }
}

#[cfg(test)]
pub(crate) fn seed_query_choices_for_owner_test(
    state: &mut BrowseState,
    sorts: Vec<SortEntry>,
    genres: Vec<GenreEntry>,
) {
    crate::testlock::assert_held("an owned browse section table (seed_query_choices_for_test)");
    let current = state.cur();
    if let Some(section) = state.state_mut(current) {
        section.sorts = Arc::new(sorts);
        section.genres = Arc::new(genres);
        section.genres_done = true;
    }
}

#[cfg(test)]
pub(crate) fn set_adapter_src_fetching_for_test(adapter: &BrowseAdapter, fetching: bool) {
    adapter.src_fetching.store(fetching, Ordering::SeqCst);
}

#[cfg(test)]
pub(crate) fn adapter_src_fetching_for_test(adapter: &BrowseAdapter) -> bool {
    adapter.src_fetching.load(Ordering::SeqCst)
}

#[cfg(test)]
#[path = "browse_test_support.rs"]
mod test_support;

#[cfg(test)]
#[path = "browse_table_tests.rs"]
mod table_tests;

#[cfg(test)]
#[path = "browse_discovery_lifecycle_tests.rs"]
mod discovery_lifecycle_tests;

#[cfg(test)]
#[path = "browse_fetch_state_tests.rs"]
mod fetch_state_tests;

#[cfg(test)]
#[path = "browse_home_and_tabs_tests.rs"]
mod home_and_tabs_tests;

#[cfg(test)]
mod library_type_tests;

#[cfg(test)]
#[path = "browse_sort_memory_tests.rs"]
mod sort_memory_tests;

#[cfg(test)]
#[path = "browse_roster_jellyfin_tests.rs"]
mod roster_jellyfin_tests;
