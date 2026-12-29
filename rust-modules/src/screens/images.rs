//! **Edit images**, the pictures the server's metadata providers already hold for the item the
//! pre-playback window is about, and the press that makes one of them the item's own (issue #369).
//!
//! A `Style::Compact` surface on the shared `ModalStack`, anchored where the menu that opened it
//! was, for `screens::identify`'s reasons: a grid you walk with the D-pad, on the panel ground,
//! over the window that describes the item.
//!
//! **The surface owns no request of its own.** It reads the store (`metadata::images`), asks for
//! the list on MOUNT (`MetadataCmd::ImagesLoad`), and reports the chosen picture
//! (`MetadataCmd::ImagesApply`). The worker, the phases and the re-fetch after a successful apply
//! are `crate::metadata`'s and `crate::jellyfin::images`'s: a screen may name neither a thread nor
//! a server (§2.1).
//!
//! **The write is the server's, and it says so.** `POST /Items/{itemId}/RemoteImages/Download`
//! requires elevation, so an ordinary viewer's account is refused, and the panel then states that
//! in one line instead of looking like a network wobble. It never claims the change landed:
//! `Applied` is set only from the server's own 2xx.
//!
//! **Every tile is somebody else's JPEG.** The pictures are NOT on this server: each one is an
//! absolute URL on the provider's host, and the grid draws the provider's own smaller copy
//! (`ThumbnailUrl`) through the ordinary poster pipeline, whose absolute-URL arm dials it
//! headerless (`jf::client::get_bytes`). That is also why the page is BOUNDED
//! (`jellyfin::images::PAGE`): the surface draws every tile it asks for, and each one is a decode
//! on a television.
//!
//! **Four image types, one tab each** (`jellyfin::images::ImageKind`): poster, logo, backdrop and
//! thumbnail. The tabs are the panel's first focus row, and the grid under them takes the shape of
//! what it shows - six 2:3 posters across, or four 16:9 pictures. The panel keeps ONE size whatever
//! the tab and the phase, so changing tab moves nothing but the pictures.

use std::borrow::Cow;

use crate::metadata::{ImagesStatus, RemoteImage};
use crate::screens::registry::{AppFx, AppLike, MetadataLike};
use crate::stores::metadata::MetadataCmd;
use crate::stores::{StoreCmd, StoreId};
use crate::ui::frame::Budget;
use crate::ui::label::Label;
use crate::ui::machine::{
    Canon, Cx, Edge, Effects, EntryId, FocusKey, Fx, GroupId, Handled, InputKind, Key,
    LogicalState, Machine, NavOp,
};
use crate::ui::screen::{
    Activate, At, AxisMask, Dir, DrawFrame, EdgeRule, ElemKind, Focusable, GroupKind, GroupSpec,
    Hover, Placed, RenderStrategy, Screen, ScreenEvent, Scrim, Seat, Step, Stop,
};
use crate::ui::{theme, Rect};

/// The type tab row's height and the air between two tabs.
const TAB_H: f32 = theme::size::BODY as f32 * 1.4;
const TAB_GAP: f32 = 12.0;
/// The lit tab's underline.
const TAB_LINE: f32 = 3.0;
/// The tabs' band: the row, its underline and the air before the grid.
const HEAD_H: f32 = TAB_H + TAB_LINE + theme::space::MD;
/// The grid's width: six 190px posters and their gaps.
const GRID_W: f32 = 6.0 * 190.0 + 5.0 * TILE_GAP;
/// The grid's window: two rows of posters, or three of landscape pictures.
const GRID_H: f32 = 720.0;
const TILE_GAP: f32 = 20.0;
/// The caption band under a tile: the provider on one line and the picture's size on the next.
const CAP_LEAD: f32 = theme::size::CAPTION as f32 * 1.25;
const CAP_H: f32 = CAP_LEAD * 2.0;
/// The panel's inset, the alert family's pad.
const PAD: f32 = theme::alert::PAD;
/// The panel's width: the grid's own, so no tile is ever short of its column.
const PANEL_W: f32 = PAD * 2.0 + GRID_W;
/// The grid's focus group, and the tabs'.
const GRID_GROUP: GroupId = GroupId(1);
/// Group 0 is where a surface is ENTERED, so it has to be the one that always exists: the grid is
/// empty until the server answers, and an entry naming a missing group falls back to the first one
/// in the model, which is the top bar behind this panel (#620: the picker opened with no focus).
const TABS_GROUP: GroupId = GroupId(0);
/// The pinned ~20px corner radius, the menu family's.
const PANEL_RAD: f32 = 20.0;
/// How far the panel rises into place, the one number the whole panel family shares.
const RISE: f32 = crate::ui::popover::Popover::RISE;
/// The status line's band, under the grid: one `LABEL` line of prose and its air.
const STATUS_LEAD: f32 = theme::size::LABEL as f32 * 1.35;
const STATUS_GAP: f32 = theme::space::SM;
/// The grid's cells. A `Grid` group's `holes` is the app's "no gaps in this lattice".
const NO_HOLES: &[(usize, usize)] = &[];

/// The fields [`ImagesScreen::write`] canonicalises, for the recorder's shape pin (§5.4). The
/// selected CELL and the phase are in it for `IdentifyScreen::SHAPE`'s reason: LEFT/RIGHT and a
/// landing move nothing else in the app, so without them a replay would grade the panel opening
/// and closing with a hole between.
pub(crate) const SHAPE: &str =
    "ImagesScreen{arg:ImagesArg{anchor:[u32;4]},rows:[{provider:str,url:str,w:i32,h:i32}],status:u32,sel:i32}";

/// What the container is asked to present: only WHERE it hangs. The subject is
/// `metadata::current()`, the item the window under it describes, exactly as the Identify list's
/// is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct ImagesArg {
    /// Bit-preserving rest rectangle of the three-dot control that opened the menu this grid
    /// replaced, so the grid appears where the menu was.
    pub(crate) anchor: [u32; 4],
}

impl LogicalState for ImagesArg {
    fn write(&self, c: &mut Canon) {
        for value in self.anchor {
            c.u32(value);
        }
    }
    fn probe(&self, out: &mut String) {
        out.push_str("images_arg");
    }
}

pub(crate) struct ImagesScreen {
    entry: EntryId,
    arg: ImagesArg,
    /// The pictures the grid was built from, the rebuild stamp.
    images: Vec<RemoteImage>,
    /// How many the server holds in total; the status line names it when it exceeds the page.
    total: i32,
    /// The phase the grid was built under; a change repaints the line.
    status: ImagesStatus,
    /// WHICH image type the grid is showing — the lit tab.
    kind: crate::jellyfin::images::ImageKind,
    /// The selected cell. The grid is the surface's own cursor, like the table's `sel`.
    sel: i32,
    /// The first grid row in the window. The grid scrolls by whole rows, so nothing is ever half
    /// drawn over the tabs or the status line.
    top: usize,
}

/// **The type tabs' elems.** They live above the grid's own index space (pictures are `0..n`), so a
/// tab press and a picture press cannot be confused.
pub(crate) const TAB_ELEM_BASE: u32 = 0x4000;
pub(crate) fn tab_elem(index: usize) -> u32 {
    TAB_ELEM_BASE + index as u32
}
impl ImagesScreen {
    pub(crate) fn new(entry: EntryId, arg: ImagesArg) -> Self {
        Self {
            entry,
            arg,
            images: Vec::new(),
            total: 0,
            status: ImagesStatus::Idle,
            kind: crate::jellyfin::images::ImageKind::Primary,
            sel: 0,
            top: 0,
        }
    }

    /// The grid's columns for the kind on screen.
    fn cols(&self) -> usize {
        if self.kind.tile_aspect().0 < self.kind.tile_aspect().1 { 6 } else { 4 }
    }

    /// One tile's picture box, in the aspect of the kind on screen.
    fn tile(&self) -> (f32, f32) {
        let cols = self.cols() as f32;
        let w = (GRID_W - (cols - 1.0) * TILE_GAP) / cols;
        let (aw, ah) = self.kind.tile_aspect();
        (w, w * ah / aw)
    }

    /// How many whole rows the grid's window shows.
    fn rows_shown(&self) -> usize {
        let pitch = self.tile().1 + CAP_H + TILE_GAP;
        (((GRID_H + TILE_GAP) / pitch) as usize).max(1)
    }

    /// Bring the selected cell's row into the window.
    fn follow(&mut self) {
        let row = self.sel.max(0) as usize / self.cols();
        self.top = self.top.min(row).max((row + 1).saturating_sub(self.rows_shown()));
    }

    /// Is this cell inside the grid's window?
    fn shown(&self, index: usize) -> bool {
        (self.top..self.top + self.rows_shown()).contains(&(index / self.cols()))
    }

    /// Whether a picture can be chosen now: a list is on screen and no download is in flight. A
    /// finished download leaves the grid live, so a viewer who changes their mind picks another.
    fn can_pick(&self) -> bool {
        matches!(self.status, ImagesStatus::Ready | ImagesStatus::Applied | ImagesStatus::ApplyFailed)
    }

    /// The pictures the store holds for THIS item, or nothing: an answer about another item is not
    /// this surface's to draw. The KIND travels with them: it is the tab that is lit.
    fn live(&self, meta: crate::metadata::MetadataView<'_>) -> Option<(Vec<RemoteImage>, i32, ImagesStatus, crate::jellyfin::images::ImageKind)> {
        let d = meta.current()?;
        let state = meta.images();
        if !state.is_about(d.sid, &d.rk) {
            return None;
        }
        Some((state.images().to_vec(), state.total(), state.status(), state.kind()))
    }

    /// Does the grid offer a "load more" as its LAST element? It does exactly while the store says
    /// there is another page. It stays while that page is out, so the cursor on it lands on the first of the
    /// new pictures instead of being thrown back to the start.
    fn has_more(&self) -> bool {
        !self.images.is_empty() && (self.images.len() as i32) < self.total
    }

    /// The grid's element count: the pictures plus the trailing "load more" tile when there is one.
    fn elem_count(&self) -> usize {
        self.images.len() + usize::from(self.has_more())
    }

    /// Is `elem` the trailing "load more" tile?
    fn is_more(&self, elem: usize) -> bool {
        self.has_more() && elem == self.images.len()
    }

    /// Materialise the store into the grid, when and only when the drawn content would differ.
    fn refresh(&mut self, meta: crate::metadata::MetadataView<'_>) -> bool {
        let (images, total, status, kind) = self.live(meta).unwrap_or_default();
        if images == self.images && total == self.total && status == self.status && kind == self.kind {
            return false;
        }
        self.images = images;
        self.total = total;
        self.status = status;
        if kind != self.kind {
            (self.sel, self.top) = (0, 0);
        }
        self.kind = kind;
        self.sel = self.sel.clamp(0, (self.elem_count() as i32 - 1).max(0));
        self.follow();
        true
    }

    /// Ask the store for the list, ONCE per mount, which is what makes re-opening the surface a
    /// fresh read and a landed answer stable.
    fn request<H: AppLike + MetadataLike>(&self, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        let Some(d) = H::metadata(cx).current() else { return };
        fx.push(Fx::App(AppFx::Store(
            StoreId::Metadata,
            StoreCmd::Metadata(MetadataCmd::ImagesLoad {
                sid: d.sid,
                rk: d.rk.clone(),
            }),
        )));
    }

    /// The line under the grid, if the phase has one to say.
    fn status_text(&self) -> Option<String> {
        match self.status {
            ImagesStatus::Idle | ImagesStatus::Loading => {
                Some(crate::i18n::msg::widgets_images_loading().to_string())
            }
            ImagesStatus::Failed => Some(crate::i18n::msg::widgets_images_failed().to_string()),
            ImagesStatus::Ready if self.images.is_empty() => {
                Some(crate::i18n::msg::widgets_images_empty().to_string())
            }
            // A bounded page is not the whole set, and the viewer is told so rather than left to
            // believe the provider only had twelve pictures.
            ImagesStatus::Ready if self.total > self.images.len() as i32 => Some(
                crate::i18n::msg::widgets_images_page(
                    self.images.len() as i64,
                    self.total as i64,
                ),
            ),
            ImagesStatus::Ready => None,
            ImagesStatus::Applying => Some(crate::i18n::msg::widgets_images_applying().to_string()),
            ImagesStatus::Applied => Some(crate::i18n::msg::widgets_images_applied().to_string()),
            ImagesStatus::ApplyFailed => {
                Some(crate::i18n::msg::widgets_images_apply_failed().to_string())
            }
        }
    }

    pub(crate) fn frame(&self) -> Rect {
        let [x, y, w, h] = self.arg.anchor.map(f32::from_bits);
        crate::ui::widgets::anchored_menu(
            Rect::new(x, y, w, h),
            PANEL_W,
            PAD + HEAD_H + GRID_H + STATUS_GAP + STATUS_LEAD + PAD,
            true,
        )
    }

    /// Where a type tab sits: the panel's head, one column per kind.
    fn tab_rect(&self, index: usize, frame: Rect) -> Rect {
        let n = crate::jellyfin::images::ImageKind::ALL.len() as f32;
        let w = (frame.w - 2.0 * PAD) / n;
        Rect::new(
            frame.x + PAD + index as f32 * w,
            frame.y + PAD,
            w - TAB_GAP,
            TAB_H,
        )
    }

    /// One cell: the poster on top and its caption band under it. ONE function for the painter,
    /// the focus model and the hit stops, so the capsule a person aims at cannot drift off the
    /// tile it lights.
    fn cell(&self, index: usize, frame: Rect) -> Option<Rect> {
        if index >= self.elem_count() {
            return None;
        }
        let (row, col) = (index / self.cols(), index % self.cols());
        let (w, h) = self.tile();
        Some(Rect::new(
            frame.x + PAD + col as f32 * (w + TILE_GAP),
            frame.y + PAD + HEAD_H + (row as f32 - self.top as f32) * (h + CAP_H + TILE_GAP),
            w,
            h + CAP_H,
        ))
    }

    /// Where the status line sits: under the grid when there is one, right under the tabs when the
    /// grid is empty.
    fn status_y(&self, frame: Rect) -> f32 {
        if self.images.is_empty() {
            frame.y + PAD + HEAD_H
        } else {
            frame.y + PAD + HEAD_H + GRID_H + STATUS_GAP
        }
    }

    fn dismiss<H: AppLike>(&self, fx: &mut Effects<'_, H>) {
        fx.push(Fx::Nav(NavOp::Dismiss(self.entry)));
    }

    /// A tab press: restart the list for that kind. Not while a download is in flight, whose
    /// verdict would then have no grid to be told in.
    fn open_tab<H: AppLike + MetadataLike>(&self, index: usize, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        if self.status == ImagesStatus::Applying {
            return;
        }
        let Some(d) = H::metadata(cx).current() else { return };
        fx.push(Fx::App(AppFx::Store(
            StoreId::Metadata,
            StoreCmd::Metadata(MetadataCmd::ImagesKind {
                sid: d.sid,
                rk: d.rk.clone(),
                kind: crate::jellyfin::images::ImageKind::at(index),
            }),
        )));
    }

    /// The press: a tab opens its kind, a picture becomes the item's own. Only a settled grid can
    /// be applied ([`Self::can_pick`]): while the list is out there is nothing to pick, and while a
    /// download is in flight a second one would race the first.
    fn commit<H: AppLike + MetadataLike>(
        &mut self,
        elem: u32,
        cx: &Cx<'_, H>,
        fx: &mut Effects<'_, H>,
    ) {
        if elem >= TAB_ELEM_BASE {
            return self.open_tab((elem - TAB_ELEM_BASE) as usize, cx, fx);
        }
        if !self.can_pick() {
            return;
        }
        // The trailing tile is not a picture: it asks the store for the next page.
        if self.is_more(elem as usize) {
            if let Some(d) = H::metadata(cx).current() {
                fx.push(Fx::App(AppFx::Store(
                    StoreId::Metadata,
                    StoreCmd::Metadata(MetadataCmd::ImagesMore {
                        sid: d.sid,
                        rk: d.rk.clone(),
                    }),
                )));
            }
            return;
        }
        let Some(img) = self.images.get(elem as usize).cloned() else { return };
        let Some(d) = H::metadata(cx).current() else { return };
        fx.push(Fx::App(AppFx::Store(
            StoreId::Metadata,
            StoreCmd::Metadata(MetadataCmd::ImagesApply {
                sid: d.sid,
                rk: d.rk.clone(),
                img,
            }),
        )));
    }
}

impl<H: AppLike<Memory = crate::screens::registry::PageMemory> + MetadataLike> Machine<H>
    for ImagesScreen
{
    type Ev = ScreenEvent<H>;
    fn step(&mut self, ev: &Self::Ev, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        match ev {
            ScreenEvent::Mount => {
                self.refresh(H::metadata(cx));
                self.request(cx, fx);
                Handled::Yes
            }
            ScreenEvent::Enter(_) => {
                self.refresh(H::metadata(cx));
                Handled::Yes
            }
            ScreenEvent::StoreChanged(ord, _) => {
                if *ord == StoreId::Metadata.ord() && self.refresh(H::metadata(cx)) {
                    fx.invalidate(crate::ui::present::Provenance::Landing(fx.from()));
                }
                Handled::Yes
            }
            ScreenEvent::Tick(_) => Handled::Yes,
            ScreenEvent::FocusMoved { to, .. } => {
                if to.elem < TAB_ELEM_BASE {
                    self.sel = to.elem as i32;
                    self.follow();
                }
                fx.invalidate(crate::ui::present::Provenance::Input);
                Handled::Yes
            }
            ScreenEvent::Activate(elem) => {
                self.commit(*elem, cx, fx);
                Handled::Yes
            }
            ScreenEvent::PressCommit(_) => {
                if let Some(key) = cx.focus.current {
                    self.commit(key.elem, cx, fx);
                }
                Handled::Yes
            }
            ScreenEvent::Input(input) => match input.kind {
                InputKind::Key {
                    key: Key::Back,
                    edge: Edge::Down,
                    ..
                } => {
                    self.dismiss(fx);
                    Handled::Yes
                }
                _ => Handled::No,
            },
            _ => Handled::No,
        }
    }
}

/// A `Grid` of `Card` elements over the surface's own cursor, `screens::library`'s lattice shape
/// at a fixed size, under a row of tabs. A grid with no pictures has NO element: focus stands on
/// the lit tab, from where another kind is one press away.
impl<H: AppLike<Memory = crate::screens::registry::PageMemory>> Focusable<H> for ImagesScreen {
    fn groups(&self, _cx: &Cx<'_, H>, out: &mut Vec<GroupSpec>) {
        let frame = self.frame();
        out.push(GroupSpec {
            id: TABS_GROUP,
            kind: GroupKind::Free,
            seat: Seat::Remembered,
            reachable: AxisMask::BOTH,
            edge: [EdgeRule::Stop; 4],
            extent: Rect::new(frame.x + PAD, frame.y + PAD, GRID_W, TAB_H),
            len: crate::jellyfin::images::ImageKind::ALL.len(),
            elem: ElemKind::Control,
        });
        if self.elem_count() == 0 {
            return;
        }
        out.push(GroupSpec {
            id: GRID_GROUP,
            kind: GroupKind::Grid { cols: self.cols(), holes: NO_HOLES },
            seat: Seat::Remembered,
            reachable: AxisMask::BOTH,
            // A wall on every side: the lattice is bounded by the panel it is drawn in, and a
            // directional press at its edge must not hand focus to the page behind the surface.
            edge: [EdgeRule::Stop; 4],
            extent: Rect::new(frame.x + PAD, frame.y + PAD + HEAD_H, GRID_W, GRID_H),
            len: self.elem_count(),
            elem: ElemKind::Card,
        });
    }
    fn group_of(&self, elem: &u32, _cx: &Cx<'_, H>) -> Option<GroupId> {
        if *elem >= TAB_ELEM_BASE {
            let index = (*elem - TAB_ELEM_BASE) as usize;
            return (index < crate::jellyfin::images::ImageKind::ALL.len()).then_some(TABS_GROUP);
        }
        ((*elem as usize) < self.elem_count()).then_some(GRID_GROUP)
    }
    fn neighbour(&self, key: FocusKey<u32>, dir: Dir, _cx: &Cx<'_, H>) -> Step<u32> {
        let to = if key.elem >= TAB_ELEM_BASE {
            let i = (key.elem - TAB_ELEM_BASE) as usize;
            match dir {
                Dir::Left => i.checked_sub(1).map(tab_elem),
                Dir::Right => (i + 1 < crate::jellyfin::images::ImageKind::ALL.len()).then(|| tab_elem(i + 1)),
                Dir::Down => (self.elem_count() > 0).then_some(self.sel.max(0) as u32),
                Dir::Up => None,
            }
        } else {
            crate::ui::poster_grid::neighbour(key.elem as usize, self.elem_count(), self.cols(), dir)
                .map(|i| i as u32)
                // Off the top of the grid is the tab it belongs to.
                .or((dir == Dir::Up).then(|| tab_elem(self.kind.index())))
        };
        match to {
            Some(elem) => Step::Move(FocusKey { entry: self.entry, elem }),
            None => Step::Edge,
        }
    }
    fn place(&self, elem: &u32, _cx: &Cx<'_, H>, _at: At) -> Option<Placed> {
        let rect = if *elem >= TAB_ELEM_BASE {
            let index = (*elem - TAB_ELEM_BASE) as usize;
            if index >= crate::jellyfin::images::ImageKind::ALL.len() {
                return None;
            }
            self.tab_rect(index, self.frame())
        } else {
            self.cell(*elem as usize, self.frame())?
        };
        Some(Placed {
            rect,
            rest_rect: rect,
            clip: self.frame(),
            index: Some(*elem),
        })
    }
    fn reconcile(&self, want: FocusKey<u32>, cx: &Cx<'_, H>) -> FocusKey<u32> {
        if self.group_of(&want.elem, cx).is_some() {
            want
        } else {
            FocusKey {
                entry: self.entry,
                elem: if self.elem_count() > 0 { 0 } else { tab_elem(self.kind.index()) },
            }
        }
    }
    fn seat(&self, g: GroupId, _from: Placed, _cx: &Cx<'_, H>) -> FocusKey<u32> {
        FocusKey {
            entry: self.entry,
            elem: if g == TABS_GROUP { tab_elem(self.kind.index()) } else { self.sel.max(0) as u32 },
        }
    }
}

impl LogicalState for ImagesScreen {
    fn write(&self, c: &mut Canon) {
        self.arg.write(c);
        c.seq(self.images.len());
        for img in &self.images {
            c.str(&img.provider).str(&img.url).u32(img.width as u32).u32(img.height as u32);
        }
        c.u32(match self.status {
            ImagesStatus::Idle => 0,
            ImagesStatus::Loading => 1,
            ImagesStatus::Ready => 2,
            ImagesStatus::Failed => 3,
            ImagesStatus::Applying => 4,
            ImagesStatus::Applied => 5,
            ImagesStatus::ApplyFailed => 6,
        });
        c.u32(self.sel as u32);
    }
    fn probe(&self, out: &mut String) {
        out.push_str("images");
    }
}

impl<H: AppLike<Memory = crate::screens::registry::PageMemory> + MetadataLike> Screen<H>
    for ImagesScreen
{
    fn name(&self) -> &'static str {
        "images"
    }
    fn state(&self) -> &dyn LogicalState {
        self
    }
    fn crumb(&self, _cx: &Cx<'_, H>) -> Option<Cow<'_, str>> {
        None
    }
    fn prepare(&mut self, _b: &mut Budget, _cx: &Cx<'_, H>) {}
    /// The modal dim, asked for rather than drawn, `AltSourcesScreen::scrim`'s contract.
    fn scrim(&self) -> Scrim {
        Scrim::dim(theme::underlay::DIM_PANEL)
    }
    fn draw(&mut self, f: &mut DrawFrame<'_, '_, H>) {
        let appear = f.page_alpha;
        let r = self.frame();
        let p = f.painter.alpha(appear).translate(0.0, RISE * (1.0 - appear));
        let field = f.underlay;
        crate::ui::profile::phase("dt.images", || {
            crate::ui::widgets::panel_ground(p, r, PANEL_RAD, field);
            let focused = f
                .cx
                .focus
                .current
                .filter(|key| key.entry == self.entry)
                .map(|key| key.elem);
            // **The type tabs.** Four kinds across the panel's head; the lit one is the kind the
            // grid is showing, and each is a press (the owner's 2026-11-10 pass: "cada imagen
            // debería tener las pestañas miniatura / logo / principal / imágenes de fondo").
            for (i, kind) in crate::jellyfin::images::ImageKind::ALL.iter().enumerate() {
                let tab = self.tab_rect(i, r);
                let lit = *kind == self.kind;
                let focused_tab = focused == Some(tab_elem(i));
                // Lit and focused are two different facts and two different marks: the underline is
                // the kind the grid is showing, the ring is where the remote stands.
                if focused_tab {
                    p.rrect(tab, 12.0, 12.0, theme::CHIP_FILL);
                    p.rring(tab, 12.0, theme::DISC_FOCUS_W, theme::control_focus_ring());
                }
                let ink = if lit || focused_tab { theme::CHROME_LIT } else { theme::TEXT_SECONDARY };
                if let Ok(cs) = std::ffi::CString::new(kind.label()) {
                    Label::new(cs.as_ptr(), theme::size::BODY, ink)
                        .h(crate::ui::label::HAlign::Center)
                        .v(crate::ui::label::VAlign::Middle)
                        .draw(p, tab);
                }
                if lit {
                    let underline = Rect::new(tab.x, tab.y + tab.h + theme::space::XS, tab.w, TAB_LINE);
                    p.rect(underline, 0.0, theme::CHROME_LIT, theme::CHROME_LIT, 0.0);
                }
            }
            let (tile_w, tile_h) = self.tile();
            let logo = self.kind == crate::jellyfin::images::ImageKind::Logo;
            for (index, img) in self.images.iter().enumerate().filter(|(i, _)| self.shown(*i)) {
                let Some(cell) = self.cell(index, r) else { continue };
                let art = Rect::new(cell.x, cell.y, tile_w, tile_h);
                // The tile is drawn through the ordinary card pipeline, so a provider's picture
                // wears the same skeleton, edge sheen and focus lift as every poster in the app.
                crate::ui::widgets::draw_card(
                    p,
                    art,
                    crate::jellyfin::SERVER_ID,
                    // A logo is a cut-out of any proportion: the card is its plate, and the mark is
                    // fitted whole inside rather than cropped to fill it.
                    if logo { "" } else { &img.thumb },
                    (tile_w as i32, tile_h as i32),
                    12.0,
                    focused == Some(index as u32),
                    1.0,
                );
                // The grid keeps its tiles still, so the ring alone says where the remote stands.
                if focused == Some(index as u32) {
                    crate::ui::widgets::focus_ring(p, art, 12.0);
                }
                if logo {
                    let (tex, w, h) = crate::ui::tex::resolve_wh_on(
                        crate::jellyfin::SERVER_ID.raw(), &img.thumb, tile_w as i32, tile_h as i32, false);
                    if tex != 0 && w > 0.0 && h > 0.0 {
                        let k = ((tile_w - 2.0 * TILE_GAP) / w).min((tile_h - 2.0 * TILE_GAP) / h);
                        let (w, h) = (w * k, h * k);
                        p.tex(tex, Rect::new(art.cx() - w * 0.5, art.y + (tile_h - h) * 0.5, w, h), 0.0, [1.0; 4]);
                    }
                }
                self.caption(p, img, cell, f.measure);
            }
            // The trailing "load more" tile: a labelled plate in the next free cell.
            if let Some(cell) = self.cell(self.images.len(), r).filter(|_| self.shown(self.images.len())) {
                let plate = Rect::new(cell.x, cell.y, tile_w, tile_h);
                let lit = focused == Some(self.images.len() as u32);
                let ink = if lit { theme::CHROME_LIT } else { theme::TEXT_SECONDARY };
                p.rect(plate, 12.0, theme::with_a(theme::SURFACE_PANEL, 0.9), theme::with_a(theme::SURFACE_PANEL, 0.9), 0.0);
                if lit {
                    crate::ui::widgets::focus_ring(p, plate, 12.0);
                }
                if let Ok(cs) = std::ffi::CString::new(crate::i18n::msg::images_more().to_string()) {
                    Label::new(cs.as_ptr(), theme::size::BODY, ink)
                        .h(crate::ui::label::HAlign::Center)
                        .v(crate::ui::label::VAlign::Middle)
                        .draw(p, plate);
                }
            }
            if let Some(text) = self.status_text() {
                if let Ok(cs) = std::ffi::CString::new(text) {
                    Label::new(cs.as_ptr(), theme::size::LABEL, theme::TEXT_SECONDARY)
                        .v(crate::ui::label::VAlign::CapTop)
                        .h(theme::alert::TEXT_ALIGN)
                        .draw(p, Rect::new(r.x + PAD, self.status_y(r), r.w - 2.0 * PAD, STATUS_LEAD));
                }
            }
        });
        // The hit map's stops ride the SETTLED geometry, like every other surface here.
        let hit_p = f.painter.alpha(appear);
        let tabs = (0..crate::jellyfin::images::ImageKind::ALL.len()).map(tab_elem);
        for elem in (0..self.elem_count()).filter(|i| self.shown(*i)).map(|i| i as u32).chain(tabs) {
            if let Some(placed) = <Self as Focusable<H>>::place(self, &elem, f.cx, At::Drawn) {
                f.stop(
                    hit_p,
                    Stop {
                        key: FocusKey {
                            entry: self.entry,
                            elem,
                        },
                        rect: placed.rect,
                        rest_rect: placed.rest_rect,
                        clip: placed.clip,
                        hover: Hover::Focus,
                        activate: Activate::Immediate,
                    },
                );
            }
        }
    }
    fn render(&self) -> RenderStrategy {
        RenderStrategy::Page
    }
    fn focus_source(&self) -> crate::ui::screen::FocusSource {
        crate::ui::screen::FocusSource::Engine
    }
    fn hit_source(&self) -> crate::ui::screen::HitSource {
        crate::ui::screen::HitSource::Engine
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

impl ImagesScreen {
    /// The two caption lines under a tile: which provider offered the picture, and its size.
    /// ELIDED to the tile's own column rather than clipped: a provider's name is as long as it
    /// likes ("The Open Movie Database"), and a clipped one would bleed into the tile beside it,
    /// while `text::elide_by` ends in an ellipsis that says the name was longer.
    fn caption(
        &self,
        p: crate::ui::Painter,
        img: &RemoteImage,
        cell: Rect,
        measure: &dyn crate::ui::machine::Measure,
    ) {
        let top = cell.y + self.tile().1 + theme::space::XS;
        let provider = crate::text::elide_by(&img.provider, cell.w, false, |t| {
            measure.width_str(t, theme::size::CAPTION, false)
        });
        if let Ok(cs) = std::ffi::CString::new(provider) {
            Label::new(cs.as_ptr(), theme::size::CAPTION, theme::TEXT_SECONDARY)
                .v(crate::ui::label::VAlign::CapTop)
                .draw(p, Rect::new(cell.x, top, cell.w, CAP_LEAD));
        }
        let size = img.size_label();
        if !size.is_empty() {
            if let Ok(cs) = std::ffi::CString::new(size) {
                Label::new(cs.as_ptr(), theme::size::CAPTION, theme::TEXT_TERTIARY)
                    .v(crate::ui::label::VAlign::CapTop)
                    .draw(p, Rect::new(cell.x, top + CAP_LEAD, cell.w, CAP_LEAD));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(n: usize) -> ImagesScreen {
        let mut screen = ImagesScreen::new(
            EntryId(5),
            ImagesArg {
                anchor: [
                    1400.0f32.to_bits(),
                    120.0f32.to_bits(),
                    96.0f32.to_bits(),
                    56.0f32.to_bits(),
                ],
            },
        );
        screen.images = (0..n)
            .map(|i| {
                crate::jellyfin::images::image_for_test(
                    &format!("https://img.example/{i}.jpg"),
                    "TheMovieDb",
                    1000,
                    1500,
                )
            })
            .collect();
        screen.total = n as i32;
        screen.status = ImagesStatus::Ready;
        screen
    }

    /// The panel is the GRID's width, it hangs off its control inside the screen's keep-out, and
    /// every tile is a cell of a six-column lattice with no two cells overlapping.
    #[test]
    fn the_grid_hangs_off_its_control_and_its_cells_never_overlap() {
        use crate::ui::consts::{MARGIN_X, SCR_W};
        let screen = screen(12);
        let r = screen.frame();
        assert!(r.x >= MARGIN_X && r.x + r.w <= SCR_W - MARGIN_X, "inside the horizontal keep-out");
        assert!(r.w >= PANEL_W - 0.01, "the panel is at least the grid's own width");
        let first = screen.cell(0, r).expect("the first picture has a cell");
        let sixth = screen.cell(5, r).expect("the sixth picture closes the first row");
        let seventh = screen.cell(6, r).expect("the seventh opens the second");
        assert_eq!(first.y, sixth.y, "six across");
        assert!(seventh.y > first.y, "the seventh starts a new row");
        assert!(sixth.x + sixth.w <= r.x + r.w, "the row fits the panel");
        assert!(screen.cell(12, r).is_none(), "a picture past the page has no cell");
    }

    /// Every kind fits the one panel: the tabs clear the grid, every row the window shows is whole,
    /// and the status line is under it, on a panel no screen edge has had to squeeze.
    #[test]
    fn every_kind_fits_the_same_panel_whole() {
        use crate::jellyfin::images::ImageKind;
        for kind in ImageKind::ALL {
            let mut screen = screen(24);
            screen.kind = kind;
            let r = screen.frame();
            assert_eq!(r.h, PAD * 2.0 + HEAD_H + GRID_H + STATUS_GAP + STATUS_LEAD, "not clamped");
            let tab = screen.tab_rect(0, r);
            let first = screen.cell(0, r).unwrap();
            assert!(tab.y + tab.h + TAB_LINE < first.y, "{kind:?}: the tabs clear the grid");
            let last = screen.cell(screen.rows_shown() * screen.cols() - 1, r).unwrap();
            assert!(last.x + last.w <= r.x + r.w - PAD + 0.01, "{kind:?}: the row fits");
            assert!(last.y + last.h <= screen.status_y(r), "{kind:?}: whole rows over the status line");
            let (w, h) = screen.tile();
            assert_eq!(w > h, kind != ImageKind::Primary, "{kind:?}: in its own shape");
        }
    }

    /// Past the first window the grid follows the cursor by whole rows, and the "load more" tile is
    /// a cell like the rest, held while its page is out.
    #[test]
    fn the_grid_scrolls_to_the_cursor_and_load_more_is_reachable() {
        let mut screen = screen(24);
        screen.total = 40;
        assert_eq!(screen.elem_count(), 25, "the trailing tile");
        screen.sel = 24;
        screen.follow();
        assert!(screen.shown(24) && !screen.shown(0));
        let cell = screen.cell(24, screen.frame()).unwrap();
        assert!(cell.y + cell.h <= screen.status_y(screen.frame()));
        screen.status = ImagesStatus::Loading;
        assert_eq!(screen.elem_count(), 25, "the cursor keeps its tile while the page is out");
        screen.sel = 0;
        screen.follow();
        assert!(screen.shown(0));
    }

    /// The lattice walks like every other poster grid: LEFT/RIGHT along a row, UP/DOWN a row at a
    /// time, and a WALL (not a wrap) at every edge, so a press at the edge cannot hand focus to the
    /// page behind the surface.
    /// Issue #620: the container enters a surface by group 0. With the grid as that group, a picker
    /// still waiting for its list had nothing there and the remote landed on the bar behind it.
    #[test]
    fn a_picker_with_no_pictures_yet_is_entered_on_its_lit_tab() {
        use crate::ui::focus::{FocusEngine, Outcome};
        use crate::ui::machine::{FocusRead, InputOwner, PressRead, Tick};
        use crate::ui::screen::FocusTarget;

        struct EmptyInit;
        impl LogicalState for EmptyInit {
            fn write(&self, _: &mut Canon) {}
            fn probe(&self, _: &mut String) {}
        }
        struct PickerHost;
        impl crate::ui::machine::Host for PickerHost {
            type Arg = crate::screens::registry::AppArg;
            type Fx = AppFx;
            type Msg = crate::screens::registry::AppMsg;
            type Elem = u32;
            type Views<'a> = ();
            type Init = EmptyInit;
            type Memory = crate::screens::registry::PageMemory;
        }

        let mut empty = screen(0);
        empty.status = ImagesStatus::Loading;
        let measure = crate::ui::fixture::FixtureMeasure;
        let owner = InputOwner::Entry(EntryId(5));
        let cx: Cx<'_, PickerHost> = Cx {
            views: (),
            tick: Tick::default(),
            measure: &measure,
            press: PressRead::default(),
            focus: FocusRead::default(),
            owner,
        };
        let mut groups = Vec::new();
        Focusable::<PickerHost>::groups(&empty, &cx, &mut groups);
        assert!(groups.iter().any(|g| g.id == GroupId(0) && g.len > 0), "the entry group exists before the list does");
        let mut engine: FocusEngine<u32> = FocusEngine::new();
        let outcome = engine.enter(owner, &empty, FocusTarget::ContainerGroup(GroupId(0)), None, &cx);
        assert!(matches!(outcome, Outcome::Moved { to, .. } if to.elem == tab_elem(0)));
    }

    #[test]
    fn the_lattice_walks_and_stops_at_its_edges() {
        use crate::ui::poster_grid::neighbour;
        use crate::ui::screen::Dir;
        assert_eq!(neighbour(0, 12, 6, Dir::Right), Some(1));
        assert_eq!(neighbour(0, 12, 6, Dir::Left), None);
        assert_eq!(neighbour(0, 12, 6, Dir::Down), Some(6));
        assert_eq!(neighbour(6, 12, 6, Dir::Up), Some(0));
        assert_eq!(neighbour(0, 12, 6, Dir::Up), None);
        assert_eq!(neighbour(11, 12, 6, Dir::Right), None);
        assert_eq!(neighbour(11, 12, 6, Dir::Down), None, "the last row is the floor");
    }

    /// A bounded page says so, and a complete one says nothing: the line under the grid is the
    /// difference between "these are the pictures" and "these are SOME of the pictures".
    #[test]
    fn a_bounded_page_says_how_many_of_how_many() {
        let mut screen = screen(12);
        screen.total = 31;
        assert!(screen.status_text().is_some(), "twelve of thirty-one is a line");
        screen.total = 12;
        assert!(screen.status_text().is_none(), "the whole page is not");
        screen.images.clear();
        screen.total = 0;
        assert!(screen.status_text().is_some(), "an empty page is a line of its own");
    }
}
