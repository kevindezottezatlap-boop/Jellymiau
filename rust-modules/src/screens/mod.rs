//! **The application's OWNED screens** (restructure spec §2.1 `screens/`, phase 5b): the Settings
//! family — the surface with its own stack, the root, Legal and its documents, Privacy & data
//! (consent, in both its modes) and Favourite libraries (onboard, in both its modes) — as
//! `Screen` impls the dispatcher mounts, steps, focuses through the engine, hit-tests through the
//! map and draws. No `static mut` here: every screen's state is a field of the instance the
//! container owns (§6.1), and the family's shared visual grammar is `ui/table_screen.rs`'s
//! components (5a) plus `ui/route_screen.rs`'s layout, which stays a library concern.
//!
//! Layer rule (§2.1): a screen names `ui/`, `stores/`, the data crates and this directory's
//! `registry`; never `app/` and never a sibling screen module — a rule `ci/check-deps.sh`'s
//! `layer` and `sibling` gates hold from phase 10. The `Arg` enum, the page alphabet and the
//! mounter's one match are `registry`'s since that phase; what is left in `app/bridge.rs` is the
//! concrete host and the rig it lends the dispatcher.

pub(crate) mod about_panel;
pub(crate) mod account_menu;
pub(crate) mod alt_sources;
pub(crate) mod preplay_window;
pub(crate) mod tracks_panel;
pub(crate) mod track_pick;
pub(crate) mod images;
pub(crate) mod collection;
pub(crate) mod genre_shelves;
pub(crate) mod playlists;
pub(crate) mod detail;
pub(crate) mod person;
pub(crate) mod person_bio;
pub(crate) mod home;
pub(crate) mod item_menu;
pub(crate) mod library;
pub(crate) mod search;
pub(crate) mod family;
pub(crate) mod jf_login; // Jellyfin sign-in - a server/user/password form, not a QR
pub(crate) mod onboard;
pub(crate) mod plaintext_question;
pub(crate) mod player;
pub(crate) mod registry;
pub(crate) mod settings;
pub(crate) mod servers; // the Jellyfin flavor's server picker - gated inside, like jf_login
