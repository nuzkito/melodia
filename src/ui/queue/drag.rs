//! A drag over the queue, and where the dragged item goes.

use std::sync::Arc;

use egui::{Context, Pos2, Rect};

use super::entries::{Entries, Row, RowKind, Section, can_move, whole_queue};
use crate::backend::{Command, QueueAt};
use crate::model::{QueueEdit, QueueSnapshot, Track, find_near};
use crate::ui::dnd::{self, DragItem, DragOrigin, Dragged};

/// A drag in progress, as the queue sees it.
pub struct Dragging {
    pub dragged: Arc<Dragged>,
    pub pointer: Pos2,
    /// The pointer is over the queue.
    pub over: bool,
    /// The dragged track is the track at this index of the full queue (see [`whole_queue`]): the
    /// user moves it. `None` for a queued track that cannot move (see [`can_move`]): the user can
    /// only copy it to a playlist.
    pub lifted: Option<usize>,
}

/// The position for a dragged item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DropAt {
    /// A queued track moves from `from` to `to` of the full queue.
    Move { from: usize, to: usize },
    /// All other items go to `next[index]`.
    Next(usize),
}

impl Dragging {
    /// The drag in progress, if there is one, over the queue in `rect`.
    pub fn current(ctx: &Context, rect: Rect, queue: &QueueSnapshot) -> Option<Self> {
        // A folder of playlists does not go to the queue.
        let dragged = dnd::current(ctx).filter(|d| !matches!(d.item, DragItem::Folder(_)))?;
        let pointer = ctx.pointer_latest_pos()?;
        let lifted = match (dragged.origin, dragged.track()) {
            (DragOrigin::Queue(index), Some(track)) => {
                let all: Vec<Track> = whole_queue(queue).cloned().collect();
                find_near(&all, &track.uri, index).filter(|index| can_move(queue, *index))
            }
            _ => None,
        };
        Some(Self {
            over: rect.expand(16.0).contains(pointer),
            dragged,
            pointer,
            lifted,
        })
    }

    pub fn comes_from_outside(&self) -> bool {
        !matches!(self.dragged.origin, DragOrigin::Queue(_))
    }

    /// The pointer is over the queue, and the queue accepts the dragged item: any item from
    /// outside, or a queued track that can move.
    pub fn over_target(&self) -> bool {
        self.over && (self.comes_from_outside() || self.lifted.is_some())
    }

    /// The position for the dragged item: before the first track with its middle below the drop
    /// point of the floating copy (see [`Dragged::landing_y`]). `rows` is the list without the
    /// dragged track, from `list_top`. Items from outside go only between the upcoming tracks.
    /// Nothing goes between the current track and a track that the app already sent to Spotify.
    pub fn drop_at(
        &self,
        entries: &Entries<'_>,
        rows: &[Row<'_>],
        list_top: f32,
    ) -> Option<DropAt> {
        if !self.over_target() {
            return None;
        }
        let from_queue = !self.comes_from_outside();
        let center = self.dragged.landing_y(self.pointer.y) - list_top;
        let mut y = 0.0;
        let mut above = 0;
        for row in rows {
            if let RowKind::Track { section, .. } = row.kind
                && (from_queue || section == Section::Next)
                && center > y + row.height / 2.0
            {
                above += 1;
            }
            y += row.height;
        }
        match self.lifted {
            Some(from) => {
                let current_at =
                    entries.previous_count - usize::from(from < entries.previous_count);
                let fixed_until = current_at + entries.fixed;
                let to = if entries.has_current && above > current_at && above <= fixed_until {
                    fixed_until + 1
                } else {
                    above
                };
                Some(DropAt::Move { from, to })
            }
            // A queued track that is not in the queue now.
            None if from_queue => None,
            None => Some(DropAt::Next(above.max(entries.fixed))),
        }
    }

    /// The result of a drop at `at`.
    pub fn drop_command(&self, at: DropAt) -> Option<Command> {
        Some(match (&self.dragged.item, at) {
            (DragItem::Playlist(playlist), DropAt::Next(index)) => Command::QueuePlaylist {
                playlist: playlist.clone(),
                index,
            },
            (DragItem::Track(track), DropAt::Move { from, to }) => {
                Command::EditQueue(QueueEdit::Move {
                    from,
                    to,
                    uri: track.uri.clone(),
                })
            }
            (DragItem::Track(track), DropAt::Next(index)) => {
                Command::EditQueue(QueueEdit::Insert {
                    index,
                    track: track.clone(),
                })
            }
            (DragItem::Release(release), DropAt::Next(index)) => Command::QueueAlbum {
                id: release.id.clone(),
                name: release.name.clone(),
                at: QueueAt::Next(index),
            },
            (DragItem::Playlist(_) | DragItem::Release(_), DropAt::Move { .. })
            | (DragItem::Folder(_), _) => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_data::{playlist, track};
    use crate::ui::dnd::DraggedFolder;
    use crate::ui::queue::entries::Slot;
    use crate::ui::queue::{CARD_HEIGHT, ROW_HEIGHT};
    use egui::{Color32, Id, pos2, vec2};

    /// «a» played, «b» plays, and «c» and «d» are next.
    fn queue() -> QueueSnapshot {
        let track = |id: &str| track(id, id);
        QueueSnapshot {
            previous: vec![track("a")],
            current: Some(track("b")),
            next: vec![track("c"), track("d")],
            ..QueueSnapshot::default()
        }
    }

    /// A drag of `item`, taken by the center of a row, with the pointer at `y`.
    fn drag(item: DragItem, origin: DragOrigin, y: f32, lifted: Option<usize>) -> Dragging {
        let ctx = Context::default();
        let row = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, ROW_HEIGHT));
        dnd::start(&ctx, item, origin, row, row.center());
        Dragging {
            dragged: dnd::current(&ctx).unwrap(),
            pointer: pos2(50.0, y),
            over: true,
            lifted,
        }
    }

    fn outside(y: f32) -> Dragging {
        let item = DragItem::Track(track("e", "e"));
        drag(item, DragOrigin::Search, y, None)
    }

    fn moved(from: usize, y: f32) -> Dragging {
        let track = whole_queue(&queue()).nth(from).unwrap().clone();
        let origin = DragOrigin::Queue(from);
        drag(DragItem::Track(track), origin, y, Some(from))
    }

    fn drop_at(dragging: &Dragging, queue: &QueueSnapshot) -> Option<DropAt> {
        let entries = Entries::new(queue, &[0, 1, 2, 3]);
        let slot = Slot {
            id: Id::unique("slot"),
            height: ROW_HEIGHT,
        };
        let rows = entries.rows(&entries.without(dragging.lifted), slot);
        dragging.drop_at(&entries, &rows, 0.0)
    }

    const BELOW_ALL: f32 = 3.0 * ROW_HEIGHT + CARD_HEIGHT;

    #[test]
    fn an_item_from_outside_goes_only_between_the_upcoming_tracks() {
        assert_eq!(drop_at(&outside(0.0), &queue()), Some(DropAt::Next(0)));
        assert_eq!(
            drop_at(&outside(BELOW_ALL), &queue()),
            Some(DropAt::Next(2))
        );
    }

    #[test]
    fn nothing_goes_before_a_track_that_spotify_already_has() {
        let mut queue = queue();
        queue.next_locked = true;
        assert_eq!(drop_at(&outside(0.0), &queue), Some(DropAt::Next(1)));
        // Immediately below the card: «d» goes after the locked track.
        let below_card = ROW_HEIGHT + CARD_HEIGHT;
        assert_eq!(
            drop_at(&moved(3, below_card), &queue),
            Some(DropAt::Move { from: 3, to: 3 })
        );
    }

    #[test]
    fn a_queued_track_moves_to_any_position() {
        assert_eq!(
            drop_at(&moved(3, 0.0), &queue()),
            Some(DropAt::Move { from: 3, to: 0 })
        );
        assert_eq!(
            drop_at(&moved(0, BELOW_ALL), &queue()),
            Some(DropAt::Move { from: 0, to: 3 })
        );
    }

    #[test]
    fn a_queued_track_that_cannot_move_has_no_position() {
        let mut dragging = moved(1, 0.0);
        dragging.lifted = None;
        assert!(!dragging.over_target());
        assert_eq!(drop_at(&dragging, &queue()), None);
    }

    #[test]
    fn a_playlist_goes_to_the_queue_and_a_folder_does_not() {
        let running = playlist("running", "Running");
        let origin = DragOrigin::Playlists(0);
        let dragging = drag(DragItem::Playlist(running.clone()), origin, 0.0, None);
        assert_eq!(
            dragging.drop_command(DropAt::Next(1)),
            Some(Command::QueuePlaylist {
                playlist: running,
                index: 1,
            })
        );
        let folder = DragItem::Folder(DraggedFolder {
            id: "festivals".into(),
            name: "Festivals".into(),
            subtitle: String::new(),
            color: Color32::GRAY,
        });
        let dragging = drag(folder, origin, 0.0, None);
        assert_eq!(dragging.drop_command(DropAt::Next(0)), None);
    }
}
