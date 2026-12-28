//! Motion of controls that belongs to no screen: a thumb that slides, a tile that lifts. Screens never use this: their
//! motion comes from the state, through `layout()`.

use std::time::{Duration, Instant};

use gpui::{App, ElementId, Window};

use crate::spring::{Spring, Tune};

struct Moving {
    spring: Spring,
    last: Option<Instant>,
}

/// A spring that lives as long as the element `id` is drawn. It starts at rest on its first goal.
pub fn use_spring(id: impl Into<ElementId>, goal: f32, tune: Tune, window: &mut Window, cx: &mut App) -> f32 {
    let reduced = cx.reduce_motion();
    // Pixels and ratios share this one: 0.01 is invisible for both at the sizes in use.
    let state = window.use_keyed_state(id, cx, |_, _| Moving { spring: Spring::new(goal, tune, 0.01), last: None });
    let (value, moving) = state.update(cx, |state, _| {
        let now = Instant::now();
        let dt = state.last.map_or(0., |last| (now - last).as_secs_f32()).min(MAX_STEP);
        state.spring.goal = goal;
        let moving = state.spring.step(dt, reduced);
        state.last = moving.then_some(now);
        (state.spring.get(), moving)
    });
    if moving {
        window.request_animation_frame();
    }
    value
}

/// A frame never advances the motion by more than this, so that a stall does not become a jump.
pub const MAX_STEP: f32 = 0.04;

/// Something that comes in once and is not interrupted: text of a new title, lines of a new page.
#[derive(Clone, Copy, Debug)]
pub struct Entrance {
    start: Instant,
}

impl Entrance {
    pub fn now() -> Self {
        Self { start: Instant::now() }
    }

    /// Progress of the `index`-th line, from 0 to 1, eased.
    pub fn at(&self, index: usize, stagger_ms: u64, length_ms: u64) -> f32 {
        let since = self.start.elapsed().saturating_sub(Duration::from_millis(stagger_ms * index as u64));
        ease_out(since.as_secs_f32() / (length_ms as f32 / 1000.))
    }

    pub fn done(&self, after_ms: u64) -> bool {
        self.start.elapsed() > Duration::from_millis(after_ms)
    }
}

/// `cubic-bezier(.16, 1, .3, 1)`: leaves fast, lands softly.
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let bezier = |a: f32, b: f32, s: f32| {
        let r = 1. - s;
        3. * r * r * s * a + 3. * r * s * s * b + s * s * s
    };
    let (mut low, mut high) = (0., 1.);
    for _ in 0..16 {
        let middle = (low + high) / 2.;
        if bezier(0.16, 0.3, middle) < t { low = middle } else { high = middle }
    }
    bezier(1., 1., (low + high) / 2.)
}

#[cfg(test)]
mod tests {
    use super::ease_out;

    #[test]
    fn eases_from_start_to_end() {
        assert!(ease_out(0.).abs() < 0.001 && (ease_out(1.) - 1.).abs() < 0.001);
        assert!(ease_out(0.2) > 0.6, "most of the way is done early");
        assert!((0..100).all(|i| ease_out(i as f32 / 100.) <= ease_out((i + 1) as f32 / 100.) + 1e-4));
    }
}
