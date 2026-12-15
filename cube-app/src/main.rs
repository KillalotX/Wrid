mod cube;
mod facelets;
mod protocol;
mod smart_timer;
mod storage;
mod transport;

use std::{
    convert::Infallible,
    net::{Ipv4Addr, SocketAddrV4},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result};
use async_stream::stream;
use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::{Method, StatusCode},
    middleware::{self, Next},
    response::{
        Html, IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
    routing::{get, post, put},
};
use futures_util::Stream;
use serde_json::json;
use sqlx::SqlitePool;
use tokio::{
    net::TcpListener,
    sync::{broadcast, watch},
};
use uuid::Uuid;

use crate::{
    cube::{Command, Cube, Phase},
    storage::Solve,
};

#[derive(Clone)]
struct App {
    pool: SqlitePool,
    cube: Arc<Cube>,
    shutdown: watch::Sender<bool>,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt::init();
    let path = std::env::var_os("KAIM_DB_PATH")
        .map_or_else(|| PathBuf::from("data/kaim.sqlite3"), PathBuf::from);
    let port = std::env::var("KAIM_PORT")
        .unwrap_or_else(|_| "3000".into())
        .parse()
        .context("invalid KAIM_PORT")?;
    let pool = storage::open(&path).await?;
    let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)).await?;
    let address = listener.local_addr()?;
    let (shutdown, _) = watch::channel(false);
    let app = App {
        cube: Cube::new(pool.clone()),
        pool,
        shutdown,
    };
    let router = router(app.clone(), address.port());
    tracing::info!(
        "KAIM is running at http://{address} with database {}",
        path.display()
    );
    let shutdown = app.clone();
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let _ = tokio::signal::ctrl_c().await;
            shutdown.shutdown.send_replace(true);
            shutdown.cube.stop();
        })
        .await?;
    let _ = tokio::time::timeout(
        Duration::from_secs(8),
        app.cube
            .view
            .subscribe()
            .wait_for(|view| matches!(view.phase, Phase::Disconnected | Phase::Error)),
    )
    .await;
    app.pool.close().await;
    Ok(())
}

fn router(app: App, port: u16) -> Router {
    Router::new()
        .route(
            "/",
            get(|| async { Html(include_str!("../frontend/index.html")) }),
        )
        .route(
            "/style.css",
            get(|| async {
                (
                    [("content-type", "text/css; charset=utf-8")],
                    include_str!("../frontend/style.css"),
                )
            }),
        )
        .route(
            "/app.js",
            get(|| async {
                (
                    [("content-type", "text/javascript; charset=utf-8")],
                    include_str!("../frontend/app.js"),
                )
            }),
        )
        .route(
            "/api/v1/health",
            get(|| async { Json(json!({"status": "ok"})) }),
        )
        .route("/api/v1/cube/events", get(events))
        .route("/api/v1/cube/connect", post(connect))
        .route("/api/v1/cube/disconnect", post(disconnect))
        .route("/api/v1/cube/state", post(read_state))
        .route("/api/v1/cube/timer/new", post(new_scramble))
        .route("/api/v1/cube/timer/cancel", post(cancel_timer))
        .route("/api/v1/solves", get(recent_solves))
        .route("/api/v1/solves/{id}", put(save_solve))
        .with_state(app)
        .layer(middleware::from_fn_with_state(port, local_request))
}

async fn local_request(State(port): State<u16>, request: Request, next: Next) -> Response {
    let host = request
        .headers()
        .get("host")
        .and_then(|value| value.to_str().ok());
    let allowed = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    if !host.is_some_and(|host| allowed.iter().any(|entry| entry.eq_ignore_ascii_case(host))) {
        return api_error(StatusCode::FORBIDDEN, "Use the local KAIM address");
    }
    if !matches!(*request.method(), Method::GET | Method::HEAD)
        && request
            .headers()
            .get("x-kaim-client")
            .is_none_or(|value| value != "1")
    {
        return api_error(
            StatusCode::FORBIDDEN,
            "Open the KAIM interface to control the local app",
        );
    }
    next.run(request).await
}

async fn events(State(app): State<App>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let mut snapshot = app.cube.view.subscribe();
    let mut telemetry = app.cube.telemetry.subscribe();
    let mut shutdown = app.shutdown.subscribe();
    Sse::new(stream! {
        let initial = snapshot.borrow_and_update().clone();
        if let Ok(event) = Event::default().event("cube").json_data(initial) { yield Ok(event); }
        loop {
            tokio::select! {
                _ = cube::wait_for_stop(&mut shutdown) => break,
                result = snapshot.changed() => {
                    if result.is_err() { break; }
                    let current = snapshot.borrow_and_update().clone();
                    if let Ok(event) = Event::default().event("cube").json_data(current) { yield Ok(event); }
                }
                result = telemetry.recv() => match result {
                    Ok(packet) => if let Ok(event) = Event::default().event("packet").json_data(packet) { yield Ok(event); },
                    Err(broadcast::error::RecvError::Lagged(count)) => {
                        yield Ok(Event::default().event("lag").data(count.to_string()));
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                },
            }
        }
    }).keep_alive(KeepAlive::default())
}

async fn connect(State(app): State<App>) -> Response {
    if app.cube.start() {
        StatusCode::ACCEPTED.into_response()
    } else {
        api_error(StatusCode::CONFLICT, "A cube connection is already active")
    }
}

async fn disconnect(State(app): State<App>) -> StatusCode {
    app.cube.stop();
    StatusCode::ACCEPTED
}

async fn read_state(State(app): State<App>) -> Response {
    if app.cube.request(Command::ReadState) {
        StatusCode::ACCEPTED.into_response()
    } else {
        api_error(
            StatusCode::CONFLICT,
            "Connect the cube first or wait for the pending state request",
        )
    }
}

async fn new_scramble(State(app): State<App>) -> Response {
    if app.cube.request(Command::NewScramble) {
        StatusCode::ACCEPTED.into_response()
    } else {
        api_error(
            StatusCode::CONFLICT,
            "Connect a cube, and finish or cancel any active attempt first",
        )
    }
}

async fn cancel_timer(State(app): State<App>) -> Response {
    if app.cube.request(Command::CancelTimer) {
        StatusCode::ACCEPTED.into_response()
    } else {
        api_error(StatusCode::CONFLICT, "No active smart attempt to cancel")
    }
}

async fn recent_solves(State(app): State<App>) -> Response {
    match storage::recent(&app.pool).await {
        Ok(solves) => Json(solves).into_response(),
        Err(error) => server_error(error),
    }
}

async fn save_solve(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Json(solve): Json<Solve>,
) -> Response {
    if !solve.valid(id) {
        return api_error(StatusCode::BAD_REQUEST, "Invalid solve data");
    }
    match storage::save(&app.pool, &solve).await {
        Ok(true) => Json(solve).into_response(),
        Ok(false) => api_error(StatusCode::CONFLICT, "That solve ID is already in use"),
        Err(error) => server_error(error),
    }
}

fn api_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

fn server_error(error: anyhow::Error) -> Response {
    tracing::error!(%error, "database operation failed");
    api_error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Database operation failed",
    )
}
