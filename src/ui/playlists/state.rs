//! The playlists and their folders, as the UI knows them. Edits show immediately, and data from
//! before the last edit does not undo them (see «Folders and order» in
//! `docs/playlists-liked.md`).

use std::mem::take;

use crate::model::{Library, LibraryEdit, Playlist, PlaylistEdit, PlaylistsStatus};

#[derive(Default)]
pub struct PlaylistsState {
    status: PlaylistsStatus,
    /// The folders and order of the playlists. Until the user (or the backend, with
    /// [`Self::on_library`]) arranges them, it follows Spotify's order (`library_custom` false).
    library: Library,
    library_custom: bool,
    /// The number of library edits sent. Libraries from before them are old. The UI shows lists
    /// that load in the meantime with its own library.
    library_edits_sent: u64,
    /// The number of playlist edits sent. Track lists from before them are old.
    playlist_edits_sent: u64,
}

impl PlaylistsState {
    pub fn status(&self) -> &PlaylistsStatus {
        &self.status
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    /// The playlists, if they are loaded.
    pub fn loaded(&self) -> Option<&[Playlist]> {
        match &self.status {
            PlaylistsStatus::Loaded(playlists) => Some(playlists),
            _ => None,
        }
    }

    /// The playlist `id`, if it is in the list.
    pub fn get(&self, id: &str) -> Option<&Playlist> {
        self.loaded()?.iter().find(|p| p.id == id)
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut Playlist> {
        match &mut self.status {
            PlaylistsStatus::Loaded(playlists) => playlists.iter_mut().find(|p| p.id == id),
            _ => None,
        }
    }

    /// `playlist` as it is in the list now. Its count can change after a request.
    pub fn refresh(&self, playlist: &mut Playlist) {
        if let Some(listed) = self.get(&playlist.id) {
            playlist.clone_from(listed);
        }
    }

    /// The user logged out. The count of playlist edits stays: the backend continues its own.
    pub fn on_logged_out(&mut self) {
        *self = Self {
            playlist_edits_sent: self.playlist_edits_sent,
            ..Self::default()
        };
    }

    pub fn on_status(&mut self, status: PlaylistsStatus) {
        self.status = status;
        if !self.library_custom && self.loaded().is_some() {
            self.library = Library::default();
        }
        self.arrange();
    }

    /// The backend sends `library`, which includes the first `edits` edits.
    pub fn on_library(&mut self, library: Library, edits: u64) {
        // A library from before the last edit would undo that edit on the screen.
        if edits >= self.library_edits_sent {
            self.library = library;
            self.library_custom = true;
        }
    }

    /// True if a track list that includes the first `edits` edits is from before the last edit. It
    /// would undo that edit on the screen.
    pub fn is_outdated(&self, edits: u64) -> bool {
        edits < self.playlist_edits_sent
    }

    /// The playlist `id` has `total` tracks. A different app can add or remove tracks.
    pub fn on_total(&mut self, id: &str, total: u32) {
        if let Some(playlist) = self.get_mut(id) {
            playlist.total = total;
        }
    }

    /// The UI sends an edit of the tracks of the playlist `id`.
    pub fn on_edit(&mut self, id: &str, edit: &PlaylistEdit) {
        if let Some(playlist) = self.get_mut(id).filter(|p| p.editable) {
            playlist.total = edit.total_after(playlist.total);
        }
        self.playlist_edits_sent += 1;
    }

    /// The UI sends a new name of the playlist `id`.
    pub fn on_rename(&mut self, id: &str, name: &str) {
        if let Some(playlist) = self.get_mut(id) {
            name.clone_into(&mut playlist.name);
        }
    }

    /// The UI sends an edit of the folders or of the order.
    pub fn on_library_edit(&mut self, edit: &LibraryEdit) {
        self.library.apply(edit);
        self.library_custom = true;
        self.library_edits_sent += 1;
        self.arrange();
    }

    fn arrange(&mut self) {
        if let PlaylistsStatus::Loaded(playlists) = &mut self.status {
            *playlists = self.library.arrange(take(playlists));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_data::{playlist, track};

    fn loaded() -> PlaylistsState {
        let mut state = PlaylistsState::default();
        state.on_status(PlaylistsStatus::Loaded(vec![
            playlist("favorites", "Favorites"),
            playlist("running", "Running"),
        ]));
        state
    }

    fn create_folder(name: &str) -> LibraryEdit {
        LibraryEdit::CreateFolder {
            id: "folder-1".into(),
            name: name.into(),
            parent: None,
        }
    }

    fn append() -> PlaylistEdit {
        PlaylistEdit::Append {
            tracks: vec![track("1", "Under Pressure"), track("2", "Innuendo")],
        }
    }

    #[test]
    fn a_library_from_before_the_last_edit_is_ignored() {
        let mut state = loaded();
        state.on_library_edit(&create_folder("Festivals"));
        state.on_library(Library::default(), 0);
        assert!(state.library().folder("folder-1").is_some());
        state.on_library(Library::default(), 1);
        assert!(state.library().folder("folder-1").is_none());
    }

    #[test]
    fn the_folders_stay_when_the_playlists_load_again() {
        let mut state = loaded();
        state.on_library_edit(&create_folder("Festivals"));
        state.on_status(PlaylistsStatus::Loaded(vec![playlist(
            "running", "Running",
        )]));
        assert!(state.library().folder("folder-1").is_some());
        assert_eq!(state.library().playlist_ids(), ["running"]);
    }

    #[test]
    fn a_failed_load_keeps_the_folders_that_the_user_made() {
        let mut state = loaded();
        state.on_library_edit(&create_folder("Festivals"));
        state.on_status(PlaylistsStatus::Failed("no connection".into()));
        assert!(state.loaded().is_none());
        assert!(state.library().folder("folder-1").is_some());
    }

    #[test]
    fn an_edit_changes_the_count_and_makes_older_track_lists_outdated() {
        let mut state = loaded();
        assert!(!state.is_outdated(0));
        state.on_edit("running", &append());
        assert_eq!(state.get("running").unwrap().total, 2);
        assert!(state.is_outdated(0));
        assert!(!state.is_outdated(1));
    }

    #[test]
    fn a_playlist_of_another_user_keeps_its_count() {
        let mut state = PlaylistsState::default();
        state.on_status(PlaylistsStatus::Loaded(vec![Playlist {
            editable: false,
            ..playlist("pablo", "Pablo's songs")
        }]));
        state.on_edit("pablo", &append());
        assert_eq!(state.get("pablo").unwrap().total, 0);
    }

    #[test]
    fn a_waiting_request_gets_the_latest_name_and_count() {
        let mut state = loaded();
        let mut waiting = playlist("running", "Running");
        state.on_rename("running", "Marathon");
        state.on_total("running", 7);
        state.refresh(&mut waiting);
        assert_eq!((waiting.name.as_str(), waiting.total), ("Marathon", 7));
    }

    #[test]
    fn a_logout_forgets_the_playlists_but_not_the_count_of_edits() {
        let mut state = loaded();
        state.on_library_edit(&create_folder("Festivals"));
        state.on_edit("running", &append());
        state.on_logged_out();
        assert!(state.loaded().is_none());
        assert!(state.library().is_empty());
        assert!(state.is_outdated(0));
        state.on_library(Library::from_order(&["running".into()]), 0);
        assert_eq!(state.library().playlist_ids(), ["running"]);
    }
}
