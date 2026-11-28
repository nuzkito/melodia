//! The look of an entry of the queue, from a row to the card of the current track, without the
//! controls of the card.

use std::sync::Arc;

use egui::{Color32, Galley, Id, Rect, Shadow, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};

use super::ROW_HEIGHT;
use crate::model::Track;
use crate::ui::anim::{self, lerp, lerp_color};
use crate::ui::icons;
use crate::ui::liked;
use crate::ui::textures::Cover;
use crate::ui::theme;
use crate::ui::track_row::{ROW_COVER, ROW_COVER_INSET};
use crate::ui::widgets::{self, paint_cover, single_line};
use crate::util::format_duration;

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
    /// The motion (0..1) of the equalizer.
    pub playing: f32,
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
    let t = face.morph.clamp(0.0, 1.0);
    let accent = face.accent;
    let mut painter = ui.painter().clone();
    painter.multiply_opacity(face.alpha);
    let card = card_shape(rect);
    let radius = lerp(theme::RADIUS_MEDIUM, theme::RADIUS_LARGE, t);
    if face.lift > 0.0 {
        let shadow = Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha((140.0 * face.lift) as u8),
        };
        // When the card is pinned to an edge of the list, the edge cuts the shadow in a straight
        // line. Thus the shadow is shorter on that side, so that it fits.
        let margin = shadow.margin();
        let clip = painter.clip_rect();
        let mut caster = card;
        caster.min.y += (clip.top() - (card.top() - margin.top)).max(0.0);
        caster.max.y -= ((card.bottom() + margin.bottom) - clip.bottom()).max(0.0);
        if caster.height() > 0.0 {
            painter.add(shadow.as_shape(caster, radius));
        }
    }
    if t > 0.0 {
        painter.rect_filled(card, radius, theme::BG.gamma_multiply(t));
        // While it floats, only the shadow shows its edge, without a border. egui paints the
        // stroke in place of the fill, not over it, so the border fades into the tint. A fade to
        // transparent would leave a dark edge (the bare background) until the stroke goes away.
        let border = lerp(0.18, 0.12, face.lift);
        painter.rect(
            card,
            radius,
            accent.gamma_multiply(0.12 * t),
            Stroke::new(1.0, accent.gamma_multiply(border * t)),
            StrokeKind::Inside,
        );
    }

    // The cover slides and grows from its position in a row to its position in the card.
    let row_thumb = pos2(
        rect.left() + ROW_COVER_INSET,
        rect.top() + (ROW_HEIGHT - ROW_COVER) / 2.0,
    );
    let card_thumb = card.min + vec2(14.0, 14.0);
    let size = lerp(ROW_COVER, CARD_COVER, t);
    let thumb = Rect::from_min_size(
        pos2(
            lerp(row_thumb.x, card_thumb.x, t),
            lerp(row_thumb.y, card_thumb.y, t),
        ),
        vec2(size, size),
    );
    if face.track.is_some() {
        let mut thumb_ui = ui.new_child(UiBuilder::new().max_rect(thumb));
        thumb_ui.multiply_opacity(face.alpha);
        // Nothing goes over the artwork (Spotify's guidelines): the equalizer goes before the
        // title.
        paint_cover(&thumb_ui, thumb, face.cover, theme::RADIUS_SMALL, 1.0);
    } else {
        painter.rect_filled(thumb, theme::RADIUS_SMALL, Color32::from_white_alpha(10));
        icons::music_note(&painter, thumb.center(), 26.0, theme::TEXT_FAINT);
    }

    // The texts of the row change into the larger texts of the card.
    let (name, details) = texts(face.track);
    let (title_color, subtitle_color) = if face.track.is_some() {
        let card_title = lerp_color(theme::TEXT, accent, 0.85);
        (lerp_color(theme::TEXT, card_title, t), theme::TEXT_DIM)
    } else {
        (theme::TEXT_DIM, theme::TEXT_FAINT)
    };
    let text_left = thumb.right() + widgets::ROW_TEXT_GAP;
    // A row keeps space on the right for the duration (or the ✕).
    let row_width = rect.right() - 12.0 - 46.0 - text_left;
    // The card keeps space on the right for the ♥ of a song.
    let heart_room = if face.track.is_some_and(liked::can_like) {
        CARD_HEART_ROOM
    } else {
        0.0
    };
    let card_width = card.right() - 14.0 - heart_room - text_left;
    let text_width = lerp(row_width, card_width, t).max(40.0);
    // A quick change at the halfway point, so the two sizes do not show one over the other.
    let swap = ((t - 0.4) / 0.2).clamp(0.0, 1.0);
    let mut card_subtitle = Rect::NOTHING;
    let mut card_subtitle_galley = None;
    let styles = [
        (
            1.0 - swap,
            theme::regular(theme::FONT_BODY),
            theme::regular(theme::FONT_SMALL),
            3.0,
        ),
        (
            swap,
            theme::strong(theme::FONT_TITLE),
            theme::regular(theme::FONT_BODY),
            4.0,
        ),
    ];
    // The equalizer of the card comes in before its title, which moves right to make space for
    // it.
    let playing_mark = if face.track.is_some() { t } else { 0.0 };
    let title_left = text_left + CARD_EQUALIZER_ROOM * playing_mark;
    let explicit = face.track.is_some_and(|track| track.explicit);
    for (weight, title_font, subtitle_font, gap) in styles {
        if weight <= 0.0 {
            continue;
        }
        let mut text = painter.clone();
        text.multiply_opacity(weight);
        let title_width =
            (text_width - (title_left - text_left) - widgets::explicit_room(explicit)).max(20.0);
        let title = single_line(&text, name, title_font, title_color, title_width);
        let subtitle = single_line(&text, &details, subtitle_font, subtitle_color, text_width);
        let title_height = title.size().y;
        let top = thumb.center().y - (title_height + gap + subtitle.size().y) / 2.0;
        let title_rect = Rect::from_min_size(pos2(title_left, top), title.size());
        if playing_mark > 0.0 {
            let mut bars = text.clone();
            bars.multiply_opacity(playing_mark);
            let size = vec2(lerp(12.0, 14.0, t), lerp(11.0, 13.0, t));
            let bars_rect =
                Rect::from_min_size(pos2(text_left, title_rect.center().y - size.y / 2.0), size);
            icons::equalizer(&bars, bars_rect, face.time, face.playing, accent);
            if face.playing > 0.0 {
                anim::request_frame_after(ui.ctx(), std::time::Duration::from_millis(33));
            }
        }
        let subtitle_pos = pos2(text_left, top + title_height + gap);
        let subtitle_rect = Rect::from_min_size(subtitle_pos, subtitle.size());
        if t >= 1.0 {
            card_subtitle = subtitle_rect;
            widgets::full_text_tooltip(ui, title_rect, face.id.with("title"), &title, name);
            card_subtitle_galley = Some(subtitle.clone());
        }
        text.galley(title_rect.min, title, title_color);
        if explicit {
            widgets::explicit_badge(
                ui,
                &text,
                title_rect.right() + widgets::EXPLICIT_BADGE_GAP,
                title_rect.center().y,
                face.id.with(weight > 0.5),
            );
        }
        text.galley(subtitle_pos, subtitle, subtitle_color);
    }

    // The duration of the row fades out.
    if let Some(track) = face.track
        && t < 1.0
    {
        let mut faded = painter.clone();
        faded.multiply_opacity(1.0 - t);
        let duration = single_line(
            &faded,
            &format_duration(track.duration_ms),
            theme::regular(theme::FONT_SMALL),
            theme::TEXT_FAINT,
            46.0,
        );
        faded.galley(
            pos2(
                rect.right() - 16.0 - duration.size().x,
                rect.top() + ROW_HEIGHT / 2.0 - duration.size().y / 2.0,
            ),
            duration,
            theme::TEXT_FAINT,
        );
    }
    FaceLayout {
        thumb,
        card_subtitle,
        card_subtitle_galley,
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
                playing: 0.0,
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
