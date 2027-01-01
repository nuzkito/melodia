//! The Spotify Connect device picker: a button in the title bar, just left of the «☰» menu. It
//! opens a popover with the player of this app and the other devices.

use std::time::Duration;

use egui::{
    Align, Align2, Color32, CursorIcon, Id, Key, Margin, OpenUrl, Order, Painter, Pos2, Rect,
    Sense, Stroke, Ui, Vec2, pos2, vec2,
};

use super::anim::{self, lerp_color};
use super::backdrop;
use super::icons;
use super::theme;
use super::widgets::{custom_button, paint_galley, single_line, spaced_line, text_button};
use crate::backend::{Command, WebPlayerStatus};
use crate::model::{Device, PlaybackSnapshot};
use crate::webplayer::DEVICE_NAME;

/// The interval between reads of the device list while the popover is open (a device can appear
/// in the meantime). When it is closed, the app does not read the list, because nothing shows it.
/// If the popover opens again sooner, it shows the last list and does not ask again.
const REFRESH_EVERY: Duration = Duration::from_secs(10);

/// The maximum width of the name of the other device on the button. The button cuts longer names
/// with «…».
const DEVICE_NAME_MAX_WIDTH: f32 = 180.0;
const POPOVER_WIDTH: f32 = 280.0;
/// The end of the name, from the left edge of the square of the icon (the icon is centered in it,
/// so this leaves a small gap before it).
const NAME_GAP: f32 = 8.0;
const NAME_PADDING_LEFT: f32 = 12.0;

#[derive(Default)]
pub struct DevicesView {
    popover_open: bool,
    popover_size: Vec2,
    refreshed_at: Option<f64>,
}

pub struct DevicesData<'a> {
    pub playback: &'a PlaybackSnapshot,
    /// The different device where the music plays, while it is not in this app.
    pub elsewhere: Option<&'a Device>,
    pub devices: &'a [Device],
    pub web_player: &'a WebPlayerStatus,
    pub accent: Color32,
}

impl DevicesView {
    /// The device button, drawn as the window buttons in `rect`. It opens the device popover.
    /// While the music is on a different device, the button grows to the left to show the name of
    /// that device. Returns the rect of the button.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        data: &DevicesData<'_>,
        actions: &mut Vec<Command>,
    ) -> Rect {
        let ctx = ui.ctx().clone();
        let active = data
            .playback
            .device
            .as_ref()
            .or(data.elsewhere)
            .or_else(|| data.devices.iter().find(|d| d.is_active));
        let this_app = ThisApp::new(data.web_player);
        let here = active.is_some_and(|device| this_app.is(device));
        let (label, kind) = match active {
            Some(device) if here => ("This app".to_owned(), device.kind.clone()),
            Some(device) => (device.name.clone(), device.kind.clone()),
            None => ("Choose a device".to_owned(), String::new()),
        };
        let open = anim::tween_bool(&ctx, Id::unique("devices-open"), self.popover_open, 0.2);
        let other_device_name = active.filter(|_| !here).map(|device| {
            single_line(
                ui.painter(),
                &device.name,
                theme::regular(theme::FONT_SMALL),
                theme::TEXT_DIM,
                DEVICE_NAME_MAX_WIDTH,
            )
        });
        let button = match &other_device_name {
            Some(name) => {
                rect.with_min_x(rect.left() + NAME_GAP - name.size().x - NAME_PADDING_LEFT)
            }
            None => rect,
        };
        let response = custom_button(
            ui,
            button,
            Id::unique("device-button"),
            &format!("Device: {label}"),
            true,
            |painter, button, hover, press| {
                let highlight = hover.max(open);
                painter.rect_filled(
                    button,
                    0.0,
                    Color32::from_white_alpha((14.0 * highlight + 10.0 * press) as u8),
                );
                // Neutral, as the window buttons next to it, also while a device is selected.
                let color = lerp_color(theme::TEXT_DIM, theme::TEXT, highlight);
                icons::device(painter, rect.center(), 17.0, &kind, color);
                if let Some(name) = &other_device_name {
                    let pos = pos2(
                        rect.left() + NAME_GAP - name.size().x,
                        rect.center().y - name.size().y / 2.0,
                    );
                    painter.galley(pos, name.clone(), color);
                }
            },
        )
        .on_hover_text(label)
        // As the window buttons next to it, with the normal arrow.
        .on_hover_cursor(CursorIcon::Default);
        if response.clicked() {
            self.popover_open = !self.popover_open;
        }
        if self.popover_open {
            // Real time, not an animation: it changes also with animations off.
            let now = ctx.input(|i| i.time);
            let left = self
                .refreshed_at
                .map_or(0.0, |at| REFRESH_EVERY.as_secs_f64() - (now - at));
            if left <= 0.0 {
                actions.push(Command::RefreshDevices);
                self.refreshed_at = Some(now);
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(left));
            }
        }
        if open > 0.001 {
            self.devices_popover(&ctx, rect, open, data, actions);
        }
        button
    }

    fn devices_popover(
        &mut self,
        ctx: &egui::Context,
        button: Rect,
        open: f32,
        data: &DevicesData<'_>,
        actions: &mut Vec<Command>,
    ) {
        let mut click = None;
        let area = egui::Area::new(Id::unique("devices-popover"))
            .order(Order::Foreground)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(button.right_bottom() + vec2(0.0, 6.0 - (1.0 - open) * 8.0))
            .constrain(true)
            .show(ctx, |ui| {
                ui.set_opacity(open);
                egui::Frame::new()
                    .corner_radius(theme::RADIUS_LARGE)
                    .shadow(ctx.global_style().visuals.popup_shadow)
                    .show(ui, |ui| {
                        backdrop::framed(ui, Margin::same(8), data.accent, |ui| {
                            click = popover_rows(ui, data);
                        });
                    });
            });
        if let Some(click) = click {
            self.popover_open = matches!(click, PopoverClick::PlayHere);
            click.respond(ctx, actions);
        }

        // The popover hangs from a corner, so egui puts it with the size of the last frame. When
        // the content changes, draw again immediately.
        if area.response.rect.size() != self.popover_size {
            self.popover_size = area.response.rect.size();
            ctx.request_repaint();
        }

        if self.popover_open {
            let popover = area.response.rect;
            let clicked_outside = ctx.input(|i| {
                i.pointer.any_click()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|p| !popover.contains(p) && !button.contains(p))
            });
            if clicked_outside || ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.popover_open = false;
            }
        }
    }
}

/// A click on a row of the popover.
enum PopoverClick {
    PlayHere,
    Reauthorize,
    /// The music goes to the device with this ID.
    TransferTo(String),
    OpenSpotify,
    OpenWebPlayer,
    /// The device already plays: only the popover closes.
    Close,
}

impl PopoverClick {
    fn respond(self, ctx: &egui::Context, actions: &mut Vec<Command>) {
        match self {
            Self::PlayHere => actions.push(Command::StartWebPlayer),
            Self::Reauthorize => actions.push(Command::ReauthorizeWebPlayer),
            Self::TransferTo(device_id) => actions.push(Command::TransferPlayback { device_id }),
            Self::OpenSpotify => {
                if let Err(error) = open::that_detached("spotify:") {
                    log::warn!("Could not open the Spotify app: {error}");
                }
            }
            Self::OpenWebPlayer => ctx.open_url(OpenUrl::new_tab("https://open.spotify.com")),
            Self::Close => {}
        }
    }
}

/// This app, the other devices and the links to Spotify.
fn popover_rows(ui: &mut Ui, data: &DevicesData<'_>) -> Option<PopoverClick> {
    ui.set_width(POPOVER_WIDTH);
    ui.spacing_mut().item_spacing.y = 2.0;
    popover_title(ui);
    let this_app = ThisApp::new(data.web_player);
    let active = data
        .playback
        .device
        .as_ref()
        .is_some_and(|device| this_app.is(device));
    let playing = data.playback.is_playing;
    let mut click = web_player_row(ui, data.web_player, active, playing, data.accent);
    separator(ui);
    click = other_device_rows(ui, data, &this_app).or(click);
    ui.add_space(4.0);
    separator(ui);
    spotify_link_rows(ui, data.accent).or(click)
}

fn popover_title(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(POPOVER_WIDTH, 26.0), Sense::hover());
    let title = spaced_line(
        ui.painter(),
        "DEVICES",
        theme::strong(theme::FONT_SMALL),
        theme::TEXT_FAINT,
        1.2,
    );
    let pos = pos2(rect.left() + 10.0, rect.center().y - title.size().y / 2.0);
    ui.painter().galley(pos, title, theme::TEXT_FAINT);
}

fn separator(ui: &mut Ui) {
    let (line, _) = ui.allocate_exact_size(vec2(POPOVER_WIDTH, 9.0), Sense::hover());
    ui.painter().hline(
        line.x_range().shrink(8.0),
        line.center().y,
        Stroke::new(1.0, theme::BORDER),
    );
}

fn other_device_rows(
    ui: &mut Ui,
    data: &DevicesData<'_>,
    this_app: &ThisApp<'_>,
) -> Option<PopoverClick> {
    let mut others = data
        .devices
        .iter()
        .filter(|device| !this_app.is(device))
        .peekable();
    if others.peek().is_none() {
        let text = egui::RichText::new(
            "No other devices. Open Spotify on this computer, on your phone or in the browser.",
        );
        let text = text
            .color(theme::TEXT_DIM)
            .font(theme::regular(theme::FONT_BODY));
        ui.add(egui::Label::new(text).wrap());
        ui.add_space(4.0);
    }
    let mut click = None;
    for device in others {
        let row = menu_row(
            ui,
            POPOVER_WIDTH,
            Id::unique(("device", &device.id)),
            &device.name,
            device.is_active.then_some("Active"),
            device.is_active,
            data.accent,
            |painter, center, color| icons::device(painter, center, 18.0, &device.kind, color),
        );
        if row.clicked() {
            click = Some(PopoverClick::TransferTo(device.id.clone()));
        }
    }
    click
}

fn spotify_link_rows(ui: &mut Ui, accent: Color32) -> Option<PopoverClick> {
    let spotify = menu_row(
        ui,
        POPOVER_WIDTH,
        Id::unique("open-spotify"),
        "Open Spotify",
        None,
        false,
        accent,
        |painter, center, color| icons::speaker(painter, center, 16.0, color),
    );
    let web_player = menu_row(
        ui,
        POPOVER_WIDTH,
        Id::unique("open-web-player"),
        "Open the web player",
        None,
        false,
        accent,
        |painter, center, color| icons::device(painter, center, 18.0, "computer", color),
    );
    if spotify.clicked() {
        Some(PopoverClick::OpenSpotify)
    } else if web_player.clicked() {
        Some(PopoverClick::OpenWebPlayer)
    } else {
        None
    }
}

/// Recognizes the device of the player in this app.
struct ThisApp<'a> {
    device_id: Option<&'a str>,
}

impl<'a> ThisApp<'a> {
    fn new(web_player: &'a WebPlayerStatus) -> Self {
        let device_id = match web_player {
            WebPlayerStatus::Ready { device_id } => Some(device_id.as_str()),
            _ => None,
        };
        Self { device_id }
    }

    fn is(&self, device: &Device) -> bool {
        device.name == DEVICE_NAME || Some(device.id.as_str()) == self.device_id
    }
}

/// «Play in this app»: the embedded web player, with its state and, when necessary, an
/// explanation under it.
fn web_player_row(
    ui: &mut Ui,
    status: &WebPlayerStatus,
    active: bool,
    playing: bool,
    accent: Color32,
) -> Option<PopoverClick> {
    let ctx = ui.ctx().clone();
    let time = ctx.input(|i| i.time);
    let starting = *status == WebPlayerStatus::Starting;
    let (detail, detail_color) = match status {
        WebPlayerStatus::Off => (Some("Off"), theme::TEXT_FAINT),
        WebPlayerStatus::Unavailable(_) => (Some("Unavailable"), theme::TEXT_FAINT),
        WebPlayerStatus::NeedsReauth => (Some("Permission"), theme::TEXT_FAINT),
        WebPlayerStatus::Starting => (None, theme::TEXT_FAINT),
        WebPlayerStatus::Ready { .. } if active => (Some("Active"), accent),
        WebPlayerStatus::Ready { .. } => (Some("Ready"), theme::TEXT_FAINT),
        WebPlayerStatus::Failed(_) => (Some("Error"), theme::DANGER),
    };
    let (rect, _) = ui.allocate_exact_size(vec2(POPOVER_WIDTH, 40.0), Sense::hover());
    let label = "Play in this app";
    let response = custom_button(
        ui,
        rect,
        Id::unique("web-player-row"),
        label,
        !starting,
        |painter, rect, hover, _| {
            painter.rect_filled(
                rect,
                theme::RADIUS_MEDIUM,
                Color32::from_white_alpha((13.0 * hover) as u8),
            );
            let color = if active {
                accent
            } else {
                lerp_color(theme::TEXT_DIM, theme::TEXT, hover)
            };
            let bars =
                Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(15.0, 15.0));
            let moving = if active && playing { 1.0 } else { 0.0 };
            icons::app_bars(painter, bars, time, moving, color);
            let galley = single_line(
                painter,
                label,
                theme::regular(theme::FONT_BODY),
                color,
                rect.width() - 112.0,
            );
            painter.galley(
                pos2(rect.left() + 40.0, rect.center().y - galley.size().y / 2.0),
                galley,
                color,
            );
            match detail {
                Some(detail) => {
                    let galley = single_line(
                        painter,
                        detail,
                        theme::regular(theme::FONT_SMALL),
                        detail_color,
                        80.0,
                    );
                    paint_galley(
                        painter,
                        galley,
                        rect.right() - 10.0,
                        rect.center().y - 7.0,
                        Align::Max,
                        1.0,
                    );
                }
                None => icons::loading_dots(
                    painter,
                    pos2(rect.right() - 24.0, rect.center().y),
                    7.0,
                    time,
                    theme::TEXT_DIM,
                ),
            }
        },
    );
    if starting {
        anim::request_frame(&ctx);
    } else if active && playing {
        anim::request_slow_frame(&ctx);
    }

    show_explanation(ui, status);
    let reconnect_clicked = *status == WebPlayerStatus::NeedsReauth && reconnect_button(ui);
    if !response.clicked() && !reconnect_clicked {
        return None;
    }
    match status {
        WebPlayerStatus::NeedsReauth => Some(PopoverClick::Reauthorize),
        WebPlayerStatus::Ready { .. } if active => Some(PopoverClick::Close),
        WebPlayerStatus::Starting => None,
        _ => Some(PopoverClick::PlayHere),
    }
}

/// Tells what the state of the web player means, under its row.
fn show_explanation(ui: &mut Ui, status: &WebPlayerStatus) {
    let (text, color) = match status {
        WebPlayerStatus::Ready { .. } => return,
        WebPlayerStatus::Off => (
            "The music plays in Melodia, without opening Spotify.".to_owned(),
            theme::TEXT_FAINT,
        ),
        WebPlayerStatus::Starting => ("Connecting to Spotify…".to_owned(), theme::TEXT_FAINT),
        WebPlayerStatus::Unavailable(reason) => (reason.clone(), theme::TEXT_FAINT),
        WebPlayerStatus::NeedsReauth => (
            "Spotify needs a new permission to play here. Reconnect your account (the browser will open).".to_owned(),
            theme::TEXT_DIM,
        ),
        WebPlayerStatus::Failed(reason) => {
            (format!("{reason} Click to try again."), theme::DANGER)
        }
    };
    ui.horizontal(|ui| {
        ui.add_space(34.0);
        let text = egui::RichText::new(text)
            .color(color)
            .font(theme::regular(theme::FONT_SMALL));
        ui.add(egui::Label::new(text).wrap());
    });
    ui.add_space(4.0);
}

fn reconnect_button(ui: &mut Ui) -> bool {
    let clicked = ui
        .horizontal(|ui| {
            ui.add_space(30.0);
            let font = theme::strong(theme::FONT_SMALL);
            text_button(ui, Id::unique("web-player-reauth"), "Reconnect", font).clicked()
        })
        .inner;
    ui.add_space(4.0);
    clicked
}

/// A row of a popover menu, with the width `width`, without an icon.
pub(super) fn text_row(
    ui: &mut Ui,
    width: f32,
    id: Id,
    label: &str,
    accent: Color32,
) -> egui::Response {
    row(
        ui,
        width,
        id,
        label,
        None,
        false,
        accent,
        12.0,
        |_, _, _| {},
    )
}

/// A row of a popover menu, with the width `width`.
#[expect(clippy::too_many_arguments)]
pub(super) fn menu_row(
    ui: &mut Ui,
    width: f32,
    id: Id,
    label: &str,
    detail: Option<&str>,
    highlighted: bool,
    accent: Color32,
    paint_icon: impl FnOnce(&Painter, Pos2, Color32),
) -> egui::Response {
    row(
        ui,
        width,
        id,
        label,
        detail,
        highlighted,
        accent,
        40.0,
        paint_icon,
    )
}

/// A row with its label at `text_left` from its left edge.
#[expect(clippy::too_many_arguments)]
fn row(
    ui: &mut Ui,
    width: f32,
    id: Id,
    label: &str,
    detail: Option<&str>,
    highlighted: bool,
    accent: Color32,
    text_left: f32,
    paint_icon: impl FnOnce(&Painter, Pos2, Color32),
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
    custom_button(ui, rect, id, label, true, |painter, rect, hover, _| {
        painter.rect_filled(
            rect,
            theme::RADIUS_MEDIUM,
            Color32::from_white_alpha((13.0 * hover) as u8),
        );
        let color = if highlighted {
            accent
        } else {
            lerp_color(theme::TEXT_DIM, theme::TEXT, hover)
        };
        paint_icon(painter, pos2(rect.left() + 20.0, rect.center().y), color);
        let detail_width = if detail.is_some() { 56.0 } else { 0.0 };
        let galley = single_line(
            painter,
            label,
            theme::regular(theme::FONT_BODY),
            color,
            rect.width() - text_left - 12.0 - detail_width,
        );
        painter.galley(
            pos2(
                rect.left() + text_left,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            color,
        );
        if let Some(detail) = detail {
            let galley = single_line(
                painter,
                detail,
                theme::regular(theme::FONT_SMALL),
                theme::TEXT_FAINT,
                detail_width,
            );
            paint_galley(
                painter,
                galley,
                rect.right() - 10.0,
                rect.center().y - 7.0,
                Align::Max,
                1.0,
            );
        }
    })
}
