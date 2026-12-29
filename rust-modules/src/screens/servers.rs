//! **Cambiar servidor o perfil** — the Settings surface's server-and-profile page: it keeps the
//! app's existing shared top bar (with a Back disc in its free left corner), then a title and
//! subtitle, one block per configured server with its profile circles (the active profile wears
//! the accent ring and the tick badge), offline servers dimmed, and a footer with *+ Añadir
//! servidor* and *Conexión rápida*.

use std::borrow::Cow;

use crate::jellyfin::boot::ServerEntry;
use crate::ui::frame::Budget;
use crate::ui::machine::{
    Canon, Cx, Effects, EntryId, FocusKey, Fx, GroupId, Handled, LogicalState, Machine,
    NavOp, NavOpKind,
};
use crate::ui::screen::{
    Activate, At, AxisMask, Dir, DrawFrame, EdgeRule, ElemKind, FocusSource, Focusable, GroupKind,
    GroupSpec, HitSource, Hover, Placed, RenderStrategy, Screen, ScreenEvent, Seat, Step, Stop,
};
use crate::ui::{page_header, theme, Painter, Rect};

use super::family::{InnerHost, SettingsPage};
use super::registry::{AppFx, LoopReq};

const MARGIN_X: f32 = page_header::MARGIN_X;
const CONTENT_TOP: f32 = 219.0;
const NAME_DX: f32 = 30.0;
const CIRCLE_DX: f32 = 8.0;
const PROFILE_D: f32 = 146.0;
const PROFILE_GAP: f32 = 57.0;
const PROFILE_LABEL_GAP: f32 = 16.0;
const PROFILE_LABEL_H: f32 = 28.0;
const GROUP_PITCH: f32 = 305.0;
const GROUP_HEADER_H: f32 = 40.0;
const CIRCLE_DY: f32 = 68.0;
const CONTENT_CLIP_TOP: f32 = 204.0;
const FOOTER_LINE_Y: f32 = 898.0;
const FOOTER_BTN_Y: f32 = 942.0;
const FOOTER_BTN_H: f32 = 72.0;
const ADD_W: f32 = 296.0;
const QUICK_W: f32 = 478.0;
const PILL_GAP: f32 = 22.0;
const ONLINE_DOT: [f32; 4] = [62.0 / 255.0, 201.0 / 255.0, 107.0 / 255.0, 1.0];

struct GroupView {
    url: String,
    name: String,
    online: bool,
    version: Option<String>,
    profiles: Vec<usize>,
    active: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemAction { Switch(usize), Add, Quick }

struct Item {
    elem: u32,
    action: ItemAction,
    rect: Rect,
    row: usize,
    pos: usize,
    profile: bool,
}

pub(crate) struct ServersPage {
    entry: EntryId,
    servers: Vec<ServerEntry>,
    active: usize,
    state: ServersState,
    scroll: f32,
    scroll_target: f32,
}

struct ServersState {
    sel: i32,
}

impl LogicalState for ServersState {
    fn write(&self, w: &mut Canon) {
        w.u32(self.sel as u32);
    }
    fn probe(&self, out: &mut String) {
        out.push_str(&format!("servers sel={}", self.sel));
    }
}

fn host_name(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split('/').next().unwrap_or(rest);
    let host = host.split(':').next().unwrap_or(host);
    if host.is_empty() { "Jellyfin".to_string() } else { host.to_string() }
}

fn short_version(v: &str) -> String {
    let mut parts = v.split('.');
    match (parts.next(), parts.next()) {
        (Some(a), Some(b)) => format!("{a}.{b}"),
        _ => v.to_string(),
    }
}

fn initial_of(name: &str) -> String {
    name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()
}

fn draw_run(p: Painter, text: &str, rect: Rect, sz: std::os::raw::c_int, ink: [f32; 4], bold: bool) -> f32 {
    let Ok(cs) = std::ffi::CString::new(text) else { return 0.0 };
    let mut label = crate::ui::label::Label::new(cs.as_ptr(), sz, ink)
        .v(crate::ui::label::VAlign::Middle);
    if bold { label = label.face(crate::text::FontRole::InterfaceMedium); }
    label.draw(p, rect)
}

fn draw_tracked(p: Painter, text: &str, sz: std::os::raw::c_int, ink: [f32; 4], x: f32, cy: f32) -> f32 {
    let role = crate::text::FontRole::Interface;
    let Some((total, glyphs)) = crate::kern::glyphs(role, text, sz) else { return 0.0 };
    let tracking = sz as f32 * 0.08;
    let n = glyphs.len().saturating_sub(1) as f32;
    let width = total + tracking * n;
    for (i, g) in glyphs.iter().enumerate() {
        let Some(bytes) = text.as_bytes().get(g.at..g.at + g.len) else { continue };
        let mut buf = [0u8; 12];
        if bytes.len() >= buf.len() || buf.get_mut(..bytes.len()).is_none() { continue; }
        buf[..bytes.len()].copy_from_slice(bytes);
        crate::ui::label::Label::new(buf.as_ptr() as *const std::os::raw::c_char, sz, ink)
            .face(role)
            .bold()
            .h(crate::ui::label::HAlign::Left)
            .v(crate::ui::label::VAlign::Middle)
            .draw(p, Rect::new(x + g.dx + i as f32 * tracking, cy - 12.0, 60.0, 24.0));
    }
    width
}

impl ServersPage {
    pub(crate) fn new(entry: EntryId) -> Self {
        let (servers, active) = match crate::jellyfin::boot::load_servers() {
            Some(list) => (list.servers, list.active),
            None => (Vec::new(), 0),
        };
        Self::with_servers(entry, servers, active)
    }

    fn with_servers(entry: EntryId, servers: Vec<ServerEntry>, active: usize) -> Self {
        Self {
            entry,
            servers,
            active,
            state: ServersState { sel: 0 },
            scroll: 0.0,
            scroll_target: 0.0,
        }
    }

    fn groups(&self) -> Vec<GroupView> {
        let active_url = self.servers.get(self.active).map(|s| s.url.clone());
        let active_name = crate::jellyfin::client().and_then(|c| c.server_name());
        let mut groups: Vec<GroupView> = Vec::new();
        for (i, entry) in self.servers.iter().enumerate() {
            if let Some(g) = groups.iter_mut().find(|g| g.url == entry.url) {
                g.profiles.push(i);
                if i == self.active { g.active = true; }
            } else {
                let is_active = active_url.as_deref() == Some(entry.url.as_str());
                let version = crate::jellyfin::known_server_version(&entry.url);
                let online = is_active || version.is_some();
                let name = if is_active {
                    active_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| host_name(&entry.url))
                } else {
                    host_name(&entry.url)
                };
                groups.push(GroupView {
                    url: entry.url.clone(),
                    name,
                    online,
                    version,
                    profiles: vec![i],
                    active: is_active || i == self.active,
                });
            }
        }
        groups
    }

    fn items(&self) -> Vec<Item> {
        let groups = self.groups();
        let mut items: Vec<Item> = Vec::new();
        for (g, group) in groups.iter().enumerate() {
            let gy = CONTENT_TOP + g as f32 * GROUP_PITCH + CIRCLE_DY;
            for (p, &idx) in group.profiles.iter().enumerate() {
                let x = MARGIN_X + NAME_DX + CIRCLE_DX + p as f32 * (PROFILE_D + PROFILE_GAP);
                let elem = items.len() as u32;
                items.push(Item {
                    elem,
                    action: ItemAction::Switch(idx),
                    rect: Rect::new(x, gy, PROFILE_D, PROFILE_D + PROFILE_LABEL_GAP + PROFILE_LABEL_H),
                    row: g,
                    pos: p,
                    profile: true,
                });
            }
        }
        let footer_row = groups.len();
        let add_elem = items.len() as u32;
        items.push(Item {
            elem: add_elem,
            action: ItemAction::Add,
            rect: Rect::new(MARGIN_X, FOOTER_BTN_Y, ADD_W, FOOTER_BTN_H),
            row: footer_row,
            pos: 0,
            profile: false,
        });
        let quick_elem = items.len() as u32;
        items.push(Item {
            elem: quick_elem,
            action: ItemAction::Quick,
            rect: Rect::new(MARGIN_X + ADD_W + PILL_GAP, FOOTER_BTN_Y, QUICK_W, FOOTER_BTN_H),
            row: footer_row,
            pos: 1,
            profile: false,
        });
        items
    }

    fn quick_label(&self) -> String {
        let base = crate::i18n::msg::settings_servers_quick();
        match crate::jellyfin::quick_connect::code() {
            Some(code) if !code.is_empty() => format!("{base} · {} {code}", crate::i18n::msg::settings_servers_quick_code()),
            _ => base.to_string(),
        }
    }

    fn content_bottom(&self) -> f32 {
        let n = self.groups().len().max(1) as f32;
        CONTENT_TOP + (n - 1.0) * GROUP_PITCH + GROUP_HEADER_H + CIRCLE_DY + PROFILE_D + PROFILE_LABEL_GAP + PROFILE_LABEL_H + 20.0
    }

    fn max_scroll(&self) -> f32 {
        (self.content_bottom() - (FOOTER_LINE_Y - 16.0)).max(0.0)
    }

    fn activate(&mut self, elem: u32, fx: &mut Effects<'_, InnerHost>) {
        let kind = self.items().into_iter().find(|i| i.elem == elem).map(|i| i.action);
        match kind {
            Some(ItemAction::Add) => {
                crate::jellyfin::signin::set_add_mode(true);
                crate::jellyfin::quick_connect::set_add_mode(false);
                fx.push(Fx::Nav(NavOp::Push(SettingsPage::AddServer)));
            }
            Some(ItemAction::Quick) => {
                crate::jellyfin::quick_connect::set_add_mode(true);
                crate::jellyfin::signin::set_add_mode(false);
                fx.push(Fx::Nav(NavOp::Push(SettingsPage::AddServer)));
            }
            Some(ItemAction::Switch(idx)) => fx.push(Fx::App(AppFx::Loop(LoopReq::JfSwitchServer(idx)))),
            None => {}
        }
    }

    fn item_rect(&self, item: &Item) -> Rect {
        if item.profile {
            Rect::new(item.rect.x, item.rect.y - self.scroll, item.rect.w, item.rect.h)
        } else {
            item.rect
        }
    }

    fn item_elem_for_server(&self, idx: usize, groups: &[GroupView]) -> u32 {
        let mut n = 0u32;
        for g in groups {
            for &i in &g.profiles {
                if i == idx { return n; }
                n += 1;
            }
        }
        n
    }

    fn draw_groups(&self, f: &mut DrawFrame<'_, '_, InnerHost>, p: Painter) {
        let groups = self.groups();
        let focus = f.focus.current.map(|k| k.elem);
        let view = Rect::new(0.0, CONTENT_CLIP_TOP, 1920.0, FOOTER_LINE_Y - 16.0 - CONTENT_CLIP_TOP);
        let _clip = f.clip(p, view);
        let content_p = p.translate(0.0, -self.scroll);
        for (g, group) in groups.iter().enumerate() {
            let gy = CONTENT_TOP + g as f32 * GROUP_PITCH;
            let gp = if group.online { content_p } else { content_p.alpha(0.42) };
            let cy = gy + GROUP_HEADER_H * 0.5;
            let dot = Rect::new(MARGIN_X, cy - 6.0, 12.0, 12.0);
            let dot_col = if group.online {
                ONLINE_DOT
            } else {
                theme::with_a(theme::CHROME_TEXT, 0.35)
            };
            gp.rrect(dot, 6.0, 6.0, dot_col);
            let name_x = MARGIN_X + NAME_DX;
            let name_w = draw_run(gp, &group.name, Rect::new(name_x, gy, 600.0, GROUP_HEADER_H), 32, theme::CHROME_TEXT, true);
            let detail = match (&group.version, group.online) {
                (Some(v), true) => format!("{} · Jellyfin {}", group.url, short_version(v)),
                (_, false) => format!("{} · {}", group.url, crate::i18n::msg::settings_servers_offline()),
                _ => group.url.clone(),
            };
            let detail_x = name_x + name_w + 22.0;
            let detail_w = draw_run(gp, &detail, Rect::new(detail_x, gy, 1200.0, GROUP_HEADER_H), 24, theme::CHROME_MUTED, false);
            if group.active {
                let tag = crate::i18n::uppercase(crate::i18n::msg::settings_servers_active_tag());
                draw_tracked(gp, &tag, 18, theme::accent_text(), detail_x + detail_w + 24.0, cy);
            }
            let circle_y = gy + CIRCLE_DY;
            for (pos, &idx) in group.profiles.iter().enumerate() {
                let entry = match self.servers.get(idx) { Some(e) => e, None => continue };
                let x = name_x + CIRCLE_DX + pos as f32 * (PROFILE_D + PROFILE_GAP);
                let circle = Rect::new(x, circle_y, PROFILE_D, PROFILE_D);
                let is_active = idx == self.active;
                let focused = focus == Some(self.item_elem_for_server(idx, &groups));
                let p_circle = if group.online { content_p } else { content_p.alpha(0.42) };
                p_circle.rrect(circle, PROFILE_D * 0.5, PROFILE_D * 0.5, theme::FOCUS_PLATE);
                let init = initial_of(&entry.user);
                if let Ok(cs) = std::ffi::CString::new(init) {
                    crate::ui::label::Label::new(cs.as_ptr(), 50, theme::TEXT_PRIMARY)
                        .face(crate::text::FontRole::Avatar)
                        .h(crate::ui::label::HAlign::Center)
                        .v(crate::ui::label::VAlign::Middle)
                        .draw(p_circle, circle);
                }
                if focused {
                    p_circle.rring(circle.inset(-3.0), PROFILE_D * 0.5 + 3.0, 3.0, theme::control_focus_ring());
                }
                if is_active {
                    p_circle.rring(circle, PROFILE_D * 0.5, 4.5, theme::accent());
                    let badge_d = 38.0;
                    let badge = Rect::new(circle.x + circle.w - badge_d - 8.0, circle.y + circle.h - badge_d - 4.0, badge_d, badge_d);
                    p_circle.rrect(badge, badge_d * 0.5, badge_d * 0.5, theme::accent());
                    crate::ui::icons::draw(p_circle, crate::ui::icons::Icon::Check,
                        badge.inset(10.0), theme::ink_on_accent());
                }
                let label_rect = Rect::new(x - 40.0, circle.y + PROFILE_D + PROFILE_LABEL_GAP, PROFILE_D + 80.0, PROFILE_LABEL_H);
                if let Ok(cs) = std::ffi::CString::new(entry.user.as_str()) {
                    crate::ui::label::Label::new(cs.as_ptr(), 22, theme::CHROME_TEXT)
                        .face(crate::text::FontRole::InterfaceSubTight)
                        .h(crate::ui::label::HAlign::Center)
                        .v(crate::ui::label::VAlign::Middle)
                        .draw(p_circle, label_rect);
                }
            }
        }
    }

    fn draw_footer(&self, f: &mut DrawFrame<'_, '_, InnerHost>, p: Painter) {
        let line = theme::with_a(theme::CHROME_TEXT, 0.1);
        p.rect(Rect::new(MARGIN_X, FOOTER_LINE_Y, 1920.0 - 2.0 * MARGIN_X, 1.0), 0.0, line, line, 0.0);
        let focus = f.focus.current.map(|k| k.elem);
        let items = self.items();
        for item in &items {
            if item.profile { continue; }
            let rect = item.rect;
            let focused = focus == Some(item.elem);
            let r = if focused { rect.scaled(1.03) } else { rect };
            let fill = theme::with_a(theme::CHROME_TEXT, 0.08);
            p.rect_rimmed(r, FOOTER_BTN_H * 0.5, fill, fill, theme::with_a(theme::CHROME_TEXT, 0.1), 0.0);
            if focused {
                p.rring(r.inset(-3.0), FOOTER_BTN_H * 0.5 + 3.0, 3.0, theme::accent());
            }
            let text = if item.action == ItemAction::Add {
                format!("+ {}", crate::i18n::msg::settings_servers_add())
            } else {
                self.quick_label()
            };
            draw_run(p, &text, Rect::new(r.x + 24.0, r.y, r.w - 48.0, r.h), 24, theme::CHROME_TEXT, true);
        }
    }
}

impl Machine<InnerHost> for ServersPage {
    type Ev = ScreenEvent<InnerHost>;
    fn step(&mut self, ev: &Self::Ev, cx: &Cx<'_, InnerHost>, fx: &mut Effects<'_, InnerHost>) -> Handled {
        match ev {
            ScreenEvent::Tick(t) => {
                let compact: Vec<Item> = self.items().into_iter().collect();
                if let Some(key) = cx.focus.current {
                    if let Some(item) = compact.iter().find(|i| i.elem == key.elem && i.profile) {
                        let top = CONTENT_CLIP_TOP;
                        let bottom = FOOTER_LINE_Y - 16.0;
                        let y0 = item.rect.y;
                        let y1 = item.rect.y + item.rect.h;
                        if y0 - self.scroll < top {
                            self.scroll_target = (y0 - top).max(0.0);
                        } else if y1 - self.scroll > bottom {
                            self.scroll_target = y1 - bottom;
                        }
                    }
                }
                let max = self.max_scroll();
                self.scroll_target = self.scroll_target.clamp(0.0, max);
                let dt = t.dt();
                let diff = self.scroll_target - self.scroll;
                if diff.abs() > 0.25 {
                    self.scroll += diff * (dt * 12.0).min(1.0);
                    fx.invalidate(crate::ui::present::Provenance::Input);
                    Handled::Yes
                } else {
                    self.scroll = self.scroll_target;
                    Handled::No
                }
            }
            ScreenEvent::FocusMoved { to, .. } => {
                self.state.sel = to.elem as i32;
                fx.invalidate(crate::ui::present::Provenance::Input);
                Handled::Yes
            }
            ScreenEvent::Activate(elem) => {
                self.activate(*elem, fx);
                Handled::Yes
            }
            ScreenEvent::PressCommit(_) => {
                if let Some(key) = cx.focus.current {
                    self.activate(key.elem, fx);
                }
                Handled::Yes
            }
            _ => Handled::No,
        }
    }
}

impl Focusable<InnerHost> for ServersPage {
    fn groups(&self, _cx: &Cx<'_, InnerHost>, out: &mut Vec<GroupSpec>) {
        let items = self.items();
        out.push(GroupSpec {
            id: GroupId(0),
            kind: GroupKind::Free,
            seat: Seat::First,
            reachable: AxisMask::BOTH,
            edge: [EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Nav(NavOpKind::Back), EdgeRule::Screen],
            extent: Rect::new(0.0, CONTENT_CLIP_TOP, 1920.0, FOOTER_BTN_Y + FOOTER_BTN_H - CONTENT_CLIP_TOP),
            len: items.len(),
            elem: ElemKind::Bare,
        });
    }
    fn group_of(&self, key: &u32, _cx: &Cx<'_, InnerHost>) -> Option<GroupId> {
        self.items().iter().any(|i| i.elem == *key).then_some(GroupId(0))
    }
    fn neighbour(&self, key: FocusKey<u32>, dir: Dir, _cx: &Cx<'_, InnerHost>) -> Step<u32> {
        let items = self.items();
        let Some(cur) = items.iter().find(|i| i.elem == key.elem) else { return Step::Edge };
        let same_row: Vec<&Item> = items.iter().filter(|i| i.row == cur.row).collect();
        match dir {
            Dir::Left if cur.pos > 0 => same_row.iter().find(|i| i.pos == cur.pos - 1)
                .map(|i| Step::Move(FocusKey { entry: key.entry, elem: i.elem })).unwrap_or(Step::Edge),
            Dir::Right if cur.pos + 1 < same_row.len() => same_row.iter().find(|i| i.pos == cur.pos + 1)
                .map(|i| Step::Move(FocusKey { entry: key.entry, elem: i.elem })).unwrap_or(Step::Edge),
            Dir::Up if cur.row > 0 => {
                let target = items.iter().filter(|i| i.row == cur.row - 1)
                    .min_by(|a, b| (a.rect.cx() - cur.rect.cx()).abs().partial_cmp(&(b.rect.cx() - cur.rect.cx()).abs()).unwrap());
                target.map(|i| Step::Move(FocusKey { entry: key.entry, elem: i.elem })).unwrap_or(Step::Edge)
            }
            Dir::Down => {
                let target = items.iter().filter(|i| i.row == cur.row + 1)
                    .min_by(|a, b| (a.rect.cx() - cur.rect.cx()).abs().partial_cmp(&(b.rect.cx() - cur.rect.cx()).abs()).unwrap());
                target.map(|i| Step::Move(FocusKey { entry: key.entry, elem: i.elem })).unwrap_or(Step::Edge)
            }
            _ => Step::Edge,
        }
    }
    fn place(&self, key: &u32, _cx: &Cx<'_, InnerHost>, _at: At) -> Option<Placed> {
        let item = self.items().into_iter().find(|i| i.elem == *key)?;
        let rect = self.item_rect(&item);
        let clip = if item.profile {
            Rect::new(0.0, CONTENT_CLIP_TOP, 1920.0, FOOTER_LINE_Y - 16.0 - CONTENT_CLIP_TOP)
        } else {
            Rect::FULL
        };
        Some(Placed { rect, rest_rect: rect, clip, index: Some(*key) })
    }
    fn reconcile(&self, want: FocusKey<u32>, _cx: &Cx<'_, InnerHost>) -> FocusKey<u32> {
        let items = self.items();
        if items.iter().any(|i| i.elem == want.elem) {
            want
        } else {
            let elem = items.first().map_or(0, |i| i.elem);
            FocusKey { entry: want.entry, elem }
        }
    }
    fn seat(&self, _g: GroupId, from: Placed, _cx: &Cx<'_, InnerHost>) -> FocusKey<u32> {
        let items = self.items();
        let target = items.iter().min_by(|a, b| {
            (a.rect.cy() - from.rect.cy()).abs().partial_cmp(&(b.rect.cy() - from.rect.cy()).abs()).unwrap()
        }).map_or(0, |i| i.elem);
        FocusKey { entry: self.entry, elem: target }
    }
}

impl Screen<InnerHost> for ServersPage {
    fn name(&self) -> &'static str {
        "servers"
    }
    fn state(&self) -> &dyn LogicalState {
        &self.state
    }
    fn wants_back_mark(&self) -> bool {
        true
    }
    fn crumb(&self, _cx: &Cx<'_, InnerHost>) -> Option<Cow<'_, str>> {
        Some(Cow::Borrowed(crate::i18n::msg::settings_title()))
    }
    fn prepare(&mut self, _b: &mut Budget, _cx: &Cx<'_, InnerHost>) {}
    fn draw(&mut self, f: &mut DrawFrame<'_, '_, InnerHost>) {
        let p = f.painter;
        page_header::draw_title(p, crate::i18n::msg::settings_servers_switch());
        page_header::draw_subtitle(p, crate::i18n::msg::settings_servers_switch_copy(),
            theme::with_a(theme::CHROME_TEXT, 0.72));
        self.draw_groups(f, p);
        self.draw_footer(f, p);
        let items = self.items();
        for item in &items {
            let rect = self.item_rect(item);
            if item.profile {
                let view = Rect::new(0.0, CONTENT_CLIP_TOP, 1920.0, FOOTER_LINE_Y - 16.0 - CONTENT_CLIP_TOP);
                if rect.y + rect.h < view.y || rect.y > view.y + view.h { continue; }
                f.stop(p, Stop {
                    key: FocusKey { entry: self.entry, elem: item.elem },
                    rect,
                    rest_rect: rect,
                    clip: view,
                    hover: Hover::Focus,
                    activate: Activate::Direct,
                });
            }
        }
        for item in &items {
            if item.profile { continue; }
            f.stop(p, Stop {
                key: FocusKey { entry: self.entry, elem: item.elem },
                rect: item.rect,
                rest_rect: item.rect,
                clip: Rect::FULL,
                hover: Hover::Focus,
                activate: Activate::Direct,
            });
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::machine::{InstanceId, MachineId};
    use crate::ui::present::Present;

    fn server(url: &str, user: &str) -> ServerEntry {
        ServerEntry {
            url: url.to_string(),
            user: user.to_string(),
            password: None,
            token: Some("tok".to_string()),
            device_id: Some("dev".to_string()),
        }
    }

    #[test]
    fn the_page_groups_profiles_per_server_and_keeps_the_active_one() {
        let page = ServersPage::with_servers(
            EntryId(0),
            vec![server("http://10.0.0.2:8096", "D"), server("http://10.0.0.2:8096", "Marta"), server("http://10.0.0.3:8096", "demo")],
            0,
        );
        let groups = page.groups();
        assert_eq!(groups.len(), 2, "two servers, the first with two profiles");
        assert_eq!(groups[0].profiles, vec![0, 1]);
        assert!(groups[0].active);
        assert_eq!(groups[1].profiles, vec![2]);
        assert!(!groups[1].active);
    }

    #[test]
    fn activating_a_profile_requests_a_switch_to_that_list_index() {
        let mut page = ServersPage::with_servers(
            EntryId(0),
            vec![server("http://10.0.0.2:8096", "a"), server("http://10.0.0.3:8096", "b")],
            0,
        );
        let mut out = Vec::new();
        let mut present = Present::new();
        let mut fx = Effects::new(&mut out, MachineId::Instance(InstanceId(0)), &mut present);
        page.activate(1, &mut fx);
        let reqs: Vec<_> = out.iter().filter_map(|st| match &st.fx {
            Fx::App(AppFx::Loop(req)) => Some(*req), _ => None,
        }).collect();
        assert_eq!(reqs, vec![LoopReq::JfSwitchServer(1)]);
    }

    #[test]
    fn the_header_and_footer_follow_the_mockup_geometry() {
        let page = ServersPage::with_servers(EntryId(0), vec![server("http://10.0.0.2:8096", "a")], 0);
        let items = page.items();
        let add = items.iter().find(|i| i.action == ItemAction::Add).unwrap();
        let quick = items.iter().find(|i| i.action == ItemAction::Quick).unwrap();
        assert_eq!((add.rect.x, add.rect.y, add.rect.w, add.rect.h), (72.0, 942.0, 296.0, 72.0));
        assert_eq!((quick.rect.x, quick.rect.y, quick.rect.w, quick.rect.h), (390.0, 942.0, 478.0, 72.0));
    }

    #[test]
    fn footer_buttons_open_the_add_server_page_in_the_surface() {
        let _serial = crate::testlock::serial();
        let _modes = ResetModes::new();
        let mut page = ServersPage::with_servers(EntryId(0), vec![server("http://10.0.0.2:8096", "a")], 0);
        let mut out = Vec::new();
        let mut present = Present::new();
        let mut fx = Effects::new(&mut out, MachineId::Instance(InstanceId(0)), &mut present);
        page.activate(1, &mut fx);
        assert!(out.iter().any(|st| matches!(st.fx, Fx::Nav(NavOp::Push(SettingsPage::AddServer)))),
            "the add pill pushes the add page inside Settings");
        assert!(crate::jellyfin::signin::add_mode(), "password add mode is armed");
        assert!(!crate::jellyfin::quick_connect::add_mode(), "quick connect is disarmed");
        out.clear();
        let mut present2 = Present::new();
        let mut fx2 = Effects::new(&mut out, MachineId::Instance(InstanceId(0)), &mut present2);
        page.activate(2, &mut fx2);
        assert!(out.iter().any(|st| matches!(st.fx, Fx::Nav(NavOp::Push(SettingsPage::AddServer)))),
            "the quick pill pushes the add page inside Settings");
        assert!(crate::jellyfin::quick_connect::add_mode(), "quick connect mode is armed");
        assert!(!crate::jellyfin::signin::add_mode(), "password add mode is disarmed");
    }

    struct ResetModes;
    impl ResetModes {
        fn new() -> Self {
            crate::jellyfin::signin::set_add_mode(false);
            crate::jellyfin::quick_connect::set_add_mode(false);
            Self
        }
    }
    impl Drop for ResetModes {
        fn drop(&mut self) {
            crate::jellyfin::signin::set_add_mode(false);
            crate::jellyfin::quick_connect::set_add_mode(false);
        }
    }
}
