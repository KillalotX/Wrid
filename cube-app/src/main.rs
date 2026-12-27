mod analytics;
mod cube;
mod facelets;
mod protocol;
mod smart_timer;
mod splits;
mod storage;
mod sync;
mod trainer;
mod trainer_store;
mod transport;

use std::{
    convert::Infallible,
    net::{Ipv4Addr, SocketAddrV4},
    path::PathBuf,
    sync::{Arc, RwLock},
    time::Duration,
};

use anyhow::{Context, Result};
use async_stream::stream;
use axum::{
    Json, Router,
    extract::{Path, Query, Request, State},
    http::{HeaderMap, Method, StatusCode},
    middleware::{self, Next},
    response::{
        Html, IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
    routing::{delete, get, post, put},
};
use futures_util::Stream;
use serde::{Deserialize, Serialize};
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
    session_id: Arc<RwLock<String>>,
    shutdown: watch::Sender<bool>,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt::init();
    let path = database_path()?;
    let port = std::env::var("WRID_PORT")
        .or_else(|_| std::env::var("KAIM_PORT"))
        .unwrap_or_else(|_| "3000".into())
        .parse()
        .context("invalid WRID_PORT")?;
    let bind_ip = std::env::var("WRID_BIND_IP")
        .unwrap_or_else(|_| Ipv4Addr::LOCALHOST.to_string())
        .parse::<Ipv4Addr>()
        .context("invalid WRID_BIND_IP, expected a specific IPv4 address")?;
    anyhow::ensure!(
        !bind_ip.is_unspecified(),
        "WRID_BIND_IP must be a specific IPv4 address"
    );
    let bind_address = SocketAddrV4::new(bind_ip, port);
    let pool = storage::open(&path).await?;
    let listener = TcpListener::bind(bind_address)
        .await
        .with_context(|| format!("could not bind Wrid to {bind_address}"))?;
    let address = SocketAddrV4::new(bind_ip, listener.local_addr()?.port());
    let (shutdown, _) = watch::channel(false);
    let session_id = Arc::new(RwLock::new(storage::MAIN_SESSION.to_owned()));
    let app = App {
        cube: Cube::new(pool.clone(), session_id.clone()),
        pool,
        session_id,
        shutdown,
    };
    sync::start(app.pool.clone());
    let router = router(app.clone(), address);
    tracing::info!(
        "Wrid is running at http://{address} with database {}",
        path.display()
    );
    let shutdown = app.clone();
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            shutdown.shutdown.send_replace(true);
            shutdown.cube.stop();
        })
        .await?;
    let _ = tokio::time::timeout(
        Duration::from_secs(8),
        app.cube.view.subscribe().wait_for(|view| {
            matches!(
                view.phase,
                Phase::Unavailable | Phase::Disconnected | Phase::Error
            )
        }),
    )
    .await;
    app.pool.close().await;
    Ok(())
}

fn database_path() -> Result<PathBuf> {
    if let Some(path) =
        std::env::var_os("WRID_DB_PATH").or_else(|| std::env::var_os("KAIM_DB_PATH"))
    {
        return Ok(PathBuf::from(path));
    }
    let current = PathBuf::from("data/wrid.sqlite3");
    let previous = PathBuf::from("data/kaim.sqlite3");
    if !current.try_exists()? && previous.try_exists()? {
        return Ok(previous);
    }
    Ok(current)
}

async fn shutdown_signal() {
    let keyboard = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    if let Ok(mut terminate) =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {
            _ = keyboard => {},
            _ = terminate.recv() => {},
        }
        return;
    }
    keyboard.await;
}

fn router(app: App, address: SocketAddrV4) -> Router {
    Router::new()
        .route("/", get(index))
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
            "/analytics.js",
            get(|| async {
                (
                    [("content-type", "text/javascript; charset=utf-8")],
                    include_str!("../frontend/analytics.js"),
                )
            }),
        )
        .route(
            "/trainer.js",
            get(|| async {
                (
                    [("content-type", "text/javascript; charset=utf-8")],
                    include_str!("../frontend/trainer.js"),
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
        .route("/api/v1/trainer/cases", get(trainer_cases))
        .route("/api/v1/trainer/cases/{case}/known", put(trainer_set_case_known))
        .route("/api/v1/trainer/cases/{case}/stats", get(trainer_stats))
        .route("/api/v1/trainer/cases/{case}/algorithms", post(trainer_add_algorithm))
        .route("/api/v1/trainer/cases/{case}/algorithms/{id}", delete(trainer_remove_algorithm))
        .route("/api/v1/trainer/start", post(trainer_start))
        .route("/api/v1/trainer/cancel", post(trainer_cancel))
        .route("/api/v1/sync/solves", post(sync_solves))
        .route("/api/v1/sync/trainer-algorithms", post(sync_trainer_algorithms))
        .route("/api/v1/sync/export", get(sync_export))
        .route("/api/v1/solves", get(recent_solves))
        .route("/api/v1/solves/history", get(history_solves))
        .route("/api/v1/stats", get(stats))
        .route("/api/v1/stats/pll", get(pll_case_stats))
        .route("/api/v1/stats/analysis", get(solve_analysis))
        .route("/api/v1/sessions", get(list_sessions).post(create_session))
        .route("/api/v1/sessions/{id}/select", post(select_session))
        .route("/api/v1/solves/{id}", get(solve_detail).put(save_solve))
        .route("/api/v1/solves/{id}/annotation", post(annotate_solve))
        .with_state(app)
        .layer(middleware::from_fn_with_state(address, wrid_request))
}

async fn index() -> impl IntoResponse {
    let html = include_str!("../frontend/index.html")
        .replace("{{WRID_VERSION}}", env!("CARGO_PKG_VERSION"));
    ([("cache-control", "no-store")], Html(html))
}

async fn wrid_request(
    State(address): State<SocketAddrV4>,
    request: Request,
    next: Next,
) -> Response {
    let allowed_host = request
        .headers()
        .get("host")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|host| {
            host == address.to_string()
                || (*address.ip() == Ipv4Addr::LOCALHOST
                    && host.eq_ignore_ascii_case(&format!("localhost:{}", address.port())))
        });
    let sync_path = matches!(request.uri().path(), "/api/v1/sync/solves" | "/api/v1/sync/trainer-algorithms");
    if !sync_path && !allowed_host {
        return api_error(
            StatusCode::FORBIDDEN,
            "Use the configured Wrid IP address and port",
        );
    }
    if !sync_path
        && !matches!(*request.method(), Method::GET | Method::HEAD)
        && request
            .headers()
            .get("x-kaim-client")
            .is_none_or(|value| value != "1")
    {
        return api_error(
            StatusCode::FORBIDDEN,
            "Open the Wrid interface to control this app",
        );
    }
    next.run(request).await
}

fn cube_event(cube: &Cube, mut view: cube::View) -> Result<Event, axum::Error> {
    #[derive(Serialize)]
    struct BrowserView {
        #[serde(flatten)]
        view: cube::View,
        inspection_remaining_ms: Option<f64>,
    }
    let remaining = cube.inspection_remaining_ms(&view);
    cube.refresh_trainer_clock(&mut view.trainer);
    Event::default().event("cube").json_data(BrowserView {
        view,
        inspection_remaining_ms: remaining,
    })
}

async fn events(State(app): State<App>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let mut snapshot = app.cube.view.subscribe();
    let mut telemetry = app.cube.telemetry.subscribe();
    let mut shutdown = app.shutdown.subscribe();
    let cube = app.cube;
    Sse::new(stream! {
        let initial = snapshot.borrow_and_update().clone();
        if let Ok(event) = cube_event(&cube, initial) { yield Ok(event); }
        loop {
            tokio::select! {
                _ = cube::wait_for_stop(&mut shutdown) => break,
                result = snapshot.changed() => {
                    if result.is_err() { break; }
                    let current = snapshot.borrow_and_update().clone();
                    if let Ok(event) = cube_event(&cube, current) { yield Ok(event); }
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
    if !cfg!(windows) {
        api_error(
            StatusCode::NOT_IMPLEMENTED,
            "Cube Bluetooth runs in the Windows app",
        )
    } else if app.cube.start() {
        StatusCode::ACCEPTED.into_response()
    } else {
        api_error(StatusCode::CONFLICT, "A cube connection is already active")
    }
}

async fn trainer_cases(State(app): State<App>) -> Response {
    let catalogue = async {
        let (algorithms, known) = tokio::try_join!(
            trainer_store::algorithms(&app.pool),
            trainer_store::known_cases(&app.pool),
        )?;
        let mut cases = trainer::cases(algorithms)?;
        for case in &mut cases {
            case.known = known.iter().any(|name| name == case.case_name);
        }
        Ok(cases)
    };
    match catalogue.await {
        Ok(cases) => Json(cases).into_response(),
        Err(error) => server_error(error),
    }
}

#[derive(Deserialize)]
struct KnownCaseInput {
    known: bool,
    #[serde(default)]
    import_if_missing: bool,
}

async fn trainer_set_case_known(
    State(app): State<App>,
    Path(case): Path<String>,
    Json(input): Json<KnownCaseInput>,
) -> Response {
    if !trainer::is_case(&case) {
        return api_error(StatusCode::NOT_FOUND, "Unknown PLL case");
    }
    match trainer_store::set_case_known(&app.pool, &case, input.known, input.import_if_missing).await {
        Ok(known) => Json(json!({ "known": known })).into_response(),
        Err(error) => server_error(error),
    }
}
async fn trainer_add_algorithm(
    State(app): State<App>,
    Path(case): Path<String>,
    Json(input): Json<trainer::NewAlgorithm>,
) -> Response {
    if !trainer::is_case(&case) {
        return api_error(StatusCode::NOT_FOUND, "Unknown PLL case");
    }
    let mut preview = match trainer::prepare_custom(&case, input) {
        Ok(preview) => preview,
        Err(error) => return api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    };
    match trainer_store::save_algorithm(&app.pool, &case, &preview.algorithm).await {
        Ok(algorithm) => {
            preview.algorithm = algorithm;
            (StatusCode::CREATED, Json(preview)).into_response()
        }
        Err(error) => server_error(error),
    }
}

async fn trainer_remove_algorithm(
    State(app): State<App>,
    Path((case, id)): Path<(String, Uuid)>,
) -> Response {
    match trainer_store::remove_algorithm(&app.pool, &case, id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "Saved algorithm not found"),
        Err(error) => server_error(error),
    }
}

async fn trainer_stats(State(app): State<App>, Path(case): Path<String>) -> Response {
    if !trainer::is_case(&case) {
        return api_error(StatusCode::NOT_FOUND, "Unknown PLL case");
    }
    match trainer_store::stats(&app.pool, &case).await {
        Ok(stats) => Json(stats).into_response(),
        Err(error) => server_error(error),
    }
}

async fn trainer_start(State(app): State<App>, Json(options): Json<trainer::Options>) -> Response {
    let custom = if options.mode != trainer::Mode::Random
        && let (Some(case), Some(id)) = (options.case_name.as_deref(), options.algorithm_id.as_deref())
        && Uuid::parse_str(id).is_ok()
    {
        match trainer_store::algorithm(&app.pool, case, id).await {
            Ok(algorithm) => algorithm,
            Err(error) => return server_error(error),
        }
    } else {
        None
    };
    let plan = match trainer::Plan::from_options(options, custom) {
        Ok(plan) => plan,
        Err(error) => return api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    };
    if app.cube.request(Command::NewTrainer(plan)) {
        StatusCode::ACCEPTED.into_response()
    } else {
        api_error(StatusCode::CONFLICT, "Connect the cube and finish or cancel any active attempt first")
    }
}

async fn trainer_cancel(State(app): State<App>) -> Response {
    if app.cube.request(Command::CancelTrainer) {
        StatusCode::ACCEPTED.into_response()
    } else {
        api_error(StatusCode::CONFLICT, "No active trainer attempt")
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

async fn new_scramble(
    State(app): State<App>,
    options: Option<Json<smart_timer::AttemptOptions>>,
) -> Response {
    let options = options.map(|Json(options)| options).unwrap_or_default();
    if options.splits.m_pair_ms > splits::MAX_M_PAIR_MS {
        return api_error(StatusCode::BAD_REQUEST, "M pairing must be 0–500 ms");
    }
    if app.cube.request(Command::NewScramble(options)) {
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
    let session_id = app.session_id.read().expect("session id lock").clone();
    match storage::recent_for_session(&app.pool, &session_id).await {
        Ok(solves) => Json(solves).into_response(),
        Err(error) => server_error(error),
    }
}

#[derive(Deserialize)]
struct HistoryQuery {
    session_id: Option<Uuid>,
    after: Option<Uuid>,
    #[serde(default)]
    fastest: bool,
    #[serde(default)]
    favorites_only: bool,
}

fn read_session_id(app: &App, selected: Option<Uuid>) -> String {
    selected.map_or_else(
        || app.session_id.read().expect("session id lock").clone(),
        |id| id.hyphenated().to_string(),
    )
}

async fn history_solves(State(app): State<App>, Query(query): Query<HistoryQuery>) -> Response {
    let session_id = read_session_id(&app, query.session_id);
    let after = query.after.map(|id| id.hyphenated().to_string());
    match storage::history_page(
        &app.pool,
        &session_id,
        query.fastest,
        query.favorites_only,
        after.as_deref(),
        50,
    )
    .await
    {
        Ok(page) => Json(page).into_response(),
        Err(error) => server_error(error),
    }
}

async fn stats(State(app): State<App>) -> Response {
    let session_id = app.session_id.read().expect("session id lock").clone();
    match storage::stats_for_session(&app.pool, &session_id).await {
        Ok(stats) => Json(stats).into_response(),
        Err(error) => server_error(error),
    }
}

async fn pll_case_stats(State(app): State<App>) -> Response {
    match storage::pll_case_stats(&app.pool).await {
        Ok(stats) => Json(stats).into_response(),
        Err(error) => server_error(error),
    }
}

async fn solve_analysis(State(app): State<App>, Query(options): Query<analytics::Options>) -> Response {
    let session = (!options.all_sessions).then(|| read_session_id(&app, options.session_id));
    match storage::solve_analysis(&app.pool, session.as_deref(), options).await {
        Ok(summary) => Json(summary).into_response(),
        Err(error) => server_error(error),
    }
}

#[derive(Debug, Deserialize)]
struct NewSession {
    name: String,
}

async fn list_sessions(State(app): State<App>) -> Response {
    match storage::sessions(&app.pool).await {
        Ok(sessions) => Json(sessions).into_response(),
        Err(error) => server_error(error),
    }
}

async fn create_session(State(app): State<App>, Json(input): Json<NewSession>) -> Response {
    match storage::create_session(&app.pool, &input.name).await {
        Ok(session) => (StatusCode::CREATED, Json(session)).into_response(),
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

async fn select_session(State(app): State<App>, Path(id): Path<Uuid>) -> Response {
    let id = id.hyphenated().to_string();
    let exists = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM sessions WHERE id = ?")
        .bind(&id)
        .fetch_one(&app.pool)
        .await;
    match exists {
        Ok(1) => {
            *app.session_id.write().expect("session id lock") = id;
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(_) => api_error(StatusCode::NOT_FOUND, "Session not found"),
        Err(error) => server_error(error.into()),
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
    let session_id = app.session_id.read().expect("session id lock").clone();
    match storage::save_idempotent_for_session(&app.pool, &solve, &session_id).await {
        Ok(storage::SaveOutcome::Inserted | storage::SaveOutcome::AlreadyPresent) => {
            Json(solve).into_response()
        }
        Ok(storage::SaveOutcome::Conflict) => {
            api_error(StatusCode::CONFLICT, "That solve ID is already in use")
        }
        Err(error) => server_error(error),
    }
}

#[derive(Serialize)]
struct SolveDetail {
    #[serde(flatten)]
    solve: storage::SyncSolve,
    pll_case: Option<String>,
    pll: Option<storage::PllResult>,
    oll: Option<storage::OllResult>,
    move_count: Option<i64>,
    stage_move_counts: Option<[i64; 7]>,
}

#[derive(Deserialize)]
struct AnnotationInput {
    is_favorite: Option<bool>,
    comment: Option<String>,
}

async fn annotate_solve(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Json(input): Json<AnnotationInput>,
) -> Response {
    let comment = input.comment.as_deref().map(str::trim);
    if (input.is_favorite.is_none() && comment.is_none())
        || comment.is_some_and(|text| text.len() > 4000)
    {
        return api_error(
            StatusCode::BAD_REQUEST,
            "Provide a favorite status or a comment of up to 4,000 bytes.",
        );
    }
    match storage::annotate_solve(&app.pool, &id.to_string(), input.is_favorite, comment).await {
        Ok(Some(annotation)) => Json(annotation).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "Solve not found"),
        Err(error) => server_error(error),
    }
}

#[derive(Deserialize)]
struct SolveDetailQuery {
    session_id: Option<Uuid>,
}

async fn solve_detail(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Query(query): Query<SolveDetailQuery>,
) -> Response {
    let session_id = read_session_id(&app, query.session_id);
    match storage::solve_detail(&app.pool, &session_id, &id.hyphenated().to_string()).await {
        Ok(Some(solve)) => match tokio::try_join!(
            storage::solve_pll_result(&app.pool, &solve.id),
            storage::solve_oll_result(&app.pool, &solve.id),
        ) {
            Ok((pll, oll)) => {
                let counts = splits::turn_counts(
                    solve.moves.iter().map(|turn| turn.notation.as_deref()),
                    solve.splits.as_ref(),
                );
                Json(SolveDetail {
                    pll_case: pll.as_ref().map(|record| record.case_name.clone()),
                    pll,
                    oll,
                    move_count: counts.as_ref().map(|counts| counts.total),
                    stage_move_counts: counts.and_then(|counts| counts.stages),
                    solve,
                })
                .into_response()
            }
            Err(error) => server_error(error),
        },
        Ok(None) => api_error(StatusCode::NOT_FOUND, "Solve not found"),
        Err(error) => server_error(error),
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct SyncRequest {
    solves: Vec<storage::SyncSolve>,
}

#[derive(Debug, Serialize)]
struct SyncResponse {
    inserted: usize,
    already_present: usize,
    conflicts: Vec<String>,
    annotations_supported: bool,
}

fn sync_authorized(headers: &HeaderMap) -> Result<(), Response> {
    let expected = match std::env::var("WRID_SYNC_TOKEN") {
        Ok(token) if !token.is_empty() => token,
        _ => {
            return Err(api_error(
                StatusCode::NOT_IMPLEMENTED,
                "Synchronization is not configured",
            ));
        }
    };
    let authorization = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok());
    let expected_header = format!("Bearer {expected}");
    if authorization != Some(expected_header.as_str()) {
        return Err(api_error(StatusCode::UNAUTHORIZED, "Invalid synchronization token"));
    }
    Ok(())
}

async fn sync_trainer_algorithms(
    State(app): State<App>,
    headers: HeaderMap,
    Json(payload): Json<trainer_store::TrainerChanges>,
) -> Response {
    if let Err(error) = sync_authorized(&headers) {
        return error;
    }
    if payload.algorithms.len() > trainer_store::ALGORITHM_BATCH as usize {
        return api_error(StatusCode::BAD_REQUEST, "Too many algorithm changes in this batch");
    }
    if let Err(error) = payload.validate() {
        return api_error(StatusCode::BAD_REQUEST, &error.to_string());
    }
    if let Err(error) = trainer_store::merge_library(&app.pool, payload).await {
        return server_error(error);
    }
    match trainer_store::library_changes(&app.pool, false).await {
        Ok(library) => Json(library).into_response(),
        Err(error) => server_error(error),
    }
}

async fn sync_solves(
    State(app): State<App>,
    headers: HeaderMap,
    Json(payload): Json<SyncRequest>,
) -> Response {
    if let Err(error) = sync_authorized(&headers) {
        return error;
    }
    let mut inserted = 0;
    let mut already_present = 0;
    let mut conflicts = Vec::new();
    for solve in payload.solves {
        if !solve.valid() {
            conflicts.push(solve.id);
            continue;
        }
        match storage::sync_solve(&app.pool, &solve).await {
            Ok(storage::SyncOutcome::Inserted) => inserted += 1,
            Ok(storage::SyncOutcome::AlreadyPresent) => already_present += 1,
            Ok(storage::SyncOutcome::Conflict) => conflicts.push(solve.id),
            Err(error) => return server_error(error),
        }
    }
    Json(SyncResponse {
        inserted,
        already_present,
        conflicts,
        annotations_supported: true,
    })
    .into_response()
}

async fn sync_export(State(app): State<App>) -> Response {
    match storage::pending_sync(&app.pool, 10_000).await {
        Ok(solves) => (
            [
                ("content-type", "application/json; charset=utf-8"),
                (
                    "content-disposition",
                    "attachment; filename=wrid-pending-solves.json",
                ),
            ],
            Json(SyncRequest { solves }),
        )
            .into_response(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn home_page_shows_running_version() {
        let response = index().await.into_response();
        assert_eq!(response.headers()["cache-control"], "no-store");
        let body = axum::body::to_bytes(response.into_body(), 32 * 1024)
            .await
            .unwrap();
        let html = std::str::from_utf8(&body).unwrap();
        assert!(html.contains(&format!(
            "<span class=\"app-version\">v{}</span>",
            env!("CARGO_PKG_VERSION")
        )));
        assert!(!html.contains("{{WRID_VERSION}}"));
    }
}
