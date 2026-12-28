//! Signed artwork links: no credentials, as image loaders send none.

use axum::extract::{OriginalUri, Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use super::{Routes, Shared};
use crate::art::{self, ArtKind};
use crate::page::Params;
use crate::problem::Problem;
use crate::state::App;

pub(super) fn routes() -> Routes {
    Routes::new().route("/artwork/{kind}/{id}/{file}", get(picture))
}

/// The poster of a title that is not in the library. The server would send TMDB's.
pub(super) fn request_poster(_app: &App, tmdb_id: u32) -> String {
    art::url(ArtKind::Poster, &format!("tmdb-{tmdb_id}"), 500)
}

async fn picture(
    State(app): Shared,
    OriginalUri(uri): OriginalUri,
    params: Params,
    Path((kind, id, file)): Path<(String, String, String)>,
) -> Result<Response, Problem> {
    // A bad or expired link is a missing picture, not an authentication failure.
    let gone = || Problem::not_found("This artwork link is not valid any more.");
    let signed = params
        .get("exp")
        .zip(params.get("sig"))
        .is_some_and(|(exp, sig)| art::signature_is_valid(uri.path(), exp, sig));
    if !signed {
        return Err(gone());
    }
    let kind = ArtKind::from_name(&kind).ok_or_else(gone)?;
    let width: u32 = file
        .strip_prefix('w')
        .and_then(|f| f.split_once('.'))
        .and_then(|(w, _)| w.parse().ok())
        .filter(|w| kind.ladder().contains(w))
        .ok_or_else(gone)?;
    let bytes = app.art.get(kind, &id, width).await.ok_or_else(Problem::internal)?;
    Ok((
        [(header::CONTENT_TYPE, kind.content_type()), (header::CACHE_CONTROL, "private, max-age=14400, immutable")],
        bytes,
    )
        .into_response())
}
