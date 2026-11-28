//! The keyboard shortcuts, and the side buttons of the mouse.

use egui::{Context, Key, Modifiers, PointerButton};

use super::MusicApp;
use super::player_state::PlayerState;
use crate::backend::{AuthStatus, Command};

/// The volume step of the keyboard shortcuts, in percent.
const VOLUME_STEP: u8 = 10;

/// «/» opened the search. Its text can arrive one frame later, and the box must not type it.
#[derive(Default)]
pub struct SlashFilter {
    swallow: bool,
}

impl SlashFilter {
    /// Returns true if the user pressed «/» to open the search.
    fn pressed(&mut self, ctx: &Context, typing: bool) -> bool {
        let slash = !typing && pressed(ctx, Modifiers::NONE, Key::Slash);
        self.swallow |= slash;
        if self.swallow {
            // The key also arrives as text (in this frame or a later frame), which the box with the
            // new focus would type. Until the key is released, the UI ignores that text.
            ctx.input_mut(|i| {
                i.events.retain(|event| match event {
                    egui::Event::Text(text) if text == "/" => {
                        self.swallow = false;
                        false
                    }
                    egui::Event::Key {
                        key: Key::Slash,
                        pressed: false,
                        ..
                    } => {
                        self.swallow = false;
                        true
                    }
                    _ => true,
                });
            });
        }
        slash
    }
}

fn pressed(ctx: &Context, modifiers: Modifiers, key: Key) -> bool {
    ctx.input_mut(|i| i.consume_key(modifiers, key))
}

/// Space plays or pauses. While the user types in a text field, the field gets it.
fn play_pause(ctx: &Context, player: &PlayerState, typing: bool, actions: &mut Vec<Command>) {
    if !typing && pressed(ctx, Modifiers::NONE, Key::Space) && player.has_track() {
        actions.push(if player.playback.is_playing {
            Command::Pause
        } else {
            Command::Resume
        });
    }
}

/// Ctrl+Shift+←/→ changes the track.
fn skip(ctx: &Context, player: &PlayerState, actions: &mut Vec<Command>) {
    let ctrl_shift = Modifiers::COMMAND | Modifiers::SHIFT;
    if pressed(ctx, ctrl_shift, Key::ArrowRight) && player.has_track() {
        actions.push(Command::Next);
    }
    if pressed(ctx, ctrl_shift, Key::ArrowLeft) && player.has_track() {
        actions.push(Command::Previous);
    }
}

/// Ctrl+↑/↓ changes the volume.
fn change_volume(ctx: &Context, player: &PlayerState, actions: &mut Vec<Command>) {
    let Some(volume) = player.volume() else {
        return;
    };
    if pressed(ctx, Modifiers::COMMAND, Key::ArrowUp) {
        actions.push(Command::SetVolume {
            percent: volume.saturating_add(VOLUME_STEP).min(100),
        });
    }
    if pressed(ctx, Modifiers::COMMAND, Key::ArrowDown) {
        actions.push(Command::SetVolume {
            percent: volume.saturating_sub(VOLUME_STEP),
        });
    }
}

impl MusicApp {
    pub(super) fn shortcuts(&mut self, ctx: &Context, actions: &mut Vec<Command>) {
        if !matches!(self.auth, AuthStatus::LoggedIn { .. })
            || self.playlist_adds.is_asking()
            || self.changelog.is_open()
        {
            return;
        }
        let typing = ctx.text_edit_focused();
        play_pause(ctx, &self.player, typing, actions);
        let slash = self.slash.pressed(ctx, typing);
        if pressed(ctx, Modifiers::COMMAND, Key::F) || slash {
            self.middle.search.focus();
        }
        // Before Ctrl+←/→: Ctrl alone would also match Ctrl+Shift.
        skip(ctx, &self.player, actions);
        // As in a web browser: Ctrl+←/→ and the side buttons of the mouse.
        let time = ctx.input(|i| i.time);
        let mouse = |button| ctx.input(|i| i.pointer.button_pressed(button));
        let playlists = self.playlists.loaded().unwrap_or_default();
        if pressed(ctx, Modifiers::COMMAND, Key::ArrowLeft) || mouse(PointerButton::Extra1) {
            self.middle.navigate(false, playlists, time, actions);
        }
        if pressed(ctx, Modifiers::COMMAND, Key::ArrowRight) || mouse(PointerButton::Extra2) {
            self.middle.navigate(true, playlists, time, actions);
        }
        change_volume(ctx, &self.player, actions);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Device, PlaybackSnapshot};
    use crate::test_data::{device, track};

    fn key(key: Key, pressed: bool, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        }
    }

    /// Calls `f` in a frame with `events`, and returns the texts that the frame keeps.
    fn frame(ctx: &Context, events: Vec<egui::Event>, mut f: impl FnMut(&Context)) -> Vec<String> {
        let mut texts = Vec::new();
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            f(ui.ctx());
            texts = ui.input(|i| {
                let text = |event: &egui::Event| match event {
                    egui::Event::Text(text) => Some(text.clone()),
                    _ => None,
                };
                i.events.iter().filter_map(text).collect()
            });
        });
        output.textures_delta.clear();
        texts
    }

    /// What Ctrl and `arrow` send at the volume `volume`.
    fn volume_after(volume: u8, arrow: Key) -> Vec<Command> {
        let player = PlayerState {
            playback: PlaybackSnapshot {
                device: Some(Device {
                    volume_percent: Some(volume),
                    ..device()
                }),
                ..PlaybackSnapshot::idle()
            },
            ..PlayerState::default()
        };
        let mut actions = Vec::new();
        let events = vec![key(arrow, true, Modifiers::COMMAND)];
        frame(&Context::default(), events, |ctx| {
            change_volume(ctx, &player, &mut actions);
        });
        actions
    }

    #[test]
    fn the_volume_stays_between_0_and_100() {
        let set = |percent| [Command::SetVolume { percent }];
        assert_eq!(volume_after(50, Key::ArrowUp), set(60));
        assert_eq!(volume_after(95, Key::ArrowUp), set(100));
        assert_eq!(volume_after(5, Key::ArrowDown), set(0));
    }

    #[test]
    fn space_plays_only_if_there_is_a_track_and_the_user_does_not_type() {
        let mut player = PlayerState::default();
        let sent = |player: &PlayerState, typing: bool| {
            let mut actions = Vec::new();
            let events = vec![key(Key::Space, true, Modifiers::NONE)];
            frame(&Context::default(), events, |ctx| {
                play_pause(ctx, player, typing, &mut actions);
            });
            actions
        };
        assert_eq!(sent(&player, false), []);
        player.playback.track = Some(track("1", "Innuendo"));
        assert_eq!(sent(&player, true), []);
        assert_eq!(sent(&player, false), [Command::Resume]);
    }

    #[test]
    fn the_search_does_not_type_the_slash_that_opened_it() {
        let ctx = Context::default();
        let mut filter = SlashFilter::default();
        let slash = || egui::Event::Text("/".into());
        let press = vec![key(Key::Slash, true, Modifiers::NONE)];
        let mut opened = false;
        frame(&ctx, press, |ctx| opened = filter.pressed(ctx, false));
        assert!(opened);
        let late = frame(&ctx, vec![slash()], |ctx| {
            filter.pressed(ctx, true);
        });
        assert!(late.is_empty());
        let next = frame(&ctx, vec![slash()], |ctx| {
            filter.pressed(ctx, true);
        });
        assert_eq!(next, ["/"]);
    }
}
