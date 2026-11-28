//! The level of the sidebar that shows: the first level or a folder, and its items.

use std::collections::HashMap;

use crate::model::{Folder, Library, LibraryItem, LibraryKey, Playlist};

#[derive(Default)]
pub struct Level {
    /// The folder shown (`None`: the first level).
    folder: Option<String>,
    /// The direction of the last slide of the list: 1 into a folder, -1 out of it.
    slide_dir: f32,
}

impl Level {
    pub fn folder(&self) -> Option<&str> {
        self.folder.as_deref()
    }

    pub fn slide_dir(&self) -> f32 {
        self.slide_dir
    }

    /// The folder that has the folder shown (`None`: the first level).
    pub fn parent(&self, library: &Library) -> Option<String> {
        let path = library.path_to(self.folder()?);
        let parent = path.len().checked_sub(2)?;
        Some(path[parent].id.clone())
    }

    /// The folder shown is gone (deleted, or moved by the user).
    pub fn is_gone(&self, library: &Library) -> bool {
        self.folder()
            .is_some_and(|folder| library.folder(folder).is_none())
    }

    /// Shows the folder `folder` (`None`: the first level). Returns false if it already shows.
    pub fn go_to(&mut self, folder: Option<String>, slide_dir: f32) -> bool {
        if self.folder == folder {
            return false;
        }
        *self = Self { folder, slide_dir };
        true
    }

    /// The items of the level. `playlists` has the playlists by ID.
    pub fn items<'a>(
        &self,
        library: &'a Library,
        playlists: &HashMap<&str, &'a Playlist>,
    ) -> Vec<Shown<'a>> {
        library
            .level(self.folder())
            .unwrap_or_default()
            .iter()
            .filter_map(|item| match item {
                LibraryItem::Playlist(id) => playlists.get(id.as_str()).map(|p| Shown::Playlist(p)),
                LibraryItem::Folder(folder) => Some(Shown::Folder(folder)),
            })
            .collect()
    }
}

/// An item of the level that shows.
#[derive(Clone, Copy)]
pub enum Shown<'a> {
    Playlist(&'a Playlist),
    Folder(&'a Folder),
}

impl Shown<'_> {
    pub fn key(&self) -> LibraryKey {
        match self {
            Self::Playlist(playlist) => LibraryKey::Playlist(playlist.id.clone()),
            Self::Folder(folder) => LibraryKey::Folder(folder.id.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_data::playlist;

    fn folder(id: &str, items: Vec<LibraryItem>) -> LibraryItem {
        LibraryItem::Folder(Folder {
            id: id.into(),
            name: id.into(),
            items,
        })
    }

    /// «festivals» has «resurrection», and «resurrection» has the playlist «metal».
    fn library() -> Library {
        let metal = LibraryItem::Playlist("metal".into());
        Library::new(vec![folder(
            "festivals",
            vec![folder("resurrection", vec![metal])],
        )])
    }

    #[test]
    fn a_level_goes_back_to_the_folder_that_has_it() {
        let mut level = Level::default();
        assert_eq!(level.parent(&library()), None);
        assert!(level.go_to(Some("resurrection".into()), 1.0));
        assert_eq!(level.parent(&library()).as_deref(), Some("festivals"));
        assert!(level.go_to(Some("festivals".into()), -1.0));
        assert_eq!(level.parent(&library()), None);
    }

    #[test]
    fn a_level_that_already_shows_does_not_slide_again() {
        let mut level = Level::default();
        assert!(level.go_to(Some("festivals".into()), 1.0));
        assert!(!level.go_to(Some("festivals".into()), -1.0));
        assert!(level.slide_dir() > 0.0);
    }

    #[test]
    fn a_deleted_folder_is_gone_and_the_first_level_never_is() {
        let mut level = Level::default();
        assert!(!level.is_gone(&Library::default()));
        level.go_to(Some("festivals".into()), 1.0);
        assert!(!level.is_gone(&library()));
        assert!(level.is_gone(&Library::default()));
    }

    #[test]
    fn a_playlist_that_is_not_loaded_does_not_show() {
        let mut level = Level::default();
        level.go_to(Some("resurrection".into()), 1.0);
        let metal = playlist("metal", "Metal");
        let library = library();
        assert!(level.items(&library, &HashMap::new()).is_empty());
        let by_id = HashMap::from([("metal", &metal)]);
        let keys: Vec<LibraryKey> = level
            .items(&library, &by_id)
            .iter()
            .map(Shown::key)
            .collect();
        assert_eq!(keys, [LibraryKey::Playlist("metal".into())]);
    }
}
