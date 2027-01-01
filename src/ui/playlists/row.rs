//! The parts that the rows of playlists and folders share.

use egui::{Color32, Id, Pos2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::model::LibraryKey;
use crate::ui::anim::{ease_out_cubic, lerp_color};
use crate::ui::theme;
use crate::ui::widgets::{self, single_line};

pub struct RowActions {
    /// The user clicked it: show its tracks or its contents.
    pub clicked: bool,
    /// The user right-clicked here: its menu opens.
    pub menu_at: Option<Pos2>,
    /// The position of its name (or of the name to come, while the user types it).
    pub title: Rect,
    /// The user started to drag it, from this point.
    pub drag_from: Option<Pos2>,
}

/// Each row has a key from its level and item. Thus, when the order of the list changes, each row
/// glides to its new position. When a level opens again, its rows come in.
pub fn row_id(level: Option<&str>, key: &LibraryKey) -> Id {
    Id::unique(("playlist-row", level, key))
}

/// The accessible label of a row. A new item has no name until the user types it.
pub fn row_label(name: &str, subtitle: &str) -> String {
    if name.is_empty() {
        format!("{subtitle}, no name yet")
    } else {
        format!("{name} — {subtitle}")
    }
}

/// The color of the name. `hot` (0..1) tells that the row is a target of a drag. While the user
/// types the name, it keeps its space but it is not visible, because the field is over it.
pub fn title_color(accent: Color32, hot: f32, name_is_edited: bool) -> Color32 {
    if name_is_edited {
        Color32::TRANSPARENT
    } else {
        lerp_color(theme::TEXT, accent, 0.6 * hot)
    }
}

pub fn thumb_rect(row: Rect) -> Rect {
    Rect::from_min_size(
        pos2(
            row.left() + widgets::ROW_COVER_INSET,
            row.center().y - widgets::ROW_COVER / 2.0,
        ),
        vec2(widgets::ROW_COVER, widgets::ROW_COVER),
    )
}

/// The card that the highlight of a row fills, in `rect`.
pub fn row_card(rect: Rect) -> Rect {
    rect.shrink2(vec2(2.0, 3.0))
}

/// The highlight of playlist and folder rows: hover (or focus), the accent bar of the selected
/// row, and the accent border of a target.
pub fn row_background(
    painter: &egui::Painter,
    rect: Rect,
    hover: f32,
    focus: f32,
    selected: f32,
    hot: f32,
    accent: Color32,
) {
    let background = row_card(rect);
    if hover > 0.0 || selected > 0.0 {
        painter.rect_filled(
            background,
            theme::RADIUS_MEDIUM,
            Color32::from_white_alpha((10.0 * hover + 12.0 * selected) as u8),
        );
    }
    widgets::focus_ring(painter, background, theme::RADIUS_MEDIUM, focus);
    if selected > 0.0 {
        let height = 22.0 * ease_out_cubic(selected);
        let accent_bar = Rect::from_center_size(
            pos2(background.left() + 1.5, rect.center().y),
            vec2(3.0, height),
        );
        painter.rect_filled(accent_bar, 1.5, accent.gamma_multiply(selected));
    }
    if hot > 0.0 {
        painter.rect(
            background,
            theme::RADIUS_MEDIUM,
            accent.gamma_multiply(0.14 * hot),
            Stroke::new(1.0 + 0.5 * hot, accent.gamma_multiply(0.9 * hot)),
            StrokeKind::Inside,
        );
    }
}

/// The name and the line under it, from `left`, with the width `width`. A tooltip shows a cut name
/// in full. Returns the position of the name.
#[expect(clippy::too_many_arguments)]
pub fn row_text(
    ui: &Ui,
    id: Id,
    painter: &egui::Painter,
    rect: Rect,
    left: f32,
    width: f32,
    name: &str,
    subtitle: &str,
    title_color: Color32,
) -> Rect {
    let title = single_line(
        painter,
        name,
        theme::regular(theme::FONT_BODY),
        title_color,
        width,
    );
    let sub = single_line(
        painter,
        subtitle,
        theme::regular(theme::FONT_SMALL),
        theme::TEXT_DIM,
        width,
    );
    let block = title.size().y + 3.0 + sub.size().y;
    let top = rect.center().y - block / 2.0;
    let title_rect = Rect::from_min_size(pos2(left, top), title.size());
    widgets::full_text_tooltip(ui, title_rect, id.with("title"), &title, name);
    painter.galley(title_rect.min, title, title_color);
    painter.galley(pos2(left, title_rect.bottom() + 3.0), sub, theme::TEXT_DIM);
    title_rect
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_has_a_different_id_on_each_level() {
        let key = LibraryKey::Playlist("running".into());
        assert_eq!(row_id(None, &key), row_id(None, &key));
        assert_ne!(row_id(None, &key), row_id(Some("festivals"), &key));
        let folder = LibraryKey::Folder("running".into());
        assert_ne!(row_id(None, &key), row_id(None, &folder));
    }

    #[test]
    fn the_cover_is_in_the_card_with_equal_space_above_and_below() {
        let row = Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, widgets::ROW_HEIGHT));
        let (thumb, card) = (thumb_rect(row), row_card(row));
        assert!(card.contains_rect(thumb));
        assert_eq!(thumb.center().y, card.center().y);
    }
}
