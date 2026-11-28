//! What replaces the list: the hint of an empty queue, the position to drop an item on it, and the
//! device where the music plays.

use egui::{Color32, Id, Rect, Stroke, StrokeKind, Ui, pos2, vec2};

use super::QueueData;
use super::drag::{Dragging, DropAt};
use crate::backend::Command;
use crate::model::Device;
use crate::ui::anim::{self, lerp_color};
use crate::ui::dnd;
use crate::ui::icons;
use crate::ui::theme;
use crate::ui::widgets::{self, a11y_label, single_line};

/// A hint under the card of an empty queue, or the position to drop the dragged item.
pub fn empty(
    ui: &mut Ui,
    rect: Rect,
    dragging: Option<&Dragging>,
    accent: Color32,
    actions: &mut Vec<Command>,
) {
    if let Some(dragging) = dragging.filter(|d| d.comes_from_outside()) {
        drop_zone(ui, rect, dragging, accent, actions);
        return;
    }
    widgets::empty_state(
        ui,
        rect,
        Id::unique("queue-empty"),
        "The queue is empty",
        "Search for a song and press play, or drag a song or a playlist here.",
        1.0,
        |p, c, color| icons::music_note(p, c, 26.0, color),
    );
}

/// The music plays on `device`: no card and no queue, only where it plays and «Play here». An
/// item that the user drops here plays in this app.
pub fn elsewhere(
    ui: &mut Ui,
    content: Rect,
    device: &Device,
    dragging: Option<&Dragging>,
    data: &QueueData<'_>,
    actions: &mut Vec<Command>,
) {
    if let Some(dragging) = dragging.filter(|d| d.comes_from_outside()) {
        drop_zone(ui, content, dragging, data.accent, actions);
        return;
    }
    let bottom = widgets::empty_state(
        ui,
        content,
        Id::unique("queue-elsewhere"),
        &format!("Playing on {}", device.name),
        "Play a song here, or bring the music back.",
        1.0,
        |p, c, color| icons::device(p, c, 26.0, &device.kind, color),
    );
    if let Some(command) = &data.play_here {
        let button =
            Rect::from_center_size(pos2(content.center().x, bottom + 36.0), vec2(140.0, 38.0));
        let response = widgets::pill_button(
            ui,
            button,
            Id::unique("play-here"),
            "Play here",
            data.accent.gamma_multiply(0.22),
            theme::TEXT,
            true,
        );
        if response.clicked() {
            actions.push(command.clone());
        }
    }
}

/// The position to drop a search result, an album or a playlist over an empty queue, to play
/// it.
fn drop_zone(
    ui: &mut Ui,
    rect: Rect,
    dragging: &Dragging,
    accent: Color32,
    actions: &mut Vec<Command>,
) {
    let ctx = ui.ctx().clone();
    let hot = anim::tween_bool(&ctx, Id::unique("queue-empty-hot"), dragging.over, 0.15);
    let zone = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(rect.width() - 16.0, 120.0));
    let painter = ui.painter();
    painter.rect(
        zone,
        theme::RADIUS_LARGE,
        accent.gamma_multiply(0.06 + 0.08 * hot),
        Stroke::new(1.0 + hot, accent.gamma_multiply(0.4 + 0.5 * hot)),
        StrokeKind::Inside,
    );
    let center = zone.center() - vec2(0.0, 14.0);
    painter.circle_filled(center, 16.0, accent.gamma_multiply(0.2 + 0.2 * hot));
    icons::plus_to_check(painter, center, 16.0, 0.0, accent);
    let text = "Drop it here to play it";
    let galley = single_line(
        painter,
        text,
        theme::regular(theme::FONT_BODY),
        theme::TEXT,
        zone.width(),
    );
    let text_rect = Rect::from_center_size(center + vec2(0.0, 32.0), galley.size());
    painter.galley(
        text_rect.min,
        galley,
        lerp_color(theme::TEXT_DIM, theme::TEXT, hot),
    );
    a11y_label(ui, text_rect, Id::unique("queue-drop-here"), text);

    if dragging.over && dnd::released(&ctx) && dnd::take(&ctx).is_some() {
        actions.extend(dragging.drop_command(DropAt::Next(0)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PlaybackSnapshot, QueueSnapshot};
    use egui_kittest::{Harness, kittest::Queryable as _};

    /// Draws «Playing on Kitchen», and clicks «Play here» if it shows.
    fn play_here(command: Option<Command>) -> Vec<Command> {
        let device = Device {
            name: "Kitchen".into(),
            ..crate::test_data::device()
        };
        let mut harness = Harness::builder().with_size([400.0, 400.0]).build_ui_state(
            move |ui, actions: &mut Vec<Command>| {
                theme::install(ui.ctx());
                let data = QueueData {
                    queue: &QueueSnapshot::default(),
                    playback: &PlaybackSnapshot::idle(),
                    elsewhere: Some(&device),
                    play_here: command.clone(),
                    accent: theme::DEFAULT_ACCENT,
                };
                let rect = ui.max_rect();
                elsewhere(ui, rect, &device, None, &data, actions);
            },
            Vec::new(),
        );
        harness.run();
        assert!(
            harness
                .query_by_label_contains("Playing on Kitchen")
                .is_some()
        );
        if let Some(button) = harness.query_by_label("Play here") {
            button.click();
        }
        harness.run();
        harness.state().clone()
    }

    #[test]
    fn play_here_sends_its_command() {
        let command = Command::StartWebPlayer;
        assert_eq!(play_here(Some(command.clone())), [command]);
    }

    #[test]
    fn an_app_that_cannot_play_has_no_play_here() {
        assert_eq!(play_here(None), []);
    }
}
