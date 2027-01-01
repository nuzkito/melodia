//! The title of the sidebar: «Playlists» on the first level. In a folder, the previous level and
//! the folder («Festivals › Resurrection Fest»).

use egui::{Color32, Id, Painter, Pos2, Rect, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2};

use super::drag::{index_after, moving_key};
use super::level::Level;
use super::swallow::Swallow;
use super::{LEVEL_SLIDE_SECONDS, TOOK_POP_SECONDS};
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
        let id = Id::unique("playlists-crumb");

        let since = anim::since_change(&ctx, id.with("level"), self.level.folder(), false);
        anim::keep_animating(&ctx, since, LEVEL_SLIDE_SECONDS);
        let slide = ease_out_cubic(since / LEVEL_SLIDE_SECONDS);
        let mut crumb_ui = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect));
        crumb_ui.multiply_opacity(slide);
        let offset = self.level.slide_dir() * 12.0 * (1.0 - slide);
        let area = Rect::from_x_y_ranges(rect.left() + offset..=detail_right, rect.y_range());

        let width = (detail_right - rect.left()).max(80.0);
        let max_width = previous_max_width(&crumb_ui, width, &current.name);
        let previous_level =
            self.previous_level(&mut crumb_ui, area.left_center(), id, previous, max_width);
        let previous_rect = previous_level.text;
        let chevron = pos2(previous_rect.right() + 11.0, rect.center().y - 1.5);
        icons::chevron(crumb_ui.painter(), chevron, 12.0, true, theme::TEXT_FAINT);
        let current_area = area.with_min_x(previous_rect.right() + CHEVRON_ROOM);
        show_current_level(&crumb_ui, current_area, id, &current.name);

        if previous_level.hot
            && dnd::released(&ctx)
            && let Some(dragged) = self.moving
            && let Some(item) = moving_key(dragged)
            && dnd::take(&ctx).is_some()
        {
            let to = parent.map(|f| f.id.clone());
            let index = index_after(self.library, to.as_deref(), &current.id);
            actions.push(Command::EditLibrary(LibraryEdit::Move { item, to, index }));
            anim::since_trigger(&ctx, id.with("took"), true);
            if let Some(pointer) = ctx.pointer_latest_pos() {
                let to = Rect::from_center_size(previous_rect.left_center(), Vec2::splat(24.0));
                swallow.start(&ctx, dragged, pointer, to);
            }
        }
        CrumbActions {
            back: previous_level.clicked,
            over: previous_level.hot,
        }
    }

    /// The button with the name of the previous level. The user can drag a playlist or folder of
    /// this level to it: then it lights up, and it flashes when it receives the item.
    fn previous_level(
        &self,
        ui: &mut Ui,
        left_center: Pos2,
        id: Id,
        name: &str,
        max_width: f32,
    ) -> PreviousLevel {
        let ctx = ui.ctx().clone();
        let line = |painter: &Painter, color| {
            let font = theme::strong(theme::FONT_TITLE);
            single_line(painter, name, font, color, max_width)
        };
        let text = line(ui.painter(), theme::TEXT_DIM);
        let top = left_center.y - text.size().y / 2.0 - 1.0;
        let text_rect = Rect::from_min_size(pos2(left_center.x, top), text.size());
        let button = text_rect.expand2(vec2(6.0, 4.0));

        let is_target = self.moving.is_some();
        let pointer = ctx.pointer_latest_pos();
        let hot = is_target && pointer.is_some_and(|p| button.expand(6.0).contains(p));
        let glow = anim::tween_bool(&ctx, id.with("target"), is_target, 0.2);
        let hot_t = anim::tween_bool(&ctx, id.with("hot"), hot, 0.12);
        let took = anim::since_trigger(&ctx, id.with("took"), false);
        anim::keep_animating(&ctx, took, TOOK_POP_SECONDS);
        let flash = (1.0 - took / TOOK_POP_SECONDS).max(0.0);
        let mut response = widgets::custom_button(
            ui,
            button,
            id,
            &format!("Back to {name}"),
            true,
            |painter, button, hover, _press| {
                let fill = 0.08 * glow + 0.14 * hot_t + 0.3 * flash;
                if fill > 0.0 {
                    painter.rect(
                        button,
                        theme::RADIUS_SMALL,
                        self.accent.gamma_multiply(fill),
                        Stroke::new(
                            1.0 + 0.5 * hot_t,
                            self.accent.gamma_multiply(0.35 * glow + 0.55 * hot_t),
                        ),
                        StrokeKind::Inside,
                    );
                }
                let color = lerp_color(theme::TEXT_DIM, theme::TEXT, hover.max(hot_t));
                painter.galley(text_rect.min, line(painter, color), color);
            },
        );
        if text.elided {
            response = response.on_hover_text(name);
        }
        PreviousLevel {
            text: text_rect,
            clicked: response.clicked(),
            hot,
        }
    }
}

/// The previous level, as [`Breadcrumb::previous_level`] drew it.
struct PreviousLevel {
    text: Rect,
    clicked: bool,
    /// The dragged item is over it.
    hot: bool,
}

/// The space between the names of the two levels.
const CHEVRON_ROOM: f32 = 22.0;

/// The previous level gets the part of `width` that the current level does not use (the current
/// level keeps half or more). But it never gets less than a third.
fn previous_max_width(ui: &Ui, width: f32, current: &str) -> f32 {
    let font = theme::strong(theme::FONT_TITLE);
    let current_width = ui
        .painter()
        .layout_no_wrap(current.to_owned(), font, theme::TEXT)
        .size()
        .x;
    (width - CHEVRON_ROOM - current_width.min(width * 0.5)).max(width * 0.33)
}

fn show_current_level(ui: &Ui, area: Rect, id: Id, name: &str) {
    let font = theme::strong(theme::FONT_TITLE);
    let text = single_line(
        ui.painter(),
        name,
        font,
        theme::TEXT,
        area.width().max(30.0),
    );
    let top = area.center().y - text.size().y / 2.0 - 2.0;
    let rect = Rect::from_min_size(pos2(area.left(), top), text.size());
    widgets::full_text_tooltip(ui, rect, id.with("current"), &text, name);
    ui.painter().galley(rect.min, text, theme::TEXT);
    widgets::a11y_label(ui, rect, Id::unique("playlists-title"), name);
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
