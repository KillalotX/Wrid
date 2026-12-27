use std::{
    collections::{HashMap, HashSet},
    env, fs,
    time::Duration,
};

use anyhow::{Context, Result};
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::{
    storage::{self, SyncSolve},
    trainer_store::{self, TrainerChanges},
};

#[derive(Clone)]
struct Config {
    url: String,
    token: String,
}

#[derive(Debug, Serialize)]
struct RequestBody<'a> {
    solves: &'a [SyncSolve],
}

#[derive(Debug, Deserialize)]
struct ResponseBody {
    inserted: usize,
    already_present: usize,
    conflicts: Vec<String>,
    #[serde(default)]
    annotations_supported: bool,
}

impl ResponseBody {
    fn validate(&self, ids: &[String]) -> Result<()> {
        let conflicts = self.conflicts.iter().collect::<HashSet<_>>();
        let acknowledgments = self.inserted.checked_add(self.already_present);
        anyhow::ensure!(
            conflicts.len() == self.conflicts.len()
                && conflicts.iter().all(|id| ids.contains(id))
                && acknowledgments.and_then(|count| count.checked_add(conflicts.len()))
                    == Some(ids.len()),
            "synchronization response did not account for every solve in the batch"
        );
        Ok(())
    }
}

pub fn start(pool: SqlitePool) {
    tokio::spawn(async move {
        if let Err(error) = run(pool).await {
            tracing::error!(%error, "solve synchronization stopped");
        }
    });
}

async fn run(pool: SqlitePool) -> Result<()> {
    let Some(config) = Config::load() else {
        tracing::info!("solve synchronization disabled; set WRID_SYNC_URL and WRID_SYNC_TOKEN");
        return Ok(());
    };
    let client = Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .context("creating synchronization HTTP client")?;
    let trainer_url = trainer_sync_url(&config.url);
    let mut interval = tokio::time::interval(Duration::from_secs(15));
    loop {
        interval.tick().await;
        let algorithms = async {
            if let Some(url) = &trainer_url {
                sync_trainer(&pool, &client, url, &config.token).await
            } else {
                Ok(())
            }
        };
        let (solves, algorithms) = tokio::join!(sync_once(&pool, &client, &config), algorithms);
        if let Err(error) = solves {
            tracing::warn!(%error, "solve synchronization attempt failed; will retry");
        }
        if let Err(error) = algorithms {
            tracing::warn!(%error, "trainer library synchronization failed; will retry");
        }
    }
}

fn trainer_sync_url(solve_url: &str) -> Option<Url> {
    let mut url = Url::parse(solve_url).ok()?;
    let path = url.path().strip_suffix("/sync/solves")?;
    url.set_path(&format!("{path}/sync/trainer-algorithms"));
    Some(url)
}

async fn sync_trainer(pool: &SqlitePool, client: &Client, url: &Url, token: &str) -> Result<()> {
    let batch = trainer_store::library_changes(pool, true).await?;
    let response = client
        .post(url.clone())
        .bearer_auth(token)
        .json(&batch)
        .send()
        .await
        .map_err(reqwest::Error::without_url)
        .context("contacting trainer synchronization server")?;
    let status = response.status();
    if matches!(
        status,
        StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED
    ) {
        return Ok(());
    }
    anyhow::ensure!(
        status.is_success(),
        "trainer synchronization server returned {status}"
    );
    let library: TrainerChanges = response
        .json()
        .await
        .map_err(reqwest::Error::without_url)
        .context("decoding trainer synchronization response")?;
    library.validate()?;
    trainer_store::merge_library(pool, library).await
}

async fn sync_once(pool: &SqlitePool, client: &Client, config: &Config) -> Result<()> {
    let solves = storage::pending_sync(pool, 25).await?;
    if solves.is_empty() {
        return Ok(());
    }
    let ids = solves
        .iter()
        .map(|solve| solve.id.clone())
        .collect::<Vec<_>>();
    let result = match upload_batch(client, config, &solves, &ids).await {
        Ok(result) => result,
        Err(error) => {
            let message = format!("{error:#}");
            for solve in &solves {
                storage::mark_sync_failure(pool, solve, &message).await?;
            }
            return Err(error);
        }
    };
    tracing::info!(
        inserted = result.inserted,
        already_present = result.already_present,
        conflicts = result.conflicts.len(),
        "solve synchronization completed"
    );
    for solve in &solves {
        if result.conflicts.contains(&solve.id) {
            storage::mark_sync_conflict(pool, solve, "server reported a solve conflict").await?;
        } else if solve.annotation_updated_at.is_some() && !result.annotations_supported {
            storage::mark_sync_failure(
                pool,
                solve,
                "Update the NAS server to synchronize favorites and comments",
            )
            .await?;
        } else {
            storage::mark_sync_success(pool, solve).await?;
        }
    }
    Ok(())
}

async fn upload_batch(
    client: &Client,
    config: &Config,
    solves: &[SyncSolve],
    ids: &[String],
) -> Result<ResponseBody> {
    let response = client
        .post(&config.url)
        .bearer_auth(&config.token)
        .json(&RequestBody { solves })
        .send()
        .await
        .map_err(reqwest::Error::without_url)
        .context("sending solves to synchronization server")?;
    let status = response.status();
    anyhow::ensure!(
        status.is_success(),
        "synchronization server returned {status}"
    );
    let result: ResponseBody = response
        .json()
        .await
        .map_err(reqwest::Error::without_url)
        .context("decoding synchronization response")?;
    result.validate(ids)?;
    Ok(result)
}

impl Config {
    fn load() -> Option<Self> {
        let file = load_file(".env.local");
        let url = env::var("WRID_SYNC_URL")
            .ok()
            .filter(|value| !value.is_empty())
            .or_else(|| {
                file.get("WRID_SYNC_URL")
                    .filter(|value| !value.is_empty())
                    .cloned()
            })?;
        let token = env::var("WRID_SYNC_TOKEN")
            .ok()
            .filter(|value| !value.is_empty())
            .or_else(|| {
                file.get("WRID_SYNC_TOKEN")
                    .filter(|value| !value.is_empty())
                    .cloned()
            })?;
        Some(Self { url, token })
    }
}

fn load_file(path: &str) -> HashMap<String, String> {
    let Ok(contents) = fs::read_to_string(path) else {
        return HashMap::new();
    };
    contents
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (key, value) = line.split_once('=')?;
            let value = value.trim().trim_matches(['"', '\'']);
            Some((key.trim().to_owned(), value.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, extract::State, routing::post};
    use serde_json::json;
    use sqlx::sqlite::SqlitePoolOptions;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use tokio::net::TcpListener;
    use uuid::Uuid;

    #[test]
    fn trainer_sync_uses_the_same_nas_and_api_prefix() {
        let url = trainer_sync_url("http://nas:13000/custom/api/v1/sync/solves").unwrap();
        assert_eq!(
            url.as_str(),
            "http://nas:13000/custom/api/v1/sync/trainer-algorithms"
        );
    }

    #[tokio::test]
    async fn trainer_library_syncs_between_clients_and_replays_cannot_restore_a_removal()
    -> Result<()> {
        use crate::trainer::{NewAlgorithm, prepare_custom};

        async fn database() -> Result<SqlitePool> {
            let pool = SqlitePoolOptions::new()
                .max_connections(1)
                .connect("sqlite::memory:")
                .await?;
            sqlx::migrate!().run(&pool).await?;
            Ok(pool)
        }

        let first = database().await?;
        let second = database().await?;
        let nas = database().await?;
        let router = Router::new()
            .route(
                "/api/v1/sync/trainer-algorithms",
                post(
                    |State(nas): State<SqlitePool>,
                     headers: axum::http::HeaderMap,
                     Json(changes): Json<TrainerChanges>| async move {
                        assert_eq!(headers["authorization"], "Bearer trainer-test");
                        changes.validate().unwrap();
                        trainer_store::merge_library(&nas, changes).await.unwrap();
                        Json(trainer_store::library_changes(&nas, false).await.unwrap())
                    },
                ),
            )
            .with_state(nas.clone());
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let url = Url::parse(&format!(
            "http://{}/api/v1/sync/trainer-algorithms",
            listener.local_addr()?
        ))?;
        let server = tokio::spawn(async move { axum::serve(listener, router).await });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()?;
        let case = "T-perm";
        let algorithm = prepare_custom(
            case,
            NewAlgorithm {
                name: "Library test".into(),
                notation: "y (R U R' U') R' F R2 U' R' U' R U R' F' y'".into(),
            },
        )?
        .algorithm;
        let local = trainer_store::save_algorithm(&first, case, &algorithm).await?;
        assert!(trainer_store::set_case_known(&first, case, true, true).await?);
        let stale_addition = trainer_store::library_changes(&first, true).await?;
        sync_trainer(&first, &client, &url, "trainer-test").await?;
        assert!(
            trainer_store::library_changes(&first, true)
                .await?
                .algorithms
                .is_empty()
        );
        sync_trainer(&second, &client, &url, "trainer-test").await?;
        let copies = trainer_store::algorithms(&second).await?;
        assert_eq!(copies.len(), 1);
        assert_eq!(copies[0].algorithm.notation, local.notation);
        assert_eq!(trainer_store::known_cases(&second).await?, [case]);
        assert_eq!(trainer_store::known_cases(&nas).await?, [case]);

        let id = Uuid::parse_str(&local.id)?;
        assert!(!trainer_store::set_case_known(&first, case, false, false).await?);
        assert!(trainer_store::remove_algorithm(&first, case, id).await?);
        assert!(trainer_store::algorithms(&first).await?.is_empty());
        assert_eq!(trainer_store::algorithms(&nas).await?.len(), 1);
        sync_trainer(&first, &client, &url, "trainer-test").await?;
        trainer_store::merge_library(&nas, stale_addition).await?;
        assert!(trainer_store::algorithms(&nas).await?.is_empty());
        sync_trainer(&second, &client, &url, "trainer-test").await?;
        assert!(trainer_store::algorithms(&second).await?.is_empty());
        assert!(trainer_store::known_cases(&second).await?.is_empty());
        assert!(!trainer_store::set_case_known(&second, case, true, true).await?);

        let restored = trainer_store::save_algorithm(&first, case, &algorithm).await?;
        assert_eq!(restored.id, local.id);
        sync_trainer(&first, &client, &url, "trainer-test").await?;
        sync_trainer(&second, &client, &url, "trainer-test").await?;
        assert_eq!(trainer_store::algorithms(&nas).await?.len(), 1);
        assert_eq!(
            trainer_store::algorithms(&second).await?[0].algorithm.id,
            copies[0].algorithm.id
        );
        server.abort();
        Ok(())
    }

    #[test]
    fn acknowledgment_must_account_for_batch_members_exactly_once() {
        let ids = vec!["first".into(), "second".into()];
        let mut response = ResponseBody {
            annotations_supported: false,
            inserted: 0,
            already_present: 1,
            conflicts: vec!["first".into()],
        };
        assert!(response.validate(&ids).is_ok());
        response.conflicts = vec!["unrelated".into()];
        assert!(response.validate(&ids).is_err());
        response.conflicts = vec!["first".into(), "first".into()];
        response.already_present = 0;
        assert!(response.validate(&ids).is_err());
        response.conflicts.clear();
        response.already_present = 3;
        assert!(response.validate(&ids).is_err());
    }

    #[tokio::test]
    async fn queued_solve_survives_offline_restart_and_incomplete_acknowledgment() -> Result<()> {
        const SYNC_PATH: &str = "/api/v1/sync/solves";
        let path = env::temp_dir().join(format!("wrid-sync-test-{}.sqlite3", Uuid::new_v4()));
        let remote = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await?;
        sqlx::migrate!().run(&remote).await?;
        let upgraded = Arc::new(AtomicBool::new(false));
        let router = Router::new()
            .route(
                SYNC_PATH,
                post(|State((remote, upgraded)): State<(SqlitePool, Arc<AtomicBool>)>, Json(mut body): Json<crate::SyncRequest>| async move {
                    assert_eq!(body.solves.len(), 1);
                    let annotations_supported = upgraded.load(Ordering::Relaxed);
                    if !annotations_supported {
                        body.solves[0].annotation_updated_at = None;
                        body.solves[0].is_favorite = false;
                        body.solves[0].comment = None;
                    }
                    let already_present = match storage::sync_solve(&remote, &body.solves[0]).await.unwrap() {
                        // The first reply omits the insert acknowledgment, forcing a replay.
                        storage::SyncOutcome::Inserted => 0,
                        storage::SyncOutcome::AlreadyPresent => 1,
                        storage::SyncOutcome::Conflict => panic!("solve changed between retries"),
                    };
                    let mut acknowledgment = json!({"inserted": 0, "already_present": already_present, "conflicts": []});
                    if annotations_supported {
                        acknowledgment["annotations_supported"] = true.into();
                    }
                    Json(acknowledgment)
                }),
            )
            .with_state((remote.clone(), upgraded.clone()));
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        let server = tokio::spawn(async move { axum::serve(listener, router).await });
        let result = async {
            let solve = storage::Solve {
                id: Uuid::new_v4().to_string(),
                created_at: "2026-12-25T13:00:00.001Z".into(),
                duration_ns: 12_345_000_000,
            };
            let client = Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(2))
                .build()?;
            let mut config = Config {
                url: format!("http://127.0.0.1:0{SYNC_PATH}"),
                token: "test-token".into(),
            };
            let local = storage::open(&path).await?;
            assert!(storage::save(&local, &solve).await?);
            assert!(sync_once(&local, &client, &config).await.is_err());
            let queued = storage::pending_sync(&local, 25).await?;
            assert_eq!(queued.len(), 1);
            assert_eq!(queued[0].id, solve.id);
            local.close().await;

            let local = storage::open(&path).await?;
            config.url = format!("http://{address}{SYNC_PATH}");
            assert!(sync_once(&local, &client, &config).await.is_err());
            let queued = storage::pending_sync(&local, 25).await?;
            assert_eq!(queued.len(), 1);
            assert_eq!(queued[0].id, solve.id);
            let (attempts, error): (i64, String) = sqlx::query_as(
                "SELECT attempts, last_error FROM solve_sync_queue WHERE solve_id = ?",
            )
            .bind(&solve.id)
            .fetch_one(&local)
            .await?;
            assert_eq!(attempts, 2);
            assert!(error.contains("did not account for every solve"));

            sync_once(&local, &client, &config).await?;
            assert!(storage::pending_sync(&local, 25).await?.is_empty());
            assert_eq!(storage::recent(&local).await?[0].solve, solve);
            let uploaded = storage::recent(&remote).await?;
            assert_eq!(uploaded.len(), 1);
            assert_eq!(uploaded[0].solve, solve);

            storage::annotate_solve(&local, &solve.id, Some(true), Some("Keep this")).await?;
            sync_once(&local, &client, &config).await?;
            assert_eq!(storage::pending_sync(&local, 25).await?.len(), 1);
            assert!(!storage::recent(&remote).await?[0].is_favorite);
            upgraded.store(true, Ordering::Relaxed);
            sync_once(&local, &client, &config).await?;
            assert!(storage::pending_sync(&local, 25).await?.is_empty());
            let annotated = storage::solve_detail(&remote, storage::MAIN_SESSION, &solve.id)
                .await?
                .unwrap();
            assert!(annotated.is_favorite);
            assert_eq!(annotated.comment.as_deref(), Some("Keep this"));
            local.close().await;
            Result::<()>::Ok(())
        }
        .await;
        server.abort();
        let _ = server.await;
        let _ = fs::remove_file(path);
        result
    }
}
