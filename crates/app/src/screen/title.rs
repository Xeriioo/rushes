//! The page of a title: its scenes, people, episodes and details. And the page of somebody.

use std::collections::HashMap;

use gpui::prelude::*;
use gpui::{AnyElement, Context, IntoElement, Task, Window, div, px};
use library::db::Mark;
use library::model::Kind;
use library::sheet::{Episode, Person, SeasonState};
use library::{Art, Sheet, Title, sync};
use silo::types::MediaRequestCreate;
use ui::theme::{Type, over, theme};
use ui::{Button, Look, Segments, art, line};

use super::Screen;
use super::film::episode_of;
use crate::data;
use crate::i18n::{count, tr};
use crate::layout::{self, CARD_H, CARD_W, FACE_H, FACE_W, LEFT};
use crate::state::{Page, Strip, Tab, View};

/// More seasons than this are named by their number alone.
const NAMED_SEASONS: usize = 8;

/// The page of a title as far as it is known.
#[derive(Default)]
pub(super) struct Open {
    pub sheet: Sheet,
    /// Everything there is to know was read: tabs will not come and go.
    ready: bool,
    /// What the cards show, to tell when they change.
    cards: (String, Option<Tab>, u32),
    pub person: Person,
    /// Something of it plays as soon as its episodes are known.
    pub play: bool,
    /// The strip was opened over the film: it only has scenes, even while it leaves.
    pub strip: bool,
    /// Season being asked for.
    asking: Option<u32>,
    /// What the server is told, one request at a time per title and mark, and where the user wants it.
    marking: HashMap<(String, Mark), bool>,
    /// The disk read again. Apart from the reading that waits for the server, which it must not stop.
    again: Option<Task<()>>,
}

impl Screen {
    /// The title whose page is open, or whose page would open.
    fn film(&self) -> Option<&Title> {
        self.library.titles.get(self.state.current)
    }

    /// Reads the page of the current title: what is on disk at once, then what the server says.
    pub(super) fn read_sheet(&mut self, cx: &mut Context<Self>) {
        self.read(true, cx);
    }

    /// The database changed: only the disk is read.
    pub(super) fn read_again(&mut self, cx: &mut Context<Self>) {
        if self.page.ready {
            self.read(false, cx);
        }
    }

    fn read(&mut self, ask: bool, cx: &mut Context<Self>) {
        let Some(title) = self.film().cloned() else { return };
        if self.page.sheet.id != title.id {
            self.page.sheet = Sheet { id: title.id.clone(), ..Default::default() };
            self.page.ready = false;
        }
        let Some(backend) = &self.backend else {
            if let Some(sheet) = self.library.sheets.get(&title.id) {
                (self.page.sheet, self.page.ready) = (sheet.clone(), true);
            }
            return;
        };
        let Some(db) = backend.db() else { return };
        let client = backend.client.clone().filter(|_| ask && !self.offline);
        let read = {
            let title = title.clone();
            move |db: library::Db| async move {
                let read = tokio::task::spawn_blocking(move || db.sheet(&title)).await;
                read.map_err(|e| e.to_string()).and_then(|r| r.map_err(|e| e.to_string()))
            }
        };
        let first = backend.run(read.clone()(db.clone()));
        let second = client.zip(title.silo.clone()).map(|(client, id)| {
            let kind = title.kind;
            backend.run(async move {
                if let Err(error) = sync::sheet(&client, &db, &id, kind).await {
                    log::warn!("the page of a title is not up to date: {error}");
                }
                read(db).await
            })
        });
        // A title that was never read has no director and no logo yet: the library has them once the page is read.
        let unknown = title.by.is_empty();
        let reading = cx.spawn(async move |this, cx| {
            let alone = second.is_none();
            if let Some(sheet) = first.await {
                let known = this.update(cx, |this, cx| this.set_sheet(sheet, alone, cx));
                if known.is_err() {
                    return;
                }
            }
            let Some(second) = second else { return };
            if let Some(sheet) = second.await {
                _ = this.update(cx, |this, cx| {
                    this.set_sheet(sheet, true, cx);
                    if let Some(backend) = this.backend.as_ref().filter(|_| unknown) {
                        backend.show_again();
                    }
                });
            }
        });
        if ask {
            self.reading = reading;
        } else {
            self.page.again = Some(reading);
        }
    }

    fn set_sheet(&mut self, sheet: Result<Sheet, String>, last: bool, cx: &mut Context<Self>) {
        match sheet {
            Ok(sheet) if sheet.id == self.page.sheet.id => {
                self.page.ready = last || sheet.read;
                self.page.sheet = sheet;
            }
            Ok(_) => return,
            Err(error) => {
                log::error!("{error}");
                self.page.ready |= last;
            }
        }
        self.changed(cx);
    }

    /// The tabs of a film. Series have seasons instead.
    fn tabs(&self) -> Vec<Tab> {
        let sheet = &self.page.sheet;
        if !self.page.ready || self.film().is_none_or(Title::is_series) {
            return Vec::new();
        }
        let mut tabs = vec![Tab::Details];
        if !sheet.cast.is_empty() {
            tabs.insert(0, Tab::Cast);
        }
        if !sheet.scenes.is_empty() {
            tabs.insert(0, Tab::Scenes);
        }
        tabs
    }

    pub(super) fn tab(&self) -> Option<Tab> {
        if self.state.view == View::Play {
            return Some(Tab::Scenes).filter(|tab| self.tabs().contains(tab));
        }
        let tabs = self.tabs();
        self.state.tab.filter(|tab| tabs.contains(tab)).or(tabs.first().copied())
    }

    /// The season on screen: the one chosen, the one to go on with, or the first there is.
    fn season(&self) -> Option<&library::sheet::Season> {
        let seasons = &self.page.sheet.seasons;
        let named = |number: u32| seasons.iter().find(|s| s.number == number);
        let next = self.film().and_then(|f| f.next.as_ref()).map(|n| n.season);
        let here = || seasons.iter().find(|s| s.state == SeasonState::Here);
        self.state.season.and_then(named).or_else(|| next.and_then(named)).or_else(here).or(seasons.first())
    }

    pub(super) fn episodes(&self) -> impl Iterator<Item = &Episode> {
        let season = self.season().map(|s| s.number);
        self.page.sheet.episodes.iter().filter(move |e| Some(e.season) == season)
    }

    /// Counts the cards again. Called when anything they depend on may have changed.
    pub(super) fn refresh_cards(&mut self) {
        let Some(film) = self.film() else { return };
        let (series, next) = (film.is_series(), film.next.clone());
        if film.id != self.page.sheet.id {
            return;
        }
        let tab = self.tab();
        let season = self.season().map_or(0, |s| s.number);
        let count = match tab {
            _ if series => self.episodes().count(),
            Some(Tab::Scenes) => self.page.sheet.scenes.len(),
            Some(Tab::Cast) => self.page.sheet.cast.len(),
            _ => 0,
        };
        let cards = (self.page.sheet.id.clone(), tab, season);
        let mut strip = Strip { count, people: tab == Some(Tab::Cast), ..self.state.strip };
        if cards != self.page.cards {
            self.page.cards = cards;
            strip.version += 1;
        }
        let f = self.motion.frame;
        let fresh = strip.version != self.state.strip.version || self.state.strip.count == 0;
        if fresh && series && self.state.tx == 0. && next.as_ref().is_some_and(|n| n.season == season) {
            // The episode to go on with is in view.
            let at = self.episodes().position(|e| Some(&e.id) == next.as_ref().map(|n| &n.id)).unwrap_or(0);
            let step = layout::card_step(false);
            if (at + 1) as f32 * step > f.content() {
                self.state.tx = (at as f32 - 1.) * step;
            }
        }
        self.state.strip = strip;
        if self.page.ready || count > 0 {
            self.state.tx = self.state.tx.clamp(0., layout::cards_max(strip, f));
        }
    }

    pub(super) fn scroll_cards(&mut self, by: f32, cx: &mut Context<Self>) {
        self.state.tx = (self.state.tx + by).clamp(0., layout::cards_max(self.state.strip, self.motion.frame));
        self.changed(cx);
    }

    /// Moves the lifted card with the arrows, and keeps it in view.
    pub(super) fn walk_cards(&mut self, forward: bool, cx: &mut Context<Self>) {
        let strip = self.state.strip;
        if strip.count == 0 {
            return;
        }
        let at = match (self.state.hot_card, forward) {
            (None, _) => 0,
            (Some(k), true) => (k + 1).min(strip.count - 1),
            (Some(k), false) => k.saturating_sub(1),
        };
        self.state.hot_card = Some(at);
        let (step, f) = (layout::card_step(strip.people), self.motion.frame);
        let left = at as f32 * step;
        let edge = left + step - f.content();
        self.state.tx = self.state.tx.min(left).max(edge).clamp(0., layout::cards_max(strip, f));
        self.changed(cx);
    }

    /// Whether the episodes of this title are not known yet.
    pub(super) fn unread(&self) -> bool {
        !self.page.ready
    }

    pub(super) fn open_card(&mut self, k: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(film) = self.film() else { return };
        let playable = self.playable(film);
        if film.is_series() {
            let Some(what) = self.episodes().nth(k).filter(|_| playable).map(|e| episode_of(film, e)) else { return };
            if self.playing.as_ref().is_some_and(|p| p.what == what) {
                return self.show_scenes(false, cx);
            }
            self.fly(k);
            return self.play(what, None, window, cx);
        }
        if self.tab() == Some(Tab::Scenes) {
            let Some(at) = self.page.sheet.scenes.get(k).map(|s| f64::from(s.at)) else { return };
            self.fly(k);
            if let Some(length) = self.playing.as_ref().map(|p| p.duration()) {
                self.show_scenes(false, cx);
                self.seek(at * length, cx);
            } else if let Some(what) = self.what(self.state.current).filter(|_| playable) {
                let at = at * f64::from(what.minutes) * 60.;
                self.play(what, Some(at), window, cx);
            } else {
                self.flight = None;
            }
        } else if self.tab() == Some(Tab::Cast)
            && let Some(member) = self.page.sheet.cast.get(k)
        {
            let id = member.id.clone();
            self.page.person =
                Person { id: id.clone(), name: member.name.clone(), photo: member.photo.clone(), titles: vec![] };
            self.state.open_person(id);
            self.read_person(cx);
            self.changed(cx);
        }
    }

    /// Reads whose page is open, from the disk and then from the server.
    pub(super) fn read_person(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.state.person.clone() else { return };
        let Some(backend) = &self.backend else {
            self.page.person = self.library.person(&id).unwrap_or_default();
            return;
        };
        let Some(db) = backend.db() else { return };
        let read = {
            let id = id.clone();
            move |db: library::Db| async move { tokio::task::spawn_blocking(move || db.person(&id)).await.ok()?.ok()? }
        };
        let first = backend.run(read.clone()(db.clone()));
        let second = backend.client.clone().filter(|_| !self.offline).map(|client| {
            backend.run(async move {
                if let Err(error) = sync::person(&client, &db, &id).await {
                    log::warn!("the titles of a person are not up to date: {error}");
                }
                read(db).await
            })
        });
        self.reading = cx.spawn(async move |this, cx| {
            let set = |this: &mut Self, person: Option<Option<Person>>, cx: &mut Context<Self>| {
                let Some(person) = person.flatten() else { return };
                if this.state.person.as_ref() == Some(&person.id) {
                    this.page.person = person;
                    this.changed(cx);
                }
            };
            let person = first.await;
            _ = this.update(cx, |this, cx| set(this, person, cx));
            let Some(second) = second else { return };
            let person = second.await;
            _ = this.update(cx, |this, cx| set(this, person, cx));
        });
    }

    // ---- marks and requests --------------------------------------------------------------

    /// Turns a mark of the current title on or off. It shows at once, and goes back if the server says no.
    pub(super) fn mark(&mut self, mark: Mark, cx: &mut Context<Self>) {
        let current = self.state.current;
        let Some(title) = self.library.titles.get_mut(current) else { return };
        let before = title.clone();
        let flag = match mark {
            Mark::Wanted => &mut title.wanted,
            Mark::Liked => &mut title.liked,
            Mark::Seen => &mut title.seen,
        };
        *flag = !*flag;
        let on = *flag;
        if mark == Mark::Seen {
            title.progress = 0.;
            title.next = None;
        }
        cx.notify();
        let Some(backend) = &self.backend else { return };
        let (Some(client), Some(db), Some(id)) = (backend.client.clone(), backend.db(), before.silo.clone()) else {
            return;
        };
        // A request is on its way: the next one leaves after it, if it is still needed.
        if self.page.marking.insert((id.clone(), mark), on).is_none() {
            self.send_mark(client, db, id, before, mark, on, cx);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn send_mark(
        &mut self,
        client: silo::Client,
        db: library::Db,
        id: String,
        before: Title,
        mark: Mark,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = &self.backend else { return };
        let sent = {
            let (client, db, id) = (client.clone(), db.clone(), id.clone());
            backend.run(async move {
                match mark {
                    Mark::Wanted => client.set_watchlist(&id, on).await,
                    Mark::Liked => client.set_favorite(&id, on).await,
                    Mark::Seen => client.set_watched(&id, on).await,
                }?;
                let kept = tokio::task::spawn_blocking(move || db.mark(&id, mark, on)).await;
                if let Ok(Err(error)) = kept {
                    log::error!("{error}");
                }
                Ok::<_, silo::Error>(())
            })
        };
        cx.spawn(async move |this, cx| {
            let sent = sent.await;
            _ = this.update(cx, |this, cx| {
                let wanted = this.page.marking.remove(&(id.clone(), mark)).unwrap_or(on);
                match sent {
                    Some(Ok(())) if wanted != on => {
                        this.page.marking.insert((id.clone(), mark), wanted);
                        this.send_mark(client, db, id, before, mark, wanted, cx);
                    }
                    Some(Err(error)) => {
                        log::warn!("a mark was refused: {error}");
                        if wanted == on {
                            this.unmark(&before, mark, !on);
                        }
                        this.complain(tr("Silo n’a pas enregistré. Réessaie.", "Silo did not save it. Try again."), cx);
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }

    /// Puts one mark back. The others may have changed since.
    fn unmark(&mut self, before: &Title, mark: Mark, was: bool) {
        let Some(k) = self.library.find(&before.id) else { return };
        let title = &mut self.library.titles[k];
        match mark {
            Mark::Wanted => title.wanted = was,
            Mark::Liked => title.liked = was,
            Mark::Seen => {
                title.seen = was;
                (title.progress, title.next) = (before.progress, before.next.clone());
            }
        }
    }

    /// Asks for a season. This may start a download: only ever on a click.
    fn request_season(&mut self, season: u32, cx: &mut Context<Self>) {
        if self.page.asking.is_some() {
            return;
        }
        let Some(film) = self.film().cloned() else { return };
        let Some(backend) = &self.backend else { return self.asked(&film.id, season, cx) };
        let (Some(client), Some(db), Some(id)) = (backend.client.clone(), backend.db(), film.silo.clone()) else {
            return;
        };
        self.page.asking = Some(season);
        cx.notify();
        let title = film.clone();
        let sent = backend.run(async move {
            let tmdb = db.tmdb(&id).ok().flatten().and_then(|t| t.parse().ok()).ok_or(silo::Error::NotSilo)?;
            let wanted = MediaRequestCreate {
                media_type: "series".into(),
                tmdb_id: tmdb,
                title: title.title,
                year: Some(title.year).filter(|y| *y > 0),
                poster_path: None,
                seasons: vec![season],
            };
            match client.request(&wanted).await {
                Ok(_) => {}
                // One request at a time per series. It may be this very one, whose answer was lost.
                Err(error @ silo::Error::Refused { status: 409, .. }) => {
                    let known = client.request_detail("series", &tmdb.to_string()).await?;
                    if !known.seasons.iter().any(|s| s.season_number == season && s.requested) {
                        return Err(error);
                    }
                }
                Err(error) => return Err(error),
            }
            if let Err(error) = db.ask(&id, season) {
                log::error!("{error}");
            }
            Ok::<_, silo::Error>(())
        });
        cx.spawn(async move |this, cx| {
            let sent = sent.await;
            _ = this.update(cx, |this, cx| {
                this.page.asking = None;
                match sent {
                    Some(Ok(())) => this.asked(&film.id, season, cx),
                    Some(Err(error)) => {
                        log::warn!("a request was refused: {error}");
                        let text = match error {
                            silo::Error::Refused { status: 409, .. } => {
                                tr("Cette série a déjà une demande en cours.", "This series already has a request.")
                            }
                            _ => tr("La demande n’est pas partie. Réessaie.", "Request not sent. Try again."),
                        };
                        this.complain(text, cx);
                    }
                    None => {}
                }
            });
        })
        .detach();
    }

    fn asked(&mut self, title: &str, season: u32, cx: &mut Context<Self>) {
        if self.page.sheet.id == title
            && let Some(season) = self.page.sheet.seasons.iter_mut().find(|s| s.number == season)
        {
            season.state = SeasonState::Requested;
        }
        self.changed(cx);
    }

    // ---- drawing -------------------------------------------------------------------------

    /// What the drawer shows under a title, except the cards.
    pub(super) fn title_low(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let opacity = self.motion.scene_head.alpha();
        let film = self.film().filter(|f| opacity > 0.02 && f.id == self.page.sheet.id)?;
        let t = theme(cx);
        let screen = cx.entity().downgrade();
        let mut low =
            div().absolute().left(px(LEFT)).top_0().w(px(self.motion.frame.content())).h_full().opacity(opacity);
        let head = |segments: Segments| div().absolute().left_0().top(px(20.)).flex().child(segments);
        if self.page.strip && !film.is_series() {
            let head = div().absolute().left_0().top(px(27.)).medium(16.).text_color(t.fg);
            return Some(low.child(head.child(tr("Scènes", "Scenes").to_owned())).into_any_element());
        }
        if film.is_series() {
            let seasons = &self.page.sheet.seasons;
            let current = self.season()?;
            let at = seasons.iter().position(|s| s.number == current.number).unwrap_or(0);
            let named = seasons.len() <= NAMED_SEASONS;
            let names: Vec<String> = seasons.iter().map(|s| season_name(s.number, named)).collect();
            low = low.child(head(Segments::new("seasons", names, at, move |i, _, cx| {
                _ = screen.update(cx, |this, cx| {
                    this.state.season = this.page.sheet.seasons.get(i).map(|s| s.number);
                    (this.state.tx, this.state.hot_card) = (0., None);
                    this.changed(cx);
                });
            })));
            let (number, state) = (current.number, current.state);
            let text = match state {
                SeasonState::Here => return Some(low.into_any_element()),
                SeasonState::Requested => format!("{} {}", season_name(number, true), tr("demandée", "requested")),
                SeasonState::Missing if crate::i18n::french() => format!("La saison {number} n’est pas sur Silo"),
                SeasonState::Missing => format!("Season {number} is not on Silo"),
            };
            low = low.child(div().absolute().left_0().top(px(98.)).body(16.).text_color(t.fg).child(text));
            if state == SeasonState::Missing {
                let ask = Button::new("ask", Look::Primary)
                    .label(tr("Demander", "Request"))
                    .disabled(self.offline || self.page.asking.is_some())
                    .on_click(cx.listener(move |this, _, _, cx| this.request_season(number, cx)));
                low = low.child(div().absolute().left_0().top(px(132.)).child(ask));
            }
            return Some(low.into_any_element());
        }
        let tabs = self.tabs();
        let tab = self.tab()?;
        let names = tabs.iter().map(|tab| match tab {
            Tab::Scenes => tr("Scènes", "Scenes"),
            Tab::Cast => tr("Distribution", "Cast"),
            Tab::Details => tr("Détails", "Details"),
        });
        let at = tabs.iter().position(|t| *t == tab).unwrap_or(0);
        let names: Vec<&'static str> = names.collect();
        low = low.child(head(Segments::new("tabs", names, at, move |i, _, cx| {
            _ = screen.update(cx, |this, cx| {
                this.state.tab = this.tabs().get(i).copied();
                (this.state.tx, this.state.hot_card) = (0., None);
                this.changed(cx);
            });
        })));
        if tab == Tab::Details {
            let width = (self.motion.frame.content() + 32.) / 4.;
            let facts =
                data::details(film, &self.page.sheet.facts).into_iter().enumerate().map(|(i, (name, value))| {
                    div()
                        .absolute()
                        .left(px((i % 4) as f32 * width))
                        .top(px(70. + 60. * (i / 4) as f32))
                        .w(px(width - 32.))
                        .child(div().body(13.5).text_color(t.muted).child(name))
                        .child(div().mt(px(3.)).medium(14.5).text_color(t.fg).truncate().child(value))
                });
            low = low.children(facts);
        }
        Some(low.into_any_element())
    }

    /// The cards under a title. They come from under the window, as posters do.
    pub(super) fn cards(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let f = self.motion.frame;
        let shown = |k: usize| {
            let (x, y) = (self.motion.card_x(k), self.motion.cards[k].y.get());
            (x < f.w && x + CARD_W > 0. && y < f.h).then_some((k, x, y, self.motion.cards[k].scale.get()))
        };
        let places: Vec<_> = (0..self.motion.cards.len()).filter_map(shown).collect();
        let sheet = &self.page.sheet;
        if self.state.strip.people {
            let faces =
                places.into_iter().filter_map(|(k, x, y, s)| Some(face(sheet.cast.get(k)?, x, y, s, window, cx)));
            return faces.collect();
        }
        let minutes = self.film().map_or(0., |f| f.minutes);
        let episodes: Vec<&Episode> = self.episodes().collect();
        let cards = places.into_iter().filter_map(|(k, x, y, s)| {
            if let Some(e) = episodes.get(k) {
                let progress = if e.seen { 1. } else { e.progress };
                return Some(still(
                    e.image.as_ref(),
                    format!("{}. {}", e.number, e.name),
                    progress,
                    x,
                    y,
                    s,
                    window,
                    cx,
                ));
            }
            let scene = sheet.scenes.get(k)?;
            Some(still(Some(&scene.image), library::text::clock(scene.at * minutes * 60.), 0., x, y, s, window, cx))
        });
        cards.collect()
    }

    pub(super) fn person_page(&self, opacity: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let person = &self.page.person;
        let titles = &self.state.starring;
        let films = titles.iter().filter_map(|&k| self.library.titles.get(k)).all(|t| t.kind == Kind::Film);
        let (one, many) =
            if films { (("film", "movie"), ("films", "movies")) } else { (("titre", "title"), ("titres", "titles")) };
        let note = format!("{} {}", count(titles.len(), one, many), tr("dans ta bibliothèque", "in your library"));
        let photo = person.photo.as_ref().and_then(|a| art::get(a, 270., 405., window, cx));
        div()
            .absolute()
            .left(px(LEFT))
            .top(px(-self.motion.sy.get()))
            .w(px(self.motion.frame.content()))
            .opacity(opacity)
            .child(div().absolute().left_0().top(px(44.)).w(px(270.)).h(px(405.)).child(art::cover(photo, 18., &t)))
            .child(
                div()
                    .absolute()
                    .left(px(310.))
                    .right_0()
                    .top(px(40.))
                    .text_color(t.fg)
                    .child(div().heading(36., "Geist T35").line_height(px(41.)).truncate().child(person.name.clone()))
                    .when(!titles.is_empty(), |d| d.child(div().mt(px(6.)).body(15.5).text_color(t.muted).child(note))),
            )
            .into_any_element()
    }

    /// The titles of the person whose page is open, by their number.
    pub(super) fn refresh_person(&mut self) {
        if self.state.page == Page::Person && self.state.view == View::Home {
            self.state.starring = self.page.person.titles.iter().filter_map(|key| self.library.find(key)).collect();
        }
    }
}

fn season_name(number: u32, named: bool) -> String {
    match number {
        0 => tr("Bonus", "Specials").to_owned(),
        n if named => format!("{} {n}", tr("Saison", "Season")),
        n => n.to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
fn still(
    image: Option<&Art>,
    caption: String,
    progress: f32,
    x: f32,
    y: f32,
    scale: f32,
    window: &Window,
    cx: &Context<Screen>,
) -> AnyElement {
    let t = theme(cx);
    let image = image.and_then(|a| art::get(a, CARD_W, CARD_H, window, cx));
    let (dx, dy) = (CARD_W * (scale - 1.) / 2., CARD_H * (scale - 1.) / 2.);
    let bar = (progress > 0.).then(|| {
        div()
            .absolute()
            .left(px(10.))
            .right(px(10.))
            .bottom(px(10.))
            .h(px(4.))
            .rounded(px(2.))
            .bg(over::track())
            .child(div().h_full().w(gpui::relative(progress.clamp(0., 1.))).rounded(px(2.)).bg(over::text()))
    });
    div()
        .absolute()
        .left(px(x - dx))
        .top(px(y - dy))
        .w(px(CARD_W + 2. * dx))
        .h(px(CARD_H + 2. * dy))
        .child(art::cover(image, 12., &t))
        .children(bar)
        .child(div().absolute().left(px(1. + dx)).top(px(126. + dy)).child(line::medium(
            caption.into(),
            13.,
            CARD_W - 2.,
            t.fg.into(),
        )))
        .into_any_element()
}

fn face(
    member: &library::sheet::Member,
    x: f32,
    y: f32,
    scale: f32,
    window: &Window,
    cx: &Context<Screen>,
) -> AnyElement {
    let t = theme(cx);
    let image = member.photo.as_ref().and_then(|a| art::get(a, 270., 405., window, cx));
    let (dx, dy) = (FACE_W * (scale - 1.) / 2., FACE_H * (scale - 1.) / 2.);
    div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .child(
            div()
                .absolute()
                .left(px(-dx))
                .top(px(-dy))
                .w(px(FACE_W + 2. * dx))
                .h(px(FACE_H + 2. * dy))
                .child(art::cover_at(image, 12., 0.2, &t)),
        )
        .child(
            div()
                .absolute()
                .left(px(FACE_W + 12.))
                .top(px(4.))
                .w(px(layout::MEMBER_W - FACE_W - 12.))
                .child(
                    div().medium(14.).line_height(px(17.5)).text_color(t.fg).line_clamp(2).child(member.name.clone()),
                )
                .child(
                    div()
                        .mt(px(3.))
                        .body(13.)
                        .line_height(px(17.))
                        .text_color(t.muted)
                        .line_clamp(3)
                        .child(member.role.clone()),
                ),
        )
        .into_any_element()
}
