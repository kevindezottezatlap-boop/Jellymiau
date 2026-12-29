//! The Jellyfin lane's Up Next descriptor (issues #41/#42): one projection of the show's
//! `GET /Shows/NextUp` answer into the `UpNext` shape the HUD control and the auto-advance
//! countdown already read.


use super::*;

fn dto(json: &str) -> crate::jellyfin::BaseItemDto {
    serde_json::from_str(json).expect("fixture parses")
}

#[test]
fn a_next_episode_becomes_a_playable_up_next() {
    let it = dto(r#"{
        "Id": "ep2", "Name": "The Second One", "Type": "Episode",
        "SeriesId": "series9", "SeriesName": "The Show",
        "ParentIndexNumber": 2, "IndexNumber": 3,
        "RunTimeTicks": 36000000000,
        "ImageTags": {"Primary": "etag"}, "BackdropImageTags": [],
        "UserData": {"Played": false, "PlayCount": 0, "PlaybackPositionTicks": 0},
        "MediaSources": [{
            "Id": "ms-2",
            "MediaStreams": [
                {"Type": "Video", "Codec": "h264"},
                {"Type": "Audio", "Codec": "aac"}
            ]
        }]
    }"#);
    let u = up_next_from_dto(&it).expect("an episode must become an UpNext");
    assert_eq!(u.rk, "ep2");
    assert_eq!(u.part, "ms-2");
    assert_eq!(u.vcodec, "h264");
    assert_eq!(u.acodec, "aac");
    assert_eq!(u.show_title, "The Show");
    assert_eq!(u.ep_title, "The Second One");
    assert_eq!(u.season, 2);
    assert_eq!(u.index, 3);
    assert_eq!(u.dur_ms, 3_600_000, "3600 s at 36e9 ticks, carried in milliseconds");
    assert_eq!(u.resume_ms, 0);
}

#[test]
fn a_non_episode_answer_means_no_up_next() {
    // NextUp answers an episode in practice; the gate stays anyway — "up next" is a show idea,
    // the same rule the retired lane's up_next_of applied to its queue rows.
    let it = dto(r#"{"Id": "m1", "Name": "A Film", "Type": "Movie",
        "ImageTags": {}, "BackdropImageTags": []}"#);
    assert!(up_next_from_dto(&it).is_none());
}

fn ep(id: &str, season: u32, index: u32) -> crate::jellyfin::BaseItemDto {
    dto(&format!(r#"{{"Id": "{id}", "Name": "Ep {index}", "Type": "Episode",
        "SeriesId": "series9", "SeriesName": "The Show",
        "ParentIndexNumber": {season}, "IndexNumber": {index},
        "RunTimeTicks": 36000000000,
        "ImageTags": {{}}, "BackdropImageTags": [],
        "UserData": {{"Played": false, "PlayCount": 0, "PlaybackPositionTicks": 0}},
        "MediaSources": [{{"Id": "ms-{id}", "MediaStreams": [
            {{"Type": "Video", "Codec": "h264"}},
            {{"Type": "Audio", "Codec": "eac3"}}]}}]}}"#))
}

#[test]
fn up_next_is_the_row_after_the_playing_episode() {
    // `GET /Shows/{id}/Episodes?startItemId=<playing>&Limit=2` answers [playing, successor].
    // Jellyfin 12.4 answers `NextUp` with the in-progress episode itself, so the successor has to
    // come from the show's own ordering (issue #490).
    let window = vec![ep("ep9", 9, 9), ep("ep10", 9, 10)];
    let u = pick_after(&window, "ep9").expect("the successor must be offered");
    assert_eq!(u.rk, "ep10");
    assert_eq!(u.index, 10);
}

#[test]
fn a_window_that_does_not_start_at_the_playing_item_offers_nothing() {
    // A server that ignores `startItemId` answers from the show's first episode. The row after
    // that anchor is not this episode's successor, so the window is refused rather than trusted.
    let window = vec![ep("ep1", 1, 1), ep("ep2", 1, 2)];
    assert!(pick_after(&window, "ep9").is_none());
}

#[test]
fn the_last_episode_of_a_show_has_no_successor() {
    // `NextUp` for an in-progress episode answers that same episode, which must never be offered
    // to itself. Last episode of the show, or this shape, both read as "no up next".
    let window = vec![ep("ep10", 9, 10)];
    assert!(pick_after(&window, "ep10").is_none());
}

#[test]
fn a_regular_season_never_continues_into_the_specials() {
    // The server orders season 0 first, so the row after the last episode of season 4 is a
    // special that precedes the show. Offering it would be a leap backwards (issue #490).
    let window = vec![ep("ep19", 4, 19), ep("sp1", 0, 1)];
    assert!(pick_after(&window, "ep19").is_none());
}

#[test]
fn a_special_still_follows_a_special() {
    let window = vec![ep("sp1", 0, 1), ep("sp2", 0, 2)];
    assert_eq!(pick_after(&window, "sp1").expect("a special continues").rk, "sp2");
}
