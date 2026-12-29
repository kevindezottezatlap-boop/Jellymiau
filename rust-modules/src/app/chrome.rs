//! Application-owned data for the shared bar. Capture before stepping a frame; paint consumes
//! borrowed strings and never opens the session file or polls the Browse vocabulary.

use crate::ui::containers::tabs::StripMember;
use crate::ui::dispatch::STRIP_BASE;
use crate::ui::machine::{FocusKey, Measure};
use crate::ui::widgets::{self, ChromeRead, ProfileChipRead, TabLabels, TopFocus};
use crate::stores::browse::{DirectoryView, SecKind};
use crate::collection::LibView;

/// **Which vocabulary the shared bar speaks** (2026-12-14, the Jellyfin-TV-style bar). On Home,
/// Search, Favorites and Detail it is the GLOBAL row of destinations. Inside a library — the
/// Library page itself or one of its view listings — it becomes that library's own row: a Back
/// mark, the kind's tabs ([`LibView::tabs`]) and the Search mark. While Settings is up the global
/// row drops its Home pill (owner, 2026-12-15): Back is the way out there, and a Home control
/// beside it did the same thing twice.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum ChromeMode {
    #[default]
    Global,
    Library(SecKind),
    Settings,
    /// Settings and its subpages (servers, add server): the shared row with the leading Back mark,
    /// immediately before the Home icon.
    SettingsBack,
}

/// The Back mark of a library row, owned by the strip's control namespace.
pub(crate) const BACK_KEY: u32 = crate::ui::dispatch::LIBRARY_BACK_KEY;

/// The strip key of one library view.
pub(crate) fn view_key(view: LibView) -> u32 {
    view.strip_key()
}


#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Pill {
    Home,
    Section(SecKind),
    /// The favourites listing: not a library section, so it has no `SecKind` of its own, but it
    /// is drawn in the same strip and must keep a stable index while sections come and go.
    Favorites,
    Search,
}

pub(crate) fn tab_count(directory: DirectoryView<'_>) -> usize {
    1 + directory.tab_count() + 2
}

pub(crate) fn pill_at(directory: DirectoryView<'_>, i: usize) -> Pill {
    pill_in(i, tab_count(directory) - 1, |tab| directory.tab_kind(tab))
}

fn pill_in(
    i: usize,
    search: usize,
    kind_at: impl Fn(usize) -> Option<SecKind>,
) -> Pill {
    if i == search {
        Pill::Search
    } else if i + 1 == search {
        Pill::Favorites
    } else if let Some(section) = i.checked_sub(1) {
        kind_at(section).map(Pill::Section).unwrap_or(Pill::Home)
    } else {
        Pill::Home
    }
}

pub(crate) fn pill_of(directory: DirectoryView<'_>, pill: Pill) -> Option<usize> {
    let search = tab_count(directory) - 1;
    pill_index(pill, search, |kind| directory.tab_of_kind(kind))
}

fn pill_index(
    pill: Pill,
    search: usize,
    tab_of: impl Fn(SecKind) -> Option<usize>,
) -> Option<usize> {
    match pill {
        Pill::Home => Some(0),
        Pill::Section(kind) => tab_of(kind).map(|i| i + 1),
        Pill::Favorites => Some(search - 1),
        Pill::Search => Some(search),
    }
}

#[derive(Default)]
pub(crate) struct ChromeSnapshot {
    tabs_generation: Option<u32>,
    /// The vocabulary asked for this frame ([`Self::set_mode`]) and the one the labels were built
    /// for; a difference rebuilds them exactly as a new directory generation does.
    mode: ChromeMode,
    built_mode: Option<ChromeMode>,
    /// Whether the library row was built with the Colecciones tab (`route::collections()`, #545):
    /// a change of the preference rebuilds the labels exactly as a new directory generation does.
    collections: bool,
    profile_generation: Option<u32>,
    session_watch: crate::server::session::VisibleSessionWatch,
    labels: Vec<String>,
    /// Which pills are MARKS rather than words, in strip order (`ui::widgets::TabLabels`). The
    /// supplied Butaca mockup names every fixed destination, so these stay empty.
    icons: Vec<Option<crate::ui::icons::Icon>>,
    keys: Vec<u32>,
    widths: Vec<f32>,
    thumb: String,
    initial: std::ffi::CString,
    name: std::ffi::CString,
    name_w: f32,
}

impl ChromeSnapshot {
    pub(crate) fn refresh(&mut self, measure: &dyn Measure, directory: DirectoryView<'_>) {
        self.refresh_with_profile(measure, directory, None);
    }

    pub(crate) fn refresh_with_profile(&mut self, measure: &dyn Measure, directory: DirectoryView<'_>,
        captured: Option<(&crate::server::session::CurrentProfile, &crate::server::session::Session)>) {
        let generation = directory.tabs_gen();
        let collections = crate::route::collections();
        if self.tabs_generation != Some(generation) || self.built_mode != Some(self.mode)
            || self.collections != collections
        {
            self.labels.clear();
            self.icons.clear();
            self.keys.clear();
            self.built_mode = Some(self.mode);
            self.collections = collections;
        }
        if let (ChromeMode::Library(kind), true) = (self.mode, self.labels.is_empty()) {
            // **A library's own row**: Back as a bare mark at the leading edge, the kind's tabs as
            // words, Search as a bare mark at the end. No Home mark: it did the same thing Back
            // does (owner, 2026-12-15). Marks carry no word here because the words are the tabs;
            // a mark with an empty label draws as a square (`widgets::tab_widths`).
            self.labels.push(String::new());
            self.icons.push(Some(crate::ui::icons::Icon::ChevronLeft));
            self.keys.push(BACK_KEY);
            for view in LibView::tabs(kind) {
                self.labels.push(view.label(kind));
                self.icons.push(None);
                self.keys.push(view_key(view));
            }
            self.widths = widgets::tab_widths(&self.labels, &self.icons, measure);
            self.tabs_generation = Some(generation);
        }
        if self.labels.is_empty() {
            // Settings leads with the same Back mark a library row wears, right beside
            // the Home icon (owner, 2026-12-17).
            if matches!(self.mode, ChromeMode::SettingsBack) {
                self.labels.push(String::new());
                self.icons.push(Some(crate::ui::icons::Icon::ChevronLeft));
                self.keys.push(BACK_KEY);
            }
            // The supplied mockup names every destination in the strip. Keep the stable keys and
            // measured labels while leaving the mark channel empty.
            // **Inicio, Favoritos y Buscar son iconos** (owner, 2026-12-16): the two library
            // kinds keep their words, the other destinations are bare marks. Settings keeps the
            // Home icon too (owner, 2026-12-16: "recuperar icono inicio para ajustes también");
            // like the mockup's `active="ajustes"`, no pill is lit there — the gear is.
            self.labels.push(String::new());
            self.icons.push(Some(crate::ui::icons::Icon::Home));
            self.keys.push(STRIP_BASE);
            for i in 0..directory.tab_count() {
                let Some(kind) = directory.tab_kind(i) else { continue };
                self.labels.push(match kind {
                    SecKind::Movie => crate::i18n::msg::browse_kind_movies(),
                    SecKind::Show => crate::i18n::msg::browse_kind_tv_shows(),
                    SecKind::Video => crate::i18n::msg::browse_kind_other_videos(),
                }.into());
                self.icons.push(None);
                self.keys.push(STRIP_BASE + match kind {
                    SecKind::Movie => 1,
                    SecKind::Show => 2,
                    SecKind::Video => 5,
                });
            }
            self.labels.push(String::new());
            self.icons.push(Some(crate::ui::icons::Icon::Heart));
            self.keys.push(STRIP_BASE + 6);
            self.widths = widgets::tab_widths(&self.labels, &self.icons, measure);
            self.tabs_generation = Some(generation);
        }
        let generation = captured.map_or_else(crate::server::session::current_gen, |(profile, _)| profile.generation);
        let session_changed = captured.is_none() && self.session_watch.changed();
        if self.profile_generation != Some(generation) || session_changed {
            let current = captured.map_or_else(crate::server::session::current, |(profile, _)| profile.user.clone());
            let account = if let Some((_, saved)) = captured { saved.account(current.as_ref()) }
                else { crate::server::session::peek().account(current.as_ref()) };
            self.thumb = current.map(|user| user.thumb).unwrap_or_default();
            let label = crate::screens::account_menu::chip_label(&account);
            let initial = account.name.as_deref().and_then(|name| name.chars().next())
                .map(|c| c.to_uppercase().to_string()).unwrap_or_default();
            (self.initial, self.name, self.name_w) =
                widgets::profile_chip_text(&label, &initial, measure);
            self.profile_generation = Some(generation);
        }
    }

    pub(crate) fn labels(&self) -> TabLabels<'_> {
        TabLabels {
            generation: self.tabs_generation.unwrap_or(0),
            labels: &self.labels,
            icons: &self.icons,
        }
    }

    /// The strip member key at pill index `i`, in the container's own vocabulary
    /// (`dispatch::STRIP_BASE + stable_id`), never a display position. `None` for an index the
    /// current vocabulary does not have.
    pub(crate) fn elem_at(&self, i: usize) -> Option<u32> {
        self.keys.get(i).copied()
    }

    pub(crate) fn library_selection(&self, kind: SecKind) -> u32 {
        let elem = STRIP_BASE + match kind { SecKind::Movie => 1, SecKind::Show => 2, SecKind::Video => 5 };
        self.keys.iter().position(|key| *key == elem).unwrap_or(0) as u32
    }

    /// Ask for a vocabulary; the next refresh rebuilds the row when it differs.
    pub(crate) fn set_mode(&mut self, mode: ChromeMode) {
        self.mode = mode;
    }

    #[cfg(test)]
    pub(crate) fn mode(&self) -> ChromeMode {
        self.mode
    }

    /// The pill index of a library view in the library row (0 when absent).
    pub(crate) fn view_selection(&self, view: LibView) -> u32 {
        self.keys.iter().position(|key| *key == view_key(view)).unwrap_or(0) as u32
    }

    pub(crate) fn search_selection(&self) -> u32 {
        self.keys.iter().position(|key| *key == STRIP_BASE + 3).unwrap_or(0) as u32
    }

    pub(crate) fn profile(&self) -> ProfileChipRead<'_> {
        ProfileChipRead { thumb: &self.thumb, initial: &self.initial, name: &self.name,
            name_w: self.name_w }
    }

    pub(crate) fn read(&self, chip_expand: f32) -> ChromeRead<'_> {
        ChromeRead { profile: self.profile(), labels: self.labels(), chip_expand }
    }

    pub(crate) fn focus(&self, focus: Option<FocusKey<u32>>) -> TopFocus {
        match focus.map(|focus| focus.elem) {
            Some(key) if key == STRIP_BASE + 4 => TopFocus::Chip,
            Some(key) => self.keys.iter().position(|&id| id == key).map(TopFocus::Pill).unwrap_or(TopFocus::Away),
            None => TopFocus::Away,
        }
    }

    /// `scroll` is the shared strip's current offset (`StripRender::scroll_pos`, owned by
    /// `app::bridge::Bridge`) — a parameter because this snapshot holds no `StripRender` of its
    /// own; the `Bridge` methods that call this are the one place both live.
    pub(crate) fn members(&self, selected: i32, focus: Option<FocusKey<u32>>, scroll: f32, out: &mut Vec<StripMember<u32>>) {
        out.clear();
        widgets::tab_members(&self.widths, &self.keys, selected, self.focus(focus), scroll, out);
        // The bar's right-hand action disc, after the pills and beside the profile chip. The
        // profile chip itself opens the server/profile menu (owner, 2026-12-17: the separate
        // settings disc duplicated it and is removed; settings is a row of that menu).
        out.push(StripMember::new(STRIP_BASE + 3, widgets::SEARCH_DISC_FRAME));
        // Published in the order it is drawn, which is the order LEFT and RIGHT walk.
        out.push(StripMember::new(STRIP_BASE + 4, widgets::CHIP_FRAME));
    }

    #[cfg(test)]
    pub(crate) fn seed_for_test(&mut self, name: &str, initial: &str, labels: &[&str], measure: &dyn Measure) {
        self.tabs_generation = Some(1);
        self.built_mode = Some(self.mode);
        self.labels = labels.iter().map(|s| (*s).to_owned()).collect();
        self.icons = vec![None; self.labels.len()];
        self.keys = (0..self.labels.len()).map(|i| STRIP_BASE + i as u32).collect();
        self.widths = widgets::tab_widths(&self.labels, &self.icons, measure);
        self.profile_generation = Some(1);
        self.thumb.clear();
        (self.initial, self.name, self.name_w) =
            widgets::profile_chip_text(name, initial, measure);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::browse::{DirectorySnapshot, SectionView, SrcRow};
    use crate::ui::machine::EntryId;

    fn directory(kinds: &[SecKind]) -> DirectorySnapshot {
        DirectorySnapshot::fixture(7, 0, kinds.iter().enumerate().map(|(i, &kind)| SectionView {
            sid: Some(crate::registry::ServerId::from_raw((i / 2) as u16)),
            key: i as i64 + 1,
            kind,
            row: SrcRow { section: i, title: format!("Library {i}"), pinned: true,
                ..Default::default() },
        }).collect())
    }

    #[test]
    fn session_refresh_rebuilds_the_profile_chip_without_a_profile_switch() {
        let _serial = crate::testlock::serial();
        let _session = crate::server::session::TempSession::new("chrome-session-refresh");
        let mut snapshot = ChromeSnapshot::default();
        let directory = directory(&[]);
        crate::server::session::install_transient_for_test(true);
        snapshot.refresh(&crate::ui::fixture::FixtureMeasure, directory.view());
        assert_eq!(snapshot.name.to_str().unwrap(), "Sign in");
        crate::server::session::save(&crate::server::session::Session {
            client_id: "synthetic-client".into(), account_token: "synthetic-token".into(),
            home_users: vec![crate::server::session::HomeUserRef {
                title: "Synthetic owner".into(), admin: true, ..Default::default()
            }], ..Default::default()
        });
        snapshot.refresh(&crate::ui::fixture::FixtureMeasure, directory.view());
        assert_eq!(snapshot.name.to_str().unwrap(), "Synthetic owner");
    }

    #[test]
    fn published_bar_focus_uses_destination_identity_not_position() {
        let snapshot = ChromeSnapshot { labels: vec!["Home".into(), "TV Shows".into(), String::new()],
            icons: vec![None, None, Some(crate::ui::icons::Icon::Search)],
            keys: vec![STRIP_BASE, STRIP_BASE + 2, STRIP_BASE + 3], ..Default::default() };
        let at = |id| Some(FocusKey { entry: EntryId(1), elem: STRIP_BASE + id });
        assert_eq!(snapshot.focus(at(2)), TopFocus::Pill(1));
        assert_eq!(snapshot.focus(at(3)), TopFocus::Pill(2));
        assert_eq!(snapshot.focus(at(1)), TopFocus::Away);
        assert_eq!(snapshot.focus(at(4)), TopFocus::Chip,
            "the real profile chip keeps its stable element even when not enumerated here");
        for elem in [0, 1] {
            assert_eq!(snapshot.focus(Some(FocusKey { entry: EntryId(1), elem })), TopFocus::Away);
        }
    }

    #[test]
    fn four_libraries_on_two_servers_publish_two_type_destinations() {
        let directory = directory(&[SecKind::Movie, SecKind::Show, SecKind::Movie, SecKind::Show]);
        let mut snapshot = ChromeSnapshot {
            profile_generation: Some(crate::server::session::current_gen()), ..Default::default()
        };
        snapshot.refresh(&crate::ui::fixture::FixtureMeasure, directory.view());
        assert_eq!(snapshot.keys, vec![STRIP_BASE, STRIP_BASE + 1, STRIP_BASE + 2, STRIP_BASE + 6]);
        assert_eq!(snapshot.labels, ["", "Movies", "TV Shows", ""],
            "Inicio y Favoritos son iconos; Buscar es el disco de la derecha, no una píldora");
        let marks: Vec<_> = snapshot.icons.iter().map(|i| i.map(|i| format!("{i:?}"))).collect();
        assert_eq!(
            marks,
            [
                Some("Home".to_string()),
                None,
                None,
                Some("Heart".to_string()),
            ],
            "Inicio y Favoritos son iconos; las bibliotecas nombran su tipo"
        );
        let mut members = Vec::new();
        snapshot.members(0, None, 0.0, &mut members);
        assert_eq!(members.iter().map(|member| member.elem).collect::<Vec<_>>(),
            vec![STRIP_BASE, STRIP_BASE + 1, STRIP_BASE + 2,
                STRIP_BASE + 6, STRIP_BASE + 3, STRIP_BASE + 4],
            "the pills, the bar's Search disc, then the chip");
        assert!(members.windows(2).all(|m| m[0].target.x < m[1].target.x),
            "LEFT and RIGHT walk the bar in the order it is drawn");
        let chip = members[5].target;
        assert_eq!((chip.x, chip.y, chip.w, chip.h),
            (widgets::CHIP_FRAME.x, widgets::CHIP_FRAME.y, widgets::CHIP_FRAME.w, widgets::CHIP_FRAME.h),
            "the profile chip is the member the click test reads, at its own frame");
    }

    /// **Inside a library the bar speaks that library's own row** (2026-12-14): Back as a bare
    /// mark, the kind's Jellyfin-TV tabs, Search as a bare mark — and back to the global row the
    /// moment the mode returns to Global. No Home mark: Back does the same (2026-12-15).
    #[test]
    fn a_library_mode_publishes_back_its_tabs_and_search() {
        let directory = directory(&[SecKind::Movie, SecKind::Show]);
        let mut snapshot = ChromeSnapshot {
            profile_generation: Some(crate::server::session::current_gen()), ..Default::default()
        };
        snapshot.set_mode(ChromeMode::Library(SecKind::Show));
        snapshot.refresh(&crate::ui::fixture::FixtureMeasure, directory.view());
        assert_eq!(snapshot.mode(), ChromeMode::Library(SecKind::Show));
        let views: Vec<u32> = LibView::tabs(SecKind::Show).iter().map(|v| view_key(*v)).collect();
        let mut want = vec![BACK_KEY];
        want.extend(views);
        assert_eq!(snapshot.keys, want);
        assert_eq!(snapshot.labels[0], "", "Back is a bare mark");
        assert_eq!(snapshot.labels[1], "TV Shows", "the first tab is the library's own kind");
        assert_eq!(snapshot.labels.len(), 1 + 6, "Series has six Jellyfin-TV tabs without Redes; Search is the bar's disc");
        assert_eq!(snapshot.view_selection(LibView::Upcoming), 3);
        assert_eq!(LibView::from_strip_key(view_key(LibView::Episodes)), Some(LibView::Episodes));
        assert!(!LibView::tabs(SecKind::Show).contains(&LibView::Studios), "Redes is gone");
        assert_eq!(LibView::from_strip_key(BACK_KEY), None, "Back is not a view");

        snapshot.set_mode(ChromeMode::Global);
        snapshot.refresh(&crate::ui::fixture::FixtureMeasure, directory.view());
        assert_eq!(snapshot.keys, vec![STRIP_BASE, STRIP_BASE + 1, STRIP_BASE + 2, STRIP_BASE + 6]);
    }

    /// **While Settings is up the bar has no Home pill** (2026-12-15): Back is the way out there.
    /// The other destinations keep their stable keys, so a press still lands where it did.
    #[test]
    fn a_settings_mode_publishes_the_destinations_with_home_and_no_lit_pill() {
        let directory = directory(&[SecKind::Movie, SecKind::Show]);
        let mut snapshot = ChromeSnapshot {
            profile_generation: Some(crate::server::session::current_gen()), ..Default::default()
        };
        snapshot.set_mode(ChromeMode::Settings);
        snapshot.refresh(&crate::ui::fixture::FixtureMeasure, directory.view());
        assert_eq!(snapshot.keys, vec![STRIP_BASE, STRIP_BASE + 1, STRIP_BASE + 2, STRIP_BASE + 6]);
        assert_eq!(snapshot.labels, ["", "Movies", "TV Shows", ""]);
        assert_eq!(snapshot.icons[0], Some(crate::ui::icons::Icon::Home),
            "the Home icon is back on the Settings bar");
    }

    /// A Settings subpage keeps the Settings destinations and adds the Back mark in front of
    /// Home, so it reads like a library row's leading Back.
    #[test]
    fn a_settings_back_mode_leads_with_the_back_mark_before_home() {
        let directory = directory(&[SecKind::Movie, SecKind::Show]);
        let mut snapshot = ChromeSnapshot {
            profile_generation: Some(crate::server::session::current_gen()), ..Default::default()
        };
        snapshot.set_mode(ChromeMode::SettingsBack);
        snapshot.refresh(&crate::ui::fixture::FixtureMeasure, directory.view());
        assert_eq!(snapshot.keys, vec![BACK_KEY, STRIP_BASE, STRIP_BASE + 1, STRIP_BASE + 2, STRIP_BASE + 6]);
        assert_eq!(snapshot.labels, ["", "", "Movies", "TV Shows", ""]);
        assert_eq!(snapshot.icons[0], Some(crate::ui::icons::Icon::ChevronLeft));
        assert_eq!(snapshot.icons[1], Some(crate::ui::icons::Icon::Home));
    }

    #[test]
    fn other_videos_publishes_its_own_type_destination() {
        let directory = directory(&[SecKind::Movie, SecKind::Show, SecKind::Video]);
        let mut snapshot = ChromeSnapshot {
            profile_generation: Some(crate::server::session::current_gen()), ..Default::default()
        };
        snapshot.refresh(&crate::ui::fixture::FixtureMeasure, directory.view());
        assert_eq!(snapshot.keys, vec![STRIP_BASE, STRIP_BASE + 1, STRIP_BASE + 2, STRIP_BASE + 5, STRIP_BASE + 6]);
        assert_eq!(snapshot.labels, ["", "Movies", "TV Shows", "Other Videos", ""]);
        // **The second comp marks three of the six**: Inicio, Favoritos and Buscar are icon items
        // there, the three library kinds keep their words.
        let marks: Vec<_> = snapshot.icons.iter().map(|i| i.map(|i| format!("{i:?}"))).collect();
        assert_eq!(
            marks,
            [
                Some("Home".to_string()),
                None,
                None,
                None,
                Some("Heart".to_string()),
            ],
        );
        assert_eq!(pill_at(directory.view(), 3), Pill::Section(SecKind::Video));
        assert_eq!(pill_of(directory.view(), Pill::Section(SecKind::Video)), Some(3));
        assert_eq!(snapshot.library_selection(SecKind::Video), 3);
    }

    #[test]
    fn every_projected_pill_round_trips_by_stable_section_identity() {
        use crate::stores::browse::SecKind::{Movie, Show};
        let kinds = [Movie, Show];
        let at = |i| kinds.get(i).copied();
        let search = kinds.len() + 2;
        assert_eq!(pill_in(0, search, at), Pill::Home);
        assert_eq!(pill_in(1, search, at), Pill::Section(Movie));
        assert_eq!(pill_in(2, search, at), Pill::Section(Show));
        assert_eq!(pill_in(search - 1, search, at), Pill::Favorites);
        assert_eq!(pill_in(search, search, at), Pill::Search);
        assert_eq!(pill_in(search + 1, search, at), Pill::Home);
        let pos = |kind| kinds.iter().position(|&candidate| candidate == kind);
        for i in 0..=search {
            assert_eq!(pill_index(pill_in(i, search, at), search, pos), Some(i));
        }
        assert_eq!(pill_index(Pill::Section(Show), search, |_| None), None,
            "a type the captured strip no longer contains borrows no other position");
        assert_eq!(pill_in(1, 3, |_| None), Pill::Home,
            "an unfilled section slot falls back to the one fixed destination");
    }

    #[test]
    fn chrome_production_reads_only_its_retained_directory() {
        let src = include_str!("chrome.rs");
        let production = src.split("#[cfg(test)]").next().unwrap();
        assert!(!production.contains("crate::browse::"),
            "Chrome must read only its retained Browse directory");
    }

    #[test]
    fn shared_widgets_read_no_live_application_vocabulary() {
        let src = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/widgets.rs"),
        ).expect("read widgets.rs");
        let live = src.lines().filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>().join("\n");
        for forbidden in ["crate::browse::", "crate::server::session::", "crate::screens::"] {
            assert!(!live.contains(forbidden),
                "shared widgets must consume captured app projections, found {forbidden}");
        }
    }
}
