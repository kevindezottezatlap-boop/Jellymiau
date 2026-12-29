//! **Up Next** — the next-episode tile in the transport HUD (`Player Screen.dc.html`, the control
//! row's third occupant). It appears when the playing episode reaches its CREDITS marker and the
//! PlayQueue has another episode behind it: the next episode's still, its address and name, and a
//! countdown that starts it on its own.
//!
//! The data is `route::up_next()` — lifted from the `continuous=1` PlayQueue that every playback
//! already creates, so nothing here asks the server what plays next.
//!
//! It TAKES THE PLACE of the transport's Subtitles/Audio discs — the same control row the Skip
//! button uses, the same right edge — with the still and its caption stacked directly above. The
//! countdown is the primary button's own fill sweep (`Button::progress`), so the control and the
//! timer are one object rather than a button beside a rail.
//!
//! **Two buttons, and they are deliberately not equals** (the design's own note): *Next Episode*
//! takes the [`ctrl_slot`](crate::ui::player_hud::ctrl_slot) width — the floor that keeps the row
//! from visibly shrinking when it appears — while *Cancel* takes only its own label's, since
//! a second full-width capsule would read as a pair of equals when one continues watching and the
//! other does nothing at all. They are laid out in that spatial order, so LEFT reaches Watch
//! Credits and RIGHT returns.
//!
//! It is HUD furniture, not an overlay: playback keeps running underneath and the credits keep
//! rolling. That is what makes the countdown honest — `app.rs` holds the HUD up for as long as it
//! is armed, so the timer is never running behind a hidden transport.
//!
//! **The row's cursor is not kept here.** It is `hud_nav.btn`, exactly as it is for the discs, so
//! LEFT/RIGHT need no special case and [`ControlSlot::items`](crate::ui::player_hud::ControlSlot)
//! answers for the clamp. This module owns the countdown and nothing else — which is also why the
//! cancel rule lives at `app.rs`'s one frame block rather than being spread across the key arms.
//!
//! *(A full-screen post-play CARD — show poster, DISPLAY title, countdown ring — was built for the
//! cross-show case and lives at commit `84ff9328`. It is not here because its trigger does not
//! exist: `continuous=1` is per-show, and a final episode returns `totalCount=1`, so the queue
//! never hands us a different show. Sourcing it from Continue Watching is the owner's call.)*
#![allow(dead_code)]
use crate::route::UpNext;
use crate::ui::label::{HAlign, Label};
use crate::ui::theme;
use crate::ui::widgets::{draw_card, Button, ControlGround};
use crate::ui::{Env, Painter, Rect, View};
use std::ffi::CString;
use std::os::raw::c_int;

/// How long the tile holds before starting the next episode by itself. Long enough to read the
/// title and reach for the remote, short enough that "always the next episode" stays automatic.
pub(crate) const COUNTDOWN_MS: u32 = 10_000;

/// The row's two items, in the order they are DRAWN — so `hud_nav.btn` and the arrow keys agree
/// without a translation table (LEFT lands on 0 because 0 is the left one).
pub(crate) const BTN_CREDITS: c_int = 0;
pub(crate) const BTN_NEXT: c_int = 1;
/// Where the focus ring parks when the row appears: the PRIMARY, which here is the right-hand item
/// rather than the usual 0. `ControlSlot::primary_btn` is what reads this, so the appear edge in
/// `app.rs` stays one line for every occupant.
pub(crate) const PRIMARY_BTN: c_int = BTN_NEXT;

/// **The auto-advance countdown, owned by the player's instance** (`PlayerScreen::up_next`,
/// restructure spec §9). Two `static mut`s until phase 9, and the reason they had to move is the
/// reason every other piece of this route's state did: the countdown belongs to ONE playback, and a
/// module global cannot be told that a playback has ended — `reset` was called by hand from four
/// places to stand in for that.
#[derive(Default)]
pub(crate) struct Countdown {
    /// `SDL_GetTicks` deadline at which the next episode auto-starts. 0 = not armed (the tile is
    /// not up, or the countdown was cancelled).
    ///
    /// It stays a stored INSTANT rather than becoming a `Fx::Timer` alone, because the tile's
    /// primary button IS the countdown: its fill sweeps off the REMAINING milliseconds every frame
    /// ([`draw`]), so the deadline has to be readable, not merely scheduled. A timer beside it
    /// would be a second representation of one instant and a second thing to keep in step.
    deadline: u32,
    /// The user cancelled the auto-advance for THIS segment (they took hold of the row). Latched,
    /// because `tick` runs every frame and would otherwise re-arm the countdown the very next one.
    /// Cleared when the segment ends, so the next episode's credits get their own chance.
    cancelled: bool,
    /// The last countdown was refused, and none has armed since. Unlike `cancelled` it outlives
    /// the segment: a credits marker can stop short of the end of the file, and the end of the
    /// stream still has to honour the refusal ([`Self::continues_at_end`]).
    refused: bool,
    /// Nobody has touched the remote for too long ([`Unattended::due`]): the card asks instead of
    /// counting down. Pushed by the screen each tick. Any input clears it, which is the answer.
    pub(crate) asking: bool,
}

/// **How long this player has gone on by itself**, for the *Still watching?* setting: episodes
/// started without a press, and time, both since the last input.
#[derive(Default)]
pub(crate) struct Unattended {
    auto_started: u32,
    input: u32,
    idle_ms: u32,
}

impl Unattended {
    /// The minutes that go with a step of so many episodes.
    pub(crate) fn minutes(episodes: u8) -> u32 {
        episodes as u32 * 30
    }

    /// Once per frame, off the one stamp every key and pointer event leaves.
    pub(crate) fn observe(&mut self, last_input: u32, now: u32) {
        if self.input != last_input {
            self.input = last_input;
            self.auto_started = 0;
        }
        // An input can be stamped after the frame's clock was read: that is no idle time.
        self.idle_ms = Some(now.wrapping_sub(last_input)).filter(|&ms| ms < 0x8000_0000).unwrap_or(0);
    }

    /// An episode has just started by itself.
    pub(crate) fn went_on(&mut self) {
        self.auto_started += 1;
    }

    /// Is it time to ask before the next one? The episode the last input fell in is the first.
    pub(crate) fn due(&self, episodes: u8) -> bool {
        episodes > 0
            && (self.auto_started + 1 >= episodes as u32
                || self.idle_ms >= Self::minutes(episodes) * 60_000)
    }
}

/// Whether this owns the control row this frame. The precedence itself lives in ONE place —
/// [`crate::ui::player_hud::slot_for`] — so this is just a read of the resolved slot.
pub(crate) fn is_shown(slot: crate::ui::player_hud::ControlSlot) -> bool {
    matches!(slot, crate::ui::player_hud::ControlSlot::UpNext(_))
}

/// Per-frame tick: arm the countdown the moment the tile appears, and forget everything about it
/// once the segment is over. Idempotent — an already-running countdown is never pushed forward.
///
/// It arms on APPEARANCE, never on focus: the tile's whole promise is that it starts the next
/// episode on its own. Focus only ever [`cancel`]s it.
impl Countdown {
/// `auto` is the user's policy, read by the caller so this stays free of globals: with the card
/// set to wait for a decision nothing arms, and the tile stays up as a plain "OK to play" target
/// (the same shape [`cancel`] leaves behind) until the segment ends.
///
/// `remaining_ms` is the playback's own time left, when the container reports it. The clock only
/// arms inside the last [`COUNTDOWN_MS`] and never runs past the end of the episode: the card may
/// appear earlier (the user's window, or a server credits marker that starts minutes before the
/// end), but Auto must not cut the episode. `None` (no duration published) keeps the old
/// behaviour of arming on appearance for one countdown.
pub(crate) fn tick(&mut self, slot: crate::ui::player_hud::ControlSlot, now: u32, auto: bool,
    remaining_ms: Option<i64>) {
    if !is_shown(slot) {
        // segment over (or the queue emptied): drop the deadline AND the cancel latch, so the
        // next episode's credits arm normally instead of inheriting this one's refusal
        self.deadline = 0;
        self.cancelled = false;
        return;
    }
    if auto && !self.asking && self.deadline == 0 && !self.cancelled {
        let wait = match remaining_ms {
            Some(left) if left > COUNTDOWN_MS as i64 => return,
            Some(left) => left.max(0) as u32,
            None => COUNTDOWN_MS,
        };
        self.deadline = now.wrapping_add(wait).max(1);
        self.refused = false;
    }
}
}

/// PURE — may the countdown keep running, the transport standing this way?
///
/// ONE rule for every way a user can take hold of the transport, and it is a STEADY STATE rather
/// than an edge on purpose: focus off the control row means they are driving something else, and
/// focus on *Cancel* means they have reached for the alternative. Either way, engaging the
/// transport is not consent to be pulled into the next episode. Arrowing back to *Next Episode*
/// does not re-arm — [`cancel`] latches — so a countdown, once refused, stays refused for the
/// segment.
///
/// `bare_transport` is the third way and the one that reads as an omission until it bites: an
/// OVERLAY — a track menu, the Info card, the Chapters strip — is the only way of taking hold
/// of the transport that never moves the focus ring. Worse,
/// [`crate::ui::player_hud::draw_hud`] draws the control row only for the BARE transport, so with
/// the Info card open the tile is not on screen at all. Without this term a countdown that was
/// already running when the card opened kept its clock behind a panel nobody could see it through
/// and cut to the next episode out of nowhere — the same failure `HudState::raise_for_offer`
/// exists to forbid, reached by the other door. A panel one presses OPEN is exactly as much
/// "engaging the transport" as an arrow key.
pub(crate) fn countdown_may_run(bare_transport: bool, row_focused: bool, btn: c_int) -> bool {
    bare_transport && row_focused && btn == BTN_NEXT
}

impl Countdown {
/// Stop the auto-advance without hiding the tile — the user took hold of the row, or is leaving.
/// The tile stays up as a plain "OK to play" target; only the clock is off.
pub(crate) fn cancel(&mut self) {
    self.deadline = 0;
    self.cancelled = true;
    self.refused = true;
}

/// Does the end of the stream start the next episode? Only when the user's setting says so and
/// they have not just turned the countdown down or left the card's question unanswered. Otherwise the player closes, as after a film.
pub(crate) fn continues_at_end(&self, auto: bool) -> bool {
    auto && !self.refused && !self.asking
}

/// True while the countdown is running (drives holding the HUD up, so the timer is never invisible).
pub(crate) fn armed(&self) -> bool {
    self.deadline != 0
}

/// Milliseconds left (0 when disarmed or elapsed).
///
/// `SDL_GetTicks` wraps every ~49 days, so the comparison is the codebase's wrapping idiom
/// (`wrapping_sub` against the 0x8000_0000 half-range), not `now < deadline` — the same guard
/// `app.rs` uses for its deferred-refresh deadline.
///
/// While the screenshot pipeline holds the free-running clocks (`stillclock`,
/// [`crate::ui::motion::held_clock_ms`]) the countdown holds with them, at that much elapsed: its
/// fill then draws one fixed picture and it never runs out. Never in a build without
/// `devtriggers`.
fn remaining_ms(&self, now: u32) -> u32 {
    let d = self.deadline;
    if d == 0 {
        return 0;
    }
    if let Some(held) = crate::ui::motion::held_clock_ms() {
        return COUNTDOWN_MS.saturating_sub(held).max(1);
    }
    let left = d.wrapping_sub(now);
    if left == 0 || left >= 0x8000_0000 {
        0
    } else {
        left
    }
}

/// True once the countdown has run out — `app.rs` polls this and starts the next episode.
pub(crate) fn expired(&self, now: u32) -> bool {
    self.armed() && self.remaining_ms(now) == 0
}

/// The descriptor to start, cloned off the `&'static` store. Cloning is mandatory, not tidiness:
/// `route::request_play_up_next` clears `UP_NEXT` as its first act, so handing it a borrow of the
/// static would be a use-after-free the borrow checker cannot see through a `'static` lifetime.
pub(crate) fn take(&mut self, ps: &crate::route::PlaybackSession) -> Option<UpNext> {
    self.cancel();
    crate::route::up_next(ps).cloned()
}

/// Per-session reset — a new playback must not inherit the previous episode's countdown OR its
/// cancel latch.
pub(crate) fn reset(&mut self) {
    *self = Self::default();
}
}

// ---- geometry: the control row's slot, with the next episode's still stacked above it. The still
// takes the PRIMARY button's width and right edge, so the group is one clean two-edge column — an
// earlier version gave the still its own width and drew it permanently scaled, which put its right
// edge 8px past the pill's and its left 15px inside, a near-miss that reads as unfinished from the
// couch. ----

/// still → caption: the caption is the still's label, so it hugs it…
const CAP_GAP: f32 = theme::space::XS;
/// …and the buttons are separate actionable objects, so they get more air. Unequal gaps are what
/// create the grouping; an earlier 8/8 left the caption belonging to neither.
const BTN_GAP: f32 = theme::space::MD;
/// Between the two buttons. It has to hold the focused primary's growth: at `SM` its accent sweep
/// ran into Cancel.
const PILL_GAP: f32 = theme::space::MD;
const CAPTION_H: f32 = 30.0;




/// The caption is RIGHT-ALIGNED text, so it may run wider than the still/button column without
/// breaking it — the column's edges are the two solid rectangles, and a text run has no left edge
/// to break. It gets its own budget because clamping it to the button's width elided the episode
/// NAME, which is the one thing the caption is for.
const CAPTION_W: f32 = 460.0;

/// The tile's four frames, in draw order up the column.
pub(crate) struct Layout {
    pub(crate) still: Rect,
    pub(crate) caption: Rect,
    pub(crate) credits: Rect,
    pub(crate) next: Rect,
}

/// PURE — the whole column from the two MEASURED pill widths, so the draw and the pointer hit-test
/// are one arrangement and the arrangement is host-testable. Measuring is the impure half and lives
/// in [`layout`]: `text_width` is `TTF_SizeUTF8`, which the host suite cannot even link against.
pub(crate) fn layout_of(next_w: f32, credits_w: f32) -> Layout {
    use crate::ui::player_hud::{CTRL_H, CTRL_RIGHT, CTRL_Y};
    let next = Rect::new(CTRL_RIGHT - next_w, CTRL_Y, next_w, CTRL_H);
    let credits = Rect::new(next.x - PILL_GAP - credits_w, next.y, credits_w, next.h);
    let caption = Rect::new(
        CTRL_RIGHT - CAPTION_W,
        CTRL_Y - BTN_GAP - CAPTION_H,
        CAPTION_W,
        CAPTION_H,
    );
    let still_h = (next_w * 9.0 / 16.0).round();
    let still = Rect::new(
        CTRL_RIGHT - next_w,
        caption.y - CAP_GAP - still_h,
        next_w,
        still_h,
    );
    Layout {
        still,
        caption,
        credits,
        next,
    }
}

/// [`layout_of`] over the two measured widths. The primary takes the same control-row slot the
/// Subtitles/Audio pair occupies — never narrower than the pair it replaces, so the row does not
/// visibly shrink when it appears — while *Cancel* takes only its own label's width:
/// deliberately NOT a second `ctrl_slot`, because that floor exists to hold the row's right edge
/// steady, which is the primary's job, and two equal capsules would say the two choices are
/// equivalent.
pub(crate) fn layout(row: &mut crate::ui::player_hud::TransportRow, measure: &dyn crate::ui::machine::Measure) -> Layout {
    layout_of(
        crate::ui::player_hud::ctrl_slot(row, crate::i18n::msg::widgets_next_episode(), measure).w,
        crate::ui::widgets::Button::pill_w_measured(crate::i18n::msg::settings_cancel_c(), theme::size::BODY, false, false, measure),
    )
}

/// [`layout`] without writing the row's width memo — what `ControlSlot::item_rect` places the two
/// buttons at. Only the two BUTTONS are pointer targets: the still and its caption are not, since
/// with two actions in the row a click on the artwork has no single obvious meaning, and guessing
/// one is how a stray click starts an episode the user did not ask for.
pub(crate) fn layout_peek(row: &crate::ui::player_hud::TransportRow, measure: &dyn crate::ui::machine::Measure) -> Layout {
    layout_of(
        crate::ui::player_hud::ctrl_slot_w(row, crate::i18n::msg::widgets_next_episode(), measure),
        crate::ui::widgets::Button::pill_w_measured(crate::i18n::msg::settings_cancel_c(), theme::size::BODY, false, false, measure),
    )
}

/// The caption — `"Up Next · S2, E4 · Laura"`. PRIMARY and bold, not secondary: it sits at y≈760
/// where the HUD scrim is only ~0.28, so over a bright end card a secondary grey measures ~1.3:1 —
/// invisible. It is also the only thing distinguishing this episode's ID from the now-playing one
/// on the same band, hence the explicit "Up Next ·" kicker rather than a bare "S2, E4".
fn caption(u: &UpNext, asking: bool) -> String {
    let episode = if u.season > 0 || u.index > 0 {
        crate::ui::fmt::episode_kicker(u.season, u.index, &u.ep_title)
    } else {
        u.ep_title.clone()
    };
    if asking {
        crate::i18n::msg::widgets_next_still_watching(&episode)
    } else {
        crate::i18n::msg::widgets_next_caption(&episode)
    }
}

pub(crate) fn draw(
    ps: &crate::route::PlaybackSession,
    row: &mut crate::ui::player_hud::TransportRow,
    up: &Countdown,
    p: Painter,
    focused: bool,
    btn: c_int,
    pointed: Option<u32>,
    now: u32,
    measure: &dyn crate::ui::machine::Measure,
) {
    let Some(u) = crate::route::up_next(ps) else {
        return;
    };
    let l = layout(row, measure);
    let pop = |i| crate::ui::player_hud::pointed_scale(row.scale(i), focused && btn == i, pointed, i);
    let (pop_credits, pop_next) = (pop(BTN_CREDITS), pop(BTN_NEXT));
    // NOT scaled: `CARD_FOCUS_SCALE` is the terminal value of a focus spring the shelves drive, and
    // passing it as a constant drew the still permanently 7% oversized — overhanging the column on
    // both sides. The still is decoration on a focusable row, not a focusable tile itself, so it
    // keeps the card treatment (sheen + resting shadow) at rest scale.
    draw_card(
        p,
        l.still,
        crate::route::item_sid(crate::route::cur_sid(ps)),
        &u.thumb,
        (480, 270),
        10.0,
        false,
        1.0,
    );

    let elided = crate::text::elide_by(&caption(u, up.asking), l.caption.w, false, |t| {
        measure.width_str(t, theme::size::CAPTION, true)
    });
    if let Ok(cs) = CString::new(elided) {
        Label::new(cs.as_ptr(), theme::size::CAPTION, theme::TEXT_PRIMARY)
            .bold()
            .h(HAlign::Right)
            .draw(p, l.caption);
    }

    let e = Env::inert();
    // The focus pop is the CONTROL ROW's, not this card's: these two stand in the transport's own
    // slot and share its cursor, so they share its springs (`TransportRow::scale`).
    Button::new(crate::i18n::msg::settings_cancel_c().as_ptr(), theme::size::BODY, l.credits)
        .focused(focused && btn == BTN_CREDITS)
        // Both buttons on this card stand on LIVE CREDITS — the video plane, under this card's own
        // scrim — so both take the unkeyed ground (`ControlGround`). It is what the app's
        // `ControlStyle::Keyline` was hand-rolling for exactly this surface, and the right way
        // round: a light film over the scrim rather than a darker plate cut into the picture.
        .ground(ControlGround::Unkeyed)
        .scale(pop_credits)
        .draw(&e, p);

    // The primary IS the countdown — its fill sweeps left→right and, at the far edge, the episode
    // starts. Driven straight off the remaining MILLISECONDS and redrawn every frame, so the sweep
    // is continuous; the label carries no seconds, because the pill's width is derived from its
    // label and a ticking numeral would resize the button and slide its centred text every second.
    let Ok(label) = CString::new(crate::i18n::msg::widgets_next_episode()) else {
        return;
    };
    let mut b = Button::new(label.as_ptr(), theme::size::BODY, l.next)
        .focused(focused && btn == BTN_NEXT)
        .ground(ControlGround::Unkeyed)
        .scale(pop_next);
    if up.armed() {
        // It animates from a CLOCK, so `ui::idle`'s spring instrumentation cannot see it — the trap
        // `Xfade::tick` and `Spinner::draw` both shipped frozen in. The player route bypasses the
        // frame gate outright today, so this changes nothing now; it is what keeps that reversible.
        // A HELD clock (`remaining_ms`) draws one fixed fill, so there is nothing to redraw — the
        // same exception `widgets::Spinner` makes.
        if !crate::ui::motion::phase_clocks_held() {
            crate::ui::idle::invalidate();
        }
        b = b.progress(1.0 - (up.remaining_ms(now) as f32 / COUNTDOWN_MS as f32).clamp(0.0, 1.0));
    }
    b.draw(&e, p);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The one cancel rule, exhaustively. It is a STEADY STATE, so it has to answer for every
    /// (row focused × which button) pair rather than for a transition: the countdown survives only
    /// while the ring is resting on the primary, which is where the appear edge parks it.
    #[test]
    fn the_countdown_runs_only_while_the_ring_rests_on_the_primary() {
        assert!(
            countdown_may_run(true, true, BTN_NEXT),
            "the resting state the appear edge creates"
        );
        assert!(
            !countdown_may_run(true, true, BTN_CREDITS),
            "reaching for Cancel is reaching for the alternative"
        );
        for b in [BTN_CREDITS, BTN_NEXT] {
            assert!(
                !countdown_may_run(true, false, b),
                "focus off the row is the user driving the transport, whatever btn still says"
            );
        }
    }

    /// The card that waits for a decision: the clock never arms, and no later frame pushes a
    /// deadline forward either. A countdown that has been refused stays refused when the policy
    /// flips mid-segment, because `cancel` is a latch and `tick` only arms an unarmed clock.
    #[test]
    fn a_card_set_to_wait_for_a_decision_never_arms_its_own_clock() {
        let credits = crate::ui::player_hud::ControlSlot::UpNext(crate::metadata::Marker {
            kind: crate::metadata::MarkerKind::Credits,
            start_ms: 0,
            end_ms: 60_000,
            final_seg: true,
        });
        let mut c = Countdown::default();
        for now in [16u32, 1_000, 60_000] {
            c.tick(credits, now, false, None);
            assert!(!c.armed(), "waiting for a decision means no clock at {now} ms");
            assert!(!c.expired(now + COUNTDOWN_MS + 1), "and it never expires");
        }
        c.tick(credits, 70_000, true, None);
        assert!(c.armed(), "the automatic policy is what arms it");
        assert!(c.expired(80_000));
    }

    /// The end of the stream reads the same two answers the countdown does: the setting, and
    /// whether this playback's countdown was turned down.
    #[test]
    fn the_end_of_the_stream_honours_the_setting_and_a_refusal() {
        use crate::ui::player_hud::ControlSlot;
        let credits = ControlSlot::UpNext(crate::metadata::Marker {
            kind: crate::metadata::MarkerKind::Credits,
            start_ms: 0,
            end_ms: 60_000,
            final_seg: true,
        });
        let mut up = Countdown::default();
        assert!(up.continues_at_end(true), "a file too short for the card still goes on");
        assert!(!up.continues_at_end(false), "ask and off never start an episode by themselves");

        up.tick(credits, 1_000, true, Some(5_000));
        assert!(up.armed() && up.continues_at_end(true));
        up.cancel();
        assert!(!up.continues_at_end(true));
        // the credits marker ends before the file does
        up.tick(ControlSlot::Discs { next: true }, 2_000, true, Some(4_000));
        assert!(!up.continues_at_end(true), "Cancel holds to the end of the file");
        // seeking back and letting a second countdown run is a new answer
        up.tick(credits, 3_000, true, Some(5_000));
        assert!(up.armed() && up.continues_at_end(true));

        up.cancel();
        up.reset();
        assert!(up.continues_at_end(true), "the next playback starts clean");
    }

    #[test]
    fn it_asks_after_the_episodes_or_the_minutes_and_any_input_starts_again() {
        const MIN: u32 = 60_000;
        // how many episodes of `len` minutes play before the card asks
        let before = |setting: u8, len: u32| {
            let mut run = Unattended::default();
            (1..=20u32).find(|n| {
                run.observe(1_000, 1_000 + n * len * MIN);
                let due = run.due(setting);
                run.went_on();
                due
            })
        };
        assert_eq!((before(2, 20), before(3, 20), before(8, 20)), (Some(2), Some(3), Some(8)));
        assert_eq!((before(3, 50), before(8, 60)), (Some(2), Some(4)), "90 and 240 minutes");
        assert_eq!(before(0, 120), None, "off never asks");

        let mut run = Unattended::default();
        run.observe(1_000, 20 * MIN);
        run.went_on();
        assert!(run.due(2));
        run.observe(21 * MIN, 21 * MIN - 5);
        assert!(!run.due(2), "a key is the answer, even one stamped after the frame's clock");
    }

    /// While it asks nothing starts by itself, and an answer hands the card its countdown back.
    #[test]
    fn an_unanswered_question_holds_the_next_episode_back() {
        let credits = crate::ui::player_hud::ControlSlot::UpNext(crate::metadata::Marker {
            kind: crate::metadata::MarkerKind::Credits,
            start_ms: 0,
            end_ms: 60_000,
            final_seg: true,
        });
        let mut up = Countdown { asking: true, ..Default::default() };
        up.tick(credits, 1_000, true, Some(5_000));
        assert!(!up.armed() && !up.continues_at_end(true));
        up.asking = false;
        up.tick(credits, 2_000, true, Some(4_000));
        assert!(up.armed() && up.continues_at_end(true));
    }

    /// The overlay term, which no focus state can stand in for: an open panel never moves the ring,
    /// and the Info card and Chapters strip do not draw the control row at all — so the ONE state
    /// that looks most like consent (ring at rest on the primary) is exactly the one that would run
    /// a countdown nobody can see. Every combination is refused while a panel is up.
    #[test]
    fn an_open_panel_refuses_the_countdown_however_the_ring_rests_under_it() {
        for b in [BTN_CREDITS, BTN_NEXT] {
            for focused in [false, true] {
                assert!(
                    !countdown_may_run(false, focused, b),
                    "a tile behind a panel counts down where it cannot be seen or refused"
                );
            }
        }
    }

    /// The ring parks on the RIGHT item, which is the one place in the app where a row's primary is
    /// not index 0 — a Skip pill's only item is, and so is the first disc. If this ever silently
    /// became 0 the countdown would arm and be cancelled by its own resting state on the very next
    /// frame, and the tile would look like a timer that never runs.
    #[test]
    fn the_primary_is_the_right_hand_item_and_the_countdown_survives_it() {
        assert_eq!(PRIMARY_BTN, BTN_NEXT);
        assert!(countdown_may_run(true, true, PRIMARY_BTN));
    }

    /// **Auto never cuts the episode** (owner, 2026-12-14): the card may appear at the user's
    /// window (or a server credits marker that starts minutes before the end), but the countdown
    /// only arms inside its last [`COUNTDOWN_MS`] and expires at the episode's end, not before.
    /// With the old appearance-armed clock and a 30 s window the successor started 20 s early.
    #[test]
    fn the_auto_countdown_never_expires_before_the_episode_ends() {
        let credits = crate::ui::player_hud::ControlSlot::UpNext(crate::metadata::Marker {
            kind: crate::metadata::MarkerKind::Credits,
            start_ms: 0,
            end_ms: 60_000,
            final_seg: true,
        });
        let mut c = Countdown::default();
        // The card is up with a full window left: the clock waits.
        c.tick(credits, 1_000, true, Some(30_000));
        assert!(!c.armed(), "the clock does not run while more than the countdown remains");
        // The last ten seconds arm it, and it expires at the end, not before.
        c.tick(credits, 50_000, true, Some(COUNTDOWN_MS as i64));
        assert!(c.armed());
        assert!(!c.expired(50_000 + COUNTDOWN_MS - 1), "one ms before the end it is still running");
        assert!(c.expired(50_000 + COUNTDOWN_MS), "expires at the episode's end");
        assert!(!c.expired(50_000), "and never a frame earlier than it was armed");
        // Appearing inside the last ten seconds uses the time actually left, not a full countdown.
        let mut late = Countdown::default();
        late.tick(credits, 5_000, true, Some(3_000));
        assert!(late.armed());
        assert!(!late.expired(7_999));
        assert!(late.expired(8_000));
    }

    /// Geometry, from the design's own column: the two pills share a baseline and the control row's
    /// right edge, Cancel sits `space::SM` to the LEFT of the primary (so LEFT reaches it),
    /// and the still shares the primary's width and edge in a 16:9 frame. Driven through the PURE
    /// half with the two widths supplied, because the impure one measures with `TTF_SizeUTF8` and
    /// the host suite cannot link SDL2_ttf at all.
    #[test]
    fn the_column_is_right_anchored_on_one_edge() {
        // the real orders of magnitude: `ctrl_slot`'s floor is 236, and "Cancel" measures a
        // little under it — which is the asymmetry the design is making a point of
        let l = layout_of(243.0, 226.0);
        let (n, c, t, cap) = (l.next, l.credits, l.still, l.caption);
        let right = crate::ui::player_hud::CTRL_RIGHT;
        assert_eq!(n.x + n.w, right, "the primary holds the row's right edge");
        assert_eq!(t.x + t.w, right, "…and the still shares it");
        assert_eq!(
            cap.x + cap.w,
            right,
            "…and the caption's right-aligned run is measured from it"
        );
        assert_eq!(t.w, n.w, "one column, one pair of edges");
        assert_eq!(
            t.h,
            (n.w * 9.0 / 16.0).round(),
            "16:9 — it is a video frame"
        );
        assert!(
            c.x + c.w < n.x,
            "Cancel is drawn LEFT of the primary, so LEFT reaches it"
        );
        assert_eq!(n.x - (c.x + c.w), PILL_GAP);
        let grown = n.scaled(crate::ui::widgets::CTRL_FOCUS_SCALE);
        assert!(grown.x >= c.x + c.w + 8.0, "focused primary at {} over Cancel's end {}", grown.x, c.x + c.w);
        assert_eq!(c.y, n.y, "the pair shares a baseline");
        assert_eq!(c.h, n.h);
        // stacked bottom-up with the unequal gaps that do the grouping
        assert_eq!(cap.y + cap.h + BTN_GAP, n.y);
        assert_eq!(t.y + t.h + CAP_GAP, cap.y);
        assert!(
            CAP_GAP < BTN_GAP,
            "the caption belongs to the still, not to the buttons"
        );
        // The whole tile sits ABOVE the control row's own band and inside the frame — it is the
        // tallest thing the transport ever puts there, and the still is what could run off the top.
        assert!(t.y > 0.0, "the column fits on the panel");
        assert!(c.x > 0.0, "…and does not run off its left edge");
    }

    /// The caption names the successor and says so: the kicker survives, the address comes from the
    /// shared `fmt::episode_kicker` (so the HUD, the pre-roll ctx line and this cannot drift), and an
    /// unaddressed leaf degrades to the bare title instead of drawing "S0, E0".
    #[test]
    fn the_caption_is_the_shared_episode_vocabulary_behind_an_up_next_kicker() {
        let ep = UpNext {
            season: 2,
            index: 4,
            ep_title: "Laura".into(),
            ..Default::default()
        };
        assert_eq!(caption(&ep, false), "Up Next \u{b7} S2, E4 \u{b7} Laura");
        let bare = UpNext {
            ep_title: "Laura".into(),
            ..Default::default()
        };
        assert_eq!(
            caption(&bare, false),
            "Up Next \u{b7} Laura",
            "no address, no empty ordinal"
        );
    }
}
