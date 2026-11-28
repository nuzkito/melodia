//! The commands that the app sends to the backend. When the result is clear, the interface shows
//! it in the same frame.

use super::MusicApp;
use crate::backend::Command;
use crate::model::{Playlist, PlaylistEdit};
use crate::ui::playlist_adds::{PlaylistAdd, PlaylistAdds};

impl MusicApp {
    /// Sends a command from the views. To add a track to a playlist that possibly has it already,
    /// it first waits for that information.
    pub(super) fn dispatch(&mut self, command: Command, time: f64) {
        match command {
            Command::EditPlaylist {
                playlist,
                edit: PlaylistEdit::Insert { index, track },
            } if playlist.editable => {
                let add = PlaylistAdd {
                    playlist,
                    index,
                    track,
                };
                match self.has_track(&add.playlist, &add.track.uri) {
                    Some(true) => self.playlist_adds.ask(add),
                    Some(false) => self.send(PlaylistAdds::command(add), time),
                    None => self.backend.send(Command::FindInPlaylist {
                        playlist: add.playlist,
                        index: add.index,
                        track: add.track,
                    }),
                }
            }
            command => self.send(command, time),
        }
    }

    /// True if `playlist` has the track `uri`, if this is known here.
    pub(super) fn has_track(&self, playlist: &Playlist, uri: &str) -> Option<bool> {
        if self.playlist_adds.was_added(&playlist.id, uri) {
            return Some(true);
        }
        self.middle.playlist_tracks.has(playlist, uri)
    }

    /// Sends a command. When the result is clear, it first updates the local state, so that the
    /// interface changes in the same frame.
    pub(super) fn send(&mut self, command: Command, time: f64) {
        match &command {
            Command::Pause => self.player.on_playing(false),
            Command::Resume => self.player.on_playing(true),
            Command::Seek { position_ms } => self.player.on_seek(*position_ms),
            Command::SetVolume { percent } => self.player.on_volume(*percent),
            // The queue tells it if the track goes out of view.
            Command::AddToQueue { .. } => self.queue_view.expect_arrival(),
            Command::EditQueue(edit) => self.queue.on_edit(edit),
            Command::ClearQueue => {
                self.queue.on_clear();
                self.player.on_clear();
            }
            Command::EditPlaylist { playlist, edit } => {
                self.show_playlist_edit(playlist, edit, time);
            }
            Command::RenamePlaylist { playlist, name } => {
                // The new name shows in the sidebar and the panel.
                self.middle.playlist_tracks.on_rename(&playlist.id, name);
                self.playlists.on_rename(&playlist.id, name);
            }
            Command::EditLibrary(edit) => self.playlists.on_library_edit(edit),
            // The heart fills (or empties).
            Command::SetLiked { track, liked } => self.liked.on_toggle(&track.uri, *liked),
            _ => {}
        }
        self.backend.send(command);
    }

    /// The track shows in its new position (or goes away), and the count of the playlist changes.
    fn show_playlist_edit(&mut self, playlist: &Playlist, edit: &PlaylistEdit, time: f64) {
        let id = &playlist.id;
        self.middle.playlist_tracks.on_edit(playlist, edit);
        self.playlists.on_edit(id, edit);
        // Dropped on the sidebar: its row shows a ✓.
        let dropped_on_row = match edit {
            PlaylistEdit::Insert { index, track } => {
                self.playlist_adds.on_added(id, &track.uri);
                index.is_none()
            }
            PlaylistEdit::Append { tracks } => {
                for track in tracks {
                    self.playlist_adds.on_added(id, &track.uri);
                }
                true
            }
            PlaylistEdit::Remove { uri, .. } => {
                self.playlist_adds.on_removed(id, uri);
                false
            }
            PlaylistEdit::Move { .. } => false,
        };
        if dropped_on_row && playlist.editable {
            self.playlists_view.on_added(id, time);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{self, CommandReceiver};
    use crate::model::PlaylistsStatus;
    use crate::test_data::{playlist, track};

    /// The app with the empty playlist «Running», and the commands that it sends.
    fn app() -> (MusicApp, CommandReceiver) {
        let (handle, _, commands) = backend::channel(|| {});
        let mut app = MusicApp::new(handle, false);
        let running = vec![playlist("running", "Running")];
        app.playlists.on_status(PlaylistsStatus::Loaded(running));
        (app, commands)
    }

    fn insert() -> Command {
        Command::EditPlaylist {
            playlist: playlist("running", "Running"),
            edit: PlaylistEdit::Insert {
                index: None,
                track: track("1", "Innuendo"),
            },
        }
    }

    #[test]
    fn an_add_to_a_playlist_that_is_not_read_asks_the_backend_first() {
        let (mut app, mut commands) = app();
        app.dispatch(insert(), 0.0);
        let sent = commands.try_recv().unwrap();
        assert!(matches!(sent, Command::FindInPlaylist { .. }));
        assert_eq!(app.playlists.get("running").unwrap().total, 0);
    }

    #[test]
    fn a_second_add_of_the_same_song_asks_the_user() {
        let (mut app, mut commands) = app();
        app.send(insert(), 0.0);
        assert_eq!(app.playlists.get("running").unwrap().total, 1);
        assert_eq!(commands.try_recv().unwrap(), insert());
        app.dispatch(insert(), 0.0);
        assert!(app.playlist_adds.is_asking());
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn a_clear_empties_the_queue_and_the_player() {
        let (mut app, _commands) = app();
        app.player.playback.track = Some(track("1", "Innuendo"));
        app.send(Command::ClearQueue, 0.0);
        assert!(!app.player.has_track());
        assert!(app.queue.snapshot().current.is_none());
    }
}
