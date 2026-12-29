//! #319: the subtitle appearance is written by Settings and has to come back at boot. The three
//! steps are process globals whose only boot-time reader is `restore_subtitle_appearance`, so the
//! thing worth grading is the wiring: a file with the picks, loaded, and read back through the
//! same accessors the picker and the composer use.

use super::boot::restore_subtitle_appearance;

fn restore(scale: u8, position: u8, background: u8) {
    crate::route::restore_subtitle_scale_step(scale);
    crate::route::restore_subtitle_position_step(position);
    crate::route::restore_subtitle_background_step(background);
}

#[test]
fn a_subtitle_appearance_in_the_file_is_what_the_picker_and_the_composer_read_after_boot() {
    let _serial = crate::testlock::serial();
    let dir = crate::server::session::TempSession::new("boot-subtitle-appearance");
    std::fs::write(
        dir.path(),
        r#"{"client_id":"cid-test","subtitle_scale":3,"subtitle_position":2,"subtitle_background":1}"#,
    )
    .expect("the fixture writes");
    // The factory look first, so a pass cannot come from a leftover global.
    restore(crate::route::SUBTITLE_SCALE_FACTORY, 0, 0);

    let loaded = crate::server::session::load();
    assert_eq!(loaded.subtitle_scale(), 3, "the file carried the pick");
    restore_subtitle_appearance(&loaded);

    assert_eq!(crate::route::subtitle_scale_step(), 3, "the picker reads the file's pick");
    assert_eq!(crate::route::subtitle_position_step(), 2);
    assert_eq!(crate::route::subtitle_background_step(), 1);
    assert_eq!(
        crate::route::subtitle_style_overrides(),
        "FontSize=30\nMarginV=45\nBorderStyle=4\nBackColour=&H80000000",
        "and so does the composer"
    );
    restore(crate::route::SUBTITLE_SCALE_FACTORY, 0, 0);
}

#[test]
fn a_session_without_a_size_pick_draws_the_factory_look() {
    let _serial = crate::testlock::serial();
    let dir = crate::server::session::TempSession::new("boot-subtitle-appearance-absent");
    std::fs::write(dir.path(), r#"{"client_id":"cid-test"}"#).expect("the fixture writes");
    restore(1, 0, 0);

    let loaded = crate::server::session::load();
    assert_eq!(
        loaded.subtitle_scale(),
        crate::route::SUBTITLE_SCALE_FACTORY,
        "a session written before the field existed must land on the factory size"
    );
    restore_subtitle_appearance(&loaded);
    assert_eq!(crate::route::subtitle_scale_step(), crate::route::SUBTITLE_SCALE_FACTORY);
    assert_eq!(crate::route::subtitle_style_overrides(), "", "and it must ask for no override");
}

/// **The install's accent survives a relaunch, and an install that never picked one keeps the
/// violet it always drew.** Both halves in one test: the second is what makes the first safe to
/// ship, because every existing install has no field in its file.
#[test]
fn the_picked_accent_comes_back_at_boot_and_an_unset_one_is_todays_violet() {
    let _serial = crate::testlock::serial();
    let dir = crate::server::session::TempSession::new("boot-accent");
    // No field at all: the file an install that never opened Ajustes has.
    std::fs::write(dir.path(), r#"{"client_id":"cid-test"}"#).expect("the fixture writes");
    crate::ui::theme::set_accent_index(0);
    let plain = crate::server::session::load();
    crate::ui::theme::set_accent_index(plain.accent_index);
    assert_eq!(crate::ui::theme::accent(), crate::ui::theme::ACCENT, "unset is today's violet");
    assert_eq!(crate::ui::theme::accent_index(), 0, "and it is index 0, not a lucky match");

    // The picker's third disc.
    std::fs::write(dir.path(), r#"{"client_id":"cid-test","accent_index":3}"#).expect("the fixture writes");
    let picked = crate::server::session::load();
    assert_eq!(picked.accent_index, 3, "the file carried the pick");
    crate::ui::theme::set_accent_index(picked.accent_index);
    assert_eq!(crate::ui::theme::accent(), crate::ui::theme::ACCENTS[3]);
    assert_ne!(crate::ui::theme::accent(), crate::ui::theme::ACCENT, "it is not the default");
    crate::ui::theme::set_accent_index(0);
}

/// **The theme background comes back at boot, and an install that never picked one clears to the
/// same grey it always did** — the property that makes the whole theme story shippable, because
/// every existing session file has no field.
#[test]
fn the_picked_theme_comes_back_at_boot_and_an_unset_one_is_todays_ground() {
    let _serial = crate::testlock::serial();
    let dir = crate::server::session::TempSession::new("boot-theme");
    crate::ui::theme::set_theme_index(0);
    std::fs::write(dir.path(), r#"{"client_id":"cid-test"}"#).expect("the fixture writes");
    let plain = crate::server::session::load();
    crate::ui::theme::set_theme_index(plain.theme_index);
    assert_eq!(crate::ui::theme::clear_rgb(), crate::ui::theme::CLEAR_RGB, "unset is today's grey");
    assert_eq!(crate::ui::theme::theme_index(), 0);

    std::fs::write(dir.path(), r#"{"client_id":"cid-test","theme_index":1}"#).expect("the fixture writes");
    let picked = crate::server::session::load();
    assert_eq!(picked.theme_index, 1, "the file carried the pick");
    crate::ui::theme::set_theme_index(picked.theme_index);
    assert_eq!(crate::ui::theme::clear_rgb(), (0.0, 0.0, 0.0), "black OLED");
    // Out of range clamps to the first theme rather than panicking.
    crate::ui::theme::set_theme_index(200);
    assert_eq!(crate::ui::theme::theme_index(), 0);
    assert_eq!(crate::ui::theme::clear_rgb(), crate::ui::theme::CLEAR_RGB);
}
