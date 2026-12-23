use std::{path::Path, time::Duration};

use anyhow::{Context, Result};
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{
    Row, SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};
use uuid::Uuid;

use crate::{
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
        "INSERT INTO solves (id, session_id, created_at, duration_ns, inspection_ns, scramble, penalty, timing_source, comment, updated_at, initial_facelets, final_facelets, telemetry_complete, missing_move_count, protocol_version) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(id) DO NOTHING",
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
        tx.commit().await?;
        return Ok(SyncOutcome::Inserted);
    }

    let existing = sqlx::query_as::<_, (String, i64, Option<String>, String, Option<String>, Option<String>)>(
        "SELECT created_at, duration_ns, scramble, timing_source, initial_facelets, final_facelets FROM solves WHERE id = ?",
    )
    .bind(&solve.id)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(match existing {
        Some((created_at, duration_ns, scramble, timing_source, initial, final_facelets))
            if created_at == solve.created_at
                && duration_ns == solve.duration_ns
                && scramble == solve.scramble
                && timing_source == solve.timing_source
                && initial == solve.initial_facelets
                && final_facelets == solve.final_facelets =>
        {
            SyncOutcome::AlreadyPresent
        }
        _ => SyncOutcome::Conflict,
    })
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

pub async fn stats_for_session(pool: &SqlitePool, session_id: &str) -> Result<SolveStats> {
    let rows = sqlx::query(
        "SELECT s.duration_ns, s.penalty, COUNT(sm.solve_id) AS move_count
         FROM solves s LEFT JOIN solve_moves sm ON sm.solve_id = s.id
         WHERE s.session_id = ? AND s.deleted_at IS NULL
         GROUP BY s.id ORDER BY s.created_at, s.id",
    )
    .bind(session_id)
    .fetch_all(pool)
    .await?;
    let metrics = rows
        .into_iter()
        .filter_map(|row| {
            let penalty: String = row.try_get("penalty").ok()?;
            if penalty == "dnf" {
                None
            } else {
                Some((
                    row.try_get::<i64, _>("duration_ns").ok()?,
                    row.try_get::<i64, _>("move_count").ok()?,
                ))
            }
        })
        .collect::<Vec<(i64, i64)>>();
    let durations = metrics.iter().map(|(duration, _)| *duration).collect::<Vec<_>>();
    let tps = metrics
        .iter()
        .map(|(duration, moves)| *moves as f64 / (*duration as f64 / 1_000_000_000.0))
        .collect::<Vec<_>>();
    Ok(SolveStats {
        current_single_ns: durations.last().copied(),
        best_single_ns: durations.iter().copied().min(),
        ao5: average_stats(&durations, 5),
        ao12: average_stats(&durations, 12),
        ao50: average_stats(&durations, 50),
        ao100: average_stats(&durations, 100),
        current_tps: tps.last().copied(),
        best_tps: tps.iter().copied().reduce(f64::max),
        current_move_count: metrics.last().map(|(_, moves)| *moves),
        best_move_count: metrics.iter().map(|(_, moves)| *moves).min(),
    })
}

fn average_stats(durations: &[i64], window: usize) -> AverageStats {
    let current_ns = durations
        .len()
        .checked_sub(window)
        .map(|start| average_window(&durations[start..start + window]));
    let best_ns = if durations.len() < window {
        None
    } else {
        (0..=durations.len() - window)
            .map(|start| average_window(&durations[start..start + window]))
            .min()
    };
    AverageStats {
        current_ns,
        best_ns,
    }
}

fn average_window(values: &[i64]) -> i64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let trimmed = if sorted.len() >= 3 {
        &sorted[1..sorted.len() - 1]
    } else {
        &sorted[..]
    };
    trimmed.iter().sum::<i64>() / trimmed.len() as i64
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
    Ok(sqlx::query_as(
        "SELECT s.id, s.created_at, s.duration_ns, s.timing_source,
                COUNT(sm.solve_id) AS move_count
         FROM solves s LEFT JOIN solve_moves sm ON sm.solve_id = s.id
         WHERE s.session_id = ? AND s.deleted_at IS NULL
         GROUP BY s.id ORDER BY s.created_at DESC, s.id DESC LIMIT 12",
    )
    .bind(session_id)
    .fetch_all(pool)
    .await?)
}

pub async fn solve_detail(
    pool: &SqlitePool,
    session_id: &str,
    solve_id: &str,
) -> Result<Option<SyncSolve>> {
    let row = sqlx::query(
        "SELECT s.id, s.session_id, sessions.name AS session_name, s.created_at, s.duration_ns, \
                s.inspection_ns, s.scramble, s.penalty, s.timing_source, s.comment, \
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
    sqlx::query("INSERT INTO solves (id, session_id, cube_id, created_at, duration_ns, scramble, timing_source, \
        updated_at, initial_facelets, final_facelets, telemetry_complete, missing_move_count, cube_stream_id, protocol_version) \
        VALUES (?, ?, ?, ?, ?, ?, 'smart_cube', ?, ?, ?, 1, 0, ?, ?)")
        .bind(&id).bind(session_id).bind(CUBE).bind(created).bind(solve.duration_ns).bind(solve.scramble)
        .bind(utc_now()).bind(solve.started.to_string()).bind(solve.ended.to_string())
        .bind(stream).bind(protocol::VERSION).execute(&mut *tx).await?;
    for (index, turn) in solve.moves.into_iter().enumerate() {
        sqlx::query("INSERT INTO solve_moves (solve_id, move_index, notation, move_counter, cube_interval_ms, \
            host_monotonic_ns, received_at, packet_id, recovered, facelets_after) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)")
            .bind(&id).bind(index as i64).bind(turn.notation).bind(i64::from(turn.counter))
            .bind(i64::from(turn.interval_ms)).bind(turn.host_ns).bind(turn.received_at)
            .bind(turn.packet_id).bind(turn.recovered).bind(turn.facelets_after.to_string())
            .execute(&mut *tx).await?;
    }
    if let Some(report) = &report {
        store_splits(&mut tx, &id, report).await?;
    }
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
                s.timing_source, s.comment, s.initial_facelets, s.final_facelets, \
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
    Ok(())
}

fn read_splits(row: &sqlx::sqlite::SqliteRow) -> Result<Option<SplitReport>> {
    let json: Option<String> = row.try_get("split_report")?;
    Ok(json.as_deref().map(serde_json::from_str).transpose()?)
}

pub async fn mark_sync_success(pool: &SqlitePool, solve_id: &str) -> Result<()> {
    sqlx::query(
        "UPDATE solve_sync_queue SET status = 'synced', synced_at = ?, last_error = NULL WHERE solve_id = ?",
    )
    .bind(utc_now())
    .bind(solve_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_sync_conflict(pool: &SqlitePool, solve_id: &str, error: &str) -> Result<()> {
    sqlx::query(
        "UPDATE solve_sync_queue SET status = 'conflict', last_attempt_at = ?, last_error = ? WHERE solve_id = ?",
    )
    .bind(utc_now())
    .bind(error)
    .bind(solve_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_sync_failure(pool: &SqlitePool, solve_id: &str, error: &str) -> Result<()> {
    sqlx::query(
        "UPDATE solve_sync_queue SET attempts = attempts + 1, last_attempt_at = ?, last_error = ? WHERE solve_id = ?",
    )
    .bind(utc_now())
    .bind(error)
    .bind(solve_id)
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
        assert_eq!(
            solve_detail(&remote, MAIN_SESSION, &exported.id).await?.unwrap().splits.as_ref(),
            Some(report)
        );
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
