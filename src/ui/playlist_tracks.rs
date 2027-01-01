//! The tracks of the playlist that the user clicked in the sidebar, in the middle column. A drag
//! changes their order or adds tracks from other areas. The ✕ removes them. A double click on the
//! name changes the name of the playlist.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{
    Color32, Context, CursorIcon, Id, OpenUrl, Pos2, Rect, Sense, Ui, UiBuilder, pos2, vec2,
};

use super::anim;
use super::context_menu::{self, Choice, ContextMenu, Target};
use super::detail;
use super::dnd::{self, DragItem, DragOrigin, Dragged};
use super::icons;
use super::name_field::{self, NameEdit};
use super::queue_keys::QueueKeys;
use super::recent_adds::RecentAdds;
use super::textures::TextureCache;
use super::theme;
use super::track_row::{ROW_HEIGHT, RowActions, RowStyle, track_row};
use super::widgets::{self, LIST_TITLE_HEIGHT};
use crate::backend::{Command, PLAYLIST_NOT_READABLE};
use crate::model::{PlaybackSnapshot, Playlist, PlaylistEdit, Track, find_near};
use crate::util::format_long_duration;

#[derive(Default)]
pub struct PlaylistTracksView {
    open: Option<OpenPlaylist>,
    /// The playlist that just closed, shown while the panel fades out.
    closing: Option<OpenPlaylist>,
    /// The tracks of the playlists that the user opened before (id → tracks). When the user opens
    /// one again, they show immediately while they load again.
    cache: HashMap<String, Vec<Track>>,
    recent_adds: RecentAdds,
}

struct OpenPlaylist {
    playlist: Playlist,
    tracks: Option<Vec<Track>>,
    loading: bool,
    error: Option<String>,
    arrived_at: f64,
    /// A key for each track, for the animations of its row (a track can be in the playlist more
    /// than one time).
    keys: QueueKeys,
    slot_was_shown: bool,
    /// The new name that the user types, while the user edits the name.
    renaming: Option<String>,
    rename_needs_focus: bool,
    menu: ContextMenu,
}

/// A row of the list: a track (its index) or the slot for the dragged track.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Entry {
    Track(usize),
    Slot,
}

/// A dragged track that the open playlist accepts.
struct Dragging {
    dragged: Arc<Dragged>,
    pointer: Pos2,
    /// The user moves the track at this index of this list. `None` for a track from a different
    /// area, which the drop adds.
    from: Option<usize>,
}

pub struct PlaylistTracksData<'a> {
    pub playback: &'a PlaybackSnapshot,
    pub accent: Color32,
}

impl PlaylistTracksView {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The playlist that shows, if there is one.
    pub fn open_id(&self) -> Option<&str> {
        self.open.as_ref().map(|open| open.playlist.id.as_str())
    }

    /// Shows the tracks of `playlist`, or hides them if they already show.
    pub fn toggle(&mut self, playlist: Playlist, time: f64, actions: &mut Vec<Command>) {
        if self.open_id() == Some(playlist.id.as_str()) {
            self.close();
        } else {
            self.open(playlist, time, actions);
        }
    }

    /// Shows the tracks of `playlist`, and loads them again.
    pub fn open(&mut self, playlist: Playlist, time: f64, actions: &mut Vec<Command>) {
        let tracks = self.cache.get(&playlist.id).cloned();
        let error = (!playlist.editable).then(|| PLAYLIST_NOT_READABLE.to_owned());
        let loading = playlist.editable;
        if loading {
            actions.push(Command::LoadPlaylistTracks {
                playlist: playlist.clone(),
            });
        }
        self.closing = None;
        self.open = Some(OpenPlaylist {
            playlist,
            tracks,
            loading,
            error,
            arrived_at: time,
            keys: QueueKeys::default(),
            slot_was_shown: false,
            renaming: None,
            rename_needs_focus: false,
            menu: ContextMenu::default(),
        });
    }

    pub fn close(&mut self) {
        if let Some(open) = self.open.take() {
            self.closing = Some(open);
        }
    }

    /// True if `playlist` has the track `uri`, from the tracks read when it opened. `None` if
    /// they are not known, or only partly known.
    pub fn has(&self, playlist: &Playlist, uri: &str) -> Option<bool> {
        let (tracks, total) = match &self.open {
            Some(open) if open.playlist.id == playlist.id => {
                (open.tracks.as_ref()?, open.playlist.total)
            }
            _ => (self.cache.get(&playlist.id)?, playlist.total),
        };
        let found = tracks.iter().any(|track| track.uri == uri);
        (found || tracks.len() as u32 >= total).then_some(found)
    }

    /// The tracks of `id` arrived, with the number of its entries now.
    pub fn on_tracks(&mut self, id: &str, tracks: Vec<Track>, total: u32, time: f64) {
        self.cache.insert(id.to_owned(), tracks.clone());
        if let Some(open) = self.open.as_mut().filter(|open| open.playlist.id == id) {
            open.playlist.total = total;
            // They already show (from the cache): no new entrance animation.
            if open.tracks.as_ref() != Some(&tracks) {
                if open.tracks.is_none() {
                    open.arrived_at = time;
                }
                open.tracks = Some(tracks);
            }
            open.loading = false;
            open.error = None;
        }
    }

    /// The tracks of `id` arrived, but they are older than an edit that already shows. The view
    /// ignores them, and the load stops.
    pub fn on_outdated(&mut self, id: &str) {
        if let Some(open) = self.open.as_mut().filter(|open| open.playlist.id == id) {
            open.loading = false;
        }
    }

    /// The UI sends an edit of `playlist` (as it was before the edit). The edit shows immediately.
    pub fn on_edit(&mut self, playlist: &Playlist, edit: &PlaylistEdit) {
        let apply = |tracks: &mut Vec<Track>| {
            // At the end of a playlist that shows only partly: not visible.
            let unseen_end = matches!(
                edit,
                PlaylistEdit::Insert { index: None, .. } | PlaylistEdit::Append { .. }
            ) && (tracks.len() as u32) < playlist.total;
            !unseen_end && edit.apply(tracks)
        };
        if let Some(tracks) = self.cache.get_mut(&playlist.id) {
            apply(tracks);
        }
        if let Some(open) = self
            .open
            .as_mut()
            .filter(|open| open.playlist.id == playlist.id)
        {
            if let Some(tracks) = &mut open.tracks {
                apply(tracks);
            }
            open.playlist.total = edit.total_after(open.playlist.total);
        }
    }

    /// The name of the playlist `id` changes to `name`. The new name shows immediately.
    pub fn on_rename(&mut self, id: &str, name: &str) {
        if let Some(open) = self.open.as_mut().filter(|open| open.playlist.id == id) {
            name.clone_into(&mut open.playlist.name);
        }
    }

    pub fn on_failed(&mut self, id: &str, message: String) {
        if let Some(open) = self.open.as_mut().filter(|open| open.playlist.id == id) {
            open.loading = false;
            open.error = Some(message);
        }
    }

    /// The playlists loaded again. The playlist that shows can be different (it got a track) or
    /// gone.
    pub fn on_playlists(&mut self, playlists: &[Playlist], actions: &mut Vec<Command>) {
        let Some(open) = &mut self.open else {
            return;
        };
        match playlists.iter().find(|p| p.id == open.playlist.id) {
            None => self.close(),
            Some(playlist) => {
                if playlist.total != open.playlist.total && playlist.editable {
                    open.loading = true;
                    actions.push(Command::LoadPlaylistTracks {
                        playlist: playlist.clone(),
                    });
                }
                open.playlist = playlist.clone();
            }
        }
    }

    /// The panel over `rect`, faded and slid in by `open_t` (0..1). Returns true if a dragged
    /// track is over it and the user can drop it there.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        open_t: f32,
        data: &PlaylistTracksData<'_>,
        textures: &mut TextureCache,
        actions: &mut Vec<Command>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let time = ctx.input(|i| i.time);
        self.recent_adds.forget_old(time);
        // Esc during a name change only keeps the name as it was.
        if self
            .open
            .as_ref()
            .is_some_and(|open| open.renaming.is_none())
            && detail::escape_closes(&ctx)
        {
            self.close();
        }
        if open_t <= 0.001 {
            self.closing = None;
            return false;
        }
        // The panel fades out: it shows, but the user cannot use it.
        let interactive = self.open.is_some();
        let Some(open) = self.open.as_mut().or(self.closing.as_mut()) else {
            return false;
        };
        let rect = rect.translate(vec2(0.0, -8.0 * (1.0 - open_t)));
        let mut panel_ui = ui.new_child(
            UiBuilder::new()
                .id_salt("playlist-tracks")
                .max_rect(rect.expand2(vec2(8.0, 0.0))),
        );
        panel_ui.multiply_opacity(open_t);
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), LIST_TITLE_HEIGHT));
        header_row(
            &mut panel_ui,
            header,
            open,
            interactive,
            data.accent,
            time,
            actions,
        );
        let list = widgets::list_rows(rect, header);
        let mut list_ui = panel_ui.new_child(
            UiBuilder::new()
                .id_salt("playlist-tracks-list")
                .max_rect(list),
        );
        list_ui.set_clip_rect(list.intersect(panel_ui.clip_rect()));
        if !interactive {
            list_ui.disable();
            open.menu.close();
        }
        let over = track_list(
            &mut list_ui,
            open,
            interactive,
            &mut self.recent_adds,
            data,
            textures,
            actions,
        );
        if let Some((choice, index, Target::Track(track))) = open.menu.show(&ctx, data.accent) {
            menu_choice(
                open,
                choice,
                index,
                track,
                &mut self.recent_adds,
                time,
                actions,
            );
        }
        over
    }
}

/// Does the action that the user selected in the menu of `track`, at `index` of the list when it
/// opened. «Play» plays only `track`, as its ▶ does.
fn menu_choice(
    open: &mut OpenPlaylist,
    choice: Choice,
    index: usize,
    track: Track,
    recent_adds: &mut RecentAdds,
    time: f64,
    actions: &mut Vec<Command>,
) {
    // The list can load again after the menu opened.
    let tracks = open.tracks.as_deref().unwrap_or_default();
    let found = find_near(tracks, &track.uri, index);
    match choice {
        Choice::Play => actions.push(Command::PlayTrack { track }),
        Choice::PlayNext | Choice::PlayLast => {
            if choice == Choice::PlayLast {
                recent_adds.insert(&track.uri, time);
            }
            actions.extend(context_menu::command(choice, Target::Track(track)));
        }
        Choice::Remove => {
            if let Some(index) = found
                && open.playlist.editable
            {
                open.keys.removed(index, time);
                actions.push(Command::EditPlaylist {
                    playlist: open.playlist.clone(),
                    edit: PlaylistEdit::Remove {
                        index,
                        uri: track.uri,
                    },
                });
            }
        }
    }
}

/// Each row has a key from its entry (see [`QueueKeys`]). Thus, when the order of the playlist
/// changes, each row glides to its new position.
fn row_id(key: u64) -> Id {
    Id::unique(("playlist-row", key))
}

/// The dragged track, if the list accepts it. The list moves its own tracks and adds the other
/// tracks, but only to a playlist of the user (`editable`).
fn accepted_drag(ctx: &Context, tracks: &[Track], editable: bool) -> Option<Dragging> {
    let (dragged, pointer) = (dnd::current(ctx)?, ctx.pointer_latest_pos()?);
    let track = dragged.track().filter(|_| editable)?;
    let from = match dragged.origin {
        // The list does not accept a track of this list that is not in it now.
        DragOrigin::PlaylistTracks(index) => Some(find_near(tracks, &track.uri, index)?),
        _ => None,
    };
    Some(Dragging {
        dragged,
        pointer,
        from,
    })
}

fn web_url(playlist: &Playlist) -> String {
    crate::model::web_link("playlist", &playlist.id)
}

/// What all the rows of one frame share.
struct ListFrame<'a> {
    tracks: &'a [Track],
    /// The key of each track (see [`row_id`]).
    keys: &'a [u64],
    dragging: Option<&'a Dragging>,
    over: bool,
    slot: SlotState,
    data: &'a PlaylistTracksData<'a>,
    equalizer_motion: f32,
    elapsed: f32,
    time: f64,
}

/// The slot for the dragged track.
struct SlotState {
    id: Id,
    alpha: f32,
    just_appeared: bool,
}

impl SlotState {
    fn new(ctx: &Context, shown: bool, was_shown: &mut bool) -> Self {
        let id = Id::unique("playlist-drop-slot");
        let was_shown = std::mem::replace(was_shown, shown);
        Self {
            id,
            alpha: anim::tween_bool(ctx, id.with("alpha"), shown, 0.2),
            just_appeared: shown && !was_shown,
        }
    }
}

impl ListFrame<'_> {
    /// The index of the dragged track, if it is of this list.
    fn lifted(&self) -> Option<usize> {
        self.dragging.and_then(|d| d.from)
    }

    fn row_count(&self) -> usize {
        let extra_slot = self.over && self.lifted().is_none();
        self.tracks.len() + usize::from(extra_slot)
    }

    /// The position of the dragged track in `area`: before the first other track with its middle
    /// below the middle of the floating copy.
    fn drop_position(&self, area: Rect) -> Option<usize> {
        let dragging = self.dragging.filter(|_| self.over)?;
        let other_tracks = self.tracks.len() - usize::from(self.lifted().is_some());
        let center = dragging.dragged.landing_y(dragging.pointer.y) - area.top();
        let is_above_center = |i: &usize| center > (*i as f32 + 0.5) * ROW_HEIGHT;
        Some((0..other_tracks).filter(is_above_center).count())
    }

    /// The rows in order. While the user drags a track of the list to a different area, the slot
    /// stays at the old position of the track.
    fn entries(&self, drop_to: Option<usize>) -> Vec<Entry> {
        let lifted = self.lifted();
        let mut entries: Vec<Entry> = (0..self.tracks.len())
            .filter(|i| lifted != Some(*i))
            .map(Entry::Track)
            .collect();
        if let Some(at) = drop_to.or(lifted) {
            entries.insert(at, Entry::Slot);
        }
        entries
    }

    /// The rect of the row `entry` at `place`, and its opacity while it appears.
    fn row_rect(&self, ctx: &Context, area: Rect, place: usize, entry: Entry) -> (Rect, f32) {
        let y_id = self.entry_id(entry).with("y");
        let target = place as f32 * ROW_HEIGHT;
        if entry == Entry::Slot && self.slot.just_appeared {
            anim::set_tween_value(ctx, y_id, target);
        }
        let offset = anim::tween(ctx, y_id, target, 0.32);
        let appear = anim::list_row_appear(self.elapsed, place);
        (widgets::appearing_row_rect(area, offset, appear), appear)
    }

    fn entry_id(&self, entry: Entry) -> Id {
        match entry {
            Entry::Track(index) => row_id(self.keys[index]),
            Entry::Slot => self.slot.id,
        }
    }

    fn track_row(
        &self,
        ui: &mut Ui,
        (rect, alpha): (Rect, f32),
        index: usize,
        recent_adds: &RecentAdds,
        menu: &ContextMenu,
        textures: &mut TextureCache,
    ) -> RowActions {
        let track = &self.tracks[index];
        let cover = textures.thumbnail(track.cover_small.as_deref(), self.time);
        let style = RowStyle {
            alpha,
            current: self.data.playback.track_uri() == Some(track.uri.as_str()),
            equalizer_motion: self.equalizer_motion,
            added: recent_adds.seconds_since(ui.ctx(), &track.uri),
            menu_open: menu.is_open_for(index),
            ..RowStyle::addable(self.data.accent, self.time)
        };
        let id = row_id(self.keys[index]);
        let row = track_row(ui, rect, id, track, cover.as_ref(), style);
        if let Some(pointer) = row.drag_from {
            dnd::start(
                ui.ctx(),
                DragItem::Track(track.clone()),
                DragOrigin::PlaylistTracks(index),
                rect,
                pointer,
            );
        }
        row
    }
}

/// The tracks. If `interactive` (not in a fade-out) and the playlist is of the user, the user can
/// change their order and remove them. The list adds tracks from other areas at the drop
/// position. Returns true if a dragged track is over it and the user can drop it there.
fn track_list(
    ui: &mut Ui,
    open: &mut OpenPlaylist,
    interactive: bool,
    recent_adds: &mut RecentAdds,
    data: &PlaylistTracksData<'_>,
    textures: &mut TextureCache,
    actions: &mut Vec<Command>,
) -> bool {
    let ctx = ui.ctx().clone();
    let time = ctx.input(|i| i.time);
    let rect = ui.max_rect();
    let editable = interactive && open.playlist.editable;
    if show_placeholder(ui, rect, open, editable, data.accent) {
        return false;
    }
    let tracks = open.tracks.as_deref().unwrap_or_default();
    let keys = open
        .keys
        .update(tracks.iter().map(|t| t.uri.as_str()), time)
        .to_vec();
    let dragging = accepted_drag(&ctx, tracks, editable);
    let over = dragging.as_ref().is_some_and(|d| rect.contains(d.pointer));
    let moves_own_track = dragging.as_ref().is_some_and(|d| d.from.is_some());
    let elapsed = anim::elapsed_since(&ctx, open.arrived_at);
    anim::keep_list_appearing(&ctx, elapsed);
    let frame = ListFrame {
        tracks,
        keys: &keys,
        dragging: dragging.as_ref(),
        over,
        slot: SlotState::new(&ctx, moves_own_track || over, &mut open.slot_was_shown),
        data,
        equalizer_motion: anim::tween_bool(
            &ctx,
            Id::unique("playlist-tracks-playing"),
            data.playback.is_playing,
            0.4,
        ),
        elapsed,
        time,
    };

    let mut play = None;
    let mut add = None;
    let mut menu_at = None;
    let scrolled = egui::ScrollArea::vertical()
        .id_salt(("playlist-tracks-scroll", open.playlist.id.as_str()))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let size = vec2(
                ui.available_width(),
                frame.row_count() as f32 * ROW_HEIGHT + 8.0,
            );
            let (area, _) = ui.allocate_exact_size(size, Sense::hover());
            let drop_to = frame.drop_position(area);
            if let Some(dragging) = frame.dragging.filter(|_| over) {
                dnd::autoscroll(ui, area, dragging.pointer.y);
            }
            if let Some(to) = drop_to {
                drop_track(
                    &ctx,
                    &frame,
                    to,
                    area,
                    &open.playlist,
                    &mut open.keys,
                    actions,
                );
            }

            for (place, entry) in frame.entries(drop_to).into_iter().enumerate() {
                let (rect, appear) = frame.row_rect(&ctx, area, place, entry);
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let Entry::Track(index) = entry else {
                    let slot = &frame.slot;
                    dnd::drop_slot(ui, rect, slot.id, over, slot.alpha, data.accent);
                    continue;
                };
                let row =
                    frame.track_row(ui, (rect, appear), index, recent_adds, &open.menu, textures);
                if row.play {
                    play = Some(index);
                }
                if row.add {
                    add = Some(index);
                }
                if let Some(pos) = row.menu_at {
                    menu_at = Some((index, pos));
                }
            }
        });
    widgets::scroll_hints(ui, &scrolled, (0.0, 0.0));
    if let Some((index, pos)) = menu_at {
        let target = Target::Track(tracks[index].clone());
        open.menu.open(&ctx, target, index, pos, editable);
    }
    if let Some(index) = play {
        let track = tracks[index].clone();
        actions.push(Command::PlayTrack { track });
    }
    if let Some(index) = add {
        let track = tracks[index].clone();
        recent_adds.insert(&track.uri, time);
        actions.push(Command::AddToQueue { track });
    }
    over
}

/// If the playlist has no tracks to list, shows why (or that they load) and returns true. An empty
/// playlist has a list, with only the slot, while a track is over it.
fn show_placeholder(
    ui: &mut Ui,
    rect: Rect,
    open: &OpenPlaylist,
    editable: bool,
    accent: Color32,
) -> bool {
    if let Some(error) = &open.error {
        show_error(ui, rect, error, &open.playlist, accent);
        return true;
    }
    let Some(tracks) = &open.tracks else {
        let time = ui.input(|i| i.time);
        widgets::skeleton_rows(ui, rect, time, 8);
        return true;
    };
    let receives_track = || {
        accepted_drag(ui.ctx(), &[], editable)
            .is_some_and(|d| d.from.is_none() && rect.contains(d.pointer))
    };
    if !tracks.is_empty() || receives_track() {
        return false;
    }
    widgets::empty_state(
        ui,
        rect,
        Id::unique("playlist-tracks-empty"),
        "Empty playlist",
        "Drag songs onto the playlist to add them.",
        1.0,
        |p, c, color| icons::music_note(p, c, 24.0, color),
    );
    true
}

fn show_error(ui: &mut Ui, rect: Rect, error: &str, playlist: &Playlist, accent: Color32) {
    let bottom = widgets::empty_state(
        ui,
        rect,
        Id::unique("playlist-tracks-error"),
        "Its songs can't be shown",
        error,
        1.0,
        |p, c, color| icons::music_note(p, c, 24.0, color),
    );
    // Spotify does not let the app list the playlist of a different user here, but its web player
    // shows it.
    if error == PLAYLIST_NOT_READABLE {
        let button =
            Rect::from_center_size(pos2(rect.center().x, bottom + 36.0), vec2(190.0, 38.0));
        let response = widgets::pill_button(
            ui,
            button,
            Id::unique("playlist-open-in-spotify"),
            "Open in Spotify",
            accent.gamma_multiply(0.22),
            theme::TEXT,
            true,
        );
        if response.clicked() {
            ui.ctx().open_url(OpenUrl::new_tab(web_url(playlist)));
        }
    }
}

/// If the user drops the dragged track in this frame, it goes to the position `to`, and its row
/// glides there from the drop point.
fn drop_track(
    ctx: &Context,
    frame: &ListFrame<'_>,
    to: usize,
    area: Rect,
    playlist: &Playlist,
    keys: &mut QueueKeys,
    actions: &mut Vec<Command>,
) {
    let Some(Dragging {
        dragged,
        pointer,
        from,
    }) = frame.dragging
    else {
        return;
    };
    if !dnd::released(ctx) || dnd::take(ctx).is_none() {
        return;
    }
    let (edit, key) = match (*from, dragged.track()) {
        (Some(from), _) if from == to => (None, Some(frame.keys[from])),
        (Some(from), _) => {
            let uri = frame.tracks[from].uri.clone();
            let edit = PlaylistEdit::Move { from, to, uri };
            (Some(edit), keys.moved(from, to, frame.time))
        }
        (None, Some(track)) => {
            let edit = PlaylistEdit::Insert {
                index: Some(to),
                track: track.clone(),
            };
            let key = keys.inserted(to, &track.uri, frame.time);
            (Some(edit), Some(key))
        }
        (None, None) => (None, None),
    };
    actions.extend(edit.map(|edit| Command::EditPlaylist {
        playlist: playlist.clone(),
        edit,
    }));
    if let Some(key) = key {
        dnd::glide_from_drop(ctx, row_id(key), dragged.top(pointer.y) - area.top());
    }
}

/// The size of the pencil next to the name of a playlist that the user can rename, and the gap
/// between them.
const PENCIL_SIZE: f32 = 16.0;
const PENCIL_GAP: f32 = 8.0;

/// The name of the playlist, its owner (if it is not of the user) and the total duration of its
/// tracks. If `interactive` (not in a fade-out), the user can rename a playlist of their own.
fn header_row(
    ui: &mut Ui,
    rect: Rect,
    open: &mut OpenPlaylist,
    interactive: bool,
    accent: Color32,
    time: f64,
    actions: &mut Vec<Command>,
) {
    let refreshing = open.loading && open.tracks.is_some();
    let dots_width = if refreshing { 26.0 } else { 0.0 };
    let title_right = rect.right() - dots_width;
    let renamable = interactive && open.playlist.editable;
    if renamable && open.renaming.is_some() {
        rename_field(ui, rect, title_right, open, accent, actions);
    } else {
        let title = playlist_title(ui, rect, title_right, open, renamable);
        if renamable && rename_requested(ui, title) {
            open.renaming = Some(open.playlist.name.clone());
            open.rename_needs_focus = true;
        }
    }
    if refreshing {
        icons::loading_dots(
            ui.painter(),
            pos2(rect.right() - 8.0, rect.center().y - 1.0),
            7.0,
            time,
            theme::TEXT_FAINT,
        );
        anim::request_frame(ui.ctx());
    }
}

fn title_id() -> Id {
    Id::unique("playlist-tracks-title")
}

/// Returns the rect of the name. If `renamable`, a long name leaves space for the pencil.
fn playlist_title(ui: &Ui, rect: Rect, right: f32, open: &OpenPlaylist, renamable: bool) -> Rect {
    let playlist = &open.playlist;
    let owner = (!playlist.editable).then(|| format!("By {}", playlist.owner));
    let duration = open
        .tracks
        .as_deref()
        .and_then(|tracks| total_duration(tracks, playlist.total));
    let detail = owner
        .into_iter()
        .chain(duration)
        .collect::<Vec<_>>()
        .join(" · ");
    let pencil_room = if renamable {
        PENCIL_GAP + PENCIL_SIZE
    } else {
        0.0
    };
    widgets::list_title_with_room(
        ui,
        rect,
        title_id(),
        &playlist.name,
        &format!("Songs in “{}”", playlist.name),
        &detail,
        right,
        pencil_room,
    )
}

/// The user double-clicked the name (in `title`) or clicked the pencil next to it. The pencil
/// shows only on hover, to tell that the name is editable.
fn rename_requested(ui: &Ui, title: Rect) -> bool {
    let id = title_id();
    let pencil = Rect::from_center_size(
        pos2(
            title.right() + PENCIL_GAP + PENCIL_SIZE / 2.0,
            title.center().y + 1.0,
        ),
        vec2(PENCIL_SIZE, PENCIL_SIZE),
    );
    let name_response = ui
        .interact(title, id.with("rename"), Sense::CLICK) // pointer only
        .on_hover_cursor(CursorIcon::Text)
        .on_hover_text("Double-click to rename");
    let pencil_response = ui
        .interact(pencil, id.with("pencil"), Sense::CLICK) // pointer only
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Rename");
    let hovered = name_response.hovered() || pencil_response.hovered();
    let shown = anim::tween_bool(ui.ctx(), id.with("pencil-shown"), hovered, 0.15);
    if shown > 0.0 {
        let color = if pencil_response.hovered() {
            theme::TEXT
        } else {
            theme::TEXT_FAINT
        };
        icons::pencil(
            ui.painter(),
            pencil.center(),
            PENCIL_SIZE,
            color.gamma_multiply(shown),
        );
        widgets::a11y_label(ui, pencil, id.with("pencil-label"), "Rename playlist");
    }
    // egui counts a click just before (on the playlist, to open it) as part of a triple click.
    name_response.double_clicked() || name_response.triple_clicked() || pencil_response.clicked()
}

/// The sum of the durations of `tracks`, for the title row. `None` if there are no tracks. If the
/// panel shows only part of the `total` tracks, the sum is a minimum: "Over 33 h".
fn total_duration(tracks: &[Track], total: u32) -> Option<String> {
    if tracks.is_empty() {
        return None;
    }
    let sum = format_long_duration(tracks.iter().map(|track| track.duration_ms).sum());
    Some(if (tracks.len() as u32) < total {
        format!("Over {sum}")
    } else {
        sum
    })
}

/// The field with the new name of the open playlist, in place of its name (up to `right`). Enter,
/// ✓ or a click on a different area changes the name. Esc (or an empty name) keeps it as it was.
fn rename_field(
    ui: &mut Ui,
    rect: Rect,
    right: f32,
    open: &mut OpenPlaylist,
    accent: Color32,
    actions: &mut Vec<Command>,
) {
    let Some(name) = open.renaming.as_mut() else {
        return;
    };
    let id = Id::unique("playlist-rename");
    if open.rename_needs_focus {
        open.rename_needs_focus = !name_field::focus_and_select_all(ui, id, name);
    }
    // Its text is at the position of the name, with the same alignment.
    let field = Rect::from_min_max(
        pos2(rect.left() - 8.0, rect.top() + 1.0),
        pos2(right, rect.bottom() - 5.0),
    );
    let response = widgets::text_field(
        ui,
        field,
        id,
        "New playlist name",
        name,
        "Playlist name",
        widgets::FieldStyle::Boxed,
        accent,
    );
    let valid = !name.trim().is_empty();
    let accept_clicked = name_field::accept_name_button(
        ui,
        id,
        pos2(field.right() - 19.0, field.center().y),
        (28.0, 16.0),
        "Save name",
        valid,
        accent,
    );
    match NameEdit::read(ui, &response, !valid, accept_clicked) {
        NameEdit::Continue => {}
        NameEdit::Cancel => open.renaming = None,
        NameEdit::Accept => {
            let name = name.trim().to_owned();
            if valid && name != open.playlist.name {
                actions.push(Command::RenamePlaylist {
                    playlist: open.playlist.clone(),
                    name,
                });
            }
            open.renaming = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(name: &str) -> Track {
        crate::test_data::track(&name.replace(' ', ""), name)
    }

    fn playlist(total: u32) -> Playlist {
        Playlist {
            id: "nuria".into(),
            name: "Canciones de Nuria".into(),
            owner: "Nuria".into(),
            total,
            cover: None,
            editable: true,
            snapshot: None,
        }
    }

    #[test]
    fn the_view_knows_if_a_playlist_has_a_track_only_after_it_read_all_tracks() {
        let mut view = PlaylistTracksView::default();
        let rhapsody = track("Bohemian Rhapsody");
        assert_eq!(view.has(&playlist(2), &rhapsody.uri), None);
        view.on_tracks("nuria", vec![rhapsody.clone()], 2, 1.0);
        assert_eq!(view.has(&playlist(2), &rhapsody.uri), Some(true));
        // One of the two tracks is not known.
        assert_eq!(view.has(&playlist(2), "spotify:track:other"), None);
        assert_eq!(view.has(&playlist(1), "spotify:track:other"), Some(false));
    }

    #[test]
    fn an_add_at_the_end_of_a_partly_shown_playlist_changes_only_the_count() {
        let mut view = PlaylistTracksView::default();
        view.open(playlist(600), 1.0, &mut Vec::new());
        view.on_tracks("nuria", vec![track("Bohemian Rhapsody")], 600, 2.0);
        let edit = PlaylistEdit::Append {
            tracks: vec![track("Love of My Life")],
        };
        view.on_edit(&playlist(600), &edit);
        let open = view.open.as_ref().expect("the playlist is open");
        assert_eq!(
            open.tracks.as_deref(),
            Some(&[track("Bohemian Rhapsody")][..])
        );
        assert_eq!(open.playlist.total, 601);
    }

    #[test]
    fn a_deleted_playlist_closes() {
        let mut view = PlaylistTracksView::default();
        view.open(playlist(1), 1.0, &mut Vec::new());
        view.on_playlists(&[], &mut Vec::new());
        assert!(!view.is_open());
    }
}
