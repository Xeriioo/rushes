//! The video files of this PC: a thread that scans the folders the user chose, watches them, and writes what it finds
//! in the library that is open. Nothing here ever writes in those folders.

use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use library::Db;
use library::local::{Local, LocalEpisode};
use library::text::fold;
use pc::{Index, Lookup, Probe, Video, Work};
use player::{LoadRequest, Player, PlayerConfig, PlayerEvent};
use silo::Client;
use tokio::runtime::Handle;

use crate::backend::{News, Teller, show};
use crate::i18n::french;

/// A file that was still being written is looked at again after this long.
const UNSETTLED: Duration = Duration::from_secs(20);
/// How long a file may take to say its length.
const PROBE: Duration = Duration::from_secs(8);
/// Answers written at once.
const HANDFUL: usize = 12;
/// Between two questions to the server.
const GENTLE: Duration = Duration::from_millis(250);

pub enum Ask {
    /// The library that is open now. None between two.
    Library(Option<(Db, Teller)>),
    /// Who can say what a film is.
    Client(Option<Client>),
    /// The folders the user chose.
    Folders(Vec<PathBuf>),
    Scan,
    /// The catalog of the server changed: a file may be one of its films.
    Again,
    Match(PathBuf, Box<Work>),
    Unmatch(PathBuf),
    /// Files opened from elsewhere, or dropped on the window.
    Open(Vec<PathBuf>),
    Stop,
}

/// The thread. It ends with this.
pub struct Service {
    asks: Sender<Ask>,
    /// A scan that is no longer wanted.
    cancel: Arc<AtomicBool>,
}

impl Service {
    pub fn start(index: PathBuf, handle: Handle) -> std::io::Result<Self> {
        let (asks, receive) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (again, stop) = (asks.clone(), cancel.clone());
        std::thread::Builder::new().name("rushes-pc".into()).spawn(move || {
            match Index::open(index) {
                Ok(index) => Files::new(index, again, stop, handle).run(&receive),
                Err(error) => log::error!("the files of this PC cannot be listed: {error}"),
            };
        })?;
        Ok(Self { asks, cancel })
    }

    pub fn ask(&self, ask: Ask) {
        if matches!(ask, Ask::Folders(_) | Ask::Stop) {
            self.cancel.store(true, Ordering::Relaxed);
        }
        _ = self.asks.send(ask);
    }

    pub fn asker(&self) -> Sender<Ask> {
        self.asks.clone()
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.ask(Ask::Stop);
    }
}

struct Files {
    index: Index,
    asks: Sender<Ask>,
    cancel: Arc<AtomicBool>,
    handle: Handle,
    library: Option<(Db, Teller)>,
    client: Option<Client>,
    folders: Vec<PathBuf>,
    /// Opened from elsewhere, until the app closes.
    extra: Vec<Video>,
    /// To open once there is a library.
    waiting: Vec<PathBuf>,
    watcher: Option<pc::Watcher>,
    rescan: Option<Instant>,
}

impl Files {
    fn new(index: Index, asks: Sender<Ask>, cancel: Arc<AtomicBool>, handle: Handle) -> Self {
        Self {
            index,
            asks,
            cancel,
            handle,
            library: None,
            client: None,
            folders: Vec::new(),
            extra: Vec::new(),
            waiting: Vec::new(),
            watcher: None,
            rescan: None,
        }
    }

    fn run(mut self, asks: &Receiver<Ask>) {
        loop {
            let ask = match self.rescan {
                Some(at) => match asks.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(ask) => ask,
                    Err(RecvTimeoutError::Timeout) => Ask::Scan,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match asks.recv() {
                    Ok(ask) => ask,
                    Err(_) => return,
                },
            };
            match ask {
                Ask::Stop => return,
                Ask::Library(library) => {
                    self.library = library;
                    self.publish();
                    let waiting = std::mem::take(&mut self.waiting);
                    self.open(waiting);
                }
                Ask::Client(client) => self.client = client,
                Ask::Folders(folders) => {
                    self.folders = folders;
                    self.watch();
                    self.scan();
                }
                Ask::Scan => self.scan(),
                Ask::Again => {
                    self.publish();
                    self.identify();
                }
                Ask::Match(path, work) => {
                    match self.index.set_match(&path, *work) {
                        Ok(()) => self.describe_again(&path),
                        Err(error) => log::error!("{error}"),
                    }
                    self.publish();
                    self.identify();
                }
                Ask::Unmatch(path) => {
                    match self.index.remove_match(&path) {
                        Ok(()) => self.describe_again(&path),
                        Err(error) => log::error!("{error}"),
                    }
                    self.publish();
                }
                Ask::Open(files) => self.open(files),
            }
        }
    }

    fn watch(&mut self) {
        self.watcher = None;
        if self.folders.is_empty() {
            return;
        }
        let asks = self.asks.clone();
        match pc::watch(&self.folders, move || _ = asks.send(Ask::Scan)) {
            Ok(watcher) => self.watcher = Some(watcher),
            Err(error) => log::warn!("{error}"),
        }
    }

    fn scan(&mut self) {
        self.rescan = None;
        self.cancel.store(false, Ordering::Relaxed);
        if self.folders.is_empty() && self.index.videos().is_empty() {
            return self.publish();
        }
        self.tell(News::Scanning(true));
        let started = Instant::now();
        let prober = Prober::default();
        let report = self.index.scan(&self.folders, &|path| prober.probe(path), &self.cancel);
        match report {
            Ok(report) => {
                log::debug!("{} files in {:?}", self.index.videos().len(), started.elapsed());
                for folder in report.missing.iter().chain(&report.unreadable) {
                    log::warn!("a folder cannot be read: {}", folder.display());
                }
                if !report.unsettled.is_empty() {
                    self.rescan = Some(Instant::now() + UNSETTLED);
                }
            }
            Err(error) => log::error!("{error}"),
        }
        self.publish();
        self.identify();
        self.tell(News::Scanning(false));
    }

    fn tell(&self, news: News) {
        if let Some((_, teller)) = &self.library {
            teller.send(news);
        }
    }

    fn videos(&self) -> Vec<Video> {
        let mut videos = self.index.videos();
        let more: Vec<Video> =
            self.extra.iter().filter(|e| !videos.iter().any(|v| v.path == e.path)).cloned().collect();
        videos.extend(more);
        videos
    }

    /// Writes the files in the library, and shows them.
    fn publish(&self) {
        let Some((db, teller)) = &self.library else { return };
        let videos = self.videos();
        if videos.is_empty() && !db.has_local().unwrap_or(false) {
            return teller.send(News::Files(videos));
        }
        let files: Vec<Local> = videos.iter().map(local).collect();
        if let Err(error) = db.put_local(&files) {
            log::error!("{error}");
        }
        show(db, teller);
        teller.send(News::Files(videos));
    }

    fn describe_again(&mut self, path: &Path) {
        let Some(k) = self.extra.iter().position(|v| v.path == path) else { return };
        let prober = Prober::default();
        match self.index.describe(path, &|path| prober.probe(path)) {
            Ok(video) => self.extra[k] = video,
            Err(error) => log::warn!("{error}"),
        }
    }

    fn open(&mut self, files: Vec<PathBuf>) {
        if self.library.is_none() {
            return self.waiting.extend(files);
        }
        let prober = Prober::default();
        let mut opened = None;
        for file in files {
            match self.index.describe(&file, &|path| prober.probe(path)) {
                Ok(video) => {
                    opened.get_or_insert_with(|| video.path.clone());
                    self.extra.retain(|v| v.path != video.path);
                    self.extra.push(video);
                }
                Err(error) => log::warn!("{error}"),
            }
        }
        let Some(opened) = opened else { return };
        self.publish();
        self.tell(News::Opened(opened));
        self.identify();
    }

    /// Asks the server what the films are: it knows how to ask TMDB.
    fn identify(&mut self) {
        let Some(client) = self.client.clone() else { return };
        let language = if french() { "fr" } else { "en" };
        let mut answers = Vec::new();
        for lookup in self.index.lookups(language) {
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            match self.handle.block_on(find(&client, &lookup)) {
                Ok(Some(work)) => answers.push(lookup.answer(language, work)),
                Ok(None) => continue,
                Err(error) => {
                    log::debug!("the server cannot say what the files are: {error}");
                    break;
                }
            }
            if answers.len() >= HANDFUL {
                self.record(std::mem::take(&mut answers));
            }
            std::thread::sleep(GENTLE);
        }
        if !answers.is_empty() {
            self.record(answers);
        }
    }

    fn record(&mut self, answers: Vec<pc::Answer>) {
        if let Err(error) = self.index.record(answers) {
            log::error!("{error}");
        }
        self.publish();
    }
}

/// None when the server cannot be asked that way, `Some(None)` when it does not know.
async fn find(client: &Client, lookup: &Lookup) -> silo::Result<Option<Option<Work>>> {
    let kind = lookup.kind();
    let name = if kind == pc::Kind::Series { "series" } else { "movie" };
    let id = match (lookup.id(), lookup.title()) {
        (Some(id), _) => id,
        (None, Some((title, year))) => {
            let folded = fold(title);
            let found = client.search_requests(title).await?;
            let mut same = found
                .iter()
                .filter(|r| r.media_type == name && fold(&r.title) == folded && r.year == Some(u32::from(year)));
            // Two films with one name and one year: nobody can tell.
            match (same.next().and_then(|r| u64::try_from(r.tmdb_id).ok()), same.next()) {
                (Some(id), None) => id,
                _ => return Ok(Some(None)),
            }
        }
        _ => return Ok(None),
    };
    let known = match client.request_detail(name, &id.to_string()).await {
        Ok(known) => known,
        Err(silo::Error::Refused { status: 404, .. }) => return Ok(Some(None)),
        Err(error) => return Err(error),
    };
    Ok(Some(Some(Work {
        kind,
        title: known.title,
        year: known.year.and_then(|y| u16::try_from(y).ok()),
        tmdb: Some(id),
        overview: known.overview.unwrap_or_default(),
        director: known.director.unwrap_or_else(|| known.creators.join(", ")),
        poster: known.poster_path,
        ..Work::default()
    })))
}

fn date(at: SystemTime) -> String {
    jiff::Timestamp::try_from(at).map(|at| at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()).unwrap_or_default()
}

/// The name of a file, for one that nobody knows.
pub fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn local(video: &Video) -> Local {
    let file = |path: &Option<PathBuf>| path.as_ref().and_then(|p| Some(format!("file:{}", p.to_str()?)));
    let mut local = Local {
        path: video.path.clone(),
        size: video.size,
        absent: video.absent,
        kind: library::Kind::Video,
        title: file_name(&video.path),
        year: 0,
        tmdb: None,
        imdb: None,
        minutes: video.minutes.unwrap_or(0.),
        by: String::new(),
        overview: String::new(),
        poster: file(&video.artwork.poster),
        backdrop: file(&video.artwork.backdrop),
        added: date(video.added),
        episode: None,
    };
    // An episode without a number has no place in its series.
    let Some(known) = video.identity.as_ref().filter(|i| i.work.kind == pc::Kind::Film || i.episode.is_some()) else {
        return local;
    };
    let work = &known.work;
    local.kind = if work.kind == pc::Kind::Series { library::Kind::Series } else { library::Kind::Film };
    local.title = work.title.clone();
    local.year = work.year.map_or(0, u32::from);
    (local.tmdb, local.imdb) = (work.tmdb, work.imdb.clone());
    (local.by, local.overview) = (work.director.clone(), work.overview.clone());
    local.poster = local.poster.or_else(|| silo::requests::poster(work.poster.as_deref()?));
    local.episode = known.episode.as_ref().map(|e| LocalEpisode {
        season: e.season,
        number: e.number,
        title: e.title.clone(),
        overview: e.overview.clone(),
        still: file(&video.artwork.thumb),
    });
    local
}

/// Reads how long files are, with a player that shows and plays nothing. Made for the first file only.
#[derive(Default)]
struct Prober(OnceCell<Option<(Player, flume::Receiver<PlayerEvent>)>>);

impl Prober {
    fn probe(&self, path: &Path) -> Option<Probe> {
        let made = self.0.get_or_init(|| {
            Player::new(PlayerConfig::default(), player::Backend::Headless)
                .map_err(|error| log::warn!("the length of files cannot be read: {error}"))
                .ok()
        });
        let (player, events) = made.as_ref()?;
        while events.try_recv().is_ok() {}
        let load = LoadRequest { paused: true, silent: true, ..LoadRequest::new(path.to_str()?) };
        player.load(&load).ok()?;
        let until = Instant::now() + PROBE;
        let mut minutes = None;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match events.recv_timeout(left) {
                Ok(PlayerEvent::Duration(seconds)) if seconds > 0. => {
                    minutes = Some((seconds / 60.) as f32);
                    break;
                }
                Ok(PlayerEvent::Failed(_) | PlayerEvent::Shutdown) | Err(_) => break,
                Ok(_) => {}
            }
        }
        _ = player.stop();
        minutes.map(|minutes| Probe { minutes })
    }
}
