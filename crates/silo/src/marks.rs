use reqwest::Method;

use crate::client::Client;
use crate::error::Result;

impl Client {
    pub async fn set_watchlist(&self, id: &str, on: bool) -> Result<()> {
        self.tell(if on { Method::PUT } else { Method::DELETE }, &format!("/watchlist/{id}")).await
    }

    pub async fn set_favorite(&self, id: &str, on: bool) -> Result<()> {
        self.tell(if on { Method::PUT } else { Method::DELETE }, &format!("/favorites/{id}")).await
    }

    pub async fn set_watched(&self, id: &str, on: bool) -> Result<()> {
        self.tell(if on { Method::POST } else { Method::DELETE }, &format!("/watched/{id}")).await
    }
}
