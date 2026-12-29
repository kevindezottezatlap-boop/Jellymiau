//! Library query/bookmark restore ordering.

use super::*;
#[allow(unused_imports)]
use super::test_support::*;
use super::test_support::{frame};

#[test]
fn leaving_after_query_commit_before_arrival_cannot_restore_the_old_query_bookmark() {
    let _guard = crate::testlock::serial();
    struct Cleanup;
    impl Drop for Cleanup {
        fn drop(&mut self) {
            crate::jellyfin::uninstall();
            crate::registry::reset_for_test();
        }
    }
    let _cleanup = Cleanup;
    let session = crate::server::session::TempSession::new("library-query-leave");
    session.watching("u-library-query-leave");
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
    rig.browse_run(crate::stores::browse::BrowseCmd::SetCur(0));
    rig.stores.browse.borrow_mut().seed_items_for_test(120);
    frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]);
    d.nav.tabs.stack.transition = Box::new(crate::ui::containers::transition::Immediate);
    frame(&mut d, &mut rig, AppArg::Library, tick(1), vec![]);
    Bridge::library_command(
        &mut d,
        crate::screens::registry::LibraryCmd::FocusGrid { row: 8, col: 4 },
    );
    for i in 2..80 {
        frame(&mut d, &mut rig, AppArg::Library, tick(i), vec![]);
    }
    let entry = d.nav.top_page().unwrap().id;
    let id = rig.listing.view().id().unwrap();
    d.emit(
        MachineId::Nav,
        Fx::App(AppFx::Store(
            StoreId::Browse,
            crate::stores::StoreCmd::Browse(crate::stores::browse::BrowseCmd::Addressed {
                target: crate::stores::browse::SectionAddress {
                    epoch: id.epoch,
                    sid: id.sid,
                    section: id.section,
                },
                work: crate::stores::browse::LibraryWork::Commit {
                    select: false,
                    choice: false,
                    query: Some(crate::stores::browse::QueryEdit::Unwatched(true)),
                },
            }),
        )),
    );
    d.request(MachineId::Nav, NavOp::Root(AppArg::Home));
    frame(&mut d, &mut rig, AppArg::Home, tick(80), vec![]);
    assert!(d.nav.entry(entry).is_none());
    let owned_id = rig.stores.browse.borrow_mut().listing_snapshot().view().id().unwrap();
    assert_ne!(owned_id.query, id.query,
        "the accepted command mutates the explicit owner in the same dispatcher turn");
    rig.capture_views(&mut d);
    let snapshot = rig.listing.clone();
    assert_eq!(snapshot.view().id(), Some(owned_id));
    assert_eq!(snapshot.view().total(), -1, "no new page has arrived");
    assert!(snapshot.view().cursor().is_none_or(|cursor| matches!(cursor.at, crate::stores::browse::CursorAt::SlotIndex(0))),
        "the carried WillLeave save must not overwrite the new query with an old deep bookmark: {:?}", snapshot.view().cursor());
    rig.enter_library(crate::stores::browse::SecKind::Movie);
    for i in 81..86 {
        frame(&mut d, &mut rig, AppArg::Library, tick(i), vec![]);
    }
    rig.stores.browse.borrow_mut().seed_items_for_test(120);
    for i in 86..166 {
        frame(&mut d, &mut rig, AppArg::Library, tick(i), vec![]);
    }
    let new_entry = d.nav.top_page().unwrap().id;
    assert_ne!(entry, new_entry);
    let instance = d.nav.top_page().unwrap().inst.as_ref().unwrap().id;
    let heading = d
        .top_screen()
        .unwrap()
        .as_any()
        .unwrap()
        .downcast_ref::<crate::screens::library::LibraryScreen>()
        .unwrap()
        .toolbar_group();
    d.emit(
        MachineId::Nav,
        Fx::Deliver(
            MachineId::Instance(instance),
            Delivery::Screen(ScreenEvent::Enter(crate::ui::screen::Enter::Fresh {
                focus: crate::ui::screen::FocusTarget::ContainerGroup(heading),
            })),
        ),
    );
    frame(&mut d, &mut rig, AppArg::Library, tick(166), vec![]);
    frame(
        &mut d,
        &mut rig,
        AppArg::Library,
        tick(167),
        script_key(Key::Down, tick(167)),
    );
    let (item, _) = rig.library_selection(&d, new_entry, d.focus()).unwrap();
    assert_eq!(
        item.rk, "1",
        "the new entry starts the accepted query at the card the head projects onto, never on the \
         old row-8 bookmark"
    );
}

