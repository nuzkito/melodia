//! What plays: the requests for the state of the music, and the uses of each report. It includes
//! the music on other devices. `docs/backend.md` tells when the backend asks Spotify what plays.
//! The end of a track uses the app's own queue: read `docs/queue.md` before you change it.

use std::time::Instant;

use super::LiveBackend;
use crate::backend::protocol::{Event, WebPlayerStatus};
use crate::model::{Device, PlaybackSnapshot};
use crate::playback::{Follow, PlayerAction, apply_follow, follow};
use crate::spotify::{ApiError, SpotifyClient};
use crate::util;

/// The number of times the backend sends again a request for what plays, when it fails (or when
/// the answer is not yet useful).
pub(super) const FETCH_RETRIES: u32 = 3;
/// A track that changes this near its end (or later) ended by itself. The user did not skip it.
const END_SLACK_MS: u64 = 5_000;

/// What a report finds at the end of a track, when Spotify did not continue as Melodia's queue
/// tells.
enum TrackEnd {
    /// Melodia's queue has no more tracks, but Spotify started this track. It must not play.
    FinishQueue(String),
    /// Spotify's list has no more tracks, but Melodia's queue has more. Its next track must start.
    PlayNext,
}

impl LiveBackend {
    /// Asks Spotify what plays, one time (see `state_fetch_at`), and uses the answer. Then it
    /// reads Spotify's queue if necessary.
    pub(super) async fn fetch_state(&mut self) {
        self.state_fetch_at = None;
        let Some(api) = self.api.clone() else {
            return;
        };
        let now = Instant::now();
        if let Some(until) = self.rate_limited_until {
            if now < until {
                self.state_fetch_at = Some(until);
                return;
            }
            self.rate_limited_until = None;
        }
        let startup = self.startup_fetch;
        match api.playback_state().await {
            Ok(state) => {
                self.on_fetched(&api, state.unwrap_or_else(PlaybackSnapshot::idle))
                    .await;
            }
            Err(error) => self.on_fetch_error(error),
        }
        if startup
            && std::mem::take(&mut self.web_autostart)
            && self.web_status == WebPlayerStatus::Off
        {
            // Start it also when the music plays on a different device. Spotify lets the user
            // send the music here only after this app is a device.
            util::startup_mark("backend: preparing «Play in this app»");
            log::info!("Preparing «Play in this app»");
            self.web_quiet = true;
            self.start_web_player().await;
            if self.web_status != WebPlayerStatus::Starting {
                // This is not possible now (no permission yet…): there is nothing to wait for.
                self.web_quiet = false;
            }
        }
        self.read_queue_if_stale(&api).await;
    }

    /// Uses what Spotify tells about what plays. Spotify can show a change of device late. Thus,
    /// when an answer does not agree with the page, the backend asks again a moment later.
    async fn on_fetched(&mut self, api: &SpotifyClient, state: PlaybackSnapshot) {
        let startup = std::mem::take(&mut self.startup_fetch);
        if startup {
            util::startup_mark("backend: Spotify answered what plays");
        }
        let where_check = std::mem::take(&mut self.where_check);
        let here = self.is_web_player(state.device.as_ref());
        let other = state.device.clone().filter(|_| !here);
        let not_yet = (here && where_check) || (other.is_some() && self.moving_here());
        if not_yet && self.fetch_retries > 0 {
            self.fetch_retries -= 1;
            self.where_check = where_check;
            self.state_fetch_at = Some(Instant::now() + self.config.timings.where_retry_after);
            return;
        }
        if let Some(device) = other
            && (state.is_playing || !startup)
        {
            self.go_elsewhere(device);
            return;
        }
        if here {
            self.come_back_here();
        }
        self.take_in(api, state).await;
    }

    /// A request for what plays failed. The backend sends it again a few times (see
    /// [`FETCH_RETRIES`]), or one time when the wait for a 429 ends.
    fn on_fetch_error(&mut self, error: ApiError) {
        let now = Instant::now();
        match error {
            error if error.is_auth_failure() => self.report(error),
            ApiError::RateLimited(wait) => {
                log::warn!("Could not ask Spotify what plays: {error}");
                self.rate_limited_until = Some(now + wait);
                self.state_fetch_at = Some(now + wait);
            }
            error => {
                log::warn!("Could not ask Spotify what plays: {error}");
                if self.fetch_retries > 0 {
                    self.fetch_retries -= 1;
                    self.state_fetch_at = Some(now + self.config.timings.fetch_retry_after);
                }
            }
        }
    }

    /// Reads Spotify's queue when it can be out of date (see `queue_stale`), if the music does
    /// not play on a different device.
    pub(super) async fn read_queue_if_stale(&mut self, api: &SpotifyClient) {
        if self.elsewhere.is_some() {
            return;
        }
        if self.queue_owned {
            // Melodia knows its own list, so it does not read it.
            self.queue_stale = false;
        } else if self.queue_stale && self.playback.track.is_some() {
            // When nothing plays, Spotify has no queue to read.
            self.queue_stale = false;
            self.refresh_queue(api).await;
        }
    }

    /// Uses the state of the music (from the player page, or from Spotify) and does what is
    /// necessary.
    pub(super) async fn take_in(&mut self, api: &SpotifyClient, state: PlaybackSnapshot) {
        match self.on_playback(state) {
            Some(TrackEnd::FinishQueue(started)) => self.finish_queue(api, started).await,
            Some(TrackEnd::PlayNext) => self.run_player_action(PlayerAction::Next).await,
            None => {}
        }
        self.go_back_to_saved_position().await;
        self.remember_position(Instant::now());
    }

    /// The music plays on `device`, not in this app. The backend clears this app's queue, and
    /// the UI hides the player until the music plays here again. Melodia does not control the
    /// music on that device.
    pub(super) fn go_elsewhere(&mut self, device: Device) {
        if self
            .elsewhere
            .as_ref()
            .is_some_and(|known| *known == device)
        {
            return;
        }
        log::info!(
            "The music plays on «{}»: this app's queue is dropped",
            device.name
        );
        self.expectation = None;
        self.dismissed = None;
        self.moving_here_until = None;
        self.resume_pending = None;
        self.give_queue_back();
        self.queue_stale = false;
        self.history.clear();
        self.upcoming.clear();
        self.page_next = None;
        self.page_next_mismatch = None;
        self.playback = PlaybackSnapshot::idle();
        // That device tells Spotify the position of the music.
        self.store_resume(None);
        self.set_elsewhere(Some(device));
        self.sink.send(Event::Playback(self.playback.clone()));
        self.emit_queue();
    }

    /// The music plays in this app again (it was on a different device). The backend reads
    /// Spotify's queue again, and the UI shows the player again.
    pub(super) fn come_back_here(&mut self) {
        if self.elsewhere.is_none() {
            return;
        }
        log::info!("The music plays in this app again: reading the queue");
        self.set_elsewhere(None);
        self.give_queue_back();
    }

    pub(super) fn set_elsewhere(&mut self, device: Option<Device>) {
        if self.elsewhere != device {
            self.elsewhere.clone_from(&device);
            self.sink.send(Event::PlayingElsewhere(device));
        }
    }

    /// The page tells that the music does not play here. The backend asks Spotify where it plays.
    /// It does not ask if the music just moved here (the report can be from before), or if it
    /// already knows that the music is on a different device.
    pub(super) fn music_not_here(&mut self) {
        if self.elsewhere.is_some() || self.moving_here() {
            return;
        }
        self.where_check = true;
        self.fetch_state_at(Instant::now() + self.config.timings.state_after_page_report);
    }

    /// Runs at each `Timings::tick`. It saves the position of the music that plays here, and
    /// stops a web player that does not start. It asks Spotify nothing.
    pub(super) fn tick(&mut self) {
        let now = Instant::now();
        self.tick_at = now + self.config.timings.tick;
        self.check_web_player_timeout();
        self.remember_position(now);
    }

    /// The music plays in this app. Its player page reports each play, pause, seek and change of
    /// track when it occurs (`FromPage::State`). Thus the backend does not ask Spotify.
    pub(super) fn page_reports_playback(&self) -> bool {
        self.web_open && self.is_web_player(self.playback.device.as_ref())
    }

    /// The music just moved to this app, and Spotify possibly does not show it yet.
    fn moving_here(&self) -> bool {
        self.moving_here_until
            .is_some_and(|until| Instant::now() < until)
    }

    /// The music just moved to this app. The page should tell this soon. If it does not, the
    /// backend asks Spotify at `Timings::here_check_after`.
    pub(super) fn start_moving_here(&mut self) {
        let now = Instant::now();
        self.moving_here_until = Some(now + self.config.timings.moving_here_window);
        self.fetch_state_at(now + self.config.timings.here_check_after);
    }

    /// Asks Spotify what plays at `at` (or before), one time.
    pub(super) fn fetch_state_at(&mut self, at: Instant) {
        self.fetch_retries = FETCH_RETRIES;
        self.state_fetch_at = Some(self.state_fetch_at.map_or(at, |t| t.min(at)));
    }

    /// After a command, the backend soon asks Spotify if it applied the command. While the player
    /// page reports the music, the page confirms it. The backend asks Spotify only if the page
    /// did not confirm it when the prediction expires.
    pub(super) fn confirm_command(&mut self) {
        let now = Instant::now();
        let at = if self.page_reports_playback() || self.moving_here() {
            self.expectation
                .as_ref()
                .map_or(now + self.config.timings.state_after_command, |e| {
                    e.deadline
                })
        } else {
            now + self.config.timings.state_after_command
        };
        self.fetch_state_at(at);
    }

    /// Uses what Spotify reports. It returns what to do if a track just ended and Spotify did not
    /// continue as Melodia's queue tells.
    fn on_playback(&mut self, mut state: PlaybackSnapshot) -> Option<TrackEnd> {
        let now = Instant::now();
        if let Some(expectation) = &self.expectation {
            if !expectation.accepts(&state, now) {
                // Spotify did not apply the last command yet: keep the prediction.
                return None;
            }
            self.expectation = None;
        }
        self.hold_device(&mut state, now);
        self.hold_volume(&mut state, now);
        if let Some(uri) = &self.dismissed {
            if !state.is_playing && state.track_uri() == Some(uri.as_str()) {
                state.track = None;
                state.progress_ms = 0;
            } else {
                // Something plays again (possibly from a different device).
                self.dismissed = None;
            }
        }

        let track_changed = state.track_uri() != self.playback.track_uri();
        if self.list_ended_before_the_queue(&state, track_changed, now) {
            log::info!(
                "Spotify's list ended: Melodia starts «{}» itself",
                self.upcoming[0].name
            );
            return Some(TrackEnd::PlayNext);
        }
        // After a moment with nothing playing (the device went away), the same track that comes
        // back is not a change of position in the queue.
        let same_as_before = self.history.current().map(|t| t.uri.as_str()) == state.track_uri();
        let mut history_changed = false;
        let mut queue_moved = false;
        match state.track.clone() {
            Some(reported)
                if track_changed
                    && !same_as_before
                    && self.queue_owned
                    && self.upcoming.is_empty()
                    && self.ran_to_the_end(now) =>
            {
                // The last track of the queue ended and Spotify continued by itself (a track left
                // in its list, autoplay…).
                log::info!("The queue ended: «{}» will not play", reported.name);
                self.playback = state;
                return Some(TrackEnd::FinishQueue(reported.uri));
            }
            Some(reported) if track_changed && !same_as_before && self.queue_owned => {
                let step = follow(&self.history, &self.upcoming, &mut self.plan, &reported.uri);
                if step == Follow::Lost {
                    log::info!("Something else plays now: Spotify's queue is shown again");
                    self.give_queue_back();
                } else {
                    queue_moved = true;
                }
                apply_follow(step, &mut self.history, &mut self.upcoming, &reported, now);
            }
            _ => {
                history_changed = self.history.observe(state.track.as_ref(), now);
                // The track of the queue shows again (after a restart, or after a moment with
                // nothing playing): the queue also shows it.
                queue_moved = track_changed && same_as_before;
            }
        }
        self.playback = state;
        if !self.queue_owned && self.playback.track.is_none() && !self.upcoming.is_empty() {
            // Nothing plays: Spotify's queue is gone, and the backend does not read it again until
            // something plays.
            self.upcoming.clear();
            queue_moved = true;
        }
        self.sink.send(Event::Playback(self.playback.clone()));
        if queue_moved {
            self.emit_queue();
        }

        if self.queue_owned {
            self.schedule_queue_check();
        } else if track_changed || history_changed {
            // The backend reads Spotify's queue again, if the page does not tell what comes next
            // (see `follow_queue_from_page`).
            self.queue_stale = true;
        }
        None
    }

    /// The track that played was the last track of Spotify's list, and it ended. But Melodia's
    /// queue has more tracks. Spotify stopped (or continued with its own music, for example
    /// autoplay) and did not play Melodia's next track. A track added to Spotify's queue does not
    /// play after the end of its list.
    fn list_ended_before_the_queue(
        &self,
        state: &PlaybackSnapshot,
        track_changed: bool,
        now: Instant,
    ) -> bool {
        let Some(next) = self.upcoming.first() else {
            return false;
        };
        let reported = state.track_uri();
        self.queue_owned
            && self.plan.next().is_none()
            && self.ran_to_the_end(now)
            && (!state.is_playing || track_changed)
            && reported != Some(next.uri.as_str())
                // The user pushed "previous" on a different device just before the end.
            && reported != self.history.last_played().map(|t| t.uri.as_str())
    }

    /// The track that showed as playing got to its end (the user did not skip it).
    fn ran_to_the_end(&self, now: Instant) -> bool {
        self.playback.is_playing
            && self.playback.track.as_ref().is_some_and(|track| {
                self.playback.progress_at(now) + END_SLACK_MS >= track.duration_ms
            })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::backend::live::test_support::{Fixture, device, playing};
    use crate::playback::{Expectation, SpotifyPlan};
    use crate::test_data::track;

    #[tokio::test]
    async fn a_request_for_what_plays_keeps_the_earliest_time() {
        let mut fixture = Fixture::new();
        let now = Instant::now();
        fixture.backend.fetch_state_at(now + Duration::from_secs(2));
        fixture.backend.fetch_state_at(now + Duration::from_secs(1));
        fixture.backend.fetch_state_at(now + Duration::from_secs(5));
        assert_eq!(
            fixture.backend.state_fetch_at,
            Some(now + Duration::from_secs(1))
        );
        assert_eq!(fixture.backend.fetch_retries, FETCH_RETRIES);
    }

    #[tokio::test]
    async fn the_backend_asks_where_the_music_went_unless_it_just_moved_here() {
        let mut fixture = Fixture::new();
        // A report from before the move can still say that the music is elsewhere.
        fixture.backend.moving_here_until = Some(Instant::now() + Duration::from_secs(5));
        fixture.backend.music_not_here();
        assert!(!fixture.backend.where_check);
        assert_eq!(fixture.backend.state_fetch_at, None);

        fixture.backend.moving_here_until = None;
        fixture.backend.music_not_here();
        assert!(fixture.backend.where_check);
        assert!(fixture.backend.state_fetch_at.is_some());
    }

    #[tokio::test]
    async fn music_on_a_different_device_clears_this_app_s_queue() {
        let mut fixture = Fixture::new();
        fixture.backend.playback = playing(track("a", "Bohemian Rhapsody"), 0, None);
        fixture.backend.upcoming = vec![track("b", "Under Pressure")];
        let phone = device("phone");
        fixture.backend.go_elsewhere(phone.clone());
        assert_eq!(fixture.backend.elsewhere, Some(phone.clone()));
        assert!(fixture.backend.upcoming.is_empty());
        assert_eq!(fixture.backend.playback.track, None);
        assert!(
            fixture
                .events()
                .contains(&Event::PlayingElsewhere(Some(phone.clone())))
        );

        fixture.backend.go_elsewhere(phone);
        assert!(fixture.events().is_empty());
    }

    #[tokio::test]
    async fn the_queue_is_read_again_when_the_music_comes_back_here() {
        let mut fixture = Fixture::new();
        fixture.backend.go_elsewhere(device("phone"));
        let _ = fixture.events();
        fixture.backend.come_back_here();
        assert_eq!(fixture.backend.elsewhere, None);
        assert!(fixture.backend.queue_stale);
        assert_eq!(fixture.events(), [Event::PlayingElsewhere(None)]);
    }

    #[tokio::test]
    async fn a_new_track_from_spotify_s_queue_makes_the_queue_stale() {
        let mut fixture = Fixture::new();
        fixture.backend.playback = playing(track("a", "Bohemian Rhapsody"), 0, None);
        let state = playing(track("b", "Under Pressure"), 0, None);
        assert!(fixture.backend.on_playback(state.clone()).is_none());
        assert!(fixture.backend.queue_stale);
        assert!(fixture.events().contains(&Event::Playback(state)));
    }

    #[tokio::test]
    async fn the_end_of_the_app_s_queue_stops_what_spotify_starts_after_it() {
        let mut fixture = Fixture::new();
        let last = track("a", "Bohemian Rhapsody");
        fixture.backend.history.observe(Some(&last), Instant::now());
        fixture.backend.playback = playing(last.clone(), last.duration_ms - 1_000, None);
        fixture.backend.queue_owned = true;
        let autoplay = playing(track("z", "Radio Ga Ga"), 0, None);
        let end = fixture.backend.on_playback(autoplay);
        assert!(matches!(end, Some(TrackEnd::FinishQueue(uri)) if uri == "spotify:track:z"));
    }

    #[tokio::test]
    async fn the_end_of_spotify_s_list_starts_the_next_track_of_the_app_s_queue() {
        let mut fixture = Fixture::new();
        let current = track("a", "Bohemian Rhapsody");
        fixture
            .backend
            .history
            .observe(Some(&current), Instant::now());
        fixture.backend.playback = playing(current.clone(), current.duration_ms - 1_000, None);
        fixture.backend.queue_owned = true;
        // Spotify has nothing after the current track, and tracks in its queue do not play then.
        fixture.backend.plan = SpotifyPlan::default();
        fixture.backend.upcoming = vec![track("b", "Under Pressure")];
        let stopped = PlaybackSnapshot {
            is_playing: false,
            ..playing(current, 0, None)
        };
        let end = fixture.backend.on_playback(stopped);
        assert!(matches!(end, Some(TrackEnd::PlayNext)));
    }

    #[tokio::test]
    async fn only_a_track_that_plays_can_run_to_its_end() {
        let mut fixture = Fixture::new();
        let song = track("a", "Bohemian Rhapsody");
        fixture.backend.playback = playing(song.clone(), song.duration_ms, None);
        assert!(fixture.backend.ran_to_the_end(Instant::now()));
        fixture.backend.playback.is_playing = false;
        assert!(!fixture.backend.ran_to_the_end(Instant::now()));
    }

    #[tokio::test]
    async fn without_the_page_the_backend_asks_spotify_soon_after_a_command() {
        let mut fixture = Fixture::new();
        let before = Instant::now();
        fixture.backend.confirm_command();
        let at = fixture.backend.state_fetch_at.unwrap();
        assert!(at >= before + fixture.backend.config.timings.state_after_command);
    }

    #[tokio::test]
    async fn while_the_page_reports_the_music_the_backend_waits_for_the_prediction() {
        let mut fixture = Fixture::new();
        fixture.play_here(track("a", "Bohemian Rhapsody"), 0);
        let expectation = Expectation::for_action(
            &PlayerAction::Pause,
            &fixture.backend.playback,
            Instant::now(),
            Duration::from_secs(9),
        );
        let deadline = expectation.deadline;
        fixture.backend.expectation = Some(expectation);
        fixture.backend.confirm_command();
        assert_eq!(fixture.backend.state_fetch_at, Some(deadline));
    }
}
