//! The card of the current track: cover, title, the seek bar, the transport buttons and the
//! volume.

use std::time::Instant;

use egui::{Color32, Id, Pos2, Rect, Sense, Ui, UiBuilder, pos2, vec2};

use super::CARD_HEIGHT;
use super::face::{CARD_COVER, CARD_HEART_ROOM, Face, FaceLayout, card_shape, paint_face, texts};
use crate::backend::Command;
use crate::model::{PlaybackSnapshot, Track};
use crate::ui::album;
use crate::ui::anim::{self, ease_out_cubic};
use crate::ui::artist;
use crate::ui::dnd;
use crate::ui::liked;
use crate::ui::player_controls::{SeekBar, VolumeSlider, transport};
use crate::ui::textures::Cover;
use crate::ui::theme;
use crate::ui::widgets::{self, a11y_label};

/// The state of the card.
#[derive(Default)]
pub struct CurrentCard {
    seek: SeekBar,
    volume: VolumeSlider,
    /// The last current track's card (see [`LeavingCard`]).
    leaving: Option<LeavingCard>,
}

/// What the card of a track last showed. Thus its controls can fade out as they were when it
/// stops as the current track.
#[derive(Clone, Copy)]
struct LeavingCard {
    /// The row id of the card.
    id: Id,
    progress_ms: u64,
    is_playing: bool,
}

/// The contents of a card.
pub struct Card<'a> {
    /// Its row id.
    pub id: Id,
    /// `None`: the placeholder of the empty queue.
    pub track: Option<&'a Track>,
    pub cover: Option<&'a Cover>,
    pub style: CardStyle,
}

#[derive(Clone, Copy)]
pub struct CardStyle {
    /// The opacity of the full card.
    pub alpha: f32,
    /// 0 while it is still a row, 1 when it is the full card.
    pub morph: f32,
    /// Pinned to the top or the bottom of the list (it floats over the rows).
    pub pinned: bool,
    /// The motion (0..1) of the equalizer.
    pub playing: f32,
    pub accent: Color32,
    pub time: f64,
}

impl CardStyle {
    /// The opacity of the controls. They fade in while the card grows from a row.
    fn reveal(&self) -> f32 {
        ease_out_cubic((self.morph - 0.4) / 0.6)
    }
}

impl Card<'_> {
    /// Paints all but the controls. `lift` is its shadow (0..1).
    fn paint(&self, ui: &mut Ui, rect: Rect, lift: f32) -> FaceLayout {
        let style = &self.style;
        let face = Face {
            id: self.id,
            track: self.track,
            cover: self.cover,
            morph: style.morph,
            alpha: style.alpha,
            lift,
            playing: style.playing,
            accent: style.accent,
            time: style.time,
        };
        paint_face(ui, rect, &face)
    }

    /// The links and the ♥ of `track`, over the drag handle, so that they get the clicks.
    fn links(&self, ui: &mut Ui, rect: Rect, track: &Track, layout: &FaceLayout) {
        let (id, style) = (self.id, &self.style);
        let line = layout.card_subtitle;
        let font = theme::regular(theme::FONT_BODY);
        artist::links(ui, id, track, line, font.clone());
        album::link(ui, id, track, line, font);
        // After the links, so that it is over them and also shows there.
        if let Some(galley) = &layout.card_subtitle_galley {
            widgets::full_text_tooltip(ui, line, id.with("subtitle"), galley, &track.subtitle());
        }
        // Level with the cover, at the right edge. It comes in with the other parts of the
        // card while the card grows from a row.
        let reveal = style.reveal();
        if liked::can_like(track) && reveal > 0.0 {
            let center = pos2(
                card_shape(rect).right() - 14.0 - CARD_HEART_ROOM / 2.0,
                layout.thumb.center().y,
            );
            let alpha = style.alpha * reveal;
            liked::heart_button(ui, center, id, track, 1.0, alpha, style.accent);
        }
    }
}

impl CurrentCard {
    /// Draws the card in `rect`. The user drags it by its top part (cover and title). Returns the
    /// point where the drag starts. Without a track (empty queue), it shows a placeholder, the
    /// user cannot drag it, and only the volume works.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        card: &Card<'_>,
        playback: &PlaybackSnapshot,
        actions: &mut Vec<Command>,
    ) -> Option<Pos2> {
        let ctx = ui.ctx().clone();
        let id = card.id;
        // Without a track, the user cannot seek or skip, whatever Spotify tells.
        let idle;
        let playback = if card.track.is_some() {
            playback
        } else {
            idle = PlaybackSnapshot {
                track: None,
                is_playing: false,
                progress_ms: 0,
                ..playback.clone()
            };
            &idle
        };
        let shape = card_shape(rect);
        // It covers the rows below it, also for the pointer (and only for the pointer: it is not a
        // Tab stop).
        ui.interact(shape, id.with("card"), Sense::CLICK);
        let lift = anim::tween_bool(&ctx, id.with("pinned"), card.style.pinned, 0.18);
        let (name, details) = texts(card.track);
        a11y_label(ui, shape, id.with("label"), &format!("{name} — {details}"));
        let layout = card.paint(ui, rect, lift);

        let mut grab = None;
        if let Some(track) = card.track {
            let handle =
                Rect::from_min_max(shape.min, pos2(shape.right(), layout.thumb.bottom() + 8.0));
            let mut response = ui.interact(handle, id.with("drag"), Sense::CLICK | Sense::DRAG);
            if !dnd::is_dragging(&ctx) {
                response = response.on_hover_cursor(egui::CursorIcon::Grab);
            }
            // The point where the button went down, as for the other rows.
            if response.drag_started() {
                grab = ctx
                    .input(|i| i.pointer.press_origin())
                    .or(response.interact_pointer_pos());
            }
            card.links(ui, rect, track, &layout);
        }

        let controls = CardControls {
            seek: &mut self.seek,
            volume: &mut self.volume,
        };
        controls.show(ui, rect, id, playback, &card.style, actions);
        if card.track.is_some() {
            self.leaving = Some(LeavingCard {
                id,
                progress_ms: playback.progress_at(Instant::now()),
                is_playing: playback.is_playing,
            });
        }
        grab
    }

    /// Draws `card`, of `track`, which changes back into a row. Its controls fade out as they were
    /// when it was the current track. They do not respond.
    pub fn show_leaving(
        &self,
        ui: &mut Ui,
        rect: Rect,
        card: &Card<'_>,
        track: &Track,
        playback: &PlaybackSnapshot,
    ) {
        card.paint(ui, rect, 0.0);
        let (progress_ms, is_playing) = match self.leaving {
            Some(leaving) if leaving.id == card.id => (leaving.progress_ms, leaving.is_playing),
            _ => (track.duration_ms, false),
        };
        // Measure it now, so that the position stays the same.
        let playback = PlaybackSnapshot {
            track: Some(track.clone()),
            is_playing,
            progress_ms,
            measured_at: Instant::now(),
            ..playback.clone()
        };
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect));
        ui.disable();
        let controls = CardControls {
            seek: &mut SeekBar::default(),
            volume: &mut VolumeSlider::default(),
        };
        controls.show(
            &mut ui,
            rect,
            card.id,
            &playback,
            &card.style,
            &mut Vec::new(),
        );
    }
}

/// The controls of a card, with their own state. The current card uses the state of the view. A
/// card that changes back into a row gets a new state.
struct CardControls<'a> {
    seek: &'a mut SeekBar,
    volume: &'a mut VolumeSlider,
}

impl CardControls<'_> {
    /// The seek bar, the transport buttons and the volume of the card in `rect`.
    fn show(
        self,
        ui: &mut Ui,
        rect: Rect,
        id: Id,
        playback: &PlaybackSnapshot,
        style: &CardStyle,
        actions: &mut Vec<Command>,
    ) {
        let accent = style.accent;
        // The controls keep their position in the full card. While the card grows from a row, they
        // fade in and show when the card uncovers them (and the opposite when it becomes a row).
        let reveal = style.reveal();
        if reveal <= 0.0 {
            return;
        }
        let full = card_shape(Rect::from_min_size(
            rect.min,
            vec2(rect.width(), CARD_HEIGHT),
        ));
        let mut controls =
            ui.new_child(UiBuilder::new().id_salt(id.with("controls")).max_rect(full));
        controls.set_clip_rect(card_shape(rect).intersect(ui.clip_rect()));
        controls.multiply_opacity(style.alpha * reveal);
        let pad = 14.0;
        let seek = Rect::from_min_size(
            pos2(
                full.left() + pad + 2.0,
                full.top() + pad + CARD_COVER + 16.0,
            ),
            vec2(full.width() - 2.0 * (pad + 2.0), 34.0),
        );
        self.seek.show(
            &mut controls,
            seek,
            id.with("seek"),
            playback,
            accent,
            actions,
        );
        let controls_y = seek.bottom() + 30.0;
        let transport_x = full.left() + pad + 78.0;
        transport(
            &mut controls,
            pos2(transport_x, controls_y),
            0.7,
            id.with("transport"),
            playback,
            actions,
        );
        // The volume fills the remaining part of the row, after the "next" button (it goes to 72
        // px right of the transport center at this scale). In a narrow queue, only the speaker
        // fits: it goes in the gap between that button and the right edge.
        let next_right = transport_x + 72.0;
        // Aligned with the right end of the seek bar.
        let volume_right = seek.right();
        let volume_left = if volume_right - (next_right + 20.0) >= VolumeSlider::MIN_WIDTH {
            next_right + 20.0
        } else {
            next_right
        };
        let volume = Rect::from_min_max(
            pos2(volume_left, controls_y - 16.0),
            pos2(volume_right, controls_y + 16.0),
        );
        self.volume.show(
            &mut controls,
            volume,
            id.with("volume"),
            playback,
            accent,
            actions,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_data::track;
    use egui::Context;

    fn style(morph: f32) -> CardStyle {
        CardStyle {
            alpha: 1.0,
            morph,
            pinned: false,
            playing: 0.0,
            accent: theme::DEFAULT_ACCENT,
            time: 0.0,
        }
    }

    /// The state after one frame of the card of `track`, which plays at 30 s.
    fn shown(track: Option<&Track>) -> CurrentCard {
        let ctx = Context::default();
        theme::install(&ctx);
        let mut current = CurrentCard::default();
        let playback = PlaybackSnapshot {
            track: track.cloned(),
            progress_ms: 30_000,
            ..PlaybackSnapshot::idle()
        };
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, CARD_HEIGHT));
            let card = Card {
                id: Id::unique("card"),
                track,
                cover: None,
                style: style(1.0),
            };
            current.show(ui, rect, &card, &playback, &mut Vec::new());
        });
        output.textures_delta.clear();
        current
    }

    #[test]
    fn the_controls_come_in_after_the_card_starts_to_grow() {
        assert!(style(0.4).reveal() <= 0.0);
        assert!(style(0.7).reveal() > 0.0);
        assert_eq!(style(1.0).reveal(), 1.0);
    }

    #[test]
    fn the_card_keeps_the_position_that_it_showed_last() {
        let leaving = shown(Some(&track("1", "Innuendo"))).leaving.unwrap();
        assert_eq!(leaving.progress_ms, 30_000);
        assert!(!leaving.is_playing);
    }

    #[test]
    fn the_placeholder_of_the_empty_queue_does_not_leave() {
        assert!(shown(None).leaving.is_none());
    }
}
