//! The playlists: the list, the folders and order, the tracks, and the edits. The reads and edits
//! of tracks run in a chain of tasks, and the backend applies their results (`PlaylistJob`).
//! `docs/playlists-liked.md` tells how they work.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::SystemTime;

use tokio::sync::Mutex;

use super::LiveBackend;
use super::liked::LikedChange;
use super::playlist_requests::{
    apply_playlist_edit, fetch_playlists, playlist_has, playlist_has_any, read_playlist,
};
use super::session::has_playlist_scopes;
use crate::backend::playlist_sync::{PlanError, PlaylistMirror};
use crate::backend::protocol::{Event, QueueAt, ToastKind};
use crate::model::{LibraryEdit, Playlist, PlaylistEdit, PlaylistsStatus, QueueSnapshot, Track};
use crate::spotify::ApiError;
use crate::util;

/// Playlist work that runs in its own task. The backend applies the result.
pub(super) enum PlaylistJob {
    /// The tracks of `playlist`, to put in the queue at `index`.
    Fetched {
        playlist: Playlist,
        index: usize,
        result: Result<Vec<Track>, ApiError>,
    },
    /// The tracks of the album with the name `name`, to put in the queue at `at`.
    AlbumFetched {
        name: String,
        at: QueueAt,
        result: Result<Vec<Track>, ApiError>,
    },
    /// The tracks of the album with the name `name`, which the user dropped on `playlist`, and the
    /// URIs of the tracks that the playlist already has.
    AlbumForPlaylist {
        playlist: Playlist,
        name: String,
        result: Result<(Vec<Track>, Vec<String>), ApiError>,
    },
    /// The result of the creation in Spotify of a playlist with the name `name`, to show in the
    /// folder `folder`.
    Created {
        name: String,
        folder: Option<String>,
        result: Result<Playlist, ApiError>,
    },
    /// The result of the change of the name of `playlist` to `name` in Spotify.
    Renamed {
        playlist: Playlist,
        name: String,
        result: Result<(), ApiError>,
    },
    /// The result in Spotify of an edit of the tracks of `playlist`.
    Edited {
        playlist: Playlist,
        edit: PlaylistEdit,
        result: Result<(), EditError>,
    },
    Liked {
        change: LikedChange,
        result: Result<(), ApiError>,
    },
}

#[derive(Debug)]
pub(super) enum EditError {
    Api(ApiError),
    Plan(PlanError),
}

impl From<ApiError> for EditError {
    fn from(error: ApiError) -> Self {
        Self::Api(error)
    }
}

/// The playlists with known entries (id → entries), to change the indices of the UI into Spotify
/// positions.
pub(super) type Mirrors = Arc<Mutex<HashMap<String, PlaylistMirror>>>;

/// The values that the playlists edited with success must show (id → value).
#[derive(Default)]
pub(super) struct Expected {
    pub(super) totals: HashMap<String, u32>,
    pub(super) names: HashMap<String, String>,
    /// New playlists, which Spotify possibly does not list yet.
    pub(super) created: Vec<Playlist>,
}

pub(super) type ExpectedChanges = Arc<std::sync::Mutex<Expected>>;

impl LiveBackend {
    /// Loads the user's playlists in the background.
    pub(super) fn load_playlists(&mut self) {
        let Some(api) = self.api.clone() else {
            return;
        };
        if let Some(task) = self.playlists_task.take() {
            task.abort();
        }
        let sink = self.sink.clone();
        let order = self.playlist_order.clone();
        let expected = self.expected.clone();
        let profile = self.profile.clone();
        self.playlists_task = Some(tokio::spawn(async move {
            let status = if has_playlist_scopes(&api.tokens().session().await.scope) {
                match fetch_playlists(&api, &profile, &expected).await {
                    Ok((user, playlists)) => {
                        let arranged = tokio::task::spawn_blocking(move || {
                            let mut order = util::lock(&order);
                            let playlists = order.arrange(&user, playlists);
                            (playlists, order.library().clone(), order.edits())
                        })
                        .await;
                        match arranged {
                            Ok((playlists, library, edits)) => {
                                sink.send(Event::Library { library, edits });
                                PlaylistsStatus::Loaded(playlists)
                            }
                            Err(error) => {
                                log::error!("Could not arrange the playlists: {error}");
                                PlaylistsStatus::Failed(
                                    "Could not reorder your playlists.".to_owned(),
                                )
                            }
                        }
                    }
                    Err(error) => {
                        log::warn!("Could not load the playlists: {error}");
                        PlaylistsStatus::Failed(error.user_message())
                    }
                }
            } else {
                PlaylistsStatus::NeedsReauth
            };
            sink.send(Event::Playlists(status));
        }));
    }

    /// Keeps the user's change to the folders or to the order of the playlists (Spotify cannot
    /// keep them). The UI already shows the change.
    pub(super) fn edit_library(&self, edit: &LibraryEdit) {
        if !util::lock(&self.playlist_order).apply(edit) {
            return;
        }
        // Each save writes the latest order, so the order of the saves is not important.
        let order = self.playlist_order.clone();
        tokio::task::spawn_blocking(move || util::lock(&order).save());
    }

    /// Creates an empty playlist with the name `name`, to show in the folder `folder`. The
    /// backend loads the list again when the playlist exists.
    pub(super) fn create_playlist(&mut self, name: String, folder: Option<String>) {
        let Some(api) = self.api.clone() else {
            return;
        };
        let jobs = self.playlist_tx.clone();
        self.chain_playlist_task(async move {
            let result = api.create_playlist(&name).await;
            let _ = jobs.send(PlaylistJob::Created {
                name,
                folder,
                result,
            });
        });
    }

    /// Changes the name of `playlist` to `name`. The UI already shows the new name. If the change
    /// fails, the backend loads the playlists again.
    pub(super) fn rename_playlist(&mut self, playlist: Playlist, name: String) {
        let Some(api) = self.api.clone() else {
            return;
        };
        let jobs = self.playlist_tx.clone();
        self.chain_playlist_task(async move {
            let result = api.rename_playlist(&playlist.id, &name).await;
            let _ = jobs.send(PlaylistJob::Renamed {
                playlist,
                name,
                result,
            });
        });
    }

    /// Loads the tracks of `playlist` to put them in the queue at `index`.
    pub(super) fn fetch_playlist(&self, playlist: Playlist, index: usize) {
        let Some(api) = self.api.clone() else {
            return;
        };
        let jobs = self.playlist_tx.clone();
        tokio::spawn(async move {
            let result = api
                .playlist_tracks(&playlist.id, QueueSnapshot::MAX_NEXT)
                .await;
            let _ = jobs.send(PlaylistJob::Fetched {
                playlist,
                index,
                result,
            });
        });
    }

    /// Reads the album `id` (with the name `name`) to put its tracks in the queue at `at`.
    pub(super) fn fetch_album(&self, id: String, name: String, at: QueueAt) {
        let Some(api) = self.api.clone() else {
            return;
        };
        let jobs = self.playlist_tx.clone();
        if let Some(album) = util::lock(&self.cache).album(&id, SystemTime::now()) {
            let _ = jobs.send(PlaylistJob::AlbumFetched {
                name,
                at,
                result: Ok(album.tracks),
            });
            return;
        }
        let cache = Arc::clone(&self.cache);
        tokio::spawn(async move {
            let result = api.album(&id).await.map(|album| {
                let tracks = album.tracks.clone();
                util::lock(&cache).store_album(album, SystemTime::now());
                tracks
            });
            let _ = jobs.send(PlaylistJob::AlbumFetched { name, at, result });
        });
    }

    /// Runs `work` after the reads and edits of playlists that the backend sent before.
    fn chain_playlist_task(&mut self, work: impl Future<Output = ()> + Send + 'static) {
        let previous = self.playlist_chain.take();
        self.playlist_chain = Some(tokio::spawn(async move {
            if let Some(previous) = previous {
                let _ = previous.await;
            }
            work.await;
        }));
    }

    /// Loads the tracks of `playlist` to show them in the playlist panel, if the backend did not
    /// read them recently (see `ResponseCache::playlist_tracks`).
    pub(super) fn load_playlist_tracks(&mut self, playlist: Playlist) {
        let Some(api) = self.api.clone() else {
            return;
        };
        let edits = self.playlist_edits;
        let cached = util::lock(&self.cache).playlist_tracks(&playlist, SystemTime::now());
        if let Some((tracks, total)) = cached {
            self.sink.send(Event::PlaylistTracks {
                id: playlist.id,
                tracks,
                total,
                edits,
            });
            return;
        }
        let sink = self.sink.clone();
        let mirrors = self.mirrors.clone();
        let cache = Arc::clone(&self.cache);
        self.chain_playlist_task(async move {
            let id = playlist.id.clone();
            match read_playlist(&api, &id).await {
                Ok((mirror, tracks, total)) => {
                    let snapshot = mirror.snapshot.clone();
                    mirrors.lock().await.insert(id.clone(), mirror);
                    util::lock(&cache).store_playlist_tracks(
                        &id,
                        tracks.clone(),
                        total,
                        snapshot,
                        edits,
                        SystemTime::now(),
                    );
                    sink.send(Event::PlaylistTracks {
                        id,
                        tracks,
                        total,
                        edits,
                    });
                }
                Err(error) => {
                    log::warn!("Could not load the tracks of «{}»: {error}", playlist.name);
                    let message = match error {
                        ApiError::Status { status: 403, .. } => {
                            crate::backend::PLAYLIST_NOT_READABLE.to_owned()
                        }
                        error => error.user_message(),
                    };
                    sink.send(Event::PlaylistTracksFailed { id, message });
                }
            }
        });
    }

    /// Adds, moves or removes a track of `playlist` in Spotify. The UI already shows the change.
    /// If the edit fails, the backend reads the tracks again.
    pub(super) fn edit_playlist(&mut self, playlist: Playlist, edit: PlaylistEdit) {
        self.playlist_edits += 1;
        util::lock(&self.cache).playlist_edited(&playlist.id, self.playlist_edits);
        let Some(api) = self.api.clone() else {
            return;
        };
        let mirrors = self.mirrors.clone();
        let jobs = self.playlist_tx.clone();
        self.chain_playlist_task(async move {
            let result = apply_playlist_edit(&api, &mirrors, &playlist.id, &edit).await;
            let _ = jobs.send(PlaylistJob::Edited {
                playlist,
                edit,
                result,
            });
        });
    }

    /// Tells if `playlist` has `track`, after the edits that the backend sent before.
    pub(super) fn find_in_playlist(
        &mut self,
        playlist: Playlist,
        index: Option<usize>,
        track: Track,
    ) {
        let Some(api) = self.api.clone() else {
            return;
        };
        let mirrors = self.mirrors.clone();
        let sink = self.sink.clone();
        self.chain_playlist_task(async move {
            let found = playlist_has(&api, &mirrors, &playlist.id, &track.uri)
                .await
                .unwrap_or_else(|error| {
                    log::warn!(
                        "Could not read «{}» to look for a track: {error}",
                        playlist.name
                    );
                    false
                });
            sink.send(Event::FoundInPlaylist {
                playlist,
                index,
                track,
                found,
            });
        });
    }

    /// Reads the album `id` (with the name `name`) and tells which of its tracks `playlist` has,
    /// after the edits that the backend sent before.
    pub(super) fn find_album_in_playlist(&mut self, playlist: Playlist, id: String, name: String) {
        let Some(api) = self.api.clone() else {
            return;
        };
        let cached = util::lock(&self.cache).album(&id, SystemTime::now());
        let cache = Arc::clone(&self.cache);
        let mirrors = self.mirrors.clone();
        let jobs = self.playlist_tx.clone();
        self.chain_playlist_task(async move {
            let tracks = match cached {
                Some(album) => Ok(album.tracks),
                None => api.album(&id).await.map(|album| {
                    let tracks = album.tracks.clone();
                    util::lock(&cache).store_album(album, SystemTime::now());
                    tracks
                }),
            };
            let result = match tracks {
                Ok(tracks) => {
                    let uris: Vec<String> = tracks.iter().map(|t| t.uri.clone()).collect();
                    let found = playlist_has_any(&api, &mirrors, &playlist.id, &uris)
                        .await
                        .unwrap_or_else(|error| {
                            log::warn!(
                                "Could not read «{}» to look for an album: {error}",
                                playlist.name
                            );
                            Vec::new()
                        });
                    Ok((tracks, found))
                }
                Err(error) => Err(error),
            };
            let _ = jobs.send(PlaylistJob::AlbumForPlaylist {
                playlist,
                name,
                result,
            });
        });
    }

    pub(super) async fn finish_playlist_job(&mut self, job: PlaylistJob) {
        let logged_out_meanwhile = self.api.is_none();
        if logged_out_meanwhile {
            return;
        }
        match job {
            PlaylistJob::AlbumForPlaylist {
                playlist,
                name,
                result,
            } => self.finish_album_search(playlist, name, result),
            PlaylistJob::Created {
                name,
                folder,
                result: Ok(playlist),
            } => self.on_playlist_created(name, folder, playlist),
            PlaylistJob::Created {
                name,
                result: Err(error),
                ..
            } => self.on_playlist_not_created(name, &error),
            PlaylistJob::Renamed {
                playlist,
                name,
                result: Ok(()),
            } => {
                // Spotify can show the old name for some time.
                util::lock(&self.expected).names.insert(playlist.id, name);
            }
            PlaylistJob::Renamed {
                playlist,
                name,
                result: Err(error),
            } => self.on_playlist_not_renamed(&playlist, &name, &error),
            PlaylistJob::Edited {
                playlist,
                edit,
                result: Ok(()),
            } => {
                // Spotify can show the old count for some time, so the backend keeps this count.
                let total = edit.total_after(playlist.total);
                util::lock(&self.expected).totals.insert(playlist.id, total);
                self.load_playlists();
            }
            PlaylistJob::Edited {
                playlist,
                edit,
                result: Err(error),
            } => self.on_playlist_not_edited(playlist, &edit, error),
            PlaylistJob::Fetched {
                playlist,
                index,
                result: Ok(tracks),
            } => {
                self.queue_tracks(&playlist.name, QueueAt::Next(index), tracks)
                    .await;
            }
            PlaylistJob::Fetched {
                playlist,
                result: Err(error),
                ..
            } => self.report_playlist_error(error, &playlist),
            PlaylistJob::AlbumFetched {
                name,
                at,
                result: Ok(tracks),
            } => self.queue_tracks(&name, at, tracks).await,
            PlaylistJob::AlbumFetched {
                name,
                result: Err(error),
                ..
            } => {
                log::warn!("Could not read the album «{name}» to queue it: {error}");
                self.report(error);
            }
            PlaylistJob::Liked { change, result } => self.finish_liked(change, result),
        }
    }

    /// The tracks of an album arrived, with those that are already in `playlist`.
    fn finish_album_search(
        &mut self,
        playlist: Playlist,
        name: String,
        result: Result<(Vec<Track>, Vec<String>), ApiError>,
    ) {
        match result {
            Ok((tracks, found)) => self.sink.send(Event::FoundAlbumInPlaylist {
                playlist,
                name,
                tracks,
                found,
            }),
            Err(error) => {
                log::warn!(
                    "Could not read the album «{name}» to add it to «{}»: {error}",
                    playlist.name
                );
                self.report(error);
            }
        }
    }

    fn on_playlist_created(&mut self, name: String, folder: Option<String>, playlist: Playlist) {
        if let Some(folder) = folder
            && util::lock(&self.playlist_order).place_new(&playlist.id, &folder)
        {
            let order = self.playlist_order.clone();
            tokio::task::spawn_blocking(move || util::lock(&order).save());
        }
        self.sink.send(Event::PlaylistCreated {
            name,
            id: Some(playlist.id.clone()),
        });
        util::lock(&self.expected).created.push(playlist);
        self.load_playlists();
    }

    fn on_playlist_not_created(&self, name: String, error: &ApiError) {
        log::warn!("Could not create the playlist «{name}»: {error}");
        self.sink.toast(
            ToastKind::Error,
            format!("Could not create “{name}”. {}", error.user_message()),
        );
        self.sink.send(Event::PlaylistCreated { name, id: None });
    }

    /// The UI already showed the new name: it goes back to Spotify's name.
    fn on_playlist_not_renamed(&mut self, playlist: &Playlist, name: &str, error: &ApiError) {
        log::warn!(
            "Could not rename the playlist «{}» to «{name}»: {error}",
            playlist.name
        );
        let is_of_other_user = matches!(error, ApiError::Status { status: 403, .. });
        let message = if is_of_other_user {
            format!("Only the creator of “{}” can rename it.", playlist.name)
        } else {
            format!(
                "Could not rename “{}”. {}",
                playlist.name,
                error.user_message()
            )
        };
        self.sink.toast(ToastKind::Error, message);
        util::lock(&self.expected).names.remove(&playlist.id);
        self.load_playlists();
    }

    /// The UI already showed the change: it goes back to what Spotify has.
    fn on_playlist_not_edited(
        &mut self,
        playlist: Playlist,
        edit: &PlaylistEdit,
        error: EditError,
    ) {
        match error {
            EditError::Api(error) => self.report_playlist_error(error, &playlist),
            EditError::Plan(error) => self.sink.toast(
                ToastKind::Error,
                plan_error_message(&error, edit, &playlist),
            ),
        }
        util::lock(&self.expected).totals.remove(&playlist.id);
        self.load_playlists();
        self.load_playlist_tracks(playlist);
    }

    fn report_playlist_error(&mut self, error: ApiError, playlist: &Playlist) {
        log::warn!("Playlist request failed for «{}»: {error}", playlist.name);
        match error {
            ApiError::Status { status: 403, .. } => self.sink.toast(
                ToastKind::Error,
                crate::backend::playlist_not_usable(&playlist.name),
            ),
            error => self.report(error),
        }
    }
}

fn plan_error_message(error: &PlanError, edit: &PlaylistEdit, playlist: &Playlist) -> String {
    let adds_tracks = matches!(
        edit,
        PlaylistEdit::Insert { .. } | PlaylistEdit::Append { .. }
    );
    match error {
        PlanError::LocalFile if adds_tracks => {
            "Local files can't be added to a playlist from here.".to_owned()
        }
        PlanError::LocalFile => {
            "Spotify doesn't let you remove just one copy of a repeated local file from here."
                .to_owned()
        }
        PlanError::Stale => format!(
            "“{}” has changed in Spotify: check the playlist and try again.",
            playlist.name
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::live::test_support::Fixture;
    use crate::backend::protocol::Toast;
    use crate::test_data::track;

    fn favorites() -> Playlist {
        Playlist {
            id: "mine".into(),
            name: "Favorites".into(),
            owner: "Nuria".into(),
            total: 4,
            cover: None,
            editable: true,
            snapshot: None,
        }
    }

    fn forbidden() -> ApiError {
        ApiError::Status {
            status: 403,
            message: "Forbidden".into(),
            reason: None,
        }
    }

    fn offline() -> ApiError {
        ApiError::Network("timeout".into())
    }

    #[tokio::test]
    async fn a_result_that_arrives_after_the_logout_is_ignored() {
        let mut fixture = Fixture::new();
        let job = PlaylistJob::Created {
            name: "Road Trip".into(),
            folder: None,
            result: Err(offline()),
        };
        fixture.backend.finish_playlist_job(job).await;
        assert!(fixture.events().is_empty());
    }

    #[tokio::test]
    async fn a_playlist_that_spotify_could_not_create_shows_a_notice() {
        let mut fixture = Fixture::logged_in("");
        let job = PlaylistJob::Created {
            name: "Road Trip".into(),
            folder: None,
            result: Err(offline()),
        };
        fixture.backend.finish_playlist_job(job).await;
        let message =
            "Could not create “Road Trip”. Can't connect to Spotify. Check your connection.";
        assert_eq!(
            fixture.events(),
            [
                Event::Toast(Toast {
                    kind: ToastKind::Error,
                    message: message.into(),
                }),
                Event::PlaylistCreated {
                    name: "Road Trip".into(),
                    id: None,
                },
            ]
        );
    }

    #[tokio::test]
    async fn a_new_name_is_kept_while_spotify_can_still_show_the_old_name() {
        let mut fixture = Fixture::logged_in("");
        let job = PlaylistJob::Renamed {
            playlist: favorites(),
            name: "Best of".into(),
            result: Ok(()),
        };
        fixture.backend.finish_playlist_job(job).await;
        let expected = util::lock(&fixture.backend.expected);
        assert_eq!(
            expected.names.get("mine").map(String::as_str),
            Some("Best of")
        );
    }

    #[tokio::test]
    async fn only_the_creator_of_a_playlist_can_rename_it() {
        let mut fixture = Fixture::logged_in("");
        util::lock(&fixture.backend.expected)
            .names
            .insert("mine".into(), "Best of".into());
        let job = PlaylistJob::Renamed {
            playlist: favorites(),
            name: "Best of".into(),
            result: Err(forbidden()),
        };
        fixture.backend.finish_playlist_job(job).await;
        assert_eq!(
            fixture.toasts(),
            ["Only the creator of “Favorites” can rename it."]
        );
        assert!(util::lock(&fixture.backend.expected).names.is_empty());
    }

    #[tokio::test]
    async fn the_count_after_a_successful_edit_is_kept_for_the_next_load() {
        let mut fixture = Fixture::logged_in("");
        let job = PlaylistJob::Edited {
            playlist: favorites(),
            edit: PlaylistEdit::Remove {
                index: 0,
                uri: "spotify:track:a".into(),
            },
            result: Ok(()),
        };
        fixture.backend.finish_playlist_job(job).await;
        let expected = util::lock(&fixture.backend.expected);
        assert_eq!(expected.totals.get("mine"), Some(&3));
    }

    #[tokio::test]
    async fn a_local_file_cannot_be_added_to_a_playlist() {
        let mut fixture = Fixture::logged_in("");
        let job = PlaylistJob::Edited {
            playlist: favorites(),
            edit: PlaylistEdit::Insert {
                index: None,
                track: track("a", "Innuendo"),
            },
            result: Err(EditError::Plan(PlanError::LocalFile)),
        };
        fixture.backend.finish_playlist_job(job).await;
        assert_eq!(
            fixture.toasts(),
            ["Local files can't be added to a playlist from here."]
        );
    }

    #[tokio::test]
    async fn a_playlist_that_spotify_does_not_let_the_app_use_shows_a_notice() {
        let mut fixture = Fixture::logged_in("");
        let job = PlaylistJob::Fetched {
            playlist: favorites(),
            index: 0,
            result: Err(forbidden()),
        };
        fixture.backend.finish_playlist_job(job).await;
        assert_eq!(
            fixture.toasts(),
            [crate::backend::playlist_not_usable("Favorites")]
        );
    }

    #[tokio::test]
    async fn an_empty_album_puts_nothing_in_the_queue() {
        let mut fixture = Fixture::logged_in("");
        let job = PlaylistJob::AlbumFetched {
            name: "Innuendo".into(),
            at: QueueAt::End,
            result: Ok(Vec::new()),
        };
        fixture.backend.finish_playlist_job(job).await;
        assert_eq!(
            fixture.toasts(),
            [crate::backend::nothing_to_queue("Innuendo")]
        );
        assert!(fixture.backend.upcoming.is_empty());
    }

    #[tokio::test]
    async fn an_edit_without_a_session_still_counts() {
        let mut fixture = Fixture::new();
        let edit = PlaylistEdit::Remove {
            index: 0,
            uri: "spotify:track:a".into(),
        };
        fixture.backend.edit_playlist(favorites(), edit);
        assert_eq!(fixture.backend.playlist_edits, 1);
        assert!(fixture.jobs.try_recv().is_err());
    }

    #[tokio::test]
    async fn the_result_of_a_new_playlist_comes_back_to_the_backend() {
        let mut fixture = Fixture::logged_in("");
        fixture.backend.create_playlist("Road Trip".into(), None);
        let job = fixture.jobs.recv().await.unwrap();
        assert!(matches!(
            job,
            PlaylistJob::Created { name, result: Err(_), .. } if name == "Road Trip"
        ));
    }
}
