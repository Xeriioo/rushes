use crate::client::Client;
use crate::error::Result;
use crate::types::{
    DiscoverSectionCollection, MediaRequest, MediaRequestCreate, RequestMediaDetail, RequestMediaPage,
    RequestMediaResult,
};

/// Where the posters of titles that the library does not have come from. The server only gives their names.
pub fn poster(path: &str) -> Option<String> {
    (!path.is_empty()).then(|| format!("{}/t/p/w342{path}", posters()))
}

/// Where the posters of TMDB are.
pub fn posters() -> String {
    std::env::var("RUSHES_TMDB").unwrap_or_else(|_| "https://image.tmdb.org".into())
}

impl Client {
    /// `kind` is `movie` or `series`.
    pub async fn request_detail(&self, kind: &str, tmdb: &str) -> Result<RequestMediaDetail> {
        self.get(&format!("/requests/detail/{kind}/{tmdb}"), &[]).await
    }

    /// What people watch elsewhere, one title once.
    pub async fn suggestions(&self) -> Result<Vec<RequestMediaResult>> {
        let sections: DiscoverSectionCollection = self.get("/requests/discover", &[]).await?;
        let mut found: Vec<RequestMediaResult> = Vec::new();
        for one in sections.items.into_iter().flat_map(|s| s.results) {
            if !found.iter().any(|f| (f.tmdb_id, &f.media_type) == (one.tmdb_id, &one.media_type)) {
                found.push(one);
            }
        }
        Ok(found)
    }

    /// Films and series of the whole world by name, the first page.
    pub async fn search_requests(&self, query: &str) -> Result<Vec<RequestMediaResult>> {
        let page: RequestMediaPage =
            self.get("/requests/search", &[("q", query), ("media_type", "all"), ("page", "1")]).await?;
        Ok(page.results)
    }

    /// Asks for a title: it may start a download. Only ever on a click of the user.
    pub async fn request(&self, wanted: &MediaRequestCreate) -> Result<MediaRequest> {
        self.post("/requests", wanted).await
    }
}
