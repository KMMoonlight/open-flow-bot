use crate::error::{ApiError, ApiResult};
use sqlx::SqlitePool;
use tokio::sync::{Mutex, MutexGuard};
static LOCKS: std::sync::LazyLock<Vec<Mutex<()>>> =
    std::sync::LazyLock::new(|| (0..257).map(|_| Mutex::new(())).collect());

pub(crate) async fn lock(user: &str) -> MutexGuard<'static, ()> {
    let stripe = user
        .bytes()
        .fold(0usize, |h, b| (h * 31 + usize::from(b)) % LOCKS.len());
    LOCKS[stripe].lock().await
}
pub(crate) async fn reserve(
    db: &SqlitePool,
    user: &str,
    quota: i64,
    digest: &str,
    len: usize,
) -> ApiResult<MutexGuard<'static, ()>> {
    let guard = lock(user).await;
    let quota = crate::db::account_limits::storage_limit(db, user, quota).await?;
    if quota > 0 && !crate::db::files::exists_with_digest(db, user, digest).await? {
        let used = crate::db::files::used_bytes(db, user).await?;
        if used.saturating_add(len as i64) > quota {
            return Err(ApiError::PayloadTooLarge(format!(
                "账号文件已用 {used} / {quota} 字节，请整理文件后继续。"
            )));
        }
    }
    Ok(guard)
}
