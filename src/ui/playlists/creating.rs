//! The playlists that the app asked Spotify to create and that Spotify does not list yet. Each
//! has a card at the top of the level where the user created it.

use egui::{Color32, Context, Id, Rect, Ui};

use super::playlist_row::{RowState, new_playlist, playlist_row};
use super::row::row_id;
use crate::model::{Library, LibraryKey, Playlist};
use crate::ui::anim;

#[derive(Default)]
pub struct CreatingPlaylists {
    /// Oldest first.
    playlists: Vec<Creating>,
    /// The key of the next item.
    next_key: u64,
}

/// One of these playlists. Its card has «New playlist» under its name.
pub struct Creating {
    /// The key of its row.
    key: u64,
    name: String,
    /// The folder that showed when the user created it (`None`: the first level).
    level: Option<String>,
    /// Its ID, after Spotify creates it. The card goes away when the list has the playlist, and
    /// its row replaces the card.
    id: Option<String>,
}

impl CreatingPlaylists {
    /// The app asks Spotify to create the playlist `name` in the folder `level`.
    pub fn add(&mut self, name: String, level: Option<String>) {
        self.playlists.push(Creating {
            key: self.next_key,
            name,
            level,
            id: None,
        });
        self.next_key += 1;
    }

    pub fn clear(&mut self) {
        self.playlists.clear();
    }

    /// The playlists with a card on `level`, newest first.
    pub fn on_level(&self, level: Option<&str>) -> impl Iterator<Item = &Creating> {
        self.playlists
            .iter()
            .rev()
            .filter(move |creating| creating.level.as_deref() == level)
    }

    /// Spotify answered the creation of the playlist `name`: it created it as `id`, or not
    /// (`None`: its card goes away).
    pub fn on_created(&mut self, name: &str, id: Option<String>) {
        let waiting = |c: &Creating| c.id.is_none();
        let Some(index) = self
            .playlists
            .iter()
            .position(|c| waiting(c) && c.name == name)
            .or_else(|| self.playlists.iter().position(waiting))
        else {
            return;
        };
        match id {
            Some(id) => self.playlists[index].id = Some(id),
            None => {
                self.playlists.remove(index);
            }
        }
    }

    /// The cards of the playlists that Spotify created go away when the list has them. Each row
    /// replaces its card, without a fade-in.
    pub fn settle(&mut self, ctx: &Context, playlists: &[Playlist], library: &Library) {
        self.playlists.retain(|creating| {
            let Some(id) = &creating.id else {
                return true;
            };
            if !playlists.iter().any(|p| &p.id == id) {
                return true;
            }
            let key = LibraryKey::Playlist(id.clone());
            if let Some(level) = library.parent_of(&key) {
                anim::settle_change(ctx, row_id(level, &key).with("born"), None::<u64>);
            }
            false
        });
    }
}

impl Creating {
    pub fn row_id(&self) -> Id {
        Id::unique(("playlists-creating", self.key))
    }

    /// Its card: a row with «New playlist» under its name.
    pub fn card(&self, ui: &mut Ui, rect: Rect, accent: Color32) {
        let state = RowState {
            target: false,
            dragging_track: false,
            selected: false,
            added: None,
            appear: 1.0,
            new: true,
            naming: false,
            menu_open: false,
        };
        let playlist = new_playlist(&self.name);
        playlist_row(ui, rect, self.row_id(), &playlist, None, state, accent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_data::playlist;

    fn names(creating: &CreatingPlaylists, level: Option<&str>) -> Vec<String> {
        creating.on_level(level).map(|c| c.name.clone()).collect()
    }

    fn creating(names: &[&str]) -> CreatingPlaylists {
        let mut creating = CreatingPlaylists::default();
        for name in names {
            creating.add((*name).into(), None);
        }
        creating
    }

    #[test]
    fn the_newest_card_goes_first_and_shows_only_on_its_level() {
        let mut creating = creating(&["Favorites", "Running"]);
        creating.add("Metal".into(), Some("festivals".into()));
        assert_eq!(names(&creating, None), ["Running", "Favorites"]);
        assert_eq!(names(&creating, Some("festivals")), ["Metal"]);
    }

    #[test]
    fn a_failed_creation_removes_the_card_with_that_name() {
        let mut creating = creating(&["Favorites", "Running"]);
        creating.on_created("Running", None);
        assert_eq!(names(&creating, None), ["Favorites"]);
    }

    #[test]
    fn an_answer_with_an_unknown_name_is_for_the_oldest_card_that_waits() {
        let mut creating = creating(&["Favorites", "Running", "Metal"]);
        creating.on_created("Favorites", Some("1".into()));
        creating.on_created("Spotify changed it", None);
        assert_eq!(names(&creating, None), ["Metal", "Favorites"]);
    }

    #[test]
    fn a_card_stays_until_the_list_has_its_playlist() {
        let ctx = Context::default();
        let library = Library::default();
        let mut creating = creating(&["Running"]);
        let running = [playlist("running", "Running")];
        creating.settle(&ctx, &running, &library);
        creating.on_created("Running", Some("running".into()));
        creating.settle(&ctx, &[], &library);
        assert_eq!(names(&creating, None), ["Running"]);
        creating.settle(&ctx, &running, &library);
        assert!(names(&creating, None).is_empty());
    }
}
