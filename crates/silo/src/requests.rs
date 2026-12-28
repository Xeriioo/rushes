use crate::client::Client;
use crate::error::Result;
use crate::types::{MediaRequest, MediaRequestCreate, RequestMediaDetail};

impl Client {
    /// `kind` is `movie` or `series`.
    pub async fn request_detail(&self, kind: &str, tmdb: &str) -> Result<RequestMediaDetail> {
        self.get(&format!("/requests/detail/{kind}/{tmdb}"), &[]).await
    }

    /// Asks for a title: it may start a download. Only ever on a click of the user.
    pub async fn request(&self, wanted: &MediaRequestCreate) -> Result<MediaRequest> {
        self.post("/requests", wanted).await
    }
}
