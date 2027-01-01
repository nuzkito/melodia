//! The demo's playlists: the list, the folders and order, the tracks and the edits.

use super::Demo;
use super::catalog::{DEMO_COVER_PREFIX, slug};
use crate::backend::protocol::{Event, ToastKind};
use crate::model::{Folder, Library, LibraryItem, Playlist, PlaylistEdit, PlaylistsStatus, Track};

/// (name, owner, editable, catalog indices). «Summer Hits» is of a different user. As with
/// Spotify, the user can see it but cannot use it.
pub(super) const PLAYLISTS: &[(&str, &str, bool, &[usize])] = &[
    ("Favorites", "Guest", true, &[0, 4, 8, 12, 16, 19]),
    ("Running", "Guest", true, &[5, 9, 23, 24, 25, 27]),
    ("Calm", "Guest", true, &[13, 14, 17, 18, 26]),
    ("Saved for later", "Guest", true, &[]),
    ("Summer Hits", "Spotify", false, &[23, 24, 25, 21]),
    ("Coast to Coast", "Guest", true, &[23, 30, 9, 20, 5, 26]),
    ("Main Stage", "Guest", true, &[10, 23, 4, 33, 7, 24]),
    ("Sunset Sessions", "Guest", true, &[20, 19, 14, 26, 31]),
    ("Night Drive", "Guest", true, &[10, 6, 34, 28, 11]),
    ("Headliners", "Guest", true, &[33, 9, 24, 4, 16, 22]),
];

/// The folders of the library at the start: their names, their positions in the first level and
/// the indices in [`PLAYLISTS`] of their playlists. The cover of the first playlist gives the
/// folder its color.
const FOLDERS: &[(&str, usize, &[usize])] =
    &[("Festivals", 0, &[9, 6, 7]), ("Road Trips", 6, &[5, 8])];

pub(super) const DEMO_USER: &str = "demo";

fn playlist_id(index: usize) -> String {
    format!("demo-playlist-{index}")
}

/// The playlists of [`PLAYLISTS`] in their order, with [`FOLDERS`] at their positions.
pub(super) fn start_library() -> Library {
    let in_folder = |i: &usize| FOLDERS.iter().any(|(_, _, inside)| inside.contains(i));
    let playlists = |indices: &mut dyn Iterator<Item = usize>| -> Vec<LibraryItem> {
        indices
            .map(|i| LibraryItem::Playlist(playlist_id(i)))
            .collect()
    };
    let mut items = playlists(&mut (0..PLAYLISTS.len()).filter(|i| !in_folder(i)));
    for (n, (name, position, inside)) in FOLDERS.iter().enumerate() {
        let folder = LibraryItem::Folder(Folder {
            id: format!("folder-{}", n + 1),
            name: (*name).to_owned(),
            items: playlists(&mut inside.iter().copied()),
        });
        items.insert((*position).min(items.len()), folder);
    }
    Library::new(items)
}

impl Demo {
    fn listed_tracks(&self, playlist: &Playlist) -> &[Track] {
        self.playlists
            .iter()
            .find(|(p, _)| p.id == playlist.id)
            .map_or(&[], |(_, tracks)| tracks.as_slice())
    }

    pub(super) fn find_in_playlist(&self, playlist: Playlist, index: Option<usize>, track: Track) {
        let listed = self.listed_tracks(&playlist);
        let found = listed.iter().any(|t| t.uri == track.uri);
        self.sink.send(Event::FoundInPlaylist {
            playlist,
            index,
            track,
            found,
        });
    }

    pub(super) fn find_album_in_playlist(&self, playlist: Playlist, album_id: &str, name: String) {
        let tracks = self.album_tracks(album_id);
        let listed = self.listed_tracks(&playlist);
        let found = tracks
            .iter()
            .filter(|track| listed.iter().any(|t| t.uri == track.uri))
            .map(|track| track.uri.clone())
            .collect();
        self.sink.send(Event::FoundAlbumInPlaylist {
            playlist,
            name,
            tracks,
            found,
        });
    }

    pub(super) fn create_playlists(&mut self) {
        self.playlists = PLAYLISTS
            .iter()
            .enumerate()
            .map(|(i, (name, owner, editable, indices))| {
                let playlist = Playlist {
                    id: playlist_id(i),
                    name: (*name).to_owned(),
                    owner: (*owner).to_owned(),
                    total: indices.len() as u32,
                    cover: Some(format!("{DEMO_COVER_PREFIX}playlist-{}", slug(name))),
                    editable: *editable,
                    snapshot: None,
                };
                let tracks = indices.iter().map(|&i| self.catalog[i].clone()).collect();
                (playlist, tracks)
            })
            .collect();
    }

    /// A new, empty playlist. As in Spotify, it goes at the top (of the folder `folder`, if
    /// there is one).
    pub(super) fn create_playlist(&mut self, name: String, folder: Option<&str>) {
        let id = playlist_id(self.playlists.len());
        if let Some(folder) = folder {
            let _ = self.playlist_order.place_new(&id, folder);
        }
        self.sink.send(Event::PlaylistCreated {
            name: name.clone(),
            id: Some(id.clone()),
        });
        let playlist = Playlist {
            id,
            name,
            owner: "Guest".to_owned(),
            total: 0,
            cover: None,
            editable: true,
            snapshot: None,
        };
        self.playlists.insert(0, (playlist, Vec::new()));
        self.emit_playlists();
    }

    pub(super) fn rename_playlist(&mut self, id: &str, name: String) {
        if let Some((playlist, _)) = self.usable_playlist(id) {
            playlist.name = name;
        }
        // Also when the name cannot change: the UI shows its name again.
        self.emit_playlists();
    }

    pub(super) fn emit_playlists(&mut self) {
        let playlists = self.playlists.iter().map(|(p, _)| p.clone()).collect();
        let playlists = self.playlist_order.arrange(DEMO_USER, playlists);
        self.sink.send(Event::Library {
            library: self.playlist_order.library().clone(),
            edits: self.playlist_order.edits(),
        });
        self.sink
            .send(Event::Playlists(PlaylistsStatus::Loaded(playlists)));
    }

    /// The playlist `id`, if Spotify lets the app use it.
    pub(super) fn usable_playlist(&mut self, id: &str) -> Option<&mut (Playlist, Vec<Track>)> {
        let entry = self.playlists.iter_mut().find(|(p, _)| p.id == id)?;
        if !entry.0.editable {
            self.sink.toast(
                ToastKind::Error,
                crate::backend::playlist_not_usable(&entry.0.name),
            );
            return None;
        }
        Some(entry)
    }

    /// The tracks of the playlist `id`, for the playlist panel.
    pub(super) fn send_playlist_tracks(&self, id: &str) {
        let Some((playlist, tracks)) = self.playlists.iter().find(|(p, _)| p.id == id) else {
            return;
        };
        let id = id.to_owned();
        self.sink.send(if playlist.editable {
            Event::PlaylistTracks {
                id,
                tracks: tracks.clone(),
                total: playlist.total,
                edits: self.playlist_edits,
            }
        } else {
            Event::PlaylistTracksFailed {
                id,
                message: crate::backend::PLAYLIST_NOT_READABLE.to_owned(),
            }
        });
    }

    /// Adds, moves or removes tracks of the playlist `id`.
    pub(super) fn edit_playlist(&mut self, id: &str, edit: &PlaylistEdit) {
        self.playlist_edits += 1;
        let Some((playlist, tracks)) = self.usable_playlist(id) else {
            return;
        };
        if edit.apply(tracks) {
            playlist.total = tracks.len() as u32;
            self.emit_playlists();
        } else {
            // The UI showed a change that is not possible: undo it there.
            self.send_playlist_tracks(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::demo::test_support::Fixture;

    /// «Summer Hits», of a different user.
    const NOT_MINE: &str = "demo-playlist-4";

    fn names(fixture: &Fixture) -> Vec<&str> {
        let playlists = fixture.demo.playlists.iter();
        playlists.map(|(p, _)| p.name.as_str()).collect()
    }

    #[test]
    fn the_library_starts_with_two_folders_at_their_positions() {
        let library = start_library();
        let folders: Vec<_> = library
            .items()
            .iter()
            .enumerate()
            .filter_map(|(position, item)| match item {
                LibraryItem::Folder(folder) => Some((position, folder.name.as_str())),
                LibraryItem::Playlist(_) => None,
            })
            .collect();
        assert_eq!(folders, [(0, "Festivals"), (6, "Road Trips")]);
    }

    #[test]
    fn a_new_playlist_goes_at_the_top() {
        let mut fixture = Fixture::logged_in();
        fixture.demo.create_playlist("Road Trip".into(), None);
        assert_eq!(names(&fixture)[0], "Road Trip");
        let created = Event::PlaylistCreated {
            name: "Road Trip".into(),
            id: Some(format!("demo-playlist-{}", PLAYLISTS.len())),
        };
        assert!(fixture.events().contains(&created));
    }

    #[test]
    fn a_playlist_of_a_different_user_keeps_its_name() {
        let mut fixture = Fixture::logged_in();
        fixture.demo.rename_playlist(NOT_MINE, "Mine now".into());
        assert_eq!(
            fixture.toasts(),
            [crate::backend::playlist_not_usable("Summer Hits")]
        );
        assert!(names(&fixture).contains(&"Summer Hits"));
    }

    #[test]
    fn an_edit_changes_the_count_of_the_playlist() {
        let mut fixture = Fixture::logged_in();
        let track = fixture.demo.catalog[1].clone();
        let edit = PlaylistEdit::Append {
            tracks: vec![track],
        };
        fixture.demo.edit_playlist("demo-playlist-0", &edit);
        assert_eq!(fixture.demo.playlist_edits, 1);
        let favorites = &fixture.demo.playlists[0].0;
        assert_eq!((favorites.name.as_str(), favorites.total), ("Favorites", 7));
    }

    #[test]
    fn the_tracks_of_a_playlist_of_a_different_user_cannot_be_read() {
        let fixture = Fixture::logged_in();
        fixture.demo.send_playlist_tracks(NOT_MINE);
        assert_eq!(
            fixture.events(),
            [Event::PlaylistTracksFailed {
                id: NOT_MINE.into(),
                message: crate::backend::PLAYLIST_NOT_READABLE.into(),
            }]
        );
    }
}
