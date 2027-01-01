//! The player commands: play, pause, next, previous, seek, and the requests that send them to
//! Spotify. The requests send the app's own queue: read `docs/queue.md` before you change them.

use std::time::Instant;

use super::LiveBackend;
use crate::backend::protocol::{Event, WebPlayerStatus};
use crate::model::{QueuePosition, Track};
use crate::playback::{Expectation, PlayerAction, Prediction, SpotifyPlan, predict};
use crate::spotify::{ApiError, PlayOffset, PlayRequest, SpotifyClient};
use crate::webplayer::{HostRequest, PageControl};

impl LiveBackend {
    pub(super) async fn run_player_action(&mut self, action: PlayerAction) {
        let Some(api) = self.api.clone() else {
            return;
        };
        let starts_track = matches!(action, PlayerAction::Play { .. } | PlayerAction::Jump(_));
        if self.elsewhere.is_some() && !starts_track {
            log::info!("The music plays elsewhere: {action:?} is not sent");
            return;
        }
        // The user cleared the queue: the hidden track must not resume.
        if self.dismissed.is_some() && !starts_track {
            return;
        }
        self.dismissed = None;
        if action == PlayerAction::Next && self.queue_owned && self.upcoming.is_empty() {
            if let Some(last) = self.playback.track.as_ref().map(|t| t.uri.clone()) {
                self.finish_queue(&api, last).await;
            }
            return;
        }
        let now = Instant::now();
        let expectation = Expectation::for_action(
            &action,
            &self.playback,
            now,
            self.config.timings.expectation_ttl,
        );
        let prediction = predict(&self.playback, &self.history, &self.upcoming, &action, now);
        let track_is_gone = prediction.is_none() && starts_track;
        if track_is_gone {
            return;
        }
        let spotify_goes_on = self.spotify_goes_on_to(&action);
        let resume_with_order = self.resume_can_fix_order(&action);
        let resume_at = self.playback.progress_at(now);

        let changes_track = prediction.as_ref().is_some_and(|p| p.queue.is_some());
        if let Some(prediction) = prediction {
            self.show_prediction(prediction);
        } else if action == PlayerAction::Previous {
            self.history.hint_back(now);
        }

        let request = if spotify_goes_on {
            if let Some(current) = &self.playback.track {
                self.plan.started(&current.uri);
            }
            Request::Next
        } else {
            let send_order = resume_with_order
                || (changes_track && (self.queue_owned || native_request(&action).is_none()));
            match (native_request(&action), self.playback.track.clone()) {
                (Some(native), _) if !send_order => native,
                (_, Some(current)) => {
                    self.order_from(&current, resume_with_order.then_some(resume_at))
                }
                (_, None) => return,
            }
        };
        if changes_track {
            self.emit_queue();
        }
        if matches!(request, Request::Order { .. }) {
            self.turn_off_shuffle(&api).await;
        }
        self.expectation = Some(expectation);
        // What comes next can change: wait for the page to tell it again.
        self.page_next = None;

        if resume_with_order && self.page_reports_playback() {
            self.fade_in_on_page();
        }
        match self.send_to_player(&api, &request).await {
            Ok(()) => {
                self.confirm_command();
                self.schedule_queue_check();
            }
            Err(error) => self.on_request_failed(&request, error),
        }
    }

    /// Spotify plays Melodia's next track by itself (the next track of its list, or a track
    /// already in its queue). Thus "next" can continue normally.
    fn spotify_goes_on_to(&self, action: &PlayerAction) -> bool {
        let goes_to_next = matches!(
            action,
            PlayerAction::Next | PlayerAction::Jump(QueuePosition::Next(0))
        );
        let next = self.upcoming.first().map(|t| t.uri.as_str());
        goes_to_next && self.queue_owned && next == self.plan.next()
    }

    /// A resume is a good moment to give Spotify the correct list again. Nothing stops (if Spotify
    /// loses nothing that it knows).
    fn resume_can_fix_order(&self, action: &PlayerAction) -> bool {
        *action == PlayerAction::Resume
            && self.queue_owned
            && self.plan.is_complete()
            && self.plan.queued().is_none()
            && !self.plan.matches(&self.upcoming)
    }

    fn show_prediction(&mut self, prediction: Prediction) {
        if let Some(change) = prediction.queue {
            self.history = change.history;
            self.upcoming = change.next;
        }
        self.playback = prediction.playback;
        self.sink.send(Event::Playback(self.playback.clone()));
    }

    /// A command through the Web API restarts the track. The page fades it in when it plays, as
    /// for a resume.
    fn fade_in_on_page(&self) {
        if let Some(host) = &self.config.web_player {
            host.send(HostRequest::Control(PageControl::FadeIn));
        }
    }

    /// Sends `request` to the page or to Spotify. If no device is active, the music starts on an
    /// available device.
    async fn send_to_player(
        &mut self,
        api: &SpotifyClient,
        request: &Request,
    ) -> Result<(), ApiError> {
        if self.control_on_page(request) {
            return Ok(());
        }
        let here = self.web_device_to_start(request);
        let music_comes_back = self.elsewhere.is_some();
        if music_comes_back {
            self.set_elsewhere(None);
        }
        let mut result = send_request(api, request, here.as_deref()).await;
        if result == Err(ApiError::NoActiveDevice)
            && matches!(request, Request::Resume | Request::Order { .. })
        {
            if self.web_status == WebPlayerStatus::Starting {
                // This app becomes a device soon: play there when it is ready.
                self.web_pending = Some(request.clone());
                result = Ok(());
            } else if let Some((id, _)) = self.fallback_device().await {
                result = send_request(api, request, Some(&id)).await;
            }
        }
        if result.is_ok() && here.is_some() {
            self.start_moving_here();
        }
        result
    }

    /// Removes the prediction and shows the real state again.
    fn on_request_failed(&mut self, request: &Request, error: ApiError) {
        self.expectation = None;
        self.fetch_state_at(Instant::now());
        if matches!(request, Request::Order { .. }) {
            self.give_queue_back();
        }
        self.queue_stale = true;
        self.report(error);
    }

    /// The request that plays `current` (from `position_ms`, or from the start), followed by the
    /// upcoming tracks, in Melodia's order. After this request, Melodia owns the queue.
    ///
    /// The app cannot remove a track that it already sent to Spotify's queue. That track plays
    /// immediately after `current`, so the queue shows (and keeps) it as the next track.
    fn order_from(&mut self, current: &Track, position_ms: Option<u64>) -> Request {
        let queued = self.plan.queued().map(str::to_owned);
        if let Some(uri) = queued.as_ref().filter(|uri| **uri != current.uri) {
            let index = self.upcoming.iter().position(|t| t.uri == *uri);
            let track = match index {
                Some(index) => Some(self.upcoming.remove(index)),
                None => self.history.forget_last(uri),
            };
            if let Some(track) = track {
                self.upcoming.insert(0, track);
            }
        }
        // Spotify plays the queued track by itself, so the request does not send it again.
        let skip = usize::from(
            queued.is_some() && self.upcoming.first().map(|t| &t.uri) == queued.as_ref(),
        );
        let uris = queue_uris(current, &self.upcoming[skip..]);
        self.queue_owned = true;
        self.plan = SpotifyPlan::sent(&uris, queued);
        Request::Order { uris, position_ms }
    }

    /// The web player's device, for a request that starts the music while the music is not in
    /// this app and this app's player is ready. Melodia never starts or resumes the music on a
    /// different device.
    fn web_device_to_start(&self, request: &Request) -> Option<String> {
        if self.is_web_player(self.playback.device.as_ref())
            || !matches!(request, Request::Resume | Request::Order { .. })
        {
            return None;
        }
        match &self.web_status {
            WebPlayerStatus::Ready { device_id } => Some(device_id.clone()),
            _ => None,
        }
    }
}

/// What a player action sends to Spotify.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Request {
    Resume,
    Pause,
    Next,
    Previous,
    Seek(u64),
    /// Plays `uris` from the first item: Melodia's queue in its order.
    Order {
        uris: Vec<String>,
        position_ms: Option<u64>,
    },
}

/// Spotify's own command for `action`. To play a given track, the backend always sends the full
/// queue.
fn native_request(action: &PlayerAction) -> Option<Request> {
    Some(match action {
        PlayerAction::Resume => Request::Resume,
        PlayerAction::Pause => Request::Pause,
        PlayerAction::Next => Request::Next,
        PlayerAction::Previous => Request::Previous,
        PlayerAction::Seek(position_ms) => Request::Seek(*position_ms),
        PlayerAction::Play { .. } | PlayerAction::Jump(_) => return None,
    })
}

pub(super) async fn send_request(
    api: &SpotifyClient,
    request: &Request,
    device_id: Option<&str>,
) -> Result<(), ApiError> {
    match request {
        Request::Resume => api.play(device_id, None).await,
        Request::Pause => api.pause().await,
        Request::Next => api.next().await,
        Request::Previous => api.previous().await,
        Request::Seek(position_ms) => api.seek(*position_ms).await,
        Request::Order { uris, position_ms } => {
            let request = PlayRequest {
                uris: uris.clone(),
                offset: PlayOffset { position: 0 },
                position_ms: *position_ms,
            };
            api.play(device_id, Some(&request)).await
        }
    }
}

/// The URIs of Melodia's queue: the current track and the upcoming tracks. The list does not
/// include local files, because the Web API cannot play them.
fn queue_uris(current: &Track, upcoming: &[Track]) -> Vec<String> {
    std::iter::once(current)
        .chain(
            upcoming
                .iter()
                .filter(|track| !track.uri.starts_with("spotify:local:")),
        )
        .map(|track| track.uri.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::live::test_support::{Fixture, WEB_DEVICE, device};
    use crate::test_data::track_with_uri;

    #[test]
    fn only_a_play_of_a_given_track_needs_the_full_queue() {
        assert_eq!(native_request(&PlayerAction::Pause), Some(Request::Pause));
        assert_eq!(
            native_request(&PlayerAction::Seek(5_000)),
            Some(Request::Seek(5_000))
        );
        let play = PlayerAction::Play {
            tracks: vec![track_with_uri("spotify:track:a")],
            index: 0,
        };
        assert_eq!(native_request(&play), None);
    }

    #[tokio::test]
    async fn a_track_already_in_spotify_s_queue_stays_next_and_is_not_sent_again() {
        let mut fixture = Fixture::new();
        let [a, b, c] = ["a", "b", "c"].map(|id| track_with_uri(&format!("spotify:track:{id}")));
        fixture.backend.upcoming = vec![b.clone(), c.clone()];
        fixture.backend.plan = SpotifyPlan::observed(&fixture.backend.upcoming);
        fixture.backend.plan.mark_queued(c.uri.clone());
        let request = fixture.backend.order_from(&a, Some(1_000));
        assert_eq!(
            request,
            Request::Order {
                uris: vec![a.uri.clone(), b.uri.clone()],
                position_ms: Some(1_000),
            }
        );
        assert_eq!(fixture.backend.upcoming, [c.clone(), b]);
        assert!(fixture.backend.queue_owned);
        assert_eq!(fixture.backend.plan.queued(), Some(c.uri.as_str()));
    }

    #[tokio::test]
    async fn only_a_start_of_the_music_brings_it_to_this_app() {
        let mut fixture = Fixture::new();
        fixture.backend.web_status = WebPlayerStatus::Ready {
            device_id: WEB_DEVICE.into(),
        };
        fixture.backend.playback.device = Some(device("pc"));
        assert_eq!(
            fixture
                .backend
                .web_device_to_start(&Request::Resume)
                .as_deref(),
            Some(WEB_DEVICE)
        );
        assert_eq!(fixture.backend.web_device_to_start(&Request::Pause), None);
        // The music already plays here.
        fixture.backend.playback.device = Some(device(WEB_DEVICE));
        assert_eq!(fixture.backend.web_device_to_start(&Request::Resume), None);
    }

    #[tokio::test]
    async fn the_app_sends_nothing_to_the_music_of_a_different_device() {
        let mut fixture = Fixture::logged_in("");
        fixture.backend.elsewhere = Some(device("phone"));
        fixture.backend.run_player_action(PlayerAction::Pause).await;
        assert!(fixture.backend.expectation.is_none());
        assert!(fixture.events().is_empty());
    }

    #[test]
    fn local_files_are_not_sent_to_spotify() {
        let track = crate::test_data::track_with_uri;
        let uris = queue_uris(
            &track("spotify:track:a"),
            &[track("spotify:local:x"), track("spotify:track:b")],
        );
        assert_eq!(uris, ["spotify:track:a", "spotify:track:b"]);
    }
}
