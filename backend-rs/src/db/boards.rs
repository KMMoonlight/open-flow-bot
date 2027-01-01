use crate::error::{ApiError, ApiResult};
use serde::{Deserialize, Serialize};
use sqlx::{SqliteConnection, SqlitePool};
use ts_rs::TS;

#[derive(Serialize, sqlx::FromRow, TS)]
pub struct BoardDecision {
    pub id: String,
    pub kind: String,
    pub item: Option<String>,
}

pub async fn decisions(
    conn: &mut SqliteConnection,
    user: &str,
    team: &str,
) -> ApiResult<Vec<BoardDecision>> {
    Ok(
        sqlx::query_as("SELECT id,kind,item FROM board_decisions WHERE user_id=? AND team_id=?")
            .bind(user)
            .bind(team)
            .fetch_all(conn)
            .await?,
    )
}

pub async fn require_decision(
    conn: &mut SqliteConnection,
    user: &str,
    board: &str,
    kind: &str,
    item: Option<&str>,
) -> ApiResult<()> {
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM board_decisions
       WHERE user_id=? AND id=? AND kind=? AND item IS ?)",
    )
    .bind(user)
    .bind(board)
    .bind(kind)
    .bind(item)
    .fetch_one(conn)
    .await?;
    if !active {
        return Err(changed());
    }
    Ok(())
}

#[derive(Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct BoardSpec {
    pub key: String,
    pub goal: String,
    pub owner: String,
    pub kind: String,
    pub condition: String,
    pub depends: Vec<String>,
    pub files: Vec<String>,
    pub path: Option<String>,
    pub rows: Option<usize>,
    pub tokens: i64,
    pub retries: usize,
}

#[derive(Clone, Serialize, Deserialize, TS)]
pub struct BoardSource {
    pub id: String,
    pub name: String,
    pub sha256: String,
}
#[derive(Clone, Serialize, Deserialize, TS)]
pub struct BoardRun {
    pub id: String,
    pub state: String,
    pub started: String,
    pub finished: Option<String>,
    pub model: String,
    pub tokens: i64,
    pub estimated: bool,
    pub cost_usd: Option<f64>,
    pub versions: Vec<String>,
    pub output: Option<String>,
    pub sha256: Option<String>,
    pub summary: String,
}
#[derive(Clone, Serialize, Deserialize, TS)]
pub struct BoardTask {
    pub spec: BoardSpec,
    pub owner_name: String,
    pub role: String,
    pub state: String,
    pub reason: String,
    pub feedback: String,
    pub sources: Vec<BoardSource>,
    pub approved_by: Option<String>,
    pub runs: Vec<BoardRun>,
}
#[derive(Clone, Serialize, Deserialize, TS)]
pub struct TaskBoard {
    pub id: String,
    pub team_id: String,
    pub goal: String,
    pub coordinator: String,
    pub coordinator_name: String,
    pub revision: i64,
    pub state: String,
    pub budget: i64,
    pub parallel: usize,
    pub automatic: bool,
    pub tasks: Vec<BoardTask>,
    pub updated_at: String,
    pub confirmed_by: Option<String>,
}
#[derive(Serialize, TS, sqlx::FromRow)]
pub struct BoardNote {
    pub id: String,
    pub board_id: String,
    pub source: String,
    pub body: String,
    pub created_at: String,
}
pub fn missing() -> ApiError {
    ApiError::NotFound("请从群聊任务板选择任务".into())
}
pub fn changed() -> ApiError {
    ApiError::Conflict("任务版本已更新，请查看最新进度".into())
}
fn decode(raw: String) -> ApiResult<TaskBoard> {
    serde_json::from_str(&raw).map_err(ApiError::internal)
}
fn encode(board: &TaskBoard) -> ApiResult<String> {
    serde_json::to_string(board).map_err(ApiError::internal)
}
pub async fn get(conn: &mut SqliteConnection, user: &str, id: &str) -> ApiResult<TaskBoard> {
    let row = sqlx::query_scalar("SELECT body FROM team_boards WHERE user_id=? AND id=?")
        .bind(user)
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(missing)?;
    decode(row)
}
pub async fn previous(
    conn: &mut SqliteConnection,
    user: &str,
    key: &str,
    fingerprint: &str,
) -> ApiResult<Option<TaskBoard>> {
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT fingerprint,body FROM team_boards WHERE user_id=? AND request_key=?",
    )
    .bind(user)
    .bind(key)
    .fetch_optional(conn)
    .await?;
    match row {
        Some((f, raw)) if f == fingerprint => Ok(Some(decode(raw)?)),
        Some(_) => Err(changed()),
        None => Ok(None),
    }
}
pub async fn list(
    conn: &mut SqliteConnection,
    user: &str,
    tid: Option<&str>,
) -> ApiResult<Vec<TaskBoard>> {
    let rows:Vec<String>=sqlx::query_scalar("SELECT body FROM team_boards WHERE user_id=?1 AND (?2 IS NULL OR team_id=?2) ORDER BY updated_at DESC")
 .bind(user).bind(tid).fetch_all(conn).await?;
    rows.into_iter().map(decode).collect()
}
pub async fn active(conn: &mut SqliteConnection, user: &str) -> ApiResult<Vec<TaskBoard>> {
    let rows:Vec<String>=sqlx::query_scalar("SELECT body FROM team_boards WHERE user_id=? AND state IN ('active','stopping') ORDER BY rowid")
 .bind(user).fetch_all(conn).await?;
    rows.into_iter().map(decode).collect()
}
pub async fn insert(
    conn: &mut SqliteConnection,
    user: &str,
    key: &str,
    fingerprint: &str,
    b: &TaskBoard,
) -> ApiResult<()> {
    sqlx::query("INSERT INTO team_boards (id,user_id,team_id,request_key,fingerprint,revision,state,body,updated_at) VALUES(?,?,?,?,?,?,?,?,?)")
 .bind(&b.id).bind(user).bind(&b.team_id).bind(key).bind(fingerprint).bind(b.revision).bind(&b.state).bind(encode(b)?).bind(&b.updated_at).execute(conn).await?;
    Ok(())
}
pub async fn save(conn: &mut SqliteConnection, user: &str, b: &mut TaskBoard) -> ApiResult<()> {
    b.updated_at = super::now_iso();
    b.revision += 1;
    let n=sqlx::query("UPDATE team_boards SET body=?,revision=?,state=?,updated_at=? WHERE user_id=? AND id=? AND revision=?")
 .bind(encode(b)?).bind(b.revision).bind(&b.state).bind(&b.updated_at).bind(user).bind(&b.id).bind(b.revision-1).execute(conn).await?;
    if n.rows_affected() != 1 {
        return Err(changed());
    }
    Ok(())
}
pub async fn reserve(
    conn: &mut SqliteConnection,
    user: &str,
    id: &str,
    task: &BoardTask,
    run: &BoardRun,
) -> ApiResult<()> {
    sqlx::query("INSERT INTO board_runs(id,user_id,board_id,task_key,attempt,owner_id,state,inputs,created_at)
 VALUES(?,?,?,?,?,?,'running',?,?)")
 .bind(&run.id).bind(user).bind(id).bind(&task.spec.key).bind(task.runs.len() as i64+1)
 .bind(&task.spec.owner).bind(serde_json::to_string(&(&task.sources,&run.versions)).map_err(ApiError::internal)?)
 .bind(&run.started).execute(conn).await?;
    Ok(())
}
pub async fn finish(
    conn: &mut SqliteConnection,
    user: &str,
    run: &BoardRun,
    content: Option<&[u8]>,
) -> ApiResult<()> {
    let n=sqlx::query("UPDATE board_runs SET state=?,tokens=?,cost_usd=?,finished_at=?,content=?,digest=?,filename=?
 WHERE user_id=? AND id=? AND state='running'")
 .bind(&run.state).bind(run.tokens).bind(run.cost_usd).bind(&run.finished).bind(content).bind(&run.sha256)
 .bind(&run.output).bind(user).bind(&run.id).execute(conn).await?;
    if n.rows_affected() != 1 {
        return Err(changed());
    }
    Ok(())
}
pub async fn file(
    conn: &mut SqliteConnection,
    user: &str,
    id: &str,
    run: &str,
) -> ApiResult<(String, Vec<u8>, String)> {
    sqlx::query_as("SELECT filename,content,digest FROM board_runs WHERE user_id=? AND board_id=? AND id=? AND content IS NOT NULL")
 .bind(user).bind(id).bind(run).fetch_optional(conn).await?.ok_or_else(missing)
}
pub async fn valid_user(conn: &mut SqliteConnection, user: &str) -> ApiResult<bool> {
    Ok(
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM users WHERE id=? AND disabled_at IS NULL)",
        )
        .bind(user)
        .fetch_one(conn)
        .await?,
    )
}
pub async fn live(pool: &SqlitePool, user: &str, id: &str) -> ApiResult<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM board_runs r JOIN team_boards b ON r.board_id=b.id
 JOIN users u ON r.user_id=u.id JOIN team_members m ON m.team_id=b.team_id AND m.bot_id=r.owner_id
 JOIN bots bot ON bot.id=m.bot_id AND bot.user_id=u.id WHERE r.user_id=? AND r.id=? AND r.state='running'
 AND u.disabled_at IS NULL AND b.state='active' AND m.enabled=1 AND bot.archived_at IS NULL)")
 .bind(user).bind(id).fetch_one(pool).await?)
}
pub async fn running_total(conn: &mut SqliteConnection, user: &str) -> ApiResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT COUNT(*) FROM board_runs WHERE user_id=? AND state='running'")
            .bind(user)
            .fetch_one(conn)
            .await?,
    )
}
pub async fn keep(
    conn: &mut SqliteConnection,
    user: &str,
    b: &TaskBoard,
    run: &BoardRun,
) -> ApiResult<()> {
    sqlx::query(
        "INSERT INTO board_notes (id,user_id,board_id,team_id,source,body,created_at)
 VALUES(?,?,?,?,?,?,?) ON CONFLICT(board_id,source) DO NOTHING",
    )
    .bind(uuid::Uuid::new_v4().simple().to_string())
    .bind(user)
    .bind(&b.id)
    .bind(&b.team_id)
    .bind(&run.id)
    .bind(&run.summary)
    .bind(super::now_iso())
    .execute(conn)
    .await?;
    Ok(())
}
pub async fn notes(
    conn: &mut SqliteConnection,
    user: &str,
    tid: Option<&str>,
) -> ApiResult<Vec<BoardNote>> {
    Ok(sqlx::query_as("SELECT id,board_id,source,body,created_at FROM board_notes WHERE user_id=?1 AND (?2 IS NULL OR team_id=?2) ORDER BY rowid DESC")
 .bind(user).bind(tid).fetch_all(conn).await?)
}
pub async fn forget(pool: &SqlitePool, user: &str, id: &str) -> ApiResult<()> {
    let n = sqlx::query("DELETE FROM board_notes WHERE user_id=? AND id=?")
        .bind(user)
        .bind(id)
        .execute(pool)
        .await?;
    if n.rows_affected() == 0 {
        return Err(missing());
    }
    Ok(())
}
pub async fn recover(pool: &SqlitePool) -> ApiResult<()> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let owners: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT user_id FROM team_boards WHERE state IN ('active','stopping')",
    )
    .fetch_all(&mut *tx)
    .await?;
    for user in owners {
        for mut b in active(&mut tx, &user).await? {
            let stopping = b.state == "stopping";
            for task in &mut b.tasks {
                if task.state == "running" {
                    let run = task.runs.last_mut().ok_or_else(changed)?;
                    run.state = "interrupted".into();
                    run.finished = Some(super::now_iso());
                    run.summary = "执行已中断，请核对用量后重试".into();
                    finish(&mut tx, &user, run, None).await?;
                }
                if stopping
                    && matches!(
                        task.state.as_str(),
                        "running" | "queued" | "blocked" | "approval"
                    )
                {
                    task.state = "cancelled".into();
                } else if matches!(task.state.as_str(), "running" | "queued") {
                    task.state = if task.state == "running" {
                        "failed"
                    } else {
                        "held"
                    }
                    .into();
                    task.reason = "服务已重新启动，可查看记录后继续".into();
                }
            }
            b.state = if stopping { "cancelled" } else { "paused" }.into();
            save(&mut tx, &user, &mut b).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}
pub async fn source(
    conn: &mut SqliteConnection,
    user: &str,
    id: &str,
) -> ApiResult<super::models::FileRow> {
    sqlx::query_as(&format!(
        "SELECT {} FROM files WHERE id=? AND user_id=?",
        super::models::FILE_COLUMNS
    ))
    .bind(id)
    .bind(user)
    .fetch_optional(conn)
    .await?
    .ok_or_else(missing)
}
pub async fn can_finish(
    conn: &mut SqliteConnection,
    u: &str,
    tid: &str,
    t: &BoardTask,
) -> ApiResult<bool> {
    let file = !t.sources.is_empty() || !t.spec.depends.is_empty();
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM team_members m JOIN bot_teams g ON m.team_id=g.id
 JOIN bots b ON b.id=m.bot_id AND b.user_id=g.user_id JOIN users u ON b.user_id=u.id
 WHERE m.bot_id=? AND g.user_id=? AND g.id=? AND m.enabled=1 AND m.role=? AND b.archived_at IS NULL
 AND u.disabled_at IS NULL AND (?=0 OR (m.allow_files=1 AND g.allow_files=1)))",
    )
    .bind(&t.spec.owner)
    .bind(u)
    .bind(tid)
    .bind(&t.role)
    .bind(file)
    .fetch_one(conn)
    .await?)
}

pub async fn temporary_team(
    conn: &mut SqliteConnection,
    user: &str,
    chat: &str,
    owners: &[String],
) -> ApiResult<String> {
    let coord: String = sqlx::query_scalar(
        "SELECT c.bot_id FROM conversations c JOIN bots b ON c.bot_id=b.id AND b.user_id=c.user_id
        WHERE c.id=? AND c.user_id=? AND c.archived_at IS NULL AND b.archived_at IS NULL",
    )
    .bind(chat)
    .bind(user)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(missing)?;
    if crate::services::chat_plans::pending(conn, chat)
        .await?
        .is_some()
    {
        return Err(ApiError::Conflict(
            "请在确认执行或取消计划后安排协作".into(),
        ));
    }
    let id = format!("chat-{}", uuid::Uuid::new_v4().simple());
    let time = super::now_iso();
    sqlx::query("INSERT INTO bot_teams(id,user_id,name,coordinator_id,allow_files,created_at,updated_at,chat_id)
         VALUES(?,?,'本次协作',?,1,?,?,?)")
        .bind(&id).bind(user).bind(&coord).bind(&time).bind(&time).bind(chat).execute(&mut *conn).await?;
    for owner in owners {
        let n=sqlx::query("INSERT INTO team_members(team_id,bot_id,display_name,role,enabled,allow_files,joined_at)
          SELECT ?,id,name,?,1,1,? FROM bots WHERE id=? AND user_id=? AND archived_at IS NULL")
          .bind(&id).bind(if &coord==owner{"协调"}else{"协作"}).bind(&time).bind(owner).bind(user)
          .execute(&mut *conn).await?;
        if n.rows_affected() != 1 {
            return Err(missing());
        }
    }
    Ok(id)
}

pub async fn chat_id(
    conn: &mut SqliteConnection,
    user: &str,
    team: &str,
) -> ApiResult<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT chat_id FROM bot_teams WHERE id=? AND user_id=? AND chat_id IS NOT NULL",
    )
    .bind(team)
    .bind(user)
    .fetch_optional(conn)
    .await?)
}

pub async fn publish(
    conn: &mut SqliteConnection,
    chat: &str,
    b: &TaskBoard,
    answer: Option<&str>,
) -> ApiResult<()> {
    let (role, content, id) = match answer {
        Some(v) => ("assistant", v, format!("collaboration-answer-{}", b.id)),
        None => (
            "user",
            b.goal.as_str(),
            format!("collaboration-ask-{}", b.id),
        ),
    };
    let created = super::now_iso();
    let seq:i64=sqlx::query_scalar("INSERT INTO messages (id,conversation_id,role,content,created_at)
        VALUES(?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET content=excluded.content WHERE messages.conversation_id=excluded.conversation_id RETURNING seq")
        .bind(id).bind(chat).bind(role).bind(content).bind(&created).fetch_one(&mut *conn).await?;
    if answer.is_none() {
        let files = b
            .tasks
            .iter()
            .flat_map(|t| &t.spec.files)
            .collect::<std::collections::HashSet<_>>();
        for file in files {
            sqlx::query("INSERT INTO message_attachments(message_seq,file_id) VALUES(?,?)")
                .bind(seq)
                .bind(file)
                .execute(&mut *conn)
                .await?;
        }
    }
    sqlx::query("UPDATE conversations SET updated_at=? WHERE id=?")
        .bind(created)
        .bind(chat)
        .execute(conn)
        .await?;
    Ok(())
}
