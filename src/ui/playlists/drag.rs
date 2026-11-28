//! The drags that the sidebar receives: a track or an album onto a playlist, and a playlist or a
//! folder to a different position or folder.

use std::sync::Arc;

use egui::{Context, Pos2, Rect, vec2};

use super::ROW_HEIGHT;
use super::level::Shown;
use crate::backend::Command;
use crate::model::{Library, LibraryItem, LibraryKey, Playlist, PlaylistEdit};
use crate::ui::dnd::{self, DragItem, DragOrigin, Dragged};

/// The pointer and the dragged item (if there is one), as the list sees them.
pub struct ListDrag {
    pub dragged: Option<Arc<Dragged>>,
    pub pointer: Option<Pos2>,
    /// The pointer, if it is over the list.
    pub pointer_in: Option<Pos2>,
    /// The user moves the item at this index of the level.
    pub from: Option<usize>,
    /// The item is over the middle of this folder (its ID and its row): it goes into the folder.
    pub into: Option<(String, Rect)>,
}

impl ListDrag {
    /// The drag over the list in `content`, which shows `shown`. `folder_rects` has the folder
    /// rows of the last frame.
    pub fn new(
        ctx: &Context,
        content: Rect,
        shown: &[Shown<'_>],
        folder_rects: &[(String, Rect)],
    ) -> Self {
        let dragged = dnd::current(ctx);
        let pointer = ctx.pointer_latest_pos();
        let pointer_in = pointer.filter(|p| content.contains(*p));
        let from = dragged.as_ref().and_then(|d| moving_from(d, shown));
        let moving_folder = from.and_then(|i| match shown[i] {
            Shown::Folder(folder) => Some(folder.id.as_str()),
            Shown::Playlist(_) => None,
        });
        let into = match (from, pointer_in) {
            (Some(_), Some(p)) => folder_rects
                .iter()
                .find(|(id, rect)| {
                    Some(id.as_str()) != moving_folder
                        && rect.shrink2(vec2(0.0, ROW_HEIGHT * 0.2)).contains(p)
                })
                .cloned(),
            _ => None,
        };
        Self {
            dragged,
            pointer,
            pointer_in,
            from,
            into,
        }
    }

    /// The dragged track or album, which the user can drop on a playlist.
    pub fn addable(&self) -> Option<&DragItem> {
        self.dragged
            .as_ref()
            .map(|d| &d.item)
            .filter(|item| addable(item))
    }

    /// The user moves an item of the level, and it is over the list.
    pub fn moves_over(&self) -> bool {
        self.from.is_some() && self.pointer_in.is_some()
    }

    /// The position for the dragged item in a level of `count` items: before the first other item
    /// with its middle below the middle of the floating copy. The first item starts at `top`.
    /// `last_drop` is the position when the item was last between rows.
    pub fn drop_to(&self, count: usize, top: f32, last_drop: &mut Option<usize>) -> Option<usize> {
        self.from?;
        let (dragged, pointer) = (self.dragged.as_ref()?, self.pointer_in?);
        if self.into.is_some() {
            return last_drop.or(self.from);
        }
        let center = dragged.landing_y(pointer.y) - top;
        let at = (0..count - 1)
            .filter(|i| center > (*i as f32 + 0.5) * ROW_HEIGHT)
            .count();
        *last_drop = Some(at);
        Some(at)
    }
}

/// True if the user can drop `item` on a playlist to add it there.
pub fn addable(item: &DragItem) -> bool {
    matches!(item, DragItem::Track(_) | DragItem::Release(_))
}

/// The command that adds `item` (a track or an album) to `playlist`. For an album, the app first
/// asks which of its tracks the playlist has.
pub fn add_command(playlist: &Playlist, item: &DragItem) -> Option<Command> {
    match item {
        DragItem::Release(release) => Some(Command::FindAlbumInPlaylist {
            playlist: playlist.clone(),
            id: release.id.clone(),
            name: release.name.clone(),
        }),
        DragItem::Track(track) => Some(Command::EditPlaylist {
            playlist: playlist.clone(),
            edit: PlaylistEdit::Insert {
                index: None,
                track: track.clone(),
            },
        }),
        DragItem::Playlist(_) | DragItem::Folder(_) => None,
    }
}

/// The playlist or folder that the user drags from the sidebar, if it is one.
pub fn moving_key(dragged: &Dragged) -> Option<LibraryKey> {
    if !matches!(dragged.origin, DragOrigin::Playlists(_)) {
        return None;
    }
    match &dragged.item {
        DragItem::Playlist(playlist) => Some(LibraryKey::Playlist(playlist.id.clone())),
        DragItem::Folder(folder) => Some(LibraryKey::Folder(folder.id.clone())),
        DragItem::Track(_) | DragItem::Release(_) => None,
    }
}

/// The index of the dragged item in the level that shows, if the item is in it.
pub fn moving_from(dragged: &Dragged, shown: &[Shown<'_>]) -> Option<usize> {
    let key = moving_key(dragged)?;
    let DragOrigin::Playlists(index) = dragged.origin else {
        return None;
    };
    // The list can load again during the drag.
    shown
        .get(index)
        .filter(|item| item.key() == key)
        .map(|_| index)
        .or_else(|| shown.iter().position(|item| item.key() == key))
}

/// The index in the level `to` immediately after the folder `current`, for an item that goes out
/// of that folder.
pub fn index_after(library: &Library, to: Option<&str>, current: &str) -> Option<usize> {
    let items = library.level(to)?;
    let is_current = |item: &LibraryItem| matches!(item, LibraryItem::Folder(f) if f.id == current);
    items.iter().position(is_current).map(|at| at + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Folder;
    use crate::test_data::{playlist, track};
    use egui::pos2;

    const WIDTH: f32 = 200.0;

    fn row(index: usize) -> Rect {
        Rect::from_min_size(
            pos2(0.0, index as f32 * ROW_HEIGHT),
            vec2(WIDTH, ROW_HEIGHT),
        )
    }

    /// The playlist at `from` of `playlists`, taken by its center and moved to `pointer`.
    fn drag(playlists: &[Playlist], from: usize, pointer: Pos2) -> ListDrag {
        let ctx = Context::default();
        let item = DragItem::Playlist(playlists[from].clone());
        let origin = DragOrigin::Playlists(from);
        dnd::start(&ctx, item, origin, row(from), row(from).center());
        ListDrag {
            dragged: dnd::current(&ctx),
            pointer: Some(pointer),
            pointer_in: Some(pointer),
            from: Some(from),
            into: None,
        }
    }

    fn three() -> [Playlist; 3] {
        ["Favorites", "Running", "Metal"].map(|name| playlist(name, name))
    }

    #[test]
    fn an_item_goes_after_the_rows_that_its_middle_passes() {
        let playlists = three();
        let drop_to = |y: f32| drag(&playlists, 0, pos2(50.0, y)).drop_to(3, 0.0, &mut None);
        assert_eq!(drop_to(0.2 * ROW_HEIGHT), Some(0));
        assert_eq!(drop_to(0.8 * ROW_HEIGHT), Some(1));
        assert_eq!(drop_to(2.5 * ROW_HEIGHT), Some(2));
    }

    #[test]
    fn over_a_folder_the_slot_stays_at_its_last_position() {
        let mut dragging = drag(&three(), 0, pos2(50.0, 2.5 * ROW_HEIGHT));
        dragging.into = Some(("festivals".into(), row(2)));
        assert_eq!(dragging.drop_to(3, 0.0, &mut None), Some(0));
        assert_eq!(dragging.drop_to(3, 0.0, &mut Some(1)), Some(1));
    }

    #[test]
    fn a_dragged_item_is_found_again_when_the_list_loads_during_the_drag() {
        let [favorites, running, metal] = three();
        let shown = [&favorites, &running, &metal].map(Shown::Playlist);
        let playlists = [favorites.clone(), running.clone(), metal.clone()];
        let dragged = drag(&playlists, 0, pos2(0.0, 0.0)).dragged.unwrap();
        assert_eq!(moving_from(&dragged, &shown), Some(0));
        let reordered = [shown[1], shown[2], shown[0]];
        assert_eq!(moving_from(&dragged, &reordered), Some(2));
        assert_eq!(moving_from(&dragged, &reordered[..2]), None);
    }

    #[test]
    fn a_dropped_track_goes_to_the_end_of_the_playlist() {
        let running = playlist("running", "Running");
        let track = track("1", "Innuendo");
        let command = add_command(&running, &DragItem::Track(track.clone()));
        let edit = PlaylistEdit::Insert { index: None, track };
        let playlist = running.clone();
        assert_eq!(command, Some(Command::EditPlaylist { playlist, edit }));
        let moved = DragItem::Playlist(running.clone());
        assert_eq!(add_command(&running, &moved), None);
    }

    #[test]
    fn an_item_that_leaves_a_folder_goes_immediately_after_it() {
        let folder = LibraryItem::Folder(Folder {
            id: "festivals".into(),
            name: "Festivals".into(),
            items: Vec::new(),
        });
        let running = LibraryItem::Playlist("running".into());
        let library = Library::new(vec![running, folder]);
        assert_eq!(index_after(&library, None, "festivals"), Some(2));
        assert_eq!(index_after(&library, None, "gone"), None);
    }
}
