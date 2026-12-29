//! Library keyboard-rail and diagnostic frame behavior.

use super::*;
#[allow(unused_imports)]
use super::test_support::*;
use super::test_support::{frame, frame_with_tap};

#[test]
fn keyboard_rail_ok_down_up_returns_without_arming_or_requesting_a_card() {
    let _guard = crate::testlock::serial();
    struct Cleanup;
    impl Drop for Cleanup {
        fn drop(&mut self) {
            crate::registry::reset_for_test();
        }
    }
    let _cleanup = Cleanup;
    let session = crate::server::session::TempSession::new("library-rail-key-return");
    session.watching("u-library-rail-key-return");
    crate::registry::reset_for_test();
    let sid = crate::registry::ServerId::from_raw(0);
    let shared =
        crate::registry::ServerId::from_raw(1);
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    rig.stores.browse.borrow_mut().seed_registered_table_for_test([sid, shared]);
    rig.refresh_browse_directory();
    rig.browse_run(crate::stores::browse::BrowseCmd::SetCur(0));
    {
        let mut browse = rig.stores.browse.borrow_mut();
        browse.seed_items_for_test(120);
        browse.seed_letter_counts_for_test(&[("A", 60), ("Z", 60)]);
    }
    frame(&mut d, &mut rig, AppArg::Library, tick(0), vec![]);
    Bridge::library_command(
        &mut d,
        crate::screens::registry::LibraryCmd::FocusGrid {
            row: 2,
            col: crate::screens::library::layout::GRID_COLS - 1,
        },
    );
    for i in 1..80 {
        frame(&mut d, &mut rig, AppArg::Library, tick(i), vec![]);
    }
    let grid = d.focus().unwrap();
    frame(
        &mut d,
        &mut rig,
        AppArg::Library,
        tick(80),
        script_key(Key::Right, tick(80)),
    );
    assert_ne!(d.focus(), Some(grid));
    let page = d
        .top_screen()
        .unwrap()
        .as_any()
        .unwrap()
        .downcast_ref::<crate::screens::library::LibraryScreen>()
        .unwrap();
    assert_eq!(page.probe_viewport(d.focus()).0, "rail");
    rig.take_library_reqs();
    #[derive(Default)]
    struct PressTap(usize);
    impl crate::ui::dispatch::Tap<AppHost> for PressTap {
        fn effect(&mut self, _: u64, effect: &crate::ui::machine::Stamped<AppHost>) {
            if matches!(effect.fx, Fx::Press(_)) {
                self.0 += 1;
            }
        }
    }
    let mut tap = PressTap::default();
    for (i, edge) in [(81, Edge::Down), (82, Edge::Up)] {
        frame_with_tap(
            &mut d,
            &mut rig,
            AppArg::Library,
            tick(i),
            vec![InputEvent {
                at: tick(i),
                source: Source::Script,
                kind: InputKind::Key {
                    key: Key::Ok,
                    sym: 0,
                    wcode: 0,
                    edge,
                    at_edge: false,
                },
            }],
            &mut tap,
        );
        assert_eq!(
            d.focus(),
            Some(grid),
            "both key edges keep the exact midway-letter item"
        );
        assert!(
            !d.input.press.is_live(),
            "rail OK must not arm a card press on its returned grid item"
        );
        assert!(rig.take_library_reqs().iter().all(|(_, req, _)| !matches!(
            req,
            LibraryReq::Detail { .. } | LibraryReq::Play { .. } | LibraryReq::ItemMenu { .. }
        )));
    }
    assert_eq!(tap.0, 0, "neither keyboard edge may emit a PressArm");
}


#[test]
fn library_sweep_visits_the_whole_document_and_reverses_at_its_ends() {
    let _guard = crate::testlock::serial();
    struct Cleanup;
    impl Drop for Cleanup {
        fn drop(&mut self) {
            crate::jellyfin::uninstall();
            crate::registry::reset_for_test();
        }
    }
    let _cleanup = Cleanup;
    let session = crate::server::session::TempSession::new("library-diagnostic-sweep");
    session.watching("u-library-diagnostic-sweep");
    crate::registry::reset_for_test();
    // The flavor's world: one server, the installed client. A seeded source naming any other
    // sid is retired by the first roster sync (browse_roster_jellyfin_tests), so the fixture
    // table rides the jellyfin SERVER_ID.
    crate::jellyfin::install(crate::jellyfin::JfClient::new(
        crate::origin::Origin::http("127.0.0.1", 1), "dev-1".into()));
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    rig.stores.browse.borrow_mut().seed_registered_table_for_test([
        crate::jellyfin::SERVER_ID; 2]);
    rig.refresh_browse_directory();
    rig.browse_run(crate::stores::browse::BrowseCmd::ApplyPins(vec![
        (0, true),
        (2, true),
    ]));
    rig.browse_run(crate::stores::browse::BrowseCmd::SetCur(0));
    {
        let mut browse = rig.stores.browse.borrow_mut();
        browse.seed_items_for_test(120);
        browse.seed_shelves_for_test(
            0,
            &["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l"],
            4,
        );
    }
    for i in 0..80 {
        frame(&mut d, &mut rig, AppArg::Library, tick(i), vec![]);
    }
    let instance = d.nav.top_page().unwrap().inst.as_ref().unwrap().id;
    d.emit(
        MachineId::Nav,
        Fx::Deliver(
            MachineId::Instance(instance),
            Delivery::Screen(ScreenEvent::Enter(crate::ui::screen::Enter::Fresh {
                focus: crate::ui::screen::FocusTarget::ContainerGroup(
                    crate::screens::library::LIBRARY_GROUP,
                ),
            })),
        ),
    );
    frame(&mut d, &mut rig, AppArg::Library, tick(80), vec![]);
    let mut visited = std::collections::BTreeSet::new();
    let mut shelves = std::collections::BTreeSet::new();
    let mut grid_rows = std::collections::BTreeSet::new();
    let mut returned = false;
    let mut path = Vec::new();
    for i in 81..281 {
        let page = d
            .top_screen()
            .unwrap()
            .as_any()
            .unwrap()
            .downcast_ref::<crate::screens::library::LibraryScreen>()
            .unwrap();
        let (region, row, _, _, _) = page.probe_viewport(d.focus());
        path.push((region, row));
        visited.insert(region);
        if region == "shelf" {
            shelves.insert(row);
        }
        if region == "grid" {
            grid_rows.insert(row);
        }
        // the last grid row of the seeded catalog at the shared column count
        let last_row = (120 / crate::screens::library::layout::GRID_COLS - 1) as i32;
        if region == "library" && grid_rows.contains(&last_row) {
            returned = true;
            break;
        }
        Bridge::library_command(&mut d, crate::screens::registry::LibraryCmd::Sweep);
        frame(&mut d, &mut rig, AppArg::Library, tick(i), vec![]);
    }
    assert_eq!(
        visited,
        ["library", "shelf", "toolbar", "grid"]
            .into_iter()
            .collect(),
        "{path:?}"
    );
    assert_eq!(shelves, (0..12).collect());
    assert_eq!(grid_rows, (0..(120 / crate::screens::library::layout::GRID_COLS) as i32).collect());
    assert!(
        returned,
        "the real engine sweep reverses and returns to the document head"
    );
}
