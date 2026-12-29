//! The **account menu** — the drop-down under the profile chip, 1:1 with the supplied mockup:
//! header with the avatar, the account name and the active server line, a hairline, and two rows
//! with icon and chevron: *Cambiar servidor o perfil* and *Ajustes*.
//!
//! **Navigation owns its lifetime, its phase, its input scope and its dim.** The page under the
//! panel stays on screen and stays the top PAGE, so there is nothing to name and nowhere to close
//! back to.

use std::borrow::Cow;

use crate::server::session::Account;
use crate::screens::registry::{AppFx, AppLike, LoopReq};
use crate::ui::frame::Budget;
use crate::ui::machine::{
    Canon, Cx, Edge, Effects, EntryId, FocusKey, Fx, GroupId, Handled, InputKind, Key,
    LogicalState, Machine, NavOp,
};
use crate::ui::screen::{
    Activate, At, AxisMask, Dir, DrawFrame, EdgeRule, ElemKind, Focusable, GroupKind, GroupSpec,
    Hover, Placed, RenderStrategy, Screen, ScreenEvent, Scrim, Seat, Step, Stop,
};
use crate::ui::Rect;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Action {
    None,
    SignIn,
    Settings,
    SendDiagnostics,
    /// *Cambiar servidor o perfil* — the Settings surface rooted at its server-and-profile page.
    SwitchProfile,
}

const SETTINGS_ELEM: u32 = 3;
const DIAGNOSTICS_ELEM: u32 = 4;
const SIGN_IN_ELEM: u32 = 1;
const SWITCH_ELEM: u32 = 0x1FF;

impl Action {
    pub(crate) fn key(self) -> u32 {
        match self {
            Action::None => 0,
            Action::SignIn => SIGN_IN_ELEM,
            Action::Settings => SETTINGS_ELEM,
            Action::SendDiagnostics => DIAGNOSTICS_ELEM,
            Action::SwitchProfile => SWITCH_ELEM,
        }
    }
}

// ---- the mockup's own measurements, in app pixels (capture 582x420 scaled 48/56) -------------
const PANEL_W: f32 = 504.0;
const PANEL_RAD: f32 = 24.0;
const PANEL_EDGE_GAP: f32 = 16.0;
const PAD_LEFT: f32 = 36.0;
const PAD_TOP: f32 = 32.0;
const AVATAR_D: f32 = 56.0;
const NAME_DX: f32 = 22.0;
const DIVIDER_DY: f32 = 117.0;
const DIVIDER_INSET: f32 = 29.0;
const ROW_TOP: f32 = 134.0;
const ROW_H: f32 = 64.0;
const ROW_GAP: f32 = 10.0;
const ROW_INSET: f32 = 16.0;
const ICON_X: f32 = 42.0;
const ICON_D: f32 = 24.0;
const LABEL_X: f32 = 86.0;
const LABEL_SZ: std::os::raw::c_int = 22;
const CHEVRON_INSET: f32 = 62.0;
const CHEVRON_D: f32 = 20.0;
const FOCUS_ZOOM: f32 = 1.12;
const NAME_SZ: std::os::raw::c_int = 24;
const SERVER_SZ: std::os::raw::c_int = 18;
const AVATAR_INK_SZ: std::os::raw::c_int = 24;
const DOT_D: f32 = 10.0;
const DOT_GAP: f32 = 11.0;
const BOTTOM_PAD: f32 = 22.0;

const PANEL_FILL: [f32; 4] = [28.0 / 255.0, 24.0 / 255.0, 41.0 / 255.0, 1.0];
const SERVER_INK: [f32; 4] = [185.0 / 255.0, 179.0 / 255.0, 201.0 / 255.0, 1.0];
const OK_DOT: [f32; 4] = [62.0 / 255.0, 201.0 / 255.0, 107.0 / 255.0, 1.0];

pub(crate) const SHAPE: &str = "AccountMenu{header:str,rows:[u32],sel:u32}";

fn rows_for(signed_in: bool) -> Vec<Action> {
    let mut rows = vec![Action::SwitchProfile];
    if !signed_in {
        rows.push(Action::SignIn);
    }
    rows.push(Action::Settings);
    if crate::lab::menu_row_enabled() {
        rows.push(Action::SendDiagnostics);
    }
    rows
}

pub(crate) fn chip_label(acc: &Account) -> String {
    match (&acc.name, acc.signed_in) {
        (Some(n), _) => n.clone(),
        (None, true) => crate::i18n::msg::settings_account_title().to_string(),
        (None, false) => label(Action::SignIn).to_string(),
    }
}

fn label(a: Action) -> &'static str {
    match a {
        Action::SignIn => crate::i18n::msg::settings_account_sign_in(),
        Action::Settings => crate::i18n::msg::settings_account_settings(),
        Action::SendDiagnostics => crate::i18n::msg::settings_account_diagnostics(),
        Action::SwitchProfile => crate::i18n::msg::settings_servers_switch(),
        Action::None => "",
    }
}

fn action_at(rows: &[Action], sel: i32) -> Action {
    usize::try_from(sel)
        .ok()
        .and_then(|i| rows.get(i))
        .copied()
        .unwrap_or(Action::None)
}

fn panel_rect(rows: usize) -> Rect {
    let n = rows.max(1) as f32;
    let h = ROW_TOP + n * ROW_H + (n - 1.0) * ROW_GAP + BOTTOM_PAD;
    let right = crate::ui::widgets::CHIP_FRAME.x + crate::ui::widgets::CHIP_D + PANEL_EDGE_GAP;
    Rect::new(right - PANEL_W, crate::ui::widgets::TOP_BAR_H, PANEL_W, h)
}

fn row_rect(panel: Rect, i: usize) -> Rect {
    Rect::new(
        panel.x + ROW_INSET,
        panel.y + ROW_TOP + i as f32 * (ROW_H + ROW_GAP),
        panel.w - 2.0 * ROW_INSET,
        ROW_H,
    )
}

#[cfg(test)]
pub(crate) fn overscan_rects(out: &mut Vec<(&'static str, crate::ui::Rect)>) {
    out.push(("account menu panel", panel_rect(4)));
}

pub(crate) struct AccountMenuScreen {
    entry: EntryId,
    header: String,
    initial: String,
    server_line: String,
    rows: Vec<Action>,
    sel: i32,
    built: bool,
}

impl AccountMenuScreen {
    pub(crate) fn new(entry: EntryId) -> Self {
        Self {
            entry,
            header: crate::i18n::msg::settings_account_title().to_string(),
            initial: String::new(),
            server_line: String::new(),
            rows: Vec::new(),
            sel: 0,
            built: false,
        }
    }

    fn build(&mut self) {
        if self.built {
            return;
        }
        self.built = true;
        let selected = action_at(&self.rows, self.sel);
        let name = crate::jellyfin::client().and_then(|client| client.user_name());
        let signed_in = name.is_some();
        let server_name = crate::jellyfin::client().and_then(|client| client.server_name());
        let server_line = match crate::jellyfin::boot::load_servers() {
            Some(list) => list.servers.get(list.active).map(|entry| match server_name {
                Some(ref sname) if !sname.is_empty() => format!("{sname} · {}", entry.url),
                _ => entry.url.clone(),
            }).unwrap_or_default(),
            None => String::new(),
        };
        self.server_line = server_line;
        self.rows = rows_for(signed_in);
        self.header = name
            .clone()
            .unwrap_or_else(|| crate::i18n::msg::settings_account_title().to_string());
        self.initial = self.header.chars().next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_default();
        self.sel = match self.rows.iter().position(|a| *a == selected) {
            Some(row) => row as i32,
            None => self.opening_row(),
        };
    }

    fn row_of(&self, elem: u32) -> Option<usize> {
        self.rows.iter().position(|action| action.key() == elem)
    }

    fn frame(&self) -> Rect {
        panel_rect(self.rows.len())
    }

    fn activate<H: AppLike>(&mut self, elem: u32, fx: &mut Effects<'_, H>) {
        let act = self.row_of(elem).map_or(Action::None, |row| self.rows[row]);
        let req = match act {
            Action::SignIn => Some(LoopReq::AccountSignIn),
            Action::Settings => Some(LoopReq::AccountSettings),
            Action::SendDiagnostics => Some(LoopReq::AccountSendDiagnostics),
            Action::SwitchProfile => Some(LoopReq::AccountServers),
            Action::None => None,
        };
        if let Some(req) = req {
            fx.push(Fx::App(AppFx::Loop(req)));
        }
        fx.push(Fx::Nav(NavOp::Dismiss(self.entry)));
    }

    fn opening_row(&self) -> i32 {
        self.rows
            .iter()
            .position(|a| matches!(a, Action::SwitchProfile))
            .unwrap_or(0) as i32
    }

    pub(crate) fn sel(&self) -> i32 {
        self.sel
    }

    fn icon_of(action: Action) -> Option<crate::ui::icons::Icon> {
        match action {
            Action::SwitchProfile => Some(crate::ui::icons::Icon::ArrowRightLeft),
            Action::Settings => Some(crate::ui::icons::Icon::Settings),
            _ => None,
        }
    }
}

impl<H: AppLike> Machine<H> for AccountMenuScreen {
    type Ev = ScreenEvent<H>;
    fn step(&mut self, ev: &Self::Ev, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        match ev {
            ScreenEvent::Mount => self.build(),
            ScreenEvent::Tick(_) => {
                if !self.built {
                    self.build();
                    fx.invalidate(crate::ui::present::Provenance::Landing(crate::ui::machine::MachineId::Session));
                }
                self.sel = cx
                    .focus
                    .current
                    .filter(|key| key.entry == self.entry)
                    .and_then(|key| self.row_of(key.elem).map(|row| row as i32))
                    .unwrap_or(self.sel);
            }
            ScreenEvent::FocusMoved { to, .. } => {
                if let Some(row) = self.row_of(to.elem) { self.sel = row as i32; }
            }
            ScreenEvent::Activate(elem) => self.activate(*elem, fx),
            ScreenEvent::PressCommit(_) => {
                if let Some(key) = cx.focus.current {
                    self.activate(key.elem, fx);
                }
            }
            ScreenEvent::Input(input) => {
                if let InputKind::Key { key: Key::Back, edge: Edge::Down, .. } = input.kind {
                    fx.push(Fx::Nav(NavOp::Dismiss(self.entry)));
                    return Handled::Yes;
                }
            }
            _ => {}
        }
        Handled::No
    }
}

impl<H: AppLike> Focusable<H> for AccountMenuScreen {
    fn groups(&self, _: &Cx<'_, H>, out: &mut Vec<GroupSpec>) {
        out.push(GroupSpec {
            id: GroupId(0),
            kind: GroupKind::Column,
            seat: Seat::Remembered,
            reachable: AxisMask::BOTH,
            edge: [EdgeRule::Stop; 4],
            extent: self.frame(),
            len: self.rows.len(),
            elem: ElemKind::Bare,
        });
    }
    fn group_of(&self, elem: &u32, _: &Cx<'_, H>) -> Option<GroupId> {
        self.row_of(*elem).map(|_| GroupId(0))
    }
    fn neighbour(&self, key: FocusKey<u32>, dir: Dir, _: &Cx<'_, H>) -> Step<u32> {
        let Some(row) = self.row_of(key.elem) else { return Step::Edge };
        let next = match dir {
            Dir::Up => row.checked_sub(1),
            Dir::Down => Some(row + 1),
            _ => None,
        };
        match next.filter(|i| *i < self.rows.len()) {
            Some(i) => Step::Move(FocusKey { entry: self.entry, elem: self.rows[i].key() }),
            None => Step::Edge,
        }
    }
    fn place(&self, elem: &u32, _: &Cx<'_, H>, _: At) -> Option<Placed> {
        let row = self.row_of(*elem)?;
        let frame = self.frame();
        let rect = row_rect(frame, row);
        Some(Placed { rect, rest_rect: rect, clip: frame, index: Some(row as u32) })
    }
    fn reconcile(&self, want: FocusKey<u32>, cx: &Cx<'_, H>) -> FocusKey<u32> {
        if self.group_of(&want.elem, cx).is_some() {
            want
        } else {
            FocusKey { entry: self.entry, elem: action_at(&self.rows, self.opening_row()).key() }
        }
    }
    fn seat(&self, _: GroupId, _: Placed, _: &Cx<'_, H>) -> FocusKey<u32> {
        FocusKey { entry: self.entry, elem: action_at(&self.rows, self.sel).key() }
    }
}

impl<H: AppLike> Screen<H> for AccountMenuScreen {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn name(&self) -> &'static str {
        crate::screens::registry::word::ACCOUNT
    }
    fn state(&self) -> &dyn LogicalState {
        self
    }
    fn crumb(&self, _: &Cx<'_, H>) -> Option<Cow<'_, str>> {
        None
    }
    fn scrim(&self) -> Scrim {
        Scrim::dim(crate::ui::theme::underlay::DIM_SHEET)
    }
    fn prepare(&mut self, _: &mut Budget, _: &Cx<'_, H>) {}
    fn draw(&mut self, f: &mut DrawFrame<'_, '_, H>) {
        let p = f.painter.alpha(f.page_alpha);
        let r = self.frame();
        p.focus_shadow(r, PANEL_RAD, 1.0);
        p.rect(r, PANEL_RAD, PANEL_FILL, PANEL_FILL, 0.0);
        // ---- header: avatar, account name, active server line ---------------------------------
        let ax = r.x + PAD_LEFT;
        let ay = r.y + PAD_TOP;
        let avatar = Rect::new(ax, ay, AVATAR_D, AVATAR_D);
        p.rrect(avatar, AVATAR_D * 0.5, AVATAR_D * 0.5, crate::ui::theme::FOCUS_PLATE);
        if let Ok(cs) = std::ffi::CString::new(self.initial.as_str()) {
            crate::ui::label::Label::new(cs.as_ptr(), AVATAR_INK_SZ, crate::ui::theme::TEXT_PRIMARY)
                .face(crate::text::FontRole::Avatar)
                .h(crate::ui::label::HAlign::Center)
                .v(crate::ui::label::VAlign::Middle)
                .draw(p, avatar);
        }
        let nx = ax + AVATAR_D + NAME_DX;
        if let Ok(cs) = std::ffi::CString::new(self.header.as_str()) {
            crate::ui::label::Label::new(cs.as_ptr(), NAME_SZ, crate::ui::theme::TEXT_PRIMARY)
                .face(crate::text::FontRole::InterfaceMedium)
                .v(crate::ui::label::VAlign::CapTop)
                .draw(p, Rect::new(nx, ay + 4.0, r.x + r.w - nx - PAD_LEFT, 30.0));
        }
        if !self.server_line.is_empty() {
            let cy = ay + 47.0;
            let dot = Rect::new(nx, cy - DOT_D * 0.5, DOT_D, DOT_D);
            p.rrect(dot, DOT_D * 0.5, DOT_D * 0.5, OK_DOT);
            if let Ok(cs) = std::ffi::CString::new(self.server_line.as_str()) {
                crate::ui::label::Label::new(cs.as_ptr(), SERVER_SZ, SERVER_INK)
                    .face(crate::text::FontRole::InterfaceSubTight)
                    .v(crate::ui::label::VAlign::Middle)
                    .draw(p, Rect::new(nx + DOT_D + DOT_GAP, cy - 15.0, r.x + r.w - PAD_LEFT, 30.0));
            }
        }
        let dy = r.y + DIVIDER_DY;
        let line = crate::ui::theme::with_a(crate::ui::theme::CHROME_TEXT, 0.08);
        p.rect(Rect::new(r.x + DIVIDER_INSET, dy, r.w - 2.0 * DIVIDER_INSET, 1.0), 0.0, line, line, 0.0);
        // ---- rows: icon + label + chevron -----------------------------------------------------
        for (i, action) in self.rows.iter().enumerate() {
            let rr = row_rect(r, i);
            let focused = self.sel == i as i32;
            // The mockup's row has no colour fill; focus is the small zoom (owner, 2026-12-16:
            // "debería ser un pequeño zoom, no un cambio de color tan radical").
            // At 1.02 the label grew by one pixel and nobody could see which row was focused.
            let zoom = if focused { FOCUS_ZOOM } else { 1.0 };
            let cy = rr.cy();
            let icon_d = ICON_D * zoom;
            if let Some(icon) = Self::icon_of(*action) {
                crate::ui::icons::draw(p, icon,
                    Rect::new(r.x + ICON_X - (icon_d - ICON_D) * 0.5, cy - icon_d * 0.5, icon_d, icon_d),
                    crate::ui::theme::TEXT_PRIMARY);
            }
            let label_sz = (LABEL_SZ as f32 * zoom).round() as std::os::raw::c_int;
            if let Ok(cs) = std::ffi::CString::new(label(*action)) {
                crate::ui::label::Label::new(cs.as_ptr(), label_sz, crate::ui::theme::TEXT_PRIMARY)
                    .face(crate::text::FontRole::InterfaceSubTight)
                    .v(crate::ui::label::VAlign::Middle)
                    .draw(p, Rect::new(r.x + LABEL_X, cy - 20.0, r.w - LABEL_X - CHEVRON_INSET, 40.0));
            }
            let chev_d = CHEVRON_D * zoom;
            crate::ui::icons::draw(p, crate::ui::icons::Icon::Chevron,
                Rect::new(r.x + r.w - CHEVRON_INSET - (chev_d - CHEVRON_D), cy - chev_d * 0.5, chev_d, chev_d),
                crate::ui::theme::TEXT_PRIMARY);
            let placed = <Self as Focusable<H>>::place(self, &action.key(), f.cx, At::Drawn)
                .unwrap_or(Placed { rect: rr, rest_rect: rr, clip: r, index: Some(i as u32) });
            f.stop(p, Stop {
                key: FocusKey { entry: self.entry, elem: action.key() },
                rect: placed.rect,
                rest_rect: placed.rest_rect,
                clip: placed.clip,
                hover: Hover::Focus,
                activate: Activate::Immediate,
            });
        }
    }
    fn render(&self) -> RenderStrategy {
        RenderStrategy::Page
    }
}

impl LogicalState for AccountMenuScreen {
    fn write(&self, c: &mut Canon) {
        c.str(&self.header).seq(self.rows.len());
        for a in &self.rows {
            c.u32(a.key());
        }
        c.u32(self.sel as u32);
    }
    fn probe(&self, out: &mut String) {
        out.push_str("account_menu");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_out_menu_offers_the_server_dialog_with_sign_in_and_settings() {
        let _guard = crate::testlock::serial();
        crate::jellyfin::uninstall();
        let mut menu = AccountMenuScreen::new(EntryId(0));
        menu.build();
        assert_eq!(menu.rows, vec![Action::SwitchProfile, Action::SignIn, Action::Settings]);
    }

    #[test]
    fn signed_in_menu_is_the_mockups_two_rows() {
        let _guard = crate::testlock::serial();
        let server = crate::jellyfin::MockServer::start(vec![
            (200, r#"{"User":{"Id":"u-1","Name":"demo"},"AccessToken":"tok-1","ServerId":"srv-1","SessionInfo":null}"#.to_string()),
        ]);
        let client = crate::jellyfin::JfClient::new(
            crate::origin::Origin::http("127.0.0.1", server.port as i32), "dev-1".into());
        client.authenticate_by_name("demo", "").unwrap();
        crate::jellyfin::install(client);
        let mut menu = AccountMenuScreen::new(EntryId(0));
        menu.build();
        assert!(menu.built);
        assert_eq!(menu.rows, vec![Action::SwitchProfile, Action::Settings]);
        crate::jellyfin::uninstall();
        let _ = server.finish();
    }

    #[test]
    fn the_panel_is_the_mockups_drop_down() {
        let panel = panel_rect(2);
        assert_eq!((panel.x, panel.y, panel.w, panel.h), (1258.0, 112.0, 504.0, 294.0));
        let first = row_rect(panel, 0);
        assert_eq!((first.x, first.y, first.w, first.h), (1274.0, 246.0, 472.0, 64.0));
        let second = row_rect(panel, 1);
        assert_eq!(second.y, 320.0);
    }

    #[test]
    fn selection_maps_by_the_drawn_row_list() {
        let signed_out = rows_for(false);
        assert_eq!(action_at(&signed_out, 0), Action::SwitchProfile);
        assert_eq!(action_at(&signed_out, 1), Action::SignIn);
        assert_eq!(action_at(&signed_out, 2), Action::Settings);
        assert_eq!(action_at(&signed_out, 3), Action::None);
        let signed_in = rows_for(true);
        assert_eq!(signed_in, vec![Action::SwitchProfile, Action::Settings]);
    }
}
