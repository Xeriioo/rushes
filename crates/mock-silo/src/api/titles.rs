//! Title pages: detail, seasons, episodes, versions, request state and people.

use axum::Json;
use axum::extract::{Path, State};
use axum::routing::get;
use serde_json::{Value, json};

use super::browse::visible;
use super::{Routes, Shared};
use crate::auth::Viewer;
use crate::card::{self, Sizes};
use crate::data::{Kind, Node};
use crate::page::Params;
use crate::problem::Problem;
use crate::state::App;

pub(super) fn routes() -> Routes {
    Routes::new()
        .route("/catalog/items/{id}", get(item))
        .route("/catalog/items/{id}/episodes", get(episodes))
        .route("/catalog/items/{id}/versions", get(versions))
        .route("/catalog/items/{id}/request-state", get(request_state))
        .route("/catalog/series/{id}/seasons", get(seasons))
        .route("/catalog/people/{id}", get(person))
}

pub(super) fn find<'a>(app: &'a App, viewer: &Viewer, id: &str) -> Result<Node<'a>, Problem> {
    find_for(app, viewer.child, id)
}

pub(super) fn find_for<'a>(app: &'a App, child: bool, id: &str) -> Result<Node<'a>, Problem> {
    app.catalog.find(id).filter(|n| visible(n.title(), child)).ok_or_else(|| Problem::not_found("No such title."))
}

async fn item(
    State(app): Shared,
    viewer: Viewer,
    params: Params,
    Path(id): Path<String>,
) -> Result<Json<Value>, Problem> {
    let sizes = Sizes::from_params(&params)?;
    let node = find(&app, &viewer, &id)?;
    let data = app.store().profile(&viewer.profile).clone();
    Ok(Json(card::detail(&app, &data, node, sizes)))
}

/// Episodes of a season, or of every season of a series.
async fn episodes(
    State(app): Shared,
    viewer: Viewer,
    params: Params,
    Path(id): Path<String>,
) -> Result<Json<Value>, Problem> {
    let sizes = Sizes::from_params(&params)?;
    let node = find(&app, &viewer, &id)?;
    let data = app.store().profile(&viewer.profile).clone();
    let only = match node {
        Node::Season(_, season) => Some(season.number),
        _ => None,
    };
    let title = node.title();
    let items: Vec<Value> = title
        .episodes()
        .filter(|(s, _)| only.is_none_or(|n| n == s.number))
        .filter_map(|(s, n)| card::episode(&app, &data, Node::Episode(title, s, n), sizes))
        .collect();
    Ok(Json(json!({ "items": items, "page": { "has_more": false } })))
}

async fn versions(State(app): Shared, viewer: Viewer, Path(id): Path<String>) -> Result<Json<Value>, Problem> {
    let node = find(&app, &viewer, &id)?;
    let items: Vec<Value> = card::version(&app, node).into_iter().collect();
    Ok(Json(json!({ "items": items, "page": { "has_more": false } })))
}

async fn seasons(
    State(app): Shared,
    viewer: Viewer,
    params: Params,
    Path(id): Path<String>,
) -> Result<Json<Value>, Problem> {
    let sizes = Sizes::from_params(&params)?;
    let title = find(&app, &viewer, &id)?.title();
    if title.kind != Kind::Series {
        return Err(Problem::not_found("No such series."));
    }
    let data = app.store().profile(&viewer.profile).clone();
    let items: Vec<Value> = title.server_seasons().map(|s| card::season(&app, &data, title, s, sizes)).collect();
    Ok(Json(json!({ "items": items, "page": { "has_more": false } })))
}

/// Whether the seasons the server lacks can be asked for.
async fn request_state(State(app): Shared, viewer: Viewer, Path(id): Path<String>) -> Result<Json<Value>, Problem> {
    let title = find(&app, &viewer, &id)?.title();
    let requested: Vec<u32> = app
        .store()
        .requests
        .iter()
        .filter(|r| r.media_type == "series" && r.tmdb_id == title.tmdb_id && r.outcome == "active")
        .flat_map(|r| r.seasons.clone())
        .collect();
    let missing: Vec<u32> = title.seasons.iter().filter(|s| !s.on_server).map(|s| s.number).collect();
    let open: Vec<u32> = missing.iter().copied().filter(|n| !requested.contains(n)).collect();
    let state = if !open.is_empty() {
        "requestable"
    } else if !missing.is_empty() {
        "requested"
    } else {
        "none"
    };
    let season = open.first().or(missing.first()).copied().unwrap_or(0);
    let mut out = json!({
        "state": state,
        "season_number": season,
        "requested_by_viewer": state == "requested",
        "following": false,
    });
    if state != "none" {
        out["tmdb_id"] = json!(title.tmdb_id);
    }
    if state == "requestable" {
        out["request"] = json!({
            "media_type": "series",
            "tmdb_id": title.tmdb_id,
            "title": title.title,
            "seasons": open,
        });
    }
    Ok(Json(out))
}

async fn person(State(app): Shared, _viewer: Viewer, Path(id): Path<String>) -> Result<Json<Value>, Problem> {
    card::person(&app, &id).map(Json).ok_or_else(|| Problem::not_found("No such person."))
}
