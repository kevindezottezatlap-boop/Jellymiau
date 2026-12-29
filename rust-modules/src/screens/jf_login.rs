//! The Jellyfin sign-in screen: a form, not a QR. Three fields (server, user name, password) and a Connect row,
//! drawn with the settings-table widget so focus, scrolling and the selection pill come from code
//! that already ships. OK on a field raises the television's own keyboard (`crate::textinput`);
//! OK again — or BACK — commits it. The connect itself is [`crate::jellyfin::signin`]'s worker;
//! this screen only mirrors its phase.
//!
//! Mounted in place of the QR screen on this build: the route word is still `"login"` (the
//! heartbeat stays byte-identical, spec §15.3), and the boot gate and the account menu's sign-in
//! both land here exactly as they landed on `Route::Login` before. BACK stays swallowed — a
//! first-ever boot has nothing behind this screen, same rule the QR screen documents.
use crate::jellyfin::signin::{self, Fail, Phase};
use crate::jellyfin::quick_connect as qc;
use super::family::table_focus;
use crate::screens::registry::AppLike;
use crate::ui::machine::{
    Cx, Effects, EntryId, FocusKey, Fx, GroupId, Handled, Machine, NavOp, NavOpKind,
};
use crate::ui::screen::{
    At, AxisMask, Dir, DrawFrame, EdgeRule, ElemKind, Focusable, GroupKind, GroupSpec, Placed,
    Screen, ScreenEvent, Seat, Step, Stop,
};
use crate::ui::table::{Row, Section, TableView};
use crate::ui::widgets::Spinner;
use crate::ui::{page_header, theme, Env, Painter, Rect, View};

/// Field indices are also their TABLE ROW indices — the Connect row is the fourth.
const F_SERVER: usize = 0;
const F_USER: usize = 1;
const F_PASS: usize = 2;
const ROW_CONNECT: u32 = 3;
/// The password form's second action: sign in with a code instead. It exists because Settings,
/// which is where Quick Connect was reachable from, lives behind a session — a first-ever boot
/// has no way in.
const ROW_QUICK_CONNECT: u32 = 4;
/// Quick Connect mode: the server field is row 0 and the *Start* action is row 1.
const ROW_START_QC: u32 = 1;

/// The mockup's page metrics, the same as ServersPage: 72 in from each edge, a 40/600 title at
/// y=167, rows 110 high from y=272 (the title + explainer band above them).
const MARGIN: f32 = 72.0;
const TITLE_Y: f32 = 167.0;
const SUB_Y: f32 = 212.0;
const FAIL_Y: f32 = 240.0;
const ROW_TOP: f32 = 272.0;
const ROW_H: f32 = 110.0;
/// The add-server form inside Settings wears the mockup page header and content margins.
const S_ROW_TOP: f32 = 232.0;
const S_ROW_H: f32 = 110.0;
const S_FAIL_CY: f32 = 206.0;

fn row_rect(i: usize) -> Rect {
    Rect::new(MARGIN, ROW_TOP + ROW_H * i as f32, 1920.0 - 2.0 * MARGIN, ROW_H)
}

/// One text at a rect, cap-top; 600 for headings, as the mockup sets them.
fn draw_run(p: Painter, text: &str, rect: Rect, sz: std::os::raw::c_int, ink: [f32; 4], bold: bool) {
    let Ok(cs) = std::ffi::CString::new(text) else { return };
    let mut label = crate::ui::label::Label::new(cs.as_ptr(), sz, ink)
        .v(crate::ui::label::VAlign::CapTop);
    if bold { label = label.face(crate::text::FontRole::InterfaceMedium); }
    label.draw(p, rect);
}

fn labels() -> [&'static str; 3] {
    [
        crate::i18n::msg::browse_jellyfin_server(),
        crate::i18n::msg::browse_jellyfin_user_name(),
        crate::i18n::msg::browse_jellyfin_password(),
    ]
}

/// Quick Connect mode: armed by the Settings *Conexión rápida* action before this screen is
/// pushed. The form then shows one server field and a *Start Quick Connect* action; once the
/// worker posts the code, the narrative shows it instead of the password explainer. The password
/// path is untouched: a normal push of this screen has the flag off and behaves exactly as before.
fn in_quick_connect() -> bool {
    qc::add_mode()
}
/// What an untouched field says. The server's is an example (the one thing a person must invent
/// is also the one with a shape worth showing); the other two state their requirement.
// The password hint is honest about the rule `connectable` actually applies: plenty of LAN
// Jellyfin users have no password, and the field must not claim otherwise.
pub(crate) struct JfLoginScreen {
    entry: EntryId,
    table: TableView,
    fields: [String; 3],
    /// Which field the TV keyboard is editing, if it is up.
    editing: Option<usize>,
    /// The last failed attempt's reason — from `signin`'s phase, or a validation the screen
    /// itself did (empty fields) without ever starting one.
    fail: Option<Fail>,
    /// The Quick Connect failure, separate from `fail` because its vocabulary is a superset
    /// (`Unsupported`, `TimedOut`) the password form has no words for.
    qc_fail: Option<qc::Fail>,
    /// Whether this screen was pushed with the code flow already armed, which is what the
    /// Settings action does. BACK then means "back to Settings"; when the mode was armed from
    /// this screen's own code row instead, BACK means "back to the password form", because on a
    /// first boot this screen is the route root and a pop would go nowhere.
    code_pushed: bool,
    /// Rebuild the table's rows next tick — text landed, or the phase changed under them.
    dirty: bool,
    spin_ms: f32,
    /// True when pushed from Settings (Añadir servidor / Conexión rápida): wears the mockup page
    /// header and its own row metrics instead of the first-boot form.
    settings: bool,
}

impl JfLoginScreen {
    pub(crate) fn new(entry: EntryId) -> Self {
        // A route-level login is the boot/sign-in form (prefilled from the stored config). The
        // add-server form is a Settings page (`settings()`), always in the surface's page mode.
        let settings = signin::add_mode() || qc::add_mode();
        Self::new_with_settings(entry, settings)
    }

    pub(crate) fn settings(entry: EntryId) -> Self {
        Self::new_with_settings(entry, true)
    }

    fn new_with_settings(entry: EntryId, settings: bool) -> Self {
        // Prefill from the persisted config: a boot that lands here DESPITE one means the server
        // refused or was gone, and re-typing credentials on a remote is the worst possible tax
        // for it. The URL and the user come back; the password does not, because the file keeps
        // an access token and no secret the form could show, so the field starts empty and only
        // the password is typed again.
        // Adding a server from Settings starts from a blank form: the point is a new address,
        // not retyping over the server already configured. A first-boot landing still prefills.
        let fields = if settings {
            Default::default()
        } else {
            match crate::jellyfin::boot::stored_config() {
                Some((url, user, password)) => [url, user, password],
                None => Default::default(),
            }
        };
        let mut screen = Self {
            entry,
            table: TableView::new(),
            fields,
            editing: None,
            fail: None,
            qc_fail: None,
            code_pushed: qc::add_mode(),
            dirty: false,
            spin_ms: 0.0,
            settings,
        };
        // The rows are built HERE, not on the first Tick: the mount's focus seat reads
        // `groups()` before any Tick has run, and an empty table would leave the new root with
        // nothing to seat on.
        screen.rebuild();
        // A first boot has no server typed yet, and the LAN can answer for it. The question runs
        // on a worker; `step` fills the field when the answer lands.
        if screen.fields[0].trim().is_empty() {
            crate::jellyfin::discovery::start();
        }
        screen
    }

    fn selection_fill(&self) -> [f32; 4] {
        if self.editing.is_some() {
            theme::TABLE_FIELD_EDITING_FILL
        } else {
            // The lit row of the sign-in list is the focus plate, like every other list.
            theme::FOCUS_PLATE
        }
    }

    /// Mount/reset: fresh ground, keyboard down, and the flow's phase respected — a Working
    /// attempt (sign-out -> sign-in keeps the module warm) keeps its spinner rather than being
    /// lied about.
    fn reset_for_entry(&mut self) {
        self.editing = None;
        // Re-read on every entry: the Settings action arms the mode BEFORE pushing this screen,
        // the code row on this screen arms it after, and only the first of the two has somewhere
        // to pop back to.
        self.code_pushed = qc::add_mode();
        crate::textinput::stop();
        self.dirty = true;
    }

    fn row_rect(&self, i: usize) -> Rect {
        if self.settings {
            Rect::new(
                page_header::MARGIN_X,
                S_ROW_TOP + S_ROW_H * i as f32,
                1920.0 - 2.0 * page_header::MARGIN_X,
                S_ROW_H,
            )
        } else {
            row_rect(i)
        }
    }

    fn row_top(&self) -> f32 {
        if self.settings { S_ROW_TOP } else { ROW_TOP }
    }

    fn row_h(&self) -> f32 {
        if self.settings { S_ROW_H } else { ROW_H }
    }

    fn row_left(&self) -> f32 {
        if self.settings { page_header::MARGIN_X } else { MARGIN }
    }

    /// The form as table sections: one section of fields, one of the action. Rebuilt on change
    /// only — `TableView`'s springs live across these, `slide=true` keeps the pill where it was.
    fn build_rows(&self) -> Vec<Section> {
        if in_quick_connect() {
            return self.build_rows_qc();
        }
        let working = signin::blocks_form();
        let mut fields = Section::new("");
        for (i, label) in labels().iter().enumerate() {
            let empty = self.fields[i].is_empty();
            let value = if empty {
                [
            crate::i18n::msg::browse_jellyfin_hint_address(),
            crate::i18n::msg::browse_jellyfin_hint_required(),
            crate::i18n::msg::browse_jellyfin_hint_optional(),
        ][i]
        .to_string()
            } else if i == F_PASS {
                masked(&self.fields[i])
            } else {
                self.fields[i].clone()
            };
            fields = fields.row(Row::new(*label).value(value).value_dim(empty).dim(working));
        }
        let action = Section::new("")
            .row(
                Row::new(crate::i18n::msg::settings_plaintext_connect())
                    .chevron(true)
                    .dim(working || !connectable(&self.fields)),
            )
            .row(
                Row::new(crate::i18n::msg::browse_jellyfin_quick_connect_row())
                    .chevron(true)
                    .dim(working),
            );
        vec![fields, action]
    }

    /// The Quick Connect form: one server field and a *Start* action. Once the worker has posted
    /// the code, the action dims and the narrative (not this table) shows the code.
    fn build_rows_qc(&self) -> Vec<Section> {
        let working = qc::phase() != qc::Phase::Editing;
        let code_shown = qc::code().is_some();
        let empty = self.fields[F_SERVER].is_empty();
        let value = if empty {
            crate::i18n::msg::browse_jellyfin_hint_address().to_string()
        } else {
            self.fields[F_SERVER].clone()
        };
        let fields = Section::new("").row(
            Row::new(crate::i18n::msg::browse_jellyfin_server())
                .value(value)
                .value_dim(empty)
                .dim(working),
        );
        let action = Section::new("").row(
            Row::new(crate::i18n::msg::browse_jellyfin_quick_connect_start())
                .chevron(true)
                .dim(working || code_shown || self.fields[F_SERVER].trim().is_empty()),
        );
        vec![fields, action]
    }

    fn rebuild(&mut self) {
        let rows = self.build_rows();
        let sel = self.table.sel;
        self.table.set_sections(rows, sel, true);
        self.dirty = false;
    }

    /// Whether this mounted login has an app destination behind it. Quick Connect entered from
    /// this boot form only switches back to the password form, so it deliberately has no disc.
    fn has_back_destination(&self) -> bool {
        self.code_pushed || signin::add_mode()
    }

    /// The one Back behavior shared by the physical key and the visible pointer control.
    ///
    /// **BACK leaves, at every depth and in every phase.** That is the whole contract of this
    /// function, and the Quick Connect leg broke it: while an attempt was out (or after one had
    /// failed) BACK only asked the worker to stop and answered `Handled::Yes`, so the press was
    /// spent and the screen stayed. A cancelled poll then landed as `Phase::Failed(TimedOut)`,
    /// which is not `Editing` either, so every later BACK cancelled an attempt that was already
    /// over and the form - inert to OK in that same phase - became a screen with no way out
    /// (reported by the owner as "no tira hacia atrás, no puedo salir de esa config").
    fn back(&mut self, fx: &mut Effects<'_, impl AppLike>) -> Handled {
        // BACK with no edit in flight: the boot gate's form keeps swallowing it (nothing lives
        // behind a first-ever boot's sign-in), but the Settings "quick connect" copy was PUSHED
        // over the page that asked - disarm add mode and hand the user back there (#56). The
        // invalidate is load-bearing: structural ops apply at the frame's NAV COMMIT, and an idle
        // loop renders no frame - without it the parked pop sat uncommitted forever.
        if in_quick_connect() {
            // Stop whatever the worker is doing and put the store back in the one phase that
            // means "no attempt in flight". `reset` bumps the epoch, so the worker gives up at its
            // next poll and an answer still on the wire is discarded instead of landing on a
            // screen that has left.
            if qc::phase() != qc::Phase::Editing {
                qc::reset();
            }
            qc::set_add_mode(false);
            self.qc_fail = None;
            self.dirty = true;
            // Back to the password form, or back to Settings when this copy was pushed over
            // the page that asked. The route's root is this screen on a first boot, so popping
            // there would pop nothing and BACK has to mean "give me the other form" instead.
            if self.code_pushed || signin::add_mode() || self.settings {
                signin::set_add_mode(false);
                fx.push(Fx::Nav(NavOp::Pop));
            }
            fx.invalidate(crate::ui::present::Provenance::Input);
            Handled::Yes
        } else if signin::add_mode() || self.settings {
            // Leaving is a cancel: without it the server's late yes still signed the user in to
            // the server they had just walked away from.
            if signin::phase() != Phase::Editing {
                signin::reset();
            }
            signin::set_add_mode(false);
            qc::set_add_mode(false);
            fx.push(Fx::Nav(NavOp::Pop));
            fx.invalidate(crate::ui::present::Provenance::Input);
            Handled::Yes
        } else {
            Handled::No
        }
    }

    /// OK (or the pointer) landed on a row. Rows 0..3 are fields; row 3 is Connect.
    fn activate(&mut self, elem: u32, fx: &mut Effects<'_, impl AppLike>) {
        if in_quick_connect() {
            self.activate_qc(elem, fx);
            return;
        }
        if signin::blocks_form() {
            return; // an attempt is out; the form is inert until it answers
        }
        if elem == ROW_CONNECT {
            if !connectable(&self.fields) {
                // Saying WHY costs a failure line; doing nothing reads as a dead button.
                self.fail = Some(Fail::Parse);
                self.dirty = true;
            } else {
                let [url, user, pass] = &self.fields;
                if let Err(f) = signin::start(url, user, pass) {
                    self.fail = Some(f);
                } else {
                    self.fail = None;
                }
                self.dirty = true;
            }
        } else if elem == ROW_QUICK_CONNECT {
            // The code flow without the detour through Settings. Add mode is what makes this
            // screen draw the Quick Connect form. On a first boot the server list is empty, so
            // landing writes the single entry a sign-in would have written.
            // A resume still trying behind the form is retired: two flows must not both land.
            signin::reset();
            qc::set_add_mode(true);
            self.qc_fail = None;
            self.dirty = true;
        } else if (0..3).contains(&elem) {
            self.editing = Some(elem as usize);
            crate::textinput::start();
        }
        fx.invalidate(crate::ui::present::Provenance::Input);
    }

    /// OK on the Quick Connect form: row 0 edits the server field, row 1 starts the flow.
    ///
    /// Inert only while an attempt is genuinely OUT. `Phase::Failed` is documented as "the form
    /// owns the remote AND shows the reason", and the reason line this form draws says "vuelve a
    /// empezar" - which was a lie while the row refused the press: the only way to start over was
    /// dead, and so was the server field. A refusal now belongs to `Working`/`Ready` alone, the
    /// same rule the password form above applies to `Phase::Working`.
    fn activate_qc(&mut self, elem: u32, fx: &mut Effects<'_, impl AppLike>) {
        if matches!(qc::phase(), qc::Phase::Working | qc::Phase::Ready) {
            return; // an attempt is out; the form is inert until it answers
        }
        if elem == ROW_START_QC {
            if self.fields[F_SERVER].trim().is_empty() {
                self.qc_fail = Some(qc::Fail::Parse);
            } else {
                match qc::start(&self.fields[F_SERVER]) {
                    Err(f) => self.qc_fail = Some(f),
                    Ok(()) => self.qc_fail = None,
                }
            }
            self.dirty = true;
        } else if elem == F_SERVER as u32 {
            self.editing = Some(F_SERVER);
            crate::textinput::start();
        }
        fx.invalidate(crate::ui::present::Provenance::Input);
    }

}

/// The side padding of a form row: label and value stay clear of the focus plate's edge.
const PAD: f32 = 24.0;

/// The password's on-row rendering. Masked ALWAYS, including while editing: the row is drawn
/// under the system keyboard, which shows the real text itself — doubling it in clear on our
/// surface would only make shoulder-surfing easier. Dots count CHARACTERS, not bytes.
fn masked(s: &str) -> String {
    "•".repeat(s.chars().count().min(24))
}

/// The one validation this screen does without the flow: Connect needs a server and a name.
/// The password may legitimately be empty (a LAN-only account), so it is not in the rule.
fn connectable(fields: &[String; 3]) -> bool {
    !fields[F_SERVER].trim().is_empty() && !fields[F_USER].trim().is_empty()
}

/// Hover moves focus except while the text keyboard is active; clicks still focus and activate.
fn pointer_stop(
    entry: EntryId,
    elem: u32,
    rect: Rect,
    clip: Rect,
    keyboard_active: bool,
) -> Stop<u32> {
    Stop {
        key: FocusKey { entry, elem },
        rect,
        rest_rect: rect,
        clip,
        hover: if keyboard_active {
            crate::ui::screen::Hover::OnlyIfFocused
        } else {
            crate::ui::screen::Hover::Focus
        },
        activate: crate::ui::screen::Activate::Direct,
    }
}

/// What the keyboard committed, appended to the field being edited. Newlines and control
/// characters are dropped — the panel's Enter ends editing through the key path, so text
/// carrying one is paste debris, not intent.
fn commit_text(fields: &mut [String; 3], editing: Option<usize>, text: &str) -> bool {
    let Some(f) = editing else { return false };
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    if clean.is_empty() {
        return false;
    }
    fields[f].push_str(&clean);
    true
}

/// Apply the two deletion commands the key arm synthesizes from raw desktop keys.
fn delete_text(field: &mut String, edit: &crate::ui::machine::TextEdit) -> bool {
    use crate::ui::machine::TextEdit;
    match edit {
        TextEdit::Backspace => field.pop().is_some(),
        TextEdit::Clear => {
            let changed = !field.is_empty();
            field.clear();
            changed
        }
        _ => false,
    }
}

impl JfLoginScreen {
    fn end_editing(&mut self) -> bool {
        self.editing.take().is_some()
    }

    /// Enter is normalized to `Key::Ok`; consuming it here prevents the table's activation path
    /// from reopening the field after the keyboard is dismissed.
    fn close_editing_on_key(&mut self, key: crate::ui::machine::Key) -> bool {
        // BACK closes the edit too: without it the key fell into the text-edit arm below, which
        // consumed the event forever, so the add-server form could never be left with the remote
        // once a field was open (#259). The pop itself belongs to the NEXT back, the one that
        // arrives with no edit in flight.
        matches!(key, crate::ui::machine::Key::Ok | crate::ui::machine::Key::Back)
            && self.end_editing()
    }
}

/// The reason line under the narrative — one sentence per failure, worded for a couch, not a
/// console. The two address failures are told apart because their fixes are different verbs:
/// retype it, or serve it over TLS / from the LAN.
fn fail_text(f: Fail) -> &'static str {
    match f {
        Fail::Parse => {
            crate::i18n::msg::browse_jellyfin_error_address()
        }
        Fail::Plaintext => {
            crate::i18n::msg::browse_jellyfin_error_https()
        }
        Fail::Refused => crate::i18n::msg::browse_jellyfin_error_auth(),
        Fail::Unreachable => {
            crate::i18n::msg::browse_jellyfin_error_reach()
        }
    }
}

/// The reason line for a Quick Connect failure. Reuses the password form's words for the shared
/// reasons and adds the two only Quick Connect has: an old server and a poll that ran out.
fn qc_fail_text(f: qc::Fail) -> &'static str {
    match f {
        qc::Fail::Parse => crate::i18n::msg::browse_jellyfin_error_address(),
        qc::Fail::Plaintext => crate::i18n::msg::browse_jellyfin_error_https(),
        qc::Fail::Unsupported => crate::i18n::msg::browse_jellyfin_quick_connect_unsupported(),
        qc::Fail::TimedOut => crate::i18n::msg::browse_jellyfin_quick_connect_timeout(),
        qc::Fail::Refused => crate::i18n::msg::browse_jellyfin_error_auth(),
        qc::Fail::Unreachable => crate::i18n::msg::browse_jellyfin_error_reach(),
    }
}

impl crate::ui::machine::LogicalState for JfLoginScreen {
    fn write(&self, c: &mut crate::ui::machine::Canon) {
        c.u32(self.table.sel as u32);
        c.u8(self.editing.map_or(3, |f| f as u8));
        c.u8(self.fail.map_or(0, |f| f as u8 + 1));
    }
    fn probe(&self, out: &mut String) {
        out.push_str("jf_login");
    }
}

impl<H: AppLike> Machine<H> for JfLoginScreen {
    type Ev = ScreenEvent<H>;
    fn step(&mut self, ev: &Self::Ev, _cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        use crate::ui::machine::{Edge, InputKind, Key};
        match ev {
            ScreenEvent::Enter(_) => {
                self.reset_for_entry();
                Handled::Yes
            }
            ScreenEvent::Tick(t) => {
                self.spin_ms += t.dt() * 1000.0;
                // Typed text first — the frame that receives a character draws it.
                for text in crate::textinput::drain() {
                    if commit_text(&mut self.fields, self.editing, &text) {
                        self.dirty = true;
                    }
                }
                // A server that answered the LAN question fills an address field nobody typed in.
                // Only a single answer is used: choosing between servers is the viewer's call,
                // and an address already there is never replaced.
                if let Some(found) = crate::jellyfin::discovery::take() {
                    if self.fields[0].trim().is_empty() && self.editing != Some(0) {
                        if let [one] = found.as_slice() {
                            self.fields[0] = one.address.clone();
                            self.dirty = true;
                        }
                    }
                }
                // Mirror the flow's phase into the one fact the draw reads. Editing means no
                // attempt has failed since the last keypress; a stale failure is cleared the
                // moment a new attempt runs.
                if in_quick_connect() {
                    match qc::phase() {
                        qc::Phase::Working | qc::Phase::Ready => {
                            if self.qc_fail.is_some() {
                                self.qc_fail = None;
                                self.dirty = true;
                            }
                        }
                        qc::Phase::Failed(f) => {
                            if self.qc_fail != Some(f) {
                                self.qc_fail = Some(f);
                                self.dirty = true;
                            }
                        }
                        qc::Phase::Editing => {}
                    }
                } else {
                    match signin::phase() {
                        Phase::Working | Phase::Ready => {
                            if self.fail.is_some() {
                                self.fail = None;
                                self.dirty = true;
                            }
                        }
                        Phase::Failed(f) => {
                            if self.fail != Some(f) {
                                self.fail = Some(f);
                                self.dirty = true;
                            }
                        }
                        Phase::Editing => {}
                    }
                }
                if self.dirty {
                    self.rebuild();
                }
                self.table.update(t.dt(), ROW_H);
                Handled::Yes
            }
            ScreenEvent::FocusMoved { to, .. } => {
                table_focus(&mut self.table, to.elem);
                Handled::Yes
            }
            ScreenEvent::Activate(elem) => {
                // The panel's edit protocol: while a field edit is up, OK commits and closes the
                // keyboard instead of re-activating the row beneath it.
                if self.editing.is_some() {
                    self.end_editing();
                    crate::textinput::stop();
                    fx.invalidate(crate::ui::present::Provenance::Input);
                    Handled::Yes
                } else if *elem == crate::screens::registry::HEADER_CRUMB
                    && self.has_back_destination()
                {
                    self.back(fx)
                } else {
                    self.activate(*elem, fx);
                    Handled::Yes
                }
            }
            ScreenEvent::Input(input) => match input.kind {
                // While editing, Enter/OK closes in this key path; backspace/clear edit the field,
                // and BACK also commits and closes it.
                InputKind::Key { key, sym, edge: Edge::Down | Edge::Repeat, .. } => {
                    if self.close_editing_on_key(key) {
                        crate::textinput::stop();
                        fx.invalidate(crate::ui::present::Provenance::Input);
                        return Handled::Yes;
                    }
                    if let Some(f) = self.editing {
                        // Backspace/Clear arrive as ordinary keys (the on-screen keyboard's
                        // protocol). No producer emits them as typed-edit events. Repeats matter
                        // for a held delete key, while printable text still arrives as an
                        // SDL_TEXTINPUT commit drained on Tick.
                        let edit = match sym {
                            crate::ui::consts::SDLK_BACKSPACE => {
                                Some(crate::ui::machine::TextEdit::Backspace)
                            }
                            crate::ui::consts::SDLK_CLEAR => {
                                Some(crate::ui::machine::TextEdit::Clear)
                            }
                            _ => None,
                        };
                        if edit
                            .as_ref()
                            .is_some_and(|edit| delete_text(&mut self.fields[f], edit))
                        {
                            self.dirty = true;
                        }
                        fx.invalidate(crate::ui::present::Provenance::Input);
                        Handled::Yes
                    } else if key == Key::Back {
                        self.back(fx)
                    } else {
                        Handled::No
                    }
                }
                // The only producer of a text edit is `SDL_TEXTINPUT` (`app/events.rs`), and it
                // emits `TextEdit::Commit` alone. The typed text is applied by `textinput::drain`
                // on Tick. Consuming the event keeps that commit from reaching the screen below.
                crate::ui::machine::InputKind::Text(_) if self.editing.is_some() => Handled::Yes,
                _ => Handled::No,
            },
            _ => Handled::No,
        }
    }
}

impl JfLoginScreen {
    fn draw_settings<H: AppLike>(&mut self, f: &mut DrawFrame<'_, '_, H>) {
        let quick = in_quick_connect();
        let p = f.painter;
        let title = if quick {
            crate::i18n::msg::settings_servers_quick()
        } else {
            crate::i18n::msg::settings_servers_add()
        };
        page_header::draw_title(p, title);
        let dim = theme::with_a(theme::CHROME_TEXT, 0.65);
        let code = if quick { qc::code() } else { None };
        if let Some(code) = code {
            let Ok(cs) = std::ffi::CString::new(code) else { return };
            crate::ui::label::Label::new(cs.as_ptr(), 40, theme::accent())
                .face(crate::text::FontRole::InterfaceMedium)
                .v(crate::ui::label::VAlign::Middle)
                .draw(p, Rect::new(page_header::MARGIN_X, page_header::SUBTITLE_CY - 24.0, 1800.0, 48.0));
        } else {
            let explainer = if quick {
                crate::i18n::msg::browse_jellyfin_quick_connect_explainer()
            } else {
                crate::i18n::msg::browse_jellyfin_sign_in_explainer()
            };
            page_header::draw_subtitle(p, explainer, theme::with_a(theme::CHROME_TEXT, 0.72));
        }
        let fail_line = if quick {
            self.qc_fail.map(qc_fail_text)
        } else {
            self.fail.map(fail_text)
        };
        if let Some(line) = fail_line {
            if let Ok(cs) = std::ffi::CString::new(line) {
                crate::ui::label::Label::new(cs.as_ptr(), 22, theme::DANGER)
                    .v(crate::ui::label::VAlign::Middle)
                    .draw(p, Rect::new(page_header::MARGIN_X, S_FAIL_CY - 14.0, 1824.0, 28.0));
            }
        }
        let line_col = theme::with_a(theme::CHROME_TEXT, 0.1);
        let rows: Vec<&Row> = self.table.sections.iter().flat_map(|s| s.rows.iter()).collect();
        let _clip = f.clip(p, Rect::FULL);
        for (i, row) in rows.iter().enumerate() {
            let rect = self.row_rect(i);
            p.rect(Rect::new(rect.x, rect.y, rect.w, 1.0), 0.0, line_col, line_col, 0.0);
            let focused = f.cx.focus.current == Some(FocusKey { entry: self.entry, elem: i as u32 });
            if focused {
                if self.editing == Some(i) {
                    p.rect(rect, 14.0, theme::ACCENT, theme::ACCENT, 0.0);
                    p.rect(rect.inset(3.0), 11.0, self.selection_fill(), self.selection_fill(), 0.0);
                } else {
                    crate::ui::widgets::focus_plate(p, rect, 14.0);
                }
            }
            let ink = if row.dim { dim } else { theme::CHROME_TEXT };
            draw_run(p, &row.label, Rect::new(rect.x + PAD, rect.y + 29.0, rect.w - 260.0 - PAD, 26.0), 26, ink, false);
            if !row.detail.is_empty() {
                draw_run(p, &row.detail, Rect::new(rect.x + PAD, rect.y + 69.0, rect.w - 260.0 - PAD, 20.0), 20, dim, false);
            }
            let mid = rect.y + 19.0 + 73.0 * 0.5;
            let mut x = rect.x + rect.w - PAD;
            if let Some(icon) = row.ticon {
                let isz = 24.0;
                x -= isz;
                crate::ui::icons::draw(p, icon, Rect::new(x, mid - isz * 0.5, isz, isz), theme::CHROME_TEXT);
                x -= 16.0;
            }
            if let Some(value) = &row.value {
                let vink = if row.dim || row.value_dim { dim } else { theme::CHROME_TEXT };
                if let Ok(cs) = std::ffi::CString::new(value.as_str()) {
                    crate::ui::label::Label::new(cs.as_ptr(), 24, vink)
                        .h(crate::ui::label::HAlign::Right)
                        .v(crate::ui::label::VAlign::Middle)
                        .draw(p, Rect::new(rect.x + PAD, rect.y + 19.0, x - rect.x - PAD, 73.0));
                }
            }
            f.stop(p, pointer_stop(self.entry, i as u32, rect, Rect::FULL, self.editing.is_some()));
        }
        let working = if quick {
            qc::phase() == qc::Phase::Working
        } else {
            signin::phase() == Phase::Working
        };
        if working {
            let env = Env::inert();
            Spinner::new(1920.0 - page_header::MARGIN_X - 15.0, page_header::SUBTITLE_CY - 12.0, 15.0)
                .phase(self.spin_ms as u32)
                .tint(theme::TEXT_SECONDARY)
                .draw(&env, p);
        }
    }
}

impl<H: AppLike> Focusable<H> for JfLoginScreen {
    fn groups(&self, _cx: &Cx<'_, H>, out: &mut Vec<GroupSpec>) {
        let n = self.table.n_rows().max(0) as usize;
        out.push(GroupSpec {
            id: GroupId(0),
            kind: GroupKind::Column,
            seat: Seat::First,
            reachable: AxisMask::BOTH,
            edge: [EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Nav(NavOpKind::Back), EdgeRule::Screen],
            extent: Rect::new(self.row_left(), self.row_top(), 1920.0 - 2.0 * self.row_left(), n as f32 * self.row_h()),
            len: n,
            elem: ElemKind::Bare,
        });
    }
    fn group_of(&self, key: &H::Elem, _cx: &Cx<'_, H>) -> Option<GroupId> {
        (*key < self.table.n_rows().max(0) as u32).then_some(GroupId(0))
    }
    fn neighbour(&self, key: FocusKey<H::Elem>, dir: Dir, _cx: &Cx<'_, H>) -> Step<H::Elem> {
        let delta = match dir {
            Dir::Up => -1,
            Dir::Down => 1,
            _ => return Step::Edge,
        };
        let n = self.table.n_rows();
        let next = key.elem as i32 + delta;
        if next >= 0 && next < n {
            Step::Move(FocusKey { entry: key.entry, elem: next as u32 })
        } else {
            Step::Edge
        }
    }
    fn place(&self, key: &H::Elem, _cx: &Cx<'_, H>, _at: At) -> Option<Placed> {
        let i = *key as i32;
        if i < 0 || i >= self.table.n_rows() {
            return None;
        }
        let rect = self.row_rect(i as usize);
        Some(Placed { rect, rest_rect: rect, clip: Rect::FULL, index: Some(*key) })
    }
    fn reconcile(&self, want: FocusKey<H::Elem>, _cx: &Cx<'_, H>) -> FocusKey<H::Elem> {
        if want.elem >= crate::screens::registry::BAND {
            return want;
        }
        let n = self.table.n_rows().max(1) as u32;
        FocusKey { entry: want.entry, elem: want.elem.min(n - 1) }
    }
    fn seat(&self, _g: GroupId, from: Placed, _cx: &Cx<'_, H>) -> FocusKey<H::Elem> {
        let n = self.table.n_rows().max(0) as usize;
        let row = ((from.rect.cy() - self.row_top()) / self.row_h()).floor().clamp(0.0, (n.max(1) - 1) as f32);
        FocusKey { entry: self.entry, elem: row as u32 }
    }
}

impl<H: AppLike> Screen<H> for JfLoginScreen {
    fn name(&self) -> &'static str {
        // The heartbeat word stays the established login route word (spec §15.3): a different
        // spelling would unselect its fps scenes.
        super::registry::word::LOGIN
    }
    fn state(&self) -> &dyn crate::ui::machine::LogicalState {
        self
    }
    fn crumb(&self, _cx: &Cx<'_, H>) -> Option<std::borrow::Cow<'_, str>> {
        None
    }
    fn wants_back_mark(&self) -> bool {
        self.settings
    }
    fn back_control(&self, _cx: &Cx<'_, H>) -> Option<crate::ui::Rect> {
        if self.settings {
            None
        } else {
            self.has_back_destination()
                .then(crate::ui::widgets::back_control_frame)
        }
    }
    fn prepare(&mut self, _b: &mut crate::ui::frame::Budget, _cx: &Cx<'_, H>) {}
    fn draw(&mut self, f: &mut DrawFrame<'_, '_, H>) {
        // The page ground is the app's own theme surface (the mockup's #101010), never the old
        // blue sign-in gradient: this form is part of the Settings family now.
        crate::gfx::frame_clear_theme();
        if self.settings {
            self.draw_settings(f);
            return;
        }
        let p = f.painter;

        if self.has_back_destination() {
            crate::ui::widgets::draw_back_control(p, crate::ui::widgets::back_control_focused(f));
            crate::ui::widgets::back_control_stop(
                f,
                self.entry,
                crate::screens::registry::HEADER_CRUMB,
            );
        }

        let dim = theme::with_a(theme::CHROME_TEXT, 0.65);
        // Title: the Quick Connect code becomes the headline once the worker posts it.
        let quick = in_quick_connect();
        let code = if quick { qc::code() } else { None };
        if let Some(code) = code {
            draw_run(
                p,
                &code,
                Rect::new(MARGIN, TITLE_Y, 1920.0 - 2.0 * MARGIN, 48.0),
                40,
                theme::accent(),
                true,
            );
        } else {
            draw_run(
                p,
                crate::i18n::msg::browse_jellyfin_sign_in_title(),
                Rect::new(MARGIN, TITLE_Y, 1920.0 - 2.0 * MARGIN, 48.0),
                40,
                theme::TEXT_PRIMARY,
                true,
            );
        }
        let explainer = if quick {
            crate::i18n::msg::browse_jellyfin_quick_connect_explainer()
        } else {
            crate::i18n::msg::browse_jellyfin_sign_in_explainer()
        };
        draw_run(
            p,
            explainer,
            Rect::new(MARGIN, SUB_Y, 1920.0 - 2.0 * MARGIN, 30.0),
            20,
            dim,
            false,
        );
        let fail_line = if quick {
            self.qc_fail.map(qc_fail_text)
        } else {
            self.fail.map(fail_text)
        };
        if let Some(line) = fail_line {
            draw_run(
                p,
                line,
                Rect::new(MARGIN, FAIL_Y, 1920.0 - 2.0 * MARGIN, 30.0),
                20,
                theme::DANGER,
                false,
            );
        }

        // The rows: the mockup's hairline + 110px row, label 26 on the left, the value or the
        // chevron on the right, and the lavender focus plate on the focused one.
        let line_col = theme::with_a(theme::CHROME_TEXT, 0.1);
        let rows: Vec<&Row> = self.table.sections.iter().flat_map(|s| s.rows.iter()).collect();
        let _clip = f.clip(p, Rect::FULL);
        for (i, row) in rows.iter().enumerate() {
            let rect = row_rect(i);
            p.rect(Rect::new(rect.x, rect.y, rect.w, 1.0), 0.0, line_col, line_col, 0.0);
            let focused = f.cx.focus.current == Some(FocusKey { entry: self.entry, elem: i as u32 });
            if focused {
                if self.editing == Some(i) {
                    p.rect(rect, 14.0, theme::ACCENT, theme::ACCENT, 0.0);
                    p.rect(rect.inset(3.0), 11.0, self.selection_fill(), self.selection_fill(), 0.0);
                } else {
                    crate::ui::widgets::focus_plate(p, rect, 14.0);
                }
            }
            let ink = if row.dim { dim } else { theme::CHROME_TEXT };
            draw_run(p, &row.label, Rect::new(rect.x + PAD, rect.y + 29.0, rect.w - 260.0 - PAD, 26.0), 26, ink, false);
            if !row.detail.is_empty() {
                draw_run(p, &row.detail, Rect::new(rect.x + PAD, rect.y + 69.0, rect.w - 260.0 - PAD, 20.0), 20, dim, false);
            }
            let mid = rect.y + 19.0 + 73.0 * 0.5;
            let mut x = rect.x + rect.w - PAD;
            if let Some(icon) = row.ticon {
                let isz = 24.0;
                x -= isz;
                crate::ui::icons::draw(p, icon, Rect::new(x, mid - isz * 0.5, isz, isz), theme::CHROME_TEXT);
                x -= 16.0;
            }
            if let Some(value) = &row.value {
                let vink = if row.dim || row.value_dim { dim } else { theme::CHROME_TEXT };
                if let Ok(cs) = std::ffi::CString::new(value.as_str()) {
                    crate::ui::label::Label::new(cs.as_ptr(), 24, vink)
                        .h(crate::ui::label::HAlign::Right)
                        .v(crate::ui::label::VAlign::Middle)
                        .draw(p, Rect::new(rect.x + PAD, rect.y + 19.0, x - rect.x - PAD, 73.0));
                }
            }
            f.stop(p, pointer_stop(self.entry, i as u32, rect, Rect::FULL, self.editing.is_some()));
        }
        let working = if quick {
            qc::phase() == qc::Phase::Working
        } else {
            signin::phase() == Phase::Working
        };
        if working {
            let env = Env::inert();
            Spinner::new(1920.0 - MARGIN - 15.0, TITLE_Y + 24.0, 15.0)
                .phase(self.spin_ms as u32)
                .tint(theme::TEXT_SECONDARY)
                .draw(&env, p);
        }
    }
    fn render(&self) -> crate::ui::screen::RenderStrategy {
        crate::ui::screen::RenderStrategy::Page
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row_controls(screen: &JfLoginScreen) -> Vec<(u32, Rect)> {
        (0..screen.table.n_rows()).map(|i| (i as u32, row_rect(i as usize))).collect()
    }

    /// The cross-build artifact gate refuses a binary with a private IP baked in, and these
    /// example strings ARE shipped in it. The example address has to stay a non-routable shape
    /// (a .local host name), never a real LAN octet - the literals below are the four-dot quad
    /// patterns the gate scans for.
    #[test]
    fn the_example_address_carries_no_private_ip_literal() {
        let private_octets = [
            "192.168.", "10.0.", "10.1.", "172.16.", "172.17.", "172.18.", "172.19.", "172.20.",
            "172.21.", "172.22.", "172.23.", "172.24.", "172.25.", "172.26.", "172.27.", "172.28.",
            "172.29.", "172.30.", "172.31.",
        ];
        for s in [crate::i18n::msg::browse_jellyfin_hint_address(), fail_text(Fail::Parse)] {
            for octet in private_octets {
                assert!(
                    !s.contains(octet),
                    "{s:?} still carries the private prefix {octet:?}"
                );
            }
        }
    }

    #[test]
    fn the_password_masks_by_character_and_caps() {
        assert_eq!(masked(""), "");
        assert_eq!(masked("señoría"), "•••••••"); // ñ and í are one dot each
        assert_eq!(masked(&"x".repeat(40)), "•".repeat(24));
    }

    #[test]
    fn connect_needs_a_server_and_a_name_but_not_a_password() {
        let mut f: [String; 3] = Default::default();
        assert!(!connectable(&f));
        f[F_SERVER] = "  ".into();
        f[F_USER] = "gleb".into();
        assert!(!connectable(&f), "whitespace is not a server address");
        f[F_SERVER] = "192.168.1.20:8096".into();
        assert!(connectable(&f), "an empty password can be the truth on a LAN account");
    }

    #[test]
    fn every_login_field_has_a_pointer_stop_matching_its_drawn_row() {
        use crate::ui::hit::{HitMap, pointer_gaps};
        use crate::ui::machine::{EntryId, FocusKey};

        // `JfLoginScreen::new` reads the process-global add-server modes, so a test that leaves
        // Quick Connect armed would build the two-row code form here instead of the password form.
        let _serial = crate::testlock::serial();
        let _modes = ResetModes::new();
        let screen = JfLoginScreen::new(EntryId(9));
        let rows = row_controls(&screen);
        assert_eq!(rows.len(), 5, "three edit fields, Connect and the code row need stops");
        let r0 = rows[0].1;
        assert_eq!((r0.x, r0.y, r0.w, r0.h), (MARGIN, ROW_TOP, 1920.0 - 2.0 * MARGIN, ROW_H),
            "the rows sit at the mockup's 72px margin, 110px high, under the title");

        let mut hit = HitMap::new();
        hit.fill(
            rows.iter()
                .map(|&(i, rect)| {
                    pointer_stop(EntryId(9), i, rect, Rect::FULL, screen.editing.is_some())
                })
                .collect(),
        );
        hit.swap();
        let controls: Vec<_> = rows
            .iter()
            .map(|&(i, rect)| {
                (
                    FocusKey {
                        entry: EntryId(9),
                        elem: i,
                    },
                    rect,
                )
            })
            .collect();
        assert!(pointer_gaps(&mut hit, EntryId(9), &controls).is_empty());
    }

    #[test]
    fn pointer_hover_moves_focus_when_keyboard_is_inactive() {
        use crate::ui::hit::{HitMap, PointerKind};
        use crate::ui::machine::{EntryId, FocusKey};

        let screen = JfLoginScreen::new(EntryId(9));
        let rows = row_controls(&screen);
        let mut hit = HitMap::new();
        hit.fill(
            rows.iter()
                .map(|&(i, rect)| {
                    pointer_stop(EntryId(9), i, rect, Rect::FULL, screen.editing.is_some())
                })
                .collect(),
        );
        hit.swap();

        let selected = FocusKey { entry: EntryId(9), elem: F_SERVER as u32 };
        let target = FocusKey { entry: EntryId(9), elem: F_USER as u32 };
        let rect = rows.iter().find(|(elem, _)| *elem == target.elem).unwrap().1;
        let (x, y) = (rect.cx(), rect.cy());

        let moved = hit.resolve(Some(EntryId(9)), PointerKind::Move, x, y, Some(selected));
        assert_eq!(moved.hit, Some(target));
        assert_eq!(moved.focus, Some(target), "idle hover should move focus");

        let clicked = hit.resolve(Some(EntryId(9)), PointerKind::Click, x, y, Some(selected));
        assert_eq!(clicked.focus, Some(target), "a click must still move focus");
        assert_eq!(clicked.activate.map(|(key, _)| key), Some(target));
    }

    #[test]
    fn pointer_hover_keeps_focus_while_keyboard_is_active() {
        use crate::ui::hit::{HitMap, PointerKind};
        use crate::ui::machine::{EntryId, FocusKey};

        let mut screen = JfLoginScreen::new(EntryId(9));
        screen.editing = Some(F_SERVER);
        let rows = row_controls(&screen);
        let mut hit = HitMap::new();
        hit.fill(
            rows.iter()
                .map(|&(i, rect)| {
                    pointer_stop(EntryId(9), i, rect, Rect::FULL, screen.editing.is_some())
                })
                .collect(),
        );
        hit.swap();

        let selected = FocusKey {
            entry: EntryId(9),
            elem: F_SERVER as u32,
        };
        let target = FocusKey {
            entry: EntryId(9),
            elem: F_USER as u32,
        };
        let rect = rows
            .iter()
            .find(|(elem, _)| *elem == target.elem)
            .unwrap()
            .1;
        let (x, y) = (rect.cx(), rect.cy());

        let moved = hit.resolve(Some(EntryId(9)), PointerKind::Move, x, y, Some(selected));
        assert_eq!(moved.hit, Some(target));
        assert_eq!(
            moved.focus, None,
            "hover must not steal focus while editing"
        );

        let clicked = hit.resolve(Some(EntryId(9)), PointerKind::Click, x, y, Some(selected));
        assert_eq!(
            clicked.focus,
            Some(target),
            "clicks still move focus while editing"
        );
        assert_eq!(clicked.activate.map(|(key, _)| key), Some(target));
    }

    #[test]
    fn editing_a_text_field_uses_a_distinct_subtle_selection_fill() {
        let mut screen = JfLoginScreen::new(EntryId(9));
        assert_eq!(screen.selection_fill(), theme::FOCUS_PLATE);
        screen.editing = Some(F_SERVER);
        assert_eq!(screen.selection_fill(), theme::TABLE_FIELD_EDITING_FILL);
        let max_channel_delta = theme::TABLE_FIELD_EDITING_FILL
            .iter()
            .zip(theme::FOCUS_PLATE)
            .map(|(editing, focused)| (*editing - focused).abs())
            .fold(0.0f32, f32::max);
        assert!(
            max_channel_delta >= 0.1,
            "editing tint should be visibly distinct"
        );
        // The row's label and value stay light while editing, so the fill has to stay dark (#648).
        let luma = |c: [f32; 4]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        assert!(
            luma(theme::CHROME_TEXT) - luma(theme::TABLE_FIELD_EDITING_FILL) > 0.6,
            "what is being typed must be readable"
        );
    }

    #[test]
    fn enter_closes_text_editing_and_leaves_focus_on_the_field() {
        use crate::ui::machine::Key;

        let mut screen = JfLoginScreen::new(EntryId(9));
        screen.table.sel = F_USER as i32;
        screen.editing = Some(F_USER);

        assert!(screen.close_editing_on_key(Key::Ok));
        assert_eq!(screen.editing, None);
        assert_eq!(screen.table.sel, F_USER as i32, "focus stays parked for hover");
        assert_eq!(screen.selection_fill(), theme::FOCUS_PLATE, "the editing cue is removed");
        assert!(!screen.close_editing_on_key(Key::Ok), "a closed field is not reopened");

        screen.editing = Some(F_USER);
        assert!(!screen.close_editing_on_key(Key::Down));
        assert_eq!(screen.editing, Some(F_USER), "navigation keys do not dismiss editing");
    }

    #[test]
    fn back_closes_text_editing_so_the_next_back_can_pop() {
        use crate::ui::machine::Key;

        // #259: with a field open, BACK used to be eaten by the text-edit arm and the add-server
        // form could not be left at all. BACK ends the edit, and only the NEXT one pops.
        let mut screen = JfLoginScreen::new(EntryId(9));
        screen.table.sel = F_SERVER as i32;
        screen.editing = Some(F_SERVER);

        assert!(screen.close_editing_on_key(Key::Back));
        assert_eq!(screen.editing, None);
        assert_eq!(screen.table.sel, F_SERVER as i32, "focus stays on the field it edited");
        assert!(!screen.close_editing_on_key(Key::Back), "the next BACK is the screen's pop, not a second edit close");
    }

    #[test]
    fn committed_text_drops_control_characters() {
        let mut fields: [String; 3] = Default::default();
        assert!(commit_text(&mut fields, Some(F_SERVER), "192.168.\n1.20"));
        assert_eq!(fields[F_SERVER], "192.168.1.20");
        // …and with no edit in flight, text is dropped rather than smeared across field 0.
        assert!(!commit_text(&mut fields, None, "junk"));
        assert_eq!(fields[F_SERVER], "192.168.1.20");
    }

    #[test]
    fn backspace_deletes_one_unicode_character_and_clear_empties_the_field() {
        use crate::ui::machine::TextEdit;

        let mut value = "mañana".to_owned();
        assert!(delete_text(&mut value, &TextEdit::Backspace));
        assert_eq!(value, "mañan");
        assert!(delete_text(&mut value, &TextEdit::Clear));
        assert!(value.is_empty());
        assert!(!delete_text(&mut value, &TextEdit::Backspace));
    }

    struct LoginHost;

    impl crate::ui::machine::Host for LoginHost {
        type Arg = super::super::family::SettingsPage;
        type Fx = super::super::registry::AppFx;
        type Msg = super::super::registry::AppMsg;
        type Elem = u32;
        type Views<'a> = ();
        type Init = super::super::family::NoInit;
        type Memory = ();
    }

    struct ResetModes;

    impl ResetModes {
        fn new() -> Self {
            signin::set_add_mode(false);
            signin::set_phase_for_test(Phase::Editing);
            qc::set_add_mode(false);
            qc::set_phase_for_test(qc::Phase::Editing);
            Self
        }
    }

    impl Drop for ResetModes {
        fn drop(&mut self) {
            signin::set_add_mode(false);
            signin::set_phase_for_test(Phase::Editing);
            qc::set_add_mode(false);
            qc::set_phase_for_test(qc::Phase::Editing);
        }
    }

    fn set_flow(quick: bool, on: bool) {
        signin::set_add_mode(!quick && on);
        qc::set_add_mode(quick && on);
    }

    fn login_cx(measure: &dyn crate::ui::machine::Measure) -> Cx<'_, LoginHost> {
        Cx {
            views: (),
            tick: crate::ui::machine::Tick::default(),
            measure,
            press: crate::ui::machine::PressRead::default(),
            focus: crate::ui::machine::FocusRead::default(),
            owner: crate::ui::machine::InputOwner::Entry(EntryId(9)),
        }
    }

    fn draw_login(
        screen: &mut JfLoginScreen,
        frame: &mut DrawFrame<'_, '_, LoginHost>,
    ) -> Vec<(u64, Rect)> {
        use crate::ui::frame::backdrop::{self, Sources};
        use std::{cell::RefCell, rc::Rc};
        let sources = Rc::new(RefCell::new(Sources::default()));
        sources.borrow_mut().begin(Vec::new());
        let _walk = backdrop::discover(sources.clone());
        crate::ui::draw_census::capture(|| {
            crate::gfx::without_frame_clear(|| Screen::<LoginHost>::draw(screen, frame));
        })
    }

    fn login_step(
        screen: &mut JfLoginScreen,
        event: ScreenEvent<LoginHost>,
        context: &Cx<'_, LoginHost>,
    ) -> (Handled, Vec<crate::ui::machine::Stamped<LoginHost>>) {
        let mut out = Vec::new();
        let mut present = crate::ui::present::Present::new();
        let mut fx = Effects::new(
            &mut out,
            crate::ui::machine::MachineId::Instance(crate::ui::machine::InstanceId(9)),
            &mut present,
        );
        let handled = Machine::<LoginHost>::step(screen, &event, context, &mut fx);
        drop(fx);
        (handled, out)
    }

    fn physical_back() -> ScreenEvent<LoginHost> {
        use crate::ui::machine::{Edge, InputEvent, InputKind, Key, Source, Tick};
        ScreenEvent::Input(InputEvent {
            at: Tick::default(),
            source: Source::Replay,
            kind: InputKind::Key {
                key: Key::Back,
                sym: 0,
                wcode: 0,
                edge: Edge::Down,
                at_edge: false,
            },
        })
    }

    fn pop_count(out: &[crate::ui::machine::Stamped<LoginHost>]) -> usize {
        out.iter().filter(|event| matches!(&event.fx, Fx::Nav(NavOp::Pop))).count()
    }

    fn back_is_drawn(ops: &[(u64, Rect)], origin: Rect) -> bool {
        ops.iter().any(|(tag, rect)| {
            *tag == 10 && [rect.x, rect.y, rect.w, rect.h] == [origin.x, origin.y, origin.w, origin.h]
        })
    }

    fn back_stop(frame: &DrawFrame<'_, '_, LoginHost>, origin: Rect) -> bool {
        frame.stops().iter().any(|stop| {
            stop.key.elem == crate::screens::registry::HEADER_CRUMB
                && [stop.rect.x, stop.rect.y, stop.rect.w, stop.rect.h]
                    == [origin.x, origin.y, origin.w, origin.h]
        })
    }

    fn back_origin(_screen: &JfLoginScreen) -> Rect {
        crate::ui::widgets::back_control_frame()
    }

    #[test]
    fn settings_add_login_leaves_the_back_mark_to_the_strip() {
        let _serial = crate::testlock::serial();
        let _modes = ResetModes::new();
        let measure = crate::ui::fixture::FixtureMeasure;
        for quick in [false, true] {
            set_flow(quick, true);
            let mut screen = JfLoginScreen::new(EntryId(9));
            assert!(Screen::<LoginHost>::wants_back_mark(&screen), "the strip publishes the Back mark");
            let context = login_cx(&measure);
            let mut hit_frame = DrawFrame::new(&context, crate::ui::Painter::root());
            draw_login(&mut screen, &mut hit_frame);
            assert!(
                hit_frame.stops().iter().all(|s| s.key.elem != crate::screens::registry::HEADER_CRUMB),
                "quick={quick}: the page itself draws no Back stop; the bar's Back mark owns it"
            );
        }
    }

    #[test]
    fn visible_back_activation_matches_the_physical_pop() {
        let _serial = crate::testlock::serial();
        let _modes = ResetModes::new();
        let measure = crate::ui::fixture::FixtureMeasure;
        for quick in [false, true] {
            set_flow(quick, true);
            let mut pointer = JfLoginScreen::new(EntryId(9));
            let (_, pointer_out) = login_step(
                &mut pointer,
                ScreenEvent::Activate(crate::screens::registry::HEADER_CRUMB),
                &login_cx(&measure),
            );
            assert_eq!(pop_count(&pointer_out), 1, "quick={quick}: pointer Back pops once");
            assert!(!signin::add_mode() && !qc::add_mode(), "pointer Back leaves add mode");

            set_flow(quick, true);
            let mut remote = JfLoginScreen::new(EntryId(9));
            let (_, remote_out) = login_step(&mut remote, physical_back(), &login_cx(&measure));
            assert_eq!(pop_count(&remote_out), 1, "quick={quick}: physical Back pops once");
            assert!(!signin::add_mode() && !qc::add_mode(), "physical Back leaves add mode");
        }
    }

    #[test]
    fn destinationless_login_has_no_back_control_or_pop() {
        let _serial = crate::testlock::serial();
        let _modes = ResetModes::new();
        let measure = crate::ui::fixture::FixtureMeasure;
        for quick in [false, true] {
            let mut screen = JfLoginScreen::new(EntryId(9));
            if quick {
                qc::set_add_mode(true);
            }
            let context = login_cx(&measure);
            let mut frame = DrawFrame::new(&context, crate::ui::Painter::recording());
            let ops = draw_login(&mut screen, &mut frame);
            assert!(!back_is_drawn(&ops, back_origin(&screen)), "quick={quick}: boot has no Back to paint");
            let mut hit_frame = DrawFrame::new(&context, crate::ui::Painter::root());
            draw_login(&mut screen, &mut hit_frame);
            assert!(!back_stop(&hit_frame, back_origin(&screen)), "quick={quick}: boot has no invisible Back hit-stop");
            let (_, pointer_out) = login_step(
                &mut screen,
                ScreenEvent::Activate(crate::screens::registry::HEADER_CRUMB),
                &context,
            );
            assert_eq!(pop_count(&pointer_out), 0, "quick={quick}: no phantom pointer pop");
            let (_, remote_out) = login_step(&mut screen, physical_back(), &context);
            assert_eq!(pop_count(&remote_out), 0, "quick={quick}: boot Back stays inside the flow");
            qc::set_add_mode(false);
        }
    }

    /// **RED FIRST (owner, on his set): "no tira hacia atrás, no puedo salir de esa config".**
    ///
    /// The Quick Connect leg answered BACK with a bare cancel flag and `Handled::Yes` whenever the
    /// phase was not `Editing`. A cancelled poll lands as `Failed(TimedOut)` - also not `Editing` -
    /// so from that moment every BACK press cancelled an attempt that was already over, the press
    /// was spent, and the screen stayed. With OK inert in the same phase the form had no exit at
    /// all. BACK now stops the attempt, resets the flow to `Editing` (so the form is alive again)
    /// and pops, on the same press.
    #[test]
    fn back_leaves_the_quick_connect_form_after_its_poll_died() {
        let _serial = crate::testlock::serial();
        let _modes = ResetModes::new();
        let measure = crate::ui::fixture::FixtureMeasure;
        set_flow(true, true);
        let mut screen = JfLoginScreen::new(EntryId(9));
        let context = login_cx(&measure);
        qc::set_phase_for_test(qc::Phase::Failed(qc::Fail::TimedOut));

        let (handled, out) = login_step(&mut screen, physical_back(), &context);
        assert_eq!(handled, Handled::Yes);
        assert_eq!(pop_count(&out), 1, "BACK leaves the form it was pushed over");
        assert_eq!(qc::phase(), qc::Phase::Editing, "and the flow is no longer pinned");
        assert!(!qc::add_mode(), "add-server mode is disarmed");
    }

    /// The same press while the poll is genuinely out: stop it, reset the flow, and leave.
    #[test]
    fn back_leaves_the_quick_connect_form_while_the_poll_is_out() {
        let _serial = crate::testlock::serial();
        let _modes = ResetModes::new();
        let measure = crate::ui::fixture::FixtureMeasure;
        set_flow(true, true);
        let mut screen = JfLoginScreen::new(EntryId(9));
        let context = login_cx(&measure);
        qc::set_phase_for_test(qc::Phase::Working);

        let (_, out) = login_step(&mut screen, physical_back(), &context);
        assert_eq!(pop_count(&out), 1, "an in-flight fetch never traps the page");
        assert_eq!(qc::phase(), qc::Phase::Editing);
    }

    /// The password add-server form has the same contract: BACK is a way out while its fetch is
    /// out, and it is still a way out when that fetch never comes back. The key handler answers
    /// BACK before the `Working` gate that makes the form inert to OK, so the press is not spent.
    #[test]
    fn back_leaves_the_add_server_form_while_its_fetch_is_out() {
        let _serial = crate::testlock::serial();
        let _modes = ResetModes::new();
        let measure = crate::ui::fixture::FixtureMeasure;
        set_flow(false, true);
        let mut screen = JfLoginScreen::new(EntryId(9));
        let context = login_cx(&measure);
        signin::set_phase_for_test(Phase::Working);

        // The visible control says the same thing the remote does, in that same phase.
        assert!(Screen::<LoginHost>::wants_back_mark(&screen), "the bar's Back mark stays visible while the fetch is out");

        let (handled, out) = login_step(&mut screen, physical_back(), &context);
        assert_eq!(handled, Handled::Yes);
        assert_eq!(pop_count(&out), 1, "an in-flight fetch never traps the form");
        assert!(!signin::add_mode(), "and the add-server mode is disarmed");
        assert_eq!(signin::phase(), Phase::Editing, "and the attempt is retired, not left to land");
    }

    /// The failure line says "vuelve a empezar", so the row and the field must answer OK again
    /// once an attempt has failed: `Failed` is documented as the phase where the form owns the
    /// remote. Before this, only `Working` did, and the reason line pointed at a dead control.
    #[test]
    fn settings_add_form_wears_the_shared_bar_back_and_content_rows() {
        let _serial = crate::testlock::serial();
        let _modes = ResetModes::new();
        let measure = crate::ui::fixture::FixtureMeasure;
        set_flow(false, true);
        let mut screen = JfLoginScreen::new(EntryId(9));
        assert!(screen.settings, "add-server is the settings layout");
        assert!(screen.fields.iter().all(|f| f.is_empty()), "a new server starts blank");
        let context = login_cx(&measure);
        let mut frame = DrawFrame::new(&context, crate::ui::Painter::root());
        draw_login(&mut screen, &mut frame);
        assert!(Screen::<LoginHost>::wants_back_mark(&screen), "the shared bar publishes the Back mark");
        assert!(frame.stops().iter().all(|s| s.key.elem != crate::screens::registry::HEADER_CRUMB),
            "the page itself registers no Back stop");
        let row0 = screen.row_rect(0);
        assert_eq!((row0.x, row0.y, row0.w, row0.h),
            (page_header::MARGIN_X, S_ROW_TOP, 1920.0 - 2.0 * page_header::MARGIN_X, S_ROW_H));
    }

    #[test]
    fn the_failed_quick_connect_form_answers_ok_again() {
        let _serial = crate::testlock::serial();
        let _modes = ResetModes::new();
        let measure = crate::ui::fixture::FixtureMeasure;
        set_flow(true, true);
        let mut screen = JfLoginScreen::new(EntryId(9));
        let context = login_cx(&measure);
        qc::set_phase_for_test(qc::Phase::Failed(qc::Fail::Unreachable));

        let (handled, _) = login_step(&mut screen, ScreenEvent::Activate(F_SERVER as u32), &context);
        assert_eq!(handled, Handled::Yes);
        assert_eq!(
            screen.editing,
            Some(F_SERVER),
            "the server field opens for editing after a failed attempt"
        );

        screen.editing = None;
        qc::set_phase_for_test(qc::Phase::Working);
        let (_, _) = login_step(&mut screen, ScreenEvent::Activate(F_SERVER as u32), &context);
        assert_eq!(screen.editing, None, "…and stays inert while an attempt is really out");
    }
}
