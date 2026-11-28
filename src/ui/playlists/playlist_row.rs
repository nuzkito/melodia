//! The row of one playlist.

use egui::{Color32, CursorIcon, Id, Rect, Role, Sense, Ui, WidgetInfo, pos2};

use super::row::{RowActions, drag_start, row_background, row_text, thumb_rect};
use crate::model::Playlist;
use crate::ui::anim::{self, ease_out_cubic, lerp, lerp_color};
use crate::ui::dnd;
use crate::ui::icons;
use crate::ui::textures::Cover;
use crate::ui::theme;
use crate::ui::widgets;

pub struct RowState {
    /// A dragged track is over this row.
    pub target: bool,
    /// The user drags a track to some position.
    pub dragging_track: bool,
    /// Its tracks show.
    pub selected: bool,
    /// The seconds after the user dropped a track here, for the ✓.
    pub added: Option<f32>,
    /// The progress of its fade-in (0..1).
    pub appear: f32,
    /// Spotify did not create it yet: «New playlist» shows under its name, and it does nothing.
    pub new: bool,
    /// The user edits its name: the field is on its line in place of the name.
    pub naming: bool,
    /// Its menu (right click) is open: it stays lit, as on hover.
    pub menu_open: bool,
}

/// One playlist: cover, name and count. A click on it shows its tracks. The user can also drag it
/// into the queue or to a different position in the list.
pub fn playlist_row(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    playlist: &Playlist,
    cover: Option<&Cover>,
    state: RowState,
    accent: Color32,
) -> RowActions {
    let ctx = ui.ctx().clone();
    let dragging = dnd::is_dragging(&ctx);
    let sense = if state.new {
        Sense::hover()
    } else {
        Sense::click_and_drag()
    };
    let mut response = ui.interact(rect, id, sense);
    if !dragging && !state.new {
        response = response.on_hover_cursor(CursorIcon::PointingHand);
        if !playlist.editable {
            response = response.on_hover_text(format!(
                "It belongs to {}: from here, Spotify only lets you use your own playlists and the ones you collaborate on.",
                playlist.owner
            ));
        }
    }
    let subtitle = subtitle(playlist, state.new);
    response.widget_info(|| {
        WidgetInfo::labeled(
            Role::Label,
            true,
            if playlist.name.is_empty() {
                // A new playlist, before it has a name.
                format!("{subtitle}, no name yet")
            } else {
                format!("{} — {}", playlist.name, subtitle)
            },
        )
    });

    // Tab goes to the row and Enter opens it (egui changes Enter into a click).
    let focused = response.has_focus();
    let hover = anim::tween_bool(
        &ctx,
        id.with("hover"),
        !dragging && (response.contains_pointer() || focused || state.menu_open),
        0.18,
    );
    let focus = anim::tween_bool(&ctx, id.with("focus"), focused, 0.12);
    let hot = anim::tween_bool(
        &ctx,
        id.with("target"),
        state.target && playlist.editable,
        0.12,
    );
    // While the user drags a track, the playlists that cannot receive it become dim.
    let dim = anim::tween_bool(
        &ctx,
        id.with("dim"),
        state.dragging_track && !playlist.editable,
        0.2,
    );
    let alpha = lerp(1.0, 0.35, dim) * state.appear;
    let selected = anim::tween_bool(&ctx, id.with("selected"), state.selected, 0.18);

    let mut painter = ui.painter().clone();
    painter.multiply_opacity(alpha);
    row_background(&painter, rect, hover, focus, selected, hot, accent);

    let thumb = thumb_rect(rect);
    widgets::paint_playlist_cover(ui, thumb, cover, alpha);

    // ＋ while a track is over it, then ✓ after the drop.
    let check = state.added.map_or(0.0, |t| {
        if t < 1.4 {
            ease_out_cubic(t / 0.25)
        } else {
            1.0 - ease_out_cubic((t - 1.4) / 0.25)
        }
    });
    if state.added.is_some_and(|t| t < 1.7) {
        ctx.request_repaint();
    }
    let badge = hot.max(check);
    let badge_width = if badge > 0.01 { 30.0 } else { 0.0 };

    let text_left = thumb.right() + widgets::ROW_TEXT_GAP;
    let text_width = (rect.right() - 10.0 - badge_width - text_left).max(30.0);
    let title_color = lerp_color(theme::TEXT, accent, 0.6 * hot);
    // While the user types the name, the layout includes the name but it is not visible. The
    // field is on its line, above it.
    let title_color = if state.naming {
        Color32::TRANSPARENT
    } else {
        title_color
    };
    let title = row_text(
        ui,
        id,
        &painter,
        rect,
        text_left,
        text_width,
        &playlist.name,
        &subtitle,
        title_color,
    );

    if badge > 0.01 {
        let center = pos2(rect.right() - 22.0, rect.center().y);
        painter.circle_filled(center, 12.0 * badge, accent.gamma_multiply(0.25 * badge));
        icons::plus_to_check(&painter, center, 13.0, check, accent.gamma_multiply(badge));
    }

    let menu_at = (!dragging && response.secondary_clicked())
        .then(|| response.interact_pointer_pos().or(ctx.pointer_latest_pos()))
        .flatten();
    RowActions {
        clicked: response.clicked(),
        menu_at,
        title,
        drag_from: drag_start(&ctx, &response),
    }
}

/// The line under the name of `playlist`, which is `new` if Spotify did not create it yet.
fn subtitle(playlist: &Playlist, new: bool) -> String {
    if new {
        "New playlist".to_owned()
    } else if playlist.editable {
        playlist.count_line()
    } else {
        format!("By {}", playlist.owner)
    }
}

/// A playlist that Spotify did not create yet, with the name `name`: empty and of the user.
pub fn new_playlist(name: &str) -> Playlist {
    Playlist {
        id: String::new(),
        name: name.to_owned(),
        owner: String::new(),
        total: 0,
        cover: None,
        editable: true,
        snapshot: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_data::playlist;

    #[test]
    fn the_line_under_the_name_tells_the_kind_of_playlist() {
        let mine = playlist("running", "Running");
        assert_eq!(subtitle(&mine, false), mine.count_line());
        let others = Playlist {
            owner: "Pablo".into(),
            editable: false,
            ..mine
        };
        assert_eq!(subtitle(&others, false), "By Pablo");
        assert_eq!(subtitle(&new_playlist("Running"), true), "New playlist");
    }
}
