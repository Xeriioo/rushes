//! The video files of this PC in the database, next to the titles of the server. Whoever scans the folders says what
//! each file is; here the same film gets the same key wherever it is.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use rusqlite::{Transaction, params};

use crate::Kind;
use crate::db::{Db, Result};
use crate::text::fold;

const PC: &str = "pc";

/// A video file, and what it is.
#[derive(Clone, Debug)]
pub struct Local {
    pub path: PathBuf,
    pub size: u64,
    /// Its disk is not plugged in.
    pub absent: bool,
    pub kind: Kind,
    pub title: String,
    pub year: u32,
    pub tmdb: Option<u64>,
    pub imdb: Option<String>,
    pub minutes: f32,
    pub by: String,
    pub overview: String,
    /// `file:` and a path, or an address.
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    /// RFC 3339, UTC.
    pub added: String,
    pub episode: Option<LocalEpisode>,
}

#[derive(Clone, Debug)]
pub struct LocalEpisode {
    pub season: u32,
    pub number: u32,
    pub title: String,
    pub overview: String,
    pub still: Option<String>,
}

/// The titles of the server, by what a file can say of itself.
struct Known {
    keys: HashSet<String>,
    names: HashMap<(u8, String, u32), String>,
}

impl Known {
    fn read(tx: &Transaction) -> rusqlite::Result<Self> {
        let mut known = Self { keys: HashSet::new(), names: HashMap::new() };
        let mut all = tx.prepare("SELECT key, kind, title, year FROM copy WHERE source = 'silo'")?;
        let mut rows = all.query([])?;
        while let Some(row) = rows.next()? {
            let key: String = row.get(0)?;
            known.keys.insert(key.clone());
            known.names.insert((row.get(1)?, fold(&row.get::<_, String>(2)?), row.get(3)?), key);
        }
        Ok(known)
    }

    fn key(&self, file: &Local) -> String {
        if file.kind == Kind::Video {
            return format!("file:{}", file.path.display());
        }
        let what = if file.kind == Kind::Series { "tv" } else { "movie" };
        let ids = [file.tmdb.map(|id| format!("tmdb:{what}:{id}")), file.imdb.as_ref().map(|id| format!("imdb:{id}"))];
        if let Some(known) = ids.iter().flatten().find(|id| self.keys.contains(*id)) {
            return known.clone();
        }
        let name = fold(&file.title);
        if let Some(known) = self.names.get(&(file.kind as u8, name.clone(), file.year)).filter(|_| file.year > 0) {
            return known.clone();
        }
        ids.into_iter().flatten().next().unwrap_or_else(|| format!("pc:{what}:{name}:{}", file.year))
    }
}

impl Db {
    pub fn has_local(&self) -> Result<bool> {
        Ok(self.sql().query_row("SELECT EXISTS (SELECT 1 FROM local)", [], |row| row.get(0))?)
    }

    /// Replaces what is known of the files of this PC. What the user said of a title stays.
    pub fn put_local(&self, files: &[Local]) -> Result<()> {
        // The largest file of a title is the one that plays, and those on a disk that is not there come last.
        let mut files: Vec<&Local> = files.iter().filter(|f| f.path.to_str().is_some()).collect();
        files.sort_by_key(|f| (f.absent, std::cmp::Reverse(f.size)));
        self.write(|tx| {
            let known = Known::read(tx)?;
            tx.execute("UPDATE copy SET round = 0 WHERE source = ?1", [PC])?;
            tx.execute("DELETE FROM episode WHERE source = ?1", [PC])?;
            tx.execute("DELETE FROM local", [])?;
            let mut copy = tx.prepare(
                "INSERT INTO copy (source, id, key, kind, title, made_by, year, minutes, overview, added, poster, backdrop,
                                   path, round)
                 VALUES (?1, ?2, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 1)
                 ON CONFLICT DO UPDATE SET kind = excluded.kind, title = excluded.title, made_by = excluded.made_by,
                   year = excluded.year, minutes = excluded.minutes, overview = excluded.overview,
                   added = excluded.added, poster = excluded.poster, backdrop = excluded.backdrop,
                   path = excluded.path, round = 1",
            )?;
            let mut episode = tx.prepare(
                "INSERT OR IGNORE INTO episode (source, id, series, season, number, title, overview, minutes, still, path)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            let mut local = tx.prepare("INSERT OR REPLACE INTO local VALUES (?1, ?2, ?3)")?;
            let mut done = HashSet::new();
            for file in files {
                let key = known.key(file);
                let whole = file.path.to_str();
                let path = whole.filter(|_| !file.absent);
                let of_series = file.kind == Kind::Series;
                if done.insert(key.clone()) {
                    copy.execute(params![
                        PC,
                        key,
                        file.kind as u8,
                        file.title,
                        file.by,
                        file.year,
                        file.minutes,
                        file.overview,
                        file.added,
                        file.poster,
                        file.backdrop,
                        path.filter(|_| !of_series),
                    ])?;
                }
                let part = file.episode.as_ref().filter(|_| of_series);
                let id = part.map(|e| format!("{key}:s{}e{}", e.season, e.number));
                if let (Some(e), Some(id)) = (part, &id) {
                    episode.execute(params![
                        PC,
                        id,
                        key,
                        e.season,
                        e.number,
                        e.title,
                        e.overview,
                        file.minutes,
                        e.still,
                        path
                    ])?;
                }
                local.execute(params![whole, key, id])?;
            }
            tx.execute("DELETE FROM copy WHERE source = ?1 AND round = 0", [PC])?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Mark;
    use silo::types::CatalogItem;

    fn file(path: &str, kind: Kind, title: &str, year: u32) -> Local {
        Local {
            path: path.into(),
            size: 1,
            absent: false,
            kind,
            title: title.into(),
            year,
            tmdb: None,
            imdb: None,
            minutes: 90.,
            by: String::new(),
            overview: String::new(),
            poster: None,
            backdrop: None,
            added: "2026-01-01T00:00:00Z".into(),
            episode: None,
        }
    }

    fn part(path: &str, title: &str, season: u32, number: u32) -> Local {
        let episode = LocalEpisode { season, number, title: String::new(), overview: String::new(), still: None };
        Local { episode: Some(episode), ..file(path, Kind::Series, title, 2020) }
    }

    fn card(id: &str, kind: &str, title: &str, year: u32) -> CatalogItem {
        let year = Some(year);
        CatalogItem { content_id: id.into(), r#type: kind.into(), title: title.into(), year, ..Default::default() }
    }

    #[test]
    fn a_file_joins_the_title_of_the_server() {
        let db = Db::in_memory().unwrap();
        db.put_cards(&[card("m1", "movie", "Le Fil", 2009), card("s1", "series", "Vagues", 2020)], 1).unwrap();
        let episodes: Vec<silo::types::Episode> = serde_json::from_value(serde_json::json!([
            {"content_id": "e1", "season_number": 1, "episode_number": 1, "title": "Un", "runtime": 40}
        ]))
        .unwrap();
        db.put_seasons("s1", &[], &episodes).unwrap();
        let large = Local { size: 9, ..file("/v/le fil 4k.mkv", Kind::Film, "Le fil", 2009) };
        let files = [
            file("/v/le fil.mkv", Kind::Film, "Le fil", 2009),
            large,
            part("/v/Vagues/1x01.mkv", "Vagues", 1, 1),
            part("/v/Vagues/1x02.mkv", "Vagues", 1, 2),
            file("/v/VID_1.mp4", Kind::Video, "VID_1.mp4", 0),
        ];
        db.put_local(&files).unwrap();
        let library = db.read().unwrap();
        assert_eq!(library.titles.len(), 3);
        let film = &library.titles[library.on_silo("m1").unwrap()];
        assert_eq!(film.file.as_deref(), Some(std::path::Path::new("/v/le fil 4k.mkv")));
        assert!(film.here);
        // Both files lead to it.
        assert_eq!(library.paths[std::path::Path::new("/v/le fil.mkv")], film.id);
        // The first episode is played as the one of the server, the second one only exists here.
        let series = library.titles[library.on_silo("s1").unwrap()].clone();
        assert!(series.here && series.file.is_none());
        assert_eq!(library.files["e1"], std::path::Path::new("/v/Vagues/1x01.mkv"));
        let sheet = db.sheet(&series).unwrap();
        assert_eq!(sheet.episodes.iter().map(|e| (e.season, e.number)).collect::<Vec<_>>(), [(1, 1), (1, 2)]);
        assert_eq!(library.files[&sheet.episodes[1].id], std::path::Path::new("/v/Vagues/1x02.mkv"));
        // What nobody knows is in no wall.
        assert_eq!(library.wall(Kind::Film, "", &Default::default(), Default::default()).len(), 1);
    }

    #[test]
    fn what_the_user_said_of_a_file_stays() {
        let db = Db::in_memory().unwrap();
        let mut files = vec![file("/v/a.mkv", Kind::Film, "A", 2001), file("/v/b.mkv", Kind::Film, "B", 2002)];
        db.put_local(&files).unwrap();
        db.mark("pc:movie:a:2001", Mark::Liked, true).unwrap();
        db.leave_at("pc:movie:a:2001", 600., 5400., "2026-01-02T00:00:00Z").unwrap();
        // The server lists what it knows: the place in this file is not its business.
        db.put_resume(&[]).unwrap();
        assert!(db.unsent().unwrap().is_empty());
        files.pop();
        files[0].absent = true;
        db.put_local(&files).unwrap();
        let library = db.read().unwrap();
        assert_eq!(library.titles.len(), 1);
        let film = &library.titles[0];
        assert!(film.liked && film.progress > 0.1 && film.file.is_none() && !film.here);
        assert_eq!(library.resume, [0]);
    }
}
