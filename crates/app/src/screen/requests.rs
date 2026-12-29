//! Asking for what the library does not have. Sending may start a download on the server: only ever on a click.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Focusable, SharedString, Task, Window, div, px};
use library::{Art, Db, Remote, sync};
use silo::Client;
use silo::types::{MediaRequestCreate, RequestMediaDetail, RequestMediaResult, RequestMediaSeason, RequestMediaState};
use ui::anim::{Entrance, use_spring};
use ui::spring::Tune;
use ui::theme::{Type, alpha, mix, theme};
use ui::{Button, Look, TextField, art, icon};

use super::Screen;
use crate::backend::Account;
use crate::i18n::{count, tr};
use crate::layout::{self, ASIDE_W, ASK_H, ASK_HEAD, ASK_PITCH, ASK_TOP, ASK_W, LEFT, RIGHT};
use crate::state::Page as Open;

/// The server is asked once the user stops typing, or stops on a title.
const TYPING: Duration = Duration::from_millis(300);
const RESTING: Duration = Duration::from_millis(120);
const FIELD_W: f32 = 340.;

/// A title of the world: `movie` or `series`, and its TMDB identifier.
type Key = (String, i64);

pub(super) struct Page {
    pub field: Entity<TextField>,
    query: String,
    /// Who the answers are for: a profile may not see everything.
    of: Option<Account>,
    /// What the server proposes, and what it found.
    proposed: Vec<RequestMediaResult>,
    found: Vec<RequestMediaResult>,
    /// The answer to the current query is there.
    ready: bool,
    problem: Option<&'static str>,
    reading: Task<()>,
    chosen: Option<Key>,
    detail: Option<RequestMediaDetail>,
    asking: Task<()>,
    picked: BTreeSet<u32>,
    sending: bool,
    /// Height of the column on the right, once drawn.
    tall: Rc<Cell<f32>>,
    pub entered: Entrance,
}

impl Page {
    pub fn new(cx: &mut Context<Screen>) -> Self {
        let placeholder = tr("Chercher un film ou une série", "Search for a movie or a series");
        Self {
            field: cx.new(|cx| TextField::new(placeholder, cx)),
            query: String::new(),
            of: None,
            proposed: Vec::new(),
            found: Vec::new(),
            ready: false,
            problem: None,
            reading: Task::ready(()),
            chosen: None,
            detail: None,
            asking: Task::ready(()),
            picked: BTreeSet::new(),
            sending: false,
            tall: Rc::default(),
            entered: Entrance::now(),
        }
    }

    fn list(&self) -> &[RequestMediaResult] {
        if self.query.is_empty() { &self.proposed } else { &self.found }
    }

    pub fn count(&self) -> usize {
        self.list().len()
    }

    fn at(&self) -> Option<usize> {
        let (kind, id) = self.chosen.as_ref()?;
        self.list().iter().position(|r| r.tmdb_id == *id && r.media_type == *kind)
    }

    /// How far the column on the right scrolls.
    pub fn aside_max(&self, room: f32) -> f32 {
        (ASK_TOP + self.tall.get() + 24. - room).max(0.)
    }
}

/// Whether a season can still be asked for.
fn open(season: &RequestMediaSeason) -> bool {
    season.availability != "available" && !season.requested
}

/// Why a title cannot be asked for.
fn reason(state: &RequestMediaState) -> &'static str {
    match state.reason.as_deref() {
        Some("already_available") => tr("Déjà sur Silo", "Already on Silo"),
        Some("already_requested") => tr("Déjà demandé", "Already requested"),
        Some("quota_exceeded") => tr("Tu as atteint ta limite de demandes", "You have reached your request limit"),
        Some("requests_disabled") => tr("Les demandes sont fermées", "Requests are closed"),
        Some("blocked") => tr("Ton profil ne peut pas demander ce titre", "Your profile cannot request this title"),
        _ => tr("Ce titre ne peut pas être demandé", "This title cannot be requested"),
    }
}

#[cfg(test)]
impl Page {
    pub fn described(&self) -> bool {
        self.detail.is_some()
    }
}

/// Sends a request. One title has one request at a time: a refusal for that reason may be about this very one, whose
/// answer was lost.
pub(super) async fn send(client: &Client, db: &Db, wanted: &MediaRequestCreate) -> silo::Result<()> {
    if let Err(error) = client.request(wanted).await {
        if !matches!(error, silo::Error::Refused { status: 409, .. }) {
            return Err(error);
        }
        let known = client.request_detail(&wanted.media_type, &wanted.tmdb_id.to_string()).await?;
        let asked = |n: &u32| known.seasons.iter().any(|s| s.season_number == *n && s.requested);
        if !known.request.requested_by_viewer || !wanted.seasons.iter().all(asked) {
            return Err(error);
        }
    }
    if let Err(error) = sync::requests(client, db).await {
        log::warn!("requests not up to date: {error}");
    }
    Ok(())
}

pub(super) fn refusal(error: &silo::Error) -> &'static str {
    match error {
        silo::Error::Refused { status: 409, .. } => {
            tr("Déjà demandé ou déjà sur Silo.", "Already requested, or already on Silo.")
        }
        silo::Error::Refused { status: 429, .. } => {
            tr("Tu as atteint ta limite de demandes.", "You have reached your request limit.")
        }
        // The answer is lost, and the request perhaps not.
        silo::Error::Offline => {
            tr("Silo n’a pas répondu. Regarde les demandes en cours.", "Silo did not answer. Check the requests.")
        }
        _ => tr("La demande n’est pas partie. Réessaie.", "Request not sent. Try again."),
    }
}

/// Where the posters of titles that the library does not have come from. The server only gives their names.
fn poster(path: Option<&str>) -> Option<Art> {
    let path = path.filter(|p| !p.is_empty())?;
    let host = std::env::var("RUSHES_TMDB").unwrap_or_else(|_| "https://image.tmdb.org".into());
    Some(Art::Silo(Remote(format!("{host}/t/p/w342{path}"))))
}

impl Screen {
    pub(super) fn open_requests(&mut self, cx: &mut Context<Self>) {
        let account = self.backend.as_ref().and_then(|b| b.account.clone());
        if self.asks.of != account {
            let field = self.asks.field.clone();
            self.asks = Page { field, of: account, ..Page::new(cx) };
        }
        self.asks.entered = Entrance::now();
        self.unchoose(cx);
        self.look_for_requests(Duration::ZERO, cx);
    }

    pub(super) fn asks_typed(&mut self, cx: &mut Context<Self>) {
        let query = self.asks.field.read(cx).text().trim().to_owned();
        if query == self.asks.query {
            return;
        }
        self.asks.query = query;
        self.state.sy = 0.;
        self.unchoose(cx);
        self.look_for_requests(TYPING, cx);
    }

    pub(super) fn look_for_requests(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.asks.ready = false;
        let query = self.asks.query.clone();
        let Some(client) = self.client() else {
            self.asks.problem = Some(tr("Les demandes passent par un serveur Silo", "Requests need a Silo server"));
            return;
        };
        self.asks.reading = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let search = !query.is_empty();
            let work = async move {
                if query.is_empty() { client.suggestions().await } else { client.search_requests(&query).await }
            };
            let Ok(Some(answer)) = this.update(cx, |this, _| Some(this.backend.as_ref()?.run(work))) else { return };
            let Some(answer) = answer.await else { return };
            _ = this.update(cx, |this, cx| {
                let page = &mut this.asks;
                page.ready = true;
                page.problem = match answer {
                    Ok(mut list) => {
                        if !search {
                            // Nothing to ask for: a film that is here, a series that is whole.
                            list.retain(|r| r.request.reason.as_deref() != Some("already_available"));
                        }
                        *(if search { &mut page.found } else { &mut page.proposed }) = list;
                        None
                    }
                    Err(error) => {
                        log::warn!("requests cannot be read: {error}");
                        Some(match error {
                            silo::Error::Refused { status: 403 | 404, .. } => {
                                tr("Les demandes sont fermées", "Requests are closed")
                            }
                            silo::Error::Offline => tr("Silo ne répond pas", "Silo does not answer"),
                            _ => tr("Les demandes ne se lisent pas", "Requests cannot be read"),
                        })
                    }
                };
                this.changed(cx);
            });
        });
    }

    fn unchoose(&mut self, cx: &mut Context<Self>) {
        let page = &mut self.asks;
        (page.chosen, page.detail, page.asking) = (None, None, Task::ready(()));
        page.picked.clear();
        page.entered = Entrance::now();
        self.state.aside = 0.;
        self.changed(cx);
    }

    fn choose_request(&mut self, k: usize, cx: &mut Context<Self>) {
        let Some(one) = self.asks.list().get(k) else { return };
        let key = (one.media_type.clone(), one.tmdb_id);
        let again = self.asks.chosen.as_ref() == Some(&key);
        self.unchoose(cx);
        if again {
            return;
        }
        self.asks.chosen = Some(key.clone());
        let Some(client) = self.client() else { return };
        self.asks.asking = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RESTING).await;
            let work = async move { client.request_detail(&key.0, &key.1.to_string()).await };
            let Ok(Some(answer)) = this.update(cx, |this, _| Some(this.backend.as_ref()?.run(work))) else { return };
            let Some(answer) = answer.await else { return };
            _ = this.update(cx, |this, cx| match answer {
                Ok(detail) => {
                    // What is missing is what the user came for. Not the specials, nor what is only announced: a
                    // request for it would stay open, and hold back the next one.
                    let today = jiff::Zoned::now().date().to_string();
                    let aired = |s: &&RequestMediaSeason| s.air_date.as_ref().is_some_and(|date| *date <= today);
                    let missing = detail.seasons.iter().filter(|s| s.season_number > 0 && open(s)).filter(aired);
                    this.asks.picked = missing.map(|s| s.season_number).collect();
                    this.asks.detail = Some(detail);
                    cx.notify();
                }
                Err(error) => {
                    log::warn!("a title cannot be read: {error}");
                    this.unchoose(cx);
                    this.complain(tr("Ce titre ne se lit pas. Réessaie.", "This title cannot be read. Try again."), cx);
                }
            });
        });
        cx.notify();
    }

    fn send_request(&mut self, cx: &mut Context<Self>) {
        let Some(detail) = self.asks.detail.clone().filter(|_| !self.asks.sending) else { return };
        let Some(backend) = &self.backend else { return };
        let Some((client, db)) = backend.client.clone().zip(backend.db()) else { return };
        let wanted = MediaRequestCreate {
            media_type: detail.media_type,
            tmdb_id: detail.tmdb_id,
            title: detail.title,
            year: detail.year,
            poster_path: detail.poster_path,
            seasons: self.asks.picked.iter().copied().collect(),
        };
        let key = (wanted.media_type.clone(), wanted.tmdb_id);
        self.asks.sending = true;
        cx.notify();
        let sent = backend.run(async move {
            send(&client, &db, &wanted).await?;
            // The page of the series says it too.
            for season in detail.library_content_id.iter().flat_map(|id| wanted.seasons.iter().map(move |s| (id, *s))) {
                if let Err(error) = db.ask(season.0, season.1) {
                    log::error!("{error}");
                }
            }
            Ok::<_, silo::Error>(())
        });
        cx.spawn(async move |this, cx| {
            let sent = sent.await;
            _ = this.update(cx, |this, cx| {
                this.asks.sending = false;
                match sent {
                    Some(Ok(())) => {
                        if let Some(backend) = &this.backend {
                            backend.show_again();
                        }
                        if this.asks.chosen.as_ref() == Some(&key) {
                            this.unchoose(cx);
                        }
                    }
                    Some(Err(error)) => {
                        log::warn!("a request was refused: {error}");
                        this.complain(refusal(&error), cx);
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Goes back one step inside the page. Returns whether there was one.
    pub(super) fn leave_request(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.asks.chosen.is_some() {
            self.unchoose(cx);
        } else if !self.asks.field.read(cx).text().is_empty() {
            self.asks.field.update(cx, |field, cx| field.set_text("", cx));
            window.focus(&self.focus, cx);
        } else {
            return false;
        }
        true
    }

    pub(super) fn requests_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let f = self.motion.frame;
        let (columns, last) = (layout::ask_columns(f), self.asks.count().saturating_sub(1));
        let to = match (key, self.asks.at()) {
            ("enter", _) => return,
            ("up", None) => return self.close(window, cx),
            ("up", Some(k)) if k < columns => return self.unchoose(cx),
            (_, None) => 0,
            ("up", Some(k)) => k - columns,
            ("down", Some(k)) => (k + columns).min(last),
            ("left", Some(k)) => k.saturating_sub(1),
            (_, Some(k)) => (k + 1).min(last),
        };
        if Some(to) != self.asks.at() {
            self.choose_request(to, cx);
        }
        self.state.sy = layout::asks_follow(self.state.sy, to, last + 1, f);
        self.changed(cx);
    }

    /// Opens the requests on a search.
    pub(super) fn search_requests(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Open::Requests, window, cx);
        self.asks.field.update(cx, |field, cx| field.set_text(query.to_owned(), cx));
        window.focus(&self.asks.field.focus_handle(cx), cx);
    }

    // ---- drawing -------------------------------------------------------------------------

    pub(super) fn requests_page(&self, opacity: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let f = self.motion.frame;
        let page = &self.asks;
        let list = page.list();
        let columns = layout::ask_columns(f);
        let wide = columns as f32 * ASK_PITCH.0 - (ASK_PITCH.0 - ASK_W);
        let sy = self.motion.scroll();
        let chosen = page.at();
        let mut posters = Vec::new();
        for k in layout::asks_visible(list.len(), sy, f) {
            posters.push(self.ask_poster(k, &list[k], chosen, sy, window, cx));
        }
        let name = match page.problem {
            Some(problem) if list.is_empty() || !page.query.is_empty() => problem.to_owned(),
            _ if page.ready && list.is_empty() && !page.query.is_empty() => {
                format!("{} « {} »", tr("Aucun résultat pour", "Nothing for"), page.query)
            }
            _ => tr("Demandes", "Requests").to_owned(),
        };
        let field = FIELD_W.min(wide - 170.).max(150.);
        let head = div()
            .absolute()
            .left(px(LEFT))
            .top(px(26.))
            .w(px(wide))
            .h(px(40.))
            .flex()
            .items_center()
            .gap(px(20.))
            .child(div().flex_1().min_w_0().page().truncate().text_color(t.fg).child(name))
            .child(
                div()
                    .flex_none()
                    .w(px(field))
                    .h(px(40.))
                    .px(px(14.))
                    .rounded(px(12.))
                    .bg(t.raised)
                    .border_1()
                    .border_color(t.line)
                    .body(15.)
                    .text_color(t.fg)
                    .child(page.field.clone()),
            );
        // The lines go under the search, not over it.
        let below = |x: f32, w: f32| {
            div().absolute().left(px(x)).top(px(ASK_HEAD)).w(px(w)).h(px(f.h - ASK_HEAD)).overflow_hidden()
        };
        let aside = f.w - RIGHT - ASIDE_W;
        let tall = page.tall.clone();
        let column = div()
            .absolute()
            .left(px(10.))
            .top(px(ASK_TOP - ASK_HEAD - self.motion.aside_scroll()))
            .w(px(ASIDE_W))
            .flex()
            .flex_col()
            .on_children_prepainted(move |parts, _, _| {
                let ends = parts.first().zip(parts.last());
                tall.set(ends.map_or(0., |(first, last)| f32::from(last.bottom() - first.top())));
            })
            .children(self.ask_column(window, cx));
        div()
            .absolute()
            .inset_0()
            .opacity(opacity)
            .child(below(LEFT - 10., wide + 20.).children(posters))
            .child(head)
            .child(below(aside - 10., ASIDE_W + 20.).child(column))
            .into_any_element()
    }

    fn ask_poster(
        &self,
        k: usize,
        one: &RequestMediaResult,
        chosen: Option<usize>,
        sy: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme(cx);
        let columns = layout::ask_columns(self.motion.frame);
        let (x, y) = ((k % columns) as f32 * ASK_PITCH.0, (k / columns) as f32 * ASK_PITCH.1);
        let id = |part: &str| SharedString::from(format!("{part}-{}-{}", one.media_type, one.tmdb_id));
        let up = use_spring(id("ask-up"), if chosen == Some(k) { 1. } else { 0. }, Tune::NAV, window, cx);
        let dim = if chosen.is_none_or(|c| c == k) { 1. } else { 0.45 };
        let dim = use_spring(id("ask-dim"), dim, Tune::FADE, window, cx).clamp(0., 1.);
        let e = if cx.reduce_motion() { 1. } else { self.page_in.at(k.min(20) + 2, 18, 620) };
        let grow = 0.04 * up;
        let image = poster(one.poster_path.as_deref()).and_then(|a| art::get(&a, ASK_W, ASK_H, window, cx));
        let missing = image.is_none();
        div()
            .id(id("ask"))
            .debug_selector(|| format!("ask-{k}"))
            .role(gpui::accesskit::Role::Button)
            .aria_label(one.title.clone())
            .absolute()
            .left(px(10. + x - ASK_W * grow / 2.))
            .top(px(ASK_TOP - ASK_HEAD + y - sy - 8. * up - ASK_H * grow / 2. + 26. * (1. - e)))
            .w(px(ASK_W * (1. + grow)))
            .opacity(dim * e)
            .cursor_pointer()
            .child(div().relative().w_full().h(px(ASK_H * (1. + grow))).child(art::cover(image, 13., &t)).when(
                missing,
                |d| {
                    let title = div().absolute().inset_0().p(px(12.)).medium(14.).text_color(t.muted);
                    d.child(title.child(one.title.clone()))
                },
            ))
            .child(div().mt(px(9.)).medium(13.5).truncate().text_color(t.fg).child(one.title.clone()))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.dragged() {
                    this.choose_request(k, cx);
                }
            }))
            .into_any_element()
    }

    /// The right column: what is on its way, or the chosen title.
    fn ask_column(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lines = match self.asks.at() {
            Some(k) => self.ask_lines(&self.asks.list()[k], window, cx),
            None => self.waiting_lines(window, cx),
        };
        let reduced = cx.reduce_motion();
        let enter = |(i, line): (usize, AnyElement)| {
            let e = if reduced { 1. } else { self.asks.entered.at(i, 35, 480) };
            div().relative().w_full().top(px(14. * (1. - e))).opacity(e).child(line).into_any_element()
        };
        lines.into_iter().enumerate().map(enter).collect()
    }

    fn waiting_lines(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let requests = &self.home.requests;
        if requests.is_empty() {
            return Vec::new();
        }
        let head =
            div().mb(px(6.)).medium(16.).text_color(theme(cx).fg).child(tr("En cours", "In progress").to_owned());
        let mut lines = vec![head.into_any_element()];
        for (i, r) in requests.iter().enumerate() {
            let row = self.request_row(r, i + 1 == requests.len(), window, cx);
            lines.push(super::home::opens(("waiting", i), r.title, row, cx));
        }
        lines
    }

    fn ask_lines(&self, one: &RequestMediaResult, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme(cx);
        let page = &self.asks;
        let detail = page.detail.as_ref();
        let by = detail.map(|d| match &d.director {
            Some(director) => director.clone(),
            None => d.creators.join(", "),
        });
        let year = detail.and_then(|d| d.year).or(one.year).map(|y| y.to_string());
        let facts: Vec<String> = by.into_iter().chain(year).filter(|part| !part.is_empty()).collect();
        let overview = detail.and_then(|d| d.overview.clone()).or_else(|| one.overview.clone()).unwrap_or_default();
        let title = div().page().line_height(px(28.)).text_color(t.fg).child(one.title.clone());
        let mut lines = vec![
            title.into_any_element(),
            div().mt(px(4.)).mb(px(12.)).body(14.5).text_color(t.muted).child(facts.join(", ")).into_any_element(),
        ];
        if !overview.is_empty() {
            let overview = div().mb(px(14.)).body(15.).line_height(px(22.5)).text_color(t.fg).child(overview);
            lines.push(overview.into_any_element());
        }
        let state = detail.map_or(&one.request, |d| &d.request);
        let series = one.media_type == "series";
        for (i, season) in detail.iter().flat_map(|d| &d.seasons).enumerate() {
            lines.push(self.season_row(i, season, state.requestable, window, cx));
        }
        if detail.is_some() && !state.requestable {
            let why = div().mt(px(if series { 14. } else { 0. })).medium(14.5).text_color(t.muted);
            lines.push(why.child(reason(state)).into_any_element());
        }
        let here = detail.and_then(|d| d.library_content_id.as_deref()).and_then(|id| self.library.on_silo(id));
        let picked = page.picked.len();
        let label = match picked {
            n if n > 1 => {
                format!("{} {}", tr("Demander", "Request"), count(n, ("saison", "season"), ("saisons", "seasons")))
            }
            _ => tr("Demander", "Request").to_owned(),
        };
        let can = detail.is_some() && !page.sending && !self.offline && (!series || picked > 0);
        let buttons = div()
            .mt(px(18.))
            .flex()
            .gap(px(8.))
            .when(state.requestable, |d| {
                let send = Button::new("send-request", Look::Primary).label(label).disabled(!can);
                d.child(send.on_click(cx.listener(|this, _, _, cx| this.send_request(cx))))
            })
            .when_some(here, |d, title| {
                let sheet = Button::new("request-sheet", Look::Tile).label(tr("Fiche", "Details"));
                d.child(sheet.on_click(cx.listener(move |this, _, window, cx| this.open_title(title, window, cx))))
            })
            .child(
                Button::new("leave-request", Look::Tile)
                    .label(tr("Annuler", "Cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.unchoose(cx))),
            );
        lines.push(buttons.into_any_element());
        lines
    }

    fn season_row(
        &self,
        i: usize,
        season: &RequestMediaSeason,
        requestable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme(cx);
        let n = season.season_number;
        let free = requestable && open(season);
        let on = free && self.asks.picked.contains(&n);
        let mark = use_spring(("season-mark", i), if on { 1. } else { 0. }, Tune::PANEL, window, cx);
        let shade = mark.clamp(0., 1.);
        let name = match n {
            0 => tr("Bonus", "Specials").to_owned(),
            n => format!("{} {n}", tr("Saison", "Season")),
        };
        let note = match season.availability.as_str() {
            "available" => tr("Déjà sur Silo", "Already on Silo").to_owned(),
            _ if season.requested => tr("Demandée", "Requested").to_owned(),
            "partial" => tr("Incomplète", "Incomplete").to_owned(),
            _ => count(season.episode_count as usize, ("épisode", "episode"), ("épisodes", "episodes")),
        };
        let size = 22. * (1. + 0.06 * mark);
        let check = div().size(px(22.)).flex_none().flex().items_center().justify_center().child(
            div()
                .flex_none()
                .size(px(size))
                .rounded(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .bg(alpha(t.primary, shade))
                .border_1()
                .border_color(mix(t.muted, t.primary, shade))
                .child(icon("check", 15., alpha(t.on_primary, shade))),
        );
        div()
            .id(("season", i))
            .debug_selector(|| format!("season-{i}"))
            .role(gpui::accesskit::Role::CheckBox)
            .aria_label(name.clone())
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(46.))
            .w_full()
            .border_b_1()
            .border_color(t.line)
            .medium(15.)
            .text_color(if free { t.fg } else { t.muted })
            .child(check)
            .child(name)
            .child(div().ml_auto().body(15.).text_color(t.muted).child(note))
            .when(free, |d| {
                d.tab_index(0).cursor_pointer().focus_visible(|s| s.border_color(t.muted)).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if !this.asks.picked.remove(&n) {
                            this.asks.picked.insert(n);
                        }
                        cx.notify();
                    },
                ))
            })
            .into_any_element()
    }
}
