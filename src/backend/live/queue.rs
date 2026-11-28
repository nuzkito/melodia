//! The queue: Spotify's queue, the app's own queue and the saved queue. Read `docs/queue.md`
//! before you change this file.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use super::LiveBackend;
use super::player::Request;
use crate::backend::protocol::{Event, QueueAt, ToastKind};
use crate::backend::saved_queue::SavedQueue;
use crate::model::{QueueEdit, QueuePosition, QueueSnapshot, Track};
use crate::playback::{ENQUEUE_LEAD_MS, Expectation, PlayHistory, PlayerAction, SpotifyPlan};
use crate::spotify::SpotifyClient;

impl LiveBackend {
    /// Melodia's queue has no more tracks: Spotify must not continue with other music. The
    /// backend pauses Spotify on `loaded` (its current track), which stays hidden. The last track
    /// of the queue becomes a previous track.
    pub(super) async fn finish_queue(&mut self, api: &SpotifyClient, loaded: String) {
        let now = Instant::now();
        // Reports can tell for a moment that it still plays: wait for the pause.
        self.expectation = Some(Expectation::for_action(
            &PlayerAction::Pause,
            &self.playback,
            now,
            self.config.timings.expectation_ttl,
        ));
        if !self.control_on_page(&Request::Pause)
            && let Err(error) = api.pause().await
        {
            log::warn!("Could not pause Spotify at the end of the queue: {error}");
            self.expectation = None;
        }
        self.dismissed = Some(loaded);
        self.plan = SpotifyPlan::default();
        self.queue_check_at = None;
        self.history.finish();
        self.upcoming.clear();
        self.playback.track = None;
        self.playback.is_playing = false;
        self.playback.progress_ms = 0;
        self.playback.measured_at = now;
        self.confirm_command();
        self.sink.send(Event::Playback(self.playback.clone()));
        self.emit_queue();
    }

    pub(super) async fn refresh_queue(&mut self, api: &SpotifyClient) {
        match api.queue().await {
            Ok(next) => {
                self.upcoming = without_padding(next, self.playback.track_uri());
                self.emit_queue();
            }
            Err(error) => log::warn!("Could not load the queue: {error}"),
        }
    }

    /// The page's report of what Spotify plays after the current track, if the report is about
    /// that track and the page reports the music.
    fn page_next_now(&self) -> Option<&[String]> {
        let (current, next) = self.page_next.as_ref()?;
        (self.page_reports_playback() && self.playback.track_uri() == Some(current.as_str()))
            .then_some(next.as_slice())
    }

    /// While Melodia shows Spotify's queue, the backend reads the queue again only if the page's
    /// next tracks are not the tracks shown. `before` is the track shown before this report.
    pub(super) fn follow_queue_from_page(&mut self, before: Option<Track>) {
        if self.queue_owned {
            return;
        }
        let Some(next) = self.page_next_now().map(<[String]>::to_vec) else {
            return; // the page did not say, or a prediction is still shown
        };
        let current = self.playback.track_uri().unwrap_or_default().to_owned();
        let mut upcoming = self.upcoming.clone();
        if let Some(before) = before.filter(|before| before.uri != current) {
            if upcoming.first().is_some_and(|track| track.uri == current) {
                upcoming.remove(0);
            } else if next.first() == Some(&before.uri) {
                upcoming.insert(0, before);
            }
        }
        if agrees_with_page(&upcoming, &next) {
            self.page_next_mismatch = None;
            self.queue_stale = false;
            if upcoming != self.upcoming {
                self.upcoming = upcoming;
                self.emit_queue();
            }
        } else if self.page_next_mismatch.as_ref() != Some(&next) {
            // The queue changed on a different device: read it now. If Spotify's queue and the
            // page still do not agree, the backend does not compare them again for these tracks.
            self.page_next_mismatch = Some(next);
            self.queue_stale = true;
        }
    }

    pub(super) fn emit_queue(&self) {
        self.sink.send(Event::Queue(QueueSnapshot {
            previous: self.history.entries().to_vec(),
            current: self.playback.track.clone(),
            next: self.upcoming.clone(),
            edits: self.queue_edits,
            next_locked: self.next_locked(),
        }));
    }

    /// Shows the queue that the app saved when it last closed (see `docs/queue.md`, «Saved
    /// queue»), until Spotify tells what plays.
    pub(super) fn restore_queue(&mut self) {
        let Some(saved) = self.saved_queue.clone() else {
            return;
        };
        log::info!("Restoring the queue saved when the app closed");
        self.history = PlayHistory::restored(saved.previous, saved.current);
        self.upcoming = saved.next;
        if saved.owned {
            self.queue_owned = true;
            self.plan = SpotifyPlan::restored();
        }
        self.emit_queue();
    }

    /// Gives the queue to the queue task to save it, if it changed. When the user is logged out,
    /// there is no queue: the task deletes the file.
    pub(super) fn save_queue(&mut self) {
        let queue = self.api.as_ref().and_then(|_| {
            SavedQueue::new(
                self.history.entries(),
                self.history.current(),
                &self.upcoming,
                self.queue_owned,
            )
        });
        if queue != self.saved_queue {
            self.queue_tx.send_replace(queue.clone());
            self.saved_queue = queue;
        }
    }

    /// The app already sent the first upcoming track to Spotify's queue.
    fn next_locked(&self) -> bool {
        self.queue_owned
            && self.plan.queued().is_some()
            && self.plan.queued() == self.upcoming.first().map(|t| t.uri.as_str())
    }

    /// Adds `track` at the end of the queue, or plays it if nothing plays.
    pub(super) async fn add_to_queue(&mut self, track: Track) {
        if self.api.is_none() {
            return;
        }
        if self.playback.track.is_none() {
            self.run_player_action(PlayerAction::Play {
                tracks: vec![track],
                index: 0,
            })
            .await;
            return;
        }
        let edit = QueueEdit::Insert {
            index: self.upcoming.len(),
            track,
        };
        if !self.change_queue(&edit).await {
            self.toast_queue_full();
        }
        self.emit_queue();
    }

    pub(super) async fn edit_queue(&mut self, edit: QueueEdit) {
        // Count it also when the backend cannot apply it, so the UI removes its optimistic
        // version of the edit.
        self.queue_edits += 1;
        if self.api.is_none() {
            self.emit_queue();
            return;
        }
        if let QueueEdit::Insert { track, .. } = &edit
            && self.playback.track.is_none()
        {
            // Nothing plays: a track that the user drops on the empty queue starts.
            self.run_player_action(PlayerAction::Play {
                tracks: vec![track.clone()],
                index: 0,
            })
            .await;
        } else if !self.change_queue(&edit).await && matches!(edit, QueueEdit::Insert { .. }) {
            self.toast_queue_full();
        }
        self.emit_queue();
    }

    /// Empties the queue and stops the music. The Web API cannot stop Spotify or empty its queue.
    /// Thus the backend pauses Spotify, and hides its track until something plays again.
    pub(super) async fn clear_queue(&mut self) {
        self.queue_edits += 1;
        if self.api.is_some() && self.playback.is_playing {
            self.run_player_action(PlayerAction::Pause).await;
        }
        if !self.queue_owned {
            // Spotify's list must not come back with the next refresh.
            self.queue_owned = true;
            self.plan = SpotifyPlan::observed(&self.upcoming);
        }
        self.queue_check_at = None;
        if let Some(track) = self.playback.track.take() {
            self.dismissed = Some(track.uri);
        }
        self.playback.is_playing = false;
        self.playback.progress_ms = 0;
        self.playback.measured_at = Instant::now();
        self.history.clear();
        self.upcoming.clear();
        self.sink.send(Event::Playback(self.playback.clone()));
        self.emit_queue();
    }

    /// Changes the order of the queue (also of the previous tracks, and which tracks are
    /// previous). The backend sends nothing to Spotify now, so the music does not stop. Spotify
    /// follows the new order through [`Self::check_queue`]. A track that the app already sent to
    /// Spotify's queue stays first.
    async fn change_queue(&mut self, edit: &QueueEdit) -> bool {
        if !self.queue_owned {
            // After this, Melodia decides. Spotify still plays its list.
            self.queue_owned = true;
            self.plan = SpotifyPlan::observed(&self.upcoming);
        }
        let fixed = usize::from(self.next_locked());
        let mut previous = self.history.entries().to_vec();
        let current = self.playback.track.clone();
        if !edit.apply(&mut previous, current.as_ref(), &mut self.upcoming, fixed) {
            return false;
        }
        self.history.set_entries(previous);
        self.schedule_queue_check();
        if self.queue_check_at.is_some_and(|at| at <= Instant::now()) {
            // The track is near its end: decide Spotify's next track now.
            self.check_queue().await;
        }
        true
    }

    /// The time to make sure that Spotify's next track is Melodia's: [`ENQUEUE_LEAD_MS`] before
    /// the current track ends.
    pub(super) fn schedule_queue_check(&mut self) {
        self.queue_check_at = None;
        if !self.queue_owned || !self.playback.is_playing {
            return;
        }
        let Some(track) = &self.playback.track else {
            return;
        };
        let now = Instant::now();
        let remaining = track
            .duration_ms
            .saturating_sub(self.playback.progress_at(now));
        let wait = remaining.saturating_sub(ENQUEUE_LEAD_MS);
        self.queue_check_at = Some(now + Duration::from_millis(wait));
    }

    /// Runs shortly before the current track ends. If Spotify is about to play a track that is
    /// not Melodia's next track, it adds Melodia's next track to Spotify's queue. That track plays
    /// next, and the music never stops.
    pub(super) async fn check_queue(&mut self) {
        self.queue_check_at = None;
        if !self.queue_owned || !self.playback.is_playing {
            return;
        }
        let Some(api) = self.api.clone() else {
            return;
        };
        if self.expectation.is_some() {
            // A command is not yet complete: look again in a moment.
            self.queue_check_at = Some(Instant::now() + self.config.timings.state_after_command);
            return;
        }
        let Some(next) = self.upcoming.first().cloned() else {
            // The queue stops here. The backend pauses the next track that Spotify starts (see
            // `Self::on_playback`).
            return;
        };
        if self.plan.queued().is_some() {
            return;
        }
        // If the page knows what Spotify plays next, that decides, whatever the plan expects. If
        // not, the plan decides.
        let spotify_next = self
            .page_next_now()
            .and_then(<[String]>::first)
            .map(String::as_str)
            .or(self.plan.next());
        if spotify_next == Some(next.uri.as_str()) {
            return;
        }
        if self.plan.next().is_none() {
            // Spotify's list ends with this track. Spotify stops there and does not play the
            // tracks added to its queue. Melodia starts the next track itself (see
            // `Self::on_playback`).
            return;
        }
        match api.add_to_queue(&next.uri).await {
            Ok(()) => {
                log::info!(
                    "Queued «{}» in Spotify to follow the queue's order",
                    next.name
                );
                self.plan.mark_queued(next.uri);
                self.emit_queue();
            }
            // Spotify continues with its own next track. The queue follows it.
            Err(error) => log::warn!("Could not queue the next track in Spotify: {error}"),
        }
    }

    pub(super) async fn play_from_queue(&mut self, position: QueuePosition, uri: &str) {
        match position.resolve(self.history.entries(), &self.upcoming, uri) {
            Some(position) => self.run_player_action(PlayerAction::Jump(position)).await,
            // The track already played or left the queue: show the queue as it is.
            None => self.emit_queue(),
        }
    }

    fn toast_queue_full(&self) {
        self.sink
            .toast(ToastKind::Error, crate::backend::queue_full());
    }

    /// The UI shows Spotify's queue again.
    pub(super) fn give_queue_back(&mut self) {
        self.queue_owned = false;
        self.plan = SpotifyPlan::default();
        self.queue_check_at = None;
        self.queue_stale = true;
    }

    /// In shuffle mode, Spotify plays Melodia's list in a random order.
    pub(super) async fn turn_off_shuffle(&mut self, api: &SpotifyClient) {
        if !self.playback.shuffle {
            return;
        }
        match api.set_shuffle(false).await {
            Ok(()) => self.playback.shuffle = false,
            Err(error) => log::warn!("Could not turn shuffle off: {error}"),
        }
    }

    /// Puts the tracks of the playlist or album with the name `name` in the queue at `at`, or
    /// plays them if nothing plays.
    pub(super) async fn queue_tracks(&mut self, name: &str, at: QueueAt, mut tracks: Vec<Track>) {
        if tracks.is_empty() {
            self.sink
                .toast(ToastKind::Error, crate::backend::nothing_to_queue(name));
            return;
        }
        if self.playback.track.is_none() {
            self.run_player_action(PlayerAction::Play { tracks, index: 0 })
                .await;
            return;
        }
        // «Play»: the other tracks go first in the queue, then the first track plays. The queue
        // stays, as with ▶ on a track.
        let play_now = (at == QueueAt::Now).then(|| tracks.remove(0));
        let index = match at {
            QueueAt::Next(index) => index,
            QueueAt::End => self.upcoming.len(),
            QueueAt::Now => 0,
        };
        if !tracks.is_empty() {
            let before = self.upcoming.len();
            let total = tracks.len() + usize::from(play_now.is_some());
            let edit = QueueEdit::InsertMany { index, tracks };
            if self.change_queue(&edit).await {
                let added = self.upcoming.len() - before + usize::from(play_now.is_some());
                if added < total {
                    self.sink.toast(
                        ToastKind::Error,
                        crate::backend::playlist_partly_queued(name, added, total),
                    );
                }
            } else {
                self.toast_queue_full();
            }
        }
        if let Some(track) = play_now {
            self.run_player_action(PlayerAction::Play {
                tracks: vec![track],
                index: 0,
            })
            .await;
        }
        self.emit_queue();
    }
}

/// Spotify's real queue. When few tracks remain, Spotify fills its answer to approximately 20
/// tracks: it repeats them (or the current track), as if they played again. The function cuts the
/// list at the first repetition.
fn without_padding(next: Vec<Track>, current: Option<&str>) -> Vec<Track> {
    let mut seen: HashSet<String> = current.into_iter().map(str::to_owned).collect();
    next.into_iter()
        .take_while(|track| seen.insert(track.uri.clone()))
        .collect()
}

/// True if `next`, the tracks that the page tells Spotify plays next (only the first two or
/// three), are the first tracks of `upcoming`. An empty `next` agrees only with an empty queue.
fn agrees_with_page(upcoming: &[Track], next: &[String]) -> bool {
    if next.is_empty() {
        return upcoming.is_empty();
    }
    next.len() <= upcoming.len()
        && next
            .iter()
            .zip(upcoming)
            .all(|(uri, track)| *uri == track.uri)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::live::test_support::{Fixture, NO_SERVER, client, playing};
    use crate::model::PlaybackSnapshot;
    use crate::test_data::track as song;

    fn uris(tracks: &[Track]) -> Vec<&str> {
        tracks.iter().map(|t| t.uri.as_str()).collect()
    }

    #[test]
    fn the_page_agrees_only_with_the_first_tracks_of_the_queue() {
        let queue = [song("b", "Under Pressure"), song("c", "Innuendo")];
        let next = |ids: &[&str]| -> Vec<String> {
            ids.iter().map(|id| format!("spotify:track:{id}")).collect()
        };
        assert!(agrees_with_page(&queue, &next(&["b"])));
        assert!(agrees_with_page(&queue, &next(&["b", "c"])));
        assert!(!agrees_with_page(&queue, &next(&["c"])));
        assert!(!agrees_with_page(&queue, &next(&["b", "c", "d"])));
        assert!(!agrees_with_page(&queue, &[]));
        assert!(agrees_with_page(&[], &[]));
    }

    #[tokio::test]
    async fn a_cleared_queue_hides_the_loaded_track_until_something_plays() {
        let mut fixture = Fixture::new();
        fixture.backend.playback = PlaybackSnapshot {
            is_playing: false,
            ..playing(song("a", "Bohemian Rhapsody"), 30_000, None)
        };
        fixture.backend.upcoming = vec![song("b", "Under Pressure")];
        fixture.backend.clear_queue().await;
        assert_eq!(
            fixture.backend.dismissed.as_deref(),
            Some("spotify:track:a")
        );
        assert!(fixture.backend.queue_owned);
        assert!(fixture.backend.upcoming.is_empty());
        assert_eq!(fixture.backend.playback.track, None);
        assert_eq!(fixture.backend.queue_edits, 1);
    }

    #[tokio::test]
    async fn the_first_edit_makes_the_queue_the_app_s_own() {
        let mut fixture = Fixture::new();
        fixture.backend.playback = PlaybackSnapshot {
            is_playing: false,
            ..playing(song("a", "Bohemian Rhapsody"), 0, None)
        };
        fixture.backend.upcoming = vec![song("b", "Under Pressure")];
        let edit = QueueEdit::Insert {
            index: 0,
            track: song("c", "Innuendo"),
        };
        assert!(fixture.backend.change_queue(&edit).await);
        assert!(fixture.backend.queue_owned);
        // Spotify still plays its own list.
        assert_eq!(fixture.backend.plan.next(), Some("spotify:track:b"));
        assert_eq!(
            uris(&fixture.backend.upcoming),
            ["spotify:track:c", "spotify:track:b"]
        );
    }

    #[tokio::test]
    async fn the_check_of_spotify_s_next_track_runs_shortly_before_the_end() {
        let mut fixture = Fixture::new();
        fixture.backend.playback = playing(song("a", "Bohemian Rhapsody"), 50_000, None);
        fixture.backend.schedule_queue_check();
        // Spotify's own queue needs no check.
        assert_eq!(fixture.backend.queue_check_at, None);

        fixture.backend.queue_owned = true;
        let before = Instant::now();
        fixture.backend.schedule_queue_check();
        let wait = fixture.backend.queue_check_at.unwrap() - before;
        let expected = Duration::from_millis(150_000 - ENQUEUE_LEAD_MS);
        let error = wait.abs_diff(expected);
        assert!(error < Duration::from_millis(500), "{wait:?}");
    }

    #[tokio::test]
    async fn the_next_track_is_locked_after_the_app_sends_it_to_spotify_s_queue() {
        let mut fixture = Fixture::new();
        fixture.backend.queue_owned = true;
        fixture.backend.upcoming = vec![song("b", "Under Pressure")];
        assert!(!fixture.backend.next_locked());
        fixture.backend.plan.mark_queued("spotify:track:b".into());
        assert!(fixture.backend.next_locked());
    }

    #[tokio::test]
    async fn the_queue_is_saved_only_with_a_session() {
        let mut fixture = Fixture::new();
        let now = Instant::now();
        fixture
            .backend
            .history
            .observe(Some(&song("a", "Bohemian Rhapsody")), now);
        fixture.backend.save_queue();
        assert_eq!(fixture.backend.saved_queue, None);

        fixture.backend.api = Some(client(NO_SERVER, ""));
        fixture.backend.save_queue();
        assert!(fixture.backend.saved_queue.is_some());
    }

    #[test]
    fn the_padding_of_spotify_s_queue_is_cut() {
        let track = |id: &str| crate::test_data::track(id, id);
        let ids = |tracks: Vec<Track>| tracks.into_iter().map(|t| t.name).collect::<String>();
        let tracks = |ids: &str| {
            ids.chars()
                .map(|id| track(&id.to_string()))
                .collect::<Vec<_>>()
        };
        let current = Some("spotify:track:a");
        // Two tracks remain: Spotify repeats them to fill its answer.
        assert_eq!(ids(without_padding(tracks("bcbcbc"), current)), "bc");
        // No tracks remain: Spotify repeats the current track.
        assert_eq!(ids(without_padding(tracks("aaaa"), current)), "");
        assert_eq!(ids(without_padding(tracks("bcd"), current)), "bcd");
    }
}
