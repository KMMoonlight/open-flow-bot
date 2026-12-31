use super::*;
use crate::{agent::runtime::MAX_MEMORY_INJECTION_CHARS, services::memories::cosine};
#[derive(Default)]
pub struct Batch {
    pub body: String,
    pub selected: Vec<(String, i64)>,
}
pub async fn prepare(
    pool: &SqlitePool,
    c: &Arc<Config>,
    user: &str,
    bot: &str,
    team: &str,
    query: Option<&[f32]>,
) -> ApiResult<Option<Batch>> {
    let enabled = c.permits("memory_control", user);
    if !enabled && !store::managed(pool, user).await? {
        return Ok(None);
    }
    let mut batch = Batch::default();
    if !enabled {
        return Ok(Some(batch));
    }
    let service = MemoryService::new(pool.clone(), c.clone());
    service.init_memory(user, bot).await?;
    let mut tx = pool.begin().await?;
    if !store::prefs(&mut tx, user).await?.0 {
        return Ok(Some(batch));
    }
    let mut entries = store::effective(&mut tx, user, bot, team).await?;
    tx.commit().await?;
    if let Some(q) = query {
        let score = |rule: &Rule| {
            rule.row
                .embedding_json
                .as_deref()
                .and_then(|s| serde_json::from_str::<Vec<f32>>(s).ok())
                .map(|v| cosine(q, &v))
                .unwrap_or(0.)
        };
        entries.sort_by(|a, b| score(b).total_cmp(&score(a)));
    }
    let mut remaining = MAX_MEMORY_INJECTION_CHARS;
    for r in entries {
        let size = r.row.content.chars().count() + 1;
        if size > remaining || check_content(&r.row.content).is_err() {
            continue;
        }
        if batch.selected.len() >= 50 {
            break;
        }
        remaining -= size;
        batch.body.push_str(&r.row.content);
        batch.body.push('\n');
        batch.selected.push((r.row.id, r.revision));
    }
    Ok(Some(batch))
}
impl MemoryService {
    pub(crate) async fn scoped(&self, u: &str, b: &str) -> ApiResult<Vec<MemoryRow>> {
        self.init_memory(u, b).await?;
        let rows = store::effective(&mut *self.db.acquire().await?, u, b, "").await?;
        let enabled = self.config.permits("memory_control", u);
        Ok(rows
            .into_iter()
            .filter(|r| enabled || r.row.bot_id == b)
            .map(|r| r.row)
            .collect())
    }
    pub(crate) async fn find_managed(
        &self,
        u: &str,
        b: &str,
        q: &str,
        limit: usize,
    ) -> ApiResult<Vec<MemoryHit>> {
        let external = if self.provider.enabled() && self.config.permits("memory_control", u) {
            self.provider
                .search(u, b, q, limit)
                .await
                .unwrap_or_default()
        } else {
            vec![]
        };
        let mut hits = vec![];
        let needle = q.to_lowercase();
        for r in self.scoped(u, b).await? {
            if r.content.to_lowercase().contains(&needle) {
                let mut hit = MemoryHit::local(&r, None);
                if r.bot_id != b {
                    hit.source_conversation_id = None;
                }
                hits.push(hit);
            }
        }
        hits.sort_by_key(|hit| {
            external
                .iter()
                .position(|s| s == &hit.content)
                .unwrap_or(usize::MAX)
        });
        hits.truncate(limit);
        Ok(hits)
    }

    pub(crate) async fn legacy_change(
        &self,
        u: &str,
        b: &str,
        id: &str,
        content: Option<&str>,
    ) -> ApiResult<Option<MemoryRow>> {
        let mut tx = self.db.begin().await?;
        let old = match store::one(&mut tx, u, id).await {
            Ok(m) if m.row.bot_id == b => m,
            Ok(_) | Err(ApiError::NotFound(_)) => return Ok(None),
            Err(e) => return Err(e),
        };
        tx.commit().await?;
        let edit = MemoryEdit {
            id: Some(id.into()),
            bot_id: Some(b.into()),
            action: if content.is_some() { "edit" } else { "remove" }.into(),
            revision: Some(old.revision),
            content: content.map(str::to_string),
            confirm: Some(true),
            valid_from: old.valid_from,
            expires_at: old.expires_at,
            ..Default::default()
        };
        Ok(Some(self.commit_memory(u, None, &edit).await?))
    }

    pub async fn propose_patch(
        &self,
        u: &str,
        b: &str,
        needle: &str,
        content: &str,
        conv: &str,
    ) -> Result<Value, String> {
        if needle.trim().is_empty() {
            return Err("请选择一条记忆".into());
        }
        let r = self
            .propose(
                u,
                b,
                content,
                "conversation",
                Some(conv),
                Some(needle),
                None,
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(json!({"pending_confirmation":r.pending,"id":r.row.id}))
    }
}
