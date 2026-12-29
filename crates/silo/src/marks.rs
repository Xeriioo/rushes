use reqwest::Method;

use crate::client::Client;
use crate::error::Result;
use crate::types::RatingSet;

impl Client {
    pub async fn set_watchlist(&self, id: &str, on: bool) -> Result<()> {
        self.tell(if on { Method::PUT } else { Method::DELETE }, &format!("/watchlist/{id}")).await
    }

    pub async fn set_favorite(&self, id: &str, on: bool) -> Result<()> {
        self.tell(if on { Method::PUT } else { Method::DELETE }, &format!("/favorites/{id}")).await
    }

    /// What the profile thinks of a title, from 1 to 10. None takes it back.
    pub async fn rate(&self, id: &str, rating: Option<u8>) -> Result<()> {
        let path = format!("/ratings/{id}");
        match rating {
            Some(rating) => self.tell_with(Method::PUT, &path, &RatingSet { rating }).await,
            None => self.tell(Method::DELETE, &path).await,
        }
    }

    pub async fn set_watched(&self, id: &str, on: bool) -> Result<()> {
        self.tell(if on { Method::POST } else { Method::DELETE }, &format!("/watched/{id}")).await
    }
}
