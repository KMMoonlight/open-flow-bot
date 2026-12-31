pub mod files;
use crate::error::{ApiError, ApiResult};
use serde::{Deserialize, Serialize};
use sqlx::{SqliteConnection, SqlitePool};

pub async fn has_history(db: &SqlitePool, user: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM bot_teams WHERE user_id=?1 AND chat_id IS NULL
            UNION ALL
            SELECT 1 FROM team_people p JOIN bot_teams t ON t.id=p.team_id
            WHERE p.user_id=?1 AND p.status IN ('active','invited') AND t.chat_id IS NULL
            UNION ALL
            SELECT 1 FROM shared_people p JOIN shared_teams t ON t.id=p.team_id
            JOIN users o ON o.id=t.owner AND o.disabled_at IS NULL
            WHERE p.user_id=?1 AND p.status IN ('active','invited')
        )",
    )
    .bind(user)
    .fetch_one(db)
    .await
}

fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
fn missing() -> ApiError {
    ApiError::NotFound("请从群聊列表选择一个群".into())
}
fn changed() -> ApiError {
    ApiError::Conflict("群成员或设置已更新，请刷新后再选择".into())
}

#[derive(Serialize, sqlx::FromRow, ts_rs::TS)]
pub struct BotTeam {
    pub id: String,
    pub name: String,
    pub coordinator_id: String,
    pub allow_files: bool,
    pub auto_approve_executors: bool,
    pub revision: i64,
    pub created_at: String,
    pub updated_at: String,
    pub my_role: String,
    pub my_status: String,
    pub owner_name: String,
    pub shared: bool,
    pub people_count: i64,
    pub pending_approvals: i64,
}

#[derive(Serialize, sqlx::FromRow, ts_rs::TS)]
pub struct TeamPerson {
    pub id: String,
    pub user_id: Option<String>,
    pub name: String,
    pub avatar: Option<String>,
    pub role: String,
    pub status: String,
    pub joined_at: Option<String>,
}

#[derive(Serialize, sqlx::FromRow, ts_rs::TS)]
pub struct TeamMember {
    pub bot_id: String,
    pub display_name: String,
    pub avatar: Option<String>,
    pub role: String,
    pub enabled: bool,
    pub available: bool,
    pub allow_files: bool,
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
pub struct TeamFile {
    pub id: String,
    pub name: String,
    pub size: i64,
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
pub struct TeamQuote {
    pub id: String,
    pub author_id: Option<String>,
    pub display_name: Option<String>,
    pub excerpt: String,
}

#[derive(Serialize, sqlx::FromRow, ts_rs::TS)]
pub struct TeamMessage {
    pub id: String,
    pub seq: i64,
    pub role: String,
    pub author_id: Option<String>,
    pub display_name: Option<String>,
    pub content: String,
    #[sqlx(json)]
    pub mentions: Vec<String>,
    #[sqlx(json)]
    pub files: Vec<TeamFile>,
    #[sqlx(json)]
    pub quotes: Vec<TeamQuote>,
    pub created_at: String,
}

#[derive(Serialize, sqlx::FromRow, ts_rs::TS)]
pub struct TeamAssignment {
    pub id: String,
    pub bot_id: String,
    pub session_id: String,
    pub message_id: String,
    pub display_name: String,
    pub role: String,
    pub status: String,
    pub approval: String,
    pub requested_by: Option<String>,
    pub approved_by: Option<String>,
    pub reason: Option<String>,
    pub response_id: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_usd: Option<f64>,
    pub estimated: bool,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

#[derive(Serialize, ts_rs::TS)]
pub struct TeamPage {
    pub team: BotTeam,
    pub members: Vec<TeamMember>,
    pub people: Vec<TeamPerson>,
    pub messages: Vec<TeamMessage>,
    pub assignments: Vec<TeamAssignment>,
    pub has_more: bool,
    pub has_boards: bool,
    pub active: bool,
    pub can_send: bool,
    pub can_manage: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemberInput {
    pub bot_id: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub allow_files: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TeamInput {
    pub name: String,
    pub coordinator_id: String,
    #[serde(default)]
    pub allow_files: bool,
    #[serde(default)]
    pub auto_approve_executors: bool,
    pub members: Vec<MemberInput>,
    pub revision: Option<i64>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TeamPost {
    pub client_msg_id: String,
    pub text: String,
    pub revision: i64,
    #[serde(default)]
    pub mentions: Vec<String>,
    #[serde(default)]
    pub file_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<files::Attachment>,
    #[serde(default)]
    pub quote_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TeamPersonAction {
    pub action: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub person_id: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TeamApprovalAction {
    pub message_id: String,
    pub decision: String,
}

#[derive(Serialize, ts_rs::TS)]
pub struct TeamDispatch {
    pub message_id: String,
    pub assignments: Vec<TeamAssignment>,
}

pub struct TeamAccess {
    pub team: BotTeam,
    pub owner_id: String,
    pub caller_name: String,
    pub visible_after: i64,
}

const TEAM_SELECT: &str = "SELECT t.id,t.name,t.coordinator_id,t.allow_files,t.auto_approve_executors,
 t.revision,t.created_at,t.updated_at,
 CASE WHEN t.user_id=?1 THEN 'owner' ELSE COALESCE(p.role,'observer') END AS my_role,
 CASE WHEN t.user_id=?1 THEN 'active' ELSE COALESCE(p.status,'removed') END AS my_status,
 COALESCE(o.name,'群主') AS owner_name,
 EXISTS(SELECT 1 FROM team_people tp WHERE tp.team_id=t.id) AS shared,
 1 + (SELECT COUNT(*) FROM team_people tp WHERE tp.team_id=t.id AND tp.status='active') AS people_count,
 CASE WHEN t.user_id=?1 THEN (SELECT COUNT(*) FROM team_assignments ta WHERE ta.team_id=t.id AND ta.status='queued' AND ta.approval='pending') ELSE 0 END AS pending_approvals
 FROM bot_teams t
 LEFT JOIN users o ON o.id=t.user_id
 LEFT JOIN team_people p ON p.team_id=t.id AND p.user_id=?1 AND p.status IN ('active','invited')";

const MESSAGES: &str = "SELECT id,seq,role,author_id,display_name,content,
 mentions_json AS mentions,files_json AS files,quotes_json AS quotes,created_at
 FROM team_messages WHERE team_id=?";

const ASSIGNMENTS: &str = "SELECT a.id,s.bot_id,a.session_id,s.message_id,a.display_name,a.role,
 a.status,a.approval,a.requested_by,a.approved_by,a.reason,a.response_id,a.provider,a.model,
 a.input_tokens,a.output_tokens,a.cost_usd,a.estimated,a.created_at,a.started_at,a.finished_at
 FROM team_assignments a JOIN team_sessions s ON s.id=a.session_id AND s.team_id=a.team_id
 WHERE a.user_id=?1 AND a.team_id=?2";

pub async fn list(db: &SqlitePool, user: &str) -> ApiResult<Vec<BotTeam>> {
    Ok(sqlx::query_as(&format!(
        "{TEAM_SELECT} WHERE t.chat_id IS NULL AND (t.user_id=?1 OR p.id IS NOT NULL)
         ORDER BY CASE WHEN t.user_id<>?1 AND p.status='invited' THEN 0 ELSE 1 END, t.updated_at DESC, t.id"
    ))
    .bind(user)
    .fetch_all(db)
    .await?)
}

async fn list_owned(db: &SqlitePool, user: &str) -> ApiResult<Vec<BotTeam>> {
    Ok(sqlx::query_as(&format!(
        "{TEAM_SELECT} WHERE t.chat_id IS NULL AND t.user_id=?1 ORDER BY t.updated_at DESC, t.id"
    ))
    .bind(user)
    .fetch_all(db)
    .await?)
}

pub(crate) async fn owned(db: &mut SqliteConnection, user: &str, tid: &str) -> ApiResult<BotTeam> {
    sqlx::query_as(&format!("{TEAM_SELECT} WHERE t.user_id=?1 AND t.id=?2"))
        .bind(user)
        .bind(tid)
        .fetch_optional(db)
        .await?
        .ok_or_else(missing)
}

pub async fn owner_of(
    db: &SqlitePool,
    caller: &str,
    tid: &str,
    allow_invited: bool,
) -> ApiResult<String> {
    let mut conn = db.acquire().await?;
    Ok(access(&mut conn, caller, tid, allow_invited)
        .await?
        .owner_id)
}

async fn access(
    db: &mut SqliteConnection,
    caller: &str,
    tid: &str,
    allow_invited: bool,
) -> ApiResult<TeamAccess> {
    let team: BotTeam = sqlx::query_as(&format!(
        "{TEAM_SELECT} WHERE t.id=?2 AND o.disabled_at IS NULL AND (t.user_id=?1 OR p.id IS NOT NULL)"
    ))
    .bind(caller)
    .bind(tid)
    .fetch_optional(&mut *db)
    .await?
    .ok_or_else(missing)?;
    if team.my_status != "active" && !(allow_invited && team.my_status == "invited") {
        return Err(missing());
    }
    let owner_id: String = sqlx::query_scalar("SELECT user_id FROM bot_teams WHERE id=?")
        .bind(tid)
        .fetch_one(&mut *db)
        .await?;
    let caller_name: String = sqlx::query_scalar("SELECT name FROM users WHERE id=?")
        .bind(caller)
        .fetch_optional(&mut *db)
        .await?
        .unwrap_or_else(|| "成员".into());
    let visible_after = if caller == owner_id {
        0
    } else {
        sqlx::query_scalar("SELECT visible_after FROM team_people WHERE team_id=? AND user_id=? AND status IN ('active','invited')")
            .bind(tid).bind(caller).fetch_one(&mut *db).await?
    };
    Ok(TeamAccess {
        visible_after,
        team,
        owner_id,
        caller_name,
    })
}

fn shared_bot_avatar(value: &str) -> bool {
    let Some(id) = value.strip_prefix("clay:") else {
        return false;
    };
    let Some((shape, tone)) = id.split_once(':') else {
        return matches!(id, "cloud" | "drop" | "pillow" | "mochi" | "dome");
    };
    matches!(tone.as_bytes(), [b'0'..=b'9'])
        && matches!(
            shape,
            "pebble"
                | "cloud"
                | "drop"
                | "pillow"
                | "mochi"
                | "dome"
                | "heart"
                | "star"
                | "flower"
                | "flame"
                | "cat"
                | "rabbit"
                | "bear"
                | "frog"
                | "fox"
                | "owl"
                | "penguin"
                | "octopus"
                | "sprout"
                | "planet"
        )
}

pub(crate) async fn members(
    db: &mut SqliteConnection,
    owner: &str,
    tid: &str,
) -> ApiResult<Vec<TeamMember>> {
    let mut rows = sqlx::query_as::<_, TeamMember>(
        "SELECT m.bot_id,COALESCE(b.name,m.display_name) AS display_name,m.role,b.avatar,
        m.enabled,(b.id IS NOT NULL AND b.archived_at IS NULL) AS available,m.allow_files
        FROM team_members m JOIN bot_teams t ON t.id=m.team_id LEFT JOIN bots b
        ON b.id=m.bot_id AND b.user_id=t.user_id WHERE t.user_id=? AND t.id=?
        ORDER BY m.joined_at,m.rowid",
    )
    .bind(owner)
    .bind(tid)
    .fetch_all(db)
    .await?;
    for member in &mut rows {
        member.avatar = member
            .avatar
            .take()
            .filter(|value| shared_bot_avatar(value));
    }
    Ok(rows)
}

async fn people(
    db: &mut SqliteConnection,
    owner_id: &str,
    owner_name: &str,
    created_at: &str,
    tid: &str,
) -> ApiResult<Vec<TeamPerson>> {
    let mut rows = vec![TeamPerson {
        id: format!("owner:{owner_id}"),
        user_id: Some(owner_id.to_owned()),
        name: owner_name.to_owned(),
        avatar: sqlx::query_scalar(
            "SELECT value FROM user_settings WHERE user_id=? AND key='user_avatar'",
        )
        .bind(owner_id)
        .fetch_optional(&mut *db)
        .await?,
        role: "owner".into(),
        status: "active".into(),
        joined_at: Some(created_at.to_owned()),
    }];
    let others: Vec<TeamPerson> = sqlx::query_as(
        "SELECT p.id,p.user_id,COALESCE(u.name,p.name) AS name,p.role,p.status,p.joined_at,
        a.value AS avatar
        FROM team_people p LEFT JOIN users u ON u.id=p.user_id
        LEFT JOIN user_settings a ON a.user_id=u.id AND a.key='user_avatar' AND p.status='active'
        WHERE p.team_id=? AND p.status IN ('active','invited')
        ORDER BY CASE WHEN p.status='active' THEN 0 ELSE 1 END, p.created_at, p.rowid",
    )
    .bind(tid)
    .fetch_all(db)
    .await?;
    rows.extend(others);
    Ok(rows)
}

pub async fn page(
    db: &SqlitePool,
    caller: &str,
    tid: &str,
    before: i64,
    limit: i64,
) -> ApiResult<TeamPage> {
    let mut tx = db.begin().await?;
    let acc = access(&mut tx, caller, tid, false).await?;
    let owner = &acc.owner_id;
    let members = members(&mut tx, owner, tid).await?;
    let people = people(
        &mut tx,
        owner,
        &acc.team.owner_name,
        &acc.team.created_at,
        tid,
    )
    .await?;
    let mut messages: Vec<TeamMessage> = sqlx::query_as(&format!(
        "{MESSAGES} AND seq>? AND seq<? ORDER BY seq DESC LIMIT ?"
    ))
    .bind(tid)
    .bind(acc.visible_after)
    .bind(before)
    .bind(if limit < 0 { -1 } else { limit + 1 })
    .fetch_all(&mut *tx)
    .await?;
    let has_more = limit > 0 && messages.len() > limit as usize;
    if has_more {
        messages.pop();
    }
    messages.reverse();
    let first = messages.first().map(|m| m.seq).unwrap_or(before);
    let assignments = sqlx::query_as(&format!(
        "{ASSIGNMENTS}
        AND EXISTS (SELECT 1 FROM team_messages m WHERE m.team_id=?2 AND m.seq>=?3 AND m.seq<?4
        AND (m.id=s.message_id OR m.id=a.response_id)) ORDER BY a.rowid"
    ))
    .bind(owner)
    .bind(tid)
    .bind(first)
    .bind(before)
    .fetch_all(&mut *tx)
    .await?;
    let active = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM team_assignments
        WHERE user_id=? AND team_id=? AND status IN ('queued','running') AND approval='approved')",
    )
    .bind(owner)
    .bind(tid)
    .fetch_one(&mut *tx)
    .await?;
    let has_boards = if acc.team.my_role == "owner" {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM team_boards WHERE user_id=? AND team_id=?)")
            .bind(owner)
            .bind(tid)
            .fetch_one(&mut *tx)
            .await?
    } else {
        false
    };
    let can_manage = acc.team.my_role == "owner";
    let can_send = acc.team.my_role == "owner" || acc.team.my_role == "executor";
    tx.commit().await?;
    Ok(TeamPage {
        has_boards,
        team: acc.team,
        members,
        people,
        messages,
        assignments,
        has_more,
        active,
        can_send,
        can_manage,
    })
}

pub async fn export(db: &SqlitePool, user: &str) -> ApiResult<Vec<TeamPage>> {
    let mut groups = Vec::new();
    for team in list_owned(db, user).await? {
        groups.push(page(db, user, &team.id, i64::MAX, -1).await?);
    }
    Ok(groups)
}

pub async fn save(
    db: &SqlitePool,
    user: &str,
    existing: Option<&str>,
    input: TeamInput,
) -> ApiResult<BotTeam> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let now = super::now_iso();
    let tid = if let Some(tid) = existing {
        let team = owned(&mut tx, user, tid).await?;
        if Some(team.revision) != input.revision {
            return Err(changed());
        }
        sqlx::query(
            "UPDATE bot_teams SET name=?,coordinator_id=?,allow_files=?,auto_approve_executors=?,
            revision=revision+1,updated_at=? WHERE id=? AND user_id=? AND chat_id IS NULL",
        )
        .bind(input.name.trim())
        .bind(&input.coordinator_id)
        .bind(input.allow_files)
        .bind(input.auto_approve_executors)
        .bind(&now)
        .bind(tid)
        .bind(user)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE team_members SET enabled=0 WHERE team_id=?")
            .bind(tid)
            .execute(&mut *tx)
            .await?;
        tid.to_owned()
    } else {
        let tid = id();
        sqlx::query(
            "INSERT INTO bot_teams(id,user_id,name,coordinator_id,allow_files,auto_approve_executors,created_at,updated_at)
            VALUES(?,?,?,?,?,?,?,?)",
        )
        .bind(&tid)
        .bind(user)
        .bind(input.name.trim())
        .bind(&input.coordinator_id)
        .bind(input.allow_files)
        .bind(input.auto_approve_executors)
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        tid
    };
    for m in input.members {
        let n = sqlx::query(
            "INSERT INTO team_members(team_id,bot_id,display_name,role,enabled,allow_files,joined_at)
            SELECT ?,id,name,?,1,?,? FROM bots WHERE id=? AND user_id=? AND archived_at IS NULL
            ON CONFLICT(team_id,bot_id) DO UPDATE SET display_name=excluded.display_name,
            role=excluded.role,enabled=1,allow_files=excluded.allow_files",
        )
        .bind(&tid)
        .bind(m.role.trim())
        .bind(m.allow_files)
        .bind(&now)
        .bind(m.bot_id)
        .bind(user)
        .execute(&mut *tx)
        .await?;
        if n.rows_affected() != 1 {
            return Err(changed());
        }
    }
    sqlx::query(
        "DELETE FROM memory_grants WHERE team_id=? AND NOT EXISTS(SELECT 1 FROM team_members m
        WHERE m.team_id=memory_grants.team_id AND m.bot_id=memory_grants.bot_id AND m.enabled=1)",
    )
    .bind(&tid)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE team_assignments AS a SET status='blocked',reason='member',finished_at=?
        WHERE user_id=? AND team_id=? AND status='queued' AND NOT EXISTS(
         SELECT 1 FROM team_sessions s JOIN team_members m ON m.bot_id=s.bot_id AND m.team_id=s.team_id
         JOIN team_messages msg ON msg.id=s.message_id AND msg.team_id=s.team_id
         WHERE s.id=a.session_id AND s.team_id=a.team_id AND m.enabled=1 AND m.role=a.role
         AND (msg.files_json='[]' OR (m.allow_files=1 AND ?=1)))",
    )
    .bind(&now)
    .bind(user)
    .bind(&tid)
    .bind(input.allow_files)
    .execute(&mut *tx)
    .await?;
    let team = owned(&mut tx, user, &tid).await?;
    tx.commit().await?;
    Ok(team)
}

pub async fn manage_people(
    db: &SqlitePool,
    caller: &str,
    tid: &str,
    action: TeamPersonAction,
) -> ApiResult<BotTeam> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let acc = access(&mut tx, caller, tid, true).await?;
    let now = super::now_iso();
    match action.action.as_str() {
        "invite" => {
            if acc.team.my_role != "owner" {
                return Err(ApiError::Forbidden("仅群主可邀请成员".into()));
            }
            let username = action
                .username
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 120)
                .ok_or_else(|| ApiError::BadRequest("请输入成员账号名".into()))?;
            let role = match action.role.as_deref().unwrap_or("observer") {
                "executor" => "executor",
                "observer" => "observer",
                _ => return Err(ApiError::BadRequest("请选择有效角色".into())),
            };
            let target: (String, String) = sqlx::query_as(
                "SELECT id,name FROM users WHERE LOWER(name)=LOWER(?) AND disabled_at IS NULL",
            )
            .bind(username)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ApiError::NotFound("未找到可用账号".into()))?;
            if target.0 == caller {
                return Err(ApiError::BadRequest("你已经是本群群主".into()));
            }
            let existing: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM team_people WHERE team_id=? AND user_id=? AND status IN ('active','invited')",
            )
            .bind(tid)
            .bind(&target.0)
            .fetch_one(&mut *tx)
            .await?;
            if existing > 0 {
                return Err(ApiError::Conflict("该成员已在群内或等待接受邀请".into()));
            }
            sqlx::query(
                "INSERT INTO team_people(id,team_id,user_id,name,role,status,created_at)
                VALUES(?,?,?,?,?,'invited',?)",
            )
            .bind(id())
            .bind(tid)
            .bind(&target.0)
            .bind(&target.1)
            .bind(role)
            .bind(&now)
            .execute(&mut *tx)
            .await?;
            sqlx::query("UPDATE bot_teams SET updated_at=? WHERE id=?")
                .bind(&now)
                .bind(tid)
                .execute(&mut *tx)
                .await?;
        }
        "accept" => {
            if acc.team.my_status != "invited" {
                return Err(ApiError::Conflict("邀请已处理或已失效".into()));
            }
            let n = sqlx::query(
                "UPDATE team_people SET status='active',joined_at=?,
                 visible_after=(SELECT coalesce(max(seq),0) FROM team_messages WHERE team_id=team_people.team_id)
                 WHERE team_id=? AND user_id=? AND status='invited'",
            )
            .bind(&now)
            .bind(tid)
            .bind(caller)
            .execute(&mut *tx)
            .await?;
            if n.rows_affected() != 1 {
                return Err(changed());
            }
            sqlx::query("UPDATE bot_teams SET revision=revision+1,updated_at=? WHERE id=?")
                .bind(&now)
                .bind(tid)
                .execute(&mut *tx)
                .await?;
        }
        "decline" => {
            if acc.team.my_status != "invited" {
                return Err(ApiError::Conflict("邀请已处理或已失效".into()));
            }
            sqlx::query(
                "UPDATE team_people SET status='declined' WHERE team_id=? AND user_id=? AND status='invited'",
            )
            .bind(tid)
            .bind(caller)
            .execute(&mut *tx)
            .await?;
            let mut team = acc.team;
            team.my_status = "declined".into();
            tx.commit().await?;
            return Ok(team);
        }
        "role" => {
            if acc.team.my_role != "owner" {
                return Err(ApiError::Forbidden("仅群主可调整成员角色".into()));
            }
            let person_id = action
                .person_id
                .as_deref()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ApiError::BadRequest("请选择成员".into()))?;
            let role = match action.role.as_deref() {
                Some("executor") => "executor",
                Some("observer") => "observer",
                _ => return Err(ApiError::BadRequest("请选择有效角色".into())),
            };
            let target_user: Option<String> = sqlx::query_scalar(
                "SELECT user_id FROM team_people WHERE id=? AND team_id=? AND status IN ('active','invited')",
            )
            .bind(person_id)
            .bind(tid)
            .fetch_optional(&mut *tx)
            .await?
            .flatten();
            let n = sqlx::query(
                "UPDATE team_people SET role=? WHERE id=? AND team_id=? AND status IN ('active','invited')",
            )
            .bind(role)
            .bind(person_id)
            .bind(tid)
            .execute(&mut *tx)
            .await?;
            if n.rows_affected() != 1 {
                return Err(missing());
            }
            if role == "observer"
                && let Some(uid) = target_user
            {
                sqlx::query(
                    "UPDATE team_assignments SET status='blocked',approval='rejected',reason='member',finished_at=?
                    WHERE team_id=? AND requested_by=? AND status='queued' AND approval='pending'",
                )
                .bind(&now)
                .bind(tid)
                .bind(uid)
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query("UPDATE bot_teams SET revision=revision+1,updated_at=? WHERE id=?")
                .bind(&now)
                .bind(tid)
                .execute(&mut *tx)
                .await?;
        }
        "remove" => {
            if acc.team.my_role != "owner" {
                return Err(ApiError::Forbidden("仅群主可移除成员".into()));
            }
            let person_id = action
                .person_id
                .as_deref()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ApiError::BadRequest("请选择成员".into()))?;
            let target_user: Option<String> = sqlx::query_scalar(
                "SELECT user_id FROM team_people WHERE id=? AND team_id=? AND status IN ('active','invited')",
            )
            .bind(person_id)
            .bind(tid)
            .fetch_optional(&mut *tx)
            .await?
            .flatten();
            let n = sqlx::query(
                "UPDATE team_people SET status='removed' WHERE id=? AND team_id=? AND status IN ('active','invited')",
            )
            .bind(person_id)
            .bind(tid)
            .execute(&mut *tx)
            .await?;
            if n.rows_affected() != 1 {
                return Err(missing());
            }
            if let Some(uid) = target_user {
                sqlx::query(
                    "UPDATE team_assignments SET status='blocked',approval='rejected',reason='member',finished_at=?
                    WHERE team_id=? AND requested_by=? AND status='queued' AND approval='pending'",
                )
                .bind(&now)
                .bind(tid)
                .bind(uid)
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query("UPDATE bot_teams SET revision=revision+1,updated_at=? WHERE id=?")
                .bind(&now)
                .bind(tid)
                .execute(&mut *tx)
                .await?;
        }
        "leave" => {
            if acc.team.my_role == "owner" {
                return Err(ApiError::BadRequest(
                    "群主保持在群内，可在群设置中调整成员".into(),
                ));
            }
            let n = sqlx::query(
                "UPDATE team_people SET status='removed' WHERE team_id=? AND user_id=? AND status='active'",
            )
            .bind(tid)
            .bind(caller)
            .execute(&mut *tx)
            .await?;
            if n.rows_affected() != 1 {
                return Err(missing());
            }
            sqlx::query(
                "UPDATE team_assignments SET status='blocked',approval='rejected',reason='member',finished_at=?
                WHERE team_id=? AND requested_by=? AND status='queued' AND approval='pending'",
            )
            .bind(&now)
            .bind(tid)
            .bind(caller)
            .execute(&mut *tx)
            .await?;
            sqlx::query("UPDATE bot_teams SET revision=revision+1,updated_at=? WHERE id=?")
                .bind(&now)
                .bind(tid)
                .execute(&mut *tx)
                .await?;
            let mut team = acc.team;
            team.my_status = "removed".into();
            tx.commit().await?;
            return Ok(team);
        }
        _ => {
            return Err(ApiError::BadRequest(
                "请选择邀请、接受、婉拒、调整角色、移除或退出".into(),
            ));
        }
    }
    let updated = access(&mut tx, caller, tid, false).await?.team;
    tx.commit().await?;
    Ok(updated)
}

async fn dispatch(
    db: &mut SqliteConnection,
    owner: &str,
    tid: &str,
    mid: String,
) -> ApiResult<TeamDispatch> {
    let assignments = sqlx::query_as(&format!(
        "{ASSIGNMENTS} AND s.message_id=?3 ORDER BY a.rowid"
    ))
    .bind(owner)
    .bind(tid)
    .bind(&mid)
    .fetch_all(db)
    .await?;
    Ok(TeamDispatch {
        message_id: mid,
        assignments,
    })
}

pub async fn enqueue(
    db: &SqlitePool,
    caller: &str,
    tid: &str,
    post: TeamPost,
    quota: i64,
) -> ApiResult<(TeamDispatch, String, bool)> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let acc = access(&mut tx, caller, tid, false).await?;
    if acc.team.my_role == "observer" {
        return Err(ApiError::Forbidden("观察者仅可查看群聊记录".into()));
    }
    let team = &acc.team;
    let owner = &acc.owner_id;
    let hash = crate::services::conversation_queue::fingerprint(
        &serde_json::to_string(&post).map_err(ApiError::internal)?,
        &[],
    );
    let previous: Option<(String, String, String, i64)> = sqlx::query_as(
        "SELECT id,request_hash,coalesce(author_id,''),seq FROM team_messages WHERE team_id=? AND client_msg_id=?",
    )
    .bind(tid)
    .bind(&post.client_msg_id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((mid, old, author, seq)) = previous {
        if hash != old || author != caller || seq <= acc.visible_after {
            return Err(ApiError::Conflict("请为新消息使用新的请求标识".into()));
        }
        let d = dispatch(&mut tx, owner, tid, mid).await?;
        let should_drain = d
            .assignments
            .iter()
            .any(|a| a.status == "queued" && a.approval == "approved");
        return Ok((d, owner.clone(), should_drain));
    }
    if team.revision != post.revision {
        return Err(changed());
    }
    let members = members(&mut tx, owner, tid).await?;
    let targets: &[String] = if !post.mentions.is_empty() {
        &post.mentions
    } else if !team.shared {
        std::slice::from_ref(&team.coordinator_id)
    } else {
        &[]
    };
    let mut selected = Vec::new();
    for bot in targets {
        let member = members
            .iter()
            .find(|m| m.enabled && m.available && m.bot_id == *bot)
            .ok_or_else(changed)?;
        let can_read_files = team.allow_files && member.allow_files;
        if (!post.file_ids.is_empty() || !post.attachments.is_empty()) && !can_read_files {
            return Err(ApiError::Forbidden("请选择已开启资料阅读的成员".into()));
        }
        selected.push(member);
    }
    if !selected.is_empty() {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM team_assignments WHERE user_id=?
            AND status IN ('queued','running')",
        )
        .bind(owner)
        .fetch_one(&mut *tx)
        .await?;
        if count + selected.len() as i64 > 32 {
            return Err(ApiError::TooManyRequests(
                "群成员正在处理消息，稍后可继续发送".into(),
            ));
        }
    }
    if team.shared && !post.file_ids.is_empty() {
        return Err(ApiError::BadRequest("请从本机重新选择并发送群文件".into()));
    }
    let mid = id();
    let mut files = files::publish(&mut tx, caller, &acc, &mid, &post.attachments, quota).await?;
    for file in &post.file_ids {
        let (id, name, size): (String, String, i64) =
            sqlx::query_as("SELECT id,name,size FROM files WHERE id=? AND user_id=?")
                .bind(file)
                .bind(caller)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(|| ApiError::NotFound("请重新选择群资料".into()))?;
        if !crate::services::teams::text_file(&name, size) {
            return Err(ApiError::BadRequest(
                "请选择 128 KB 以内的 TXT、MD、CSV 或 JSON 文件".into(),
            ));
        }
        files.push(TeamFile { id, name, size });
    }
    let mut quotes = Vec::new();
    let boundary = files::audience(&mut tx, tid).await?;
    for quote in &post.quote_ids {
        let row: TeamMessage = sqlx::query_as(&format!("{MESSAGES} AND id=? AND seq>?"))
            .bind(tid)
            .bind(quote)
            .bind(boundary)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ApiError::NotFound("请移除引用，或选择全体群成员可见的消息".into()))?;
        quotes.push(TeamQuote {
            id: row.id,
            author_id: row.author_id,
            display_name: row.display_name,
            excerpt: row.content.chars().take(2000).collect(),
        });
    }
    let now = super::now_iso();
    sqlx::query(
        "INSERT INTO team_messages(id,team_id,client_msg_id,request_hash,role,author_id,display_name,
        content,mentions_json,files_json,quotes_json,created_at) VALUES(?,?,?,?,'user',?,?,?,?,?,?,?)",
    )
    .bind(&mid)
    .bind(tid)
    .bind(post.client_msg_id)
    .bind(hash)
    .bind(caller)
    .bind(&acc.caller_name)
    .bind(post.text.trim())
    .bind(sqlx::types::Json(&post.mentions))
    .bind(sqlx::types::Json(&files))
    .bind(sqlx::types::Json(&quotes))
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    if team.shared {
        for file in &files {
            sqlx::query("INSERT INTO team_file_links(team_id,message_id,file_id) VALUES(?,?,?)")
                .bind(tid)
                .bind(&mid)
                .bind(&file.id)
                .execute(&mut *tx)
                .await?;
        }
    }
    let auto_approved = team.my_role == "owner" || team.auto_approve_executors;
    let approval = if auto_approved { "approved" } else { "pending" };
    let requested_by = if team.my_role == "owner" {
        None
    } else {
        Some(caller)
    };
    let approved_by = if auto_approved {
        Some(owner.as_str())
    } else {
        None
    };
    for m in &selected {
        let sid = id();
        sqlx::query(
            "INSERT INTO team_sessions(id,team_id,bot_id,message_id,created_at) VALUES(?,?,?,?,?)",
        )
        .bind(&sid)
        .bind(tid)
        .bind(&m.bot_id)
        .bind(&mid)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO team_assignments(id,user_id,team_id,session_id,display_name,role,status,
            approval,requested_by,approved_by,created_at)
            VALUES(?,?,?,?,?,?,'queued',?,?,?,?)",
        )
        .bind(id())
        .bind(owner)
        .bind(tid)
        .bind(&sid)
        .bind(&m.display_name)
        .bind(&m.role)
        .bind(approval)
        .bind(requested_by)
        .bind(approved_by)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE bot_teams SET updated_at=? WHERE id=?")
        .bind(&now)
        .bind(tid)
        .execute(&mut *tx)
        .await?;
    let result = dispatch(&mut tx, owner, tid, mid).await?;
    tx.commit().await?;
    let should_drain = auto_approved && !selected.is_empty();
    Ok((result, owner.clone(), should_drain))
}

pub async fn decide_approval(
    db: &SqlitePool,
    owner: &str,
    tid: &str,
    action: TeamApprovalAction,
) -> ApiResult<(TeamDispatch, bool)> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let _team = owned(&mut tx, owner, tid).await?;
    let now = super::now_iso();
    let pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM team_assignments a JOIN team_sessions s ON s.id=a.session_id
        WHERE a.user_id=? AND a.team_id=? AND s.message_id=? AND a.status='queued' AND a.approval='pending'",
    )
    .bind(owner)
    .bind(tid)
    .bind(&action.message_id)
    .fetch_one(&mut *tx)
    .await?;
    if pending == 0 {
        return Err(ApiError::Conflict("该请求已处理或已失效".into()));
    }
    let should_drain = match action.decision.as_str() {
        "approve" => {
            sqlx::query(
                "UPDATE team_assignments SET approval='approved',approved_by=?
                WHERE user_id=? AND team_id=? AND status='queued' AND approval='pending'
                AND session_id IN (SELECT id FROM team_sessions WHERE team_id=? AND message_id=?)",
            )
            .bind(owner)
            .bind(owner)
            .bind(tid)
            .bind(tid)
            .bind(&action.message_id)
            .execute(&mut *tx)
            .await?;
            true
        }
        "reject" => {
            sqlx::query(
                "UPDATE team_assignments SET approval='rejected',status='blocked',reason='rejected',finished_at=?
                WHERE user_id=? AND team_id=? AND status='queued' AND approval='pending'
                AND session_id IN (SELECT id FROM team_sessions WHERE team_id=? AND message_id=?)",
            )
            .bind(&now)
            .bind(owner)
            .bind(tid)
            .bind(tid)
            .bind(&action.message_id)
            .execute(&mut *tx)
            .await?;
            false
        }
        _ => return Err(ApiError::BadRequest("请选择批准或拒绝".into())),
    };
    sqlx::query("UPDATE bot_teams SET updated_at=? WHERE id=?")
        .bind(&now)
        .bind(tid)
        .execute(&mut *tx)
        .await?;
    let result = dispatch(&mut tx, owner, tid, action.message_id).await?;
    tx.commit().await?;
    Ok((result, should_drain))
}

pub struct Job {
    pub team_id: String,
    pub task: TeamAssignment,
    pub post: TeamMessage,
}

pub async fn claim(db: &SqlitePool, user: &str) -> ApiResult<Option<Job>> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let next: Option<(String, String)> = sqlx::query_as(
        "UPDATE team_assignments SET status='running',
        started_at=?1 WHERE id=(SELECT id FROM team_assignments WHERE user_id=?2 AND status='queued'
        AND approval='approved' ORDER BY rowid LIMIT 1) AND NOT EXISTS(SELECT 1 FROM team_assignments WHERE user_id=?2
        AND status='running') RETURNING team_id,id",
    )
    .bind(super::now_iso())
    .bind(user)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((team_id, id)) = next else {
        return Ok(None);
    };
    let task: TeamAssignment = sqlx::query_as(&format!("{ASSIGNMENTS} AND a.id=?3"))
        .bind(user)
        .bind(&team_id)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    let post = sqlx::query_as(&format!("{MESSAGES} AND id=?"))
        .bind(&team_id)
        .bind(&task.message_id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(Job {
        team_id,
        task,
        post,
    }))
}

async fn still_visible(db: &mut SqliteConnection, job: &Job) -> ApiResult<bool> {
    let allowed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM team_assignments a
          JOIN team_sessions s ON s.id=a.session_id
          JOIN team_members b ON b.team_id=a.team_id AND b.bot_id=s.bot_id
          JOIN bot_teams t ON t.id=a.team_id
          JOIN team_messages m ON m.id=s.message_id AND m.team_id=a.team_id
         WHERE a.id=?1 AND a.status='running' AND a.approval='approved'
           AND (a.requested_by IS NULL OR EXISTS(
             SELECT 1 FROM team_people p WHERE p.team_id=a.team_id AND p.user_id=a.requested_by
               AND p.status='active' AND p.role='executor' AND p.visible_after<m.seq))
           AND b.enabled=1 AND (m.files_json='[]' OR (b.allow_files=1 AND t.allow_files=1))
           AND NOT EXISTS(SELECT 1 FROM team_people p WHERE p.team_id=a.team_id AND p.status='active' AND p.visible_after>=m.seq)
           AND NOT EXISTS(SELECT 1 FROM team_file_links l JOIN team_files f ON f.id=l.file_id
             WHERE l.message_id=m.id AND f.content IS NULL))"
    ).bind(&job.task.id).fetch_one(db).await?;
    Ok(allowed)
}

pub async fn authorize(db: &SqlitePool, user: &str, job: &Job) -> ApiResult<bool> {
    if !still_visible(&mut *db.acquire().await?, job).await? {
        return Ok(false);
    }
    let result = sqlx::query(
        "UPDATE team_assignments AS a SET provider=?,model=?
        WHERE id=? AND user_id=? AND team_id=? AND status='running' AND approval='approved' AND EXISTS(
            SELECT 1 FROM team_sessions s JOIN bot_teams t ON t.id=s.team_id
            JOIN users u ON u.id=t.user_id JOIN bots b ON b.id=s.bot_id AND b.user_id=u.id
            JOIN team_members m ON m.team_id=t.id AND m.bot_id=b.id
            WHERE s.id=a.session_id AND t.id=a.team_id AND u.id=a.user_id AND u.disabled_at IS NULL
            AND b.archived_at IS NULL AND m.enabled=1 AND m.role=a.role
            AND (? OR (t.allow_files=1 AND m.allow_files=1)))",
    )
    .bind(&job.task.provider)
    .bind(&job.task.model)
    .bind(&job.task.id)
    .bind(user)
    .bind(&job.team_id)
    .bind(job.post.files.is_empty())
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn finish(db: &SqlitePool, user: &str, job: &Job, answer: Option<&str>) -> ApiResult<()> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let now = super::now_iso();
    let t = &job.task;
    let revoked = answer.is_some() && !still_visible(&mut tx, job).await?;
    let response = if let Some(text) = answer.filter(|_| !revoked) {
        let mid = id();
        sqlx::query(
            "INSERT INTO team_messages(id,team_id,role,author_id,display_name,content,created_at)
            VALUES(?,?,'assistant',?,?,?,?)",
        )
        .bind(&mid)
        .bind(&job.team_id)
        .bind(&t.bot_id)
        .bind(&t.display_name)
        .bind(text)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        Some(mid)
    } else {
        None
    };
    let n = sqlx::query(
        "UPDATE team_assignments SET status=?,reason=?,response_id=?,
        input_tokens=?,output_tokens=?,cost_usd=?,estimated=?,finished_at=?
        WHERE id=? AND user_id=? AND team_id=? AND status='running'",
    )
    .bind(if revoked { "blocked" } else { &t.status })
    .bind(if revoked {
        Some("member")
    } else {
        t.reason.as_deref()
    })
    .bind(response)
    .bind(t.input_tokens)
    .bind(t.output_tokens)
    .bind(t.cost_usd)
    .bind(t.estimated)
    .bind(&now)
    .bind(&t.id)
    .bind(user)
    .bind(&job.team_id)
    .execute(&mut *tx)
    .await?;
    if n.rows_affected() == 1 {
        sqlx::query("UPDATE bot_teams SET updated_at=? WHERE user_id=? AND id=?")
            .bind(&now)
            .bind(user)
            .bind(&job.team_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
    }
    Ok(())
}

pub async fn recover(db: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE team_assignments SET status='interrupted',reason='restart',finished_at=?
        WHERE status IN ('queued','running') AND approval='approved'",
    )
    .bind(super::now_iso())
    .execute(db)
    .await?;
    Ok(())
}
