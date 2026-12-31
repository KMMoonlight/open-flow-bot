use super::*;
use crate::db::reports;
use serde_json::json;
use sources::clean;

pub async fn create(
    pool: &SqlitePool,
    c: &Config,
    d: &Device,
    n: NewProject,
) -> ApiResult<ProjectRevision> {
    if !c.permits("project_sharing", &d.user_id) {
        return Err(denied());
    }
    let title = clean(&n.title);
    if title.is_empty() || title.chars().count() > 64 || title.contains(char::is_control) {
        return Err(bad("请填写 1 至 64 字的项目名"));
    }
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    reports::bot(&mut tx, &d.user_id, &n.bot_id).await?;
    let name:String=sqlx::query_scalar("SELECT u.name FROM users u JOIN devices d ON d.user_id=u.id
        WHERE u.id=? AND u.disabled_at IS NULL AND d.id=? AND d.token_hash=? AND d.revoked_at IS NULL")
        .bind(&d.user_id).bind(&d.id).bind(&d.token_hash).fetch_optional(&mut *tx).await?.ok_or_else(denied)?;
    let project = id();
    let member = id();
    let now = now_iso();
    sqlx::query("INSERT INTO projects(id,owner,title,bot_id,updated_at) VALUES(?,?,?,?,?)")
        .bind(&project)
        .bind(&d.user_id)
        .bind(title)
        .bind(&n.bot_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO project_members(id,project,user_id,name,role,status,joined_at) VALUES(?,?,?,?,'owner','active',?)")
        .bind(&member).bind(&project).bind(&d.user_id).bind(name).bind(now).execute(&mut *tx).await?;
    audit::record_scoped(
        &mut *tx,
        Some(&d.id),
        Some(&d.user_id),
        None,
        "project.create",
        Some(&project),
        json!({"member":member,"revision":1}),
    )
    .await?;
    tx.commit().await?;
    Ok(ProjectRevision {
        id: project,
        revision: 1,
    })
}

struct Edit<'a> {
    c: &'a Config,
    d: &'a Device,
    p: &'a str,
    a: Access,
    x: ProjectAction,
}
impl Edit<'_> {
    async fn post(
        &self,
        conn: &mut SqliteConnection,
        kind: &str,
        title: &str,
        text: &str,
        related: Option<&str>,
    ) -> ApiResult<String> {
        let state = match kind {
            "instruction" => "queued",
            "delivery" => "requested",
            _ => "published",
        };
        if state != "published" {
            let pending:i64=sqlx::query_scalar("SELECT count(*) FROM project_items WHERE project=? AND state IN ('queued','running','requested','confirmed')")
                .bind(self.p).fetch_one(&mut *conn).await?;
            if pending >= 32 {
                return Err(bad("请先处理队列中的任务，再提交新指令"));
            }
        }
        let item = id();
        let now = now_iso();
        sqlx::query("INSERT INTO project_items(id,project,member,actor,device,name,kind,state,title,text,related,created_at,updated_at)
            VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)")
            .bind(&item).bind(self.p).bind(&self.a.member).bind(&self.d.user_id).bind(&self.d.id).bind(&self.a.name)
            .bind(kind).bind(state).bind(title).bind(text).bind(related).bind(&now).bind(&now).execute(conn).await?;
        Ok(item)
    }
    fn role(&self) -> ApiResult<&str> {
        self.x
            .role
            .as_deref()
            .filter(|s| matches!(*s, "observer" | "executor"))
            .ok_or_else(|| bad("请选择观察者或执行者"))
    }
    async fn invite(&self, conn: &mut SqliteConnection) -> ApiResult<String> {
        self.a.manager()?;
        let role = self.role()?;
        let name = self.x.invitee.as_deref().unwrap_or_default().trim();
        let account: Option<(String, String)> = sqlx::query_as(
            "SELECT id,name FROM users WHERE lower(name)=lower(?) AND disabled_at IS NULL",
        )
        .bind(name)
        .fetch_optional(&mut *conn)
        .await?;
        let (user, name) = account
            .filter(|(u, _)| self.c.permits("project_sharing", u))
            .ok_or_else(|| bad("请填写已开通项目协作的账号名"))?;
        let used:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM project_members WHERE project=? AND user_id=? AND status IN ('invited','active'))")
            .bind(self.p).bind(&user).fetch_one(&mut *conn).await?;
        if used {
            return Err(ApiError::Conflict("成员列表已有该账号".into()));
        }
        let member = id();
        sqlx::query("INSERT INTO project_members(id,project,user_id,name,role,status) VALUES(?,?,?,?,?,'invited')")
            .bind(&member).bind(self.p).bind(user).bind(name).bind(role).execute(conn).await?;
        Ok(member)
    }
    async fn respond(&self, conn: &mut SqliteConnection) -> ApiResult<String> {
        if self.a.status != "invited" {
            return Err(changed());
        }
        let yes = self.x.action == "accept";
        sqlx::query("UPDATE project_members SET status=?,joined_at=? WHERE id=? AND project=?")
            .bind(if yes { "active" } else { "declined" })
            .bind(yes.then(now_iso))
            .bind(&self.a.member)
            .bind(self.p)
            .execute(&mut *conn)
            .await?;
        if yes {
            self.post(conn, "activity", "加入项目", "", None).await?;
        }
        Ok(self.a.member.clone())
    }
    async fn member(&self, conn: &mut SqliteConnection) -> ApiResult<String> {
        let leave = self.x.action == "leave";
        if !leave {
            self.a.manager()?;
        }
        let id = if leave {
            &self.a.member
        } else {
            self.x.member.as_ref().ok_or_else(missing)?
        };
        let m:ProjectMember=sqlx::query_as("SELECT id,name,role,status FROM project_members WHERE id=? AND project=? AND role<>'owner' AND status IN ('active','invited')")
            .bind(id).bind(self.p).fetch_optional(&mut *conn).await?.ok_or_else(missing)?;
        let role = if self.x.action == "role" {
            self.role()?
        } else {
            &m.role
        };
        let remove = self.x.action != "role";
        if !remove && (role == m.role || m.status != "active") {
            return Err(changed());
        }
        sqlx::query("UPDATE project_members SET role=?,status=? WHERE id=? AND project=?")
            .bind(role)
            .bind(if remove { "removed" } else { "active" })
            .bind(id)
            .bind(self.p)
            .execute(&mut *conn)
            .await?;
        if remove || role == "observer" {
            sqlx::query("UPDATE project_items SET state='cancelled',revision=revision+1,updated_at=? WHERE project=?
                AND member=? AND state IN ('queued','running','requested','confirmed')")
                .bind(now_iso()).bind(self.p).bind(id).execute(&mut *conn).await?;
        }
        if m.status == "active" {
            let detail = if leave {
                "退出项目".into()
            } else if remove {
                format!("已移除 {}", m.name)
            } else {
                format!(
                    "{} 的角色已更新为{}",
                    m.name,
                    if role == "executor" {
                        "执行者"
                    } else {
                        "观察者"
                    }
                )
            };
            self.post(conn, "activity", &detail, "", None).await?;
        }
        Ok(id.clone())
    }
    fn text(&self) -> ApiResult<String> {
        let text = clean(self.x.text.as_deref().unwrap_or_default());
        if text.is_empty() || text.chars().count() > 4000 {
            return Err(bad("请输入 1 至 4000 字的正文"));
        }
        Ok(text)
    }
    async fn shared(&self, conn: &mut SqliteConnection) -> ApiResult<String> {
        let v = sources::prepare(
            conn,
            self.d,
            self.p,
            self.x.selection.as_ref().ok_or_else(missing)?,
        )
        .await?;
        if Some(&v.digest) != self.x.digest.as_ref() {
            return Err(ApiError::Conflict("请重新预览本次共享的内容".into()));
        }
        self.post(conn, &v.kind, &v.title, &v.text, None).await
    }
    async fn request(&self, conn: &mut SqliteConnection) -> ApiResult<String> {
        if !self.a.delivery(self.c) {
            return Err(denied());
        }
        let related = self.x.related.as_ref().ok_or_else(missing)?;
        let v = artifact(conn, self.p, related).await?;
        if v.kind != "result" {
            return Err(bad("请选择一份任务结果"));
        }
        let existing:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM project_items WHERE project=? AND related=? AND kind='delivery' AND state IN ('requested','confirmed','sent'))")
            .bind(self.p).bind(related).fetch_one(&mut *conn).await?;
        if existing {
            return Err(ApiError::Conflict(
                "该结果已有发送记录，请查看项目时间线或队列".into(),
            ));
        }
        self.post(conn, "delivery", "申请发送到模拟群", &v.text, Some(related))
            .await
    }
    async fn mutate(&self, conn: &mut SqliteConnection) -> ApiResult<(String, Option<Job>)> {
        let key = self.x.item.as_ref().ok_or_else(missing)?;
        let v: ProjectItem = sqlx::query_as("SELECT * FROM project_items WHERE project=? AND id=?")
            .bind(self.p)
            .bind(key)
            .fetch_optional(&mut *conn)
            .await?
            .ok_or_else(missing)?;
        if Some(v.revision) != self.x.version {
            return Err(changed());
        }
        let mine = v.member == self.a.member;
        let mut job = None;
        match self.x.action.as_str() {
            "cancel" if mine || self.a.owner() => {
                if !matches!(
                    v.state.as_str(),
                    "queued" | "running" | "requested" | "confirmed"
                ) {
                    return Err(changed());
                }
                sqlx::query("UPDATE project_items SET state='cancelled',revision=revision+1,updated_at=? WHERE project=? AND id=?")
                    .bind(now_iso()).bind(self.p).bind(key).execute(&mut *conn).await?;
                self.post(conn, "activity", "已撤回任务", "", Some(key))
                    .await?;
            }
            "edit" if mine => {
                if v.state != "queued" {
                    return Err(changed());
                }
                sqlx::query("UPDATE project_items SET text=?,device=?,revision=revision+1,updated_at=? WHERE project=? AND id=?")
                    .bind(self.text()?).bind(&self.d.id).bind(now_iso()).bind(self.p).bind(key).execute(&mut *conn).await?;
            }
            "run" | "approve" | "send" => {
                self.a.manager()?;
                reports::bot(conn, &self.a.owner, &self.a.bot_id).await?;
                grants::recheck(conn, self.c, self.p, key).await?;
                if self.x.action == "run" {
                    if v.state != "queued" {
                        return Err(changed());
                    }
                    let running:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM project_items WHERE project=? AND state='running')")
                        .bind(self.p).fetch_one(&mut *conn).await?;
                    if running {
                        return Err(ApiError::Conflict("当前执行结束后可启动下一条指令".into()));
                    }
                    let reference = if let Some(k) = &v.related {
                        Some(artifact(conn, self.p, k).await?.text)
                    } else {
                        None
                    };
                    sqlx::query("UPDATE project_items SET state='running',approval=?,approved_by=?,approval_device=?,revision=revision+1,updated_at=? WHERE project=? AND id=?")
                        .bind(&self.a.member).bind(&self.a.name).bind(&self.d.id).bind(now_iso()).bind(self.p).bind(key).execute(&mut *conn).await?;
                    job = Some(Job {
                        project: self.p.into(),
                        item: key.clone(),
                        owner: self.a.owner.clone(),
                        bot_id: self.a.bot_id.clone(),
                        instruction: v.text,
                        reference,
                    });
                } else {
                    if !self.a.delivery(self.c) {
                        return Err(denied());
                    }
                    grants::delivery(conn, self.p, &self.a, self.d, &self.x, &v).await?;
                }
            }
            _ => return Err(denied()),
        }
        Ok((key.clone(), job))
    }
    async fn apply(&self, conn: &mut SqliteConnection) -> ApiResult<(String, Option<Job>)> {
        let target = match self.x.action.as_str() {
            "accept" | "decline" => self.respond(conn).await?,
            "invite" => self.invite(conn).await?,
            "role" | "remove" | "leave" => self.member(conn).await?,
            other => {
                self.a.writer()?;
                match other {
                    "message" => self.post(conn, "message", "", &self.text()?, None).await?,
                    "submit" => {
                        let title = if let Some(id) = &self.x.related {
                            let f = artifact(conn, self.p, id).await?;
                            format!("引用 · {}", f.title)
                        } else {
                            "项目指令".into()
                        };
                        self.post(
                            conn,
                            "instruction",
                            &title,
                            &self.text()?,
                            self.x.related.as_deref(),
                        )
                        .await?
                    }
                    "publish" => self.shared(conn).await?,
                    "request" => self.request(conn).await?,
                    "edit" | "cancel" | "run" | "approve" | "send" => {
                        return self.mutate(conn).await;
                    }
                    _ => return Err(bad("请选择项目操作")),
                }
            }
        };
        Ok((target, None))
    }
}
pub async fn change(
    pool: &SqlitePool,
    c: &Config,
    d: &Device,
    p: &str,
    x: ProjectAction,
) -> ApiResult<(ProjectRevision, Option<Job>)> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let a = access(
        &mut tx,
        c,
        d,
        p,
        matches!(x.action.as_str(), "accept" | "decline"),
    )
    .await?;
    if !a.enabled(c, &d.user_id) {
        return Err(denied());
    }
    if a.revision != x.revision || a.member != x.membership {
        return Err(changed());
    }
    let edit = Edit { p, c, d, a, x };
    let (target, job) = edit.apply(&mut tx).await?;
    let revision = edit.x.revision + 1;
    sqlx::query("UPDATE projects SET revision=?,updated_at=? WHERE id=?")
        .bind(revision)
        .bind(now_iso())
        .bind(p)
        .execute(&mut *tx)
        .await?;
    audit::record_scoped(&mut *tx,Some(&d.id),Some(&d.user_id),None,&format!("project.{}",edit.x.action),Some(p),
        json!({"member":edit.a.member,"target":target,"revision":revision,"version":edit.x.version,"role":edit.x.role.as_deref().filter(|_|matches!(edit.x.action.as_str(),"invite"|"role"))})).await?;
    tx.commit().await?;
    Ok((
        ProjectRevision {
            id: p.into(),
            revision,
        },
        job,
    ))
}
