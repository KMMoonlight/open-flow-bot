use crate::{
    auth::Device,
    db::now_iso,
    error::{ApiError, ApiResult},
    services::model_budget::Policy,
};
use serde::Serialize;
use sqlx::{SqliteConnection, SqlitePool};

#[derive(sqlx::FromRow, Serialize)]
pub(crate) struct Receipt {
    pub user_id: String,
    pub request_id: String,
    pub model_id: String,
    pub status: String,
    pub settlement: String,
    pub cancel_requested: bool,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub estimated: bool,
    pub amount_micros: i64,
    pub created_at: String,
    pub finished_at: Option<String>,
    pub adjusted_at: Option<String>,
    pub adjusted_by: Option<String>,
    #[sqlx(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_due_at: Option<String>,
    #[serde(skip)]
    pub device_id: String,
    #[serde(skip)]
    pub request_hash: String,
    #[serde(skip)]
    charge_id: String,
    #[serde(skip)]
    price_input: i64,
    #[serde(skip)]
    price_output: i64,
}

pub(crate) async fn receipt(
    db: &mut SqliteConnection,
    user: &str,
    id: &str,
) -> ApiResult<Option<Receipt>> {
    Ok(
        sqlx::query_as("SELECT * FROM inference_requests WHERE user_id=? AND request_id=?")
            .bind(user)
            .bind(id)
            .fetch_optional(db)
            .await?,
    )
}

pub(crate) async fn cancel(db: &mut SqliteConnection, device: &Device, id: &str) -> ApiResult<()> {
    sqlx::query("UPDATE inference_requests SET cancel_requested=1 WHERE user_id=? AND device_id=? AND request_id=? AND status='running' AND cancel_requested=0")
        .bind(&device.user_id).bind(&device.id).bind(id).execute(db).await?;
    Ok(())
}

pub(crate) async fn allowed(
    db: &mut SqliteConnection,
    device: &Device,
    per_user: usize,
) -> ApiResult<()> {
    let per_user: i64 = sqlx::query_scalar(
        "SELECT COALESCE(q.concurrency, ?) FROM users u JOIN devices d ON d.user_id=u.id
         LEFT JOIN user_quotas q ON q.user_id=u.id
         WHERE u.id=? AND d.id=? AND d.token_hash=? AND u.disabled_at IS NULL AND d.revoked_at IS NULL")
        .bind(per_user as i64)
        .bind(&device.user_id).bind(&device.id).bind(&device.token_hash)
        .fetch_optional(&mut *db).await?
        .ok_or_else(|| ApiError::Unauthorized("设备授权已失效，请重新登录".into()))?;
    let (instance, user, this): (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER(WHERE user_id=?), count(*) FILTER(WHERE device_id=?)
         FROM inference_requests WHERE status='running'",
    )
    .bind(&device.user_id)
    .bind(&device.id)
    .fetch_one(db)
    .await?;
    if instance >= 128 || user >= per_user || this >= 4 {
        return Err(ApiError::TooManyRequests(
            "正在推理的请求已满，请稍后重试".into(),
        ));
    }
    Ok(())
}

pub(crate) struct Reservation<'a> {
    pub device: &'a Device,
    pub request_id: &'a str,
    pub request_hash: &'a str,
    pub model_id: &'a str,
    pub provider: &'a str,
    pub model: &'a str,
    pub assignment_id: Option<&'a str>,
    pub lease_version: Option<i64>,
    pub policy: Policy,
    pub input_bound: i64,
    pub output_bound: i64,
}

fn amount(policy: Policy, input: i64, output: i64) -> i64 {
    if (policy.input == 0 && policy.output == 0) || (input == 0 && output == 0) {
        0
    } else {
        policy.cost(input, output)
    }
}

pub(crate) async fn reserve(db: &mut SqliteConnection, r: Reservation<'_>) -> ApiResult<String> {
    let charge = uuid::Uuid::new_v4().simple().to_string();
    let hold = amount(r.policy, r.input_bound, r.output_bound);
    if !super::reserve(&mut *db, &r.device.user_id, &charge, hold, r.policy.daily).await? {
        return Err(ApiError::TooManyRequests(
            "本次请求所需额度超过今日余额，可缩短上下文或在 UTC 零点后继续".into(),
        ));
    }
    sqlx::query("INSERT INTO inference_requests(user_id,request_id,device_id,request_hash,charge_id,
        model_id,provider,model,assignment_id,lease_version,status,settlement,price_input,price_output,
        amount_micros,token_hold,created_at) VALUES(?,?,?,?,?,?,?,?,?,?,'running','reserved',?,?,?,?,?)")
        .bind(&r.device.user_id).bind(r.request_id).bind(&r.device.id).bind(r.request_hash)
        .bind(&charge).bind(r.model_id).bind(r.provider).bind(r.model).bind(r.assignment_id)
        .bind(r.lease_version).bind(r.policy.input).bind(r.policy.output).bind(hold)
        .bind(r.input_bound+r.output_bound).bind(now_iso()).execute(db).await?;
    Ok(charge)
}

const LIVE: &str = "r.cancel_requested=0 AND EXISTS (
    SELECT 1 FROM devices d JOIN users u ON d.user_id=u.id
    WHERE d.id=r.device_id AND u.id=r.user_id AND d.revoked_at IS NULL AND u.disabled_at IS NULL
) AND (r.assignment_id IS NULL OR EXISTS (
    SELECT 1 FROM shared_assignments a WHERE a.id=r.assignment_id AND a.status='running'
    AND a.owner=r.user_id AND a.request_id=r.request_id AND a.device_id=r.device_id
    AND a.lease_version=r.lease_version AND a.lease_until>unixepoch()
))";

pub(crate) async fn running(db: &SqlitePool, charge: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "SELECT EXISTS(SELECT 1 FROM inference_requests r
         WHERE r.charge_id=? AND r.status='running' AND {LIVE})"
    ))
    .bind(charge)
    .fetch_one(db)
    .await
}

pub(crate) struct Usage {
    pub input: i64,
    pub output: i64,
    pub estimated: bool,
    pub confirmed: bool,
    pub output_hash: Option<String>,
}

pub(crate) async fn finish(
    db: &SqlitePool,
    charge: &str,
    status: &str,
    usage: Usage,
    policy: Policy,
) -> ApiResult<String> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let actual = amount(policy, usage.input, usage.output);
    let (user, status): (String, String) = sqlx::query_as(&format!(
        "UPDATE inference_requests AS r SET status=CASE WHEN {LIVE} THEN ? ELSE 'cancelled' END,
            settlement=CASE WHEN ? THEN 'settled' ELSE 'unresolved' END,
            amount_micros=CASE WHEN ? THEN ? ELSE amount_micros END,
            token_hold=CASE WHEN ? THEN 0 ELSE MAX(0,token_hold-?) END,
            input_tokens=?,output_tokens=?,estimated=?,finished_at=?,
            output_hash=CASE WHEN {LIVE} AND ?='completed' THEN ? END
         WHERE charge_id=? AND status='running' RETURNING user_id,status"
    ))
    .bind(status)
    .bind(usage.confirmed)
    .bind(usage.confirmed)
    .bind(actual)
    .bind(usage.confirmed)
    .bind(usage.input + usage.output)
    .bind(usage.input)
    .bind(usage.output)
    .bind(usage.estimated)
    .bind(now_iso())
    .bind(status)
    .bind(usage.output_hash)
    .bind(charge)
    .fetch_one(&mut *tx)
    .await?;
    if usage.confirmed {
        super::settle(&mut *tx, &user, charge, actual).await?;
    }
    tx.commit().await?;
    Ok(status)
}

pub async fn recover(db: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE inference_requests SET status='interrupted',settlement='unresolved',finished_at=? WHERE status='running'")
        .bind(now_iso()).execute(db).await?;
    Ok(())
}

pub(crate) async fn unresolved(db: &SqlitePool) -> ApiResult<Vec<Receipt>> {
    Ok(sqlx::query_as(
        "SELECT *,strftime('%Y-%m-%dT%H:%M:%fZ',created_at,'+1 day') AS review_due_at
        FROM inference_requests WHERE settlement='unresolved' ORDER BY created_at LIMIT 100",
    )
    .fetch_all(db)
    .await?)
}

pub(crate) async fn adjust(
    db: &SqlitePool,
    admin: &Device,
    user: &str,
    id: &str,
    input: i64,
    output: i64,
) -> ApiResult<Receipt> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let authorized: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM users u JOIN devices d ON d.user_id=u.id
          WHERE u.id=? AND d.id=? AND d.token_hash=? AND u.role='admin'
            AND d.revoked_at IS NULL AND u.disabled_at IS NULL)",
    )
    .bind(&admin.user_id)
    .bind(&admin.id)
    .bind(&admin.token_hash)
    .fetch_one(&mut *tx)
    .await?;
    if !authorized {
        return Err(ApiError::Forbidden("请管理员核对用量".into()));
    }
    let row = receipt(&mut tx, user, id)
        .await?
        .ok_or_else(|| ApiError::NotFound("找不到推理记录".into()))?;
    if row.settlement != "unresolved" {
        return Err(ApiError::Conflict("该请求无需核对".into()));
    }
    let policy = Policy {
        input: row.price_input,
        output: row.price_output,
        daily: 0,
        max_output: 0,
    };
    let actual = amount(policy, input, output);
    super::settle(&mut *tx, user, &row.charge_id, actual).await?;
    let adjusted = sqlx::query_as(
        "UPDATE inference_requests SET settlement='adjusted',adjusted_at=?,adjusted_by=?,
        input_tokens=?,output_tokens=?,amount_micros=?,token_hold=0,estimated=0
        WHERE charge_id=? AND settlement='unresolved' RETURNING *",
    )
    .bind(now_iso())
    .bind(&admin.user_id)
    .bind(input)
    .bind(output)
    .bind(actual)
    .bind(&row.charge_id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(adjusted)
}
