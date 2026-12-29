//! What the user chose in the settings, kept in a file next to the databases.

use std::path::{Path, PathBuf};

use player::{Player, Track, TrackKind};
use serde::{Deserialize, Serialize};

use crate::data::language;

/// When subtitles are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Show {
    Never,
    /// When the film speaks another language.
    #[default]
    Foreign,
    Always,
}

impl Show {
    pub const ALL: [Self; 3] = [Self::Never, Self::Foreign, Self::Always];

    /// As Silo names it.
    pub fn mode(self) -> &'static str {
        match self {
            Self::Never => "off",
            Self::Foreign => "auto",
            Self::Always => "always",
        }
    }

    pub fn from_mode(mode: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.mode() == mode)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Films start where they were left.
    pub resume: bool,
    pub skip_intros: bool,
    /// Seconds before the next episode. None waits for the user.
    pub next: Option<u32>,
    /// The film runs behind the picture.
    pub animate: bool,
    /// The film covers the window rather than showing black bars.
    pub fill: bool,
    /// Output of the sound as mpv names it. None is the one of the desktop.
    pub output: Option<String>,
    pub passthrough: bool,
    pub night: bool,
    /// Language heard first. None is the original one.
    pub audio: Option<String>,
    pub subtitles: Show,
    /// Small, medium or large.
    pub subtitle_size: usize,
    pub subtitle_box: bool,
    pub subtitle_yellow: bool,
    /// The folders of this PC that hold films.
    pub folders: Vec<PathBuf>,
    pub light: bool,
    pub reduced: bool,
    /// Size of the interface, one of [`ZOOMS`].
    pub size: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            resume: true,
            skip_intros: false,
            next: Some(10),
            animate: true,
            fill: false,
            output: None,
            passthrough: false,
            night: false,
            audio: None,
            subtitles: Show::Foreign,
            subtitle_size: 1,
            subtitle_box: false,
            subtitle_yellow: false,
            folders: Vec::new(),
            light: false,
            reduced: false,
            size: 1,
        }
    }
}

pub const NEXT: [Option<u32>; 3] = [None, Some(5), Some(10)];
pub const ZOOMS: [f32; 3] = [0.9, 1., 1.15];
/// Size of the subtitles over the sample of the settings, in pixels of a window 900 high.
pub const SUBTITLES: [f32; 3] = [24., 32., 42.];
/// The same for mpv, whose sizes are those of a picture 720 high and hold the space between two lines.
const SUBTITLES_MPV: [&str; 3] = ["23", "31", "40"];
/// Raises the voices, in percent of what the player can do.
const VOICES: u8 = 60;

impl Settings {
    /// A file that is missing or damaged gives the settings of the first launch.
    pub fn load(file: &Path) -> Self {
        let text = match std::fs::read(file) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(error) => {
                log::error!("the settings cannot be read: {error}");
                return Self::default();
            }
        };
        serde_json::from_slice(&text).unwrap_or_else(|error| {
            log::error!("the settings are damaged: {error}");
            Self::default()
        })
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        let text = serde_json::to_vec_pretty(self)?;
        // A cut must not leave half a file.
        let part = file.with_extension("part");
        std::fs::write(&part, text)?;
        std::fs::rename(&part, file)
    }

    pub fn zoom(&self) -> f32 {
        ZOOMS[self.size.min(ZOOMS.len() - 1)]
    }

    pub fn subtitle_px(&self) -> f32 {
        SUBTITLES[self.subtitle_size.min(SUBTITLES.len() - 1)]
    }

    /// Tells mpv, before a film. The output is told apart: it is slow.
    pub fn apply(&self, player: &Player) -> player::Result<()> {
        let size = SUBTITLES_MPV[self.subtitle_size.min(SUBTITLES_MPV.len() - 1)];
        player.set_option("sub-font-size", size)?;
        player.set_option("sub-color", if self.subtitle_yellow { "#FFE25A" } else { "#FFFFFF" })?;
        let (style, back) = match self.subtitle_box {
            true => ("background-box", "#CC000000"),
            false => ("outline-and-shadow", "#00000000"),
        };
        player.set_option("sub-border-style", style)?;
        player.set_option("sub-back-color", back)?;
        player.set_option("audio-spdif", if self.passthrough { "ac3,eac3,dts,dts-hd,truehd" } else { "" })?;
        player.set_audio_filters(self.night, if self.night { VOICES } else { 0 })
    }

    /// The tracks of a file of this PC to play, by their mpv numbers, for somebody who reads `mine`. The server does the
    /// same for its own films.
    pub fn tracks(&self, tracks: &[Track], mine: &str) -> (Option<i64>, Option<i64>) {
        let speaks =
            |track: &&Track, wanted: &str| track.lang.as_deref().is_some_and(|l| language(l) == language(wanted));
        let of = |kind| tracks.iter().filter(move |t| t.kind == kind);
        // Without a preference mpv takes the main track of the file.
        let heard = self
            .audio
            .as_deref()
            .and_then(|wanted| of(TrackKind::Audio).find(|t| speaks(t, wanted)))
            .or_else(|| of(TrackKind::Audio).find(|t| t.selected))
            .or_else(|| of(TrackKind::Audio).next());
        let understood = heard.is_none_or(|t| t.lang.is_none() || speaks(&t, mine));
        let whole = || of(TrackKind::Subtitle).filter(|t| !t.forced);
        let read = match self.subtitles {
            Show::Never => None,
            Show::Foreign if understood => of(TrackKind::Subtitle).find(|t| t.forced && speaks(t, mine)),
            Show::Foreign => whole().find(|t| speaks(t, mine)),
            Show::Always => whole().find(|t| speaks(t, mine)).or_else(|| whole().next()),
        };
        (heard.map(|t| t.id), read.map(|t| t.id))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn track(id: i64, kind: TrackKind, lang: &str, forced: bool) -> Track {
        Track {
            id,
            stream: None,
            kind,
            title: None,
            lang: Some(lang.into()),
            codec: None,
            channels: None,
            default: false,
            forced,
            external: false,
            selected: id == 1,
            dolby_vision_profile: None,
        }
    }

    #[test]
    fn tracks_follow_the_settings() {
        use TrackKind::{Audio, Subtitle};
        let file = [
            track(1, Audio, "eng", false),
            track(2, Audio, "fre", false),
            track(1, Subtitle, "fre", true),
            track(2, Subtitle, "fre", false),
            track(3, Subtitle, "eng", false),
        ];
        let choose = |audio: Option<&str>, subtitles| {
            Settings { audio: audio.map(Into::into), subtitles, ..Settings::default() }.tracks(&file, "fr")
        };
        assert_eq!(choose(None, Show::Foreign), (Some(1), Some(2)));
        assert_eq!(choose(Some("fr"), Show::Foreign), (Some(2), Some(1)), "only what is written on the picture");
        assert_eq!(choose(Some("fr"), Show::Always), (Some(2), Some(2)));
        assert_eq!(choose(Some("ja"), Show::Never), (Some(1), None));
        assert_eq!(Settings::default().tracks(&[], "fr"), (None, None));
    }

    #[test]
    fn a_damaged_file_gives_the_first_settings() {
        let dir = std::env::temp_dir().join(format!("rushes-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        assert_eq!(Settings::load(&file), Settings::default());
        let mine = Settings { night: true, next: None, size: 2, ..Settings::default() };
        mine.save(&file).unwrap();
        assert_eq!(Settings::load(&file), mine);
        std::fs::write(&file, r#"{"night":true}"#).unwrap();
        assert_eq!(Settings::load(&file), Settings { night: true, ..Settings::default() }, "from an older version");
        std::fs::write(&file, "{").unwrap();
        assert_eq!(Settings::load(&file), Settings::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_player_takes_every_setting() {
        let (player, _events) = Player::new(player::PlayerConfig::default(), player::Backend::Headless).unwrap();
        for on in [true, false] {
            let settings =
                Settings { night: on, passthrough: !on, subtitle_box: on, subtitle_yellow: on, ..Settings::default() };
            settings.apply(&player).unwrap();
            assert_eq!(player.option("sub-font-size").unwrap(), "31.000000");
        }
    }
}
