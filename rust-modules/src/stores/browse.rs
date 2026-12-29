//! The Library table and its per-section listing, as a machine over `crate::browse`
//! (`docs/stores-as-machines.md`). The vocabulary is [`BrowseCmd`]; each [`BrowseStore`] owns its
//! main-thread state, worker adapter and notice while `crate::browse` retains the core
//! implementation.

use crate::registry::ServerId;
use crate::ui::machine::{Cx, Effects, Handled, Machine};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use super::StoreEv;
#[cfg(test)]
use super::StoreId;

#[allow(unused_imports)] // Shared owner vocabulary; some members are feature/test specific.
pub(crate) use crate::browse::{
    Cursor, CursorAt, GenreEntry, LibraryType, SecFetch, SecKind, SortEntry, SourceState, SrcGroup, SrcRow,
};
#[allow(unused_imports)] // Shared owner vocabulary; some members are feature/test specific.
pub(crate) use crate::browse::section_hubs::{HubsId, HubsSnapshot, HubsView, Publication};
#[allow(unused_imports)] // Shared owner vocabulary; some members are feature/test specific.
pub(crate) use crate::browse::view::{
    DirectorySnapshot, DirectoryView, ListingId, ListingSnapshot, ListingView, SectionView,
};

/// Owner-aware first-run gate shared by boot and login. The retained directory is the granted
/// Browse publication for this Bridge.
pub(crate) mod onboard {
    pub(crate) fn asks(directory: super::DirectoryView<'_>) -> bool {
        let session = crate::server::session::peek();
        crate::server::pins::asks(
            directory.sources().len(),
            session.pins_for(&crate::server::session::current_profile_key()),
        )
    }
}

/// One frame's retained Browse publication. The directory is captured first because resolving
/// profile pins may repoint the current section; listing and section hubs are captured only after
/// that decision, so all three views describe one owner state.
#[derive(Clone)]
pub(crate) struct BrowsePublications {
    pub(crate) listing: ListingSnapshot,
    pub(crate) directory: DirectorySnapshot,
    pub(crate) section_hubs: HubsSnapshot,
}

/// Every mutation of the browse store a screen may ask for.
#[derive(Clone, Debug)]
pub(crate) enum BrowseCmd {
    Discovery(crate::browse::record::Result),
    RetrySource {
        epoch: u32,
        sid: ServerId,
    },
    /// Execute deferred Library work against the source and table epoch captured by the screen.
    Addressed {
        target: SectionAddress,
        work: LibraryWork,
    },
    /// Point the listing at section `i` (a pill or library-row press, committed at the fade floor).
    #[cfg(test)]
    SetCur(usize),
    RecheckShares,
    /// The Home editor's draft commit: one record for the whole session, carrying **the rows the
    /// viewer ANSWERED** — `(section index, the value they left it at)` — and not the rows the
    /// editor happened to be showing.
    ///
    /// The distinction is provenance, and only the screen holding the draft has it
    /// (`screens::onboard`'s `answered`, which is the set of rows a press actually moved, recorded
    /// by the press rather than recovered from the values afterwards). A row missing from this list
    /// is a value nobody chose: it keeps re-deriving from its default rather than being frozen as
    /// though it were a decision (`server::pins::answers`). An EMPTY list is still a commit — the
    /// question was put and every default was left alone.
    ApplyPins(Vec<(usize, bool)>),
    RetryDiscovery,
    /// The profile/account switch: wipe everything and supersede everything in flight.
    Reset,
    HubsInvalidateAll,
    /// The optimistic half of a view-state write, on the grid and the shelves.
    EditLocal {
        sid: ServerId,
        rk: String,
        edit: crate::catalog::LocalEdit,
    },
    LeftTheDeck {
        sid: ServerId,
        rk: String,
    },
}

/// The production owner of Browse's main-thread state, worker transport and notice generation.
pub(crate) struct BrowseStore {
    state: crate::browse::BrowseState,
    adapter: Arc<crate::browse::BrowseAdapter>,
    notice_gen: AtomicU32,
    notice_dirty: AtomicBool,
}

impl Default for BrowseStore {
    fn default() -> Self {
        Self {
            state: Default::default(),
            adapter: Arc::new(Default::default()),
            notice_gen: AtomicU32::new(0),
            notice_dirty: AtomicBool::new(false),
        }
    }
}

impl BrowseStore {
    fn bump(&self) -> u32 {
        self.notice_dirty.store(true, Ordering::Relaxed);
        self.notice_gen.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub(crate) fn gen(&self) -> u32 {
        self.notice_gen.load(Ordering::Relaxed)
    }

    pub(crate) fn take_notice(&self) -> Option<u32> {
        self.notice_dirty.swap(false, Ordering::Relaxed).then(|| self.gen())
    }

    pub(crate) fn run(&mut self, cmd: BrowseCmd) -> bool {
        let change_sensitive = matches!(&cmd, BrowseCmd::Discovery(_) | BrowseCmd::Addressed {
            work: LibraryWork::SaveCursor { .. } | LibraryWork::Hubs { .. }, ..
        });
        let quiet = matches!(&cmd, BrowseCmd::Addressed {
            work: LibraryWork::Want { .. } | LibraryWork::Letters | LibraryWork::Genres, ..
        });
        let roster_changed = if matches!(&cmd, BrowseCmd::RecheckShares) {
            self.sync_roster()
        } else {
            false
        };
        if matches!(&cmd, BrowseCmd::Reset) {
            self.adapter = Arc::new(Default::default());
        }
        let changed = self.state.run_owned(&self.adapter, cmd) || roster_changed;
        if !quiet && (!change_sensitive || changed) {
            self.bump();
        }
        changed
    }

    pub(crate) fn pump_with_gate(&mut self, gate: &crate::ui::landgate::Gate) -> super::StoreOutcome {
        if !self.state.pump_needs_work(&self.adapter) {
            return Default::default();
        }
        let roster_changed = self.sync_roster();
        let source_gen = self.state.source_list_gen();
        let mut outcome = self.state.pump_owned_with_gate(&self.adapter, gate);
        outcome.changed |= roster_changed || source_gen != self.state.source_list_gen();
        if outcome.changed {
            self.bump();
        }
        outcome
    }
    #[cfg(test)]
    pub(crate) fn pump(&mut self) -> super::StoreOutcome {
        self.pump_with_gate(crate::ui::landgate::fixture_gate())
    }

    pub(crate) fn discover_pump_with_gate(&mut self, gate: &crate::ui::landgate::Gate) -> super::StoreOutcome {
        if !self.state.discovery_needs_pump(&self.adapter) {
            return Default::default();
        }
        let roster_changed = self.sync_roster();
        let source_gen = self.state.source_list_gen();
        let mut outcome = self.state.discover_pump_owned_with_gate(&self.adapter, gate);
        outcome.changed |= roster_changed || source_gen != self.state.source_list_gen();
        if outcome.changed { self.bump(); }
        outcome
    }
    #[cfg(test)]
    pub(crate) fn discover_pump(&mut self) -> super::StoreOutcome {
        self.discover_pump_with_gate(crate::ui::landgate::fixture_gate())
    }

    pub(crate) fn listing_snapshot(&mut self) -> ListingSnapshot {
        self.state.listing_snapshot()
    }

    pub(crate) fn capture_directory(&mut self, snapshot: &mut DirectorySnapshot) {
        snapshot.capture_from(&mut self.state);
    }

    pub(crate) fn hubs_snapshot(&mut self) -> HubsSnapshot {
        self.state.hubs_snapshot(self.state.cur())
    }

    pub(crate) fn take_discovery(&mut self) -> Option<crate::browse::record::Result> {
        crate::browse::record::take_from(&self.adapter)
    }

    fn sync_roster(&mut self) -> bool {
        let sync = self.state.sync_roster_owned();
        if sync.retire_adapter {
            self.adapter = Arc::new(Default::default());
        }
        sync.changed
    }

    pub(crate) fn controlled_discover(
        &mut self,
        launch: &mut dyn FnMut(crate::browse::DiscoveryRequest) -> bool,
    ) {
        let changed = self.sync_roster();
        self.state.controlled_discover_owned(&self.adapter, launch);
        if changed {
            self.bump();
        }
    }

    pub(crate) fn apply_discovery(
        &mut self,
        result: &crate::browse::record::Result,
        preferences: &crate::server::session::Session,
    ) -> super::StoreOutcome {
        let outcome = crate::browse::record::apply_to(
            &mut self.state, &self.adapter, result, Some(preferences));
        if outcome.changed {
            self.bump();
        }
        outcome
    }

    #[cfg(test)]
    pub(crate) fn seed_items_for_test(&mut self, count: usize) {
        crate::browse::seed_items_for_owner_test(&mut self.state, count);
    }

    #[cfg(test)]
    pub(crate) fn seed_pins_for_test(&mut self, pinned: &[bool]) {
        crate::browse::seed_pins_for_owner_test(&mut self.state, pinned);
    }

    #[cfg(test)]
    pub(crate) fn set_pinned_for_test(&mut self, index: usize, on: bool) {
        crate::browse::set_pinned_for_owner_test(&mut self.state, index, on);
    }

    #[cfg(test)]
    pub(crate) fn land_pin_for_test(&mut self, pinned: bool) {
        crate::browse::land_pin_for_owner_test(&mut self.state, pinned);
    }

    #[cfg(test)]
    pub(crate) fn seed_two_source_table_for_test(&mut self) {
        crate::browse::seed_two_source_table_for_owner_test(&mut self.state);
    }

    #[cfg(test)]
    pub(crate) fn seed_registered_table_for_test(&mut self, sids: [ServerId; 2]) {
        crate::browse::seed_registered_table_for_owner_test(&mut self.state, sids);
    }

    #[cfg(test)]
    pub(crate) fn append_section_for_test(
        &mut self,
        source: usize,
        key: i64,
        title: &str,
        kind: SecKind,
    ) {
        crate::browse::append_section_for_owner_test(&mut self.state, source, key, title, kind);
    }

    #[cfg(test)]
    pub(crate) fn seed_letter_counts_for_test(&mut self, letters: &[(&str, i64)]) {
        crate::browse::seed_letter_counts_for_owner_test(&mut self.state, letters);
    }

    #[cfg(test)]
    pub(crate) fn seed_query_choices_for_test(
        &mut self,
        sorts: Vec<SortEntry>,
        genres: Vec<GenreEntry>,
    ) {
        crate::browse::seed_query_choices_for_owner_test(&mut self.state, sorts, genres);
    }

    #[cfg(test)]
    pub(crate) fn seed_shelves_for_test(
        &mut self,
        section: usize,
        titles: &[&str],
        per_row: usize,
    ) {
        crate::browse::section_hubs::seed_shelves_for_owner_test(
            &mut self.state,
            section,
            titles,
            per_row,
        );
    }

    #[cfg(test)]
    pub(crate) fn seed_landscape_for_test(&mut self, section: usize, show: &str) {
        crate::browse::section_hubs::seed_landscape_for_owner_test(
            &mut self.state,
            section,
            show,
        );
    }

    #[cfg(test)]
    pub(crate) fn pinned_for_test(&self, index: usize) -> bool {
        self.state.pinned_for_test(index)
    }

    #[cfg(test)]

    #[cfg(test)]
    pub(crate) fn table_epoch_for_test(&self) -> u32 {
        self.state.table_epoch()
    }


    #[cfg(test)]
    pub(crate) fn queue_discovery_for_test(
        &mut self,
        sid: crate::registry::ServerId,
        ok: bool,
    ) {
        crate::browse::queue_discovery_for_owner_test(&mut self.state, &self.adapter, sid, ok);
    }

    /// Seed one synthetic source row so a discovery pick exists without a roster behind it.
    #[cfg(test)]
    
    pub(crate) fn seed_source_for_test(&mut self, sid: crate::registry::ServerId) {
        crate::browse::seed_source_for_owner_test(&mut self.state, sid);
    }

    #[cfg(test)]
    #[cfg(test)]
    
    fn source_list_gen_for_test(&self) -> u32 {
        self.state.source_list_gen()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SectionAddress {
    pub epoch: u32,
    pub sid: ServerId,
    pub section: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum QueryEdit {
    Sort { key: String, desc: bool },
    Unwatched(bool),
    /// The Favoritos filter: lists only the viewer's hearted items (`Filters=IsFavorite`).
    Favorites(bool),
    /// The Filter MENU's radio: replace the whole genre filter with this one, or clear it.
    Genre(Option<String>),
    LibraryType(LibraryType),
}

#[derive(Clone, Debug)]
pub(crate) enum LibraryWork {
    SaveCursor {
        query: u32,
        cursor: crate::browse::Cursor,
    },
    /// Selection and query coexist and commit in this order, inside one store delivery.
    Commit {
        select: bool,
        choice: bool,
        query: Option<QueryEdit>,
    },
    Want {
        lo: usize,
        hi: usize,
    },
    Letters,
    Genres,
    /// The viewer's suggestions (`/Users/{id}/Suggestions`) for the popover.
    Suggestions,
    Hubs {
        may_publish: bool,
    },
    Retry,
}

impl<H: crate::ui::machine::Host> Machine<H> for BrowseStore {
    type Ev = StoreEv<BrowseCmd>;
    fn step(&mut self, ev: &Self::Ev, _cx: &Cx<'_, H>, _fx: &mut Effects<'_, H>) -> Handled {
        match ev {
            StoreEv::Cmd(c) => {
                self.run(c.clone());
            }
            StoreEv::Pump { .. } => {
                let _outcome = self.pump_with_gate(&crate::ui::landgate::Gate::default());
            }
        }
        Handled::Yes
    }
}

#[cfg(test)]
mod contract_tests {
    use super::*;

    #[test]
    fn explicit_store_commands_answer_now_and_capture_one_consistent_publication() {
        let _guard = crate::testlock::serial();
        let stores = crate::stores::Stores::default();
        {
            let mut browse = stores.browse.borrow_mut();
            browse.seed_two_source_table_for_test();
            browse.seed_items_for_test(3);
        }
        let mut directory = DirectorySnapshot::default();
        let publication = stores.capture_browse(&mut directory);
        let view = publication.directory.view();
        assert_eq!(view.section_count(), 4);
        assert_eq!(view.tab_count(), 2);
        assert_eq!(view.tab_kind(0), Some(crate::browse::SecKind::Movie));
        assert_eq!(view.tab_of_kind(crate::browse::SecKind::Show), Some(1));
        assert_eq!(view.pinned_count(), 2);
        assert_eq!(view.favorite_sections().len(), 4);
        assert_eq!(publication.listing.view().total(), 3);
        assert_eq!(publication.section_hubs.view().id().unwrap().section,
            view.sections()[view.current().unwrap()].key);

        assert!(stores.browse_run(BrowseCmd::SetCur(2)),
            "the direct command returns the store's answer synchronously");
        let publication = stores.capture_browse(&mut directory);
        let view = publication.directory.view();
        let current = view.current().unwrap();
        let id = publication.listing.view().id().unwrap();
        assert_eq!(current, 2);
        assert_eq!(id.section, view.sections()[current].key,
            "listing capture must follow directory's possible current-section repoint");
        assert_eq!(publication.section_hubs.view().id().unwrap().section, id.section,
            "section hubs and listing must describe the same post-directory section");
    }

    #[test]
    fn separate_store_aggregates_never_share_state_transport_or_notices() {
        let _guard = crate::testlock::serial();
        let first = crate::stores::Stores::default();
        let second = crate::stores::Stores::default();
        first.browse.borrow_mut().seed_two_source_table_for_test();
        first.browse.borrow_mut().seed_items_for_test(1);
        assert!(first.browse.borrow_mut().listing_snapshot().view().item(0).is_some());
        assert!(second.browse.borrow_mut().listing_snapshot().view().item(0).is_none());
        assert!(!Arc::ptr_eq(
            &first.browse.borrow().adapter,
            &second.browse.borrow().adapter,
        ));
        // Establish a clean baseline on `first` before the real op: notices are owned per
        // `Stores` instance (one per `Bridge`), not shared, so this has no effect on `second` —
        // it just guards against a notice this test's own seeding might one day bump (it
        // currently doesn't: seeding writes `self.state` directly and never calls `bump()`,
        // which is exactly why the assertion below expects generation 1, not 2+) — the same
        // idiom the other contract tests in this module already use before their own
        // exact-equality check.
        let _ = first.take_notices();
        first.browse_run(BrowseCmd::Reset);
        assert_eq!(first.take_notices(), [(StoreId::Browse, 1)]);
        assert!(second.take_notices().is_empty());
    }

    #[test]
    fn snapshots_and_an_idle_pump_are_quiet() {
        let _guard = crate::testlock::serial();
        crate::registry::reset_for_test();
        let stores = crate::stores::Stores::default();
        let _ = stores.take_notices();
        let before = stores.browse.borrow().gen();
        let mut directory = DirectorySnapshot::default();
        {
            let mut browse = stores.browse.borrow_mut();
            let _ = browse.listing_snapshot();
            browse.capture_directory(&mut directory);
            let _ = browse.hubs_snapshot();
            assert_eq!(browse.pump(), super::super::StoreOutcome::default());
            assert_eq!(browse.discover_pump(), super::super::StoreOutcome::default());
        }
        assert_eq!(stores.browse.borrow().gen(), before);
        assert!(stores.take_notices().is_empty());
    }

    #[test]
    fn hubs_housekeeping_notices_only_a_new_publication() {
        let _guard = crate::testlock::serial();
        crate::registry::reset_for_test();
        let mut browse = BrowseStore::default();
        browse.seed_two_source_table_for_test();
        browse.seed_shelves_for_test(0, &["published"], 1);
        let id = browse.hubs_snapshot().view().id().unwrap();
        let target = SectionAddress { epoch: id.epoch, sid: id.sid, section: id.section };
        browse.take_notice();
        let before = browse.gen();
        let request = |target, may_publish| BrowseCmd::Addressed {
            target, work: LibraryWork::Hubs { may_publish },
        };
        for may_publish in [false, true] {
            assert!(!browse.run(request(target, may_publish)));
            assert!(!browse.run(request(SectionAddress { epoch: target.epoch + 1, ..target }, may_publish)));
        }
        assert_eq!(browse.gen(), before, "unchanged and stale Hubs work must stay quiet");
        assert_eq!(browse.take_notice(), None);

        crate::browse::section_hubs::stage_shelves_for_owner_test(&mut browse.state, 0);
        assert!(!browse.run(request(target, false)));
        assert_eq!(browse.gen(), before, "a held staged publication is still unchanged");
        assert!(browse.run(request(target, true)));
        assert_eq!(browse.gen(), before + 1);
        assert_eq!(browse.take_notice(), Some(before + 1), "a committed shelf set still owes its notice");
        assert!(!browse.run(request(target, true)));
        assert_eq!(browse.take_notice(), None, "the same publication is noticed once");
        assert_eq!(browse.gen(), before + 1);
    }

    /// Same flavor bound as `controlled_discovery_apply_bumps_exactly_once`.
    #[test]
    fn an_owned_discovery_landing_is_consumed_once_and_noticed_once() {
        let _guard = crate::testlock::serial();
        let session = crate::server::session::TempSession::new("browse-preowner");
        session.watching("u-browse-preowner");
        crate::registry::reset_for_test();
        let sid = crate::registry::ServerId::from_raw(0);
        let stores = crate::stores::Stores::default();
        stores.browse.borrow_mut().queue_discovery_for_test(sid, false);
        let before_landing = stores.browse.borrow().gen();
        let _outcome = stores.browse.borrow_mut().discover_pump();
        assert_eq!(stores.browse.borrow().gen(), before_landing + 1);
        assert_eq!(stores.browse.borrow().take_notice(), Some(before_landing + 1));
        assert_eq!(stores.browse.borrow().take_notice(), None,
            "one discovery landing owes one notice on the addressed Browse owner");
        assert_eq!(stores.browse.borrow_mut().discover_pump().changed, false,
            "the transferred adapter result is consumed exactly once");
        crate::registry::reset_for_test();
    }

    /// The launch lane is the Jellyfin world's (the pick requires its installed client); the
    /// recorded fixtures grade this contract end to end.
    #[test]
    fn controlled_discovery_apply_bumps_exactly_once() {
        let _guard = crate::testlock::serial();
        crate::registry::reset_for_test();
        let sid = crate::registry::ServerId::from_raw(1);
        let stores = crate::stores::Stores::default();
        stores.browse.borrow_mut().seed_registered_table_for_test([sid, sid]);
        let _ = stores.take_notices();

        stores.browse.borrow_mut().queue_discovery_for_test(sid, true);
        let result = stores.browse.borrow_mut().take_discovery().unwrap();
        let before_discovery = stores.browse.borrow().gen();
        let _ = stores.browse.borrow_mut().apply_discovery(
            &result, &crate::server::session::Session::default());
        assert_eq!(stores.browse.borrow().gen(), before_discovery + 1);
        assert_eq!(stores.take_notices(), [(StoreId::Browse, before_discovery + 1)]);
        assert!(stores.take_notices().is_empty());

        crate::registry::reset_for_test();
    }

    #[test]
    fn extracted_discovery_result_cannot_clear_the_post_reset_source_flight() {
        let _guard = crate::testlock::serial();
        crate::registry::reset_for_test();
        let sid = crate::registry::ServerId::from_raw(2);
        let stores = crate::stores::Stores::default();
        stores.browse.borrow_mut().seed_registered_table_for_test([sid, sid]);
        stores.browse.borrow_mut().queue_discovery_for_test(sid, true);
        let result = stores.browse.borrow_mut().take_discovery().unwrap();

        stores.browse.borrow_mut().run(BrowseCmd::Reset);
        let replacement = Arc::clone(&stores.browse.borrow().adapter);
        crate::browse::set_adapter_src_fetching_for_test(&replacement, true);
        let _ = stores.take_notices();
        let before = stores.browse.borrow().gen();
        let outcome = stores.browse.borrow_mut().apply_discovery(
            &result, &crate::server::session::Session::default());
        assert!(!outcome.changed);
        assert_eq!(stores.browse.borrow().gen(), before);
        assert!(stores.take_notices().is_empty());
        assert!(crate::browse::adapter_src_fetching_for_test(&replacement),
            "a result extracted from the retired adapter must not release the new source flight");

        crate::registry::reset_for_test();
    }

    /// Same flavor bound as `controlled_discovery_apply_bumps_exactly_once`.
    #[test]
    fn direct_controlled_discovery_mutates_only_the_addressed_owner() {
        let _guard = crate::testlock::serial();
        // The flavor's launch lane is the installed client: the discovery pick only fires for
        // the jellyfin SERVER_ID once a client exists (browse_roster_jellyfin_tests). The
        // source is NOT seeded — the sync's adoption IS the roster change the gen bump grades.
        crate::jellyfin::install(crate::jellyfin::JfClient::new(
            crate::origin::Origin::http("127.0.0.1", 1), "dev-1".into()));
        let selected = crate::stores::Stores::default();
        let decoy = crate::stores::Stores::default();
        let selected_before = selected.browse.borrow().source_list_gen_for_test();
        let decoy_before = decoy.browse.borrow().source_list_gen_for_test();

        let mut launches = 0;
        selected.browse_controlled_discover(&mut |_| {
            launches += 1;
            false
        });
        crate::jellyfin::uninstall();

        assert_eq!(launches, 1);
        assert_ne!(selected.browse.borrow().source_list_gen_for_test(), selected_before,
            "the explicitly addressed owner must admit the discovery request");
        assert_eq!(decoy.browse.borrow().source_list_gen_for_test(), decoy_before,
            "an unaddressed owner is not part of the direct contract");
        assert_eq!(selected.take_notices().into_iter()
            .filter(|(id, _)| *id == StoreId::Browse).count(), 1,
            "the direct call owes exactly one notice from the addressed Browse owner");
        assert!(decoy.take_notices().is_empty());
    }
}
