//! The physically owned Playlists model and fetch transport. Each production `Bridge` owns one
//! [`PlaylistsStore`]; the page reads the playlists and one playlist's entries through it.

use crate::registry::ServerId;
use crate::ui::machine::{Cx, Effects, Handled, Host, Machine};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use super::StoreEv;

#[derive(Clone, Debug)]
pub(crate) enum PlaylistsCmd {
    /// Mount the playlists page: fetch the account's playlists.
    Open { sid: ServerId },
    /// OK on a playlist: fetch its entries. `name` is the section header the entries page wears.
    /// No `sid`: the entries always belong to the already-open list's server.
    OpenPlaylist { id: String, name: String },
    /// Remove one occurrence of the open playlist (the screen confirmed it). `occurrence` is the
    /// row's `#index:stamp` key when the server duplicated a `PlaylistItemId`, else the wire id.
    Remove { playlist: String, occurrence: String },
    /// Move one occurrence of the open playlist to `index` (0-based destination).
    Move { playlist: String, occurrence: String, index: usize },
    /// Create a new playlist named `name` (the screen's field already trimmed it for the write).
    Create { name: String },
    /// Rename the playlist `playlist` to `name`.
    Rename { playlist: String, name: String },
    /// Add the item `item` (a media id) to the playlist `playlist`.
    Add { playlist: String, item: String },
    Close,
}

pub(crate) struct PlaylistsStore {
    state: crate::playlists::PlaylistsState,
    adapter: Arc<crate::playlists::PlaylistsAdapter>,
    notice_gen: AtomicU32,
    notice_dirty: AtomicBool,
}

impl Default for PlaylistsStore {
    fn default() -> Self {
        Self {
            state: Default::default(),
            adapter: Arc::new(Default::default()),
            notice_gen: AtomicU32::new(0),
            notice_dirty: AtomicBool::new(false),
        }
    }
}

impl PlaylistsStore {
    fn bump(&self) {
        self.notice_dirty.store(true, Ordering::Relaxed);
        self.notice_gen.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn gen(&self) -> u32 {
        self.notice_gen.load(Ordering::Relaxed)
    }

    pub(crate) fn take_notice(&self) -> Option<u32> {
        self.notice_dirty.swap(false, Ordering::Relaxed).then(|| self.gen())
    }

    pub(crate) fn view(&self) -> crate::playlists::PlaylistsView<'_> {
        self.state.view()
    }

    pub(crate) fn run(&mut self, cmd: PlaylistsCmd) -> bool {
        let changed = self.state.run(&self.adapter, cmd);
        if changed {
            self.bump();
        }
        changed
    }

    pub(crate) fn pump(&mut self, gate: &crate::ui::landgate::Gate) -> bool {
        let changed = self.state.pump_with_gate(&self.adapter, gate);
        if changed {
            self.bump();
        }
        changed
    }

    #[cfg(test)]
    pub(crate) fn install_for_test(&mut self, playlists: Vec<crate::jellyfin::playlists::Playlist>) {
        self.state.install_for_test(playlists);
        self.bump();
    }

    #[cfg(test)]
    pub(crate) fn install_entries_for_test(&mut self, rows: Vec<crate::jellyfin::playlists::PlaylistEntry>) {
        self.state.install_entries_for_test(rows);
        self.bump();
    }
}

impl<H: Host> Machine<H> for PlaylistsStore {
    type Ev = StoreEv<PlaylistsCmd>;
    fn step(&mut self, ev: &Self::Ev, _cx: &Cx<'_, H>, _fx: &mut Effects<'_, H>) -> Handled {
        match ev {
            StoreEv::Cmd(cmd) => {
                self.run(cmd.clone());
            }
            StoreEv::Pump { .. } => {
                self.pump(&crate::ui::landgate::Gate::default());
            }
        }
        Handled::Yes
    }
}
