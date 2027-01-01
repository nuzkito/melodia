//! The demo's devices: this computer, «Play in this app» and a phone. On the phone, the music plays
//! as on a different Spotify device.

use std::time::Instant;

use super::{Away, Demo};
use crate::backend::protocol::{Event, WebPlayerStatus};
use crate::model::Device;

pub(super) const LOCAL_DEVICE: &str = "demo-device";
pub(super) const WEB_PLAYER_DEVICE: &str = "demo-web-player";
/// A different device of the account: music sent there plays on that device.
pub(super) const PHONE_DEVICE: &str = "demo-phone";

impl Demo {
    /// The user played something here: the music comes to this app, from the start.
    pub(super) fn leave_phone(&mut self) {
        self.away = None;
        self.active_device = self.here_device();
        self.sink.send(Event::PlayingElsewhere(None));
        self.emit_devices();
    }

    pub(super) fn transfer_playback(&mut self, device_id: &str) {
        match self.devices().into_iter().find(|d| d.id == device_id) {
            Some(device) if device.id == PHONE_DEVICE => self.go_to_phone(),
            Some(device) if device.id == WEB_PLAYER_DEVICE => self.play_on(WEB_PLAYER_DEVICE),
            Some(_) => self.play_on(LOCAL_DEVICE),
            None => {}
        }
    }

    pub(super) async fn start_web_player(&mut self) {
        if !self.web_player_started {
            self.sink.send(Event::WebPlayer(WebPlayerStatus::Starting));
            tokio::time::sleep(self.timings.demo_web_player).await;
            self.web_player_started = true;
            self.sink.send(Event::WebPlayer(WebPlayerStatus::Ready {
                device_id: WEB_PLAYER_DEVICE.into(),
            }));
        }
        self.play_on(WEB_PLAYER_DEVICE);
    }

    fn play_on(&mut self, device: &'static str) {
        self.active_device = device;
        self.come_back();
        self.emit_devices();
        self.emit_playback();
    }

    /// The device that is this app: its web player after it starts, or else the demo's own
    /// device.
    pub(super) fn here_device(&self) -> &'static str {
        if self.web_player_started {
            WEB_PLAYER_DEVICE
        } else {
            LOCAL_DEVICE
        }
    }

    /// The music goes to the phone. The demo clears the app's queue and hides the player, as the
    /// live backend does.
    pub(super) fn go_to_phone(&mut self) {
        if self.away.is_none() {
            self.away = Some(Away {
                current: self.current.take(),
                next: std::mem::take(&mut self.next),
                progress_ms: self.progress_ms,
            });
        }
        self.active_device = PHONE_DEVICE;
        self.history.clear();
        self.is_playing = false;
        self.progress_ms = 0;
        self.next_locked = false;
        let phone = self.devices().into_iter().find(|d| d.id == PHONE_DEVICE);
        self.sink.send(Event::PlayingElsewhere(phone));
        self.emit_devices();
        self.emit_all();
    }

    /// The music comes back from the phone (if it was there). It plays what the phone played, and
    /// the demo reads its queue again.
    pub(super) fn come_back(&mut self) {
        let Some(away) = self.away.take() else {
            return;
        };
        let now = Instant::now();
        self.history.clear();
        self.history.observe(away.current.as_ref(), now);
        self.is_playing = away.current.is_some();
        self.current = away.current;
        self.next = away.next;
        self.progress_ms = away.progress_ms;
        self.clock = now;
        self.sink.send(Event::PlayingElsewhere(None));
        self.emit_all();
    }

    pub(super) fn devices(&self) -> Vec<Device> {
        let device = |id: &str, name: &str| Device {
            id: id.into(),
            name: name.into(),
            kind: "Computer".into(),
            is_active: self.active_device == id,
            volume_percent: Some(self.volume),
            supports_volume: true,
        };
        let mut devices = vec![device(LOCAL_DEVICE, "This computer")];
        if self.web_player_started {
            devices.push(device(WEB_PLAYER_DEVICE, crate::webplayer::DEVICE_NAME));
        }
        devices.push(Device {
            kind: "Smartphone".into(),
            ..device(PHONE_DEVICE, "Nuria's phone")
        });
        devices
    }

    pub(super) fn emit_devices(&self) {
        self.sink.send(Event::Devices(self.devices()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::demo::test_support::Fixture;

    fn ids(fixture: &Fixture) -> Vec<String> {
        fixture.demo.devices().into_iter().map(|d| d.id).collect()
    }

    #[test]
    fn the_phone_keeps_what_plays_and_gives_it_back() {
        let mut fixture = Fixture::logged_in();
        fixture.demo.go_to_phone();
        assert_eq!(fixture.current(), None);
        assert_eq!(fixture.demo.active_device, PHONE_DEVICE);
        let on_phone = fixture.events().into_iter().any(|event| {
            matches!(event, Event::PlayingElsewhere(Some(device)) if device.id == PHONE_DEVICE)
        });
        assert!(on_phone);

        fixture.demo.come_back();
        assert_eq!(fixture.current(), Some("Harbor Song"));
        assert_eq!(fixture.next()[0], "Rust");
        assert!(fixture.events().contains(&Event::PlayingElsewhere(None)));
    }

    #[test]
    fn this_app_is_a_device_only_after_its_player_starts() {
        let mut fixture = Fixture::logged_in();
        assert_eq!(ids(&fixture), [LOCAL_DEVICE, PHONE_DEVICE]);
        assert_eq!(fixture.demo.here_device(), LOCAL_DEVICE);
        fixture.demo.web_player_started = true;
        assert_eq!(
            ids(&fixture),
            [LOCAL_DEVICE, WEB_PLAYER_DEVICE, PHONE_DEVICE]
        );
        assert_eq!(fixture.demo.here_device(), WEB_PLAYER_DEVICE);
    }

    #[test]
    fn the_player_shows_no_device_while_the_music_is_on_the_phone() {
        let mut fixture = Fixture::logged_in();
        fixture.demo.go_to_phone();
        let _ = fixture.events();
        fixture.demo.emit_playback();
        let [Event::Playback(snapshot)] = &fixture.events()[..] else {
            panic!("the demo sends what plays");
        };
        assert_eq!(snapshot.device, None);
    }
}
