//! The action row on the page's FIRST frame (issue #714): drawn whole, from the card that was
//! pressed, before the item's own record has answered.

use super::*;
use crate::catalog::{CatalogMovie, HubsSnapshot};
use crate::jellyfin::SERVER_ID;

fn card(json: serde_json::Value) -> CatalogMovie {
    let mut item = serde_json::json!({"Id": "film", "Name": "Film", "Type": "Movie",
        "RunTimeTicks": 72_000_000_000i64, "ImageTags": {"Primary": "p"}});
    item.as_object_mut().unwrap().extend(json.as_object().unwrap().clone());
    let page: crate::jellyfin::ItemsResult =
        serde_json::from_value(serde_json::json!({"Items": [item], "TotalRecordCount": 1})).unwrap();
    crate::jellyfin::movie_from_dto(&page.items[0], SERVER_ID, 0).unwrap()
}

fn user(played: bool, resume_min: i64, favorite: bool) -> serde_json::Value {
    serde_json::json!({"Played": played, "PlayCount": i64::from(played),
        "PlaybackPositionTicks": resume_min * 600_000_000, "IsFavorite": favorite})
}

fn source(id: &str) -> serde_json::Value {
    serde_json::json!({"Id": id, "MediaStreams": [
        {"Type": "Video", "Codec": "hevc", "Index": 0},
        {"Type": "Audio", "Codec": "eac3", "Index": 1},
        {"Type": "Audio", "Codec": "aac", "Index": 2},
        {"Type": "Subtitle", "Codec": "subrip", "Index": 3}]})
}

fn opened(rk: &str, shelves: Vec<(&str, Vec<CatalogMovie>)>) -> DetailScreen {
    DetailScreen::new(EntryId(7), SERVER_ID, rk.into(), HubsSnapshot::with_shelves_for_test(shelves).view())
}

fn row(screen: &DetailScreen, store: &crate::stores::metadata::MetadataStore) -> Vec<hero::HeroCtl> {
    let (ctls, n) = hero::hero_ctls(screen.hero_set(store.view()));
    ctls[..n].to_vec()
}

#[test]
fn a_film_opens_with_its_whole_action_row() {
    let store = crate::stores::metadata::MetadataStore::default();
    let film = card(serde_json::json!({"UserData": user(false, 46, true),
        "MediaSources": [source("a"), source("b")]}));
    let screen = opened("film", vec![("home.continue", vec![film])]);
    use hero::HeroCtl::*;
    assert_eq!(row(&screen, &store),
        [Play, Restart, Version, MarkWatched, Favorite, Audio, Subtitles, Artwork],
        "every control the item will have is in the first frame");
    assert_eq!(screen.play_label(store.view()), "46m", "Play already has its final width");
}

#[test]
fn a_watched_film_never_opens_as_not_watched() {
    let store = crate::stores::metadata::MetadataStore::default();
    let film = card(serde_json::json!({"UserData": user(true, 0, false), "MediaSources": [source("a")]}));
    let screen = opened("film", vec![("jf.latest.1", vec![film])]);
    assert!(row(&screen, &store).contains(&hero::HeroCtl::MarkUnwatched),
        "the pressed card carried the watched tick: {:?}", row(&screen, &store));
}

fn landed(d: Detail) {
    crate::metadata::set_current_for_test(super::tests::test_store().state_mut(), Some(d));
}

fn film(watched: bool, favorite: bool) -> Detail {
    let track = crate::metadata::Stream::default;
    Detail { sid: SERVER_ID, rk: "film".into(), kind: "movie".into(), title: "Film".into(), watched,
        is_favorite: favorite, dur_ms: 7_200_000, audio: vec![track(), track()], subs: vec![track()],
        ..Default::default() }
}

fn metadata_changed() -> ScreenEvent<super::tests::TestHost> {
    ScreenEvent::StoreChanged(StoreId::Metadata.ord(), 1)
}

fn writes(effects: &[crate::ui::machine::Stamped<super::tests::TestHost>]) -> Vec<crate::viewstate::Write> {
    effects.iter().filter_map(|e| match &e.fx {
        Fx::App(AppFx::Store(_, StoreCmd::ViewState(ViewStateCmd::Request { rk, write, .. }))) => {
            assert_eq!(rk, "film");
            Some(*write)
        }
        _ => None,
    }).collect()
}

fn audio_panels(effects: &[crate::ui::machine::Stamped<super::tests::TestHost>]) -> usize {
    effects.iter().filter(|e| matches!(&e.fx,
        Fx::App(AppFx::Content(ContentReq::Panel(ContentPanel::TrackPick { audio: true, .. }))))).count()
}

#[test]
fn the_landing_changes_nothing_in_a_films_row() {
    let _guard = crate::testlock::serial();
    super::tests::clear();
    let store = super::tests::test_store();
    let film_card = card(serde_json::json!({"UserData": user(true, 0, true), "MediaSources": [source("a")]}));
    let mut screen = opened("film", vec![("jf.latest.1", vec![film_card])]);
    let first = (row(&screen, store), screen.hero_set(store.view()), screen.play_label(store.view()));
    assert_eq!(first.1.favorite, Some(true), "the filled heart is there from the start");
    landed(film(true, true));
    super::tests::step(&mut screen, &metadata_changed(), None);
    assert_eq!(first, (row(&screen, store), screen.hero_set(store.view()), screen.play_label(store.view())));
    // ...and a page uncovered after another item took the store keeps what it had.
    super::tests::clear();
    assert_eq!(first, (row(&screen, store), screen.hero_set(store.view()), screen.play_label(store.view())));
}

#[test]
fn an_unknown_item_holds_its_discs_and_claims_no_state() {
    let _guard = crate::testlock::serial();
    super::tests::clear();
    let store = super::tests::test_store();
    let mut screen = opened("film", vec![]);
    use hero::HeroCtl::*;
    assert_eq!(row(&screen, store), [Play, MarkWatched, Favorite, Audio, Subtitles, Artwork]);
    for ctl in [MarkWatched, Favorite] {
        assert!(!screen.knows(ctl, store.view()), "{ctl:?} has no face yet");
        let (_, effects) = super::tests::step(&mut screen, &ScreenEvent::Activate(ctl.elem()), Some(ctl.elem()));
        assert!(writes(&effects).is_empty(), "{ctl:?} must not write the opposite of an unknown state");
    }
    landed(film(true, false));
    super::tests::step(&mut screen, &metadata_changed(), None);
    assert_eq!(row(&screen, store), [Play, MarkUnwatched, Favorite, Audio, Subtitles, Artwork],
        "only the face arrives, nothing moves");
    super::tests::clear();
}

#[test]
fn a_started_show_opens_on_its_next_episode() {
    let store = crate::stores::metadata::MetadataStore::default();
    let next = |season: i64, episode: i64, resume_min: i64| card(serde_json::json!({
        "Id": "ep", "Type": "Episode", "SeriesId": "show", "SeriesName": "Show",
        "ParentIndexNumber": season, "IndexNumber": episode,
        "UserData": user(false, resume_min, false), "MediaSources": [source("a")]}));
    let show = || card(serde_json::json!({"Id": "show", "Type": "Series",
        "UserData": user(false, 0, false)}));
    use hero::HeroCtl::*;
    let screen = opened("show", vec![("jf.nextup", vec![next(2, 3, 20)]), ("jf.latest.2", vec![show()])]);
    assert_eq!(row(&screen, &store), [Play, Restart, MarkWatched, Favorite, Audio, Subtitles, Artwork]);
    assert_eq!(screen.play_label(store.view()),
        crate::i18n::msg::browse_detail_season_episode_short(3, 2));
    assert!(screen.named_show(store.view()));
    let screen = opened("show", vec![("jf.nextup", vec![next(1, 1, 0)]), ("jf.latest.2", vec![show()])]);
    assert_eq!(screen.play_label(store.view()), "", "a show nobody has touched");
}

#[test]
fn a_press_before_the_landing_writes_and_shows_at_once() {
    let _guard = crate::testlock::serial();
    super::tests::clear();
    let store = super::tests::test_store();
    let film_card = card(serde_json::json!({"UserData": user(false, 46, false), "MediaSources": [source("a")]}));
    let mut screen = opened("film", vec![("home.continue", vec![film_card])]);
    use hero::HeroCtl::*;
    let (_, effects) = super::tests::step(&mut screen, &ScreenEvent::Activate(MarkWatched.elem()), Some(MarkWatched.elem()));
    assert_eq!(writes(&effects), [crate::viewstate::Write::Watched]);
    let (_, effects) = super::tests::step(&mut screen, &ScreenEvent::Activate(Favorite.elem()), Some(Favorite.elem()));
    assert_eq!(writes(&effects), [crate::viewstate::Write::Favorite(true)]);
    assert_eq!(row(&screen, store), [Play, MarkUnwatched, Favorite, Audio, Subtitles, Artwork]);
    assert_eq!(screen.hero_set(store.view()).favorite, Some(true));
}

#[test]
fn a_press_that_needs_the_item_waits_for_it_once() {
    let _guard = crate::testlock::serial();
    super::tests::clear();
    let audio = hero::HeroCtl::Audio.elem();
    let mut screen = opened("film", vec![]);
    let (_, effects) = super::tests::step(&mut screen, &ScreenEvent::Activate(audio), Some(audio));
    assert_eq!(audio_panels(&effects), 0, "there is no track list to open yet");
    landed(film(false, false));
    let (_, effects) = super::tests::step(&mut screen, &metadata_changed(), Some(audio));
    assert_eq!(audio_panels(&effects), 1);
    let (_, effects) = super::tests::step(&mut screen, &metadata_changed(), Some(audio));
    assert_eq!(audio_panels(&effects), 0);

    super::tests::clear();
    let mut screen = opened("film", vec![]);
    super::tests::step(&mut screen, &ScreenEvent::Activate(audio), Some(audio));
    let to = FocusKey { entry: EntryId(7), elem: hero::ELEM_PLAY };
    super::tests::step(&mut screen, &ScreenEvent::FocusMoved { from: None, to, by: By::Dir }, Some(hero::ELEM_PLAY));
    landed(film(false, false));
    let (_, effects) = super::tests::step(&mut screen, &metadata_changed(), Some(hero::ELEM_PLAY));
    assert_eq!(audio_panels(&effects), 0, "the viewer moved on");
    super::tests::clear();
}
