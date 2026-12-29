//! **The Géneros listing as shelves** (owner, #545: "un género en letra + fila horizontal de
//! películas/series de ese género, scroll horizontal con Magic Remote, estilo Jellyfin"): one
//! horizontal row per genre, its name as the heading, the row scrolling sideways with the focus.
//!
//! The store owns the shelves ([`crate::collection::GenreShelf`]): one job fetches every genre
//! (`/Genres`) and the first page of its items (`GenreIds`). This screen owns presentation: the
//! vertical document of shelves and one [`CardRow`] of horizontal motion per shelf.

use crate::catalog::CatalogMovie;
use crate::collection::{Collection, CollectionRef, CollectionStatus, CollectionTarget, PAGE_SIZE};
use crate::stores::collection::CollectionCmd;
use crate::ui::card_row::{self, CardRow, RowStyle};
use crate::ui::linked_heading::LinkedHeading;
use crate::ui::consts::{CARD_DY, GRID_TOP_Y, K_SCROLL, MARGIN_X, MARGIN_Y, SCR_H, SCR_W, TITLE_DY, UNDER_LABEL_AIR};
use crate::ui::machine::{Canon, Cx, Edge, Effects, EntryId, GroupId, Handled, InputEvent, InputKind, Key, Leave, LogicalState, Machine, Tick};
use crate::ui::present::Provenance;
use crate::ui::screen::{Activate, At, AxisMask, Dir, DrawFrame, EdgeRule, ElemKind, FocusSource, Focusable, GroupKind, GroupSpec, HitSource, Hover, Link, Placed, RenderStrategy, Screen, ScreenEvent, Seat, Step, Stop};
use crate::ui::widgets::{Art, PageGround, StatusOverlay};
use crate::ui::{Env, Rect, Spring};

use super::registry::{collection_status_overlay as status_overlay, AppFx, CollectionLike, ContentArg, ContentLike, ContentReq, LibraryReq, PageMemory};

/// The engine element of a tile: the flat position across the shelves, above the grid's own
/// card range (0x1000) and below the chrome keys.
const ELEM_BASE: u32 = 0x0001_0000;
/// The engine element of a shelf's heading: the genre's name is a LINK to its complete listing
/// (owner, 2026-12-16: "al pinchar en la palabra del genero tiene que filtrar por todas las
/// peliculas de animacion"). Allocated above the cards' range so the two never collide.
const HEADING_ELEM_BASE: u32 = 0x0002_0000;
const RETRY_ELEM: u32 = 1;

fn heading_elem(k: usize) -> u32 {
    HEADING_ELEM_BASE + k as u32
}

fn heading_of(elem: u32) -> Option<usize> {
    elem.checked_sub(HEADING_ELEM_BASE).map(|k| k as usize)
}

/// One shelf's linked heading: the genre name in the heading rung with the member count, a bare
/// heading at rest and the shared linked control face when focused.
fn heading(shelf: &crate::collection::GenreShelf) -> LinkedHeading<'_> {
    LinkedHeading::heading(&shelf.name, "")
        .bounded(SCR_W - 2.0 * MARGIN_X)
        .total(shelf.total)
}
const STRIP: GroupId = crate::ui::containers::tabs::STRIP;

/// Heading cap top → card top, the shared shelf pitch (`TITLE_DY + CARD_DY`, 60).
const SHELF_LABEL_H: f32 = TITLE_DY + CARD_DY;
/// One poster shelf's row style: the Home shelf's 300x450 portrait poster with its title band.
const STYLE: RowStyle = RowStyle::HOME;
/// The row's vertical pitch: heading, cards, the always-reserved label block, and the air between
/// two shelves.
fn shelf_pitch() -> f32 {
    SHELF_LABEL_H + STYLE.h + card_row::under_band(1.0) + UNDER_LABEL_AIR
}

fn shelf_group(k: usize) -> GroupId {
    GroupId(100 + k as u32)
}

fn shelf_of_group(g: GroupId) -> Option<usize> {
    let n = g.0.checked_sub(100)?;
    Some(n as usize)
}

fn elem_of(base: u32, index: usize) -> u32 {
    base + index as u32
}

pub(crate) struct GenreShelvesScreen {
    entry: EntryId,
    id: CollectionRef,
    teardown_closed: bool,
    scroll: Spring,
    scroll_target: f32,
    ground: PageGround,
    ground_seeded: bool,
    /// One horizontal motion state per genre shelf (scroll, pop, band) — the shared [`CardRow`].
    rows: Vec<CardRow>,
    /// Derived, not logical state: per shelf, its items' flat element bases; the flattened item
    /// list the focus helpers index.
    bases: Vec<u32>,
    flat: Vec<(usize, usize)>,
    /// `(shelves, total items)` the last sync saw — the re-sync trigger.
    synced: Option<(usize, usize)>,
    links_c: Vec<Link>,
}

impl LogicalState for GenreShelvesScreen {
    fn write(&self, c: &mut Canon) {
        c.u32(self.entry.0).u32(self.id.sid.raw() as u32).str(&self.id.rk)
            .u64(self.id.sec as u64).u64(self.id.tag as u64).str(&self.id.name)
            .bool(self.teardown_closed);
    }
    fn probe(&self, out: &mut String) {
        out.push_str(&format!("genre_shelves sid={} rk={}", self.id.sid.raw(), self.id.rk));
    }
}

impl GenreShelvesScreen {
    pub(crate) fn new(entry: EntryId, id: CollectionRef) -> Self {
        Self {
            entry,
            id,
            teardown_closed: false,
            scroll: Spring::default(),
            scroll_target: 0.0,
            ground: PageGround::new(),
            ground_seeded: false,
            rows: Vec::new(),
            bases: Vec::new(),
            flat: Vec::new(),
            synced: None,
            links_c: Vec::new(),
        }
    }

    fn collection<'a, H: CollectionLike>(&self, cx: &Cx<'a, H>) -> Option<&'a Collection> {
        H::collection(cx).current().filter(|c| c.id.same_collection(&self.id))
    }

    fn shelves<'a>(&self, collection: &'a Collection) -> &'a [crate::collection::GenreShelf] {
        collection.shelves.as_deref().unwrap_or(&[])
    }

    fn sync(&mut self, collection: &Collection) {
        let shelves = self.shelves(collection);
        let total: usize = shelves.iter().map(|s| s.items.len()).sum();
        self.synced = Some((shelves.len(), total));
        self.rows.resize_with(shelves.len(), CardRow::new);
        self.bases.clear();
        self.flat.clear();
        self.links_c.clear();
        let mut next = 0usize;
        for (k, shelf) in shelves.iter().enumerate() {
            self.bases.push(ELEM_BASE + next as u32);
            for i in 0..shelf.items.len() {
                self.flat.push((k, i));
                next += 1;
            }
        }
        for k in 0..shelves.len() {
            self.links_c.push(Link { from: shelf_group(k), dir: Dir::Up, to: STRIP });
        }
        if !shelves.is_empty() {
            self.links_c.push(Link { from: STRIP, dir: Dir::Down, to: shelf_group(0) });
        }
    }

    /// The `(shelf, column)` a flat element names, when it is one of this page's tiles.
    fn locate(&self, collection: &Collection, elem: u32) -> Option<(usize, usize)> {
        let shelves = self.shelves(collection);
        let mut base = ELEM_BASE;
        for (k, shelf) in shelves.iter().enumerate() {
            let n = shelf.items.len() as u32;
            if elem >= base && elem < base + n {
                return Some((k, (elem - base) as usize));
            }
            base += n;
        }
        None
    }

    fn elem_at(&self, collection: &Collection, k: usize, i: usize) -> Option<u32> {
        let shelf = self.shelves(collection).get(k)?;
        (i < shelf.items.len()).then(|| elem_of(self.bases.get(k).copied().unwrap_or(ELEM_BASE), i))
    }

    fn item_at<'a>(&self, collection: &'a Collection, elem: u32) -> Option<&'a CatalogMovie> {
        let (k, i) = self.locate(collection, elem)?;
        self.shelves(collection).get(k)?.items.get(i)
    }

    /// The focused position: `(shelf, slot)` where slot 0 is the shelf's linked heading and
    /// slots 1..=n are its cards.
    fn located(&self, collection: &Collection, elem: u32) -> Option<(usize, usize)> {
        if let Some(k) = heading_of(elem) {
            return (k < self.shelves(collection).len()).then_some((k, 0));
        }
        self.locate(collection, elem).map(|(k, i)| (k, i + 1))
    }

    fn elem_in(&self, collection: &Collection, k: usize, slot: usize) -> Option<u32> {
        if slot == 0 {
            return (k < self.shelves(collection).len()).then(|| heading_elem(k));
        }
        self.elem_at(collection, k, slot - 1)
    }

    /// The collection link a heading opens: the genre's complete listing (`@genre/<id>/<kind>`),
    /// the same grid the old genre card opened — every item the server has, not just this row.
    fn genre_ref(&self, shelf: &crate::collection::GenreShelf) -> Option<CollectionRef> {
        let crate::collection::Listing::View(_, kind) = self.id.listing()? else { return None };
        Some(CollectionRef {
            sid: self.id.sid,
            rk: format!("@genre/{}/{}", shelf.id, kind.wire()),
            sec: 0,
            tag: 0,
            name: shelf.name.clone(),
        })
    }

    /// Open shelf `k`'s complete listing.
    fn open_genre<H: ContentLike + CollectionLike>(&self, k: usize, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        let id = self.collection(cx).and_then(|c| self.shelves(c).get(k)).and_then(|s| self.genre_ref(s));
        if let Some(id) = id {
            fx.push(crate::ui::machine::Fx::App(AppFx::Content(ContentReq::Push(ContentArg::Collection(id)))));
        }
    }

    fn row_cards_y(k: usize, scroll: f32) -> f32 {
        GRID_TOP_Y + k as f32 * shelf_pitch() - scroll
    }

    /// The document's foot, down to the last shelf's label band plus its bottom air.
    fn max_scroll(n: usize) -> f32 {
        if n == 0 {
            return 0.0;
        }
        let bottom = GRID_TOP_Y + n as f32 * shelf_pitch() - UNDER_LABEL_AIR;
        (bottom - SCR_H + MARGIN_Y).max(0.0)
    }

    /// Putting shelf `k`'s heading on the first shelf's own top (`GRID_TOP_Y`, under the bar)
    /// reveals that shelf; the vertical scroll never runs past the document foot.
    fn scroll_for(collection: &Collection, k: usize) -> f32 {
        let n = collection.shelves.as_ref().map_or(0, |s| s.len());
        if n == 0 {
            return 0.0;
        }
        (k as f32 * shelf_pitch()).min(Self::max_scroll(n))
    }

    fn tick<H: ContentLike + CollectionLike>(&mut self, t: Tick, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        let Some(collection) = self.collection(cx) else { return };
        let key = (collection.shelves.as_ref().map_or(0, |s| s.len()), collection.shelves.as_ref().map_or(0, |s| s.iter().map(|x| x.items.len()).sum::<usize>()));
        if self.synced != Some(key) {
            self.sync(collection);
        }
        let focus = cx.focus.current.filter(|key| key.entry == self.entry).and_then(|key| self.located(collection, key.elem));
        if let Some((k, _)) = focus {
            self.scroll_target = Self::scroll_for(collection, k);
        } else if focus.is_none() {
            // Keep the seat on a shelf when focus sits on a chrome/retry stop: the first one.
            self.scroll_target = 0.0;
        }
        let shelves = collection.shelves.as_ref().map(|s| s.as_slice()).unwrap_or(&[]);
        for k in 0..self.rows.len().min(shelves.len()) {
            let n = shelves[k].items.len();
            let col = focus.and_then(|(fk, slot)| if fk == k { slot.checked_sub(1) } else { None });
            self.rows[k].update(n, col, &STYLE, t.dt());
        }
        self.scroll.step(self.scroll_target, K_SCROLL, t.dt());
        let focused = focus.and_then(|(k, slot)| (slot >= 1).then(|| shelves.get(k)?.items.get(slot - 1)).flatten());
        let first = shelves.first().and_then(|s| s.items.first());
        let target = PageGround::page_target(focused.or(first));
        if self.ground_seeded {
            self.ground.key_target(target, t.dt());
        } else {
            self.ground.jump_target(target);
            self.ground_seeded = true;
        }
        let _ = fx;
    }

    fn request_store<H: ContentLike + CollectionLike>(&mut self, want: usize, fx: &mut Effects<'_, H>) {
        fx.push(crate::ui::machine::Fx::App(AppFx::Store(
            crate::stores::StoreId::Collection,
            crate::stores::StoreCmd::Collection(CollectionCmd::Open {
                target: CollectionTarget { id: self.id.clone(), want },
            }),
        )));
    }

    fn activate_strip<H: ContentLike + CollectionLike>(&self, elem: u32, fx: &mut Effects<'_, H>) -> Handled {
        if elem == crate::screens::registry::CHROME_SETTINGS_ELEM {
            fx.push(crate::ui::machine::Fx::App(AppFx::Loop(crate::screens::registry::LoopReq::AccountSettings)));
            return Handled::Yes;
        }
        let library = self.id.library_view();
        let req = match elem.checked_sub(crate::ui::dispatch::STRIP_BASE) {
            _ if elem == crate::ui::dispatch::LIBRARY_BACK_KEY => {
                library.map(|(kind, _)| LibraryReq::BackToHome { kind })
            }
            _ if crate::collection::LibView::from_strip_key(elem).is_some() => library
                .zip(crate::collection::LibView::from_strip_key(elem))
                .map(|((kind, _), view)| LibraryReq::View { kind, view }),
            Some(0) => Some(LibraryReq::Tab(crate::screens::registry::HomeTab::Home)),
            Some(1) => Some(LibraryReq::Tab(crate::screens::registry::HomeTab::Movies)),
            Some(2) => Some(LibraryReq::Tab(crate::screens::registry::HomeTab::Shows)),
            Some(3) => {
                crate::route::set_search_scope(None);
                Some(LibraryReq::Tab(crate::screens::registry::HomeTab::Search))
            }
            Some(4) => Some(LibraryReq::Account),
            Some(5) => Some(LibraryReq::Tab(crate::screens::registry::HomeTab::Videos)),
            Some(6) => Some(LibraryReq::Tab(crate::screens::registry::HomeTab::Favorites)),
            _ => None,
        };
        if let Some(req) = req {
            fx.push(crate::ui::machine::Fx::App(AppFx::Library(req)));
            Handled::Yes
        } else {
            Handled::No
        }
    }

    fn focused_item<'a, H: CollectionLike>(&self, focus: Option<crate::ui::machine::FocusKey<u32>>, cx: &Cx<'a, H>) -> Option<&'a CatalogMovie> {
        let collection = self.collection(cx)?;
        let key = focus.filter(|key| key.entry == self.entry)?;
        self.item_at(collection, key.elem)
    }

    fn draw_shelves<H: ContentLike + CollectionLike>(&self, f: &mut DrawFrame<'_, '_, H>, collection: &Collection) {
        let p = f.painter.alpha(f.page_alpha);
        let shelves = self.shelves(collection);
        let focus = f.focus.current.filter(|key| key.entry == self.entry);
        let focused = focus.and_then(|key| self.located(collection, key.elem));
        for (k, shelf) in shelves.iter().enumerate() {
            let y_head = GRID_TOP_Y + k as f32 * shelf_pitch() - self.scroll.pos;
            let y_cards = y_head + SHELF_LABEL_H;
            if y_head > SCR_H || y_cards + STYLE.h < 0.0 {
                continue;
            }
            let link = heading(shelf);
            let measured = link.measure(f.measure);
            let focus_t = f32::from(focused == Some((k, 0)));
            link.draw(p, MARGIN_X, y_head, focus_t, &measured, f.measure);
            let row = match self.rows.get(k) {
                Some(row) => row,
                None => continue,
            };
            let cur_col = focused.and_then(|(fk, slot)| if fk == k { slot.checked_sub(1) } else { None }).map_or(-1, |i| i as i32);
            card_row::strip(
                p,
                row,
                shelf.items.len(),
                cur_col,
                y_cards,
                (STYLE.w, STYLE.h),
                STYLE.w + STYLE.gap,
                &STYLE,
                SCR_W,
                |i| Art::Poster(shelf.items.get(i)),
                |i| shelf.items.get(i).and_then(|m| m.resume_frac()),
                |i| shelf.items.get(i).map(card_row::poster_label).unwrap_or_default(),
                |_, _, _, _| {},
                f.measure,
            );
        }
        // The headings' pointer stops, after the tiles so an overlapping heading wins z-order:
        // each genre's name is a link to its complete listing.
        for (k, shelf) in shelves.iter().enumerate() {
            let y_head = GRID_TOP_Y + k as f32 * shelf_pitch() - self.scroll.pos;
            if y_head > SCR_H || y_head + SHELF_LABEL_H < 0.0 {
                continue;
            }
            let link = heading(shelf);
            let measured = link.measure(f.measure);
            let rect = link.face_rect(MARGIN_X, y_head, 0.0, &measured);
            link.stop(
                f,
                rect,
                crate::ui::machine::FocusKey { entry: self.entry, elem: heading_elem(k) },
            );
        }
        // The pointer stops: every card of the shelves on screen, at its drawn box.
        for (k, shelf) in shelves.iter().enumerate() {
            let y_cards = GRID_TOP_Y + k as f32 * shelf_pitch() - self.scroll.pos + SHELF_LABEL_H;
            if y_cards > SCR_H || y_cards + STYLE.h < 0.0 {
                continue;
            }
            for i in 0..shelf.items.len() {
                let Some(elem) = self.elem_at(collection, k, i) else { continue };
                let base = card_row::tile_rect(i, MARGIN_X, STYLE.w + STYLE.gap,
                    self.rows.get(k).map_or(0.0, |r| r.scroll_x()), y_cards, (STYLE.w, STYLE.h));
                if base.x + base.w < 0.0 || base.x > SCR_W {
                    continue;
                }
                let s = self.rows.get(k).map_or(1.0, |r| r.scale(i));
                let rect = base.scaled(s);
                let rest = base.scaled(STYLE.focus_scale);
                f.stop(f.painter, Stop {
                    key: crate::ui::machine::FocusKey { entry: self.entry, elem },
                    rect, rest_rect: rest, clip: Rect::FULL, hover: Hover::Focus, activate: Activate::Press,
                });
            }
        }
    }
}

impl<H: ContentLike + CollectionLike> Focusable<H> for GenreShelvesScreen {
    fn groups(&self, cx: &Cx<'_, H>, out: &mut Vec<GroupSpec>) {
        let Some(collection) = self.collection(cx) else { return };
        for (k, shelf) in self.shelves(collection).iter().enumerate() {
            if shelf.items.is_empty() {
                continue;
            }
            out.push(GroupSpec {
                id: shelf_group(k),
                kind: GroupKind::Row { wrap: false },
                seat: Seat::Nearest,
                reachable: AxisMask::BOTH,
                edge: [EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Stop, EdgeRule::Stop],
                extent: Rect::new(
                    MARGIN_X,
                    GRID_TOP_Y + k as f32 * shelf_pitch() - self.scroll_target,
                    SCR_W - 2.0 * MARGIN_X,
                    SHELF_LABEL_H + STYLE.h,
                ),
                // Slot 0 is the genre's linked heading, slots 1..=n its cards.
                len: 1 + shelf.items.len(),
                elem: ElemKind::Card,
            });
        }
        if collection.status == CollectionStatus::Failed {
            let rect = status_overlay(Some(collection), cx.tick.ms, cx.measure, true)
                .action_frame_measured(cx.measure)
                .unwrap_or(Rect::new(0.0, 0.0, SCR_W, SCR_H));
            out.push(GroupSpec {
                id: GroupId(1),
                kind: GroupKind::Free,
                seat: Seat::First,
                reachable: AxisMask::BOTH,
                edge: [EdgeRule::Stop; 4],
                extent: rect,
                len: 1,
                elem: ElemKind::Bare,
            });
        }
    }

    fn group_of(&self, key: &u32, cx: &Cx<'_, H>) -> Option<GroupId> {
        let collection = self.collection(cx)?;
        if *key == RETRY_ELEM && collection.status == CollectionStatus::Failed {
            return Some(GroupId(1));
        }
        self.located(collection, *key).map(|(k, _)| shelf_group(k))
    }

    fn neighbour(&self, key: crate::ui::machine::FocusKey<u32>, dir: Dir, cx: &Cx<'_, H>) -> Step<u32> {
        let Some(collection) = self.collection(cx) else { return Step::Edge };
        let Some((k, slot)) = self.located(collection, key.elem) else { return Step::Edge };
        let shelves = self.shelves(collection);
        let len = shelves.get(k).map_or(0, |s| 1 + s.items.len());
        match dir {
            Dir::Left if slot > 0 => Step::Move(crate::ui::machine::FocusKey { entry: key.entry, elem: self.elem_in(collection, k, slot - 1).unwrap() }),
            Dir::Right if slot + 1 < len => Step::Move(crate::ui::machine::FocusKey { entry: key.entry, elem: self.elem_in(collection, k, slot + 1).unwrap() }),
            Dir::Up if k > 0 => self.vertical(collection, key, k - 1, slot, cx.measure),
            Dir::Down if k + 1 < shelves.len() => self.vertical(collection, key, k + 1, slot, cx.measure),
            _ => Step::Edge,
        }
    }

    fn place(&self, key: &u32, cx: &Cx<'_, H>, at: At) -> Option<Placed> {
        let collection = self.collection(cx)?;
        if let Some(k) = heading_of(*key) {
            let shelf = self.shelves(collection).get(k)?;
            let vertical = if at == At::Drawn { self.scroll.pos } else { self.scroll_target };
            let y_head = Self::row_cards_y(k, vertical);
            let link = heading(shelf);
            let measured = link.measure(cx.measure);
            let rect = link.face_rect(MARGIN_X, y_head, 0.0, &measured);
            return Some(Placed { rect, rest_rect: rect, clip: Rect::FULL, index: Some(0) });
        }
        match *key {
            RETRY_ELEM if collection.status == CollectionStatus::Failed => {
                let rect = status_overlay(Some(collection), cx.tick.ms, cx.measure, true)
                    .action_frame_measured(cx.measure)?;
                Some(Placed { rect, rest_rect: rect, clip: Rect::FULL, index: Some(0) })
            }
            elem => {
                let (k, i) = self.locate(collection, elem)?;
                let vertical = if at == At::Drawn { self.scroll.pos } else { self.scroll_target };
                let y = Self::row_cards_y(k, vertical) + SHELF_LABEL_H;
                let base = card_row::tile_rect(
                    i, MARGIN_X, STYLE.w + STYLE.gap,
                    self.rows.get(k).map_or(0.0, |r| r.scroll_x()), y, (STYLE.w, STYLE.h),
                );
                let s = if at == At::Drawn { self.rows.get(k).map_or(1.0, |r| r.scale(i)) } else { 1.0 };
                Some(Placed { rect: base.scaled(s), rest_rect: base.scaled(STYLE.focus_scale), clip: Rect::FULL, index: Some(i as u32) })
            }
        }
    }

    fn reconcile(&self, want: crate::ui::machine::FocusKey<u32>, cx: &Cx<'_, H>) -> crate::ui::machine::FocusKey<u32> {
        let Some(collection) = self.collection(cx) else {
            return crate::ui::machine::FocusKey { entry: self.entry, elem: ELEM_BASE };
        };
        if self.located(collection, want.elem).is_some() {
            return crate::ui::machine::FocusKey { entry: self.entry, elem: want.elem };
        }
        if want.elem == RETRY_ELEM && collection.status == CollectionStatus::Failed {
            return crate::ui::machine::FocusKey { entry: self.entry, elem: RETRY_ELEM };
        }
        if let Some(elem) = self.elem_at(collection, 0, 0) {
            return crate::ui::machine::FocusKey { entry: self.entry, elem };
        }
        if collection.status == CollectionStatus::Failed {
            return crate::ui::machine::FocusKey { entry: self.entry, elem: RETRY_ELEM };
        }
        crate::ui::machine::FocusKey { entry: self.entry, elem: ELEM_BASE }
    }

    fn seat(&self, group: GroupId, from: Placed, cx: &Cx<'_, H>) -> crate::ui::machine::FocusKey<u32> {
        let Some(collection) = self.collection(cx) else {
            return crate::ui::machine::FocusKey { entry: self.entry, elem: ELEM_BASE };
        };
        if group == GroupId(1) {
            return crate::ui::machine::FocusKey { entry: self.entry, elem: RETRY_ELEM };
        }
        let Some(k) = shelf_of_group(group) else {
            return crate::ui::machine::FocusKey { entry: self.entry, elem: self.elem_at(collection, 0, 0).unwrap_or(ELEM_BASE) };
        };
        let len = self.shelves(collection).get(k).map_or(0, |s| s.items.len());
        let i = card_row::column_near_x(
            from.rect.cx(), MARGIN_X, STYLE.w + STYLE.gap, STYLE.w,
            self.rows.get(k).map_or(0.0, |r| r.scroll_x()), len, from.index.unwrap_or(0) as usize,
        );
        crate::ui::machine::FocusKey { entry: self.entry, elem: self.elem_at(collection, k, i.min(len.saturating_sub(1))).unwrap_or(ELEM_BASE) }
    }
}

impl GenreShelvesScreen {
    fn vertical(
        &self,
        collection: &Collection,
        key: crate::ui::machine::FocusKey<u32>,
        to_k: usize,
        from_slot: usize,
        measure: &dyn crate::ui::machine::Measure,
    ) -> Step<u32> {
        let shelves = self.shelves(collection);
        let len = shelves.get(to_k).map_or(0, |s| s.items.len());
        if len == 0 {
            return Step::Edge;
        }
        let (from_k, _) = self.located(collection, key.elem).unwrap_or((0, 0));
        // Where the source tile (or the heading) is SEEN, not the index it carries: the rows
        // scroll independently.
        let src_x = if from_slot == 0 {
            let shelf = match shelves.get(from_k) {
                Some(shelf) => shelf,
                None => return Step::Edge,
            };
            let link = heading(shelf);
            let m = link.measure(measure);
            let r = link.face_rect(MARGIN_X, 0.0, 0.0, &m);
            r.cx()
        } else {
            card_row::tile_rect(
                from_slot - 1, MARGIN_X, STYLE.w + STYLE.gap,
                self.rows.get(from_k).map_or(0.0, |r| r.scroll_x()),
                0.0, (STYLE.w, STYLE.h),
            ).cx()
        };
        let i = card_row::column_near_x(
            src_x, MARGIN_X, STYLE.w + STYLE.gap, STYLE.w,
            self.rows.get(to_k).map_or(0.0, |r| r.scroll_x()), len, from_slot.saturating_sub(1),
        );
        Step::Move(crate::ui::machine::FocusKey {
            entry: key.entry,
            elem: self.elem_at(collection, to_k, i.min(len - 1)).unwrap_or(ELEM_BASE),
        })
    }
}

impl<H: ContentLike + CollectionLike> Machine<H> for GenreShelvesScreen {
    type Ev = ScreenEvent<H>;
    fn step(&mut self, ev: &Self::Ev, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        match ev {
            ScreenEvent::RestoreMemory(PageMemory::Collection(_)) => Handled::Yes,
            ScreenEvent::RestoreMemory(_) => Handled::Yes,
            ScreenEvent::Tick(t) => {
                self.tick(*t, cx, fx);
                Handled::Yes
            }
            ScreenEvent::Enter(_) | ScreenEvent::Uncover => {
                self.request_store(PAGE_SIZE, fx);
                fx.invalidate(Provenance::Nav);
                Handled::Yes
            }
            ScreenEvent::FocusMoved { .. } => {
                fx.invalidate(Provenance::Input);
                Handled::Yes
            }
            ScreenEvent::Activate(elem) if *elem == RETRY_ELEM => {
                self.request_store(PAGE_SIZE, fx);
                Handled::Yes
            }
            ScreenEvent::Activate(elem) if *elem >= crate::ui::dispatch::STRIP_BASE => {
                self.activate_strip(*elem, fx)
            }
            // The POINTER's press on a heading: a linked heading is a direct control, so its click
            // arrives here and never as the remote's `PressCommit` below.
            ScreenEvent::Activate(elem) if heading_of(*elem).is_some() => {
                self.open_genre(heading_of(*elem).unwrap_or(0), cx, fx);
                Handled::Yes
            }
            ScreenEvent::PressCommit(_) => {
                if let Some(key) = cx.focus.current.filter(|key| key.elem >= crate::ui::dispatch::STRIP_BASE) {
                    return self.activate_strip(key.elem, fx);
                }
                // A genre's heading opens its complete listing (every item of that genre).
                if let Some(k) = cx.focus.current.and_then(|key| {
                    (key.entry == self.entry).then(|| heading_of(key.elem)).flatten()
                }) {
                    self.open_genre(k, cx, fx);
                    return Handled::Yes;
                }
                if let Some(item) = self.focused_item(cx.focus.current, cx) {
                    let arg = if item.rk.starts_with('@') {
                        ContentArg::Collection(crate::collection::CollectionRef {
                            sid: item.sid, rk: item.rk.clone(), sec: 0, tag: 0, name: item.title.clone(),
                        })
                    } else if item.kind == crate::catalog::KIND_COLLECTION {
                        ContentArg::Collection(CollectionRef::by_rk(item.sid, &item.rk, 0, &item.title))
                    } else {
                        ContentArg::Detail { sid: item.sid, rk: item.rk.clone() }
                    };
                    fx.push(crate::ui::machine::Fx::App(AppFx::Content(ContentReq::Push(arg))));
                }
                Handled::Yes
            }
            ScreenEvent::PressHold(_) => {
                if self.focused_item(cx.focus.current, cx).is_some() {
                    fx.push(crate::ui::machine::Fx::App(AppFx::Content(ContentReq::ItemMenu)));
                    Handled::Yes
                } else {
                    Handled::No
                }
            }
            ScreenEvent::Input(InputEvent { kind: InputKind::Key { key: Key::Back, edge: Edge::Down, .. }, .. }) => {
                fx.push(crate::ui::machine::Fx::App(AppFx::Content(ContentReq::Back)));
                Handled::Yes
            }
            ScreenEvent::Input(InputEvent { kind: InputKind::Key { key, edge: Edge::Down, .. }, .. })
                if matches!(key, Key::Up | Key::Down | Key::Left | Key::Right) => Handled::No,
            ScreenEvent::Input(InputEvent { kind: InputKind::Click { .. }, .. }) => Handled::No,
            ScreenEvent::StoreChanged(ord, _) if *ord == crate::stores::StoreId::Collection.ord() => {
                fx.invalidate(Provenance::Input);
                Handled::Yes
            }
            ScreenEvent::WillLeave(Leave::ForGood) | ScreenEvent::Unmount => {
                if self.collection(cx).is_some() && !self.teardown_closed {
                    self.teardown_closed = true;
                    fx.push(crate::ui::machine::Fx::App(AppFx::Store(
                        crate::stores::StoreId::Collection,
                        crate::stores::StoreCmd::Collection(CollectionCmd::Close),
                    )));
                }
                Handled::Yes
            }
            _ => Handled::No,
        }
    }
}

impl<H: ContentLike + CollectionLike> Screen<H> for GenreShelvesScreen {
    fn name(&self) -> &'static str {
        super::registry::word::COLLECTION
    }
    fn state(&self) -> &dyn LogicalState {
        self
    }
    fn crumb(&self, _cx: &Cx<'_, H>) -> Option<std::borrow::Cow<'_, str>> {
        None
    }
    fn back_control(&self, _cx: &Cx<'_, H>) -> Option<Rect> {
        None
    }
    fn prepare(&mut self, _budget: &mut crate::ui::frame::Budget, _cx: &Cx<'_, H>) {}
    fn draw(&mut self, f: &mut DrawFrame<'_, '_, H>) {
        let p = f.painter.alpha(f.page_alpha);
        self.ground.draw(p, Rect::FULL);
        let collection = self.collection(f.cx);
        if let Some(collection) = collection {
            if collection.status == CollectionStatus::Ready {
                self.draw_shelves(f, collection);
            } else {
                let overlay: StatusOverlay = status_overlay(Some(collection), f.cx.tick.ms, f.measure, true)
                    .focused(f.focus.current.is_some_and(|key| key.entry == self.entry && key.elem == RETRY_ELEM));
                overlay.draw_measured(&Env::inert(), p, f.measure);
                if let Some(rect) = overlay.action_frame_measured(f.measure) {
                    f.stop(f.painter, Stop {
                        key: crate::ui::machine::FocusKey { entry: self.entry, elem: RETRY_ELEM },
                        rect, rest_rect: rect, clip: Rect::FULL, hover: Hover::Focus, activate: Activate::Direct,
                    });
                }
            }
        } else {
            status_overlay(None, f.cx.tick.ms, f.measure, true).draw_measured(&Env::inert(), p, f.measure);
        }
    }
    fn render(&self) -> RenderStrategy {
        RenderStrategy::Page
    }
    fn focus_source(&self) -> FocusSource {
        FocusSource::Engine
    }
    fn hit_source(&self) -> HitSource {
        HitSource::Engine
    }
    fn links(&self, out: &mut Vec<Link>) {
        out.extend(self.links_c.iter().copied());
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collection::GenreShelf;
    use crate::ui::fixture::FixtureMeasure;
    use crate::ui::machine::{FocusRead, Host, InputOwner, PressRead};

    struct ShelfHost;
    impl Host for ShelfHost {
        type Arg = super::super::family::SettingsPage;
        type Fx = AppFx;
        type Msg = super::super::registry::AppMsg;
        type Elem = u32;
        type Views<'a> = crate::collection::CollectionView<'a>;
        type Init = super::super::family::NoInit;
        type Memory = PageMemory;
    }
    impl CollectionLike for ShelfHost {
        fn collection<'a>(cx: &Cx<'a, Self>) -> crate::collection::CollectionView<'a> { cx.views }
    }

    fn shelf(name: &str, n: usize) -> GenreShelf {
        GenreShelf {
            id: format!("id-{name}"),
            name: name.into(),
            items: (0..n).map(|i| CatalogMovie { rk: format!("{name}-{i}"), title: format!("{name} {i}"), ..Default::default() }).collect(),
            total: n,
        }
    }

    fn seeded() -> (crate::stores::collection::CollectionStore, GenreShelvesScreen) {
        let id = CollectionRef::view(crate::registry::ServerId::UNSET, crate::browse::SecKind::Movie, crate::collection::LibView::Genres);
        let mut store = crate::stores::collection::CollectionStore::default();
        store.run(CollectionCmd::Open { target: CollectionTarget { id: id.clone(), want: PAGE_SIZE } });
        store.install_shelves_for_test(vec![shelf("Accion", 7), shelf("Comedia", 3)]);
        let mut screen = GenreShelvesScreen::new(EntryId(9), id);
        screen.sync(store.view().current().unwrap());
        (store, screen)
    }

    fn cx<'a>(view: crate::collection::CollectionView<'a>, focus: Option<crate::ui::machine::FocusKey<u32>>) -> Cx<'a, ShelfHost> {
        Cx { views: view, tick: Tick::default(), measure: &FixtureMeasure,
            press: PressRead::default(), focus: FocusRead { current: focus, ..Default::default() },
            owner: InputOwner::Entry(EntryId(9)) }
    }

    #[test]
    fn every_genre_is_a_row_group_and_both_axes_move_between_its_tiles() {
        let (store, screen) = seeded();
        let context = cx(store.view(), None);
        let mut groups = Vec::new();
        Focusable::<ShelfHost>::groups(&screen, &context, &mut groups);
        assert_eq!(groups.len(), 2, "one row group per genre");
        assert_eq!(groups[0].len, 8, "the genre heading plus its seven cards");
        assert_eq!(groups[1].len, 4, "the genre heading plus its three cards");
        assert_eq!(screen.bases, vec![ELEM_BASE, ELEM_BASE + 7]);
        let collection = store.view().current().unwrap();
        let at = |k: usize, i: usize| screen.elem_at(collection, k, i).unwrap();
        // RIGHT walks the row; LEFT from the first card reaches the genre heading, and the
        // heading is the row's left edge.
        let step = Focusable::<ShelfHost>::neighbour(&screen,
            crate::ui::machine::FocusKey { entry: EntryId(9), elem: at(0, 3) }, Dir::Right, &context);
        assert!(matches!(step, Step::Move(k) if k.elem == at(0, 4)));
        let step = Focusable::<ShelfHost>::neighbour(&screen,
            crate::ui::machine::FocusKey { entry: EntryId(9), elem: at(0, 0) }, Dir::Left, &context);
        assert!(matches!(step, Step::Move(k) if k.elem == heading_elem(0)),
            "LEFT from the first card reaches the genre's linked heading");
        let step = Focusable::<ShelfHost>::neighbour(&screen,
            crate::ui::machine::FocusKey { entry: EntryId(9), elem: heading_elem(0) }, Dir::Left, &context);
        assert!(matches!(step, Step::Edge));
        // DOWN lands on the next genre's row, clamping to its shorter length.
        let step = Focusable::<ShelfHost>::neighbour(&screen,
            crate::ui::machine::FocusKey { entry: EntryId(9), elem: at(0, 6) }, Dir::Down, &context);
        assert!(matches!(step, Step::Move(k) if k.elem == at(1, 2)));
        let step = Focusable::<ShelfHost>::neighbour(&screen,
            crate::ui::machine::FocusKey { entry: EntryId(9), elem: at(1, 0) }, Dir::Up, &context);
        assert!(matches!(step, Step::Move(k) if k.elem == at(0, 0) || k.elem == at(0, 1) || k.elem == at(0, 2) || k.elem == at(0, 3) || k.elem == at(0, 4) || k.elem == at(0, 5) || k.elem == at(0, 6)));
    }

    /// **The genre's name is a link** (owner, 2026-12-16: "al pinchar en la palabra del genero
    /// tiene que filtrar por todas las peliculas de animacion"): the heading sits at slot 0 of
    /// its shelf group, is placed at the heading box, and pressing it pushes the genre's complete
    /// listing (`@genre/<id>/<kind>`), not the shelf's first page.
    #[test]
    fn the_genre_heading_is_a_link_to_the_genres_complete_listing() {
        let (mut store, mut screen) = seeded();
        let view = store.view();
        let collection = view.current().unwrap();
        let context = cx(view, Some(crate::ui::machine::FocusKey { entry: EntryId(9), elem: heading_elem(1) }));
        let mut groups = Vec::new();
        Focusable::<ShelfHost>::groups(&screen, &context, &mut groups);
        assert_eq!(Focusable::<ShelfHost>::group_of(&screen, &heading_elem(1), &context), Some(shelf_group(1)));
        let placed = Focusable::<ShelfHost>::place(&screen, &heading_elem(1), &context, At::Drawn)
            .expect("the heading is placed");
        assert!((placed.rest_rect.x - (MARGIN_X - crate::ui::theme::space::MD)).abs() < 0.01, "the linked heading face is padded one side rung (24) left of the margin");
        assert!(placed.rest_rect.h > 40.0 && placed.rest_rect.y < GRID_TOP_Y + shelf_pitch());
        let _ = collection;
        // Pressing it pushes the genre's listing, with the remote's OK and with the pointer's
        // click alike (issue #620: the click only lit the heading).
        for press in [ScreenEvent::PressCommit(crate::ui::machine::PressId(0)), ScreenEvent::Activate(heading_elem(1))] {
            let mut out = Vec::new();
            let mut present = crate::ui::present::Present::new();
            {
                let mut fx = Effects::new(&mut out, crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(9)), &mut present);
                Machine::<ShelfHost>::step(&mut screen, &press, &context, &mut fx);
            }
            let id = out.iter().find_map(|st| match &st.fx {
                crate::ui::machine::Fx::App(AppFx::Content(ContentReq::Push(ContentArg::Collection(id)))) => Some(id.clone()),
                _ => None,
            }).expect("pressing a genre heading opens its listing");
            assert_eq!(id.rk, "@genre/id-Comedia/movie", "the complete listing of that genre, not the shelf's page");
            assert_eq!(id.name, "Comedia");
            assert_eq!(id.sid, crate::registry::ServerId::UNSET);
        }
        store.run(CollectionCmd::Close);
    }

    /// Issue #620: a focused heading is slot 0 of its shelf and has no card of its own, so the
    /// frame that follows must not look for card -1 (it took the app down). And its annotation is
    /// the count alone, with no separators left dangling after it.
    #[test]
    fn a_focused_genre_heading_ticks_and_its_note_is_only_the_count() {
        let (store, mut screen) = seeded();
        let context = cx(store.view(), Some(crate::ui::machine::FocusKey { entry: EntryId(9), elem: heading_elem(1) }));
        let mut out = Vec::new();
        let mut present = crate::ui::present::Present::new();
        let mut fx = Effects::new(&mut out, crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(9)), &mut present);
        screen.tick(Tick::default(), &context, &mut fx);
        assert_eq!(heading(&shelf("Comedia", 3)).note(), "3");
    }

    #[test]
    fn a_tile_is_placed_under_its_genre_heading_and_publishes_a_stop() {
        let (store, screen) = seeded();
        let collection = store.view().current().unwrap();
        let elem = screen.elem_at(collection, 1, 0).unwrap();
        let context = cx(store.view(), Some(crate::ui::machine::FocusKey { entry: EntryId(9), elem }));
        let placed = Focusable::<ShelfHost>::place(&screen, &elem, &context, At::Drawn).expect("a shelf tile has a box");
        assert!((placed.rest_rect.cx() - (MARGIN_X + STYLE.w * 0.5)).abs() < 0.01, "first column starts at the margin");
        let cy = GRID_TOP_Y + shelf_pitch() + SHELF_LABEL_H + STYLE.h * 0.5;
        assert!((placed.rest_rect.cy() - cy).abs() < 0.01, "the second shelf sits one pitch below the first");
        assert!((placed.rest_rect.w - STYLE.w * STYLE.focus_scale).abs() < 0.01
            && (placed.rest_rect.h - STYLE.h * STYLE.focus_scale).abs() < 0.01);
    }

    #[test]
    fn the_genre_page_scrolls_vertically_to_the_focused_shelf_and_stops_at_the_foot() {
        let (store, _screen) = seeded();
        let collection = store.view().current().unwrap();
        assert_eq!(GenreShelvesScreen::scroll_for(collection, 0), 0.0);
        let max = GenreShelvesScreen::max_scroll(2);
        assert_eq!(GenreShelvesScreen::scroll_for(collection, 1), shelf_pitch().min(max));
        assert!(GenreShelvesScreen::scroll_for(collection, 1) <= max, "never past the document foot");
    }
}
