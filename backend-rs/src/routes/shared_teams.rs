mod assignments;
mod files;
mod messages;
mod people;

use crate::auth::Device;
use crate::db::now_iso;
use crate::db::teams::{
    BotTeam, TeamAssignment, TeamDispatch, TeamFile, TeamMember, TeamMessage, TeamPerson, TeamQuote,
};
use crate::error::{ApiError, ApiResult};
use crate::events::Event;
use crate::state::AppState;
pub use assignments::bind_inference;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{Sqlite, SqliteConnection, Transaction};
use std::collections::HashSet;

pub fn router() -> Router<AppState> {
    let rooms = Router::new()
        .route("/", get(list).post(create))
        .route("/inbox/ready", get(ready_assignments))
        .route("/{id}", get(messages::page).put(update))
        .route("/{id}/people", post(people::change))
        .route("/{id}/messages", post(messages::send))
        .route("/{id}/events", get(messages::events))
        .route("/{id}/read", post(messages::read))
        .route("/{id}/bindings", post(assignments::bind))
        .route("/{id}/approvals", post(assignments::approve))
        .route("/{id}/assignments", get(assignments::inbox))
        .route("/{id}/assignments/{aid}/{action}", post(assignments::act))
        .route(
            "/{id}/files",
            get(files::list)
                .post(files::upload)
                .layer(DefaultBodyLimit::max(1024 * 1024)),
        )
        .route(
            "/{id}/files/{file}",
            get(files::download)
                .delete(files::withdraw)
                .patch(files::pin),
        )
        .route_layer(axum::middleware::map_response(private));
    Router::new().nest("/v1/shared-teams", rooms)
}

#[derive(Serialize, sqlx::FromRow)]
struct ReadyAssignment {
    bot_id: String,
    team_id: String,
    id: String,
}

async fn ready_assignments(
    State(s): State<AppState>,
    d: Device,
) -> ApiResult<Json<Vec<ReadyAssignment>>> {
    assignments::recover(&s, &d.user_id).await?;
    let rows = sqlx::query_as("SELECT a.team_id,a.id,a.bot_id FROM shared_assignments a
        JOIN shared_bots b ON b.team_id=a.team_id AND b.bot_id=a.bot_id AND b.enabled=1
        JOIN shared_people p ON p.team_id=a.team_id AND p.role='owner' AND p.status='active' AND p.user_id=a.owner
        WHERE a.owner=?1 AND b.device_id=?2 AND a.approval='approved' AND a.status='queued'
        AND a.deadline>unixepoch() AND a.request_id IS NULL
        AND NOT EXISTS(SELECT 1 FROM shared_assignments x WHERE x.owner=?1 AND x.status='running')
        ORDER BY a.rowid LIMIT 64").bind(&d.user_id).bind(&d.id).fetch_all(&s.db).await?;
    Ok(Json(rows))
}

fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn missing() -> ApiError {
    ApiError::NotFound("请重新打开可访问的群聊".into())
}

fn stale() -> ApiError {
    ApiError::Conflict("群聊信息已变更，请刷新后核对".into())
}

fn denied() -> ApiError {
    ApiError::Forbidden("当前身份没有这项群聊权限".into())
}

fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b':'))
}

fn digest(value: &impl Serialize) -> ApiResult<String> {
    Ok(crate::auth::hash_token(
        &serde_json::to_string(value).map_err(ApiError::internal)?,
    ))
}

#[derive(sqlx::FromRow)]
struct Access {
    owner: String,
    id: String,
    role: String,
    status: String,
    name: String,
    visible_after: i64,
    event_after: i64,
    read_seq: i64,
    revision: i64,
    allow_files: bool,
    auto_approve_executors: bool,
}

impl Access {
    fn require_owner(&self) -> ApiResult<()> {
        if self.role == "owner" && self.status == "active" {
            Ok(())
        } else {
            Err(denied())
        }
    }

    fn can_send(&self) -> bool {
        self.status == "active" && self.role != "observer"
    }

    fn require_send(&self, state: &AppState) -> ApiResult<()> {
        if !self.can_send() {
            return Err(denied());
        }
        crate::services::teams::shared_writable(state, &self.owner)
    }
}

async fn access(
    db: &mut SqliteConnection,
    device: &Device,
    room: &str,
    invited: bool,
) -> ApiResult<Access> {
    sqlx::query_as("SELECT t.owner,p.id,p.role,p.status,u.name,p.visible_after,p.event_after,p.read_seq,t.revision,t.allow_files,t.auto_approve_executors
        FROM shared_people p JOIN shared_teams t ON p.team_id=t.id JOIN users o ON t.owner=o.id
        JOIN users u ON u.id=p.user_id JOIN devices d ON d.user_id=u.id
        WHERE p.team_id=? AND p.user_id=? AND d.id=? AND d.revoked_at IS NULL AND d.token_hash=?
        AND o.disabled_at IS NULL AND u.disabled_at IS NULL AND (p.status='active' OR (p.status='invited' AND ?))")
        .bind(room).bind(&device.user_id).bind(&device.id).bind(&device.token_hash).bind(invited)
        .fetch_optional(db).await?.ok_or_else(missing)
}

const SUMMARY: &str = "SELECT t.id,t.name,t.coordinator_id,t.allow_files,t.auto_approve_executors,t.revision,
    t.created_at,t.updated_at,p.id AS membership_id,p.role AS my_role,p.status AS my_status,u.name AS owner_name,1 AS shared,
    CASE WHEN p.status='active' THEN (SELECT COUNT(*) FROM shared_messages m WHERE m.team_id=t.id AND m.seq>p.read_seq
        AND (m.role='assistant' OR m.author_id<>p.user_id)) ELSE 0 END AS unread_count,
    (SELECT COUNT(*) FROM shared_people h WHERE h.team_id=t.id AND h.status='active') AS people_count,
    CASE WHEN p.role='owner' THEN (SELECT COUNT(*) FROM shared_assignments a WHERE a.team_id=t.id AND a.status='queued' AND a.approval='pending') ELSE 0 END AS pending_approvals
    FROM shared_teams t JOIN users u ON u.id=t.owner JOIN shared_people p ON p.team_id=t.id
    WHERE p.user_id=? AND p.status IN ('active','invited') AND u.disabled_at IS NULL";

async fn summary(db: &mut SqliteConnection, user: &str, room: &str) -> ApiResult<BotTeam> {
    sqlx::query_as(&format!("{SUMMARY} AND t.id=?"))
        .bind(user)
        .bind(room)
        .fetch_optional(db)
        .await?
        .ok_or_else(missing)
}

#[derive(Serialize, sqlx::FromRow)]
struct Summary {
    #[serde(flatten)]
    #[sqlx(flatten)]
    team: BotTeam,
    unread_count: i64,
    membership_id: String,
}

async fn list(State(state): State<AppState>, d: Device) -> ApiResult<Json<Vec<Summary>>> {
    assignments::recover(&state, &d.user_id).await?;
    Ok(Json(
        sqlx::query_as(&format!("{SUMMARY} AND EXISTS(SELECT 1 FROM devices d JOIN users me ON me.id=d.user_id
            WHERE d.id=? AND d.user_id=p.user_id AND d.revoked_at IS NULL AND d.token_hash=? AND me.disabled_at IS NULL)
            ORDER BY t.updated_at DESC,t.id"))
            .bind(d.user_id)
            .bind(d.id)
            .bind(d.token_hash)
            .fetch_all(&state.db)
            .await?,
    ))
}

struct Change<'a> {
    kind: &'a str,
    message_id: Option<&'a str>,
    affected: Option<(&'a str, &'a str)>,
}

impl<'a> Change<'a> {
    fn new(kind: &'a str) -> Self {
        Self {
            kind,
            message_id: None,
            affected: None,
        }
    }
}

async fn commit(
    state: &AppState,
    mut tx: Transaction<'_, Sqlite>,
    room: &str,
    change: Change<'_>,
) -> ApiResult<()> {
    let now = now_iso();
    let revision: i64 =
        sqlx::query_scalar("UPDATE shared_teams SET updated_at=? WHERE id=? RETURNING revision")
            .bind(&now)
            .bind(room)
            .fetch_one(&mut *tx)
            .await?;
    let seq = sqlx::query(
        "INSERT INTO shared_events(team_id,kind,message_id,revision,created_at) VALUES(?,?,?,?,?)",
    )
    .bind(room)
    .bind(change.kind)
    .bind(change.message_id)
    .bind(revision)
    .bind(&now)
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    let mut recipients: Vec<String> =
        sqlx::query_scalar("SELECT user_id FROM shared_people WHERE team_id=? AND status='active'")
            .bind(room)
            .fetch_all(&mut *tx)
            .await?;
    if let Some((target, _)) = change.affected
        && !recipients.iter().any(|id| id == target)
    {
        recipients.push(target.into());
    }
    let mut notifications = Vec::with_capacity(recipients.len());
    for user_id in recipients {
        let kind = change
            .affected
            .filter(|(target, _)| *target == user_id)
            .map(|(_, kind)| kind)
            .unwrap_or("team.changed");
        let payload = json!({"team_id":room,"revision":revision,"cursor":seq});
        let (seq, ts) = crate::db::events::insert(
            &mut *tx,
            crate::db::events::NewEvent {
                user_id: &user_id,
                bot_id: "",
                kind,
                conversation_id: None,
                turn_id: None,
                message_seq: None,
                payload_json: &payload.to_string(),
            },
        )
        .await?;
        notifications.push(Event {
            seq,
            user_id,
            bot_id: String::new(),
            event: kind.to_owned(),
            conversation_id: None,
            turn_id: None,
            message_seq: None,
            payload,
            ts,
        });
    }
    tx.commit().await?;
    for evt in notifications {
        state.bus.publish_event(evt);
    }
    Ok(())
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PublishedBot {
    bot_id: String,
    display_name: String,
    avatar: Option<String>,
    #[serde(default)]
    role: String,
    #[serde(default)]
    allow_files: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Invite {
    username: String,
    role: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Input {
    client_team_id: Option<String>,
    name: String,
    members: Vec<PublishedBot>,
    coordinator_id: String,
    #[serde(default)]
    allow_files: bool,
    #[serde(default)]
    auto_approve_executors: bool,
    revision: Option<i64>,
    invite: Option<Invite>,
}

impl Input {
    fn validate(&self) -> ApiResult<()> {
        let mut unique = HashSet::new();
        if self.name.trim().is_empty()
            || self.name.chars().count() > 64
            || self.name.chars().any(char::is_control)
            || !(1..=8).contains(&self.members.len())
            || !self.members.iter().any(|m| m.bot_id == self.coordinator_id)
            || self.members.iter().any(|m| {
                !valid_id(&m.bot_id)
                    || !unique.insert(&m.bot_id)
                    || m.display_name.trim().is_empty()
                    || m.display_name.chars().count() > 80
                    || m.display_name.chars().any(char::is_control)
                    || m.role.chars().count() > 240
                    || m.avatar
                        .as_deref()
                        .is_some_and(|a| !a.is_empty() && (!a.starts_with("clay:") || !valid_id(a)))
            })
        {
            return Err(ApiError::BadRequest(
                "请核对群名和公开助手信息，选择 1 至 8 位助手及一位协调者".into(),
            ));
        }
        Ok(())
    }

    async fn publish(&self, db: &mut SqliteConnection, room: &str, device: &str) -> ApiResult<()> {
        sqlx::query("UPDATE shared_bots SET enabled=0 WHERE team_id=?")
            .bind(room)
            .execute(&mut *db)
            .await?;
        for bot in &self.members {
            sqlx::query("INSERT INTO shared_bots(team_id,bot_id,display_name,avatar,role,allow_files,device_id)
                VALUES(?,?,?,?,?,?,?) ON CONFLICT(team_id,bot_id) DO UPDATE SET enabled=1,display_name=excluded.display_name,
                role=excluded.role,allow_files=excluded.allow_files,avatar=excluded.avatar")
                .bind(room).bind(&bot.bot_id).bind(bot.display_name.trim()).bind(&bot.avatar).bind(&bot.role)
                .bind(bot.allow_files).bind(device).execute(&mut *db).await?;
        }
        sqlx::query("UPDATE shared_bots SET device_id=NULL,binding=binding+1 WHERE team_id=? AND enabled=0 AND device_id IS NOT NULL")
            .bind(room).execute(&mut *db).await?;
        Ok(())
    }
}

async fn create(
    State(state): State<AppState>,
    d: Device,
    Json(input): Json<Input>,
) -> ApiResult<(StatusCode, Json<BotTeam>)> {
    crate::services::teams::shared_writable(&state, &d.user_id)?;
    input.validate()?;
    let client = input
        .client_team_id
        .as_deref()
        .filter(|s| valid_id(s))
        .ok_or_else(|| ApiError::BadRequest("请提供本次建群请求标识".into()))?;
    let hash = digest(&input)?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let prior: Option<(String, String)> = sqlx::query_as(
        "SELECT id,request_hash FROM shared_teams WHERE owner=? AND client_team_id=?",
    )
    .bind(&d.user_id)
    .bind(client)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((room, old)) = prior {
        if old != hash {
            return Err(stale());
        }
        access(&mut tx, &d, &room, false).await?;
        return Ok((
            StatusCode::OK,
            Json(summary(&mut tx, &d.user_id, &room).await?),
        ));
    }
    let room = format!("st-{}", id());
    let now = now_iso();
    sqlx::query("INSERT INTO shared_teams(id,owner,client_team_id,request_hash,name,coordinator_id,allow_files,auto_approve_executors,created_at,updated_at)
        VALUES(?,?,?,?,?,?,?,?,?,?)")
        .bind(&room).bind(&d.user_id).bind(client).bind(hash).bind(input.name.trim()).bind(&input.coordinator_id)
        .bind(input.allow_files).bind(input.auto_approve_executors).bind(&now).bind(&now).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO shared_people(id,team_id,user_id,role,status,joined_at) VALUES(?,?,?,'owner','active',?)")
        .bind(id()).bind(&room).bind(&d.user_id).bind(&now).execute(&mut *tx).await?;
    access(&mut tx, &d, &room, false).await?;
    input.publish(&mut tx, &room, &d.id).await?;
    let mut change = Change::new("created");
    let target;
    if let Some(invite) = input.invite {
        target = people::invite(&mut tx, &room, invite).await?;
        change.affected = Some((&target, "team.invited"));
    }
    let result = summary(&mut tx, &d.user_id, &room).await?;
    commit(&state, tx, &room, change).await?;
    Ok((StatusCode::CREATED, Json(result)))
}

async fn update(
    State(state): State<AppState>,
    d: Device,
    Path(room): Path<String>,
    Json(input): Json<Input>,
) -> ApiResult<Json<BotTeam>> {
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let acc = access(&mut tx, &d, &room, false).await?;
    acc.require_owner()?;
    acc.require_send(&state)?;
    input.validate()?;
    if input.revision != Some(acc.revision) || input.invite.is_some() {
        return Err(stale());
    }
    sqlx::query("UPDATE shared_teams SET name=?,coordinator_id=?,allow_files=?,auto_approve_executors=?,revision=revision+1,updated_at=? WHERE id=?")
        .bind(input.name.trim()).bind(&input.coordinator_id).bind(input.allow_files).bind(input.auto_approve_executors)
        .bind(now_iso()).bind(&room).execute(&mut *tx).await?;
    input.publish(&mut tx, &room, &d.id).await?;
    invalidate(&mut tx, &room, "settings").await?;
    let result = summary(&mut tx, &d.user_id, &room).await?;
    commit(&state, tx, &room, Change::new("settings")).await?;
    Ok(Json(result))
}

async fn invalidate(db: &mut SqliteConnection, room: &str, reason: &str) -> ApiResult<()> {
    sqlx::query("UPDATE shared_assignments SET status='blocked',reason=?,finished_at=? WHERE team_id=? AND status IN ('running','queued')")
        .bind(reason).bind(now_iso()).bind(room).execute(db).await?;
    Ok(())
}

async fn private(mut response: axum::response::Response) -> axum::response::Response {
    use axum::http::{HeaderValue, header};
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
}
