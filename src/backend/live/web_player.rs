//! «Play in this app»: the start and stop of the player page, and its messages. It also controls
//! the music through the page. `docs/webplayer.md` tells how the page works.

use std::time::{Duration, Instant};

use super::LiveBackend;
use super::devices::{NEW_DEVICE_RETRIES, retry_while_device_is_new};
use super::player::{Request, send_request};
use super::session::has_streaming_scope;
use crate::backend::protocol::{Event, ToastKind, WebPlayerStatus};
use crate::model::{Device, PlaybackSnapshot, Track};
use crate::spotify::models::parse_item;
use crate::webplayer::{DEVICE_NAME, FromPage, HostRequest, PageControl, PageState, PlayerEvent};

/// The maximum time for the web player to become a Spotify device.
const WEB_PLAYER_TIMEOUT: Duration = Duration::from_secs(40);

impl LiveBackend {
    /// Runs on the web player a play request that waited for it.
    async fn play_on_web_player(&mut self, device_id: &str, request: &Request) {
        let Some(api) = self.api.clone() else {
            return;
        };
        let played = retry_while_device_is_new(
            NEW_DEVICE_RETRIES,
            self.config.timings.new_device_retry_every,
            || send_request(&api, request, Some(device_id)),
        )
        .await;
        if let Err(error) = played {
            self.report(error);
            self.fetch_state_at(Instant::now() + self.config.timings.state_after_command);
        } else {
            self.start_moving_here();
        }
    }

    /// Makes the web player the active device, but does not start the music. The backend does
    /// this when the app opens, so it fails silently. If there is no previous playback, there is
    /// nothing to take, and the backend uses the web player when something plays.
    async fn adopt_quietly(&mut self, device_id: &str) {
        let Some(api) = self.api.clone() else {
            return;
        };
        // Restore the saved position only if the last music was in this app. For any other
        // device, Spotify knows the position.
        let last_here = self
            .playback
            .device
            .as_ref()
            .is_none_or(|device| device.name == DEVICE_NAME);
        let restore = self.resume.clone().filter(|_| last_here);
        match retry_while_device_is_new(
            NEW_DEVICE_RETRIES,
            self.config.timings.new_device_retry_every,
            || api.transfer_playback(device_id, false),
        )
        .await
        {
            Ok(()) => {
                log::info!("This app is the Spotify device now (paused)");
                self.start_moving_here();
                self.resume_pending = restore
                    .map(|point| (point, Instant::now() + self.config.timings.resume_window));
                self.refresh_shown_devices().await;
            }
            Err(error) => log::info!("This app could not take over the playback: {error}"),
        }
    }

    pub(super) fn is_web_player(&self, device: Option<&Device>) -> bool {
        matches!(
            (&self.web_status, device),
            (WebPlayerStatus::Ready { device_id }, Some(device)) if device.id == *device_id
        )
    }

    fn set_web_status(&mut self, status: WebPlayerStatus) {
        if self.web_status != status {
            self.web_status = status.clone();
            self.sink.send(Event::WebPlayer(status));
        }
    }

    /// Closes the player page and ignores its remaining messages.
    fn kill_web_player(&mut self) {
        if std::mem::take(&mut self.web_open)
            && let Some(host) = &self.config.web_player
        {
            host.send(HostRequest::Stop);
        }
        self.web_generation += 1;
        self.web_started_at = None;
        self.web_quiet = false;
        self.web_pending = None;
        self.moving_here_until = None;
        self.page_next = None;
    }

    pub(super) fn stop_web_player(&mut self) {
        self.kill_web_player();
        self.set_web_status(WebPlayerStatus::Off);
    }

    fn fail_web_player(&mut self, message: String) {
        log::warn!("Web player failed: {message}");
        self.drop_pending_play();
        self.kill_web_player();
        self.set_web_status(WebPlayerStatus::Failed(message));
    }

    /// Cancels a play request that waits for the web player.
    fn drop_pending_play(&mut self) {
        if self.web_pending.take().is_some() {
            self.sink.toast(
                ToastKind::Error,
                "This app's player couldn't start. Choose another device.",
            );
        }
    }

    pub(super) async fn start_web_player(&mut self) {
        let Some(api) = self.api.clone() else {
            return;
        };
        match self.web_status.clone() {
            WebPlayerStatus::Starting => return,
            // The web player is already connected: only move the music here.
            WebPlayerStatus::Ready { device_id } if self.web_open => {
                let play = self.playback.track.is_some() || self.elsewhere.is_some();
                self.transfer(device_id, play).await;
                return;
            }
            _ => {}
        }
        let Some(host) = self.config.web_player.clone() else {
            self.set_web_status(WebPlayerStatus::Unavailable(
                "Only available on Windows.".into(),
            ));
            return;
        };
        if !has_streaming_scope(&api.tokens().session().await.scope) {
            self.set_web_status(WebPlayerStatus::NeedsReauth);
            return;
        }

        self.web_generation += 1;
        let start = HostRequest::Start {
            generation: self.web_generation,
            // The SDK starts at the volume that the user set last time.
            volume: self.volume,
            events: self.web_tx.clone(),
        };
        if host.send(start) {
            log::info!("Web player starting");
            self.web_open = true;
            self.web_started_at = Some(Instant::now());
            self.web_last_error = None;
            self.set_web_status(WebPlayerStatus::Starting);
        } else {
            self.set_web_status(WebPlayerStatus::Failed(
                "Could not start the web player: the app window isn't responding.".into(),
            ));
        }
    }

    pub(super) async fn on_web_player_event(&mut self, generation: u64, event: PlayerEvent) {
        if generation != self.web_generation {
            return;
        }
        match event {
            PlayerEvent::Closed => {
                let was_here = self.page_reports_playback();
                self.web_open = false;
                self.page_next = None;
                self.web_started_at = None;
                self.web_quiet = false;
                self.moving_here_until = None;
                self.drop_pending_play();
                if was_here {
                    // The page does not report the music now: Spotify tells the remaining state.
                    self.fetch_state_at(Instant::now());
                }
                if matches!(
                    self.web_status,
                    WebPlayerStatus::Starting | WebPlayerStatus::Ready { .. }
                ) {
                    let message = self
                        .web_last_error
                        .take()
                        .unwrap_or_else(|| "The web player closed unexpectedly.".to_owned());
                    self.set_web_status(WebPlayerStatus::Failed(message));
                }
            }
            PlayerEvent::Message(message) => self.on_web_player_message(message).await,
        }
    }

    async fn on_web_player_message(&mut self, message: FromPage) {
        match message {
            FromPage::Log { message } => log::info!("[web player] {message}"),
            FromPage::NeedToken => self.send_web_player_token().await,
            FromPage::Ready { device_id } => {
                log::info!("Web player ready as Spotify device {device_id}");
                self.web_started_at = None;
                self.set_web_status(WebPlayerStatus::Ready {
                    device_id: device_id.clone(),
                });
                // Spotify possibly does not know the new device yet. The backend sends the
                // requests below again while Spotify tells this (`retry_while_device_is_new`).
                let quiet = std::mem::take(&mut self.web_quiet);
                if let Some(request) = self.web_pending.take() {
                    // A user pushed play while the web player started.
                    self.play_on_web_player(&device_id, &request).await;
                } else if quiet {
                    // The page opened (or connected again) with nothing playing. This app
                    // becomes the device, paused, if no music plays here or on a different device.
                    if !self.playback.is_playing && self.elsewhere.is_none() {
                        self.adopt_quietly(&device_id).await;
                    }
                } else {
                    // The user chose this: the music comes here.
                    let play = self.playback.track.is_some() || self.elsewhere.is_some();
                    self.transfer(device_id, play).await;
                }
            }
            FromPage::NotReady { device_id } => {
                log::warn!("Web player device {device_id} went offline; the SDK reconnects");
                self.web_started_at = Some(Instant::now());
                // When it connects again, it must not take the music from a different device.
                self.web_quiet = true;
                self.set_web_status(WebPlayerStatus::Starting);
            }
            FromPage::State(report) => self.on_page_state(report).await,
            FromPage::ControlFailed {
                action,
                position,
                message,
            } => {
                log::warn!("[web player] could not {action}: {message}");
                if let Some(control) = PageControl::parse(&action, position) {
                    self.control_through_api(control).await;
                }
            }
            // The music went to a different device: only Spotify knows which.
            FromPage::Inactive => self.music_not_here(),
            FromPage::Error { kind, message } => self.on_web_player_error(&kind, message),
            // Only the window waits for it, to close.
            FromPage::ReadyToClose => {}
        }
    }

    /// What the SDK reports. The backend uses only reports of music that plays here, as if
    /// Spotify told them. A report that the music plays on a different device makes Melodia ask
    /// Spotify where (`music_not_here`).
    async fn on_page_state(&mut self, report: PageState) {
        let now = Instant::now();
        let report_here = report.here == Some(true);
        match report.here {
            Some(true) => self.come_back_here(),
            Some(false) => {
                self.music_not_here();
                return;
            }
            // The page could not tell. Trust it only about music that is already here.
            None if !self.page_reports_playback() => return,
            None => {}
        }
        let PageState {
            paused,
            position,
            track_uri,
            shuffle,
            track: described,
            linked_from,
            next_uris,
            here: _,
        } = report;
        let known = track_uri
            .iter()
            .chain(&linked_from)
            .find_map(|uri| self.known_track(uri));
        // For a track that Melodia does not know, use the description from the SDK.
        let track = known.or_else(|| {
            described
                .and_then(parse_item)
                .filter(|track| track_uri.as_deref() == Some(track.uri.as_str()))
        });
        self.page_next = track
            .as_ref()
            .zip(next_uris)
            .map(|(track, next)| (track.uri.clone(), next));
        let (Some(api), Some(track), Some(device)) = (self.api.clone(), track, self.web_device())
        else {
            if report_here {
                // Spotify can still show the previous device of the music.
                self.moving_here_until = Some(now + self.config.timings.moving_here_window);
            }
            self.fetch_state_at(now + self.config.timings.state_after_page_report);
            return;
        };
        if report_here && self.moving_here_until.take().is_some() {
            log::info!("The web player says the music arrived here");
        }
        let state = PlaybackSnapshot {
            track: Some(track),
            is_playing: !paused,
            progress_ms: position,
            measured_at: now,
            device: Some(device),
            shuffle: shuffle.unwrap_or(self.playback.shuffle),
        };
        let before = self.playback.track.clone();
        self.take_in(&api, state).await;
        if self.expectation.is_none() {
            // The page confirmed the last command and where the music plays: Spotify does not
            // have to.
            self.state_fetch_at = None;
            self.startup_fetch = false;
            self.where_check = false;
        }
        self.follow_queue_from_page(before);
        self.read_queue_if_stale(&api).await;
    }

    /// While the music plays here, the SDK does `request` on the page, with no Web API request
    /// (the page confirms it with its report). Returns true if the page did it.
    pub(super) fn control_on_page(&self, request: &Request) -> bool {
        let control = match request {
            Request::Resume => PageControl::Resume,
            Request::Pause => PageControl::Pause,
            Request::Next => PageControl::Next,
            Request::Previous => PageControl::Previous,
            Request::Seek(position_ms) => PageControl::Seek(*position_ms),
            Request::Order { .. } => return false,
        };
        self.page_reports_playback()
            && self
                .config
                .web_player
                .as_ref()
                .is_some_and(|host| host.send(HostRequest::Control(control)))
    }

    /// The SDK could not do `control`, so the Web API does it, if its prediction still waits. If
    /// not, newer commands came after it, and the backend only asks Spotify what plays.
    async fn control_through_api(&mut self, control: PageControl) {
        let Some(api) = self.api.clone() else {
            return;
        };
        if self.expectation.is_none() {
            self.fetch_state_at(Instant::now());
            return;
        }
        let request = match control {
            PageControl::Resume => Request::Resume,
            PageControl::Pause => Request::Pause,
            PageControl::FadeIn => return,
            PageControl::Next => Request::Next,
            PageControl::Previous => Request::Previous,
            PageControl::Seek(position_ms) => Request::Seek(position_ms),
        };
        match send_request(&api, &request, None).await {
            Ok(()) => self.confirm_command(),
            Err(error) => {
                self.expectation = None;
                self.fetch_state_at(Instant::now());
                self.report(error);
            }
        }
    }

    /// This app as a Spotify device: as Spotify last showed it, or as the SDK created it if
    /// Spotify did not show it yet.
    pub(super) fn web_device(&self) -> Option<Device> {
        let WebPlayerStatus::Ready { device_id } = &self.web_status else {
            return None;
        };
        let shown = self
            .playback
            .device
            .as_ref()
            .filter(|device| device.id == *device_id);
        Some(shown.cloned().unwrap_or_else(|| Device {
            id: device_id.clone(),
            name: DEVICE_NAME.to_owned(),
            kind: "Computer".to_owned(),
            is_active: true,
            volume_percent: self.volume,
            supports_volume: true,
        }))
    }

    /// The track with `uri` in the current, upcoming and previous tracks.
    fn known_track(&self, uri: &str) -> Option<Track> {
        self.playback
            .track
            .iter()
            .chain(&self.upcoming)
            .chain(self.history.entries())
            .find(|track| track.uri == uri)
            .cloned()
    }

    async fn send_web_player_token(&mut self) {
        let Some(api) = self.api.clone() else {
            return;
        };
        let token = match api.tokens().access_token().await {
            Ok(token) => token,
            Err(error) => {
                self.report(error);
                return;
            }
        };
        if self.web_open
            && let Some(host) = &self.config.web_player
            && !host.send(HostRequest::Token(token))
        {
            log::warn!("Could not send the token to the web player: the window is gone");
        }
    }

    fn on_web_player_error(&mut self, kind: &str, message: String) {
        log::warn!("[web player] {kind}: {message}");
        match kind {
            "authentication_error" if message.to_lowercase().contains("scope") => {
                self.kill_web_player();
                self.set_web_status(WebPlayerStatus::NeedsReauth);
            }
            "initialization_error" => self.fail_web_player(format!(
                "Spotify can't play in this WebView (DRM): {message}"
            )),
            "authentication_error" => {
                self.fail_web_player(format!("Spotify rejected the player's session: {message}"));
            }
            "account_error" => self.fail_web_player(format!(
                "Spotify doesn't allow playback with this account (is it Premium?): {message}"
            )),
            "webview" | "network" => self.fail_web_player(message),
            // These errors alone do not stop the player: the SDK can still connect, or report a
            // more specific error. The backend keeps them for the timeout message.
            "connect" | "drm" | "script" => {
                self.web_last_error = Some(message);
            }
            // Problems with a track, while the player continues to work.
            _ => self
                .sink
                .toast(ToastKind::Error, format!("Web player: {message}")),
        }
    }

    /// Stops if the SDK does not become a Spotify device.
    pub(super) fn check_web_player_timeout(&mut self) {
        if self
            .web_started_at
            .is_some_and(|started| started.elapsed() > WEB_PLAYER_TIMEOUT)
        {
            let reason = self.web_last_error.take().map_or_else(
                || "Spotify didn't respond.".to_owned(),
                |error| format!("Last error: {error}"),
            );
            self.fail_web_player(format!(
                "The web player never connected to Spotify. {reason}"
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::live::test_support::{Fixture, WEB_DEVICE};
    use crate::test_data::track;

    fn report(here: Option<bool>) -> PageState {
        PageState {
            paused: true,
            position: 0,
            track_uri: None,
            shuffle: None,
            track: None,
            linked_from: None,
            next_uris: None,
            here,
        }
    }

    #[tokio::test]
    async fn an_account_error_stops_the_web_player() {
        let mut fixture = Fixture::new();
        fixture.backend.web_status = WebPlayerStatus::Starting;
        fixture
            .backend
            .on_web_player_error("account_error", "premium".into());
        let failed = WebPlayerStatus::Failed(
            "Spotify doesn't allow playback with this account (is it Premium?): premium".into(),
        );
        assert_eq!(fixture.backend.web_status, failed);
        assert_eq!(fixture.events(), [Event::WebPlayer(failed)]);
    }

    #[tokio::test]
    async fn a_session_without_the_streaming_permission_asks_to_connect_again() {
        let mut fixture = Fixture::new();
        fixture
            .backend
            .on_web_player_error("authentication_error", "Invalid token scopes.".into());
        assert_eq!(fixture.backend.web_status, WebPlayerStatus::NeedsReauth);
    }

    #[tokio::test]
    async fn a_connection_error_alone_does_not_stop_the_player() {
        let mut fixture = Fixture::new();
        fixture.backend.web_status = WebPlayerStatus::Starting;
        fixture
            .backend
            .on_web_player_error("connect", "timeout".into());
        assert_eq!(fixture.backend.web_status, WebPlayerStatus::Starting);
        assert_eq!(fixture.backend.web_last_error.as_deref(), Some("timeout"));
    }

    #[tokio::test]
    async fn a_problem_with_a_track_shows_a_notice() {
        let mut fixture = Fixture::new();
        fixture
            .backend
            .on_web_player_error("playback_error", "cannot play".into());
        assert_eq!(fixture.toasts(), ["Web player: cannot play"]);
    }

    #[tokio::test]
    async fn a_web_player_that_never_connects_stops_with_the_last_error() {
        let mut fixture = Fixture::new();
        fixture.backend.web_status = WebPlayerStatus::Starting;
        fixture.backend.web_started_at =
            Instant::now().checked_sub(WEB_PLAYER_TIMEOUT + Duration::from_secs(1));
        fixture.backend.web_last_error = Some("DRM".into());
        fixture.backend.check_web_player_timeout();
        assert_eq!(
            fixture.backend.web_status,
            WebPlayerStatus::Failed(
                "The web player never connected to Spotify. Last error: DRM".into()
            )
        );
    }

    #[tokio::test]
    async fn a_page_that_closes_while_it_starts_is_a_failure() {
        let mut fixture = Fixture::new();
        fixture.backend.web_generation = 2;
        fixture.backend.web_status = WebPlayerStatus::Starting;
        // A message from an earlier page changes nothing.
        fixture
            .backend
            .on_web_player_event(1, PlayerEvent::Closed)
            .await;
        assert_eq!(fixture.backend.web_status, WebPlayerStatus::Starting);
        fixture
            .backend
            .on_web_player_event(2, PlayerEvent::Closed)
            .await;
        assert_eq!(
            fixture.backend.web_status,
            WebPlayerStatus::Failed("The web player closed unexpectedly.".into())
        );
    }

    #[tokio::test]
    async fn the_web_player_needs_the_window_of_the_windows_app() {
        let mut fixture = Fixture::logged_in("streaming");
        fixture.backend.start_web_player().await;
        assert_eq!(
            fixture.backend.web_status,
            WebPlayerStatus::Unavailable("Only available on Windows.".into())
        );
    }

    #[tokio::test]
    async fn this_app_as_a_device_has_the_user_s_volume_before_spotify_lists_it() {
        let mut fixture = Fixture::new();
        assert_eq!(fixture.backend.web_device(), None);
        fixture.backend.web_status = WebPlayerStatus::Ready {
            device_id: WEB_DEVICE.into(),
        };
        fixture.backend.volume = Some(35);
        let device = fixture.backend.web_device().unwrap();
        assert_eq!(device.id, WEB_DEVICE);
        assert_eq!(device.name, DEVICE_NAME);
        assert_eq!(device.volume_percent, Some(35));
    }

    #[tokio::test]
    async fn a_reported_track_is_found_in_what_plays_and_in_the_queue() {
        let mut fixture = Fixture::new();
        fixture.backend.playback.track = Some(track("a", "Bohemian Rhapsody"));
        fixture.backend.upcoming = vec![track("b", "Under Pressure")];
        let name = |uri: &str| fixture.backend.known_track(uri).map(|t| t.name);
        assert_eq!(
            name("spotify:track:a").as_deref(),
            Some("Bohemian Rhapsody")
        );
        assert_eq!(name("spotify:track:b").as_deref(), Some("Under Pressure"));
        assert_eq!(name("spotify:track:z"), None);
    }

    #[tokio::test]
    async fn a_report_of_music_elsewhere_makes_the_backend_ask_spotify_where() {
        let mut fixture = Fixture::logged_in("");
        fixture.play_here(track("a", "Bohemian Rhapsody"), 0);
        fixture.backend.on_page_state(report(Some(false))).await;
        assert!(fixture.backend.where_check);
        assert!(fixture.backend.state_fetch_at.is_some());
    }

    #[tokio::test]
    async fn a_page_report_of_a_known_track_replaces_the_request_to_spotify() {
        let mut fixture = Fixture::logged_in("");
        let song = track("a", "Bohemian Rhapsody");
        fixture.play_here(song.clone(), 0);
        fixture.backend.state_fetch_at = Some(Instant::now());
        let paused = PageState {
            position: 61_000,
            track_uri: Some(song.uri),
            next_uris: Some(Vec::new()),
            ..report(Some(true))
        };
        fixture.backend.on_page_state(paused).await;
        assert!(!fixture.backend.playback.is_playing);
        assert_eq!(fixture.backend.playback.progress_ms, 61_000);
        assert_eq!(fixture.backend.state_fetch_at, None);
        // The page tells that nothing comes next, as the queue shows.
        assert!(!fixture.backend.queue_stale);
    }
}
