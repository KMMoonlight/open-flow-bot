use super::*;
use serde_json::json;
use sha2::{Digest, Sha256};

#[derive(Serialize, TS, sqlx::FromRow)]
pub struct ExchangeNotice {
    pub id: String,
    pub sender: String,
    pub recipient: String,
    pub kind: String,
    pub state: String,
    pub edition: i64,
    pub revision: i64,
    pub updated_at: String,
}

#[derive(Deserialize, Serialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ShareSelection {
    pub membership: String,
    pub recipient: String,
    pub origin: String,
    pub kind: String,
    pub goal: String,
    pub issues: String,
    pub related: Option<String>,
    pub digest: Option<String>,
}

#[derive(Serialize, TS)]
pub struct SharePreview {
    pub recipient: String,
    pub role: String,
    pub body: String,
    pub changes: String,
    pub goal: String,
    pub issues: String,
    pub reference_name: String,
    pub reference_text: String,
    pub digest: String,
}

#[derive(Serialize, TS, sqlx::FromRow)]
pub struct ProjectEdition {
    pub edition: i64,
    pub author: String,
    pub body: String,
    pub changes: String,
    pub created_at: String,
}

#[derive(Serialize, TS, sqlx::FromRow)]
pub struct ProjectFeedback {
    pub id: String,
    pub edition: i64,
    pub author: String,
    pub line: i64,
    pub anchor: String,
    pub body: String,
    pub resolved: bool,
    pub created_at: String,
}

#[derive(Serialize, TS)]
pub struct Exchange {
    pub info: ExchangeNotice,
    pub goal: String,
    pub issues: String,
    pub reference_name: String,
    pub reference_text: String,
    pub editions: Vec<ProjectEdition>,
    pub comments: Vec<ProjectFeedback>,
}

#[derive(Deserialize, Serialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ExchangeChange {
    pub membership: String,
    pub revision: i64,
    pub edition: i64,
    pub action: String,
    #[ts(optional)]
    pub text: Option<String>,
    #[ts(optional)]
    pub changes: Option<String>,
    #[ts(optional)]
    pub line: Option<i64>,
    #[ts(optional)]
    pub comment: Option<String>,
}

pub(super) async fn notices(
    conn: &mut SqliteConnection,
    p: &str,
) -> ApiResult<Vec<ExchangeNotice>> {
    Ok(sqlx::query_as(
        "SELECT id,sender,recipient,kind,state,edition,revision,updated_at FROM project_exchanges
        WHERE project=? AND state<>'revoked' ORDER BY updated_at DESC",
    )
    .bind(p)
    .fetch_all(conn)
    .await?)
}

fn clean(s: &str, limit: usize) -> ApiResult<String> {
    let v = sources::clean(s);
    if v.is_empty() || v.chars().count() > limit {
        return Err(bad(&format!("请填写 1 至 {limit} 字")));
    }
    Ok(v)
}

async fn prepare(
    conn: &mut SqliteConnection,
    c: &Config,
    d: &Device,
    p: &str,
    input: &ShareSelection,
) -> ApiResult<SharePreview> {
    let a = access(conn, c, d, p, false).await?;
    a.writer()?;
    if !a.enabled(c, &d.user_id) || a.member != input.membership || a.member == input.recipient {
        return Err(denied());
    }
    let (recipient, role, u): (String, String, String) = sqlx::query_as(
        "SELECT m.name,m.role,m.user_id FROM project_members m JOIN users u ON m.user_id=u.id
        WHERE m.id=? AND m.project=? AND m.status='active' AND u.disabled_at IS NULL",
    )
    .bind(&input.recipient)
    .bind(p)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(missing)?;
    if !c.permits("project_sharing", &u)
        || !matches!(input.kind.as_str(), "read" | "review" | "handoff")
        || (role == "observer" && input.kind != "read")
    {
        return Err(denied());
    }
    let (body, changes) = if input.origin.starts_with("collaboration-answer-") {
        let source:String=sqlx::query_scalar("SELECT m.content FROM messages m JOIN conversations c ON m.conversation_id=c.id
            WHERE m.id=? AND c.user_id=? AND c.archived_at IS NULL AND m.role='assistant' AND m.draft_content IS NULL")
            .bind(&input.origin).bind(&d.user_id).fetch_optional(&mut *conn).await?.ok_or_else(missing)?;
        (source, "协作汇总快照".to_owned())
    } else {
        let src = crate::db::reports::original(conn, &d.user_id, &input.origin).await?;
        let source: String =
            sqlx::query_scalar("SELECT content FROM messages WHERE seq=? AND turn_id=?")
                .bind(src.seq)
                .bind(&input.origin)
                .fetch_one(&mut *conn)
                .await?;
        let version:i64=sqlx::query_scalar("WITH RECURSIVE chain(id,depth) AS (
            SELECT ?,1 UNION ALL SELECT r.turn_id,depth+1 FROM chain JOIN turn_reviews r ON r.revision_id=chain.id
            JOIN turns t ON t.id=r.turn_id AND t.user_id=? WHERE chain.depth<128)
            SELECT max(depth) FROM chain").bind(&input.origin).bind(&d.user_id).fetch_one(&mut *conn).await?;
        (source, format!("原回复第 {version} 版"))
    };
    let (reference_name, reference_text) = if let Some(related) = &input.related {
        let item = artifact(conn, p, related).await?;
        (sources::clean(&item.title), clean(&item.text, 65536)?)
    } else {
        (String::new(), String::new())
    };
    let mut preview = SharePreview {
        recipient,
        role,
        body: clean(&body, 65536)?,
        changes,
        goal: if input.kind == "read" && input.goal.trim().is_empty() {
            "阅读这版成果".into()
        } else {
            clean(&input.goal, 500)?
        },
        issues: if input.issues.trim().is_empty() {
            String::new()
        } else {
            clean(&input.issues, 2000)?
        },
        reference_name,
        reference_text,
        digest: String::new(),
    };
    let bytes = serde_json::to_vec(&(
        p,
        a.revision,
        a.member,
        &input.recipient,
        &input.origin,
        &input.kind,
        &input.related,
        &preview,
    ))
    .map_err(ApiError::internal)?;
    preview.digest = format!("{:x}", Sha256::digest(bytes));
    Ok(preview)
}
pub async fn preview(
    db: &SqlitePool,
    c: &Config,
    d: &Device,
    p: &str,
    x: ShareSelection,
) -> ApiResult<SharePreview> {
    prepare(&mut *db.begin().await?, c, d, p, &x).await
}

async fn touch(
    conn: &mut SqliteConnection,
    d: &Device,
    p: &str,
    x: &ExchangeNotice,
    action: &str,
) -> ApiResult<()> {
    sqlx::query("UPDATE projects SET revision=revision+1,updated_at=? WHERE id=?")
        .bind(now_iso())
        .bind(p)
        .execute(&mut *conn)
        .await?;
    audit::record_scoped(conn,Some(&d.id),Some(&d.user_id),None,"project.exchange",Some(p),
        json!({"action":action,"id":x.id,"sender":x.sender,"recipient":x.recipient,"revision":x.revision,"edition":x.edition})).await?;
    Ok(())
}
pub async fn start(
    db: &SqlitePool,
    c: &Config,
    d: &Device,
    p: &str,
    input: ShareSelection,
) -> ApiResult<ExchangeNotice> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let v = prepare(&mut tx, c, d, p, &input).await?;
    if input.digest.as_deref() != Some(v.digest.as_str()) {
        return Err(ApiError::Conflict("请重新预览接收人和本次版本".into()));
    }
    let state = match input.kind.as_str() {
        "review" => "review",
        "handoff" => "offered",
        _ => "shared",
    };
    let row:ExchangeNotice=sqlx::query_as("INSERT INTO project_exchanges(id,project,sender,recipient,kind,state,goal,issues,reference_name,reference_text,updated_at)
        VALUES(?,?,?,?,?,?,?,?,?,?,?) RETURNING id,sender,recipient,kind,state,edition,revision,updated_at")
        .bind(id()).bind(p).bind(&input.membership).bind(input.recipient).bind(input.kind).bind(state)
        .bind(v.goal).bind(v.issues).bind(v.reference_name).bind(v.reference_text).bind(now_iso()).fetch_one(&mut *tx).await?;
    sqlx::query("INSERT INTO project_editions(exchange,edition,author,body,changes,created_at) VALUES(?,1,?,?,?,?)")
        .bind(&row.id).bind(input.membership).bind(v.body).bind(v.changes).bind(now_iso()).execute(&mut *tx).await?;
    touch(&mut tx, d, p, &row, "start").await?;
    tx.commit().await?;
    Ok(row)
}
pub(super) async fn allowed(
    conn: &mut SqliteConnection,
    c: &Config,
    d: &Device,
    p: &str,
    key: &str,
) -> ApiResult<(Access, ExchangeNotice)> {
    let a = access(conn, c, d, p, false).await?;
    let row: ExchangeNotice = sqlx::query_as(
        "SELECT id,sender,recipient,kind,state,edition,revision,updated_at FROM project_exchanges
        WHERE project=? AND id=? AND state<>'revoked' AND ? IN(sender,recipient)",
    )
    .bind(p)
    .bind(key)
    .bind(&a.member)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(missing)?;
    let enabled:Vec<String>=sqlx::query_scalar("SELECT u.id FROM project_members m JOIN users u ON u.id=m.user_id AND u.disabled_at IS NULL
        WHERE m.project=? AND m.status='active' AND m.id IN (?,?)").bind(p).bind(&row.sender).bind(&row.recipient).fetch_all(conn).await?;
    if enabled.len() != 2
        || !a.enabled(c, &d.user_id)
        || enabled.iter().any(|v| !c.permits("project_sharing", v))
    {
        return Err(missing());
    }
    Ok((a, row))
}

pub async fn read(
    db: &SqlitePool,
    c: &Config,
    d: &Device,
    p: &str,
    key: &str,
) -> ApiResult<Exchange> {
    let mut tx = db.begin().await?;
    let (_, info) = allowed(&mut tx, c, d, p, key).await?;
    let (goal, issues, reference_name, reference_text) = sqlx::query_as(
        "SELECT goal,issues,reference_name,reference_text FROM project_exchanges WHERE id=?",
    )
    .bind(key)
    .fetch_one(&mut *tx)
    .await?;
    let editions =
        sqlx::query_as("SELECT * FROM project_editions WHERE exchange=? ORDER BY edition DESC")
            .bind(key)
            .fetch_all(&mut *tx)
            .await?;
    let comments = sqlx::query_as("SELECT * FROM project_feedback WHERE exchange=? ORDER BY rowid")
        .bind(key)
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Exchange {
        info,
        goal,
        issues,
        reference_name,
        reference_text,
        editions,
        comments,
    })
}

pub async fn change(
    db: &SqlitePool,
    c: &Config,
    d: &Device,
    p: &str,
    key: &str,
    x: ExchangeChange,
) -> ApiResult<ExchangeNotice> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let (a, mut row) = allowed(&mut tx, c, d, p, key).await?;
    if a.member != x.membership || x.revision != row.revision || row.edition != x.edition {
        return Err(changed());
    }
    let sender = row.sender == a.member;
    let state = row.state.as_str();
    let text = || x.text.as_deref().unwrap_or_default();
    a.writer()?;
    let next=match x.action.as_str(){
        "revoke" if sender=>"revoked",
        "take" if !sender&&state=="offered"=>"taken",
        "approve"|"request" if !sender&&state=="review"=>{
            let unresolved:i64=sqlx::query_scalar("SELECT count(*) FROM project_feedback WHERE exchange=? AND resolved=0")
                .bind(key).fetch_one(&mut *tx).await?;
            if x.action=="approve"{
                if unresolved>0{return Err(bad("请先处理待解决的意见"))}
                "approved"
            }else{
                if unresolved==0{return Err(bad("请先选中需要调整的段落，写下意见"))}
                "changes"
            }
        }
        "comment" if row.kind=="review" && matches!(state,"review"|"changes")=>{
            let line=x.line.filter(|n|*n>0).ok_or_else(changed)?;
            let original:String=sqlx::query_scalar("SELECT body FROM project_editions WHERE exchange=? AND edition=?")
                .bind(key).bind(row.edition).fetch_one(&mut *tx).await?;
            let anchor=original.lines().nth((line-1)as usize).filter(|s|!s.trim().is_empty())
                .ok_or_else(||bad("请选择要反馈的段落"))?.chars().take(320).collect::<String>();
            sqlx::query("INSERT INTO project_feedback(id,exchange,edition,author,line,anchor,body,created_at) VALUES(?,?,?,?,?,?,?,?)")
                .bind(id()).bind(key).bind(row.edition).bind(&a.member).bind(line).bind(anchor).bind(clean(text(),2000)?).bind(now_iso()).execute(&mut *tx).await?;
            state
        }
        "resolve" if row.kind=="review"&&matches!(state,"review"|"changes")=>{
            let n=sqlx::query("UPDATE project_feedback SET resolved=1 WHERE exchange=? AND id=? AND resolved=0")
                .bind(key).bind(x.comment).execute(&mut *tx).await?;
            if n.rows_affected()==0{return Err(changed())}
            state
        }
        "revise" if sender&&row.kind=="review" && matches!(state,"review"|"changes"|"approved")=>"review",
        "return" if !sender&&state=="taken"=>"returned",
        _=>return Err(denied())
    }.to_string();
    if matches!(x.action.as_str(), "revise" | "return") {
        let body = clean(text(), 65536)?;
        let changes = clean(x.changes.as_deref().unwrap_or_default(), 1000)?;
        if row.edition >= 32 {
            return Err(bad("已保存 32 版，可继续发起新的分享"));
        }
        let old: String =
            sqlx::query_scalar("SELECT body FROM project_editions WHERE exchange=? AND edition=?")
                .bind(key)
                .bind(row.edition)
                .fetch_one(&mut *tx)
                .await?;
        if body == old {
            return Err(bad("请填写这一版的调整"));
        }
        row.edition += 1;
        sqlx::query("INSERT INTO project_editions(exchange,edition,author,body,changes,created_at) VALUES(?,?,?,?,?,?)")
            .bind(key).bind(row.edition).bind(&a.member).bind(body).bind(changes).bind(now_iso()).execute(&mut *tx).await?;
    }
    row.state = next;
    row.revision += 1;
    row.updated_at = now_iso();
    sqlx::query(
        "UPDATE project_exchanges SET state=?,revision=?,edition=?,updated_at=? WHERE id=?",
    )
    .bind(&row.state)
    .bind(row.revision)
    .bind(row.edition)
    .bind(&row.updated_at)
    .bind(key)
    .execute(&mut *tx)
    .await?;
    touch(&mut tx, d, p, &row, &x.action).await?;
    tx.commit().await?;
    Ok(row)
}
