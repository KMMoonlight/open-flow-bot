use crate::{config::Config, db};
use serde_json::json;
use sqlx::SqlitePool;

#[derive(Clone, Copy)]
pub(crate) enum Alert {
    Job,
    Connection,
    Mcp,
    Delivery,
    Tokens,
    Cost,
}

impl Alert {
    fn content(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Job => (
                "alert.job",
                "计划连续运行失败",
                "请查看最近两次运行记录，修正计划后可手动运行一次。",
            ),
            Self::Connection => (
                "alert.connection",
                "服务授权需要更新",
                "请在服务与凭证中核对账号和访问权限。",
            ),
            Self::Mcp => (
                "alert.mcp",
                "服务连接异常",
                "请核对服务地址和凭证，更新后刷新工具。",
            ),
            Self::Delivery => (
                "alert.delivery",
                "投递需要核对",
                "原稿已保留。先核对目标回执，确认未送达后再试。",
            ),
            Self::Tokens => (
                "alert.budget",
                "当前任务的可用预算不足",
                "请核对账号和助手的每日预算，调整额度或等待重置后再继续。",
            ),
            Self::Cost => (
                "alert.cost",
                "模型余额不足",
                "请缩短请求或等待每日额度重置后再继续。",
            ),
        }
    }

    pub(crate) async fn set(
        self,
        pool: &SqlitePool,
        config: Option<&Config>,
        user: &str,
        target: &str,
        active: bool,
    ) {
        let (kind, title, body) = self.content();
        let result = self.change(pool, user, target, active).await;
        match result {
            Ok(Some(id)) => {
                if let Some(config) = config {
                    let (config, pool, user) = (config.clone(), pool.clone(), user.to_string());
                    let deep_link = match self {
                        Self::Job => format!("/jobs?runs={target}"),
                        Self::Connection | Self::Mcp => "/connections".to_owned(),
                        Self::Delivery => "/files/deliveries".to_owned(),
                        Self::Tokens | Self::Cost => "/settings".to_owned(),
                    };
                    tokio::spawn(async move {
                        let data = json!({"notification_id":id,"title":title,"body":body,"deep_link":deep_link});
                        super::push::notify_event_if_allowed(&config, &pool, &user, kind, data)
                            .await;
                    });
                }
            }
            Err(error) => tracing::warn!(%error,kind,"could not update account notification"),
            _ => {}
        }
    }

    async fn change(
        self,
        pool: &SqlitePool,
        user: &str,
        target: &str,
        active: bool,
    ) -> Result<Option<String>, sqlx::Error> {
        if active
            && super::notification_prefs::load(pool, user)
                .await?
                .is_muted(self.content().0)
        {
            return Ok(None);
        }
        db::notifications::change_alert(pool, user, target, active, self.content()).await
    }
}

pub(crate) async fn recover_deliveries(
    db: &SqlitePool,
    config: &Config,
) -> Result<(), sqlx::Error> {
    let rows = db::reports::uncertain_deliveries(db).await?;
    for (user, id) in rows {
        Alert::Delivery
            .set(db, Some(config), &user, &id, true)
            .await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn alerts_merge_until_recovery_and_respect_mute() {
        let dir = tempfile::TempDir::new().unwrap();
        let cfg = Config::build(dir.path().to_owned()).unwrap();
        let db = db::connect(&cfg).await.unwrap();
        let change = |active| Alert::Job.change(&db, "default", "one", active);
        let (first, second) = tokio::join!(change(true), change(true));
        let ids = [first.unwrap(), second.unwrap()];
        assert_eq!(ids.iter().flatten().count(), 1);
        let id = ids.into_iter().flatten().next().unwrap();
        assert!(
            db::notifications::get(&db, "other", &id)
                .await
                .unwrap()
                .is_none()
        );
        db::notifications::mark_read(&db, "default", &id)
            .await
            .unwrap();
        assert!(change(true).await.unwrap().is_none());
        change(false).await.unwrap();
        let resolved = db::notifications::get(&db, "default", &id)
            .await
            .unwrap()
            .unwrap();
        assert!(resolved.read_at.is_some());
        assert!(
            !db::notifications::mark_unread(&db, "default", &id)
                .await
                .unwrap()
        );
        let list = || db::notifications::list(&db, "default", false, None, 1, 0);
        assert!(list().await.unwrap().is_empty());
        let reopened = change(true).await.unwrap().unwrap();
        assert_ne!(reopened, id);
        sqlx::query("UPDATE notifications SET read_at=NULL,created_at='2099-01-01' WHERE id=?")
            .bind(&id)
            .execute(&db)
            .await
            .unwrap();
        assert_eq!(list().await.unwrap()[0].id, reopened);
        let activity = db::activity::unread(&db, "default", &[]).await.unwrap();
        assert_eq!(activity.len(), 1);
        assert_eq!(activity[0].id, reopened);
        db::settings::set(&db, "default", "notify_muted_types", "alert.delivery")
            .await
            .unwrap();
        assert!(
            Alert::Delivery
                .change(&db, "default", "doc", true)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            db::notifications::unread_count(&db, "default")
                .await
                .unwrap(),
            1
        );
    }
}
