//! The behavior of the text fields that edit a name in place (of a playlist or a folder).

use egui::text::{CCursor, CCursorRange};
use egui::{Color32, Id, Key, Pos2, Response, Ui};

use super::icons;
use super::widgets::icon_button;

/// Gives the focus to the text field `id` with its full `text` selected, so that the user can type
/// a new text in its place. Returns false if it must wait: during a click, egui removes the focus
/// again. Then call it in the next frame.
pub fn focus_and_select_all(ui: &Ui, id: Id, text: &str) -> bool {
    ui.ctx().request_repaint();
    if ui.input(|i| i.pointer.any_pressed() || i.pointer.any_released()) {
        return false;
    }
    ui.memory_mut(|m| m.request_focus(id));
    let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::default(),
        CCursor::new(text.chars().count()),
    )));
    state.store(ui.ctx(), id);
    true
}

/// What the user did in this frame with a field that edits a name.
pub enum NameEdit {
    Continue,
    Accept,
    Cancel,
}

impl NameEdit {
    /// Enter, a click on a different area or on the ✓ (`accept_clicked`) accepts the name. An
    /// empty name keeps the focus after Enter.
    pub fn read(ui: &Ui, field: &Response, name_is_empty: bool, accept_clicked: bool) -> Self {
        let pressed = |key| ui.input(|i| i.key_pressed(key));
        let had_focus = field.has_focus() || field.lost_focus();
        if had_focus && pressed(Key::Escape) {
            Self::Cancel
        } else if field.lost_focus() && pressed(Key::Enter) && name_is_empty {
            ui.memory_mut(|m| m.request_focus(field.id));
            Self::Continue
        } else if field.lost_focus() || accept_clicked {
            Self::Accept
        } else {
            Self::Continue
        }
    }
}

/// The ✓ of a field that edits a name. Returns true if the user clicked it.
pub fn accept_name_button(
    ui: &mut Ui,
    field: Id,
    center: Pos2,
    (size, glyph_size): (f32, f32),
    label: &str,
    enabled: bool,
    accent: Color32,
) -> bool {
    icon_button(
        ui,
        center,
        size,
        field.with("accept"),
        label,
        enabled,
        |painter, center, color| {
            let color = if enabled {
                accent
            } else {
                color.gamma_multiply(0.5)
            };
            icons::plus_to_check(painter, center, glyph_size, 1.0, color);
        },
    )
    .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable as _};

    struct Field {
        name: String,
        /// The name of the first result. After it, the views remove the field.
        result: Option<&'static str>,
    }

    /// A field with the name `name`, which has the focus.
    fn harness(name: &str) -> Harness<'static, Field> {
        let field = Field {
            name: name.to_owned(),
            result: None,
        };
        let mut harness = Harness::new_ui_state(
            |ui, field: &mut Field| {
                let label = ui.label("Name");
                let response = ui
                    .text_edit_singleline(&mut field.name)
                    .labelled_by(label.id);
                let result = match NameEdit::read(ui, &response, field.name.is_empty(), false) {
                    NameEdit::Continue => None,
                    NameEdit::Accept => Some("accepted"),
                    NameEdit::Cancel => Some("canceled"),
                };
                field.result = field.result.or(result);
            },
            field,
        );
        harness
            .get_by_role(egui::accesskit::Role::TextInput)
            .focus();
        harness.run();
        harness
    }

    #[test]
    fn enter_accepts_a_name() {
        let mut harness = harness("Festivals");
        harness.key_press(Key::Enter);
        harness.run();
        assert_eq!(harness.state().result, Some("accepted"));
    }

    #[test]
    fn enter_does_not_accept_an_empty_name() {
        let mut harness = harness("");
        harness.key_press(Key::Enter);
        harness.run();
        assert_eq!(harness.state().result, None);
        let field = harness.get_by_role(egui::accesskit::Role::TextInput);
        assert!(field.is_focused());
    }

    #[test]
    fn esc_cancels_the_edit() {
        let mut harness = harness("Festivals");
        harness.key_press(Key::Escape);
        harness.run();
        assert_eq!(harness.state().result, Some("canceled"));
    }
}
