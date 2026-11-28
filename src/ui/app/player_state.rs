//! What plays and where, as the UI knows it. Controls show their result immediately.

use std::time::Instant;

use crate::backend::{Command, WebPlayerStatus};
use crate::model::{Device, PlaybackSnapshot};

pub struct PlayerState {
    pub playback: PlaybackSnapshot,
    /// The different device where the music plays, while it is not in this app.
    pub elsewhere: Option<Device>,
    pub devices: Vec<Device>,
    pub web_player: WebPlayerStatus,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            playback: PlaybackSnapshot::idle(),
            elsewhere: None,
            devices: Vec::new(),
            web_player: WebPlayerStatus::Off,
        }
    }
}

impl PlayerState {
    pub fn has_track(&self) -> bool {
        self.playback.track.is_some()
    }

    /// The volume, if the user can change it from here.
    pub fn volume(&self) -> Option<u8> {
        self.playback
            .device
            .as_ref()
            .filter(|device| device.supports_volume)
            .and_then(|device| device.volume_percent)
    }

    /// The command of «Play here» while the music plays on a different device. It brings the
    /// music to this app's player (or first asks for its permission). Nothing if this app cannot
    /// play.
    pub fn play_here(&self) -> Option<Command> {
        match self.web_player {
            WebPlayerStatus::Unavailable(_) | WebPlayerStatus::Failed(_) => None,
            WebPlayerStatus::NeedsReauth => Some(Command::ReauthorizeWebPlayer),
            WebPlayerStatus::Off | WebPlayerStatus::Starting | WebPlayerStatus::Ready { .. } => {
                Some(Command::StartWebPlayer)
            }
        }
    }

    /// The user pauses or resumes.
    pub fn on_playing(&mut self, playing: bool) {
        if !self.has_track() {
            return;
        }
        let now = Instant::now();
        self.playback.progress_ms = self.playback.progress_at(now);
        self.playback.measured_at = now;
        self.playback.is_playing = playing;
    }

    /// The user goes to `position_ms` of the track.
    pub fn on_seek(&mut self, position_ms: u64) {
        if self.has_track() {
            self.playback.progress_ms = position_ms;
            self.playback.measured_at = Instant::now();
        }
    }

    /// The user changes the volume.
    pub fn on_volume(&mut self, percent: u8) {
        if let Some(device) = &mut self.playback.device {
            device.volume_percent = Some(percent);
        }
    }

    /// The user empties the queue, which stops the music.
    pub fn on_clear(&mut self) {
        self.playback.track = None;
        self.playback.is_playing = false;
        self.playback.progress_ms = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_data::{device, track};

    fn paused_at(progress_ms: u64) -> PlayerState {
        PlayerState {
            playback: PlaybackSnapshot {
                track: Some(track("1", "Innuendo")),
                progress_ms,
                device: Some(device()),
                ..PlaybackSnapshot::idle()
            },
            ..PlayerState::default()
        }
    }

    #[test]
    fn a_pause_keeps_the_position() {
        let mut player = paused_at(30_000);
        player.on_playing(true);
        assert!(player.playback.is_playing);
        player.on_playing(false);
        assert!(!player.playback.is_playing);
        assert!(player.playback.progress_ms >= 30_000);
    }

    #[test]
    fn without_a_track_there_is_nothing_to_play_or_seek() {
        let mut player = PlayerState::default();
        player.on_playing(true);
        player.on_seek(5_000);
        assert!(!player.playback.is_playing);
        assert_eq!(player.playback.progress_ms, 0);
    }

    #[test]
    fn a_seek_and_a_clear_show_immediately() {
        let mut player = paused_at(0);
        player.on_seek(5_000);
        assert_eq!(player.playback.progress_ms, 5_000);
        player.on_clear();
        assert!(!player.has_track());
        assert_eq!(player.playback.progress_ms, 0);
    }

    #[test]
    fn a_device_that_refuses_volume_changes_has_no_volume() {
        let mut player = paused_at(0);
        player.on_volume(80);
        assert_eq!(player.volume(), Some(80));
        player.playback.device = Some(Device {
            supports_volume: false,
            ..device()
        });
        assert_eq!(player.volume(), None);
    }

    #[test]
    fn play_here_first_asks_for_a_missing_permission() {
        let play_here = |web_player| {
            PlayerState {
                web_player,
                ..PlayerState::default()
            }
            .play_here()
        };
        assert_eq!(
            play_here(WebPlayerStatus::Off),
            Some(Command::StartWebPlayer)
        );
        assert_eq!(
            play_here(WebPlayerStatus::NeedsReauth),
            Some(Command::ReauthorizeWebPlayer)
        );
        let failed = WebPlayerStatus::Failed("no connection".into());
        assert_eq!(play_here(failed), None);
    }
}
