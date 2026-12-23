//! Localhost HTTP + WebSocket server, same contract as upstream `main/src/server.ts`,
//! `proxy.ts` and `host-files/file-uploads.ts`, so the Vue renderer runs unchanged.

use crate::config_store::ConfigStore;
use crate::hub::Hub;
use axum::Router;
use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::mpsc;
use tower_http::services::{ServeDir, ServeFile};

pub const UPSTREAM_VERSION: &str = "1.0.104";
pub const UPSTREAM_REPO: &str = "https://github.com/Kvan7/Exiled-Exchange-2";

const PROXY_HOSTS: &[&str] = &[
    "www.pathofexile.com",
    "ru.pathofexile.com",
    "pathofexile.tw",
    "poe.kakaogames.com",
    "jp.pathofexile.com",
    "de.pathofexile.com",
    "es.pathofexile.com",
    "br.pathofexile.com",
    "fr.pathofexile.com",
    "th.pathofexile.com",
    "poe.ninja",
    "www.poeprices.info",
    "api.exiledexchange2.dev",
];

pub struct AppState {
    pub hub: Arc<Hub>,
    pub config: Arc<ConfigStore>,
    pub http: reqwest::Client,
    pub uploads: PathBuf,
}

pub fn user_agent() -> String {
    format!(
        "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) \
         exiled-exchange-2/{UPSTREAM_VERSION} Safari/537.36"
    )
}

pub async fn start(state: Arc<AppState>, renderer: Option<PathBuf>, addr: SocketAddr) -> anyhow::Result<u16> {
    let mut app = Router::new()
        .route("/config", get(get_config))
        .route("/events", get(ws_events))
        .route("/proxy/{*rest}", any(proxy))
        .route(
            "/uploads/{name}",
            get(get_upload).post(post_upload).layer(DefaultBodyLimit::max(16_000_000)),
        )
        .with_state(state);

    if let Some(dir) = renderer {
        let index = dir.join("index.html");
        app = app.fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)));
    }

    let listener = tokio::net::TcpListener::bind(addr).await?;
    let port = listener.local_addr()?.port();
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app).await {
            tracing::error!("server stopped: {e}");
        }
    });
    Ok(port)
}

async fn get_config(State(s): State<Arc<AppState>>) -> impl IntoResponse {
    let now = chrono::Utc::now().timestamp_millis();
    axum::Json(json!({
        "version": UPSTREAM_VERSION,
        // Updates come from the distro package / AppImage, not from inside the app.
        "updater": { "state": "update-not-available", "checkedAt": now },
        "contents": s.config.load().await,
    }))
}

async fn ws_events(State(s): State<Arc<AppState>>, ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(move |socket| client_loop(s.hub.clone(), socket))
}

async fn client_loop(hub: Arc<Hub>, socket: WebSocket) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let id = hub.connect(tx);

    let writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if sink.send(Message::Text(msg.into())).await.is_err() {
                break;
            }
        }
    });
    while let Some(Ok(msg)) = stream.next().await {
        match msg {
            Message::Text(t) => hub.on_message(id, t.as_str()),
            Message::Close(_) => break,
            _ => {}
        }
    }
    writer.abort();
    hub.disconnect(id);
}

fn safe_name(name: &str) -> Option<&str> {
    (!name.is_empty() && !name.contains(['/', '\\']) && name != "..").then_some(name)
}

async fn get_upload(State(s): State<Arc<AppState>>, Path(name): Path<String>) -> Response {
    let Some(name) = safe_name(&name) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match tokio::fs::read(s.uploads.join(name)).await {
        Ok(bytes) => bytes.into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn post_upload(
    State(s): State<Arc<AppState>>,
    Path(name): Path<String>,
    body: bytes::Bytes,
) -> Response {
    let ext = std::path::Path::new(&name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    let filename = format!("{:x}{}", md5::compute(&body), ext);
    if tokio::fs::create_dir_all(&s.uploads).await.is_err()
        || tokio::fs::write(s.uploads.join(&filename), &body).await.is_err()
    {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    axum::Json(json!({ "name": filename })).into_response()
}

async fn proxy(State(s): State<Arc<AppState>>, Path(rest): Path<String>, req: Request) -> Response {
    let host = rest.split('/').next().unwrap_or_default();
    if !PROXY_HOSTS.contains(&host) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut url = format!("https://{rest}");
    if let Some(q) = req.uri().query() {
        url.push('?');
        url.push_str(q);
    }

    let method = req.method().clone();
    let method_str = method.to_string();
    let mut headers = HeaderMap::new();
    for (k, v) in req.headers() {
        let k_str = k.as_str();
        if k_str.starts_with("sec-")
            || matches!(k_str, "host" | "origin" | "content-length" | "connection" | "accept-encoding" | "referer")
        {
            continue;
        }
        headers.append(k.clone(), v.clone());
    }
    headers.insert(header::USER_AGENT, HeaderValue::from_str(&user_agent()).unwrap());

    let body = match axum::body::to_bytes(req.into_body(), 16_000_000).await {
        Ok(b) => b,
        Err(_) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
    };

    let resp = s.http.request(method, &url).headers(headers).body(body).send().await;
    let resp = match resp {
        Ok(r) => r,
        Err(e) => {
            s.hub.log(format!("error [proxy] {e} ({host})"));
            return StatusCode::BAD_GATEWAY.into_response();
        }
    };

    tracing::debug!("proxy {} {} -> {}", method_str, url, resp.status());
    let mut out = Response::builder().status(resp.status());
    for (k, v) in resp.headers() {
        // reqwest already decompressed the body
        if matches!(k.as_str(), "content-encoding" | "content-length" | "transfer-encoding" | "connection") {
            continue;
        }
        out = out.header(k, v);
    }
    out.body(Body::from_stream(resp.bytes_stream()))
        .unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response())
}
