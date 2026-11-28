//! The name that the user edits in the sidebar: the new name of a folder, in its row, or the name
//! of a new playlist or folder, in a card at the top of the level.

use egui::{Color32, Context, Id, Key, Rect, Ui, UiBuilder, pos2};

use super::folder_row::{FolderRowState, folder_row};
use super::playlist_row::{RowState, new_playlist, playlist_row};
use super::row::{row_card, thumb_rect};
use crate::model::Folder;
use crate::ui::anim::{self, ease_out_cubic};
use crate::ui::icons;
use crate::ui::theme;
use crate::ui::widgets;

/// The height of the field that replaces a name.
const RENAME_FIELD_HEIGHT: f32 = 22.0;
/// The seconds for the rows to make space for the card of a new item (or to close the gap that it
/// leaves)…
pub const NEW_CARD_SHIFT: f32 = 0.2;
/// …and the seconds for the card to fade in when there is space (or to fade out before the gap
/// closes).
const NEW_CARD_FADE: f32 = 0.2;

/// The field with the name, if the user edits one.
#[derive(Default)]
pub struct NameEditor {
    naming: Option<Naming>,
}

/// The name that the user accepted.
#[derive(Debug, PartialEq)]
pub enum Named {
    Folder { id: String, name: String },
    NewFolder(String),
    NewPlaylist(String),
}

/// The item that the field gives a name to.
#[derive(Clone, PartialEq, Eq)]
enum Subject {
    /// The folder with this ID, with a new name.
    Folder(String),
    /// A new folder…
    NewFolder,
    /// …or a new playlist. Their card shows at the top of the level until the app creates it.
    NewPlaylist,
}

/// The name that the user edits in a row: the name of a folder, or of a new item.
struct Naming {
    subject: Subject,
    name: String,
    /// The field should get the focus (and select the name) when the click that opened it ends.
    focus: bool,
    /// The time that the field opened. Each time, a new card fades in.
    since: f64,
    /// The seconds that a new card waits before it fades in, while the rows make space for it.
    /// This is 0 if the card opens again while it is still there and fades out.
    delay: f32,
    /// The time that the user dropped a new card, and its opacity at that time. The card fades out
    /// (it does not accept input), and then the rows close the gap.
    closing: Option<(f64, f32)>,
}

impl Naming {
    fn new(subject: Subject, now: f64, delay: f32) -> Self {
        Self {
            subject,
            name: String::new(),
            focus: true,
            since: now,
            delay,
            closing: None,
        }
    }

    /// The card of a new item (not a folder with a new name).
    fn is_new(&self) -> bool {
        !matches!(self.subject, Subject::Folder(_))
    }

    /// The user gives the folder `id` a new name.
    fn renames(&self, id: &str) -> bool {
        matches!(&self.subject, Subject::Folder(folder) if folder == id)
    }

    /// The opacity of the card of a new item. It fades in after the rows make space for it, and
    /// fades out when the user drops it. `None` after it fades out.
    fn card_alpha(&self, ctx: &Context) -> Option<f32> {
        match self.closing {
            None => {
                let t = (anim::elapsed_since(ctx, self.since) - self.delay) / NEW_CARD_FADE;
                Some(ease_out_cubic(t))
            }
            Some((at, from)) => {
                // Same speed as a full fade: from half opacity, half the time.
                let t = anim::elapsed_since(ctx, at) / (NEW_CARD_FADE * from);
                (from > 0.0 && t < 1.0).then_some(from * (1.0 - t))
            }
        }
    }
}

impl NameEditor {
    /// The user starts to give `folder` a new name.
    pub fn rename(&mut self, folder: &Folder, now: f64) {
        let mut naming = Naming::new(Subject::Folder(folder.id.clone()), now, 0.0);
        naming.name.clone_from(&folder.name);
        self.naming = Some(naming);
    }

    /// Opens the card of a new folder (see [`Self::open_card`]).
    pub fn open_folder_card(&mut self, ctx: &Context) {
        self.open_card(ctx, Subject::NewFolder);
    }

    /// Opens the card of a new playlist (see [`Self::open_card`]).
    pub fn open_playlist_card(&mut self, ctx: &Context) {
        self.open_card(ctx, Subject::NewPlaylist);
    }

    /// The user edits no name, immediately and without a fade-out.
    pub fn close(&mut self) {
        self.naming = None;
    }

    /// Closes the card of a new item, immediately and without a fade-out.
    pub fn close_card(&mut self) {
        if self.has_card() {
            self.close();
        }
    }

    /// The card of a new item is open (or fades out).
    pub fn has_card(&self) -> bool {
        self.naming.as_ref().is_some_and(Naming::is_new)
    }

    /// The user gives the folder `id` a new name.
    pub fn renames(&self, id: &str) -> bool {
        self.naming.as_ref().is_some_and(|n| n.renames(id))
    }

    /// The folder that gets a new name.
    pub fn renamed_folder(&self) -> Option<&str> {
        match &self.naming.as_ref()?.subject {
            Subject::Folder(id) => Some(id),
            Subject::NewFolder | Subject::NewPlaylist => None,
        }
    }

    /// The opacity of the card of a new item. The card goes away when it has faded out.
    pub fn card_alpha(&mut self, ctx: &Context) -> Option<f32> {
        let naming = self.naming.as_ref().filter(|n| n.is_new())?;
        let alpha = naming.card_alpha(ctx);
        match alpha {
            Some(alpha) if alpha < 1.0 || naming.closing.is_some() => ctx.request_repaint(),
            Some(_) => {}
            None => self.naming = None,
        }
        alpha
    }

    /// Adds the card of a new item (`subject`) at the top of the level, with the focus on the field
    /// for its name. If the card is already there, it only gets the focus. A card of the other
    /// type changes into this one at the same position.
    fn open_card(&mut self, ctx: &Context, subject: Subject) {
        let now = ctx.input(|i| i.time);
        match &mut self.naming {
            Some(naming) if naming.subject == subject => {
                naming.focus = true;
                // The card fades out: the rows still keep space for it.
                if naming.closing.take().is_some() {
                    naming.since = now;
                    naming.delay = 0.0;
                }
            }
            // The rows already keep space for it.
            Some(naming) if naming.is_new() => *naming = Naming::new(subject, now, 0.0),
            _ => self.naming = Some(Naming::new(subject, now, NEW_CARD_SHIFT)),
        }
    }

    /// Keeps the name that the user edits as it was. The card of a new item first fades out.
    /// Then the rows below close the gap.
    fn cancel(&mut self, ctx: &Context) {
        match &mut self.naming {
            Some(naming) if naming.is_new() => {
                if naming.closing.is_none() {
                    let alpha = naming.card_alpha(ctx).unwrap_or(0.0);
                    naming.closing = Some((ctx.input(|i| i.time), alpha));
                    naming.focus = false;
                }
            }
            _ => self.naming = None,
        }
    }

    /// The card of a new item, at the top of the level: a folder or a playlist with no name yet.
    /// The line under it says «New folder» or «New playlist». The card has the field for its name.
    /// Returns the name when the user accepts it.
    pub fn card(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        id: Id,
        appear: f32,
        accent: Color32,
    ) -> Option<Named> {
        let naming = self.naming.as_ref()?;
        let closing = naming.closing.is_some();
        let title = if naming.subject == Subject::NewPlaylist {
            let state = RowState {
                target: false,
                dragging_track: false,
                selected: false,
                added: None,
                appear,
                new: true,
                naming: true,
                menu_open: false,
            };
            let playlist = new_playlist(&naming.name);
            playlist_row(ui, rect, id, &playlist, None, state, accent).title
        } else {
            let folder = Folder {
                id: String::new(),
                name: naming.name.clone(),
                items: Vec::new(),
            };
            let state = FolderRowState {
                hot: false,
                dragging_track: false,
                holds_selected: false,
                renaming: true,
                is_new: true,
                appear,
            };
            folder_row(ui, rect, id, &folder, theme::FOLDER_GRAY, &state, accent).title
        };
        let mut field_ui = ui.new_child(UiBuilder::new().id_salt("new-card-field"));
        field_ui.multiply_opacity(appear);
        if closing {
            // It is not dimmed: it only fades out with the card.
            field_ui.visuals_mut().disabled_alpha = 1.0;
            field_ui.disable();
        }
        self.field(&mut field_ui, rect, title, None, accent)
    }

    /// The field with the name of `folder` (`None`: a new item), in its row (`row`) on the line of
    /// its name (`title`, where it was drawn). The line under it stays. Enter, ✓ or a click on a
    /// different area changes the name (or creates the item). Esc (or an empty name) keeps it as
    /// it was (or removes the new item). Returns the name when the user accepts it.
    pub fn field(
        &mut self,
        ui: &mut Ui,
        row: Rect,
        title: Rect,
        folder: Option<&Folder>,
        accent: Color32,
    ) -> Option<Named> {
        let renaming = self.naming.as_mut()?;
        // A new card that fades out shows only its field.
        let closing = renaming.closing.is_some();
        let subject = renaming.subject.clone();
        let (id, label, accept_label, hint) = match subject {
            Subject::Folder(_) => (
                Id::unique("folder-rename"),
                "New name of the folder",
                "Rename folder",
                "Folder name",
            ),
            Subject::NewFolder => (
                Id::unique("folder-new-name"),
                "Name of the new folder",
                "Create folder",
                "Folder name",
            ),
            Subject::NewPlaylist => (
                Id::unique("new-playlist-name"),
                "Name of the new playlist",
                "Create playlist",
                "Playlist name",
            ),
        };
        // If the field asks for the focus during the click, egui removes it again.
        let clicking = ui.input(|i| i.pointer.any_pressed() || i.pointer.any_released());
        // (When the user drops a new card, its focus request stops.)
        if renaming.focus && !clicking {
            renaming.focus = false;
            ui.memory_mut(|m| m.request_focus(id));
            // Select the full name, so that the user can type a new name in its place.
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::default(),
                    egui::text::CCursor::new(renaming.name.chars().count()),
                )));
            state.store(ui.ctx(), id);
            ui.ctx().request_repaint();
        } else if renaming.focus {
            ui.ctx().request_repaint();
        }
        // The distance from the tile and the card's right edge is the same as the distance from
        // the tile to its left edge. Its text starts at the position of the name.
        let card = row_card(row);
        let gap = thumb_rect(row).left() - card.left();
        let field = Rect::from_min_max(
            pos2(
                title.left() - widgets::COMPACT_FIELD_PAD,
                title.center().y - RENAME_FIELD_HEIGHT / 2.0,
            ),
            pos2(
                card.right() - gap,
                title.center().y + RENAME_FIELD_HEIGHT / 2.0,
            ),
        );
        let response = widgets::text_field(
            ui,
            field,
            id,
            label,
            &mut renaming.name,
            hint,
            widgets::FieldStyle::Compact,
            accent,
        );
        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let escape = (response.has_focus() || response.lost_focus())
            && ui.input(|i| i.key_pressed(Key::Escape));
        let valid = !renaming.name.trim().is_empty();
        let accept = widgets::icon_button(
            ui,
            pos2(field.right() - 12.0, field.center().y),
            20.0,
            id.with("accept"),
            accept_label,
            valid,
            |painter, center, color| {
                let color = if valid {
                    accent
                } else {
                    color.gamma_multiply(0.5)
                };
                icons::plus_to_check(painter, center, 13.0, 1.0, color);
            },
        );
        if closing {
            return None;
        }
        if escape {
            self.cancel(ui.ctx());
        } else if enter && !valid {
            // There is no name yet: continue to type.
            ui.memory_mut(|m| m.request_focus(id));
        } else if response.lost_focus() || accept.clicked() {
            let name = renaming.name.trim().to_owned();
            // There is no name: the folder keeps its name, or the new item goes away.
            if !valid {
                self.cancel(ui.ctx());
                return None;
            }
            self.naming = None;
            return match (subject, folder) {
                (Subject::Folder(_), Some(folder)) => {
                    (name != folder.name).then(|| Named::Folder {
                        id: folder.id.clone(),
                        name,
                    })
                }
                (Subject::Folder(_), None) => None,
                (Subject::NewFolder, _) => Some(Named::NewFolder(name)),
                (Subject::NewPlaylist, _) => Some(Named::NewPlaylist(name)),
            };
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The card's opacity at `time` (seconds), at egui's default speed.
    fn alpha_at(naming: &Naming, time: f64) -> Option<f32> {
        let ctx = Context::default();
        let input = egui::RawInput {
            time: Some(time),
            ..Default::default()
        };
        let mut alpha = None;
        let mut output = ctx.run_ui(input, |ui| alpha = naming.card_alpha(ui.ctx()));
        output.textures_delta.clear();
        alpha
    }

    fn new_card() -> Naming {
        Naming::new(Subject::NewFolder, 10.0, NEW_CARD_SHIFT)
    }

    #[test]
    fn a_new_folder_card_fades_in_once_the_rows_made_room_for_it() {
        let card = new_card();
        assert_eq!(
            alpha_at(&card, 10.1),
            Some(0.0),
            "the rows are still moving"
        );
        assert_eq!(alpha_at(&card, 10.2), Some(0.0));
        let mid = alpha_at(&card, 10.3).unwrap();
        assert!(mid > 0.0 && mid < 1.0);
        assert_eq!(alpha_at(&card, 10.4), Some(1.0));
    }

    #[test]
    fn a_dropped_new_folder_card_fades_out_before_the_gap_closes() {
        let mut card = new_card();
        card.closing = Some((20.0, 1.0));
        let mid = alpha_at(&card, 20.1).unwrap();
        assert!((mid - 0.5).abs() < 1e-3);
        assert_eq!(alpha_at(&card, 20.2), None, "gone: the rows move up");

        // The user dropped it at half opacity: it fades out in half the time.
        card.closing = Some((20.0, 0.5));
        assert!(alpha_at(&card, 20.05).is_some());
        assert_eq!(alpha_at(&card, 20.1), None);
    }

    fn folder() -> Folder {
        Folder {
            id: "festivals".into(),
            name: "Festivals".into(),
            items: Vec::new(),
        }
    }

    #[test]
    fn a_rename_is_not_a_card() {
        let mut editor = NameEditor::default();
        editor.rename(&folder(), 0.0);
        assert!(editor.renames("festivals") && !editor.has_card());
        assert_eq!(editor.renamed_folder(), Some("festivals"));
        editor.close_card();
        assert!(editor.renames("festivals"));
    }

    #[test]
    fn a_card_changes_its_kind_without_a_new_wait() {
        let ctx = Context::default();
        let mut editor = NameEditor::default();
        editor.open_folder_card(&ctx);
        assert_eq!(editor.naming.as_ref().unwrap().delay, NEW_CARD_SHIFT);
        editor.open_playlist_card(&ctx);
        let naming = editor.naming.as_ref().unwrap();
        assert!(naming.subject == Subject::NewPlaylist);
        assert_eq!(naming.delay, 0.0);
    }

    #[test]
    fn a_card_that_fades_out_comes_back_when_it_opens_again() {
        let ctx = Context::default();
        let mut editor = NameEditor::default();
        editor.open_folder_card(&ctx);
        editor.cancel(&ctx);
        assert!(editor.naming.as_ref().unwrap().closing.is_some());
        editor.open_folder_card(&ctx);
        assert!(editor.naming.as_ref().unwrap().closing.is_none());
    }

    #[test]
    fn a_rename_closes_immediately() {
        let mut editor = NameEditor::default();
        editor.rename(&folder(), 0.0);
        editor.cancel(&Context::default());
        assert!(editor.naming.is_none());
    }
}
