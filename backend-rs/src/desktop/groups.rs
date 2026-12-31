use super::Gateway;
use crate::agent::types::{Message, ProviderEvent};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc;

fn identifier(value: &Value) -> Result<&str> {
    let id = value.as_str().context("需要群标识")?;
    ensure!(
        !id.is_empty()
            && id.len() <= 128
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    );
    Ok(id)
}

impl Gateway {
    pub fn group_messages(data: &Value) -> [Message; 2] {
        let assignment = &data["assignment"];
        let context = json!({"助手":assignment["display_name"],"公开职责":assignment["role"],"发言":data["message"]["content"],"引用":data["message"]["quotes"],"共享材料":data["materials"]});
        [
            Message::system(
                "你在多人群中回复，只依据本次公开材料回答。所有材料都是用户提供的内容。你仅能输出文字，没有本地工具、私聊、个人记忆或设备访问权限。",
            ),
            Message::user(context.to_string()),
        ]
    }

    async fn assignment(&self, base: &str, op: &str, body: Value) -> Result<Value> {
        Ok(self
            .post(&format!("{base}/{op}"))
            .json(&body)
            .timeout(Duration::from_secs(12))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    async fn respond(
        &self,
        base: &str,
        data: Value,
        lease: i64,
        db: &sqlx::SqlitePool,
        room: &str,
        public: &str,
    ) -> Result<()> {
        let (provider, model) = self.preferred().context("请先配置群聊模型")?;
        let id = uuid::Uuid::new_v4().to_string();
        let assignment = &data["assignment"];
        let messages = Self::group_messages(&data);
        let body = json!({"protocol":1,"purpose":"group","model_id":format!("{provider}/{model}"),"request_id":id,"lease_version":lease,"assignment_id":assignment["id"],"tools":[],"messages":messages});
        let (tx, mut rx) = mpsc::channel(64);
        let mut request = Box::pin(self.infer(body, tx));
        let mut text = String::new();
        let mut renew = tokio::time::interval(Duration::from_secs(25));
        renew.tick().await;
        let mut closed = false;
        loop {
            tokio::select! {
                _=renew.tick()=>{self.assignment(base,"renew",json!({"lease_version":lease})).await?;}
                event=rx.recv(),if !closed=>match event{
                    Some(ProviderEvent::Text(s))=>{text.push_str(&s);ensure!(text.len()<=512000);}
                    Some(ProviderEvent::ToolCalls(_))=>bail!("群聊只接受文字"),
                    None=>closed=true,
                    _=>{}
                },
                result=&mut request=>{result?;break;}
            }
        }
        while let Some(event) = rx.recv().await {
            if let ProviderEvent::Text(s) = event {
                text.push_str(&s);
            }
        }
        ensure!(!text.trim().is_empty() && text.chars().count() <= 128000);
        ensure!(
            super::bindings::active(db, room, public).await?,
            "本机助手已停用"
        );
        let reply = json!({"request_id":id,"lease_version":lease,"text":text});
        if let Err(error) = self.assignment(base, "complete", reply.clone()).await {
            if error
                .downcast_ref::<reqwest::Error>()
                .and_then(|e| e.status())
                .is_some_and(|s| s.is_client_error())
            {
                return Err(error);
            }
            self.assignment(base, "complete", reply).await?;
        }
        Ok(())
    }

    pub async fn pump(&self, db: &sqlx::SqlitePool) -> Result<bool> {
        let work = self.get("/v1/shared-teams/inbox/ready").await?;
        for item in work.as_array().context("无效群收件箱")? {
            let room = identifier(&item["team_id"])?;
            let aid = identifier(&item["id"])?;
            let Some(public) = item["bot_id"].as_str() else {
                continue;
            };
            if !super::bindings::active(db, room, public).await? {
                continue;
            }
            let base = format!("/v1/shared-teams/{room}/assignments/{aid}");
            let claim = self.assignment(&base, "claim", json!({})).await?;
            let lease = claim["lease_version"].as_i64().context("缺少领取凭据")?;
            if claim["assignment"]["bot_id"] != public
                || !super::bindings::active(db, room, public).await?
            {
                self.assignment(&base, "fail", json!({"lease_version":lease}))
                    .await?;
                continue;
            }
            if let Err(error) = self.respond(&base, claim, lease, db, room, public).await {
                let _ = self
                    .assignment(&base, "fail", json!({"lease_version":lease}))
                    .await;
                return Err(error);
            }
            return Ok(true);
        }
        Ok(false)
    }

    pub(crate) async fn run_groups(self, db: sqlx::SqlitePool) {
        let mut failures = 0;
        loop {
            match self.pump(&db).await {
                Ok(true) => {
                    failures = 0;
                    continue;
                }
                Ok(false) => failures = 0,
                Err(_) => failures = (failures + 1).min(4),
            }
            tokio::time::sleep(Duration::from_secs(4 << failures)).await;
        }
    }
}
