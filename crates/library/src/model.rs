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
    /// A path on the Silo server, fetched and kept on disk.
    Silo(String),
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
    /// Title and director without case nor accents, for the live filter.
    pub folded: String,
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
    index: HashMap<String, usize>,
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
        Self { titles, index, ..Default::default() }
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
