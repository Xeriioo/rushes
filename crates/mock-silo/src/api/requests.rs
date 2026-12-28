//! Media requests. A request's life is computed from the clock, so that the download
//! percentage moves without anything running in the background.

use axum::Json;
use axum::extract::State;
use axum::routing::get;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use super::{Routes, Shared};
use crate::auth::Viewer;
use crate::card::compact;
use crate::page::{Limits, Params, paginate};
use crate::problem::Problem;
use crate::state::{App, MediaRequest, stamp};

const DOWNLOAD_BYTES: u64 = 8_000_000_000;

pub(super) fn routes() -> Routes {
    Routes::new().route("/requests/mine", get(mine))
}

/// Where a request stands now.
pub(super) struct Stage {
    pub status: &'static str,
    pub state: &'static str,
    pub download: Option<Value>,
    pub completed_at: Option<Timestamp>,
}

pub(super) fn stage(app: &App, request: &MediaRequest) -> Stage {
    let now = Timestamp::now();
    let Some(from) = request.downloads_from.filter(|&from| from <= now) else {
        return Stage { status: "pending", state: "pending", download: None, completed_at: None };
    };
    let total = SignedDuration::try_from(app.options.download_time).unwrap_or_default();
    let done = now.duration_since(from).as_secs_f64() / total.as_secs_f64().max(0.001);
    if done >= 1.0 {
        return Stage {
            status: "completed",
            state: "available",
            download: None,
            completed_at: from.checked_add(total).ok(),
        };
    }
    let percent = (done * 100.0) as u64;
    Stage {
        status: "downloading",
        state: "processing",
        download: Some(compact(json!({
            "phase": if percent >= 95 { "importing" } else { "downloading" },
            "percent": percent,
            "downloads": 1,
            "bytes_total": DOWNLOAD_BYTES,
            "bytes_left": DOWNLOAD_BYTES - DOWNLOAD_BYTES / 100 * percent,
            "estimated_completion_at": from.checked_add(total).ok().map(stamp),
            "updated_at": stamp(now),
        }))),
        completed_at: None,
    }
}

/// `MediaRequest`.
pub(super) fn view(app: &App, request: &MediaRequest) -> Value {
    let stage = stage(app, request);
    let state = match request.outcome {
        "active" => stage.state,
        other => other,
    };
    let in_library =
        app.catalog.titles.iter().find(|t| t.tmdb_id == request.tmdb_id && t.kind.as_str() == request.media_type);
    let season_progress: Vec<Value> = request
        .seasons
        .iter()
        .map(|&n| {
            let episodes = 8;
            let available = if stage.status == "completed" { episodes } else { 0 };
            json!({ "season_number": n, "episodes_aired": episodes, "episodes_available": available })
        })
        .collect();
    compact(json!({
        "id": request.id,
        "media_type": request.media_type,
        "tmdb_id": request.tmdb_id,
        "title": request.title,
        "year": request.year,
        "overview": (!request.overview.is_empty()).then_some(&request.overview),
        "poster_path": format!("/mock/{}.jpg", request.tmdb_id),
        "poster_url": super::artwork::request_poster(app, request.tmdb_id),
        "backdrop_path": format!("/mock/{}-backdrop.jpg", request.tmdb_id),
        "status": stage.status,
        "state": state,
        "outcome": request.outcome,
        "seasons": request.seasons,
        "season_progress": season_progress,
        "targets": [],
        "is_anime": false,
        "provider": "tmdb",
        "source": "manual",
        "requested_by_profile_id": request.profile,
        "requested_by_user_id": "1",
        "created_at": stamp(request.created),
        "updated_at": stamp(request.downloads_from.unwrap_or(request.created)),
        "approved_at": request.downloads_from.map(stamp),
        "completed_at": stage.completed_at.map(stamp),
        "library_content_id": (stage.status == "completed").then(|| in_library.map(|t| &t.id)),
        "download": stage.download,
    }))
}

async fn mine(State(app): Shared, viewer: Viewer, params: Params) -> Result<Json<Value>, Problem> {
    let status = params.get("status");
    let outcome = params.get("outcome");
    let requests: Vec<MediaRequest> = app.store().requests.clone();
    let mut items: Vec<Value> = requests
        .iter()
        .map(|r| view(&app, r))
        .filter(|v| status.is_none_or(|s| v["status"] == s))
        .filter(|v| outcome.is_none_or(|o| v["outcome"] == o))
        .collect();
    items.sort_by(|a, b| b["created_at"].as_str().cmp(&a["created_at"].as_str()));
    let limits = Limits { default: 50, max: 50 };
    let filter = params.filter_key(&format!("requests:{}", viewer.profile));
    let window = paginate(items, &params, &limits, &filter)?;
    Ok(Json(window.collection(|v| v)))
}
