//! The menu of a folder, which opens with a right click on it.

use egui::{Color32, Context, Id, Key, Margin, Order, Pos2, vec2};

use crate::backend::Command;
use crate::model::{Folder, Library, LibraryEdit};
use crate::ui::anim;
use crate::ui::backdrop;
use crate::ui::devices::text_row;
use crate::ui::theme;

const MENU_WIDTH: f32 = 180.0;

#[derive(Default)]
pub struct FolderMenu {
    /// The menu that shows. It stays while it fades out after it closes.
    shown: Option<ShownMenu>,
    is_open: bool,
}

struct ShownMenu {
    /// The ID of its folder.
    id: String,
    pos: Pos2,
    since: f64,
}

impl FolderMenu {
    /// Opens the menu of the folder `id` at `pos`.
    pub fn open(&mut self, id: String, pos: Pos2, since: f64) {
        self.shown = Some(ShownMenu { id, pos, since });
        self.is_open = true;
    }

    pub fn close(&mut self) {
        self.is_open = false;
    }

    /// Draws the menu. «Delete folder» puts the contents of the folder in its position. Returns
    /// the folder when the user selects «Rename folder».
    pub fn show<'a>(
        &mut self,
        ctx: &Context,
        library: &'a Library,
        accent: Color32,
        actions: &mut Vec<Command>,
    ) -> Option<&'a Folder> {
        let open = anim::tween_bool(ctx, Id::unique("folder-menu-open"), self.is_open, 0.16);
        let menu = self.shown.as_ref()?;
        let folder = library.folder(&menu.id);
        if folder.is_none() || (!self.is_open && open <= 0.001) {
            *self = Self::default();
            return None;
        }
        let (pos, since) = (menu.pos, menu.since);
        let interactive = self.is_open;
        let (mut rename, mut delete) = (false, false);
        let area = egui::Area::new(Id::unique("folder-menu"))
            .order(Order::Foreground)
            .fixed_pos(pos + vec2(0.0, 4.0 - (1.0 - open) * 8.0))
            .constrain(true)
            .show(ctx, |ui| {
                ui.set_opacity(open);
                if !interactive {
                    ui.disable();
                }
                egui::Frame::new()
                    .corner_radius(theme::RADIUS_LARGE)
                    .shadow(ctx.global_style().visuals.popup_shadow)
                    .show(ui, |ui| {
                        backdrop::framed(ui, Margin::same(8), accent, |ui| {
                            ui.set_width(MENU_WIDTH);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let id = Id::unique("folder-menu");
                            rename = text_row(
                                ui,
                                MENU_WIDTH,
                                id.with("rename"),
                                "Rename folder",
                                accent,
                            )
                            .clicked();
                            delete = text_row(
                                ui,
                                MENU_WIDTH,
                                id.with("delete"),
                                "Delete folder",
                                accent,
                            )
                            .clicked();
                        });
                    });
            });
        if !interactive {
            return None;
        }
        if rename {
            self.close();
            return folder;
        }
        if delete {
            actions.push(Command::EditLibrary(LibraryEdit::DeleteFolder {
                id: menu.id.clone(),
            }));
            self.close();
        } else {
            // The click that opened it does not close it.
            let menu = area.response.rect;
            let clicked_outside = ctx.input(|i| {
                i.time > since
                    && i.pointer.any_click()
                    && i.pointer.interact_pos().is_some_and(|p| !menu.contains(p))
            });
            if clicked_outside || ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.close();
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LibraryItem;
    use egui::pos2;

    fn library() -> Library {
        Library::new(vec![LibraryItem::Folder(Folder {
            id: "festivals".into(),
            name: "Festivals".into(),
            items: Vec::new(),
        })])
    }

    /// Draws one frame of the open menu, with `events`.
    fn show(menu: &mut FolderMenu, library: &Library, events: Vec<egui::Event>) {
        let ctx = Context::default();
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let renamed = menu.show(ui.ctx(), library, theme::DEFAULT_ACCENT, &mut Vec::new());
            assert!(renamed.is_none());
        });
        output.textures_delta.clear();
    }

    fn opened() -> FolderMenu {
        let mut menu = FolderMenu::default();
        menu.open("festivals".into(), pos2(10.0, 10.0), 0.0);
        menu
    }

    #[test]
    fn the_menu_goes_away_with_its_folder() {
        let mut menu = opened();
        show(&mut menu, &library(), vec![]);
        assert!(menu.is_open);
        show(&mut menu, &Library::default(), vec![]);
        assert!(!menu.is_open && menu.shown.is_none());
    }

    #[test]
    fn escape_closes_the_menu() {
        let mut menu = opened();
        let escape = egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        show(&mut menu, &library(), vec![escape]);
        assert!(!menu.is_open);
    }
}
