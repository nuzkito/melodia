//! The queue, as the UI knows it. Edits show immediately, and snapshots from before the last edit
//! do not undo them (see «Optimistic changes and old states» in `docs/queue.md`).

use crate::model::{QueueEdit, QueueSnapshot};

#[derive(Default)]
pub struct QueueState {
    snapshot: QueueSnapshot,
    /// The number of queue edits sent. Snapshots from before them are old.
    edits_sent: u64,
}

impl QueueState {
    pub fn snapshot(&self) -> &QueueSnapshot {
        &self.snapshot
    }

    pub fn on_snapshot(&mut self, snapshot: QueueSnapshot) {
        // A snapshot from before the last edit would undo that edit on the screen.
        if snapshot.edits >= self.edits_sent {
            self.snapshot = snapshot;
        }
    }

    /// The UI sends `edit`. A dropped track stays at the drop position.
    pub fn on_edit(&mut self, edit: &QueueEdit) {
        let queue = &mut self.snapshot;
        if queue.current.is_some() {
            let fixed = queue.fixed();
            edit.apply(
                &mut queue.previous,
                queue.current.as_ref(),
                &mut queue.next,
                fixed,
            );
        }
        self.edits_sent += 1;
    }

    /// The UI asks to empty the queue.
    pub fn on_clear(&mut self) {
        self.snapshot = QueueSnapshot {
            edits: self.snapshot.edits,
            ..QueueSnapshot::default()
        };
        self.edits_sent += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_data::track;

    fn playing() -> QueueState {
        let mut state = QueueState::default();
        state.on_snapshot(QueueSnapshot {
            current: Some(track("1", "Innuendo")),
            ..QueueSnapshot::default()
        });
        state
    }

    fn insert() -> QueueEdit {
        QueueEdit::Insert {
            index: 0,
            track: track("2", "Under Pressure"),
        }
    }

    #[test]
    fn an_edit_shows_immediately_and_an_older_snapshot_does_not_undo_it() {
        let mut state = playing();
        state.on_edit(&insert());
        state.on_snapshot(QueueSnapshot::default());
        assert_eq!(state.snapshot().next, [track("2", "Under Pressure")]);
        state.on_snapshot(QueueSnapshot {
            edits: 1,
            ..QueueSnapshot::default()
        });
        assert!(state.snapshot().next.is_empty());
    }

    #[test]
    fn an_empty_queue_waits_for_the_backend() {
        let mut state = QueueState::default();
        state.on_edit(&insert());
        assert!(state.snapshot().next.is_empty());
    }

    #[test]
    fn a_clear_empties_the_queue_and_counts_as_an_edit() {
        let mut state = playing();
        let before = state.snapshot().clone();
        state.on_clear();
        state.on_snapshot(before);
        assert_eq!(state.snapshot(), &QueueSnapshot::default());
    }
}
