//! What the home page shows, computed from the library.

use library::sheet::Facts;
use library::{Art, Library, Remote, Title, sync};
use silo::types::{CalendarEvent, MediaRequest};

use crate::i18n::{length, tr};

#[derive(Default)]
pub struct Home {
    /// Started and not finished, last watched first.
    pub resume: Vec<usize>,
    pub recent: Vec<usize>,
    /// Films that fit in an evening.
    pub short: Vec<usize>,
    pub collections: Vec<Collection>,
    pub requests: Vec<Request>,
    pub soon: Vec<Soon>,
}

pub struct Collection {
    /// Stable when the library is read again.
    pub key: String,
    pub name: String,
    pub titles: Vec<usize>,
}

#[derive(Clone)]
pub struct Request {
    pub title: Option<usize>,
    pub art: Option<Art>,
    pub name: String,
    pub status: String,
    /// Download progress, from 0 to 1.
    pub done: Option<f32>,
}

#[derive(Clone)]
pub struct Soon {
    pub title: Option<usize>,
    pub art: Option<Art>,
    pub name: String,
    pub note: String,
    pub date: String,
}

/// Longest film of the "short films" line, in minutes.
const SHORT: f32 = 105.;

impl Home {
    pub fn new(
        library: &Library,
        shelves: &[sync::Collection],
        requests: &[MediaRequest],
        calendar: &[CalendarEvent],
    ) -> Self {
        let all = || library.titles.iter().enumerate();
        let started = |t: &Title| t.progress > 0. && t.progress < 0.95;
        let pick = |test: &dyn Fn(&Title) -> bool, n: usize| {
            all().filter(|(_, t)| test(t)).map(|(i, _)| i).take(n).collect::<Vec<_>>()
        };
        Self {
            resume: library.resume.iter().copied().take(12).collect(),
            recent: pick(&|t| t.progress == 0., 24),
            short: pick(&|t| !t.is_series() && !started(t) && t.minutes > 40. && t.minutes <= SHORT, 12),
            collections: collections(library, shelves),
            requests: requests.iter().filter_map(|r| request(library, r)).collect(),
            soon: soon(library, calendar),
        }
    }

    /// The titles of the row at the bottom: what is started, then what is new.
    pub fn row(&self) -> Vec<usize> {
        self.resume.iter().chain(&self.recent).copied().collect()
    }
}

/// Those of the server, then what can be told from the library: directors, short films, what the user wants to see.
fn collections(library: &Library, shelves: &[sync::Collection]) -> Vec<Collection> {
    let mut all: Vec<Collection> = shelves
        .iter()
        .map(|c| Collection {
            key: format!("{:?}:{}", c.shelf, c.id),
            name: c.name.clone(),
            titles: c.titles.iter().filter_map(|id| library.on_silo(id)).collect(),
        })
        .collect();
    all.extend(directors(library));
    let pick = |key: &str, name: &str, test: &dyn Fn(&Title) -> bool| Collection {
        key: key.to_owned(),
        name: name.to_owned(),
        titles: library.titles.iter().enumerate().filter(|(_, t)| test(t)).map(|(i, _)| i).collect(),
    };
    let short = |t: &Title| !t.is_series() && t.minutes > 40. && t.minutes <= SHORT;
    all.push(pick("short", tr("Moins de 1 h 45", "Under 1h 45m"), &short));
    all.push(pick("wanted", tr("À voir", "Watchlist"), &|t| t.wanted));
    all.retain(|c| !c.titles.is_empty());
    all
}

/// The directors with the most films.
fn directors(library: &Library) -> Vec<Collection> {
    let mut found: Vec<Collection> = Vec::new();
    for (i, t) in library.titles.iter().enumerate().take(2000).filter(|(_, t)| !t.is_series() && !t.by.is_empty()) {
        match found.iter_mut().find(|c| c.name == t.by) {
            Some(c) => c.titles.push(i),
            None => found.push(Collection { key: format!("by:{}", t.by), name: t.by.clone(), titles: vec![i] }),
        }
    }
    found.retain(|c| c.titles.len() > 1);
    found.sort_by_key(|c| std::cmp::Reverse(c.titles.len()));
    found.truncate(6);
    found
}

/// A request, until it is in the library.
fn request(library: &Library, r: &MediaRequest) -> Option<Request> {
    let download = r.download.as_ref();
    let phase = download.map(|d| d.phase.as_str());
    let status = match (r.state.as_str(), phase) {
        ("available" | "cancelled", _) => return None,
        ("pending", _) => tr("En attente d’accord", "Waiting for approval"),
        ("declined", _) => tr("Refusée", "Declined"),
        ("failed", _) => tr("Échec, à relancer", "Failed, ask again"),
        (_, Some("importing" | "import_blocked")) => tr("Bientôt dans la bibliothèque", "Almost in the library"),
        (_, Some("paused" | "stalled")) => tr("Téléchargement en pause", "Download paused"),
        (_, Some("queued")) => tr("En file", "Queued"),
        (_, Some(_)) => tr("Téléchargement", "Downloading"),
        _ => tr("Recherche en cours", "Looking for it"),
    };
    let done = download.and_then(|d| d.percent).map(|p| p as f32 / 100.);
    let name = match r.seasons.as_slice() {
        [] => r.title.clone(),
        [season] => format!("{}, {} {season}", r.title, tr("saison", "season")),
        [first, .., last] => format!("{}, {} {first} {} {last}", r.title, tr("saisons", "seasons"), tr("à", "to")),
    };
    let title = r.library_content_id.as_deref().and_then(|id| library.on_silo(id));
    let art = title.and_then(|t| library.titles[t].poster.clone());
    let art = art.or_else(|| r.poster_url.clone().map(|url| Art::Silo(Remote(url))));
    Some(Request { title, art, name, status: status.to_owned(), done })
}

/// What comes out, one line per title: a season that comes out in one day is one line.
fn soon(library: &Library, calendar: &[CalendarEvent]) -> Vec<Soon> {
    let mut found: Vec<(Soon, &str, &CalendarEvent, usize)> = Vec::new();
    for event in calendar {
        let id = event.series_id.as_deref().unwrap_or(&event.content_id);
        if let Some((.., first, episodes)) = found.iter_mut().find(|f| f.1 == id) {
            *episodes += (event.local_air_date == first.local_air_date) as usize;
            continue;
        }
        let title = library.on_silo(id);
        let art = event.poster_url.clone().map(|url| Art::Silo(Remote(url)));
        let art = title.and_then(|t| library.titles[t].poster.clone()).or(art);
        let line =
            Soon { title, art, name: event.title.clone(), note: String::new(), date: date(&event.local_air_date) };
        found.push((line, id, event, 1));
    }
    let lines = found.into_iter().map(|(mut line, _, event, episodes)| {
        line.note = match (event.season_number, event.episode_number) {
            (Some(season), _) if episodes > 1 => {
                format!("{} {season}, {episodes} {}", tr("Saison", "Season"), tr("épisodes", "episodes"))
            }
            (Some(season), Some(episode)) => {
                format!("{} {season}, {} {episode}", tr("Saison", "Season"), tr("épisode", "episode"))
            }
            _ => tr("Film", "Movie").to_owned(),
        };
        line
    });
    lines.take(12).collect()
}

/// `21 janvier`.
fn date(iso: &str) -> String {
    const FR: [&str; 12] = [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
    ];
    const EN: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let Ok(date) = iso.parse::<jiff::civil::Date>() else { return iso.to_owned() };
    let month = (date.month() - 1) as usize;
    match (tr("fr", "en"), date.day()) {
        ("fr", 1) => format!("1er {}", FR[month]),
        ("fr", day) => format!("{day} {}", FR[month]),
        (_, day) => format!("{} {day}", EN[month]),
    }
}

/// What is left of what was started: `Encore 1 h 33`, or `Saison 1, épisode 4`.
pub fn left(t: &Title) -> String {
    if let Some(next) = &t.next {
        return format!("{} {}, {} {}", tr("Saison", "Season"), next.season, tr("épisode", "episode"), next.number);
    }
    let left = length(t.minutes * (1. - t.progress));
    match tr("fr", "en") {
        "fr" => format!("Encore {left}"),
        _ => format!("{left} left"),
    }
}

/// `Denis Villeneuve, 2024, 2 h 46`.
pub fn facts(t: &Title) -> String {
    let long = match t.is_series() {
        // An hour is still said in minutes for an episode.
        true => format!("{} {:.0} min", tr("épisodes de", "episodes of"), t.minutes),
        false => length(t.minutes),
    };
    [t.by.clone(), if t.year > 0 { t.year.to_string() } else { String::new() }, long]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The details of a film, by name.
pub fn details(t: &Title, facts: &Facts) -> Vec<(&'static str, String)> {
    let unknown = || tr("Inconnu", "Unknown").to_owned();
    let or_unknown = |s: String| if s.is_empty() { unknown() } else { s };
    let resolution = match facts.resolution.as_str() {
        "2160p" | "4k" | "4K" => "4K",
        other => other,
    };
    let image = [resolution, if facts.hdr { "HDR" } else { "" }];
    let image = image.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ");
    let from = match (&t.silo, &t.file) {
        (Some(_), Some(_)) => format!("Silo, {}", tr("ce PC", "this PC")),
        (None, Some(_)) => tr("Ce PC", "This PC").to_owned(),
        _ => "Silo".to_owned(),
    };
    let none = || tr("Aucun", "None").to_owned();
    let seen = match t.progress {
        _ if t.seen => tr("Oui", "Yes"),
        p if p > 0. => tr("En cours", "In progress"),
        _ => tr("Jamais", "Never"),
    };
    vec![
        (tr("Fichier", "File"), facts.file.clone().unwrap_or_else(|| t.title.clone())),
        ("Image", or_unknown(image)),
        (tr("Son", "Audio"), or_unknown(languages(&facts.sound))),
        (
            tr("Sous-titres", "Subtitles"),
            Some(languages(&facts.subtitles)).filter(|s| !s.is_empty()).unwrap_or_else(none),
        ),
        (tr("Vient de", "Source"), from),
        (tr("Réalisation", "Director"), or_unknown(t.by.clone())),
        (tr("Sortie", "Released"), if t.year > 0 { t.year.to_string() } else { unknown() }),
        (tr("Vu", "Watched"), seen.to_owned()),
    ]
}

/// `Français, anglais`.
fn languages(codes: &[String]) -> String {
    let mut names: Vec<String> = Vec::new();
    for name in codes.iter().map(|code| language(code)) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    capital(&names.join(", "))
}

pub fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// The name of a language, from the two or three letters of a file.
pub fn language(code: &str) -> String {
    let (short, _) = code.split_once(['-', '_']).unwrap_or((code, ""));
    let (fr, en) = match short.to_ascii_lowercase().as_str() {
        "fr" | "fra" | "fre" => ("français", "French"),
        "en" | "eng" => ("anglais", "English"),
        "es" | "spa" => ("espagnol", "Spanish"),
        "de" | "deu" | "ger" => ("allemand", "German"),
        "it" | "ita" => ("italien", "Italian"),
        "pt" | "por" => ("portugais", "Portuguese"),
        "nl" | "nld" | "dut" => ("néerlandais", "Dutch"),
        "ja" | "jpn" => ("japonais", "Japanese"),
        "ko" | "kor" => ("coréen", "Korean"),
        "zh" | "zho" | "chi" => ("chinois", "Chinese"),
        "ru" | "rus" => ("russe", "Russian"),
        "uk" | "ukr" => ("ukrainien", "Ukrainian"),
        "pl" | "pol" => ("polonais", "Polish"),
        "cs" | "ces" | "cze" => ("tchèque", "Czech"),
        "sv" | "swe" => ("suédois", "Swedish"),
        "no" | "nor" | "nob" => ("norvégien", "Norwegian"),
        "da" | "dan" => ("danois", "Danish"),
        "fi" | "fin" => ("finnois", "Finnish"),
        "is" | "isl" | "ice" => ("islandais", "Icelandic"),
        "tr" | "tur" => ("turc", "Turkish"),
        "ar" | "ara" => ("arabe", "Arabic"),
        "he" | "heb" => ("hébreu", "Hebrew"),
        "hi" | "hin" => ("hindi", "Hindi"),
        "th" | "tha" => ("thaï", "Thai"),
        "vi" | "vie" => ("vietnamien", "Vietnamese"),
        "el" | "ell" | "gre" => ("grec", "Greek"),
        "hu" | "hun" => ("hongrois", "Hungarian"),
        "ro" | "ron" | "rum" => ("roumain", "Romanian"),
        "br" | "bre" => ("breton", "Breton"),
        _ => return code.to_uppercase(),
    };
    tr(fr, en).to_owned()
}

/// `Finit à 23 h 40`, for a film started now.
pub fn ends(minutes: f32) -> String {
    let (h, m) = local_time(minutes * 60.);
    match tr("fr", "en") {
        "fr" => format!("Finit à {h} h {m:02}"),
        _ => format!("Ends at {h}:{m:02}"),
    }
}

fn local_time(plus_seconds: f32) -> (i8, i8) {
    let then = jiff::Zoned::now().saturating_add(jiff::SignedDuration::from_secs(plus_seconds as i64));
    (then.hour(), then.minute())
}
