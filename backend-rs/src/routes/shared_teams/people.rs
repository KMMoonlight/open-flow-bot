use super::*;
use crate::db::teams::TeamPersonAction;

fn role(value: Option<&str>) -> ApiResult<&str> {
    match value {
        Some(role @ ("observer" | "executor")) => Ok(role),
        _ => Err(ApiError::BadRequest("请选择执行者或观察者".into())),
    }
}

pub(super) async fn invite(
    db: &mut SqliteConnection,
    room: &str,
    invite: Invite,
) -> ApiResult<String> {
    let username = invite.username.trim();
    if username.is_empty() || username.len() > 120 {
        return Err(ApiError::BadRequest("请输入成员账号名".into()));
    }
    let role = role(Some(invite.role.as_deref().unwrap_or("observer")))?;
    let target: String = sqlx::query_scalar(
        "SELECT id FROM users WHERE name=? COLLATE NOCASE AND disabled_at IS NULL",
    )
    .bind(username)
    .fetch_optional(&mut *db)
    .await?
    .ok_or_else(|| ApiError::NotFound("未找到可用账号".into()))?;
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM shared_people WHERE team_id=? AND status IN ('active','invited')",
    )
    .bind(room)
    .fetch_one(&mut *db)
    .await?;
    if count >= 100 {
        return Err(ApiError::Conflict(
            "群内成员与待接受邀请合计已达 100 人".into(),
        ));
    }
    let result=sqlx::query("INSERT INTO shared_people(id,team_id,user_id,role,status) VALUES(?,?,?,?,'invited') ON CONFLICT DO NOTHING")
        .bind(id()).bind(room).bind(&target).bind(role).execute(db).await?;
    if result.rows_affected() != 1 {
        return Err(ApiError::Conflict("该成员已在群内或等待接受邀请".into()));
    }
    Ok(target)
}

pub(super) async fn change(
    State(state): State<AppState>,
    d: Device,
    Path(room): Path<String>,
    Json(action): Json<TeamPersonAction>,
) -> ApiResult<Json<BotTeam>> {
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let acc = access(&mut tx, &d, &room, true).await?;
    if matches!(action.action.as_str(), "accept" | "decline" | "leave")
        && (action.person_id.as_ref() != Some(&acc.id) || action.role.as_ref() != Some(&acc.role))
    {
        return Err(stale());
    }
    if !matches!(action.action.as_str(), "decline" | "leave" | "remove") {
        crate::services::teams::shared_writable(&state, &acc.owner)?;
    }
    let mut change = Change::new("membership");
    let target;
    let mut leaving = None;
    match action.action.as_str() {
        "invite" => {
            acc.require_owner()?;
            target = invite(
                &mut tx,
                &room,
                Invite {
                    username: action.username.unwrap_or_default(),
                    role: action.role,
                },
            )
            .await?;
            change.affected = Some((&target, "team.invited"));
        }
        "accept" if acc.status == "invited" => {
            sqlx::query("UPDATE shared_people SET status='active',joined_at=?2,
                visible_after=(SELECT COALESCE(MAX(seq),0) FROM shared_messages WHERE team_id=?1),
                read_seq=(SELECT COALESCE(MAX(seq),0) FROM shared_messages WHERE team_id=?1),
                event_after=(SELECT COALESCE(MAX(seq),0) FROM shared_events WHERE team_id=?1) WHERE id=?3")
                .bind(&room).bind(now_iso()).bind(&acc.id).execute(&mut *tx).await?;
            invalidate(&mut tx, &room, "membership").await?;
        }
        "decline" | "leave" => {
            let status = match (action.action.as_str(), acc.status.as_str()) {
                ("decline", "invited") => "declined",
                ("leave", "active") if acc.role != "owner" => "removed",
                _ => return Err(denied()),
            };
            let mut result = summary(&mut tx, &d.user_id, &room).await?;
            result.my_status = status.into();
            leaving = Some(result);
            sqlx::query("UPDATE shared_people SET status=? WHERE id=?")
                .bind(status)
                .bind(&acc.id)
                .execute(&mut *tx)
                .await?;
            change.affected = Some((&d.user_id, "team.access_revoked"));
        }
        "remove" | "role" => {
            acc.require_owner()?;
            let member = action.person_id.ok_or_else(stale)?;
            target=sqlx::query_scalar("SELECT user_id FROM shared_people WHERE id=? AND team_id=? AND status IN ('active','invited') AND role!='owner'")
                .bind(&member).bind(&room).fetch_optional(&mut *tx).await?.ok_or_else(stale)?;
            if action.action == "remove" {
                sqlx::query("UPDATE shared_people SET status='removed' WHERE id=?")
                    .bind(member)
                    .execute(&mut *tx)
                    .await?;
                change.affected = Some((&target, "team.access_revoked"));
            } else {
                sqlx::query("UPDATE shared_people SET role=? WHERE id=?")
                    .bind(role(action.role.as_deref())?)
                    .bind(member)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        "accept" => return Err(stale()),
        _ => return Err(ApiError::BadRequest("请选择成员操作".into())),
    }
    sqlx::query("UPDATE shared_teams SET revision=revision+1,updated_at=? WHERE id=?")
        .bind(now_iso())
        .bind(&room)
        .execute(&mut *tx)
        .await?;
    let result = match leaving {
        Some(team) => team,
        None => summary(&mut tx, &d.user_id, &room).await?,
    };
    commit(&state, tx, &room, change).await?;
    Ok(Json(result))
}
