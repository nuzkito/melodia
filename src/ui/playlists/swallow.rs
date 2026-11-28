//! The cover of an item dropped on a folder (or on the breadcrumb), which flies into it.

use egui::{Color32, Context, Pos2, Rect, Ui, Vec2, pos2, vec2};

use crate::ui::anim::{self, ease_in_out_cubic, ease_in_quad};
use crate::ui::dnd::{DragItem, Dragged};
use crate::ui::icons;
use crate::ui::textures::{THUMB_PX, TextureCache};
use crate::ui::widgets;

/// The seconds for an item dropped on a folder to fly into it.
const SWALLOW: f32 = 0.34;

#[derive(Default)]
pub struct Swallow {
    flight: Option<Flight>,
}

struct Flight {
    /// The cover of the floating copy when the user dropped it…
    from: Rect,
    /// …and the cover of the folder that it went into.
    to: Rect,
    since: f64,
    thumb: Thumb,
}

/// The cover of a dragged item.
#[derive(Clone)]
enum Thumb {
    Cover(Option<String>),
    Folder(Color32),
}

impl Swallow {
    /// The cover of `dragged`, dropped with the pointer at `pointer`, flies into `to` while it
    /// becomes smaller and fades.
    pub fn start(&mut self, ctx: &Context, dragged: &Dragged, pointer: Pos2, to: Rect) {
        let thumb = match &dragged.item {
            DragItem::Folder(folder) => Thumb::Folder(folder.color),
            DragItem::Playlist(playlist) => Thumb::Cover(playlist.cover.clone()),
            DragItem::Track(_) | DragItem::Release(_) => return,
        };
        let top_left = pos2(pointer.x - dragged.grab.x, dragged.top(pointer.y));
        let from = Rect::from_min_size(
            top_left
                + vec2(
                    widgets::ROW_COVER_INSET,
                    dragged.size.y / 2.0 - widgets::ROW_COVER / 2.0,
                ),
            Vec2::splat(widgets::ROW_COVER),
        );
        self.flight = Some(Flight {
            from,
            to,
            since: ctx.input(|i| i.time),
            thumb,
        });
    }

    pub fn paint(&mut self, ui: &Ui, textures: &mut TextureCache) {
        let Some(flight) = &self.flight else {
            return;
        };
        let ctx = ui.ctx();
        let t = anim::elapsed_since(ctx, flight.since) / SWALLOW;
        if t >= 1.0 {
            self.flight = None;
            return;
        }
        ctx.request_repaint();
        let eased = ease_in_out_cubic(t);
        let end = Rect::from_center_size(flight.to.center(), flight.to.size() * 0.3);
        let rect = Rect::from_min_max(
            flight.from.min.lerp(end.min, eased),
            flight.from.max.lerp(end.max, eased),
        );
        let alpha = 1.0 - 0.9 * ease_in_quad(t);
        match &flight.thumb {
            Thumb::Cover(url) => {
                let time = ctx.input(|i| i.time);
                let cover = url
                    .as_deref()
                    .and_then(|url| textures.get(url, THUMB_PX, time));
                widgets::paint_playlist_cover(ui, rect, cover.as_ref(), alpha);
            }
            Thumb::Folder(color) => icons::folder_tile(ui.painter(), rect, *color, 0.0, alpha),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_data::{playlist, track};
    use crate::ui::dnd::{self, DragOrigin};

    /// Drops `item` on a folder at 0 s, and tells if its cover still flies at `time`.
    fn flies_at(item: DragItem, time: f64) -> bool {
        let ctx = Context::default();
        let mut swallow = Swallow::default();
        for now in [0.0, time] {
            let input = egui::RawInput {
                time: Some(now),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let row = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 56.0));
                if now == 0.0 {
                    let grab = row.center();
                    dnd::start(ui.ctx(), item.clone(), DragOrigin::Playlists(0), row, grab);
                    let dragged = dnd::current(ui.ctx()).unwrap();
                    swallow.start(ui.ctx(), &dragged, grab, row);
                }
                swallow.paint(ui, &mut TextureCache::default());
            });
            output.textures_delta.clear();
        }
        swallow.flight.is_some()
    }

    #[test]
    fn a_dropped_playlist_flies_into_the_folder_for_a_short_time() {
        let item = DragItem::Playlist(playlist("running", "Running"));
        assert!(flies_at(item.clone(), 0.2));
        assert!(!flies_at(item, 0.4));
    }

    #[test]
    fn a_track_does_not_fly_into_a_folder() {
        assert!(!flies_at(DragItem::Track(track("1", "Innuendo")), 0.1));
    }
}
