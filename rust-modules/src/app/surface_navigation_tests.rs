//! Route/chrome identity and the surface architecture: profile/card menus, Settings and
//! player panels, and the heartbeat word each mounted screen reports.

use super::*;
use crate::ui::machine::Chrome;
use crate::ui::screen::ScreenArg;
use crate::screens::player::HudPolicy;
#[allow(unused_imports)]
use super::test_support::*;
use super::test_support::{frame, every_route};

#[test]
fn content_instances_compare_item_identity_and_keep_distinct_entries() {
    let a = AppArg::Content(ContentArg::Detail { sid: crate::registry::ServerId::UNSET, rk: "1001".into() });
    let b = AppArg::Content(ContentArg::Detail { sid: crate::registry::ServerId::UNSET, rk: "1002".into() });
    assert_eq!(a.id(), b.id());
    assert!(!a.same_instance(&b));
    assert!(a.same_instance(&a.clone()));
    assert!(!a.same_instance(&AppArg::Home), "a page with an identity is never a bare page");
}

#[test]
fn a_page_arg_wears_the_chrome_its_own_table_says() {
    for r in every_route() {
        let want = match r {
            AppArg::Home | AppArg::Library | AppArg::Search => Chrome::TabBar,
            // The detail page has no bar and keeps the clock (the reference strips the bar).
            AppArg::Content(ContentArg::Detail { .. }) => Chrome::Clock,
            _ => Chrome::None,
        };
        assert_eq!(r.chrome(), want, "{}", super::super::words::route_word(&r));
    }
    assert_eq!(AppArg::Settings(SettingsPage::Root).chrome(), Chrome::TabBar);
    // …and the root payload is a boot address, never an identity: the two Settings arguments
    // below are ONE screen, which is what stops a dev boot target minting a second surface.
    assert!(AppArg::Settings(SettingsPage::Root).same_instance(&AppArg::Settings(SettingsPage::Servers)));
}

/// **Every route mounts a screen that NAMES the heartbeat word** (§15.2).
///
/// This was an assertion over the retired route-word page's `name()` — a claim about a type
/// nothing mounted, which by phase 10 graded the one screen impl that was never on screen.
/// The intent moves onto the screens that ARE mounted: the mounter is asked for each route's
/// argument and the instance it builds must answer with the word `route_word` gives that
/// route. It is graded against `route_word(r)` and not against `route_word(page_of(r))`
/// because `page_of` is gone with the two routes that made it more than the identity: since
/// phase 10 the profile and card menus are SURFACES, their words are the overlay alphabet's
/// (`overlay_word`), and `every_route()` is nine pages with nothing to fold.
#[test]
fn every_route_mounts_a_screen_that_names_the_heartbeat_word() {
    let _g = crate::testlock::serial();
    for r in every_route() {
        let mut d = Dispatcher::<AppHost>::new();
        let mut rig = Bridge::for_test(|| 0);
        let (word, _) = frame(&mut d, &mut rig, r.clone(), tick(0), vec![]);
        assert_eq!(
            word,
            super::super::words::route_word(&r),
            "{} mounted {:?}",
            super::super::words::route_word(&r),
            d.top_screen().map(|s| s.name())
        );
    }
}

#[test]
fn a_store_command_through_the_dispatcher_steps_the_store_and_notifies_the_page() {
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    let _ = rig.stores.take_notices();
    // **This used to also assert the retired route-word page's generic notice COUNTER, and
    // cannot any more.** Search left that population with the phase 7 cutover
    // and `Player` with phase 9, and `Account`/`ItemMenu` never had a page of their own —
    // `page_of` maps each to its host, which is an owned screen. So what this grades is the
    // half that is still observable here: a store command emitted as an `Fx::App` is applied
    // in the DRAIN, exactly once, and a direct `apply` is not applied a second time by it.
    // The delivery of the resulting `StoreChanged` to a page is graded where the page can be
    // seen — `ui::dispatch`'s own fixture pages, and each owned screen's store arm.
    let route = AppArg::Player;
    frame(&mut d, &mut rig, route.clone(), tick(0), vec![]);
    assert_eq!(d.top_screen().map(|s| s.name()), Some("player"));
    let before = rig.stores.gen(StoreId::Search);
    d.emit(
        MachineId::Nav,
        Fx::App(AppFx::Store(StoreId::Search, StoreCmd::Search(crate::stores::search::SearchCmd::Reset))),
    );
    frame(&mut d, &mut rig, route.clone(), tick(1), vec![]);
    assert_eq!(rig.stores.gen(StoreId::Search), before + 1, "the store was stepped in the drain");
    frame(&mut d, &mut rig, route.clone(), tick(2), vec![]);
    assert_eq!(rig.stores.gen(StoreId::Search), before + 1, "and exactly once");
    let g = rig.stores.gen(StoreId::Search);
    d.emit(
        MachineId::Nav,
        Fx::Deliver(
            MachineId::Store(StoreId::Browse.ord()),
            Delivery::Machine(AppMsg::Store(StoreCmd::Search(crate::stores::search::SearchCmd::Reset))),
        ),
    );
    frame(&mut d, &mut rig, route.clone(), tick(4), vec![]);
    assert_eq!(rig.stores.gen(StoreId::Search), g);
}


/// **An app switch parks the tree; it does not tear the session's page history down.**
///
/// RED FIRST (D1). The 0x103/0x106 lifecycle used to `suspend()` the tree and then write
/// `route = Home`, which `sync_page` turned into a `NavOp::Root(Home)` — unwinding the player
/// entry AND the detail page it was launched from — and the foreground arm wrote
/// `route = Player`, minting a FRESH entry over a stack that was now just Home. The playback
/// SESSION survived that (it is `player::machine`'s, not the container's) and `App.play_from`
/// survived it (a separate field), which is exactly why nothing caught it: the two pieces of
/// state that would have noticed were both mirrors kept outside the tree.
///
/// With one authority they are not, so the park has to be real. `PlayerScreen.origin` is the
/// entry beneath the player, and an exit is a `PopTo` of it — both of which are meaningless if
/// a background destroys the entry.
///
/// Observed RED before the lifecycle arms stopped writing a route: after foreground the stack
/// was `[home, player]` with two fresh ids, so the origin an exit would pop to was Home
/// rather than the detail page the session was launched from.
#[test]
fn an_app_switch_parks_the_page_stack_and_gives_the_same_entries_back() {
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]);
    frame(&mut d, &mut rig, detail_arg("1001"), tick(1), vec![]);
    let origin = d.nav.top_page().map(|e| e.id).expect("the page the session is launched from");
    frame(&mut d, &mut rig, AppArg::Player, tick(2), vec![]);
    let player = d.nav.top_page().map(|e| e.id).expect("the player page");
    assert_eq!(d.nav.tabs.stack.depth(), 3);

    // BACKGROUND (0x103/0x104): the tree is parked. Nothing about the page stack moves.
    background(&mut d);
    frame(&mut d, &mut rig, AppArg::Player, tick(3), vec![]);
    assert!(d.nav.suspended, "the tree knows it is parked");
    assert_eq!(d.nav.tabs.stack.depth(), 3, "a park is not a teardown");

    // FOREGROUND (0x105/0x106).
    foreground(&mut d);
    frame(&mut d, &mut rig, AppArg::Player, tick(4), vec![]);
    assert!(!d.nav.suspended);
    assert_eq!(
        d.nav.top_page().map(|e| e.id), Some(player),
        "the SAME player entry came back, not a fresh one",
    );
    assert_eq!(
        d.nav.tabs.stack.under_top().map(|e| e.id), Some(origin),
        "…standing on the page it was launched from, so an exit still lands there",
    );
}

/// **Every test in this module that calls [`frame`] must hold `testlock::serial()`, even when
/// it asserts nothing about the stores.** `frame`'s second act is
/// `crate::stores::take_notices()`, which DRAINS a process-global dirty flag — so a test that
/// merely walks the nav tree still consumes whatever notice another test was about to observe.
/// This one had no guard until 2026-09-07 and stole
/// `a_store_command_through_the_dispatcher_steps_the_store_and_notifies_the_page`'s notice at
/// roughly one run in five, which surfaced there as `home notices=0` — a failure in the other
/// test, in the other direction, that reads exactly like an ordering bug in the bridge and is
/// not one. Note that `Bridge`'s `Drop` is NOT the answer to this class (see its doc): a leaked
/// counter outlives a guard, whereas a drained notice is a pure interleaving and the lock is
/// precisely what fixes it. **The rule is asserted now, not merely written here** — see
/// [`frame_with_results`], which every frame passes through; it was stated in this comment for
/// a month and broken from `app::mod` anyway, through `every_surface_word`.
#[test]
fn route_flips_preserve_content_and_player_origin_entries() {
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    assert_eq!(frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]).0, "home");
    assert_eq!(d.nav.tabs.stack.depth(), 1);
    let home = d.nav.top_page().map(|e| e.id);
    assert_eq!(frame(&mut d, &mut rig, AppArg::Home, tick(1), vec![]).0, "home");
    assert_eq!(d.nav.top_page().map(|e| e.id), home, "a steady route mints nothing");
    assert_eq!(frame(&mut d, &mut rig, detail_arg("1001"), tick(2), vec![]).0, "detail");
    assert_eq!(d.nav.tabs.stack.depth(), 2, "Detail preserves its legacy Home origin");
    assert_ne!(d.nav.top_page().map(|e| e.id), home);
    let detail = d.nav.top_page().map(|e| e.id);
    let body = d.top_page();
    assert_eq!(
        frame(&mut d, &mut rig, AppArg::Player, tick(3), vec![]).0,
        "player"
    );
    assert_eq!(d.top_screen().map(|s| s.render()), Some(crate::ui::screen::RenderStrategy::VideoPlane));
    assert_eq!(d.nav.tabs.stack.depth(), 3);
    frame(&mut d, &mut rig, detail_arg("1001"), tick(4), vec![]);
    assert_eq!(d.nav.top_page().map(|e| e.id), detail);
    assert_eq!(d.top_page(), body, "player return uncovers the same Detail instance");
}

/// **A player exit whose origin entry is GONE must still land on the EXISTING Home entry, not a
/// freshly minted one.**
///
/// `playback::return_from_player`'s no-origin/identityless fallback and `bridge::nav_pop_to`'s
/// own stale-entry fallback both used to read `nav_root(Home)` — which was correct back when
/// `Root` meant "unwind to the root, covering rather than retiring it" (§`nav.rs`'s old row), but
/// `NavOp::Root` is now a TRUE replace (`stack.rs`'s Root arm): it retires every entry, Home's own
/// root included, and mints a fresh one — losing whatever focus/scroll memory that Home entry
/// carried, for a fallback whose whole point is "there is nowhere better to go, so stay put on
/// Home". `nav_select_tab` is the fix: it `PopTo`s the root that is already there instead of
/// replacing it. Origin going missing is not exotic — an entry evicted past `NavStack::CAP` or a
/// whole branch torn down (a profile switch, a signed-out reset) both leave a player screen
/// holding an `EntryId` nothing on the stack answers to any more; simulated here directly rather
/// than by actually pushing 16 pages, since the fallback does not care HOW the entry went away.
#[test]
fn player_exit_with_a_gone_origin_returns_to_the_existing_home_entry() {
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]);
    let home = d.nav.top_page().map(|e| e.id).expect("Home mounted");
    frame(&mut d, &mut rig, detail_arg("1001"), tick(1), vec![]);
    let x = d.nav.top_page().map(|e| e.id).expect("X (Detail) mounted");
    assert_eq!(d.nav.tabs.stack.depth(), 2, "[Home, X]");

    super::super::playback::enter_player(&mut d, &mut rig, super::super::playback::Origin::Here, None);
    super::frame(&mut d, &mut rig, tick(2), vec![]);
    assert_eq!(d.nav.tabs.stack.depth(), 3, "[Home, X, Player]");
    assert_eq!(
        player(&d).and_then(|p| p.origin).map(|o| o.entry),
        Some(x),
        "the player recorded X as where it returns to"
    );

    // X's entry is gone — evicted past CAP, or its branch torn down — while Player is still up.
    d.nav.tabs.stack.entries.retain(|e| e.id != x);
    assert_eq!(d.nav.tabs.stack.depth(), 2, "[Home, Player] — X is gone");

    super::super::playback::return_from_player(&mut d);
    super::frame(&mut d, &mut rig, tick(3), vec![]);

    assert_eq!(
        d.nav.top_page().map(|e| e.id),
        Some(home),
        "the fallback lands on the EXISTING Home entry, not a re-minted one"
    );
    assert_eq!(d.nav.tabs.stack.depth(), 1, "Player left with nothing standing in for the gone X");
}

/// **Leaving the player while one of its panels is still up** — EOS, the Stop key, or an Info
/// press that navigates — and the page has to follow the route in the SAME frame.
///
/// `playback::exit_player` performs its two acts before the loop's `bridge::frame`: it parks a
/// `NavOp::Dismiss` for every open panel (`dismiss_player_overlays`) and then flips the route
/// to the origin page. Both reach the dispatcher through the one queue, so the frame that
/// carries the new route also carries a parked SURFACE op — which `sync_page`'s guard read as
/// "a page navigation is already in flight" and skipped the page sync for, leaving the tree's
/// top page on `player` under a route that already said `home`.
///
/// Reproduced on the simulator by `tests/player_shots.sh`, whose clip reaches EOS with the Info
/// card open: `assertion failed: the tree's top page names the committed route, left: "player",
/// right: "home"` at `frame_with_results`'s `debug_assert_eq!`.
#[test]
fn leaving_the_player_with_a_panel_up_returns_the_page_in_the_route_s_own_frame() {
    use crate::screens::player::overlay::OverlayKind;
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]);
    let home = d.nav.top_page().map(|e| e.id);
    assert_eq!(frame(&mut d, &mut rig, AppArg::Player, tick(1), vec![]).0, "player");
    open_player_overlay(crate::route::idle_session_for_test(), crate::stores::metadata::MetadataStore::default().view(), &mut d, OverlayKind::Info);
    frame(&mut d, &mut rig, AppArg::Player, tick(2), vec![]);
    assert!(player_overlay_up(&d), "the panel is on the player page's own ModalStack");
    // …`exit_player`'s own order: the panels are dismissed, then the route is the origin's.
    dismiss_player_overlays(&mut d);
    assert_eq!(frame(&mut d, &mut rig, AppArg::Home, tick(3), vec![]).0, "home");
    assert_eq!(d.nav.top_page().map(|e| e.id), home, "…and it is the origin page, not a new one");
    assert!(!player_overlay_up(&d), "the panel left with the page that hosted it");
}

/// **Issue #163**: the diagnostics ("Stats for nerds") panel painted over the player's own
/// overlay panels — sharpest with `More`, since that popover carries the very toggle the panel
/// answers to, so a viewer who turned Stats on from `More` had no way back to the control that
/// turns it off. `bridge::player_diagnostics_visible` is the decision `app/run.rs`'s player
/// branch gates `app.diagnostics.draw()` on; this exercises it directly against the real
/// `ModalStack`, across all four overlay kinds — the bug generalizes to `Tracks`/`Info`/
/// `Chapters` too, since each is anchored well inside the panel's near-full-width rect.
#[test]
fn player_diagnostics_hide_behind_any_open_player_overlay() {
    use crate::screens::player::overlay::OverlayKind;
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    let mut t = 0u32;
    let mut next = |d: &mut Dispatcher<AppHost>| {
        t += 1;
        frame(d, &mut rig, AppArg::Player, tick(t), vec![])
    };
    next(&mut d);
    assert!(
        player_diagnostics_visible(&d),
        "nothing is open yet — the panel draws as it always did"
    );
    for kind in [
        OverlayKind::Tracks { tab: 0 },
        OverlayKind::Info,
        OverlayKind::Chapters,
        OverlayKind::More { quality: false },
    ] {
        open_player_overlay(
            crate::route::idle_session_for_test(),
            crate::stores::metadata::MetadataStore::default().view(),
            &mut d,
            kind,
        );
        next(&mut d);
        assert!(
            !player_diagnostics_visible(&d),
            "{kind:?} is open — the panel that carries its own controls must stay reachable"
        );
        dismiss_player_overlays(&mut d);
        // The dismissed surface fades rather than vanishing (`ModalStack::dismiss` — `Phase::
        // Closing` until its own spring `settled()`), so `player_overlay_up` — and therefore
        // this predicate — keeps answering "up" for a run of frames after the request. Drive
        // enough of them that the fade actually finishes before asking again.
        for _ in 0..200 {
            next(&mut d);
            if player_diagnostics_visible(&d) {
                break;
            }
        }
        assert!(
            player_diagnostics_visible(&d),
            "{kind:?} closed — the panel draws again once the dismiss fade settles"
        );
    }
}

/// Phase 5b: the Settings surface is PRESENTED on the tree, owns input from its first frame,
/// names the heartbeat word of its top page, walks its own stack on BACK (root → Legal →
/// back → root) and only then lets the container dismiss it — with the app's page untouched.
#[test]
fn the_settings_surface_owns_input_and_walks_its_own_stack() {
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]);
    assert!(d.owns_input(), "Home is an owned page too");
    let home_owner = d.nav.input_owner();
    open_settings(&mut d);
    frame(&mut d, &mut rig, AppArg::Home, tick(1), vec![]);
    assert!(d.owns_input());
    assert_eq!(overlay_word(&d), Some("settings"));
    assert_ne!(d.nav.input_owner(), home_owner, "Settings takes input from its Home host");
    assert!(host_frozen(&d));
    // OK on the first row opens the Jellyfin server picker.
    let mut t = 2;
    let mut press = |d: &mut Dispatcher<AppHost>, rig: &mut Bridge, key: Key| {
        let ev = script_key(key, tick(t));
        frame(d, rig, AppArg::Home, tick(t), ev);
        t += 1;
        frame(d, rig, AppArg::Home, tick(t), vec![]);
        t += 1;
    };
    press(&mut d, &mut rig, Key::Ok);
    assert_eq!(overlay_word(&d), Some("servers"), "OK opened the server picker");
    press(&mut d, &mut rig, Key::Back);
    assert_eq!(overlay_word(&d), Some("settings"), "BACK popped the inner stack");
    assert!(settings_up(&d));
    press(&mut d, &mut rig, Key::Back);
    assert_eq!(
        d.nav.modals.top().map(|s| s.phase),
        Some(Phase::Closing),
        "BACK at the surface's own root dismisses it"
    );
    assert_eq!(d.nav.tabs.stack.depth(), 1, "the app's page never moved");
}

/// The Settings surface's stack, walked from a test with the CURRENT page named on every frame.
///
/// `frame` takes the route to be on top and drives it there, so passing `Home` while a pushed page
/// is up would root the tree back to Home - the very navigation these tests are about. This reads
/// the argument the tree actually holds, which is a no-op for `show_page`, and keeps the closure
/// from having to know which page each press will leave behind.
struct SettingsWalk<'a> {
    d: &'a mut Dispatcher<AppHost>,
    rig: &'a mut Bridge,
    t: u32,
}

impl SettingsWalk<'_> {
    fn settle(&mut self) {
        let top = self.d.top_arg().cloned().unwrap_or(AppArg::Home);
        frame(self.d, self.rig, top, tick(self.t), vec![]);
        self.t += 1;
    }

    fn press(&mut self, key: Key) {
        let top = self.d.top_arg().cloned().unwrap_or(AppArg::Home);
        frame(self.d, self.rig, top, tick(self.t), script_key(key, tick(self.t)));
        self.t += 1;
        self.settle();
    }
}

/// Clears the two add-server flags and the Quick Connect phase however the test leaves them.
struct AddServerModes;

impl AddServerModes {
    fn new() -> Self {
        Self::clear();
        Self
    }
    fn clear() {
        crate::jellyfin::signin::set_add_mode(false);
        crate::jellyfin::quick_connect::set_add_mode(false);
        crate::jellyfin::quick_connect::set_phase_for_test(crate::jellyfin::quick_connect::Phase::Editing);
    }
}

impl Drop for AddServerModes {
    fn drop(&mut self) {
        Self::clear();
    }
}

/// **RED FIRST (owner, on his set): Settings → a new server → BACK does nothing.**
///
/// The add-server form is a page PUSHED over the Settings surface, and the surface underneath is
/// covered for as long as it is up. Two things have to be true for BACK to be a way out and only
/// one of them was: the login screen has to answer BACK (it does, in add-server mode), and the
/// covered surface has to come back when the page pops. This drives the real key ladder, the real
/// container and the real screen, so a regression in either half fails here rather than on the
/// television.
#[test]
fn back_leaves_the_add_server_form_that_settings_pushed() {
    let _g = crate::testlock::serial();
    let _modes = AddServerModes::new();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]);
    open_settings(&mut d);
    let mut walk = SettingsWalk { d: &mut d, rig: &mut rig, t: 1 };
    walk.settle();
    assert!(settings_up(walk.d));
    walk.press(Key::Ok);
    assert_eq!(overlay_word(walk.d), Some("servers"), "OK opened the server picker");
    // With no configured servers the picker's first item is *+ Añadir servidor*, which pushes the
    // add page inside the Settings surface with the password mode armed.
    walk.press(Key::Ok);
    assert_eq!(overlay_word(walk.d), Some("login"), "the add page is up inside Settings");
    assert!(crate::jellyfin::signin::add_mode(), "add-server mode is armed");
    assert!(!crate::jellyfin::quick_connect::add_mode(), "quick connect is disarmed");

    walk.press(Key::Back);
    assert!(settings_up(walk.d), "the surface stays up");
    assert_eq!(overlay_word(walk.d), Some("servers"), "on the page that asked");
    assert!(!crate::jellyfin::signin::add_mode(), "add-server mode is disarmed");
}

/// **RED FIRST (owner, on his set): the Quick Connect form after its poll died.**
///
/// Same shape as the add-server path, one leg further: BACK cancelled the poll and answered the
/// press without leaving, and a cancelled poll lands as `Failed(TimedOut)` - a phase in which BACK
/// cancelled again and OK did nothing at all. The screen was a dead end. Driven here through the
/// real key ladder, with the phase an attempt produces.
#[test]
fn back_leaves_the_quick_connect_form_after_its_poll_died() {
    let _g = crate::testlock::serial();
    let _modes = AddServerModes::new();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]);
    open_settings(&mut d);
    let mut walk = SettingsWalk { d: &mut d, rig: &mut rig, t: 1 };
    walk.settle();
    // The root opens on Cuenta y servidor's first row (*Perfil y servidor*), whose OK opens the
    // servers page. With no configured servers its items are *+ Añadir servidor* and *Conexión
    // rápida*; RIGHT reaches the quick pill, whose OK pushes the add page in quick mode.
    walk.press(Key::Ok);
    assert_eq!(overlay_word(walk.d), Some("servers"), "OK opened the server picker");
    walk.press(Key::Right);
    walk.press(Key::Ok);
    assert_eq!(overlay_word(walk.d), Some("login"), "the quick form is up inside Settings");
    assert!(crate::jellyfin::quick_connect::add_mode(), "quick connect is armed");

    // What the worker's cancelled poll leaves behind.
    crate::jellyfin::quick_connect::set_phase_for_test(
        crate::jellyfin::quick_connect::Phase::Failed(crate::jellyfin::quick_connect::Fail::TimedOut),
    );
    walk.press(Key::Back);
    assert!(settings_up(walk.d), "the surface is back");
    assert_eq!(overlay_word(walk.d), Some("servers"), "on the page that asked");
    assert_eq!(
        crate::jellyfin::quick_connect::phase(),
        crate::jellyfin::quick_connect::Phase::Editing,
        "the flow is not left pinned in the phase that trapped it"
    );
}

/// **Phase 10: the profile menu is a SURFACE over the page whose chip was pressed.**
///
/// `Route::Account { over: BarHost }` existed to answer three questions the container answers
/// for free, and this test is those three: the page under the panel does not change, the panel
/// owns input, and the heartbeat names the pair as `route=<host> overlay=account` rather than
/// as one route word for three different screens. Driven over all three bar-wearing hosts,
/// because the whole reason the route grew an `over` field was that a press on the Library's
/// chip used to cut the page underneath to Home.
#[test]
fn the_profile_menu_is_a_surface_over_the_page_whose_chip_was_pressed() {
    let _g = crate::testlock::serial();
    for (route, word) in [
        (AppArg::Home, "home"),
        (AppArg::Library, "library"),
        (AppArg::Search, "search"),
    ] {
        let mut d = Dispatcher::<AppHost>::new();
        let mut rig = Bridge::for_test(|| 0);
        frame(&mut d, &mut rig, route.clone(), tick(0), vec![]);
        let host = d.nav.top_page().expect("a host page").id;
        let host_owner = d.nav.input_owner();
        open_account_menu(&mut d);
        let (top, _) = frame(&mut d, &mut rig, route.clone(), tick(1), vec![]);

        assert!(account_menu_up(&d), "{word}: the chip's press presented the menu");
        assert_eq!(
            d.nav.top_page().map(|e| e.id),
            Some(host),
            "{word}: a surface is presented OVER the top page and never replaces it"
        );
        assert_eq!(top, word, "{word}: the heartbeat's route= is still the HOST's word");
        assert_eq!(overlay_word(&d), Some("account"));
        assert_ne!(
            d.nav.input_owner(),
            host_owner,
            "{word}: the menu takes input from its host"
        );
        // `Style::Sheet` — the page beneath is frozen AND cached, which is what
        // `host_page_updates`'s deleted `Route::Account` arm and `Popover::caching_host()`
        // used to say in two places.
        assert_eq!(d.host_policy(), (HostUpdate::Frozen, HostRender::Cached), "{word}");

        // …and BACK dismisses the surface without moving the page.
        let ev = script_key(Key::Back, tick(2));
        frame(&mut d, &mut rig, route.clone(), tick(2), ev);
        assert_eq!(
            d.nav.modals.top().map(|s| s.phase),
            Some(Phase::Closing),
            "{word}: BACK dismisses the menu"
        );
        assert_eq!(d.nav.top_page().map(|e| e.id), Some(host), "{word}: …and nothing else");
    }
}

/// **The card menu is a surface over the page the hold happened on, and the page stays put.**
///
/// `Route::ItemMenu { over: MenuHost }` is what this replaces, and every claim below is a bug
/// that shape could produce. The route was a UNIT variant meaning "Home, plus the panel" until
/// a second card surface existed; naming the host fixed the cut-to-Home but left the page's
/// identity, its chrome, its focus and its trail answers all derived through `page_of` from a
/// route that was not the page. A surface is presented OVER the top page and never replaces
/// it, so there is nothing to name, nothing to close back to, and no second answer to keep in
/// step.
///
/// Driven on all five card surfaces' routes at once, because the six-variant enum's whole
/// failure mode was per-host and silent — a page falling through to Home's draw, a tab bar
/// disappearing mid-hold — and the assertion that catches it is the same one each time.
#[test]
fn the_card_menu_is_a_surface_over_the_page_the_hold_happened_on() {
    let _g = crate::testlock::serial();
    for (route, word) in [
        (AppArg::Home, "home"),
        (AppArg::Library, "library"),
        (AppArg::Search, "search"),
        (detail_arg("1001"), "detail"),
        (person_arg("9"), "person"),
    ] {
        let mut d = Dispatcher::<AppHost>::new();
        let mut rig = Bridge::for_test(|| 0);
        frame(&mut d, &mut rig, route.clone(), tick(0), vec![]);
        let host = d.nav.top_page().expect("a host page").id;
        let host_owner = d.nav.input_owner();
        let mut row = crate::catalog::CatalogMovie::default();
        row.rk = "42".into();
        row.kind = 3;
        row.show_rk = "7".into();
        open_item_menu(&mut d, card_menu_arg(&row, false, matches!(route, AppArg::Home), host, None, None));
        let (top, _) = frame(&mut d, &mut rig, route.clone(), tick(1), vec![]);

        assert!(item_menu_up(&d), "{word}: the hold presented the menu");
        assert_eq!(
            d.nav.top_page().map(|e| e.id),
            Some(host),
            "{word}: a surface is presented OVER the top page and never replaces it"
        );
        assert_eq!(top, word, "{word}: the heartbeat's route= is still the HOST's word");
        assert_eq!(overlay_word(&d), Some("itemmenu"));
        assert_ne!(d.nav.input_owner(), host_owner, "{word}: the menu takes input from its host");
        // `Style::Compact` — the page beneath is served from the shared snapshot while its
        // own motion keeps running, which is exactly the pair the legacy code stated in two
        // places: `Popover::caching_host()` for the render half, and `host_page_updates`
        // answering TRUE for `Route::ItemMenu` for the update half ("an item menu keeps its
        // anchored page live"). Deliberately not the profile menu's `(Frozen, Cached)`: this
        // panel hangs BESIDE the card it is about and the shelf stays legible behind it.
        assert_eq!(d.host_policy(), (HostUpdate::Live, HostRender::Cached), "{word}");
        // …and the chrome question the `MenuHost` arm of `route_wears_tab_bar` answered by
        // hand: the bar is drawn (or not) because the PAGE wears it, with nothing to derive.
        assert_eq!(
            d.nav.top_page().is_some_and(|e| e.arg.chrome() == Chrome::TabBar),
            route.chrome() == Chrome::TabBar,
            "{word}: the host page answers for its own chrome"
        );

        // BACK dismisses the surface without moving the page…
        let ev = script_key(Key::Back, tick(2));
        frame(&mut d, &mut rig, route.clone(), tick(2), ev);
        assert_eq!(
            d.nav.modals.top().map(|s| s.phase),
            Some(Phase::Closing),
            "{word}: BACK dismisses the menu"
        );
        assert_eq!(d.nav.top_page().map(|e| e.id), Some(host), "{word}: …and nothing else");
        // …and it reported nothing: a dismissal is not a commit.
        assert!(rig.take_item_menu_reqs().is_empty(), "{word}");
    }
}

/// **OK on a row reports ONE request and dismisses in the same drain**, carrying the row and
/// the server the panel captured.
///
/// It was two producers and a static: `key_item_menu` (and a second, drifting copy on the
/// pointer path) called `item_menu::on_ok`, which CLOSED the popover and returned the action,
/// and the dispatch then read `item_menu::ITEM`/`SID` — statics deliberately not cleared by
/// the close, because the drain read them a frame later. The request carries all three, so
/// nothing is read after the dismissal at all.
#[test]
fn a_card_menus_commit_reports_one_request_carrying_the_row_it_captured() {
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]);
    let host = d.nav.top_page().unwrap().id;
    let mut row = crate::catalog::CatalogMovie::default();
    row.rk = "42".into();
    row.kind = 0; // a movie: [Go to Movie, —, Mark as Watched, Play from Start]
    row.unwatched = true;
    row.part = "/library/parts/42/file.mkv".into();
    open_item_menu(&mut d, card_menu_arg(&row, false, true, host, None, None));
    frame(&mut d, &mut rig, AppArg::Home, tick(1), vec![]);
    let menu = d.nav.modals.top().unwrap().entry.id;

    // A movie's rows are [Go to Movie, —, Mark as Watched, Play from Start], so the SEPARATOR
    // is index 1 and the row this test commits is index 3. Two DOWNs reach it, and the first
    // of them is what proves the separator is not a stop: it lands on 2, not on 1.
    let mut t = 2;
    let mut press = |d: &mut Dispatcher<AppHost>, rig: &mut Bridge, key: Key| {
        let ev = script_key(key, tick(t));
        frame(d, rig, AppArg::Home, tick(t), ev);
        t += 1;
    };
    press(&mut d, &mut rig, Key::Down);
    assert_eq!(
        d.focus().map(|k| (k.entry, k.elem)),
        Some((menu, 2)),
        "the engine steps OVER the separator at index 1, which carries no action"
    );
    press(&mut d, &mut rig, Key::Down);
    assert_eq!(d.focus().map(|k| (k.entry, k.elem)), Some((menu, 3)));
    press(&mut d, &mut rig, Key::Ok);

    let reqs = rig.take_item_menu_reqs();
    assert_eq!(reqs.len(), 1, "one commit, one request");
    assert!(matches!(&reqs[0].act, crate::screens::item_menu::Action::PlayFromStart(rk) if rk == "42"));
    assert!(reqs[0].from_home, "…and the trail reset the HOME root earns (`menu_leave`)");
    assert!(!reqs[0].loaded_episode);
    assert_eq!(
        reqs[0].item.as_ref().map(|m| m.part.as_str()),
        Some("/library/parts/42/file.mkv"),
        "the WHOLE row rides on the request — a key alone cannot start playback"
    );
    assert_eq!(
        d.nav.modals.surfaces.iter().find(|s| s.entry.id == menu).map(|s| s.phase),
        Some(Phase::Closing),
        "every commit dismisses, exactly as the legacy `on_ok` closed first"
    );
    assert_eq!(d.nav.top_page().map(|e| e.id), Some(host), "the page never moved");
}

/// **The Settings row hands one surface to another without ever un-freezing the host** (§16.5).
///
/// The two ops are parked one frame apart — the screen's own `NavOp::Dismiss` commits on the
/// press frame, and `LoopReq::AccountSettings` is drained after `bridge::frame` returns, so
/// `open_settings`' `Present` commits on the next one. The window between them is the risk: if
/// the account sheet let go of the host on its press frame, the page would be re-rendered in
/// full for one frame and re-snapshotted for the next, under a panel nobody can see, on the
/// exact frame the Settings ground is being composed over it.
///
/// It does not, and the reason is structural rather than lucky: a dismissed `Style::Sheet` is
/// `Phase::Closing`, whose policy is `(Live, Cached)` — the update half goes live, the RENDER
/// half keeps the snapshot for the length of the fade — and the incoming `Opaque { snapshot:
/// true }` is `(Frozen, Cached)` from its first frame. `HostRender` therefore never returns to
/// `Live` at all, so the fold never passes through `(Live, Live)`.
///
/// **Pinned here rather than on the television** (§16.5): `fps:modal-ramp` would pass either
/// way — the measured difference between a cached host and a live one on that scene is 2.3 ms
/// against 75 — so a device gate could not see the regression this test exists for.
///
/// Red first, simulated: with the screen's `Dismiss` removed from `activate`, the account
/// sheet stays `Open` `(Frozen, Cached)` under the Settings surface and this passes — so the
/// discriminating half is the `Closing` assertion below, which fails without it. With
/// `LoopReq::AccountSettings` mapped to `dismiss_surfaces` + `open_settings` in the WRONG
/// order (present first, then dismiss all) the fold reads `(Frozen, Cached)` throughout and
/// the Settings surface is dismissed with the sheet — caught by the `settings_up` assertion.
#[test]
fn account_to_settings_never_unfreezes_the_host() {
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]);
    let host = d.nav.top_page().unwrap().id;
    open_account_menu(&mut d);
    frame(&mut d, &mut rig, AppArg::Home, tick(1), vec![]);
    assert_eq!(d.host_policy(), (HostUpdate::Frozen, HostRender::Cached));

    // Focus the Settings row and commit it. Signed out (a host test has no session file the
    // fixture wrote), the rows are [Add server, Sign in, Settings], so two DOWNs then OK.
    let menu_entry = d.nav.modals.top().unwrap().entry.id;
    let mut t = 2;
    let mut press = |d: &mut Dispatcher<AppHost>, rig: &mut Bridge, key: Key| {
        let ev = script_key(key, tick(t));
        frame(d, rig, AppArg::Home, tick(t), ev);
        t += 1;
    };
    press(&mut d, &mut rig, Key::Down);
    press(&mut d, &mut rig, Key::Down);
    assert_eq!(
        d.focus().map(|k| (k.entry, k.elem)),
        Some((menu_entry, crate::screens::account_menu::Action::Settings.key())),
        "the engine walked the menu's own rows"
    );
    press(&mut d, &mut rig, Key::Ok);

    // The commit frame: the sheet is dismissed and the host's RENDER half is still Cached.
    assert_eq!(
        d.nav.modals.surfaces.iter().find(|s| s.entry.id == menu_entry).map(|s| s.phase),
        Some(Phase::Closing),
        "the row's commit dismisses the sheet"
    );
    let mut renders = vec![d.host_policy().1];

    // …and the loop's drain performs the request on the next frame.
    let reqs = rig.take_reqs();
    assert_eq!(reqs, vec![LoopReq::AccountSettings], "one request, and it is the Settings row's");
    open_settings(&mut d);
    for i in 0..12u32 {
        frame(&mut d, &mut rig, AppArg::Home, tick(20 + i), vec![]);
        renders.push(d.host_policy().1);
    }
    assert!(settings_up(&d), "the Settings surface is up");
    assert_eq!(
        d.nav.top_page().map(|e| e.id),
        Some(host),
        "the host page never moved under either surface"
    );
    assert!(
        !renders.contains(&HostRender::Live),
        "the host was re-rendered in full during the handover: {renders:?}"
    );
}

/// **Phase 9: the player's four panels are entries on ITS page's own stack, not on the route.**
///
/// Three claims, and each one is a bug the `Route::Player { overlay }` shape could produce.
/// (1) Presenting a panel makes it the INPUT OWNER, which is what replaces the ladder's four
/// `if …overlay… { continue }` arms. (2) It does NOT move the app's page stack — the player
/// stays the top page, so the video plane, the subtitle bitmaps and the transport's springs
/// are not torn down to open a menu over them. (3) Dismissing it gives input back to the
/// player, with the SAME instance underneath: a remount here would reset the HUD's timer and
/// the control row's springs, which is precisely what `same_instance` ignoring the overlay is
/// for (§16.9).
#[test]
fn a_player_panel_is_a_surface_on_the_players_own_page_and_leaves_the_instance_alone() {
    let ps = crate::route::PlaybackSession::IDLE;
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    frame(&mut d, &mut rig, AppArg::Player, tick(0), vec![]);
    let page = d.nav.top_page().expect("the player is a page").id;
    let instance = d.nav.top_page().and_then(|e| e.inst.as_ref()).map(|i| i.id);
    assert!(instance.is_some(), "…with a live instance");
    let depth = d.nav.tabs.stack.depth();
    for kind in crate::screens::player::overlay::OverlayKind::ALL {
        open_player_overlay(&ps, crate::stores::metadata::MetadataStore::default().view(), &mut d, kind);
        frame(&mut d, &mut rig, AppArg::Player, tick(1), vec![]);
        assert_eq!(player_overlay_kind(&d), Some(kind), "{kind:?} is up");
        assert_eq!(
            overlay_word(&d),
            Some(kind.word()),
            "and the heartbeat says so from the surface, not from a second table",
        );
        assert_ne!(
            d.nav.input_owner(),
            Some(InputOwner::Entry(page)),
            "{kind:?} owns input while it is up",
        );
        assert_eq!(d.nav.tabs.stack.depth(), depth, "the app's page stack never moved");
        assert_eq!(d.nav.top_page().map(|e| e.id), Some(page), "…and the player is still it");

        dismiss_player_overlays(&mut d);
        frame(&mut d, &mut rig, AppArg::Player, tick(2), vec![]);
        frame(&mut d, &mut rig, AppArg::Player, tick(3), vec![]);
        assert_eq!(player_overlay_kind(&d), None, "{kind:?} dismissed");
        assert_eq!(
            d.nav.top_page().and_then(|e| e.inst.as_ref()).map(|i| i.id),
            instance,
            "{kind:?} closed onto the SAME player instance — no remount",
        );
    }
}

/// **`ScreenArg::same_instance` compares the PLAYBACK, never the panel** (§16.9), and the two
/// arguments are different KINDS: a panel is `AppArg::PlayerOverlay`, so it can never be
/// mistaken for the page it stands on. Two panels of different kinds are two instances —
/// which is what makes `sync_page`'s "is the top page already what I want" answer stable while
/// a menu is open, and what stops the track menu being reused as the Info card.
#[test]
fn same_instance_reads_the_playback_and_not_the_overlay() {
    use crate::screens::player::overlay::{OverlayKind, PlayerOverlayArg};
    use crate::ui::screen::ScreenArg;
    let player = AppArg::Player;
    assert!(player.same_instance(&AppArg::Player));
    for kind in OverlayKind::ALL {
        let panel = AppArg::PlayerOverlay(PlayerOverlayArg { kind });
        assert!(
            !player.same_instance(&panel) && !panel.same_instance(&player),
            "{kind:?} is not the playback",
        );
        assert!(panel.same_instance(&AppArg::PlayerOverlay(PlayerOverlayArg { kind })));
    }
    assert!(!AppArg::PlayerOverlay(PlayerOverlayArg { kind: OverlayKind::Info })
        .same_instance(&AppArg::PlayerOverlay(PlayerOverlayArg {
            kind: OverlayKind::Chapters
        })));
    // The panel that carries a parameter is still ONE panel: reopening the track menu on the
    // other tab reuses the entry rather than stacking a second one, exactly as
    // `open_player_overlay`'s early return says.
    assert!(AppArg::PlayerOverlay(PlayerOverlayArg { kind: OverlayKind::Tracks { tab: 0 } })
        .same_instance(&AppArg::PlayerOverlay(PlayerOverlayArg {
            kind: OverlayKind::Tracks { tab: 1 }
        })));
}

/// **The Tracks→Timing hand-off never stacks a second surface.** `PlayerOverlayScreen::activate`'s
/// `TrackOk::OpenTiming` arm (`screens/player/overlay.rs`) dismisses the Tracks entry and asks for
/// a fresh `Timing` one in the same beat this test drives by hand — `open_player_overlay` +
/// `dismiss_player_overlays` + `open_player_overlay` mirrors exactly what that arm does, one call
/// each. The frame in between is the one plan §4 calls out by name: Tracks is `Closing` while
/// Timing is `Opening`, and `bridge::player_hud_policy` must read `HudPolicy::Hidden` right there —
/// Timing's own `hud_policy` outranking Tracks' still-fading `Lifted` — never a frame where the
/// HUD is neither lifted nor hidden, and never one where both panels
/// still count as "up" for `player_overlay_kind`'s purposes.
#[test]
fn tracks_to_timing_hands_off_without_stacking_a_second_surface() {
    use crate::screens::player::overlay::OverlayKind;
    let ps = crate::route::PlaybackSession::IDLE;
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    frame(&mut d, &mut rig, AppArg::Player, tick(0), vec![]);

    open_player_overlay(&ps, crate::stores::metadata::MetadataStore::default().view(), &mut d, OverlayKind::Tracks { tab: 1 });
    frame(&mut d, &mut rig, AppArg::Player, tick(1), vec![]);
    assert_eq!(player_overlay_kind(&d), Some(OverlayKind::Tracks { tab: 1 }));

    // The hand-off: dismiss Tracks, open Timing, in the one beat `activate`'s OpenTiming arm does.
    dismiss_player_overlays(&mut d);
    open_player_overlay(&ps, crate::stores::metadata::MetadataStore::default().view(), &mut d, OverlayKind::Timing);
    frame(&mut d, &mut rig, AppArg::Player, tick(2), vec![]);

    let surfaces: Vec<(OverlayKind, Phase)> = d
        .nav
        .modals
        .surfaces
        .iter()
        .filter_map(|s| match &s.entry.arg {
            AppArg::PlayerOverlay(a) => Some((a.kind, s.phase)),
            _ => None,
        })
        .collect();
    assert_eq!(surfaces.len(), 2, "Tracks closing + Timing opening, never zero and never a third");
    assert!(
        surfaces.iter().any(|(kind, phase)| matches!(kind, OverlayKind::Tracks { .. }) && *phase == Phase::Closing),
        "Tracks is fading out, not gone: {surfaces:?}",
    );
    assert!(
        surfaces.iter().any(|(kind, phase)| *kind == OverlayKind::Timing && *phase != Phase::Hidden),
        "Timing is up: {surfaces:?}",
    );
    assert_eq!(
        crate::app::bridge::player_hud_policy(&d),
        HudPolicy::Hidden,
        "Hidden outranks Tracks' own still-fading Lifted, exactly this one frame",
    );

    // Let the fade finish: Tracks disappears and Timing alone remains the input owner.
    frame(&mut d, &mut rig, AppArg::Player, tick(3), vec![]);
    frame(&mut d, &mut rig, AppArg::Player, tick(4), vec![]);
    assert_eq!(player_overlay_kind(&d), Some(OverlayKind::Timing), "Timing alone owns input once Tracks is gone");
    let left: Vec<_> = d.nav.modals.surfaces.iter().filter(|s| matches!(s.entry.arg, AppArg::PlayerOverlay(_))).collect();
    assert_eq!(left.len(), 1, "exactly one player-overlay surface once the fade settles");
}

/// **`player_hud_policy` over every phase a surface can be in.** Opening, Open and
/// Closing all count (a closing panel is still on screen); Hidden never does. A Tracks panel
/// alone lifts the captions and leaves the transport alone; the capsule in ANY visible phase
/// hides the transport and suppresses the lift; and a surface that is not a player panel at all
/// (Settings over the player) lifts the captions as `Dispatcher::surface_up` always did.
#[test]
fn the_hud_state_helper_reads_every_phase_of_every_surface() {
    use crate::screens::player::overlay::OverlayKind;
    let ps = crate::route::PlaybackSession::IDLE;
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    frame(&mut d, &mut rig, AppArg::Player, tick(0), vec![]);
    open_player_overlay(&ps, crate::stores::metadata::MetadataStore::default().view(), &mut d, OverlayKind::Tracks { tab: 1 });
    frame(&mut d, &mut rig, AppArg::Player, tick(1), vec![]);
    open_player_overlay(&ps, crate::stores::metadata::MetadataStore::default().view(), &mut d, OverlayKind::Timing);
    frame(&mut d, &mut rig, AppArg::Player, tick(2), vec![]);
    crate::app::bridge::open_settings(&mut d);
    frame(&mut d, &mut rig, AppArg::Player, tick(3), vec![]);
    let find = |d: &Dispatcher<AppHost>, want: fn(&AppArg) -> bool| {
        d.nav.modals.surfaces.iter().position(|s| want(&s.entry.arg)).expect("surface presented")
    };
    let tracks = find(&d, |a| matches!(a, AppArg::PlayerOverlay(p) if matches!(p.kind, OverlayKind::Tracks { .. })));
    let timing = find(&d, |a| matches!(a, AppArg::PlayerOverlay(p) if p.kind == OverlayKind::Timing));
    let other = find(&d, |a| !matches!(a, AppArg::PlayerOverlay(_)));
    use HudPolicy::{Lifted, Normal};
    use Phase::{Closing, Hidden, Open, Opening};
    for (tr, ti, ot, want) in [
        (Hidden, Hidden, Hidden, Normal),
        (Open, Hidden, Hidden, Lifted),
        (Opening, Hidden, Hidden, Lifted),
        (Closing, Hidden, Hidden, Lifted),
        (Hidden, Open, Hidden, HudPolicy::Hidden),
        (Hidden, Opening, Hidden, HudPolicy::Hidden),
        (Hidden, Closing, Hidden, HudPolicy::Hidden),
        (Closing, Opening, Hidden, HudPolicy::Hidden),
        (Open, Closing, Hidden, HudPolicy::Hidden),
        (Hidden, Hidden, Open, Lifted),
        (Hidden, Hidden, Closing, Lifted),
        (Hidden, Open, Open, HudPolicy::Hidden),
    ] {
        d.nav.modals.surfaces[tracks].phase = tr;
        d.nav.modals.surfaces[timing].phase = ti;
        d.nav.modals.surfaces[other].phase = ot;
        assert_eq!(
            crate::app::bridge::player_hud_policy(&d),
            want,
            "tracks={tr:?} timing={ti:?} other={ot:?}",
        );
    }
}


/// TV session 4 (2026-09-09): `settings-root` fell from 60 to 40 fps the day Home became an
/// owned page. The fold said Replaced, but the loop's guard read `!host_replaced ||
/// page_owned`, so the page closure still ran under the opaque ground and served the frozen
/// full-screen snapshot quad every frame on top of the ground's own wash. A Replaced host
/// receives nothing (§8.3), whoever owns the page — this pins the plan the loop draws by.
#[test]
fn a_replaced_host_draws_surfaces_only_whoever_owns_the_page() {
    assert_eq!(
        page_plan(true, true),
        PagePlan::SurfacesOnly,
        "the owned Home under an opaque Settings ground: no page pass, no cached quad"
    );
    assert_eq!(
        page_plan(true, false),
        PagePlan::SurfacesOnly,
        "a legacy page under one, exactly as before phase 8"
    );
    assert_eq!(page_plan(false, true), PagePlan::Owned, "the closure draws an owned page and its surfaces");
    assert_eq!(page_plan(false, false), PagePlan::LegacyThenSurfaces);
}

/// The other half of the coexistence contract: an OWNED PAGE (first-run Favourites) is the
/// dispatcher's to draw, and [`page_owned`] is what says so.
///
/// **The second half of this test was a stale-frame guard and is retired with D1.** It asserted
/// that `page_owned` answers `false` while the committed route and the tree DISAGREE — a
/// window that existed because the loop held a second copy of "which page is on top" and a
/// `LoopReq` could flip it after the dispatcher's frame. There is one authority now, so the
/// two cannot disagree and the predicate has no route argument left to compare against.
#[test]
fn the_first_run_favourites_page_is_owned_because_the_container_holds_it() {
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]);
    assert!(page_owned(&d), "Home now draws through its owned instance");
    assert_eq!(frame(&mut d, &mut rig, AppArg::Onboard, tick(1), vec![]).0, "onboard");
    assert!(d.owns_input(), "an owned page takes the ladders' input too, not only a surface");
    assert!(page_owned(&d), "…and the page the container holds is the one that is owned");
}

/// **The regression this pass exists to close**: the confirmed "Delete all local data" sweep
/// used `dismiss_surfaces` (the ordinary, spring-driven path) to tear down the Settings
/// surface it had just been answered inside of, which left a Cached snapshot of the erased
/// Settings/Home page compositing over the freshly-mounted sign-in screen for as long as the
/// appear spring took to settle. What must be true instead: `dismiss_surfaces_now` puts the
/// surface at ITS OWN `Phase::Closing` target — `motion.appear == 0.0`, already `settled()` —
/// in the SAME call, with no frame boundary in between. Contrast with `dismiss_surfaces`,
/// which only PARKS a `NavOp::Dismiss` that does not even start applying until the next
/// `frame()`'s NAV COMMIT — that one extra frame, running over a route that has already
/// flipped, was the ghost.
#[test]
fn dismiss_surfaces_now_settles_the_surface_in_the_same_call_unlike_the_ordinary_path() {
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]);
    open_settings(&mut d);
    frame(&mut d, &mut rig, AppArg::Home, tick(1), vec![]);
    assert!(settings_up(&d));
    // **A second frame, and it is not padding.** The dispatcher's NAV COMMIT is step 7 of its
    // frame and the container Tick is step 4, so the surface `open_settings` parked is mounted
    // AFTER this frame's motion step has already run: at the end of the `tick(1)` frame it
    // exists with its spring untouched at exactly 0.0. That is correct — nothing can integrate
    // motion for a surface that did not exist when the tick ran — but it means one frame is
    // not yet "mid-open", and asserting `appear > 0.0` there fails on the frame ORDER rather
    // than on anything this test is about.
    frame(&mut d, &mut rig, AppArg::Home, tick(2), vec![]);
    // …and a THIRD: the first tick after `present` holds the spring at 0 for the frame that
    // renders the host into its snapshot (`PopoverMotion::hold`), so the ramp starts one later.
    frame(&mut d, &mut rig, AppArg::Home, tick(3), vec![]);
    // Now one tick HAS run over it: the appear spring is climbing toward its open target and
    // the phase has not yet been promoted past `Opening` (`ModalStack::tick` only promotes it
    // to `Open` once `motion.settled()`) — i.e. deliberately mid-open, nowhere near the
    // "already at the closed end" state `dismiss_surfaces_now` must reach in the SAME call.
    let before = d.nav.modals.top().expect("just presented");
    assert_eq!(before.phase, Phase::Opening);
    assert!(before.motion.appear > 0.0, "the spring has moved off its starting rest position");
    assert!(!before.motion.settled(), "one tick cannot have already reached the open target");
    dismiss_surfaces_now(&mut d);
    let top = d
        .nav
        .modals
        .top()
        .expect("hide() only changes phase/motion; the surface is still in the tree until prune() next runs");
    assert_eq!(top.phase, Phase::Closing, "hide() moves the phase immediately, exactly like dismiss()");
    assert!(
        top.motion.settled(),
        "…but hide() also SNAPS the motion to its target, so it is settled with no frame having run"
    );
    assert_eq!(top.motion.appear, 0.0, "settled at the closed end, not merely heading there");
}

/// **Regression pin for `run::update`'s chrome chain's third (Search) arm** — the one that
/// steps `update_home_chrome` while standing on Search because `SearchScreen::tick` only
/// steps its OWN rows and never touches the shared strip's capsule/scroll springs that live in
/// `Bridge`'s own `strip: StripRender` field. Without that arm the strip's published rects
/// (`d.nav.tabs.strip`, read by pointer hit-testing and focus) freeze at whatever the
/// previously-drawn page left them at.
///
/// Reproduced here without a font, `App`, SDL or GL: `Bridge::for_test` supplies a
/// `Measure`-only chrome, and the shared strip's scroll spring is `rig.strip`'s own field —
/// this test seeds it directly (a private field, reachable because this module is `Bridge`'s
/// own) rather than through a process-wide static, driving it away from rest with a synthetic,
/// wide vocabulary (independent of Search's own short "Home"/"Movies"/"TV Shows"/search-icon
/// labels, which never grow wide enough on their own to need scrolling) to stand in for
/// "wherever the previous page left it", then `capture_chrome(Route::Search)` publishes the
/// strip once against that stale scroll — exactly the one-shot capture `run::update`'s NAV
/// COMMIT already does every frame regardless of this arm. What only the missing arm can
/// fix is calling `update_home_chrome` afterwards: this test asserts the published rect
/// travels back to its (correct, un-stale) target once that call is made every frame, as the
/// Search arm does.
#[test]
fn search_route_steps_the_shared_strip_so_its_published_rects_do_not_go_stale() {
    let _guard = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    rig.stores.browse.borrow_mut().seed_two_source_table_for_test();
    rig.refresh_browse_directory();

    // A synthetic, artificially wide vocabulary — nothing to do with Search's real labels —
    // whose reveal target for its last entry sits well past the real strip's viewport, so
    // jumping straight to it (`StripRender::reveal`, a JUMP, not a step) leaves `rig.strip`'s
    // scroll spring far from where Search's own (short) labels want it.
    let wide: Vec<String> = (0..8).map(|i| format!("Wide Destination Label Number {i}")).collect();
    rig.strip.reveal(
        crate::ui::widgets::TabLabels { generation: 1, labels: &wide, icons: &[] },
        wide.len() - 1,
    );

    super::show_page(&mut d, AppArg::Search);
    rig.capture_chrome(&mut d);

    let base = crate::ui::dispatch::STRIP_BASE;
    // Search is the bar's own disc now, not a pill: the pill whose rect the stale scroll moved
    // is the row's first one.
    let pill_member = |d: &Dispatcher<AppHost>| {
        let members = &d.nav.tabs.strip;
        members.iter().skip(1).find(|m| m.elem < base + 3).copied()
            .or_else(|| members.last().copied()).expect("a strip pill published")
    };
    let before = pill_member(&d);
    let stale_gap = (before.drawn.x - before.target.x).abs();
    assert!(stale_gap > 10.0,
        "the synthetic wide vocabulary must actually leave the scroll away from Search's own target; gap={stale_gap}");

    // The fix under test: the Search arm of `run::update`'s chrome chain calls exactly this,
    // every frame, while standing on Search.
    let mut glass = crate::ui::frame::glass::GlassPlan::new();
    for _ in 0..60 {
        rig.update_home_chrome(&mut d, &mut glass, 1.0 / 60.0);
    }

    let after = pill_member(&d);
    let settled_gap = (after.drawn.x - after.target.x).abs();
    assert!(settled_gap < 1.0,
        "the strip's published rect must travel to its target once Search steps it each frame \
         (stale={stale_gap}, settled after 1s={settled_gap}) — losing the Search chrome arm \
         again silently reproduces the frozen capsule / stale pointer targets this pins");
}

/// **Regression pin for the one frame a tab press COMMITS on**: the shared strip's selection
/// capsule must leave the pill it was on exactly once and never swing back.
///
/// Owner's report (2026-11-09): "pressing Favoritos makes the hover do a weird round trip".
/// The capsule travelled to the pill, came back toward Home and then went out again. The cause
/// was one frame wide and lived in the CAPTURE ORDER, not in the spring: `capture_chrome` runs
/// before the dispatcher's frame, so on the frame a navigation commits, `chrome_selection` still
/// described the page being left (Home, pill 0) while `view_tab` had already gone back to -1 (the
/// op is no longer pending). `update_home_chrome` read that stale snapshot and handed the capsule
/// a target on the OLD pill, mid-travel. `Bridge::selection_now` asks the live route instead.
///
/// The chain below is `run::update`'s own: one `frame` (which captures chrome, dispatches and
/// publishes the transition) followed by `update_home_chrome` on every page whose chrome is
/// `TabBar`, the arm `#392` added. Nothing else steps the strip, so this is the whole of what
/// the capsule sees.
#[test]
fn the_selection_capsule_never_swings_back_on_the_frame_a_tab_press_commits() {
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::with_transition(
        Box::new(crate::ui::containers::transition::PageDip::new()));
    let mut rig = Bridge::for_test(|| 0);
    rig.stores.browse.borrow_mut().seed_two_source_table_for_test();
    rig.refresh_browse_directory();
    rig.seed_hubs_for_test(6, crate::catalog::HubState::Ready);
    let mut glass = crate::ui::frame::glass::GlassPlan::new();
    let step_chrome = |d: &mut Dispatcher<AppHost>, rig: &mut Bridge,
                       glass: &mut crate::ui::frame::glass::GlassPlan| {
        if d.top_arg().is_some_and(|arg| arg.chrome() == Chrome::TabBar) {
            rig.update_home_chrome(d, glass, 1.0 / 60.0);
        }
    };

    super::show_page(&mut d, AppArg::Home);
    for i in 0..40u32 {
        super::frame(&mut d, &mut rig, tick(i), vec![]);
        step_chrome(&mut d, &mut rig, &mut glass);
    }
    // The remote walks the strip onto the Favorites pill, which is where the press comes from.
    rig.home_command(HomeCmd::FocusStrip(HomeTab::Favorites));
    for i in 40..80u32 {
        super::frame(&mut d, &mut rig, tick(i), vec![]);
        step_chrome(&mut d, &mut rig, &mut glass);
    }
    assert_eq!(rig.strip.focus_pill(), 3, "premise: the remote is on the Favorites pill");
    assert_eq!(rig.strip.selection_pill(), 0, "premise: the capsule rests on Home");

    // The press' own effect, exactly as `content.rs`'s `HomeReq::Tab` arm emits it.
    super::nav_tab(&mut d, &mut rig, HomeTab::Favorites, None, None);

    let mut sequence = Vec::new();
    for i in 80..150u32 {
        super::frame(&mut d, &mut rig, tick(i), vec![]);
        step_chrome(&mut d, &mut rig, &mut glass);
        sequence.push(rig.strip.selection_pill());
    }
    assert_eq!(sequence.first(), Some(&3), "the capsule leaves on the press frame");
    assert_eq!(sequence.last(), Some(&3), "and comes to rest on the pressed pill");
    assert!(
        !sequence.iter().skip_while(|pill| **pill != 3).any(|pill| *pill != 3),
        "the capsule went back to another pill after leaving Home: {sequence:?}",
    );
}

/// **A tab press leaves the cursor on the pill it pressed, while the page it named is still
/// landing.**
///
/// The same owner report as the test above, from its other side: "the hover does a round trip".
/// The selection capsule was one half; this is the other and the one the eye follows, because the
/// FOCUS capsule is the bright one. Measured on the television (2026-11-09, `sha=586441e`): after
/// clicking Favoritos the amber capsule sat still on Favoritos for four seconds, then travelled
/// LEFT to Inicio over ~490 ms, on the frame the collection's 81 rows landed.
///
/// The mechanism is a seat, not a spring. `SelectTab`'s cover-and-mint enters the new page with
/// `FirstInGroupAnimated(GroupId(0))`; a page whose rows are still in flight declares NO group on
/// purpose, so `resolve_group` fell back to the first non-empty group, which is the CHROME the
/// dispatcher prepends. The strip's `Seat::Nearest`, asked from the group's own head, answers
/// the LEFT-MOST pill. The fallback it should have read (`strip_fallback`) was one frame stale:
/// `capture_chrome` fills it before the dispatcher runs, so on the commit frame it still named the
/// page being left. `Rig::strip_fallback` is the live re-ask, and `PageWithStrip::seat` answers it
/// for a synthetic origin.
#[test]
fn a_tab_press_leaves_the_cursor_on_the_pill_it_pressed_while_the_page_lands() {
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::with_transition(
        Box::new(crate::ui::containers::transition::PageDip::new()));
    let mut rig = Bridge::for_test(|| 0);
    rig.stores.browse.borrow_mut().seed_two_source_table_for_test();
    rig.refresh_browse_directory();
    rig.seed_hubs_for_test(6, crate::catalog::HubState::Ready);
    let mut glass = crate::ui::frame::glass::GlassPlan::new();
    let step_chrome = |d: &mut Dispatcher<AppHost>, rig: &mut Bridge,
                       glass: &mut crate::ui::frame::glass::GlassPlan| {
        if d.top_arg().is_some_and(|arg| arg.chrome() == Chrome::TabBar) {
            rig.update_home_chrome(d, glass, 1.0 / 60.0);
        }
    };

    super::show_page(&mut d, AppArg::Home);
    for i in 0..40u32 {
        super::frame(&mut d, &mut rig, tick(i), vec![]);
        step_chrome(&mut d, &mut rig, &mut glass);
    }
    rig.home_command(HomeCmd::FocusStrip(HomeTab::Favorites));
    for i in 40..80u32 {
        super::frame(&mut d, &mut rig, tick(i), vec![]);
        step_chrome(&mut d, &mut rig, &mut glass);
    }
    let pressed = d.focus().expect("premise: the remote is on a strip pill");
    assert_eq!(rig.strip.focus_pill(), 3, "premise: that pill is Favoritos");

    super::nav_tab(&mut d, &mut rig, HomeTab::Favorites, None, None);

    // The page's own store never lands in this rig, so every frame below is the "mounted, rows
    // still in flight" state the television sat in for four seconds.
    for i in 80..150u32 {
        super::frame(&mut d, &mut rig, tick(i), vec![]);
        step_chrome(&mut d, &mut rig, &mut glass);
        assert_eq!(
            d.focus().map(|key| key.elem),
            Some(pressed.elem),
            "frame {i}: the seat moved the cursor off the pill the viewer pressed",
        );
        assert_eq!(rig.strip.focus_pill(), 3, "frame {i}: the focus capsule left Favoritos");
    }
}

/// **A second open of the detail page already on its way is not a new navigation** — the detail
/// half of `enter_player`'s pending-push rule. The dip-out prepares the pushed page, which spends
/// the `DetailSeed` at its mount, and a repeated `Push` of the same page is inert
/// (`NavStack::is_inert`); a re-seed written for it would never be spent by that page and would
/// linger for the next detail mount of the same item that nobody seeded.
#[test]
fn a_second_open_of_the_pending_detail_page_leaves_no_seed_behind() {
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::with_transition(
        Box::new(crate::ui::containers::transition::PageDip::new()));
    let mut rig = Bridge::for_test(|| 0);
    frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]);
    for i in 1..20u32 { super::frame(&mut d, &mut rig, tick(i * 16), vec![]); }
    let sid = crate::registry::ServerId::UNSET;
    open_detail(&mut d, &mut rig, sid, "1001", Some(1), None);
    super::frame(&mut d, &mut rig, tick(400), vec![]);
    assert!(
        d.nav.tabs.stack.pending_target_mut().is_some_and(|e| e.inst.is_some()),
        "premise: the dip-out has prepared the detail page",
    );
    assert!(rig.mounter.seed.is_none(), "the prepared mount spent the first seed");
    open_detail(&mut d, &mut rig, sid, "1001", Some(2), None);
    for i in 1..30u32 { super::frame(&mut d, &mut rig, tick(400 + i * 16), vec![]); }
    assert_eq!(d.nav.tabs.stack.depth(), 2, "one detail page, not two");
    assert!(rig.mounter.seed.is_none(), "no unspent seed is left for a later mount");
}

/// **The shared bar's pills are published while Settings is open.** The surface is opaque and the
/// bar over it is drawn by the dispatcher (`draw_chrome`), but the rects a click is tested against
/// are `nav.tabs.strip`'s members, which `Bridge::capture_chrome` publishes. Its route match used
/// to stop at Detail, so every frame with Settings open ran `d.nav.tabs.strip.clear()`: the bar
/// rendered and its pills were dead (owner's report, 2026-12-06). The click itself is graded on the
/// simulator, where a presented frame fills the hit map (no GL here, so `front()` is empty in
/// tests); what this pins is the publication the click needs, keyed to the element the surface
/// already answers with `LoopReq::ChromeTab`.
#[test]
fn the_settings_surface_publishes_the_bars_pills() {
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    rig.stores.browse.borrow_mut().seed_two_source_table_for_test();
    rig.refresh_browse_directory();
    frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]);
    for i in 1..10u32 { frame(&mut d, &mut rig, AppArg::Home, tick(i), vec![]); }
    let from_home = d.nav.tabs.strip.len();
    assert!(from_home > 0, "premise: Home publishes the bar");
    open_settings(&mut d);
    for i in 10..20u32 { frame(&mut d, &mut rig, AppArg::Home, tick(i), vec![]); }
    assert_eq!(overlay_word(&d), Some("settings"), "premise: the surface is open");
    assert_eq!(d.nav.tabs.strip.len(), from_home + 1,
        "the surface keeps the whole bar and leads it with Back");
    assert!(d.nav.tabs.strip.iter().any(|m| m.elem == crate::ui::dispatch::LIBRARY_BACK_KEY));
    assert!(d.nav.tabs.strip.iter().any(|m| m.elem == crate::ui::dispatch::STRIP_BASE),
        "the Home icon is back on the Settings bar (owner, 2026-12-16)");
    let shows = crate::ui::dispatch::STRIP_BASE + 2;
    let member = d.nav.tabs.strip.iter().find(|m| m.elem == shows).copied()
        .expect("the Settings surface publishes the shared bar's pills");
    assert!(member.drawn.w > 0.0 && member.drawn.h > 0.0, "the published rect is the drawn one");
    assert_eq!(crate::screens::registry::chrome_element_request(shows),
        Some(crate::screens::registry::LoopReq::ChromeTab(crate::screens::registry::HomeTab::Shows)),
        "…and the element it publishes is the one the surface already answers");
}

/// **The arrow keys reach the shared bar on a bar-wearing SURFACE.** Settings is not a page, so the
/// strip was composed only for the top PAGE and its group never joined the focus model: the bar was
/// drawn and the remote could not stand on it (owner, 2026-12-06). The page declares the same pair
/// of `Link`s Home declares — UP from its rows to the strip, DOWN back — and the surface forwards
/// them, answers the bar's `PressCommit` itself, and the pill's request dismisses the surface before
/// the destination is selected.
#[test]
fn the_remote_reaches_the_shared_bar_from_settings() {
    let _g = crate::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    rig.stores.browse.borrow_mut().seed_two_source_table_for_test();
    rig.refresh_browse_directory();
    frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]);
    let mut t = 16u32;
    open_settings(&mut d);
    for _ in 0..10 { frame(&mut d, &mut rig, AppArg::Home, tick(t), vec![]); t += 16; }
    assert_eq!(overlay_word(&d), Some("settings"), "premise: the surface is open");
    let row = d.focus().expect("Settings seats a row");
    assert!(row.elem < crate::ui::dispatch::STRIP_BASE, "premise: focus starts on a row");

    frame(&mut d, &mut rig, AppArg::Home, tick(t), script_key(Key::Up, tick(t)));
    t += 16;
    frame(&mut d, &mut rig, AppArg::Home, tick(t), vec![]);
    t += 16;
    let bar = d.focus().expect("the bar takes the focus");
    assert!(
        bar.elem >= crate::ui::dispatch::STRIP_BASE,
        "UP from the rows lands on the shared bar, got elem {}",
        bar.elem
    );
    // Settings is reached from the profile menu now (#503), so no gear element exists to land on:
    // UP from the rows must stop on a destination pill, never a control that re-opens this page.

    // OK: a strip control is a `Control`, so the engine arms it on the down edge and commits a
    // `PressCommit`, which the surface answers with the pill's `LoopReq` (`run.rs`'s loop is what
    // performs it — this harness stops at the request, and the simulator grades the landing).
    frame(&mut d, &mut rig, AppArg::Home, tick(t), script_key(Key::Ok, tick(t)));
    t += 16;
    for _ in 0..40 { frame(&mut d, &mut rig, AppArg::Home, tick(t), vec![]); t += 16; }
    assert!(
        rig.take_reqs().iter().any(|r| matches!(
            r, crate::screens::registry::LoopReq::ChromeTab(_))),
        "OK on the pill asks for its destination"
    );
}


/// **Settings lights its bar whatever page it was opened from.** A film page wears no bar, so the
/// loop skipped the bar's springs while Settings stood on one: only the search disc, which has no
/// spring, answered the pointer.
#[test]
fn settings_opened_from_a_film_page_still_lights_the_bar() {
    let _g = crate::testlock::serial();
    let film = AppArg::Content(ContentArg::Detail { sid: crate::registry::ServerId::UNSET, rk: "1001".into() });
    for page in [AppArg::Home, film] {
        let mut d = Dispatcher::<AppHost>::new();
        let mut rig = Bridge::for_test(|| 0);
        rig.stores.browse.borrow_mut().seed_two_source_table_for_test();
        rig.refresh_browse_directory();
        let mut glass = crate::ui::frame::glass::GlassPlan::new();
        for i in 0..5u32 { frame(&mut d, &mut rig, page.clone(), tick(i), vec![]); }
        assert_eq!(super::steps_shared_bar(&d), page.chrome() == Chrome::TabBar);
        open_settings(&mut d);
        for i in 5..60u32 {
            // UP lands on the search disc, and LEFT of it is the row's last pill.
            let keys = match i {
                20 => script_key(Key::Up, tick(i)),
                30 => script_key(Key::Left, tick(i)),
                _ => vec![],
            };
            frame(&mut d, &mut rig, page.clone(), tick(i), keys);
            if super::steps_shared_bar(&d) { rig.update_home_chrome(&mut d, &mut glass, 1.0 / 60.0); }
        }
        assert!(d.focus().is_some_and(|k| k.elem >= crate::ui::dispatch::STRIP_BASE),
            "premise: the focus is on the bar");
        assert!(rig.strip.focus_pill() >= 0, "{:?}: the focused pill is lit", page.chrome());
        assert_eq!(rig.strip.selection_pill(), -1, "and Settings marks no destination");
    }
}

/// **The bar's top-left corner holds ONE thing, and a surface takes it** (#447).
///
/// Opening Library's Sort menu drew the shared Back control over the Butaca wordmark: the two are
/// different draw paths into the same box, and each was answering only for itself. The rule is
/// that the brand leaves the corner while a surface is up, and this pins both halves of it — the
/// page that wears the bar paints the brand when nothing is open, and NO page paints it while a
/// surface owns the corner.
///
/// **This drives `Bridge::paints_wordmark`** — the exact decision `draw_chrome` makes at the
/// wordmark — for `draws_chrome_for`'s reason: `draw_chrome`'s body measures real strings with no
/// font loaded on a host, so the paint cannot be driven end to end and the rule has to be pinned
/// where it is decided. Observed RED by dropping the `!nav.surface_open` term (every bar-wearing
/// page then kept its brand under an open surface).
#[test]
fn the_bars_wordmark_stands_down_while_a_surface_owns_the_corner() {
    let corner_free = crate::ui::screen::NavPresentation::default();
    let surface_up = crate::ui::screen::NavPresentation { surface_open: true, ..corner_free };
    for r in every_route() {
        let name = super::super::words::route_word(&r);
        let wears_the_bar = r.chrome() == Chrome::TabBar;
        assert_eq!(
            Bridge::paints_wordmark(&r, &corner_free), wears_the_bar,
            "{name}: the brand belongs to the page that wears the bar, and only to it"
        );
        assert!(
            !Bridge::paints_wordmark(&r, &surface_up),
            "{name}: a surface owns the top-left corner, so the brand must leave it"
        );
    }
    // Settings is the surface whose own disc the owner saw behind the wordmark, so its host page
    // is the case that has to hold: the bar is drawn a second time above it, and that pass is the
    // one that must arrive with no brand.
    assert_eq!(AppArg::Settings(SettingsPage::Root).chrome(), Chrome::TabBar,
        "premise: Settings' host bar is the shared one");
    assert!(!Bridge::paints_wordmark(&AppArg::Library, &surface_up),
        "opening the Sort menu leaves Library's bar up — with no wordmark in the disc's corner");
}
