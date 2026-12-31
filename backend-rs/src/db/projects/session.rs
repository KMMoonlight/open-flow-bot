use super::*;
use chrono::{Duration, Utc};
use serde_json::json;

#[derive(Serialize, TS, sqlx::FromRow)]
pub struct SharedWorkspace {
    pub revision: i64,
    pub enabled: bool,
    pub budget: i64,
    pub body: String,
    pub reference_name: String,
    pub reference_text: String,
    pub holder: Option<String>,
    pub expires_at: Option<String>,
    pub lease: Option<String>,
    pub mine: bool,
    pub running: bool,
    pub used: i64,
}
#[derive(Serialize, TS, sqlx::FromRow)]
pub struct WorkspaceEvent {
    pub id: String,
    pub member: String,
    pub name: String,
    pub action: String,
    pub state: String,
    pub bot_name: Option<String>,
    pub prompt: String,
    pub output: String,
    pub tokens: i64,
    pub estimated: bool,
    pub cost_usd: Option<f64>,
    pub created_at: String,
}
#[derive(Serialize, TS)]
pub struct ProjectSession {
    pub available: bool,
    pub workspace: Option<SharedWorkspace>,
    pub history: Vec<WorkspaceEvent>,
}
#[derive(Deserialize, Serialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SessionEdit {
    pub membership: String,
    pub revision: i64,
    pub action: String,
    #[ts(optional)]
    pub lease: Option<String>,
    #[ts(optional)]
    pub budget: Option<i64>,
    #[ts(optional)]
    pub body: Option<String>,
    #[ts(optional)]
    pub related: Option<String>,
    #[ts(optional)]
    pub bot: Option<String>,
}
pub struct Work {
    pub job: Job,
    pub reserve: i64,
}

fn available(c: &Config, a: &Access, d: &Device) -> bool {
    a.enabled(c, &d.user_id)
        && c.permits("project_sessions", &a.owner)
        && c.permits("project_sessions", &d.user_id)
}
async fn expire(conn: &mut SqliteConnection, p: &str) -> ApiResult<()> {
    sqlx::query("UPDATE project_sessions SET holder=NULL,device=NULL,expires_at=NULL,revision=revision+1,updated_at=? WHERE project=? AND expires_at<=?")
        .bind(now_iso()).bind(p).bind(now_iso()).execute(conn).await?;
    Ok(())
}
async fn workspace(
    conn: &mut SqliteConnection,
    p: &str,
    a: &Access,
    d: &Device,
) -> ApiResult<Option<SharedWorkspace>> {
    Ok(sqlx::query_as("SELECT s.*,CASE WHEN holder IS NOT NULL THEN (SELECT id FROM project_session_log l WHERE l.project=s.project AND l.action='take' ORDER BY seq DESC LIMIT 1) END AS lease,
        COALESCE(holder=? AND device=?,0) mine,
        EXISTS(SELECT 1 FROM project_session_log WHERE project=s.project AND state='running') running,
        COALESCE((SELECT sum(tokens) FROM project_session_log WHERE project=s.project),0) used
        FROM project_sessions s WHERE project=?")
        .bind(&a.member).bind(&d.id).bind(p).fetch_optional(conn).await?)
}
pub async fn read(db: &SqlitePool, c: &Config, d: &Device, p: &str) -> ApiResult<ProjectSession> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let a = access(&mut tx, c, d, p, false).await?;
    let available = available(c, &a, d);
    expire(&mut tx, p).await?;
    let workspace = workspace(&mut tx, p, &a, d).await?;
    let history = sqlx::query_as(
        "SELECT * FROM project_session_log WHERE project=? ORDER BY seq DESC LIMIT 100",
    )
    .bind(p)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(ProjectSession {
        available,
        workspace,
        history,
    })
}

pub async fn change(
    db: &SqlitePool,
    c: &Config,
    d: &Device,
    p: &str,
    x: SessionEdit,
) -> ApiResult<Option<Work>> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let a = access(&mut tx, c, d, p, false).await?;
    a.writer()?;
    if x.membership != a.member
        || (!available(c, &a, d) && !matches!(x.action.as_str(), "release" | "revoke" | "close"))
    {
        return Err(denied());
    }
    expire(&mut tx, p).await?;
    let time = now_iso();
    let expiry =
        (Utc::now() + Duration::minutes(30)).to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let mut work = None;
    let event = id();
    let budget = |used| {
        x.budget
            .filter(|n| *n >= used && (1..=2_000_000).contains(n))
            .ok_or_else(|| bad("请按已用额度设置 1 至 200 万 tokens 的预算"))
    };
    let mut existing = workspace(&mut tx, p, &a, d).await?;
    if x.action == "open" {
        a.manager()?;
        if x.revision != 0 || existing.is_some() {
            return Err(changed());
        }
        let (title, reference) = if let Some(item) = x.related {
            let v = artifact(&mut tx, p, &item).await?;
            (v.title, v.text)
        } else {
            (String::new(), String::new())
        };
        sqlx::query("INSERT INTO project_sessions(project,budget,reference_name,reference_text,updated_at) VALUES(?,?,?,?,?)")
            .bind(p).bind(budget(0)?).bind(title).bind(reference).bind(&time).execute(&mut *tx).await?;
        existing = workspace(&mut tx, p, &a, d).await?;
    }
    let mut w = existing.ok_or_else(missing)?;
    if x.action == "revoke" && (x.lease.is_none() || x.lease != w.lease) {
        return Err(changed());
    }
    if x.action != "open" && x.action != "revoke" && w.revision != x.revision {
        return Err(changed());
    }
    let mut device: Option<String> =
        sqlx::query_scalar("SELECT device FROM project_sessions WHERE project=?")
            .bind(p)
            .fetch_one(&mut *tx)
            .await?;
    let mut output = String::new();
    match x.action.as_str() {
        "open" => {}
        "close" | "revoke" if a.owner() && w.enabled => {
            w.enabled = x.action == "revoke";
            w.holder = None;
            w.expires_at = None;
            device = None;
        }
        "release" if w.mine => {
            w.holder = None;
            w.expires_at = None;
            device = None;
        }
        "reopen" if a.owner() && !w.enabled => w.enabled = true,
        "budget" if a.owner() && !w.running => {
            w.budget = budget(w.used)?;
            output = format!("{} tokens", w.budget);
        }
        "take" if w.enabled && w.holder.is_none() => {
            w.holder = Some(a.member.clone());
            w.expires_at = Some(expiry);
            device = Some(d.id.clone());
        }
        "renew" if w.enabled && w.mine => w.expires_at = Some(expiry),
        "save" if w.enabled && w.mine && !w.running => {
            w.body = sources::clean(x.body.as_deref().unwrap_or_default());
            if w.body.is_empty() || w.body.chars().count() > 12000 {
                return Err(bad("请填写 1 至 12000 字的项目正文"));
            }
            output = w.body.clone();
        }
        "ask" if w.enabled && w.mine && !w.running => {
            let prompt = sources::clean(x.body.as_deref().unwrap_or_default());
            if prompt.is_empty() || prompt.chars().count() > 2000 {
                return Err(bad("请填写 1 至 2000 字的指令"));
            }
            let bot = x.bot.as_deref().ok_or_else(denied)?;
            let name: String = sqlx::query_scalar(
                "SELECT name FROM bots WHERE user_id=? AND id=? AND archived_at IS NULL",
            )
            .bind(&d.user_id)
            .bind(bot)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(denied)?;
            let reserve = (w.budget - w.used).min(8000);
            if reserve < 128 {
                return Err(bad("请由负责人调整剩余额度后继续"));
            }
            if w.body.is_empty() && w.reference_text.is_empty() {
                return Err(bad("请先保存项目正文或引用项目资料"));
            }
            sqlx::query("INSERT INTO project_session_log(id,project,member,actor,device,name,action,state,bot_id,bot_name,prompt,tokens,estimated,created_at)
                VALUES(?,?,?,?,?,?,'ask','running',?,?,?,?,1,?)")
                .bind(&event).bind(p).bind(&a.member).bind(&d.user_id).bind(&d.id).bind(&a.name).bind(bot).bind(name)
                .bind(&prompt).bind(reserve).bind(&time).execute(&mut *tx).await?;
            work = Some(Work {
                job: Job {
                    project: p.into(),
                    item: event.clone(),
                    owner: d.user_id.clone(),
                    bot_id: bot.into(),
                    instruction: prompt,
                    reference: Some(
                        json!({"project_body":w.body,"selected_reference":w.reference_text})
                            .to_string(),
                    ),
                },
                reserve,
            });
        }
        _ => return Err(denied()),
    }
    if work.is_none() && x.action != "release" {
        sqlx::query("INSERT INTO project_session_log(id,project,member,actor,device,name,action,output,created_at)
            VALUES(?,?,?,?,?,?,?,?,?)").bind(event).bind(p).bind(&a.member).bind(&d.user_id).bind(&d.id).bind(&a.name)
            .bind(&x.action).bind(output).bind(&time).execute(&mut *tx).await?;
    }
    sqlx::query("UPDATE project_sessions SET holder=?,device=?,expires_at=?,body=?,budget=?,enabled=?,revision=revision+1,updated_at=? WHERE project=?")
        .bind(&w.holder).bind(device).bind(w.expires_at).bind(w.body).bind(w.budget).bind(w.enabled).bind(time).bind(p).execute(&mut *tx).await?;
    audit::record_scoped(
        &mut *tx,
        Some(&d.id),
        Some(&d.user_id),
        None,
        "project.session",
        Some(p),
        json!({"action":x.action,"member":a.member,"budget":w.budget,"revision":w.revision+1}),
    )
    .await?;
    tx.commit().await?;
    Ok(work)
}

async fn valid(conn: &mut SqliteConnection, c: &Config, j: &Job) -> ApiResult<bool> {
    let owner:Option<String>=sqlx::query_scalar("SELECT p.owner FROM project_session_log l JOIN project_sessions s ON s.project=l.project
        JOIN projects p ON p.id=s.project JOIN project_members m ON m.id=s.holder AND m.project=p.id AND m.user_id=l.actor
        JOIN users u ON u.id=l.actor AND u.disabled_at IS NULL JOIN users o ON o.id=p.owner AND o.disabled_at IS NULL
        JOIN devices d ON d.user_id=l.actor AND d.id=s.device AND d.revoked_at IS NULL
        JOIN bots b ON b.id=l.bot_id AND b.user_id=l.actor AND b.archived_at IS NULL
        WHERE s.enabled=1 AND m.status='active' AND m.role IN ('owner','executor')
          AND l.state='running' AND l.member=s.holder AND l.device=s.device AND l.actor=? AND l.bot_id=?
          AND l.id=? AND l.project=? AND s.expires_at>?")
        .bind(&j.owner).bind(&j.bot_id).bind(&j.item).bind(&j.project).bind(now_iso()).fetch_optional(conn).await?;
    Ok(owner.is_some_and(|o| {
        [&j.owner, &o]
            .into_iter()
            .all(|u| c.permits("project_sharing", u) && c.permits("project_sessions", u))
    }))
}
pub async fn live(pool: &SqlitePool, c: &Config, j: &Job) -> ApiResult<bool> {
    valid(&mut *pool.acquire().await?, c, j).await
}
pub async fn finish(pool: &SqlitePool, c: &Config, j: &Job, out: &Outcome) -> ApiResult<()> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let active = valid(&mut tx, c, j).await?;
    let text = out
        .text
        .as_deref()
        .map(sources::clean)
        .filter(|v| active && !v.is_empty());
    let state = if text.is_some() {
        "completed"
    } else if active {
        "interrupted"
    } else {
        "cancelled"
    };
    let n=sqlx::query("UPDATE project_session_log SET state=?,output=?,tokens=?,cost_usd=?,estimated=? WHERE id=? AND actor=? AND project=? AND state='running'")
        .bind(state).bind(text.unwrap_or_default()).bind(out.tokens).bind(out.cost).bind(out.estimated).bind(&j.item).bind(&j.owner).bind(&j.project)
        .execute(&mut *tx).await?;
    if n.rows_affected() == 1 {
        sqlx::query("UPDATE project_sessions SET revision=revision+1,updated_at=? WHERE project=?")
            .bind(now_iso())
            .bind(&j.project)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}
pub async fn recover(pool: &SqlitePool) -> ApiResult<()> {
    sqlx::query("UPDATE project_sessions SET holder=NULL,device=NULL,expires_at=NULL,revision=revision+1,updated_at=? WHERE holder IS NOT NULL")
        .bind(now_iso()).execute(pool).await?;
    Ok(())
}
