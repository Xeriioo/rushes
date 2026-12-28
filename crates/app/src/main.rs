//! Rushes: films and series, from Silo and from this PC.

mod data;
mod i18n;
mod layout;
mod meter;
mod motion;
mod picture;
mod screen;
mod state;

use std::path::PathBuf;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{App, WindowOptions, px, size};
use library::{Art, Library};

/// Working name. It may change: it is written nowhere else.
pub const NAME: &str = "Rushes";
pub const APP_ID: &str = "io.github.xeriioo.Rushes";

fn main() {
    env_logger::init();
    i18n::from_environment();
    let library = sample();
    gpui_platform::application().with_assets(ui::Assets).run(move |cx: &mut App| {
        if let Err(error) = ui::load_fonts(cx) {
            log::error!("the fonts cannot be loaded: {error}");
        }
        cx.set_global(match std::env::var("RUSHES_THEME").as_deref() {
            Ok("light") => ui::Theme::light(),
            _ => ui::Theme::dark(),
        });
        if std::env::var_os("RUSHES_REDUCE_MOTION").is_some() {
            cx.set_reduce_motion(true);
        }
        ui::art::init(Arc::new(fetch), cx);
        let options = WindowOptions {
            app_id: Some(APP_ID.into()),
            window_min_size: Some(size(px(720.), px(540.))),
            titlebar: Some(gpui::TitlebarOptions { title: Some(NAME.into()), ..Default::default() }),
            ..Default::default()
        };
        let window = cx.open_window(options, |window, cx| cx.new(|cx| screen::Screen::new(library, window, cx)));
        cx.spawn(async move |cx| {
            if let Err(error) = window.await {
                log::error!("no window: {error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| cx.quit()).detach();
    });
}

fn fetch(art: &Art) -> Result<Vec<u8>, artwork::Error> {
    match art {
        Art::File(path) => Ok(std::fs::read(path)?),
        Art::Silo(_) => Err(artwork::Error::Missing),
    }
}

/// `RUSHES_SAMPLE=<prototype>` shows its content, `RUSHES_COUNT=20000` repeats it.
fn sample() -> Library {
    let Some(root) = std::env::var_os("RUSHES_SAMPLE").map(PathBuf::from) else { return Library::default() };
    let count = std::env::var("RUSHES_COUNT").ok().and_then(|n| n.parse().ok());
    let loaded = library::sample::load(&root).and_then(|library| match count {
        Some(count) => library::sample::grow(library, count, &root, &std::env::temp_dir().join("rushes-copies")),
        None => Ok(library),
    });
    loaded.unwrap_or_else(|error| {
        log::error!("no sample content: {error}");
        Library::default()
    })
}
