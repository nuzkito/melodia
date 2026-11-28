//! The row of one folder.

use std::collections::HashMap;

use egui::{Color32, CursorIcon, Id, Rect, Role, Sense, Ui, WidgetInfo, pos2};

use super::TOOK_POP;
use super::row::{RowActions, drag_start, row_background, row_text, thumb_rect};
use crate::model::{Folder, Playlist};
use crate::ui::anim::{self, bump, lerp, lerp_color};
use crate::ui::dnd;
use crate::ui::icons;
use crate::ui::textures::{THUMB_PX, TextureCache};
use crate::ui::theme;
use crate::ui::widgets;

/// The pop of a folder that just received an item.
pub fn took_id(folder: &str) -> Id {
    Id::unique(("folder-took", folder))
}

/// The color of a folder: the color of the cover of its first playlist, or gray if there is no
/// cover.
pub fn folder_color(
    folder: &Folder,
    playlists: &HashMap<&str, &Playlist>,
    textures: &mut TextureCache,
    time: f64,
) -> Color32 {
    folder
        .first_playlist()
        .and_then(|id| playlists.get(id))
        .and_then(|playlist| playlist.cover.as_deref())
        .and_then(|url| textures.get(url, THUMB_PX, time))
        .and_then(|cover| cover.accent)
        .unwrap_or(theme::FOLDER_GRAY)
}

pub struct FolderRowState {
    /// A dragged playlist or folder is over it, and goes into it on a drop.
    pub hot: bool,
    /// The user drags a track to some position (a track cannot go into a folder).
    pub dragging_track: bool,
    /// The open playlist is in it, at some level.
    pub holds_selected: bool,
    /// The user edits its name: the field is on its line in place of the name.
    pub renaming: bool,
    /// The card of a folder that the app did not create yet: «New folder» under its name.
    pub is_new: bool,
    /// The progress of its fade-in (0..1).
    pub appear: f32,
}

/// One folder: its tile (tinted with `color`), name and count. A click on it shows its contents.
/// Its lid opens on hover, and opens wide when a dragged item can go in. The user can drag it to a
/// different position in the list or into a different folder.
pub fn folder_row(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    folder: &Folder,
    color: Color32,
    state: &FolderRowState,
    accent: Color32,
) -> RowActions {
    let ctx = ui.ctx().clone();
    let dragging = dnd::is_dragging(&ctx);
    let mut response = ui.interact(rect, id, Sense::click_and_drag());
    if !dragging {
        response = response.on_hover_cursor(CursorIcon::PointingHand);
    }
    let subtitle = if state.is_new {
        "New folder".to_owned()
    } else {
        folder.count_line()
    };
    response.widget_info(|| {
        WidgetInfo::labeled(
            Role::Label,
            true,
            if folder.name.is_empty() {
                // A new folder, before it has a name.
                format!("{subtitle}, no name yet")
            } else {
                format!("{} — {}", folder.name, subtitle)
            },
        )
    });

    let focused = response.has_focus();
    let hover = anim::tween_bool(
        &ctx,
        id.with("hover"),
        !dragging && (response.contains_pointer() || focused),
        0.18,
    );
    let focus = anim::tween_bool(&ctx, id.with("focus"), focused, 0.12);
    let hot = anim::tween_bool(&ctx, id.with("target"), state.hot, 0.12);
    let dim = anim::tween_bool(&ctx, id.with("dim"), state.dragging_track, 0.2);
    let alpha = lerp(1.0, 0.35, dim) * state.appear;
    // Its bar is fainter than the bar of a playlist: the open item is in it.
    let selected = 0.55 * anim::tween_bool(&ctx, id.with("selected"), state.holds_selected, 0.18);
    // Its color fades in when the cover of that color loads.
    let tint = anim::tween(
        &ctx,
        id.with("tint"),
        f32::from(color != theme::FOLDER_GRAY),
        0.3,
    );
    let color = lerp_color(theme::FOLDER_GRAY, color, tint);

    let mut painter = ui.painter().clone();
    painter.multiply_opacity(alpha);
    row_background(&painter, rect, hover, focus, selected, hot, accent);

    // The lid opens a little on hover and wide over a target. The folder pops when it receives
    // an item.
    let lid = (0.35 * hover).max(hot);
    let took = anim::since_trigger(&ctx, took_id(&folder.id), false);
    anim::keep_animating(&ctx, took, TOOK_POP);
    let pop = if took < TOOK_POP {
        1.0 + 0.12 * bump(took / TOOK_POP)
    } else {
        1.0
    };
    let thumb = thumb_rect(rect).scale_from_center(pop);
    icons::folder_tile(&painter, thumb, color, lid, 1.0);

    let text_left = thumb_rect(rect).right() + widgets::ROW_TEXT_GAP;
    let text_width = (rect.right() - 34.0 - text_left).max(30.0);
    let title_color = lerp_color(theme::TEXT, accent, 0.6 * hot);
    // While the user changes the name, the layout includes the name but it is not visible. The
    // field is on its line, above it.
    let title_color = if state.renaming {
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
        &folder.name,
        &subtitle,
        title_color,
    );
    // A chevron on hover: a click opens the folder.
    if hover > 0.0 && !state.renaming {
        icons::chevron(
            &painter,
            pos2(rect.right() - 18.0 + 3.0 * (1.0 - hover), rect.center().y),
            14.0,
            true,
            theme::TEXT_DIM.gamma_multiply(hover),
        );
    }

    let menu_at = response
        .secondary_clicked()
        .then(|| response.interact_pointer_pos().or(ctx.pointer_latest_pos()))
        .flatten();
    RowActions {
        clicked: response.clicked(),
        menu_at,
        title,
        drag_from: drag_start(&ctx, &response),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LibraryItem;
    use crate::test_data::playlist;

    #[test]
    fn a_folder_is_gray_until_the_cover_of_its_first_playlist_loads() {
        let folder = Folder {
            id: "festivals".into(),
            name: "Festivals".into(),
            items: vec![LibraryItem::Playlist("metal".into())],
        };
        let metal = Playlist {
            cover: Some("https://covers/metal".into()),
            ..playlist("metal", "Metal")
        };
        let by_id = HashMap::from([("metal", &metal)]);
        let mut textures = TextureCache::default();
        let color = folder_color(&folder, &by_id, &mut textures, 0.0);
        assert_eq!(color, theme::FOLDER_GRAY);
        assert_eq!(textures.take_requests().len(), 1);
    }
}
