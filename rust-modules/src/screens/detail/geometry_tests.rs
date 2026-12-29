//! Geometry-only regressions for Detail's production focus and hit contracts.
//!
//! This file is intentionally separate from the migration census. It exercises
//! DetailScreen::place and HitMap together, so the test does not re-implement
//! any strip geometry or pointer inverse.

use super::*;
use crate::ui::focus::{FocusEngine, Outcome};
use crate::ui::hit::{HitMap, PointerKind};
use crate::ui::machine::{Chrome, Host, InputOwner, PressRead, ScreenId};
use crate::ui::screen::{Activate, At, By, Focusable, Hover, ScreenArg, Stop};

#[derive(Clone, PartialEq, Eq)]
struct TestArg;

impl LogicalState for TestArg {
    fn write(&self, w: &mut Canon) { w.u8(0); }
    fn probe(&self, out: &mut String) { out.push_str("detail-geometry"); }
}

impl ScreenArg for TestArg {
    fn chrome(&self) -> Chrome { Chrome::None }
    fn id(&self) -> ScreenId { ScreenId(701) }
    fn title(&self) -> Option<&str> { None }
    fn same_instance(&self, other: &Self) -> bool { self == other }
}

struct TestHost;

impl Host for TestHost {
    type Arg = TestArg;
    type Fx = AppFx;
    type Msg = AppMsg;
    type Elem = u32;
    type Views<'a> = ();
    // `super::super::` (detail -> screens -> family) rather than the absolute spelling: `family`
    // is the Settings family's shared vocabulary (the same module `screens::legal` and
    // `screens::settings` already reach with `super::family::`), not a sibling screen — see
    // `screens::family`'s own module doc.
    type Init = super::super::family::NoInit;
    type Memory = PageMemory;
}

thread_local! {
    // TEST ONLY: see `screens::detail::tests`'s `TEST_METADATA` for why this lives here rather
    // than being threaded as a parameter — same free-helper-fn shape, same reasoning.
    static TEST_METADATA: std::cell::UnsafeCell<crate::stores::metadata::MetadataStore> =
        std::cell::UnsafeCell::new(crate::stores::metadata::MetadataStore::default());
}

fn test_store() -> &'static mut crate::stores::metadata::MetadataStore {
    TEST_METADATA.with(|cell| unsafe { &mut *cell.get() })
}

impl crate::screens::registry::MetadataLike for TestHost {
    fn metadata<'a>(_cx: &Cx<'a, Self>) -> crate::metadata::MetadataView<'a> {
        test_store().view()
    }
}

fn cx<'a>(measure: &'a dyn crate::ui::machine::Measure, elem: Option<u32>) -> Cx<'a, TestHost> {
    Cx {
        views: (),
        tick: Default::default(),
        measure,
        press: PressRead::default(),
        focus: crate::ui::machine::FocusRead {
            current: elem.map(|elem| FocusKey { entry: EntryId(8), elem }),
        ..Default::default() },
        owner: crate::ui::machine::InputOwner::Entry(EntryId(8)),
    }
}

fn bare(sid: ServerId, rk: &str) -> DetailScreen {
    let mut screen = DetailScreen {
        entry: EntryId(8),
        sid,
        rk: rk.into(),
        keys: Vec::new(),
        next_elem: FIRST_ITEM_ELEM,
        key_by_local: Default::default(),
        local_by_key: Default::default(),
        return_pending: false,
        pending_season: None,
        season_settle: 0.0,
        preview_dwell: 0.0,
        preview_promoted: false,
        preview_art: 1.0,
        preview_prose: 1.0,
        preview_synopsis: 1.0,
        preview_chrome: 1.0,
        preview_field: 1.0,
        preview_base_scrim: 1.0,
        preview_logo: Spring::at(0.0),
        preview_played_for: None,
        preview_started_for: None,
        preview_had_picture: false,
        trailer_ctl: super::trailer::Transport::IDLE,
        restore_intent: None,
        teardown_cleared: false,
            preplay_on_land: false,
            opening: hero::Opening::default(),
            press_on_land: None,
        refresh: DetailRefreshPhase::None,
        refresh_gen: 0,
        scroll: Spring::at(0.0),
        scroll_target: 0.0,
        episode_scroll: Spring::at(0.0),
        episode_scale: [Spring::at(1.0); EP_SCALE_MAX],
        related: CardRow::new(),
        collection: CardRow::new(),
        extras: CardRow::new(),
        cast: CardRow::new(),
        guest_stars: CardRow::new(),
        season_rail: CardRow::new(),
        rail_seated: false,
        ctl_pop: CtlPop::new(),
        disc_verb_a: Spring::at(0.0),
        season_metrics: season::Metrics::new(),
        ground: AmbientWash::flat(theme::SURFACE_APP),
        selected: {
            // No production `HubsStore`/`CatalogState` is ever seeded in this file (fixtures come from
            // `crate::metadata::set_current_for_test`, not the hub catalog), so an empty owned
            // state stands in — `index_of_rk` finds nothing in it, exactly as the deleted
            // process-wide catalog found nothing here before Hubs ownership moved onto `CatalogState`.
            let catalog_state = crate::catalog::CatalogState::default();
            crate::catalog::movie(&catalog_state, crate::catalog::index_of_rk(&catalog_state, sid, rk).max(0) as usize)
                .filter(|_| crate::catalog::index_of_rk(&catalog_state, sid, rk) >= 0)
                .cloned()
        },
        spin_ms: 0.0,
        spin_phase: crate::ui::motion::Phase::default(),
        layout: std::cell::Cell::new(None),
        layout_pinned: std::cell::Cell::new(false),
        links: Default::default(),
        spot_facts: SpotFacts::default(),
        synopsis_open: false,
        audio_sid: None,
        sub_sid: None,
    };
    screen.sync_keys(test_store().view());
    screen
}

fn fixture(sid: ServerId) -> Detail {
    let episodes = (0..12).map(|i| crate::metadata::Episode {
        rk: format!("e{i}"),
        index: i,
        season: 1,
        title: format!("Episode {i}"),
        dur_ms: 60_000,
        ..Default::default()
    }).collect();
    let related = (0..12).map(|i| crate::catalog::CatalogMovie {
        sid,
        rk: format!("r{i}"),
        title: format!("Related {i}"),
        ..Default::default()
    }).collect();
    let cast = (0..12).map(|i| crate::metadata::Cast {
        tag: format!("Person {i}"),
        role: "Role".into(),
        thumb: String::new(),
        id: i,
        tag_key: format!("person-{i}"),
    }).collect();
    Detail {
        sid,
        rk: "show".into(),
        is_show: true,
        kind: "show".into(),
        seasons: vec![crate::metadata::Season {
            rk: "season-1".into(),
            index: 1,
            title: "Season 1".into(),
            leaf_count: 12,
            viewed_leaf_count: 0,
        }],
        episodes,
        related,
        cast,
        ..Default::default()
    }
}

fn install(d: Detail) -> crate::testlock::Serial {
    let guard = crate::testlock::serial();
    crate::metadata::set_current_for_test(test_store().state_mut(), Some(d));
    guard
}

fn clear() {
    crate::metadata::set_current_for_test(test_store().state_mut(), None);
}

#[test]
fn populated_detail_geometry_uses_recorded_metrics() {
    let sid = ServerId::UNSET;
    let mut d = fixture(sid);
    d.title = "Measured show".into();
    d.part = "/synthetic-part".into();
    d.audio = vec![crate::metadata::Stream {
        lang: "A long measured original audio language name".into(),
        codec: "aac".into(),
        ..Default::default()
    }];
    d.summary = "A synopsis with enough separate words to wrap into several measured lines. ".repeat(30);
    for ep in &mut d.episodes {
        ep.title = "A measured episode with a longer title".into();
        ep.summary = "Episode prose must also use the supplied metrics. ".repeat(8);
    }
    let _serial = install(d);
    crate::ui::rec::assert_measured_geometry(|measure| {
        let mut s = bare(sid, "show");
        let meta = test_store().view();
        s.season_metrics.update(s.detail(meta).unwrap(), measure);
        let context = cx(measure, None);
        let mut groups = Vec::new();
        Focusable::<TestHost>::groups(&s, &context, &mut groups);
        assert!(groups.len() >= 5, "exercise the populated production groups");
        let mut bits = Vec::new();
        for g in groups {
            bits.extend([g.extent.x, g.extent.y, g.extent.w, g.extent.h].map(f32::to_bits));
        }
        let mut elems = Vec::new();
        let (controls, n) = hero::hero_ctls(s.hero_set(meta));
        elems.extend(controls[..n].iter().map(|ctl| ctl.elem()));
        elems.extend(s.keys.iter().map(|key| key.elem));
        for elem in elems {
            for at in [At::Drawn, At::SpringTarget] {
                let p = Focusable::<TestHost>::place(&s, &elem, &context, at).unwrap_or_else(|| panic!("populated element {elem} must place"));
                bits.extend([p.rect.x, p.rect.y, p.rect.w, p.rect.h].map(f32::to_bits));
            }
        }
        bits
    });
    clear();
}

fn stop(key: FocusKey<u32>, placed: Placed) -> Stop<u32> {
    Stop {
        key,
        rect: placed.rect,
        rest_rect: placed.rest_rect,
        clip: placed.clip,
        hover: Hover::Focus,
        activate: Activate::Press,
    }
}

fn move_dir(
    engine: &mut FocusEngine<u32>,
    screen: &DetailScreen,
    owner: InputOwner,
    dir: Dir,
    context: &Cx<'_, TestHost>,
) -> Outcome<u32> {
    let mut links = Vec::new();
    crate::ui::screen::Screen::<TestHost>::links(screen, &mut links);
    let outcome = engine.move_dir(owner, screen, &links, dir, context);
    if let Some(at) = engine.current(owner) {
        assert_eq!(engine.current_group(owner), Focusable::<TestHost>::group_of(screen, &at.elem, context),
            "the engine must record the group {dir:?} landed in");
    }
    outcome
}

fn expect_move(outcome: Outcome<u32>, expectation: &str) -> FocusKey<u32> {
    match outcome {
        Outcome::Moved { to, .. } => to,
        other => panic!("{expectation}: expected a move, got {other:?}"),
    }
}

fn scroll_to(screen: &mut DetailScreen, section: i32) {
    let top = {
        let detail = screen.detail(test_store().view()).expect("fixture detail must be mounted");
        screen.section_top(section, detail, &crate::ui::fixture::FixtureMeasure)
    };
    screen.scroll.jump(top);
    screen.scroll_target = top;
}

/// RIGHT from any season reaches the episode list and LEFT comes back, wherever the page is
/// scrolled. The header row spans almost the whole width, so to the geometric search it was zero
/// away sideways: scrolled, with the card near the top, RIGHT went up to the discs instead.
#[test]
fn seasons_and_episodes_cross_to_each_other_at_every_scroll() {
    let sid = ServerId::UNSET;
    let _guard = install(fixture_with_seasons(sid, 2, 0));
    let mut screen = bare(sid, "show");
    let measure = crate::ui::fixture::FixtureMeasure;
    let owner = InputOwner::Entry(EntryId(8));
    let key = |screen: &DetailScreen, local| FocusKey { entry: EntryId(8), elem: screen.engine_key(local).unwrap() };
    let group = |screen: &DetailScreen, elem| Focusable::<TestHost>::group_of(screen, &elem, &cx(&measure, Some(elem)));
    scroll_to(&mut screen, 1);
    let deepest = screen.scroll_target;
    for step in 0..=8 {
        screen.scroll_target = deepest * step as f32 / 8.0;
        screen.scroll.jump(screen.scroll_target);
        for (from, dir, from_group, to_group) in [
            (season::elem(0).unwrap(), Dir::Right, season::SEASON_GROUP, episodes::EPISODES_GROUP),
            (season::elem(1).unwrap(), Dir::Right, season::SEASON_GROUP, episodes::EPISODES_GROUP),
            (episodes::elem(0, episodes::Row::Still).unwrap(), Dir::Left, episodes::EPISODES_GROUP, season::SEASON_GROUP),
        ] {
            let from = key(&screen, from);
            let mut engine = FocusEngine::new();
            engine.set(owner, from, Some(from_group), crate::ui::screen::By::Restore);
            let context = cx(&measure, Some(from.elem));
            let to = expect_move(move_dir(&mut engine, &screen, owner, dir, &context), "crossing");
            assert_eq!(group(&screen, to.elem), Some(to_group), "{dir:?} at scroll {}", screen.scroll_target);
        }
    }
    clear();
}

fn assert_strip_hit_geometry(screen: &DetailScreen, elems: &[u32], measure: &crate::ui::fixture::FixtureMeasure, require_clip: bool) {
    let context = cx(measure, None);
    let placed: Vec<_> = elems.iter().filter_map(|elem| {
        let elem = screen.engine_key(*elem).expect("fixture item has an engine identity");
        Focusable::<TestHost>::place(screen, &elem, &context, At::Drawn).map(|placed| {
            (FocusKey { entry: EntryId(8), elem }, placed)
        })
    }).collect();
    assert_eq!(placed.len(), elems.len(), "every production strip stop must place");

    let mut hit = HitMap::new();
    hit.fill(placed.iter().map(|(key, placed)| stop(*key, *placed)).collect());
    hit.swap();

    let mut visible = 0;
    let mut clipped = 0;
    let mut offscreen = 0;
    for (key, placed) in &placed {
        let shown = placed.rect.intersect(placed.clip).intersect(Rect::FULL);
        if shown.w > 0.0 && shown.h > 0.0 {
            visible += 1;
            if shown.w < placed.rect.w || shown.h < placed.rect.h {
                clipped += 1;
            }
            let resolved = hit.resolve(Some(key.entry), PointerKind::Click, shown.cx(), shown.cy(), None);
            assert_eq!(resolved.hit, Some(*key), "visible intersection must hit its tile");
            assert_eq!(resolved.activate.map(|(hit, _)| hit), Some(*key));
        } else {
            offscreen += 1;
            let resolved = hit.resolve(Some(key.entry), PointerKind::Click, placed.rect.cx(), placed.rect.cy(), None);
            assert_eq!(resolved.hit, None, "a fully offscreen tile must miss");
            assert!(resolved.miss);
        }
    }
    assert!(visible > 0, "fixture must expose visible strip geometry");
    if require_clip {
        assert!(clipped > 0, "fixture must exercise a clipped strip tile");
    }
    assert!(offscreen > 0, "fixture must exercise a fully offscreen strip tile");

    for pair in placed.windows(2) {
        let left = pair[0].1.rect;
        let right = pair[1].1.rect;
        let gap = right.x - (left.x + left.w);
        if gap > 0.0 {
            let point = (left.x + left.w + gap * 0.5, left.cy());
            if Rect::FULL.contains(point.0, point.1) {
                let resolved = hit.resolve(
                    Some(pair[0].0.entry),
                    PointerKind::Click,
                    point.0,
                    point.1,
                    None,
                );
                assert!(resolved.miss, "the visible gutter between drawn tiles is not a stop");
                assert_eq!(resolved.hit, None);
            }
        }
    }
}

#[test]
fn detail_focus_navigation_walks_the_filmstrip_through_the_column_and_both_rows() {
    let sid = ServerId::UNSET;
    let _guard = install(fixture(sid));
    let mut screen = bare(sid, "show");
    let measure = crate::ui::fixture::FixtureMeasure;
    let detail = test_store().view().current().expect("fixture detail must be mounted");
    screen.season_metrics.update(detail, &measure);
    let context = cx(&measure, None);
    let owner = InputOwner::Entry(EntryId(8));
    let mut engine = FocusEngine::new();
    let season_card = FocusKey { entry: EntryId(8), elem: screen.engine_key(season::elem(0).unwrap()).unwrap() };
    let still = FocusKey { entry: EntryId(8), elem: screen.engine_key(episodes::elem(0, episodes::Row::Still).unwrap()).unwrap() };
    let text = FocusKey { entry: EntryId(8), elem: screen.engine_key(episodes::elem(0, episodes::Row::Text).unwrap()).unwrap() };

    // Issue #449: the season COLUMN sits LEFT of the episode list, so RIGHT enters the list and
    // LEFT from the still returns to the column.
    assert!(matches!(engine.set(owner, season_card, Some(season::SEASON_GROUP), By::Restore), Outcome::Moved { .. }));
    let got_still = expect_move(
        move_dir(&mut engine, &screen, owner, Dir::Right, &context),
        "the season column's RIGHT must enter the episode list",
    );
    assert_eq!(got_still, still);
    let got_text = expect_move(
        move_dir(&mut engine, &screen, owner, Dir::Right, &context),
        "the still must reach its own text block",
    );
    assert_eq!(got_text, text);
    let got_still_again = expect_move(
        move_dir(&mut engine, &screen, owner, Dir::Left, &context),
        "the text block must return to its still",
    );
    assert_eq!(got_still_again, still);
    let back_column = expect_move(
        move_dir(&mut engine, &screen, owner, Dir::Left, &context),
        "the first episode's still must return to the season column",
    );
    assert_eq!(back_column, season_card);

    // DOWN from the LAST episode leaves the list for the next section (no trap at the bottom).
    let last = FocusKey { entry: EntryId(8), elem: screen.engine_key(episodes::elem(11, episodes::Row::Still).unwrap()).unwrap() };
    assert!(matches!(engine.set(owner, last, Some(episodes::EPISODES_GROUP), By::Restore), Outcome::Moved { .. }));
    let out = expect_move(
        move_dir(&mut engine, &screen, owner, Dir::Down, &context),
        "the last episode must enter the next section",
    );
    assert!(
        matches!(screen.locate(out.elem, test_store().view()), Some(Located::Cast(_))),
        "DOWN must leave the list for the cast section, got {out:?}"
    );

    for row in [episodes::Row::Still, episodes::Row::Text] {
        let first = FocusKey { entry: EntryId(8), elem: screen.engine_key(episodes::elem(0, row).unwrap()).unwrap() };
        let last = FocusKey { entry: EntryId(8), elem: screen.engine_key(episodes::elem(11, row).unwrap()).unwrap() };
        let mut at = first;
        assert!(matches!(engine.set(owner, first, Some(episodes::EPISODES_GROUP), By::Restore), Outcome::Moved { .. }));
        for _ in 0..11 {
            at = expect_move(
                move_dir(&mut engine, &screen, owner, Dir::Down, &context),
                "DOWN must walk one episode",
            );
        }
        assert_eq!(at, last, "DOWN must reach the last episode for {row:?}");
        for _ in 0..11 {
            at = expect_move(
                move_dir(&mut engine, &screen, owner, Dir::Up, &context),
                "UP must walk one episode",
            );
        }
        assert_eq!(at, first, "UP must reach the first episode for {row:?}");
    }
    clear();
}

#[test]
fn detail_focus_places_and_hit_map_agree_for_all_three_scrolled_strips() {
    let sid = ServerId::UNSET;
    let _guard = install(fixture(sid));
    let mut screen = bare(sid, "show");
    let measure = crate::ui::fixture::FixtureMeasure;
    let episode_elems: Vec<_> = (0..12).map(|i| episodes::elem(i, episodes::Row::Still).unwrap()).collect();
    let related_elems: Vec<_> = (0..12).map(|i| related::elem(i).unwrap()).collect();
    let cast_elems: Vec<_> = (0..12).map(|i| cast::elem(i).unwrap()).collect();

    // The episode list is VERTICAL now (issue #498): it rides the page scroll, so its hit geometry
    // is checked at the list's own top with no per-strip scroll (rows are either visible or fully
    // off-screen — no left/right clipping).
    scroll_to(&mut screen, 2);
    assert_strip_hit_geometry(&screen, &episode_elems, &measure, false);

    for focus in [0, 6, 11] {
        for _ in 0..180 {
            screen.related.update(12, Some(focus), &related::STYLE, 1.0 / 60.0);
            screen.cast.update(12, Some(focus), &crate::ui::card_row::RowStyle::CAST, 1.0 / 60.0);
        }
        for _ in 0..180 {
            screen.related.update(12, None, &related::STYLE, 1.0 / 60.0);
            screen.cast.update(12, None, &crate::ui::card_row::RowStyle::CAST, 1.0 / 60.0);
        }
        scroll_to(&mut screen, 3);
        assert_strip_hit_geometry(&screen, &related_elems, &measure, true);
        scroll_to(&mut screen, 4);
        assert_strip_hit_geometry(&screen, &cast_elems, &measure, true);
    }
    clear();
}

/// A fixture with several seasons whose tabs, being short, cluster on the left of the strip —
/// far from where the filmstrip's later episode columns sit. Reproduces
/// <https://reddit.com> field report: UP out of the filmstrip must land on the *selected*
/// season tab (`cur_season`), not on whichever tab happens to be geometrically nearest the
/// episode card the cursor came from.
fn fixture_with_seasons(sid: ServerId, season_count: usize, cur_season: usize) -> Detail {
    let mut d = fixture(sid);
    d.seasons = (0..season_count)
        .map(|i| crate::metadata::Season {
            rk: format!("season-{i}"),
            index: i as i64,
            title: format!("Season {i}"),
            leaf_count: 12,
            viewed_leaf_count: 0,
        })
        .collect();
    d.cur_season = cur_season;
    d
}

#[test]
fn detail_focus_left_from_the_list_lands_on_the_selected_season_not_the_nearest_card() {
    let sid = ServerId::UNSET;

    // cur_season is the TOP card; focus starts on the first episode's still, whose y sits near the
    // top card — the selected one here, so this arm only proves LEFT exits the list.
    {
        let _guard = install(fixture_with_seasons(sid, 5, 0));
        let mut screen = bare(sid, "show");
        let measure = crate::ui::fixture::FixtureMeasure;
        let detail = test_store().view().current().expect("fixture detail must be mounted");
        screen.season_metrics.update(detail, &measure);
        let context = cx(&measure, None);
        let owner = InputOwner::Entry(EntryId(8));
        let mut engine = FocusEngine::new();
        let selected_card = FocusKey {
            entry: EntryId(8),
            elem: screen.engine_key(season::elem(0).unwrap()).unwrap(),
        };
        let far_episode = FocusKey {
            entry: EntryId(8),
            elem: screen.engine_key(episodes::elem(0, episodes::Row::Still).unwrap()).unwrap(),
        };
        assert!(matches!(
            engine.set(owner, far_episode, Some(episodes::EPISODES_GROUP), By::Restore),
            Outcome::Moved { .. }
        ));
        let left = expect_move(
            move_dir(&mut engine, &screen, owner, Dir::Left, &context),
            "LEFT from the first episode must reach the season column",
        );
        assert_eq!(
            left, selected_card,
            "LEFT must land on the SELECTED season (index 0), not whichever card is nearest the episode's y"
        );
        clear();
    }

    // cur_season is the BOTTOM card; focus starts on the FIRST episode, whose still's y position is
    // nearest the top (unselected) card — the strong case: the seat must pick the selected card, not
    // the geometric nearest.
    {
        let _guard = install(fixture_with_seasons(sid, 5, 4));
        let mut screen = bare(sid, "show");
        let measure = crate::ui::fixture::FixtureMeasure;
        let detail = test_store().view().current().expect("fixture detail must be mounted");
        screen.season_metrics.update(detail, &measure);
        let context = cx(&measure, None);
        let owner = InputOwner::Entry(EntryId(8));
        let mut engine = FocusEngine::new();
        let selected_card = FocusKey {
            entry: EntryId(8),
            elem: screen.engine_key(season::elem(4).unwrap()).unwrap(),
        };
        let first_episode = FocusKey {
            entry: EntryId(8),
            elem: screen.engine_key(episodes::elem(0, episodes::Row::Still).unwrap()).unwrap(),
        };
        assert!(matches!(
            engine.set(owner, first_episode, Some(episodes::EPISODES_GROUP), By::Restore),
            Outcome::Moved { .. }
        ));
        let left = expect_move(
            move_dir(&mut engine, &screen, owner, Dir::Left, &context),
            "LEFT from the first episode must reach the season column",
        );
        assert_eq!(
            left, selected_card,
            "LEFT must land on the SELECTED season (index 4), not the card nearest the first episode's y"
        );
        clear();
    }
}

/// **The linked facts never stand between the action row and the page below it** (#445, #620): DOWN
/// from the buttons goes straight to the shelf, UP from any card of it lands on the line above, and
/// the lines are walked from there, both ways. With no shelf to go to, DOWN does take the links.
#[test]
fn down_goes_past_the_linked_facts_and_up_walks_through_them() {
    let sid = ServerId::UNSET;
    let mut d = super::tests::linked_film(sid, "show");
    d.cast = (0..5).map(|i| crate::metadata::Cast { tag: format!("A{i}"), tag_key: format!("a{i}"),
        role: String::new(), id: 0, thumb: String::new() }).collect();
    let measure = crate::ui::fixture::FixtureMeasure;
    let context = cx(&measure, None);
    let owner = InputOwner::Entry(EntryId(8));
    let word = |screen: &DetailScreen, key: FocusKey<u32>| -> String {
        let links = screen.links(test_store().view(), &measure);
        links.chip(key.elem).map_or(String::new(), |c| c.label.to_str().unwrap().to_owned())
    };
    let _guard = install(d);
    let screen = bare(sid, "show");
    let mut engine = FocusEngine::new();
    let play = FocusKey { entry: EntryId(8), elem: screen.engine_key(hero::ELEM_PLAY).unwrap() };
    assert!(matches!(engine.set(owner, play, Some(hero::HERO_GROUP), By::Restore), Outcome::Moved { .. }));
    let mut go = |dir| expect_move(move_dir(&mut engine, &screen, owner, dir, &context), "a step");
    let group = |key: FocusKey<u32>| Focusable::<TestHost>::group_of(&screen, &key.elem, &context);
    assert_eq!(group(go(Dir::Down)), Some(cast::CAST_GROUP), "one press, one shelf");
    go(Dir::Right);
    go(Dir::Right);
    assert_eq!(word(&screen, go(Dir::Up)), "heist", "UP from ANY card lands on the line above");
    assert_eq!(word(&screen, go(Dir::Up)), "Studio One", "the studios' row");
    let genres = [go(Dir::Up), go(Dir::Right)].map(|key| word(&screen, key));
    assert_eq!(genres, ["Animated", "Short"].map(crate::metadata::localized_genre), "along the genres");
    go(Dir::Left);
    assert_eq!(word(&screen, go(Dir::Up)), "Ana", "a row's head leads to the head of the next");
    assert_eq!(word(&screen, go(Dir::Right)), "Luis", "along the writers");
    assert_eq!(word(&screen, go(Dir::Up)), "Ana", "the director's row, on top");
    assert_eq!(group(go(Dir::Up)), Some(hero::HERO_GROUP));
}

/// The studios are one line: a further one that does not fit is left out, linked or not, and a
/// shorter one after it still takes its place.
#[test]
fn a_studio_that_does_not_fit_never_opens_a_second_line() {
    let measure = crate::ui::fixture::FixtureMeasure;
    let film = super::tests::linked_film(ServerId::UNSET, "film");
    let one = Detail { studios: vec!["A24".into()], studio_ids: vec!["s0".into()], ..film.clone() };
    let long = "Studio ".repeat(40);
    for middle in ["s1", ""] {
        let many = Detail { studios: vec!["A24".into(), long.clone(), "BBC".into()],
            studio_ids: vec!["s0".into(), middle.into(), "s2".into()], ..film.clone() };
        assert_eq!(table::facts_h(&many, &measure), table::facts_h(&one, &measure));
    }
}
