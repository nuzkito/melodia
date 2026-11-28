//! The title of the sidebar: «Playlists» on the first level. In a folder, the previous level and
//! the folder («Festivals › Resurrection Fest»).

use egui::{Color32, Id, Rect, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2};

use super::drag::{index_after, moving_key};
use super::level::Level;
use super::swallow::Swallow;
use super::{LEVEL_SLIDE, TOOK_POP};
use crate::backend::Command;
use crate::model::{Library, LibraryEdit};
use crate::ui::anim::{self, ease_out_cubic, lerp_color};
use crate::ui::dnd::{self, Dragged};
use crate::ui::icons;
use crate::ui::theme;
use crate::ui::widgets::{self, single_line};

pub struct Breadcrumb<'a> {
    pub level: &'a Level,
    pub library: &'a Library,
    /// The playlist or folder of this level that the user drags.
    pub moving: Option<&'a Dragged>,
    pub accent: Color32,
}

#[derive(Default)]
pub struct CrumbActions {
    /// The user clicked the previous level.
    pub back: bool,
    /// The dragged item is over the previous level.
    pub over: bool,
}

impl Breadcrumb<'_> {
    /// Draws the title. When the user drops the dragged item on the previous level, that level
    /// receives it.
    pub fn show(
        &self,
        ui: &mut Ui,
        rect: Rect,
        detail_right: f32,
        swallow: &mut Swallow,
        actions: &mut Vec<Command>,
    ) -> CrumbActions {
        let ctx = ui.ctx().clone();
        let path = self
            .level
            .folder()
            .map(|id| self.library.path_to(id))
            .unwrap_or_default();
        let Some(current) = path.last() else {
            widgets::list_title(
                ui,
                rect,
                Id::unique("playlists-title"),
                "Playlists",
                "Playlists",
                "",
                detail_right,
            );
            return CrumbActions::default();
        };
        let parent = path.len().checked_sub(2).map(|i| path[i]);
        let previous = parent.map_or("Playlists", |f| f.name.as_str());
        let accent = self.accent;
        let id = Id::unique("playlists-crumb");

        // It slides in with the list.
        let since = anim::since_change(&ctx, id.with("level"), self.level.folder(), false);
        anim::keep_animating(&ctx, since, LEVEL_SLIDE);
        let t = ease_out_cubic(since / LEVEL_SLIDE);
        let dx = self.level.slide_dir() * 12.0 * (1.0 - t);
        let mut crumb_ui = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect));
        crumb_ui.multiply_opacity(t);

        let font = theme::strong(theme::FONT_TITLE);
        // The previous level has the same size as the folder: both are the title.
        let previous_font = font.clone();
        let width = (detail_right - rect.left()).max(80.0);
        // The previous level gets the space that the current level does not use (the current
        // level keeps half or more). But it never gets less than a third.
        let current_width = crumb_ui
            .painter()
            .layout_no_wrap(current.name.clone(), font.clone(), theme::TEXT)
            .size()
            .x;
        let previous_max = (width - 22.0 - current_width.min(width * 0.5)).max(width * 0.33);
        let previous_galley = single_line(
            crumb_ui.painter(),
            previous,
            previous_font.clone(),
            theme::TEXT_DIM,
            previous_max,
        );
        let size = previous_galley.size();
        let top = rect.center().y - size.y / 2.0 - 1.0;
        let previous_rect = Rect::from_min_size(pos2(rect.left() + dx, top), size);
        let button = previous_rect.expand2(vec2(6.0, 4.0));

        // The user can drag a playlist or folder of this level up to here.
        let pointer = ctx.pointer_latest_pos();
        let hot = self.moving.is_some() && pointer.is_some_and(|p| button.expand(6.0).contains(p));
        let glow = anim::tween_bool(&ctx, id.with("target"), self.moving.is_some(), 0.2);
        let hot_t = anim::tween_bool(&ctx, id.with("hot"), hot, 0.12);
        let took = anim::since_trigger(&ctx, id.with("took"), false);
        anim::keep_animating(&ctx, took, TOOK_POP);
        let flash = if took < TOOK_POP {
            1.0 - took / TOOK_POP
        } else {
            0.0
        };
        let response = widgets::custom_button(
            &mut crumb_ui,
            button,
            id,
            &format!("Back to {previous}"),
            true,
            |painter, button, hover, _press| {
                let fill = 0.08 * glow + 0.14 * hot_t + 0.3 * flash;
                if fill > 0.0 {
                    painter.rect(
                        button,
                        theme::RADIUS_SMALL,
                        accent.gamma_multiply(fill),
                        Stroke::new(
                            1.0 + 0.5 * hot_t,
                            accent.gamma_multiply(0.35 * glow + 0.55 * hot_t),
                        ),
                        StrokeKind::Inside,
                    );
                }
                let color = lerp_color(theme::TEXT_DIM, theme::TEXT, hover.max(hot_t));
                let galley = single_line(
                    painter,
                    previous,
                    previous_font.clone(),
                    color,
                    previous_max,
                );
                painter.galley(previous_rect.min, galley, color);
            },
        );
        let response = if previous_galley.elided {
            response.on_hover_text(previous)
        } else {
            response
        };

        let chevron = pos2(previous_rect.right() + 11.0, rect.center().y - 1.5);
        icons::chevron(crumb_ui.painter(), chevron, 12.0, true, theme::TEXT_FAINT);
        let current_left = previous_rect.right() + 22.0;
        let current_galley = single_line(
            crumb_ui.painter(),
            &current.name,
            font,
            theme::TEXT,
            (detail_right - current_left).max(30.0),
        );
        let current_rect = Rect::from_min_size(
            pos2(
                current_left,
                rect.center().y - current_galley.size().y / 2.0 - 2.0,
            ),
            current_galley.size(),
        );
        widgets::full_text_tooltip(
            &crumb_ui,
            current_rect,
            id.with("current"),
            &current_galley,
            &current.name,
        );
        crumb_ui
            .painter()
            .galley(current_rect.min, current_galley, theme::TEXT);
        widgets::a11y_label(
            &crumb_ui,
            current_rect,
            Id::unique("playlists-title"),
            &current.name,
        );

        // The user dropped an item on it: the item goes to the previous level, immediately after
        // this folder.
        if hot
            && dnd::released(&ctx)
            && let Some(dragged) = self.moving
            && let Some(key) = moving_key(dragged)
            && dnd::take(&ctx).is_some()
        {
            let to = parent.map(|f| f.id.clone());
            let index = index_after(self.library, to.as_deref(), &current.id);
            actions.push(Command::EditLibrary(LibraryEdit::Move {
                item: key,
                to,
                index,
            }));
            anim::since_trigger(&ctx, id.with("took"), true);
            if let Some(pointer) = pointer {
                let to = Rect::from_center_size(previous_rect.left_center(), Vec2::splat(24.0));
                swallow.start(&ctx, dragged, pointer, to);
            }
        }
        CrumbActions {
            back: response.clicked(),
            over: hot,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Folder, LibraryItem};
    use egui_kittest::{Harness, kittest::Queryable as _};

    struct Shown {
        level: Level,
        library: Library,
        back: bool,
    }

    fn harness(folder: Option<&str>) -> Harness<'static, Shown> {
        let mut level = Level::default();
        level.go_to(folder.map(Into::into), 1.0);
        let festivals = LibraryItem::Folder(Folder {
            id: "festivals".into(),
            name: "Festivals".into(),
            items: Vec::new(),
        });
        let shown = Shown {
            level,
            library: Library::new(vec![festivals]),
            back: false,
        };
        let mut harness = Harness::builder().with_size([300.0, 60.0]).build_ui_state(
            |ui, shown: &mut Shown| {
                theme::install(ui.ctx());
                let rect = ui.max_rect();
                let crumb = Breadcrumb {
                    level: &shown.level,
                    library: &shown.library,
                    moving: None,
                    accent: theme::DEFAULT_ACCENT,
                };
                let swallow = &mut Swallow::default();
                let actions = crumb.show(ui, rect, rect.right(), swallow, &mut Vec::new());
                shown.back |= actions.back;
            },
            shown,
        );
        harness.run();
        harness
    }

    #[test]
    fn the_first_level_has_no_way_back() {
        let harness = harness(None);
        assert!(harness.query_by_label("Playlists").is_some());
        assert!(harness.query_by_label("Back to Playlists").is_none());
    }

    #[test]
    fn a_click_on_the_previous_level_goes_back() {
        let mut harness = harness(Some("festivals"));
        assert!(harness.query_by_label("Festivals").is_some());
        harness.get_by_label("Back to Playlists").click();
        harness.run();
        assert!(harness.state().back);
    }
}
