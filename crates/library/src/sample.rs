//! Sample content for working on the screens: the titles of the prototype, or thousands of invented ones.
//! The prototype's artwork comes from a real library and stays out of git, `sample.json` with it.

use std::collections::HashMap;
use std::io;
use std::path::Path;

use serde::Deserialize;

use crate::model::{Art, Cast, Episode, Kind, Library, Person, Scene, Title};

#[derive(Deserialize)]
struct Sample {
    titles: Vec<SampleTitle>,
    cast: Vec<SampleCast>,
    episodes: Vec<SampleEpisode>,
}

#[derive(Deserialize)]
struct SampleTitle {
    id: String,
    series: bool,
    title: String,
    by: String,
    year: u32,
    minutes: f32,
    progress: f32,
    overview: String,
    logo_width: u32,
    clip: Option<String>,
    scenes: Vec<SampleScene>,
}

#[derive(Deserialize)]
struct SampleScene {
    image: String,
    at: f32,
}

#[derive(Deserialize)]
struct SampleCast {
    title: String,
    person: String,
    name: String,
    role: String,
}

#[derive(Deserialize)]
struct SampleEpisode {
    title: String,
    season: u32,
    number: u32,
    name: String,
    image: String,
}

/// Reads `img/sample.json` under `root`, the directory of the prototype.
pub fn load(root: &Path) -> io::Result<Library> {
    let sample: Sample = serde_json::from_slice(&std::fs::read(root.join("img/sample.json"))?)?;
    let file = |name: String| Some(Art::File(root.join(name)));
    let titles = sample.titles.into_iter().map(|t| Title {
        kind: if t.series { Kind::Series } else { Kind::Film },
        folded: Title::fold(&t.title, &t.by),
        poster: file(format!("img/p-{}.jpg", t.id)),
        backdrop: file(format!("img/f-{}.jpg", t.id)),
        logo: (t.logo_width > 0).then(|| Art::File(root.join(format!("img/l-{}.png", t.id)))),
        scenes: t.scenes.into_iter().map(|s| Scene { image: Art::File(root.join(s.image)), at: s.at }).collect(),
        file: t.clip.map(|c| root.join(c)),
        silo: None,
        next: None,
        wanted: false,
        liked: false,
        seen: false,
        id: t.id,
        title: t.title,
        by: t.by,
        year: t.year,
        minutes: t.minutes,
        progress: t.progress,
        overview: t.overview,
    });
    let mut library = Library::new(titles.collect());
    library.resume = library.started();
    let mut known = HashMap::new();
    for c in sample.cast {
        let Some(title) = library.find(&c.title) else { continue };
        let person = *known.entry(c.person.clone()).or_insert_with(|| {
            let photo = file(format!("img/c/{}.jpg", c.person));
            library.people.push(Person { id: c.person, name: c.name, photo });
            library.people.len() - 1
        });
        library.cast.entry(title).or_default().push(Cast { person, role: c.role });
    }
    for e in sample.episodes {
        let Some(title) = library.find(&e.title) else { continue };
        let image = file(e.image);
        library.episodes.entry(title).or_default().push(Episode {
            season: e.season,
            number: e.number,
            name: e.name,
            image,
        });
    }
    Ok(library)
}

/// Repeats `library` up to `count` titles, to measure scrolling and memory. Each copy reads its artwork through its own
/// link to `root` in `links`, so nothing is shared and every poster is decoded again.
pub fn grow(library: Library, count: usize, root: &Path, links: &Path) -> io::Result<Library> {
    let base = library.titles;
    std::fs::create_dir_all(links)?;
    let mut titles = Vec::with_capacity(count);
    for (i, title) in base.iter().cycle().take(count).enumerate() {
        let mut title = title.clone();
        let copy = i / base.len().max(1);
        if copy > 0 {
            let link = links.join(copy.to_string());
            if i % base.len() == 0 && !link.exists() {
                std::os::unix::fs::symlink(root, &link)?;
            }
            let moved = |art: &mut Art| {
                if let Art::File(path) = art
                    && let Ok(rest) = path.strip_prefix(root)
                {
                    *path = link.join(rest);
                }
            };
            title.poster.iter_mut().chain(&mut title.backdrop).chain(&mut title.logo).for_each(moved);
            title.id = format!("{}-{i}", title.id);
            title.title = format!("{} {i}", title.title);
            title.folded = Title::fold(&title.title, &title.by);
            title.progress = 0.;
        }
        titles.push(title);
    }
    let mut grown = Library::new(titles);
    grown.resume = grown.started();
    (grown.people, grown.cast, grown.episodes) = (library.people, library.cast, library.episodes);
    Ok(grown)
}
