//! The client and the synchronisation against `mock-silo`, which checks profiles as the real server does.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use library::db::Mark;
use library::{Db, sync};
use mock_silo::{Mock, Options};
use silo::{Change, Client, Proof, Url};
use tokio::sync::mpsc;

const LOCKED: &str = "pr-salome";
const OPEN: &str = "pr-camille";

async fn signed_in(mock: &Mock) -> Client {
    let client = Client::new(Url::parse(&mock.url()).unwrap(), None, None, || {}).unwrap();
    client.sign_in(mock_silo::USERNAME, mock_silo::PASSWORD).await.unwrap();
    client
}

fn proof(id: &str) -> Option<Proof> {
    Some(Proof { id: id.into(), token: None })
}

#[tokio::test]
async fn a_locked_profile_can_be_left_and_unlocked() {
    let mock = Mock::start(Options::default()).unwrap();
    // The PIN was changed elsewhere, or the session is a new one: the old proof is worth nothing.
    let client = signed_in(&mock).await.acting_as(proof(LOCKED));
    assert!(matches!(client.progress().await, Err(silo::Error::Locked)));
    assert!(client.profiles().await.unwrap().len() > 1);
    assert!(client.unlock(LOCKED, "9999").await.unwrap().is_none());
    let right = client.unlock(LOCKED, "1234").await.unwrap();
    assert!(client.acting_as(right).progress().await.is_ok());
    // A profile that is gone does not keep the list from being read.
    assert!(client.acting_as(proof("gone")).profiles().await.is_ok());
}

#[tokio::test]
async fn work_started_for_a_profile_stays_with_it() {
    let mock = Mock::start(Options::default()).unwrap();
    let client = signed_in(&mock).await;
    let one = client.acting_as(proof(OPEN));
    let other = one.acting_as(proof(LOCKED));
    assert!(one.progress().await.is_ok());
    assert!(matches!(other.progress().await, Err(silo::Error::Locked)));
    assert_eq!(one.profile().unwrap().id, OPEN);
}

#[tokio::test]
async fn marks_made_elsewhere_arrive() {
    let mock = Mock::start(Options::default()).unwrap();
    let client = signed_in(&mock).await.acting_as(proof(OPEN));
    let db = Db::in_memory().unwrap();
    sync::latest(&client, &db).await.unwrap();
    let id = "aiguilles";
    client.set_watchlist(id, false).await.unwrap();
    client.set_favorite(id, false).await.unwrap();

    let (tell, mut changes) = mpsc::unbounded_channel();
    let listening = tokio::spawn(silo::listen(client.clone(), move |change| tell.send(change).is_ok()));
    let mut next = async || tokio::time::timeout(Duration::from_secs(5), changes.recv()).await.unwrap().unwrap();
    assert_eq!(next().await, Change::Connected);
    // The subscription follows the greeting.
    tokio::time::sleep(Duration::from_millis(200)).await;
    client.set_favorite(id, true).await.unwrap();
    let Change::Mark(mark) = next().await else { panic!("a mark was expected") };
    assert_eq!((mark.content_id.as_str(), mark.is_favorite, mark.in_watchlist), (id, Some(true), None));
    mock.close_events(4001);
    assert_eq!(next().await, Change::Access);
    assert_eq!(next().await, Change::Connected);
    listening.abort();

    // And what was missed is read again.
    client.set_watchlist(id, true).await.unwrap();
    db.mark(id, Mark::Liked, false).unwrap();
    sync::lists(&client, &db).await.unwrap();
    let library = db.read().unwrap();
    let title = library.titles.iter().find(|t| t.silo.as_deref() == Some(id)).unwrap();
    assert!(title.wanted && title.liked);
    let wanted = library.titles.iter().filter(|t| t.wanted).count();
    assert_eq!(wanted, client.watchlist().await.unwrap().len());
}
