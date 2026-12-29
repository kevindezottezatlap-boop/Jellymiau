//! Live executor for Settings preference effects. The bridge's controlled-IO guard must admit
//! the effect before this entrypoint: thread admission and persistence all live here, never in
//! a screen constructor or step.
use crate::screens::registry::PreferenceCmd;

pub(super) fn execute(command: PreferenceCmd) {
    match command {
        PreferenceCmd::Quality { quality, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_default_quality(quality));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::DirectPlay { mode, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_direct_play_mode(mode));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::LipSync { offset_ms, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_lip_sync_offset_ms(offset_ms));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::SubtitleScale { step, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_subtitle_scale_step(step));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::SubtitlePosition { step, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_subtitle_position_step(step));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::SubtitleBackground { step, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_subtitle_background_step(step));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::UpNext { policy, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_up_next_policy(policy));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::UpNextWindow { seconds, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_up_next_window_s(seconds));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::StillWatching { episodes, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_still_watching(episodes));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::MarkerPolicy { policy, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_marker_policy(policy));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::TextScale { step, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_text_scale(step));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::CardLabels { mode, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_card_labels(mode));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::BackdropBlur { on, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_backdrop_blur(on));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::ShowClock { on, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_show_clock(on));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::TrailerAutoplay { on, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_trailer_autoplay(on));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::Theme { index, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_theme_index(index));
                crate::ui::idle::invalidate();
            });
        }
        PreferenceCmd::Accent { index, reply } => {
            let _ = crate::storage_worker::submit_retained(move || {
                let _ = reply.send(crate::route::set_accent_index(index));
                crate::ui::idle::invalidate();
            });
        }
    }
}
