//! The home page of the drawer.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, IntoElement, Window, div, px};
use library::{Art, Title};
use ui::anim::use_spring;
use ui::art;
use ui::spring::Tune;
use ui::theme::{Type, over, theme};

use super::Screen;
use crate::data::{self, Home, Request, Soon};
use crate::i18n::{count, tr};
use crate::layout::{Frame, LEFT};

/// Top of each section, in the page. An empty one is not shown and takes no room.
#[derive(Default)]
pub struct Sections {
    pub resume: Option<f32>,
    pub recent: Option<f32>,
    pub lists: Option<f32>,
    pub short: Option<f32>,
    pub collections: Option<f32>,
    /// Top of the posters of `recent`.
    pub recent_top: f32,
    pub height: f32,
}

const FIRST: f32 = 30.;
const ROW: f32 = 68.;
const LISTED: usize = 3;
/// Cards: distance between two, and width.
const WIDE: (f32, f32) = (329., 313.);
const SMALL: (f32, f32) = (263., 248.);

pub fn sections(home: &Home, _: Frame) -> Sections {
    let mut y = FIRST;
    let mut take = |show: bool, height: f32| {
        show.then(|| {
            let top = y;
            y += height;
            top
        })
    };
    let rows = home.requests.len().max(home.soon.len()).min(LISTED);
    let resume = take(!home.resume.is_empty(), 292.);
    let recent = take(!home.recent.is_empty(), 306.);
    let lists = take(rows > 0, 80. + ROW * rows as f32);
    let short = take(!home.short.is_empty(), 266.);
    let collections = take(!home.collections.is_empty(), 282.);
    Sections { resume, recent, lists, short, collections, recent_top: recent.unwrap_or(0.) + 36., height: y }
}

impl Screen {
    pub(super) fn home_page(
        &self,
        opacity: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let f = self.motion.frame;
        let s = sections(&self.home, f);
        let fg = theme(cx).fg;
        let mut line = 0;
        let reduced = cx.reduce_motion();
        // Each block comes in a little after the one before.
        let mut block = |x: f32, y: f32, content: AnyElement| {
            let e = if reduced { 1. } else { self.page_in.at(line + 2, 18, 620) };
            line += 1;
            div().absolute().left(px(x)).top(px(y + 26. * (1. - e))).opacity(e).child(content).into_any_element()
        };
        let heading =
            |text: &str| div().section().text_color(fg).whitespace_nowrap().child(text.to_owned()).into_any_element();
        let mut out = Vec::new();
        if let Some(y) = s.resume {
            out.push(block(0., y, heading(tr("Reprendre", "Continue"))));
            for (i, &title) in self.home.resume.iter().take(f.cards(WIDE.0)).enumerate() {
                let film = &self.library.titles[title];
                let note = match film.is_series() && film.next.is_none() {
                    true => tr("Épisode en cours", "Episode in progress").into(),
                    false => data::left(film),
                };
                let card = self.card("resume", title, WIDE.1, note, true, window, cx);
                out.push(block(i as f32 * WIDE.0, y + 38., card));
            }
        }
        if let Some(y) = s.recent {
            out.push(block(0., y, heading(tr("Ajoutés récemment", "Recently added"))));
        }
        if let Some(y) = s.lists {
            let half = (f.content() - 60.) / 2.;
            // What is alone starts on the left.
            let right = if self.home.requests.is_empty() { 0. } else { half + 60. };
            if !self.home.requests.is_empty() {
                out.push(block(0., y, heading(tr("Tes demandes", "Your requests"))));
                let rows = self.home.requests.iter().take(LISTED).enumerate();
                let last = self.home.requests.len().min(LISTED) - 1;
                let rows = rows
                    .map(|(i, r)| opens(("request", i), r.title, self.request_row(r, i == last, window, cx), cx))
                    .collect::<Vec<_>>();
                out.push(block(0., y + 32., div().w(px(half)).children(rows).into_any_element()));
            }
            if !self.home.soon.is_empty() {
                out.push(block(right, y, heading(tr("Bientôt", "Coming soon"))));
                let last = self.home.soon.len().min(LISTED) - 1;
                let rows = self.home.soon.iter().take(LISTED).enumerate();
                let rows = rows
                    .map(|(i, r)| opens(("soon", i), r.title, self.soon_row(r, i == last, window, cx), cx))
                    .collect::<Vec<_>>();
                out.push(block(right, y + 32., div().w(px(half)).children(rows).into_any_element()));
            }
        }
        if let Some(y) = s.short {
            out.push(block(0., y, heading(tr("Moins de 1 h 45, pour ce soir", "Under 1h 45m, for tonight"))));
            for (i, &title) in self.home.short.iter().take(f.cards(SMALL.0)).enumerate() {
                let note = data::ends(self.library.titles[title].minutes);
                let card = self.card("short", title, SMALL.1, note, false, window, cx);
                out.push(block(i as f32 * SMALL.0, y + 38., card));
            }
        }
        if let Some(y) = s.collections {
            out.push(block(0., y, heading(tr("Collections", "Collections"))));
            for (i, c) in self.home.collections.iter().take(f.cards(WIDE.0)).enumerate() {
                let t = theme(cx);
                let posters = c.titles.iter().take(3).map(|&title| {
                    let image =
                        self.library.titles[title].poster.as_ref().and_then(|a| art::get(a, 200., 300., window, cx));
                    div().w(px(101.)).h(px(151.)).child(art::cover(image, 9., &t))
                });
                let films = c.titles.iter().all(|&title| !self.library.titles[title].is_series());
                let card = div()
                    .id(("collection-card", i))
                    .debug_selector(|| format!("collection-card-{i}"))
                    .role(gpui::accesskit::Role::Button)
                    .aria_label(c.name.clone())
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !this.dragged() {
                            this.open_collection(i, window, cx);
                        }
                    }))
                    .w(px(WIDE.1))
                    .child(div().flex().gap(px(5.)).children(posters.collect::<Vec<_>>()))
                    .child(div().mt(px(10.)).medium(14.5).text_color(t.fg).truncate().child(c.name.clone()))
                    .child(div().body(13.5).text_color(t.muted).child(count(
                        c.titles.len(),
                        if films { ("film", "movie") } else { ("titre", "title") },
                        if films { ("films", "movies") } else { ("titres", "titles") },
                    )));
                out.push(block(i as f32 * WIDE.0, y + 38., card.into_any_element()));
            }
        }
        div()
            .absolute()
            .left(px(LEFT))
            .top(px(-self.motion.sy.get()))
            .w(px(f.content()))
            .h(px(s.height))
            .opacity(opacity)
            .children(out)
    }

    /// A still with the name of the title under it.
    #[allow(clippy::too_many_arguments)]
    fn card(
        &self,
        group: &'static str,
        title: usize,
        width: f32,
        note: String,
        bar: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme(cx);
        let film = &self.library.titles[title];
        let height = (width * 0.5625).round();
        let image = still(film).and_then(|a| art::get(a, width, height, window, cx));
        let hovered = window.use_keyed_state((group, title * 2), cx, |_, _| false);
        let goal = if *hovered.read(cx) { 1.025 } else { 1. };
        let grow = use_spring((group, title * 2 + 1), goal, Tune::PANEL, window, cx);
        let (dx, dy) = (width * (grow - 1.) / 2., height * (grow - 1.) / 2.);
        div()
            .id((group, title))
            .debug_selector(|| format!("{group}-{title}"))
            .role(gpui::accesskit::Role::Button)
            .aria_label(film.title.clone())
            .w(px(width))
            .cursor_pointer()
            .on_hover(move |on, _, cx| {
                hovered.update(cx, |hovered, cx| {
                    *hovered = *on;
                    cx.notify();
                })
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if !this.dragged() {
                    this.open_title(title, window, cx);
                }
            }))
            .child(
                div().relative().w(px(width)).h(px(height)).child(
                    div()
                        .absolute()
                        .left(px(-dx))
                        .top(px(-dy))
                        .w(px(width + 2. * dx))
                        .h(px(height + 2. * dy))
                        .child(art::cover(image, 14., &t))
                        .when(bar, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .left(px(12.))
                                    .right(px(12.))
                                    .bottom(px(12.))
                                    .h(px(4.))
                                    .rounded(px(2.))
                                    .bg(over::track())
                                    .child(
                                        div()
                                            .h_full()
                                            .w(gpui::relative(film.progress))
                                            .rounded(px(2.))
                                            .bg(over::text()),
                                    ),
                            )
                        }),
                ),
            )
            .child(div().mt(px(10.)).medium(14.5).text_color(t.fg).truncate().child(film.title.clone()))
            .child(div().body(13.5).text_color(t.muted).truncate().child(note))
            .into_any_element()
    }

    fn row_of(&self, art: Option<&Art>, last: bool, window: &Window, cx: &Context<Self>) -> gpui::Div {
        let t = theme(cx);
        let image = art.and_then(|a| art::get(a, 200., 300., window, cx));
        div()
            .relative()
            .flex()
            .items_center()
            .gap(px(14.))
            .h(px(ROW))
            .w_full()
            .when(!last, |d| d.border_b_1().border_color(t.line))
            .child(div().flex_none().w(px(36.)).h(px(54.)).child(art::cover(image, 6., &t)))
    }

    pub(super) fn request_row(&self, r: &Request, last: bool, window: &Window, cx: &Context<Self>) -> gpui::Div {
        let t = theme(cx);
        self.row_of(r.art.as_ref(), last, window, cx)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().medium(14.5).text_color(t.fg).truncate().child(r.name.clone()))
                    .child(div().body(14.5).text_color(t.muted).truncate().child(r.status.clone()))
                    .children(r.done.map(|done| {
                        div()
                            .mt(px(8.))
                            .h(px(4.))
                            .w(px(240.))
                            .rounded(px(2.))
                            .bg(t.tile)
                            .child(div().h_full().w(gpui::relative(done.clamp(0., 1.))).rounded(px(2.)).bg(t.fg))
                    })),
            )
            .children(r.done.map(|done| {
                div()
                    .mono(12.5)
                    .font_weight(FontWeight::NORMAL)
                    .text_color(t.muted)
                    .child(format!("{:.0} %", done * 100.))
            }))
    }

    fn soon_row(&self, r: &Soon, last: bool, window: &Window, cx: &Context<Self>) -> gpui::Div {
        let t = theme(cx);
        self.row_of(r.art.as_ref(), last, window, cx)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().medium(14.5).text_color(t.fg).truncate().child(r.name.clone()))
                    .child(div().body(14.5).text_color(t.muted).truncate().child(r.note.clone())),
            )
            .child(div().flex_none().body(14.5).text_color(t.muted).child(r.date.clone()))
    }
}

/// A row that opens the page of its title, when the library has it.
pub(super) fn opens(
    id: (&'static str, usize),
    title: Option<usize>,
    row: gpui::Div,
    cx: &mut Context<Screen>,
) -> AnyElement {
    let Some(title) = title else { return row.into_any_element() };
    row.id(id)
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, window, cx| {
            if !this.dragged() {
                this.open_title(title, window, cx);
            }
        }))
        .into_any_element()
}

/// The scene where the film was left, or one from its middle.
fn still(film: &Title) -> Option<&Art> {
    let at = if film.progress > 0. { film.progress } else { 0.45 };
    let near = |s: &&library::Scene| ((s.at - at).abs() * 1000.) as u32;
    film.scenes.iter().min_by_key(near).map(|s| &s.image).or(film.backdrop.as_ref())
}
