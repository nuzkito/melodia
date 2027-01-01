//! The simulated playback and the queue: the clock, the end of a track, next and previous. The
//! edits of the queue have the same rules as in the live backend.

use std::time::Instant;

use super::Demo;
use super::devices::PHONE_DEVICE;
use crate::backend::protocol::{Event, QueueAt, ToastKind};
use crate::model::{PlaybackSnapshot, QueueEdit, QueueSnapshot, Track};
use crate::playback::{ENQUEUE_LEAD_MS, PlayerAction, RESTART_THRESHOLD_MS, predict};

impl Demo {
    pub(super) fn play_track(&mut self, track: Track) {
        self.play(PlayerAction::Play {
            tracks: vec![track],
            index: 0,
        });
    }

    pub(super) fn clear_queue(&mut self) {
        self.queue_edits += 1;
        self.history.clear();
        self.current = None;
        self.next.clear();
        self.is_playing = false;
        self.progress_ms = 0;
        self.next_locked = false;
        self.emit_all();
    }

    pub(super) fn queue_playlist(&mut self, id: &str, index: usize) {
        let Some((playlist, tracks)) = self.usable_playlist(id).cloned() else {
            return;
        };
        self.queue_tracks(&playlist.name, QueueAt::Next(index), tracks);
    }

    /// Puts the tracks of the album `id` (with the name `name`) in the queue.
    pub(super) fn queue_album(&mut self, id: &str, name: &str, at: QueueAt) {
        let tracks = self.album_tracks(id);
        self.queue_tracks(name, at, tracks);
    }

    /// Puts the tracks of the playlist or album with the name `name` in the queue at `at`, or
    /// plays them if nothing plays.
    fn queue_tracks(&mut self, name: &str, at: QueueAt, mut tracks: Vec<Track>) {
        if tracks.is_empty() {
            self.sink
                .toast(ToastKind::Error, crate::backend::nothing_to_queue(name));
        } else if self.current.is_none() {
            self.play(PlayerAction::Play { tracks, index: 0 });
        } else {
            // «Play»: the other tracks go first in the queue, then the first track plays, as in
            // the real backend.
            let play_now = (at == QueueAt::Now).then(|| tracks.remove(0));
            let index = match at {
                QueueAt::Next(index) => index,
                QueueAt::End => self.next.len(),
                QueueAt::Now => 0,
            };
            if !tracks.is_empty() {
                let before = self.next.len();
                let total = tracks.len() + usize::from(play_now.is_some());
                if self.apply_edit(&QueueEdit::InsertMany { index, tracks }) {
                    let added = self.next.len() - before + usize::from(play_now.is_some());
                    if added < total {
                        self.sink.toast(
                            ToastKind::Error,
                            crate::backend::playlist_partly_queued(name, added, total),
                        );
                    }
                } else {
                    self.sink
                        .toast(ToastKind::Error, crate::backend::queue_full());
                }
            }
            if let Some(track) = play_now {
                self.play(PlayerAction::Play {
                    tracks: vec![track],
                    index: 0,
                });
            }
        }
        self.emit_all();
    }

    pub(super) fn tick(&mut self) {
        self.sync_clock();
        if !self.logged_in || !self.is_playing {
            return;
        }
        let duration = self.current.as_ref().map_or(0, |t| t.duration_ms);
        if self.progress_ms >= duration {
            self.advance();
            self.emit_all();
        } else if !self.next_locked
            && !self.next.is_empty()
            && duration - self.progress_ms <= ENQUEUE_LEAD_MS
        {
            self.next_locked = true;
            self.emit_queue();
        }
    }

    /// Applies `edit` to the queue. Returns true if the queue changed.
    pub(super) fn apply_edit(&mut self, edit: &QueueEdit) -> bool {
        let fixed = self.fixed();
        let mut previous = self.history.entries().to_vec();
        if !edit.apply(&mut previous, self.current.as_ref(), &mut self.next, fixed) {
            return false;
        }
        self.history.set_entries(previous);
        true
    }

    /// The number of upcoming tracks that cannot move (see `QueueEdit::apply`).
    fn fixed(&self) -> usize {
        usize::from(self.next_locked && !self.next.is_empty())
    }

    /// Moves the simulated playback position forward to now.
    pub(super) fn sync_clock(&mut self) {
        let now = Instant::now();
        if self.is_playing {
            self.progress_ms += now.duration_since(self.clock).as_millis() as u64;
        }
        self.clock = now;
    }

    pub(super) fn advance(&mut self) {
        self.next_locked = false;
        self.progress_ms = 0;
        if self.next.is_empty() {
            // The queue stops here: the demo adds nothing more, and the music stops.
            self.history.finish();
            self.current = None;
            self.is_playing = false;
            return;
        }
        let next = self.next.remove(0);
        self.history.observe(Some(&next), Instant::now());
        self.current = Some(next);
    }

    pub(super) fn go_back(&mut self) {
        let now = Instant::now();
        let previous = self.history.last_played().cloned();
        match previous {
            Some(previous) if self.progress_ms <= RESTART_THRESHOLD_MS => {
                if let Some(current) = self.current.take() {
                    self.next.insert(0, current);
                }
                self.history.hint_back(now);
                self.history.observe(Some(&previous), now);
                self.current = Some(previous);
            }
            _ => {}
        }
        self.progress_ms = 0;
        self.is_playing = self.current.is_some();
        self.next_locked = false;
    }

    /// Plays a track with the same queue rules as the live backend.
    pub(super) fn play(&mut self, action: PlayerAction) {
        let state = self.snapshot();
        let prediction = predict(&state, &self.history, &self.next, &action, Instant::now());
        if let Some(change) = prediction.and_then(|p| p.queue) {
            self.current = change.history.current().cloned();
            self.history = change.history;
            self.next = change.next;
            self.progress_ms = 0;
            self.is_playing = true;
            self.next_locked = false;
        }
    }

    fn snapshot(&self) -> PlaybackSnapshot {
        PlaybackSnapshot {
            track: self.current.clone(),
            is_playing: self.is_playing,
            progress_ms: self.progress_ms,
            measured_at: self.clock,
            // When the music is on the phone, the UI shows nothing (see `go_to_phone`).
            device: self
                .devices()
                .into_iter()
                .find(|d| d.is_active && d.id != PHONE_DEVICE),
            shuffle: false,
        }
    }

    pub(super) fn emit_playback(&self) {
        self.sink.send(Event::Playback(self.snapshot()));
    }

    pub(super) fn emit_queue(&self) {
        self.sink.send(Event::Queue(QueueSnapshot {
            previous: self.history.entries().to_vec(),
            current: self.current.clone(),
            next: self.next.clone(),
            edits: self.queue_edits,
            next_locked: self.fixed() == 1,
        }));
    }

    pub(super) fn emit_all(&self) {
        self.emit_playback();
        self.emit_queue();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::demo::test_support::Fixture;

    #[test]
    fn next_plays_the_first_track_of_the_queue() {
        let mut fixture = Fixture::logged_in();
        assert_eq!(fixture.current(), Some("Harbor Song"));
        fixture.demo.advance();
        assert_eq!(fixture.current(), Some("Rust"));
        assert_eq!(fixture.next()[..2], ["Neon", "Fog"]);
        let previous = fixture.demo.history.last_played().map(|t| t.name.as_str());
        assert_eq!(previous, Some("Harbor Song"));
    }

    #[test]
    fn the_music_stops_after_the_last_track_of_the_queue() {
        let mut fixture = Fixture::logged_in();
        fixture.demo.next.clear();
        fixture.demo.advance();
        assert_eq!(fixture.current(), None);
        assert!(!fixture.demo.is_playing);
    }

    #[test]
    fn previous_restarts_the_track_after_its_first_seconds() {
        let mut fixture = Fixture::logged_in();
        fixture.demo.advance();
        fixture.demo.progress_ms = RESTART_THRESHOLD_MS + 1;
        fixture.demo.go_back();
        assert_eq!(fixture.current(), Some("Rust"));
        assert_eq!(fixture.demo.progress_ms, 0);

        fixture.demo.go_back();
        assert_eq!(fixture.current(), Some("Harbor Song"));
        assert_eq!(fixture.next()[0], "Rust");
    }

    #[test]
    fn the_next_track_is_locked_near_the_end_of_the_current_track() {
        let mut fixture = Fixture::logged_in();
        let duration = fixture.demo.current.as_ref().unwrap().duration_ms;
        fixture.demo.progress_ms = duration - ENQUEUE_LEAD_MS + 1_000;
        fixture.demo.clock = Instant::now();
        fixture.demo.tick();
        assert!(fixture.demo.next_locked);
        let locked = fixture.events().into_iter().any(|event| {
            matches!(
                event,
                Event::Queue(QueueSnapshot {
                    next_locked: true,
                    ..
                })
            )
        });
        assert!(locked);
    }

    #[test]
    fn a_track_that_ends_starts_the_next_track() {
        let mut fixture = Fixture::logged_in();
        let duration = fixture.demo.current.as_ref().unwrap().duration_ms;
        fixture.demo.progress_ms = duration;
        fixture.demo.tick();
        assert_eq!(fixture.current(), Some("Rust"));
        assert_eq!(fixture.demo.progress_ms, 0);
    }

    #[test]
    fn play_on_an_album_plays_its_first_track_and_queues_the_others() {
        let mut fixture = Fixture::logged_in();
        fixture
            .demo
            .queue_album("demo-tides", "Tides", QueueAt::Now);
        assert_eq!(fixture.current(), Some("Tides"));
        assert_eq!(
            fixture.next()[..3],
            ["Southern Lighthouse", "Salt and Copper", "August Nights"]
        );
    }

    #[test]
    fn an_album_with_no_tracks_puts_nothing_in_the_queue() {
        let mut fixture = Fixture::logged_in();
        let before = fixture.demo.next.len();
        fixture
            .demo
            .queue_album("demo-unknown", "Unknown", QueueAt::End);
        assert_eq!(
            fixture.toasts(),
            [crate::backend::nothing_to_queue("Unknown")]
        );
        assert_eq!(fixture.demo.next.len(), before);
    }

    #[test]
    fn an_album_plays_if_nothing_plays() {
        let mut fixture = Fixture::logged_in();
        fixture.demo.current = None;
        fixture.demo.next.clear();
        fixture
            .demo
            .queue_album("demo-tides", "Tides", QueueAt::End);
        assert_eq!(fixture.current(), Some("Tides"));
        assert!(fixture.demo.is_playing);
    }
}
