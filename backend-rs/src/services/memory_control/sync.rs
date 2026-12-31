use super::*;
use std::sync::LazyLock;
use tokio::sync::Mutex;
static LOCKS: LazyLock<Vec<Mutex<()>>> =
    LazyLock::new(|| (0..64).map(|_| Mutex::new(())).collect());

impl MemoryService {
    pub(super) fn sync_later(&self, u: &str) {
        if self.provider.enabled() {
            let service = self.clone();
            let user = u.to_string();
            tokio::spawn(async move {
                let _ = service.flush(&user).await;
            });
        }
    }
    pub(super) fn schedule(&self, r: &Rule) {
        self.sync_later(&r.row.user_id);
        if self.embeddings_configured() && r.row.embedding_json.is_none() {
            let svc = self.clone();
            let row = r.row.clone();
            let v = r.revision;
            tokio::spawn(async move {
                let _ = svc.vector(&row, v).await;
            });
        }
    }
    async fn vector(&self, row: &MemoryRow, v: i64) -> ApiResult<bool> {
        let Ok(vector) = self.embed(&row.content).await else {
            return Ok(false);
        };
        let raw = serde_json::to_string(&vector).map_err(ApiError::internal)?;
        store::set_vector(&self.db, row, v, &raw, &self.config.embedding_model).await?;
        Ok(true)
    }
    pub(super) async fn reindex(&self, u: &str) -> ApiResult<usize> {
        let rows = store::all(&mut *self.db.acquire().await?, u, None).await?;
        let mut changed = 0;
        let now = now_iso();
        for r in rows {
            if !r.pending
                && r.expires_at.as_ref().is_none_or(|t| t > &now)
                && (!self.embeddings_configured() || self.vector(&r.row, r.revision).await?)
            {
                changed += 1
            }
        }
        Ok(changed)
    }
    pub(super) async fn flush(&self, u: &str) -> ApiResult<usize> {
        if !self.provider.enabled() {
            return Ok(0);
        }
        let _guard = LOCKS[Sha256::digest(u.as_bytes())[0] as usize % LOCKS.len()]
            .lock()
            .await;
        let queue = store::pending(&mut *self.db.acquire().await?, u).await?;
        let mut done = 0;
        for op in queue.into_iter().take(50) {
            if db::users::profile(&self.db, u).await?.is_none() {
                break;
            }
            let b = &op.bot_id;
            let id = &op.memory_id;
            let result = if op.action == "delete" {
                self.provider.delete(u, b, id).await
            } else {
                let Ok(r) = store::one(&mut *self.db.acquire().await?, u, id).await else {
                    continue;
                };
                if r.pending || r.row.bot_id != *b {
                    continue;
                }
                if r.expires_at.is_some_and(|t| t <= now_iso()) {
                    self.provider.delete(u, b, id).await
                } else if op.action == "add" {
                    self.provider
                        .add(u, b, id, &r.row.content, &r.row.source)
                        .await
                } else {
                    self.provider.update(u, b, id, &r.row.content).await
                }
            };
            if result.is_ok() {
                store::settled(&self.db, &op.receipt).await?;
                done += 1;
            } else {
                break;
            }
        }
        Ok(done)
    }
    pub fn start_sync(&self) {
        if !self.provider.enabled() {
            return;
        }
        let svc = self.clone();
        tokio::spawn(async move {
            let mut timer = tokio::time::interval(std::time::Duration::from_secs(60));
            timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                timer.tick().await;
                let _ = store::expire(&svc.db).await;
                if let Ok(users) = store::waiting_users(&svc.db).await {
                    for u in users {
                        let _ = svc.flush(&u).await;
                    }
                }
            }
        });
    }
}
