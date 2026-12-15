use std::{path::Path, time::Duration};

use anyhow::{Context, Result};
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};
use uuid::Uuid;

use crate::{
    protocol::{self, Reading},
    smart_timer::Completed,
};

const SESSION: &str = "00000000-0000-4000-8000-000000000001";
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
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO solves (id, session_id, created_at, duration_ns, timing_source, updated_at) \
                 VALUES (?, ?, ?, ?, 'manual', ?) ON CONFLICT(id) DO NOTHING",
    )
    .bind(&solve.id)
    .bind(SESSION)
    .bind(&solve.created_at)
    .bind(solve.duration_ns)
    .bind(utc_now())
    .execute(&mut *tx)
    .await?;
    let stored = sqlx::query_as::<_, Solve>(
        "SELECT id, created_at, duration_ns FROM solves \
        WHERE id = ? AND session_id = ? AND timing_source = 'manual' AND deleted_at IS NULL",
    )
    .bind(&solve.id)
    .bind(SESSION)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(stored.as_ref() == Some(solve))
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct SavedSolve {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub solve: Solve,
    pub timing_source: String,
}

pub async fn recent(pool: &SqlitePool) -> Result<Vec<SavedSolve>> {
    Ok(sqlx::query_as(
        "SELECT id, created_at, duration_ns, timing_source FROM solves \
        WHERE session_id = ? AND deleted_at IS NULL ORDER BY created_at DESC, id DESC LIMIT 12",
    )
    .bind(SESSION)
    .fetch_all(pool)
    .await?)
}

pub async fn save_smart(pool: &SqlitePool, stream: &str, solve: Completed) -> Result<()> {
    let id = Uuid::new_v4().to_string();
    let created = chrono::DateTime::parse_from_rfc3339(&solve.finished_at)?
        .with_timezone(&Utc)
        .to_rfc3339_opts(SecondsFormat::Millis, true);
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO solves (id, session_id, cube_id, created_at, duration_ns, scramble, timing_source, \
        updated_at, initial_facelets, final_facelets, telemetry_complete, missing_move_count, cube_stream_id, protocol_version) \
        VALUES (?, ?, ?, ?, ?, ?, 'smart_cube', ?, ?, ?, 1, 0, ?, ?)")
        .bind(&id).bind(SESSION).bind(CUBE).bind(created).bind(solve.duration_ns).bind(solve.scramble)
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
    tx.commit().await?;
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
        let turn = RecordedMove {
            notation: "R'",
            counter: 1,
            interval_ms: 500,
            host_ns: 2_000_000_000,
            received_at: utc.into(),
            packet_id,
            recovered: false,
            facelets_after: Facelets::solved(),
        };
        let completed = |packet_id| Completed {
            scramble: "R".into(),
            started: initial,
            ended: Facelets::solved(),
            duration_ns: 500_000_000,
            finished_at: utc.into(),
            moves: vec![RecordedMove {
                packet_id,
                ..turn.clone()
            }],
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
            "SELECT notation, packet_id, facelets_after FROM solve_moves WHERE solve_id = ?",
        )
        .bind(&rows[0].solve.id)
        .fetch_one(&pool)
        .await?;
        assert_eq!(
            stored,
            ("R'".into(), packet_id, Facelets::solved().to_string())
        );
        Ok(())
    }

    #[tokio::test]
    async fn database_reopens_and_duplicate_saves_are_idempotent() -> Result<()> {
        let path = std::env::temp_dir().join(format!("kaim-test-{}.sqlite3", Uuid::new_v4()));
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
