use super::*;
impl MemoryService {
    pub(super) fn schedule(&self, r: &Rule) {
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
}
