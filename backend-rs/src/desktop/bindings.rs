use anyhow::{Result, ensure};
use serde::Deserialize;
use sqlx::SqlitePool;
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub(super) struct Mapping {
    room: String,
    mapping: BTreeMap<String, Option<String>>,
}

pub(super) async fn init(db: &SqlitePool) -> Result<()> {
    sqlx::query("CREATE TABLE IF NOT EXISTS desktop_bindings(room TEXT NOT NULL,public_id TEXT NOT NULL,bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE, PRIMARY KEY(room,public_id))").execute(db).await?;
    Ok(())
}

pub(super) async fn store(db: &SqlitePool, input: Mapping) -> Result<()> {
    ensure!(input.room.starts_with("st-") && input.room.len() <= 128 && input.mapping.len() <= 64);
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    for (public, id) in input.mapping {
        sqlx::query("DELETE FROM desktop_bindings WHERE room=? AND public_id=?")
            .bind(&input.room)
            .bind(&public)
            .execute(&mut *tx)
            .await?;
        if let Some(id) = id {
            let inserted=sqlx::query("INSERT INTO desktop_bindings SELECT ?,?,id FROM bots WHERE id=? AND user_id='default' AND archived_at IS NULL").bind(&input.room).bind(&public).bind(id).execute(&mut *tx).await?;
            ensure!(inserted.rows_affected() == 1, "请选择可用的本机助手");
        }
    }
    tx.commit().await?;
    Ok(())
}

pub(super) async fn active(db: &SqlitePool, room: &str, public: &str) -> Result<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM desktop_bindings d JOIN bots b ON b.id=d.bot_id WHERE b.user_id='default' AND b.archived_at IS NULL AND d.room=? AND d.public_id=?)").bind(room).bind(public).fetch_one(db).await?)
}
