//! Everything slow, away from the window: the network, the database, the files. The window sends work with
//! [`Backend::run`] and hears about changes as [`News`].

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use library::sync;
use library::{Art, Db, Library, Remote};
use serde::{Deserialize, Serialize};
use silo::types::{CalendarEvent, MediaRequest};
use silo::{Change, Client, Proof, Tokens, Url};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

/// The whole catalog is listed again after this long: events do not tell what was removed.
const LISTING: Duration = Duration::from_secs(2 * 3600);
/// Events come in bursts.
const CALM: Duration = Duration::from_millis(1500);
/// Between two pages read ahead: the server has other things to do.
const GENTLE: Duration = Duration::from_millis(250);
/// A shot of Tears of Steel, (CC) Blender Foundation.
pub const WELCOME: &[u8] = include_bytes!("../assets/welcome.jpg");
const LISTED: &str = "listed";
/// Images kept on disk.
const PICTURES: u64 = 1 << 30;

/// What the window has to know.
pub enum News {
    Content(Box<Content>),
    /// The server answers, or stopped.
    Online(bool),
    /// The session changed and has to be kept.
    Session,
    /// The user has to sign in again.
    SignedOut,
    /// The profile asks for its PIN again.
    Locked,
}

#[derive(Default)]
pub struct Content {
    pub library: Library,
    pub requests: Vec<MediaRequest>,
    pub calendar: Vec<CalendarEvent>,
    /// The server gave its whole catalog, once at least: an empty library is really empty.
    pub whole: bool,
}

/// Who the app belongs to. No secret here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Account {
    /// `https://silo.example.org/`. None when only the files of this PC are used.
    pub server: Option<String>,
    pub profile: Option<Who>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Who {
    pub id: String,
    pub name: String,
}

/// What goes to the keyring.
#[derive(Serialize, Deserialize)]
pub struct Session {
    pub tokens: Tokens,
    pub profile: Option<Proof>,
}

struct Paths {
    data: PathBuf,
    cache: PathBuf,
    /// Where the session is kept instead of the keyring, for development only.
    session: Option<PathBuf>,
}

pub struct Backend {
    runtime: Option<Runtime>,
    paths: Paths,
    news: flume::Sender<News>,
    /// None on the first launch.
    pub account: Option<Account>,
    pub client: Option<Client>,
    db: Option<Db>,
    /// For the images, which are asked for from other threads.
    images: Arc<Images>,
    service: Option<tokio::task::JoinHandle<()>>,
}

impl Paths {
    fn find() -> Self {
        let xdg = |name: &str, default: &str| {
            let home = || std::env::home_dir().unwrap_or_default().join(default);
            std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(home).join("rushes")
        };
        let mock = || std::env::var_os("RUSHES_MOCK").map(|_| std::env::temp_dir().join("rushes-mock"));
        match std::env::var_os("RUSHES_DATA").map(PathBuf::from).or_else(mock) {
            Some(root) => {
                Self { data: root.join("data"), cache: root.join("cache"), session: Some(root.join("session.json")) }
            }
            None => Self {
                data: xdg("XDG_DATA_HOME", ".local/share"),
                cache: xdg("XDG_CACHE_HOME", ".cache"),
                session: None,
            },
        }
    }

    /// One database per profile of a server.
    fn database(&self, account: &Account) -> PathBuf {
        let name = match (&account.server, &account.profile) {
            (Some(server), Some(profile)) => format!("{server}-{}", profile.id),
            _ => "pc".to_owned(),
        };
        let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        self.data.join(format!("{name}.db"))
    }
}

impl Backend {
    /// Reads who the user is, and starts reading what they have.
    pub fn open(news: flume::Sender<News>) -> std::io::Result<Self> {
        let paths = Paths::find();
        std::fs::create_dir_all(&paths.data)?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("rushes-net")
            .enable_all()
            .build()?;
        let account = std::fs::read(paths.data.join("account.json")).ok();
        let account = account.and_then(|text| serde_json::from_slice::<Account>(&text).ok());
        let images = Arc::new(Images {
            dir: paths.cache.join("art"),
            handle: runtime.handle().clone(),
            client: Mutex::default(),
        });
        let mut backend =
            Self { runtime: Some(runtime), paths, news, account, client: None, db: None, images, service: None };
        backend.open_database();
        let dir = backend.images.dir.clone();
        backend.spawn_blocking(move || prune(&dir));
        Ok(backend)
    }

    fn open_database(&mut self) {
        let Some(account) = self.account.as_ref().filter(|a| a.server.is_none() || a.profile.is_some()) else { return };
        match Db::open(&self.paths.database(account)) {
            Ok(db) => {
                self.db = Some(db.clone());
                let news = self.news.clone();
                self.spawn_blocking(move || show(&db, &news));
            }
            // Shown as an empty library that fills again.
            Err(error) => log::error!("{error}"),
        }
    }

    pub fn fetcher(&self) -> impl Fn(&Art) -> Result<Vec<u8>, artwork::Error> + Send + Sync + use<> {
        let images = self.images.clone();
        move |art| match art {
            Art::File(path) => Ok(std::fs::read(path)?),
            Art::Silo(address) | Art::Part(address, _) => images.get(address),
            Art::Welcome => Ok(WELCOME.to_vec()),
        }
    }

    fn spawn_blocking(&self, work: impl FnOnce() + Send + 'static) {
        if let Some(runtime) = &self.runtime {
            runtime.spawn_blocking(work);
        }
    }

    /// Runs `work` away from the window. The answer can be awaited there. None if the app is closing.
    pub fn run<T: Send + 'static, F: Future<Output = T> + Send + 'static>(
        &self,
        work: F,
    ) -> impl Future<Output = Option<T>> + use<T, F> {
        let (send, receive) = tokio::sync::oneshot::channel();
        if let Some(runtime) = &self.runtime {
            runtime.spawn(async move { _ = send.send(work.await) });
        }
        async move { receive.await.ok() }
    }

    /// Reads the library again and shows it.
    pub fn show_again(&self) {
        if let Some(db) = self.db.clone() {
            let news = self.news.clone();
            self.spawn_blocking(move || show(&db, &news));
        }
    }

    /// What the window reads and marks. None with the sample content.
    pub fn db(&self) -> Option<Db> {
        self.db.clone()
    }

    // ---- account -------------------------------------------------------------------------

    pub fn session_file(&self) -> Option<&Path> {
        self.paths.session.as_deref()
    }

    /// The session as it has to be kept, None when there is nothing to keep.
    pub fn session(&self) -> Option<Session> {
        let client = self.client.as_ref()?;
        Some(Session { tokens: client.tokens()?, profile: client.profile() })
    }

    pub fn set_account(&mut self, account: Option<Account>) {
        let file = self.paths.data.join("account.json");
        let written = match &account {
            Some(account) => {
                serde_json::to_vec_pretty(account).map_err(Into::into).and_then(|text| std::fs::write(&file, text))
            }
            None => std::fs::remove_file(&file),
        };
        if let Err(error) = written {
            log::error!("the account cannot be written: {error}");
        }
        self.account = account;
    }

    /// A client for `server`, not signed in unless a session is given.
    pub fn connect(&mut self, server: Url, session: Option<Session>) -> silo::Result<Client> {
        self.stop();
        let news = self.news.clone();
        let (tokens, profile) = session.map_or((None, None), |s| (Some(s.tokens), s.profile));
        let client = Client::new(server, tokens, profile, move || _ = news.send(News::Session))?;
        self.client = Some(client.clone());
        *self.images.client.lock().unwrap_or_else(PoisonError::into_inner) = Some(client.clone());
        Ok(client)
    }

    /// The profile was chosen: opens its library and keeps it up to date from now on.
    pub fn enter(&mut self, account: Account) {
        self.stop();
        if self.account.as_ref() != Some(&account) || self.db.is_none() {
            self.set_account(Some(account));
            self.open_database();
        }
        self.serve();
    }

    /// Keeps the library up to date.
    pub fn serve(&mut self) {
        self.stop();
        let (Some(client), Some(db), Some(runtime)) = (&self.client, &self.db, &self.runtime) else { return };
        self.service = Some(runtime.spawn(serve(client.clone(), db.clone(), self.news.clone())));
    }

    fn stop(&mut self) {
        if let Some(service) = self.service.take() {
            service.abort();
        }
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        // Never wait for a request when the window closes.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// Reads the database and shows it.
fn show(db: &Db, news: &flume::Sender<News>) {
    let started = Instant::now();
    let read = || -> library::db::Result<Content> {
        Ok(Content {
            library: db.read()?,
            requests: db.note(sync::REQUESTS)?.unwrap_or_default(),
            calendar: db.note(sync::CALENDAR)?.unwrap_or_default(),
            whole: db.note::<SystemTime>(LISTED)?.is_some(),
        })
    };
    match read() {
        Ok(content) => {
            log::debug!("{} titles read in {:?}", content.library.titles.len(), started.elapsed());
            _ = news.send(News::Content(Box::new(content)));
        }
        Err(error) => log::error!("{error}"),
    }
}

/// What is out of date.
#[derive(Default)]
struct Stale {
    marks: bool,
    news: bool,
    catalog: bool,
    all: bool,
}

/// Follows the server until the session ends.
async fn serve(client: Client, db: Db, news: flume::Sender<News>) {
    let (tell, mut changes) = mpsc::unbounded_channel();
    let listening = tokio::spawn(silo::listen(client.clone(), move |change| tell.send(change).is_ok()));
    // Stops with this task.
    let _listening = AbortOnDrop(listening);
    let mut ahead: Option<AbortOnDrop<()>> = None;
    loop {
        let first = tokio::select! {
            change = changes.recv() => match change {
                Some(change) => change,
                // The listener only ends with the session.
                None => {
                    let locked = matches!(sync::marks(&client, &db).await, Err(sync::Error::Silo(silo::Error::Locked)));
                    _ = news.send(if locked { News::Locked } else { News::SignedOut });
                    return;
                }
            },
            () = tokio::time::sleep(LISTING) => Change::Connected,
        };
        let mut stale = Stale::default();
        let mut note = |change| match change {
            Change::Connected => {
                stale = Stale { marks: true, news: true, catalog: true, all: true };
                _ = news.send(News::Online(true));
            }
            Change::Lost => _ = news.send(News::Online(false)),
            Change::Catalog => stale.catalog = true,
            Change::Marks => stale.marks = true,
            Change::News => stale.news = true,
        };
        note(first);
        if first != Change::Connected && first != Change::Lost {
            tokio::time::sleep(CALM).await;
        }
        while let Ok(change) = changes.try_recv() {
            note(change);
        }
        let all = stale.all && listed_ago(&db).is_none_or(|ago| ago >= LISTING);
        let done = refresh(&client, &db, &news, &stale, all).await;
        match done {
            Ok(()) => {
                if stale.catalog || stale.all {
                    ahead = Some(AbortOnDrop(tokio::spawn(read_ahead(client.clone(), db.clone(), news.clone()))));
                }
            }
            Err(error) => log::warn!("the library is not up to date: {error}"),
        }
        // Read again what is on disk even after a failure: a part of it is new.
        if stale.marks || stale.news || stale.catalog {
            let (db, news) = (db.clone(), news.clone());
            _ = tokio::task::spawn_blocking(move || show(&db, &news)).await;
        }
        _ = &ahead;
    }
}

/// Time since the last full listing, kept across launches.
fn listed_ago(db: &Db) -> Option<Duration> {
    let at = db.note::<SystemTime>(LISTED).ok().flatten()?;
    at.elapsed().ok()
}

struct AbortOnDrop<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn refresh(
    client: &Client,
    db: &Db,
    news: &flume::Sender<News>,
    stale: &Stale,
    all: bool,
) -> library::sync::Result<()> {
    // One part that a server refuses does not keep the others from being read.
    let marks = if stale.marks { sync::marks(client, db).await } else { Ok(()) };
    let requests = if stale.news { sync::news(client, db).await } else { Ok(()) };
    if stale.catalog && !all {
        sync::latest(client, db).await?;
    }
    if all {
        sync::catalog(client, db, || show(db, news)).await?;
        db.set_note(LISTED, &SystemTime::now())?;
    }
    marks.and(requests)
}

/// Reads the pages of the titles one after the other, for the filter by director and for the offline mode.
async fn read_ahead(client: Client, db: Db, news: flume::Sender<News>) {
    const BATCH: usize = 40;
    loop {
        let Ok(ids) = db.without_detail(BATCH) else { return };
        for id in &ids {
            match sync::detail(&client, &db, id).await {
                Ok(()) => {}
                Err(sync::Error::Silo(silo::Error::Refused { status: 404, .. } | silo::Error::Unexpected(_))) => {
                    _ = db.skip_detail(id);
                }
                Err(error) => {
                    log::debug!("reading ahead stops: {error}");
                    return;
                }
            }
            tokio::time::sleep(GENTLE).await;
        }
        if !ids.is_empty() {
            show(&db, &news);
        }
        if ids.len() < BATCH {
            return;
        }
    }
}

// ---- images ------------------------------------------------------------------------------

struct Images {
    dir: PathBuf,
    handle: tokio::runtime::Handle,
    client: Mutex<Option<Client>>,
}

impl Images {
    /// From the disk, or from the server. Called on a thread that may wait.
    fn get(&self, address: &Remote) -> Result<Vec<u8>, artwork::Error> {
        let file = self.dir.join(file_name(address.path()));
        if let Ok(bytes) = std::fs::read(&file) {
            return Ok(bytes);
        }
        let client = self.client.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let bytes =
            self.handle.block_on(client.ok_or(artwork::Error::Missing)?.image(&address.0)).map_err(|error| {
                log::debug!("image: {error}");
                artwork::Error::Missing
            })?;
        // Written aside, then moved: a cut leaves no half image.
        let part = file.with_extension(format!("part{:?}", std::thread::current().id()));
        let written = std::fs::create_dir_all(&self.dir)
            .and_then(|()| std::fs::write(&part, &bytes))
            .and_then(|()| std::fs::rename(&part, &file));
        if let Err(error) = written {
            log::warn!("an image cannot be kept: {error}");
        }
        Ok(bytes)
    }
}

/// FNV-1a over 128 bits: short, stable across versions, and no collision to fear for a few thousand names.
fn file_name(path: &str) -> String {
    let mut hash: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for byte in path.bytes() {
        hash = (hash ^ u128::from(byte)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    format!("{hash:032x}")
}

/// Forgets the images read the longest ago, past the space they may take.
fn prune(dir: &Path) {
    let Ok(files) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<_> = files
        .flatten()
        .filter_map(|file| {
            let data = file.metadata().ok()?;
            Some((data.accessed().or_else(|_| data.modified()).ok()?, data.len(), file.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, size, path) in files {
        if total <= PICTURES {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_name_when_its_signature_changes() {
        let name = |address: &str| file_name(Remote(address.into()).path());
        assert_eq!(name("/a/b.jpg?sig=1"), name("/a/b.jpg?sig=2"));
        assert_ne!(name("/a/b.jpg"), name("/a/c.jpg"));
    }

    #[test]
    fn each_profile_has_its_database() {
        let paths = Paths { data: "/d".into(), cache: "/c".into(), session: None };
        let account = |server: &str, id: &str| Account {
            server: Some(server.into()),
            profile: Some(Who { id: id.into(), name: String::new() }),
        };
        let a = paths.database(&account("https://a.org/", "1"));
        assert_ne!(a, paths.database(&account("https://a.org/", "2")));
        assert_eq!(a, Path::new("/d/https---a-org--1.db"));
        assert_eq!(paths.database(&Account::default()), Path::new("/d/pc.db"));
    }
}
