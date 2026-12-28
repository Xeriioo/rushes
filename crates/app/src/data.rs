//! What the home page shows, computed from the library.

use library::{Library, Title};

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
    pub name: String,
    pub titles: Vec<usize>,
}

#[derive(Clone)]
pub struct Request {
    pub title: Option<usize>,
    pub name: String,
    pub status: String,
    /// Download progress, from 0 to 1.
    pub done: Option<f32>,
}

#[derive(Clone)]
pub struct Soon {
    pub title: Option<usize>,
    pub name: String,
    pub note: String,
    pub date: String,
}

/// Longest film of the "short films" line, in minutes.
const SHORT: f32 = 105.;

impl Home {
    pub fn new(library: &Library) -> Self {
        let all = || library.titles.iter().enumerate();
        let started = |t: &Title| t.progress > 0. && t.progress < 0.95;
        let pick = |test: &dyn Fn(&Title) -> bool, n: usize| {
            all().filter(|(_, t)| test(t)).map(|(i, _)| i).take(n).collect::<Vec<_>>()
        };
        Self {
            resume: pick(&started, 12),
            recent: pick(&|t| t.progress == 0., 24),
            short: pick(&|t| !t.is_series() && !started(t) && t.minutes > 40. && t.minutes <= SHORT, 12),
            collections: directors(library),
            requests: Vec::new(),
            soon: Vec::new(),
        }
    }

    /// The titles of the row at the bottom: what is started, then what is new.
    pub fn row(&self) -> Vec<usize> {
        self.resume.iter().chain(&self.recent).copied().collect()
    }
}

/// The directors with the most films, until the collections of the server are there.
fn directors(library: &Library) -> Vec<Collection> {
    let mut found: Vec<Collection> = Vec::new();
    for (i, t) in library.titles.iter().enumerate().take(2000).filter(|(_, t)| !t.is_series()) {
        match found.iter_mut().find(|c| c.name == t.by) {
            Some(c) => c.titles.push(i),
            None => found.push(Collection { name: t.by.clone(), titles: vec![i] }),
        }
    }
    found.retain(|c| c.titles.len() > 1);
    found.sort_by_key(|c| std::cmp::Reverse(c.titles.len()));
    found.truncate(6);
    found
}

/// `Encore 1 h 33`.
pub fn left(t: &Title) -> String {
    let left = length(t.minutes * (1. - t.progress));
    match tr("fr", "en") {
        "fr" => format!("Encore {left}"),
        _ => format!("{left} left"),
    }
}

/// `Denis Villeneuve, 2024, 2 h 46`.
pub fn facts(t: &Title) -> String {
    let long = length(t.minutes);
    let long = if t.is_series() { format!("{} {long}", tr("épisodes de", "episodes of")) } else { long };
    [t.by.clone(), if t.year > 0 { t.year.to_string() } else { String::new() }, long]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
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
