//! Library strip profile navigation and armed pill identity.

use super::*;
#[allow(unused_imports)]
use super::test_support::*;
use super::test_support::{frame};

#[test]
fn library_strip_profile_navigation_and_armed_pill_use_the_actual_engine_identity() {
    let _guard = crate::testlock::serial();
    struct Cleanup;
    impl Drop for Cleanup {
        fn drop(&mut self) {
            crate::registry::reset_for_test();
        }
    }
    let _cleanup = Cleanup;
    let session = crate::server::session::TempSession::new("library-strip-navigation");
    session.watching("u-library-strip-navigation");
    crate::registry::reset_for_test();
    let own = crate::registry::ServerId::from_raw(0);
    let shared =
        crate::registry::ServerId::from_raw(1);
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    rig.stores.browse.borrow_mut().seed_registered_table_for_test([own, shared]);
    rig.refresh_browse_directory();
    rig.browse_run(crate::stores::browse::BrowseCmd::SetCur(0));
    rig.stores.browse.borrow_mut().seed_items_for_test(12);
    for i in 0..80 {
        frame(&mut d, &mut rig, AppArg::Library, tick(i), vec![]);
    }
    let entry = d.nav.top_page().unwrap().id;
    let instance = d.nav.top_page().unwrap().inst.as_ref().unwrap().id;
    let base = crate::ui::dispatch::STRIP_BASE;
    assert_eq!(
        d.nav
            .tabs
            .strip
            .iter()
            .map(|member| member.elem)
            .collect::<Vec<_>>(),
        {
            // Inside a library the bar is that library's own row (2026-12-14): Back, the
            // kind's Jellyfin-TV tabs, Search, the profile chip. No Home mark (2026-12-15).
            let mut row = vec![crate::app::chrome::BACK_KEY];
            row.extend(crate::collection::LibView::tabs(crate::browse::SecKind::Movie)
                .iter().map(|view| crate::app::chrome::view_key(*view)));
            row.extend([base + 3, base + 4]);
            row
        }
    );
    let seat = |d: &mut Dispatcher<AppHost>, elem| {
        d.emit(
            MachineId::Nav,
            Fx::Deliver(
                MachineId::Instance(instance),
                Delivery::Screen(ScreenEvent::Enter(crate::ui::screen::Enter::Fresh {
                    focus: crate::ui::screen::FocusTarget::Elem(FocusKey { entry, elem }),
                })),
            ),
        );
    };
    let first_tab = crate::app::chrome::view_key(crate::collection::LibView::Main);
    seat(&mut d, first_tab);
    frame(&mut d, &mut rig, AppArg::Library, tick(80), vec![]);
    frame(&mut d, &mut rig, AppArg::Library, tick(81), script_key(Key::Left, tick(81)));
    assert_eq!(
        d.focus(),
        Some(FocusKey { entry, elem: crate::app::chrome::BACK_KEY }),
        "Back leads the library row, left of the tabs"
    );
    seat(&mut d, base + 3);
    for i in 82..86 {
        frame(
            &mut d,
            &mut rig,
            AppArg::Library,
            tick(i),
            script_key(Key::Right, tick(i)),
        );
        assert_eq!(
            d.focus(),
            Some(FocusKey { entry, elem: base + 4 }),
            "the profile chip is the strip's right end, beside Search, not a wrapping stop"
        );
    }
    assert!(
        content_probe(&d, &rig).contains("pill=-1"),
        "the profile chip is not a pill, so no pill is armed while it holds focus"
    );
    frame(
        &mut d,
        &mut rig,
        AppArg::Library,
        tick(87),
        script_key(Key::Down, tick(87)),
    );
    let from_home = d.focus();
    assert!(
        from_home.is_some_and(|key| key.elem < base),
        "DOWN genuinely left the strip"
    );
    seat(&mut d, first_tab);
    frame(&mut d, &mut rig, AppArg::Library, tick(88), vec![]);
    frame(
        &mut d,
        &mut rig,
        AppArg::Library,
        tick(89),
        script_key(Key::Down, tick(89)),
    );
    assert_eq!(
        d.focus(),
        from_home,
        "the strip and the grid enter the same remembered document group"
    );
    assert!(content_probe(&d, &rig).contains("pill=-1"));

    let search = FocusKey {
        entry,
        elem: base + 3,
    };
    seat(&mut d, search.elem);
    frame(&mut d, &mut rig, AppArg::Library, tick(90), vec![]);
    assert_eq!(d.focus(), Some(search));
    assert_eq!(
        d.nav
            .tabs
            .strip
            .iter()
            .position(|member| member.elem == search.elem),
        Some(1 + crate::collection::LibView::tabs(crate::browse::SecKind::Movie).len()),
        "Search's displayed slot is not its stable control identity"
    );
    rig.take_library_reqs();
    let key = |edge, i| {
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
        }]
    };
    frame(
        &mut d,
        &mut rig,
        AppArg::Library,
        tick(91),
        key(Edge::Down, 91),
    );
    assert!(d.input.press.is_live());
    assert_eq!(d.input.arm.as_ref().map(|arm| arm.key), Some(search));
    for i in 92..95 {
        frame(&mut d, &mut rig, AppArg::Library, tick(i), vec![]);
    }
    assert!(!rig
        .take_library_reqs()
        .iter()
        .any(|(_, req, _)| matches!(req, LibraryReq::Tab(_))));
    frame(
        &mut d,
        &mut rig,
        AppArg::Library,
        tick(95),
        key(Edge::Up, 95),
    );
    for i in 96..130 {
        frame(&mut d, &mut rig, AppArg::Library, tick(i), vec![]);
    }
    let requests = rig.take_library_reqs();
    let tabs: Vec<_> = requests
        .iter()
        .filter_map(|(_, req, ret)| match req {
            LibraryReq::Tab(tab) => Some((*tab, ret.focus)),
            _ => None,
        })
        .collect();
    assert_eq!(
        tabs,
        vec![(crate::screens::registry::HomeTab::Search, Some(search))],
        "the emitted route and captured return focus name the armed pill, not display slot 4"
    );

    let id = rig.listing.view().id().unwrap();
    d.nav.next_style = crate::ui::containers::modal::Style::Compact;
    d.request(
        MachineId::Nav,
        NavOp::Present(AppArg::LibraryMenu(
            crate::screens::registry::LibraryMenuArg {
                host: instance,
                kind: crate::screens::registry::LibraryMenuKind::Genre,
                anchor: [0; 4],
                target: crate::stores::browse::SectionAddress {
                    epoch: id.epoch,
                    sid: id.sid,
                    section: id.section,
                },
            },
        )),
    );
    for i in 130..160 {
        frame(&mut d, &mut rig, AppArg::Library, tick(i), vec![]);
    }
    assert_ne!(d.focus().unwrap().entry, entry);
    assert_eq!(
        d.input.engine.current(InputOwner::Entry(entry)),
        Some(search)
    );
    let probe = content_probe(&d, &rig);
    assert!(
        probe.contains("pill=-1") && probe.contains("menu=1"),
        "a modal owns focus even though the covered Library remembers Search: {probe}"
    );
}

/// **A library view opens with its own tab marked and under focus** (2026-12-14). Opening
/// Géneros from the library row must leave the bar's underline AND the cursor on Géneros:
/// `capture_chrome` answered the view, but `selection_now`'s `pill_of_arg` fallback and the
/// dispatcher's live `strip_fallback` question knew only the global destinations, so the view
/// came in underlined under the Back mark with the cursor sitting on Películas.
#[test]
fn a_library_view_opens_with_its_own_tab_marked_and_focused() {
    use crate::ui::machine::Chrome;
    use crate::ui::screen::ScreenArg;
    let _guard = crate::testlock::serial();
    struct Cleanup;
    impl Drop for Cleanup {
        fn drop(&mut self) {
            crate::registry::reset_for_test();
        }
    }
    let _cleanup = Cleanup;
    let session = crate::server::session::TempSession::new("library-view-mark");
    session.watching("u-library-view-mark");
    crate::registry::reset_for_test();
    let own = crate::registry::ServerId::from_raw(0);
    let shared = crate::registry::ServerId::from_raw(1);
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    rig.stores.browse.borrow_mut().seed_registered_table_for_test([own, shared]);
    rig.refresh_browse_directory();
    rig.browse_run(crate::stores::browse::BrowseCmd::SetCur(0));
    rig.stores.browse.borrow_mut().seed_items_for_test(12);
    let mut glass = crate::ui::frame::glass::GlassPlan::new();
    let step_chrome = |d: &mut Dispatcher<AppHost>, rig: &mut Bridge,
                       glass: &mut crate::ui::frame::glass::GlassPlan| {
        if d.top_arg().is_some_and(|arg| arg.chrome() == Chrome::TabBar) {
            rig.update_home_chrome(d, glass, 1.0 / 60.0);
        }
    };
    for i in 0..80u32 {
        frame(&mut d, &mut rig, AppArg::Library, tick(i), vec![]);
        step_chrome(&mut d, &mut rig, &mut glass);
    }
    assert!(rig.strip.selection_pill() == 1, "premise: the library row rests on its kind's tab");

    let kind = crate::browse::SecKind::Movie;
    let view = crate::collection::LibView::Genres;
    let view_arg = AppArg::Content(ContentArg::Collection(
        crate::collection::CollectionRef::view(crate::jellyfin::SERVER_ID, kind, view)));
    crate::app::bridge::nav_library_view(&mut d, &mut rig, kind, view, None);
    for i in 80..220u32 {
        frame(&mut d, &mut rig, view_arg.clone(), tick(i), vec![]);
        step_chrome(&mut d, &mut rig, &mut glass);
    }
    assert!(
        d.top_arg().is_some_and(|arg| matches!(arg, AppArg::Content(ContentArg::Collection(id))
            if id.library_view() == Some((kind, view)))),
        "premise: the view page is on top"
    );
    let want = 1 + crate::collection::LibView::tabs(kind).iter()
        .position(|v| *v == view).expect("the kind wears the view");
    assert_eq!(rig.strip.selection_pill(), want as i32, "the underline rests on Géneros, not on Back");
    assert_eq!(rig.strip.focus_pill(), want as i32, "the cursor seats on Géneros, not on Películas");
    assert_eq!(
        d.focus().map(|key| key.elem),
        Some(crate::app::chrome::view_key(view)),
        "the engine's cursor is on the view's own pill"
    );
}
