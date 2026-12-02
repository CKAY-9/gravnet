//! The live updates websocket (docs/LIVE_UPDATES.md). Browsers connect straight to the
//! backend, logged in by the auth cookie, or logged out for public events only.

use std::time::{Duration, Instant};

use actix_web::{HttpRequest, HttpResponse, get, http::header, web};
use actix_ws::{CloseCode, CloseReason, Message};
use chrono::Utc;
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;

use crate::{
    auth,
    error::ApiError,
    live::{self, ConnectionGuard, Delivery, RESYNC},
    models::User,
    state::AppState,
};

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(connect);
}

/// How often the backend pings an idle socket. Also keeps proxies from closing it as idle.
const PING_EVERY: Duration = Duration::from_secs(30);

/// A socket the client hasn't answered for this long is dead and gets dropped.
const TIMEOUT: Duration = Duration::from_secs(75);

/// How often a logged-in socket checks that its token hasn't been revoked (logout, `user
/// logout` in the shell).
const REVALIDATE_EVERY: Duration = Duration::from_secs(5 * 60);

/// Clients send nothing but control frames; anything bigger than this is refused.
const MAX_FRAME: usize = 1024;

/// The socket's login ended: the token expired or was revoked. The client reconnects, which
/// leaves it logged out unless the browser has a newer login cookie.
const SESSION_ENDED: CloseCode = CloseCode::Other(4001);

/// Opens the live updates socket. The first frame is `{"type":"hello","user_id":...}`
/// (`null` when logged out); events follow. A missing, invalid or revoked token connects
/// logged out rather than failing, like any public route.
#[get("/live")]
async fn connect(
    state: web::Data<AppState>,
    req: HttpRequest,
    body: web::Payload,
) -> Result<HttpResponse, actix_web::Error> {
    // Browsers always send `Origin` with a websocket handshake, and websockets aren't
    // covered by CORS or SameSite (a sibling subdomain is the same site): without this check
    // any page on a subdomain could open a socket with the visitor's login (cross-site
    // websocket hijacking).
    if let Some(origin) = req.headers().get(header::ORIGIN) {
        let trusted = auth::trusted_origins(&state.config);
        if !origin.to_str().is_ok_and(|o| trusted.iter().any(|t| t == o)) {
            return Err(ApiError::Forbidden("a connection from this site".into()).into());
        }
    }
    let Some(slot) = state.live.connect() else {
        log::warn!("live updates: refused a connection, {} are open", live::MAX_CONNECTIONS);
        return Ok(HttpResponse::ServiceUnavailable().finish());
    };

    let login = match auth::user_claims(&req, &state.jwt) {
        // Connecting counts as a visit, like any request; staying connected doesn't.
        Some(claims) => match User::touch(&state.db, claims.user_id()?, claims.ver).await.map_err(ApiError::from)? {
            Some(user) => Some(Login { user_id: user.id, version: claims.ver, expires: claims.exp }),
            None => None,
        },
        None => None,
    };

    let (response, session, stream) = actix_ws::handle(&req, body)?;
    let stream = stream.max_frame_size(MAX_FRAME);
    // Subscribe before answering, so nothing published after the hello is missed.
    let deliveries = state.live.subscribe();
    let closing = state.live.closing();
    actix_web::rt::spawn(run(state.into_inner(), slot, login, session, stream, deliveries, closing));
    Ok(response)
}

/// Who a socket is logged in as, and with which token.
struct Login {
    user_id: i64,
    /// The token's `ver`; the login ends when the user's `token_version` moves past it.
    version: i64,
    /// The token's `exp`, in Unix seconds.
    expires: i64,
}

/// Why a socket stopped.
enum End {
    /// The client closed it, or went away.
    Client,
    /// The login ended; tell the client why.
    Session,
    /// The client stopped answering pings.
    Timeout,
    /// The backend is shutting down; the client reconnects to its replacement.
    Shutdown,
}

async fn run(
    state: std::sync::Arc<AppState>,
    _slot: ConnectionGuard,
    login: Option<Login>,
    mut session: actix_ws::Session,
    mut stream: actix_ws::MessageStream,
    mut deliveries: tokio::sync::broadcast::Receiver<std::sync::Arc<Delivery>>,
    mut closing: tokio::sync::watch::Receiver<bool>,
) {
    let user_id = login.as_ref().map(|l| l.user_id);
    let hello = json!({ "type": "hello", "user_id": user_id }).to_string();
    if session.text(hello).await.is_err() {
        return;
    }

    let mut ping = tokio::time::interval(PING_EVERY);
    let mut revalidate = tokio::time::interval(REVALIDATE_EVERY);
    // Both fire straight away; the socket was just checked.
    ping.tick().await;
    revalidate.tick().await;
    let expiry = tokio::time::sleep(match &login {
        Some(login) => Duration::from_secs((login.expires - Utc::now().timestamp()).max(0) as u64),
        // Never, in practice.
        None => Duration::from_secs(365 * 24 * 60 * 60),
    });
    tokio::pin!(expiry);
    let mut last_heard = Instant::now();

    let end = loop {
        tokio::select! {
            msg = stream.recv() => match msg {
                Some(Ok(Message::Ping(bytes))) => {
                    last_heard = Instant::now();
                    if session.pong(&bytes).await.is_err() {
                        break End::Client;
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break End::Client,
                // Pongs, and anything else the client sends, which is ignored.
                Some(Ok(_)) => last_heard = Instant::now(),
            },
            delivery = deliveries.recv() => {
                let text = match delivery {
                    Ok(delivery) if delivery.is_for(user_id) => delivery.text.clone(),
                    Ok(_) => continue,
                    // Fell behind and missed some: the client refetches instead.
                    Err(RecvError::Lagged(_)) => RESYNC.to_owned(),
                    Err(RecvError::Closed) => break End::Client,
                };
                if session.text(text).await.is_err() {
                    break End::Client;
                }
            }
            _ = ping.tick() => {
                if last_heard.elapsed() > TIMEOUT {
                    break End::Timeout;
                }
                if session.ping(b"").await.is_err() {
                    break End::Client;
                }
            }
            _ = revalidate.tick(), if login.is_some() => {
                let Some(login) = &login else { continue };
                match User::token_accepted(&state.db, login.user_id, login.version).await {
                    Ok(true) => {}
                    Ok(false) => break End::Session,
                    // Keep the socket; the next check tries again.
                    Err(e) => log::error!("live updates: failed to check user {}'s login: {e}", login.user_id),
                }
            }
            _ = &mut expiry, if login.is_some() => break End::Session,
            // Also right away if the shutdown began before this socket opened.
            _ = closing.wait_for(|closing| *closing) => break End::Shutdown,
        }
    };

    let reason = match end {
        End::Client => None,
        End::Session => Some(CloseReason { code: SESSION_ENDED, description: Some("login ended".into()) }),
        End::Timeout => Some(CloseReason { code: CloseCode::Away, description: Some("no response".into()) }),
        End::Shutdown => Some(CloseReason { code: CloseCode::Restart, description: Some("restarting".into()) }),
    };
    let _ = session.close(reason).await;
}
