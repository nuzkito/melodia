//! The right-click menu of a song, an album, an artist or a playlist. Each view keeps its own
//! [`ContextMenu`] and changes the choice into commands ([`command`] has the commands that all
//! views share). «Like» and «Unlike» go directly to [`liked::toggle`]. «Share» copies the link to
//! the item in Spotify's web player.

use egui::{Color32, Context, Id, Key, Margin, Order, Painter, Pos2, Rect, Ui, vec2};

use super::anim;
use super::backdrop;
use super::devices::menu_row;
use super::icons;
use super::liked;
use super::theme;
use super::toasts;
use crate::backend::{Command, QueueAt, ToastKind};
use crate::model::{ArtistHit, Playlist, QueueEdit, Release, Track, web_link};

const MENU_WIDTH: f32 = 220.0;

/// The choice in the menu, for the item at `index` of the list of the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// Plays it now: a song as the ▶ of its row does, and an album from its first song, with the
    /// other songs first in the queue.
    Play,
    /// Puts it (all its songs, for an album) first in the queue.
    PlayNext,
    /// Puts it (all its songs, for an album) at the end of the queue.
    PlayLast,
    /// Removes a song from the open playlist.
    Remove,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Track(Track),
    Album {
        id: String,
        name: String,
    },
    /// The menu has only «Share».
    Artist {
        id: String,
        name: String,
    },
    /// The menu has only «Share».
    Playlist {
        id: String,
        name: String,
    },
}

impl Target {
    pub fn album(release: &Release) -> Self {
        Self::Album {
            id: release.id.clone(),
            name: release.name.clone(),
        }
    }

    pub fn artist(hit: &ArtistHit) -> Self {
        Self::Artist {
            id: hit.id.clone(),
            name: hit.name.clone(),
        }
    }

    pub fn playlist(playlist: &Playlist) -> Self {
        Self::Playlist {
            id: playlist.id.clone(),
            name: playlist.name.clone(),
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Track(track) => &track.name,
            Self::Album { name, .. } | Self::Artist { name, .. } | Self::Playlist { name, .. } => {
                name
            }
        }
    }

    /// The menu has «Play», «Play next» and «Play last».
    fn playable(&self) -> bool {
        matches!(self, Self::Track(_) | Self::Album { .. })
    }

    /// The link that «Share» copies. `None` if the item has no page in Spotify (a local file).
    fn link(&self) -> Option<String> {
        let (kind, id) = match self {
            Self::Track(track) => return track.web_link(),
            Self::Album { id, .. } => ("album", id),
            Self::Artist { id, .. } => ("artist", id),
            Self::Playlist { id, .. } => ("playlist", id),
        };
        (!id.is_empty()).then(|| web_link(kind, id))
    }
}

/// The command for `choice` on `target` that is the same in all views: all choices for an album,
/// and «Play next» and «Play last» for a song. `None` for the other choices, which each view does
/// in its own way.
pub fn command(choice: Choice, target: Target) -> Option<Command> {
    match (target, choice) {
        (Target::Album { id, name }, choice) => {
            let at = match choice {
                Choice::Play => QueueAt::Now,
                Choice::PlayNext => QueueAt::Next(0),
                Choice::PlayLast => QueueAt::End,
                Choice::Remove => return None,
            };
            Some(Command::QueueAlbum { id, name, at })
        }
        (Target::Track(track), Choice::PlayNext) => {
            Some(Command::EditQueue(QueueEdit::Insert { index: 0, track }))
        }
        (Target::Track(track), Choice::PlayLast) => Some(Command::AddToQueue { track }),
        (Target::Track(_), Choice::Play | Choice::Remove)
        | (Target::Artist { .. } | Target::Playlist { .. }, _) => None,
    }
}

#[derive(Default)]
pub struct ContextMenu {
    menu: Option<Opened>,
    /// It shows and the user can use it. While it fades out, `menu` is still there.
    open: bool,
}

struct Opened {
    /// It is different for each opening. Thus the menus of two views can fade at the same time.
    id: Id,
    target: Target,
    index: usize,
    pos: Pos2,
    since: f64,
    removable: bool,
}

/// True if a context menu was open in this frame or in the last frame. Then Esc closes the menu,
/// not the panel under it. When the view of a menu stops to draw it, it stops to count
/// immediately.
pub fn is_open(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<u64>(open_id()))
        .is_some_and(|frame| ctx.cumulative_frame_nr() <= frame + 1)
}

fn open_id() -> Id {
    Id::unique("context-menu-open")
}

impl ContextMenu {
    /// Opens the menu of `target`, the item at `index` of the list, at `pos`. `removable`: a song
    /// in a playlist of the user.
    pub fn open(
        &mut self,
        ctx: &Context,
        target: Target,
        index: usize,
        pos: Pos2,
        removable: bool,
    ) {
        let since = ctx.input(|i| i.time);
        let id = Id::unique("context-menu").with((since.to_bits(), index));
        anim::set_tween_value(ctx, id.with("shown"), 0.0);
        self.menu = Some(Opened {
            id,
            target,
            index,
            pos,
            since,
            removable,
        });
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// The menu is open for the item at `index`: its row stays lit.
    pub fn is_open_for(&self, index: usize) -> bool {
        self.open && self.menu.as_ref().is_some_and(|menu| menu.index == index)
    }

    /// Draws the menu, if it is open, and returns the choice, with the index and the item of the
    /// menu. A click outside or Esc closes it.
    pub fn show(&mut self, ctx: &Context, accent: Color32) -> Option<(Choice, usize, Target)> {
        let menu = self.menu.as_ref()?;
        let id = menu.id;
        let shown = anim::tween_bool(ctx, id.with("shown"), self.open, 0.16);
        if !self.open && shown <= 0.001 {
            self.menu = None;
            return None;
        }
        let interactive = self.open;
        let mut click = None;
        let area = egui::Area::new(id)
            .order(Order::Foreground)
            .fixed_pos(menu.pos + vec2(0.0, 4.0 - (1.0 - shown) * 8.0))
            .constrain(true)
            .show(ctx, |ui| {
                ui.set_opacity(shown);
                if !interactive {
                    ui.disable();
                }
                egui::Frame::new()
                    .corner_radius(theme::RADIUS_LARGE)
                    .shadow(ctx.global_style().visuals.popup_shadow)
                    .show(ui, |ui| {
                        backdrop::framed(ui, Margin::same(8), accent, |ui| {
                            click = menu.rows(ui, accent);
                        });
                    });
            });
        if !interactive {
            return None;
        }
        let frame = ctx.cumulative_frame_nr();
        ctx.data_mut(|d| d.insert_temp(open_id(), frame));
        if let Some(click) = click {
            let chosen = menu.respond(ctx, click);
            self.open = false;
            return chosen;
        }
        let clicked_outside = menu.clicked_outside(ctx, area.response.rect);
        if clicked_outside || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.open = false;
        }
        None
    }
}

enum MenuClick {
    Choice(Choice),
    /// Saves the song in «Liked Songs», or removes it.
    SetLiked(bool),
    Share,
}

impl Opened {
    /// The song of the menu, if it is a song that the user can like.
    fn likable_track(&self) -> Option<&Track> {
        match &self.target {
            Target::Track(track) => Some(track).filter(|track| liked::can_like(track)),
            Target::Album { .. } | Target::Artist { .. } | Target::Playlist { .. } => None,
        }
    }

    /// Draws the rows. Returns the row that the user clicked.
    fn rows(&self, ui: &mut Ui, accent: Color32) -> Option<MenuClick> {
        ui.set_width(MENU_WIDTH);
        ui.spacing_mut().item_spacing.y = 2.0;
        let ctx = ui.ctx().clone();
        let mut clicked = None;
        let mut row = |key: &str, label: &str, click: MenuClick, icon: MenuIcon| {
            let id = self.id.with(key);
            let paint = |painter: &Painter, center, color| icon.paint(painter, center, color);
            if menu_row(ui, MENU_WIDTH, id, label, None, false, accent, paint).clicked() {
                clicked = Some(click);
            }
        };
        if self.target.playable() {
            row(
                "play",
                "Play",
                MenuClick::Choice(Choice::Play),
                MenuIcon::Play,
            );
            row(
                "next",
                "Play next",
                MenuClick::Choice(Choice::PlayNext),
                MenuIcon::None,
            );
            row(
                "last",
                "Play last",
                MenuClick::Choice(Choice::PlayLast),
                MenuIcon::None,
            );
        }
        if let Some(track) = self.likable_track() {
            if liked::state(&ctx, &track.uri) == Some(true) {
                row(
                    "like",
                    "Unlike",
                    MenuClick::SetLiked(false),
                    MenuIcon::BrokenHeart,
                );
            } else {
                row("like", "Like", MenuClick::SetLiked(true), MenuIcon::Heart);
            }
        }
        if self.target.link().is_some() {
            row("share", "Share", MenuClick::Share, MenuIcon::Share);
        }
        if self.removable {
            let remove = MenuClick::Choice(Choice::Remove);
            row("remove", "Remove from playlist", remove, MenuIcon::None);
        }
        clicked
    }

    /// Does what the menu does itself. Returns the choices that the view must do.
    fn respond(&self, ctx: &Context, click: MenuClick) -> Option<(Choice, usize, Target)> {
        match click {
            MenuClick::Choice(choice) => return Some((choice, self.index, self.target.clone())),
            MenuClick::SetLiked(liked) => {
                if let Some(track) = self.likable_track() {
                    liked::toggle(ctx, track, liked);
                }
            }
            MenuClick::Share => {
                if let Some(link) = self.target.link() {
                    ctx.copy_text(link);
                    let message = format!("Copied the link to “{}”", self.target.name());
                    toasts::request(ctx, ToastKind::Success, message);
                }
            }
        }
        None
    }

    /// The click that opened the menu does not count.
    fn clicked_outside(&self, ctx: &Context, rect: Rect) -> bool {
        ctx.input(|i| {
            i.time > self.since
                && i.pointer.any_click()
                && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p))
        })
    }
}

enum MenuIcon {
    None,
    Play,
    Heart,
    BrokenHeart,
    Share,
}

impl MenuIcon {
    fn paint(&self, painter: &Painter, center: Pos2, color: Color32) {
        const SIZE: f32 = 16.0;
        match self {
            Self::None => {}
            Self::Play => icons::play_pause(painter, center, SIZE, 1.0, color),
            Self::Heart => icons::heart_split(painter, center, SIZE, 0.0, color, 0.0),
            Self::BrokenHeart => icons::heart_split(painter, center, SIZE, 0.0, color, 1.0),
            Self::Share => icons::share(painter, center, SIZE, color),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_without_an_id_has_no_link_to_share() {
        let album = Target::Album {
            id: String::new(),
            name: "Innuendo".into(),
        };
        assert_eq!(album.link(), None);
    }
}
