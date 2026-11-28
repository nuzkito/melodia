//! The entries of the full queue (the previous tracks, the current track and the upcoming
//! tracks, in order), and the rows that show them.

use egui::Id;

use super::drag::DropAt;
use super::{CARD_HEIGHT, ROW_HEIGHT};
use crate::model::{QueuePosition, QueueSnapshot, Track, previous_count_after_move};

/// The full queue.
pub struct Entries<'a> {
    pub all: Vec<&'a Track>,
    /// The key of each track (see [`crate::ui::queue_keys::QueueKeys`]).
    pub keys: Vec<u64>,
    /// The number of previous tracks. The current track, if there is one, is at this index.
    pub previous_count: usize,
    pub has_current: bool,
    /// The number of upcoming tracks at the front that cannot move.
    pub fixed: usize,
}

/// The part of the queue that has a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Previous,
    Current,
    Next,
}

/// A row of the list: a track (its index in the full queue) or the slot for the dragged item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Track(usize),
    Slot,
}

pub enum RowKind<'a> {
    /// `index` is its position in the full queue. `section` is where it shows, which changes
    /// while the user drags a track.
    Track {
        track: &'a Track,
        section: Section,
        index: usize,
    },
    /// The position for the dragged track.
    Slot,
}

pub struct Row<'a> {
    /// The animation id. When the queue changes, rows glide to their new position.
    pub id: Id,
    pub kind: RowKind<'a>,
    pub height: f32,
}

/// The slot for the dragged item.
#[derive(Clone, Copy)]
pub struct Slot {
    pub id: Id,
    pub height: f32,
}

impl<'a> Entries<'a> {
    pub fn new(queue: &'a QueueSnapshot, keys: &[u64]) -> Self {
        Self {
            all: whole_queue(queue).collect(),
            keys: keys.to_vec(),
            previous_count: queue.previous.len(),
            has_current: queue.current.is_some(),
            fixed: queue.fixed(),
        }
    }

    /// True if the track at `index` is the current track, which shows as the card.
    pub fn is_current(&self, index: usize) -> bool {
        self.has_current && index == self.previous_count
    }

    /// The key of the current track. The same track played again is a different entry.
    pub fn current_key(&self) -> Option<u64> {
        self.has_current.then(|| self.keys[self.previous_count])
    }

    /// The index of the first upcoming track.
    pub fn next_start(&self) -> usize {
        self.previous_count + usize::from(self.has_current)
    }

    /// The position of the track at `index`, which is not the current track.
    pub fn position(&self, index: usize) -> QueuePosition {
        if index < self.previous_count {
            QueuePosition::Previous(index)
        } else {
            QueuePosition::Next(index - self.next_start())
        }
    }

    /// True if the track at `index` cannot move: the app already sent it to Spotify.
    pub fn is_locked(&self, index: usize) -> bool {
        matches!(self.position(index), QueuePosition::Next(next) if next < self.fixed)
    }

    /// The section of the row number `row` when there are `previous_count` previous tracks.
    fn section(&self, row: usize, previous_count: usize) -> Section {
        if row < previous_count {
            Section::Previous
        } else if self.has_current && row == previous_count {
            Section::Current
        } else {
            Section::Next
        }
    }

    /// The list without the track at `lifted`, which the user drags.
    pub fn without(&self, lifted: Option<usize>) -> Vec<(Entry, Section)> {
        (0..self.all.len())
            .filter(|index| Some(*index) != lifted)
            .map(|index| {
                let section = self.section(index, self.previous_count);
                (Entry::Track(index), section)
            })
            .collect()
    }

    /// The list after a drop at `drop_at`, with the slot in place of the dragged item. The tracks
    /// that the item passes already show on their new side. With no drop position, the slot is at
    /// the old position of the track at `lifted`, which the user drags.
    pub fn with_slot(
        &self,
        drop_at: Option<DropAt>,
        lifted: Option<usize>,
    ) -> Vec<(Entry, Section)> {
        let mut entries: Vec<Entry> = (0..self.all.len())
            .filter(|index| Some(*index) != lifted)
            .map(Entry::Track)
            .collect();
        let mut previous_count = self.previous_count;
        match (drop_at, lifted) {
            (Some(DropAt::Move { from, to }), _) => {
                entries.insert(to, Entry::Slot);
                previous_count =
                    previous_count_after_move(previous_count, self.has_current, from, to);
            }
            (Some(DropAt::Next(index)), _) => {
                let at = self.next_start() + index;
                entries.insert(at.min(entries.len()), Entry::Slot);
            }
            (None, Some(from)) => entries.insert(from, Entry::Slot),
            (None, None) => {}
        }
        entries
            .iter()
            .enumerate()
            .map(|(row, entry)| (*entry, self.section(row, previous_count)))
            .collect()
    }

    /// The rows of `entries`.
    pub fn rows(&self, entries: &[(Entry, Section)], slot: Slot) -> Vec<Row<'a>> {
        entries
            .iter()
            .map(|(entry, section)| match entry {
                Entry::Track(index) => Row {
                    id: row_id(self.keys[*index]),
                    kind: RowKind::Track {
                        track: self.all[*index],
                        section: *section,
                        index: *index,
                    },
                    height: if self.is_current(*index) {
                        CARD_HEIGHT
                    } else {
                        ROW_HEIGHT
                    },
                },
                Entry::Slot => Row {
                    id: slot.id,
                    kind: RowKind::Slot,
                    height: slot.height,
                },
            })
            .collect()
    }
}

/// True if the entry at `index` of the full queue (see [`whole_queue`]) can move in it. In the
/// last seconds of a track, the app already sent the next track to Spotify. That track and the
/// current track cannot move.
pub fn can_move(queue: &QueueSnapshot, index: usize) -> bool {
    let previous_count = queue.previous.len();
    let has_current = queue.current.is_some();
    match index.checked_sub(previous_count + usize::from(has_current)) {
        Some(next) => next >= queue.fixed(),
        None => index < previous_count || queue.fixed() == 0,
    }
}

/// The previous tracks, the current track and the upcoming tracks, in order.
pub fn whole_queue(queue: &QueueSnapshot) -> impl Iterator<Item = &Track> {
    queue
        .previous
        .iter()
        .chain(&queue.current)
        .chain(&queue.next)
}

/// Each row has a key from its entry (see [`Entries::keys`]). Thus, when the queue moves, each
/// row glides to its new position and does not jump. This also works when a track is in the queue
/// more than one time.
pub fn row_id(key: u64) -> Id {
    Id::unique(("queue-row", key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_data::track as data_track;

    fn track(id: char) -> Track {
        data_track(&id.to_string(), &id.to_string())
    }

    fn queue(previous: &str, current: &str, next: &str) -> QueueSnapshot {
        QueueSnapshot {
            previous: previous.chars().map(track).collect(),
            current: current.chars().map(track).next(),
            next: next.chars().map(track).collect(),
            ..QueueSnapshot::default()
        }
    }

    /// The rows after a drop, as `"ab|c|de"` (previous|current|next), with "_" for the slot.
    fn after_drop(queue: &QueueSnapshot, drop_at: Option<DropAt>, lifted: Option<usize>) -> String {
        let keys: Vec<u64> = (0..whole_queue(queue).count() as u64).collect();
        let entries = Entries::new(queue, &keys);
        let rows = entries.with_slot(drop_at, lifted);
        [Section::Previous, Section::Current, Section::Next]
            .map(|wanted| {
                rows.iter()
                    .filter(|(_, section)| *section == wanted)
                    .map(|(entry, _)| match entry {
                        Entry::Track(index) => entries.all[*index].name.as_str(),
                        Entry::Slot => "_",
                    })
                    .collect::<String>()
            })
            .join("|")
    }

    #[test]
    fn the_slot_opens_where_the_dragged_track_goes() {
        let queue = queue("ab", "c", "de");
        let moved = |from, to| after_drop(&queue, Some(DropAt::Move { from, to }), Some(from));
        assert_eq!(moved(3, 4), "ab|c|e_");
        assert_eq!(moved(3, 0), "_ab|c|e");
        assert_eq!(moved(0, 4), "b|c|de_");
        assert_eq!(after_drop(&queue, Some(DropAt::Next(1)), None), "ab|c|d_e");
    }

    #[test]
    fn the_tracks_that_the_current_track_passes_show_on_their_new_side() {
        let queue = queue("ab", "c", "de");
        let drop_at = Some(DropAt::Move { from: 2, to: 3 });
        assert_eq!(after_drop(&queue, drop_at, Some(2)), "abd|_|e");
    }

    #[test]
    fn a_track_away_from_the_queue_keeps_its_position() {
        let queue = queue("ab", "c", "de");
        assert_eq!(after_drop(&queue, None, Some(1)), "a_|c|de");
        assert_eq!(after_drop(&queue, None, None), "ab|c|de");
    }

    #[test]
    fn only_the_sent_next_track_is_locked() {
        let mut queue = queue("a", "b", "cd");
        queue.next_locked = true;
        let entries = Entries::new(&queue, &[0, 1, 2, 3]);
        assert_eq!(
            [0, 2, 3].map(|index| entries.is_locked(index)),
            [false, true, false]
        );
        assert_eq!(entries.current_key(), Some(1));
        assert!(entries.is_current(1));
    }

    /// The names of the tracks of `queue` that can move, with "-" for the others.
    fn movable(queue: &QueueSnapshot) -> String {
        whole_queue(queue)
            .enumerate()
            .map(|(i, track)| {
                if can_move(queue, i) {
                    track.name.as_str()
                } else {
                    "-"
                }
            })
            .collect()
    }

    #[test]
    fn without_a_current_track_only_the_sent_next_track_cannot_move() {
        let mut queue = QueueSnapshot {
            previous: vec![track('a')],
            current: None,
            next: vec![track('d'), track('e')],
            edits: 0,
            next_locked: false,
        };
        assert_eq!(movable(&queue), "ade");
        queue.next_locked = true;
        assert_eq!(movable(&queue), "a-e");
    }
}
