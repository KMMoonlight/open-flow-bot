use super::*;
use crate::db::teams::TeamApprovalAction;

fn expired() -> ApiError {
    ApiError::Conflict("本次领取已失效，请刷新群聊查看最新状态".into())
}

pub(super) async fn recover(state: &AppState, owner: &str) -> ApiResult<()> {
    let rooms:Vec<String>=sqlx::query_scalar("SELECT DISTINCT team_id FROM shared_assignments WHERE owner=? AND
        ((status='queued' AND deadline<=unixepoch()) OR (status='running' AND lease_until<=unixepoch()))")
        .bind(owner).fetch_all(&state.db).await?;
    for room in rooms {
        let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
        let changed=sqlx::query("UPDATE shared_assignments SET
            status=CASE WHEN request_id IS NOT NULL THEN 'interrupted' WHEN deadline<=unixepoch() THEN 'blocked' ELSE 'queued' END,
            reason=CASE WHEN request_id IS NOT NULL THEN 'lease' WHEN deadline<=unixepoch() THEN 'expired' END,
            device_id=CASE WHEN request_id IS NOT NULL THEN device_id END,
            binding=CASE WHEN request_id IS NOT NULL THEN binding END,
            started_at=CASE WHEN request_id IS NOT NULL THEN started_at END,
            lease_until=NULL,
            finished_at=CASE WHEN request_id IS NOT NULL OR deadline<=unixepoch() THEN ? END
            WHERE owner=? AND team_id=? AND ((status='queued' AND deadline<=unixepoch()) OR (status='running' AND lease_until<=unixepoch()))")
            .bind(now_iso()).bind(owner).bind(&room).execute(&mut *tx).await?;
        if changed.rows_affected() > 0 {
            commit(state, tx, &room, Change::new("assignment")).await?;
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Binding {
    bot_id: String,
    device_id: Option<String>,
    revision: Option<i64>,
}

pub(super) async fn bind(
    State(state): State<AppState>,
    d: Device,
    Path(room): Path<String>,
    Json(input): Json<Binding>,
) -> ApiResult<Json<BotTeam>> {
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let acc = access(&mut tx, &d, &room, false).await?;
    acc.require_owner()?;
    if input.revision.is_some_and(|v| v != acc.revision) {
        return Err(stale());
    }
    let device = input.device_id.as_deref().unwrap_or(&d.id);
    let target = if device.is_empty() {
        None
    } else {
        acc.require_send(&state)?;
        let enabled: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM devices WHERE id=? AND user_id=? AND revoked_at IS NULL)",
        )
        .bind(device)
        .bind(&d.user_id)
        .fetch_one(&mut *tx)
        .await?;
        if !enabled {
            return Err(denied());
        }
        Some(device)
    };
    let prior: Option<String> = sqlx::query_scalar(
        "SELECT device_id FROM shared_bots WHERE team_id=? AND bot_id=? AND enabled=1",
    )
    .bind(&room)
    .bind(&input.bot_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(missing)?;
    if prior.as_deref() == target {
        return Ok(Json(summary(&mut tx, &d.user_id, &room).await?));
    }
    sqlx::query(
        "UPDATE shared_bots SET device_id=?,binding=binding+1 WHERE team_id=? AND bot_id=?",
    )
    .bind(target)
    .bind(&room)
    .bind(input.bot_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE shared_teams SET revision=revision+1,updated_at=? WHERE id=?")
        .bind(now_iso())
        .bind(&room)
        .execute(&mut *tx)
        .await?;
    let team = summary(&mut tx, &d.user_id, &room).await?;
    commit(&state, tx, &room, Change::new("binding")).await?;
    Ok(Json(team))
}

pub(super) async fn approve(
    State(state): State<AppState>,
    d: Device,
    Path(room): Path<String>,
    Json(input): Json<TeamApprovalAction>,
) -> ApiResult<Json<TeamDispatch>> {
    let approve = match input.decision.as_str() {
        "approve" => true,
        "reject" => false,
        _ => return Err(ApiError::BadRequest("请选择批准或拒绝".into())),
    };
    recover(&state, &d.user_id).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let acc = access(&mut tx, &d, &room, false).await?;
    acc.require_owner()?;
    if approve {
        acc.require_send(&state)?;
    }
    let decision = if approve { "approved" } else { "rejected" };
    let changed=sqlx::query("UPDATE shared_assignments SET approval=?1, approved_by=?2, status=CASE WHEN ?3 THEN 'queued' ELSE 'blocked' END,
        reason=CASE WHEN NOT ?3 THEN 'rejected' END, finished_at=CASE WHEN NOT ?3 THEN ?4 END
        WHERE team_id=?5 AND message_id=?6 AND owner=?2 AND status='queued' AND approval='pending' AND deadline>unixepoch()")
        .bind(decision).bind(&d.user_id).bind(approve).bind(now_iso()).bind(&room).bind(&input.message_id)
        .execute(&mut *tx).await?;
    let result = messages::dispatch(&mut tx, &d.user_id, &room, input.message_id).await?;
    if changed.rows_affected() == 0 {
        if !result.assignments.is_empty()
            && result.assignments.iter().all(|item| {
                item.approval == decision && item.approved_by.as_ref() == Some(&d.user_id)
            })
        {
            return Ok(Json(result));
        }
        return Err(stale());
    }
    let mut change = Change::new("approval");
    change.message_id = Some(&result.message_id);
    commit(&state, tx, &room, change).await?;
    Ok(Json(result))
}

pub(super) async fn inbox(
    State(state): State<AppState>,
    d: Device,
    Path(room): Path<String>,
) -> ApiResult<Json<Vec<TeamAssignment>>> {
    recover(&state, &d.user_id).await?;
    let mut tx = state.db.begin().await?;
    let acc = access(&mut tx, &d, &room, false).await?;
    acc.require_owner()?;
    acc.require_send(&state)?;
    let tasks=sqlx::query_as(&format!("{} AND a.owner=?1 AND a.status='queued' AND a.approval='approved' AND a.deadline>unixepoch()
        AND EXISTS (SELECT 1 FROM shared_bots b WHERE b.team_id=a.team_id AND b.bot_id=a.bot_id AND b.enabled=1 AND b.device_id=?3)
        AND NOT EXISTS (SELECT 1 FROM shared_assignments busy WHERE busy.owner=?1 AND busy.status='running') ORDER BY a.rowid",
        messages::ASSIGNMENTS))
        .bind(&d.user_id).bind(&room).bind(&d.id).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(tasks))
}

async fn task(
    db: &mut SqliteConnection,
    d: &Device,
    room: &str,
    aid: &str,
) -> ApiResult<TeamAssignment> {
    sqlx::query_as(&format!(
        "{} AND a.id=?3 AND a.owner=?1",
        messages::ASSIGNMENTS
    ))
    .bind(&d.user_id)
    .bind(room)
    .bind(aid)
    .fetch_optional(db)
    .await?
    .ok_or_else(missing)
}

#[derive(Serialize)]
struct Material {
    name: String,
    text: String,
}

#[derive(Serialize)]
pub(super) struct Claim {
    assignment: TeamAssignment,
    lease_version: i64,
    message: TeamMessage,
    materials: Vec<Material>,
}

async fn inputs(
    db: &mut SqliteConnection,
    d: &Device,
    room: &str,
    aid: &str,
    lease: i64,
) -> ApiResult<Claim> {
    let acc = access(db, d, room, false).await?;
    acc.require_owner()?;
    let boundary = messages::audience(db, room).await?;
    let message:TeamMessage=sqlx::query_as("SELECT m.* FROM shared_assignments a
        JOIN shared_messages m ON m.team_id=a.team_id AND m.id=a.message_id
        JOIN shared_bots b ON b.team_id=a.team_id AND b.bot_id=a.bot_id
        JOIN shared_people p ON p.team_id=a.team_id AND p.user_id=a.requested_by
        JOIN users u ON u.id=p.user_id
        WHERE a.id=? AND a.team_id=? AND a.owner=? AND a.status='running' AND a.approval='approved'
        AND a.device_id=? AND a.lease_version=? AND a.lease_until>unixepoch()
        AND b.enabled=1 AND b.device_id=a.device_id AND b.binding=a.binding
        AND p.role IN ('owner','executor') AND p.status='active' AND u.disabled_at IS NULL AND m.seq>?
        AND (json_array_length(m.files)=0 OR (b.allow_files=1 AND ?))")
        .bind(aid).bind(room).bind(&d.user_id).bind(&d.id).bind(lease).bind(boundary).bind(acc.allow_files)
        .fetch_optional(&mut *db).await?.ok_or_else(expired)?;
    for quote in &message.quotes {
        let visible:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM shared_messages WHERE team_id=? AND id=? AND seq>? AND substr(content,1,2000)=?)")
            .bind(room).bind(&quote.id).bind(boundary).bind(&quote.excerpt).fetch_one(&mut *db).await?;
        if !visible {
            return Err(stale());
        }
    }
    let mut materials = Vec::new();
    for file in &message.files {
        let (name, bytes) = files::bytes(db, room, boundary, &file.id).await?;
        if file.name != name || file.size != bytes.len() as i64 {
            return Err(stale());
        }
        materials.push(Material {
            name,
            text: String::from_utf8(bytes).map_err(|_| stale())?,
        });
    }
    Ok(Claim {
        assignment: task(db, d, room, aid).await?,
        lease_version: lease,
        message,
        materials,
    })
}

pub async fn bind_inference(
    db: &mut SqliteConnection,
    d: &Device,
    assignment_id: &str,
    lease_version: i64,
    request_id: &str,
    messages: &[crate::agent::types::Message],
) -> ApiResult<()> {
    let room: String = sqlx::query_scalar(
        "SELECT team_id FROM shared_assignments WHERE id=? AND owner=? AND device_id=?",
    )
    .bind(assignment_id)
    .bind(&d.user_id)
    .bind(&d.id)
    .fetch_optional(&mut *db)
    .await?
    .ok_or_else(denied)?;
    let claim = inputs(db, d, &room, assignment_id, lease_version).await?;
    let data = serde_json::to_value(&claim).map_err(ApiError::internal)?;
    let expected = crate::desktop::Gateway::group_messages(&data);
    if serde_json::to_value(messages).map_err(ApiError::internal)?
        != serde_json::to_value(expected).map_err(ApiError::internal)?
    {
        return Err(ApiError::Forbidden(
            "本次群回复仅可使用已批准的公开材料".into(),
        ));
    }
    let changed=sqlx::query("UPDATE shared_assignments SET request_id=? WHERE id=? AND request_id IS NULL AND lease_until>unixepoch()")
        .bind(request_id).bind(assignment_id).execute(db).await?;
    if changed.rows_affected() != 1 {
        return Err(ApiError::Conflict(
            "该指派已有推理请求，请查看已有回执".into(),
        ));
    }
    Ok(())
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Action {
    lease_version: Option<i64>,
    request_id: Option<String>,
    text: Option<String>,
}

async fn claim(db: &mut SqliteConnection, d: &Device, room: &str, aid: &str) -> ApiResult<Claim> {
    let lease:i64=sqlx::query_scalar("UPDATE shared_assignments AS a SET status='running',device_id=?1,
            binding=(SELECT binding FROM shared_bots b WHERE b.bot_id=a.bot_id AND b.team_id=a.team_id),
            lease_until=unixepoch()+90,lease_version=lease_version+1,started_at=?2
        WHERE a.id=?3 AND a.team_id=?4 AND a.owner=?5 AND a.status='queued' AND a.request_id IS NULL
            AND a.approval='approved' AND a.deadline>unixepoch()
            AND EXISTS(SELECT 1 FROM shared_bots b WHERE b.bot_id=a.bot_id AND b.team_id=a.team_id AND b.device_id=?1 AND b.enabled=1)
            AND NOT EXISTS(SELECT 1 FROM shared_assignments other WHERE other.owner=?5 AND other.status='running')
        RETURNING lease_version")
        .bind(&d.id).bind(now_iso()).bind(aid).bind(room).bind(&d.user_id)
        .fetch_optional(&mut *db).await?.ok_or_else(expired)?;
    inputs(db, d, room, aid, lease).await
}

async fn complete(
    db: &mut SqliteConnection,
    d: &Device,
    room: &str,
    aid: &str,
    action: Action,
) -> ApiResult<Option<String>> {
    let lease = action.lease_version.ok_or_else(expired)?;
    let request = action
        .request_id
        .filter(|r| valid_id(r))
        .ok_or_else(expired)?;
    let text = action
        .text
        .filter(|s| !s.trim().is_empty() && s.chars().count() <= 128_000)
        .ok_or_else(|| {
            ApiError::BadRequest("请提交本次助手回复的最终文字，最多 128000 字".into())
        })?;
    let hash = digest(&text)?;
    let output_hash = crate::auth::hash_token(&text);
    let prior:Option<String>=sqlx::query_scalar("SELECT completion_hash FROM shared_assignments
        WHERE id=? AND team_id=? AND owner=? AND device_id=? AND lease_version=? AND request_id=? AND status='completed'")
        .bind(aid).bind(room).bind(&d.user_id).bind(&d.id).bind(lease).bind(&request).fetch_optional(&mut *db).await?;
    if let Some(prior) = prior {
        if prior == hash {
            return Ok(None);
        }
        return Err(ApiError::Conflict(
            "本次指派已有其他回复，请核对原回执".into(),
        ));
    }
    let assignment = inputs(db, d, room, aid, lease).await?.assignment;
    let response = id();
    let now = now_iso();
    sqlx::query("INSERT INTO shared_messages(id,team_id,role,author_id,display_name,content,created_at) VALUES(?,?,'assistant',?,?,?,?)")
        .bind(&response).bind(room).bind(assignment.bot_id).bind(assignment.display_name).bind(text).bind(&now)
        .execute(&mut *db).await?;
    let changed=sqlx::query("UPDATE shared_assignments SET status='completed',response_id=?1,completion_hash=?2,finished_at=?3
        WHERE id=?4 AND owner=?5 AND device_id=?6 AND lease_version=?7 AND request_id=?8 AND status='running' AND lease_until>unixepoch()
        AND EXISTS (SELECT 1 FROM inference_requests WHERE assignment_id=?4 AND user_id=?5 AND device_id=?6 AND lease_version=?7
        AND request_id=?8 AND status='completed' AND cancel_requested=0 AND output_hash=?9)")
        .bind(&response).bind(hash).bind(&now).bind(aid).bind(&d.user_id).bind(&d.id).bind(lease).bind(request).bind(output_hash).execute(db).await?;
    if changed.rows_affected() != 1 {
        return Err(ApiError::Conflict(
            "本次群推理的完成回执待核对，请刷新后重试".into(),
        ));
    }
    Ok(Some(response))
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum AssignmentResponse {
    Claim(Box<Claim>),
    Status(Box<TeamAssignment>),
}

pub(super) async fn act(
    State(state): State<AppState>,
    d: Device,
    Path((room, aid, op)): Path<(String, String, String)>,
    body: Option<Json<Action>>,
) -> ApiResult<Json<AssignmentResponse>> {
    let action = body.map(|Json(input)| input).unwrap_or_default();
    recover(&state, &d.user_id).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let acc = access(&mut tx, &d, &room, false).await?;
    acc.require_owner()?;
    let mut change = Change::new("assignment");
    let response;
    match op.as_str() {
        "claim" => {
            acc.require_send(&state)?;
            let result = claim(&mut tx, &d, &room, &aid).await?;
            change.message_id = Some(&result.message.id);
            commit(&state, tx, &room, change).await?;
            return Ok(Json(AssignmentResponse::Claim(Box::new(result))));
        }
        "renew" => {
            acc.require_send(&state)?;
            let lease = action.lease_version.ok_or_else(expired)?;
            let result = inputs(&mut tx, &d, &room, &aid, lease).await?;
            if sqlx::query("UPDATE shared_assignments SET lease_until=unixepoch()+90 WHERE id=? AND lease_until>unixepoch()")
                .bind(&aid).execute(&mut *tx).await?.rows_affected()!=1{return Err(expired());}
            tx.commit().await?;
            return Ok(Json(AssignmentResponse::Status(Box::new(
                result.assignment,
            ))));
        }
        "complete" => {
            response = complete(&mut tx, &d, &room, &aid, action).await?;
            let Some(mid) = response.as_deref() else {
                return Ok(Json(AssignmentResponse::Status(Box::new(
                    task(&mut tx, &d, &room, &aid).await?,
                ))));
            };
            acc.require_send(&state)?;
            change.kind = "message";
            change.message_id = Some(mid);
        }
        "fail" | "cancel" => {
            let cancel = op == "cancel";
            let changed=sqlx::query("UPDATE shared_assignments SET status=CASE WHEN ?1 THEN 'blocked'
                    WHEN request_id IS NULL THEN 'failed' ELSE 'interrupted' END,
                reason=CASE WHEN ?1 THEN 'cancelled' ELSE 'provider' END,finished_at=?2
                WHERE id=?3 AND team_id=?4 AND owner=?5 AND ((?1 AND status='queued')
                OR (status='running' AND device_id=?6 AND lease_version=?7 AND lease_until>unixepoch()))")
                .bind(cancel).bind(now_iso()).bind(&aid).bind(&room).bind(&d.user_id).bind(&d.id).bind(action.lease_version)
                .execute(&mut *tx).await?;
            if changed.rows_affected() != 1 {
                return Err(expired());
            }
        }
        _ => return Err(missing()),
    }
    let result = task(&mut tx, &d, &room, &aid).await?;
    change.message_id.get_or_insert(&result.message_id);
    commit(&state, tx, &room, change).await?;
    Ok(Json(AssignmentResponse::Status(Box::new(result))))
}
