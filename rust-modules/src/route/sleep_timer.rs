//! **The sleep timer**: stop playback after a chosen time, or when the video playing ends.
//!
//! The player's quality menu opens its panel ([`crate::ui::more_menu`]) and the loop acts on it
//! (`app::run::sleep_timer_tick`, `app::playback::finish_playback`). It lives in the playback
//! session, so the next episode inherits it; leaving the player forgets it, and it is never saved.
//! Time runs on `app::clock::uptime_ms` whatever the transport does: a paused film, an app switch
//! and a television in standby all count.

/// What the viewer picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SleepChoice {
    Off,
    Minutes(u32),
    EndOfVideo,
}

/// The timed choices, in menu order.
pub(crate) const SLEEP_MINUTES: [u32; 5] = [15, 30, 45, 60, 90];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SleepTimer {
    choice: SleepChoice,
    /// When a timed choice is due, on the caller's clock. Unused by the other two.
    due_ms: u64,
}

impl SleepTimer {
    pub(crate) const OFF: Self = Self { choice: SleepChoice::Off, due_ms: 0 };

    pub(crate) fn start(choice: SleepChoice, now_ms: u64) -> Self {
        let wait_ms = match choice {
            SleepChoice::Minutes(m) => u64::from(m) * 60_000,
            SleepChoice::Off | SleepChoice::EndOfVideo => 0,
        };
        Self { choice, due_ms: now_ms.saturating_add(wait_ms) }
    }

    pub(crate) fn choice(&self) -> SleepChoice {
        self.choice
    }

    /// Whole minutes left of a timed choice, rounded up.
    pub(crate) fn left_min(&self, now_ms: u64) -> u64 {
        self.due_ms.saturating_sub(now_ms).div_ceil(60_000)
    }

    /// Has a timed choice run out? `Off` and `EndOfVideo` never do by the clock.
    pub(crate) fn due(&self, now_ms: u64) -> bool {
        matches!(self.choice, SleepChoice::Minutes(_)) && now_ms >= self.due_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_timed_choice_is_due_at_its_own_minute_and_not_before() {
        for m in SLEEP_MINUTES {
            let end = 1_000 + u64::from(m) * 60_000;
            let t = SleepTimer::start(SleepChoice::Minutes(m), 1_000);
            assert_eq!(t.left_min(1_000), u64::from(m));
            assert!(!t.due(end - 1), "{m}");
            assert_eq!(t.left_min(end - 1), 1);
            assert!(t.due(end) && t.due(u64::MAX), "{m}");
        }
    }

    #[test]
    fn off_and_end_of_video_are_never_due_by_the_clock() {
        for choice in [SleepChoice::Off, SleepChoice::EndOfVideo] {
            assert!(!SleepTimer::start(choice, 0).due(u64::MAX));
        }
        assert!(!SleepTimer::OFF.due(u64::MAX));
    }
}
