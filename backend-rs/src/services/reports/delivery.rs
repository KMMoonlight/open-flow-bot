use super::*;
use sha2::{Digest, Sha256};

#[derive(Deserialize, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct DraftChange {
    pub action: String,
    pub revision: i64,
    pub target: Option<String>,
    pub files: Option<Vec<String>>,
    pub body: Option<String>,
}
pub(super) enum Receipt {
    Received(String),
    Absent,
    Unknown,
}
fn key(d: &ReportDraft) -> String {
    format!(
        "{:x}",
        Sha256::digest(format!("{}|{}|{}|{}", d.plan, d.start, d.end, d.target))
    )
}
fn editable(d: &ReportDraft) -> bool {
    matches!(d.state.as_str(), "draft" | "confirmed" | "failed")
}

impl Context {
    pub async fn draft(&self, device: &Device, id: &str, c: DraftChange) -> ApiResult<ReportDraft> {
        let u = &device.user_id;
        let action = c.action.as_str();
        if matches!(action, "edit" | "confirm" | "send") {
            self.allow(u, "report_delivery")?;
        }
        let payload = if matches!(action, "confirm" | "send") {
            let frozen: ReportDraft = store::get(&mut *self.db.acquire().await?, u, id).await?;
            if frozen.chat.is_none() || frozen.revision != c.revision || c.files.is_some() {
                return Err(store::changed());
            }
            self.package(u, &frozen).await?
        } else {
            vec![]
        };
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        if !db::devices::current_in(&mut tx, device).await? {
            return Err(ApiError::Unauthorized("请重新登录后查看投递记录".into()));
        }
        let mut d: ReportDraft = store::get(&mut tx, u, id).await?;
        if d.revision != c.revision || d.chat.is_none() && action != "reconcile" {
            return Err(store::changed());
        }
        if !matches!(action, "cancel" | "reconcile") {
            self.allow(u, "webdav_documents")?;
        }
        let mut remote = None;
        let mut request = None;
        match action {
            "edit" if !d.trial && editable(&d) => {
                let target = c.target.as_deref().unwrap_or(&d.target);
                let chat = d.chat.as_ref().ok_or_else(store::changed)?;
                let dest = link(&mut tx, u, target, "webdav").await?;
                if dest.bot_id != chat.bot {
                    return Err(store::changed());
                }
                if let Some(files) = c.files.as_ref() {
                    d.files = store::manifest(&mut tx, u, files).await?;
                }
                let body = c.body.ok_or_else(|| bad("请填写消息正文"))?;
                if body.trim().is_empty() || body.len() > 128_000 {
                    return Err(bad("请填写 128 KB 以内的正文"));
                }
                d.target = dest.id;
                d.target_revision = dest.revision;
                d.body = body;
                d.invalidate();
            }
            "cancel" if editable(&d) => {
                d.invalidate();
                d.state = "cancelled".into();
            }
            "confirm" | "send" if !d.trial => {
                if c.target.as_ref() != Some(&d.target) || c.body.is_some() {
                    return Err(store::changed());
                }
                let chat = d.chat.as_ref().ok_or_else(store::changed)?;
                let src = store::original(&mut tx, u, &chat.turn).await?;
                let dest = link(&mut tx, u, &d.target, "webdav").await?;
                let ids: Vec<_> = d.files.iter().map(|v| v.id.clone()).collect();
                if src.turn != chat.turn
                    || src.bot != dest.bot_id
                    || d.files != store::manifest(&mut tx, u, &ids).await?
                {
                    return Err(store::changed());
                }
                documents::root()?;
                let digest = documents::digest(&payload);
                if action == "send" && d.digest.as_ref() != Some(&digest) {
                    return Err(store::changed());
                }
                d.digest = Some(digest);
                remote = Some(dest.clone());
                if src.seq != d.source_revision || dest.revision != d.target_revision {
                    return Err(ApiError::Conflict(
                        "授权已更新，请保存本版后重新确认".into(),
                    ));
                }
                if action == "confirm" && matches!(d.state.as_str(), "draft" | "failed") {
                    if d.body.trim().is_empty() || d.body.len() > 128_000 {
                        return Err(bad("请编辑为 128 KB 以内的正文"));
                    }
                    d.approved_version = Some(d.revision);
                    d.confirmed_by = Some(device.id.clone());
                    d.confirmed_at = Some(db::now_iso());
                    d.state = "confirmed".into();
                    d.detail.clear();
                    d.revision += 1;
                    d.delivery_key = Some(key(&d));
                } else if action == "send"
                    && d.state == "confirmed"
                    && d.confirmed_by.as_deref() == Some(&device.id)
                    && d.approved_version == Some(d.revision - 1)
                    && d.delivery_key == Some(key(&d))
                {
                    d.revision += 1;
                    d.state = "sending".into();
                    request = Some(false);
                } else {
                    return Err(store::changed());
                }
            }
            "reconcile" if d.state == "uncertain" => {
                let dest: ReportLink = store::get(&mut tx, u, &d.target).await?;
                if dest.kind == "webdav" {
                    self.allow(u, "webdav_documents")?;
                    remote = Some(link(&mut tx, u, &d.target, "webdav").await?);
                }
                request = Some(true);
            }
            _ => return Err(store::changed()),
        }
        store::save(&mut tx, u, &d).await?;
        log(&mut tx, u, Some(&device.id), id, action, d.revision).await?;
        tx.commit().await?;
        let Some(check) = request else {
            if action == "cancel" {
                crate::services::alerts::Alert::Delivery
                    .set(&self.db, Some(&self.config), u, id, false)
                    .await;
            }
            return Ok(d);
        };
        let key = d.delivery_key.as_deref().ok_or_else(store::changed)?;
        let real = remote.is_some();
        let r = if let Some(dest) = remote {
            self.remote_receipt(u, &dest, &d, payload, check).await
        } else {
            match store::local_receipt(&self.db, u, key).await {
                Ok(Some(r)) => Receipt::Received(r),
                Ok(None) => Receipt::Absent,
                Err(_) => Receipt::Unknown,
            }
        };
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let current: ReportDraft = store::get(&mut tx, u, id).await?;
        if current.revision != d.revision {
            return Err(store::changed());
        }
        match r {
            Receipt::Received(receipt) => {
                d.receipt = Some(receipt);
                d.state = "sent".into();
                d.detail = if real {
                    "文档已写入并读回核对"
                } else {
                    "模拟群已接收"
                }
                .into();
            }
            Receipt::Absent => {
                d.state = "failed".into();
                d.detail = if real {
                    "原稿已保留，请核对目录写入权限后重试"
                } else {
                    "模拟群未接收此记录"
                }
                .into();
            }
            Receipt::Unknown => {
                d.state = "uncertain".into();
                d.detail = if real {
                    "待核对文档回执，可重新连接后查询"
                } else {
                    "等待核对模拟群回执"
                }
                .into();
            }
        }
        d.revision += 1;
        store::save(&mut tx, u, &d).await?;
        log(&mut tx, u, Some(&device.id), id, &d.state, d.revision).await?;
        tx.commit().await?;
        crate::services::alerts::Alert::Delivery
            .set(
                &self.db,
                Some(&self.config),
                u,
                id,
                d.state == "uncertain" || d.chat.is_some() && d.state != "sent",
            )
            .await;
        Ok(d)
    }
}
