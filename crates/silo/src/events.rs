//! Live updates. Events only say what to read again: a missed one is caught up at the next connection.

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::{Error as SocketError, Message};

use crate::client::Client;
use crate::error::{Error, Result};
use crate::types::EventsSocketTicket;

/// What to read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// The server answers. Anything may have changed meanwhile.
    Connected,
    /// The server stopped answering.
    Lost,
    Catalog,
    /// Progress and marks.
    Marks,
    /// Requests, new episodes.
    News,
}

const CHANNELS: [&str; 3] = ["catalog", "user_state", "notifications"];
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LAST_WAIT: Duration = Duration::from_secs(30);
/// The server pings well within this.
const SILENCE: Duration = Duration::from_secs(90);

/// Without live updates, everything is read again this often.
const DEAF: Duration = Duration::from_secs(5 * 60);

#[derive(Deserialize)]
struct Frame {
    r#type: String,
    #[serde(default)]
    channel: String,
}

/// How a connection ended.
enum End {
    /// Come back at once: only its time was over.
    Again,
    /// Come back later.
    Later,
}

/// Listens for as long as the session lasts. `tell` returns false to stop.
pub async fn listen(client: Client, mut tell: impl FnMut(Change) -> bool) -> Error {
    let mut wait = FIRST_WAIT;
    let mut up = true;
    let mut read: Option<Instant> = None;
    loop {
        let mut greeted = false;
        let end = connection(&client, &mut |change| {
            greeted |= change == Change::Connected;
            tell(change)
        })
        .await;
        if greeted {
            (wait, up) = (FIRST_WAIT, true);
        }
        match end {
            Ok(End::Again) => {
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
            Ok(End::Later) => {}
            Err(error @ (Error::SignedOut | Error::Locked)) => return error,
            Err(error) => {
                log::debug!("live updates: {error}");
                let change = if error.is_offline() {
                    std::mem::take(&mut up).then_some(Change::Lost)
                } else if !greeted && (!up || read.is_none_or(|at| at.elapsed() >= DEAF)) {
                    // The server answers but the socket is refused, by a proxy for one: it is asked now and then.
                    (up, read) = (true, Some(Instant::now()));
                    Some(Change::Connected)
                } else {
                    None
                };
                if change.is_some_and(|change| !tell(change)) {
                    return error;
                }
            }
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(LAST_WAIT);
    }
}

async fn connection(client: &Client, tell: &mut impl FnMut(Change) -> bool) -> Result<End> {
    let ticket: EventsSocketTicket = client.post("/events/ws-ticket", &serde_json::json!({})).await?;
    let unexpected = |error: SocketError| Error::Unexpected(error.to_string());
    let address = format!("{}?channels={}", client.socket_url("/events/ws"), CHANNELS.join(","));
    let mut request = address.into_client_request().map_err(unexpected)?;
    let offered = format!("{}, silo.ticket.{}", ticket.protocol, ticket.ticket);
    let offered = HeaderValue::from_str(&offered).map_err(|error| Error::Unexpected(error.to_string()))?;
    request.headers_mut().insert("Sec-WebSocket-Protocol", offered);
    // From here on nothing says that the server is lost: it just gave the ticket. The next one will tell.
    let (mut socket, _) = connect_async(request).await.map_err(unexpected)?;
    loop {
        let Ok(message) = tokio::time::timeout(SILENCE, socket.next()).await else { return Ok(End::Later) };
        let text = match message {
            Some(Ok(Message::Text(text))) => text,
            Some(Ok(Message::Close(frame))) => {
                return match frame.map(|f| u16::from(f.code)) {
                    Some(4001 | 4003) => Ok(End::Again),
                    // The session was refused. A refresh tells if it is really over.
                    Some(4002) => client.renew_now().await.map(|()| End::Later),
                    _ => Ok(End::Later),
                };
            }
            Some(Ok(_)) => continue,
            Some(Err(_)) | None => return Ok(End::Later),
        };
        let Ok(frame) = serde_json::from_str::<Frame>(&text) else { continue };
        let change = match (frame.r#type.as_str(), frame.channel.as_str()) {
            ("hello", _) => {
                let subscribe = serde_json::json!({ "type": "subscribe", "channels": CHANNELS });
                socket.send(Message::text(subscribe.to_string())).await.map_err(unexpected)?;
                Change::Connected
            }
            ("event", "catalog") => Change::Catalog,
            ("event", "user_state") => Change::Marks,
            ("event", "notifications") => Change::News,
            _ => continue,
        };
        if !tell(change) {
            return Err(Error::SignedOut);
        }
    }
}
