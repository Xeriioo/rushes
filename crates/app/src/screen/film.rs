//! A film being watched: what the user does with it, and what mpv and the server say.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{Context, ScrollHandle, Task, Window};
use library::sheet::Episode;
use library::{Art, Title, sync};
use player::{EndReason, LoadRequest, PlayerEvent, PlayerStats, SeekTo, Track, TrackKind};
use silo::playback::Again;
use silo::types::{
    AudioPreferenceUpdate, SelectedTracksV3, SubtitleInventoryItemV3, SubtitlePreferenceUpdate, SubtitleSearchResult,
    TrackIdentityV3, WatchDetail, WatchMarker, WatchTrickplay,
};
use tokio::sync::mpsc;
use ui::anim::Entrance;
use ui::spring::{Spring, Tune};

use super::Screen;
use crate::data::language;
use crate::desktop::{Desktop, Now, Remote};
use crate::engine::Engine;
use crate::i18n::tr;
use crate::layout::{self, Box2};
use crate::play::{self, Load, Order, Place, Refusal, Told};
use crate::state::{State, Tab, View};
use crate::timeline::Timeline;

/// Dolby Vision without a base layer that other players understand.
pub(super) fn unshowable(tracks: &[Track]) -> bool {
    tracks.iter().any(|t| t.kind == TrackKind::Video && t.dolby_vision_profile == Some(5))
}

/// The controls leave this long after the last sign of the user.
const CALM: Duration = Duration::from_millis(2800);
/// Without a new picture, the film waits: said after this long…
const STALL: Duration = Duration::from_secs(2);
/// …and the server is asked again after this one.
const LOST: Duration = Duration::from_secs(12);
/// A film that stops this long before its end was cut.
const CUT: f64 = 8.;
/// How many times a film is taken back without having played in between.
const TRIES: u32 = 3;
/// The picture is taken along more softly when a film starts.
const LAUNCH: Duration = Duration::from_millis(1500);
/// A film that stops here is over: the end of the credits does not have to be watched.
const OVER: f64 = 0.95;
const STILL: Duration = Duration::from_millis(260);
/// Jump of the arrows.
pub(super) const JUMP: f64 = 10.;
/// A card that became the picture leaves after this long, once the film is behind it.
const FLIGHT: Duration = Duration::from_millis(950);
const LAND: Duration = Duration::from_millis(500);
pub(super) const FADE: Duration = Duration::from_millis(420);

/// A film or an episode.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct What {
    /// On the server when it is there, on this PC otherwise.
    pub id: String,
    pub file: Option<PathBuf>,
    pub title: String,
    /// Season and number.
    pub episode: Option<(u32, u32)>,
    pub minutes: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Menu {
    Tracks,
    Facts,
}

/// Subtitles, as they were chosen.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Subtitle {
    #[default]
    Nothing,
    /// A track of a file of this PC, as mpv numbers them.
    File(i64),
    /// A track the server knows.
    Silo(String),
}

/// Subtitles looked for outside of the file.
#[derive(Default)]
pub(super) enum Search {
    #[default]
    No,
    Asked,
    Found(Vec<SubtitleSearchResult>),
    /// One was asked for. The tracks there were before tell which one it is.
    Taken(Vec<String>),
}

pub(super) struct Playing {
    pub what: What,
    engine: Option<Engine>,
    orders: Option<mpsc::UnboundedSender<Order>>,
    /// What the user wants, whatever the film does.
    pub on: bool,
    place: Place,
    /// Where the film is being taken, until it is there.
    seeking: Option<f64>,
    pub load: Option<Box<Load>>,
    pub detail: Option<Box<WatchDetail>>,
    /// The file is open, and its tracks were chosen.
    loaded: bool,
    settled: bool,
    /// The last picture that is not of this film, and when the first one of it came.
    before: u64,
    shown: Option<Instant>,
    /// When the film last went on.
    moved: Instant,
    /// Position the last attempt to take it back started from.
    tries: (u32, f64),
    pub waiting: bool,
    /// The server ended the session.
    gone: bool,
    /// The end was refused once: it goes on to its last image.
    pub stay: bool,
    ended: bool,
    /// The intro was skipped by itself.
    skipped: bool,
    pub tracks: Vec<Track>,
    pub audio: Option<usize>,
    pub subtitle: Subtitle,
    pub search: Search,
    /// Texts already fetched, by track.
    texts: HashMap<String, PathBuf>,
    pub speed: usize,
    pub mute: bool,
    pub stats: PlayerStats,
    pub tiles: Option<WatchTrickplay>,
    pub line: Timeline,
    /// Where the film was when the hand took the line: what is looked for with it is not watched.
    pub taken: Option<f64>,
    /// The hand rests on the line: the exact image, after the nearest one that came at once.
    exact: Task<()>,
    pub controls: Spring,
    last: Option<Instant>,
    pub born: Entrance,
    /// The menu that is open, and the one still on screen while it closes.
    pub menu: Option<Menu>,
    pub drawn: Menu,
    /// Row of the menu the arrows are on.
    pub row: Option<usize>,
    pub menu_scroll: ScrollHandle,
    size: (u32, u32),
    /// The window was made full for the film.
    full: bool,
    launched: Option<Instant>,
    _tasks: Vec<Task<()>>,
}

/// A card that becomes the picture.
pub(super) struct Flight {
    pub art: Art,
    pub at: [Spring; 5],
    born: Instant,
    /// When the film was there to take its place.
    landing: Option<Instant>,
    last: Option<Instant>,
}

/// What follows this film.
#[derive(Clone)]
pub(super) struct Next {
    pub title: usize,
    pub name: String,
    pub text: String,
    /// None when the page has to be read first.
    pub what: Option<What>,
    /// The next episode starts by itself after this many seconds.
    wait: Option<u32>,
}

impl Next {
    pub fn left(&self) -> Option<u32> {
        self.wait
    }
}

pub(super) const SPEEDS: [(f64, &str, &str); 4] =
    [(1., "1×", "1×"), (1.25, "1,25×", "1.25×"), (1.5, "1,5×", "1.5×"), (2., "2×", "2×")];

impl Playing {
    fn new(what: What) -> Self {
        let place = Place { duration: f64::from(what.minutes) * 60., ..Place::default() };
        Self {
            what,
            engine: None,
            orders: None,
            on: true,
            place,
            seeking: None,
            load: None,
            detail: None,
            loaded: false,
            settled: false,
            before: 0,
            shown: None,
            moved: Instant::now(),
            tries: (0, 0.),
            waiting: false,
            gone: false,
            stay: false,
            ended: false,
            skipped: false,
            tracks: Vec::new(),
            audio: None,
            subtitle: Subtitle::Nothing,
            search: Search::No,
            texts: HashMap::new(),
            speed: 0,
            mute: false,
            stats: PlayerStats::default(),
            tiles: None,
            line: Timeline::new(),
            taken: None,
            exact: Task::ready(()),
            controls: Spring::unit(0., Tune::CONTROLS),
            last: None,
            born: Entrance::now(),
            menu: None,
            drawn: Menu::Tracks,
            row: None,
            menu_scroll: ScrollHandle::new(),
            size: (0, 0),
            full: false,
            launched: Some(Instant::now()),
            _tasks: Vec::new(),
        }
    }

    /// Second of the film on screen, or being taken to.
    pub fn position(&self) -> f64 {
        self.seeking.unwrap_or(self.place.position)
    }

    pub fn duration(&self) -> f64 {
        self.place.duration
    }

    pub fn share(&self) -> f32 {
        if self.place.duration > 0. { (self.position() / self.place.duration) as f32 } else { 0. }
    }

    /// The server made this stream, with the tracks it was asked for.
    pub fn converted(&self) -> bool {
        self.load.as_ref().is_some_and(|l| !l.original)
    }

    pub fn local(&self) -> bool {
        self.what.file.is_some()
    }

    fn here(&self) -> Place {
        let looking = self.taken.filter(|_| self.line.held().is_some());
        Place { position: looking.unwrap_or(self.position()), paused: !self.on, ..self.place }
    }

    /// Opens `load` at this second of it, with the tracks that were chosen.
    fn request(&self, load: &Load, start: f64) -> LoadRequest {
        LoadRequest {
            url: load.url.clone(),
            start: (start > 0.).then_some(start),
            paused: !self.on,
            audio: self.audio.filter(|_| load.original && !self.local()).map(|k| k as i64 + 1),
            without_subtitles: !self.local(),
            ..LoadRequest::default()
        }
    }

    fn order(&self, order: Order) {
        if let Some(orders) = &self.orders {
            _ = orders.send(order);
        }
    }

    fn tell(&self, command: impl FnOnce(&player::Player) -> player::Result<()>) {
        if let Some(engine) = &self.engine {
            engine.tell(command);
        }
    }

    /// The frame to paint, and its opacity.
    pub fn picture(&self) -> Option<(stage::Picture, f32)> {
        let shown = self.shown?;
        let picture = self.engine.as_ref()?.film()?.picture().filter(|p| p.sequence() > self.before)?;
        Some((picture, (shown.elapsed().as_secs_f32() / FADE.as_secs_f32()).min(1.)))
    }

    pub fn tracks_of(&self, kind: TrackKind) -> impl Iterator<Item = &Track> {
        self.tracks.iter().filter(move |t| t.kind == kind)
    }

    pub fn inventory(&self) -> &[SubtitleInventoryItemV3] {
        self.load.as_ref().map_or(&[], |l| &l.subtitles)
    }

    /// The tracks as the server has to be asked for them.
    fn selection(&self) -> SelectedTracksV3 {
        let file = self.load.as_ref().map(|l| l.source.media_file_id.clone()).unwrap_or_default();
        let audio = self.audio.map(|k| TrackIdentityV3 { id: format!("file:{file}:audio:{k}"), index: Some(k as i64) });
        let subtitle = match &self.subtitle {
            Subtitle::Silo(id) => self.inventory().iter().find(|t| &t.track_id == id).map(play::identity),
            _ => None,
        };
        SelectedTracksV3 { audio, subtitle }
    }

    /// The part of the film where something can be skipped, and what.
    pub fn skippable(&self) -> Option<(&'static str, f64)> {
        let intro = self.intro().map(|end| (tr("Passer le générique", "Skip intro"), end));
        let recap = || self.inside(self.detail.as_ref()?.versions.first()?.recap);
        intro.or_else(|| recap().map(|end| (tr("Passer le résumé", "Skip recap"), end)))
    }

    /// Where the intro ends, when the film is in it.
    fn intro(&self) -> Option<f64> {
        self.inside(self.detail.as_ref()?.versions.first()?.intro)
    }

    fn inside(&self, marker: Option<WatchMarker>) -> Option<f64> {
        let at = self.position();
        marker.filter(|m| (m.start_seconds..m.end_seconds - 1.).contains(&at)).map(|m| m.end_seconds)
    }

    /// Second the credits start at, when the server knows it and nothing follows them.
    fn credits(&self) -> Option<f64> {
        let credits = self.detail.as_ref()?.versions.first()?.credits?;
        let to_the_end = self.place.duration - credits.end_seconds < 60.;
        (to_the_end && credits.start_seconds > self.place.duration / 2.).then_some(credits.start_seconds)
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.order(Order::Stop(self.here()));
    }
}

impl Flight {
    fn new(art: Art, from: Box2, to: Box2) -> Self {
        let mut at = [from.x, from.y, from.w, from.h, from.r].map(|v| Spring::px(v, Tune::STILL));
        for (spring, goal) in at.iter_mut().zip([to.x, to.y, to.w, to.h, 0.]) {
            spring.goal = goal;
        }
        Self { art, at, born: Instant::now(), landing: None, last: None }
    }

    pub fn opacity(&self) -> f32 {
        self.landing.map_or(1., |since| 1. - (since.elapsed().as_secs_f32() / LAND.as_secs_f32()).min(1.))
    }
}

impl Screen {
    /// The film or the episode the button of the page plays. None when the episodes are not known yet.
    pub(super) fn what(&self, title: usize) -> Option<What> {
        let t = self.library.titles.get(title)?;
        if !t.is_series() {
            return Some(What {
                id: t.silo.clone().unwrap_or_else(|| t.id.clone()),
                file: t.file.clone(),
                title: t.title.clone(),
                episode: None,
                minutes: t.minutes,
            });
        }
        if let Some(next) = &t.next {
            return Some(What {
                id: next.id.clone(),
                file: self.library.files.get(&next.id).cloned(),
                title: t.title.clone(),
                episode: Some((next.season, next.number)),
                minutes: t.minutes,
            });
        }
        let sheet = Some(&self.page.sheet).filter(|s| s.id == t.id)?;
        let regular = || sheet.episodes.iter().filter(|e| e.season > 0);
        let episode = regular().find(|e| !e.seen).or_else(|| regular().next()).or(sheet.episodes.first())?;
        Some(self.episode_of(t, episode))
    }

    pub(super) fn episode_of(&self, title: &Title, e: &Episode) -> What {
        What {
            id: e.id.clone(),
            file: self.library.files.get(&e.id).cloned(),
            title: title.title.clone(),
            episode: Some((e.season, e.number)),
            minutes: if e.minutes > 0. { e.minutes } else { title.minutes },
        }
    }

    /// Whether there is a video to play for this title.
    pub(super) fn playable(&self, title: &Title) -> bool {
        let local = title.file.is_some()
            || title.next.as_ref().is_some_and(|next| self.library.files.contains_key(&next.id))
            // Which episode comes first is known once its page is read.
            || title.is_series() && title.here && title.next.is_none();
        local || !self.offline && self.backend.as_ref().is_some_and(|b| b.client.is_some()) && title.silo.is_some()
    }

    /// Plays what the button of the title in the picture says.
    pub(super) fn watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.state.current;
        if !self.library.titles.get(title).is_some_and(|t| self.playable(t)) {
            return;
        }
        // Leaving the film leads to its page, and from there to where it was started.
        if self.state.view != View::Title {
            self.open_title(title, window, cx);
        }
        match self.what(title) {
            Some(what) => self.play(what, None, window, cx),
            None => self.page.play = true,
        }
    }

    pub(super) fn play(&mut self, what: What, from: Option<f64>, window: &mut Window, cx: &mut Context<Self>) {
        (self.page.play, self.page.strip) = (false, false);
        self.close_over_film();
        let known = self.left.take().filter(|(id, _)| *id == what.id).map(|(_, at)| at);
        // Without a database, the library is all that says where it was left.
        let sample = || {
            let title = self.library.titles.get(self.state.current).filter(|_| self.backend.is_none())?;
            Some(f64::from(title.progress * title.minutes) * 60.)
        };
        let shown = || self.preview.going_on(self.library.titles.get(self.state.current)?);
        let from = match self.settings.resume {
            true => from.or_else(shown).or(known).or_else(sample),
            false => from.or(Some(0.)),
        };
        // The same mpv goes from one film to the next.
        let (engine, full, mute) = match self.playing.take() {
            Some(mut last) => (last.engine.take(), last.full, last.mute),
            None => {
                self.fade_preview();
                let engine = self.preview.take_engine();
                engine.iter().for_each(|e| e.tell(|p| p.stop()));
                (engine, false, false)
            }
        };
        let mut playing = Playing::new(what);
        (playing.full, playing.mute) = (full, mute);
        playing.place.position = from.unwrap_or(0.);
        self.aspect = None;
        self.playing = Some(playing);
        self.state.view = View::Play;
        self.state.scenes = false;
        self.state.hot_card = None;
        self.motion.tune_picture(Tune::PICTURE_LAUNCH);
        self.last_input = Instant::now();
        window.focus(&self.focus, cx);
        self.read_tiles(cx);
        match engine {
            Some(engine) => self.start(engine, from, window, cx),
            None => {
                let built = cx.background_executor().spawn(async { Engine::new() });
                let task = cx.spawn_in(window, async move |this, cx| {
                    let built = built.await;
                    _ = this.update_in(cx, |this, window, cx| match built {
                        Ok(engine) => this.start(engine, from, window, cx),
                        Err(error) => {
                            log::error!("no player: {error}");
                            this.quit_film(window, cx);
                            let text = tr("La vidéo ne démarre pas sur ce PC.", "Video does not start on this PC.");
                            this.complain(text, cx);
                        }
                    });
                });
                if let Some(playing) = &mut self.playing {
                    playing._tasks.push(task);
                }
            }
        }
        self.listen_to_desktop(window, cx);
        self.tell_desktop();
        self.changed(cx);
    }

    fn start(&mut self, engine: Engine, from: Option<f64>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(playing) = &mut self.playing else { return };
        // What the last film still had to say.
        while engine.events.try_recv().is_ok() {}
        playing.before = engine.film().and_then(|f| f.picture()).map_or(0, |p| p.sequence());
        let (orders, receive) = mpsc::unbounded_channel();
        let (tell, told) = flume::unbounded();
        let film = play::Film { id: playing.what.id.clone(), file: playing.what.file.clone(), from };
        let (client, db) = self.backend.as_ref().map_or((None, None), |b| (b.client.clone(), b.db()));
        let work = play::run(client, db, engine.machine.clone(), film, receive, tell);
        match &mut self.backend {
            Some(backend) => {
                let done = backend.run_film(work);
                cx.spawn(async move |this, cx| {
                    done.await;
                    // How far each title is changed.
                    _ = this.update(cx, |this, _| this.backend.as_ref().map(|b| b.show_again()));
                })
                .detach();
            }
            None => cx.background_executor().spawn(work).detach(),
        }
        let (frames, events) = (engine.frames.clone(), engine.events.clone());
        let mute = playing.mute;
        let settings = self.settings.clone();
        engine.tell(|p| settings.apply(p));
        if let Some(outputs) = engine.player().map(|p| p.outputs()) {
            let output = settings.output.unwrap_or_else(|| "auto".into());
            let chosen = cx.background_executor().spawn(async move { outputs.choose(&output) });
            cx.spawn(async move |_, _| {
                if let Err(error) = chosen.await {
                    log::warn!("the output of the sound: {error}");
                }
            })
            .detach();
        }
        engine.tell(|p| p.set_mute(mute));
        engine.tell(|p| p.set_speed(1.));
        engine.tell(|p| p.shift_subtitles(0.));
        (playing.engine, playing.orders) = (Some(engine), Some(orders));
        playing._tasks = vec![
            cx.spawn(async move |this, cx| {
                while frames.recv_async().await.is_ok() {
                    if this.update(cx, |this, cx| this.new_frame(cx)).is_err() {
                        break;
                    }
                }
            }),
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(event) = events.recv_async().await {
                    if this.update_in(cx, |this, window, cx| this.player_said(event, window, cx)).is_err() {
                        break;
                    }
                }
            }),
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(told) = told.recv_async().await {
                    if this.update_in(cx, |this, window, cx| this.told(told, window, cx)).is_err() {
                        break;
                    }
                }
            }),
            cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update_in(cx, |this, window, cx| this.tick(window, cx)).is_err() {
                        break;
                    }
                }
            }),
        ];
        self.size_film(window);
    }

    fn read_tiles(&mut self, cx: &mut Context<Self>) {
        let Some(playing) = &mut self.playing else { return };
        let id = playing.what.id.clone();
        let Some(backend) = &self.backend else {
            playing.tiles = self.library.tiles.get(&id).cloned();
            return;
        };
        let (Some(db), client) = (backend.db(), backend.client.clone().filter(|_| !self.offline)) else { return };
        let asked = id.clone();
        let read = backend.run(async move { sync::tiles(client.as_ref(), &db, &asked).await });
        cx.spawn(async move |this, cx| {
            let tiles = match read.await {
                Some(Ok(tiles)) => tiles,
                Some(Err(error)) => return log::debug!("no images for seeking: {error}"),
                None => return,
            };
            _ = this.update(cx, |this, _| {
                if let Some(playing) = this.playing.as_mut().filter(|p| p.what.id == id) {
                    playing.tiles = tiles;
                }
            });
        })
        .detach();
    }

    // ---- what the player and the server say ----------------------------------------------

    fn new_frame(&mut self, cx: &mut Context<Self>) {
        let Some(playing) = &mut self.playing else { return };
        if playing.loaded && playing.shown.is_none() {
            let picture = playing.engine.as_ref().and_then(|e| e.film()).and_then(|f| f.picture());
            if picture.is_some_and(|p| p.sequence() > playing.before) {
                playing.shown = Some(Instant::now());
            }
        }
        cx.notify();
    }

    fn player_said(&mut self, event: PlayerEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.playing else { return };
        match event {
            PlayerEvent::Loaded => {
                (p.loaded, p.ended, p.moved) = (true, false, Instant::now());
                if p.shown.is_none() {
                    let last = p.engine.as_ref().and_then(|e| e.film()).and_then(|f| f.picture());
                    p.before = last.map_or(p.before, |f| f.sequence());
                }
                self.settle_tracks();
            }
            PlayerEvent::Position(at) if p.loaded => {
                let at = at + p.load.as_ref().map_or(0., |l| l.offset);
                if at != p.place.position {
                    (p.moved, p.waiting) = (Instant::now(), false);
                }
                p.place.position = at;
                if (at - p.tries.1).abs() > 20. {
                    p.tries = (0, at);
                }
                self.skip_intro(cx);
                self.look_for_end(window, cx);
            }
            PlayerEvent::Restarted => {
                p.seeking = None;
                (p.moved, p.waiting) = (Instant::now(), false);
            }
            // The server knows the length better than a stream that starts in the middle.
            PlayerEvent::Duration(length) if p.load.as_ref().is_some_and(|l| l.source.duration_seconds.is_none()) => {
                p.place.duration = length + p.load.as_ref().map_or(0., |l| l.offset);
            }
            PlayerEvent::VideoSize(w, h) => {
                self.aspect = Some(w as f32 / h as f32);
                self.changed(cx);
                self.size_film(window);
            }
            PlayerEvent::Tracks(tracks) => {
                p.tracks = tracks;
                self.settle_tracks();
            }
            PlayerEvent::Ended(EndReason::Eof) if p.loaded => {
                p.loaded = false;
                let missing = p.place.duration - p.place.position;
                // The length of some files of this PC is only a guess.
                let cut = missing > CUT && (!p.local() || p.place.position < p.place.duration * OVER);
                if cut {
                    self.broken("cut", window, cx);
                } else {
                    p.ended = true;
                    p.place.position = p.place.duration;
                    self.finish(window, cx);
                }
            }
            // Before that, it is about the last film.
            PlayerEvent::Failed(error) if p.load.is_some() => {
                log::warn!("the player stopped: {error}");
                p.loaded = false;
                self.broken("load_failed", window, cx);
            }
            PlayerEvent::Error(error) => log::debug!("player: {error}"),
            PlayerEvent::Shutdown => self.quit_film(window, cx),
            _ => {}
        }
        cx.notify();
    }

    /// The film stopped before its end.
    fn broken(&mut self, why: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.playing else { return };
        let at = p.position();
        p.tries.0 += 1;
        if p.local() || p.tries.0 > TRIES {
            let text = tr("La lecture s’est arrêtée : ce fichier ne se lit pas.", "Playback stopped: unreadable file.");
            self.quit_film(window, cx);
            return self.complain(text, cx);
        }
        (p.seeking, p.waiting, p.moved) = (Some(at), true, Instant::now());
        // Before the first picture this way of playing does not work. After it, the connection was cut.
        let again = if p.shown.is_none() { Again::Failed(why) } else { Again::Lost };
        p.order(Order::Again(again, at));
    }

    fn told(&mut self, told: Told, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.playing else { return };
        match told {
            Told::Detail(detail) => {
                if let Some(version) = detail.versions.first() {
                    if version.duration_seconds > 0. {
                        p.place.duration = version.duration_seconds;
                    }
                    p.audio = version.effective_audio_track_index.and_then(|k| usize::try_from(k).ok());
                }
                p.detail = Some(detail);
            }
            Told::Load(load) => self.load(load, cx),
            Told::Waiting => p.waiting = true,
            Told::Refused(refusal) => {
                let text = refused(&refusal, p.local());
                self.quit_film(window, cx);
                self.complain(text, cx);
            }
            Told::Gone { paused_too_long } => {
                // Asked again when the user comes back.
                (p.gone, p.on, p.loaded) = (true, false, false);
                p.tell(|p| p.pause());
                if !paused_too_long {
                    self.complain(tr("Silo a arrêté la lecture.", "Silo stopped the playback."), cx);
                }
            }
            Told::Subtitle(id, path) => {
                p.texts.insert(id, path);
                self.apply_subtitle();
            }
            Told::NoSubtitle => {
                (p.subtitle, p.search) = (Subtitle::Nothing, Search::No);
                self.complain(tr("Ces sous-titres ne viennent pas.", "These subtitles cannot be fetched."), cx);
            }
            Told::Found(found) => p.search = Search::Found(found),
        }
        cx.notify();
    }

    fn load(&mut self, load: Box<Load>, cx: &mut Context<Self>) {
        let Some(p) = &mut self.playing else { return };
        if let Some(length) = load.source.duration_seconds.filter(|d| *d > 0.) {
            p.place.duration = length;
        }
        if let (Some(w), Some(h)) = (load.source.width, load.source.height)
            && self.aspect.is_none()
            && w > 0
            && h > 0
        {
            self.aspect = Some(w as f32 / h as f32);
        }
        if p.audio.is_none() {
            p.audio = load.audio.and_then(|k| usize::try_from(k).ok());
        }
        (p.waiting, p.moved) = (false, Instant::now());
        let taken = match &p.search {
            Search::Taken(before) => load.subtitles.iter().find(|t| !before.contains(&t.track_id)),
            _ => None,
        };
        if let Some(taken) = taken {
            (p.subtitle, p.search) = (Subtitle::Silo(taken.track_id.clone()), Search::No);
        }
        // A stream that was cut has to be opened again, even at the same address.
        if load.same && p.loaded {
            p.load = Some(load);
            self.apply_subtitle();
            return self.changed(cx);
        }
        p.seeking = Some(load.start + load.offset);
        let request = p.request(&load, load.start);
        (p.loaded, p.settled) = (false, false);
        p.tracks.clear();
        let offset = load.offset;
        p.load = Some(load);
        p.tell(|p| p.shift_subtitles(-offset));
        p.tell(|p| p.load(&request));
        self.changed(cx);
    }

    /// The tracks of a file that was just opened.
    fn settle_tracks(&mut self) {
        let Some(p) = &mut self.playing else { return };
        if !p.loaded || p.settled || p.tracks.is_empty() {
            return;
        }
        p.settled = true;
        if !p.local() && p.tracks_of(TrackKind::Video).any(|t| t.dolby_vision_profile == Some(5)) {
            // Its colours only make sense to a Dolby Vision screen: green and purple faces otherwise.
            return p.order(Order::Again(Again::Failed("unsupported_dynamic_range"), p.position()));
        }
        if p.local() {
            let number = |p: &Playing, k: usize| p.tracks_of(TrackKind::Audio).nth(k).map(|t| t.id);
            // Opened again, the file keeps the tracks that were chosen.
            let (heard, read) = match (p.audio.and_then(|k| number(p, k)), &p.subtitle) {
                (Some(id), Subtitle::File(read)) => (Some(id), Some(*read)),
                (Some(id), _) => (Some(id), None),
                _ => self.settings.tracks(&p.tracks, tr("fr", "en")),
            };
            let place = p.tracks_of(TrackKind::Audio).position(|t| Some(t.id) == heard);
            p.audio = place;
            p.subtitle = read.map_or(Subtitle::Nothing, Subtitle::File);
            if heard.is_some() {
                p.tell(|p| p.select_audio(heard));
            }
            return p.tell(|p| p.select_subtitle(read));
        }
        if p.subtitle == Subtitle::Nothing
            && p.shown.is_none()
            && let Some(id) = p.detail.as_ref().and_then(|d| first_subtitle(d, p.audio, p.inventory()))
        {
            p.subtitle = Subtitle::Silo(id);
        }
        self.apply_subtitle();
    }

    /// Makes mpv show the subtitles that were chosen.
    fn apply_subtitle(&mut self) {
        let Some(p) = &self.playing else { return };
        let id = match &p.subtitle {
            Subtitle::Nothing => return p.tell(|p| p.select_subtitle(None)),
            Subtitle::File(id) => return p.tell(|p| p.select_subtitle(Some(*id))),
            Subtitle::Silo(id) => id,
        };
        let load = p.load.as_ref();
        // Drawn in the picture by the server.
        if load.is_some_and(|l| !l.original && l.subtitle.as_ref() == Some(id)) && !p.texts.contains_key(id) {
            let burned = p.inventory().iter().any(|t| &t.track_id == id && t.delivery == "burn_in_only");
            if burned {
                return;
            }
        }
        let Some(track) = p.inventory().iter().find(|t| &t.track_id == id).cloned() else { return };
        let inside = p
            .tracks_of(TrackKind::Subtitle)
            .find(|t| match t.external {
                true => t.title.as_ref() == Some(id),
                false => !p.converted() && track.source == "embedded" && t.stream == track.stream_index,
            })
            .map(|t| t.id);
        if let Some(inside) = inside {
            return p.tell(|p| p.select_subtitle(Some(inside)));
        }
        if track.delivery == "burn_in_only" {
            return p.order(Order::Again(Again::Tracks(p.selection()), p.position()));
        }
        match p.texts.get(id) {
            Some(path) => p.tell(|p| p.add_subtitle(&path.to_string_lossy(), Some(id), track.language.as_deref())),
            None => p.order(Order::Subtitle(Box::new(track))),
        }
    }

    /// Once a second.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let menu = self.playing.as_ref().and_then(|p| p.menu);
        let Some(p) = &mut self.playing else { return };
        if p.loaded && p.seeking.is_none() {
            p.order(Order::At(p.here()));
        }
        if menu == Some(Menu::Facts)
            && let Some(player) = p.engine.as_ref().and_then(|e| e.player())
        {
            p.stats = player.stats();
        }
        let quiet = p.moved.elapsed();
        if p.on && !p.ended && !p.gone && p.line.held().is_none() && quiet > STALL {
            p.waiting = true;
            if p.loaded && !p.local() && quiet > LOST {
                p.loaded = false;
                self.broken("stalled", window, cx);
            }
        }
        self.size_film(window);
        self.tell_desktop();
        cx.notify();
        let on = self.state.view == View::End && self.playing.as_ref().is_some_and(|p| p.on);
        if let Some(left) = self.next.as_mut().filter(|_| on).and_then(|n| n.wait.as_mut()) {
            *left = left.saturating_sub(1);
            if *left == 0 {
                self.play_next(window, cx);
            }
        }
    }

    /// Media keys, headsets, and the player of the desktop.
    fn listen_to_desktop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.desktop.is_some() {
            return;
        }
        let (desktop, remote) = Desktop::start();
        self.desktop = Some(desktop);
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(remote) = remote.recv_async().await {
                if this.update_in(cx, |this, window, cx| this.remote(remote, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn remote(&mut self, remote: Remote, window: &mut Window, cx: &mut Context<Self>) {
        let end = self.state.view == View::End;
        let Some(p) = &self.playing else { return };
        match remote {
            Remote::PlayPause => self.toggle_play(window, cx),
            Remote::Play => self.set_playing(true, window, cx),
            Remote::Pause => self.set_playing(false, window, cx),
            Remote::Stop => self.quit_film(window, cx),
            Remote::Next if end => self.play_next(window, cx),
            // Only from one episode to the next: a film left by mistake is a nuisance.
            Remote::Next if p.what.episode.is_some() => {
                self.next = self.what_next();
                self.play_next(window, cx);
            }
            Remote::Next => {}
            Remote::SeekBy(by) => self.jump(by, cx),
            Remote::SeekTo(to) => self.seek(to, cx),
        }
    }

    pub(super) fn tell_desktop(&self) {
        let Some(desktop) = &self.desktop else { return };
        desktop.show(self.playing.as_ref().map(|p| Now {
            title: heading(&p.what),
            length: p.place.duration,
            position: p.position(),
            playing: p.on && !p.ended && !p.gone,
        }));
    }

    /// Makes mpv render at the size of the picture at rest. Never while it moves: each change makes new buffers.
    fn size_film(&mut self, window: &Window) {
        let calm = self.playing.as_ref().is_some_and(|p| p.size == (0, 0) || p.shown.is_none());
        let still = self.state.view == View::Play && !self.state.scenes && self.motion.picture_at_rest();
        if !calm && !still {
            return;
        }
        let b = self.full_picture();
        let Some(p) = &mut self.playing else { return };
        let scale = window.scale_factor();
        let size = ((b.w * scale).round() as u32, (b.h * scale).round() as u32);
        if size != p.size
            && let Some(film) = p.engine.as_ref().and_then(|e| e.film())
        {
            p.size = size;
            film.set_size(size.0, size.1);
            // What the window cuts at the bottom must not take the subtitles along.
            let cut = (b.h - self.motion.frame.h).max(0.) / 2. / b.h * 100.;
            p.tell(|p| p.set_option("sub-pos", &(100. - cut).to_string()).map(drop));
        }
    }

    /// Where the film is when nothing else is on screen.
    pub(super) fn full_picture(&self) -> Box2 {
        let alone = State { view: View::Play, fill: self.state.fill, ..State::default() };
        layout::layout(&alone, self.motion.frame, self.aspect()).picture
    }

    // ---- what the user does --------------------------------------------------------------

    pub(super) fn toggle_play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on = !self.playing.as_ref().is_some_and(|p| p.on);
        self.set_playing(on, window, cx);
    }

    pub(super) fn set_playing(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.playing else { return };
        if p.on == on {
            return;
        }
        if p.gone {
            let (what, at) = (p.what.clone(), p.position());
            return self.play(what, Some(at), window, cx);
        }
        (p.on, p.moved, p.waiting) = (on, Instant::now(), false);
        p.tell(|p| p.set_paused(!on));
        if p.loaded {
            p.order(Order::At(p.here()));
        }
        self.motion.nudge_picture(on);
        self.last_input = Instant::now();
        self.tell_desktop();
        cx.notify();
    }

    /// To a second of the film.
    pub(super) fn seek(&mut self, to: f64, cx: &mut Context<Self>) {
        self.seek_to(to, false, cx);
    }

    pub(super) fn seek_to(&mut self, to: f64, near: bool, cx: &mut Context<Self>) {
        let Some(p) = &mut self.playing else { return };
        self.last_input = Instant::now();
        let to = to.clamp(0., (p.place.duration - 1.).max(0.));
        let Some(load) = p.load.as_ref().filter(|_| !p.gone) else { return };
        let (whole, inside) = (load.original, load.window.has(to));
        if near && !(p.loaded && inside) {
            return;
        }
        if near {
            p.exact = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(STILL).await;
                _ = this.update(cx, |this, cx| {
                    let held = this.playing.as_ref().and_then(|p| Some(f64::from(p.line.held()?) * p.duration()));
                    if let Some(at) = held {
                        this.seek_to(at, false, cx);
                    }
                });
            });
        }
        (p.seeking, p.moved) = (Some(to), Instant::now());
        // mpv let go of the file at its end.
        if p.ended && whole {
            let request = LoadRequest { paused: false, ..p.request(load, to - load.offset) };
            (p.ended, p.settled, p.on) = (false, false, true);
            p.tracks.clear();
            p.tell(|p| p.load(&request));
        } else if p.loaded && inside {
            let at = to - load.offset;
            p.tell(|p| p.seek(if near { SeekTo::Near(at) } else { SeekTo::Absolute(at) }));
        } else if !p.local() {
            p.ended = false;
            p.order(Order::Again(Again::Moved, to));
        }
        if !near {
            p.order(Order::At(p.here()));
        }
        cx.notify();
    }

    pub(super) fn jump(&mut self, by: f64, cx: &mut Context<Self>) {
        let Some(at) = self.playing.as_ref().map(Playing::position) else { return };
        self.seek(at + by, cx);
    }

    pub(super) fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.playing else { return };
        p.mute = !p.mute;
        let mute = p.mute;
        p.tell(|p| p.set_mute(mute));
        cx.notify();
    }

    pub(super) fn set_speed(&mut self, k: usize, cx: &mut Context<Self>) {
        let Some(p) = &mut self.playing else { return };
        p.speed = k;
        p.tell(|p| p.set_speed(SPEEDS[k].0));
        cx.notify();
    }

    pub(super) fn toggle_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        let Some(p) = &mut self.playing else { return };
        p.menu = if p.menu == Some(menu) { None } else { Some(menu) };
        if p.menu.is_some() {
            (p.drawn, p.row) = (menu, None);
        }
        if menu == Menu::Facts
            && let Some(player) = p.engine.as_ref().and_then(|e| e.player())
        {
            p.stats = player.stats();
        }
        cx.notify();
    }

    pub(super) fn toggle_full(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.playing {
            p.full = !window.is_fullscreen();
        }
        window.toggle_fullscreen();
        cx.notify();
    }

    pub(super) fn show_scenes(&mut self, on: bool, cx: &mut Context<Self>) {
        let on = on && self.state.strip.count > 0 && !self.state.strip.people;
        if self.state.view == View::Play && self.state.scenes != on {
            (self.state.scenes, self.state.hot_card) = (on, None);
            self.page.strip |= on;
            if let Some(p) = &mut self.playing {
                p.menu = None;
                p.line.leave();
            }
            self.changed(cx);
        }
    }

    pub(super) fn choose_audio(&mut self, k: usize, cx: &mut Context<Self>) {
        let Some(p) = &mut self.playing else { return };
        if p.audio == Some(k) {
            return;
        }
        p.audio = Some(k);
        if p.converted() {
            p.waiting = true;
            p.order(Order::Again(Again::Tracks(p.selection()), p.position()));
        } else if let Some(id) = p.tracks_of(TrackKind::Audio).nth(k).map(|t| t.id) {
            p.tell(|p| p.select_audio(Some(id)));
        }
        let version = p.detail.as_ref().and_then(|d| d.versions.first());
        let language = version.and_then(|v| v.audio_tracks.get(k)).and_then(|t| t.language.clone());
        p.order(Order::PreferAudio(AudioPreferenceUpdate { audio_track_index: k as i64, audio_language: language }));
        cx.notify();
    }

    pub(super) fn choose_subtitle(&mut self, wanted: Subtitle, cx: &mut Context<Self>) {
        let Some(p) = &mut self.playing else { return };
        let find = |s: &Subtitle| match s {
            Subtitle::Silo(id) => p.inventory().iter().find(|t| &t.track_id == id),
            _ => None,
        };
        // What the server drew in the picture only leaves with another stream.
        let burned = p.converted() && find(&p.subtitle).is_some_and(|t| t.delivery == "burn_in_only");
        let chosen = find(&wanted);
        let habit = SubtitlePreferenceUpdate {
            subtitle_track_index: chosen.map_or(-1, |t| t.combined_index),
            subtitle_language: chosen.and_then(|t| t.language.clone()),
            subtitle_mode: Some(if chosen.is_some() { "always" } else { "off" }.into()),
        };
        p.subtitle = wanted;
        p.order(Order::PreferSubtitle(habit));
        if burned {
            p.order(Order::Again(Again::Tracks(p.selection()), p.position()));
        } else {
            self.apply_subtitle();
        }
        cx.notify();
    }

    /// Subtitles that are not in the file, in the language of the profile or of the app.
    pub(super) fn search_subtitles(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.playing else { return };
        let habit = p.detail.as_ref().and_then(|d| d.effective_subtitle_language.clone()).filter(|l| !l.is_empty());
        p.search = Search::Asked;
        p.order(Order::Search(habit.unwrap_or_else(|| tr("fr", "en").to_owned())));
        cx.notify();
    }

    pub(super) fn take_subtitles(&mut self, k: usize, cx: &mut Context<Self>) {
        let Some(p) = &mut self.playing else { return };
        let Search::Found(found) = &mut p.search else { return };
        if k < found.len() {
            let wanted = found.swap_remove(k);
            p.search = Search::Taken(p.inventory().iter().map(|t| t.track_id.clone()).collect());
            p.order(Order::Keep(Box::new(wanted)));
        }
        cx.notify();
    }

    /// Back to the page of the title. The last picture stays while the still comes back.
    pub(super) fn quit_film(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_over_film();
        let Some(mut p) = self.playing.take() else { return };
        self.leaving = p.picture().map(|(picture, _)| (picture, Instant::now()));
        let at = p.here().position;
        let share = at / p.place.duration.max(1.);
        let over = share >= OVER;
        if p.shown.is_some() {
            self.left = Some((p.what.id.clone(), if over { 0. } else { at }));
            // The button says so at once: the database is read again a little later.
            let film = self.library.titles.get_mut(self.state.current).filter(|t| t.title == p.what.title);
            if let Some(film) = film.filter(|t| !t.is_series()) {
                film.progress = if over { 0. } else { share as f32 };
                film.seen |= over;
            }
        }
        if p.full && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        self.preview.keep_engine(p.engine.take());
        drop(p);
        self.flight = None;
        self.tell_desktop();
        self.state.view = View::Title;
        self.page.strip = false;
        (self.state.scenes, self.state.hot_card) = (false, None);
        self.motion.tune_picture(Tune::PICTURE);
        window.focus(&self.focus, cx);
        // The server ended the session while the film was playing from what was already there.
        if let Some(step) = self.hello.ended {
            self.greet(step, window, cx);
        }
        self.changed(cx);
    }

    // ---- the end -------------------------------------------------------------------------

    /// Once: going back to an intro means it is wanted.
    fn skip_intro(&mut self, cx: &mut Context<Self>) {
        let wanted = self.settings.skip_intros && self.state.view == View::Play;
        let Some(p) = self.playing.as_mut().filter(|p| wanted && !p.skipped && p.seeking.is_none()) else { return };
        if let Some(end) = p.intro().filter(|_| p.line.held().is_none()) {
            p.skipped = true;
            self.seek(end, cx);
        }
    }

    fn look_for_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.playing else { return };
        let there = p.credits().is_some_and(|at| p.place.position >= at);
        if there && !p.stay && p.seeking.is_none() && p.line.held().is_none() && self.state.view == View::Play {
            self.finish(window, cx);
        }
    }

    /// Presents what follows. A film that has nothing after it goes on to its last image.
    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ended = self.playing.as_ref().is_some_and(|p| p.ended);
        self.next = self.what_next();
        if self.next.is_none() || ended && self.playing.as_ref().is_some_and(|p| p.stay) {
            if ended {
                self.quit_film(window, cx);
            }
            return;
        }
        if self.state.view == View::End {
            return;
        }
        self.state.view = View::End;
        self.state.scenes = false;
        if let Some(p) = &mut self.playing {
            p.menu = None;
        }
        self.changed(cx);
    }

    /// Left during its credits, a film was seen to its end.
    fn close_over_film(&mut self) {
        if self.state.view == View::End
            && let Some(p) = &mut self.playing
        {
            (p.seeking, p.place.position) = (None, p.place.duration);
        }
    }

    fn what_next(&self) -> Option<Next> {
        let playing = self.playing.as_ref()?;
        let current = self.state.current;
        let title = self.library.titles.get(current)?;
        if title.is_series() {
            let sheet = Some(&self.page.sheet).filter(|s| s.id == title.id)?;
            let at = sheet.episodes.iter().position(|e| e.id == playing.what.id)?;
            let next = sheet.episodes.get(at + 1).filter(|e| e.season > 0 || sheet.episodes[at].season == 0)?;
            let what = self.episode_of(title, next);
            return Some(Next {
                title: current,
                name: next.name.clone(),
                text: heading(&what),
                what: Some(what),
                wait: self.settings.next,
            });
        }
        let row = &self.state.row;
        let after = row.iter().position(|&t| t == current).map_or(0, |k| k + 1);
        let follows = |k: &&usize| **k != current && self.library.titles.get(**k).is_some_and(|t| self.playable(t));
        let next = *row[after..].iter().find(follows)?;
        let title = &self.library.titles[next];
        Some(Next {
            title: next,
            name: title.title.clone(),
            text: title.overview.clone(),
            what: self.what(next),
            wait: None,
        })
    }

    pub(super) fn play_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(next) = self.next.take() else { return };
        if next.title != self.state.current {
            self.state.current = next.title;
            if let Some(k) = self.state.row.iter().position(|&t| t == next.title) {
                self.state.focus = k;
            }
            (self.state.season, self.state.tx) = (None, 0.);
            self.side = 1.;
            self.read_sheet(cx);
        }
        match next.what {
            Some(what) => self.play(what, None, window, cx),
            None => {
                self.quit_film(window, cx);
                self.page.play = true;
            }
        }
    }

    /// The film again, to its last image.
    pub(super) fn see_the_end(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.playing else { return };
        p.stay = true;
        let back = p.ended.then(|| p.credits().unwrap_or(p.place.duration - 60.));
        self.state.view = View::Play;
        self.last_input = Instant::now();
        if let Some(at) = back {
            self.seek(at, cx);
        }
        self.changed(cx);
    }

    // ---- motion --------------------------------------------------------------------------

    /// A card of the strip leaves it and becomes the picture.
    pub(super) fn fly(&mut self, k: usize) {
        let Some(y) = self.motion.card_y(k) else { return };
        let from = Box2 { x: self.motion.card_x(k), y, w: layout::CARD_W, h: layout::CARD_H, r: 12. };
        let art = match self.tab() {
            Some(Tab::Scenes) => self.page.sheet.scenes.get(k).map(|s| s.image.clone()),
            _ => self.episodes().nth(k).and_then(|e| e.image.clone()),
        };
        self.flight = art.map(|art| Flight::new(art, from, self.full_picture()));
    }

    /// Advances what only exists during a film. Returns whether something still moves.
    pub(super) fn step_film(&mut self, reduced: bool, cx: &mut Context<Self>) -> bool {
        let mut moving = false;
        let ready = self.playing.as_ref().is_none_or(|p| p.shown.is_some());
        if let Some(flight) = &mut self.flight {
            let now = ui::anim::now(cx);
            let dt = flight.last.map_or(0., |last| (now - last).as_secs_f32()).min(ui::anim::MAX_STEP);
            flight.last = Some(now);
            flight.at.iter_mut().for_each(|s| _ = s.step(dt, reduced));
            if ready && flight.born.elapsed() > FLIGHT {
                flight.landing.get_or_insert(now);
            }
            moving = true;
            if flight.landing.is_some_and(|since| since.elapsed() > LAND) {
                self.flight = None;
            }
        }
        if let Some((_, since)) = &mut self.leaving {
            // The film that starts takes the place of its preview: nothing shows between the two.
            if !ready {
                *since = Instant::now();
            } else if since.elapsed() > FADE {
                self.leaving = None;
            }
        }
        moving |= self.leaving.is_some() && ready;
        let (idle, view, scenes) = (self.last_input.elapsed() > CALM, self.state.view, self.state.scenes);
        let Some(p) = &mut self.playing else { return moving };
        if p.launched.is_some_and(|since| since.elapsed() > LAUNCH) {
            p.launched = None;
            self.motion.tune_picture(Tune::PICTURE);
        }
        let show = view == View::Play && !scenes && !(idle && p.on && p.menu.is_none() && !p.line.busy());
        if !show && p.controls.goal > 0. && view == View::Play && !scenes {
            cx.hide_cursor_until_mouse_moves();
        }
        p.controls.goal = if show { 1. } else { 0. };
        let now = ui::anim::now(cx);
        let dt = p.last.map_or(0., |last| (now - last).as_secs_f32()).min(ui::anim::MAX_STEP);
        let stepping = p.controls.step(dt, reduced);
        p.last = stepping.then_some(now);
        let fading = p.shown.is_some_and(|since| since.elapsed() < FADE);
        moving | stepping | p.line.step(now, reduced) | fading | p.launched.is_some() | !p.born.done(1900)
    }
}

/// `The White Lotus, saison 1, épisode 4`.
pub(super) fn heading(what: &What) -> String {
    match what.episode {
        None => what.title.clone(),
        Some((0, number)) => format!("{}, {} {number}", what.title, tr("bonus", "special")),
        Some((season, number)) => {
            format!("{}, {} {season}, {} {number}", what.title, tr("saison", "season"), tr("épisode", "episode"))
        }
    }
}

fn refused(refusal: &Refusal, local: bool) -> &'static str {
    let reason = match refusal {
        Refusal::Offline => return tr("Silo ne répond pas.", "Silo does not answer."),
        Refusal::Other if local => return tr("Ce fichier ne se lit pas.", "This file cannot be played."),
        Refusal::Other => return tr("La lecture ne démarre pas.", "Playback does not start."),
        Refusal::Server(reason) => reason.as_str(),
    };
    if reason.starts_with("source_") {
        tr("Silo ne trouve plus ce fichier.", "Silo cannot find this file any more.")
    } else if reason.ends_with("_unsupported") || reason.contains("transcod") || reason.contains("version") {
        tr("Ni ce PC ni Silo ne savent lire ce fichier.", "Neither this PC nor Silo can play this file.")
    } else {
        tr("Silo refuse la lecture.", "Silo refuses to play it.")
    }
}

/// The subtitles to start with, from the habits the server keeps for this profile.
fn first_subtitle(detail: &WatchDetail, audio: Option<usize>, tracks: &[SubtitleInventoryItemV3]) -> Option<String> {
    // Who never told the server what they read reads the language of the app.
    let habit = detail.effective_subtitle_language.as_deref().filter(|l| !l.is_empty());
    let wanted = Some(language(habit.unwrap_or(tr("fr", "en"))));
    let heard = detail.versions.first().and_then(|v| v.audio_tracks.get(audio?)).and_then(|t| t.language.as_deref());
    let heard = heard.map(language);
    let spoken = |t: &&SubtitleInventoryItemV3| t.language.as_deref().map(language);
    let playable = || tracks.iter().filter(|t| !t.unplayable);
    let forced = |of: &Option<String>| playable().find(|t| t.forced && spoken(t) == *of && of.is_some());
    let found = match detail.effective_subtitle_mode.as_deref().unwrap_or("auto") {
        "off" => None,
        "always" => {
            let same = detail.effective_subtitle_track_signature.as_ref().and_then(|s| {
                let of = s.language.as_deref().map(language);
                playable().find(|t| {
                    spoken(t) == of
                        && t.label == s.label
                        && t.forced == s.forced
                        && t.hearing_impaired == s.hearing_impaired
                })
            });
            let whole = || playable().filter(|t| spoken(t) == wanted && !t.forced && wanted.is_some());
            same.or_else(|| whole().find(|t| !t.hearing_impaired)).or_else(|| whole().next())
        }
        "forced_only" => forced(&heard),
        _ if wanted.is_some() && heard.is_some() && wanted != heard => {
            let whole = || playable().filter(|t| spoken(t) == wanted && !t.forced);
            whole().find(|t| !t.hearing_impaired).or_else(|| whole().next())
        }
        _ => forced(&heard),
    };
    found.map(|t| t.track_id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detail(mode: &str, wanted: &str, heard: &str) -> WatchDetail {
        let version = serde_json::json!({
            "file_id": "1", "resolution": "1080p", "duration_seconds": 100.,
            "audio_tracks": [{ "language": heard }],
        });
        serde_json::from_value(serde_json::json!({
            "content_id": "a", "versions": [version],
            "effective_subtitle_language": wanted, "effective_subtitle_mode": mode,
        }))
        .unwrap()
    }

    fn track(id: &str, language: &str, forced: bool, impaired: bool) -> SubtitleInventoryItemV3 {
        serde_json::from_value(serde_json::json!({
            "track_id": id, "combined_index": 0, "source": "embedded", "delivery": "sidecar",
            "language": language, "forced": forced, "default": false, "hearing_impaired": impaired,
        }))
        .unwrap()
    }

    #[test]
    fn subtitles_follow_the_habits_of_the_profile() {
        let tracks = [
            track("sdh", "fre", false, true),
            track("fr", "fr", false, false),
            track("forced", "fra", true, false),
            track("en", "eng", false, false),
        ];
        let first = |mode, wanted, heard| first_subtitle(&detail(mode, wanted, heard), Some(0), &tracks);
        assert_eq!(first("auto", "fr", "eng").as_deref(), Some("fr"), "a film in another language");
        assert_eq!(first("auto", "fr", "fre").as_deref(), Some("forced"), "only what is not in French");
        assert_eq!(first("always", "en", "eng").as_deref(), Some("en"));
        assert_eq!(first("off", "fr", "eng"), None);
        assert_eq!(first("forced_only", "", "jpn"), None);
    }
}
