//! The devices: the device list and the transfer of the music. After a transfer, the UI shows the
//! new device before Spotify does.

use std::future::Future;
use std::time::{Duration, Instant};

use super::LiveBackend;
use crate::backend::protocol::{Event, WebPlayerStatus};
use crate::model::{Device, PlaybackSnapshot};
use crate::spotify::ApiError;

/// The number of times the backend sends again a request to a new device, while Spotify does not
/// know the device yet.
pub(super) const NEW_DEVICE_RETRIES: u32 = 12;

impl LiveBackend {
    /// Immediately after a transfer, Spotify can still show the previous device. The UI shows the
    /// new device until Spotify also shows it.
    pub(super) fn hold_device(&mut self, state: &mut PlaybackSnapshot, now: Instant) {
        let Some((target, until)) = &self.moved_to else {
            return;
        };
        match &mut state.device {
            Some(device) if device.id == target.id => self.moved_to = None,
            Some(device) if now < *until => *device = target.clone(),
            Some(_) => self.moved_to = None,
            None => {}
        }
    }

    /// The device list, with only the new device of the music marked as active. Spotify can still
    /// show the previous device.
    fn mark_moved_to(&self, devices: &mut [Device]) {
        let Some((target, until)) = &self.moved_to else {
            return;
        };
        if Instant::now() < *until && devices.iter().any(|d| d.id == target.id) {
            for device in devices {
                device.is_active = device.id == target.id;
            }
        }
    }

    /// After a transfer, the backend reads the device list only if the picker shows it. If not,
    /// it reads the list when the picker opens.
    pub(super) async fn refresh_shown_devices(&mut self) {
        if self
            .devices_shown_until
            .is_some_and(|until| Instant::now() < until)
        {
            self.refresh_devices().await;
        }
    }

    pub(super) async fn refresh_devices(&mut self) -> Vec<Device> {
        let Some(api) = self.api.clone() else {
            return Vec::new();
        };
        match api.devices().await {
            Ok(mut devices) => {
                self.mark_moved_to(&mut devices);
                self.devices.clone_from(&devices);
                self.sink.send(Event::Devices(devices.clone()));
                devices
            }
            Err(error) => {
                log::warn!("Could not load devices: {error}");
                Vec::new()
            }
        }
    }

    /// A device for the music when no device is active: this app if it is ready, or else the best
    /// device that Spotify lists.
    pub(super) async fn fallback_device(&mut self) -> Option<(String, String)> {
        if let WebPlayerStatus::Ready { device_id } = &self.web_status {
            return Some((device_id.clone(), "this app".to_owned()));
        }
        let devices = self.refresh_devices().await;
        preferred_device(&devices).map(|device| (device.id.clone(), device.name.clone()))
    }

    pub(super) async fn transfer(&mut self, device_id: String, play: bool) {
        let Some(api) = self.api.clone() else {
            return;
        };
        let to_web_player = matches!(&self.web_status, WebPlayerStatus::Ready { device_id: id } if *id == device_id);
        let retries = if to_web_player { NEW_DEVICE_RETRIES } else { 0 };
        let transferred =
            retry_while_device_is_new(retries, self.config.timings.new_device_retry_every, || {
                api.transfer_playback(&device_id, play)
            })
            .await;
        if let Err(error) = transferred {
            self.report(error);
            return;
        }
        let target = self.show_moved_to(&device_id, to_web_player);
        self.refresh_shown_devices().await;
        if to_web_player {
            // The page tells when the music plays here. Then the backend reads the queue.
            self.start_moving_here();
        } else if let Some(target) = target {
            self.go_elsewhere(target);
        } else {
            // Melodia does not know the device: Spotify tells its name.
            self.where_check = true;
            self.fetch_state_at(Instant::now() + self.config.timings.state_after_command);
        }
    }

    /// Spotify accepted the move of the music to `device_id`. The UI shows it as the active device
    /// immediately, and the backend does not ask Spotify again. Returns that device, if known.
    fn show_moved_to(&mut self, device_id: &str, to_web_player: bool) -> Option<Device> {
        let known = self.devices.iter().find(|d| d.id == device_id).cloned();
        let mut target = known.or_else(|| self.web_device().filter(|_| to_web_player))?;
        target.is_active = true;
        self.moved_to = Some((
            target.clone(),
            Instant::now() + self.config.timings.transfer_hold,
        ));
        let mut devices = std::mem::take(&mut self.devices);
        self.mark_moved_to(&mut devices);
        self.devices = devices;
        self.sink.send(Event::Devices(self.devices.clone()));
        if to_web_player && self.elsewhere.is_none() {
            let mut state = self.playback.clone();
            state.device = Some(target.clone());
            self.hold_volume(&mut state, Instant::now());
            self.playback = state;
            self.sink.send(Event::Playback(self.playback.clone()));
        }
        Some(target)
    }
}

/// The Web API can need a moment to know a new device. While Spotify does not find it, the
/// function sends `request` again after `every`, up to `retries` times.
pub(super) async fn retry_while_device_is_new<F, Fut>(
    retries: u32,
    every: Duration,
    mut request: F,
) -> Result<(), ApiError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<(), ApiError>>,
{
    let mut attempts = 0;
    loop {
        match request().await {
            Err(ApiError::NoActiveDevice | ApiError::Status { status: 404, .. })
                if attempts < retries =>
            {
                attempts += 1;
                tokio::time::sleep(every).await;
            }
            result => return result,
        }
    }
}

/// The active device, or else a computer (probably this one), or else any device.
fn preferred_device(devices: &[Device]) -> Option<&Device> {
    devices
        .iter()
        .find(|device| device.is_active)
        .or_else(|| {
            devices
                .iter()
                .find(|device| device.kind.eq_ignore_ascii_case("computer"))
        })
        .or_else(|| devices.first())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::live::test_support::Fixture;

    fn device(id: &str, kind: &str, is_active: bool) -> Device {
        Device {
            id: id.into(),
            name: id.to_uppercase(),
            kind: kind.into(),
            is_active,
            volume_percent: None,
            supports_volume: true,
        }
    }

    #[test]
    fn an_active_device_is_preferred_then_a_computer() {
        let devices = [
            device("phone", "Smartphone", false),
            device("pc", "Computer", false),
            device("speaker", "Speaker", true),
        ];
        assert_eq!(preferred_device(&devices).unwrap().id, "speaker");
        assert_eq!(preferred_device(&devices[..2]).unwrap().id, "pc");
        assert_eq!(preferred_device(&devices[..1]).unwrap().id, "phone");
        assert!(preferred_device(&[]).is_none());
    }

    #[tokio::test]
    async fn a_request_to_a_new_device_is_sent_again_while_spotify_does_not_know_it() {
        let mut calls = 0;
        let result = retry_while_device_is_new(3, Duration::ZERO, || {
            calls += 1;
            let known = calls == 3;
            async move {
                if known {
                    Ok(())
                } else {
                    Err(ApiError::NoActiveDevice)
                }
            }
        })
        .await;
        assert_eq!(result, Ok(()));
        assert_eq!(calls, 3);
    }

    #[tokio::test]
    async fn the_retries_stop_at_their_limit_and_at_any_other_error() {
        let mut calls = 0;
        let not_found = || ApiError::Status {
            status: 404,
            message: "Device not found".into(),
            reason: None,
        };
        let result = retry_while_device_is_new(2, Duration::ZERO, || {
            calls += 1;
            async { Err(not_found()) }
        })
        .await;
        assert_eq!(result, Err(not_found()));
        assert_eq!(calls, 3);

        let mut calls = 0;
        let result = retry_while_device_is_new(2, Duration::ZERO, || {
            calls += 1;
            async { Err(ApiError::PremiumRequired) }
        })
        .await;
        assert_eq!(result, Err(ApiError::PremiumRequired));
        assert_eq!(calls, 1);
    }

    #[tokio::test]
    async fn the_new_device_shows_until_spotify_also_shows_it() {
        let mut fixture = Fixture::new();
        let phone = device("phone", "Smartphone", true);
        let now = Instant::now();
        fixture.backend.moved_to = Some((phone.clone(), now + Duration::from_secs(5)));
        let mut state = PlaybackSnapshot {
            device: Some(device("pc", "Computer", true)),
            ..PlaybackSnapshot::idle()
        };
        fixture.backend.hold_device(&mut state, now);
        assert_eq!(state.device.as_ref(), Some(&phone));

        let mut state = PlaybackSnapshot {
            device: Some(phone),
            ..PlaybackSnapshot::idle()
        };
        fixture.backend.hold_device(&mut state, now);
        assert_eq!(fixture.backend.moved_to, None);
    }

    #[tokio::test]
    async fn only_the_new_device_of_the_music_shows_as_active() {
        let mut fixture = Fixture::new();
        let until = Instant::now() + Duration::from_secs(5);
        fixture.backend.moved_to = Some((device("phone", "Smartphone", true), until));
        let mut devices = [
            device("pc", "Computer", true),
            device("phone", "Smartphone", false),
        ];
        fixture.backend.mark_moved_to(&mut devices);
        assert_eq!(devices.map(|d| d.is_active), [false, true]);
    }
}
