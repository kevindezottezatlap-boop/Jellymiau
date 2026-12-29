//! **THE LEFT ROAD, EXECUTED** (§7.3 step 2 + rule 9) — the one road into this surface that
//! no test ran end to end.
//!
//! The BACK road is executed: `app/bridge.rs`'s
//! `the_settings_surface_owns_input_and_walks_its_own_stack` drives a real `Dispatcher`, the
//! real surface and real `Key::Back` presses, root → Legal → back → root → dismissed. LEFT is
//! supposed to mean the same thing — "LEFT returns to the index, and only a second LEFT
//! leaves the family", which `ui/legal.rs`'s
//! `right_enters_a_document_and_left_walks_all_the_way_back_out` pinned for the legacy screens
//! and which went out of the tree WITH that module in phase 5b — and after the port it was
//! true only as the COMPOSITION of three links, each tested somewhere else and never together:
//!
//!  1. the table/document groups declare `EdgeRule::Nav(NavOpKind::Back)` on their LEFT edge
//!     (`ui::table_screen`'s own tests, and `screens::legal`'s, assert the edge array),
//!  2. `dispatch::after_step` turns that outcome into a synthetic `Key::Back` down with
//!     `at_edge: true` delivered to the input OWNER (`dispatch::edge_back_tests`, against a
//!     hand-built screen that counts BACKs and decrements an integer "depth"),
//!  3. `RouteSurface` walks its own `NavStack` on a BACK and declines one at its root (the
//!     tests in `settings_root_navigation_tests.rs`, which hand-feed `Key::Back` with
//!     `at_edge: false` and have no engine at all).
//!
//! Every link can stay green while the chain is broken, because no link's test contains the
//! next one's subject: link 2's owner is not this surface, and link 3's harness cannot
//! produce an edge. That is not hypothetical — link 2 IS a repair, of an engine shortcut that
//! sent the edge straight to `Navigation::back` and so dismissed the whole surface where a
//! BACK press had walked its stack (`after_step`'s own comment). This module runs the chain:
//! a real `Dispatcher`, a real `RouteSurface` presented into it as an `Opaque` modal, a real
//! LEFT through the real engine, and the two ends of the rule asserted — at depth the inner
//! stack pops and the surface stays up, at the root the surface is dismissed.
//!
//! **The link still not executed here is the DOCUMENT's own LEFT.** Reaching a Legal document
//! takes a second press, and at that depth the edge rule is `DocumentFocus`'s rather than the
//! table's — a different link 1, with links 2 and 3 identical (the surface sees a BACK and
//! pops, whatever declared the edge). `screens::legal`'s `a_document_s_left_edge_is_back_to_
//! the_index` grades that declaration on its own. What is proven below is the index level:
//! one LEFT back to the Settings root, a second one out of the family.
//!
//! The bundle is the family's own inner host, which is what makes this possible from this
//! file at all: `InnerHost` is a complete `Host` (`screens::family`) AND satisfies `AppLike`,
//! so `Dispatcher<InnerHost>` mounts the same `RouteSurface` the bridge does. The app's real
//! bundle (`app/bridge.rs`'s `AppHost`) cannot be named here — its `Arg` carries the legacy
//! `Route`, which is `app`-private — so what this cannot see is the app's own mounter and
//! nothing else; the dispatcher, the engine, the containers and the surface are the shipping
//! ones.

use super::*;
#[allow(unused_imports)]
use super::test_support::*;
use crate::screens::registry::{self, AppFx, AppMsg};
use crate::ui::containers::modal::{Phase, Style};
use crate::ui::dispatch::{CxParts, Dispatcher, NoTap, Rig, Split};
use crate::ui::fixture::{key, tick, FixtureMeasure};
use crate::ui::machine::{InputOwner, TimerId};
use crate::ui::present::Present;

/// The dispatcher's own mounter: the surface for anything but [`SettingsPage::Servers`],
/// which stands in for whatever page the application has UNDER Settings. The root stack
/// needs a body and this test is not about which one; the server list is the family's most
/// inert page (a table of what is already configured, no async work of its own).
struct SurfaceMounter;

impl Mounter<InnerHost> for SurfaceMounter {
    fn mount(
        &mut self,
        id: InstanceId,
        arg: &SettingsPage,
        _ret: &ReturnState<u32>,
        cx: &Cx<'_, InnerHost>,
        fx: &mut Effects<'_, InnerHost>,
    ) -> Box<dyn Screen<InnerHost>> {
        // `mount` is handed the mounting body's OWN entry as `cx.owner`
        // (`Dispatcher::mount`), and the surface must be built with it: every `FocusKey`
        // its pages mint carries that entry, and the engine matches on it.
        let entry = match cx.owner {
            InputOwner::Entry(e) => e,
            _ => EntryId(0),
        };
        match arg {
            SettingsPage::Servers => mount_page(entry, SettingsPage::Servers, cx, fx),
            other => Box::new(RouteSurface::new(entry, id, Family::Settings, *other,
                crate::catalog::HubsSnapshot::empty_for_test().view())),
        }
    }
}

struct SurfaceRig {
    mounter: SurfaceMounter,
    measure: FixtureMeasure,
    stores: crate::stores::Stores,
    directory: crate::stores::browse::DirectorySnapshot,
    /// How many times BACK reached the root of the ROOT stack (the platform's Home).
    roots: u32,
    preference_commands: Vec<registry::PreferenceCmd>,
}

impl SurfaceRig {
    fn new() -> Self {
        Self {
            mounter: SurfaceMounter,
            measure: FixtureMeasure,
            stores: crate::stores::Stores::default(),
            directory: Default::default(),
            roots: 0,
            preference_commands: Vec::new(),
        }
    }
}

impl Rig<InnerHost> for SurfaceRig {
    fn split(&mut self) -> Split<'_, InnerHost> {
        self.stores.capture_browse(&mut self.directory);
        Split {
            mounter: &mut self.mounter,
            views: self.directory.view(),
            measure: &self.measure,
        }
    }
    fn deliver(
        &mut self,
        _to: MachineId,
        _msg: &AppMsg,
        _parts: &CxParts<u32>,
        _fx: &mut Effects<'_, InnerHost>,
    ) -> Handled {
        Handled::No
    }
    fn timer(
        &mut self,
        _owner: MachineId,
        _id: TimerId,
        _parts: &CxParts<u32>,
        _fx: &mut Effects<'_, InnerHost>,
    ) {
    }
    fn app_fx(
        &mut self,
        _from: MachineId,
        effect: AppFx,
        _parts: &CxParts<u32>,
        _out: &mut Effects<'_, InnerHost>,
    ) {
        if let AppFx::Preferences(command) = effect { self.preference_commands.push(command); }
    }
    fn log(&mut self, _line: &str) {}
    fn prepare(&mut self, _b: &mut Budget, _present: &mut Present) {}
    fn ls2_pump(&mut self) {}
    fn opaque_route(&mut self, _bound: bool) {}
    fn clear_opaque_region(&mut self) {}
    fn now_us(&self) -> u64 {
        0
    }
    fn back_at_root(&mut self) {
        self.roots += 1;
    }
}

/// **`draw: false` on every frame, and it is not an optimisation.** `RouteSurface::draw`
/// paints — a scrim, the ground, then each body — and painting measures text through
/// SDL2_ttf and issues GL calls, neither of which a host unit build has. Steps 1–9 are
/// what this module grades (ingest, the engine, the drain, the nav commit), and step 10
/// is the only one it cannot run. The prepare pass still runs, which is safe: every
/// `prepare` in this family is empty.
fn frame(
    d: &mut Dispatcher<InnerHost>,
    rig: &mut SurfaceRig,
    ms: u32,
    inputs: Vec<crate::ui::machine::InputEvent<u32>>,
) {
    d.frame_with(rig, tick(ms), inputs, vec![], &mut NoTap, false);
}

/// A booted dispatcher with an `Opaque` Settings surface presented over the root page,
/// and the surface's entry id.
fn opened() -> (Dispatcher<InnerHost>, SurfaceRig, EntryId) {
    let mut d: Dispatcher<InnerHost> = Dispatcher::new();
    let mut rig = SurfaceRig::new();
    d.request(MachineId::Nav, NavOp::Root(SettingsPage::Servers));
    frame(&mut d, &mut rig, 0, vec![]);
    d.nav.next_style = Style::Opaque { snapshot: true };
    d.request(MachineId::Nav, NavOp::Present(SettingsPage::Root));
    frame(&mut d, &mut rig, 16, vec![]);
    let id = d
        .nav
        .modals
        .top()
        .expect("the surface is presented")
        .entry
        .id;
    (d, rig, id)
}

/// The surface's own `LogicalState::probe` — the path it is standing on, which is the
/// only view of the inner stack a caller outside this file has (the container hands out
/// `&dyn Screen`, so there is no downcast to a `RouteSurface`).
fn path(d: &Dispatcher<InnerHost>, id: EntryId) -> String {
    let mut s = String::new();
    d.nav
        .entry(id)
        .unwrap()
        .inst
        .as_ref()
        .unwrap()
        .screen
        .state()
        .probe(&mut s);
    s
}

/// Seat focus on the surface's Nth element as the test's PREMISE. Without it the first
/// direction key is spent by `move_dir`'s no-focus fallback, which seats and returns
/// `Moved` and never reaches an edge rule — the assertion would then be about seating
/// rather than about the rule under test.
fn seat(d: &mut Dispatcher<InnerHost>, id: EntryId, elem: u32) {
    d.set_focus(Some(FocusKey { entry: id, elem }));
}

fn consent_opened_on(
    page: SettingsPage,
    mut rig: SurfaceRig,
) -> (Dispatcher<InnerHost>, SurfaceRig, EntryId) {
    let mut d = Dispatcher::new();
    d.request(MachineId::Nav, NavOp::Root(SettingsPage::Servers));
    frame(&mut d, &mut rig, 0, vec![]);
    d.nav.next_style = Style::Opaque { snapshot: true };
    d.request(MachineId::Nav, NavOp::Present(page));
    frame(&mut d, &mut rig, 16, vec![]);
    let id = d.nav.modals.top().unwrap().entry.id;
    (d, rig, id)
}

#[test]
fn composed_owner_favourites_footer_survives_left_down_and_idle_frames() {
    let _g = crate::testlock::serial();
    let _session = scratch_session("composed-owner-favourites");
    struct ResetSources;
    impl Drop for ResetSources {
        fn drop(&mut self) {
            crate::registry::reset_for_test();
        }
    }
    let _reset = ResetSources;
    crate::registry::reset_for_test();
    let a = crate::registry::ServerId::from_raw(0);
    let b = crate::registry::ServerId::from_raw(1);
    // The existing fixture pins client identities and marks sections/counts complete:
    // the real Onboard Tick can poll discovery without spawning network work.
    let mut rig = SurfaceRig::new();
    rig.stores.browse.borrow_mut().seed_registered_table_for_test([a, b]);
    rig.stores.capture_browse(&mut rig.directory);
    let pins = rig.directory.view().favorite_sections().to_vec();
    let (mut d, mut rig, id) = consent_opened_on(SettingsPage::Favourites, rig);
    seat(&mut d, id, 0);
    frame(&mut d, &mut rig, 32, vec![key(Key::Ok, tick(32))]); // local draft only
    for (round, direction) in [Key::Left, Key::Down].into_iter().enumerate() {
        let ms = 48 + round as u32 * 32;
        let screen = &d.nav.entry(id).unwrap().inst.as_ref().unwrap().screen;
        let mut groups = Vec::new();
        screen.groups(&cx_with(None, rig.directory.view()), &mut groups);
        let table = groups.iter().find(|g| g.id == GroupId(0)).unwrap();
        assert!(table.len > 0, "actual Favourites rows must exist");
        assert!(groups.iter().any(|g| g.id == GroupId(1) && g.len == 1), "draft offers Done");
        seat(&mut d, id, table.len as u32 - 1);
        frame(&mut d, &mut rig, ms, vec![key(direction, tick(ms))]);
        assert_eq!(d.focus().unwrap().elem, registry::BAND, "{direction:?} reaches Done after reconciliation");
        frame(&mut d, &mut rig, ms + 16, vec![]);
        assert_eq!(d.focus().unwrap().elem, registry::BAND);
    }
    rig.stores.capture_browse(&mut rig.directory);
    assert_eq!(rig.directory.view().favorite_sections(), pins,
        "draft navigation cannot persist pins");
    assert_eq!(d.nav.input_owner(), Some(InputOwner::Entry(id)));
}

/// LEFT on the server picker pops back to the Jellyfin root without dismissing Settings.
#[test]
fn left_inside_the_family_pops_the_inner_stack_and_never_dismisses_the_surface() {
    let _g = crate::testlock::serial();
    let _sess = scratch_session("composed-left-inner");
    let (mut d, mut rig, id) = opened();
    assert!(path(&d, id).starts_with("settings/root:"), "{}", path(&d, id));

    seat(&mut d, id, 0);
    frame(&mut d, &mut rig, 32, vec![key(Key::Ok, tick(32))]);
    assert!(path(&d, id).contains("/servers:"), "OK opened the server picker: {}", path(&d, id));

    seat(&mut d, id, 0);
    frame(&mut d, &mut rig, 48, vec![key(Key::Left, tick(48))]);
    let p = path(&d, id);
    assert!(!p.contains("/servers:"), "LEFT popped the picker: {p}");
    assert!(p.starts_with("settings/root:"), "and landed on the Settings root: {p}");
    assert_ne!(d.nav.modals.top().unwrap().phase, Phase::Closing);
    assert_eq!(d.nav.input_owner(), Some(InputOwner::Entry(id)));
    assert_eq!(rig.roots, 0, "nothing reached the platform");
}

/// **The composition, at the surface's own root — the two LEFTs.** The first LEFT off a row
/// reaches the rail (the page's declared link beats the table's `Nav(Back)` edge); the second,
/// off the rail's own left edge, is declined by the surface (`Handled::No`), becomes the
/// dispatcher's `pending_back` and is resolved at the same frame's nav commit by dismissing the
/// whole surface.
#[test]
fn left_at_the_surfaces_own_root_dismisses_it() {
    let _g = crate::testlock::serial();
    let _sess = scratch_session("composed-left-root");
    let (mut d, mut rig, id) = opened();
    seat(&mut d, id, 0);
    frame(&mut d, &mut rig, 32, vec![key(Key::Left, tick(32))]);
    assert!(
        path(&d, id).starts_with("settings/root:"),
        "the first LEFT stays on the page: {}",
        path(&d, id)
    );
    assert_ne!(d.nav.modals.top().unwrap().phase, Phase::Closing, "surface stays open");
    let rail = 0x5000_0000_u32;
    assert!(
        d.focus().is_some_and(|k| k.elem >= rail && k.elem < rail + 16),
        "LEFT off the first row lands on the rail beside it: {:?}",
        d.focus()
    );
    frame(&mut d, &mut rig, 48, vec![key(Key::Left, tick(48))]);
    assert!(
        path(&d, id).starts_with("settings/root:"),
        "the stack never moved: {}",
        path(&d, id)
    );
    assert_eq!(
        d.nav.modals.top().unwrap().phase,
        Phase::Closing,
        "the rail's LEFT edge refusal became the container's BACK, in the same frame"
    );
    assert_ne!(
        d.nav.input_owner(),
        Some(InputOwner::Entry(id)),
        "input left with it"
    );
    assert_eq!(
        rig.roots, 0,
        "a surface dismissal is not the platform's BACK"
    );
}

/// The drawn row index of the page row carrying `label` — the page's own row order is its
/// business, so a test names a row by what it says.
fn row_of(label: &str) -> u32 {
    let mut page = RootPage::new(EntryId(0));
    for group in Group::ALL {
        page.show_section(group);
        if let Some(i) = page
            .table
            .sections
            .iter()
            .flat_map(|s| s.rows.iter())
            .position(|r| r.label == label)
        {
            return i as u32;
        }
    }
    panic!("no row labelled {label}")
}

/// Drive the real keys from the surface's first row to `stop`'s section: LEFT reaches the rail,
/// DOWN walks the stops, RIGHT enters the section and seats its first control.
fn goto_section(d: &mut Dispatcher<InnerHost>, rig: &mut SurfaceRig, _id: EntryId, stop: usize) {
    let mut ms = 28;
    frame(d, rig, ms, vec![key(Key::Left, tick(ms))]);
    ms += 16;
    for _ in 0..stop {
        frame(d, rig, ms, vec![key(Key::Down, tick(ms))]);
        ms += 16;
    }
    frame(d, rig, ms, vec![key(Key::Right, tick(ms))]);
    ms += 16;
    frame(d, rig, ms, vec![]);
}

/// Parent and picker share the surface entry and table group. A remembered parent row must not
/// replace the saved option when entering, and a remembered option must not replace the parent
/// row on return. Drive the real engine: checking TableView::sel before its Enter effect runs
/// cannot observe either leak.
#[test]
fn playback_picker_seats_the_saved_option_and_restores_its_parent_row() {
    let _g = crate::testlock::serial();
    let _sess = scratch_session("composed-playback-picker-seat");
    let previous_quality = crate::route::quality();
    let previous_mode = crate::route::direct_play_mode();
    crate::route::restore_quality(crate::route::Quality::P480);
    crate::route::restore_direct_play_mode(crate::route::DirectPlayMode::Auto);
    let quality = row_of(crate::i18n::msg::settings_playback_quality());
    let saved = crate::route::available_quality_ladder()
        .iter()
        .position(|q| *q == crate::route::Quality::P480)
        .expect("the ladder offers P480") as u32;
    for back in [Key::Back, Key::Left] {
        let (mut d, mut rig, id) = opened();
        goto_section(&mut d, &mut rig, id, Group::Playback.index());
        // A real DOWN/UP gives the engine an explicit parent cursor on the quality row.
        seat(&mut d, id, quality);
        frame(&mut d, &mut rig, 32, vec![key(Key::Down, tick(32))]);
        frame(&mut d, &mut rig, 48, vec![key(Key::Up, tick(48))]);
        assert_eq!(d.focus(), Some(FocusKey { entry: id, elem: quality }));
        frame(&mut d, &mut rig, 64, vec![key(Key::Ok, tick(64))]);
        assert_eq!(d.focus(), Some(FocusKey { entry: id, elem: saved }),
            "the quality picker opens at saved P480, not the parent's remembered row");
        frame(&mut d, &mut rig, 80, vec![]);
        assert_eq!(d.focus(), Some(FocusKey { entry: id, elem: saved }));
        frame(&mut d, &mut rig, 96, vec![key(back, tick(96))]);
        assert_eq!(d.focus(), Some(FocusKey { entry: id, elem: quality }),
            "{back:?} restores the quality row, not the picker's remembered option");
        assert_eq!(d.nav.input_owner(), Some(InputOwner::Entry(id)));
        assert_eq!(crate::route::quality(), crate::route::Quality::P480,
            "leaving the picker does not change the saved preference");
    }
    crate::route::restore_quality(previous_quality);
    crate::route::restore_direct_play_mode(previous_mode);
}


/// The warning uses engine-owned Control presses, not bare table activation. A complete OK
/// down/up pair must confirm its focused answer, after entering through the real table flow.
#[test]
fn force_warning_engine_focus_confirms_only_the_chosen_answer() {
    use crate::ui::machine::{Edge, InputKind};
    let _g = crate::testlock::serial();
    let _sess = scratch_session("composed-force-warning");
    let previous = crate::route::direct_play_mode();
    crate::route::restore_direct_play_mode(crate::route::DirectPlayMode::Auto);
    let ok = |ms| {
        let down = key(Key::Ok, tick(ms));
        let mut up = down.clone();
        if let InputKind::Key { edge, .. } = &mut up.kind { *edge = Edge::Up; }
        vec![down, up]
    };
    let direct = row_of(crate::i18n::msg::settings_playback_direct_play());
    for confirm in [false, true] {
        let (mut d, mut rig, id) = opened();
        goto_section(&mut d, &mut rig, id, Group::Playback.index());
        seat(&mut d, id, direct);
        frame(&mut d, &mut rig, 32, vec![key(Key::Down, tick(32))]);
        frame(&mut d, &mut rig, 40, vec![key(Key::Up, tick(40))]);
        assert_eq!(d.focus(), Some(FocusKey { entry: id, elem: direct }));
        frame(&mut d, &mut rig, 48, ok(48));
        assert!(path(&d, id).contains("picker=Some(DirectPlay)"));
        frame(&mut d, &mut rig, 64, vec![key(Key::Down, tick(64))]);
        frame(&mut d, &mut rig, 80, ok(80));
        assert_eq!(d.focus(), Some(FocusKey { entry: id, elem: registry::ALERT }),
            "opening Force always seats Cancel and consumes the picker input");
        assert!(rig.preference_commands.is_empty());
        if confirm {
            frame(&mut d, &mut rig, 96, vec![key(Key::Right, tick(96))]);
            assert_eq!(d.focus(), Some(FocusKey { entry: id, elem: registry::ALERT + 1 }));
        }
        frame(&mut d, &mut rig, 112, ok(112));
        // A Control's pressed animation may defer its commit until it has reached its dip.
        for ms in (128..=448).step_by(16) { frame(&mut d, &mut rig, ms, vec![]); }
        // Cancel leaves the picker open on the option that asked, which is the row the engine
        // re-seats; confirming closes it back onto the page's Direct Play row.
        let landed = if confirm { direct } else { 1 };
        assert_eq!(d.focus(), Some(FocusKey { entry: id, elem: landed }));
        assert!(!path(&d, id).contains("confirm=true"), "the chosen answer closes the warning");
        if confirm {
            assert!(matches!(rig.preference_commands.pop(), Some(registry::PreferenceCmd::DirectPlay {
                mode: crate::route::DirectPlayMode::Forced, ..
            })), "Enable Force emits the admitted persistence request");
        } else {
            assert!(rig.preference_commands.is_empty(), "Cancel must never request persistence");
        }
        assert_eq!(crate::route::direct_play_mode(), crate::route::DirectPlayMode::Auto,
            "the composed fixture executes no live persistence");
    }
    crate::route::restore_direct_play_mode(previous);
}

