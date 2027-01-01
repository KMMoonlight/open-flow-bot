use super::*;
use crate::db::teams::files::Attachment;

#[derive(Deserialize)]
pub(super) struct Page {
    before_seq: Option<i64>,
}

#[derive(Serialize, sqlx::FromRow)]
struct Message {
    #[serde(flatten)]
    #[sqlx(flatten)]
    message: TeamMessage,
    #[sqlx(json)]
    person_mentions: Vec<String>,
}

pub(super) const ASSIGNMENTS:&str="SELECT a.id,a.bot_id,a.id AS session_id,a.message_id,a.display_name,a.role,a.status,a.approval,
    a.requested_by,a.approved_by,a.reason,a.response_id,r.provider,r.model,COALESCE(r.input_tokens,0) AS input_tokens,
    COALESCE(r.output_tokens,0) AS output_tokens,CASE WHEN r.settlement IN ('settled','adjusted') THEN r.amount_micros/1000000.0 END AS cost_usd,
    COALESCE(r.estimated,0) AS estimated,a.created_at,a.started_at,a.finished_at
    FROM shared_assignments a LEFT JOIN inference_requests r ON r.user_id=a.owner AND r.user_id=?1
    AND r.request_id=a.request_id AND r.assignment_id=a.id AND r.lease_version=a.lease_version AND r.device_id=a.device_id
    WHERE a.team_id=?2";

pub(super) async fn dispatch(
    db: &mut SqliteConnection,
    user: &str,
    room: &str,
    message_id: String,
) -> ApiResult<TeamDispatch> {
    let assignments = sqlx::query_as(&format!(
        "{ASSIGNMENTS} AND a.message_id=?3 ORDER BY a.rowid"
    ))
    .bind(user)
    .bind(room)
    .bind(&message_id)
    .fetch_all(db)
    .await?;
    Ok(TeamDispatch {
        message_id,
        assignments,
    })
}

#[derive(Serialize)]
pub(super) struct SharedPage {
    team: BotTeam,
    members: Vec<TeamMember>,
    people: Vec<TeamPerson>,
    messages: Vec<Message>,
    assignments: Vec<TeamAssignment>,
    bindings: std::collections::BTreeMap<String, Option<String>>,
    has_more: bool,
    has_boards: bool,
    active: bool,
    can_send: bool,
    can_manage: bool,
    cursor: i64,
    read_seq: i64,
    membership_id: String,
}

pub(super) async fn page(
    State(state): State<AppState>,
    d: Device,
    Path(room): Path<String>,
    Query(query): Query<Page>,
) -> ApiResult<Json<SharedPage>> {
    let mut tx = state.db.begin().await?;
    let acc = access(&mut tx, &d, &room, false).await?;
    let team = summary(&mut tx, &d.user_id, &room).await?;
    let bindings: std::collections::BTreeMap<String, Option<String>> = if acc.role == "owner" {
        sqlx::query_as("SELECT bot_id,device_id FROM shared_bots WHERE team_id=? AND enabled=1")
            .bind(&room)
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .collect()
    } else {
        Default::default()
    };
    let members:Vec<TeamMember>=sqlx::query_as("SELECT bot_id,display_name,avatar,role,enabled,enabled AS available,allow_files FROM shared_bots WHERE team_id=? AND enabled=1 ORDER BY rowid")
        .bind(&room).fetch_all(&mut *tx).await?;
    let people:Vec<TeamPerson>=sqlx::query_as("SELECT p.id,p.user_id,u.name,a.value AS avatar,p.role,p.status,p.joined_at
        FROM shared_people p JOIN users u ON p.user_id=u.id
        LEFT JOIN user_settings a ON a.user_id=p.user_id AND a.key='user_avatar' AND p.status='active'
        WHERE p.team_id=? AND u.disabled_at IS NULL
        AND (p.status='active' OR (? AND p.status='invited')) ORDER BY p.rowid")
        .bind(&room).bind(acc.role=="owner").fetch_all(&mut *tx).await?;
    let before = query.before_seq.unwrap_or(i64::MAX);
    let mut messages:Vec<Message>=sqlx::query_as("SELECT * FROM shared_messages WHERE team_id=? AND seq>? AND seq<? ORDER BY seq DESC LIMIT 51")
        .bind(&room).bind(acc.visible_after).bind(before).fetch_all(&mut *tx).await?;
    let has_more = messages.len() > 50;
    messages.truncate(50);
    messages.reverse();
    let assignments: Vec<TeamAssignment> = if let Some(first) = messages.first() {
        sqlx::query_as(&format!("{ASSIGNMENTS} AND a.message_id IN (SELECT id FROM shared_messages WHERE team_id=?2 AND seq>=?3 AND seq<?4) ORDER BY a.rowid"))
            .bind(&d.user_id).bind(&room).bind(first.message.seq).bind(before).fetch_all(&mut *tx).await?
    } else {
        vec![]
    };
    let cursor: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(seq),0) FROM shared_events WHERE team_id=?")
            .bind(&room)
            .fetch_one(&mut *tx)
            .await?;
    let active:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM shared_assignments a JOIN shared_messages m ON m.id=a.message_id
        WHERE a.team_id=? AND m.seq>? AND a.status IN ('queued','running'))")
        .bind(&room).bind(acc.visible_after).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(SharedPage {
        team,
        members,
        people,
        messages,
        assignments,
        bindings,
        has_more,
        has_boards: false,
        active,
        can_send: acc.require_send(&state).is_ok(),
        can_manage: acc.role == "owner",
        cursor,
        read_seq: acc.read_seq,
        membership_id: acc.id,
    }))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Post {
    client_msg_id: String,
    revision: i64,
    text: String,
    #[serde(default)]
    mentions: Vec<String>,
    #[serde(default)]
    person_mentions: Vec<String>,
    #[serde(default)]
    quote_ids: Vec<String>,
    #[serde(default)]
    file_ids: Vec<String>,
    #[serde(default)]
    attachments: Vec<Attachment>,
}

impl Post {
    fn validate(&self) -> ApiResult<()> {
        if !valid_id(&self.client_msg_id)
            || self.text.chars().count() > 8000
            || (self.text.trim().is_empty()
                && self.file_ids.is_empty()
                && self.attachments.is_empty())
            || matches!(
                self.text.split_whitespace().next(),
                Some("/side" | "/btw" | "/plan")
            )
            || self.mentions.len() > 8
            || self.person_mentions.len() > 100
            || self.quote_ids.len() > 4
            || self.file_ids.len() + self.attachments.len() > 4
            || [
                &self.mentions,
                &self.person_mentions,
                &self.file_ids,
                &self.quote_ids,
            ]
            .iter()
            .any(|items| {
                let mut seen = HashSet::new();
                items.iter().any(|s| !valid_id(s) || !seen.insert(s))
            })
        {
            return Err(ApiError::BadRequest(
                "请核对消息和点名对象，每条最多 8000 字、8 位助手、4 条引用和 4 个文件".into(),
            ));
        }
        Ok(())
    }
}

pub(super) async fn audience(db: &mut SqliteConnection, room: &str) -> ApiResult<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(MAX(visible_after),0) FROM shared_people WHERE team_id=? AND status='active'")
        .bind(room).fetch_one(db).await?)
}

async fn enqueue(
    db: &mut SqliteConnection,
    room: &str,
    acc: &Access,
    user: &str,
    mid: &str,
    targets: &[String],
    files: bool,
) -> ApiResult<()> {
    if targets.is_empty() {
        return Ok(());
    }
    let outstanding:i64=sqlx::query_scalar("SELECT COUNT(*) FROM shared_assignments WHERE owner=? AND status IN ('queued','running') AND deadline>unixepoch()")
        .bind(&acc.owner).fetch_one(&mut *db).await?;
    if outstanding + targets.len() as i64 > 32 {
        return Err(ApiError::TooManyRequests(
            "请等待群主处理已有指派，再点名助手".into(),
        ));
    }
    let approved = acc.role == "owner" || acc.auto_approve_executors;
    for target in targets {
        let (name,role,allowed):(String,String,bool)=sqlx::query_as("SELECT display_name,role,allow_files FROM shared_bots WHERE team_id=? AND bot_id=? AND enabled=1")
            .bind(room).bind(target).fetch_optional(&mut *db).await?.ok_or_else(stale)?;
        if files && (!acc.allow_files || !allowed) {
            return Err(ApiError::Forbidden(
                "请先为群聊和目标助手开启读取群文件权限，或移除附件".into(),
            ));
        }
        sqlx::query("INSERT INTO shared_assignments(id,team_id,owner,bot_id,message_id,display_name,role,approval,requested_by,approved_by,created_at)
            VALUES(?,?,?,?,?,?,?,?,?,?,?)")
            .bind(id()).bind(room).bind(&acc.owner).bind(target).bind(mid).bind(name).bind(role)
            .bind(if approved{"approved"}else{"pending"}).bind(user).bind(approved.then_some(&acc.owner)).bind(now_iso())
            .execute(&mut *db).await?;
    }
    Ok(())
}

#[derive(Serialize)]
pub(super) struct Receipt {
    #[serde(flatten)]
    dispatch: TeamDispatch,
    seq: i64,
}

pub(super) async fn send(
    State(state): State<AppState>,
    d: Device,
    Path(room): Path<String>,
    Json(input): Json<Post>,
) -> ApiResult<(StatusCode, Json<Receipt>)> {
    input.validate()?;
    let hash = digest(&input)?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let acc = access(&mut tx, &d, &room, false).await?;
    let prior:Option<(String,i64,String)>=sqlx::query_as("SELECT id,seq,request_hash FROM shared_messages WHERE team_id=? AND author_id=? AND client_msg_id=?")
        .bind(&room).bind(&d.user_id).bind(&input.client_msg_id).fetch_optional(&mut *tx).await?;
    if let Some((message_id, seq, old)) = prior {
        if hash != old || seq <= acc.visible_after {
            return Err(stale());
        }
        let dispatch = dispatch(&mut tx, &d.user_id, &room, message_id).await?;
        return Ok((StatusCode::OK, Json(Receipt { dispatch, seq })));
    }
    acc.require_send(&state)?;
    if input.revision != acc.revision {
        return Err(stale());
    }
    let boundary = audience(&mut tx, &room).await?;
    for user in &input.person_mentions {
        let active:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM shared_people WHERE team_id=? AND user_id=? AND status='active')")
            .bind(&room).bind(user).fetch_one(&mut *tx).await?;
        if !active {
            return Err(stale());
        }
    }
    let mut quotes = Vec::new();
    for qid in input.quote_ids {
        let (author_id,display_name,excerpt)=sqlx::query_as("SELECT author_id,display_name,substr(content,1,2000) FROM shared_messages WHERE team_id=? AND id=? AND seq>?")
            .bind(&room).bind(&qid).bind(boundary).fetch_optional(&mut *tx).await?
            .ok_or_else(||ApiError::NotFound("请选择全体群成员可见的消息，或移除此引用".into()))?;
        quotes.push(TeamQuote {
            id: qid,
            author_id,
            display_name,
            excerpt,
        });
    }
    let items = input
        .file_ids
        .into_iter()
        .map(|id| Attachment::Shared { id })
        .chain(input.attachments)
        .collect();
    let files = files::prepare(
        &mut tx,
        &room,
        &acc,
        &d.user_id,
        state.config.user_storage_quota_bytes,
        boundary,
        items,
    )
    .await?;
    let mid = id();
    let seq=sqlx::query("INSERT INTO shared_messages(id,team_id,role,author_id,display_name,client_msg_id,request_hash,content,mentions,person_mentions,files,quotes,created_at)
        VALUES(?,?,'user',?,?,?,?,?,?,?,?,?,?)")
        .bind(&mid).bind(&room).bind(&d.user_id).bind(&acc.name).bind(input.client_msg_id).bind(hash).bind(input.text)
        .bind(sqlx::types::Json(&input.mentions)).bind(sqlx::types::Json(&input.person_mentions))
        .bind(sqlx::types::Json(&files)).bind(sqlx::types::Json(quotes)).bind(now_iso()).execute(&mut *tx).await?.last_insert_rowid();
    for file in &files {
        sqlx::query("UPDATE shared_files SET message_id=? WHERE id=? AND message_id IS NULL AND member_id=?")
            .bind(&mid).bind(&file.id).bind(&acc.id).execute(&mut *tx).await?;
    }
    enqueue(
        &mut tx,
        &room,
        &acc,
        &d.user_id,
        &mid,
        &input.mentions,
        !files.is_empty(),
    )
    .await?;
    let dispatch = dispatch(&mut tx, &d.user_id, &room, mid).await?;
    let mut change = Change::new("message");
    change.message_id = Some(&dispatch.message_id);
    commit(&state, tx, &room, change).await?;
    Ok((StatusCode::ACCEPTED, Json(Receipt { dispatch, seq })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct After {
    after: i64,
    membership_id: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
struct Entry {
    seq: i64,
    kind: String,
    message_id: Option<String>,
    revision: i64,
    created_at: String,
}

#[derive(Serialize)]
pub(super) struct EventPage {
    events: Vec<Entry>,
    next: i64,
    has_more: bool,
    membership_id: String,
}

pub(super) async fn events(
    State(state): State<AppState>,
    d: Device,
    Path(room): Path<String>,
    Query(q): Query<After>,
) -> ApiResult<Json<EventPage>> {
    let mut tx = state.db.begin().await?;
    let acc = access(&mut tx, &d, &room, false).await?;
    if q.after < 0
        || (q.after > 0 && q.after <= acc.event_after)
        || q.membership_id.is_some_and(|key| key != acc.id)
    {
        return Err(stale());
    }
    let after = q.after.max(acc.event_after);
    let mut entries:Vec<Entry>=sqlx::query_as("SELECT seq,kind,message_id,revision,created_at FROM shared_events WHERE team_id=? AND seq>? ORDER BY seq LIMIT 101")
        .bind(&room).bind(after).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    let has_more = entries.len() > 100;
    entries.truncate(100);
    let next = entries.last().map_or(after, |e| e.seq);
    Ok(Json(EventPage {
        events: entries,
        next,
        has_more,
        membership_id: acc.id,
    }))
}

#[derive(Deserialize)]
pub(super) struct Read {
    seq: i64,
    membership_id: Option<String>,
}

#[derive(Serialize)]
pub(super) struct ReadReceipt {
    read_seq: i64,
    membership_id: String,
}

pub(super) async fn read(
    State(state): State<AppState>,
    d: Device,
    Path(room): Path<String>,
    Json(input): Json<Read>,
) -> ApiResult<Json<ReadReceipt>> {
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let acc = access(&mut tx, &d, &room, false).await?;
    if input.membership_id.is_some_and(|key| key != acc.id) {
        return Err(stale());
    }
    let read_seq: i64 = sqlx::query_scalar(
        "UPDATE shared_people SET read_seq=MAX(read_seq,?1) WHERE id=?2 AND ?1>visible_after
        AND EXISTS (SELECT 1 FROM shared_messages WHERE team_id=?3 AND seq=?1) RETURNING read_seq",
    )
    .bind(input.seq)
    .bind(&acc.id)
    .bind(&room)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(stale)?;
    tx.commit().await?;
    Ok(Json(ReadReceipt {
        read_seq,
        membership_id: acc.id,
    }))
}
