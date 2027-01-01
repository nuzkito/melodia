//! The look of an entry of the queue, from a row to the card of the current track, without the
//! controls of the card.

use std::sync::Arc;

use egui::{
    Color32, FontId, Galley, Id, Painter, Pos2, Rect, Shadow, Stroke, StrokeKind, Ui, Vec2, pos2,
    vec2,
};

use super::ROW_HEIGHT;
use crate::model::Track;
use crate::ui::anim::{self, lerp, lerp_color};
use crate::ui::icons;
use crate::ui::liked;
use crate::ui::textures::Cover;
use crate::ui::theme;
use crate::ui::track_row::{
    DURATION_WIDTH, ROW_COVER, ROW_COVER_INSET, TEXT_MARGIN_RIGHT, paint_row_cover,
    paint_row_duration,
};
use crate::ui::widgets::{self, single_line};

pub const CARD_COVER: f32 = 64.0;
/// The space for the ♥ at the right of the card's title.
pub const CARD_HEART_ROOM: f32 = 34.0;
/// The distance that the card's title moves right for the equalizer before it.
const CARD_EQUALIZER_ROOM: f32 = 22.0;
const EMPTY_TITLE: &str = "Nothing playing";
const EMPTY_SUBTITLE: &str = "Pick a song to get started";

/// An entry from a row (`morph` 0) to the card of the current track (`morph` 1).
pub struct Face<'a> {
    /// The id of the row (or card). The hover areas of its texts make their ids from it.
    pub id: Id,
    /// `None`: the placeholder of the empty queue (always a card).
    pub track: Option<&'a Track>,
    pub cover: Option<&'a Cover>,
    pub morph: f32,
    pub alpha: f32,
    /// The shadow of the pinned card (0..1).
    pub lift: f32,
    pub equalizer_motion: f32,
    pub accent: Color32,
    pub time: f64,
}

/// The positions of the items that [`paint_face`] painted.
pub struct FaceLayout {
    pub thumb: Rect,
    /// The line under the title, when it is the full card ("artist · album", cut). Before that,
    /// [`Rect::NOTHING`].
    pub card_subtitle: Rect,
    /// That line as painted, to show it in full in a tooltip if it was cut.
    pub card_subtitle_galley: Option<Arc<Galley>>,
}

/// The visible shape of a card in `rect`.
pub fn card_shape(rect: Rect) -> Rect {
    rect.shrink2(vec2(2.0, 3.0))
}

/// The title and the line under it, of `track` or of the placeholder.
pub fn texts(track: Option<&Track>) -> (&str, String) {
    match track {
        Some(track) => (track.name.as_str(), track.subtitle()),
        None => (EMPTY_TITLE, EMPTY_SUBTITLE.to_owned()),
    }
}

/// Paints the background, the cover and the texts of `face` in `rect`: a row, the card, or a
/// shape between them.
pub fn paint_face(ui: &mut Ui, rect: Rect, face: &Face<'_>) -> FaceLayout {
    let morph = face.morph.clamp(0.0, 1.0);
    let mut painter = ui.painter().clone();
    painter.multiply_opacity(face.alpha);

    paint_card(&painter, card_shape(rect), face, morph);
    let thumb = thumb_rect(rect, morph);
    if face.track.is_some() {
        paint_row_cover(ui, thumb, face.cover, face.alpha);
    } else {
        painter.rect_filled(thumb, theme::RADIUS_SMALL, Color32::from_white_alpha(10));
        icons::music_note(&painter, thumb.center(), 26.0, theme::TEXT_FAINT);
    }
    let card_subtitle = paint_texts(ui, &painter, rect, thumb, face, morph);
    if let Some(track) = face.track
        && morph < 1.0
    {
        let center_y = rect.top() + ROW_HEIGHT / 2.0;
        paint_row_duration(&painter, rect.right(), center_y, track, 1.0 - morph);
    }
    let (card_subtitle, card_subtitle_galley) = card_subtitle.unzip();
    FaceLayout {
        thumb,
        card_subtitle: card_subtitle.unwrap_or(Rect::NOTHING),
        card_subtitle_galley,
    }
}

/// The background of the card, which fades in with `morph`, and its shadow.
fn paint_card(painter: &Painter, card: Rect, face: &Face<'_>, morph: f32) {
    let radius = lerp(theme::RADIUS_MEDIUM, theme::RADIUS_LARGE, morph);
    if face.lift > 0.0 {
        paint_shadow(painter, card, radius, face.lift);
    }
    if morph > 0.0 {
        painter.rect_filled(card, radius, theme::BG.gamma_multiply(morph));
        // While it floats, only the shadow shows its edge, without a border. egui paints the
        // stroke in place of the fill, not over it, so the border fades into the tint. A fade to
        // transparent would leave a dark edge (the bare background) until the stroke goes away.
        let border = lerp(0.18, 0.12, face.lift);
        painter.rect(
            card,
            radius,
            face.accent.gamma_multiply(0.12 * morph),
            Stroke::new(1.0, face.accent.gamma_multiply(border * morph)),
            StrokeKind::Inside,
        );
    }
}

/// When the card is pinned to an edge of the list, the edge cuts the shadow in a straight line.
/// Thus the shadow is shorter on that side, so that it fits.
fn paint_shadow(painter: &Painter, card: Rect, radius: f32, lift: f32) {
    let shadow = Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha((140.0 * lift) as u8),
    };
    let margin = shadow.margin();
    let clip = painter.clip_rect();
    let mut caster = card;
    caster.min.y += (clip.top() - (card.top() - margin.top)).max(0.0);
    caster.max.y -= ((card.bottom() + margin.bottom) - clip.bottom()).max(0.0);
    if caster.height() > 0.0 {
        painter.add(shadow.as_shape(caster, radius));
    }
}

/// The cover slides and grows from its position in a row to its position in the card.
fn thumb_rect(rect: Rect, morph: f32) -> Rect {
    let in_row = pos2(
        rect.left() + ROW_COVER_INSET,
        rect.top() + (ROW_HEIGHT - ROW_COVER) / 2.0,
    );
    let in_card = card_shape(rect).min + vec2(14.0, 14.0);
    Rect::from_min_size(
        pos2(
            lerp(in_row.x, in_card.x, morph),
            lerp(in_row.y, in_card.y, morph),
        ),
        Vec2::splat(lerp(ROW_COVER, CARD_COVER, morph)),
    )
}

/// The width of the texts from `left`. A row keeps space on the right for the duration (or the ✕),
/// and the card for the ♥ of a song.
fn text_width(rect: Rect, left: f32, face: &Face<'_>, morph: f32) -> f32 {
    let in_row = rect.right() - TEXT_MARGIN_RIGHT - DURATION_WIDTH - left;
    let heart_room = if face.track.is_some_and(liked::can_like) {
        CARD_HEART_ROOM
    } else {
        0.0
    };
    let in_card = card_shape(rect).right() - 14.0 - heart_room - left;
    lerp(in_row, in_card, morph).max(40.0)
}

/// The fonts of the texts of a row or of the card, and the space between the two lines.
struct TextStyle {
    title: FontId,
    subtitle: FontId,
    gap: f32,
}

impl TextStyle {
    fn row() -> Self {
        Self {
            title: theme::regular(theme::FONT_BODY),
            subtitle: theme::regular(theme::FONT_SMALL),
            gap: 3.0,
        }
    }

    fn card() -> Self {
        Self {
            title: theme::strong(theme::FONT_TITLE),
            subtitle: theme::regular(theme::FONT_BODY),
            gap: 4.0,
        }
    }
}

/// The texts of the row change into the larger texts of the card. When it is the full card,
/// returns the position of its subtitle and the subtitle as painted.
fn paint_texts(
    ui: &Ui,
    painter: &Painter,
    rect: Rect,
    thumb: Rect,
    face: &Face<'_>,
    morph: f32,
) -> Option<(Rect, Arc<Galley>)> {
    let (name, details) = texts(face.track);
    let (title_color, subtitle_color) = if face.track.is_some() {
        let card_title = lerp_color(theme::TEXT, face.accent, 0.85);
        (lerp_color(theme::TEXT, card_title, morph), theme::TEXT_DIM)
    } else {
        (theme::TEXT_DIM, theme::TEXT_FAINT)
    };
    let left = thumb.right() + widgets::ROW_TEXT_GAP;
    let width = text_width(rect, left, face, morph);
    let explicit = face.track.is_some_and(|track| track.explicit);
    let equalizer_opacity = if face.track.is_some() { morph } else { 0.0 };
    let title_indent = CARD_EQUALIZER_ROOM * equalizer_opacity;
    let title_width = (width - title_indent - widgets::explicit_room(explicit)).max(20.0);

    let mut card_subtitle = None;
    // A quick change at the halfway point, so the two sizes do not show one over the other.
    let card_weight = ((morph - 0.4) / 0.2).clamp(0.0, 1.0);
    for (weight, style) in [
        (1.0 - card_weight, TextStyle::row()),
        (card_weight, TextStyle::card()),
    ] {
        if weight <= 0.0 {
            continue;
        }
        let mut painter = painter.clone();
        painter.multiply_opacity(weight);
        let title = single_line(&painter, name, style.title, title_color, title_width);
        let subtitle = single_line(&painter, &details, style.subtitle, subtitle_color, width);
        let title_height = title.size().y;
        let top = thumb.center().y - (title_height + style.gap + subtitle.size().y) / 2.0;
        let title_rect = Rect::from_min_size(pos2(left + title_indent, top), title.size());
        if equalizer_opacity > 0.0 {
            let center_left = pos2(left, title_rect.center().y);
            paint_equalizer(&painter, center_left, face, morph, equalizer_opacity);
        }
        let subtitle_pos = pos2(left, top + title_height + style.gap);
        if morph >= 1.0 {
            widgets::full_text_tooltip(ui, title_rect, face.id.with("title"), &title, name);
            let subtitle_rect = Rect::from_min_size(subtitle_pos, subtitle.size());
            card_subtitle = Some((subtitle_rect, subtitle.clone()));
        }
        painter.galley(title_rect.min, title, title_color);
        if explicit {
            widgets::explicit_badge(
                ui,
                &painter,
                title_rect.right() + widgets::EXPLICIT_BADGE_GAP,
                title_rect.center().y,
                face.id.with(weight > 0.5),
            );
        }
        painter.galley(subtitle_pos, subtitle, subtitle_color);
    }
    card_subtitle
}

fn paint_equalizer(
    painter: &Painter,
    center_left: Pos2,
    face: &Face<'_>,
    morph: f32,
    opacity: f32,
) {
    let mut bars = painter.clone();
    bars.multiply_opacity(opacity);
    let size = vec2(lerp(12.0, 14.0, morph), lerp(11.0, 13.0, morph));
    let rect = Rect::from_min_size(center_left - vec2(0.0, size.y / 2.0), size);
    icons::equalizer(&bars, rect, face.time, face.equalizer_motion, face.accent);
    if face.equalizer_motion > 0.0 {
        anim::request_slow_frame(painter.ctx());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_data::track;

    /// The cover and the line under the title of «Innuendo» in a row of 300 points.
    fn layout(morph: f32) -> (Rect, Rect) {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let track = track("1", "Innuendo");
        let mut painted = None;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 204.0));
            let face = Face {
                id: Id::unique("face"),
                track: Some(&track),
                cover: None,
                morph,
                alpha: 1.0,
                lift: 0.0,
                equalizer_motion: 0.0,
                accent: theme::DEFAULT_ACCENT,
                time: 0.0,
            };
            let layout = paint_face(ui, rect, &face);
            painted = Some((layout.thumb, layout.card_subtitle));
        });
        output.textures_delta.clear();
        painted.unwrap()
    }

    #[test]
    fn the_cover_grows_from_a_row_to_the_card() {
        let widths = [0.0, 0.5, 1.0].map(|morph| layout(morph).0.width());
        assert_eq!(widths[0], ROW_COVER);
        assert!(widths[0] < widths[1] && widths[1] < widths[2]);
        assert_eq!(widths[2], CARD_COVER);
    }

    #[test]
    fn only_the_full_card_has_a_line_for_links() {
        assert_eq!(layout(0.9).1, Rect::NOTHING);
        assert!(layout(1.0).1.is_positive());
    }

    #[test]
    fn an_empty_queue_shows_a_placeholder() {
        assert_eq!(texts(None).0, "Nothing playing");
        assert_eq!(texts(Some(&track("1", "Innuendo"))).0, "Innuendo");
    }
}
