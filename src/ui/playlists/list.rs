//! The rows of the level that shows: its playlists and folders, the slot for the dragged item, and
//! the cards of new items.

use std::collections::HashMap;

use egui::{Align, Context, Id, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};

use super::creating::Creating;
use super::drag::{ListDrag, add_command};
use super::folder_row::{FolderRowState, folder_color, folder_row, took_id};
use super::level::Shown;
use super::naming::{NEW_CARD_SHIFT, Named};
use super::playlist_row::{RowState, playlist_row};
use super::row::{row_id, thumb_rect};
use super::{PlaylistsData, PlaylistsView, ROW_HEIGHT};
use crate::backend::Command;
use crate::model::{Folder, LibraryEdit, Playlist};
use crate::ui::anim::{self, ease_out_cubic};
use crate::ui::context_menu::Target;
use crate::ui::dnd::{self, DragItem, DragOrigin, DraggedFolder};
use crate::ui::textures::TextureCache;
use crate::ui::widgets;

const ROW_GLIDE_SECONDS: f32 = 0.32;

/// What the list keeps from one frame to the next.
#[derive(Default)]
pub struct ListState {
    slot_was_shown: bool,
    new_card_was_shown: bool,
    /// The position for the dragged item when it was last between rows. The slot stays there
    /// while the item is over a folder.
    last_drop: Option<usize>,
    /// The folder rows drawn in the last frame. They tell if a dragged item is over a folder
    /// before the rows move.
    folder_rects: Vec<(String, Rect)>,
}

impl ListState {
    /// A different level shows: its rows are not the rows of the last frame.
    pub fn forget_rows(&mut self) {
        self.last_drop = None;
        self.folder_rects.clear();
    }

    pub fn forget_folders(&mut self) {
        self.folder_rects.clear();
    }
}

pub struct ListData<'a> {
    pub shown: &'a [Shown<'a>],
    pub by_id: &'a HashMap<&'a str, &'a Playlist>,
    /// The progress of the slide-in of the level (0..1).
    pub slide: f32,
    pub data: &'a PlaylistsData<'a>,
}

/// A row of the list: an item (its index), the slot for the dragged item, the card of a new item,
/// or the card of a playlist that Spotify creates (its place among these cards).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    Item(usize),
    Slot,
    NewCard,
    Creating(usize),
}

/// The rows of a level of `count` items, in order. The item at `from` moves, and its slot is at
/// `slot`. The app creates new items at the top: their cards are there.
fn entries(
    count: usize,
    from: Option<usize>,
    slot: Option<usize>,
    creating: usize,
    new_card: bool,
) -> Vec<Entry> {
    let mut entries: Vec<Entry> = (0..count)
        .filter(|i| from != Some(*i))
        .map(Entry::Item)
        .collect();
    if let Some(at) = slot {
        entries.insert(at.min(entries.len()), Entry::Slot);
    }
    let cards = new_card
        .then_some(Entry::NewCard)
        .into_iter()
        .chain((0..creating).map(Entry::Creating));
    entries.splice(0..0, cards);
    entries
}

/// What all the rows of one frame share.
struct ListFrame<'a> {
    list: &'a ListData<'a>,
    drag: &'a ListDrag,
    /// The open folder (`None`: the first level).
    level: Option<&'a str>,
    /// The number of cards of playlists that Spotify creates, above the rows.
    creating: usize,
    /// The opacity of the card of a new item, until it fades out.
    new_card: Option<f32>,
    glide: f32,
    slot: SlotState,
}

/// The slot for the dragged item. While the item is away (over the queue or a folder), the slot
/// stays at its last position.
struct SlotState {
    id: Id,
    alpha: f32,
    just_appeared: bool,
}

impl ListFrame<'_> {
    fn row_count(&self) -> usize {
        self.list.shown.len() + self.creating + usize::from(self.new_card.is_some())
    }

    /// The rect of the row `entry` at `place`, and its opacity while it appears.
    fn row_rect(&self, ui: &Ui, area: Rect, place: usize, entry: Entry, id: Id) -> (Rect, f32) {
        let y_id = id.with("y");
        let target = place as f32 * ROW_HEIGHT;
        if entry == Entry::NewCard || (entry == Entry::Slot && self.slot.just_appeared) {
            anim::set_tween_value(ui.ctx(), y_id, target);
        }
        let offset = anim::tween(ui.ctx(), y_id, target, self.glide);
        let appear = match (entry, self.new_card) {
            (Entry::NewCard, Some(alpha)) => alpha,
            // It replaces the card of the new item without a change.
            (Entry::Creating(_), _) => 1.0,
            _ => row_appear(ui, id, place),
        };
        let rect = Rect::from_min_size(
            pos2(area.left(), area.top() + offset),
            vec2(area.width(), ROW_HEIGHT),
        );
        (rect, appear)
    }
}

/// The position of a row on the screen.
struct RowPlace {
    id: Id,
    /// The index of its item in the level.
    index: usize,
    /// Its position without its entrance animation…
    rect: Rect,
    /// …and with it.
    shown_rect: Rect,
    /// The progress of its fade-in (0..1).
    appear: f32,
}

/// What the user did in the rows in this frame.
struct Outcome<'a> {
    actions: &'a mut Vec<Command>,
    /// A dragged track or album is over a playlist that accepts it.
    over_playlist: bool,
    folder_rects: Vec<(String, Rect)>,
    /// The user clicked the folder with this ID.
    opened: Option<String>,
    /// The user accepted a name.
    named: Option<Named>,
}

impl PlaylistsView {
    /// Draws the rows. Returns true if a dragged item is over a position where the user can drop
    /// it.
    pub fn list(
        &mut self,
        ui: &mut Ui,
        content: Rect,
        list: &ListData<'_>,
        textures: &mut TextureCache,
        actions: &mut Vec<Command>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let drag = ListDrag::new(&ctx, content, list.shown, &self.list.folder_rects);
        // A drag removes the focus from the name field, which then closes. The card of a new item
        // would only be in the way.
        if drag.dragged.is_some() {
            self.naming.close_card();
        }
        if drag.from.is_none() {
            self.list.last_drop = None;
        }
        let level = self.level.folder().map(ToOwned::to_owned);
        let frame = self.list_frame(&ctx, list, &drag, level.as_deref());
        let mut outcome = Outcome {
            actions,
            over_playlist: false,
            folder_rects: Vec::new(),
            opened: None,
            named: None,
        };

        let mut list_ui = ui.new_child(
            UiBuilder::new()
                .id_salt("playlists-list")
                .max_rect(content)
                .layout(Layout::top_down(Align::Min)),
        );
        list_ui.set_clip_rect(content.intersect(ui.clip_rect()));
        list_ui.multiply_opacity(list.slide);
        let scrolled = egui::ScrollArea::vertical()
            .id_salt(("playlists-scroll", &level))
            .auto_shrink([false, false])
            .show(&mut list_ui, |ui| {
                self.rows(ui, &frame, textures, &mut outcome);
            });
        widgets::scroll_hints(&list_ui, &scrolled, (0.0, 0.0));
        let over = outcome.over_playlist || drag.moves_over();
        let Outcome {
            folder_rects,
            opened,
            named,
            ..
        } = outcome;
        self.list.folder_rects = folder_rects;
        if let Some(named) = named {
            self.on_named(&ctx, named, list.data.library, actions);
        }
        if let Some(folder) = opened {
            self.go_to(Some(folder), 1.0);
        }
        over
    }

    fn list_frame<'a>(
        &mut self,
        ctx: &Context,
        list: &'a ListData<'a>,
        drag: &'a ListDrag,
        level: Option<&'a str>,
    ) -> ListFrame<'a> {
        let new_card = self.naming.card_alpha(ctx);
        let new_card_moves_rows = new_card.is_some() != self.list.new_card_was_shown;
        self.list.new_card_was_shown = new_card.is_some();

        let slot_id = Id::unique("playlists-drop-slot");
        let slot_was_shown = drag.from.is_some();
        let slot_was_shown = std::mem::replace(&mut self.list.slot_was_shown, slot_was_shown);
        ListFrame {
            list,
            drag,
            level,
            creating: self.creating.on_level(level).count(),
            new_card,
            glide: if new_card_moves_rows {
                NEW_CARD_SHIFT
            } else {
                ROW_GLIDE_SECONDS
            },
            slot: SlotState {
                id: slot_id,
                alpha: anim::tween_bool(ctx, slot_id.with("alpha"), slot_was_shown, 0.2),
                just_appeared: slot_was_shown && !slot_was_shown,
            },
        }
    }

    fn rows(
        &mut self,
        ui: &mut Ui,
        frame: &ListFrame<'_>,
        textures: &mut TextureCache,
        outcome: &mut Outcome<'_>,
    ) {
        let &ListFrame { list, drag, .. } = frame;
        let size = vec2(
            ui.available_width(),
            frame.row_count() as f32 * ROW_HEIGHT + 8.0,
        );
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        if let Some(pointer) = drag.pointer_in
            && (drag.addable().is_some() || drag.from.is_some())
        {
            dnd::autoscroll(ui, area, pointer.y);
        }

        let cards_above = frame.creating as f32 * ROW_HEIGHT;
        let drop_to = drag.drop_to(
            list.shown.len(),
            area.top() + cards_above,
            &mut self.list.last_drop,
        );
        let entries = entries(
            list.shown.len(),
            drag.from,
            drop_to.or(drag.from),
            frame.creating,
            frame.new_card.is_some(),
        );
        self.drop_item(ui, list, drag, drop_to, area, outcome.actions);

        for (place, entry) in entries.into_iter().enumerate() {
            let Some(id) = self.entry_id(frame, entry) else {
                continue;
            };
            let (rect, appear) = frame.row_rect(ui, area, place, entry, id);
            if ui.is_rect_visible(rect) {
                self.entry(ui, frame, entry, (id, rect, appear), textures, outcome);
            }
        }
    }

    fn entry_id(&self, frame: &ListFrame<'_>, entry: Entry) -> Option<Id> {
        match entry {
            Entry::Item(index) => Some(row_id(frame.level, &frame.list.shown[index].key())),
            Entry::Slot => Some(frame.slot.id),
            Entry::NewCard => Some(Id::unique("playlists-new-card")),
            Entry::Creating(index) => self.creating_card(index).map(Creating::row_id),
        }
    }

    fn entry(
        &mut self,
        ui: &mut Ui,
        frame: &ListFrame<'_>,
        entry: Entry,
        (id, rect, appear): (Id, Rect, f32),
        textures: &mut TextureCache,
        outcome: &mut Outcome<'_>,
    ) {
        let &ListFrame { list, drag, .. } = frame;
        let accent = list.data.accent;
        // New rows move up into position. The card of a new item moves down into position, from
        // the header above it.
        let rise = if entry == Entry::NewCard { -6.0 } else { 6.0 };
        let shown_rect = rect.translate(vec2(0.0, rise * (1.0 - appear)));
        match entry {
            Entry::NewCard => {
                let named = self.naming.card(ui, shown_rect, id, appear, accent);
                outcome.named = outcome.named.take().or(named);
            }
            Entry::Creating(index) => {
                if let Some(creating) = self.creating_card(index) {
                    creating.card(ui, shown_rect, accent);
                }
            }
            Entry::Slot => {
                let receives_drop = drag.moves_over() && drag.into.is_none();
                dnd::drop_slot(ui, rect, id, receives_drop, frame.slot.alpha, accent);
            }
            Entry::Item(index) => {
                let place = RowPlace {
                    id,
                    index,
                    rect,
                    shown_rect,
                    appear,
                };
                match list.shown[index] {
                    Shown::Playlist(playlist) => {
                        let context = (list.data, drag);
                        self.playlist_entry(ui, &place, playlist, context, textures, outcome);
                    }
                    Shown::Folder(folder) => {
                        self.folder_entry(ui, &place, folder, (list, drag), textures, outcome);
                    }
                }
            }
        }
    }

    /// The playlist that Spotify creates at `index` of the cards of this level.
    fn creating_card(&self, index: usize) -> Option<&Creating> {
        self.creating.on_level(self.level.folder()).nth(index)
    }

    /// If the user dropped an item of the level, it goes into the folder under it or to `drop_to`.
    fn drop_item(
        &mut self,
        ui: &Ui,
        list: &ListData<'_>,
        drag: &ListDrag,
        drop_to: Option<usize>,
        area: Rect,
        actions: &mut Vec<Command>,
    ) {
        let ctx = ui.ctx();
        let (Some(from), Some(dragged), Some(pointer)) =
            (drag.from, &drag.dragged, drag.pointer_in)
        else {
            return;
        };
        if !dnd::released(ctx) {
            return;
        }
        let item = list.shown[from].key();
        if let Some((folder, folder_rect)) = &drag.into {
            if dnd::take(ctx).is_some() {
                actions.push(Command::EditLibrary(LibraryEdit::Move {
                    item,
                    to: Some(folder.clone()),
                    index: None,
                }));
                anim::since_trigger(ctx, took_id(folder), true);
                self.swallow
                    .start(ctx, dragged, pointer, thumb_rect(*folder_rect));
            }
        } else if let Some(to) = drop_to
            && dnd::take(ctx).is_some()
        {
            let level = self.level.folder();
            dnd::glide_from_drop(
                ctx,
                row_id(level, &item),
                dragged.top(pointer.y) - area.top(),
            );
            if from != to {
                actions.push(Command::EditLibrary(LibraryEdit::Move {
                    item,
                    to: level.map(ToOwned::to_owned),
                    index: Some(to),
                }));
            }
        }
    }

    fn playlist_entry(
        &mut self,
        ui: &mut Ui,
        place: &RowPlace,
        playlist: &Playlist,
        (data, drag): (&PlaylistsData<'_>, &ListDrag),
        textures: &mut TextureCache,
        outcome: &mut Outcome<'_>,
    ) {
        let ctx = ui.ctx().clone();
        let time = ctx.input(|i| i.time);
        let dragged = drag.addable();
        let receives_drop = dragged.is_some()
            && drag
                .pointer
                .is_some_and(|p| place.rect.contains(p) && ui.clip_rect().contains(p));
        outcome.over_playlist |= receives_drop && playlist.editable;
        // The ✓ shows after the add (the app can ask the user first).
        if receives_drop
            && dnd::released(&ctx)
            && dnd::take(&ctx).is_some()
            && let Some(item) = dragged
        {
            outcome.actions.extend(add_command(playlist, item));
        }
        let cover = textures.thumbnail(playlist.cover.as_deref(), time);
        let added = self.recent_adds.seconds_since(&ctx, &playlist.id);
        let state = RowState {
            is_drop_target: receives_drop,
            dragging_track: dragged.is_some(),
            shows_tracks: data.selected == Some(playlist.id.as_str()),
            added,
            appear: place.appear,
            is_new: false,
            name_is_edited: false,
            menu_open: self.playlist_menu.is_open_for(place.index),
        };
        let row = playlist_row(
            ui,
            place.shown_rect,
            place.id,
            playlist,
            cover.as_ref(),
            state,
            data.accent,
        );
        if row.clicked {
            self.clicked = Some(playlist.clone());
        }
        if let Some(pos) = row.menu_at {
            let target = Target::playlist(playlist);
            self.playlist_menu
                .open(&ctx, target, place.index, pos, false);
        }
        if let Some(grab) = row.drag_from {
            dnd::start(
                &ctx,
                DragItem::Playlist(playlist.clone()),
                DragOrigin::Playlists(place.index),
                place.rect,
                grab,
            );
        }
    }

    fn folder_entry(
        &mut self,
        ui: &mut Ui,
        place: &RowPlace,
        folder: &Folder,
        (list, drag): (&ListData<'_>, &ListDrag),
        textures: &mut TextureCache,
        outcome: &mut Outcome<'_>,
    ) {
        let ctx = ui.ctx().clone();
        let time = ctx.input(|i| i.time);
        let data = list.data;
        outcome.folder_rects.push((folder.id.clone(), place.rect));
        let color = folder_color(folder, list.by_id, textures, time);
        let state = FolderRowState {
            is_drop_target: drag.into.as_ref().is_some_and(|(id, _)| id == &folder.id),
            dragging_track: drag.addable().is_some(),
            holds_open_playlist: data.selected.is_some_and(|id| folder.holds_playlist(id)),
            name_is_edited: self.naming.renames(&folder.id),
            is_new: false,
            appear: place.appear,
        };
        let row = folder_row(
            ui,
            place.shown_rect,
            place.id,
            folder,
            color,
            &state,
            data.accent,
        );
        if state.name_is_edited {
            let named =
                self.naming
                    .field(ui, place.shown_rect, row.title, Some(folder), data.accent);
            outcome.named = outcome.named.take().or(named);
        }
        if row.clicked {
            outcome.opened = Some(folder.id.clone());
        }
        if let Some(pos) = row.menu_at {
            self.folder_menu.open(folder.id.clone(), pos, time);
        }
        if let Some(grab) = row.drag_from {
            dnd::start(
                &ctx,
                DragItem::Folder(DraggedFolder {
                    id: folder.id.clone(),
                    name: folder.name.clone(),
                    subtitle: folder.count_line(),
                    color,
                }),
                DragOrigin::Playlists(place.index),
                place.rect,
                grab,
            );
        }
    }
}

/// The progress of the fade-in of the row `id` (0..1), the row number `place` of the list.
fn row_appear(ui: &Ui, id: Id, place: usize) -> f32 {
    let born = anim::since_change(ui.ctx(), id.with("born"), None::<u64>, true);
    let appear_for = place as f32 * anim::ROW_APPEAR_DELAY + anim::ROW_APPEAR_DURATION;
    anim::keep_animating(ui.ctx(), born, appear_for);
    ease_out_cubic(anim::stagger(
        born,
        place,
        anim::ROW_APPEAR_DELAY,
        anim::ROW_APPEAR_DURATION,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slot_replaces_the_item_that_moves() {
        use Entry::{Item, Slot};
        assert_eq!(
            entries(3, Some(0), Some(2), 0, false),
            [Item(1), Item(2), Slot]
        );
        assert_eq!(
            entries(3, Some(2), Some(0), 0, false),
            [Slot, Item(0), Item(1)]
        );
    }

    #[test]
    fn the_cards_of_new_items_go_first_and_do_not_move_the_slot() {
        use Entry::{Creating, Item, NewCard, Slot};
        assert_eq!(
            entries(2, Some(0), Some(1), 2, true),
            [NewCard, Creating(0), Creating(1), Item(1), Slot]
        );
    }

    #[test]
    fn a_different_level_forgets_the_rows_of_the_last_one() {
        let mut state = ListState {
            last_drop: Some(1),
            folder_rects: vec![("festivals".into(), Rect::ZERO)],
            ..ListState::default()
        };
        state.forget_rows();
        assert!(state.last_drop.is_none() && state.folder_rects.is_empty());
    }
}
