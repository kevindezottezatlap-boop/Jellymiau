use super::*;
use crate::browse::LibraryType;

fn tv_fixture(kind: LibraryType, total: usize) -> Fixture {
    let mut fixture = Fixture::new();
    let sid = crate::registry::ServerId::from_raw(0);
    fixture.listing = fixture.listing.with_library_type(kind).with_total(total);
    fixture.directory = crate::browse::view::DirectorySnapshot::fixture(1, 0, vec![
        crate::browse::view::SectionView { sid: Some(sid), key: 1, kind: SecKind::Show,
            row: crate::browse::SrcRow { section: 0, title: "Television".into(), pinned: true, current: true, ..Default::default() } },
    ]);
    fixture
}

fn tv_page(fixture: &Fixture) -> LibraryScreen {
    let mut page = LibraryScreen::new(ENTRY, InstanceId(19), SecKind::Show);
    page.sync(&fixture.cx(None));
    page
}

/// A movie section listed as its collections: the fixture's Cinema section, 36 slots, the first
/// three of them collection rows.
fn collections_fixture(total: usize) -> Fixture {
    let mut fixture = Fixture::new();
    let sid = crate::registry::ServerId::from_raw(0);
    let rows = (0..total.min(3)).map(|i| crate::catalog::CatalogMovie {
        sid, rk: format!("{}", 50_001 + i), title: format!("Collection {i}"),
        kind: crate::catalog::KIND_COLLECTION, child_count: i as i64 + 1, ..Default::default()
    }).collect();
    fixture.listing = fixture.listing.with_library_type(LibraryType::Collections).with_total(total).with_page(0, rows);
    fixture
}

#[test]
fn episode_navigation_and_page_jumps_follow_four_columns() {
    let _guard = crate::testlock::serial();
    let fixture = tv_fixture(LibraryType::Episodes, 36);
    let mut page = tv_page(&fixture);
    page.initial = false;
    assert_eq!(page.layout.cols(), 4);
    let mut engine = FocusEngine::new();
    let first = page.key(page.pair.detail.elems[0]);
    engine.set(OWNER, first, Some(page.pair.groups_config().detail), By::Restore);
    direction(&mut page, &mut engine, &fixture, Dir::Down);
    assert_eq!(page.grid_position(engine.current(OWNER)), Some((1, 0)));
    assert_eq!(engine.current(OWNER).unwrap().elem, page.pair.detail.elems[4]);
    let focused = engine.current(OWNER).unwrap();
    let rect = <LibraryScreen as Focusable<HostFixture>>::place(&page, &focused.elem, &fixture.cx(Some(focused)), At::SpringTarget).unwrap().rect;
    assert!((rect.w / rect.h - 16.0 / 9.0).abs() < 0.01);
    let mut output = Vec::new();
    let mut present = crate::ui::present::Present::new();
    page.command(LibraryCmd::Page(1), &fixture.cx(Some(focused)),
        &mut Effects::new(&mut output, MachineId::Instance(InstanceId(19)), &mut present));
    assert!(output.iter().any(|effect| matches!(&effect.fx,
        Fx::Deliver(_, Delivery::Screen(ScreenEvent::Enter(Enter::Fresh { focus: FocusTarget::Elem(key) })))
            if key.elem == page.pair.detail.elems[12])));
}

#[test]
fn empty_episode_results_keep_the_toolbar_available() {
    let _guard = crate::testlock::serial();
    let fixture = tv_fixture(LibraryType::Episodes, 0);
    let mut page = tv_page(&fixture);
    page.grid_fade = Xfade::new();
    page.page_fade = Xfade::new();
    page.relayout(None);
    assert_eq!(page.readout, Readout::Empty);
    assert!(page.layout.grid_head);
    assert!(<LibraryScreen as Focusable<HostFixture>>::place(&page, &SORT, &fixture.cx(None), At::Drawn).is_some());
}

#[test]
fn empty_tv_library_names_the_selected_listing_type() {
    let _guard = crate::testlock::serial();
    for (kind, expected) in [
        (LibraryType::Primary, "No shows in Television"),
        (LibraryType::Seasons, "No seasons in Television"),
        (LibraryType::Episodes, "No episodes in Television"),
    ] {
        let fixture = tv_fixture(kind, 0);
        let mut page = tv_page(&fixture);
        page.wanted_kind = None;
        page.readout = Readout::Empty;
        let (caption, reason) = page.status_text(&fixture.cx(None));
        assert_eq!(caption.to_str().unwrap(), expected);
        assert!(reason.is_none());
    }
}

/// **Collections take no filters.** The listing carries neither the Unwatched nor the Genre
/// filter, so the heading row drops FILTER rather than offering a control that changes nothing.
#[test]
fn a_collections_listing_hides_the_filter_control() {
    let _guard = crate::testlock::serial();
    let fixture = collections_fixture(36);
    let page = fixture.screen();
    assert_eq!(page.listed(), LibraryType::Collections);
    assert_eq!(page.toolbar_elems(), [SORT, VIEW_MODE],
        "a collections listing takes no filters");
    assert!(<LibraryScreen as Focusable<HostFixture>>::place(&page, &GENRES, &fixture.cx(None), At::Drawn).is_none());
    assert!(<LibraryScreen as Focusable<HostFixture>>::place(&page, &FAVORITES, &fixture.cx(None), At::Drawn).is_none());
}

/// An empty Collections answer is the ordinary empty read-out, worded for what was asked for, and
/// it keeps the heading row so its controls can leave it.
#[test]
fn an_empty_collections_listing_says_so_and_keeps_the_toolbar() {
    let _guard = crate::testlock::serial();
    let fixture = collections_fixture(0);
    let mut page = fixture.screen();
    page.grid_fade = Xfade::new();
    page.page_fade = Xfade::new();
    page.relayout(None);
    assert_eq!(page.readout, Readout::Empty);
    assert!(page.layout.grid_head);
    assert!(<LibraryScreen as Focusable<HostFixture>>::place(&page, &SORT, &fixture.cx(None), At::Drawn).is_some());
    let (caption, reason) = page.status_text(&fixture.cx(None));
    assert_eq!(caption.to_str().unwrap(), "No collections in Cinema");
    assert!(reason.is_none());
}

/// OK on a collection card asks for its page: the request names the row, and the app's shared
/// `activate_card` routes kind 4 to `ContentArg::Collection` (pinned in `app/input.rs`).
#[test]
fn ok_on_a_collection_card_requests_its_page() {
    let _guard = crate::testlock::serial();
    let fixture = collections_fixture(36);
    let mut page = fixture.screen();
    page.initial = false;
    let elem = page.pair.detail.elems[1];
    let mut output = Vec::new();
    let mut present = crate::ui::present::Present::new();
    assert_eq!(page.activate(elem, false, &fixture.cx(Some(page.key(elem))),
        &mut Effects::new(&mut output, MachineId::Instance(InstanceId(19)), &mut present)), Handled::Yes);
    assert!(output.iter().any(|effect| matches!(&effect.fx,
        Fx::App(AppFx::Library(LibraryReq::Detail { rk, .. })) if rk == "50002")),
        "OK on a collection opens it, never plays it");
}

/// The dev/scenario path to a listing type: `SetType` stages the same edit the retired type
/// menu's row did, addressed to the section on the page.
#[test]
fn the_set_type_command_is_the_menu_rows_edit() {
    let _guard = crate::testlock::serial();
    let fixture = Fixture::new();
    let mut page = fixture.screen();
    let mut output = Vec::new();
    let mut present = crate::ui::present::Present::new();
    assert_eq!(page.command(LibraryCmd::SetType(LibraryType::Collections), &fixture.cx(None),
        &mut Effects::new(&mut output, MachineId::Instance(InstanceId(19)), &mut present)), Handled::Yes);
    assert!(matches!(page.pending.grid(), Some((_, GridAction::LibraryType(LibraryType::Collections)))),
        "the command stages the same grid transaction");
}

/// **An empty answer under shelves stands below its heading, not on a shelf.** The fixed status
/// region sits a third of the way down the panel, which with shelves above the grid is the middle
/// of a shelf: the read-out drew over the posters. The document reserves one grid pitch under the
/// heading row instead, and the read-out stands in it and scrolls with the page.
#[test]
fn an_empty_answer_under_shelves_stands_below_its_heading() {
    let _guard = crate::testlock::serial();
    let mut fixture = Fixture::shelves(&["Recently Added"], 6);
    fixture.listing = fixture.listing.clone().with_library_type(LibraryType::Collections).with_fetch(SecFetch::Ready, 0);
    let mut page = fixture.screen();
    page.grid_fade = Xfade::new();
    page.page_fade = Xfade::new();
    page.relayout(None);
    assert_eq!(page.readout, Readout::Empty);
    assert_eq!(page.shelves.len(), 1);
    let (top, h) = page.layout.empty_band().expect("an empty answer reserves its band");
    assert_eq!(top, page.layout.grid_top(), "directly under the heading row");
    assert!(page.layout.doc_h() >= top + h, "the band is part of the document, so it can scroll into view");
    let frame = page.status_frame();
    let shelf_bottom = page.layout.shelf_y(0, page.scroll.pos) + page.layout.shelf_pitch(0);
    assert!(frame.y >= shelf_bottom, "the read-out ({}) must not overlap the shelf above ({shelf_bottom})", frame.y);
}

/// **Géneros is a section of its own now** (owner, 2026-12-16): the toolbar's Géneros chip is
/// gone, so the control is not a stop and the active genre set still reads through the same state.
#[test]
fn the_genres_chip_is_gone_because_genres_has_its_own_section() {
    let _guard = crate::testlock::serial();
    let mut fixture = Fixture::new();
    fixture.listing = fixture.listing.with_genres(vec![
        crate::browse::GenreEntry { id: "g1".into(), title: "Accion".into() },
    ]).with_genre(Some("g1"));
    let page = fixture.screen();
    let cx = fixture.cx(None);
    assert_eq!(page.toolbar_elems(), [SORT, FAVORITES, VIEW_MODE]);
    assert!(<LibraryScreen as Focusable<HostFixture>>::place(&page, &GENRES, &cx, At::Drawn).is_none());
    assert!(<LibraryScreen as Focusable<HostFixture>>::place(&page, &SUGGESTIONS, &cx, At::Drawn).is_none());
    let chip = page.toolbar_chip(GENRES, &cx);
    assert!(chip.value.to_str().unwrap().contains("Accion"), "the state still names the active genre");
}

/// The Favoritos pill is a remote-reachable toggle that filters the listing in place, never
/// navigating to another page.
#[test]
fn the_favorites_pill_filters_the_listing_in_place() {
    let _guard = crate::testlock::serial();
    let fixture = Fixture::new();
    let mut page = fixture.screen();
    let cx = fixture.cx(None);
    assert_eq!(page.toolbar_elems(), [SORT, FAVORITES, VIEW_MODE]);
    assert!(!page.favorites_on(&cx));
    assert_eq!(page.control_icon(FAVORITES, &cx), crate::ui::icons::Icon::Heart);
    assert!(<LibraryScreen as Focusable<HostFixture>>::place(&page, &FAVORITES, &cx, At::Drawn).is_some());
    let mut output = Vec::new();
    let mut present = crate::ui::present::Present::new();
    page.activate(FAVORITES, false, &cx,
        &mut Effects::new(&mut output, MachineId::Instance(InstanceId(19)), &mut present));
    assert!(output.iter().any(|effect| matches!(&effect.fx,
        Fx::App(AppFx::Store(StoreId::Browse, StoreCmd::Browse(BrowseCmd::Addressed {
            work: LibraryWork::Commit { query: Some(crate::stores::browse::QueryEdit::Favorites(true)), .. }, ..
        }))))), "the pill asks the store to filter by Favoritos");
}

/// **The paging chevrons are gone**: the grid pages itself with the vertical scroll, so neither
/// chevron is a toolbar stop any more (owner, 2026-12-16).
#[test]
fn the_paging_chevrons_are_gone_with_the_vertical_scroll() {
    let _guard = crate::testlock::serial();
    let fixture = Fixture::new();
    let page = fixture.screen();
    let cx = fixture.cx(None);
    assert!(<LibraryScreen as Focusable<HostFixture>>::place(&page, &PAGING_PREV, &cx, At::Drawn).is_none());
    assert!(<LibraryScreen as Focusable<HostFixture>>::place(&page, &PAGING_NEXT, &cx, At::Drawn).is_none());
}
