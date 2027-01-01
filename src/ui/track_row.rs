//! A track in a list (queue, search results, a playlist, an album): cover, title, "artist ·
//! album" with links, and the duration. On hover, the ▶ / ♥ / ＋ / ✕ buttons replace the duration
//! (see «Track row» in `docs/design.md`).

use egui::{
    Color32, Context, CursorIcon, Id, Key, Painter, PointerButton, Pos2, Rect, Response, Role,
    Sense, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};

use super::album;
use super::anim::{self, lerp_color};
use super::artist;
use super::dnd;
use super::icons;
use super::liked;
use super::recent_adds;
use super::textures::Cover;
use super::theme;
use super::widgets::{self, focus_ring, icon_button, paint_cover, single_line};
use crate::model::Track;
use crate::util::format_duration;

pub use super::widgets::{ROW_COVER, ROW_COVER_INSET, ROW_HEIGHT};
/// The distance between the centers of two buttons (▶, ♥, ＋, ✕) next to each other.
const BUTTON_GAP: f32 = 34.0;
/// The distance from the center of the ♥ to the end of the text: half the heart and a gap.
const HEART_ROOM: f32 = 18.0;
/// The equalizer left of the title of the current track.
const EQUALIZER_SIZE: Vec2 = vec2(12.0, 11.0);
/// The distance that the title of the current track moves right to make space for it.
const EQUALIZER_ROOM: f32 = 20.0;

/// The space at the right end of a row for its duration.
pub const DURATION_WIDTH: f32 = 46.0;
/// The space between the text of a row and its right edge (or the duration).
pub const TEXT_MARGIN_RIGHT: f32 = 12.0;
pub const DURATION_MARGIN_RIGHT: f32 = 16.0;
/// The vertical space between the title and the line under it.
const LINE_GAP: f32 = 3.0;
const BUTTON_SIZE: f32 = 30.0;

#[derive(Clone, Copy)]
pub struct RowStyle {
    pub alpha: f32,
    /// The track that plays now: accent tint and an equalizer before the title.
    pub current: bool,
    pub equalizer_motion: f32,
    /// The ▶ button pauses (the current track while it plays).
    pub pause_button: bool,
    /// The user can drag it (into the queue, or in the queue).
    pub draggable: bool,
    /// Shows the ＋ (add to queue) button.
    pub can_add: bool,
    /// Shows the ✕ button on hover, which removes the track from this list («the queue»).
    pub remove_from: Option<&'static str>,
    /// The app already sent it to Spotify: a padlock shows that it cannot move.
    pub locked: bool,
    /// The seconds after the user added this track to the queue, for the ✓.
    pub added: Option<f32>,
    /// The user selected it with the keyboard from a different area (the search box). It looks
    /// like a row with the keyboard focus.
    pub highlighted: bool,
    /// Its menu (right click) is open: it stays lit, as on hover.
    pub menu_open: bool,
    pub accent: Color32,
    pub time: f64,
}

impl RowStyle {
    /// A track of a list outside the queue. The user can add it to the queue or drag it there.
    pub fn addable(accent: Color32, time: f64) -> Self {
        Self {
            alpha: 1.0,
            current: false,
            equalizer_motion: 0.0,
            pause_button: false,
            draggable: true,
            can_add: true,
            remove_from: None,
            locked: false,
            added: None,
            highlighted: false,
            menu_open: false,
            accent,
            time,
        }
    }
}

#[derive(Default)]
pub struct RowActions {
    /// The user clicked the ▶ button, double-clicked the row, or pushed Enter while the row has
    /// the keyboard focus.
    pub play: bool,
    pub add: bool,
    pub remove: bool,
    /// The user started to drag the row, from this point.
    pub drag_from: Option<Pos2>,
    /// The user right-clicked here: its menu opens at this point (see `context_menu`). Views
    /// without a menu ignore it.
    pub menu_at: Option<Pos2>,
}

/// The places of the buttons at the right end of a row. On hover, they replace the duration.
///
/// From the right: ✕ (or ＋, if there is no ✕), ＋, ♥ and ▶. The ♥ never goes over the duration,
/// because liked tracks always show it.
struct ButtonSlots {
    row: Rect,
    add: f32,
    heart: Option<f32>,
    play: f32,
}

impl ButtonSlots {
    const REMOVE: f32 = 0.0;

    fn new(row: Rect, track: &Track, style: &RowStyle) -> Self {
        let removable = style.remove_from.is_some();
        let edit_buttons = f32::from(u8::from(style.can_add) + u8::from(removable));
        let heart = liked::can_like(track).then_some(edit_buttons.max(1.0));
        Self {
            row,
            add: if style.can_add && removable { 1.0 } else { 0.0 },
            heart,
            play: heart.map_or(edit_buttons, |slot| slot + 1.0),
        }
    }

    fn center(&self, slot: f32) -> Pos2 {
        pos2(
            self.row.right() - 24.0 - slot * BUTTON_GAP,
            self.row.center().y,
        )
    }

    fn text_right(&self, buttons_or_padlock_show: bool) -> f32 {
        let text_end = self.row.right() - TEXT_MARGIN_RIGHT;
        if buttons_or_padlock_show {
            let buttons_width = 40.0 + self.play * BUTTON_GAP;
            text_end - DURATION_WIDTH.max(buttons_width + 6.0)
        } else if let Some(heart) = self.heart {
            self.center(heart).x - HEART_ROOM
        } else {
            text_end - DURATION_WIDTH
        }
    }

    fn padlock_center(&self, duration_left: f32) -> Pos2 {
        let play_covers_duration = self.play <= 0.0;
        let x = if play_covers_duration {
            duration_left - 14.0
        } else {
            self.center(self.play).x - 26.0
        };
        pos2(x, self.row.center().y)
    }
}

/// The progress (0..1) of the animations of a row in this frame.
struct RowMotion {
    hover: f32,
    focus: f32,
    /// The ✓ of a track that the user just added.
    check: f32,
}

impl RowMotion {
    fn new(ctx: &Context, id: Id, response: &Response, style: &RowStyle) -> Self {
        let focused = style.highlighted || response.has_focus();
        // `contains_pointer` (not `hovered`), so that the row stays highlighted while the pointer
        // is over its own buttons.
        let lit =
            !dnd::is_dragging(ctx) && (response.contains_pointer() || focused || style.menu_open);
        Self {
            hover: anim::tween_bool(ctx, id.with("hover"), lit, 0.18),
            focus: anim::tween_bool(ctx, id.with("focus"), focused, 0.12),
            check: recent_adds::check_visibility(style.added),
        }
    }

    /// The ✓ keeps the buttons visible for some time.
    fn buttons(&self) -> f32 {
        self.hover.max(self.check)
    }
}

pub fn track_row(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    track: &Track,
    cover: Option<&Cover>,
    style: RowStyle,
) -> RowActions {
    let ctx = ui.ctx().clone();
    let response = row_response(ui, rect, id, track, &style);
    let motion = RowMotion::new(&ctx, id, &response, &style);
    let slots = ButtonSlots::new(rect, track, &style);
    let mut painter = ui.painter().clone();
    painter.multiply_opacity(style.alpha);

    paint_background(&painter, rect, &motion, &style);
    let thumb = row_thumb(rect);
    paint_row_cover(ui, thumb, cover, style.alpha);
    if style.current && style.equalizer_motion > 0.0 {
        anim::request_slow_frame(&ctx);
    }
    let text_left = thumb.right() + widgets::ROW_TEXT_GAP;
    let text_right = slots.text_right(motion.buttons() > 0.0 || style.locked);
    let text = Rect::from_x_y_ranges(
        text_left..=text_left + (text_right - text_left).max(40.0),
        rect.y_range(),
    );
    show_texts(ui, &painter, text, id, track, &style);
    let duration_left = paint_row_duration(
        &painter,
        rect.right(),
        rect.center().y,
        track,
        1.0 - motion.buttons(),
    );
    if style.locked {
        let padlock = slots.padlock_center(duration_left);
        icons::lock(&painter, padlock, 12.0, theme::TEXT_FAINT);
    }

    let mut actions = row_actions(&ctx, &response);
    show_buttons(ui, id, track, &slots, &motion, &style, &mut actions);
    actions
}

fn row_response(ui: &Ui, rect: Rect, id: Id, track: &Track, style: &RowStyle) -> Response {
    let sense = if style.draggable {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let mut response = ui.interact(rect, id, sense);
    if style.draggable && !dnd::is_dragging(ui.ctx()) {
        response = response.on_hover_cursor(CursorIcon::Grab);
    }
    if style.locked {
        response =
            response.on_hover_text("Already set up in Spotify: it plays next and can't be moved.");
    }
    response.widget_info(|| {
        let label = format!("{} — {}", track.name, track.subtitle());
        let mut info = WidgetInfo::labeled(Role::Label, true, label);
        info.selected = style.highlighted.then_some(true);
        info
    });
    response
}

fn paint_background(painter: &Painter, rect: Rect, motion: &RowMotion, style: &RowStyle) {
    let background = rect.shrink2(vec2(2.0, 3.0));
    if style.current {
        painter.rect_filled(
            background,
            theme::RADIUS_MEDIUM,
            style.accent.gamma_multiply(0.12),
        );
    }
    if motion.hover > 0.0 {
        painter.rect_filled(
            background,
            theme::RADIUS_MEDIUM,
            Color32::from_white_alpha((10.0 * motion.hover) as u8),
        );
    }
    focus_ring(painter, background, theme::RADIUS_MEDIUM, motion.focus);
}

fn row_thumb(rect: Rect) -> Rect {
    Rect::from_min_size(
        pos2(
            rect.left() + ROW_COVER_INSET,
            rect.center().y - ROW_COVER / 2.0,
        ),
        vec2(ROW_COVER, ROW_COVER),
    )
}

/// Spotify's guidelines tell that nothing must cover the artwork. Thus the play button goes with
/// the other buttons on the right, and the equalizer goes left of the title.
pub fn paint_row_cover(ui: &mut Ui, thumb: Rect, cover: Option<&Cover>, alpha: f32) {
    let mut thumb_ui = ui.new_child(UiBuilder::new().max_rect(thumb));
    thumb_ui.multiply_opacity(alpha);
    paint_cover(&thumb_ui, thumb, cover, theme::RADIUS_SMALL, 1.0);
}

/// The title and the line under it, with its links, in the horizontal range of `area`.
fn show_texts(ui: &mut Ui, painter: &Painter, area: Rect, id: Id, track: &Track, style: &RowStyle) {
    let (title_color, title_indent) = if style.current {
        (lerp_color(theme::TEXT, style.accent, 0.85), EQUALIZER_ROOM)
    } else {
        (theme::TEXT, 0.0)
    };
    let title = single_line(
        painter,
        &track.name,
        theme::regular(theme::FONT_BODY),
        title_color,
        (area.width() - title_indent - widgets::explicit_room(track.explicit)).max(20.0),
    );
    let subtitle_text = track.subtitle();
    let subtitle = single_line(
        painter,
        &subtitle_text,
        theme::regular(theme::FONT_SMALL),
        theme::TEXT_DIM,
        area.width(),
    );
    let height = title.size().y + LINE_GAP + subtitle.size().y;
    let title_rect = Rect::from_min_size(
        pos2(area.left() + title_indent, area.center().y - height / 2.0),
        title.size(),
    );
    let subtitle_rect = Rect::from_min_size(
        pos2(area.left(), title_rect.bottom() + LINE_GAP),
        subtitle.size(),
    );

    if style.current {
        let bars = Rect::from_min_size(
            pos2(area.left(), title_rect.center().y - EQUALIZER_SIZE.y / 2.0),
            EQUALIZER_SIZE,
        );
        icons::equalizer(
            painter,
            bars,
            style.time,
            style.equalizer_motion,
            style.accent,
        );
    }
    widgets::full_text_tooltip(ui, title_rect, id.with("title"), &title, &track.name);
    painter.galley(title_rect.min, title, title_color);
    if track.explicit {
        widgets::explicit_badge(
            ui,
            painter,
            title_rect.right() + widgets::EXPLICIT_BADGE_GAP,
            title_rect.center().y,
            id,
        );
    }
    painter.galley(subtitle_rect.min, subtitle.clone(), theme::TEXT_DIM);
    if !dnd::is_dragging(ui.ctx()) {
        let font = theme::regular(theme::FONT_SMALL);
        artist::links(ui, id, track, subtitle_rect, font.clone());
        album::link(ui, id, track, subtitle_rect, font);
        // After the links, so that it is over them and also shows there.
        let tooltip_id = id.with("subtitle");
        widgets::full_text_tooltip(ui, subtitle_rect, tooltip_id, &subtitle, &subtitle_text);
    }
}

/// The duration at the right end (`row_right`) of a row. Returns its left edge.
pub fn paint_row_duration(
    painter: &Painter,
    row_right: f32,
    center_y: f32,
    track: &Track,
    opacity: f32,
) -> f32 {
    let duration = single_line(
        painter,
        &format_duration(track.duration_ms),
        theme::regular(theme::FONT_SMALL),
        theme::TEXT_FAINT,
        DURATION_WIDTH,
    );
    let left = row_right - DURATION_MARGIN_RIGHT - duration.size().x;
    if opacity > 0.0 {
        let mut faded = painter.clone();
        faded.multiply_opacity(opacity);
        let top = center_y - duration.size().y / 2.0;
        faded.galley(pos2(left, top), duration, theme::TEXT_FAINT);
    }
    left
}

/// The actions of the row itself, without its buttons.
fn row_actions(ctx: &Context, response: &Response) -> RowActions {
    let entered = response.has_focus() && ctx.input(|i| i.key_pressed(Key::Enter));
    // The links and the buttons take the click themselves, but the menu opens also over them.
    let right_clicked = response.secondary_clicked()
        || response.contains_pointer()
            && ctx.input(|i| i.pointer.button_clicked(PointerButton::Secondary));
    RowActions {
        play: response.double_clicked() || entered,
        add: false,
        remove: false,
        drag_from: dnd::grab_point(response),
        menu_at: (right_clicked && !dnd::is_dragging(ctx))
            .then(|| ctx.input(|i| i.pointer.interact_pos()))
            .flatten(),
    }
}

fn show_buttons(
    ui: &mut Ui,
    id: Id,
    track: &Track,
    slots: &ButtonSlots,
    motion: &RowMotion,
    style: &RowStyle,
    actions: &mut RowActions,
) {
    let ctx = ui.ctx().clone();
    let name = &track.name;
    let hover_alpha = motion.hover * style.alpha;
    let mut button =
        |slot: f32, key: &str, label: &str, paint: &dyn Fn(&Painter, Pos2, Color32)| {
            let center = slots.center(slot);
            icon_button(ui, center, BUTTON_SIZE, id.with(key), label, true, paint).clicked()
        };

    let (play_verb, play_shape) = if style.pause_button {
        ("Pause", 0.0)
    } else {
        ("Play", 1.0)
    };
    actions.play |= button(
        slots.play,
        "play",
        &format!("{play_verb} {name}"),
        &|p, c, color| icons::play_pause(p, c, 15.0, play_shape, color.gamma_multiply(hover_alpha)),
    );
    if style.can_add {
        recent_adds::keep_check_animating(&ctx, style.added);
        let alpha = motion.buttons() * style.alpha;
        actions.add = button(
            slots.add,
            "add",
            &format!("Add {name} to the queue"),
            &|p, c, color| {
                let color = lerp_color(color, style.accent, motion.check);
                icons::plus_to_check(p, c, 15.0, motion.check, color.gamma_multiply(alpha));
            },
        );
    }
    if let Some(list) = style.remove_from
        && !dnd::is_dragging(&ctx)
    {
        actions.remove = button(
            ButtonSlots::REMOVE,
            "remove",
            &format!("Remove {name} from {list}"),
            &|p, c, color| icons::close(p, c, 18.0, color.gamma_multiply(hover_alpha)),
        );
    }
    if let Some(slot) = slots.heart {
        liked::heart_button(
            ui,
            slots.center(slot),
            id,
            track,
            motion.hover,
            style.alpha,
            style.accent,
        );
    }
}
