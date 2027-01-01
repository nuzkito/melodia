//! Right column: the queue (previous tracks, the current track and the upcoming tracks), with
//! drag and drop. The current track is a card with the playback controls. The card grows from its
//! row and stays pinned to an edge while the list scrolls. While the music plays on a different
//! device, the column only tells where.
//!
//! [`QueueView`] puts the parts together. Each part is in its own file. The parts with state
//! ([`CurrentCard`], [`AddedTracks`]) keep it in their own struct. `list.rs` extends the view, and
//! uses the state of the view.

mod added;
mod card;
mod drag;
mod entries;
mod face;
mod list;
mod messages;
mod state;

use egui::{Color32, Id, Rect, Stroke, StrokeKind, Ui, pos2, vec2};

pub use self::state::QueueState;

use self::added::AddedTracks;
use self::card::{Card, CardStyle, CurrentCard};
use self::drag::Dragging;
use self::entries::whole_queue;
use super::anim::{self, lerp, lerp_color};
use super::queue_keys::QueueKeys;
use super::textures::TextureCache;
use super::theme;
use super::track_row::ROW_HEIGHT;
use super::widgets::{a11y_label, custom_button, single_line};
use crate::backend::Command;
use crate::model::{Device, PlaybackSnapshot, QueueSnapshot};

const TITLE_HEIGHT: f32 = 40.0;
const CARD_HEIGHT: f32 = 204.0;

#[derive(Default)]
pub struct QueueView {
    /// The key of the current track that the list last scrolled to.
    scrolled_to: Option<u64>,
    /// A key for each entry of the full queue, for the animations of its row.
    keys: QueueKeys,
    /// The drop slot was on the screen in the last frame.
    slot_shown: bool,
    /// The card of the current track.
    card: CurrentCard,
    /// The keys of the full queue in the last frame.
    last_keys: Vec<u64>,
    /// The tracks that the user adds.
    added: AddedTracks,
}

pub struct QueueData<'a> {
    pub queue: &'a QueueSnapshot,
    pub playback: &'a PlaybackSnapshot,
    /// The different device where the music plays, if it is not in this app.
    pub elsewhere: Option<&'a Device>,
    /// The command of «Play here» while the music is on a different device (nothing if this app
    /// cannot play).
    pub play_here: Option<Command>,
    pub accent: Color32,
}

impl QueueView {
    /// The user asked to add a track to the queue in a different way (the «＋» of a track). If it
    /// goes out of view, a notice tells this.
    pub fn expect_arrival(&mut self) {
        self.added.expect(&self.last_keys);
    }

    /// Draws the queue. Returns true if a dragged item is over it.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        data: &QueueData<'_>,
        textures: &mut TextureCache,
        actions: &mut Vec<Command>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let queue = data.queue;
        let time = ctx.input(|i| i.time);
        self.keys
            .update(whole_queue(queue).map(|track| track.uri.as_str()), time);
        let dragging = Dragging::current(&ctx, rect, queue);
        let over = dragging.as_ref().is_some_and(Dragging::over_target);
        let title = Rect::from_min_size(rect.min, vec2(rect.width(), TITLE_HEIGHT));
        Self::title(ui, title, queue, dragging.is_none(), actions);

        // The user drags a search result or a playlist: the queue lights up as the position to
        // drop it.
        let comes_from_outside = dragging.as_ref().is_some_and(Dragging::comes_from_outside);
        let glow = anim::tween_bool(&ctx, Id::unique("queue-drop-glow"), comes_from_outside, 0.2);
        if glow > 0.001 {
            let hot = anim::tween_bool(&ctx, Id::unique("queue-drop-hot"), over, 0.15);
            let strength = glow * lerp(0.35, 1.0, hot);
            ui.painter().rect(
                rect.expand2(vec2(14.0, 8.0)),
                theme::RADIUS_LARGE,
                data.accent.gamma_multiply(0.05 * strength),
                Stroke::new(1.0, data.accent.gamma_multiply(0.5 * strength)),
                StrokeKind::Inside,
            );
        }

        let content = Rect::from_min_max(
            pos2(rect.left() - 8.0, title.bottom() + 6.0),
            pos2(rect.right() + 8.0, rect.bottom()),
        );
        let dragging = dragging.as_ref();
        if data.elsewhere.is_none() && has_tracks(queue) {
            self.list(ui, content, data, textures, actions, dragging);
            return over;
        }
        self.slot_shown = false;
        self.last_keys.clear();
        match data.elsewhere {
            Some(device) => messages::elsewhere(ui, content, device, dragging, data, actions),
            None => self.empty(ui, content, dragging, data, actions),
        }
        over
    }

    /// «Queue» and «Clear» (while there is something to clear and the user drags nothing).
    fn title(
        ui: &mut Ui,
        rect: Rect,
        queue: &QueueSnapshot,
        can_clear: bool,
        actions: &mut Vec<Command>,
    ) {
        if can_clear && has_tracks(queue) {
            let label = "Clear";
            let button = Rect::from_min_max(
                pos2(rect.right() - 64.0, rect.top() + 6.0),
                pos2(rect.right() + 6.0, rect.bottom() - 8.0),
            );
            let response = custom_button(
                ui,
                button,
                Id::unique("clear-queue"),
                "Clear the queue",
                true,
                |painter, r, hover, _| {
                    let color = lerp_color(theme::TEXT_FAINT, theme::TEXT, hover);
                    let galley = single_line(
                        painter,
                        label,
                        theme::regular(theme::FONT_SMALL),
                        color,
                        r.width(),
                    );
                    painter.galley(
                        pos2(
                            r.right() - galley.size().x - 6.0,
                            r.center().y - galley.size().y / 2.0 + 1.0,
                        ),
                        galley,
                        color,
                    );
                },
            )
            .on_hover_text("Removes every song and stops playback");
            if response.clicked() {
                actions.push(Command::ClearQueue);
            }
        }

        let painter = ui.painter();
        let galley = single_line(
            painter,
            "Queue",
            theme::strong(theme::FONT_TITLE),
            theme::TEXT,
            200.0,
        );
        let pos = pos2(rect.left(), rect.center().y - galley.size().y / 2.0 - 2.0);
        let title_rect = Rect::from_min_size(pos, galley.size());
        painter.galley(pos, galley, theme::TEXT);
        a11y_label(ui, title_rect, Id::unique("queue-title"), "Queue");
    }

    /// Nothing is in the queue: an empty card (with the volume), and a message under it.
    fn empty(
        &mut self,
        ui: &mut Ui,
        content: Rect,
        dragging: Option<&Dragging>,
        data: &QueueData<'_>,
        actions: &mut Vec<Command>,
    ) {
        let rect = Rect::from_min_size(content.min, vec2(content.width(), CARD_HEIGHT));
        let card = Card {
            id: Id::unique("empty-card"),
            track: None,
            cover: None,
            style: CardStyle {
                alpha: 1.0,
                morph: 1.0,
                pinned: false,
                equalizer_motion: 0.0,
                accent: data.accent,
                time: ui.ctx().input(|i| i.time),
            },
        };
        self.card.show(ui, rect, &card, data.playback, actions);
        let below = Rect::from_min_max(pos2(content.left(), rect.bottom() + 8.0), content.max);
        messages::empty(ui, below, dragging, data.accent, actions);
    }
}

fn has_tracks(queue: &QueueSnapshot) -> bool {
    whole_queue(queue).next().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_data::track;

    #[test]
    fn a_queue_with_only_previous_tracks_is_not_empty() {
        let mut queue = QueueSnapshot::default();
        assert!(!has_tracks(&queue));
        queue.previous.push(track("1", "Innuendo"));
        assert!(has_tracks(&queue));
    }
}
