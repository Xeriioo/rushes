use std::borrow::Cow;

use gpui::{App, AssetSource, Result, SharedString};

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        fn find(path: &str) -> Option<&'static [u8]> {
            match path {
                $(concat!("icons/", $name, ".svg") => Some(include_bytes!(concat!("../icons/", $name, ".svg"))),)*
                _ => None,
            }
        }
    };
}

icons!(
    "back", "book", "cc", "check", "down", "film", "fold", "folder", "fwd", "gear", "grid", "heart", "home", "inbox",
    "info", "left", "max", "mute", "pause", "play", "right", "search", "stack", "star", "tv", "up", "vol",
);

/// The icons, built into the program.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(find(path).map(Cow::Borrowed))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// Registers Geist and Geist Mono. To be called before the first window.
pub fn load_fonts(cx: &App) -> Result<()> {
    macro_rules! font {
        ($name:literal) => {
            Cow::Borrowed(include_bytes!(concat!("../fonts/", $name, ".ttf")).as_slice())
        };
    }
    cx.text_system().add_fonts(vec![
        font!("Geist-Regular"),
        font!("Geist-Medium"),
        font!("Geist-SemiBold"),
        font!("Geist-T18-SemiBold"),
        font!("Geist-T25-SemiBold"),
        font!("Geist-T30-SemiBold"),
        font!("Geist-T35-SemiBold"),
        font!("Geist-T40-SemiBold"),
        font!("GeistMono-Regular"),
        font!("GeistMono-Medium"),
    ])
}
