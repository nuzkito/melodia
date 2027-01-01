//! «Liked Songs»: the hearts. The changes run in a chain of tasks, so they reach Spotify in order.

use std::collections::HashMap;

use super::LiveBackend;
use super::playlists::PlaylistJob;
use super::session::has_library_scopes;
use crate::backend::protocol::{Event, ToastKind};
use crate::model::Track;
use crate::spotify::{ApiError, LIBRARY_BATCH};

/// A change to «Liked Songs» that goes to Spotify.
pub(super) struct LikedChange {
    id: u64,
    track: Track,
    liked: bool,
    /// The UI waits for the result to show it.
    confirm: bool,
}

/// The changes to «Liked Songs» that Spotify did not answer yet.
#[derive(Default)]
pub(super) struct LikedChanges {
    last_id: u64,
    pending_by_uri: HashMap<String, PendingChanges>,
}

struct PendingChanges {
    /// The ID of the newest change of the track.
    newest: u64,
    /// True if the track is in «Liked Songs» in Spotify, after the changes that Spotify answered.
    saved: bool,
}

impl LikedChanges {
    fn start(&mut self, track: Track, liked: bool, confirm: bool) -> LikedChange {
        self.last_id += 1;
        let id = self.last_id;
        self.pending_by_uri
            .entry(track.uri.clone())
            .and_modify(|pending_by_uri| pending_by_uri.newest = id)
            .or_insert(PendingChanges {
                newest: id,
                saved: !liked,
            });
        LikedChange {
            id,
            track,
            liked,
            confirm,
        }
    }

    /// Records the answer to `change`. If it is the newest change of its track, returns the state
    /// of the track in Spotify.
    fn finish(&mut self, change: &LikedChange, accepted: bool) -> Option<bool> {
        let pending_by_uri = self.pending_by_uri.get_mut(&change.track.uri)?;
        if accepted {
            pending_by_uri.saved = change.liked;
        }
        if pending_by_uri.newest != change.id {
            return None;
        }
        let saved = pending_by_uri.saved;
        self.pending_by_uri.remove(&change.track.uri);
        Some(saved)
    }

    /// Forgets the changes, because the session ends.
    pub(super) fn clear(&mut self) {
        self.pending_by_uri.clear();
    }
}

impl LiveBackend {
    /// Reads which of `uris` are in «Liked Songs», in batches, in its own task.
    pub(super) async fn check_liked(&mut self, uris: Vec<String>) {
        let Some(api) = self.api.clone() else {
            return;
        };
        if !has_library_scopes(&api.tokens().session().await.scope) {
            self.sink.send(Event::LikedNeedsReauth);
            return;
        }
        let sink = self.sink.clone();
        self.liked_checks.spawn(async move {
            for batch in uris.chunks(LIBRARY_BATCH) {
                match api.library_contains(batch).await {
                    Ok(saved) => {
                        let states = batch.iter().cloned().zip(saved).collect();
                        sink.send(Event::LikedStates(states));
                    }
                    // This does not need a notice: the hearts stay empty.
                    Err(error) => {
                        log::warn!("Could not check Liked Songs: {error}");
                        return;
                    }
                }
            }
        });
        // Forget the reads that ended.
        while self.liked_checks.try_join_next().is_some() {}
    }

    /// Saves `track` to «Liked Songs» or removes it. Without the permission, the user first
    /// connects the account again.
    pub(super) async fn set_liked(&mut self, track: Track, liked: bool) {
        let Some(api) = self.api.clone() else {
            return;
        };
        if has_library_scopes(&api.tokens().session().await.scope) {
            self.change_liked(track, liked, false).await;
            return;
        }
        self.sink.toast(
            ToastKind::Info,
            "Spotify needs a new permission to save songs. Reconnect your account in the browser.",
        );
        self.liked_after_login = Some((track, liked));
        self.start_login(None);
    }

    /// Sends the change after the changes sent before. With `confirm`, the UI gets the result (it
    /// did not show the change).
    pub(super) async fn change_liked(&mut self, track: Track, liked: bool, confirm: bool) {
        let Some(api) = self.api.clone() else {
            return;
        };
        if !has_library_scopes(&api.tokens().session().await.scope) {
            self.sink.toast(
                ToastKind::Error,
                "Spotify didn't give the permission to save songs.",
            );
            return;
        }
        let jobs = self.playlist_tx.clone();
        let change = self.liked_changes.start(track, liked, confirm);
        let previous = self.liked_chain.take();
        self.liked_chain = Some(tokio::spawn(async move {
            if let Some(previous) = previous {
                let _ = previous.await;
            }
            let uris = [change.track.uri.clone()];
            let result = if change.liked {
                api.save_to_library(&uris).await
            } else {
                api.remove_from_library(&uris).await
            };
            let _ = jobs.send(PlaylistJob::Liked { change, result });
        }));
    }

    /// Applies the result of a change that [`Self::change_liked`] sent. While a newer change of the
    /// track waits, the UI keeps the value of that change.
    pub(super) fn finish_liked(&mut self, change: LikedChange, result: Result<(), ApiError>) {
        let saved = self.liked_changes.finish(&change, result.is_ok());
        let LikedChange {
            track,
            liked,
            confirm,
            ..
        } = change;
        if let Some(saved) = saved
            && (confirm || saved != liked)
        {
            self.sink.send(Event::LikedChanged {
                uri: track.uri,
                liked: saved,
            });
        }
        let Err(error) = result else {
            return;
        };
        log::warn!("Could not change «{}» in Liked Songs: {error}", track.name);
        if error.is_auth_failure() || matches!(error, ApiError::RateLimited(_)) {
            self.report(error);
        } else if saved.is_some_and(|saved| saved != liked) {
            let message = if liked {
                format!("Could not save “{}” to Liked Songs.", track.name)
            } else {
                format!("Could not remove “{}” from Liked Songs.", track.name)
            };
            self.sink.toast(
                ToastKind::Error,
                format!("{message} {}", error.user_message()),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::live::test_support::Fixture;
    use crate::backend::protocol::Toast;
    use crate::test_data::track;

    fn offline() -> Result<(), ApiError> {
        Err(ApiError::Network("timeout".into()))
    }

    #[tokio::test]
    async fn only_a_change_that_the_ui_waits_for_is_confirmed() {
        let mut fixture = Fixture::new();
        let backend = &mut fixture.backend;
        let song = track("a", "Innuendo");
        let confirmed = backend.liked_changes.start(song.clone(), true, true);
        backend.finish_liked(confirmed, Ok(()));
        let shown = backend.liked_changes.start(song.clone(), false, false);
        backend.finish_liked(shown, Ok(()));
        assert_eq!(
            fixture.events(),
            [Event::LikedChanged {
                uri: song.uri,
                liked: true,
            }]
        );
    }

    #[tokio::test]
    async fn a_failed_change_goes_back_to_the_old_value_with_a_notice() {
        let mut fixture = Fixture::new();
        let backend = &mut fixture.backend;
        let song = track("a", "Innuendo");
        let like = backend.liked_changes.start(song.clone(), true, false);
        backend.finish_liked(like, offline());
        let message = "Could not save “Innuendo” to Liked Songs. Can't connect to Spotify. Check your connection.";
        assert_eq!(
            fixture.events(),
            [
                Event::LikedChanged {
                    uri: song.uri,
                    liked: false,
                },
                Event::Toast(Toast {
                    kind: ToastKind::Error,
                    message: message.into(),
                }),
            ]
        );
    }

    #[tokio::test]
    async fn a_failed_change_does_not_undo_a_newer_change_of_the_track() {
        let mut fixture = Fixture::new();
        let backend = &mut fixture.backend;
        let song = track("a", "Innuendo");
        let like = backend.liked_changes.start(song.clone(), true, false);
        let unlike = backend.liked_changes.start(song.clone(), false, false);
        let like_again = backend.liked_changes.start(song, true, false);
        backend.finish_liked(like, offline());
        backend.finish_liked(unlike, Ok(()));
        backend.finish_liked(like_again, Ok(()));
        assert!(fixture.events().is_empty());
    }

    #[tokio::test]
    async fn when_all_the_changes_of_a_track_fail_the_heart_goes_back_to_the_first_value() {
        let mut fixture = Fixture::new();
        let backend = &mut fixture.backend;
        let song = track("a", "Innuendo");
        let like = backend.liked_changes.start(song.clone(), true, false);
        let unlike = backend.liked_changes.start(song.clone(), false, false);
        let like_again = backend.liked_changes.start(song.clone(), true, false);
        backend.finish_liked(like, offline());
        backend.finish_liked(unlike, offline());
        assert!(fixture.events().is_empty());
        fixture.backend.finish_liked(like_again, offline());
        let events = fixture.events();
        assert_eq!(
            events[0],
            Event::LikedChanged {
                uri: song.uri,
                liked: false,
            }
        );
        assert!(matches!(events[1..], [Event::Toast(_)]), "{events:?}");
    }

    #[tokio::test]
    async fn a_like_and_an_unlike_that_both_fail_leave_the_heart_empty() {
        let mut fixture = Fixture::new();
        let backend = &mut fixture.backend;
        let song = track("a", "Innuendo");
        let like = backend.liked_changes.start(song.clone(), true, false);
        let unlike = backend.liked_changes.start(song, false, false);
        backend.finish_liked(like, offline());
        backend.finish_liked(unlike, offline());
        assert!(fixture.events().is_empty());
    }

    #[tokio::test]
    async fn changes_of_different_tracks_are_independent() {
        let mut fixture = Fixture::new();
        let backend = &mut fixture.backend;
        let song = track("a", "Innuendo");
        let like = backend.liked_changes.start(song.clone(), true, false);
        let _other = backend
            .liked_changes
            .start(track("b", "Radio Ga Ga"), true, false);
        backend.finish_liked(like, offline());
        assert_eq!(
            fixture.events()[0],
            Event::LikedChanged {
                uri: song.uri,
                liked: false,
            }
        );
    }

    #[tokio::test]
    async fn a_result_from_before_the_logout_changes_nothing() {
        let mut fixture = Fixture::logged_in("streaming");
        let backend = &mut fixture.backend;
        let like = backend
            .liked_changes
            .start(track("a", "Innuendo"), true, false);
        backend.logout(None);
        let _ = fixture.events();
        fixture.backend.finish_liked(like, offline());
        assert!(fixture.events().is_empty());
    }

    #[tokio::test]
    async fn the_hearts_without_their_permission_ask_to_connect_again() {
        let mut fixture = Fixture::logged_in("streaming");
        fixture
            .backend
            .check_liked(vec!["spotify:track:a".into()])
            .await;
        assert_eq!(fixture.events(), [Event::LikedNeedsReauth]);
    }

    #[tokio::test]
    async fn a_login_that_does_not_give_the_permission_shows_a_notice() {
        let mut fixture = Fixture::logged_in("streaming");
        fixture
            .backend
            .change_liked(track("a", "Innuendo"), true, true)
            .await;
        assert_eq!(
            fixture.toasts(),
            ["Spotify didn't give the permission to save songs."]
        );
        assert!(fixture.backend.liked_chain.is_none());
    }
}
