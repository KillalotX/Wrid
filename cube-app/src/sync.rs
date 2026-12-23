use std::{collections::HashMap, env, fs, time::Duration};

use anyhow::{Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::storage::{self, SyncSolve};

#[derive(Clone)]
struct Config {
    url: String,
    token: String,
}

#[derive(Debug, Serialize)]
struct RequestBody {
    solves: Vec<SyncSolve>,
}

#[derive(Debug, Deserialize)]
struct ResponseBody {
    inserted: usize,
    already_present: usize,
    conflicts: Vec<String>,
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
    let mut interval = tokio::time::interval(Duration::from_secs(15));
    loop {
        interval.tick().await;
        if let Err(error) = sync_once(&pool, &client, &config).await {
            tracing::warn!(%error, "solve synchronization attempt failed; will retry");
        }
    }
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
    let response = client
        .post(&config.url)
        .bearer_auth(&config.token)
        .json(&RequestBody { solves })
        .send()
        .await
        .context("sending solves to synchronization server")?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        let error = format!("server returned {status}: {body}");
        for id in ids {
            storage::mark_sync_failure(pool, &id, &error).await?;
        }
        anyhow::bail!(error);
    }
    let result: ResponseBody = response
        .json()
        .await
        .context("decoding synchronization response")?;
    let conflicts = result
        .conflicts
        .into_iter()
        .collect::<std::collections::HashSet<_>>();
    tracing::info!(
        inserted = result.inserted,
        already_present = result.already_present,
        conflicts = conflicts.len(),
        "solve synchronization completed"
    );
    for id in ids {
        if conflicts.contains(&id) {
            storage::mark_sync_conflict(pool, &id, "server reported a solve conflict").await?;
        } else {
            storage::mark_sync_success(pool, &id).await?;
        }
    }
    Ok(())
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
