//! The volume: the value that the UI shows, and the task that sends it to Spotify and saves it.

use std::path::PathBuf;
use std::time::Instant;

use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::LiveBackend;
use crate::backend::protocol::{Event, EventSink, ToastKind};
use crate::config;
use crate::model::PlaybackSnapshot;
use crate::spotify::{ApiError, SpotifyClient};
use crate::webplayer::HostRequest;

impl LiveBackend {
    /// While a new volume goes to Spotify, its answers can still report the old volume. Keep the
    /// new value on the screen for a moment.
    pub(super) fn hold_volume(&mut self, state: &mut PlaybackSnapshot, now: Instant) {
        if self.web_open
            && self.is_web_player(state.device.as_ref())
            && let (Some(percent), Some(device)) = (self.volume, &mut state.device)
        {
            // Only Melodia sets the page's volume, and the SDK applies it. Spotify can know it
            // late, or never report it.
            device.volume_percent = Some(percent);
            self.volume_hold = None;
            return;
        }
        let Some((percent, until)) = self.volume_hold else {
            return;
        };
        let reported = state.device.as_ref().and_then(|d| d.volume_percent);
        if now < until && reported != Some(percent) {
            if let Some(device) = &mut state.device {
                device.volume_percent = Some(percent);
            }
        } else {
            self.volume_hold = None;
        }
    }

    pub(super) fn set_volume(&mut self, percent: u8) {
        if self.api.is_none() {
            return;
        }
        let percent = percent.min(100);
        self.volume = Some(percent);
        self.volume_hold = Some((percent, Instant::now() + self.config.timings.volume_hold));
        if let Some(device) = &mut self.playback.device {
            device.volume_percent = Some(percent);
        }
        self.sink.send(Event::Playback(self.playback.clone()));
        // The SDK changes the volume on the page. There is no request, so a drag of the slider
        // never uses the Web API's quota. Without the page, the volume goes to Spotify, but never
        // to the music of a different device.
        let on_page = self.web_open
            && self
                .config
                .web_player
                .as_ref()
                .is_some_and(|host| host.send(HostRequest::Volume(percent)));
        self.volume_tx.send_replace(Some(VolumeChange {
            percent,
            to_spotify: !on_page && self.elsewhere.is_none(),
        }));
    }
}

/// A volume that the user selected, for the volume task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct VolumeChange {
    percent: u8,
    /// `false` when the player page already applied it (the music plays here). The task only
    /// saves it.
    to_spotify: bool,
}

/// Sends volume changes one at a time. While a request goes to Spotify, newer values replace the
/// value that waits. Thus a drag of the slider does not make a large number of requests. The task
/// saves each volume that gets to Spotify (or to the player page) in `config_dir`, for the next
/// time the app opens.
pub(super) fn spawn_volume_task(
    api: SpotifyClient,
    sink: EventSink,
    mut wanted: watch::Receiver<Option<VolumeChange>>,
    config_dir: PathBuf,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        while wanted.changed().await.is_ok() {
            let Some(VolumeChange {
                percent,
                to_spotify,
            }) = *wanted.borrow_and_update()
            else {
                continue;
            };
            let sent = if to_spotify {
                api.set_volume(percent).await
            } else {
                Ok(())
            };
            match sent {
                Ok(()) => {
                    let dir = config_dir.clone();
                    let saved =
                        tokio::task::spawn_blocking(move || config::save_volume(&dir, percent))
                            .await;
                    if let Ok(Err(error)) = saved {
                        log::warn!("Could not save the volume: {error}");
                    }
                }
                Err(error) => {
                    log::warn!("Could not set the volume: {error}");
                    let message = match &error {
                        ApiError::Status {
                            reason: Some(reason),
                            ..
                        } if reason == "VOLUME_CONTROL_DISALLOW" => {
                            "This device doesn't allow changing the volume from here.".to_owned()
                        }
                        error => error.user_message(),
                    };
                    sink.toast(ToastKind::Error, message);
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::backend::live::test_support::{Fixture, NO_SERVER, client, device, playing};
    use crate::config::AppConfig;
    use crate::test_data::track;

    #[tokio::test]
    async fn the_new_volume_shows_until_spotify_reports_it() {
        let mut fixture = Fixture::new();
        let now = Instant::now();
        fixture.backend.volume_hold = Some((40, now + Duration::from_secs(5)));
        let song = track("a", "Bohemian Rhapsody");
        let mut state = playing(song.clone(), 0, Some(device("pc")));
        fixture.backend.hold_volume(&mut state, now);
        assert_eq!(state.device.unwrap().volume_percent, Some(40));

        let mut reported = device("pc");
        reported.volume_percent = Some(40);
        let mut state = playing(song, 0, Some(reported));
        fixture.backend.hold_volume(&mut state, now);
        assert_eq!(fixture.backend.volume_hold, None);
    }

    #[tokio::test]
    async fn this_app_shows_the_volume_that_the_user_set() {
        let mut fixture = Fixture::new();
        fixture.play_here(track("a", "Bohemian Rhapsody"), 0);
        fixture.backend.volume = Some(55);
        let mut state = fixture.backend.playback.clone();
        fixture.backend.hold_volume(&mut state, Instant::now());
        assert_eq!(state.device.unwrap().volume_percent, Some(55));
    }

    #[tokio::test]
    async fn a_volume_without_a_session_changes_nothing() {
        let mut fixture = Fixture::new();
        fixture.backend.set_volume(40);
        assert_eq!(fixture.backend.volume, None);
        assert!(fixture.events().is_empty());
    }

    #[tokio::test]
    async fn a_volume_goes_to_spotify_only_for_the_music_on_this_computer() {
        let mut fixture = Fixture::logged_in("");
        fixture.backend.set_volume(150);
        assert_eq!(fixture.backend.volume, Some(100));
        assert_eq!(
            *fixture.backend.volume_tx.borrow(),
            Some(VolumeChange {
                percent: 100,
                to_spotify: true
            })
        );
        fixture.backend.elsewhere = Some(device("phone"));
        fixture.backend.set_volume(30);
        assert_eq!(
            *fixture.backend.volume_tx.borrow(),
            Some(VolumeChange {
                percent: 30,
                to_spotify: false
            })
        );
    }

    #[tokio::test]
    async fn a_volume_that_the_page_applied_is_only_saved() {
        let fixture = Fixture::new();
        let (wanted_tx, wanted) = watch::channel(None);
        let dir = fixture.config_dir().to_owned();
        let task = spawn_volume_task(
            client(NO_SERVER, ""),
            fixture.backend.sink.clone(),
            wanted,
            dir.clone(),
        );
        wanted_tx.send_replace(Some(VolumeChange {
            percent: 35,
            to_spotify: false,
        }));
        drop(wanted_tx);
        task.await.unwrap();
        let config_dir = dir.to_str().unwrap().to_owned();
        let config = AppConfig::from_env(
            |key| (key == "MELODIA_CONFIG_DIR").then(|| config_dir.clone()),
            &[],
        );
        assert_eq!(config.volume, Some(35));
        // A request to Spotify would fail, and show a notice.
        assert!(fixture.toasts().is_empty());
    }
}
