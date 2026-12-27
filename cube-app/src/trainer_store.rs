use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::{
    splits, storage,
    trainer::{self, Algorithm, Completed, CustomAlgorithm},
};

pub async fn algorithms(pool: &SqlitePool) -> Result<Vec<CustomAlgorithm>> {
    Ok(sqlx::query_as(
        "SELECT id, case_name, name, notation FROM trainer_algorithms
         WHERE case_set = 'pll' AND removed = 0 ORDER BY created_at, id",
    )
    .fetch_all(pool)
    .await?)
}

pub async fn algorithm(pool: &SqlitePool, case: &str, id: &str) -> Result<Option<Algorithm>> {
    Ok(sqlx::query_as(
        "SELECT id, name, notation FROM trainer_algorithms
         WHERE case_set = 'pll' AND case_name = ? AND id = ? AND removed = 0",
    )
    .bind(case)
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

pub async fn save_algorithm(
    pool: &SqlitePool,
    case: &str,
    algorithm: &Algorithm,
) -> Result<Algorithm> {
    sqlx::query(
        "INSERT INTO trainer_algorithms (id, case_set, case_name, name, notation, created_at, revision)
         VALUES (?, 'pll', ?, ?, ?, ?, ?)
         ON CONFLICT(case_set, case_name, notation) DO UPDATE SET
           name = excluded.name, generation = generation + 1, revision = excluded.revision,
           removed = 0, sync_pending = 1
         WHERE trainer_algorithms.removed = 1",
    )
    .bind(&algorithm.id)
    .bind(case)
    .bind(&algorithm.name)
    .bind(&algorithm.notation)
    .bind(storage::utc_now())
    .bind(Uuid::new_v4().to_string())
    .execute(pool)
    .await?;
    Ok(sqlx::query_as(
        "SELECT id, name, notation FROM trainer_algorithms
         WHERE case_set = 'pll' AND case_name = ? AND notation = ?",
    )
    .bind(case)
    .bind(&algorithm.notation)
    .fetch_one(pool)
    .await?)
}

pub async fn remove_algorithm(pool: &SqlitePool, case: &str, id: Uuid) -> Result<bool> {
    let updated = sqlx::query(
        "UPDATE trainer_algorithms SET removed = 1, generation = generation + 1,
           revision = ?, sync_pending = 1
         WHERE case_set = 'pll' AND case_name = ? AND id = ? AND removed = 0",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(case)
    .bind(id.to_string())
    .execute(pool)
    .await?;
    Ok(updated.rows_affected() != 0)
}

pub async fn known_cases(pool: &SqlitePool) -> Result<Vec<String>> {
    Ok(
        sqlx::query_scalar("SELECT case_name FROM trainer_case_progress WHERE known = 1")
            .fetch_all(pool)
            .await?,
    )
}

pub async fn set_case_known(
    pool: &SqlitePool,
    case: &str,
    known: bool,
    import_if_missing: bool,
) -> Result<bool> {
    ensure!(trainer::is_case(case), "Unknown PLL case");
    sqlx::query(
        "INSERT INTO trainer_case_progress (case_name, known, generation, revision)
         VALUES (?, ?, 1, ?)
         ON CONFLICT(case_name) DO UPDATE SET
           known = excluded.known, generation = generation + 1,
           revision = excluded.revision, sync_pending = 1
         WHERE NOT ? AND known <> excluded.known",
    )
    .bind(case)
    .bind(known)
    .bind(Uuid::new_v4().to_string())
    .bind(import_if_missing)
    .execute(pool)
    .await?;
    Ok(
        sqlx::query_scalar("SELECT known FROM trainer_case_progress WHERE case_name = ?")
            .bind(case)
            .fetch_one(pool)
            .await?,
    )
}

#[derive(Clone, Deserialize, Serialize, sqlx::FromRow)]
pub struct AlgorithmChange {
    pub case_name: String,
    pub name: String,
    pub notation: String,
    generation: i64,
    revision: String,
    removed: bool,
}

#[derive(Deserialize, Serialize, sqlx::FromRow)]
pub struct CaseProgress {
    case_name: String,
    known: bool,
    generation: i64,
    revision: String,
}

#[derive(Deserialize, Serialize)]
pub struct TrainerChanges {
    pub algorithms: Vec<AlgorithmChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    case_progress: Vec<CaseProgress>,
}

pub const ALGORITHM_BATCH: i64 = 50;

impl TrainerChanges {
    pub fn validate(&self) -> Result<()> {
        for change in &self.algorithms {
            ensure!(
                (1..=i64::MAX - 1).contains(&change.generation)
                    && Uuid::parse_str(&change.revision).is_ok(),
                "Invalid algorithm revision"
            );
            trainer::validate_library_algorithm(&change.case_name, &change.name, &change.notation)?;
        }
        ensure!(
            self.case_progress.len() <= trainer::PLL_CASE_COUNT,
            "Too many PLL case updates"
        );
        for change in &self.case_progress {
            ensure!(
                trainer::is_case(&change.case_name)
                    && (1..=i64::MAX - 1).contains(&change.generation)
                    && Uuid::parse_str(&change.revision).is_ok(),
                "Invalid PLL case progress"
            );
        }
        Ok(())
    }
}

pub async fn library_changes(pool: &SqlitePool, pending_only: bool) -> Result<TrainerChanges> {
    let algorithms = sqlx::query_as(
        "SELECT case_name, name, notation, generation, revision, removed
         FROM trainer_algorithms WHERE case_set = 'pll' AND (? = 0 OR sync_pending = 1)
         ORDER BY created_at, id LIMIT ?",
    )
    .bind(pending_only)
    .bind(if pending_only { ALGORITHM_BATCH } else { -1 })
    .fetch_all(pool)
    .await?;
    let case_progress = sqlx::query_as(
        "SELECT case_name, known, generation, revision FROM trainer_case_progress
         WHERE (? = 0 OR sync_pending = 1)",
    )
    .bind(pending_only)
    .fetch_all(pool)
    .await?;
    Ok(TrainerChanges {
        algorithms,
        case_progress,
    })
}

/// Keep each device's stable local ID. A later generation wins, with removal
/// taking precedence over a competing save in the same generation.
pub async fn merge_library(pool: &SqlitePool, changes: TrainerChanges) -> Result<()> {
    if changes.algorithms.is_empty() && changes.case_progress.is_empty() {
        return Ok(());
    }
    let mut tx = pool.begin().await?;
    for change in changes.algorithms {
        sqlx::query(
            "INSERT INTO trainer_algorithms
             (id, case_set, case_name, name, notation, created_at, generation, revision, removed, sync_pending)
             VALUES (?, 'pll', ?, ?, ?, ?, ?, ?, ?, 0)
             ON CONFLICT(case_set, case_name, notation) DO UPDATE SET
               name = excluded.name, generation = excluded.generation, revision = excluded.revision,
               removed = excluded.removed, sync_pending = 0
             WHERE (excluded.generation, excluded.removed, excluded.revision) >
                   (trainer_algorithms.generation, trainer_algorithms.removed, trainer_algorithms.revision)
                OR (trainer_algorithms.sync_pending = 1
                    AND (excluded.generation, excluded.removed, excluded.revision) =
                        (trainer_algorithms.generation, trainer_algorithms.removed, trainer_algorithms.revision))",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(change.case_name)
        .bind(change.name)
        .bind(change.notation)
        .bind(storage::utc_now())
        .bind(change.generation)
        .bind(change.revision)
        .bind(change.removed)
        .execute(&mut *tx)
        .await?;
    }
    // At the same generation, an explicit uncheck beats an offline check or import.
    for change in changes.case_progress {
        sqlx::query(
            "INSERT INTO trainer_case_progress (case_name, known, generation, revision, sync_pending)
             VALUES (?, ?, ?, ?, 0)
             ON CONFLICT(case_name) DO UPDATE SET
               known = excluded.known, generation = excluded.generation,
               revision = excluded.revision, sync_pending = 0
             WHERE (excluded.generation, NOT excluded.known, excluded.revision) >=
                   (trainer_case_progress.generation, NOT trainer_case_progress.known, trainer_case_progress.revision)",
        )
        .bind(change.case_name)
        .bind(change.known)
        .bind(change.generation)
        .bind(change.revision)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn save(pool: &SqlitePool, attempt: Completed) -> Result<()> {
    sqlx::query(
        "INSERT INTO trainer_attempts
         (id, case_set, case_name, mode, finished_at, setup, setup_auf, recognition_ns,
          execution_ns, m_pair_ms, move_count, inferred_m_slices, moves_json, algorithm_id, algorithm_notation)
         VALUES (?, 'pll', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(attempt.case_name)
    .bind(attempt.mode.as_str())
    .bind(attempt.finished_at)
    .bind(attempt.setup)
    .bind(i64::from(attempt.auf))
    .bind(attempt.recognition_ns)
    .bind(attempt.execution_ns)
    .bind(i64::from(attempt.m_pair_ms))
    .bind(attempt.moves.len() as i64)
    .bind(attempt.m_slices as i64)
    .bind(serde_json::to_string(&attempt.moves)?)
    .bind(attempt.algorithm_id)
    .bind(attempt.algorithm_notation)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Serialize, sqlx::FromRow)]
pub struct Drill {
    execution_ns: i64,
    recognition_ns: Option<i64>,
    finished_at: String,
}

#[derive(Serialize)]
pub struct Bin {
    start_ns: i64,
    end_ns: i64,
    count: usize,
}

#[derive(Serialize)]
pub struct Stats {
    recent: Vec<Drill>,
    histogram: Vec<Bin>,
    best_ns: Option<i64>,
    median_ns: Option<i64>,
    drill_count: usize,
    learn_count: i64,
    real_median_ns: Option<i64>,
    real_count: usize,
}

fn median(sorted: &[i64]) -> Option<i64> {
    let mid = sorted.len() / 2;
    sorted.get(mid).map(|&upper| {
        let lower = sorted[(sorted.len() - 1) / 2];
        lower + (upper - lower) / 2
    })
}

fn histogram(sorted: &[i64]) -> Vec<Bin> {
    let (Some(&min), Some(&max)) = (sorted.first(), sorted.last()) else {
        return Vec::new();
    };
    const HALF_SECOND: i64 = 500_000_000;
    let width = ((max - min) / (HALF_SECOND * 12) + 1) * HALF_SECOND;
    let start = min / width * width;
    let mut bins = (0..=((max - start) / width))
        .map(|index| Bin {
            start_ns: start + index * width,
            end_ns: start + (index + 1) * width,
            count: 0,
        })
        .collect::<Vec<_>>();
    for &time in sorted {
        bins[((time - start) / width) as usize].count += 1;
    }
    bins
}

pub async fn stats(pool: &SqlitePool, case: &str) -> Result<Stats> {
    let recent = sqlx::query_as(
        "SELECT execution_ns, recognition_ns, finished_at FROM trainer_attempts
         WHERE case_set = 'pll' AND case_name = ? AND execution_ns IS NOT NULL
         ORDER BY finished_at DESC, id DESC LIMIT 15",
    )
    .bind(case)
    .fetch_all(pool)
    .await?;
    let times: Vec<i64> = sqlx::query_scalar(
        "SELECT execution_ns FROM trainer_attempts
         WHERE case_set = 'pll' AND case_name = ? AND execution_ns IS NOT NULL ORDER BY execution_ns",
    ).bind(case).fetch_all(pool).await?;
    let learn_count = sqlx::query_scalar(
        "SELECT COUNT(*) FROM trainer_attempts WHERE case_set = 'pll' AND case_name = ? AND mode = 'learn'",
    ).bind(case).fetch_one(pool).await?;
    let real: Vec<i64> = sqlx::query_scalar(
        "SELECT p.execution_ns FROM solve_pll_results p JOIN solves s ON s.id = p.solve_id
         WHERE p.case_name = ? AND p.split_definition_version = ? AND p.execution_ns > 0
         AND s.deleted_at IS NULL AND s.penalty <> 'dnf' ORDER BY p.execution_ns",
    )
    .bind(case)
    .bind(i64::from(splits::VERSION))
    .fetch_all(pool)
    .await?;
    Ok(Stats {
        recent,
        histogram: histogram(&times),
        best_ns: times.first().copied(),
        median_ns: median(&times),
        drill_count: times.len(),
        learn_count,
        real_median_ns: median(&real),
        real_count: real.len(),
    })
}
