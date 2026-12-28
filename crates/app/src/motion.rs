//! The springs that follow `layout()`. Goals change at any time, positions and speeds never jump.

use std::collections::HashMap;
use std::time::Instant;

use ui::anim::MAX_STEP;
use ui::spring::{Spring, Tune};

use crate::layout::{self, Box2, Frame, Goals, POSTER_H, POSTER_W};
use crate::state::{State, View};

/// A poster that is on screen, or leaving it.
pub struct Poster {
    pub x: Spring,
    pub y: Spring,
    pub scale: Spring,
    pub opacity: Spring,
    pub caption: Spring,
    /// Removed once at rest.
    leaving: bool,
}

/// Where a poster comes from.
#[derive(Clone, Copy, PartialEq)]
enum Birth {
    /// From under the window, with the drawer.
    Rise,
    /// In place, growing: the list changed.
    Appear,
    /// Already there: it scrolled in.
    Rest,
}

impl Poster {
    fn new(goal: layout::Poster, birth: Birth, index: usize, f: Frame) -> Self {
        let tune = Tune::poster(index);
        let (y, scale, opacity) = match birth {
            Birth::Rise => (f.h + 68., goal.scale, 1.),
            Birth::Appear => (goal.y, goal.scale * 0.8, 0.),
            Birth::Rest => (goal.y, goal.scale, goal.opacity),
        };
        Self {
            x: Spring::px(goal.x, tune),
            y: Spring::px(y, tune),
            scale: Spring::unit(scale, tune),
            opacity: Spring::unit(opacity, tune),
            caption: Spring::unit(if birth == Birth::Rest { goal.caption } else { 0. }, tune),
            leaving: false,
        }
    }

    fn aim(&mut self, goal: layout::Poster) {
        self.x.goal = goal.x;
        self.y.goal = goal.y;
        self.scale.goal = goal.scale;
        self.opacity.goal = goal.opacity;
        self.caption.goal = goal.caption;
        self.leaving = false;
    }

    fn step(&mut self, dt: f32, reduced: bool) -> bool {
        let springs = [&mut self.x, &mut self.y, &mut self.scale, &mut self.opacity, &mut self.caption];
        // All of them step: `any` would stop at the first one that moves.
        springs.into_iter().map(|spring| spring.step(dt, reduced)).filter(|moving| *moving).count() > 0
    }
}

pub struct Motion {
    pub drawer: Spring,
    pub picture: [Spring; 5],
    pub info_x: Spring,
    pub info_y: Spring,
    pub info: Spring,
    pub actions_y: Spring,
    pub overview: Spring,
    pub rail_x: Spring,
    pub rail_w: Spring,
    pub rail_tab: Spring,
    pub rail_mark: Spring,
    pub clip: Spring,
    pub black: Spring,
    pub shade: Spring,
    pub wall_head: Spring,
    pub scene_head: Spring,
    pub back: Spring,
    pub next: Spring,
    pub find: Spring,
    pub hello: Spring,
    pub grip: Spring,
    pub page: Spring,
    pub sx: Spring,
    pub sy: Spring,
    /// How far the closed drawer is dragged: posters of the row ride on it.
    pub lift: Spring,
    pub posters: HashMap<usize, Poster>,
    pub frame: Frame,
    last: Option<Instant>,
    seen: Seen,
}

/// What the posters were aimed at last, to tell a scroll from a change of content.
#[derive(Default, PartialEq, Clone, Copy)]
struct Seen {
    open: bool,
    home: bool,
    version: u64,
}

impl Motion {
    pub fn new(state: &State, frame: Frame, aspect: f32) -> Self {
        let g = layout::layout(state, frame, aspect);
        let b = g.picture;
        let fade = |v| Spring::unit(v, Tune::FADE);
        let rail = |v| Spring::px(v, Tune::RAIL);
        let mut motion = Self {
            drawer: Spring::px(frame.h + 60., Tune::DRAWER),
            picture: [b.x, b.y, b.w, b.h, b.r].map(|v| Spring::px(v, Tune::PICTURE)),
            info_x: Spring::px(g.info_x, Tune::TITLE),
            info_y: Spring::px(g.info_y, Tune::TITLE),
            info: Spring::unit(g.info, Tune::TITLE),
            actions_y: Spring::px(g.actions_y, Tune::TITLE),
            overview: Spring::unit(g.overview, Tune::TITLE),
            rail_x: rail(-90.),
            rail_w: rail(g.rail_w),
            rail_tab: rail(g.rail_tab),
            rail_mark: rail(44.),
            clip: Spring::px(g.clip, Tune::DRAWER),
            black: fade(g.black),
            shade: fade(g.shade),
            wall_head: fade(g.wall_head),
            scene_head: fade(g.scene_head),
            back: fade(g.back),
            next: fade(g.next),
            find: fade(g.find),
            hello: fade(g.hello),
            grip: fade(g.grip),
            page: fade(g.page),
            sx: Spring::px(state.sx, Tune::SCROLL),
            sy: Spring::px(state.sy, Tune::SCROLL),
            lift: Spring::px(0., Tune::DRAWER),
            posters: HashMap::new(),
            frame,
            last: None,
            seen: Seen::default(),
        };
        motion.aim(state, frame, aspect);
        motion
    }

    /// The library was read again: see `State::renumber`.
    pub fn renumber(&mut self, to: impl Fn(usize) -> Option<usize>) {
        self.posters = self.posters.drain().filter_map(|(title, poster)| Some((to(title)?, poster))).collect();
    }

    /// Forgets the posters, to make the next ones come in with the drawer.
    pub fn restart(&mut self) {
        self.posters.clear();
        self.seen = Seen::default();
    }

    /// Points every spring at what `state` asks for.
    pub fn aim(&mut self, state: &State, frame: Frame, aspect: f32) {
        let resized = frame != self.frame;
        self.frame = frame;
        let g = layout::layout(state, frame, aspect);
        self.aim_parts(&g, resized);
        self.aim_posters(state, frame);
    }

    fn aim_parts(&mut self, g: &Goals, resized: bool) {
        let Box2 { x, y, w, h, r } = g.picture;
        for (spring, goal) in self.picture.iter_mut().zip([x, y, w, h, r]) {
            spring.goal = goal;
        }
        if (self.rail_tab.goal - g.rail_tab).abs() > 0.5 {
            // The mark stretches with the distance it covers.
            self.rail_mark.kick(((g.rail_tab - self.rail_tab.goal).abs() * 2.).min(240.));
        }
        for (spring, goal) in [
            (&mut self.drawer, g.drawer),
            (&mut self.info_x, g.info_x),
            (&mut self.info_y, g.info_y),
            (&mut self.info, g.info),
            (&mut self.actions_y, g.actions_y),
            (&mut self.overview, g.overview),
            (&mut self.rail_x, g.rail_x),
            (&mut self.rail_w, g.rail_w),
            (&mut self.rail_tab, g.rail_tab),
            (&mut self.clip, g.clip),
            (&mut self.black, g.black),
            (&mut self.shade, g.shade),
            (&mut self.wall_head, g.wall_head),
            (&mut self.scene_head, g.scene_head),
            (&mut self.back, g.back),
            (&mut self.next, g.next),
            (&mut self.find, g.find),
            (&mut self.hello, g.hello),
            (&mut self.grip, g.grip),
            (&mut self.page, g.page),
        ] {
            spring.goal = goal;
        }
        if resized {
            // The window follows the hand of the user: what fills it does too.
            for spring in self.picture.iter_mut().chain([&mut self.drawer, &mut self.info_y]) {
                spring.jump(spring.goal);
            }
        }
    }

    fn aim_posters(&mut self, s: &State, f: Frame) {
        let home = s.view == View::Home && !s.idle;
        let seen = Seen { open: s.open, home, version: s.list_version };
        let before = std::mem::replace(&mut self.seen, seen);
        self.sx.goal = if s.open { 0. } else { s.sx };
        self.sy.goal = if s.open { s.sy } else { 0. };
        for poster in self.posters.values_mut() {
            poster.leaving = true;
        }
        if home && s.open {
            let hot = s.hot.and_then(|t| s.list.iter().position(|&l| l == t));
            // What is on screen now, and what will be once the scroll has settled.
            let now = layout::visible(s.page, s.list.len(), self.sy.get(), f);
            let birth = if !before.home || !before.open {
                Birth::Rise
            } else if before.version != s.list_version {
                Birth::Appear
            } else {
                Birth::Rest
            };
            let first = now.start;
            for k in now {
                let goal = layout::page_poster(s.page, k, hot, s.recent_top, f);
                self.place(s.list[k], goal, birth, k - first, f);
            }
        } else if home {
            let birth = if before.home && !before.open { Birth::Rest } else { Birth::Rise };
            let now = layout::visible_row(s.row.len(), self.sx.get(), f);
            for k in now {
                let goal = layout::row_poster(k, s.focus, f);
                self.place(s.row[k], goal, birth, k, f);
            }
        } else if s.view == View::Title {
            self.place(s.current, layout::title_poster(f), Birth::Rise, 0, f);
        }
        let away = matches!(s.view, View::Play | View::End);
        for (_, poster) in self.posters.iter_mut().filter(|(_, p)| p.leaving) {
            poster.caption.goal = 0.;
            if home && s.open {
                poster.scale.goal = 0.8;
                poster.opacity.goal = 0.;
            } else {
                // They sink with the drawer.
                poster.y.goal = f.h + 78. + self.sy.goal;
                poster.scale.goal = 1.;
                poster.opacity.goal = if away { 0. } else { 1. };
            }
        }
    }

    fn place(&mut self, title: usize, goal: layout::Poster, birth: Birth, index: usize, f: Frame) {
        let (sx, sy) = (self.sx.get(), self.sy.get());
        let poster = self.posters.entry(title).or_insert_with(|| {
            let mut poster = Poster::new(goal, birth, index.min(30), f);
            if birth == Birth::Rise {
                // Written in the coordinates of the page: the scroll is taken out when it is drawn.
                poster.y.shift(sy);
                poster.x.shift(if goal.caption > 0. { sx } else { 0. });
            }
            poster
        });
        poster.aim(goal);
    }

    /// Advances to now. Returns whether something still moves.
    pub fn step(&mut self, state: &State, reduced: bool) -> bool {
        let now = Instant::now();
        let dt = self.last.map_or(0., |last| (now - last).as_secs_f32()).min(MAX_STEP);
        let moving = self.advance(state, dt, reduced);
        self.last = moving.then_some(now);
        moving
    }

    fn advance(&mut self, state: &State, dt: f32, reduced: bool) -> bool {
        let mut moving = false;
        let scrolling = self.sx.step(dt, reduced) | self.sy.step(dt, reduced);
        if scrolling {
            // Posters come and go with the scroll.
            self.aim_posters(state, self.frame);
        }
        for spring in self.picture.iter_mut().chain([
            &mut self.drawer,
            &mut self.info_x,
            &mut self.info_y,
            &mut self.info,
            &mut self.actions_y,
            &mut self.overview,
            &mut self.rail_x,
            &mut self.rail_w,
            &mut self.rail_tab,
            &mut self.rail_mark,
            &mut self.clip,
            &mut self.black,
            &mut self.shade,
            &mut self.wall_head,
            &mut self.scene_head,
            &mut self.back,
            &mut self.next,
            &mut self.find,
            &mut self.hello,
            &mut self.grip,
            &mut self.page,
            &mut self.lift,
        ]) {
            moving |= spring.step(dt, reduced);
        }
        let (sy, f) = (self.sy.get(), self.frame);
        let range = -WALL_MARGIN..f.h + WALL_MARGIN;
        self.posters.retain(|_, poster| {
            let still = poster.step(dt, reduced);
            moving |= still;
            // Far out of the window there is nothing to finish.
            let out = !range.contains(&(poster.y.get() - sy));
            !(poster.leaving && (!still || out))
        });
        moving | scrolling
    }

    pub fn picture(&self) -> Box2 {
        let [x, y, w, h, r] = [0, 1, 2, 3, 4].map(|i| self.picture[i].get());
        Box2 { x, y, w: w.max(1.), h: h.max(1.), r: r.max(0.) }
    }

    /// Where a poster is in the window.
    pub fn poster_box(&self, poster: &Poster) -> Box2 {
        let s = poster.scale.get().max(0.01);
        Box2 {
            x: poster.x.get() - self.sx.get(),
            y: poster.y.get() - self.sy.get() + self.lift.get(),
            w: POSTER_W * s,
            h: POSTER_H * s,
            r: 10. * s,
        }
    }

    /// The poster under a point of the window. Those that stand out come first.
    pub fn poster_at(&self, x: f32, y: f32) -> Option<usize> {
        let clip = self.drawer.get() + self.clip.get();
        if y < clip {
            return None;
        }
        let under = self.posters.iter().filter(|(_, p)| !p.leaving && p.opacity.get() > 0.5).filter(|(_, p)| {
            let b = self.poster_box(p);
            (b.x..b.x + b.w).contains(&x) && (b.y..b.y + b.h).contains(&y)
        });
        under.max_by(|a, b| a.1.scale.get().total_cmp(&b.1.scale.get())).map(|(&title, _)| title)
    }

    /// The hand holds the closed drawer: it follows exactly, and the posters with it.
    pub fn hold_drawer(&mut self, by: f32) {
        let top = self.drawer.goal;
        self.drawer.jump(top + by);
        self.drawer.goal = top;
        self.lift.jump(by);
    }

    /// The hand lets go at `velocity` pixels per second.
    pub fn release_drawer(&mut self, velocity: f32) {
        let lift = self.lift.get();
        self.lift.jump(0.);
        self.drawer.kick(velocity);
        for poster in self.posters.values_mut() {
            // Same place on screen, but carried by the poster itself: it has its own way to go now.
            let goal = poster.y.goal;
            poster.y.shift(lift);
            poster.y.goal = goal;
            poster.y.kick(velocity);
        }
    }
}

const WALL_MARGIN: f32 = 2. * layout::WALL_ROW;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Page;

    const F: Frame = Frame { w: 1440., h: 900. };
    const DT: f32 = 1. / 60.;

    fn state(count: usize) -> State {
        State { row: (0..count.min(40)).collect(), list: (0..count).collect(), ..Default::default() }
    }

    fn settle(m: &mut Motion, s: &State) {
        assert!((0..600).any(|_| !m.advance(s, DT, false)), "never at rest");
    }

    fn boxes(m: &Motion) -> HashMap<usize, Box2> {
        m.posters.iter().map(|(&t, p)| (t, m.poster_box(p))).collect()
    }

    #[test]
    fn opening_and_turning_back_never_jumps() {
        let mut s = state(100);
        let mut m = Motion::new(&s, F, 2.4);
        settle(&mut m, &s);
        let mut before = boxes(&m);
        let mut drawer = m.drawer.get();
        for i in 0..240 {
            if i % 11 == 0 {
                if s.open {
                    s.close_drawer()
                } else {
                    s.go(Page::Films)
                }
                m.aim(&s, F, 2.4);
            }
            m.advance(&s, DT, false);
            let now = boxes(&m);
            for (title, b) in &now {
                if let Some(a) = before.get(title) {
                    assert!((a.x - b.x).abs() < 130. && (a.y - b.y).abs() < 130., "poster {title}: {a:?} then {b:?}");
                }
            }
            assert!((drawer - m.drawer.get()).abs() < 80.);
            (before, drawer) = (now, m.drawer.get());
        }
    }

    #[test]
    fn letting_go_of_the_drawer_keeps_every_poster_in_place() {
        let mut s = state(100);
        let mut m = Motion::new(&s, F, 2.4);
        settle(&mut m, &s);
        m.hold_drawer(-200.);
        let held = boxes(&m);
        assert_eq!(m.drawer.get(), 468.);
        s.go(Page::Home);
        s.go(Page::Home);
        m.release_drawer(-900.);
        m.aim(&s, F, 2.4);
        for (title, b) in boxes(&m) {
            assert!(held.get(&title).is_none_or(|a| (a.y - b.y).abs() < 0.01), "poster {title}");
        }
    }

    #[test]
    fn scrolling_a_long_wall_keeps_few_posters() {
        let mut s = state(20_000);
        s.go(Page::Films);
        let mut m = Motion::new(&s, F, 2.4);
        for step in 0..300 {
            s.sy = (step * 400) as f32;
            m.aim(&s, F, 2.4);
            m.advance(&s, DT, false);
            assert!(m.posters.len() < 130, "{} posters at step {step}", m.posters.len());
        }
        settle(&mut m, &s);
        assert!(m.posters.len() <= 54, "{}", m.posters.len());
    }

    #[test]
    fn the_poster_travels_to_the_title_page() {
        let mut s = state(100);
        let mut m = Motion::new(&s, F, 2.4);
        settle(&mut m, &s);
        let from = boxes(&m)[&3];
        s.open_title(3);
        m.aim(&s, F, 2.4);
        assert_eq!(boxes(&m)[&3], from);
        settle(&mut m, &s);
        let b = boxes(&m);
        assert!((b[&3].x - 100.).abs() < 0.1 && (b[&3].y - 334.).abs() < 0.1 && (b[&3].w - 200.).abs() < 0.3);
        assert_eq!(b.len(), 1, "the others are gone");
    }
}
