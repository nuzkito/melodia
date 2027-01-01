//! The search box, at the top of the middle column, and its results (artists, albums and songs)
//! under it. While the box has the focus, ↑/↓ and Enter select a result without the mouse.

use egui::{Color32, Id, Key, Modifiers, Pos2, Rect, Sense, Ui, UiBuilder, Vec2, pos2, vec2};

use super::album;
use super::anim::{self, lerp_color};
use super::artist::{self, CardStyle, card_row};
use super::context_menu::{self, Choice, ContextMenu, Target};
use super::dnd::{self, DragItem, DragOrigin};
use super::icons;
use super::recent_adds::RecentAdds;
use super::textures::TextureCache;
use super::theme;
use super::track_row::{ROW_HEIGHT, RowStyle, track_row};
use super::widgets::{self, custom_button_with_ring, single_line};
use crate::backend::Command;
use crate::model::{AlbumHit, ArtistHit, PlaybackSnapshot, SearchPage, Track};

const SEARCH_DEBOUNCE: f64 = 0.35;
pub const SEARCH_FIELD_ID: &str = "search";

/// One result of a search.
enum Hit {
    Artist(ArtistHit),
    Album(AlbumHit),
    Track(Track),
}

#[derive(Default)]
pub struct SearchView {
    query: String,
    edited_at: Option<f64>,
    /// The query of the request in progress (first page).
    pending_query: Option<String>,
    /// The query of the results that show.
    results_query: String,
    results: Vec<Hit>,
    /// The number of songs in `results`: the offset of the next page.
    track_count: usize,
    /// The (offset, arrival time) of each loaded page, for the entrance animation.
    pages: Vec<(usize, f64)>,
    has_more: bool,
    loading_more: bool,
    error: Option<String>,
    recent_adds: RecentAdds,
    focus_requested: bool,
    /// The result selected with ↑/↓ from the search box (which keeps the focus).
    highlighted: Option<usize>,
    /// The highlight moved: scroll its row into view.
    scroll_to_highlighted: bool,
    menu: ContextMenu,
}

pub struct SearchData<'a> {
    pub playback: &'a PlaybackSnapshot,
    pub accent: Color32,
}

/// What all the rows of one frame share.
struct ListFrame<'a> {
    data: &'a SearchData<'a>,
    equalizer_motion: f32,
    time: f64,
}

/// The place and the look of the row of the result at `index`.
struct RowPlace {
    index: usize,
    rect: Rect,
    alpha: f32,
    highlighted: bool,
}

impl RowPlace {
    fn id(&self) -> Id {
        Id::unique(("result-row", self.index))
    }
}

/// What the user did in a row, apart from a click that opens an item and a drag.
#[derive(Default)]
struct RowOutcome {
    play: bool,
    add: bool,
    menu_at: Option<Pos2>,
}

impl RowOutcome {
    fn menu(menu_at: Option<Pos2>) -> Self {
        Self {
            menu_at,
            ..Self::default()
        }
    }
}

impl SearchView {
    pub fn focus(&mut self) {
        self.focus_requested = true;
    }

    /// Empties the search box, which closes the results.
    pub fn clear(&mut self) {
        self.query.clear();
        self.edited_at = None;
        self.highlighted = None;
    }

    /// The text in the search box.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Puts `query` back in the search box (to go back to an earlier search) and searches for it
    /// immediately, if its results do not show already.
    pub fn restore(&mut self, query: String, actions: &mut Vec<Command>) {
        self.query = query;
        self.highlighted = None;
        let trimmed = self.query.trim();
        if self.shows_results_of(trimmed) {
            self.edited_at = None;
        } else if !trimmed.is_empty() {
            self.start_search(actions);
        }
    }

    /// The results panel shows while there is something to search for.
    pub fn is_open(&self) -> bool {
        !self.query.trim().is_empty()
    }

    pub fn on_results(&mut self, page: SearchPage, time: f64) {
        let first_page = page.offset == 0;
        if first_page && self.pending_query.as_ref() == Some(&page.query) {
            self.pending_query = None;
            self.start_results_of(&page.query);
            self.menu.close();
        } else if first_page
            || page.query != self.results_query
            || page.offset as usize != self.track_count
        {
            return; // stale response
        }
        self.pages.push((self.results.len(), time));
        self.has_more = page.has_more();
        self.track_count += page.tracks.len();
        // The first page mixes all three types, sorted by relevance. The next pages are songs, in
        // the order that Spotify returns them.
        let order = page.relevance_order();
        let mut hits: Vec<Option<Hit>> = page
            .artists
            .into_iter()
            .map(Hit::Artist)
            .chain(page.albums.into_iter().map(Hit::Album))
            .chain(page.tracks.into_iter().map(Hit::Track))
            .map(Some)
            .collect();
        let hits: Vec<Hit> = order.into_iter().filter_map(|i| hits[i].take()).collect();
        self.results.extend(hits);
        self.loading_more = false;
        self.error = None;
    }

    fn start_results_of(&mut self, query: &str) {
        query.clone_into(&mut self.results_query);
        self.results.clear();
        self.track_count = 0;
        self.pages.clear();
        self.highlighted = None;
    }

    pub fn on_search_failed(&mut self, query: &str, offset: u32, message: String) {
        if offset == 0 && self.pending_query.as_deref() == Some(query) {
            self.pending_query = None;
            self.start_results_of(query);
            self.has_more = false;
            self.error = Some(message);
        } else if query == self.results_query {
            self.loading_more = false;
        }
    }

    /// The search box. When the user types, it searches after a short pause.
    pub fn field(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        accent: Color32,
        actions: &mut Vec<Command>,
        time: f64,
    ) {
        self.recent_adds.forget_old(time);
        let id = Id::unique(SEARCH_FIELD_ID);
        if std::mem::take(&mut self.focus_requested) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        if ui.memory(|m| m.has_focus(id)) {
            self.keyboard(ui, actions);
        }
        let response = widgets::text_field(
            ui,
            rect,
            id,
            "Search",
            &mut self.query,
            "What do you want to listen to?",
            widgets::FieldStyle::Search,
            accent,
        );
        if response.changed() {
            self.edited_at = Some(time);
            self.highlighted = None;
        }
        if response.lost_focus() {
            self.highlighted = None;
        }
        let submitted = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        // Esc closes a context menu first.
        let escaped = response.has_focus()
            && !context_menu::is_open(ui.ctx())
            && ui.input(|i| i.key_pressed(Key::Escape));

        let clear_clicked = clear_button(ui, rect, id, !self.query.is_empty());
        if escaped || clear_clicked {
            self.query.clear();
            self.edited_at = None;
        }
        if escaped {
            response.surrender_focus();
        }
        self.search_when_ready(ui.ctx(), submitted, time, actions);
    }

    /// Searches for the text when the user submits it or stops typing.
    fn search_when_ready(
        &mut self,
        ctx: &egui::Context,
        submitted: bool,
        time: f64,
        actions: &mut Vec<Command>,
    ) {
        let query = self.query.trim();
        if query.is_empty() {
            return;
        }
        let in_progress = self.pending_query.as_deref() == Some(query);
        if in_progress || self.shows_results_of(query) {
            self.edited_at = None;
            return;
        }
        if submitted {
            self.start_search(actions);
        } else if let Some(edited_at) = self.edited_at {
            let remaining = SEARCH_DEBOUNCE - (time - edited_at);
            if remaining <= 0.0 {
                self.start_search(actions);
            } else {
                ctx.request_repaint_after_secs(remaining as f32);
            }
        }
    }

    fn shows_results_of(&self, query: &str) -> bool {
        self.pending_query.is_none() && self.results_query == query && self.error.is_none()
    }

    /// ↑/↓ and Enter while the search box has the focus. The box consumes them before the text
    /// field sees them: ↑/↓ would move its cursor, and Enter would remove its focus.
    fn keyboard(&mut self, ui: &Ui, actions: &mut Vec<Command>) {
        if !self.is_open() || self.results.is_empty() {
            return;
        }
        let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let last = self.results.len() - 1;
        if pressed(Key::ArrowDown) {
            let next = self.highlighted.map_or(0, |i| (i + 1).min(last));
            self.highlighted = Some(next);
            self.scroll_to_highlighted = true;
            // At the end, the next page loads, as with «Show more results».
            if next == last && self.has_more && !self.loading_more {
                self.load_more(actions);
            }
        }
        if pressed(Key::ArrowUp) {
            // Up from the first result goes back to the text.
            self.highlighted = self.highlighted.and_then(|i| i.checked_sub(1));
            self.scroll_to_highlighted = self.highlighted.is_some();
        }
        if let Some(index) = self.highlighted
            && pressed(Key::Enter)
        {
            self.choose(index, ui.ctx(), actions);
        }
    }

    /// The action of Enter on the result `index`: it plays a song, or opens an artist or an album.
    fn choose(&self, index: usize, ctx: &egui::Context, actions: &mut Vec<Command>) {
        match &self.results[index] {
            Hit::Track(_) => actions.extend(self.play(index)),
            Hit::Album(hit) => album::request(ctx, &hit.release.id, &hit.release.name),
            Hit::Artist(hit) => artist::request(ctx, &hit.id, &hit.name),
        }
    }

    fn play(&self, index: usize) -> Option<Command> {
        match &self.results[index] {
            Hit::Track(track) => Some(Command::PlayTrack {
                track: track.clone(),
            }),
            Hit::Album(_) | Hit::Artist(_) => None,
        }
    }

    fn load_more(&mut self, actions: &mut Vec<Command>) {
        self.loading_more = true;
        actions.push(Command::Search {
            query: self.results_query.clone(),
            offset: self.track_count as u32,
        });
    }

    fn start_search(&mut self, actions: &mut Vec<Command>) {
        let query = self.query.trim().to_owned();
        self.pending_query = Some(query.clone());
        self.edited_at = None;
        self.error = None;
        actions.push(Command::Search { query, offset: 0 });
    }

    /// The results in `rect`, as a list similar to the queue: a title row and the tracks under it,
    /// faded and slid in by `open` (0..1).
    pub fn results(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        open: f32,
        data: &SearchData<'_>,
        textures: &mut TextureCache,
        actions: &mut Vec<Command>,
    ) {
        if !self.is_open() {
            self.menu.close();
        }
        if open <= 0.001 {
            return;
        }
        let rect = rect.translate(vec2(0.0, -8.0 * (1.0 - open)));
        let mut panel_ui = ui.new_child(
            UiBuilder::new()
                .id_salt("search-results")
                .max_rect(rect.expand2(vec2(8.0, 0.0))),
        );
        panel_ui.multiply_opacity(open);
        let no_title_row = Rect::from_min_size(rect.min, Vec2::ZERO);
        let list = widgets::list_rows(rect, no_title_row);
        let mut list_ui =
            panel_ui.new_child(UiBuilder::new().id_salt("results-list").max_rect(list));
        list_ui.set_clip_rect(list.intersect(panel_ui.clip_rect()));
        self.list(&mut list_ui, data, textures, actions);
        let time = ui.input(|i| i.time);
        if let Some((choice, _, target)) = self.menu.show(ui.ctx(), data.accent) {
            if let (Target::Track(track), Choice::PlayLast) = (&target, choice) {
                self.recent_adds.insert(&track.uri, time);
            }
            match (target, choice) {
                (Target::Track(track), Choice::Play) => {
                    actions.push(Command::PlayTrack { track });
                }
                (target, choice) => actions.extend(context_menu::command(choice, target)),
            }
        }
    }

    fn list(
        &mut self,
        ui: &mut Ui,
        data: &SearchData<'_>,
        textures: &mut TextureCache,
        actions: &mut Vec<Command>,
    ) {
        let ctx = ui.ctx().clone();
        let searching = self.pending_query.is_some() || self.edited_at.is_some();
        if self.results.is_empty() {
            self.show_no_results(ui, searching);
            return;
        }
        let frame = ListFrame {
            data,
            equalizer_motion: anim::tween_bool(
                &ctx,
                Id::unique("results-playing"),
                data.playback.is_playing,
                0.4,
            ),
            time: ctx.input(|i| i.time),
        };
        let scrolled = egui::ScrollArea::vertical()
            .id_salt(("results-scroll", self.results_query.as_str()))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let footer_height = if self.has_more || self.loading_more {
                    72.0
                } else {
                    8.0
                };
                let rows_height = self.results.len() as f32 * ROW_HEIGHT;
                let size = vec2(ui.available_width(), rows_height + footer_height);
                let (area, _) = ui.allocate_exact_size(size, Sense::hover());
                let old_results_dim =
                    anim::tween_bool(&ctx, Id::unique("results-dim"), searching, 0.2);
                let opacity = 1.0 - 0.5 * old_results_dim;
                self.rows(ui, area, opacity, &frame, textures, actions);
                let footer = area.with_min_y(area.bottom() - footer_height);
                self.footer(ui, footer, frame.time, actions);
            });
        widgets::scroll_hints(ui, &scrolled, (0.0, 0.0));
    }

    fn show_no_results(&self, ui: &mut Ui, searching: bool) {
        let rect = ui.max_rect();
        if searching {
            let time = ui.input(|i| i.time);
            widgets::skeleton_rows(ui, rect, time, 8);
        } else if let Some(error) = &self.error {
            widgets::empty_state(
                ui,
                rect,
                Id::unique("results-error"),
                "Search failed",
                error,
                1.0,
                |p, c, color| icons::close(p, c, 20.0, color),
            );
        } else {
            let subtitle = format!("Nothing found for “{}”.", self.results_query);
            widgets::empty_state(
                ui,
                rect,
                Id::unique("results-empty"),
                "No results",
                &subtitle,
                1.0,
                |p, c, color| icons::search(p, c, 24.0, color),
            );
        }
    }

    fn rows(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        opacity: f32,
        frame: &ListFrame<'_>,
        textures: &mut TextureCache,
        actions: &mut Vec<Command>,
    ) {
        let ctx = ui.ctx().clone();
        let mut menu_at = None;
        for index in 0..self.results.len() {
            let appear = self.row_appear(&ctx, index);
            let rect = widgets::appearing_row_rect(area, index as f32 * ROW_HEIGHT, appear);
            let highlighted = self.highlighted == Some(index);
            if highlighted && std::mem::take(&mut self.scroll_to_highlighted) {
                ui.scroll_to_rect(rect, None);
            }
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let place = RowPlace {
                index,
                rect,
                alpha: appear * opacity,
                highlighted,
            };
            let row = self.row(ui, &place, frame, textures);
            if row.play {
                actions.extend(self.play(index));
            }
            if row.add
                && let Hit::Track(track) = &self.results[index]
            {
                self.recent_adds.insert(&track.uri, frame.time);
                actions.push(Command::AddToQueue {
                    track: track.clone(),
                });
            }
            if let Some(pos) = row.menu_at {
                menu_at = Some((index, pos));
            }
        }
        if let Some((index, pos)) = menu_at {
            let target = match &self.results[index] {
                Hit::Track(track) => Target::Track(track.clone()),
                Hit::Album(hit) => Target::album(&hit.release),
                Hit::Artist(hit) => Target::artist(hit),
            };
            self.menu.open(&ctx, target, index, pos, false);
        }
    }

    /// The rows of each page appear one after the other when the page arrives.
    fn row_appear(&self, ctx: &egui::Context, index: usize) -> f32 {
        let (page_start, arrived_at) = self
            .pages
            .iter()
            .rev()
            .find(|(start, _)| *start <= index)
            .copied()
            .unwrap_or((0, f64::NEG_INFINITY));
        let elapsed = anim::elapsed_since(ctx, arrived_at);
        anim::keep_list_appearing(ctx, elapsed);
        anim::list_row_appear(elapsed, index - page_start)
    }

    fn row(
        &self,
        ui: &mut Ui,
        place: &RowPlace,
        frame: &ListFrame<'_>,
        textures: &mut TextureCache,
    ) -> RowOutcome {
        match &self.results[place.index] {
            Hit::Track(track) => self.track_row(ui, place, track, frame, textures),
            Hit::Album(hit) => self.album_row(ui, place, hit, frame, textures),
            Hit::Artist(hit) => self.artist_row(ui, place, hit, frame, textures),
        }
    }

    fn track_row(
        &self,
        ui: &mut Ui,
        place: &RowPlace,
        track: &Track,
        frame: &ListFrame<'_>,
        textures: &mut TextureCache,
    ) -> RowOutcome {
        let cover = textures.thumbnail(track.cover_small.as_deref(), frame.time);
        let style = RowStyle {
            alpha: place.alpha,
            current: frame.data.playback.track_uri() == Some(track.uri.as_str()),
            equalizer_motion: frame.equalizer_motion,
            added: self.recent_adds.seconds_since(ui.ctx(), &track.uri),
            highlighted: place.highlighted,
            menu_open: self.menu.is_open_for(place.index),
            ..RowStyle::addable(frame.data.accent, frame.time)
        };
        let row = track_row(ui, place.rect, place.id(), track, cover.as_ref(), style);
        if let Some(pointer) = row.drag_from {
            let item = DragItem::Track(track.clone());
            dnd::start(ui.ctx(), item, DragOrigin::Search, place.rect, pointer);
        }
        RowOutcome {
            play: row.play,
            add: row.add,
            menu_at: row.menu_at,
        }
    }

    fn album_row(
        &self,
        ui: &mut Ui,
        place: &RowPlace,
        hit: &AlbumHit,
        frame: &ListFrame<'_>,
        textures: &mut TextureCache,
    ) -> RowOutcome {
        let release = &hit.release;
        let cover = textures.thumbnail(release.cover.as_deref(), frame.time);
        let row = card_row(
            ui,
            place.rect,
            place.id(),
            &release.name,
            &hit.subtitle(),
            cover.as_ref(),
            self.card_style(place, true),
        );
        if row.clicked {
            album::request(ui.ctx(), &release.id, &release.name);
        }
        if let Some(pointer) = row.drag_from {
            let item = DragItem::Release(release.clone());
            dnd::start(ui.ctx(), item, DragOrigin::Search, place.rect, pointer);
        }
        RowOutcome::menu(row.menu_at)
    }

    fn artist_row(
        &self,
        ui: &mut Ui,
        place: &RowPlace,
        hit: &ArtistHit,
        frame: &ListFrame<'_>,
        textures: &mut TextureCache,
    ) -> RowOutcome {
        let cover = textures.thumbnail(hit.cover.as_deref(), frame.time);
        let row = card_row(
            ui,
            place.rect,
            place.id(),
            &hit.name,
            "Artist",
            cover.as_ref(),
            self.card_style(place, false),
        );
        if row.clicked {
            artist::request(ui.ctx(), &hit.id, &hit.name);
        }
        RowOutcome::menu(row.menu_at)
    }

    fn card_style(&self, place: &RowPlace, draggable: bool) -> CardStyle {
        CardStyle {
            alpha: place.alpha,
            highlighted: place.highlighted,
            draggable,
            menu_open: self.menu.is_open_for(place.index),
        }
    }

    /// Under the last row: a button that loads more results, or the progress of that load.
    fn footer(&mut self, ui: &mut Ui, rect: Rect, time: f64, actions: &mut Vec<Command>) {
        if self.loading_more {
            icons::loading_dots(ui.painter(), rect.center(), 10.0, time, theme::TEXT_DIM);
            anim::request_frame(ui.ctx());
        } else if self.has_more && show_more_button(ui, rect.center()) {
            self.load_more(actions);
        }
    }
}

/// The ✕ at the right end of the search box `field`, which grows in when it is `shown`. Returns
/// true if the user clicked it.
fn clear_button(ui: &mut Ui, field: Rect, id: Id, shown: bool) -> bool {
    let visibility = anim::tween_bool(ui.ctx(), id.with("clear"), shown, 0.15);
    if visibility <= 0.01 {
        return false;
    }
    let clear = widgets::icon_button(
        ui,
        pos2(field.right() - 22.0, field.center().y),
        28.0,
        id.with("clear-button"),
        "Clear search",
        true,
        |painter, center, color| {
            let size = 12.0 * (0.6 + 0.4 * visibility);
            icons::close(painter, center, size, color.gamma_multiply(visibility));
        },
    );
    clear.clicked()
}

fn show_more_button(ui: &mut Ui, center: Pos2) -> bool {
    const LABEL: &str = "Show more results";
    let button = Rect::from_center_size(center, vec2(200.0, 38.0));
    let response = custom_button_with_ring(
        ui,
        button,
        Id::unique("load-more"),
        LABEL,
        true,
        button.height() / 2.0,
        |painter, rect, hover, press| {
            let pill = rect.shrink(press * 2.0);
            painter.rect_filled(
                pill,
                pill.height() / 2.0,
                Color32::from_white_alpha((10.0 + 14.0 * hover) as u8),
            );
            let color = lerp_color(theme::TEXT_DIM, theme::TEXT, hover);
            let font = theme::regular(theme::FONT_BODY);
            let galley = single_line(painter, LABEL, font, color, pill.width());
            painter.galley(pill.center() - galley.size() / 2.0, galley, color);
        },
    );
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(name: &str) -> Track {
        crate::test_data::track(&name.replace(' ', ""), name)
    }

    fn page(offset: u32, names: &[&str], total: u32) -> SearchPage {
        SearchPage {
            query: "queen".into(),
            offset,
            tracks: names.iter().map(|name| track(name)).collect(),
            albums: vec![],
            artists: vec![],
            total,
        }
    }

    /// A view with the first page of results for "queen".
    fn searched(names: &[&str], total: u32) -> SearchView {
        let mut view = SearchView::default();
        view.restore("queen".into(), &mut Vec::new());
        view.on_results(page(0, names, total), 1.0);
        view
    }

    fn names(view: &SearchView) -> Vec<&str> {
        view.results
            .iter()
            .filter_map(|hit| match hit {
                Hit::Track(track) => Some(track.name.as_str()),
                Hit::Album(_) | Hit::Artist(_) => None,
            })
            .collect()
    }

    #[test]
    fn the_next_page_adds_its_songs_and_a_page_at_a_different_offset_is_ignored() {
        let mut view = searched(&["Bohemian Rhapsody"], 2);
        view.load_more(&mut Vec::new());
        view.on_results(page(5, &["Innuendo"], 2), 2.0);
        assert_eq!(names(&view), ["Bohemian Rhapsody"]);
        view.on_results(page(1, &["Love of My Life"], 2), 3.0);
        assert_eq!(names(&view), ["Bohemian Rhapsody", "Love of My Life"]);
        assert!(!view.has_more);
        assert!(!view.loading_more);
    }

    #[test]
    fn a_failed_search_shows_its_error_and_a_failed_next_page_does_not() {
        let mut view = SearchView::default();
        view.restore("queen".into(), &mut Vec::new());
        view.on_search_failed("queen", 0, "no connection".into());
        assert_eq!(view.error.as_deref(), Some("no connection"));

        let mut view = searched(&["Bohemian Rhapsody"], 2);
        view.load_more(&mut Vec::new());
        view.on_search_failed("queen", 1, "no connection".into());
        assert_eq!(view.error, None);
        assert!(!view.loading_more);
        assert_eq!(names(&view), ["Bohemian Rhapsody"]);
    }
}
