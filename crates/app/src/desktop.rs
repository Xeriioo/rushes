//! What the desktop knows of the film: media keys and shell widgets through MPRIS, and a screen that stays on through
//! the XDG portal. Without a session bus, nothing of it exists and the film plays all the same.
//!
//! The MPRIS server stays on one thread: it has its own, and the window talks to it through channels.

use std::rc::Rc;

use ashpd::desktop::Request;
use ashpd::desktop::inhibit::{InhibitFlags, InhibitOptions, InhibitProxy};
use ashpd::desktop::network_monitor::NetworkMonitor;
use mpris_server::{Metadata, PlaybackStatus, Player, Time, TrackId};

use crate::i18n::tr;

/// Whether the connection is paid by the amount. When nobody says so, it is not.
pub async fn metered() -> bool {
    match NetworkMonitor::new().await {
        Ok(network) => network.is_metered().await.unwrap_or(false),
        Err(_) => false,
    }
}

/// What the desktop asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Remote {
    PlayPause,
    Play,
    Pause,
    Stop,
    Next,
    /// Seconds from here.
    SeekBy(f64),
    /// Second of the film.
    SeekTo(f64),
}

/// The film, as the desktop shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    pub title: String,
    pub length: f64,
    pub position: f64,
    pub playing: bool,
}

pub struct Desktop {
    now: flume::Sender<Option<Now>>,
}

impl Desktop {
    pub fn start() -> (Self, flume::Receiver<Remote>) {
        let (now, shown) = flume::unbounded();
        let (tell, remote) = flume::unbounded();
        let thread = std::thread::Builder::new().name("desktop".into()).spawn(move || {
            match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => tokio::task::LocalSet::new().block_on(&runtime, serve(shown, tell)),
                Err(error) => log::warn!("no media keys: {error}"),
            }
        });
        if let Err(error) = thread {
            log::warn!("no media keys: {error}");
        }
        (Self { now }, remote)
    }

    /// None when nothing is watched.
    pub fn show(&self, now: Option<Now>) {
        _ = self.now.send(now);
    }
}

async fn player(tell: flume::Sender<Remote>) -> mpris_server::zbus::Result<Rc<Player>> {
    let player = Player::builder(crate::APP_ID)
        .identity(crate::NAME)
        .desktop_entry(crate::APP_ID)
        .can_play(true)
        .can_pause(true)
        .can_seek(true)
        .can_go_next(true)
        .can_control(true)
        .build()
        .await?;
    let says = |remote: Remote| {
        let tell = tell.clone();
        move |_: &Player| _ = tell.send(remote)
    };
    player.connect_play_pause(says(Remote::PlayPause));
    player.connect_play(says(Remote::Play));
    player.connect_pause(says(Remote::Pause));
    player.connect_stop(says(Remote::Stop));
    player.connect_next(says(Remote::Next));
    let seek = tell.clone();
    player.connect_seek(move |_, by| _ = seek.send(Remote::SeekBy(by.as_micros() as f64 / 1e6)));
    player.connect_set_position(move |_, _, to| _ = tell.send(Remote::SeekTo(to.as_micros() as f64 / 1e6)));
    Ok(Rc::new(player))
}

async fn serve(shown: flume::Receiver<Option<Now>>, tell: flume::Sender<Remote>) {
    let player = match player(tell).await {
        Ok(player) => {
            tokio::task::spawn_local(player.run());
            Some(player)
        }
        Err(error) => {
            log::info!("no media keys: {error}");
            None
        }
    };
    let mut last: Option<Now> = None;
    let mut awake = None;
    while let Ok(now) = shown.recv_async().await {
        let playing = now.as_ref().is_some_and(|n| n.playing);
        if let Some(player) = &player
            && let Err(error) = tell_desktop(player, last.as_ref(), now.as_ref()).await
        {
            log::debug!("the desktop was not told: {error}");
        }
        // Tried once per start of a film: a desktop without the portal would be asked each second.
        if playing != last.as_ref().is_some_and(|n| n.playing) {
            awake = if playing { stay_awake().await } else { let_go(awake).await };
        }
        last = now;
    }
    let_go(awake).await;
}

async fn tell_desktop(player: &Player, last: Option<&Now>, now: Option<&Now>) -> mpris_server::zbus::Result<()> {
    let Some(now) = now else {
        return player.set_playback_status(PlaybackStatus::Stopped).await;
    };
    let time = |seconds: f64| Time::from_micros((seconds * 1e6) as i64);
    if last.is_none_or(|l| (&l.title, l.length) != (&now.title, now.length)) {
        let mut metadata = Metadata::builder().title(now.title.clone()).length(time(now.length));
        // Without an identifier, the desktop cannot ask for a position.
        if let Ok(id) = TrackId::try_from("/io/github/xeriioo/Rushes/film") {
            metadata = metadata.trackid(id);
        }
        player.set_metadata(metadata.build()).await?;
    }
    player.set_position(time(now.position));
    if last.is_none_or(|l| l.playing != now.playing) {
        let status = if now.playing { PlaybackStatus::Playing } else { PlaybackStatus::Paused };
        player.set_playback_status(status).await?;
    }
    Ok(())
}

type Awake = Request<()>;

async fn stay_awake() -> Option<Awake> {
    let asked = async {
        let options = InhibitOptions::default().set_reason(tr("Un film est en cours", "A film is playing"));
        InhibitProxy::new().await?.inhibit(None, InhibitFlags::IDLE, options).await
    };
    asked.await.inspect_err(|error| log::info!("the screen can turn off during the film: {error}")).ok()
}

async fn let_go(awake: Option<Awake>) -> Option<Awake> {
    if let Some(awake) = awake {
        _ = awake.close().await;
    }
    None
}
