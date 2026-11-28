//! The full application UI. [`MusicApp`] has the state of the app (one struct for each subject)
//! and the views, and draws them. The events and the commands are in their own files.

mod accent;
mod commands;
mod events;
mod player_state;
mod shortcuts;

use std::time::Duration;

use egui::{Color32, Context, Id, Rect, Ui, UiBuilder, ViewportCommand, pos2, vec2};

use self::accent::Accent;
use self::player_state::PlayerState;
use self::shortcuts::SlashFilter;
use super::account_menu::{self, AccountMenu};
use super::anim::{self, ease_in_out_cubic};
use super::backdrop;
use super::changelog::Changelog;
use super::devices::{DevicesData, DevicesView};
use super::dnd;
use super::liked::LikedSongs;
use super::login::LoginView;
use super::middle_column::{MiddleColumn, MiddleData};
use super::playlist_adds::PlaylistAdds;
use super::playlists::{PlaylistsData, PlaylistsState, PlaylistsView};
use super::queue::{QueueData, QueueState, QueueView};
use super::textures::{THUMB_PX, TextureCache};
use super::theme;
use super::toasts::{self, Toasts};
use super::window_frame;
use crate::backend::{AuthStatus, BackendHandle, Command};
use crate::config::APP_NAME;
use crate::model::UserProfile;
use crate::update::AvailableUpdate;

/// The maximum width of the queue column. If it is wider, its rows (and the volume bar) look
/// stretched on maximized windows.
const QUEUE_MAX_WIDTH: f32 = 600.0;

/// The full application UI. It does no I/O: it shows the latest state from the backend and sends
/// [`Command`]s back.
pub struct MusicApp {
    backend: BackendHandle,
    demo: bool,
    auth: AuthStatus,
    profile: Option<UserProfile>,
    /// A newer version of the app, which the «☰» menu offers.
    update: Option<AvailableUpdate>,
    player: PlayerState,
    queue: QueueState,
    playlists: PlaylistsState,
    /// The songs that are in «Liked Songs» (the hearts of the rows).
    liked: LikedSongs,
    textures: TextureCache,
    login: LoginView,
    playlists_view: PlaylistsView,
    middle: MiddleColumn,
    queue_view: QueueView,
    account_menu: AccountMenu,
    /// The device picker, left of the «☰» menu.
    devices_view: DevicesView,
    /// The changelog dialog, which opens from the «☰» menu.
    changelog: Changelog,
    /// Asks the user before it adds a track to a playlist that already has it.
    playlist_adds: PlaylistAdds,
    toasts: Toasts,
    accent: Accent,
    slash: SlashFilter,
    window_title: String,
    installed: bool,
}

/// The areas of the main screen.
struct Columns {
    sidebar: Rect,
    middle: Rect,
    queue: Rect,
}

impl Columns {
    /// Playlists on the left, then the search and the queue.
    fn new(rect: Rect) -> Self {
        // The content starts just under the window buttons.
        let top = rect.top() + window_frame::BUTTON_HEIGHT + 4.0;
        let body = Rect::from_min_max(pos2(rect.left() + 32.0, top), rect.max - vec2(32.0, 20.0));
        let sidebar_width = (body.width() * 0.2).clamp(190.0, 250.0);
        let sidebar = Rect::from_min_size(body.min, vec2(sidebar_width, body.height()));
        let rest = Rect::from_min_max(pos2(sidebar.right() + 32.0, body.top()), body.max);
        // The queue stops at QUEUE_MAX_WIDTH, so on wide windows the middle column gets the
        // remaining width.
        let middle_width = (rest.width() * 0.42)
            .clamp(300.0, 450.0)
            .max(rest.width() - 40.0 - QUEUE_MAX_WIDTH);
        let middle = Rect::from_min_size(rest.min, vec2(middle_width, rest.height()));
        let queue = Rect::from_min_max(pos2(middle.right() + 40.0, rest.top()), rest.max);
        Self {
            sidebar,
            middle,
            queue,
        }
    }
}

impl MusicApp {
    pub fn new(backend: BackendHandle, demo: bool) -> Self {
        Self {
            backend,
            demo,
            auth: AuthStatus::Starting,
            profile: None,
            update: None,
            player: PlayerState::default(),
            queue: QueueState::default(),
            playlists: PlaylistsState::default(),
            liked: LikedSongs::default(),
            textures: TextureCache::default(),
            login: LoginView::default(),
            playlists_view: PlaylistsView::default(),
            middle: MiddleColumn::default(),
            queue_view: QueueView::default(),
            account_menu: AccountMenu::default(),
            devices_view: DevicesView::default(),
            changelog: Changelog::default(),
            playlist_adds: PlaylistAdds::default(),
            toasts: Toasts::default(),
            accent: Accent::default(),
            slash: SlashFilter::default(),
            window_title: APP_NAME.to_owned(),
            installed: false,
        }
    }

    /// Stops the backend when the app closes. It waits a moment for the data that the backend must
    /// still save.
    pub fn shut_down(&mut self) {
        self.backend.shut_down();
    }

    /// Installs fonts, style and the logo textures. `main` calls it before the first frame. If
    /// not, [`Self::show`] installs the theme when necessary, and the login screen loads the logo
    /// when it first needs it.
    pub fn install(&mut self, ctx: &Context) {
        theme::install(ctx);
        self.installed = true;
        self.login.load_logo(ctx);
    }

    pub fn auth(&self) -> &AuthStatus {
        &self.auth
    }

    pub fn toast_messages(&self) -> impl Iterator<Item = &str> {
        self.toasts.messages()
    }

    /// Draws one frame. `eframe::App::ui` and the UI tests use it.
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if !self.installed {
            theme::install(&ctx);
            self.installed = true;
        }
        let time = ctx.input(|i| i.time);
        self.textures.begin_frame();
        let mut actions = Vec::new();
        self.process_events(&ctx, time, &mut actions);
        self.liked.publish(&ctx);

        self.changelog.keyboard(&ctx);
        self.playlist_adds.keyboard(&ctx);
        self.shortcuts(&ctx, &mut actions);

        let rect = ui.max_rect();
        let accent = self.accent(&ctx, time);
        backdrop::paint(ui, rect, accent);
        theme::tint_scroll_bars(ui.style_mut(), accent);
        // Under all other items: the widgets in the top band keep their clicks.
        window_frame::drag_area(ui, rect);
        let over_target = self.screens(ui, rect, accent, &mut actions);
        window_frame::resize_borders(ui, rect);
        window_frame::paint_border(ui, rect);
        dnd::paint_ghost(&ctx, &mut self.textures, accent, over_target);
        let logged_in = self.logged_in();
        if logged_in {
            self.playlist_adds.show(&ctx, accent);
            self.changelog.show(&ctx, accent);
        }
        for (kind, message) in toasts::take_requests(&ctx) {
            self.toasts.push(kind, message, time);
        }
        self.toasts.show(&ctx, time, accent);

        self.send_all(&ctx, actions, time);
        self.update_window_title(&ctx);
        if logged_in && self.player.playback.is_playing {
            // Keeps the progress bar and the equalizer in motion. Without animations, only the
            // elapsed time must change.
            let interval = match (anim::enabled(&ctx), ctx.input(|i| i.focused)) {
                (true, true) => 33,
                (true, false) => 250,
                (false, _) => 1000,
            };
            ctx.request_repaint_after(Duration::from_millis(interval));
        }
    }

    fn logged_in(&self) -> bool {
        matches!(self.auth, AuthStatus::LoggedIn { .. })
    }

    /// Sends what the views asked for in this frame.
    fn send_all(&mut self, ctx: &Context, mut actions: Vec<Command>, time: f64) {
        for (url, max_px) in self.textures.take_requests() {
            self.backend.send(Command::LoadImage { url, max_px });
        }
        actions.extend(self.liked.collect(ctx, time));
        for mut add in self.playlist_adds.take_confirmed() {
            self.playlists.refresh(add.playlist_mut());
            self.send(add.command(), time);
        }
        for action in actions {
            self.dispatch(action, time);
        }
    }

    fn accent(&mut self, ctx: &Context, time: f64) -> Color32 {
        // The thumbnail that the now-playing card already shows. The accent comes from a 32 px
        // version in all cases, and a large cover would use approximately 2 MB of texture for
        // each track.
        let target = self
            .player
            .playback
            .track
            .as_ref()
            .and_then(|track| track.cover_small.as_deref())
            .and_then(|url| self.textures.get(url, THUMB_PX, time))
            .and_then(|cover| cover.accent)
            .unwrap_or(theme::DEFAULT_ACCENT);
        self.accent.follow(ctx, target, time)
    }

    /// Draws the login screen or the main screen (one fades into the other), with the window
    /// buttons and the menus. Returns true if a dragged item is over a position where the user can
    /// drop it.
    fn screens(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        accent: Color32,
        actions: &mut Vec<Command>,
    ) -> bool {
        let screen = anim::tween_with(
            ui.ctx(),
            Id::unique("screen"),
            if self.logged_in() { 1.0 } else { 0.0 },
            0.6,
            ease_in_out_cubic,
        );
        if screen < 0.999 && self.auth != AuthStatus::Starting {
            let login_rect = rect.translate(vec2(0.0, -24.0 * screen));
            let mut login_ui = ui.new_child(
                UiBuilder::new()
                    .id_salt("login-screen")
                    .max_rect(login_rect),
            );
            login_ui.set_opacity(1.0 - screen);
            self.login
                .show(&mut login_ui, login_rect, &self.auth, self.demo, actions);
        }
        let mut over_target = false;
        if screen > 0.001 {
            let main_rect = rect.translate(vec2(0.0, 24.0 * (1.0 - screen)));
            let mut main_ui =
                ui.new_child(UiBuilder::new().id_salt("main-screen").max_rect(main_rect));
            main_ui.set_opacity(screen);
            over_target = self.main_screen(&mut main_ui, main_rect, accent, actions);
        }
        window_frame::controls(ui, rect);
        if screen > 0.001 {
            let mut menu_ui = ui.new_child(UiBuilder::new().id_salt("account-menu").max_rect(rect));
            menu_ui.set_opacity(screen);
            self.menus(&mut menu_ui, rect, accent, actions);
        }
        over_target
    }

    /// Draws the playlists, the search and the queue. Returns true if a dragged item is over a
    /// position where the user can drop it.
    fn main_screen(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        accent: Color32,
        actions: &mut Vec<Command>,
    ) -> bool {
        let time = ui.ctx().input(|i| i.time);
        let columns = Columns::new(rect);

        let rect = columns.sidebar;
        let mut sidebar_ui = ui.new_child(UiBuilder::new().id_salt("playlists").max_rect(rect));
        let data = PlaylistsData {
            status: self.playlists.status(),
            library: self.playlists.library(),
            selected: self.middle.playlist_tracks.open_id(),
            accent,
        };
        let over_sidebar =
            self.playlists_view
                .show(&mut sidebar_ui, rect, &data, &mut self.textures, actions);
        if let Some(playlist) = self.playlists_view.take_clicked() {
            self.middle.toggle_playlist(playlist, time, actions);
        }

        let rect = columns.middle;
        let mut middle_ui = ui.new_child(UiBuilder::new().id_salt("browse").max_rect(rect));
        let data = MiddleData {
            playback: &self.player.playback,
            playlists: self.playlists.loaded().unwrap_or_default(),
            accent,
        };
        let over_middle =
            self.middle
                .show(&mut middle_ui, rect, &data, &mut self.textures, actions);

        let rect = columns.queue;
        let mut queue_ui = ui.new_child(UiBuilder::new().id_salt("queue").max_rect(rect));
        let data = QueueData {
            queue: self.queue.snapshot(),
            playback: &self.player.playback,
            elsewhere: self.player.elsewhere.as_ref(),
            play_here: self.player.play_here(),
            accent,
        };
        let over_queue =
            self.queue_view
                .show(&mut queue_ui, rect, &data, &mut self.textures, actions);
        self.middle.open_requested(ui.ctx(), time, actions);
        over_sidebar || over_middle || over_queue
    }

    /// Draws the «☰» menu and, left of it, the update button and the device picker.
    fn menus(&mut self, ui: &mut Ui, rect: Rect, accent: Color32, actions: &mut Vec<Command>) {
        let menu_button = self.account_menu.show(
            ui,
            rect,
            self.profile.as_ref(),
            self.update.as_ref(),
            accent,
            actions,
            &mut self.changelog,
        );
        let left = match &self.update {
            Some(update) => account_menu::update_button(ui, menu_button, update, accent).left(),
            None => menu_button.left(),
        };
        let devices_button = menu_button.translate(vec2(left - menu_button.right(), 0.0));
        let data = DevicesData {
            playback: &self.player.playback,
            elsewhere: self.player.elsewhere.as_ref(),
            devices: &self.player.devices,
            web_player: &self.player.web_player,
            accent,
        };
        let devices_button = self.devices_view.show(ui, devices_button, &data, actions);
        if self.demo {
            account_menu::demo_badge(ui, devices_button, accent);
        }
    }

    /// Shows the current track in the window title (taskbar, Alt+Tab).
    fn update_window_title(&mut self, ctx: &Context) {
        let title = match (&self.auth, &self.player.playback.track) {
            (AuthStatus::LoggedIn { .. }, Some(track)) => {
                format!("{} · {} — {APP_NAME}", track.name, track.artist_line())
            }
            _ => APP_NAME.to_owned(),
        };
        if title != self.window_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
    }
}

impl eframe::App for MusicApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BG.to_normalized_gamma_f32()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend;
    use crate::test_data::track;

    fn columns(width: f32) -> Columns {
        Columns::new(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 720.0)))
    }

    #[test]
    fn on_wide_windows_the_middle_column_gets_the_remaining_width() {
        assert!(columns(1120.0).queue.width() < QUEUE_MAX_WIDTH);
        assert_eq!(columns(2560.0).queue.width(), QUEUE_MAX_WIDTH);
        assert!(columns(2560.0).middle.width() > columns(1120.0).middle.width());
    }

    #[test]
    fn the_columns_do_not_overlap() {
        for width in [900.0, 1120.0, 2560.0] {
            let columns = columns(width);
            assert!(columns.sidebar.right() < columns.middle.left());
            assert!(columns.middle.right() < columns.queue.left());
            assert!(columns.queue.right() < width);
        }
    }

    #[test]
    fn the_window_title_shows_the_track_only_after_the_login() {
        let ctx = Context::default();
        let mut app = MusicApp::new(backend::channel(|| {}).0, false);
        app.player.playback.track = Some(track("1", "Innuendo"));
        app.update_window_title(&ctx);
        assert_eq!(app.window_title, APP_NAME);
        app.auth = AuthStatus::LoggedIn { demo: false };
        app.update_window_title(&ctx);
        assert_eq!(app.window_title, format!("Innuendo · Queen — {APP_NAME}"));
    }
}
