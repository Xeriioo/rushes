//! The parts of the contract the app reads. `cargo xtask contract` checks each of them against the specification.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize)]
pub struct SystemInfo {
    pub api_major: u32,
    pub server_version: String,
}

#[derive(Debug, Deserialize)]
pub struct TokenPair {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in: u64,
}

pub type Refreshed = TokenPair;

#[derive(Clone, Debug, Deserialize)]
pub struct DeviceLoginStart {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri_complete: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginStatus {
    Pending,
    Approved,
    Denied,
    Consumed,
    Canceled,
    Expired,
}

#[derive(Debug, Deserialize)]
pub struct DeviceLoginPoll {
    pub status: LoginStatus,
    pub poll_after: u64,
    pub tokens: Option<TokenPair>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub has_pin: bool,
    pub is_primary: bool,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ProfileVerification {
    pub valid: bool,
    pub profile_token: Option<String>,
}

/// One page of a list.
#[derive(Debug, Deserialize)]
pub struct List<T> {
    pub items: Vec<T>,
    pub page: Option<PageInfo>,
}

#[derive(Debug, Deserialize)]
pub struct PageInfo {
    pub has_more: bool,
    pub next_cursor: Option<String>,
}

impl<T> List<T> {
    pub fn next(&self) -> Option<&str> {
        self.page.as_ref().filter(|p| p.has_more)?.next_cursor.as_deref()
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct UserState {
    pub in_watchlist: bool,
    pub is_favorite: bool,
    pub played: bool,
}

/// A card: what the walls and the rows are made of.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct CatalogItem {
    pub content_id: String,
    /// `movie`, `series`, `season`, `episode` and others the app does not show.
    pub r#type: String,
    pub title: String,
    pub overview: Option<String>,
    pub year: Option<u32>,
    /// Minutes.
    pub runtime: Option<f32>,
    pub added_at: Option<String>,
    pub tmdb_id: Option<String>,
    pub imdb_id: Option<String>,
    pub tvdb_id: Option<String>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub logo_url: Option<String>,
    pub series_id: Option<String>,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
    pub position_seconds: Option<f64>,
    pub duration_seconds: Option<f64>,
    pub progress_updated_at: Option<String>,
    pub user_state: Option<UserState>,
}

#[derive(Debug, Deserialize)]
pub struct Section {
    pub section_type: String,
    pub items: Vec<CatalogItem>,
}

#[derive(Debug, Deserialize)]
pub struct SectionCollection {
    pub sections: Vec<Section>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ProgressEntry {
    pub media_item_id: String,
    pub position_seconds: f64,
    pub duration_seconds: f64,
    pub completed: bool,
    pub updated_at: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CastCredit {
    pub name: String,
    #[serde(default)]
    pub character: String,
    pub order: i64,
    pub person_id: Option<String>,
    pub photo_url: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CrewCredit {
    pub name: String,
    pub job: String,
    pub person_id: Option<String>,
    pub photo_url: Option<String>,
}

/// Seconds.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Marker {
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Chapter {
    pub title: String,
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub thumbnail_url: Option<String>,
}

/// One file of a title.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct FileVersion {
    pub file_id: String,
    pub resolution: String,
    pub codec_video: String,
    pub codec_audio: String,
    pub container: String,
    pub hdr: bool,
    pub file_size: u64,
    pub duration: f64,
    pub edition_raw: Option<String>,
    pub audio_tracks: Vec<AudioTrack>,
    pub subtitle_tracks: Vec<SubtitleTrack>,
    pub chapters: Vec<Chapter>,
    pub intro: Option<Marker>,
    pub credits: Option<Marker>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AudioTrack {
    pub language: Option<String>,
    pub title: Option<String>,
    pub codec: Option<String>,
    pub channels: Option<u32>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SubtitleTrack {
    pub language: Option<String>,
    pub title: Option<String>,
    pub forced: bool,
    pub hearing_impaired: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ItemDetail {
    #[serde(flatten)]
    pub card: CatalogItem,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub cast: Vec<CastCredit>,
    #[serde(default)]
    pub crew: Vec<CrewCredit>,
    #[serde(default)]
    pub versions: Vec<FileVersion>,
    #[serde(default)]
    pub countries: Vec<String>,
    pub original_language: Option<String>,
    pub original_title: Option<String>,
    pub content_rating: Option<String>,
    pub release_date: Option<String>,
    pub first_air_date: Option<String>,
    #[serde(default)]
    pub backdrop_urls: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct WatchRollup {
    pub played: bool,
    pub position_seconds: Option<f64>,
    pub duration_seconds: Option<f64>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Season {
    pub content_id: String,
    pub season_number: u32,
    pub title: String,
    pub episode_count: u32,
    pub poster_url: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Episode {
    pub content_id: String,
    pub season_number: u32,
    pub episode_number: u32,
    pub title: String,
    pub overview: Option<String>,
    /// Minutes.
    #[serde(default)]
    pub runtime: f32,
    pub still_url: Option<String>,
    pub air_date: Option<String>,
    pub user_data: Option<WatchRollup>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RequestDownload {
    pub percent: Option<u32>,
    pub phase: String,
    pub estimated_completion_at: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MediaRequest {
    pub id: String,
    pub title: String,
    pub media_type: String,
    pub tmdb_id: i64,
    #[serde(default)]
    pub seasons: Vec<u32>,
    /// pending, approved, processing, partially_available, available, declined, cancelled or failed.
    pub state: String,
    pub poster_url: Option<String>,
    pub library_content_id: Option<String>,
    pub download: Option<RequestDownload>,
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub title: String,
    pub local_air_date: String,
    pub content_id: String,
    pub series_id: Option<String>,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
    pub poster_url: Option<String>,
    pub r#type: String,
}

#[derive(Debug, Deserialize)]
pub struct CalendarDay {
    pub items: Vec<CalendarEvent>,
}

#[derive(Debug, Deserialize)]
pub struct Calendar {
    pub events: Vec<CalendarDay>,
}

/// How to cut the images made for seeking.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WatchTrickplay {
    pub interval_ms: u32,
    pub sheets: Vec<WatchTrickplaySheet>,
    pub thumbnail_count: u32,
    pub thumbnail_height: u32,
    pub thumbnail_width: u32,
    pub tile_columns: u32,
    pub tile_rows: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WatchTrickplaySheet {
    pub index: u32,
    pub url: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct RequestMediaState {
    pub requestable: bool,
    pub requested_by_viewer: bool,
    pub state: Option<String>,
    pub reason: Option<String>,
}

/// A title as the requests know it, in the library or not.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct RequestMediaDetail {
    pub tmdb_id: i64,
    pub media_type: String,
    pub title: String,
    pub year: Option<u32>,
    pub overview: Option<String>,
    pub director: Option<String>,
    pub creators: Vec<String>,
    pub poster_path: Option<String>,
    pub availability: String,
    pub library_content_id: Option<String>,
    pub request: RequestMediaState,
    pub seasons: Vec<RequestMediaSeason>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RequestMediaSeason {
    pub season_number: u32,
    pub episode_count: u32,
    /// missing, partial or available.
    pub availability: String,
    pub requested: bool,
}

/// What is asked for. Without seasons for a film.
#[derive(Clone, Debug, Serialize)]
pub struct MediaRequestCreate {
    pub media_type: String,
    pub tmdb_id: i64,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poster_path: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub seasons: Vec<u32>,
}

#[derive(Debug, Deserialize)]
pub struct EventsSocketTicket {
    pub ticket: String,
    pub protocol: String,
}
