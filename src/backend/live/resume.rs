//! The position of the music when the app closes, and the return to it when the app opens.

use std::time::Instant;

use super::LiveBackend;
use crate::config::ResumePoint;
use crate::playback::PlayerAction;

/// Nearer than this to the saved position, there is nothing to restore.
const RESUME_TOLERANCE_MS: u64 = 2_000;

impl LiveBackend {
    /// Immediately after this app becomes the device when it opens, goes back to the position of
    /// the music when the app closed. Spotify only knows a position that the player page told it
    /// some time before.
    pub(super) async fn go_back_to_saved_position(&mut self) {
        let Some((saved, until)) = self.resume_pending.clone() else {
            return;
        };
        if !self.is_web_player(self.playback.device.as_ref()) {
            // Spotify can show the change of device late.
            if Instant::now() >= until {
                self.resume_pending = None;
            }
            return;
        }
        self.resume_pending = None;
        let state = &self.playback;
        if state.is_playing
            || state.track_uri() != Some(saved.uri.as_str())
            || state.progress_ms.abs_diff(saved.position_ms) < RESUME_TOLERANCE_MS
        {
            return;
        }
        log::info!(
            "Going back to {} s, where the music was when the app closed",
            saved.position_ms / 1000
        );
        self.run_player_action(PlayerAction::Seek(saved.position_ms))
            .await;
    }

    /// Saves the position of the music while it plays in this app (every few seconds, and at each
    /// pause or seek), for the next time the app opens.
    pub(super) fn remember_position(&mut self, now: Instant) {
        if self.resume_pending.is_some() {
            return; // the saved position has not been restored yet
        }
        if !self.is_web_player(self.playback.device.as_ref()) {
            if self.playback.is_playing && self.resume.is_some() {
                // The music plays on a different device: that device tells Spotify the position.
                self.store_resume(None);
            }
            return;
        }
        let Some(track) = &self.playback.track else {
            return;
        };
        let point = ResumePoint {
            uri: track.uri.clone(),
            position_ms: self.playback.progress_at(now),
        };
        let up_to_date = match (&self.resume, self.resume_saved_at) {
            (Some(saved), Some(at)) if saved.uri == point.uri => {
                if self.playback.is_playing {
                    now.saturating_duration_since(at) < self.config.timings.resume_save_every
                } else {
                    saved.position_ms.abs_diff(point.position_ms) < 1000
                }
            }
            _ => false,
        };
        if !up_to_date {
            self.store_resume(Some(point));
        }
    }

    pub(super) fn store_resume(&mut self, point: Option<ResumePoint>) {
        if self.resume == point {
            return;
        }
        self.resume_tx.send_replace(point.clone());
        self.resume = point;
        self.resume_saved_at = Some(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::backend::live::test_support::{Fixture, device, playing};
    use crate::test_data::track;

    fn point(position_ms: u64) -> ResumePoint {
        ResumePoint {
            uri: "spotify:track:a".into(),
            position_ms,
        }
    }

    #[tokio::test]
    async fn the_position_of_the_music_here_is_saved_for_the_next_start() {
        let mut fixture = Fixture::new();
        fixture.play_here(track("a", "Bohemian Rhapsody"), 61_000);
        fixture.backend.playback.is_playing = false;
        fixture.backend.remember_position(Instant::now());
        assert_eq!(fixture.backend.resume, Some(point(61_000)));
    }

    #[tokio::test]
    async fn music_on_a_different_device_forgets_the_saved_position() {
        let mut fixture = Fixture::new();
        fixture.backend.store_resume(Some(point(61_000)));
        let on_phone = playing(track("b", "Under Pressure"), 0, Some(device("phone")));
        fixture.backend.playback = on_phone;
        fixture.backend.remember_position(Instant::now());
        assert_eq!(fixture.backend.resume, None);
    }

    #[tokio::test]
    async fn nothing_is_saved_before_the_saved_position_comes_back() {
        let mut fixture = Fixture::new();
        fixture.play_here(track("a", "Bohemian Rhapsody"), 5_000);
        fixture.backend.resume_pending =
            Some((point(61_000), Instant::now() + Duration::from_secs(10)));
        fixture.backend.remember_position(Instant::now());
        assert_eq!(fixture.backend.resume, None);
    }

    #[tokio::test]
    async fn a_saved_position_expires_if_the_music_does_not_come_here() {
        let mut fixture = Fixture::logged_in("");
        fixture.backend.resume_pending = Some((point(61_000), Instant::now()));
        fixture.backend.go_back_to_saved_position().await;
        assert_eq!(fixture.backend.resume_pending, None);
    }

    #[tokio::test]
    async fn a_position_near_the_saved_position_needs_no_seek() {
        let mut fixture = Fixture::logged_in("");
        fixture.play_here(track("a", "Bohemian Rhapsody"), 60_500);
        fixture.backend.playback.is_playing = false;
        fixture.backend.resume_pending =
            Some((point(61_000), Instant::now() + Duration::from_secs(10)));
        fixture.backend.go_back_to_saved_position().await;
        assert_eq!(fixture.backend.resume_pending, None);
        assert!(fixture.backend.expectation.is_none());
    }
}
