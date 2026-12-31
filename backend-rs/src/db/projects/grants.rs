use super::*;
use crate::db::reports;
use serde_json::json;

pub(super) async fn recheck(
    conn: &mut SqliteConnection,
    c: &Config,
    p: &str,
    item: &str,
) -> ApiResult<()> {
    let actor: Option<String> = sqlx::query_scalar(
        "SELECT i.actor FROM project_items i
        JOIN project_members m ON i.member=m.id AND m.project=i.project AND i.actor=m.user_id
        JOIN users u ON u.id=m.user_id AND u.disabled_at IS NULL
        JOIN devices d ON d.user_id=u.id AND i.device=d.id AND d.revoked_at IS NULL
        WHERE i.project=? AND i.id=? AND m.status='active' AND m.role IN ('executor','owner')",
    )
    .bind(p)
    .bind(item)
    .fetch_optional(conn)
    .await?;
    if actor.is_some_and(|u| c.permits("project_sharing", &u)) {
        Ok(())
    } else {
        Err(denied())
    }
}

pub(super) async fn delivery(
    conn: &mut SqliteConnection,
    p: &str,
    a: &Access,
    d: &Device,
    x: &ProjectAction,
    v: &ProjectItem,
) -> ApiResult<()> {
    if v.kind != "delivery" {
        return Err(changed());
    }
    let target = x.target.as_deref().ok_or_else(changed)?;
    let dest: reports::ReportLink = reports::get(conn, &a.owner, target).await?;
    if !dest.active
        || dest.kind != "feishu_mock"
        || dest.bot_id != a.bot_id
        || Some(dest.revision) != x.target_revision
    {
        return Err(changed());
    }
    let file = artifact(conn, p, v.related.as_deref().ok_or_else(missing)?).await?;
    if file.kind != "result" || file.text != v.text {
        return Err(changed());
    }
    let now = now_iso();
    if x.action == "approve" && v.state == "requested" {
        sqlx::query("UPDATE project_items SET state='confirmed',target=?,target_revision=?,approval=?,approved_by=?,
            approval_device=?,revision=revision+1,updated_at=? WHERE project=? AND id=?")
            .bind(target).bind(dest.revision).bind(&a.member).bind(&a.name).bind(&d.id)
            .bind(now).bind(p).bind(&v.id).execute(conn).await?;
    } else if x.action == "send" && v.state == "confirmed" {
        let receipt = id();
        let updated=sqlx::query("UPDATE project_items SET state='sent',receipt=?,revision=revision+1,updated_at=?
            WHERE project=? AND id=? AND approval=? AND approval_device=? AND target=? AND target_revision=?")
            .bind(&receipt).bind(&now).bind(p).bind(&v.id).bind(&a.member).bind(&d.id).bind(target).bind(dest.revision)
            .execute(&mut *conn).await?;
        if updated.rows_affected() != 1 {
            return Err(changed());
        }
        sqlx::query("INSERT INTO weekly_inbox(user_id,delivery_key,draft_id,target,body,receipt,created_at) VALUES(?,?,?,?,?,?,?)")
            .bind(&a.owner).bind(format!("project:{}",file.id)).bind(format!("project:{}",v.id))
            .bind(target).bind(&v.text).bind(&receipt).bind(now).execute(conn).await?;
    } else {
        return Err(changed());
    }
    Ok(())
}

async fn valid(conn: &mut SqliteConnection, c: &Config, j: &Job) -> ApiResult<bool> {
    if !c.permits("project_sharing", &j.owner) {
        return Ok(false);
    }
    if let Err(err) = recheck(conn, c, &j.project, &j.item).await {
        return if matches!(err, ApiError::Forbidden(_)) {
            Ok(false)
        } else {
            Err(err)
        };
    }
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM project_items i
        JOIN projects p ON i.project=p.id JOIN users o ON p.owner=o.id
        JOIN devices d ON d.id=i.approval_device AND d.user_id=o.id
        JOIN bots b ON b.user_id=p.owner AND p.bot_id=b.id
        JOIN project_members m ON m.id=i.approval AND m.user_id=p.owner AND m.project=p.id
        WHERE i.project=? AND i.id=? AND i.state='running' AND p.owner=? AND b.id=?
        AND b.archived_at IS NULL AND o.disabled_at IS NULL AND d.revoked_at IS NULL AND m.role='owner' AND m.status='active')")
        .bind(&j.project).bind(&j.item).bind(&j.owner).bind(&j.bot_id).fetch_one(conn).await?)
}
pub async fn live(pool: &SqlitePool, c: &Config, j: &Job) -> ApiResult<bool> {
    let mut tx = pool.begin().await?;
    let ok = valid(&mut tx, c, j).await?;
    tx.commit().await?;
    Ok(ok)
}
#[derive(Default)]
pub struct Outcome {
    pub text: Option<String>,
    pub tokens: i64,
    pub cost: Option<f64>,
    pub estimated: bool,
}

pub async fn finish(pool: &SqlitePool, c: &Config, j: &Job, out: &Outcome) -> ApiResult<()> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let active = valid(&mut tx, c, j).await?;
    let Some((actor,device,approval_device,state))=sqlx::query_as::<_,(String,String,String,String)>(
        "SELECT actor,device,approval_device,state FROM project_items WHERE project=? AND id=? AND approval_device IS NOT NULL")
        .bind(&j.project).bind(&j.item).fetch_optional(&mut *tx).await? else{return Ok(())};
    if state != "running" {
        return Ok(());
    }
    let now = now_iso();
    let result = out
        .text
        .as_deref()
        .filter(|s| active && !s.trim().is_empty());
    let state = if result.is_some() {
        "completed"
    } else if active {
        "interrupted"
    } else {
        "cancelled"
    };
    sqlx::query("UPDATE project_items SET state=?,revision=revision+1,tokens=?,cost_usd=?,estimated=?,updated_at=? WHERE project=? AND id=?")
        .bind(state).bind(out.tokens).bind(out.cost).bind(out.estimated).bind(&now).bind(&j.project).bind(&j.item)
        .execute(&mut *tx).await?;
    if let Some(text) = result {
        sqlx::query("INSERT INTO project_items(id,project,member,actor,device,name,kind,state,title,text,related,approval,approved_by,approval_device,created_at,updated_at)
            SELECT ?,project,member,actor,device,name,'result','published','任务结果',?,id,approval,approved_by,approval_device,?,?
            FROM project_items WHERE project=? AND id=?")
            .bind(id()).bind(sources::clean(text)).bind(&now).bind(&now).bind(&j.project).bind(&j.item).execute(&mut *tx).await?;
    }
    sqlx::query("UPDATE projects SET revision=revision+1,updated_at=? WHERE id=?")
        .bind(now)
        .bind(&j.project)
        .execute(&mut *tx)
        .await?;
    audit::record_scoped(&mut *tx,Some(&device),Some(&actor),None,"project.finish",Some(&j.project),
        json!({"item":j.item,"state":state,"approved_by":j.owner,"approval_device":approval_device,"tokens":out.tokens})).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn recover(pool: &SqlitePool, c: &Config) -> ApiResult<()> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let rows:Vec<(String,String,String,String,String)>=sqlx::query_as(
        "SELECT i.id,i.project,i.state,i.actor,p.owner FROM project_items i JOIN projects p ON i.project=p.id
         WHERE state IN ('queued','running','requested','confirmed')").fetch_all(&mut *tx).await?;
    let now = now_iso();
    for (item, p, state, actor, owner) in rows {
        let next = if state == "running" {
            "interrupted"
        } else if state == "confirmed"
            || !c.permits("project_sharing", &owner)
            || !c.permits("project_sharing", &actor)
            || state == "requested"
                && !(c.permits("weekly_drafts", &owner) && c.permits("report_delivery", &owner))
        {
            "cancelled"
        } else {
            continue;
        };
        sqlx::query("UPDATE project_items SET state=?,revision=revision+1,updated_at=? WHERE id=?")
            .bind(next)
            .bind(&now)
            .bind(&item)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE projects SET revision=revision+1,updated_at=? WHERE id=?")
            .bind(&now)
            .bind(&p)
            .execute(&mut *tx)
            .await?;
        audit::record_scoped(
            &mut *tx,
            None,
            Some(&owner),
            None,
            "project.recovered",
            Some(&p),
            json!({"item":item,"actor":actor,"state":next}),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}
