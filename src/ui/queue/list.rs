//! The rows of the queue, the slot for the dragged item, and the card of the current track, which
//! stays pinned to an edge while the list scrolls.

use egui::{Align, Id, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};

use super::added::Placed;
use super::card::{Card, CardStyle};
use super::drag::{Dragging, DropAt};
use super::entries::{Entries, Row, RowKind, Section, Slot, row_id, whole_queue};
use super::{CARD_HEIGHT, QueueData, QueueView, ROW_HEIGHT};
use crate::backend::Command;
use crate::model::{QueueEdit, QueuePosition, Track};
use crate::ui::anim::{self, ease_out_cubic, lerp};
use crate::ui::dnd::{self, DragItem, DragOrigin};
use crate::ui::textures::{Cover, THUMB_PX, TextureCache};
use crate::ui::track_row::{RowStyle, track_row};
use crate::ui::widgets;

/// The seconds for rows to glide to a new position, and for a track to change from a row into
/// the card or back.
const GLIDE: f32 = 0.32;
/// The visible part of the last played track above the card, when the list scrolls to a new
/// current track. It is sufficient to show that there is history, and the upcoming tracks get
/// the remaining space of the list.
const PREVIOUS_PEEK: f32 = 36.0;

/// What all the rows of one frame share.
struct Frame<'a> {
    entries: Entries<'a>,
    data: &'a QueueData<'a>,
    dragging: Option<&'a Dragging>,
    /// The motion (0..1) of the equalizer.
    playing: f32,
    time: f64,
}

/// The position and look of the row of a track.
struct TrackPlace<'a> {
    id: Id,
    track: &'a Track,
    index: usize,
    rect: Rect,
    alpha: f32,
    /// 0 for a row, 1 for the card of the current track.
    morph: f32,
}

impl TrackPlace<'_> {
    fn card<'a>(&'a self, frame: &Frame<'_>, cover: Option<&'a Cover>, pinned: bool) -> Card<'a> {
        Card {
            id: self.id,
            track: Some(self.track),
            cover,
            style: CardStyle {
                alpha: self.alpha,
                morph: self.morph,
                pinned,
                playing: frame.playing,
                accent: frame.data.accent,
                time: frame.time,
            },
        }
    }
}

fn cover(textures: &mut TextureCache, track: &Track, time: f64) -> Option<Cover> {
    let url = track.cover_small.as_deref()?;
    textures.get(url, THUMB_PX, time)
}

impl QueueView {
    pub fn list(
        &mut self,
        ui: &mut Ui,
        content: Rect,
        data: &QueueData<'_>,
        textures: &mut TextureCache,
        actions: &mut Vec<Command>,
        dragging: Option<&Dragging>,
    ) {
        let ctx = ui.ctx().clone();
        let time = ctx.input(|i| i.time);
        let uris = whole_queue(data.queue).map(|t| t.uri.as_str());
        let entries = Entries::new(data.queue, self.keys.update(uris, time));
        self.last_keys.clone_from(&entries.keys);
        let lifted = dragging.and_then(|d| d.lifted);
        let over = dragging.is_some_and(Dragging::over_target);
        // The slot opens where the track would go. While the user drags a queued track to a
        // different area, the slot stays at the old position of the track.
        let slot_shown = over || lifted.is_some();
        let slot_alpha = anim::tween_bool(&ctx, Id::unique("queue-slot"), slot_shown, 0.2);
        let slot_appeared = slot_shown && !self.slot_shown;
        self.slot_shown = slot_shown;
        // The card of the current track leaves a gap of its own size.
        let slot = Slot {
            id: Id::unique("queue-drop-slot"),
            height: if lifted.is_some_and(|index| entries.is_current(index)) {
                CARD_HEIGHT
            } else {
                ROW_HEIGHT
            },
        };
        // The list before the drag (without the dragged track). The position of the floating copy
        // over it gives the drop position.
        let before = entries.rows(&entries.without(lifted), slot);

        let current_key = entries.current_key();
        let scroll_to_current = current_key != self.scrolled_to && dragging.is_none();
        if dragging.is_none() {
            self.scrolled_to = current_key;
        }
        let frame = Frame {
            entries,
            data,
            dragging,
            playing: anim::tween_bool(
                &ctx,
                Id::unique("queue-playing"),
                data.playback.is_playing,
                0.4,
            ),
            time,
        };

        let mut list_ui = ui.new_child(
            UiBuilder::new()
                .id_salt("queue-list")
                .max_rect(content)
                .layout(Layout::top_down(Align::Min)),
        );
        list_ui.set_clip_rect(content.intersect(ui.clip_rect()));
        // The part of each edge that the pinned card of the current track uses.
        let mut pinned_insets = (0.0, 0.0);
        let scrolled = egui::ScrollArea::vertical()
            .id_salt("queue-scroll")
            .auto_shrink([false, false])
            .show(&mut list_ui, |ui| {
                let width = ui.available_width();
                let list_top = ui.cursor().top();
                let drop_at = dragging.and_then(|d| d.drop_at(&frame.entries, &before, list_top));
                let rows = frame
                    .entries
                    .rows(&frame.entries.with_slot(drop_at, lifted), slot);
                let total = list_height(&rows, &frame.entries, ui.clip_rect().height());
                let (area, _) = ui.allocate_exact_size(vec2(width, total), Sense::hover());
                self.drop_item(ui, &frame, drop_at, area, actions);

                // Near the top or bottom edge, the list scrolls by itself.
                if let Some(d) = dragging.filter(|_| over) {
                    dnd::autoscroll(ui, area, d.pointer.y);
                }

                let mut y = 0.0;
                let mut current_target = None;
                let mut card = None;
                for row in &rows {
                    let target = y;
                    y += row.height;
                    if row.id == slot.id && slot_appeared {
                        anim::set_tween_value(&ctx, row.id.with("y"), target);
                    }
                    let offset = anim::tween(&ctx, row.id.with("y"), target, GLIDE);
                    let seen = anim::since_change(&ctx, row.id.with("seen"), (), true);
                    anim::keep_animating(&ctx, seen, anim::ROW_APPEAR_DURATION);
                    let appear = ease_out_cubic(seen / anim::ROW_APPEAR_DURATION);
                    let rect = Rect::from_min_size(
                        pos2(area.left(), area.top() + offset),
                        vec2(width, row.height),
                    );
                    let Some(place) = track_place(ui, &frame, row, rect, appear) else {
                        dnd::drop_slot(ui, rect, slot.id, over, slot_alpha, data.accent);
                        continue;
                    };
                    if frame.entries.is_current(place.index) {
                        // The card at the top, under a small part of the last played track.
                        let peek = PREVIOUS_PEEK.min(target);
                        current_target = Some(Rect::from_min_size(
                            pos2(area.left(), area.top() + target - peek),
                            vec2(width, CARD_HEIGHT + peek),
                        ));
                        // Draw it last: when it is pinned, it goes over the other rows.
                        card = Some(place);
                    } else if ui.is_rect_visible(place.rect) {
                        self.track_entry(ui, &frame, &place, textures, actions);
                    }
                }
                if let Some(card) = card {
                    pinned_insets = self.pinned_card(ui, &frame, &card, textures, actions);
                }
                // A new current track goes to the top, so that the upcoming tracks show below it.
                if scroll_to_current && let Some(target) = current_target {
                    ui.scroll_to_rect(target, Some(Align::Min));
                }

                // The part of the list that shows tracks (not under the pinned card).
                let viewport = ui.clip_rect();
                let view = Rect::from_min_max(
                    pos2(viewport.left(), viewport.top() + pinned_insets.0),
                    pos2(viewport.right(), viewport.bottom() - pinned_insets.1),
                );
                let placed = placed(&rows, &frame.entries, area);
                self.added.watch(&placed, view, time);
                if let Some(target) = self.added.notice(ui, view, &placed, data.accent, time) {
                    ui.scroll_to_rect(target, Some(Align::Center));
                }
            });
        widgets::scroll_hints(&list_ui, &scrolled, pinned_insets);
    }

    /// If the user dropped the dragged item, it goes to `drop_at`.
    fn drop_item(
        &mut self,
        ui: &Ui,
        frame: &Frame<'_>,
        drop_at: Option<DropAt>,
        area: Rect,
        actions: &mut Vec<Command>,
    ) {
        let ctx = ui.ctx();
        let (Some(dragging), Some(at)) = (frame.dragging, drop_at) else {
            return;
        };
        if !dnd::released(ctx) || dnd::take(ctx).is_none() {
            return;
        }
        actions.extend(dragging.drop_command(at));
        // Something new: a notice tells if it goes out of view.
        if matches!(at, DropAt::Next(_)) {
            self.added.expect(&frame.entries.keys);
        }
        // A dropped track glides from the drop point to its position (a playlist arrives when the
        // backend has it). The keys follow the edit, so that the moved copy of a repeated track is
        // the copy that moves.
        let key = match (at, dragging.dragged.track()) {
            (DropAt::Move { from, to }, Some(_)) => self.keys.moved(from, to, frame.time),
            (DropAt::Next(index), Some(track)) => {
                let at = frame.entries.next_start() + index;
                Some(self.keys.inserted(at, &track.uri, frame.time))
            }
            _ => None,
        };
        if let Some(key) = key {
            let top = dragging.dragged.top(dragging.pointer.y) - area.top();
            dnd::glide_from_drop(ctx, row_id(key), top);
        }
    }

    /// The row of a previous or upcoming track.
    fn track_entry(
        &mut self,
        ui: &mut Ui,
        frame: &Frame<'_>,
        place: &TrackPlace<'_>,
        textures: &mut TextureCache,
        actions: &mut Vec<Command>,
    ) {
        let &TrackPlace { track, index, .. } = place;
        let cover = cover(textures, track, frame.time);
        if place.morph > 0.001 {
            // It still changes back into a row.
            let card = place.card(frame, cover.as_ref(), false);
            self.card
                .show_leaving(ui, place.rect, &card, track, frame.data.playback);
            return;
        }
        let position = frame.entries.position(index);
        let locked = frame.entries.is_locked(index);
        let row_actions = track_row(
            ui,
            place.rect,
            place.id,
            track,
            cover.as_ref(),
            RowStyle {
                alpha: place.alpha,
                current: false,
                playing: frame.playing,
                pause_button: false,
                // A locked track can go only to a playlist.
                draggable: true,
                can_add: false,
                remove_from: (!locked).then_some("the queue"),
                locked,
                added: None,
                highlighted: false,
                menu_open: false,
                accent: frame.data.accent,
                time: frame.time,
            },
        );
        let uri = || track.uri.clone();
        if row_actions.play {
            actions.push(Command::PlayFromQueue {
                position,
                uri: uri(),
            });
        }
        if row_actions.remove {
            self.keys.removed(index, frame.time);
            actions.push(Command::EditQueue(match position {
                QueuePosition::Next(index) => QueueEdit::Remove { index, uri: uri() },
                QueuePosition::Previous(index) => QueueEdit::RemovePrevious { index, uri: uri() },
            }));
        }
        if let Some(grab) = row_actions.drag_from {
            dnd::start(
                ui.ctx(),
                DragItem::Track(track.clone()),
                DragOrigin::Queue(index),
                place.rect,
                grab,
            );
        }
    }

    /// The card of the current track, kept in the visible part of the list. Returns the part of
    /// the top and the bottom edge that it uses while it is pinned there.
    fn pinned_card(
        &mut self,
        ui: &mut Ui,
        frame: &Frame<'_>,
        place: &TrackPlace<'_>,
        textures: &mut TextureCache,
        actions: &mut Vec<Command>,
    ) -> (f32, f32) {
        let rect = place.rect;
        let top = pinned_top(rect, ui.clip_rect());
        let pinned = (top - rect.top()).abs() > 0.5;
        let insets = match (pinned, top > rect.top()) {
            (false, _) => (0.0, 0.0),
            (true, true) => (rect.height(), 0.0),
            (true, false) => (0.0, rect.height()),
        };
        let card_rect = Rect::from_min_size(pos2(rect.left(), top), rect.size());
        if !ui.is_rect_visible(card_rect) {
            return insets;
        }
        let cover = cover(textures, place.track, frame.time);
        let card = place.card(frame, cover.as_ref(), pinned);
        let grab = self
            .card
            .show(ui, card_rect, &card, frame.data.playback, actions);
        if let Some(grab) = grab {
            dnd::start_card(
                ui.ctx(),
                place.track.clone(),
                DragOrigin::Queue(place.index),
                card_rect,
                ROW_HEIGHT,
                grab,
            );
        }
        insets
    }
}

/// The top of the card `rect`, kept in `viewport`.
fn pinned_top(rect: Rect, viewport: Rect) -> f32 {
    rect.top()
        .min(viewport.bottom() - rect.height())
        .max(viewport.top())
}

/// The height of the list. There is space at the end, so that the card can always go up to the top
/// of the visible part (of height `view`), also with few upcoming tracks.
fn list_height(rows: &[Row<'_>], entries: &Entries<'_>, view: f32) -> f32 {
    let height = |rows: &[Row<'_>]| rows.iter().map(|r| r.height).sum::<f32>();
    let total = height(rows) + 16.0;
    let card = rows.iter().position(
        |row| matches!(row.kind, RowKind::Track { index, .. } if entries.is_current(index)),
    );
    match card {
        Some(at) => total.max((height(&rows[..at]) - PREVIOUS_PEEK).max(0.0) + view),
        None => total,
    }
}

/// The place of the track of `row`, in `rect`, with the progress `appear` of its fade-in. `None`
/// for the slot.
fn track_place<'a>(
    ui: &Ui,
    frame: &Frame<'a>,
    row: &Row<'a>,
    rect: Rect,
    appear: f32,
) -> Option<TrackPlace<'a>> {
    let RowKind::Track {
        track,
        section,
        index,
    } = row.kind
    else {
        return None;
    };
    // The track that starts grows from a row into the card. The track that ends becomes a row
    // again. This takes the same time as the glide of the rows around it, so they move together.
    let is_current = frame.entries.is_current(index);
    let morph = anim::tween(
        ui.ctx(),
        row.id.with("card"),
        if is_current { 1.0 } else { 0.0 },
        GLIDE,
    );
    let dim = anim::tween(
        ui.ctx(),
        row.id.with("dim"),
        if section == Section::Previous {
            0.7
        } else {
            1.0
        },
        GLIDE,
    );
    let height = lerp(ROW_HEIGHT, CARD_HEIGHT, morph);
    Some(TrackPlace {
        id: row.id,
        track,
        index,
        rect: Rect::from_min_size(rect.min, vec2(rect.width(), height)),
        alpha: appear * dim,
        morph,
    })
}

/// The position of each track in `area` after the rows glide into position.
fn placed(rows: &[Row<'_>], entries: &Entries<'_>, area: Rect) -> Vec<Placed> {
    let mut y = 0.0;
    rows.iter()
        .filter_map(|row| {
            let top = y;
            y += row.height;
            match row.kind {
                RowKind::Track { index, .. } => Some(Placed {
                    key: entries.keys[index],
                    rect: Rect::from_min_size(
                        pos2(area.left(), area.top() + top),
                        vec2(area.width(), row.height),
                    ),
                    card: entries.is_current(index),
                }),
                RowKind::Slot => None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::QueueSnapshot;
    use crate::test_data::track;

    /// One previous track, the current track, and one upcoming track.
    fn queue() -> QueueSnapshot {
        QueueSnapshot {
            previous: vec![track("1", "Innuendo")],
            current: Some(track("2", "Under Pressure")),
            next: vec![track("3", "Radio Ga Ga")],
            ..QueueSnapshot::default()
        }
    }

    fn with_rows<R>(queue: &QueueSnapshot, f: impl FnOnce(&[Row<'_>], &Entries<'_>) -> R) -> R {
        let entries = Entries::new(queue, &[1, 2, 3]);
        let slot = Slot {
            id: Id::unique("slot"),
            height: ROW_HEIGHT,
        };
        let rows = entries.rows(&entries.without(None), slot);
        f(&rows, &entries)
    }

    #[test]
    fn the_card_can_go_up_to_the_top_also_with_few_upcoming_tracks() {
        let height = |view| with_rows(&queue(), |rows, entries| list_height(rows, entries, view));
        assert_eq!(height(100.0), 2.0 * ROW_HEIGHT + CARD_HEIGHT + 16.0);
        assert_eq!(height(1000.0), ROW_HEIGHT - PREVIOUS_PEEK + 1000.0);
    }

    #[test]
    fn the_card_stays_at_the_edge_where_it_would_go_out_of_view() {
        let viewport = Rect::from_min_max(pos2(0.0, 100.0), pos2(300.0, 500.0));
        let card = |top| Rect::from_min_size(pos2(0.0, top), vec2(300.0, 200.0));
        assert_eq!(pinned_top(card(150.0), viewport), 150.0);
        assert_eq!(pinned_top(card(-50.0), viewport), 100.0);
        assert_eq!(pinned_top(card(450.0), viewport), 300.0);
    }

    #[test]
    fn each_track_is_placed_under_the_rows_before_it() {
        let area = Rect::from_min_size(pos2(0.0, 10.0), vec2(300.0, 400.0));
        let placed = with_rows(&queue(), |rows, entries| placed(rows, entries, area));
        let places: Vec<_> = placed
            .iter()
            .map(|p| (p.key, p.rect.top(), p.card))
            .collect();
        assert_eq!(
            places,
            [
                (1, 10.0, false),
                (2, 10.0 + ROW_HEIGHT, true),
                (3, 10.0 + ROW_HEIGHT + CARD_HEIGHT, false),
            ]
        );
    }
}
