use super::*;

fn weekday(s: &str) -> Option<&str> {
    [
        "周一", "周二", "周三", "周四", "周五", "周六", "周日", "周天",
    ]
    .into_iter()
    .find(|w| s.contains(w))
}
fn subject(s: &str, day: &str) -> String {
    s.replace(day, "")
        .replace("每", "")
        .replace("改为", "")
        .replace("改成", "")
        .trim()
        .to_owned()
}
fn correction<'a>(s: &mut String, rows: &'a [Rule]) -> Option<&'a Rule> {
    let next = weekday(s)?;
    let key = subject(s, next);
    let mut same = rows.iter().filter(|r| {
        !r.pending
            && weekday(&r.row.content)
                .is_some_and(|d| d != next && (key.is_empty() || subject(&r.row.content, d) == key))
    });
    let r = same.next()?;
    if same.next().is_some() {
        return None;
    }
    if key.is_empty() {
        *s = r.row.content.replace(weekday(&r.row.content)?, next)
    }
    Some(r)
}
impl MemoryService {
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn propose(
        &self,
        u: &str,
        b: &str,
        raw: &str,
        source: &str,
        conv: Option<&str>,
        replace: Option<&str>,
        expires: Option<&str>,
    ) -> ApiResult<Rule> {
        let end = date(expires)?;
        if end.as_ref().is_some_and(|t| t <= &crate::db::now_iso()) {
            return Err(ApiError::BadRequest("请选择将来的到期时间".into()));
        }
        let mut content = text(raw)?;
        self.init_memory(u, b).await?;
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let rows = store::all(&mut tx, u, Some(b)).await?;
        let previous = if let Some(needle) = replace {
            let mut hits = rows
                .iter()
                .filter(|item| !item.pending && item.row.content.contains(needle));
            let old = hits.next().ok_or_else(store::missing)?;
            if hits.next().is_some() {
                return Err(store::stale());
            }
            Some(old)
        } else {
            correction(&mut content, &rows)
        };
        let explicit = source == "manual" && conv.is_none();
        if !explicit && store::suppressed(&mut tx, u, b, &fingerprint(&content)).await? {
            return Err(ApiError::Conflict("此偏好已由用户更新".into()));
        }
        if let Some(item) = rows.iter().find(|r| r.row.content == content) {
            if explicit && end != item.expires_at {
                return Err(ApiError::Conflict(
                    "已保存这条偏好，可在记忆中调整期限".into(),
                ));
            }
            return store::one(&mut tx, u, &item.row.id).await;
        }
        if rows.len() >= 1000 {
            return Err(ApiError::Conflict(
                "已保存 1000 条，请整理后继续添加".into(),
            ));
        }
        let mut item = new_rule(
            u,
            b,
            content,
            if source == "manual" && conv.is_some() {
                "conversation"
            } else {
                source
            },
            conv,
            !explicit || previous.is_some(),
        );
        item.expires_at = end;
        if let Some(old) = previous {
            item.replaces_id = Some(old.row.id.clone());
            item.replaces_revision = Some(old.revision);
        }
        store::save(&mut tx, &item, &[], None).await?;
        if self.provider.enabled() && !item.pending {
            store::enqueue(&mut tx, &item.row, "add").await?
        }
        tx.commit().await?;
        if !item.pending {
            self.schedule(&item);
        }
        Ok(item)
    }

    pub(super) async fn commit_memory(
        &self,
        user: &str,
        device: Option<&str>,
        e: &MemoryEdit,
    ) -> ApiResult<MemoryRow> {
        let id = e.id.as_deref().ok_or_else(store::missing)?;
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let mut m = store::one(&mut tx, user, id).await?;
        if e.bot_id.as_ref().is_some_and(|b| b != &m.row.bot_id) {
            return Err(store::missing());
        }
        if e.revision != Some(m.revision) {
            return Err(store::stale());
        }
        let b = m.row.bot_id.clone();
        if e.action == "remove" {
            store::suppress(&mut tx, &m.row, &fingerprint(&m.row.content)).await?;
            if !m.pending
                && (self.provider.enabled()
                    || store::has_mirror(&mut tx, id).await?
                    || store::pending(&mut tx, user)
                        .await?
                        .iter()
                        .any(|j| j.memory_id == id))
            {
                store::enqueue(&mut tx, &m.row, "delete").await?;
            }
            store::remove(&mut tx, &m.row).await?;
            audit::record_scoped(
                &mut *tx,
                device,
                Some(user),
                Some(&b),
                "memory.deleted",
                Some(id),
                json!({"revision":m.revision}),
            )
            .await?;
            self.clear_legacy(&m.row)?;
            tx.commit().await?;
            self.sync_later(user);
            return Ok(m.row);
        }
        let input = text(e.content.as_deref().unwrap_or(&m.row.content))?;
        let replaces = m.replaces_id.clone();
        let pending = m.pending;
        if (pending || input != m.row.content || replaces.is_some()) && e.confirm != Some(true) {
            return Err(ApiError::Conflict("请确认本次替换的内容和范围".into()));
        }
        let source = m.row.source_conversation_id.clone();
        if let Some(target) = replaces {
            let old = store::one(&mut tx, user, &target).await?;
            if old.row.bot_id != b || old.pending || Some(old.revision) != m.replaces_revision {
                return Err(store::stale());
            }
            store::remove(&mut tx, &m.row).await?;
            m = old;
        }
        let grants = e.scope.clone().unwrap_or_default();
        if grants.len() > 64
            || (!self.config.teams_for(user) && grants.iter().any(|g| !g.team_id.is_empty()))
        {
            return Err(ApiError::BadRequest("请核对共享范围和群成员".into()));
        }
        if !grants.is_empty() && e.confirm != Some(true) {
            return Err(store::stale());
        }
        let start = date(e.valid_from.as_deref())?;
        let end = date(e.expires_at.as_deref())?;
        if start
            .as_ref()
            .zip(end.as_ref())
            .is_some_and(|(a, b)| a >= b)
        {
            return Err(ApiError::BadRequest("请将到期时间设在生效时间之后".into()));
        }
        store::remember_origin(&mut tx, &m, None).await?;
        let changed = m.row.content != input;
        let old = m.row.clone();
        if changed {
            store::suppress(&mut tx, &old, &fingerprint(&old.content)).await?;
            m.row.embedding_json = None;
            m.row.embedding_model = None;
        }
        let just_added = m.pending;
        m.row.source = if pending {
            "confirmed"
        } else if changed {
            "correction"
        } else {
            "scope"
        }
        .into();
        m.row.source_conversation_id = source;
        m.row.content = input;
        m.row.updated_at = now_iso();
        m.revision += 1;
        m.confirmed_at = Some(m.row.updated_at.clone());
        m.pending = false;
        m.replaces_id = None;
        m.replaces_revision = None;
        m.valid_from = start;
        m.expires_at = end;
        store::save(&mut tx, &m, &grants, device).await?;
        if self.provider.enabled() || store::has_mirror(&mut tx, &m.row.id).await? {
            store::enqueue(&mut tx, &m.row, if just_added { "add" } else { "update" }).await?;
        }
        audit::record_scoped(
            &mut *tx,
            device,
            Some(user),
            Some(&b),
            "memory.confirmed",
            Some(&m.row.id),
            json!({"revision":m.revision,"recipients":grants.len()}),
        )
        .await?;
        if changed {
            self.clear_legacy(&old)?;
        }
        tx.commit().await?;
        self.schedule(&m);
        Ok(m.row)
    }

    fn clear_legacy(&self, row: &MemoryRow) -> ApiResult<()> {
        let file = self.config.memory_path_for_bot(&row.bot_id);
        if std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file() && m.len() < 128 * 1024) {
            MemoryStore::new(file, None)
                .remove_exact(&row.content)
                .map_err(ApiError::internal)?;
        }
        Ok(())
    }
}
