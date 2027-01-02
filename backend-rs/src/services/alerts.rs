use crate::db;
use sqlx::SqlitePool;

#[derive(Clone, Copy)]
pub(crate) enum Alert {
    Job,
    Mcp,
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
            Self::Mcp => (
                "alert.mcp",
                "服务连接异常",
                "请核对服务地址和凭证，更新后刷新工具。",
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

    pub(crate) async fn set(self, pool: &SqlitePool, user: &str, target: &str, active: bool) {
        if let Err(error) = self.change(pool, user, target, active).await {
            tracing::warn!(%error,kind=self.content().0,"could not update account notification");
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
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
        db::settings::set(&db, "default", "notify_muted_types", "alert.mcp")
            .await
            .unwrap();
        assert!(
            Alert::Mcp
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
