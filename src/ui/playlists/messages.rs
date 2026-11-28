//! The messages that replace the list: an empty level, or playlists that could not load.

use egui::{Color32, Id, Pos2, Rect, Ui, pos2, vec2};

use crate::ui::icons;
use crate::ui::theme;
use crate::ui::widgets::{self, pill_button};

/// There is nothing to show on this level. Returns true if the user clicked «Create a playlist».
pub fn empty_level(ui: &mut Ui, rect: Rect, in_folder: bool, accent: Color32) -> bool {
    if in_folder {
        empty_state_with_button(
            ui,
            rect,
            "This folder is empty",
            "Drop playlists on it from the level above, or create a new one here.",
            "Create a playlist",
            accent,
            |p, c, color| icons::folder(p, c, 26.0, 0.0, color),
        )
    } else {
        empty_state_with_button(
            ui,
            rect,
            "You have no playlists",
            "Create your first one to start saving songs.",
            "Create a playlist",
            accent,
            |p, c, color| icons::music_note(p, c, 26.0, color),
        )
    }
}

/// A message with a button under it. Returns true if the user clicked the button.
pub fn empty_state_with_button(
    ui: &mut Ui,
    rect: Rect,
    title: &str,
    subtitle: &str,
    button: &str,
    accent: Color32,
    paint_icon: impl FnOnce(&egui::Painter, Pos2, Color32),
) -> bool {
    let area = Rect::from_min_size(rect.min, vec2(rect.width(), rect.height().min(320.0)));
    let bottom = widgets::empty_state(
        ui,
        area,
        Id::unique("playlists-message"),
        title,
        subtitle,
        1.0,
        paint_icon,
    );
    let button_rect = Rect::from_center_size(
        pos2(area.center().x, bottom + 32.0),
        vec2((rect.width() - 24.0).min(190.0), 36.0),
    );
    pill_button(
        ui,
        button_rect,
        Id::unique("playlists-message-button"),
        button,
        accent.gamma_multiply(0.22),
        theme::TEXT,
        true,
    )
    .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable as _};

    /// Clicks «Create a playlist» on an empty level that shows `title`.
    fn clicked(in_folder: bool, title: &str) -> bool {
        let mut harness = Harness::builder().with_size([300.0, 400.0]).build_ui_state(
            move |ui, clicked: &mut bool| {
                theme::install(ui.ctx());
                let rect = ui.max_rect();
                *clicked |= empty_level(ui, rect, in_folder, theme::DEFAULT_ACCENT);
            },
            false,
        );
        harness.run();
        assert!(harness.query_by_label_contains(title).is_some());
        harness.get_by_label("Create a playlist").click();
        harness.run();
        *harness.state()
    }

    #[test]
    fn an_empty_level_offers_a_new_playlist() {
        assert!(clicked(false, "You have no playlists"));
        assert!(clicked(true, "This folder is empty"));
    }
}
