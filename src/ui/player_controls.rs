//! Playback widgets of the card of the current track in the queue: the seek bar, the transport
//! buttons and the volume slider. Each widget keeps its own drag state.

use std::time::Instant;

use egui::{
    Align, Color32, CursorIcon, Id, Painter, Pos2, Rangef, Rect, Response, Role, Sense, Stroke, Ui,
    Vec2, WidgetInfo, pos2, vec2,
};

use super::anim::{self, ease_in_out_cubic, lerp, lerp_color};
use super::icons;
use super::theme;
use super::widgets::{custom_button, icon_button, paint_galley, single_line};
use crate::backend::Command;
use crate::model::PlaybackSnapshot;
use crate::util::format_duration;

/// After a change, the seek bar and the volume slider show the new value until Spotify reports
/// it, or for this number of seconds.
const SENT_VALUE_HOLD: f64 = 2.5;

#[derive(Default)]
pub struct SeekBar {
    /// The position (0..1) under the pointer during a drag.
    drag: Option<f32>,
    /// The last position sent, and the time. It shows until Spotify reports it.
    sent: Option<(f32, f64)>,
}

impl SeekBar {
    /// The bar along the top of `rect`, with the elapsed and total times under it. A click or a
    /// drag seeks.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        id: Id,
        playback: &PlaybackSnapshot,
        accent: Color32,
        actions: &mut Vec<Command>,
    ) {
        let duration_ms = playback.track.as_ref().map_or(0, |t| t.duration_ms);
        let enabled = duration_ms > 0;
        let bar = Rangef::new(rect.left(), rect.right());
        let bar_y = rect.top() + 10.0;
        let response = slider_response(ui, bar, bar_y, id, enabled);
        let position_ms = |fraction: f32| (f64::from(fraction) * duration_ms as f64) as u64;

        if !enabled {
            self.drag = None;
        } else if let Some(fraction) = self.dropped_at(&response, bar) {
            actions.push(Command::Seek {
                position_ms: position_ms(fraction),
            });
            self.sent = Some((fraction, ui.input(|i| i.time)));
        }
        let actual = if enabled {
            playback.progress_at(Instant::now()) as f32 / duration_ms as f32
        } else {
            0.0
        };
        let fraction = self.shown_fraction(ui, actual);

        let active = enabled && (response.hovered() || self.drag.is_some());
        let hover = anim::tween_bool(ui.ctx(), id.with("hover"), active, 0.18);
        let painter = ui.painter();
        paint_slider_bar(
            painter,
            bar,
            bar_y,
            enabled.then_some(fraction),
            accent,
            hover,
        );
        paint_knob(
            painter,
            pos2(lerp(bar.min, bar.max, fraction), bar_y),
            7.0 * hover,
            2.5,
        );
        let elapsed = format_duration(position_ms(fraction));
        let total = format_duration(duration_ms);
        paint_times(painter, bar, bar_y + 12.0, &elapsed, &total);

        let previews = enabled && response.hovered() && self.drag.is_none();
        let bubble = anim::tween_bool(ui.ctx(), id.with("bubble"), previews, 0.15);
        if let Some(pointer) = response.hover_pos() {
            let text = format_duration(position_ms(fraction_at(bar, pointer)));
            let center = pos2(pointer.x, bar_y - 20.0);
            paint_bubble(painter, center, &text, vec2(14.0, 8.0), bubble, Some(bar));
        }

        response.widget_info(|| {
            WidgetInfo::labeled(
                Role::Slider,
                enabled,
                format!("Position {elapsed} of {total}"),
            )
        });
    }

    /// Follows the pointer during a drag. Returns the position where a click or a drag ends.
    fn dropped_at(&mut self, response: &Response, bar: Rangef) -> Option<f32> {
        let pointer = response
            .interact_pointer_pos()
            .or(response.hover_pos())
            .map(|pos| fraction_at(bar, pos));
        let pressed = response.dragged() || response.is_pointer_button_down_on();
        if pressed {
            self.drag = pointer.or(self.drag);
        }
        if response.drag_stopped() || response.clicked() {
            let dropped_at = pointer.or(self.drag);
            self.drag = None;
            return dropped_at;
        }
        if !pressed {
            self.drag = None;
        }
        None
    }

    /// The position during a drag, or the sent position until Spotify reports it as `actual`.
    fn shown_fraction(&mut self, ui: &Ui, actual: f32) -> f32 {
        let time = ui.input(|i| i.time);
        self.sent = self.sent.filter(|(fraction, sent_at)| {
            time - sent_at <= SENT_VALUE_HOLD && (actual - fraction).abs() >= 0.01
        });
        let sent = self.sent.map(|(fraction, _)| fraction);
        self.drag.or(sent).unwrap_or(actual).clamp(0.0, 1.0)
    }
}

/// The area of a slider along `bar`. It is not a Tab stop: the keyboard cannot seek, and Ctrl+↑/↓
/// change the volume.
fn slider_response(ui: &Ui, bar: Rangef, y: f32, id: Id, enabled: bool) -> Response {
    let area = Rect::from_x_y_ranges(bar.expand(6.0), Rangef::point(y).expand(10.0));
    if enabled {
        ui.interact(area, id, Sense::CLICK | Sense::DRAG)
            .on_hover_cursor(CursorIcon::PointingHand)
    } else {
        ui.interact(area, id, Sense::hover())
    }
}

/// The position (0..1) of `pos` along `bar`.
fn fraction_at(bar: Rangef, pos: Pos2) -> f32 {
    ((pos.x - bar.min) / bar.span()).clamp(0.0, 1.0)
}

/// The bar of a slider, filled up to `filled` (0..1). It becomes thicker on hover.
fn paint_slider_bar(
    painter: &Painter,
    bar: Rangef,
    y: f32,
    filled: Option<f32>,
    accent: Color32,
    hover: f32,
) {
    let thickness = lerp(4.0, 6.0, hover);
    let radius = thickness / 2.0;
    let track = Rect::from_x_y_ranges(bar, Rangef::new(y - radius, y + radius));
    painter.rect_filled(track, radius, Color32::from_white_alpha(28));
    if let Some(fraction) = filled {
        let right = lerp(bar.min, bar.max, fraction).max(bar.min + thickness);
        let color = lerp_color(theme::TEXT, accent, hover);
        painter.rect_filled(track.with_max_x(right), radius, color);
    }
}

fn paint_knob(painter: &Painter, center: Pos2, radius: f32, shadow: f32) {
    if radius > 0.5 {
        painter.circle_filled(
            center + vec2(0.0, 1.0),
            radius + shadow,
            Color32::from_black_alpha(70),
        );
        painter.circle_filled(center, radius, theme::TEXT);
    }
}

fn paint_times(painter: &Painter, bar: Rangef, top: f32, elapsed: &str, total: &str) {
    for (text, x, align) in [(elapsed, bar.min, Align::Min), (total, bar.max, Align::Max)] {
        let font = theme::regular(theme::FONT_SMALL);
        let galley = single_line(painter, text, font, theme::TEXT_FAINT, bar.span() / 2.0);
        paint_galley(painter, galley, x, top, align, 1.0);
    }
}

/// A small bubble with `text` around `center`, kept in the horizontal range `within`. It moves up
/// into position as `alpha` goes from 0 to 1.
fn paint_bubble(
    painter: &Painter,
    center: Pos2,
    text: &str,
    padding: Vec2,
    alpha: f32,
    within: Option<Rangef>,
) {
    if alpha <= 0.01 {
        return;
    }
    let font = theme::regular(theme::FONT_SMALL);
    let galley = single_line(painter, text, font, theme::TEXT, 80.0);
    let size = galley.size() + padding;
    let x = within.map_or(center.x, |range| {
        center
            .x
            .clamp(range.min + size.x / 2.0, range.max - size.x / 2.0)
    });
    let rect = Rect::from_center_size(pos2(x, center.y - (1.0 - alpha) * 4.0), size);
    let mut painter = painter.clone();
    painter.multiply_opacity(alpha);
    painter.rect_filled(rect, theme::RADIUS_SMALL, theme::SURFACE_HOVER);
    painter.galley(rect.center() - galley.size() / 2.0, galley, theme::TEXT);
}

#[derive(Default)]
pub struct VolumeSlider {
    /// The volume (0..1) under the pointer during a drag.
    drag: Option<f32>,
    /// The target volume (0..1) of the wheel, not rounded, so that small steps of a smooth scroll
    /// add up.
    wheel: Option<f32>,
    /// The last volume sent, and the time. It shows until Spotify reports it.
    sent: Option<(u8, f64)>,
    volume_before_mute: Option<u8>,
}

/// The wheel scroll points from silence to full volume. A notch of the wheel (40 points) changes
/// the volume by 5 %.
const WHEEL_SPAN: f32 = 800.0;

/// The vertical points scrolled with the wheel in this frame while the user holds Ctrl (⌘ on
/// macOS). Positive is up. egui changes Ctrl + wheel into zoom (which this app does not use). Thus
/// this reads the raw wheel events, not the scroll delta.
fn ctrl_wheel(ui: &Ui) -> f32 {
    let line = ui.ctx().options(|o| o.input_options.line_scroll_speed);
    ui.input(|i| {
        let page = i.viewport_rect().height();
        i.events
            .iter()
            .filter_map(|event| match event {
                egui::Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if modifiers.command => Some(match unit {
                    egui::MouseWheelUnit::Point => delta.y,
                    egui::MouseWheelUnit::Line => delta.y * line,
                    egui::MouseWheelUnit::Page => delta.y * page,
                }),
                _ => None,
            })
            .sum()
    })
}

impl VolumeSlider {
    /// Narrower than this, only the speaker shows. There is no space for a usable slider, and
    /// Ctrl + wheel still changes the volume.
    pub const MIN_WIDTH: f32 = 96.0;

    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        id: Id,
        playback: &PlaybackSnapshot,
        accent: Color32,
        actions: &mut Vec<Command>,
    ) {
        let device = playback.device.as_ref();
        let enabled = device.is_some_and(|d| d.supports_volume);
        let reported = device.and_then(|d| d.volume_percent);
        let bar = Rangef::new(rect.left() + 36.0, rect.right() - 8.0);
        let compact = rect.width() < Self::MIN_WIDTH;
        let slider = (!compact).then(|| {
            let response = slider_response(ui, bar, rect.center().y, id, enabled);
            if enabled {
                response
            } else {
                response.on_hover_text("This device doesn't allow changing the volume from here")
            }
        });

        self.forget_sent_if_reported(ui, reported);
        let dragged_to = match &slider {
            Some(response) if enabled => self.follow_drag(response, bar),
            _ => {
                self.drag = None;
                None
            }
        };
        // The plain wheel continues to scroll the list under the control, so the volume never
        // changes by accident.
        let over = enabled && ui.is_enabled() && ui.rect_contains_pointer(rect);
        let scrolled_to = self.follow_wheel(ui, over, reported);

        let speaker_center = if compact {
            rect.center()
        } else {
            pos2(rect.left() + 14.0, rect.center().y)
        };
        let toggled_to = self.mute_button(ui, speaker_center, id, enabled, reported);
        if let Some(volume) = toggled_to.or(scrolled_to).or(dragged_to) {
            self.send(ui, volume, actions);
        }

        let volume = self.shown_volume(reported);
        match slider {
            Some(response) => {
                self.paint_slider(ui, &response, bar, id, enabled, accent, volume);
            }
            None => {
                let bubble = anim::tween_bool(ui.ctx(), id.with("bubble"), over, 0.15);
                paint_percent(
                    ui.painter(),
                    speaker_center - vec2(0.0, 30.0),
                    volume,
                    bubble,
                );
            }
        }
    }

    /// The volume (0..1) during a drag, or the sent volume until Spotify reports it.
    fn shown_volume(&self, reported: Option<u8>) -> f32 {
        let known = self.sent.map(|(percent, _)| percent).or(reported);
        self.drag
            .or(known.map(|percent| f32::from(percent) / 100.0))
            .unwrap_or(0.0)
    }

    fn forget_sent_if_reported(&mut self, ui: &Ui, reported: Option<u8>) {
        let time = ui.input(|i| i.time);
        if let Some((sent, at)) = self.sent
            && self.drag.is_none()
            && (time - at > SENT_VALUE_HOLD || reported == Some(sent))
        {
            self.sent = None;
        }
    }

    /// Returns the volume (0..1) under the pointer during a click or a drag.
    fn follow_drag(&mut self, response: &Response, bar: Rangef) -> Option<f32> {
        let pressed = response.dragged() || response.is_pointer_button_down_on();
        let pointer = response
            .interact_pointer_pos()
            .map(|pos| fraction_at(bar, pos));
        self.drag = if pressed { pointer.or(self.drag) } else { None };
        pointer.filter(|_| pressed || response.clicked() || response.drag_stopped())
    }

    /// Returns the new volume (0..1) when the user scrolls with Ctrl `over` the control.
    fn follow_wheel(&mut self, ui: &Ui, over: bool, reported: Option<u8>) -> Option<f32> {
        if !over {
            self.wheel = None;
            return None;
        }
        let scrolled = ctrl_wheel(ui);
        if scrolled == 0.0 || self.drag.is_some() {
            return None;
        }
        let from = self.wheel.unwrap_or_else(|| self.shown_volume(reported));
        self.wheel = Some((from + scrolled / WHEEL_SPAN).clamp(0.0, 1.0));
        self.wheel
    }

    /// The speaker. Returns the new volume (0..1) when the user clicks it.
    fn mute_button(
        &mut self,
        ui: &mut Ui,
        center: Pos2,
        id: Id,
        enabled: bool,
        reported: Option<u8>,
    ) -> Option<f32> {
        const VOLUME_AFTER_MUTE: u8 = 50;
        let volume = self.shown_volume(reported);
        let level = anim::tween(ui.ctx(), id.with("level"), volume, 0.12);
        let muted = volume < 0.005;
        let speaker = icon_button(
            ui,
            center,
            30.0,
            id.with("mute"),
            if muted { "Unmute" } else { "Mute" },
            enabled,
            |painter, center, color| icons::volume(painter, center, 18.0, level, color),
        );
        if !speaker.clicked() {
            return None;
        }
        self.wheel = None;
        Some(if muted {
            f32::from(self.volume_before_mute.take().unwrap_or(VOLUME_AFTER_MUTE)) / 100.0
        } else {
            self.volume_before_mute = Some((volume * 100.0).round() as u8);
            0.0
        })
    }

    fn send(&mut self, ui: &Ui, volume: f32, actions: &mut Vec<Command>) {
        let percent = (volume * 100.0).round() as u8;
        if self.sent.map(|(sent, _)| sent) != Some(percent) {
            actions.push(Command::SetVolume { percent });
        }
        self.sent = Some((percent, ui.input(|i| i.time)));
    }

    /// The bar of the slider, its knob and, during a drag, the percentage over the knob.
    #[expect(clippy::too_many_arguments)]
    fn paint_slider(
        &self,
        ui: &Ui,
        response: &Response,
        bar: Rangef,
        id: Id,
        enabled: bool,
        accent: Color32,
        volume: f32,
    ) {
        let ctx = ui.ctx();
        let active = enabled && (response.hovered() || self.drag.is_some());
        let hover = anim::tween_bool(ctx, id.with("hover"), active, 0.18);
        let mut painter = ui.painter().clone();
        if !enabled {
            painter.multiply_opacity(0.35);
        }
        let y = response.rect.center().y;
        let filled = (volume > 0.0).then_some(volume);
        paint_slider_bar(&painter, bar, y, filled, accent, hover);
        let knob = pos2(lerp(bar.min, bar.max, volume), y);
        paint_knob(&painter, knob, 6.0 * hover, 2.0);
        let bubble = anim::tween_bool(ctx, id.with("bubble"), self.drag.is_some(), 0.15);
        paint_percent(&painter, knob - vec2(0.0, 20.0), volume, bubble);
        let percent = (volume * 100.0).round();
        response.widget_info(|| WidgetInfo::slider(enabled, f64::from(percent), "Volume"));
    }
}

/// The volume (0..1) as a percentage in a bubble.
fn paint_percent(painter: &Painter, center: Pos2, volume: f32, alpha: f32) {
    let text = format!("{} %", (volume * 100.0).round());
    paint_bubble(painter, center, &text, vec2(12.0, 6.0), alpha, None);
}

const TOGGLE_SPRING_SECONDS: f32 = 0.55;

/// Previous, play/pause and next around `center`. `scale` 1 is the full size. The ids come from
/// `id`.
pub fn transport(
    ui: &mut Ui,
    center: Pos2,
    scale: f32,
    id: Id,
    playback: &PlaybackSnapshot,
    actions: &mut Vec<Command>,
) {
    let enabled = playback.track.is_some();
    for (direction, label, command) in [
        (-1.0, "Previous", Command::Previous),
        (1.0, "Next", Command::Next),
    ] {
        let center = center + vec2(direction * 80.0 * scale, 0.0);
        if skip_button(ui, center, scale, id.with(label), label, direction, enabled) {
            actions.push(command);
        }
    }
    let playing = playback.is_playing;
    if play_pause_button(ui, center, scale, id.with("play-pause"), playing, enabled) {
        actions.push(if playing {
            Command::Pause
        } else {
            Command::Resume
        });
    }
}

/// «Previous» (`direction` -1) or «Next» (1). A click nudges its glyph. Returns true if the user
/// clicked it.
fn skip_button(
    ui: &mut Ui,
    center: Pos2,
    scale: f32,
    id: Id,
    label: &str,
    direction: f32,
    enabled: bool,
) -> bool {
    const NUDGE_SECONDS: f32 = 0.32;
    let ctx = ui.ctx().clone();
    let nudge = anim::since_trigger(&ctx, id.with("nudge"), false);
    anim::keep_animating(&ctx, nudge, NUDGE_SECONDS);
    let response = icon_button(
        ui,
        center,
        46.0 * scale,
        id,
        label,
        enabled,
        |painter, c, color| {
            let offset = direction * 5.0 * anim::bump(nudge / NUDGE_SECONDS);
            let forward = direction > 0.0;
            icons::skip(painter, c + vec2(offset, 0.0), 22.0 * scale, forward, color);
        },
    );
    if response.clicked() {
        anim::since_trigger(&ctx, id.with("nudge"), true);
    }
    response.clicked()
}

/// Each click squashes the button and lets it spring back (a damped wobble). A ring spreads out of
/// it, and the glyph pops. Returns true if the user clicked it.
fn play_pause_button(
    ui: &mut Ui,
    center: Pos2,
    scale: f32,
    id: Id,
    playing: bool,
    enabled: bool,
) -> bool {
    let ctx = ui.ctx().clone();
    let morph = anim::tween_with(
        &ctx,
        id.with("morph"),
        if playing { 0.0 } else { 1.0 },
        0.28,
        ease_in_out_cubic,
    );
    let toggled = anim::since_trigger(&ctx, id.with("toggled"), false);
    anim::keep_animating(&ctx, toggled, TOGGLE_SPRING_SECONDS);
    let progress = (toggled / TOGGLE_SPRING_SECONDS).clamp(0.0, 1.0);
    let spring = if progress < 1.0 {
        -(1.0 - progress).powi(2) * (progress * 3.5 * std::f32::consts::TAU).sin() * 0.2
    } else {
        0.0
    };
    let glyph_pop = 1.0 + 0.3 * anim::bump(progress * 2.0).min(1.0) * (1.0 - progress);
    let response = custom_button(
        ui,
        Rect::from_center_size(center, Vec2::splat(68.0 * scale)),
        id,
        if playing { "Pause" } else { "Play" },
        enabled,
        |painter: &Painter, rect, hover, press| {
            let center = rect.center();
            let base = 31.0 * scale;
            let radius = base * (1.0 + 0.05 * hover - 0.07 * press + spring);
            if progress < 1.0 {
                paint_spreading_ring(painter, center, base, scale, progress);
            }
            painter.circle_filled(
                center + vec2(0.0, 4.0 * scale),
                radius + 2.0,
                Color32::from_black_alpha(60),
            );
            painter.circle_filled(center, radius, theme::TEXT);
            icons::play_pause(painter, center, radius * 0.8 * glyph_pop, morph, theme::BG);
        },
    );
    if response.clicked() {
        anim::since_trigger(&ctx, id.with("toggled"), true);
    }
    response.clicked()
}

fn paint_spreading_ring(painter: &Painter, center: Pos2, base: f32, scale: f32, progress: f32) {
    let spread = anim::ease_out_cubic(progress);
    painter.circle_stroke(
        center,
        base * (1.0 + 0.7 * spread),
        Stroke::new(
            3.0 * scale * (1.0 - spread),
            theme::TEXT.gamma_multiply(0.6 * (1.0 - spread)),
        ),
    );
}
