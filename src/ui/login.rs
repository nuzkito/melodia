//! First-run screen: connects the Spotify account (and asks for the Client ID of the user's
//! Spotify app when there is none in the configuration). As Spotify's design guidelines ask, its
//! logo shows at the bottom, in place of the word in «Playing music requires Spotify Premium.»
//! (not in the demo).

use std::f32::consts::TAU;

use egui::epaint::{Mesh, Vertex};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align, Color32, ColorImage, Context, Id, OpenUrl, Pos2, Rect, Shape, TextFormat, TextureHandle,
    TextureOptions, Ui, Vec2, pos2, vec2,
};

use super::anim::{self, ease_out_cubic};
use super::icons;
use super::spotify_logo;
use super::theme;
use super::widgets::{self, a11y_label, paint_galley, pill_button, single_line, text_button};
use crate::backend::{AuthStatus, Command};
use crate::config::{SPOTIFY_DASHBOARD_URL, is_valid_client_id};
use crate::icon;

const COLUMN_WIDTH: f32 = 420.0;
const LOGO_TURN_SECONDS: f32 = 5.0;
/// A mesh colors the note and border of the logo. It has this number of squares on each side, and
/// its corners get the color of the gradient at that point.
const LOGO_MESH_STEPS: usize = 24;
/// The width of Spotify's logo in place of the word in «… requires Spotify Premium.». It is the
/// smallest width that its guidelines allow, so that it stays near the size of the text.
const SPOTIFY_LOGO_WIDTH: f32 = spotify_logo::MIN_WIDTH;
/// The pixels for its render: three for each point, sharp on all screens.
const SPOTIFY_LOGO_PX: u32 = 3 * SPOTIFY_LOGO_WIDTH as u32;

#[derive(Default)]
pub struct LoginView {
    client_id: String,
    editing_client_id: bool,
    waiting_for_backend: bool,
    opened_url: Option<String>,
    /// The time when the gradient of the logo started to turn, and the time of the last draw of
    /// the screen. Each time the screen appears, it starts again from the colors of the app icon.
    turn_start: f64,
    last_shown: Option<f64>,
    logo: Option<LogoTextures>,
}

impl LoginView {
    pub fn on_status(&mut self, status: &AuthStatus, ctx: &Context) {
        self.waiting_for_backend = false;
        match status {
            AuthStatus::WaitingForBrowser { auth_url, .. } => {
                if self.opened_url.as_ref() != Some(auth_url) {
                    self.opened_url = Some(auth_url.clone());
                    ctx.open_url(OpenUrl::new_tab(auth_url));
                }
            }
            AuthStatus::LoggedOut { client_id, .. } => {
                if self.client_id.is_empty()
                    && let Some(client_id) = client_id
                {
                    self.client_id.clone_from(client_id);
                }
                self.editing_client_id |= client_id.is_none();
            }
            AuthStatus::LoggedIn { .. } => {
                self.editing_client_id = false;
                self.opened_url = None;
            }
            AuthStatus::Starting => {}
        }
    }

    /// Loads the logo, if it is not loaded. The render is slow in debug builds, and most UI tests
    /// never show the login screen.
    pub fn load_logo(&mut self, ctx: &Context) {
        if self.logo.is_some() {
            return;
        }
        let texture = |name: &str, rgba: Vec<u8>, size: u32| {
            let image = ColorImage::from_rgba_unmultiplied([size as usize, size as usize], &rgba);
            ctx.load_texture(name, image, TextureOptions::LINEAR)
        };
        let layers = icon::render_layers(192);
        self.logo = Some(LogoTextures {
            circle: texture("logo-circle", layers.circle, 192),
            note: texture("logo-note", layers.note, 192),
            border: texture("logo-border", layers.border, 192),
            spotify: ctx.load_texture(
                "spotify-logo",
                spotify_logo::render(SPOTIFY_LOGO_PX),
                TextureOptions::LINEAR,
            ),
        });
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        status: &AuthStatus,
        demo: bool,
        actions: &mut Vec<Command>,
    ) {
        let ctx = ui.ctx().clone();
        self.load_logo(&ctx);
        let width = COLUMN_WIDTH.min(rect.width() - 48.0);
        let content_height = if self.editing_client_id { 560.0 } else { 420.0 };
        let top = rect.top() + ((rect.height() - content_height) / 2.0).max(24.0);
        let column = Rect::from_min_max(
            pos2(rect.center().x - width / 2.0, top),
            pos2(rect.center().x + width / 2.0, rect.bottom()),
        );
        let entrance = Entrance::new(&ctx);

        let logo_bottom = self.show_logo(ui, column.center_top(), entrance.progress(0.0));
        let titles_bottom = show_titles(ui, column, logo_bottom + 26.0, demo, &entrance);

        let alpha = entrance.progress(0.16);
        let mut column_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(column.with_min_y(titles_bottom + 34.0))
                .layout(egui::Layout::top_down(Align::Center)),
        );
        column_ui.multiply_opacity(alpha);
        self.show_status(&mut column_ui, status, demo, width, actions);

        let footer = pos2(rect.center().x, rect.bottom() - 34.0);
        if demo {
            show_demo_footer(ui, footer, width, alpha);
        } else {
            self.show_premium_footer(ui, footer, width, alpha);
        }
    }

    /// The app icon under `top`, with its gradient that turns. Returns its bottom edge.
    fn show_logo(&mut self, ui: &Ui, top: Pos2, entrance: f32) -> f32 {
        const SIZE: f32 = 84.0;
        let ctx = ui.ctx();
        let rect = Rect::from_center_size(
            top + vec2(0.0, SIZE / 2.0 + (1.0 - entrance) * 10.0),
            Vec2::splat(SIZE * (0.9 + 0.1 * entrance)),
        );
        let angle = self.logo_angle(ctx);
        if let Some(logo) = &self.logo {
            paint_logo(ui, rect, logo, angle, entrance);
        }
        anim::request_slow_frame(ctx);
        rect.bottom()
    }

    /// The turn of the gradient of the logo, in radians (see «App icon» in `docs/design.md`).
    fn logo_angle(&mut self, ctx: &Context) -> f32 {
        let time = ctx.input(|i| i.time);
        let screen_reappeared = self.last_shown.is_none_or(|last| time - last > 0.5);
        if screen_reappeared {
            self.turn_start = time;
        }
        self.last_shown = Some(time);
        let elapsed = anim::elapsed_since(ctx, self.turn_start);
        let animations_off = elapsed.is_infinite();
        if animations_off {
            0.0
        } else {
            (elapsed / LOGO_TURN_SECONDS).fract() * TAU
        }
    }

    /// The part of the screen that depends on the auth status.
    fn show_status(
        &mut self,
        ui: &mut Ui,
        status: &AuthStatus,
        demo: bool,
        width: f32,
        actions: &mut Vec<Command>,
    ) {
        let time = ui.input(|i| i.time);
        match status {
            AuthStatus::WaitingForBrowser {
                auth_url,
                redirect_uri,
            } => Self::waiting_for_browser(ui, auth_url, redirect_uri, time, actions),
            AuthStatus::LoggedOut {
                error,
                redirect_uri,
                client_id,
            } => {
                if let Some(error) = error {
                    let font = theme::regular(theme::FONT_BODY);
                    wrapped_text(ui, error, font, theme::DANGER, width);
                    ui.add_space(16.0);
                }
                if self.editing_client_id || client_id.is_none() {
                    self.client_id_form(ui, redirect_uri, width);
                }
                self.connect_button(ui, time, demo, actions);
                if !self.editing_client_id && !demo {
                    ui.add_space(10.0);
                    self.editing_client_id =
                        body_text_button(ui, "change-client-id", "Change Client ID");
                }
            }
            AuthStatus::Starting | AuthStatus::LoggedIn { .. } => {}
        }
    }

    /// «Playing music requires Spotify Premium.» with Spotify's logo in place of the word. This is
    /// also the attribution that its guidelines ask for.
    fn show_premium_footer(&self, ui: &Ui, top_center: Pos2, width: f32, alpha: f32) {
        let painter = ui.painter();
        let words = |text| {
            let font = theme::regular(theme::FONT_SMALL);
            single_line(painter, text, font, theme::TEXT_FAINT, width)
        };
        let (before, after) = (words("Playing music requires"), words("Premium."));
        let logo_size = vec2(
            SPOTIFY_LOGO_WIDTH,
            SPOTIFY_LOGO_WIDTH / spotify_logo::ASPECT,
        );
        // The guidelines ask for this space around the logo: half the height of its icon.
        let clear_space = logo_size.y * spotify_logo::ICON_HEIGHT / 2.0;
        let line_width = before.size().x + clear_space + logo_size.x + clear_space + after.size().x;
        let left = top_center.x - line_width / 2.0;
        let top = top_center.y;
        let text_middle = top + before.size().y / 2.0;

        let before_rect = paint_galley(painter, before, left, top, Align::Min, alpha);
        let logo_rect = Rect::from_min_size(
            pos2(
                before_rect.right() + clear_space,
                text_middle - logo_size.y / 2.0,
            ),
            logo_size,
        );
        if let Some(logo) = &self.logo {
            egui::Image::from_texture(egui::load::SizedTexture::from_handle(&logo.spotify))
                .tint(Color32::WHITE.gamma_multiply(alpha))
                .paint_at(ui, logo_rect);
        }
        a11y_label(ui, logo_rect, Id::unique("spotify-logo"), "Spotify");
        let after_left = logo_rect.right() + clear_space;
        paint_galley(painter, after, after_left, top, Align::Min, alpha);
    }

    fn client_id_form(&mut self, ui: &mut Ui, redirect_uri: &str, width: f32) {
        let label = single_line(
            ui.painter(),
            "Your Spotify app's Client ID",
            theme::regular(theme::FONT_BODY),
            theme::TEXT_DIM,
            width,
        );
        let (label_rect, _) =
            ui.allocate_exact_size(vec2(width, label.size().y), egui::Sense::hover());
        ui.painter()
            .galley(label_rect.left_top(), label, theme::TEXT_DIM);
        ui.add_space(6.0);

        let (field_rect, _) = ui.allocate_exact_size(vec2(width, 46.0), egui::Sense::hover());
        let id = Id::unique("client-id");
        widgets::text_field(
            ui,
            field_rect,
            id,
            "Client ID",
            &mut self.client_id,
            "32 characters, e.g. 1a2b3c…",
            widgets::FieldStyle::Boxed,
            theme::SPOTIFY_GREEN,
        );
        let trimmed = self.client_id.trim();
        if !trimmed.is_empty() && !is_valid_client_id(trimmed) {
            ui.add_space(4.0);
            wrapped_text(
                ui,
                "The Client ID is 32 hexadecimal characters.",
                theme::regular(theme::FONT_SMALL),
                theme::DANGER,
                width,
            );
        }
        ui.add_space(14.0);

        client_id_help(ui, width);
        ui.add_space(8.0);
        redirect_uri_box(ui, redirect_uri, width);
        ui.add_space(26.0);
    }

    fn connect_button(&mut self, ui: &mut Ui, time: f64, demo: bool, actions: &mut Vec<Command>) {
        let (rect, _) = ui.allocate_exact_size(vec2(270.0, 50.0), egui::Sense::hover());
        if self.waiting_for_backend {
            icons::loading_dots(ui.painter(), rect.center(), 12.0, time, theme::TEXT_DIM);
            anim::request_frame(ui.ctx());
            return;
        }
        let client_id = self.client_id.trim().to_owned();
        let needs_id = self.editing_client_id;
        let enabled = !needs_id || is_valid_client_id(&client_id);
        let label = if demo {
            "Enter the demo"
        } else {
            "Connect to Spotify"
        };
        let response = pill_button(
            ui,
            rect,
            Id::unique("connect"),
            label,
            theme::SPOTIFY_GREEN,
            Color32::from_rgb(8, 8, 10),
            enabled,
        );
        if response.clicked() {
            self.waiting_for_backend = true;
            actions.push(Command::Login {
                client_id: needs_id.then_some(client_id),
            });
        }
    }

    fn waiting_for_browser(
        ui: &mut Ui,
        auth_url: &str,
        redirect_uri: &str,
        time: f64,
        actions: &mut Vec<Command>,
    ) {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(width, 26.0), egui::Sense::hover());
        icons::loading_dots(
            ui.painter(),
            rect.center(),
            11.0,
            time,
            theme::SPOTIFY_GREEN,
        );
        anim::request_frame(ui.ctx());
        ui.add_space(10.0);
        wrapped_text(
            ui,
            "Waiting for authorization in the browser…",
            theme::strong(theme::FONT_TITLE),
            theme::TEXT,
            width,
        );
        ui.add_space(6.0);
        wrapped_text(
            ui,
            "Accept the permissions in the tab that just opened, then come back here.",
            theme::regular(theme::FONT_BODY),
            theme::TEXT_DIM,
            width,
        );
        ui.add_space(18.0);

        ui.horizontal(|ui| {
            const ACTIONS_WIDTH: f32 = 330.0;
            ui.add_space((width - ACTIONS_WIDTH).max(0.0) / 2.0);
            if body_text_button(ui, "reopen", "Open again") {
                ui.ctx().open_url(OpenUrl::new_tab(auth_url));
            }
            separator_dot(ui);
            if body_text_button(ui, "copy-link", "Copy link") {
                ui.ctx().copy_text(auth_url.to_owned());
            }
            separator_dot(ui);
            if body_text_button(ui, "cancel-login", "Cancel") {
                actions.push(Command::CancelLogin);
            }
        });
        ui.add_space(26.0);
        let hint = format!(
            "Does the browser show “INVALID_CLIENT: Invalid redirect URI”? Add {redirect_uri} to your Spotify app's settings and try again."
        );
        wrapped_text(
            ui,
            &hint,
            theme::regular(theme::FONT_SMALL),
            theme::TEXT_FAINT,
            width,
        );
    }
}

struct Entrance {
    elapsed: f32,
}

impl Entrance {
    fn new(ctx: &Context) -> Self {
        let elapsed = anim::since_change(ctx, Id::unique("login-enter"), (), true);
        anim::keep_animating(ctx, elapsed, 0.6);
        Self { elapsed }
    }

    /// The progress (0..1) of a part that comes in after `delay` seconds.
    fn progress(&self, delay: f32) -> f32 {
        ease_out_cubic((self.elapsed - delay) / 0.45)
    }
}

/// The name of the app and the line under it, from `top`. Returns their bottom edge.
fn show_titles(ui: &Ui, column: Rect, top: f32, demo: bool, entrance: &Entrance) -> f32 {
    let painter = ui.painter();
    let paint_centered = |galley, top: f32, progress: f32| {
        let top = top + (1.0 - progress) * 8.0;
        let x = column.center().x;
        paint_galley(painter, galley, x, top, Align::Center, progress)
    };
    let title = single_line(
        painter,
        "Melodia",
        theme::strong(theme::FONT_HERO),
        theme::TEXT,
        column.width(),
    );
    let title_rect = paint_centered(title, top, entrance.progress(0.06));
    a11y_label(ui, title_rect, Id::unique("login-title"), "Melodia");

    let subtitle = single_line(
        painter,
        if demo {
            "Demo mode: sample data, no Spotify account needed."
        } else {
            "Your Spotify music, without distractions."
        },
        theme::regular(theme::FONT_BODY),
        theme::TEXT_DIM,
        column.width(),
    );
    paint_centered(subtitle, title_rect.bottom() + 6.0, entrance.progress(0.1)).bottom()
}

/// The demo has no Spotify content, so it has no Spotify logo.
fn show_demo_footer(ui: &Ui, top_center: Pos2, width: f32, alpha: f32) {
    let galley = single_line(
        ui.painter(),
        "The demo's songs, albums and artists are made up.",
        theme::regular(theme::FONT_SMALL),
        theme::TEXT_FAINT,
        width,
    );
    let Pos2 { x, y } = top_center;
    paint_galley(ui.painter(), galley, x, y, Align::Center, alpha);
}

/// Where to get the Client ID, and which Redirect URI to register.
fn client_id_help(ui: &mut Ui, width: f32) {
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(width);
        ui.spacing_mut().item_spacing.x = 4.0;
        let help = egui::RichText::new("Create an app at")
            .color(theme::TEXT_FAINT)
            .font(theme::regular(theme::FONT_BODY));
        ui.label(help);
        ui.hyperlink_to(
            egui::RichText::new("developer.spotify.com").font(theme::regular(theme::FONT_BODY)),
            SPOTIFY_DASHBOARD_URL,
        );
        ui.label(
            egui::RichText::new("(Web API) and add this Redirect URI:")
                .color(theme::TEXT_FAINT)
                .font(theme::regular(theme::FONT_BODY)),
        );
    });
}

fn redirect_uri_box(ui: &mut Ui, redirect_uri: &str, width: f32) {
    let (uri_rect, _) = ui.allocate_exact_size(vec2(width, 38.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(uri_rect, theme::RADIUS_MEDIUM, Color32::from_white_alpha(8));
    let galley = single_line(
        painter,
        redirect_uri,
        egui::FontId::monospace(theme::FONT_BODY),
        theme::TEXT,
        width - 110.0,
    );
    painter.galley(
        pos2(
            uri_rect.left() + 12.0,
            uri_rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        theme::TEXT,
    );
    a11y_label(
        ui,
        uri_rect.shrink2(vec2(60.0, 0.0)),
        Id::unique("redirect-uri"),
        redirect_uri,
    );
    copy_uri_button(ui, uri_rect, redirect_uri);
}

/// The button at the right end of `area`. After a click, it says «Copied!» for some time.
fn copy_uri_button(ui: &mut Ui, area: Rect, redirect_uri: &str) {
    let copied_id = Id::unique("uri-copied");
    let shows_feedback = anim::since_trigger(ui.ctx(), copied_id, false) < 1.6;
    let button_rect = Rect::from_min_max(
        pos2(area.right() - 92.0, area.top() + 5.0),
        pos2(area.right() - 5.0, area.bottom() - 5.0),
    );
    let label = if shows_feedback { "Copied!" } else { "Copy" };
    let response = widgets::custom_button(
        ui,
        button_rect,
        Id::unique("copy-uri"),
        "Copy Redirect URI",
        true,
        |painter, rect, hover, _| {
            painter.rect_filled(
                rect,
                theme::RADIUS_SMALL,
                Color32::from_white_alpha((12.0 + 14.0 * hover) as u8),
            );
            let galley = single_line(
                painter,
                label,
                theme::regular(theme::FONT_SMALL),
                theme::TEXT,
                rect.width(),
            );
            painter.galley(rect.center() - galley.size() / 2.0, galley, theme::TEXT);
        },
    );
    if response.clicked() {
        ui.ctx().copy_text(redirect_uri.to_owned());
        anim::since_trigger(ui.ctx(), copied_id, true);
    }
    if shows_feedback {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(200));
    }
}

fn body_text_button(ui: &mut Ui, id: &str, label: &str) -> bool {
    let font = theme::regular(theme::FONT_BODY);
    text_button(ui, Id::unique(id), label, font).clicked()
}

fn separator_dot(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 20.0), egui::Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), 1.5, theme::TEXT_FAINT);
}

/// Centered, wrapped text as an accessible label.
fn wrapped_text(ui: &mut Ui, text: &str, font: egui::FontId, color: Color32, width: f32) {
    let mut job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    job.wrap = TextWrapping::wrap_at_width(width);
    job.halign = Align::Center;
    let galley = ui.painter().layout_job(job);
    let (rect, _) = ui.allocate_exact_size(vec2(width, galley.size().y), egui::Sense::hover());
    ui.painter()
        .galley(pos2(rect.center().x, rect.top()), galley, color);
    a11y_label(ui, rect, ui.scope_id().with(text), text);
}

/// The layers of the app icon, so that the login screen can color the note and the border itself.
struct LogoTextures {
    circle: TextureHandle,
    note: TextureHandle,
    border: TextureHandle,
    /// Spotify's full logo, white (see `spotify_logo`).
    spotify: TextureHandle,
}

/// The app icon with its gradient turned `angle` radians: the circle as it is, and the white masks
/// of the note and the border, tinted by a mesh with the gradient's color at its corners
/// ([`icon::ink_color`]).
fn paint_logo(ui: &Ui, rect: Rect, logo: &LogoTextures, angle: f32, alpha: f32) {
    egui::Image::from_texture(egui::load::SizedTexture::from_handle(&logo.circle))
        .tint(Color32::WHITE.gamma_multiply(alpha))
        .paint_at(ui, rect);
    for (texture, is_note) in [(&logo.note, true), (&logo.border, false)] {
        let mut mesh = Mesh::with_texture(texture.id());
        let n = LOGO_MESH_STEPS;
        for j in 0..=n {
            for i in 0..=n {
                let uv = pos2(i as f32 / n as f32, j as f32 / n as f32);
                let p = [uv.x - 0.5, uv.y - 0.5];
                let t = if is_note {
                    icon::note_gradient_t(p, angle)
                } else {
                    icon::border_gradient_t(p, angle)
                };
                let [r, g, b] = icon::ink_color(t);
                mesh.vertices.push(Vertex {
                    pos: rect.lerp_inside(uv.to_vec2()),
                    uv,
                    color: Color32::from_rgb(r, g, b).gamma_multiply(alpha),
                });
                if i < n && j < n {
                    let corner = (j * (n + 1) + i) as u32;
                    let below = corner + n as u32 + 1;
                    mesh.add_triangle(corner, corner + 1, below);
                    mesh.add_triangle(corner + 1, below + 1, below);
                }
            }
        }
        ui.painter().add(Shape::mesh(mesh));
    }
}
