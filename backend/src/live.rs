//! Live updates (docs/LIVE_UPDATES.md): events pushed to browsers over the `/live`
//! websocket (`routes::live`).
//!
//! Events are published with Postgres `NOTIFY` on [`CHANNEL`], after the change they
//! announce has committed. One listener per backend process receives them and hands them
//! to every socket connected to that process through the [`Hub`], and each socket passes
//! on the ones addressed to its user (or to everyone). Going through Postgres means an
//! event published anywhere reaches everyone: from the backend shell's one-shot commands
//! (`backend usergroup add ...`), or from another backend process behind the same database.
//!
//! Events only say what changed, never the data itself: a client refetches what it shows
//! through the usual routes, which apply the usual permission and visibility rules. That
//! also keeps every payload far below `NOTIFY`'s 8000-byte limit.
//!
//! Like `notify`, nothing here returns an error: an event that can't be published is
//! logged and dropped. Clients also refetch after a reconnect, so a lost event only delays
//! an update.

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgPool, postgres::PgListener};
use tokio::sync::{broadcast, oneshot, watch};

/// The Postgres `NOTIFY` channel events are published on.
pub const CHANNEL: &str = "gravnet_live";

/// Something that changed, as sent to clients (`{"type": "...", ...}`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Event {
    /// The user's notifications changed: one arrived (or a repeat collapsed into an unread
    /// one), or some were read or deleted.
    #[serde(rename = "notifications")]
    Notifications,
    /// A message was sent in the user's chat with `user_id`, by either of them.
    #[serde(rename = "message.new")]
    MessageNew { user_id: i64, message_id: i64 },
    /// The user read or deleted their chat with `user_id` (from another tab or device).
    #[serde(rename = "chat.changed")]
    ChatChanged { user_id: i64 },
    /// Server `server_id` came online: its first heartbeat, or the first after
    /// [`crate::models::server::ONLINE_WINDOW`] without one.
    #[serde(rename = "server.online")]
    ServerOnline { server_id: i64 },
}

/// Who an event is for.
#[derive(Clone, Copy, Debug)]
pub enum Audience<'a> {
    /// These users, on every socket they have open.
    Users(&'a [i64]),
    /// Every socket, logged in or not. Only for public information.
    Everyone,
}

/// What travels over `NOTIFY`. `to: None` is everyone. The event is kept as raw JSON, so a
/// process passes on events a newer one published even if it doesn't know their type.
#[derive(Debug, Serialize, Deserialize)]
struct Envelope<E> {
    to: Option<Vec<i64>>,
    event: E,
}

/// Recipients per `NOTIFY`: user ids are at most 20 characters, so this stays well under
/// the payload limit with room for the event.
const RECIPIENTS_PER_NOTIFY: usize = 256;

/// Publishes `event` to `audience`. Call it after the change it announces has committed.
pub async fn publish(db: &PgPool, audience: Audience<'_>, event: Event) {
    let chunks: Vec<Option<&[i64]>> = match audience {
        Audience::Users([]) => return,
        Audience::Users(ids) => ids.chunks(RECIPIENTS_PER_NOTIFY).map(Some).collect(),
        Audience::Everyone => vec![None],
    };
    for to in chunks {
        let envelope = Envelope { to: to.map(<[i64]>::to_vec), event: &event };
        let payload = match serde_json::to_string(&envelope) {
            Ok(payload) => payload,
            Err(e) => {
                log::error!("failed to encode live event {event:?}: {e}");
                return;
            }
        };
        if let Err(e) = sqlx::query("SELECT pg_notify($1, $2)")
            .bind(CHANNEL)
            .bind(&payload)
            .execute(db)
            .await
        {
            log::error!("failed to publish live event {event:?}: {e}");
        }
    }
}

/// Sent to a socket that may have missed events: the listener lost its database
/// connection, or the socket fell too far behind. The client refetches everything it shows.
pub const RESYNC: &str = r#"{"type":"resync"}"#;

/// An event on its way to the sockets: who it's for, and the text frame to send.
#[derive(Debug)]
pub struct Delivery {
    /// `None`: everyone.
    pub to: Option<Vec<i64>>,
    pub text: String,
}

impl Delivery {
    /// Whether a socket logged in as `user` (`None`: logged out) should get this.
    pub fn is_for(&self, user: Option<i64>) -> bool {
        match (&self.to, user) {
            (None, _) => true,
            (Some(to), Some(user)) => to.contains(&user),
            (Some(_), None) => false,
        }
    }
}

/// Deliveries a socket can fall behind by before it gets a [`RESYNC`] instead.
const BACKLOG: usize = 1024;

/// Most sockets one backend process holds open at once; more are refused with 503.
pub const MAX_CONNECTIONS: usize = 10_000;

/// Hands events from the listener to this process's sockets. Every socket sees every
/// delivery and keeps the ones for its user: simple, and cheap at a community's scale.
#[derive(Clone)]
pub struct Hub {
    tx: broadcast::Sender<Arc<Delivery>>,
    connections: Arc<AtomicUsize>,
    /// Becomes `true` when the process shuts down (see [`Hub::close_all`]).
    closing: Arc<watch::Sender<bool>>,
}

impl Default for Hub {
    fn default() -> Self {
        Self {
            tx: broadcast::channel(BACKLOG).0,
            connections: Arc::default(),
            closing: Arc::new(watch::channel(false).0),
        }
    }
}

impl Hub {
    /// Tells every socket to close: the process is shutting down. A graceful shutdown waits
    /// for open connections, and a socket would otherwise stay open until its timeout.
    pub fn close_all(&self) {
        self.closing.send_replace(true);
    }

    /// Changes to `true` once [`Hub::close_all`] has been called.
    pub fn closing(&self) -> watch::Receiver<bool> {
        self.closing.subscribe()
    }

    /// Deliveries from now on. Receivers that fall [`BACKLOG`] behind get `Lagged`.
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Delivery>> {
        self.tx.subscribe()
    }

    /// Reserves a connection slot, released when the guard drops. `None` when this process
    /// already holds [`MAX_CONNECTIONS`].
    pub fn connect(&self) -> Option<ConnectionGuard> {
        let reserved = self
            .connections
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| (n < MAX_CONNECTIONS).then_some(n + 1));
        reserved.ok().map(|_| ConnectionGuard(self.connections.clone()))
    }

    /// Passes a `NOTIFY` payload on to the sockets.
    fn dispatch(&self, payload: &str) {
        let envelope: Envelope<Value> = match serde_json::from_str(payload) {
            Ok(envelope) => envelope,
            Err(e) => {
                log::warn!("ignoring a malformed live event ({e}): {payload}");
                return;
            }
        };
        let text = envelope.event.to_string();
        // Fails only when no socket is connected, which is fine.
        let _ = self.tx.send(Arc::new(Delivery { to: envelope.to, text }));
    }

    /// Tells every socket to refetch: events may have been lost.
    fn resync(&self) {
        let _ = self.tx.send(Arc::new(Delivery { to: None, text: RESYNC.to_owned() }));
    }
}

/// A socket's slot in [`Hub::connect`]'s count.
pub struct ConnectionGuard(Arc<AtomicUsize>);

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Wait before reconnecting after the listener failed, doubling up to the maximum.
const RETRY_MIN: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(60);

/// Listens on [`CHANNEL`] and dispatches what arrives to the hub until stopped. Holds one
/// database connection out of the pool.
pub fn spawn_listener(db: PgPool, hub: Hub) -> Listener {
    let (stop, stopped) = oneshot::channel();
    let task = actix_web::rt::spawn(async move {
        tokio::select! {
            _ = stopped => {}
            _ = listen_forever(&db, &hub) => {}
        }
    });
    Listener { stop, task }
}

/// The running listener task (see [`spawn_listener`]).
pub struct Listener {
    stop: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<()>,
}

impl Listener {
    /// Stops listening. Call it before the runtime shuts down, then close the pool: dropping
    /// sqlx's listener spawns a task that releases its connection, which panics once the
    /// runtime is gone, and closing the pool waits for that task.
    pub async fn stop(self) {
        let _ = self.stop.send(());
        let _ = self.task.await;
    }
}

async fn listen_forever(db: &PgPool, hub: &Hub) {
    let mut retry = RETRY_MIN;
    loop {
        let mut connected = false;
        if let Err(e) = listen(db, hub, &mut connected).await {
            log::error!("live updates: listener failed: {e}");
        }
        // Whatever was published while it was down is lost.
        hub.resync();
        if connected {
            retry = RETRY_MIN;
        }
        tokio::time::sleep(retry).await;
        retry = (retry * 2).min(RETRY_MAX);
    }
}

async fn listen(db: &PgPool, hub: &Hub, connected: &mut bool) -> sqlx::Result<()> {
    let mut listener = PgListener::connect_with(db).await?;
    listener.listen(CHANNEL).await?;
    *connected = true;
    log::info!("live updates: listening on {CHANNEL}");
    loop {
        match listener.try_recv().await? {
            Some(notification) => hub.dispatch(notification.payload()),
            // The connection dropped; the listener reconnects on the next call. Anything sent
            // in between is lost.
            None => {
                log::warn!("live updates: lost the listener's database connection, reconnecting");
                hub.resync();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_serialize_with_their_type() {
        let json = |e: Event| serde_json::to_string(&e).unwrap();
        assert_eq!(json(Event::Notifications), r#"{"type":"notifications"}"#);
        assert_eq!(
            json(Event::MessageNew { user_id: 2, message_id: 9 }),
            r#"{"type":"message.new","user_id":2,"message_id":9}"#
        );
        assert_eq!(json(Event::ChatChanged { user_id: 2 }), r#"{"type":"chat.changed","user_id":2}"#);
        assert_eq!(json(Event::ServerOnline { server_id: 4 }), r#"{"type":"server.online","server_id":4}"#);
    }

    #[test]
    fn dispatch_passes_events_on_to_their_audience() {
        let hub = Hub::default();
        let mut rx = hub.subscribe();
        let envelope = Envelope { to: Some(vec![1, 2]), event: Event::Notifications };
        hub.dispatch(&serde_json::to_string(&envelope).unwrap());
        let delivery = rx.try_recv().unwrap();
        assert_eq!(delivery.text, r#"{"type":"notifications"}"#);
        assert!(delivery.is_for(Some(1)) && delivery.is_for(Some(2)));
        assert!(!delivery.is_for(Some(3)) && !delivery.is_for(None));

        // Unknown event types (from a newer backend) still go through; garbage doesn't.
        hub.dispatch(r#"{"to":null,"event":{"type":"something.new"}}"#);
        let delivery = rx.try_recv().unwrap();
        assert_eq!(delivery.text, r#"{"type":"something.new"}"#);
        assert!(delivery.is_for(None) && delivery.is_for(Some(7)));
        hub.dispatch("not json");
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn caps_connections() {
        let hub = Hub::default();
        hub.connections.store(MAX_CONNECTIONS - 1, Ordering::Release);
        let last = hub.connect().expect("one slot left");
        assert!(hub.connect().is_none());
        drop(last);
        assert!(hub.connect().is_some());
    }

    #[test]
    fn largest_envelope_fits_in_a_notify() {
        let ids = vec![i64::MIN; RECIPIENTS_PER_NOTIFY];
        let envelope = Envelope {
            to: Some(ids),
            event: Event::MessageNew { user_id: i64::MIN, message_id: i64::MIN },
        };
        assert!(serde_json::to_string(&envelope).unwrap().len() < 8000);
    }
}
