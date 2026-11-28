//! The tracks that the user adds to the queue. If they go out of view, a pill at that edge of the
//! list tells this for some time.

use std::collections::HashSet;

use egui::{Color32, Id, Rect, Shadow, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};

use crate::ui::anim::{self, ease_out_cubic, lerp_color};
use crate::ui::icons;
use crate::ui::theme;
use crate::ui::widgets::{custom_button_with_ring, single_line};

/// The seconds to wait for added tracks to show in the queue (a playlist arrives when the backend
/// has read it).
const ARRIVAL_WAIT: f64 = 6.0;
/// The seconds that the notice of tracks added out of view stays.
const NOTICE_SECS: f64 = 3.0;

#[derive(Default)]
pub struct AddedTracks {
    /// The tracks that the user adds, until they show (see [`Arrival`]).
    arrival: Option<Arrival>,
    /// The added tracks that went out of view (see [`AddedNotice`]).
    notice: Option<AddedNotice>,
}

/// The tracks that the user adds (a drop, a playlist, «＋»). They are the entries that show in the
/// queue with a key that is not in `known`.
struct Arrival {
    known: HashSet<u64>,
    /// The time that the queue started to wait for them.
    since: Option<f64>,
}

/// The added tracks that went out of view. A pill at that edge of the list tells this for some
/// time. A click on the pill scrolls to them.
struct AddedNotice {
    /// Their keys (see [`crate::ui::queue_keys::QueueKeys`]).
    keys: Vec<u64>,
    /// They are below the visible part of the list (if false, above it).
    below: bool,
    since: f64,
    fading_out: bool,
}

impl AddedNotice {
    fn text(&self) -> String {
        let place = if self.below { "below" } else { "above" };
        match self.keys.len() {
            1 => format!("Added {place}"),
            n => format!("{n} tracks added {place}"),
        }
    }
}

/// The position of an entry of the queue after its row glides into position.
pub struct Placed {
    /// Its key (see [`crate::ui::queue_keys::QueueKeys`]).
    pub key: u64,
    pub rect: Rect,
    /// It is the card of the current track, which always stays on the screen.
    pub card: bool,
}

impl Placed {
    /// Half of it or more shows in `view`.
    pub fn in_sight(&self, view: Rect) -> bool {
        let shown = self.rect.bottom().min(view.bottom()) - self.rect.top().max(view.top());
        self.card || shown >= self.rect.height() / 2.0
    }
}

impl AddedTracks {
    /// The user adds tracks to the queue, which has the entries with the keys `known`.
    pub fn expect(&mut self, known: &[u64]) {
        self.arrival = Some(Arrival {
            known: known.iter().copied().collect(),
            since: None,
        });
    }

    /// Finds the tracks that the user adds in `placed`. If none of them is visible in `view`, it
    /// starts the notice.
    pub fn watch(&mut self, placed: &[Placed], view: Rect, time: f64) {
        let Some(arrival) = &mut self.arrival else {
            return;
        };
        let since = *arrival.since.get_or_insert(time);
        let added: Vec<&Placed> = placed
            .iter()
            .filter(|p| !arrival.known.contains(&p.key))
            .collect();
        if added.is_empty() {
            if time - since > ARRIVAL_WAIT {
                self.arrival = None;
            }
            return;
        }
        self.arrival = None;
        if added.iter().any(|p| p.in_sight(view)) {
            return;
        }
        self.notice = Some(AddedNotice {
            keys: added.iter().map(|p| p.key).collect(),
            below: added[0].rect.top() >= view.center().y,
            since: time,
            fading_out: false,
        });
    }

    /// The pill that tells that added tracks went out of view, at the edge of `view` where they
    /// are. It slides in from that edge, and its arrow moves up and down towards them. It fades
    /// out after some time or when they show. Returns their position when the user clicks it.
    pub fn notice(
        &mut self,
        ui: &mut Ui,
        view: Rect,
        placed: &[Placed],
        accent: Color32,
        time: f64,
    ) -> Option<Rect> {
        let notice = self.notice.as_mut()?;
        let ctx = ui.ctx().clone();
        let targets: Vec<&Placed> = placed
            .iter()
            .filter(|p| notice.keys.contains(&p.key))
            .collect();
        if targets.is_empty()
            || targets.iter().any(|p| p.in_sight(view))
            || time - notice.since > NOTICE_SECS
        {
            notice.fading_out = true;
        }
        let id = Id::unique("queue-added-notice");
        let shown = anim::tween_bool(&ctx, id.with("shown"), !notice.fading_out, 0.22);
        if notice.fading_out && shown <= 0.001 {
            self.notice = None;
            return None;
        }
        if !notice.fading_out {
            // The arrow continues to move until the pill goes.
            anim::request_frame(&ctx);
        }
        let text = notice.text();
        let below = notice.below;
        let galley = single_line(
            ui.painter(),
            &text,
            theme::strong(theme::FONT_SMALL),
            theme::TEXT,
            view.width() - 60.0,
        );
        let size = vec2(galley.size().x + 50.0, 30.0);
        let slide = (1.0 - ease_out_cubic(shown)) * 16.0;
        let center = if below {
            pos2(view.center().x, view.bottom() - 12.0 - size.y / 2.0 + slide)
        } else {
            pos2(view.center().x, view.top() + 12.0 + size.y / 2.0 - slide)
        };
        let pill = Rect::from_center_size(center, size);
        let mut pill_ui = ui.new_child(UiBuilder::new().max_rect(pill));
        pill_ui.multiply_opacity(shown);
        let response = custom_button_with_ring(
            &mut pill_ui,
            pill,
            id,
            &text,
            !notice.fading_out,
            pill.height() / 2.0,
            |painter, rect, hover, _| {
                let radius = rect.height() / 2.0;
                painter.add(
                    Shadow {
                        offset: [0, 6],
                        blur: 18,
                        spread: 0,
                        color: Color32::from_black_alpha(150),
                    }
                    .as_shape(rect, radius),
                );
                painter.rect(
                    rect,
                    radius,
                    lerp_color(theme::SURFACE, theme::SURFACE_HOVER, hover),
                    Stroke::new(1.0, accent.gamma_multiply(0.7)),
                    StrokeKind::Inside,
                );
                let bob = (time * std::f64::consts::TAU * 1.5).sin().abs() as f32 * 3.0;
                let arrow = pos2(
                    rect.left() + 18.0,
                    rect.center().y + if below { bob - 1.5 } else { 1.5 - bob },
                );
                icons::arrow(painter, arrow, 16.0, below, accent);
                painter.galley(
                    pos2(rect.left() + 32.0, rect.center().y - galley.size().y / 2.0),
                    galley,
                    theme::TEXT,
                );
            },
        );
        if !response.clicked() {
            return None;
        }
        notice.fading_out = true;
        targets.first().map(|p| p.rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: Rect = Rect {
        min: pos2(0.0, 0.0),
        max: pos2(300.0, 200.0),
    };

    fn placed(key: u64, top: f32) -> Placed {
        Placed {
            key,
            rect: Rect::from_min_size(pos2(0.0, top), vec2(300.0, 40.0)),
            card: false,
        }
    }

    /// The notice after the keys 1 and 2 were known and `tracks` show at 0 s.
    fn notice(tracks: &[Placed]) -> Option<String> {
        let mut added = AddedTracks::default();
        added.expect(&[1, 2]);
        added.watch(tracks, VIEW, 0.0);
        added.notice.map(|notice| notice.text())
    }

    #[test]
    fn a_notice_tells_where_the_added_tracks_went() {
        let known = [placed(1, 0.0), placed(2, 40.0)];
        assert_eq!(notice(&known), None);
        assert_eq!(
            notice(&[placed(1, 0.0), placed(3, 300.0)]).as_deref(),
            Some("Added below")
        );
        assert_eq!(
            notice(&[placed(3, -100.0), placed(4, -60.0)]).as_deref(),
            Some("2 tracks added above")
        );
    }

    #[test]
    fn a_visible_track_needs_no_notice() {
        assert_eq!(notice(&[placed(3, 100.0), placed(4, 300.0)]), None);
    }

    #[test]
    fn tracks_that_do_not_arrive_are_forgotten() {
        let mut added = AddedTracks::default();
        added.expect(&[1]);
        added.watch(&[placed(1, 0.0)], VIEW, 0.0);
        added.watch(&[placed(1, 0.0)], VIEW, ARRIVAL_WAIT + 1.0);
        added.watch(&[placed(2, 300.0)], VIEW, ARRIVAL_WAIT + 2.0);
        assert!(added.notice.is_none());
    }

    #[test]
    fn an_entry_is_in_sight_when_half_of_it_or_more_shows() {
        assert!(placed(1, 100.0).in_sight(VIEW));
        assert!(placed(1, 180.0).in_sight(VIEW));
        assert!(!placed(1, 181.0).in_sight(VIEW));
        assert!(!placed(1, -21.0).in_sight(VIEW));
        let card = Placed {
            card: true,
            ..placed(1, 500.0)
        };
        assert!(card.in_sight(VIEW));
    }
}
