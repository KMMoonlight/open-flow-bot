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
        let payload = if matches!(action, "confirm" | "send") {
            let frozen: ReportDraft = store::get(&mut *self.db.acquire().await?, u, id).await?;
            if frozen.revision != c.revision || c.files.is_some() {
                return Err(store::changed());
            }
            self.package(u, &frozen).await?
        } else {
            vec![]
        };
        if matches!(action, "confirm" | "send") {
            self.allow(u, "report_delivery")?;
        }
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        if !db::devices::current_in(&mut tx, device).await? {
            return Err(ApiError::Unauthorized("请重新登录后查看周报".into()));
        }
        let mut d: ReportDraft = store::get(&mut tx, u, id).await?;
        if d.revision != c.revision {
            return Err(store::changed());
        }
        if !matches!(action, "cancel" | "reconcile") {
            if d.chat.is_some() {
                self.allow(u, "webdav_documents")?;
            } else {
                self.enabled(u)?;
            }
        }
        let mut remote = None;
        let mut request = None;
        match action {
            "edit" | "regenerate" if editable(&d) => {
                let target = c.target.as_deref().unwrap_or(&d.target);
                let (source, dest) = if let Some(ref chat) = d.chat {
                    if action != "edit" {
                        return Err(store::changed());
                    }
                    let dest = link(&mut tx, u, target, "webdav").await?;
                    if dest.bot_id != chat.bot {
                        return Err(store::changed());
                    }
                    if let Some(files) = c.files.as_ref() {
                        d.files = store::manifest(&mut tx, u, files).await?;
                    }
                    (None, dest)
                } else {
                    let (src, dest) = pair(&mut tx, u, &d.source, target).await?;
                    if c.files.is_some() {
                        return Err(store::changed());
                    }
                    (Some(src), dest)
                };
                if dest.kind == "webdav" {
                    self.allow(u, "webdav_documents")?;
                }
                let body = if action == "regenerate" {
                    let p: ReportPlan = store::get(&mut tx, u, &d.plan).await?;
                    plan::render(
                        &p,
                        source.as_ref().ok_or_else(store::missing)?,
                        &d.pulls,
                        at(&d.start)?,
                        at(&d.end)?,
                    )?
                } else {
                    c.body.ok_or_else(|| bad("请填写消息正文"))?
                };
                if body.trim().is_empty() || body.len() > 128_000 {
                    return Err(bad("请填写 128 KB 以内的正文"));
                }
                d.target = dest.id;
                if let Some(src) = source {
                    d.source_revision = src.revision;
                }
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
                let (source_rev, dest) = if let Some(ref chat) = d.chat {
                    let src = store::original(&mut tx, u, &chat.turn).await?;
                    let dest = link(&mut tx, u, &d.target, "webdav").await?;
                    let ids: Vec<_> = d.files.iter().map(|v| v.id.clone()).collect();
                    if src.turn != chat.turn
                        || src.bot != dest.bot_id
                        || d.files != store::manifest(&mut tx, u, &ids).await?
                    {
                        return Err(store::changed());
                    }
                    (src.seq, dest)
                } else {
                    let (src, dest) = pair(&mut tx, u, &d.source, &d.target).await?;
                    (src.revision, dest)
                };
                if dest.kind == "webdav" {
                    self.allow(u, "webdav_documents")?;
                    documents::root()?;
                    let digest = documents::digest(&payload);
                    if action == "send" && d.digest.as_ref() != Some(&digest) {
                        return Err(store::changed());
                    }
                    d.digest = Some(digest);
                    remote = Some(dest.clone());
                }
                if source_rev != d.source_revision || dest.revision != d.target_revision {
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
        let Some(check) = request else { return Ok(d) };
        let key = d.delivery_key.as_deref().ok_or_else(store::changed)?;
        let real = remote.is_some();
        let r = if let Some(dest) = remote {
            self.remote_receipt(u, &dest, &d, payload, check).await
        } else {
            self.inbox(u, &d, key, check).await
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
                if d.chat.is_none() {
                    let mut p: ReportPlan = store::get(&mut tx, u, &d.plan).await?;
                    if p.delivered_to.as_ref().is_none_or(|last| last < &d.end) {
                        p.delivered_to = Some(d.end.clone());
                        store::save(&mut tx, u, &p).await?;
                    }
                }
            }
            Receipt::Absent => {
                d.state = "failed".into();
                d.detail = if real {
                    "原稿已保留，请核对目录写入权限后重试"
                } else {
                    "模拟群确认本条尚待投递，可重新确认"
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
        Ok(d)
    }
    async fn inbox(&self, u: &str, d: &ReportDraft, key: &str, check: bool) -> Receipt {
        if let Some(host) = fixture() {
            let Ok(client) = github::client() else {
                return Receipt::Unknown;
            };
            let url = format!("{host}/mock-inbox/{key}");
            let request = if check {
                client.get(url)
            } else {
                client.post(url).json(&serde_json::json!({
                "receive_id":d.target,"content":d.body,"uuid":key,"msg_type":"text","approved_version":d.approved_version,
            }))
            };
            let Ok(res) = request.send().await else {
                return Receipt::Unknown;
            };
            if res.status().as_u16() == 422 {
                return Receipt::Absent;
            }
            if res.status().as_u16() == 200 {
                if let Some(value) = res
                    .headers()
                    .get("x-mock-receipt")
                    .and_then(|h| h.to_str().ok())
                    .filter(|s| !s.is_empty() && s.len() < 128)
                {
                    return Receipt::Received(value.to_owned());
                }
            }
            return Receipt::Unknown;
        }
        if check {
            match store::local_receipt(&self.db, u, key).await {
                Ok(Some(r)) => Receipt::Received(r),
                Ok(None) => Receipt::Absent,
                Err(_) => Receipt::Unknown,
            }
        } else {
            match store::local_send(&self.db, u, d, key).await {
                Ok(r) => Receipt::Received(r),
                Err(_) => Receipt::Unknown,
            }
        }
    }
}
