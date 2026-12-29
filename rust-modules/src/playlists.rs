//! Playlist-page data model: read-only, one physically owned state machine, one generation-stamped
//! mailbox and one small worker at a time. The two pages — the account's playlists, and one
//! playlist's entries — are two jobs. All network work runs off the frame thread; landings are
//! applied by [`PlaylistsState::pump_with_gate`].

use crate::registry::ServerId;
use std::panic::catch_unwind;
use std::sync::Arc;

const RETRY_FRAMES: u32 = 120;

/// What one of the page's two reads is doing. Both the list and a playlist's entries answer with
/// the same four states; the page maps them onto its own read-outs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PlaylistsStatus {
    #[default]
    Loading,
    Ready,
    Empty,
    Failed,
}

/// What a write (remove / move) is doing. The entries page reads it: a rejection is read out
/// (never silent) and the list is left exactly as it was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum WritePhase {
    #[default]
    Idle,
    /// A write is queued or in flight. One at a time; a further write is dropped until it lands.
    Busy,
    /// The last write was refused, or the order moved under it. The list is unchanged.
    Rejected,
}

/// A write the page confirmed: remove or move one occurrence, create a playlist, rename one, or
/// add an item to one.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum Write {
    Remove { playlist: String, occurrence: String },
    Move { playlist: String, occurrence: String, index: usize },
    Create { name: String },
    Rename { playlist: String, name: String },
    Add { playlist: String, item: String },
}

/// What the playlists page holds: the account's playlists, and — once one is opened — its rows.
/// The list and the entries are one owner because OK on a playlist READS the same store rather than
/// pushing a second screen, and the entries must survive BACK to the list exactly as they were.
pub(crate) struct Playlists {
    pub(crate) sid: ServerId,
    pub(crate) status: PlaylistsStatus,
    pub(crate) playlists: Vec<crate::jellyfin::playlists::Playlist>,
    /// The playlist whose entries are open, if any: its id and its display name (the section
    /// header the entries page wears).
    pub(crate) open: Option<(String, String)>,
    pub(crate) entries_status: PlaylistsStatus,
    pub(crate) entries: Vec<crate::jellyfin::playlists::PlaylistEntry>,
    /// The write awaiting its worker turn, if any. Private: the screen reads [`Self::write_phase`].
    write: Option<Write>,
    /// What the last write is doing, for the entries page's read-out.
    pub(crate) write_phase: WritePhase,
    /// The last add's outcome, read out by the add-mode selector before it closes.
    pub(crate) add_outcome: Option<crate::jellyfin::playlists::AddOutcome>,
}

impl Playlists {
    fn list_loading(sid: ServerId) -> Self {
        Self {
            sid,
            status: PlaylistsStatus::Loading,
            playlists: Vec::new(),
            open: None,
            entries_status: PlaylistsStatus::Loading,
            entries: Vec::new(),
            write: None,
            write_phase: WritePhase::Idle,
            add_outcome: None,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct PlaylistsView<'a> {
    current: Option<&'a Playlists>,
}

impl<'a> PlaylistsView<'a> {
    pub(crate) fn current(self) -> Option<&'a Playlists> {
        self.current
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum Job {
    List,
    Entries { id: String },
    Write(Write),
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum Landing {
    List(Vec<crate::jellyfin::playlists::Playlist>),
    Entries(Vec<crate::jellyfin::playlists::PlaylistEntry>),
    Write { ok: bool },
    /// A create landed: the list reloads on success.
    Create { ok: bool },
    /// A rename landed: the list reloads on success, and the open playlist's name follows.
    Rename { playlist: String, name: String, ok: bool },
    /// An add landed: the selector reads the outcome and closes.
    Add { outcome: crate::jellyfin::playlists::AddOutcome },
    Transport,
}

/// One job on the worker: the page's reads, and the writes its list and entries pages perform —
/// all answered by the Jellyfin client. A `None` from a read is a transport failure; a write folds
/// its refusal into `ok: false`, exactly as the data layer reports it.
fn run_job(sid: ServerId, job: Job) -> Landing {
    let run = || -> Result<Landing, Landing> {
        Ok(match job {
            Job::List => match crate::jellyfin::playlists::playlists(sid) {
                Some(list) => Landing::List(list),
                None => Landing::Transport,
            },
            Job::Entries { id } => match crate::jellyfin::playlists::entries(sid, &id) {
                Some(rows) => Landing::Entries(rows),
                None => Landing::Transport,
            },
            Job::Write(Write::Remove { playlist, occurrence }) => Landing::Write {
                ok: crate::jellyfin::playlists::remove(sid, &playlist, &occurrence),
            },
            Job::Write(Write::Move { playlist, occurrence, index }) => Landing::Write {
                ok: crate::jellyfin::playlists::move_entry(sid, &playlist, &occurrence, index),
            },
            Job::Write(Write::Create { name }) => Landing::Create {
                ok: crate::jellyfin::playlists::create(sid, &name).is_some(),
            },
            Job::Write(Write::Rename { playlist, name }) => {
                let ok = crate::jellyfin::playlists::rename(sid, &playlist, &name);
                Landing::Rename { playlist, name: name.trim().to_string(), ok }
            }
            Job::Write(Write::Add { playlist, item }) => Landing::Add {
                outcome: crate::jellyfin::playlists::add(sid, &playlist, &item),
            },
        })
    };
    run().unwrap_or_else(|failed| failed)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Mail {
    gen: u32,
    what: Landing,
}

pub(crate) fn validate_record(slot: u32, value: &serde_json::Value) -> Result<(), &'static str> {
    if slot != 0 {
        return Err("invalid playlists slot");
    }
    let mail: Mail = serde_json::from_value(value.clone()).map_err(|_| "invalid playlists reply")?;
    if mail.gen == 0 {
        return Err("invalid playlists reply generation");
    }
    if serde_json::to_value(&mail).ok().as_ref() != Some(value) {
        return Err("noncanonical playlists reply");
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct PlaylistsAdapter {
    fetch: crate::stores::Fetch<Mail>,
}

impl PlaylistsAdapter {
    fn land(&self, generation: u32, what: Landing) {
        self.fetch.post(Mail { gen: generation, what }, |old| old.gen < generation);
    }
}

pub(crate) struct PlaylistsState {
    current: Option<Playlists>,
    generation: u32,
    retry_cd: u32,
}

impl Default for PlaylistsState {
    fn default() -> Self {
        Self { current: None, generation: 0, retry_cd: 0 }
    }
}

impl PlaylistsState {
    pub(crate) fn view(&self) -> PlaylistsView<'_> {
        PlaylistsView { current: self.current.as_ref() }
    }

    fn supersede(&mut self, adapter: &PlaylistsAdapter) {
        self.generation = self.generation.checked_add(1).expect("playlists generation exhausted");
        adapter.fetch.clear();
        self.retry_cd = 0;
    }

    pub(crate) fn run(
        &mut self,
        adapter: &Arc<PlaylistsAdapter>,
        cmd: crate::stores::playlists::PlaylistsCmd,
    ) -> bool {
        use crate::stores::playlists::PlaylistsCmd;
        match cmd {
            PlaylistsCmd::Open { sid } => {
                if let Some(current) = self.current.as_mut().filter(|c| c.sid == sid) {
                    let retry = current.status == PlaylistsStatus::Failed;
                    if retry {
                        current.status = PlaylistsStatus::Loading;
                        self.retry_cd = 0;
                    }
                    return retry;
                }
                self.supersede(adapter);
                self.current = Some(Playlists::list_loading(sid));
                true
            }
            PlaylistsCmd::OpenPlaylist { id, name } => {
                let Some(current) = self.current.as_mut() else { return false };
                if current.open.as_ref().map(|(open, _)| open) == Some(&id) {
                    let retry = current.entries_status == PlaylistsStatus::Failed;
                    if retry {
                        current.entries_status = PlaylistsStatus::Loading;
                        self.retry_cd = 0;
                    }
                    return retry;
                }
                current.open = Some((id, name));
                current.entries_status = PlaylistsStatus::Loading;
                current.entries.clear();
                // The entries read supersedes any in-flight list job: both land through the one
                // mailbox, and a stale list landing must not clobber the entries now on screen.
                self.generation = self.generation.checked_add(1).expect("playlists generation exhausted");
                adapter.fetch.clear();
                self.retry_cd = 0;
                true
            }
            PlaylistsCmd::Close => {
                self.supersede(adapter);
                self.current.take().is_some()
            }
            PlaylistsCmd::Remove { playlist, occurrence } => {
                let Some(current) = self.current.as_mut() else { return false };
                if current.write_phase == WritePhase::Busy {
                    return false;
                }
                current.write = Some(Write::Remove { playlist, occurrence });
                current.write_phase = WritePhase::Busy;
                true
            }
            PlaylistsCmd::Move { playlist, occurrence, index } => {
                let Some(current) = self.current.as_mut() else { return false };
                if current.write_phase == WritePhase::Busy {
                    return false;
                }
                current.write = Some(Write::Move { playlist, occurrence, index });
                current.write_phase = WritePhase::Busy;
                true
            }
            PlaylistsCmd::Create { name } => {
                let Some(current) = self.current.as_mut() else { return false };
                if current.write_phase == WritePhase::Busy {
                    return false;
                }
                current.write = Some(Write::Create { name });
                current.write_phase = WritePhase::Busy;
                true
            }
            PlaylistsCmd::Rename { playlist, name } => {
                let Some(current) = self.current.as_mut() else { return false };
                if current.write_phase == WritePhase::Busy {
                    return false;
                }
                current.write = Some(Write::Rename { playlist, name });
                current.write_phase = WritePhase::Busy;
                true
            }
            PlaylistsCmd::Add { playlist, item } => {
                let Some(current) = self.current.as_mut() else { return false };
                if current.write_phase == WritePhase::Busy {
                    return false;
                }
                current.write = Some(Write::Add { playlist, item });
                current.write_phase = WritePhase::Busy;
                current.add_outcome = None;
                true
            }
        }
    }

    pub(crate) fn pump_with_gate(
        &mut self,
        adapter: &Arc<PlaylistsAdapter>,
        gate: &crate::ui::landgate::Gate,
    ) -> bool {
        let mut changed = false;
        if self.retry_cd > 0 {
            self.retry_cd -= 1;
        }
        let reply = crate::app::bootstrap::stores::take_store_landing(
            gate,
            crate::stores::StoreId::Playlists,
            "playlists",
            0,
            &adapter.fetch,
        );
        if let Some(reply) = reply {
            crate::ui::idle::invalidate();
            if reply.gen == self.generation {
                changed |= self.apply(reply.what);
            }
        }
        self.maybe_spawn(adapter);
        changed
    }

    fn job(&self) -> Option<Job> {
        let c = self.current.as_ref()?;
        // A pending write takes priority: it must land before the reload it triggers.
        if let Some(write) = &c.write {
            return Some(Job::Write(write.clone()));
        }
        if c.status == PlaylistsStatus::Loading && c.playlists.is_empty() {
            return Some(Job::List);
        }
        if let Some((id, _)) = &c.open {
            if c.entries_status == PlaylistsStatus::Loading && c.entries.is_empty() {
                return Some(Job::Entries { id: id.clone() });
            }
        }
        None
    }

    fn maybe_spawn(&mut self, adapter: &Arc<PlaylistsAdapter>) {
        if adapter.fetch.busy() || self.retry_cd > 0 {
            return;
        }
        // The installed-client guard is load-bearing: slot 0 is also a valid server slot in this
        // build, and the playlists read only ever answers for the Jellyfin server.
        let sid = match self.current.as_ref() {
            Some(c) if c.sid == crate::jellyfin::SERVER_ID => c.sid,
            _ => return,
        };
        let Some(job) = self.job() else { return };
        // A write is one-shot: once claimed it must not be offered again (the landing it triggers
        // re-arms the entries read instead).
        if matches!(job, Job::Write(_)) {
            if let Some(c) = self.current.as_mut() {
                c.write = None;
            }
        }
        let generation = self.generation;
        adapter.fetch.claim();
        let worker_adapter = Arc::clone(adapter);
        let request = serde_json::json!({"store":"playlists","slot":0,"gen":generation,
            "sid":sid.raw(),"client":0,"job":job});
        let spawned = crate::app::bootstrap::stores::admit(request, || {
            crate::task::spawn_small("playlists", move || {
                let what = catch_unwind(|| run_job(sid, job)).unwrap_or(Landing::Transport);
                worker_adapter.land(generation, what);
            })
        });
        if !spawned {
            adapter.fetch.release();
        }
    }

    fn apply(&mut self, landing: Landing) -> bool {
        let Some(c) = self.current.as_mut() else { return false };
        match landing {
            Landing::List(list) => {
                c.playlists = list;
                c.status = if c.playlists.is_empty() { PlaylistsStatus::Empty } else { PlaylistsStatus::Ready };
                true
            }
            Landing::Entries(rows) => {
                c.entries = rows;
                c.entries_status = if c.entries.is_empty() { PlaylistsStatus::Empty } else { PlaylistsStatus::Ready };
                true
            }
            Landing::Write { ok } => {
                if ok {
                    // The list must never lie: after a successful write, re-read the open
                    // playlist's rows so the page repaints what the server actually holds.
                    if c.open.is_some() {
                        c.entries_status = PlaylistsStatus::Loading;
                        c.entries.clear();
                    }
                    c.write_phase = WritePhase::Idle;
                } else {
                    c.write_phase = WritePhase::Rejected;
                }
                true
            }
            Landing::Create { ok } => {
                if ok {
                    // The list must never lie: after creating, re-read the account's playlists.
                    c.status = PlaylistsStatus::Loading;
                    c.playlists.clear();
                    c.write_phase = WritePhase::Idle;
                } else {
                    c.write_phase = WritePhase::Rejected;
                }
                true
            }
            Landing::Rename { playlist, name, ok } => {
                if ok {
                    // The open playlist's header follows the new name; the list reloads either way.
                    if c.open.as_ref().is_some_and(|(id, _)| id == &playlist) {
                        c.open = Some((playlist, name));
                    }
                    c.status = PlaylistsStatus::Loading;
                    c.playlists.clear();
                    c.write_phase = WritePhase::Idle;
                } else {
                    c.write_phase = WritePhase::Rejected;
                }
                true
            }
            Landing::Add { outcome } => {
                c.write_phase = WritePhase::Idle;
                c.add_outcome = Some(outcome);
                true
            }
            Landing::Transport => {
                self.retry_cd = RETRY_FRAMES;
                if c.open.is_some() {
                    if c.entries.is_empty() {
                        c.entries_status = PlaylistsStatus::Failed;
                    }
                } else if c.playlists.is_empty() {
                    c.status = PlaylistsStatus::Failed;
                }
                true
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn generation(&self) -> u32 {
        self.generation
    }

    #[cfg(test)]
    pub(crate) fn install_for_test(&mut self, playlists: Vec<crate::jellyfin::playlists::Playlist>) {
        let Some(c) = self.current.as_mut() else { return };
        c.playlists = playlists;
        c.status = if c.playlists.is_empty() { PlaylistsStatus::Empty } else { PlaylistsStatus::Ready };
    }

    #[cfg(test)]
    pub(crate) fn install_entries_for_test(&mut self, rows: Vec<crate::jellyfin::playlists::PlaylistEntry>) {
        let Some(c) = self.current.as_mut() else { return };
        c.entries = rows;
        c.entries_status = if c.entries.is_empty() { PlaylistsStatus::Empty } else { PlaylistsStatus::Ready };
    }

    #[cfg(test)]
    pub(crate) fn take_landing_for_test(&mut self, adapter: &Arc<PlaylistsAdapter>) -> bool {
        let Some(mail) = adapter.fetch.take() else { return false };
        mail.gen == self.generation && self.apply(mail.what)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::playlists::PlaylistsCmd;

    fn playlist(id: &str, name: &str) -> crate::jellyfin::playlists::Playlist {
        crate::jellyfin::playlists::Playlist {
            id: id.into(),
            name: name.into(),
            ..Default::default()
        }
    }

    fn entry(id: &str) -> crate::jellyfin::playlists::PlaylistEntry {
        crate::jellyfin::playlists::PlaylistEntry { id: id.into(), line: id.into(), ..Default::default() }
    }

    #[test]
    fn opening_lists_then_a_playlists_entries_then_closing_supersedes() {
        let adapter = Arc::new(PlaylistsAdapter::default());
        let mut state = PlaylistsState::default();
        assert!(state.run(&adapter, PlaylistsCmd::Open { sid: crate::jellyfin::SERVER_ID }));
        assert!(matches!(state.job(), Some(Job::List)));
        let generation = state.generation();
        adapter.land(generation, Landing::List(vec![playlist("a", "A"), playlist("b", "B")]));
        assert!(state.take_landing_for_test(&adapter));
        assert_eq!(state.view().current().unwrap().status, PlaylistsStatus::Ready);
        assert_eq!(state.view().current().unwrap().playlists.len(), 2);

        assert!(state.run(&adapter, PlaylistsCmd::OpenPlaylist { id: "a".into(), name: "A".into() }));
        assert_ne!(state.generation(), generation, "opening entries supersedes the list job");
        assert!(matches!(state.job(), Some(Job::Entries { id }) if id == "a"));
        adapter.land(state.generation(), Landing::Entries(vec![entry("1"), entry("2")]));
        assert!(state.take_landing_for_test(&adapter));
        let view = state.view().current().unwrap();
        assert_eq!(view.entries_status, PlaylistsStatus::Ready);
        assert_eq!(view.entries.len(), 2);
        assert_eq!(view.open.as_ref().map(|(_, name)| name.as_str()), Some("A"));

        assert!(state.run(&adapter, PlaylistsCmd::Close));
        assert!(state.view().current().is_none());
    }

    #[test]
    fn a_transport_failure_marks_the_open_read_failed() {
        let adapter = Arc::new(PlaylistsAdapter::default());
        let mut state = PlaylistsState::default();
        state.run(&adapter, PlaylistsCmd::Open { sid: crate::jellyfin::SERVER_ID });
        adapter.land(state.generation(), Landing::Transport);
        assert!(state.take_landing_for_test(&adapter));
        assert_eq!(state.view().current().unwrap().status, PlaylistsStatus::Failed);
    }

    fn opened() -> (Arc<PlaylistsAdapter>, PlaylistsState) {
        let adapter = Arc::new(PlaylistsAdapter::default());
        let mut state = PlaylistsState::default();
        state.run(&adapter, PlaylistsCmd::Open { sid: crate::jellyfin::SERVER_ID });
        adapter.land(state.generation(), Landing::List(vec![playlist("a", "A")]));
        assert!(state.take_landing_for_test(&adapter));
        state.run(&adapter, PlaylistsCmd::OpenPlaylist { id: "a".into(), name: "A".into() });
        adapter.land(state.generation(), Landing::Entries(vec![entry("1"), entry("2")]));
        assert!(state.take_landing_for_test(&adapter));
        (adapter, state)
    }

    /// A successful write reloads the open playlist's entries (the list must never keep lying),
    /// and a rejected write leaves the list untouched and marks the phase for the read-out.
    #[test]
    fn a_write_reloads_on_success_and_preserves_the_list_on_rejection() {
        let (adapter, mut state) = opened();
        assert!(state.run(&adapter, PlaylistsCmd::Remove { playlist: "a".into(), occurrence: "1".into() }));
        assert_eq!(state.view().current().unwrap().write_phase, WritePhase::Busy);
        assert!(matches!(state.job(), Some(Job::Write(_))), "the write is the next job");

        adapter.land(state.generation(), Landing::Write { ok: true });
        assert!(state.take_landing_for_test(&adapter));
        let view = state.view().current().unwrap();
        assert_eq!(view.write_phase, WritePhase::Idle);
        assert_eq!(view.entries_status, PlaylistsStatus::Loading);
        assert!(view.entries.is_empty(), "the old list must not survive a successful write");

        let (adapter, mut state) = opened();
        assert!(state.run(&adapter, PlaylistsCmd::Remove { playlist: "a".into(), occurrence: "1".into() }));
        adapter.land(state.generation(), Landing::Write { ok: false });
        assert!(state.take_landing_for_test(&adapter));
        let view = state.view().current().unwrap();
        assert_eq!(view.write_phase, WritePhase::Rejected);
        assert_eq!(view.entries.len(), 2, "a rejection leaves the list as it was");
        assert_eq!(view.entries_status, PlaylistsStatus::Ready);
    }

    /// One write at a time: a second one is dropped while the first is in flight.
    #[test]
    fn a_second_write_is_dropped_while_one_is_in_flight() {
        let (adapter, mut state) = opened();
        assert!(state.run(&adapter, PlaylistsCmd::Remove { playlist: "a".into(), occurrence: "1".into() }));
        assert!(!state.run(&adapter, PlaylistsCmd::Move {
            playlist: "a".into(), occurrence: "2".into(), index: 0,
        }), "one write at a time");
        assert_eq!(state.view().current().unwrap().write_phase, WritePhase::Busy);
    }

    /// A create reloads the list; a rename reloads the list AND follows the open playlist's name.
    #[test]
    fn a_create_reloads_the_list_and_a_rename_follows_the_open_name() {
        // Create: success reloads the list.
        let (adapter, mut state) = opened();
        assert!(state.run(&adapter, PlaylistsCmd::Create { name: "New".into() }));
        assert!(matches!(state.job(), Some(Job::Write(Write::Create { .. }))));
        // The claim clears the one-shot write (what `maybe_spawn` does before admitting it).
        state.current.as_mut().unwrap().write = None;
        adapter.land(state.generation(), Landing::Create { ok: true });
        assert!(state.take_landing_for_test(&adapter));
        let view = state.view().current().unwrap();
        assert_eq!(view.write_phase, WritePhase::Idle);
        assert_eq!(view.status, PlaylistsStatus::Loading);
        assert!(view.playlists.is_empty(), "the list reloads after a create");
        assert!(matches!(state.job(), Some(Job::List)), "the reload is the next job");

        // Rename: the open playlist's name follows, and the list reloads.
        let (adapter, mut state) = opened();
        assert!(state.run(&adapter, PlaylistsCmd::Rename { playlist: "a".into(), name: "A2".into() }));
        adapter.land(state.generation(), Landing::Rename { playlist: "a".into(), name: "A2".into(), ok: true });
        assert!(state.take_landing_for_test(&adapter));
        let view = state.view().current().unwrap();
        assert_eq!(view.write_phase, WritePhase::Idle);
        assert_eq!(view.open.as_ref().map(|(_, name)| name.as_str()), Some("A2"));
        assert_eq!(view.status, PlaylistsStatus::Loading);

        // A rejected rename leaves the open name and the list as they were.
        let (adapter, mut state) = opened();
        assert!(state.run(&adapter, PlaylistsCmd::Rename { playlist: "a".into(), name: "A2".into() }));
        adapter.land(state.generation(), Landing::Rename { playlist: "a".into(), name: "A2".into(), ok: false });
        assert!(state.take_landing_for_test(&adapter));
        let view = state.view().current().unwrap();
        assert_eq!(view.write_phase, WritePhase::Rejected);
        assert_eq!(view.open.as_ref().map(|(_, name)| name.as_str()), Some("A"));
        assert_eq!(view.status, PlaylistsStatus::Ready);
    }

    /// An add lands as its outcome, recorded for the selector's read-out; it does not reload the
    /// list (the selector closes and the count is re-read when the page is opened normally).
    #[test]
    fn an_add_lands_as_its_outcome() {
        let (adapter, mut state) = opened();
        assert!(state.run(&adapter, PlaylistsCmd::Add { playlist: "a".into(), item: "i".into() }));
        assert!(matches!(state.job(), Some(Job::Write(Write::Add { .. }))));
        assert_eq!(state.view().current().unwrap().add_outcome, None, "a fresh add clears the last outcome");
        state.current.as_mut().unwrap().write = None;
        adapter.land(state.generation(), Landing::Add {
            outcome: crate::jellyfin::playlists::AddOutcome::AlreadyPresent,
        });
        assert!(state.take_landing_for_test(&adapter));
        let view = state.view().current().unwrap();
        assert_eq!(view.write_phase, WritePhase::Idle);
        assert_eq!(view.add_outcome, Some(crate::jellyfin::playlists::AddOutcome::AlreadyPresent));
    }
}
