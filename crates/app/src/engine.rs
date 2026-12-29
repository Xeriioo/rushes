//! mpv and the frames it makes, built and closed away from the window: both take a tenth of a second or more.

use std::sync::{Arc, OnceLock};

use player::{Backend, Decoders, Player, PlayerConfig, PlayerEvent};
use silo::playback::{Decoder, Machine};

pub struct Engine {
    /// None once dropped. The frames go before the player they come from.
    parts: Option<(stage::Film, Player)>,
    pub frames: flume::Receiver<()>,
    pub events: flume::Receiver<PlayerEvent>,
    pub machine: Arc<Machine>,
}

/// Measured once: a graphics card does not change while the app runs.
static MACHINE: OnceLock<Arc<Machine>> = OnceLock::new();

impl Engine {
    /// Not on the UI thread.
    pub fn new() -> player::Result<Self> {
        let option = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        let config = PlayerConfig {
            extra_options: vec![
                option("audio-client-name", crate::NAME),
                // The server is asked again after ten seconds without a picture: mpv must have given up by then.
                option("network-timeout", "10"),
            ],
            ..PlayerConfig::default()
        };
        let (player, events) = Player::new(config, Backend::Embedded)?;
        let (film, frames) = stage::Film::new(&player)?;
        let machine = MACHINE.get_or_init(|| Arc::new(machine(player::decoders(&player, film.device())))).clone();
        Ok(Self { parts: Some((film, player)), frames, events, machine })
    }

    pub fn film(&self) -> Option<&stage::Film> {
        self.parts.as_ref().map(|(film, _)| film)
    }

    /// Runs a command of the player. What it refuses is only worth a line in the log: the picture tells the rest.
    pub fn tell(&self, command: impl FnOnce(&Player) -> player::Result<()>) {
        if let Some((_, player)) = &self.parts
            && let Err(error) = command(player)
        {
            log::warn!("{error}");
        }
    }

    pub fn player(&self) -> Option<&Player> {
        self.parts.as_ref().map(|(_, player)| player)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let parts = self.parts.take();
        let closing = std::thread::Builder::new().name("closing-film".into()).spawn(move || drop(parts));
        if let Err(error) = closing {
            log::warn!("a film is closed by the window: {error}");
        }
    }
}

fn machine(measured: Decoders) -> Machine {
    let video = measured.video.into_iter().map(|d| Decoder {
        codec: d.codec,
        hardware: d.hardware,
        depths: d.depths,
        width: d.width,
        height: d.height,
        frame_rate: d.frame_rate,
    });
    Machine { video: video.collect(), audio: measured.audio }
}
