//! The player's **online subtitle search**: the languages a Jellyfin server's subtitle providers
//! can be searched in, the candidates one search returns, and the download of the chosen one.
//!
//! Adapted from `sostk/native-jelly` (`rust-modules/src/screens/track_choice/downloads.rs`,
//! GPL-3.0-or-later): the two-level list (languages, then the results for the chosen language) and
//! the rule that a download's read-out is the item's own stream list before and after the scan,
//! never the POST's `204`. What is Butaca's here is the surface itself: a [`TableView`] panel on the
//! player's modal stack, one flat cursor, one focus group, exactly like the track menu beside it.
//!
//! **One list at a time, and it is the same table.** Choosing a language replaces the row set with
//! that language's results, and `Change language` puts the language list back. Both are the SAME
//! [`TableView`], so the appear spring, the scroll and the highlight never restart on the swap; only
//! the rows change.
//!
//! **The work is a worker's, and the panel owns the channel.** Every op (load languages, search,
//! download) spawns one small worker that blocks on the wire (the download wait is 12 s of reads at
//! the most) and answers exactly once through an `mpsc` receiver this panel holds. `update` — a
//! `Tick`, once a frame — polls it with `try_recv` and never blocks the frame. One op in flight at a
//! time: while `worker` is `Some` the panel is `Busy` and every press is dropped, which is the same
//! "no second request while one is out" rule the track menu's commits follow.
//!
//! **A downloaded track reaches the track menu through the store, not through this panel.** The
//! answer says only which index arrived; the panel raises [`Self::take_refresh`] and the screen asks
//! the loop for `PlayerReq::RefreshPlayingSubs`, which re-reads the playing item and republishes its
//! subtitle list. This panel never holds the item's streams: the track menu is their one owner.
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use crate::jellyfin::subtitles::{self, Download, Language, RemoteSubtitleDto};
use crate::ui::consts::SCR_H;
use crate::ui::frame::Budget;
use crate::ui::geom::IndexElem;
use crate::ui::machine::{Cx, EntryId, FocusKey, GroupId, Host};
use crate::ui::screen::{
    Activate, At, AxisMask, Dir, DrawFrame, EdgeRule, ElemKind, Focusable, GroupKind, GroupSpec,
    Hover, Part, Placed, Seat, Step, Stop,
};
use crate::ui::table::{Row, Section, TableView};
use crate::ui::{theme, Painter, Rect};

/// Wider than the audio panel, narrower than the subtitle panel's 620: a provider row carries a name
/// and a `provider · format · SDH` detail line, and the language list carries nothing but names.
const PANEL_W: f32 = 580.0;

/// What the highlighted row does on OK. The list is built from the stage, and this vec IS the
/// index→action map (`ui::more_menu`'s rule, for its reason): a press never guesses what row it is
/// on from an index into a second, possibly stale, list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// Pick a language: search the providers in it.
    Language(usize),
    /// Download this candidate of the current results.
    Result(usize),
    /// Back to the language list.
    ChangeLanguage,
    /// Re-run the search that failed.
    Retry,
}

/// Which of the panel's answers is on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The language list, from `/Localization/Cultures`.
    Languages,
    /// One search's results, for [`Self::language`]'s language.
    Results,
    /// An op is out; `status` is what the panel reads out while it is.
    Busy,
    /// The download landed and this index is the track that arrived.
    Added(i32),
    /// The download was accepted and the scan outlasted the wait.
    Pending,
    /// The languages or the search failed: the providers did not answer.
    Failed,
    /// The download itself failed (a refusal, or the item could not be re-read). A different
    /// sentence from [`Stage::Failed`]'s: the providers DID answer, and telling a viewer they did
    /// not would send them looking in the wrong place.
    DownloadFailed,
}

/// One worker's answer. Each variant names the op that produced it, which is what lets the panel
/// tell "the language list failed" from "the search failed" without a second field.
enum Answer {
    Languages(Option<Vec<Language>>),
    Results(Option<Vec<RemoteSubtitleDto>>),
    Download(Option<Download>),
}

pub(crate) struct SubtitlesPanelState {
    /// The played item, captured at open: the subtitle provider API takes the item and has no
    /// mediaSourceId parameter, so nothing here needs the version.
    item: String,
    sid: crate::registry::ServerId,
    /// The played source, for the AFTER read of a download (`client::subtitle_stream_indices`).
    source: String,
    languages: Vec<Language>,
    /// Which language the results on screen belong to, as an index into [`Self::languages`].
    chosen: Option<usize>,
    results: Vec<RemoteSubtitleDto>,
    stage: Stage,
    rows: Vec<Act>,
    /// The status line while [`Stage::Busy`] — the op's own sentence ("Searching…").
    busy: &'static str,
    table: TableView,
    worker: Option<Receiver<Answer>>,
    /// Raised once when a download answers, cleared by [`Self::take_refresh`]: the screen turns it
    /// into a `PlayerReq::RefreshPlayingSubs` (this panel may not write the store, §2.2).
    refresh: bool,
}

impl SubtitlesPanelState {
    /// Open on the language list. `Jellyfin` only: the surface is offered from the track menu only
    /// when the playing server is the signed-in Jellyfin one, and this constructor re-checks rather
    /// than trusting the caller with a client that may have gone.
    pub(crate) fn new(ps: &crate::route::PlaybackSession) -> Self {
        let mut s = Self {
            item: crate::route::cur_rk(ps),
            sid: crate::route::cur_sid(ps),
            source: crate::route::cur_media_source(ps).to_string(),
            languages: Vec::new(),
            chosen: None,
            results: Vec::new(),
            stage: Stage::Busy,
            rows: Vec::new(),
            busy: crate::i18n::msg::widgets_subs_provider_loading(),
            table: TableView::new(),
            worker: None,
            refresh: false,
        };
        s.load_languages();
        s
    }

    /// The played item this panel is about — the screen compares it across a `Tick` so a stale
    /// surface cannot refresh a track list for an item that is no longer playing.
    pub(crate) fn item(&self) -> &str {
        &self.item
    }

    fn spawn(&mut self, status: &'static str, op: impl FnOnce() -> Answer + Send + 'static) {
        let (tx, rx) = channel();
        self.stage = Stage::Busy;
        self.busy = status;
        self.worker = crate::task::spawn_small("subtitle-provider", move || {
            let _ = tx.send(op());
        })
        .then_some(rx);
        if self.worker.is_none() {
            // The thread ceiling refused the spawn: nothing will ever answer this panel, so it says
            // so now rather than spinning forever.
            self.stage = Stage::Failed;
        }
        self.rebuild();
    }

    fn load_languages(&mut self) {
        let sid = self.sid;
        self.spawn(crate::i18n::msg::widgets_subs_provider_loading(), move || {
            Answer::Languages(subtitles::languages(sid))
        });
    }

    fn search(&mut self, index: usize) {
        let Some(language) = self.languages.get(index).map(|l| l.code.clone()) else {
            return;
        };
        self.chosen = Some(index);
        self.results.clear();
        let sid = self.sid;
        let item = self.item.clone();
        self.spawn(crate::i18n::msg::widgets_subs_provider_searching(), move || {
            Answer::Results(subtitles::search(sid, &item, &language))
        });
    }

    fn download(&mut self, index: usize) {
        let Some(candidate) = self.results.get(index).filter(|c| !c.id.is_empty()) else {
            return;
        };
        let sid = self.sid;
        let item = self.item.clone();
        let source = self.source.clone();
        let provider_id = candidate.id.clone();
        self.spawn(crate::i18n::msg::widgets_subs_provider_downloading(), move || {
            Answer::Download(subtitles::download(sid, &item, &source, &provider_id))
        });
    }

    /// The language list with the server's own names, alphabetized the way a picker reads. The
    /// preferred and the audio/subtitle languages are NOT hoisted for now: the list is long and a
    /// second ordering rule is a second thing to get wrong; the search already opens on the item's
    /// own language when the server names one (see [`Self::opening_language`]).
    fn publish_languages(&mut self, list: Vec<Language>) {
        self.languages = list;
        self.languages.sort_by_cached_key(|l| l.name.to_lowercase());
        self.chosen = None;
        self.stage = Stage::Languages;
    }

    /// The language a first search runs in: the one this playback resolved its subtitle preference
    /// to, else English, else the first the server offered. Captured as an index into
    /// [`Self::languages`], because the search call takes the code from there.
    ///
    /// The match is `metadata::lang_matches`, the app's one language comparison: the preference is
    /// a BCP-47 tag ("es-ES", "pt-BR") and the server's list is ISO-639-2 ("spa"), and everything
    /// that already compares a stream against a preference (`lang_key`) has to agree with this.
    fn opening_language(&self, pref: Option<&str>) -> Option<usize> {
        let by_code = |want: &str| {
            self.languages
                .iter()
                .position(|l| crate::metadata::lang_matches(want, &l.code))
        };
        pref.and_then(|p| by_code(p))
            .or_else(|| by_code("eng"))
            .or_else(|| (!self.languages.is_empty()).then_some(0))
    }

    /// `pref` is the playback's own subtitle-language preference, handed in by the screen (the
    /// panel never reads the session: it holds ids, not a session reference).
    fn on_languages(&mut self, list: Vec<Language>, pref: Option<&str>) {
        self.publish_languages(list);
        match self.opening_language(pref) {
            Some(i) => self.search(i),
            None => self.stage = Stage::Failed,
        }
    }

    pub(crate) fn sel(&self) -> i32 {
        self.table.sel
    }

    /// Write back the engine's own cursor — the overlay's `FocusMoved` arm, as for every panel.
    pub(crate) fn set_sel(&mut self, i: i32) {
        self.table.sel = i;
    }

    /// What OK does on the highlighted row. Nothing here commits on the SESSION (no track is
    /// selected): the panel starts an op or swaps its list, and the panel stays up with its own
    /// status. Dismissing is the container's business, as for every panel.
    pub(crate) fn on_ok(&mut self) {
        match self.act_at() {
            Some(Act::Language(i)) => self.search(i),
            Some(Act::Result(i)) => self.download(i),
            Some(Act::ChangeLanguage) => {
                self.stage = Stage::Languages;
                self.results.clear();
                self.rebuild();
            }
            Some(Act::Retry) => match self.chosen {
                Some(i) => self.search(i),
                None => self.load_languages(),
            },
            None => {}
        }
    }

    fn act_at(&self) -> Option<Act> {
        usize::try_from(self.table.sel)
            .ok()
            .and_then(|i| self.rows.get(i))
            .copied()
    }

    /// No row to walk — the busy phases draw a status and nothing else. The screen swallows
    /// directions then: the engine has no element of this panel to move onto, and letting it
    /// answer would walk focus off a panel that is still up.
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Take the "the item's subtitle list changed" flag, once.
    pub(crate) fn take_refresh(&mut self) -> bool {
        std::mem::take(&mut self.refresh)
    }

    /// MAIN THREAD, NON-BLOCKING. Poll the one op in flight and land it.
    ///
    /// `pref` is the session's subtitle-language preference, read on the frame thread at the moment
    /// the language list lands (it decides which language the first search runs in).
    pub(crate) fn poll(&mut self, pref: Option<&str>) {
        let Some(rx) = &self.worker else { return };
        let answer = match rx.try_recv() {
            Ok(a) => a,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.worker = None;
                self.stage = Stage::Failed;
                self.rebuild();
                return;
            }
        };
        self.worker = None;
        match answer {
            Answer::Languages(Some(list)) => self.on_languages(list, pref),
            Answer::Languages(None) => {
                self.stage = Stage::Failed;
                self.rebuild();
            }
            Answer::Results(Some(list)) => {
                self.results = list;
                self.stage = Stage::Results;
                self.rebuild();
            }
            Answer::Results(None) => {
                self.stage = Stage::Failed;
                self.rebuild();
            }
            Answer::Download(Some(outcome)) => {
                // The POST was accepted either way: the item's own list is worth re-reading even
                // when the scan has not landed yet, because a slow scan lands between this frame
                // and the next open of the track menu.
                self.refresh = true;
                self.stage = match outcome {
                    Download::Added { index } => Stage::Added(index),
                    Download::Pending => Stage::Pending,
                };
                self.rebuild();
            }
            Answer::Download(None) => {
                self.stage = Stage::DownloadFailed;
                self.rebuild();
            }
        }
    }

    /// The row set for the current stage, and the cursor it opens/lands on. Every rebuild goes
    /// through here, so the drawn list and [`Self::act_at`]'s mapping cannot drift.
    fn rebuild(&mut self) {
        let (header, rows): (String, Vec<Act>) = match self.stage {
            Stage::Languages => (
                crate::i18n::msg::widgets_subs_provider_language().to_string(),
                (0..self.languages.len()).map(Act::Language).collect(),
            ),
            Stage::Results => {
                let mut rows = vec![Act::ChangeLanguage];
                rows.extend((0..self.results.len()).map(Act::Result));
                (self.language_name(), rows)
            }
            Stage::Busy => (self.busy.to_string(), Vec::new()),
            Stage::Added(_) => (
                crate::i18n::msg::widgets_subs_provider_added().to_string(),
                vec![Act::ChangeLanguage],
            ),
            Stage::Pending => (
                crate::i18n::msg::widgets_subs_provider_pending().to_string(),
                vec![Act::ChangeLanguage],
            ),
            Stage::Failed => (
                crate::i18n::msg::widgets_subs_provider_failed().to_string(),
                vec![Act::Retry, Act::ChangeLanguage],
            ),
            Stage::DownloadFailed => (
                crate::i18n::msg::widgets_subs_provider_download_failed().to_string(),
                vec![Act::ChangeLanguage],
            ),
        };
        // An empty results list is not a list of zero rows: it reads out that nothing was found,
        // with the two ways out a viewer has.
        let (header, rows) = if self.stage == Stage::Results && self.results.is_empty() {
            (
                crate::i18n::msg::widgets_subs_provider_empty().to_string(),
                vec![Act::Retry, Act::ChangeLanguage],
            )
        } else {
            (header, rows)
        };
        let mut section = Section::new(header);
        for act in &rows {
            section = section.row(self.row_for(*act));
        }
        // The cursor follows the IDENTITY it was on when that row still exists; otherwise the top
        // of the new list (which is never a destructive row here).
        let keep = usize::try_from(self.table.sel)
            .ok()
            .and_then(|i| self.rows.get(i).copied())
            .and_then(|was| rows.iter().position(|a| *a == was))
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(0);
        self.rows = rows;
        self.table.compact = true;
        self.table.set_sections(vec![section], keep, false);
    }

    fn language_name(&self) -> String {
        self.chosen
            .and_then(|i| self.languages.get(i))
            .map(|l| l.name.clone())
            .unwrap_or_default()
    }

    fn row_for(&self, act: Act) -> Row {
        match act {
            Act::Language(i) => {
                let name = self
                    .languages
                    .get(i)
                    .map(|l| l.name.as_str())
                    .unwrap_or_default();
                Row::new(name).checked(self.chosen == Some(i))
            }
            Act::Result(i) => {
                let Some(c) = self.results.get(i) else {
                    return Row::new("");
                };
                let label = if !c.name.is_empty() {
                    c.name.as_str()
                } else if !c.provider_name.is_empty() {
                    c.provider_name.as_str()
                } else {
                    crate::i18n::msg::widgets_tracks_subtitles()
                };
                let mut facts: Vec<&str> = Vec::new();
                if !c.provider_name.is_empty() && c.provider_name != label {
                    facts.push(c.provider_name.as_str());
                }
                if !c.format.is_empty() {
                    facts.push(c.format.as_str());
                }
                if c.hearing_impaired {
                    facts.push(crate::i18n::msg::widgets_badge_sdh());
                }
                if c.forced {
                    facts.push(crate::i18n::msg::widgets_badge_forced());
                }
                Row::new(label).detail(facts.join(" · "))
            }
            Act::ChangeLanguage => Row::new(crate::i18n::msg::widgets_subs_provider_change_language()),
            Act::Retry => Row::new(crate::i18n::msg::settings_retry()),
        }
    }

    fn panel_rect(&self) -> Rect {
        let pw = PANEL_W;
        // The SAME right edge and bottom as the track menu (`ui::track_menu::panel_rect`): the two
        // panels hand off to each other, and a hop in either axis reads as a different surface.
        let px = crate::ui::player_hud::CTRL_RIGHT - pw;
        let bottom = SCR_H - 316.0;
        let ph = self.table.measured_height().clamp(160.0, bottom - 60.0);
        Rect::new(px, bottom - ph, pw, ph)
    }

    pub(crate) fn update(&mut self, dt: f32) {
        self.table.update(dt, self.panel_rect().h);
    }

    pub(crate) fn draw(&mut self, appear: f32, measure: &dyn crate::ui::machine::Measure) {
        let p = Painter::root()
            .alpha(appear)
            .translate(0.0, crate::ui::popover::Popover::RISE * (1.0 - appear));
        let r = self.panel_rect();
        p.rect(r, 28.0, theme::panel_top(), theme::panel_bot(), 0.0);
        self.table.draw_over_video(p, r, measure);
    }
}

/// **The Engine-shaped view of this panel** — one `Column` group over the current row set, the same
/// borrowed view `ui::more_menu::MoreMenuPart` / `ui::track_menu::TrackMenuPart` answer, so the
/// engine's own movement, hover parking and per-row hit map work here without a second ladder.
pub(crate) struct SubtitlesPanelPart<'a> {
    pub(crate) state: &'a SubtitlesPanelState,
    pub(crate) entry: EntryId,
    pub(crate) group: GroupId,
}

impl<H: Host> Focusable<H> for SubtitlesPanelPart<'_>
where
    H::Elem: IndexElem,
{
    fn groups(&self, _cx: &Cx<'_, H>, out: &mut Vec<GroupSpec>) {
        out.push(GroupSpec {
            id: self.group,
            kind: GroupKind::Column,
            seat: Seat::Remembered,
            reachable: AxisMask::VERTICAL,
            edge: [EdgeRule::Stop; 4],
            extent: self.state.panel_rect(),
            len: self.state.rows.len(),
            elem: ElemKind::Bare,
        });
    }
    fn group_of(&self, key: &H::Elem, _cx: &Cx<'_, H>) -> Option<GroupId> {
        ((key.index()? as usize) < self.state.rows.len()).then_some(self.group)
    }
    fn neighbour(&self, key: FocusKey<H::Elem>, dir: Dir, _cx: &Cx<'_, H>) -> Step<H::Elem> {
        let Some(i) = key.elem.index() else {
            return Step::Edge;
        };
        let delta = match dir {
            Dir::Up => -1,
            Dir::Down => 1,
            // One column: LEFT/RIGHT leave the panel (the container's BACK is the way out), which
            // is the audio panel's own answer on its single-axis tab.
            _ => return Step::Edge,
        };
        match self.state.table.next_selectable(i as i32, delta) {
            Some(j) => Step::Move(FocusKey { entry: self.entry, elem: H::Elem::of_index(j as u32) }),
            None => Step::Edge,
        }
    }
    fn place(&self, key: &H::Elem, _cx: &Cx<'_, H>, _at: At) -> Option<Placed> {
        let i = key.index()?;
        let r = self.state.table.row_frame(self.state.panel_rect(), i as i32)?;
        Some(Placed {
            rect: r,
            rest_rect: r,
            clip: self.state.panel_rect(),
            index: Some(i),
        })
    }
    fn reconcile(&self, want: FocusKey<H::Elem>, _cx: &Cx<'_, H>) -> FocusKey<H::Elem> {
        let _ = want;
        FocusKey {
            entry: self.entry,
            elem: H::Elem::of_index(self.state.table.settle(self.state.table.sel).max(0) as u32),
        }
    }
    fn seat(&self, _g: GroupId, _from: Placed, _cx: &Cx<'_, H>) -> FocusKey<H::Elem> {
        FocusKey {
            entry: self.entry,
            elem: H::Elem::of_index(self.state.table.sel.max(0) as u32),
        }
    }
}

impl<H: Host> Part<H> for SubtitlesPanelPart<'_>
where
    H::Elem: IndexElem,
{
    fn prepare(&mut self, _b: &mut Budget, _cx: &Cx<'_, H>) {}
    fn draw(&mut self, f: &mut DrawFrame<'_, '_, H>, _rect: Rect) {
        let p = Painter::root();
        let r = self.state.panel_rect();
        for i in 0..self.state.table.n_rows() {
            if self.state.table.next_selectable(i, 0) != Some(i) {
                continue;
            }
            if let Some(row) = self.state.table.row_frame(r, i) {
                f.stop(
                    p,
                    Stop {
                        key: FocusKey {
                            entry: self.entry,
                            elem: H::Elem::of_index(i as u32),
                        },
                        rect: row,
                        rest_rect: row,
                        clip: r,
                        hover: Hover::Focus,
                        activate: Activate::Direct,
                    },
                );
            }
        }
    }
}

/// The panel at its TALLEST, for the overscan audit ([`crate::ui::consts::SAFE`]) — the same
/// frame the track menu answers, since the two hand off to each other.
#[cfg(test)]
pub(crate) fn overscan_rects(out: &mut Vec<(&'static str, Rect)>) {
    let bottom = SCR_H - 316.0;
    let h = bottom - 60.0;
    out.push((
        "online subtitle search panel",
        Rect::new(crate::ui::player_hud::CTRL_RIGHT - PANEL_W, bottom - h, PANEL_W, h),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{language_on_this_thread_for_test, Preference};
    use crate::ui::fixture::{FixtureArg, FixtureInit, FixtureMeasure};
    use crate::ui::machine::{Cx, FocusRead, InputOwner, PressRead, Tick};

    struct HostFixture;
    impl Host for HostFixture {
        type Arg = FixtureArg;
        type Fx = crate::screens::registry::AppFx;
        type Msg = crate::screens::registry::AppMsg;
        type Elem = u32;
        type Views<'a> = ();
        type Init = FixtureInit;
        type Memory = crate::screens::registry::PageMemory;
    }

    fn with_cx<R>(entry: EntryId, test: impl FnOnce(&Cx<'_, HostFixture>) -> R) -> R {
        let measure = FixtureMeasure;
        test(&Cx {
            views: (),
            tick: Tick::default(),
            measure: &measure,
            focus: FocusRead::default(),
            press: PressRead::default(),
            owner: InputOwner::Entry(entry),
        })
    }

    fn language(code: &str, name: &str) -> Language {
        Language { code: code.into(), name: name.into() }
    }

    fn candidate(id: &str, name: &str) -> RemoteSubtitleDto {
        RemoteSubtitleDto { id: id.into(), name: name.into(), ..Default::default() }
    }

    /// A panel whose op has been "answered" already — no worker, so no `spawn` on a host test.
    fn landed(stage: Stage) -> SubtitlesPanelState {
        let mut s = SubtitlesPanelState {
            item: "film".into(),
            sid: crate::registry::ServerId::UNSET,
            source: String::new(),
            languages: vec![language("eng", "English"), language("spa", "Español")],
            chosen: Some(0),
            results: Vec::new(),
            stage,
            rows: Vec::new(),
            busy: "",
            table: TableView::new(),
            worker: None,
            refresh: false,
        };
        s.rebuild();
        s
    }

    /// **The list a viewer presses is the list the panel acts on.** One row per language, the
    /// results led by `Change language`, and the failure/outcome stages offering only their ways
    /// out — the join `more_menu`'s `action_at` guards, across every stage this panel has.
    #[test]
    fn every_stage_maps_its_rows_to_their_own_actions() {
        let mut s = landed(Stage::Languages);
        assert_eq!(s.rows, vec![Act::Language(0), Act::Language(1)]);
        assert_eq!(s.table.n_rows(), 2);

        s.stage = Stage::Results;
        s.results = vec![candidate("a", "Release A"), candidate("b", "Release B")];
        s.rebuild();
        assert_eq!(
            s.rows,
            vec![Act::ChangeLanguage, Act::Result(0), Act::Result(1)],
            "Change language leads the results so the list's first press is never a download"
        );

        s.stage = Stage::Added(7);
        s.rebuild();
        assert_eq!(s.rows, vec![Act::ChangeLanguage]);
        s.stage = Stage::Pending;
        s.rebuild();
        assert_eq!(s.rows, vec![Act::ChangeLanguage]);
        s.stage = Stage::Failed;
        s.rebuild();
        assert_eq!(s.rows, vec![Act::Retry, Act::ChangeLanguage]);
        s.stage = Stage::DownloadFailed;
        s.rebuild();
        assert_eq!(
            s.rows,
            vec![Act::ChangeLanguage],
            "a refused download offers no retry: the same POST would be refused the same way"
        );
        s.stage = Stage::Busy;
        s.rebuild();
        assert!(s.rows.is_empty(), "a busy panel offers nothing to press");
        assert_eq!(s.table.n_rows(), 0);
    }

    /// An empty search is a read-out with two ways out, never a results list of length zero: the
    /// variant would draw the language's name over a blank panel.
    #[test]
    fn an_empty_search_reads_out_and_offers_a_retry() {
        let mut s = landed(Stage::Results);
        s.results.clear();
        s.rebuild();
        assert_eq!(s.rows, vec![Act::Retry, Act::ChangeLanguage]);
    }

    /// A rebuild keeps the cursor on the row it was ON when that action survives the swap, and
    /// lands on the top row otherwise — never on a neighbour that happens to share the index.
    #[test]
    fn a_rebuild_keeps_the_cursor_on_its_own_row() {
        let mut s = landed(Stage::Results);
        s.results = vec![candidate("a", "Release A"), candidate("b", "Release B")];
        s.rebuild();
        // row 2 is `Result(1)`
        s.table.sel = 2;
        s.results.push(candidate("c", "Release C"));
        s.rebuild();
        assert_eq!(s.table.sel, 2, "the same result is still under the cursor");
        // A stage with no such row falls back to the top.
        s.stage = Stage::Failed;
        s.rebuild();
        assert_eq!(s.table.sel, 0);
    }

    /// The first search runs in the playback's own subtitle language when the server offers it, and
    /// falls back to English (Jellyfin's `eng`) before the list's head.
    #[test]
    fn the_opening_language_prefers_the_playbacks_own() {
        let mut s = landed(Stage::Languages);
        s.languages = vec![
            language("deu", "Deutsch"),
            language("eng", "English"),
            language("spa", "Español"),
        ];
        assert_eq!(s.opening_language(Some("spa")), Some(2));
        assert_eq!(s.opening_language(Some("es-ES")), Some(2), "a BCP-47 tag matches its subtag");
        assert_eq!(s.opening_language(Some("xxx")), Some(1), "unknown falls back to English");
        assert_eq!(s.opening_language(None), Some(1));
        s.languages = vec![language("deu", "Deutsch")];
        assert_eq!(s.opening_language(None), Some(0), "no English offered: the list's head");
        s.languages.clear();
        assert_eq!(s.opening_language(None), None);
    }

    /// **UP/DOWN step by one row and clamp at both ends**, over the real `Focusable` dispatch.
    #[test]
    fn up_down_step_by_one_and_clamp_at_both_ends() {
        let e = EntryId(9);
        let st = landed(Stage::Languages);
        let part = SubtitlesPanelPart { state: &st, entry: e, group: GroupId(0) };
        with_cx(e, |cx| {
            let step = |i: u32, dir: Dir| {
                match <SubtitlesPanelPart as Focusable<HostFixture>>::neighbour(
                    &part,
                    FocusKey { entry: e, elem: i },
                    dir,
                    cx,
                ) {
                    Step::Move(k) => Some(k.elem),
                    Step::Edge => None,
                }
            };
            assert_eq!(step(0, Dir::Down), Some(1));
            assert_eq!(step(1, Dir::Down), None, "the last row does not wrap");
            assert_eq!(step(0, Dir::Up), None);
            assert_eq!(step(1, Dir::Up), Some(0));
            assert_eq!(step(0, Dir::Left), None, "one column: the sides leave the panel");
        });
    }

    /// Every row the APP writes fits the panel in every shipped language, measured with the
    /// device's advances. A provider's own release name is server text: it elides with an ellipsis
    /// by design (`ui::table`'s rule for text this app did not author), so a long one here would
    /// only be asserting that a server may send something long.
    #[test]
    fn every_row_fits_the_panel_in_every_language() {
        use crate::fontcov::advances::{ShippedMeasure, HEADROOM};
        let mut out = Vec::new();
        for &language in Preference::ALL {
            let _guard = language_on_this_thread_for_test(language);
            for stage in [
                Stage::Languages,
                Stage::Results,
                Stage::Added(3),
                Stage::Pending,
                Stage::Failed,
                Stage::DownloadFailed,
                Stage::Busy,
            ] {
                let mut s = landed(stage);
                s.busy = crate::i18n::msg::widgets_subs_provider_downloading();
                s.results = vec![RemoteSubtitleDto {
                    id: "a".into(),
                    name: "Release".into(),
                    provider_name: "OpenSubtitles".into(),
                    format: "srt".into(),
                    hearing_impaired: true,
                    ..Default::default()
                }];
                s.rebuild();
                out.extend(
                    s.table
                        .elided_rows(PANEL_W, &ShippedMeasure, HEADROOM)
                        .into_iter()
                        .map(|row| format!("{}: {row}", language.tag())),
                );
            }
        }
        assert!(out.is_empty(), "rows the panel would end in an ellipsis:\n  {}", out.join("\n  "));
    }

    /// No worker ever answers a host test, so this only proves the answer path's terminals: a panel
    /// with nothing in flight does nothing, and a dropped worker fails the panel rather than
    /// leaving it busy forever.
    #[test]
    fn a_lost_worker_fails_the_panel_instead_of_hanging_it() {
        let mut s = landed(Stage::Busy);
        let (tx, rx) = channel::<Answer>();
        drop(tx);
        s.worker = Some(rx);
        s.poll(None);
        assert_eq!(s.stage, Stage::Failed);
        assert!(s.worker.is_none());
        assert_eq!(s.rows, vec![Act::Retry, Act::ChangeLanguage]);
    }
}
