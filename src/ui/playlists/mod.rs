//! Left sidebar: the user's playlists and their folders, one level at a time, with a breadcrumb
//! title. The user drops tracks and albums on a playlist to add them. The user drags playlists
//! and folders to change their order or to move them between folders. New playlists and folders
//! get a card with a name field at the top of the level. The README tells what the user
//! sees («Playlists», «Folders»).
//!
//! [`PlaylistsView`] puts the parts together. Each part is in its own file. A part with state keeps
//! it in its own struct. `list.rs` extends the view, and keeps the state of the list in
//! [`ListState`].

mod breadcrumb;
mod creating;
mod drag;
mod folder_menu;
mod folder_row;
mod level;
mod list;
mod messages;
mod naming;
mod playlist_row;
mod row;
mod state;
mod swallow;

use std::collections::HashMap;

use egui::{Color32, Context, Id, Pos2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};

pub use self::state::PlaylistsState;

use self::breadcrumb::Breadcrumb;
use self::creating::CreatingPlaylists;
use self::drag::{addable, moving_key};
use self::folder_menu::FolderMenu;
use self::level::Level;
use self::list::{ListData, ListState};
use self::messages::{empty_level, empty_state_with_button};
use self::naming::{NameEditor, Named};
use self::row::row_id;
use self::swallow::Swallow;
use super::anim::{self, ease_out_cubic};
use super::context_menu::ContextMenu;
use super::dnd;
use super::icons;
use super::textures::TextureCache;
use super::theme;
use super::widgets;
use crate::backend::Command;
use crate::model::{Library, LibraryEdit, LibraryKey, Playlist, PlaylistsStatus};

const TITLE_HEIGHT: f32 = widgets::LIST_TITLE_HEIGHT;
const ROW_HEIGHT: f32 = widgets::ROW_HEIGHT;
/// The distance from the top of the columns to the center of their header row. This row has the
/// «New playlist» button here, and the search row in the middle column. The two rows have the same
/// center, so they align.
pub const HEADER_CENTER_Y: f32 = TITLE_HEIGHT / 2.0 - 2.0;
/// The seconds for a level to slide in when the user opens or leaves a folder.
const LEVEL_SLIDE: f32 = 0.28;
/// The seconds for a folder (or the breadcrumb) to pop after it receives an item.
const TOOK_POP: f32 = 0.4;

#[derive(Default)]
pub struct PlaylistsView {
    /// The playlists that recently received a track from here (id → time), for the ✓.
    added_at: HashMap<String, f64>,
    /// The playlist that the user clicked in this frame, to show its tracks.
    clicked: Option<Playlist>,
    level: Level,
    list: ListState,
    naming: NameEditor,
    creating: CreatingPlaylists,
    /// An item dropped on a folder, which flies into it.
    swallow: Swallow,
    /// The menu of a folder (right click).
    folder_menu: FolderMenu,
    /// The menu of a playlist (right click), with «Share».
    playlist_menu: ContextMenu,
}

pub struct PlaylistsData<'a> {
    pub status: &'a PlaylistsStatus,
    /// The folders and the order of the playlists.
    pub library: &'a Library,
    /// The playlist with its tracks on the screen.
    pub selected: Option<&'a str>,
    pub accent: Color32,
}

impl PlaylistsView {
    /// The app adds a track that the user dropped on the playlist `id`. Its row shows a ✓.
    pub fn on_added(&mut self, id: &str, time: f64) {
        self.added_at.insert(id.to_owned(), time);
    }

    /// Spotify answered the creation of the playlist `name` (see
    /// [`CreatingPlaylists::on_created`]).
    pub fn on_created(&mut self, name: &str, id: Option<String>) {
        self.creating.on_created(name, id);
    }

    /// The playlist that the user clicked after the last call.
    pub fn take_clicked(&mut self) -> Option<Playlist> {
        self.clicked.take()
    }

    /// Shows the folder `folder` (`None`: the first level). The list slides in from the side of
    /// `dir` (1: deeper).
    fn go_to(&mut self, folder: Option<String>, dir: f32) {
        if self.level.go_to(folder, dir) {
            self.list.forget_rows();
            self.folder_menu.close();
            self.playlist_menu.close();
            self.naming.close();
        }
    }

    /// The user accepted a name: changes the name of the folder, or creates the item.
    fn on_named(
        &mut self,
        ctx: &Context,
        named: Named,
        library: &Library,
        actions: &mut Vec<Command>,
    ) {
        let level = self.level.folder().map(ToOwned::to_owned);
        match named {
            Named::Folder { id, name } => {
                actions.push(Command::EditLibrary(LibraryEdit::RenameFolder { id, name }));
            }
            Named::NewPlaylist(name) => {
                actions.push(Command::CreatePlaylist {
                    name: name.clone(),
                    folder: level.clone(),
                });
                // Its card stays until Spotify creates the playlist.
                self.creating.add(name, level);
            }
            Named::NewFolder(name) => {
                let id = library.next_folder_id();
                // Its card changes into the folder at the same position. It does not fade in
                // again.
                let key = LibraryKey::Folder(id.clone());
                let row = row_id(level.as_deref(), &key);
                anim::settle_change(ctx, row.with("born"), None::<u64>);
                actions.push(Command::EditLibrary(LibraryEdit::CreateFolder {
                    id,
                    name,
                    parent: level,
                }));
            }
        }
    }

    /// Draws the sidebar. Returns true if a dragged item is over a position where the user can
    /// drop it.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        data: &PlaylistsData<'_>,
        textures: &mut TextureCache,
        actions: &mut Vec<Command>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let time = ctx.input(|i| i.time);
        self.added_at.retain(|_, at| time - *at < 2.0);
        let loaded = self.settle(&ctx, data);

        let title = Rect::from_min_size(rect.min, vec2(rect.width(), TITLE_HEIGHT));
        let over_crumb = self.header(ui, title, loaded, data, actions);

        // The user drags a track or an album: the playlists light up as positions to drop it.
        let dragging_track = dnd::current(&ctx).is_some_and(|d| addable(&d.item));
        let glow = anim::tween_bool(&ctx, Id::unique("playlists-drop-glow"), dragging_track, 0.2);
        if glow > 0.001 {
            ui.painter().rect(
                rect.expand2(vec2(10.0, 8.0)),
                theme::RADIUS_LARGE,
                data.accent.gamma_multiply(0.03 * glow),
                Stroke::new(1.0, data.accent.gamma_multiply(0.3 * glow)),
                StrokeKind::Inside,
            );
        }

        let content = Rect::from_min_max(
            pos2(rect.left() - 6.0, title.bottom() + 6.0),
            pos2(rect.right() + 6.0, rect.bottom()),
        );
        let over_list = self.content(ui, content, data, textures, actions);
        self.swallow.paint(ui, textures);
        if let Some(folder) = self
            .folder_menu
            .show(&ctx, data.library, data.accent, actions)
        {
            self.naming.rename(folder, time);
        }
        // «Share» is its only choice, and the menu does it.
        let _ = self.playlist_menu.show(&ctx, data.accent);
        over_list || over_crumb
    }

    /// Closes what is gone from the playlists that arrived. Returns true if there are playlists.
    fn settle(&mut self, ctx: &Context, data: &PlaylistsData<'_>) -> bool {
        let PlaylistsStatus::Loaded(playlists) = data.status else {
            self.creating.clear();
            self.naming.close();
            return false;
        };
        self.creating.settle(ctx, playlists, data.library);
        if self.level.is_gone(data.library) {
            self.go_to(None, -1.0);
        }
        if self
            .naming
            .renamed_folder()
            .is_some_and(|id| data.library.folder(id).is_none())
        {
            self.naming.close();
        }
        true
    }

    /// The breadcrumb and, if the playlists are `loaded`, the buttons of new items. Returns true
    /// if a dragged item is over the breadcrumb, which accepts it.
    fn header(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        loaded: bool,
        data: &PlaylistsData<'_>,
        actions: &mut Vec<Command>,
    ) -> bool {
        let new_center = pos2(rect.right() - 10.0, rect.top() + HEADER_CENTER_Y);
        let folder_center = new_center - vec2(32.0, 0.0);
        let detail_right = if loaded {
            folder_center.x - 16.0
        } else {
            rect.right()
        };
        let moving = dnd::current(ui.ctx()).filter(|d| {
            moving_key(d)
                .is_some_and(|key| data.library.parent_of(&key) == Some(self.level.folder()))
        });
        let crumb = Breadcrumb {
            level: &self.level,
            library: data.library,
            moving: moving.as_deref(),
            accent: data.accent,
        }
        .show(ui, rect, detail_right, &mut self.swallow, actions);
        if crumb.back {
            self.go_to(self.level.parent(data.library), -1.0);
        }
        if loaded {
            self.new_button(ui, new_center);
            self.folder_button(ui, folder_center);
        }
        crumb.over
    }

    /// The list under the title, or the message that replaces it. Returns true if a dragged item
    /// is over a position where the user can drop it.
    fn content(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        data: &PlaylistsData<'_>,
        textures: &mut TextureCache,
        actions: &mut Vec<Command>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        // When the user opens or leaves a folder, the new level slides in.
        let level = anim::since_change(
            &ctx,
            Id::unique("playlists-level"),
            self.level.folder(),
            false,
        );
        anim::keep_animating(&ctx, level, LEVEL_SLIDE);
        let slide = ease_out_cubic(level / LEVEL_SLIDE);
        let playlists = match data.status {
            PlaylistsStatus::Loading => {
                widgets::skeleton_rows(ui, rect, ctx.input(|i| i.time), 6);
                return false;
            }
            PlaylistsStatus::NeedsReauth => {
                if empty_state_with_button(
                    ui,
                    rect,
                    "No access to your playlists",
                    "Reconnect your account so the app can see your playlists and add songs to them.",
                    "Reconnect",
                    data.accent,
                    |p, c, color| icons::music_note(p, c, 26.0, color),
                ) {
                    actions.push(Command::Login { client_id: None });
                }
                return false;
            }
            PlaylistsStatus::Failed(error) => {
                if empty_state_with_button(
                    ui,
                    rect,
                    "Could not load them",
                    error,
                    "Try again",
                    data.accent,
                    |p, c, color| icons::music_note(p, c, 26.0, color),
                ) {
                    actions.push(Command::RefreshPlaylists);
                }
                return false;
            }
            PlaylistsStatus::Loaded(playlists) => playlists,
        };
        let by_id: HashMap<&str, &Playlist> =
            playlists.iter().map(|p| (p.id.as_str(), p)).collect();
        let shown = self.level.items(data.library, &by_id);
        let folder = self.level.folder();
        let cards = self.naming.has_card() || self.creating.on_level(folder).next().is_some();
        if shown.is_empty() && !cards {
            self.list.forget_folders();
            if empty_level(ui, rect, folder.is_some(), data.accent) {
                self.naming.open_playlist_card(&ctx);
            }
            return false;
        }
        let shifted = rect.translate(vec2(self.level.slide_dir() * 28.0 * (1.0 - slide), 0.0));
        let list = ListData {
            shown: &shown,
            by_id: &by_id,
            slide,
            data,
        };
        self.list(ui, shifted, &list, textures, actions)
    }

    /// ＋ adds the card of a new playlist at the top of the level.
    fn new_button(&mut self, ui: &mut Ui, center: Pos2) {
        let response = widgets::icon_button(
            ui,
            center,
            28.0,
            Id::unique("new-playlist"),
            "New playlist",
            true,
            |painter, center, color| {
                let stroke = Stroke::new(1.6, color);
                for arm in [vec2(5.0, 0.0), vec2(0.0, 5.0)] {
                    painter.line_segment([center - arm, center + arm], stroke);
                }
            },
        );
        if response.clicked() {
            self.naming.open_playlist_card(ui.ctx());
        }
    }

    /// Adds the card of a new folder at the top of the level.
    fn folder_button(&mut self, ui: &mut Ui, center: Pos2) {
        let response = widgets::icon_button(
            ui,
            center,
            28.0,
            Id::unique("new-folder"),
            "New folder",
            true,
            |painter, center, color| icons::folder_plus(painter, center, 18.0, color),
        );
        if response.clicked() {
            self.naming.open_folder_card(ui.ctx());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_data::playlist;

    /// What the view sends for `named` in the folder `level`.
    fn sent(view: &mut PlaylistsView, level: Option<&str>, named: Named) -> Vec<Command> {
        let mut actions = Vec::new();
        view.go_to(level.map(Into::into), 1.0);
        let library = Library::default();
        view.on_named(&Context::default(), named, &library, &mut actions);
        actions
    }

    #[test]
    fn a_new_playlist_goes_to_the_folder_that_shows_and_keeps_a_card_there() {
        let mut view = PlaylistsView::default();
        let named = Named::NewPlaylist("Metal".into());
        let commands = sent(&mut view, Some("festivals"), named);
        assert_eq!(
            commands,
            [Command::CreatePlaylist {
                name: "Metal".into(),
                folder: Some("festivals".into()),
            }]
        );
        assert_eq!(view.creating.on_level(Some("festivals")).count(), 1);
    }

    #[test]
    fn a_new_folder_goes_to_the_folder_that_shows() {
        let mut view = PlaylistsView::default();
        let named = Named::NewFolder("2026".into());
        assert_eq!(
            sent(&mut view, Some("festivals"), named),
            [Command::EditLibrary(LibraryEdit::CreateFolder {
                id: Library::default().next_folder_id(),
                name: "2026".into(),
                parent: Some("festivals".into()),
            })]
        );
    }

    #[test]
    fn a_deleted_folder_that_shows_goes_back_to_the_first_level() {
        let mut view = PlaylistsView::default();
        view.go_to(Some("festivals".into()), 1.0);
        let data = PlaylistsData {
            status: &PlaylistsStatus::Loaded(vec![playlist("running", "Running")]),
            library: &Library::default(),
            selected: None,
            accent: theme::DEFAULT_ACCENT,
        };
        assert!(view.settle(&Context::default(), &data));
        assert_eq!(view.level.folder(), None);
    }

    #[test]
    fn a_failed_load_closes_the_cards_of_new_items() {
        let mut view = PlaylistsView::default();
        view.naming.open_folder_card(&Context::default());
        view.creating.add("Metal".into(), None);
        let data = PlaylistsData {
            status: &PlaylistsStatus::Failed("no connection".into()),
            library: &Library::default(),
            selected: None,
            accent: theme::DEFAULT_ACCENT,
        };
        assert!(!view.settle(&Context::default(), &data));
        assert!(!view.naming.has_card());
        assert_eq!(view.creating.on_level(None).count(), 0);
    }
}
