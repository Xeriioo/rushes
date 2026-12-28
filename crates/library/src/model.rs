use std::collections::HashMap;
use std::path::PathBuf;

use crate::text::fold;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Film,
    Series,
}

/// Where an image is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Art {
    File(PathBuf),
    /// An address on the Silo server, fetched and kept on disk.
    Silo(Remote),
    /// Shown before there is anything else to show.
    Welcome,
}

/// A signed address. The signature changes, the picture does not: two addresses with the same path are the same picture.
#[derive(Clone, Debug)]
pub struct Remote(pub String);

impl Remote {
    pub fn path(&self) -> &str {
        self.0.split('?').next().unwrap_or_default()
    }
}

impl PartialEq for Remote {
    fn eq(&self, other: &Self) -> bool {
        self.path() == other.path()
    }
}

impl Eq for Remote {}

impl std::hash::Hash for Remote {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.path().hash(state);
    }
}

#[derive(Clone, Debug)]
pub struct Scene {
    pub image: Art,
    /// Position in the film, from 0 to 1.
    pub at: f32,
}

#[derive(Clone, Debug)]
pub struct Title {
    /// Stable across launches: `tmdb:movie:603`, or the identifier of its only copy.
    pub id: String,
    pub kind: Kind,
    pub title: String,
    /// Director, or creators of a series.
    pub by: String,
    pub year: u32,
    /// Length of the film, or of an episode.
    pub minutes: f32,
    /// How much was watched, from 0 to 1. 0 is never started.
    pub progress: f32,
    pub overview: String,
    pub poster: Option<Art>,
    pub backdrop: Option<Art>,
    pub logo: Option<Art>,
    pub scenes: Vec<Scene>,
    /// A video file on this PC.
    pub file: Option<PathBuf>,
    /// Its identifier on the Silo server.
    pub silo: Option<String>,
    /// The episode to go on with, for a series.
    pub next: Option<Next>,
    /// Added by the user to what they want to see.
    pub wanted: bool,
    pub liked: bool,
    pub seen: bool,
    /// Title and director without case nor accents, for the live filter.
    pub folded: String,
}

/// Where a series was left.
#[derive(Clone, Debug, PartialEq)]
pub struct Next {
    pub id: String,
    pub season: u32,
    pub number: u32,
}

impl Title {
    pub fn is_series(&self) -> bool {
        self.kind == Kind::Series
    }

    pub fn fold(title: &str, by: &str) -> String {
        fold(&format!("{title} {by}"))
    }
}

#[derive(Clone, Debug)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub photo: Option<Art>,
}

/// A person in a title.
#[derive(Clone, Debug)]
pub struct Cast {
    pub person: usize,
    pub role: String,
}

#[derive(Clone, Debug)]
pub struct Episode {
    pub season: u32,
    pub number: u32,
    pub name: String,
    pub image: Option<Art>,
}

/// Everything the screens show, read from the database in one go. Titles are named by their index in it.
#[derive(Default)]
pub struct Library {
    pub titles: Vec<Title>,
    pub people: Vec<Person>,
    pub cast: HashMap<usize, Vec<Cast>>,
    pub episodes: HashMap<usize, Vec<Episode>>,
    /// Started and not finished, last watched first.
    pub resume: Vec<usize>,
    index: HashMap<String, usize>,
    copies: HashMap<String, usize>,
}

/// Order of a wall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Recent,
    Name,
    Year,
}

impl Library {
    pub fn new(titles: Vec<Title>) -> Self {
        let index = titles.iter().enumerate().map(|(i, t)| (t.id.clone(), i)).collect();
        let silo = |(i, t): (usize, &Title)| Some((t.silo.clone()?, i));
        let copies = titles.iter().enumerate().filter_map(silo).collect();
        Self { titles, index, copies, ..Default::default() }
    }

    /// The titles in progress, in the order of the library.
    pub fn started(&self) -> Vec<usize> {
        let started = |t: &Title| t.progress > 0. && t.progress < 0.95;
        self.titles.iter().enumerate().filter(|(_, t)| started(t)).map(|(i, _)| i).collect()
    }

    /// The title that has this identifier on the Silo server.
    pub fn on_silo(&self, id: &str) -> Option<usize> {
        self.copies.get(id).copied()
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    /// The titles of one kind whose title or director contains `query`. Titles are stored most recent first.
    pub fn wall(&self, kind: Kind, query: &str, sort: Sort) -> Vec<usize> {
        let query = fold(query.trim());
        let mut found: Vec<usize> = (0..self.titles.len())
            .filter(|&i| self.titles[i].kind == kind && self.titles[i].folded.contains(&query))
            .collect();
        match sort {
            Sort::Recent => {}
            Sort::Name => found.sort_by(|&a, &b| self.titles[a].folded.cmp(&self.titles[b].folded)),
            Sort::Year => found.sort_by_key(|&i| std::cmp::Reverse(self.titles[i].year)),
        }
        found
    }

    pub fn by_person(&self, person: usize) -> Vec<usize> {
        let mut found: Vec<usize> = self
            .cast
            .iter()
            .filter(|(_, cast)| cast.iter().any(|c| c.person == person))
            .map(|(&title, _)| title)
            .collect();
        found.sort_unstable();
        found
    }
}
