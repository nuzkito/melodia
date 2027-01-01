//! The items that the user added a moment ago, so that their rows show a ✓ for some time.

use std::collections::HashMap;

use egui::Context;

use super::anim::{self, ease_out_cubic};

const FADE_IN: f32 = 0.25;
const FADE_OUT: f32 = 0.25;
const FADE_OUT_START: f32 = 1.4;
/// It is longer than the ✓, because a view can draw some frames late.
const KEPT_FOR: f64 = 2.0;

/// The items by their identity (URI or ID), with the UI time of each add.
#[derive(Default)]
pub struct RecentAdds(HashMap<String, f64>);

impl RecentAdds {
    pub fn insert(&mut self, item: &str, time: f64) {
        self.0.insert(item.to_owned(), time);
    }

    pub fn forget_old(&mut self, time: f64) {
        self.0.retain(|_, added_at| time - *added_at < KEPT_FOR);
    }

    pub fn seconds_since(&self, ctx: &Context, item: &str) -> Option<f32> {
        let added_at = self.0.get(item)?;
        Some(anim::elapsed_since(ctx, *added_at))
    }
}

/// The visibility (0..1) of the ✓, `since_add` seconds after the add.
pub fn check_visibility(since_add: Option<f32>) -> f32 {
    match since_add {
        None => 0.0,
        Some(seconds) if seconds < FADE_OUT_START => ease_out_cubic(seconds / FADE_IN),
        Some(seconds) => 1.0 - ease_out_cubic((seconds - FADE_OUT_START) / FADE_OUT),
    }
}

pub fn keep_check_animating(ctx: &Context, since_add: Option<f32>) {
    if since_add.is_some_and(|seconds| seconds < FADE_OUT_START + FADE_OUT + 0.05) {
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_check_shows_for_a_moment_after_the_add() {
        assert_eq!(check_visibility(None), 0.0);
        assert_eq!(check_visibility(Some(0.0)), 0.0);
        assert_eq!(check_visibility(Some(1.0)), 1.0);
        assert_eq!(check_visibility(Some(1.65)), 0.0);
    }

    #[test]
    fn only_the_recent_adds_are_kept() {
        let ctx = Context::default();
        let mut adds = RecentAdds::default();
        adds.insert("innuendo", 1.0);
        adds.insert("bohemian", 2.5);
        adds.forget_old(3.0);
        assert!(adds.seconds_since(&ctx, "innuendo").is_none());
        assert!(adds.seconds_since(&ctx, "bohemian").is_some());
    }
}
