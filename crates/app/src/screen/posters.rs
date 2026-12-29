//! Posters: in the row, in a page of the drawer or travelling between them.

use gpui::prelude::*;
use gpui::{AnyElement, Context, IntoElement, Window, div, px};
use ui::art;
use ui::line;
use ui::theme::{Type, over, theme};

use super::Screen;
use crate::layout::{self, POSTER_H};
use crate::motion::Poster;
use crate::state::{Page, View};

/// Posters are decoded once, at their largest size: the one of the title page.
const DECODED: (f32, f32) = (200., 300.);

impl Screen {
    pub(super) fn posters(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let f = self.motion.frame;
        // What goes under the edge of the open drawer is hidden by it.
        let top = (self.motion.drawer.get() + self.motion.clip.get()).max(0.);
        let mut shown: Vec<(usize, &Poster)> =
            self.motion.posters.iter().map(|(&title, poster)| (title, poster)).collect();
        // The ones that stand out are above, and the order never depends on the map.
        let above = |title| self.state.view == View::Title && title == self.state.current;
        shown.sort_by(|(a, p), (b, q)| {
            above(*a).cmp(&above(*b)).then(p.scale.get().total_cmp(&q.scale.get())).then(b.cmp(a))
        });
        let posters: Vec<AnyElement> =
            shown.into_iter().filter_map(|(title, poster)| self.poster(title, poster, top, window, cx)).collect();
        div().absolute().left_0().top(px(top)).w(px(f.w)).h(px((f.h - top).max(0.))).overflow_hidden().children(posters)
    }

    fn poster(
        &self,
        title: usize,
        poster: &Poster,
        top: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let f = self.motion.frame;
        let t = theme(cx);
        let b = self.motion.poster_box(poster);
        let opacity = poster.opacity.alpha();
        if opacity < 0.02 || b.x > f.w || b.x + b.w < 0. || b.y > f.h || b.y + b.h + 40. < top {
            return None;
        }
        let film = self.library.titles.get(title)?;
        let s = poster.scale.get();
        let image = film.poster.as_ref().and_then(|a| art::get(a, DECODED.0, DECODED.1, window, cx));
        let missing = image.is_none() && poster.caption.alpha() < 0.5;
        let caption = poster.caption.alpha();
        let wide =
            if matches!(self.shown, Page::Person | Page::Collections) { layout::SHELF_W } else { layout::POSTER_W };
        let bar = (film.progress > 0.).then(|| {
            let (inset, height) = (8. * s, 4. * s);
            div()
                .absolute()
                .left(px(inset))
                .bottom(px(inset))
                .w(px(b.w - 2. * inset))
                .h(px(height))
                .rounded(px(height / 2.))
                .bg(over::track())
                .child(div().h_full().w(gpui::relative(film.progress)).rounded(px(height / 2.)).bg(over::text()))
        });
        let element = div()
            .absolute()
            .left(px(b.x))
            .top(px(b.y - top))
            .w(px(b.w))
            .h(px(b.h))
            .opacity(opacity)
            .child(
                div()
                    .size_full()
                    // What cannot be played now steps back.
                    .when(self.offline && film.file.is_none(), |d| d.opacity(0.28))
                    .child(art::cover(image, b.r, &t)),
            )
            // Without artwork the title says what it is.
            .when(missing, |d| {
                d.child(div().absolute().inset_0().p(px(12.)).medium(14.).text_color(t.muted).child(film.title.clone()))
            })
            .children(bar)
            .when(caption > 0.02, |d| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(POSTER_H * s + 9.))
                        .opacity(caption)
                        // A hair more than the poster: a title that just fits is not cut.
                        .child(line::medium(film.title.clone().into(), 13., wide + 6., t.fg.into())),
                )
            });
        Some(element.into_any_element())
    }
}
