use std::{path::Path, time::Duration};

use anyhow::{Context, Result};
use chrono::{SecondsFormat, Utc};
use futures_util::TryStreamExt;
use serde::{Deserialize, Serialize};
use sqlx::{
    Row, SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};
use uuid::Uuid;

use crate::{
    analytics,
    facelets::Facelets,
    protocol::{self, Reading},
    smart_timer::Completed,
    splits::{self, SplitReport},
};

pub const MAIN_SESSION: &str = "00000000-0000-4000-8000-000000000001";
const CUBE: &str = "00000000-0000-4000-8000-000000000002";

pub fn utc_now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Nanos, true)
}

pub async fn open(path: &Path) -> Result<SqlitePool> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await
        .with_context(|| format!("opening {}", path.display()))?;
    sqlx::migrate!().run(&pool).await?;
    backfill_last_layer_results(&pool).await?;
    backfill_move_counts(&pool).await?;
    Ok(pool)
}

#[derive(Debug, Deserialize, Serialize, sqlx::FromRow, PartialEq)]
pub struct Solve {
    pub id: String,
    pub created_at: String,
    pub duration_ns: i64,
}

impl Solve {
    pub fn valid(&self, path_id: Uuid) -> bool {
        self.id == path_id.hyphenated().to_string()
            && (1..=9_007_199_254_740_991).contains(&self.duration_ns)
            && chrono::DateTime::parse_from_rfc3339(&self.created_at).is_ok_and(|time| {
                time.with_timezone(&Utc)
                    .to_rfc3339_opts(SecondsFormat::Millis, true)
                    == self.created_at
            })
    }
}

pub async fn save(pool: &SqlitePool, solve: &Solve) -> Result<bool> {
    Ok(matches!(
        save_idempotent(pool, solve).await?,
        SaveOutcome::Inserted | SaveOutcome::AlreadyPresent
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveOutcome {
    Inserted,
    AlreadyPresent,
    Conflict,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SyncMove {
    pub notation: Option<String>,
    pub move_counter: Option<i64>,
    pub cube_interval_ms: Option<i64>,
    pub cube_time_ns: Option<i64>,
    pub host_monotonic_ns: Option<i64>,
    pub received_at: Option<String>,
    pub recovered: Option<bool>,
    pub facelets_after: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SyncSolve {
    pub id: String,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub session_name: Option<String>,
    pub created_at: String,
    pub duration_ns: i64,
    #[serde(default)]
    pub inspection_ns: Option<i64>,
    #[serde(default)]
    pub scramble: Option<String>,
    #[serde(default = "default_penalty")]
    pub penalty: String,
    #[serde(default = "default_timing_source")]
    pub timing_source: String,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub is_favorite: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotation_updated_at: Option<String>,
    #[serde(default)]
    pub initial_facelets: Option<String>,
    #[serde(default)]
    pub final_facelets: Option<String>,
    #[serde(default)]
    pub telemetry_complete: Option<bool>,
    #[serde(default)]
    pub missing_move_count: Option<i64>,
    #[serde(default)]
    pub protocol_version: Option<String>,
    #[serde(default)]
    pub moves: Vec<SyncMove>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub splits: Option<SplitReport>,
}

fn default_penalty() -> String {
    "none".into()
}

fn default_timing_source() -> String {
    "manual".into()
}

impl SyncSolve {
    pub fn valid(&self) -> bool {
        Uuid::parse_str(&self.id).is_ok()
            && (1..=9_007_199_254_740_991).contains(&self.duration_ns)
            && chrono::DateTime::parse_from_rfc3339(&self.created_at).is_ok_and(|time| {
                time.with_timezone(&Utc)
                    .to_rfc3339_opts(SecondsFormat::Millis, true)
                    == self.created_at
            })
            && matches!(self.timing_source.as_str(), "manual" | "smart_cube")
            && matches!(self.penalty.as_str(), "none" | "+2" | "dnf")
            && self.annotation_updated_at.as_ref().is_none_or(|stamp| {
                self.comment.as_ref().is_none_or(|comment| comment.len() <= 4000)
                    && chrono::DateTime::parse_from_rfc3339(stamp).is_ok_and(|time| {
                        time.with_timezone(&Utc).to_rfc3339_opts(SecondsFormat::Nanos, true) == *stamp
                    })
            })
            && self
                .initial_facelets
                .as_ref()
                .is_none_or(|value| value.len() == 54)
            && self
                .final_facelets
                .as_ref()
                .is_none_or(|value| value.len() == 54)
            && self.splits.as_ref().is_none_or(|report| {
                self.timing_source == "smart_cube"
                    && report.valid(self.duration_ns, self.moves.len())
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncOutcome {
    Inserted,
    AlreadyPresent,
    Conflict,
}

pub async fn sync_solve(pool: &SqlitePool, solve: &SyncSolve) -> Result<SyncOutcome> {
    let mut tx = pool.begin().await?;
    let session_id = solve.session_id.as_deref().unwrap_or(MAIN_SESSION);
    let session_name = solve.session_name.as_deref().unwrap_or("Imported session");
    let now = utc_now();
    sqlx::query(
        "INSERT OR IGNORE INTO sessions (id, name, created_at, updated_at) VALUES (?, ?, ?, ?)",
    )
    .bind(session_id)
    .bind(session_name)
    .bind(&now)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    let result = sqlx::query(
        "INSERT INTO solves (id, session_id, created_at, duration_ns, inspection_ns, scramble, penalty, timing_source, comment, is_favorite, annotation_updated_at, updated_at, initial_facelets, final_facelets, telemetry_complete, missing_move_count, protocol_version) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(id) DO NOTHING",
    )
    .bind(&solve.id)
    .bind(session_id)
    .bind(&solve.created_at)
    .bind(solve.duration_ns)
    .bind(solve.inspection_ns)
    .bind(&solve.scramble)
    .bind(&solve.penalty)
    .bind(&solve.timing_source)
    .bind(&solve.comment)
    .bind(solve.is_favorite)
    .bind(&solve.annotation_updated_at)
    .bind(utc_now())
    .bind(&solve.initial_facelets)
    .bind(&solve.final_facelets)
    .bind(solve.telemetry_complete.map(|value| if value { 1 } else { 0 }))
    .bind(solve.missing_move_count)
    .bind(&solve.protocol_version)
    .execute(&mut *tx)
    .await?;

    if result.rows_affected() == 1 {
        for (index, turn) in solve.moves.iter().enumerate() {
            sqlx::query(
                "INSERT INTO solve_moves (solve_id, move_index, notation, move_counter, cube_interval_ms, cube_time_ns, host_monotonic_ns, received_at, recovered, facelets_after) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&solve.id)
            .bind(index as i64)
            .bind(&turn.notation)
            .bind(turn.move_counter)
            .bind(turn.cube_interval_ms)
            .bind(turn.cube_time_ns)
            .bind(turn.host_monotonic_ns)
            .bind(&turn.received_at)
            .bind(turn.recovered.map(|value| if value { 1 } else { 0 }))
            .bind(&turn.facelets_after)
            .execute(&mut *tx)
            .await?;
        }
        if let Some(report) = &solve.splits {
            store_splits(&mut tx, &solve.id, report).await?;
        }
        record_move_counts(
            &mut tx,
            &solve.id,
            solve.moves.iter().map(|turn| turn.notation.as_deref()),
            solve.splits.as_ref(),
        ).await?;
        tx.commit().await?;
        return Ok(SyncOutcome::Inserted);
    }

    let existing = sqlx::query_as::<_, (String, i64, Option<String>, String, Option<String>, Option<String>)>(
        "SELECT created_at, duration_ns, scramble, timing_source, initial_facelets, final_facelets FROM solves WHERE id = ?",
    )
    .bind(&solve.id)
    .fetch_optional(&mut *tx)
    .await?;
    let outcome = match existing {
        Some((created_at, duration_ns, scramble, timing_source, initial, final_facelets))
            if created_at == solve.created_at
                && duration_ns == solve.duration_ns
                && scramble == solve.scramble
                && timing_source == solve.timing_source
                && initial == solve.initial_facelets
                && final_facelets == solve.final_facelets =>
        {
            if let Some(stamp) = &solve.annotation_updated_at {
                sqlx::query(
                    "UPDATE solves SET is_favorite = ?, comment = ?, annotation_updated_at = ?, updated_at = ?
                     WHERE id = ? AND deleted_at IS NULL
                       AND (annotation_updated_at IS NULL OR annotation_updated_at < ?)",
                )
                .bind(solve.is_favorite)
                .bind(&solve.comment)
                .bind(stamp)
                .bind(&now)
                .bind(&solve.id)
                .bind(stamp)
                .execute(&mut *tx)
                .await?;
            }
            SyncOutcome::AlreadyPresent
        }
        _ => SyncOutcome::Conflict,
    };
    tx.commit().await?;
    Ok(outcome)
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct SolveAnnotation {
    pub id: String,
    pub is_favorite: bool,
    pub comment: Option<String>,
}

pub async fn annotate_solve(
    pool: &SqlitePool,
    id: &str,
    favorite: Option<bool>,
    comment: Option<&str>,
) -> Result<Option<SolveAnnotation>> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let now = utc_now();
    let annotation = sqlx::query_as(
        "UPDATE solves SET is_favorite = COALESCE(?, is_favorite),
                comment = CASE WHEN ? IS NULL THEN comment ELSE NULLIF(?, '') END,
                annotation_updated_at = ?, updated_at = ?
         WHERE id = ? AND deleted_at IS NULL
         RETURNING id, is_favorite, comment",
    )
    .bind(favorite)
    .bind(comment)
    .bind(comment)
    .bind(&now)
    .bind(&now)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if annotation.is_some() {
        sqlx::query(
            "INSERT INTO solve_sync_queue (solve_id) VALUES (?)
             ON CONFLICT(solve_id) DO UPDATE SET status = 'pending', attempts = 0,
                 last_attempt_at = NULL, synced_at = NULL, last_error = NULL",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(annotation)
}

pub async fn save_idempotent(pool: &SqlitePool, solve: &Solve) -> Result<SaveOutcome> {
    save_idempotent_for_session(pool, solve, MAIN_SESSION).await
}

pub async fn save_idempotent_for_session(
    pool: &SqlitePool,
    solve: &Solve,
    session_id: &str,
) -> Result<SaveOutcome> {
    let mut tx = pool.begin().await?;
    let result = sqlx::query(
        "INSERT INTO solves (id, session_id, created_at, duration_ns, timing_source, updated_at) \
                 VALUES (?, ?, ?, ?, 'manual', ?) ON CONFLICT(id) DO NOTHING",
    )
    .bind(&solve.id)
    .bind(session_id)
    .bind(&solve.created_at)
    .bind(solve.duration_ns)
    .bind(utc_now())
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() == 1 {
        sqlx::query("INSERT OR IGNORE INTO solve_sync_queue (solve_id) VALUES (?)")
            .bind(&solve.id)
            .execute(&mut *tx)
            .await?;
    }
    let stored = sqlx::query_as::<_, Solve>(
        "SELECT id, created_at, duration_ns FROM solves \
        WHERE id = ? AND session_id = ? AND timing_source = 'manual' AND deleted_at IS NULL",
    )
    .bind(&solve.id)
    .bind(session_id)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(if result.rows_affected() == 1 {
        SaveOutcome::Inserted
    } else {
        match stored {
            Some(existing) if existing == *solve => SaveOutcome::AlreadyPresent,
            Some(_) => SaveOutcome::Conflict,
            None => SaveOutcome::Conflict,
        }
    })
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct SavedSolve {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub solve: Solve,
    pub timing_source: String,
    pub move_count: i64,
    pub session_number: i64,
    pub penalty: String,
    pub is_favorite: bool,
    #[sqlx(skip)]
    pub badges: Vec<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct AverageStats {
    pub current_ns: Option<i64>,
    pub best_ns: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct SolveStats {
    pub current_single_ns: Option<i64>,
    pub best_single_ns: Option<i64>,
    pub ao5: AverageStats,
    pub ao12: AverageStats,
    pub ao50: AverageStats,
    pub ao100: AverageStats,
    pub current_tps: Option<f64>,
    pub best_tps: Option<f64>,
    pub current_move_count: Option<i64>,
    pub best_move_count: Option<i64>,
}

pub async fn stats(pool: &SqlitePool) -> Result<SolveStats> {
    stats_for_session(pool, MAIN_SESSION).await
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct PllCaseStats {
    pub case_name: String,
    pub solve_count: i64,
    pub execution_sample_count: i64,
    pub average_elapsed_ns: i64,
    pub average_execution_ns: Option<i64>,
    pub average_recognition_ns: i64,
    pub average_alignment_ns: i64,
}

pub async fn pll_case_stats(pool: &SqlitePool) -> Result<Vec<PllCaseStats>> {
    Ok(sqlx::query_as(
        "SELECT p.case_name, COUNT(*) AS solve_count,
                COUNT(NULLIF(p.execution_ns, 0)) AS execution_sample_count,
                CAST(ROUND(AVG(p.elapsed_ns)) AS INTEGER) AS average_elapsed_ns,
                CAST(ROUND(AVG(NULLIF(p.execution_ns, 0))) AS INTEGER) AS average_execution_ns,
                CAST(ROUND(AVG(p.recognition_ns)) AS INTEGER) AS average_recognition_ns,
                CAST(ROUND(AVG(p.alignment_ns)) AS INTEGER) AS average_alignment_ns
         FROM solve_pll_results p JOIN solves s ON s.id = p.solve_id
         WHERE s.deleted_at IS NULL AND s.penalty <> 'dnf'
         GROUP BY p.case_name ORDER BY p.case_name",
    )
    .fetch_all(pool)
    .await?)
}

pub async fn solve_analysis(
    pool: &SqlitePool,
    session_id: Option<&str>,
    options: analytics::Options,
) -> Result<analytics::Summary> {
    let mut rows = sqlx::query(
        "SELECT s.id, s.session_id, s.created_at, s.duration_ns, s.inspection_ns,
                sp.report_json AS split_report, pll.case_name, pll.execution_ns, oll.case_number,
                s.htm_move_count AS move_count, s.htm_stage_counts
         FROM solves s
         LEFT JOIN solve_splits sp ON sp.solve_id = s.id AND sp.split_definition_version = ?
         LEFT JOIN solve_pll_results pll ON pll.solve_id = s.id AND pll.split_definition_version = ?
         LEFT JOIN solve_oll_results oll ON oll.solve_id = s.id AND oll.split_definition_version = ?
         WHERE s.deleted_at IS NULL AND s.penalty <> 'dnf'
           AND (? IS NULL OR s.session_id = ?)
         ORDER BY s.created_at DESC, s.id DESC",
    )
    .bind(i64::from(splits::VERSION))
    .bind(i64::from(splits::VERSION))
    .bind(i64::from(splits::VERSION))
    .bind(session_id)
    .bind(session_id)
    .fetch(pool);
    let mut solves = Vec::new();
    while let Some(row) = rows.try_next().await? {
        let mut solve = analytics::StatsSolve {
            id: row.try_get("id")?,
            session_id: row.try_get("session_id")?,
            created_at: row.try_get("created_at")?,
            duration_ns: row.try_get("duration_ns")?,
            inspection_ns: row.try_get("inspection_ns")?,
            move_count: row.try_get("move_count")?,
            pll_case: row.try_get("case_name")?,
            oll_case: row.try_get("case_number")?,
            pll_execution_ns: row.try_get("execution_ns")?,
            stages: None,
            badges: vec![],
            cross_pause_ns: None,
        };
        if let Some(report) = read_splits(&row)? {
            let counts: Option<&str> = row.try_get("htm_stage_counts")?;
            solve.add_splits(&report, counts.map(serde_json::from_str).transpose()?);
        }
        solves.push(solve);
    }
    Ok(analytics::summarize(solves, options))
}

pub async fn stats_for_session(pool: &SqlitePool, session_id: &str) -> Result<SolveStats> {
    let metrics: Vec<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT duration_ns, htm_move_count
         FROM solves WHERE session_id = ? AND deleted_at IS NULL AND penalty <> 'dnf'
         ORDER BY created_at, id",
    )
    .bind(session_id)
    .fetch_all(pool)
    .await?;
    let durations = metrics.iter().map(|(duration, _)| *duration).collect::<Vec<_>>();
    let tps = metrics
        .iter()
        .map(|(duration, moves)| moves.map(|moves| moves as f64 * 1_000_000_000.0 / *duration as f64))
        .collect::<Vec<_>>();
    Ok(SolveStats {
        current_single_ns: durations.last().copied(),
        best_single_ns: durations.iter().copied().min(),
        ao5: average_stats(&durations, 5),
        ao12: average_stats(&durations, 12),
        ao50: average_stats(&durations, 50),
        ao100: average_stats(&durations, 100),
        current_tps: tps.last().copied().flatten(),
        best_tps: tps.into_iter().flatten().reduce(f64::max),
        current_move_count: metrics.last().and_then(|(_, moves)| *moves),
        best_move_count: metrics.iter().filter_map(|(_, moves)| *moves).min(),
    })
}

fn average_stats(durations: &[i64], window: usize) -> AverageStats {
    let current_ns = durations
        .len()
        .checked_sub(window)
        .map(|start| analytics::average_window(&durations[start..start + window]));
    let best_ns = if durations.len() < window {
        None
    } else {
        (0..=durations.len() - window)
            .map(|start| analytics::average_window(&durations[start..start + window]))
            .min()
    };
    AverageStats {
        current_ns,
        best_ns,
    }
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct SessionRecord {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
    pub solve_count: i64,
}

pub async fn sessions(pool: &SqlitePool) -> Result<Vec<SessionRecord>> {
    Ok(sqlx::query_as(
        "SELECT s.id, s.name, s.created_at, s.updated_at,
                (SELECT COUNT(*) FROM solves WHERE session_id = s.id AND deleted_at IS NULL) AS solve_count
         FROM sessions s ORDER BY s.created_at, s.id",
    )
    .fetch_all(pool)
    .await?)
}

pub async fn create_session(pool: &SqlitePool, name: &str) -> Result<SessionRecord> {
    let name = name.trim();
    anyhow::ensure!(
        !name.is_empty() && name.len() <= 80,
        "session name must be 1-80 characters"
    );
    let id = Uuid::new_v4().to_string();
    let now = utc_now();
    sqlx::query("INSERT INTO sessions (id, name, created_at, updated_at) VALUES (?, ?, ?, ?)")
        .bind(&id)
        .bind(name)
        .bind(&now)
        .bind(&now)
        .execute(pool)
        .await?;
    Ok(SessionRecord {
        id,
        name: name.into(),
        created_at: now.clone(),
        updated_at: now,
        solve_count: 0,
    })
}

pub async fn recent(pool: &SqlitePool) -> Result<Vec<SavedSolve>> {
    recent_for_session(pool, MAIN_SESSION).await
}

pub async fn recent_for_session(pool: &SqlitePool, session_id: &str) -> Result<Vec<SavedSolve>> {
    Ok(history_page(pool, session_id, false, false, None, 12).await?.solves)
}

#[derive(Serialize)]
pub struct HistoryPage {
    pub solves: Vec<SavedSolve>,
    pub next_after: Option<String>,
}

pub async fn history_page(
    pool: &SqlitePool,
    session_id: &str,
    fastest: bool,
    favorites_only: bool,
    after: Option<&str>,
    limit: i64,
) -> Result<HistoryPage> {
    let rows = sqlx::query(
        "WITH ranked AS (
             SELECT id, created_at, duration_ns, timing_source, penalty, is_favorite, htm_move_count,
                    ROW_NUMBER() OVER (ORDER BY created_at, id) AS session_number,
                    CASE WHEN ? THEN -(duration_ns + CASE penalty WHEN '+2' THEN 2000000000 ELSE 0 END)
                         ELSE 0 END AS sort_key
             FROM solves WHERE session_id = ? AND deleted_at IS NULL
         ), page AS (
             SELECT * FROM ranked
             WHERE (NOT ? OR penalty <> 'dnf')
               AND (NOT ? OR is_favorite)
               AND (? IS NULL OR (sort_key, created_at, id) <
                    (SELECT sort_key, created_at, id FROM ranked WHERE id = ?))
             ORDER BY sort_key DESC, created_at DESC, id DESC LIMIT ?
         )
         SELECT p.id, p.created_at, p.duration_ns, p.timing_source, p.session_number, p.penalty, p.is_favorite,
                COALESCE(p.htm_move_count, 0) AS move_count,
                sp.report_json AS split_report, pll.case_name
         FROM page p
         LEFT JOIN solve_splits sp ON sp.solve_id = p.id AND sp.split_definition_version = ?
         LEFT JOIN solve_pll_results pll ON pll.solve_id = p.id AND pll.split_definition_version = ?
         ORDER BY p.sort_key DESC, p.created_at DESC, p.id DESC",
    )
    .bind(fastest)
    .bind(session_id)
    .bind(fastest)
    .bind(favorites_only)
    .bind(after)
    .bind(after)
    .bind(limit + 1)
    .bind(i64::from(splits::VERSION))
    .bind(i64::from(splits::VERSION))
    .fetch_all(pool)
    .await?;
    let solves = rows.iter().take(limit as usize).map(|row| {
        let mut solve = <SavedSolve as sqlx::FromRow<_>>::from_row(row)?;
        if let Some(report) = read_splits(row)? {
            let case: Option<&str> = row.try_get("case_name")?;
            if let Some((_, badges, _)) = analytics::split_metrics(&report, case, None) {
                solve.badges = badges;
            }
        }
        Ok(solve)
    }).collect::<Result<Vec<_>>>()?;
    let next_after = if rows.len() > solves.len() {
        solves.last().map(|solve| solve.solve.id.clone())
    } else {
        None
    };
    Ok(HistoryPage { solves, next_after })
}

pub async fn solve_detail(
    pool: &SqlitePool,
    session_id: &str,
    solve_id: &str,
) -> Result<Option<SyncSolve>> {
    let row = sqlx::query(
        "SELECT s.id, s.session_id, sessions.name AS session_name, s.created_at, s.duration_ns, \
                s.inspection_ns, s.scramble, s.penalty, s.timing_source, s.comment, s.is_favorite, s.annotation_updated_at, \
                s.initial_facelets, s.final_facelets, s.telemetry_complete, \
                s.missing_move_count, s.protocol_version, \
                (SELECT report_json FROM solve_splits WHERE solve_id = s.id \
                 ORDER BY split_definition_version DESC LIMIT 1) AS split_report \
         FROM solves s JOIN sessions ON sessions.id = s.session_id \
         WHERE s.id = ? AND s.session_id = ? AND s.deleted_at IS NULL",
    )
    .bind(solve_id)
    .bind(session_id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let moves = sqlx::query(
        "SELECT notation, move_counter, cube_interval_ms, cube_time_ns, host_monotonic_ns, \
                received_at, recovered, facelets_after FROM solve_moves \
         WHERE solve_id = ? ORDER BY move_index",
    )
    .bind(solve_id)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|move_row| {
        Ok(SyncMove {
            notation: move_row.try_get("notation")?,
            move_counter: move_row.try_get("move_counter")?,
            cube_interval_ms: move_row.try_get("cube_interval_ms")?,
            cube_time_ns: move_row.try_get("cube_time_ns")?,
            host_monotonic_ns: move_row.try_get("host_monotonic_ns")?,
            received_at: move_row.try_get("received_at")?,
            recovered: move_row
                .try_get::<Option<i64>, _>("recovered")?
                .map(|value| value != 0),
            facelets_after: move_row.try_get("facelets_after")?,
        })
    })
    .collect::<Result<Vec<_>>>()?;
    Ok(Some(SyncSolve {
        id: row.try_get("id")?,
        session_id: row.try_get("session_id")?,
        session_name: row.try_get("session_name")?,
        created_at: row.try_get("created_at")?,
        duration_ns: row.try_get("duration_ns")?,
        inspection_ns: row.try_get("inspection_ns")?,
        scramble: row.try_get("scramble")?,
        penalty: row.try_get("penalty")?,
        timing_source: row.try_get("timing_source")?,
        comment: row.try_get("comment")?,
        is_favorite: row.try_get("is_favorite")?,
        annotation_updated_at: row.try_get("annotation_updated_at")?,
        initial_facelets: row.try_get("initial_facelets")?,
        final_facelets: row.try_get("final_facelets")?,
        telemetry_complete: row
            .try_get::<Option<i64>, _>("telemetry_complete")?
            .map(|value| value != 0),
        missing_move_count: row.try_get("missing_move_count")?,
        protocol_version: row.try_get("protocol_version")?,
        moves,
        splits: read_splits(&row)?,
    }))
}

pub async fn save_smart(pool: &SqlitePool, stream: &str, solve: Completed) -> Result<String> {
    save_smart_for_session(pool, stream, solve, MAIN_SESSION).await
}

pub async fn save_smart_for_session(
    pool: &SqlitePool,
    stream: &str,
    solve: Completed,
    session_id: &str,
) -> Result<String> {
    let id = Uuid::new_v4().to_string();
    let created = chrono::DateTime::parse_from_rfc3339(&solve.finished_at)?
        .with_timezone(&Utc)
        .to_rfc3339_opts(SecondsFormat::Millis, true);
    let mut tx = pool.begin().await?;
    let report = splits::analyze(solve.started, &solve.moves, solve.split_options);
    sqlx::query("INSERT INTO solves (id, session_id, cube_id, created_at, duration_ns, inspection_ns, scramble, timing_source, \
        updated_at, initial_facelets, final_facelets, telemetry_complete, missing_move_count, cube_stream_id, protocol_version) \
        VALUES (?, ?, ?, ?, ?, ?, ?, 'smart_cube', ?, ?, ?, 1, 0, ?, ?)")
        .bind(&id).bind(session_id).bind(CUBE).bind(created).bind(solve.duration_ns).bind(solve.inspection_ns).bind(solve.scramble)
        .bind(utc_now()).bind(solve.started.to_string()).bind(solve.ended.to_string())
        .bind(stream).bind(protocol::VERSION).execute(&mut *tx).await?;
    for (index, turn) in solve.moves.iter().enumerate() {
        sqlx::query("INSERT INTO solve_moves (solve_id, move_index, notation, move_counter, cube_interval_ms, \
            host_monotonic_ns, received_at, packet_id, recovered, facelets_after) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)")
            .bind(&id).bind(index as i64).bind(turn.notation).bind(i64::from(turn.counter))
            .bind(i64::from(turn.interval_ms)).bind(turn.host_ns).bind(&turn.received_at)
            .bind(turn.packet_id).bind(turn.recovered).bind(turn.facelets_after.to_string())
            .execute(&mut *tx).await?;
    }
    if let Some(report) = &report {
        store_splits(&mut tx, &id, report).await?;
    }
    record_move_counts(
        &mut tx,
        &id,
        solve.moves.iter().map(|turn| Some(turn.notation)),
        report.as_ref(),
    ).await?;
    sqlx::query("INSERT OR IGNORE INTO solve_sync_queue (solve_id) VALUES (?)")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(id)
}

pub async fn pending_sync(pool: &SqlitePool, limit: i64) -> Result<Vec<SyncSolve>> {
    let rows = sqlx::query(
        "SELECT s.id, s.session_id, sessions.name AS session_name, s.created_at, s.duration_ns, s.inspection_ns, s.scramble, s.penalty, \
                s.timing_source, s.comment, s.is_favorite, s.annotation_updated_at, s.initial_facelets, s.final_facelets, \
                s.telemetry_complete, s.missing_move_count, s.protocol_version, \
                (SELECT report_json FROM solve_splits WHERE solve_id = s.id \
                 ORDER BY split_definition_version DESC LIMIT 1) AS split_report \
         FROM solves s JOIN sessions ON sessions.id = s.session_id \
         JOIN solve_sync_queue q ON q.solve_id = s.id \
         WHERE q.status = 'pending' AND s.deleted_at IS NULL \
         ORDER BY s.created_at, s.id LIMIT ?",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    let mut solves = Vec::with_capacity(rows.len());
    for row in rows {
        let id: String = row.try_get("id")?;
        let moves = sqlx::query(
            "SELECT notation, move_counter, cube_interval_ms, cube_time_ns, host_monotonic_ns, \
                    received_at, recovered, facelets_after \
             FROM solve_moves WHERE solve_id = ? ORDER BY move_index",
        )
        .bind(&id)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|move_row| {
            Ok(SyncMove {
                notation: move_row.try_get("notation")?,
                move_counter: move_row.try_get("move_counter")?,
                cube_interval_ms: move_row.try_get("cube_interval_ms")?,
                cube_time_ns: move_row.try_get("cube_time_ns")?,
                host_monotonic_ns: move_row.try_get("host_monotonic_ns")?,
                received_at: move_row.try_get("received_at")?,
                recovered: move_row
                    .try_get::<Option<i64>, _>("recovered")?
                    .map(|value| value != 0),
                facelets_after: move_row.try_get("facelets_after")?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
        solves.push(SyncSolve {
            id,
            session_id: row.try_get("session_id")?,
            session_name: row.try_get("session_name")?,
            created_at: row.try_get("created_at")?,
            duration_ns: row.try_get("duration_ns")?,
            inspection_ns: row.try_get("inspection_ns")?,
            scramble: row.try_get("scramble")?,
            penalty: row.try_get("penalty")?,
            timing_source: row.try_get("timing_source")?,
            comment: row.try_get("comment")?,
            is_favorite: row.try_get("is_favorite")?,
            annotation_updated_at: row.try_get("annotation_updated_at")?,
            initial_facelets: row.try_get("initial_facelets")?,
            final_facelets: row.try_get("final_facelets")?,
            telemetry_complete: row
                .try_get::<Option<i64>, _>("telemetry_complete")?
                .map(|value| value != 0),
            missing_move_count: row.try_get("missing_move_count")?,
            protocol_version: row.try_get("protocol_version")?,
            moves,
            splits: read_splits(&row)?,
        });
    }
    Ok(solves)
}

async fn store_splits(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    solve_id: &str,
    report: &SplitReport,
) -> Result<()> {
    sqlx::query("INSERT INTO solve_splits (solve_id, split_definition_version, report_json) VALUES (?, ?, ?)")
        .bind(solve_id)
        .bind(i64::from(report.split_definition_version))
        .bind(serde_json::to_string(report)?)
        .execute(&mut **tx)
        .await?;
    store_pll_result(tx, solve_id, report).await?;
    store_oll_result(tx, solve_id, report).await?;
    Ok(())
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct PllResult {
    pub case_name: String,
    pub diagram: String,
    pub elapsed_ns: i64,
    pub execution_ns: i64,
    pub recognition_ns: i64,
    pub alignment_ns: i64,
}

pub async fn solve_pll_result(pool: &SqlitePool, solve_id: &str) -> Result<Option<PllResult>> {
    Ok(sqlx::query_as(
        "SELECT case_name, diagram, elapsed_ns, execution_ns, recognition_ns, alignment_ns
         FROM solve_pll_results WHERE solve_id = ?",
    )
    .bind(solve_id)
    .fetch_optional(pool)
    .await?)
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct OllResult {
    pub case_number: u8,
    pub diagram: String,
    pub elapsed_ns: i64,
    pub execution_ns: i64,
    pub recognition_ns: i64,
}

pub async fn solve_oll_result(pool: &SqlitePool, solve_id: &str) -> Result<Option<OllResult>> {
    Ok(sqlx::query_as(
        "SELECT case_number, diagram, elapsed_ns, execution_ns, recognition_ns
         FROM solve_oll_results WHERE solve_id = ?",
    )
    .bind(solve_id)
    .fetch_optional(pool)
    .await?)
}

async fn state_at_milestone(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    solve_id: &str,
    reached: splits::Milestone,
) -> Result<Option<Facelets>> {
    let stickers: Option<String> = if let Some(index) = reached.move_index {
        sqlx::query_scalar("SELECT facelets_after FROM solve_moves WHERE solve_id = ? AND move_index = ?")
            .bind(solve_id)
            .bind(index as i64)
            .fetch_optional(&mut **tx)
            .await?
            .flatten()
    } else {
        sqlx::query_scalar("SELECT initial_facelets FROM solves WHERE id = ?")
            .bind(solve_id)
            .fetch_one(&mut **tx)
            .await?
    };
    Ok(stickers.as_deref().and_then(Facelets::parse))
}

async fn store_oll_result(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    solve_id: &str,
    report: &SplitReport,
) -> Result<()> {
    use splits::Stage;
    let stage = |id| report.stages.iter().find(|split| split.stage == id);
    let (Some(f2l), Some(oll)) = (stage(Stage::F2l4), stage(Stage::Oll)) else {
        return Ok(());
    };
    let Some(case) = state_at_milestone(tx, solve_id, f2l.reached)
        .await?
        .and_then(|state| splits::oll_case(state, report.options.cross_color))
    else {
        return Ok(());
    };
    let gap = oll.transition_ns.unwrap_or(0);
    sqlx::query(
        "INSERT INTO solve_oll_results (solve_id, split_definition_version, case_number, diagram,
                                        elapsed_ns, execution_ns, recognition_ns)
         VALUES (?, ?, ?, ?, ?, ?, ?) ON CONFLICT(solve_id) DO NOTHING",
    )
    .bind(solve_id)
    .bind(i64::from(report.split_definition_version))
    .bind(case.number)
    .bind(case.diagram)
    .bind(oll.duration_ns)
    .bind(oll.duration_ns - gap)
    .bind(gap)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn store_pll_result(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    solve_id: &str,
    report: &SplitReport,
) -> Result<()> {
    use splits::Stage;
    let stage = |id| report.stages.iter().find(|split| split.stage == id);
    let (Some(oll), Some(pll), Some(pause), Some(alignment)) =
        (stage(Stage::Oll), stage(Stage::Pll), stage(Stage::AufRecognition), stage(Stage::Auf))
    else {
        return Ok(());
    };
    let Some(case) = state_at_milestone(tx, solve_id, oll.reached)
        .await?
        .and_then(|state| splits::pll_case(state, report.options.cross_color))
    else {
        return Ok(());
    };
    let first_gap = pll.transition_ns.unwrap_or(0);
    sqlx::query(
        "INSERT INTO solve_pll_results (solve_id, split_definition_version, case_name, diagram,
                                        elapsed_ns, execution_ns, recognition_ns, alignment_ns)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(solve_id) DO NOTHING",
    )
    .bind(solve_id)
    .bind(i64::from(report.split_definition_version))
    .bind(case.name)
    .bind(case.diagram)
    .bind(pll.duration_ns + pause.duration_ns + alignment.duration_ns)
    .bind(pll.duration_ns - first_gap)
    .bind(first_gap + pause.duration_ns)
    .bind(alignment.duration_ns)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn backfill_last_layer_results(pool: &SqlitePool) -> Result<()> {
    let mut after = String::new();
    loop {
        let rows: Vec<(String, String, bool, bool)> = sqlx::query_as(
            "SELECT s.id, p.report_json, pll.solve_id IS NULL, oll.solve_id IS NULL
             FROM solves s JOIN solve_splits p ON p.solve_id = s.id
             LEFT JOIN solve_pll_results pll ON pll.solve_id = s.id
             LEFT JOIN solve_oll_results oll ON oll.solve_id = s.id
             WHERE s.id > ? AND s.deleted_at IS NULL AND s.timing_source = 'smart_cube'
                 AND p.split_definition_version = ? AND (pll.solve_id IS NULL OR oll.solve_id IS NULL)
             ORDER BY s.id LIMIT 128",
        )
        .bind(&after)
        .bind(i64::from(splits::VERSION))
        .fetch_all(pool)
        .await?;
        if rows.is_empty() {
            return Ok(());
        }
        let mut tx = pool.begin().await?;
        for (solve_id, json, needs_pll, needs_oll) in rows {
            let report: SplitReport = serde_json::from_str(&json)?;
            if needs_pll {
                store_pll_result(&mut tx, &solve_id, &report).await?;
            }
            if needs_oll {
                store_oll_result(&mut tx, &solve_id, &report).await?;
            }
            after = solve_id;
        }
        tx.commit().await?;
    }
}

async fn record_move_counts<'a>(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
    notation: impl IntoIterator<Item = Option<&'a str>>,
    report: Option<&'a SplitReport>,
) -> Result<()> {
    if let Some(counts) = splits::turn_counts(notation, report) {
        let stages = counts
            .stages
            .map(|counts| serde_json::to_string(&counts))
            .transpose()?;
        sqlx::query("UPDATE solves SET htm_move_count = ?, htm_stage_counts = ? WHERE id = ?")
            .bind(counts.total)
            .bind(stages)
            .bind(id)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

async fn backfill_move_counts(pool: &SqlitePool) -> Result<()> {
    let mut after = String::new();
    loop {
        let rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT s.id, (SELECT report_json FROM solve_splits WHERE solve_id = s.id
                           ORDER BY split_definition_version DESC LIMIT 1)
             FROM solves s WHERE s.id > ? AND s.htm_move_count IS NULL AND s.deleted_at IS NULL
               AND EXISTS (SELECT 1 FROM solve_moves WHERE solve_id = s.id)
             ORDER BY s.id LIMIT 128",
        )
        .bind(&after)
        .fetch_all(pool)
        .await?;
        if rows.is_empty() {
            return Ok(());
        }
        let mut tx = pool.begin().await?;
        for (id, json) in rows {
            let report = json.as_deref().map(serde_json::from_str).transpose()?;
            let moves: Vec<Option<String>> = sqlx::query_scalar(
                "SELECT notation FROM solve_moves WHERE solve_id = ? ORDER BY move_index",
            )
            .bind(&id)
            .fetch_all(&mut *tx)
            .await?;
            record_move_counts(&mut tx, &id, moves.iter().map(Option::as_deref), report.as_ref())
                .await?;
            after = id;
        }
        tx.commit().await?;
    }
}

fn read_splits(row: &sqlx::sqlite::SqliteRow) -> Result<Option<SplitReport>> {
    let json: Option<String> = row.try_get("split_report")?;
    Ok(json.as_deref().map(serde_json::from_str).transpose()?)
}

pub async fn mark_sync_success(pool: &SqlitePool, solve: &SyncSolve) -> Result<()> {
    sqlx::query(
        "UPDATE solve_sync_queue SET status = 'synced', synced_at = ?, last_error = NULL
         WHERE solve_id = ? AND (SELECT annotation_updated_at FROM solves WHERE id = solve_id) IS ?",
    )
    .bind(utc_now())
    .bind(&solve.id)
    .bind(&solve.annotation_updated_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_sync_conflict(pool: &SqlitePool, solve: &SyncSolve, error: &str) -> Result<()> {
    sqlx::query(
        "UPDATE solve_sync_queue SET status = 'conflict', last_attempt_at = ?, last_error = ?
         WHERE solve_id = ? AND (SELECT annotation_updated_at FROM solves WHERE id = solve_id) IS ?",
    )
    .bind(utc_now())
    .bind(error)
    .bind(&solve.id)
    .bind(&solve.annotation_updated_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_sync_failure(pool: &SqlitePool, solve: &SyncSolve, error: &str) -> Result<()> {
    sqlx::query(
        "UPDATE solve_sync_queue SET attempts = attempts + 1, last_attempt_at = ?, last_error = ?
         WHERE solve_id = ? AND (SELECT annotation_updated_at FROM solves WHERE id = solve_id) IS ?",
    )
    .bind(utc_now())
    .bind(error)
    .bind(&solve.id)
    .bind(&solve.annotation_updated_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn begin_stream(pool: &SqlitePool, id: &str) -> Result<()> {
    let now = utc_now();
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO cubes (id, name, model, bluetooth_address, protocol_version, created_at, updated_at) \
        VALUES (?, ?, ?, ?, ?, ?, ?) ON CONFLICT(id) DO NOTHING")
        .bind(CUBE).bind(protocol::NAME).bind(protocol::MODEL).bind(protocol::ADDRESS_TEXT)
        .bind(protocol::VERSION).bind(&now).bind(&now).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO cube_streams (id, cube_id, started_at) VALUES (?, ?, ?)")
        .bind(id)
        .bind(CUBE)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn record_info(pool: &SqlitePool, hardware: &str, firmware: &str) -> Result<()> {
    sqlx::query(
        "UPDATE cubes SET hardware_version = ?, firmware_version = ?, updated_at = ? WHERE id = ?",
    )
    .bind(hardware)
    .bind(firmware)
    .bind(utc_now())
    .bind(CUBE)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn end_stream(pool: &SqlitePool, id: &str, reason: &str) -> Result<()> {
    sqlx::query(
        "UPDATE cube_streams SET ended_at = ?, end_reason = ? WHERE id = ? AND ended_at IS NULL",
    )
    .bind(utc_now())
    .bind(reason)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub struct Packet<'a> {
    pub utc: &'a str,
    pub elapsed_ns: i64,
    pub characteristic: String,
    pub raw: &'a [u8],
    pub plaintext: Option<&'a [u8; 20]>,
    pub reading: Option<&'a Reading>,
}

pub async fn record_packet(pool: &SqlitePool, stream: &str, packet: Packet<'_>) -> Result<i64> {
    let decoded = packet.reading.map(serde_json::to_string).transpose()?;
    let result = sqlx::query("INSERT INTO cube_packets (stream_id, received_at, host_monotonic_ns, \
        characteristic_uuid, raw_bytes, decrypted_bytes, opcode, decoded_json) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
        .bind(stream).bind(packet.utc).bind(packet.elapsed_ns).bind(packet.characteristic)
        .bind(packet.raw).bind(packet.plaintext.map(|p| p.as_slice()))
        .bind(packet.plaintext.map(|p| i64::from(p[0]))).bind(decoded).execute(pool).await?;
    Ok(result.last_insert_rowid())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn saves_smart_solve_and_referenced_moves_together() -> Result<()> {
        use crate::{facelets::Facelets, smart_timer::RecordedMove};

        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await?;
        sqlx::migrate!().run(&pool).await?;
        let stream = Uuid::new_v4().to_string();
        begin_stream(&pool, &stream).await?;
        let utc = "2026-12-15T13:00:00.00123Z";
        let packet_id = record_packet(
            &pool,
            &stream,
            Packet {
                utc,
                elapsed_ns: 2_000_000_000,
                characteristic: crate::transport::NOTIFY_UUID.into(),
                raw: &[0; 20],
                plaintext: None,
                reading: None,
            },
        )
        .await?;
        let mut initial = Facelets::solved();
        assert!(initial.turn("R"));
        let intermediate = initial;
        assert!(initial.turn("U"));
        let turn = RecordedMove {
            notation: "R'",
            counter: 2,
            interval_ms: 500,
            host_ns: 2_000_000_000,
            received_at: utc.into(),
            packet_id,
            recovered: false,
            facelets_after: Facelets::solved(),
        };
        let completed = |packet_id| Completed {
            scramble: "R U".into(),
            started: initial,
            ended: Facelets::solved(),
            duration_ns: 500_000_000,
            inspection_ns: Some(750_000_000),
            finished_at: utc.into(),
            moves: vec![
                RecordedMove {
                    notation: "U'",
                    counter: 1,
                    host_ns: 1_500_000_000,
                    facelets_after: intermediate,
                    packet_id,
                    ..turn.clone()
                },
                RecordedMove {
                    packet_id,
                    ..turn.clone()
                },
            ],
            split_options: Default::default(),
        };
        assert!(
            save_smart(&pool, &stream, completed(packet_id + 1))
                .await
                .is_err()
        );
        assert!(recent(&pool).await?.is_empty());
        save_smart(&pool, &stream, completed(packet_id)).await?;
        let rows = recent(&pool).await?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].timing_source, "smart_cube");
        assert_eq!(rows[0].solve.created_at, "2026-12-15T13:00:00.001Z");
        let stored: (String, i64, String) = sqlx::query_as(
            "SELECT notation, packet_id, facelets_after FROM solve_moves WHERE solve_id = ? AND move_index = 1",
        )
        .bind(&rows[0].solve.id)
        .fetch_one(&pool)
        .await?;
        assert_eq!(
            stored,
            ("R'".into(), packet_id, Facelets::solved().to_string())
        );
        let exported = pending_sync(&pool, 1).await?.pop().expect("queued solve");
        assert!(exported.valid());
        assert_eq!(exported.inspection_ns, Some(750_000_000));
        let pll = solve_pll_result(&pool, &exported.id).await?.expect("stored PLL result");
        assert_eq!(pll.case_name, "Skip");
        assert_eq!(pll.diagram, "DFFFLLLBBBRRR");
        let oll = solve_oll_result(&pool, &exported.id).await?.expect("stored OLL result");
        assert_eq!(oll.case_number, 0);
        assert_eq!(oll.execution_ns, 0);
        let report = exported.splits.as_ref().expect("computed splits");
        assert_eq!(report.split_definition_version, splits::VERSION);
        assert_eq!(
            solve_detail(&pool, MAIN_SESSION, &exported.id).await?.unwrap().splits.as_ref(),
            Some(report)
        );
        let remote = SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await?;
        sqlx::migrate!().run(&remote).await?;
        let payload = serde_json::to_string(&exported)?;
        let incoming: SyncSolve = serde_json::from_str(&payload)?;
        assert_eq!(sync_solve(&remote, &incoming).await?, SyncOutcome::Inserted);
        assert_eq!(sync_solve(&remote, &incoming).await?, SyncOutcome::AlreadyPresent);
        sqlx::query("UPDATE solves SET htm_move_count = NULL, htm_stage_counts = NULL WHERE id = ?")
            .bind(&exported.id).execute(&remote).await?;
        backfill_move_counts(&remote).await?;
        backfill_move_counts(&remote).await?;
        assert_eq!(recent(&remote).await?[0].move_count, 2);
        assert_eq!(pll_case_stats(&remote).await?[0].solve_count, 1);
        // Simulate a solve saved before migration 0004 and backfill it twice.
        sqlx::query("DELETE FROM solve_pll_results WHERE solve_id = ?")
            .bind(&exported.id).execute(&remote).await?;
        sqlx::query("DELETE FROM solve_oll_results WHERE solve_id = ?")
            .bind(&exported.id).execute(&remote).await?;
        backfill_last_layer_results(&remote).await?;
        backfill_last_layer_results(&remote).await?;
        let stats = pll_case_stats(&remote).await?;
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].case_name, "Skip");
        assert_eq!(stats[0].solve_count, 1);
        assert_eq!(stats[0].execution_sample_count, 0);
        assert_eq!(stats[0].average_execution_ns, None);
        let summary = serde_json::to_value(solve_analysis(&remote, Some(MAIN_SESSION), Default::default()).await?)?;
        assert_eq!(summary["oll_distribution"][0]["count"], 1);
        assert_eq!(summary["recent_splits"][0]["id"], exported.id);
        let comparison = &summary["recent_solves"][0];
        assert_eq!(comparison["move_count"], exported.moves.len());
        let pll_moves = report.stages.iter()
            .filter(|split| matches!(split.stage, splits::Stage::Pll | splits::Stage::Auf))
            .map(|split| split.move_count)
            .sum::<usize>();
        assert_eq!(comparison["comparison"][6]["current"]["move_count"], pll_moves);
        assert_eq!(summary["distribution"]["attempt_count"], 1);
        sqlx::query("UPDATE solves SET penalty = 'dnf' WHERE id = ?")
            .bind(&exported.id).execute(&remote).await?;
        let summary = serde_json::to_value(solve_analysis(&remote, Some(MAIN_SESSION), Default::default()).await?)?;
        assert_eq!(summary["distribution"]["attempt_count"], 0);
        assert_eq!(summary["recent_solves"], serde_json::json!([]));
        assert_eq!(
            solve_detail(&remote, MAIN_SESSION, &exported.id).await?.unwrap().splits.as_ref(),
            Some(report)
        );
        Ok(())
    }

    #[tokio::test]
    async fn stores_oll_at_the_end_of_f2l_with_move_and_recognition_times() -> Result<()> {
        let pool = SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await?;
        sqlx::migrate!().run(&pool).await?;
        let mut initial = Facelets::solved();
        for notation in ["R", "U2", "R'", "U'", "R", "U'", "R'", "F"] {
            assert!(initial.turn(notation));
        }
        let mut state = initial;
        let mut recorded = Vec::new();
        for (index, notation) in ["F'", "R", "U", "R'", "U", "R", "U2", "R'"].into_iter().enumerate() {
            assert!(state.turn(notation));
            let elapsed_ms = if index == 0 { 0 } else { 300 + 100 * index as i64 };
            recorded.push(crate::smart_timer::RecordedMove {
                notation,
                counter: index as u8,
                interval_ms: if index == 1 { 400 } else { 100 },
                host_ns: elapsed_ms * 1_000_000,
                received_at: String::new(),
                packet_id: 0,
                recovered: false,
                facelets_after: state,
            });
        }
        let report = splits::analyze(initial, &recorded, splits::SplitOptions {
            cross_color: splits::CrossColor::Yellow,
            ..Default::default()
        }).expect("complete solve");
        let solve: SyncSolve = serde_json::from_value(serde_json::json!({
            "id": Uuid::new_v4().to_string(),
            "created_at": "2026-12-27T13:00:00.000Z",
            "duration_ns": 1_000_000_000,
            "timing_source": "smart_cube",
            "initial_facelets": initial.to_string(),
            "final_facelets": state.to_string(),
            "moves": recorded.iter().map(|turn| serde_json::json!({
                "notation": turn.notation,
                "facelets_after": turn.facelets_after.to_string(),
            })).collect::<Vec<_>>(),
            "splits": report,
        }))?;
        assert!(solve.valid());
        assert_eq!(sync_solve(&pool, &solve).await?, SyncOutcome::Inserted);
        let oll = solve_oll_result(&pool, &solve.id).await?.expect("OLL case");
        assert_eq!(oll.case_number, 27);
        assert_eq!(oll.recognition_ns, 400_000_000);
        assert_eq!(oll.execution_ns, 600_000_000);
        assert_eq!(oll.elapsed_ns, solve.duration_ns);
        let summary = serde_json::to_value(solve_analysis(&pool, Some(MAIN_SESSION), Default::default()).await?)?;
        assert_eq!(summary["oll_distribution"].as_array().unwrap().len(), 58);
        assert_eq!(summary["oll_distribution"][27]["case_name"], "OLL 27");
        assert_eq!(summary["oll_distribution"][27]["count"], 1);
        assert_eq!(summary["oll_distribution"][27]["expected_probability"], 1.0 / 54.0);
        let other = create_session(&pool, "Other").await?;
        let empty = serde_json::to_value(solve_analysis(&pool, Some(&other.id), Default::default()).await?)?;
        assert_eq!(empty["oll_distribution"][27]["count"], 0);
        Ok(())
    }

    #[tokio::test]
    async fn averages_pll_execution_separately_from_recognition_and_alignment() -> Result<()> {
        let pool = SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await?;
        sqlx::migrate!().run(&pool).await?;
        // H-perm with yellow cross: the top layer has both opposite edge swaps.
        let h_perm = concat!("FBFFFFFFF", "BFBBBBBBB", "UUUUUUUUU", "DDDDDDDDD", "LRLLLLLLL", "RLRRRRRRR");
        let stage = |stage, duration_ns, transition_ns| splits::StageSplit {
            stage,
            duration_ns,
            transition_ns,
            reached: Default::default(),
            move_count: 0,
            skipped: false,
        };
        use splits::Stage;
        for pll_ns in [1_500_000_000, 2_500_000_000] {
            let solve_id = Uuid::new_v4().to_string();
            let utc = utc_now();
            let mut tx = pool.begin().await?;
            sqlx::query("INSERT INTO solves (id, session_id, created_at, updated_at, duration_ns,
                         timing_source, initial_facelets) VALUES (?, ?, ?, ?, ?, 'smart_cube', ?)")
                .bind(&solve_id).bind(MAIN_SESSION).bind(&utc).bind(&utc)
                .bind(pll_ns + 300_000_000).bind(h_perm).execute(&mut *tx).await?;
            let report = SplitReport {
                split_definition_version: splits::VERSION,
                options: splits::SplitOptions { cross_color: splits::CrossColor::Yellow, ..Default::default() },
                stages: vec![
                    stage(Stage::Oll, 0, None),
                    stage(Stage::Pll, pll_ns, Some(500_000_000)),
                    stage(Stage::AufRecognition, 200_000_000, None),
                    stage(Stage::Auf, 100_000_000, None),
                ],
                f2l_slots: Default::default(),
                slice_pairs: vec![],
            };
            store_pll_result(&mut tx, &solve_id, &report).await?;
            tx.commit().await?;
        }
        let stats = pll_case_stats(&pool).await?;
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].case_name, "H-perm");
        assert_eq!(stats[0].solve_count, 2);
        assert_eq!(stats[0].execution_sample_count, 2);
        assert_eq!(stats[0].average_elapsed_ns, 2_300_000_000);
        assert_eq!(stats[0].average_execution_ns, Some(1_500_000_000));
        assert_eq!(stats[0].average_recognition_ns, 700_000_000);
        assert_eq!(stats[0].average_alignment_ns, 100_000_000);
        Ok(())
    }

    #[tokio::test]
    async fn history_pages_keep_session_numbers_and_order_fastest_by_penalized_time() -> Result<()> {
        let pool = SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await?;
        sqlx::migrate!().run(&pool).await?;
        let other = create_session(&pool, "Other session").await?;
        let mut tx = pool.begin().await?;
        for number in 1..=107 {
            let created_at = format!("2026-12-25T10:{:02}:{:02}.000Z", number / 60, number % 60);
            let (duration, penalty) = match number {
                106 => (500_000_000, "+2"),
                107 => (400_000_000, "dnf"),
                _ => (1_000_000_000 + i64::from(number) * 1_000_000, "none"),
            };
            sqlx::query("INSERT INTO solves (id, session_id, created_at, updated_at, duration_ns, penalty, timing_source)
                         VALUES (?, ?, ?, ?, ?, ?, 'manual')")
                .bind(Uuid::new_v4().to_string()).bind(MAIN_SESSION)
                .bind(&created_at).bind(&created_at).bind(duration).bind(penalty)
                .execute(&mut *tx).await?;
        }
        tx.commit().await?;
        save_idempotent_for_session(
            &pool,
            &Solve {
                id: Uuid::new_v4().to_string(),
                created_at: "2026-12-25T11:00:00.000Z".into(),
                duration_ns: 200_000_000,
            },
            &other.id,
        ).await?;

        let first = history_page(&pool, MAIN_SESSION, false, false, None, 50).await?;
        assert_eq!(first.solves.len(), 50);
        assert_eq!(first.solves[0].session_number, 107);
        assert_eq!(first.solves[49].session_number, 58);
        let second = history_page(&pool, MAIN_SESSION, false, false, first.next_after.as_deref(), 50).await?;
        assert_eq!(second.solves.len(), 50);
        assert_eq!(second.solves[0].session_number, 57);
        assert_eq!(second.solves[49].session_number, 8);
        let last = history_page(&pool, MAIN_SESSION, false, false, second.next_after.as_deref(), 50).await?;
        assert_eq!(last.solves.len(), 7);
        assert_eq!(last.solves[6].session_number, 1);
        assert!(last.next_after.is_none());

        let fastest = history_page(&pool, MAIN_SESSION, true, false, None, 50).await?;
        assert_eq!(fastest.solves[0].session_number, 1);
        assert_eq!(fastest.solves[49].session_number, 50);
        let next = history_page(&pool, MAIN_SESSION, true, false, fastest.next_after.as_deref(), 50).await?;
        assert_eq!(next.solves[0].session_number, 51);
        let last = history_page(&pool, MAIN_SESSION, true, false, next.next_after.as_deref(), 50).await?;
        assert_eq!(last.solves.len(), 6);
        assert_eq!(last.solves[5].session_number, 106);
        assert!(last.next_after.is_none());
        let isolated = history_page(&pool, &other.id, false, false, None, 50).await?;
        assert_eq!(isolated.solves.len(), 1);
        assert_eq!(isolated.solves[0].session_number, 1);
        let session_stats = serde_json::to_value(solve_analysis(&pool, Some(&other.id), Default::default()).await?)?;
        assert_eq!(session_stats["distribution"]["values"], serde_json::json!([200_000_000]));
        Ok(())
    }

    #[tokio::test]
    async fn favorites_filter_keeps_session_numbers_and_edits_survive_sync_retries() -> Result<()> {
        let local = SqlitePool::connect("sqlite::memory:").await?;
        let remote = SqlitePool::connect("sqlite::memory:").await?;
        sqlx::migrate!().run(&local).await?;
        sqlx::migrate!().run(&remote).await?;
        let solve = Solve {
            id: Uuid::new_v4().to_string(),
            created_at: "2026-12-25T10:00:02.000Z".into(),
            duration_ns: 2_000_000_000,
        };
        save(&local, &Solve {
            id: Uuid::new_v4().to_string(),
            created_at: "2026-12-25T10:00:01.000Z".into(),
            duration_ns: 1_000_000_000,
        }).await?;
        save(&local, &solve).await?;
        let original = pending_sync(&local, 2).await?.pop().unwrap();
        assert_eq!(sync_solve(&remote, &original).await?, SyncOutcome::Inserted);
        mark_sync_success(&local, &original).await?;

        annotate_solve(&local, &solve.id, Some(true), Some("Faster PLL")).await?;
        let favorite = pending_sync(&local, 2).await?.pop().unwrap();
        assert!(favorite.valid());
        assert_eq!(sync_solve(&remote, &favorite).await?, SyncOutcome::AlreadyPresent);
        let history = history_page(&remote, MAIN_SESSION, true, true, None, 1).await?;
        assert_eq!(history.solves[0].solve.id, solve.id);
        let history = history_page(&local, MAIN_SESSION, true, true, None, 1).await?;
        assert_eq!(history.solves[0].session_number, 2);
        assert!(history.next_after.is_none());

        annotate_solve(&local, &solve.id, Some(false), Some("")).await?;
        mark_sync_success(&local, &favorite).await?;
        let cleared = pending_sync(&local, 2).await?.pop().unwrap();
        assert_eq!(cleared.id, solve.id);
        assert!(!cleared.is_favorite);
        assert!(cleared.comment.is_none());
        assert_eq!(sync_solve(&remote, &cleared).await?, SyncOutcome::AlreadyPresent);
        assert_eq!(sync_solve(&remote, &favorite).await?, SyncOutcome::AlreadyPresent);
        let remote_solve = solve_detail(&remote, MAIN_SESSION, &solve.id).await?.unwrap();
        assert!(!remote_solve.is_favorite);
        assert!(remote_solve.comment.is_none());
        assert_eq!(remote_solve.duration_ns, solve.duration_ns);
        mark_sync_success(&local, &cleared).await?;
        assert_eq!(pending_sync(&local, 2).await?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn database_reopens_and_duplicate_saves_are_idempotent() -> Result<()> {
        let path = std::env::temp_dir().join(format!("wrid-test-{}.sqlite3", Uuid::new_v4()));
        let result = async {
            let pool = open(&path).await?;
            let mut solve = Solve {
                id: Uuid::new_v4().to_string(),
                created_at: "2026-12-15T13:00:00.001Z".into(),
                duration_ns: 1_234_000_000,
            };
            assert!(solve.valid(Uuid::parse_str(&solve.id)?));
            let (one, two) = tokio::join!(save(&pool, &solve), save(&pool, &solve));
            assert!(one? && two?);
            pool.close().await;

            let pool = open(&path).await?;
            let rows = recent(&pool).await?;
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].solve, solve);
            solve.duration_ns = 2;
            assert!(!save(&pool, &solve).await?);
            let optional: (Option<String>, Option<i64>) =
                sqlx::query_as("SELECT scramble, inspection_ns FROM solves")
                    .fetch_one(&pool)
                    .await?;
            assert_eq!(optional, (None, None));
            pool.close().await;
            Result::<()>::Ok(())
        }
        .await;
        let _ = std::fs::remove_file(path);
        result
    }
}
