//! The events of the backend: each goes to the state or to the view that it changes.

use std::collections::HashSet;

use egui::Context;

use super::MusicApp;
use crate::backend::{AuthStatus, Command, Event, ToastKind};
use crate::model::{Playlist, PlaylistEdit, Track};
use crate::ui::devices::DevicesView;
use crate::ui::middle_column::MiddleColumn;
use crate::ui::playlist_adds::{AlbumAdd, PlaylistAdd, PlaylistAdds};
use crate::ui::playlists::PlaylistsView;
use crate::ui::queue::QueueView;

impl MusicApp {
    pub(super) fn process_events(&mut self, ctx: &Context, time: f64, actions: &mut Vec<Command>) {
        while let Some(event) = self.backend.try_recv() {
            self.on_event(event, ctx, time, actions);
        }
    }

    fn on_event(&mut self, event: Event, ctx: &Context, time: f64, actions: &mut Vec<Command>) {
        match event {
            Event::Auth(status) => self.on_auth(status, ctx),
            Event::Profile(profile) => self.profile = Some(profile),
            Event::Playback(playback) => self.player.playback = playback,
            Event::PlayingElsewhere(device) => self.player.elsewhere = device,
            Event::Queue(queue) => self.queue.on_snapshot(queue),
            Event::Devices(devices) => self.player.devices = devices,
            Event::WebPlayer(status) => self.player.web_player = status,
            Event::Library { library, edits } => self.playlists.on_library(library, edits),
            Event::Playlists(status) => {
                self.playlists.on_status(status);
                if let Some(playlists) = self.playlists.loaded() {
                    self.middle.playlist_tracks.on_playlists(playlists, actions);
                }
            }
            Event::PlaylistCreated { name, id } => self.playlists_view.on_created(&name, id),
            Event::PlaylistTracks { id, edits, .. } if self.playlists.is_outdated(edits) => {
                self.middle.playlist_tracks.on_outdated(&id);
            }
            Event::PlaylistTracks {
                id, tracks, total, ..
            } => {
                self.playlist_adds.on_read(&id);
                self.playlists.on_total(&id, total);
                self.middle
                    .playlist_tracks
                    .on_tracks(&id, tracks, total, time);
            }
            Event::PlaylistTracksFailed { id, message } => {
                self.middle.playlist_tracks.on_failed(&id, message);
            }
            Event::FoundInPlaylist {
                playlist,
                index,
                track,
                found,
            } => {
                let add = PlaylistAdd {
                    playlist,
                    index,
                    track,
                };
                self.on_track_for_playlist(add, found, time);
            }
            Event::FoundAlbumInPlaylist {
                playlist,
                name,
                tracks,
                found,
            } => self.on_album_for_playlist(playlist, name, tracks, found, time),
            Event::Album(album) => self.middle.album.on_album(album, time),
            Event::AlbumFailed { id, message } => self.middle.album.on_failed(&id, message),
            Event::Artist(artist) => self.middle.artist.on_artist(artist, time),
            Event::ArtistFailed { id, message } => self.middle.artist.on_failed(&id, message),
            Event::SearchResults(page) => self.middle.search.on_results(page, time),
            Event::SearchFailed {
                query,
                offset,
                message,
            } => self.middle.search.on_search_failed(&query, offset, message),
            Event::ImageLoaded { url, max_px, image } => {
                self.textures.insert(ctx, url, max_px, &image, time);
            }
            Event::ImageFailed { url, max_px } => self.textures.mark_failed(url, max_px, time),
            Event::Toast(toast) => self.toasts.push(toast.kind, toast.message, time),
            Event::LikedStates(states) => self.liked.on_states(states),
            Event::LikedChanged { uri, liked } => self.liked.on_changed(uri, liked),
            Event::LikedNeedsReauth => self.liked.on_needs_reauth(),
            Event::UpdateAvailable(update) => {
                let message = format!("Melodia {} is available", update.version);
                self.toasts.push(ToastKind::Info, message, time);
                self.update = Some(update);
            }
        }
    }

    fn on_auth(&mut self, status: AuthStatus, ctx: &Context) {
        self.login.on_status(&status, ctx);
        // A different account, or new permissions: ask again.
        self.liked.reset();
        if !matches!(status, AuthStatus::LoggedIn { .. }) {
            self.profile = None;
            self.player.elsewhere = None;
            self.middle = MiddleColumn::default();
            self.queue_view = QueueView::default();
            self.devices_view = DevicesView::default();
            self.playlist_adds = PlaylistAdds::default();
        }
        // A new login (for a new permission) keeps them.
        if matches!(status, AuthStatus::LoggedOut { .. }) {
            self.playlists.on_logged_out();
            self.playlists_view = PlaylistsView::default();
        }
        self.auth = status;
    }

    /// The backend looked for the track of `add` in its playlist. The UI adds it, but if the
    /// playlist has it, it first asks the user.
    fn on_track_for_playlist(&mut self, mut add: PlaylistAdd, found: bool, time: f64) {
        self.playlists.refresh(&mut add.playlist);
        // The user can add it from here while the backend looks.
        if found || self.has_track(&add.playlist, &add.track.uri) == Some(true) {
            self.playlist_adds.ask(add);
        } else {
            self.send(PlaylistAdds::command(add), time);
        }
    }

    /// The tracks of the album with the name `name`, dropped on `playlist`, which has the tracks
    /// in `found`. The UI adds them, but if some tracks repeat, it first asks the user.
    fn on_album_for_playlist(
        &mut self,
        mut playlist: Playlist,
        name: String,
        tracks: Vec<Track>,
        found: Vec<String>,
        time: f64,
    ) {
        self.playlists.refresh(&mut playlist);
        if tracks.is_empty() {
            self.toasts.push(
                ToastKind::Error,
                format!("“{name}” has no songs to add."),
                time,
            );
            return;
        }
        // The user can add some from here while the backend looks.
        let repeated: HashSet<String> = tracks
            .iter()
            .filter(|track| {
                found.contains(&track.uri) || self.has_track(&playlist, &track.uri) == Some(true)
            })
            .map(|track| track.uri.clone())
            .collect();
        if repeated.is_empty() {
            self.send(
                Command::EditPlaylist {
                    playlist,
                    edit: PlaylistEdit::Append { tracks },
                },
                time,
            );
        } else {
            self.playlist_adds.ask_album(AlbumAdd {
                playlist,
                name,
                tracks,
                repeated,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend;
    use crate::model::PlaylistsStatus;
    use crate::test_data::{device, playlist, track};

    fn app() -> MusicApp {
        MusicApp::new(backend::channel(|| {}).0, false)
    }

    fn send(app: &mut MusicApp, events: Vec<Event>) {
        for event in events {
            app.on_event(event, &Context::default(), 0.0, &mut Vec::new());
        }
    }

    fn loaded() -> Vec<Event> {
        let running = vec![playlist("running", "Running")];
        vec![
            Event::Playlists(PlaylistsStatus::Loaded(running)),
            Event::PlayingElsewhere(Some(device())),
        ]
    }

    #[test]
    fn a_logout_forgets_the_account() {
        let mut app = app();
        send(&mut app, loaded());
        let logged_out = AuthStatus::LoggedOut {
            client_id: None,
            redirect_uri: "http://127.0.0.1:8898/login".into(),
            error: None,
        };
        send(&mut app, vec![Event::Auth(logged_out)]);
        assert!(app.playlists.loaded().is_none());
        assert!(app.player.elsewhere.is_none());
    }

    #[test]
    fn a_login_for_a_new_permission_keeps_the_playlists() {
        let mut app = app();
        send(&mut app, loaded());
        let waiting = AuthStatus::WaitingForBrowser {
            auth_url: "https://accounts.spotify.com/authorize".into(),
            redirect_uri: "http://127.0.0.1:8898/login".into(),
        };
        send(&mut app, vec![Event::Auth(waiting)]);
        assert!(app.playlists.loaded().is_some());
    }

    #[test]
    fn an_album_with_repeated_songs_asks_first() {
        let mut app = app();
        send(&mut app, loaded());
        let album = |found: Vec<String>| Event::FoundAlbumInPlaylist {
            playlist: playlist("running", "Running"),
            name: "The Works".into(),
            tracks: vec![track("1", "Radio Ga Ga"), track("2", "Hammer to Fall")],
            found,
        };
        send(&mut app, vec![album(vec![])]);
        assert!(!app.playlist_adds.is_asking());
        assert_eq!(app.playlists.get("running").unwrap().total, 2);
        send(&mut app, vec![album(vec!["spotify:track:1".into()])]);
        assert!(app.playlist_adds.is_asking());
    }
}
