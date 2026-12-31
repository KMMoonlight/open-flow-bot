use super::models::{ExecutionEvent, ExecutionRow};
use sqlx::{QueryBuilder, Sqlite, SqliteConnection};

#[derive(sqlx::FromRow, serde::Serialize, ts_rs::TS)]
pub struct DecisionItem {
    pub kind: String,
    pub id: String,
    pub container: String,
    pub item: Option<String>,
    pub version: Option<String>,
    pub title: Option<String>,
    pub updated_at: String,
    pub expires_at: Option<String>,
    pub tool: Option<String>,
    #[serde(skip)]
    #[ts(skip)]
    pub total: i64,
}

pub(crate) async fn decisions(
    pool: &sqlx::SqlitePool,
    config: &crate::config::Config,
    device: &crate::auth::Device,
    review_only: bool,
    occupied: &[String],
    limit: i64,
    offset: i64,
) -> Result<Vec<DecisionItem>, sqlx::Error> {
    let user = &device.user_id;
    let delivery = config.permits("weekly_drafts", user) && config.permits("report_delivery", user);
    let members = config
        .capabilities
        .get("project_sharing")
        .map(Vec::as_slice)
        .unwrap_or_default();
    sqlx::query_as(include_str!("decisions.sql"))
        .bind(user)
        .bind(&device.id)
        .bind(review_only)
        .bind(config.review_for(user))
        .bind(
            config.browser_enabled
                && config.pause_for(user)
                && config.permits("browser_handoff", user),
        )
        .bind(config.teams_for(user) && config.permits("team_boards", user))
        .bind(config.permits("project_sharing", user))
        .bind(sqlx::types::Json(members))
        .bind(delivery)
        .bind(delivery && config.permits("github_reports", user))
        .bind(limit)
        .bind(offset)
        .bind(sqlx::types::Json(occupied))
        .bind(config.permits("webdav_documents", user))
        .bind(config.permits("report_delivery", user))
        .fetch_all(pool)
        .await
}

#[derive(Default, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    #[default]
    All,
    Active,
    Attention,
    Review,
    Ended,
}

#[derive(Default)]
pub struct Selection<'a> {
    pub reviews: bool,
    pub handoff: bool,
    pub occupied: Vec<String>,
    pub turn: Option<&'a str>,
    pub conversation: Option<&'a str>,
    pub filter: Filter,
    pub before: Option<(&'a str, &'a str)>,
}

pub async fn cursor(
    db: &mut SqliteConnection,
    user: &str,
    before: &str,
    conversation: Option<&str>,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT t.created_at FROM turns t JOIN conversations c
         ON c.id=t.conversation_id AND c.user_id=t.user_id
         WHERE t.id=? AND t.user_id=? AND (? IS NULL OR c.id=?)",
    )
    .bind(before)
    .bind(user)
    .bind(conversation)
    .bind(conversation)
    .fetch_optional(db)
    .await
}

pub async fn rows(
    db: &mut SqliteConnection,
    user: &str,
    selection: Selection<'_>,
    limit: i64,
) -> Result<Vec<ExecutionRow>, sqlx::Error> {
    let mut query = QueryBuilder::<Sqlite>::new(
        "WITH page AS MATERIALIZED (
         SELECT t.id,t.conversation_id,t.user_id,t.bot_id,t.origin,t.status,
                t.created_at,t.started_at,t.finished_at,t.input_tokens,t.output_tokens,
                t.total_tokens,t.cost_usd,t.pause_requested
          FROM turns t JOIN conversations c ON c.id=t.conversation_id AND c.user_id=t.user_id
          WHERE t.user_id=",
    );
    query.push_bind(user);
    if let Some(turn) = selection.turn {
        query.push(" AND t.id=").push_bind(turn);
    }
    if let Some(cid) = selection.conversation {
        query.push(" AND t.conversation_id=").push_bind(cid);
    }
    match selection.filter {
        Filter::All => {}
        Filter::Active => {
            query.push(" AND t.status IN ('running','queued')");
        }
        Filter::Attention | Filter::Review => {
            query.push(" AND ((").push_bind(selection.reviews)
                .push(" AND EXISTS(SELECT 1 FROM pending_signoffs r WHERE r.turn_id=t.id AND r.reviewer_id=t.user_id))");
            if matches!(selection.filter, Filter::Attention) {
                query.push(" OR EXISTS(SELECT 1 FROM actionable_approvals a WHERE a.turn_id=t.id AND a.user_id=t.user_id)
                    OR EXISTS(SELECT 1 FROM manual_recoveries m WHERE m.turn_id=t.id AND m.user_id=t.user_id
                              AND (m.kind='resume' OR (").push_bind(selection.handoff)
                    .push(" AND m.turn_id NOT IN (SELECT value FROM json_each(")
                    .push_bind(sqlx::types::Json(selection.occupied)).push(")))))");
            }
            query.push(")");
        }
        Filter::Ended => {
            query.push(" AND t.status IN ('completed','cancelled','failed','interrupted')");
        }
    }
    if let Some((time, id)) = selection.before {
        query
            .push(" AND (t.created_at,t.id)<(")
            .push_bind(time)
            .push(",")
            .push_bind(id)
            .push(")");
    }
    query
        .push(" ORDER BY t.created_at DESC,t.id DESC LIMIT ")
        .push_bind(limit);
    query.push(
        ")
        SELECT t.id,t.conversation_id,t.status,t.origin,substr(b.name,1,256) AS bot,
               t.created_at,t.started_at,t.finished_at,t.input_tokens,t.output_tokens,
               t.total_tokens,t.cost_usd,t.pause_requested,m.seq AS first_message_seq,
               COALESCE(review.decision,CASE WHEN "
    ).push_bind(selection.reviews).push(
        " AND EXISTS(SELECT 1 FROM pending_signoffs p WHERE p.turn_id=t.id AND p.reviewer_id=t.user_id)
                    THEN 'pending' END) AS decision,
               CASE WHEN review.verification IN ('passed','failed','stale') THEN review.verification END AS verification,
               CASE WHEN json_valid(review.finish_json) THEN EXISTS(
                   SELECT 1 FROM json_each(review.finish_json,'$.changes') ch
                   WHERE json_extract(ch.value,'$.kind') IN ('added','modified','deleted'))
                   ELSE 0 END AS has_changes,
               CASE WHEN t.origin='interactive' THEN substr(m.content,1,512)
                    WHEN t.origin='job' THEN (SELECT substr(j.name,1,256)
                          FROM job_runs r JOIN jobs j ON j.id=r.job_id AND j.user_id=t.user_id
                          WHERE r.turn_id=t.id LIMIT 1) END AS goal,
               (SELECT count(*) FROM actionable_approvals WHERE turn_id=t.id AND user_id=t.user_id) AS pending_approvals,
               (SELECT count(*) FROM actionable_approvals WHERE turn_id=t.id AND user_id=t.user_id AND tool_name='ask_user') AS pending_questions,
               EXISTS(SELECT 1 FROM events e WHERE e.turn_id=t.id AND e.user_id=t.user_id
                     AND e.conversation_id=t.conversation_id AND e.type='turn.started') AS started,
               (SELECT e.id FROM events e WHERE e.turn_id=t.id AND e.user_id=t.user_id
                     AND e.conversation_id=t.conversation_id AND e.type='turn.'||t.status
                     ORDER BY e.id LIMIT 1) AS terminal_event,
               a.type AS activity, CASE WHEN a.type IN ('tool.started','tool.finished') AND json_valid(a.payload_json)
                     THEN substr(CAST(json_extract(a.payload_json,'$.tool') AS TEXT),1,100) END AS tool,
               EXISTS(SELECT 1 FROM turn_instructions i WHERE i.turn_id=t.id AND i.status='sending') AS sending
          FROM page t
          LEFT JOIN turn_reviews review ON review.turn_id=t.id
          LEFT JOIN bots b ON b.id=t.bot_id AND b.user_id=t.user_id
          LEFT JOIN messages m ON m.seq=(SELECT m0.seq FROM messages m0
              WHERE m0.turn_id=t.id AND m0.conversation_id=t.conversation_id
                AND m0.role='user' AND m0.id NOT LIKE 'instruction-%' ORDER BY m0.seq LIMIT 1)
          LEFT JOIN events a ON a.id=(SELECT e.id FROM events e
              WHERE t.status='running' AND e.turn_id=t.id AND e.user_id=t.user_id
                AND e.conversation_id=t.conversation_id AND e.type IN
                ('turn.started','tool.started','tool.finished','message.draft','turn.resumed','approval.decided')
              ORDER BY e.id DESC LIMIT 1)
         ORDER BY t.created_at DESC,t.id DESC"
    );
    query.build_query_as().fetch_all(db).await
}

pub async fn events(
    db: &mut SqliteConnection,
    user: &str,
    turn: &ExecutionRow,
    limit: i64,
) -> Result<Vec<ExecutionEvent>, sqlx::Error> {
    let cutoff = if turn.status.is_terminal() {
        turn.terminal_event
    } else {
        None
    };
    sqlx::query_as(
        "WITH recent AS (
            SELECT type, created_at, id, json_valid(payload_json) AS valid,
                   CASE WHEN json_valid(payload_json) AND type IN ('tool.started','tool.finished')
                        THEN payload_json END AS meta
            FROM events
            WHERE turn_id=? AND user_id=? AND conversation_id=? AND id<=?
              AND type IN ('turn.started','turn.completed','turn.cancelled','turn.failed','turn.interrupted',
                           'turn.resumed','turn.pause_requested','turn.paused','turn.waiting_approval','message.draft','approval.requested',
                           'approval.decided','tool.started','tool.finished')
            ORDER BY id DESC LIMIT ?
         )
         SELECT type AS kind,created_at,valid,
                substr(CAST(json_extract(meta,'$.tool') AS TEXT),1,100) AS tool,
                substr(CAST(json_extract(meta,'$.status') AS TEXT),1,20) AS result,
                CASE WHEN json_type(meta,'$.duration_ms')='integer'
                         AND json_extract(meta,'$.duration_ms') BETWEEN 0 AND 9007199254740991
                     THEN json_extract(meta,'$.duration_ms') END AS duration_ms
         FROM recent ORDER BY id DESC"
    ).bind(&turn.id).bind(user).bind(&turn.conversation_id).bind(cutoff.unwrap_or(i64::MAX))
     .bind(limit).fetch_all(db).await
}

pub async fn approvals(
    db: &mut SqliteConnection,
    user: &str,
    turn: &str,
    limit: i64,
) -> Result<Vec<(String, String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT tool_name,status,created_at FROM approval_history
         WHERE turn_id=? AND user_id=? ORDER BY created_at DESC,id DESC LIMIT ?",
    )
    .bind(turn)
    .bind(user)
    .bind(limit)
    .fetch_all(db)
    .await
}

pub async fn participants(
    db: &mut SqliteConnection,
    user: &str,
    turn: &ExecutionRow,
    limit: i64,
) -> Result<Vec<(String, String, Option<String>)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT t.id,t.status,substr(b.name,1,256)
           FROM subagent_runs s JOIN turns t ON t.id=s.child_turn_id AND t.user_id=s.user_id
            AND t.conversation_id=s.child_conversation_id
           JOIN conversations c ON c.id=t.conversation_id AND c.user_id=t.user_id
           LEFT JOIN bots b ON b.id=t.bot_id AND b.user_id=t.user_id
          WHERE s.parent_turn_id=? AND s.user_id=? AND s.parent_conversation_id=?
          ORDER BY s.created_at DESC,s.id DESC LIMIT ?",
    )
    .bind(&turn.id)
    .bind(user)
    .bind(&turn.conversation_id)
    .bind(limit)
    .fetch_all(db)
    .await
}

pub async fn files(
    db: &mut SqliteConnection,
    user: &str,
    turn: &ExecutionRow,
    limit: i64,
) -> Result<Vec<(i64, String, String, i64)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT m.seq,m.role,substr(f.name,1,256),f.size FROM messages m
          JOIN message_attachments a ON a.message_seq=m.seq JOIN files f ON f.id=a.file_id
         WHERE m.turn_id=? AND m.conversation_id=? AND f.user_id=?
         ORDER BY m.seq DESC, a.position LIMIT ?",
    )
    .bind(&turn.id)
    .bind(&turn.conversation_id)
    .bind(user)
    .bind(limit)
    .fetch_all(db)
    .await
}
