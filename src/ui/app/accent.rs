//! The accent color, which follows the cover of the current track.

use egui::{Color32, Context};

use crate::ui::anim::{self, ease_in_out_cubic};
use crate::ui::theme;

/// The seconds of the blend from one color to the next.
const DURATION: f32 = 1.0;

/// A smooth blend from the previous color.
pub struct Accent {
    from: Color32,
    to: Color32,
    since: f64,
}

impl Default for Accent {
    fn default() -> Self {
        Self {
            from: theme::DEFAULT_ACCENT,
            to: theme::DEFAULT_ACCENT,
            since: f64::NEG_INFINITY,
        }
    }
}

impl Accent {
    /// The color in this frame, on its way to `target`.
    pub fn follow(&mut self, ctx: &Context, target: Color32, time: f64) -> Color32 {
        if target != self.to {
            *self = Self {
                from: self.value(ctx),
                to: target,
                since: time,
            };
        }
        self.value(ctx)
    }

    fn value(&self, ctx: &Context) -> Color32 {
        let elapsed = anim::elapsed_since(ctx, self.since);
        anim::keep_animating(ctx, elapsed, DURATION);
        let t = ease_in_out_cubic(elapsed / DURATION);
        anim::lerp_color(self.from, self.to, t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accent_blends_to_a_new_color() {
        let ctx = Context::default();
        let mut accent = Accent::default();
        let mut follow = |target: Color32, time: f64| {
            let mut color = None;
            let input = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                color = Some(accent.follow(ui.ctx(), target, time));
            });
            output.textures_delta.clear();
            color.unwrap()
        };
        let default = theme::DEFAULT_ACCENT;
        assert_eq!(follow(default, 1.0), default);
        assert_eq!(follow(Color32::RED, 2.0), default);
        let halfway = follow(Color32::RED, 2.5);
        assert!(halfway != default && halfway != Color32::RED);
        assert_eq!(follow(Color32::RED, 3.0), Color32::RED);
    }
}
