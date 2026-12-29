//! Collection-page data model: one physically owned state machine, one generation-stamped
//! mailbox, and one small worker at a time. Header metadata and paged children are separate
//! jobs. All network work runs off the frame thread; landings are applied by
//! [`CollectionState::pump_with_gate`]. The page is the shared collections route: a Jellyfin
//! BoxSet open and a search collection hit both land here.

use crate::registry::ServerId;
use crate::catalog::CatalogMovie;
use std::panic::catch_unwind;
use std::sync::Arc;

pub(crate) const PAGE_SIZE: usize = 60;
/// The Géneros listing's shelves: how many genres and how many items per genre row are fetched.
const GENRE_SHELF_GENRES: i64 = 60;
const GENRE_SHELF_ITEMS: i64 = 20;
const RETRY_FRAMES: u32 = 120;

/// One collection as a route names it: by `rk` (its server item id) when the link carries one,
/// else by `sec` + `tag`, the second identity a search fold can carry for servers that have a
/// collection tag id space. `name` is the title shown until the collection's own metadata
/// lands — it is never identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CollectionRef {
    pub(crate) sid: ServerId,
    pub(crate) rk: String,
    pub(crate) sec: i64,
    pub(crate) tag: i64,
    pub(crate) name: String,
}

/// The reserved item id of the favourites page. It names no server item: the page it opens asks
/// the account's own favourite listing instead of a box set's children, which is why it carries a
/// header that never lands and a job of its own.
pub(crate) const FAVORITES_RK: &str = "@favorites";

/// **A library VIEW** — one tab of the Jellyfin-TV-style bar a library wears (2026-12-14). `Main`
/// is the Library page itself (shelves + grid); every other view is a [`Listing`] over the shared
/// paged grid this module already runs for Favorites, so a new tab is a query, not a new page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LibView {
    Main,
    Suggestions,
    Favorites,
    Collections,
    Genres,
    Upcoming,
    Studios,
    Episodes,
}

impl LibView {
    /// Every view, in the stable order its [`id`](Self::id) indexes.
    pub(crate) const ALL: [LibView; 8] = [LibView::Main, LibView::Suggestions, LibView::Favorites,
        LibView::Collections, LibView::Genres, LibView::Upcoming, LibView::Studios, LibView::Episodes];

    /// A stable small integer for the view — the strip key offset (`ui::dispatch`), never a
    /// display position.
    pub(crate) fn id(self) -> u32 {
        Self::ALL.iter().position(|v| *v == self).unwrap_or(0) as u32
    }

    pub(crate) fn from_id(id: u32) -> Option<Self> {
        Self::ALL.get(id as usize).copied()
    }

    /// The strip key of this view in a library's own bar.
    pub(crate) fn strip_key(self) -> u32 {
        crate::ui::dispatch::LIBRARY_VIEW_KEY_BASE + self.id()
    }

    /// The library view a strip key names, if it is one.
    pub(crate) fn from_strip_key(elem: u32) -> Option<Self> {
        elem.checked_sub(crate::ui::dispatch::LIBRARY_VIEW_KEY_BASE).and_then(Self::from_id)
    }

    fn slug(self) -> &'static str {
        match self {
            LibView::Main => "main",
            LibView::Suggestions => "suggestions",
            LibView::Favorites => "favorites",
            LibView::Collections => "collections",
            LibView::Genres => "genres",
            LibView::Upcoming => "upcoming",
            LibView::Studios => "studios",
            LibView::Episodes => "episodes",
        }
    }

    fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.slug() == slug)
    }

    /// **The tabs a library of this kind wears, in bar order** — Jellyfin's own TV layout:
    /// Películas · Sugerencias · Favoritos · Colecciones · Géneros for films, and Series ·
    /// Sugerencias · Próximamente · Favoritos · Géneros · Redes · Episodios for shows.
    /// **The Colecciones tab is a preference** (owner, #545: "poder activar colecciones en
    /// Ajustes"): on by default, and dropping it leaves the rest of the row in its order.
    pub(crate) fn tabs(kind: crate::browse::SecKind) -> Vec<LibView> {
        use crate::browse::SecKind;
        match kind {
            SecKind::Movie => {
                let mut tabs = vec![LibView::Main, LibView::Suggestions, LibView::Favorites];
                if crate::route::collections() {
                    tabs.push(LibView::Collections);
                }
                tabs.push(LibView::Genres);
                tabs
            }
            SecKind::Show => vec![LibView::Main, LibView::Suggestions, LibView::Upcoming,
                LibView::Favorites, LibView::Genres, LibView::Episodes],
            SecKind::Video => vec![LibView::Main, LibView::Favorites],
        }
    }

    /// The tab's word. `Main` is the library's own kind ("Películas", "Series").
    pub(crate) fn label(self, kind: crate::browse::SecKind) -> String {
        use crate::browse::SecKind;
        use crate::i18n::msg;
        match self {
            LibView::Main => match kind {
                SecKind::Movie => msg::browse_kind_movies(),
                SecKind::Show => msg::browse_kind_tv_shows(),
                SecKind::Video => msg::browse_kind_other_videos(),
            }.to_owned(),
            LibView::Suggestions => msg::browse_library_suggestions().to_owned(),
            LibView::Favorites => msg::browse_kind_favorites().to_owned(),
            LibView::Collections => msg::browse_kind_collections().to_owned(),
            LibView::Genres => msg::browse_library_genres().to_owned(),
            LibView::Upcoming => msg::browse_view_upcoming().to_owned(),
            LibView::Studios => msg::browse_view_networks().to_owned(),
            LibView::Episodes => msg::browse_kind_episodes().to_owned(),
        }
    }
}

/// What a reserved (`@`-prefixed) collection id lists instead of a box set's members.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Listing {
    /// The global strip's Favorites page (every kind).
    Favorites,
    /// One library view of one kind.
    View(LibView, crate::browse::SecKind),
    /// The items of one genre, reached from a kind's Géneros view.
    Genre(String, crate::browse::SecKind),
    /// The items of one studio or network, reached from a kind's Redes view.
    Studio(String, crate::browse::SecKind),
    /// The items carrying one tag, by its percent-encoded name (a tag has no id, and the encoding
    /// is what keeps a `/` in it from splitting the listing id).
    Tag(String, crate::browse::SecKind),
}

impl Listing {
    /// The Jellyfin item type(s) a kind lists.
    pub(crate) fn item_types(kind: crate::browse::SecKind) -> &'static str {
        use crate::browse::SecKind;
        match kind {
            SecKind::Movie => "Movie",
            SecKind::Show => "Series",
            SecKind::Video => "Video",
        }
    }
}

impl CollectionRef {
    /// A library view's page (`LibView::Main` has none: it is the Library route).
    pub(crate) fn view(sid: ServerId, kind: crate::browse::SecKind, view: LibView) -> Self {
        Self { sid, rk: format!("@view/{}/{}", view.slug(), kind.wire()), sec: 0, tag: 0,
            name: view.label(kind) }
    }

    /// The grid of everything that shares a genre, a studio or a tag (`tag` is the listing's own
    /// slug, `id` the server's id or the encoded tag).
    pub(crate) fn tagged(sid: ServerId, tag: &str, id: &str, kind: crate::browse::SecKind, name: &str) -> Self {
        Self { sid, rk: format!("@{tag}/{id}/{}", kind.wire()), sec: 0, tag: 0, name: name.to_owned() }
    }

    /// Whether this id is a reserved LISTING (Favorites, a library view, a genre or a studio)
    /// rather than a server box set: no header to fetch, and the page wears the shared bar.
    pub(crate) fn is_listing(&self) -> bool {
        self.rk.starts_with('@')
    }

    /// The listing a reserved id names, or `None` for an ordinary box set.
    pub(crate) fn listing(&self) -> Option<Listing> {
        if self.is_favorites() { return Some(Listing::Favorites); }
        let rest = self.rk.strip_prefix('@')?;
        let mut parts = rest.splitn(3, '/');
        let (tag, a, b) = (parts.next()?, parts.next()?, parts.next()?);
        let kind = crate::browse::SecKind::from_wire(b)?;
        match tag {
            "view" => LibView::from_slug(a).filter(|v| *v != LibView::Main).map(|v| Listing::View(v, kind)),
            "genre" if !a.is_empty() => Some(Listing::Genre(a.to_owned(), kind)),
            "studio" if !a.is_empty() => Some(Listing::Studio(a.to_owned(), kind)),
            "tag" if !a.is_empty() => Some(Listing::Tag(a.to_owned(), kind)),
            _ => None,
        }
    }

    /// **The library tab this page belongs to**, for the bar: a genre's items sit under Géneros,
    /// a studio's under Redes. `None` off the library views (Favorites, a box set).
    pub(crate) fn library_view(&self) -> Option<(crate::browse::SecKind, LibView)> {
        match self.listing()? {
            Listing::View(view, kind) => Some((kind, view)),
            Listing::Genre(_, kind) => Some((kind, LibView::Genres)),
            Listing::Studio(_, kind) => Some((kind, LibView::Studios)),
            Listing::Tag(_, kind) => Some((kind, LibView::Main)),
            Listing::Favorites => None,
        }
    }

    /// A link that knows the collection's item id (a library tile, a box set card).
    pub(crate) fn by_rk(sid: ServerId, rk: &str, sec: i64, name: &str) -> Self {
        Self { sid, rk: rk.to_owned(), sec, tag: 0, name: name.to_owned() }
    }

    /// The strip's Favorites destination: the same paged grid as a collection, over the account's
    /// favourite items rather than one box set's members.
    pub(crate) fn favorites(sid: ServerId, name: &str) -> Self {
        Self { sid, rk: FAVORITES_RK.to_owned(), sec: 0, tag: 0, name: name.to_owned() }
    }

    /// Whether this link is the favourites page, which has no item to fetch a header for.
    pub(crate) fn is_favorites(&self) -> bool {
        self.rk == FAVORITES_RK
    }

    /// THE collection identity rule. Two item ids compare when both sides carry one; otherwise
    /// the server, section and a non-zero tag id must all agree. An item id is never compared
    /// with a tag id, and a zero tag names nothing.
    pub(crate) fn same_collection(&self, other: &Self) -> bool {
        if self.sid != other.sid {
            return false;
        }
        if !self.rk.is_empty() && !other.rk.is_empty() {
            self.rk == other.rk
        } else {
            self.sec == other.sec && self.tag != 0 && self.tag == other.tag
        }
    }

    /// Names no collection at all — neither an item id nor a tag to resolve.
    pub(crate) fn is_identityless(&self) -> bool {
        self.rk.is_empty() && self.tag == 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CollectionTarget {
    pub(crate) id: CollectionRef,
    /// Number of children the visible grid currently asks the store to make available.
    pub(crate) want: usize,
}

/// The order a collection lists its members in — its owner's `collectionSort`, which the page names
/// over its grid ("Items · Release order"). An order the server did not state is not guessed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum CollectionOrder {
    Release,
    Title,
    Custom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CollectionStatus {
    #[default]
    Loading,
    Ready,
    Empty,
    Unavailable,
    Failed,
}

/// **One genre's row** on the Géneros page (owner, #545: "un género en letra + fila horizontal de
/// películas/series de ese género"): the genre's name as the shelf heading and its first items.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct GenreShelf {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) items: Vec<CatalogMovie>,
    pub(crate) total: usize,
}

pub(crate) struct Collection {
    /// The identity the page was opened with; `id.rk` is filled in once a tag route resolves.
    pub(crate) id: CollectionRef,
    pub(crate) title: String,
    pub(crate) summary: String,
    pub(crate) thumb: String,
    pub(crate) child_count: usize,
    /// The member order the header stated, if it stated one.
    pub(crate) order: Option<CollectionOrder>,
    pub(crate) items: Vec<CatalogMovie>,
    pub(crate) total: usize,
    /// The Géneros listing's shelves (`Some` once landed): one row per genre, name + items.
    pub(crate) shelves: Option<Vec<GenreShelf>>,
    pub(crate) status: CollectionStatus,
    pub(crate) more: bool,
    /// Server rows consumed so far, the next page's start offset. NOT
    /// `items.len()`: `run_job` drops rows that are not `catalog::listable` (a clip, an artist), so
    /// the grid can hold fewer members than the server has handed over, and paging from
    /// `items.len()` would re-request rows already seen and append them twice.
    offset: usize,
    want: usize,
    header_ready: bool,
}

impl Collection {
    /// A collection opened (or reopened) with nothing landed yet: its title is the link's name
    /// until the header replaces it.
    fn loading(id: CollectionRef, want: usize) -> Self {
        // The favourites page has no server item to read a header from: its title is the one the
        // strip pill carries, and it is ready the moment it opens.
        let header_ready = id.is_listing();
        Self { title: id.name.clone(), id, summary: String::new(), thumb: String::new(),
            child_count: 0, order: None, items: Vec::new(), total: 0, status: CollectionStatus::Loading,
            more: true, offset: 0, want, header_ready, shelves: None }
    }

    /// Whether the header (title, art, summary) has landed — before it, an empty `thumb` is not
    /// yet an answer.
    pub(crate) fn header_ready(&self) -> bool { self.header_ready }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct CollectionView<'a> { current: Option<&'a Collection> }

impl<'a> CollectionView<'a> {
    pub(crate) fn current(self) -> Option<&'a Collection> { self.current }

    /// This page's card for `(sid, rk)`, among its members and its shelves.
    pub(crate) fn find(self, sid: ServerId, rk: &str) -> Option<&'a CatalogMovie> {
        let c = self.current?;
        let shelves = c.shelves.iter().flatten().flat_map(|s| &s.items);
        crate::catalog::find_card(c.items.iter().chain(shelves), sid, rk)
    }
}

pub(crate) struct CollectionState {
    current: Option<Collection>,
    generation: u32,
    retry_cd: u32,
}

impl Default for CollectionState {
    fn default() -> Self { Self { current: None, generation: 0, retry_cd: 0 } }
}

impl CollectionState {
    pub(crate) fn view(&self) -> CollectionView<'_> { CollectionView { current: self.current.as_ref() } }

    fn supersede(&mut self, adapter: &CollectionAdapter) {
        self.generation = self.generation.checked_add(1).expect("collection generation exhausted");
        adapter.fetch.clear();
        self.retry_cd = 0;
    }

    pub(crate) fn run(&mut self, adapter: &Arc<CollectionAdapter>, cmd: crate::stores::collection::CollectionCmd) -> bool {
        use crate::stores::collection::CollectionCmd;
        match cmd {
            CollectionCmd::Open { target } => {
                if let Some(current) = self.current.as_mut().filter(|c| c.id.same_collection(&target.id)) {
                    let old = current.want;
                    current.want = current.want.max(target.want);
                    let retry = current.status == CollectionStatus::Failed;
                    if retry {
                        current.status = CollectionStatus::Loading;
                        self.retry_cd = 0;
                    }
                    return current.want != old || retry;
                }
                self.supersede(adapter);
                self.current = Some(Collection::loading(target.id, target.want.max(PAGE_SIZE)));
                true
            }
            CollectionCmd::Close | CollectionCmd::Reset => {
                self.supersede(adapter);
                self.current.take().is_some()
            }
            // The item menu's Mark watched/unwatched reaches every store that can be drawing the
            // item (`viewstate`'s fan-out); a member's disc must flip on this page too, not one
            // refetch later.
            CollectionCmd::EditLocal { sid, rk, edit } => {
                let Some(c) = self.current.as_mut() else { return false };
                let mut hit = false;
                let shelves = c.shelves.iter_mut().flatten().flat_map(|s| s.items.iter_mut());
                for item in c.items.iter_mut().chain(shelves)
                    .filter(|item| crate::registry::same_item((item.sid, &item.rk), (sid, &rk))) {
                    edit.apply(item);
                    hit = true;
                }
                hit
            }
        }
    }

    pub(crate) fn pump_with_gate(&mut self, adapter: &Arc<CollectionAdapter>, gate: &crate::ui::landgate::Gate) -> bool {
        let mut changed = false;
        if self.retry_cd > 0 { self.retry_cd -= 1; }
        let reply = crate::app::bootstrap::stores::take_store_landing(
            gate, crate::stores::StoreId::Collection, "collection", 0, &adapter.fetch);
        if let Some(reply) = reply {
            crate::ui::idle::invalidate();
            if reply.gen == self.generation { changed |= self.apply(reply.what); }
        }
        self.maybe_spawn(adapter);
        changed
    }

    fn job(&self) -> Option<Job> {
        let c = self.current.as_ref()?;
        if c.status == CollectionStatus::Unavailable || c.status == CollectionStatus::Empty { return None; }
        if matches!(c.id.listing(), Some(Listing::View(LibView::Genres, _))) {
            // The Géneros listing is not a grid of items but one shelf per genre: one job builds
            // every shelf at once (there are few genres, and each row's first page is small).
            return if c.shelves.is_none() {
                Some(Job::GenreShelves { rk: c.id.rk.clone() })
            } else {
                None
            };
        }
        if c.id.is_listing() {
            // No header to read: a listing IS the first page of the grid.
            return if c.more && c.items.len() < c.want {
                Some(Job::Listing { rk: c.id.rk.clone(), start: c.offset })
            } else {
                None
            };
        }
        if !c.header_ready { return Some(Job::Header { rk: c.id.rk.clone() }); }
        if c.more && c.items.len() < c.want {
            return Some(Job::Children { rk: c.id.rk.clone(), start: c.offset });
        }
        None
    }

    fn maybe_spawn(&mut self, adapter: &Arc<CollectionAdapter>) {
        if adapter.fetch.busy() || self.retry_cd > 0 { return; }
        let Some(c) = self.current.as_ref() else { return };
        // The installed-client guard is load-bearing: slot 0 is also a valid server slot in this
        // build. A collection opened with no item id (a search tag fold's second identity) names
        // nothing this server can answer — there is no tag-id space to resolve it against — so
        // the page it opened stays Loading rather than guessing a fetch.
        if c.id.sid != crate::jellyfin::SERVER_ID || c.id.rk.is_empty() { return; }
        let Some(jc) = crate::jellyfin::client() else { return; };
        let Some(job) = self.job() else { return; };
        let generation = self.generation;
        let sid = c.id.sid;
        adapter.fetch.claim();
        let worker_adapter = Arc::clone(adapter);
        let request = serde_json::json!({"store":"collection","slot":0,"gen":generation,
            "sid":sid.raw(),"client":0,"job":job});
        let spawned = crate::app::bootstrap::stores::admit(request, || crate::task::spawn_small("collection", move || {
            let what = catch_unwind(|| run_job_jellyfin(jc, sid, job)).unwrap_or(Landing::Transport);
            worker_adapter.land(generation, what);
        }));
        if !spawned { adapter.fetch.release(); }
    }

    fn apply(&mut self, landing: Landing) -> bool {
        let Some(c) = self.current.as_mut() else { return false };
        match landing {
            Landing::Header { rk, head } => {
                // A tag route's resolution arrives with the row it was resolved from, which IS the
                // header: no second GET for the same fields.
                if let Some(rk) = rk { c.id.rk = rk; }
                if !head.title.is_empty() { c.title = head.title; }
                c.thumb = head.thumb;
                c.summary = head.summary;
                c.child_count = head.child_count;
                c.order = head.order;
                c.header_ready = true;
                c.status = CollectionStatus::Loading;
                true
            }
            Landing::Page { start, got, items, total } => {
                if start != c.offset { return false; }
                c.offset = start + got;
                c.total = total.max(c.offset);
                c.items.extend(items);
                // A page of zero rows ends the listing whatever `totalSize` claimed, or a server
                // that over-reports would be asked for the same empty offset forever.
                c.more = got > 0 && c.offset < c.total;
                c.status = if !c.items.is_empty() { CollectionStatus::Ready }
                    else if c.more { CollectionStatus::Loading }
                    else { CollectionStatus::Empty };
                true
            }
            Landing::GenreShelves(shelves) => {
                c.more = false;
                c.offset = 0;
                c.status = if shelves.is_empty() { CollectionStatus::Empty } else { CollectionStatus::Ready };
                c.shelves = Some(shelves);
                true
            }
            Landing::Denied | Landing::Missing => {
                c.status = CollectionStatus::Unavailable;
                c.more = false;
                true
            }
            Landing::Transport => {
                self.retry_cd = RETRY_FRAMES;
                if c.items.is_empty() { c.status = CollectionStatus::Failed; }
                true
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn generation(&self) -> u32 { self.generation }

    #[cfg(test)]
    pub(crate) fn install_shelves_for_test(&mut self, shelves: Vec<GenreShelf>) {
        let Some(c) = self.current.as_mut() else { return };
        c.shelves = Some(shelves);
        c.more = false;
        c.status = CollectionStatus::Ready;
    }

    #[cfg(test)]
    pub(crate) fn install_for_test(&mut self, items: Vec<CatalogMovie>, status: CollectionStatus) {
        let Some(c) = self.current.as_mut() else { return };
        c.title = if c.id.name.is_empty() { "Collection".into() } else { c.id.name.clone() };
        c.summary = "A collection summary long enough for screen layout tests.".into();
        c.child_count = items.len();
        c.total = items.len();
        c.offset = items.len();
        c.items = items;
        c.header_ready = true;
        c.more = false;
        c.status = status;
    }

    #[cfg(test)]
    pub(crate) fn edit_for_test(&mut self, edit: impl FnOnce(&mut Collection)) {
        if let Some(c) = self.current.as_mut() { edit(c); }
    }

    #[cfg(test)]
    pub(crate) fn take_landing_for_test(&mut self, adapter: &CollectionAdapter) -> bool {
        let Some(mail) = adapter.fetch.take() else { return false };
        mail.gen == self.generation && self.apply(mail.what)
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
enum Job {
    Header { rk: String },
    Children { rk: String, start: usize },
    /// One page of a reserved listing — Favorites, a library view, a genre or a studio.
    Listing { rk: String, start: usize },
    /// The Géneros listing's shelves: every genre with the first page of its items (#545).
    GenreShelves { rk: String },
}

/// A collection row's header fields, as the metadata read returns them.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Header {
    title: String,
    thumb: String,
    summary: String,
    child_count: usize,
    #[serde(default)]
    order: Option<CollectionOrder>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum Landing {
    /// The collection's header.
    Header { rk: Option<String>, head: Header },
    /// `got` is the server rows this page consumed; `items` only the listable ones among them.
    Page { start: usize, got: usize, items: Vec<CatalogMovie>, total: usize },
    /// One row per genre for the Géneros listing.
    GenreShelves(Vec<GenreShelf>),
    Denied,
    Missing,
    Transport,
}

/// A BoxSet open's worker: the header is the box set's own item (`/Items/{id}`), and its members
/// are `/Items?ParentId={id}`. A page of members re-uses the browse row mapping
/// (`movie_from_dto`), so the grid draws them exactly as browse would.
fn run_job_jellyfin(
    jc: &'static crate::jellyfin::JfClient,
    sid: ServerId,
    job: Job,
) -> Landing {
    let run = || -> Result<Landing, Landing> {
        Ok(match job {
            Job::Header { rk } => {
                let dto = jc.item_detail(&rk).ok_or(Landing::Transport)?;
                Landing::Header { rk: None, head: boxset_header(&dto) }
            }
            Job::Children { rk, start } => {
                let page = jc
                    .collection_children(&rk, start as i64, PAGE_SIZE as i64)
                    .ok_or(Landing::Transport)?;
                let total = page.total.max(0) as usize;
                let got = page.items.len();
                let items = page
                    .items
                    .iter()
                    .filter_map(|it| crate::jellyfin::movie_from_dto(it, sid, 0))
                    .collect();
                Landing::Page { start, got, items, total }
            }
            Job::GenreShelves { rk } => {
                let id = CollectionRef { sid, rk, sec: 0, tag: 0, name: String::new() };
                let Some(Listing::View(_, kind)) = id.listing() else { return Err(Landing::Missing) };
                let types = Listing::item_types(kind);
                let genres = jc
                    .library_view_page(LibView::Genres, types, 0, GENRE_SHELF_GENRES)
                    .ok_or(Landing::Transport)?;
                let mut shelves = Vec::new();
                for g in &genres.items {
                    if !matches!(g.kind.as_str(), "Genre" | "MusicGenre") { continue; }
                    let page = jc
                        .genre_items(&g.id, types, 0, GENRE_SHELF_ITEMS)
                        .ok_or(Landing::Transport)?;
                    let items: Vec<CatalogMovie> = page
                        .items
                        .iter()
                        .filter_map(|it| crate::jellyfin::movie_from_dto(it, sid, 0))
                        .collect();
                    if items.is_empty() { continue; }
                    shelves.push(GenreShelf {
                        id: g.id.clone(),
                        name: g.name.clone(),
                        total: page.total.max(0) as usize,
                        items,
                    });
                }
                Landing::GenreShelves(shelves)
            }
            Job::Listing { rk, start } => {
                let id = CollectionRef { sid, rk, sec: 0, tag: 0, name: String::new() };
                let listing = id.listing().ok_or(Landing::Missing)?;
                let (s, n) = (start as i64, PAGE_SIZE as i64);
                let page = match &listing {
                    Listing::Favorites => jc.favorites_page(s, n),
                    Listing::View(view, kind) => jc.library_view_page(*view, Listing::item_types(*kind), s, n),
                    Listing::Genre(genre, kind) => jc.genre_items(genre, Listing::item_types(*kind), s, n),
                    Listing::Studio(studio, kind) => jc.studio_items(studio, Listing::item_types(*kind), s, n),
                    Listing::Tag(tag, kind) => jc.tag_items(tag, Listing::item_types(*kind), s, n),
                }.ok_or(Landing::Transport)?;
                let total = page.total.max(0) as usize;
                let got = page.items.len();
                let items = page
                    .items
                    .iter()
                    .filter_map(|it| listing_row(it, sid, &listing))
                    .collect();
                Landing::Page { start, got, items, total }
            }
        })
    };
    run().unwrap_or_else(|failed| failed)
}

/// One row of a listing page. Genres and studios are not playable items: they become tiles whose
/// id is the reserved `@genre/…`/`@studio/…` listing they open, so activating one opens its grid
/// rather than a detail page. Box sets keep their own id and open as a collection.
fn listing_row(it: &crate::jellyfin::BaseItemDto, sid: ServerId, listing: &Listing) -> Option<CatalogMovie> {
    let kind = match listing {
        Listing::View(_, kind) => Some(*kind),
        _ => None,
    };
    match (it.kind.as_str(), kind) {
        ("Genre", Some(kind)) | ("MusicGenre", Some(kind)) => Some(tag_tile(it, sid, "genre", kind)),
        ("Studio", Some(kind)) => Some(tag_tile(it, sid, "studio", kind)),
        ("BoxSet", _) => crate::jellyfin::boxset_from_dto(it, sid),
        _ => crate::jellyfin::movie_from_dto(it, sid, 0),
    }
}

fn tag_tile(it: &crate::jellyfin::BaseItemDto, sid: ServerId, tag: &str, kind: crate::browse::SecKind) -> CatalogMovie {
    CatalogMovie {
        sid,
        title: it.name.clone(),
        thumb: crate::jellyfin::primary_image_path(it),
        rk: format!("@{tag}/{}/{}", it.id, kind.wire()),
        kind: crate::catalog::KIND_COLLECTION,
        ..Default::default()
    }
}

/// A BoxSet's header fields from its own item DTO — the same Name/art/ChildCount the browse card
/// was built from, so the collection page's title and art match the tile that opened it. A box
/// set states no member order, so `order` is never guessed.
fn boxset_header(dto: &crate::jellyfin::BaseItemDto) -> Header {
    let m = crate::jellyfin::boxset_from_dto(dto, crate::jellyfin::SERVER_ID).unwrap_or_default();
    Header {
        title: if m.title.is_empty() { dto.name.clone() } else { m.title },
        thumb: m.thumb,
        summary: m.summary,
        child_count: m.child_count.max(0) as usize,
        order: None,
    }
}

#[cfg(test)]
fn header(title: &str, child_count: usize) -> Header {
    Header { title: title.into(), thumb: String::new(), summary: String::new(), child_count, order: None }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Mail { gen: u32, what: Landing }

pub(crate) fn validate_record(slot: u32, value: &serde_json::Value) -> Result<(), &'static str> {
    if slot != 0 { return Err("invalid collection slot"); }
    let mail: Mail = serde_json::from_value(value.clone()).map_err(|_| "invalid collection reply")?;
    if mail.gen == 0 { return Err("invalid collection reply generation"); }
    if serde_json::to_value(&mail).ok().as_ref() != Some(value) { return Err("noncanonical collection reply"); }
    Ok(())
}

#[derive(Default)]
pub(crate) struct CollectionAdapter { fetch: crate::stores::Fetch<Mail> }

impl CollectionAdapter {
    fn land(&self, generation: u32, what: Landing) {
        self.fetch.post(Mail { gen: generation, what }, |old| old.gen < generation);
    }

    #[cfg(test)]
    pub(crate) fn land_status_for_test(&self, generation: u32, status: CollectionStatus) {
        let what = match status {
            CollectionStatus::Empty => Landing::Page { start: 0, got: 0, items: Vec::new(), total: 0 },
            CollectionStatus::Unavailable => Landing::Denied,
            CollectionStatus::Failed => Landing::Transport,
            _ => Landing::Missing,
        };
        self.land(generation, what);
    }

    #[cfg(test)]
    pub(crate) fn land_missing_for_test(&self, generation: u32) {
        self.land(generation, Landing::Missing);
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::collection::CollectionCmd;

    fn set_target(rk: &str, name: &str) -> CollectionTarget {
        CollectionTarget { id: CollectionRef::by_rk(ServerId::UNSET, rk, 1, name), want: PAGE_SIZE }
    }

    /// **The Géneros listing is one job that builds every shelf** (#545): opening the Genres view
    /// asks for `Job::GenreShelves` instead of a grid page, and the landing fills `shelves` and
    /// turns the page Ready.
    #[test]
    fn the_genres_listing_asks_for_shelves_and_lands_them_ready() {
        let adapter = Arc::new(CollectionAdapter::default());
        let mut state = CollectionState::default();
        let id = CollectionRef::view(ServerId::UNSET, crate::browse::SecKind::Movie, LibView::Genres);
        assert!(matches!(id.listing(), Some(Listing::View(LibView::Genres, _))));
        state.run(&adapter, CollectionCmd::Open { target: CollectionTarget { id, want: PAGE_SIZE } });
        assert!(matches!(state.job(), Some(Job::GenreShelves { .. })),
            "a Genres listing asks for shelves, not for one page of genre tiles");
        let generation = state.generation();
        let shelves = vec![
            GenreShelf { id: "g1".into(), name: "Acción".into(),
                items: vec![CatalogMovie { rk: "m1".into(), ..Default::default() }], total: 1 },
            GenreShelf { id: "g2".into(), name: "Comedia".into(),
                items: vec![CatalogMovie { rk: "m2".into(), ..Default::default() }], total: 1 },
        ];
        adapter.land(generation, Landing::GenreShelves(shelves));
        assert!(state.take_landing_for_test(&adapter));
        let c = state.view().current().unwrap();
        assert_eq!(c.status, CollectionStatus::Ready);
        assert_eq!(c.shelves.as_ref().map(|s| s.len()), Some(2));
        assert_eq!(c.shelves.as_ref().unwrap()[0].name, "Acción");
        assert!(state.job().is_none(), "shelves are fetched once, not paged");
    }

    #[test]
    fn paging_asks_for_the_next_page_only_when_the_grid_wants_more() {
        let adapter = Arc::new(CollectionAdapter::default());
        let mut state = CollectionState::default();
        let target = set_target("50001", "Set");
        state.run(&adapter, CollectionCmd::Open { target: target.clone() });
        assert!(matches!(state.job(), Some(Job::Header { .. })));
        let generation = state.generation();
        adapter.land(generation, Landing::Header { rk: None, head: header("Set", 130) });
        assert!(state.take_landing_for_test(&adapter));
        assert!(matches!(state.job(), Some(Job::Children { start: 0, .. })));
        let page = (0..PAGE_SIZE).map(|i| CatalogMovie { rk: i.to_string(), ..Default::default() }).collect();
        adapter.land(generation, Landing::Page { start: 0, got: PAGE_SIZE, items: page, total: 130 });
        assert!(state.take_landing_for_test(&adapter));
        let c = state.view().current().unwrap();
        assert_eq!((c.items.len(), c.more, c.status), (PAGE_SIZE, true, CollectionStatus::Ready));
        assert!(state.job().is_none(), "the grid has not asked for more yet");

        let mut more = target;
        more.want = 2 * PAGE_SIZE;
        assert!(state.run(&adapter, CollectionCmd::Open { target: more }),
            "a larger want on the same identity is a change, not a reopen");
        assert_eq!(state.generation(), generation, "paging does not supersede the collection");
        assert!(matches!(state.job(), Some(Job::Children { start, .. }) if start == PAGE_SIZE));
        adapter.land(generation, Landing::Page { start: 0, got: 0, items: Vec::new(), total: 130 });
        assert!(!state.take_landing_for_test(&adapter), "a page for the wrong offset is dropped");
    }

    /// Regression: paging used `items.len()` as the next server offset, so a page whose rows were
    /// not all listable re-requested rows it had already consumed and appended them twice. The
    /// offset is the server's, not the grid's.
    #[test]
    fn a_page_with_unlisted_rows_advances_by_the_rows_the_server_sent() {
        let adapter = Arc::new(CollectionAdapter::default());
        let mut state = CollectionState::default();
        state.run(&adapter, CollectionCmd::Open { target: set_target("50001", "Set") });
        let generation = state.generation();
        adapter.land(generation, Landing::Header { rk: None, head: header("Set", 130) });
        assert!(state.take_landing_for_test(&adapter));
        let listed = (0..PAGE_SIZE - 5).map(|i| CatalogMovie { rk: i.to_string(), ..Default::default() }).collect();
        adapter.land(generation, Landing::Page { start: 0, got: PAGE_SIZE, items: listed, total: 130 });
        assert!(state.take_landing_for_test(&adapter));
        state.run(&adapter, CollectionCmd::Open { target: CollectionTarget {
            want: 2 * PAGE_SIZE, ..set_target("50001", "Set") } });
        assert!(matches!(state.job(), Some(Job::Children { start, .. }) if start == PAGE_SIZE),
            "the next page starts after every row the server sent, listed or not");

        // A collection whose every row is unlisted ends Empty rather than paging forever.
        let mut state = CollectionState::default();
        state.run(&adapter, CollectionCmd::Open { target: set_target("50002", "Clips") });
        let generation = state.generation();
        adapter.land(generation, Landing::Header { rk: None, head: header("Clips", 3) });
        assert!(state.take_landing_for_test(&adapter));
        adapter.land(generation, Landing::Page { start: 0, got: 3, items: Vec::new(), total: 3 });
        assert!(state.take_landing_for_test(&adapter));
        let c = state.view().current().unwrap();
        assert_eq!((c.status, c.more), (CollectionStatus::Empty, false));
        assert!(state.job().is_none());
    }

    /// The identity rule moved here with [`CollectionRef`]: two item ids compare as ids, a tag
    /// identity compares server, section and non-zero tag, and the two spaces never mix.
    #[test]
    fn collection_identity_never_compares_a_tag_with_an_item_id() {
        let sid = ServerId::from_raw(2);
        let at = |rk: &str, tag| CollectionRef { sid, rk: rk.into(), sec: 4, tag, name: "A".into() };
        assert!(at("50077", 77).same_collection(&at("50077", 99)),
            "two resolved identities compare their item id");
        assert!(!at("50077", 77).same_collection(&at("50078", 77)),
            "different non-empty item ids do not fall through to tag identity");
        assert!(at("", 77).same_collection(&at("", 77)),
            "tag-only identities compare server, section and non-zero tag");
        assert!(at("50077", 77).same_collection(&at("", 77)),
            "a resolved identity still matches the tag route it was resolved from");
        assert!(!at("", 0).same_collection(&at("", 0)), "zero is not a tag identity");
        assert!(!at("50077", 0).same_collection(&at("", 50077)),
            "an item id is never compared to a numeric tag id");
        assert!(!at("50077", 0).same_collection(&CollectionRef { sid: ServerId::from_raw(5), ..at("50077", 0) }),
            "another server's collection is another collection");
        assert!(at("", 0).is_identityless() && !at("", 7).is_identityless() && !at("1", 0).is_identityless());
    }

    #[test]
    fn a_local_watched_edit_flips_the_member_in_place() {
        let adapter = Arc::new(CollectionAdapter::default());
        let mut state = CollectionState::default();
        state.run(&adapter, CollectionCmd::Open { target: set_target("50001", "Set") });
        state.install_for_test(vec![CatalogMovie { rk: "a".into(), unwatched: true, ..Default::default() }],
            CollectionStatus::Ready);
        assert!(!state.run(&adapter, CollectionCmd::EditLocal { sid: ServerId::UNSET,
            rk: "b".into(), edit: crate::catalog::LocalEdit::Watched(true) }), "an item not on the page changes nothing");
        assert!(state.run(&adapter, CollectionCmd::EditLocal { sid: ServerId::UNSET,
            rk: "a".into(), edit: crate::catalog::LocalEdit::Watched(true) }));
        let item = &state.view().current().unwrap().items[0];
        assert!(item.watched && !item.unwatched);
    }
}

#[cfg(test)]
mod library_view_tests {
    use super::*;
    use crate::browse::SecKind;

    #[test]
    fn a_view_id_round_trips_through_its_reserved_rk() {
        for kind in [SecKind::Movie, SecKind::Show] {
            for view in LibView::tabs(kind).iter().copied().filter(|v| *v != LibView::Main) {
                let id = CollectionRef::view(crate::jellyfin::SERVER_ID, kind, view);
                assert!(id.is_listing());
                assert!(!id.is_favorites());
                assert_eq!(id.listing(), Some(Listing::View(view, kind)));
                assert_eq!(id.library_view(), Some((kind, view)));
                assert_eq!(LibView::from_id(view.id()), Some(view));
            }
        }
    }

    #[test]
    fn genre_and_studio_listings_sit_under_their_tabs() {
        let genre = CollectionRef { sid: crate::jellyfin::SERVER_ID, rk: "@genre/abc/movie".into(),
            sec: 0, tag: 0, name: "Acción".into() };
        assert_eq!(genre.listing(), Some(Listing::Genre("abc".into(), SecKind::Movie)));
        assert_eq!(genre.library_view(), Some((SecKind::Movie, LibView::Genres)));
        let studio = CollectionRef { rk: "@studio/xyz/show".into(), ..genre.clone() };
        assert_eq!(studio.library_view(), Some((SecKind::Show, LibView::Studios)));
        let favorites = CollectionRef::favorites(crate::jellyfin::SERVER_ID, "Favoritos");
        assert_eq!(favorites.listing(), Some(Listing::Favorites));
        assert_eq!(favorites.library_view(), None, "the global Favorites page keeps the global row");
        let boxset = CollectionRef::by_rk(crate::jellyfin::SERVER_ID, "boxset", 0, "Saga");
        assert!(!boxset.is_listing());
        assert_eq!(boxset.listing(), None);
        let broken = CollectionRef { rk: "@view/main/movie".into(), ..genre };
        assert_eq!(broken.listing(), None, "Main is the Library route, never a listing");
    }

    #[test]
    fn movies_and_shows_wear_the_jellyfin_tv_tabs() {
        let _serial = crate::testlock::serial();
        crate::route::restore_collections(true);
        assert_eq!(LibView::tabs(SecKind::Movie), &[LibView::Main, LibView::Suggestions,
            LibView::Favorites, LibView::Collections, LibView::Genres]);
        assert_eq!(LibView::tabs(SecKind::Show), &[LibView::Main, LibView::Suggestions,
            LibView::Upcoming, LibView::Favorites, LibView::Genres, LibView::Episodes]);
        // Turning Colecciones off drops only that tab from the Movies row; the rest keep order
        // and the Shows row (which never carried it) is untouched (#545).
        crate::route::restore_collections(false);
        assert_eq!(LibView::tabs(SecKind::Movie), &[LibView::Main, LibView::Suggestions,
            LibView::Favorites, LibView::Genres]);
        assert_eq!(LibView::tabs(SecKind::Show), &[LibView::Main, LibView::Suggestions,
            LibView::Upcoming, LibView::Favorites, LibView::Genres, LibView::Episodes]);
        crate::route::restore_collections(true);
    }
}
