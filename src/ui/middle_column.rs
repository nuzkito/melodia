//! Middle column: the search box, and under it one panel: the search results, the tracks of a
//! playlist, an album or an artist. If no panel is open, the column shows a short guide. «Back»
//! and «Forward» go through the panels that showed.

use egui::{Color32, Context, Id, Rect, Ui, pos2, vec2};

use super::album::{self, AlbumData, AlbumView};
use super::anim::{self, ease_in_out_cubic};
use super::artist::{self, ArtistView};
use super::guide;
use super::icons;
use super::navigation::{History, Place};
use super::playlist_tracks::{PlaylistTracksData, PlaylistTracksView};
use super::playlists;
use super::search::{SearchData, SearchView};
use super::textures::TextureCache;
use super::widgets;
use crate::backend::Command;
use crate::model::{PlaybackSnapshot, Playlist};

const SEARCH_HEIGHT: f32 = 44.0;
/// «Back» and «Forward», left of the search box.
const NAV_BUTTON: f32 = 32.0;
const NAV_GAP: f32 = 4.0;

#[derive(Default)]
pub struct MiddleColumn {
    pub search: SearchView,
    pub playlist_tracks: PlaylistTracksView,
    pub album: AlbumView,
    pub artist: ArtistView,
    /// The playlists, albums, artists and searches that the column showed.
    history: History,
}

/// The panels that alternate under the search box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Panel {
    Search,
    Playlist,
    Album,
    Artist,
}

impl Panel {
    const ALL: [Self; 4] = [Self::Search, Self::Playlist, Self::Album, Self::Artist];

    /// The id of its animation.
    fn id(self) -> Id {
        Id::unique(match self {
            Self::Search => "search-open",
            Self::Playlist => "playlist-open",
            Self::Album => "album-open",
            Self::Artist => "artist-open",
        })
    }

    /// How much it shows (0..1).
    fn opacity(self, ctx: &Context, is_open: bool) -> f32 {
        let target = if is_open { 1.0 } else { 0.0 };
        anim::tween_with(ctx, self.id(), target, 0.32, ease_in_out_cubic)
    }
}

pub struct MiddleData<'a> {
    pub playback: &'a PlaybackSnapshot,
    pub playlists: &'a [Playlist],
    pub accent: Color32,
}

impl MiddleColumn {
    fn is_open(&self, panel: Panel) -> bool {
        match panel {
            Panel::Search => self.search.is_open(),
            Panel::Playlist => self.playlist_tracks.is_open(),
            Panel::Album => self.album.is_open(),
            Panel::Artist => self.artist.is_open(),
        }
    }

    /// Closes all the panels, but not `keep`.
    fn close_panels(&mut self, keep: Option<Panel>) {
        for panel in Panel::ALL.into_iter().filter(|panel| keep != Some(*panel)) {
            match panel {
                Panel::Search => self.search.clear(),
                Panel::Playlist => self.playlist_tracks.close(),
                Panel::Album => self.album.close(),
                Panel::Artist => self.artist.close(),
            }
        }
    }

    /// Shows the tracks of `playlist`, or hides them if they already show.
    pub fn toggle_playlist(&mut self, playlist: Playlist, time: f64, actions: &mut Vec<Command>) {
        self.close_panels(Some(Panel::Playlist));
        self.playlist_tracks.toggle(playlist, time, actions);
    }

    fn open_album(&mut self, id: String, name: String, time: f64, actions: &mut Vec<Command>) {
        self.close_panels(Some(Panel::Album));
        self.album.open(id, name, time, actions);
    }

    fn open_artist(&mut self, id: String, name: String, time: f64, actions: &mut Vec<Command>) {
        self.close_panels(Some(Panel::Artist));
        self.artist.open(id, name, time, actions);
    }

    /// Opens the album or artist that the user clicked under a track, in any column.
    pub fn open_requested(&mut self, ctx: &Context, time: f64, actions: &mut Vec<Command>) {
        if let Some((id, name)) = album::take_request(ctx) {
            self.open_album(id, name, time, actions);
        }
        if let Some((id, name)) = artist::take_request(ctx) {
            self.open_artist(id, name, time, actions);
        }
    }

    /// Goes back (or forward) to the panel that showed before. It skips playlists that are not in
    /// `playlists`: they are gone.
    pub fn navigate(
        &mut self,
        forward: bool,
        playlists: &[Playlist],
        time: f64,
        actions: &mut Vec<Command>,
    ) {
        let available = |place: &Place| match place {
            Place::Playlist(id) => playlists.iter().any(|p| &p.id == id),
            Place::Home | Place::Search(_) | Place::Album { .. } | Place::Artist { .. } => true,
        };
        let Some(place) = self.history.go(forward, available) else {
            return;
        };
        match place {
            Place::Home => self.close_panels(None),
            Place::Playlist(id) => {
                if let Some(playlist) = playlists.iter().find(|p| p.id == id) {
                    self.close_panels(Some(Panel::Playlist));
                    self.playlist_tracks.open(playlist.clone(), time, actions);
                }
            }
            Place::Album { id, name } => self.open_album(id, name, time, actions),
            Place::Artist { id, name } => self.open_artist(id, name, time, actions),
            Place::Search(query) => {
                self.search.restore(query, actions);
                self.close_panels(Some(Panel::Search));
            }
        }
    }

    /// The contents of the column, for the history.
    fn place(&self) -> Place {
        if self.search.is_open() {
            Place::Search(self.search.query().to_owned())
        } else if let Some(id) = self.playlist_tracks.open_id() {
            Place::Playlist(id.to_owned())
        } else if let Some((id, name)) = self.album.open_id() {
            Place::Album {
                id: id.to_owned(),
                name: name.to_owned(),
            }
        } else if let Some((id, name)) = self.artist.open_id() {
            Place::Artist {
                id: id.to_owned(),
                name: name.to_owned(),
            }
        } else {
            Place::Home
        }
    }

    /// Draws the column. Returns true if a dragged track is over the open playlist, which accepts
    /// it.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        data: &MiddleData<'_>,
        textures: &mut TextureCache,
        actions: &mut Vec<Command>,
    ) -> bool {
        let time = ui.ctx().input(|i| i.time);
        // The search row has the same center as the «New playlist» button of the playlists.
        let nav_width = 2.0 * NAV_BUTTON + NAV_GAP + 8.0;
        let search_rect = Rect::from_min_size(
            rect.min + vec2(nav_width, playlists::HEADER_CENTER_Y - SEARCH_HEIGHT / 2.0),
            vec2(rect.width() - nav_width, SEARCH_HEIGHT),
        );
        let panel_rect = Rect::from_min_max(
            pos2(rect.left(), rect.top() + SEARCH_HEIGHT + 12.0),
            rect.max,
        );
        let center_y = search_rect.center().y;
        self.navigation_buttons(ui, rect.left(), center_y, data.playlists, actions);
        self.search
            .field(ui, search_rect, data.accent, actions, time);
        if self.search.is_open() {
            self.close_panels(Some(Panel::Search));
        }
        self.history.visit(self.place());

        let mut panels = Panel::ALL.map(|panel| {
            let is_open = self.is_open(panel);
            (panel, is_open, panel.opacity(ui.ctx(), is_open))
        });
        // If no panel shows, the column shows a short guide. The panels add up (not `max`). Thus,
        // while one panel replaces a different panel, the guide does not show through the dip in
        // the middle of the cross-fade.
        let opacity: f32 = panels.iter().map(|(_, _, opacity)| opacity).sum();
        guide::show(ui, panel_rect, 1.0 - opacity.min(1.0));
        // The panel that opens goes above the panels that close.
        panels.sort_by_key(|(_, is_open, _)| *is_open);
        let mut over = false;
        for (panel, _, opacity) in panels {
            over |= self.panel(ui, panel_rect, (panel, opacity), data, textures, actions);
        }
        over
    }

    /// «Back» and «Forward», with their center on `y`, from `left`.
    fn navigation_buttons(
        &mut self,
        ui: &mut Ui,
        left: f32,
        y: f32,
        playlists: &[Playlist],
        actions: &mut Vec<Command>,
    ) {
        let time = ui.ctx().input(|i| i.time);
        for (i, forward) in [false, true].into_iter().enumerate() {
            let (label, enabled) = if forward {
                ("Forward", self.history.can_go_forward())
            } else {
                ("Back", self.history.can_go_back())
            };
            let x = left + NAV_BUTTON / 2.0 + i as f32 * (NAV_BUTTON + NAV_GAP);
            let response = widgets::icon_button(
                ui,
                pos2(x, y),
                NAV_BUTTON,
                Id::unique(("navigation", forward)),
                label,
                enabled,
                |painter, center, color| icons::chevron(painter, center, 16.0, forward, color),
            );
            if response.clicked() {
                self.navigate(forward, playlists, time, actions);
            }
        }
    }

    /// Draws one panel. Returns true if a dragged track is over it, and it accepts the track.
    fn panel(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        (panel, opacity): (Panel, f32),
        data: &MiddleData<'_>,
        textures: &mut TextureCache,
        actions: &mut Vec<Command>,
    ) -> bool {
        let &MiddleData {
            playback, accent, ..
        } = data;
        match panel {
            Panel::Search => {
                let data = SearchData { playback, accent };
                self.search
                    .results(ui, rect, opacity, &data, textures, actions);
            }
            Panel::Playlist => {
                let data = PlaylistTracksData { playback, accent };
                return self
                    .playlist_tracks
                    .show(ui, rect, opacity, &data, textures, actions);
            }
            Panel::Album => {
                let data = AlbumData { playback, accent };
                self.album.show(ui, rect, opacity, &data, textures, actions);
            }
            Panel::Artist => {
                self.artist
                    .show(ui, rect, opacity, accent, textures, actions);
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_data::playlist;

    fn open(column: &MiddleColumn) -> Vec<Panel> {
        Panel::ALL
            .into_iter()
            .filter(|panel| column.is_open(*panel))
            .collect()
    }

    fn click_playlist(column: &mut MiddleColumn, playlist: &Playlist) {
        column.toggle_playlist(playlist.clone(), 0.0, &mut Vec::new());
        column.history.visit(column.place());
    }

    fn click_album(column: &mut MiddleColumn) {
        column.open_album("works".into(), "The Works".into(), 0.0, &mut Vec::new());
        column.history.visit(column.place());
    }

    #[test]
    fn a_panel_replaces_the_panel_that_shows() {
        let mut column = MiddleColumn::default();
        let running = playlist("running", "Running");
        click_playlist(&mut column, &running);
        assert_eq!(open(&column), [Panel::Playlist]);
        click_album(&mut column);
        assert_eq!(open(&column), [Panel::Album]);
        column.open_artist("queen".into(), "Queen".into(), 0.0, &mut Vec::new());
        assert_eq!(open(&column), [Panel::Artist]);
        click_playlist(&mut column, &running);
        assert_eq!(open(&column), [Panel::Playlist]);
    }

    #[test]
    fn a_second_click_on_a_playlist_hides_it() {
        let mut column = MiddleColumn::default();
        let running = playlist("running", "Running");
        click_playlist(&mut column, &running);
        click_playlist(&mut column, &running);
        assert_eq!(column.place(), Place::Home);
    }

    #[test]
    fn back_skips_a_playlist_that_is_gone() {
        let mut column = MiddleColumn::default();
        let running = playlist("running", "Running");
        click_playlist(&mut column, &running);
        click_album(&mut column);
        let gone = &mut Vec::new();
        column.navigate(false, &[], 0.0, gone);
        assert_eq!(column.place(), Place::Home);
        assert_eq!(gone.len(), 0);
    }

    #[test]
    fn back_opens_the_playlist_again() {
        let mut column = MiddleColumn::default();
        let running = playlist("running", "Running");
        click_playlist(&mut column, &running);
        click_album(&mut column);
        column.navigate(false, &[running], 0.0, &mut Vec::new());
        assert_eq!(column.place(), Place::Playlist("running".into()));
    }
}
