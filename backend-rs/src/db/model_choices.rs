use crate::services::model_choices::ModelChoice;
use sqlx::{SqliteConnection, SqlitePool, types::Json};

pub async fn preference(
    db: &mut SqliteConnection,
    id: &str,
) -> Result<Option<ModelChoice>, sqlx::Error> {
    Ok(sqlx::query_scalar::<_, Json<ModelChoice>>(
        "SELECT choice FROM conversation_models WHERE conversation_id=?",
    )
    .bind(id)
    .fetch_optional(db)
    .await?
    .map(|v| v.0))
}
pub async fn set(
    db: &mut SqliteConnection,
    id: &str,
    choice: Option<&ModelChoice>,
) -> Result<(), sqlx::Error> {
    if let Some(c) = choice {
        sqlx::query(
            "INSERT INTO conversation_models(conversation_id,choice) VALUES(?,?)
            ON CONFLICT(conversation_id) DO UPDATE SET choice=excluded.choice",
        )
        .bind(id)
        .bind(Json(c))
        .execute(db)
        .await?;
    } else {
        sqlx::query("DELETE FROM conversation_models WHERE conversation_id=?")
            .bind(id)
            .execute(db)
            .await?;
    }
    Ok(())
}
pub async fn claim(
    db: &mut SqliteConnection,
    turn: &str,
    choice: &ModelChoice,
    pinned: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO execution_routes(turn_id,choice,pinned) VALUES(?,?,?)")
        .bind(turn)
        .bind(Json(choice))
        .bind(pinned)
        .execute(db)
        .await?;
    Ok(())
}
pub async fn claimed(
    db: &SqlitePool,
    id: &str,
) -> Result<Option<(ModelChoice, bool)>, sqlx::Error> {
    let row: Option<(Json<ModelChoice>, bool)> =
        sqlx::query_as("SELECT choice,pinned FROM execution_routes WHERE turn_id=?")
            .bind(id)
            .fetch_optional(db)
            .await?;
    Ok(row.map(|(c, p)| (c.0, p)))
}
pub async fn start_attempt(
    db: &SqlitePool,
    turn: &str,
    provider: &str,
    model: &str,
    retry: bool,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO provider_attempts(turn_id,provider,model,retry) VALUES(?,?,?,?) RETURNING seq",
    )
    .bind(turn)
    .bind(provider)
    .bind(model)
    .bind(retry)
    .fetch_one(db)
    .await
}
pub async fn finish_attempt(
    db: &SqlitePool,
    seq: i64,
    usage: Option<(i64, i64)>,
    done: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE provider_attempts SET prompt=?,completion=?,finished=? WHERE seq=?")
        .bind(usage.map(|n| n.0))
        .bind(usage.map(|n| n.1))
        .bind(done)
        .bind(seq)
        .execute(db)
        .await?;
    Ok(())
}

#[derive(Debug, serde::Serialize, ts_rs::TS, sqlx::FromRow)]
pub struct UsageLine {
    pub part: String,
    pub calls: i64,
    pub observed: i64,
    pub estimated: i64,
    pub uncertain: i64,
    pub retries: i64,
    pub cost_usd: Option<f64>,
    pub unpriced: i64,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub pinned: bool,
}

pub async fn usage(
    db: &mut SqliteConnection,
    user: &str,
    turn: &str,
) -> Result<Vec<UsageLine>, sqlx::Error> {
    sqlx::query_as(
        "WITH RECURSIVE chain(id,cid) AS (
             SELECT id,conversation_id FROM turns WHERE id=?1 AND user_id=?2
             UNION SELECT t.id,t.conversation_id FROM chain a
                JOIN subagent_runs s ON s.parent_turn_id=a.id AND s.parent_conversation_id=a.cid AND s.user_id=?2
                JOIN turns t ON t.id=s.child_turn_id AND t.user_id=s.user_id AND t.conversation_id=s.child_conversation_id
         ), accounts AS (
            SELECT t.id,t.total_tokens,t.cost_usd,COUNT(p.seq) n,
                COALESCE(SUM(p.retry),0) retries,
                COALESCE(SUM(p.prompt+p.completion),0) observed,
                COALESCE(SUM(CASE WHEN p.finished THEN p.prompt+p.completion END),0) billed,
                COUNT(CASE WHEN p.seq IS NOT NULL AND p.finished=0 AND p.prompt IS NULL THEN 1 END) uncertain
            FROM chain a JOIN turns t ON a.id=t.id LEFT JOIN provider_attempts p ON p.turn_id=a.id GROUP BY t.id
         ), parts AS (
            SELECT CASE WHEN id=?1 THEN 'main' ELSE 'children' END AS part,
              SUM(n) calls,SUM(observed) observed,SUM(max(0,total_tokens-billed)) estimated,
              SUM(uncertain) uncertain,SUM(retries) retries,
              SUM(CASE WHEN cost_usd>0 THEN cost_usd END) cost_usd,
              SUM(CASE WHEN cost_usd>0 THEN 0 ELSE 1 END) unpriced
            FROM accounts GROUP BY part
            UNION ALL SELECT 'side',COUNT(*),
              SUM(CASE WHEN estimated=0 THEN input_tokens+output_tokens ELSE 0 END),
              SUM(CASE WHEN estimated THEN input_tokens+output_tokens ELSE 0 END),
              SUM(status<>'completed'),0,SUM(CASE WHEN cost_usd>0 THEN cost_usd END),
              SUM(CASE WHEN cost_usd>0 THEN 0 ELSE 1 END)
            FROM side_questions WHERE turn_id IN (SELECT id FROM chain) AND user_id=?2 AND model<>'' HAVING COUNT(*)>0
         )
         SELECT a.*,COALESCE(p.provider,json_extract(r.choice,'$.provider')) provider,
            COALESCE(p.model,json_extract(r.choice,'$.model')) model,
            CASE WHEN p.provider IS NULL OR p.provider=json_extract(r.choice,'$.provider') THEN json_extract(r.choice,'$.effort') END effort,
            coalesce(r.pinned,0) pinned FROM parts a
            LEFT JOIN execution_routes r ON a.part='main' AND r.turn_id=?1
            LEFT JOIN provider_attempts p ON a.part='main' AND p.seq=(SELECT MAX(seq) FROM provider_attempts WHERE turn_id=?1)
            ORDER BY a.part='main' DESC,part"
    ).bind(turn).bind(user).fetch_all(db).await
}

#[derive(serde::Serialize, ts_rs::TS, sqlx::FromRow)]
pub struct ModelEffect {
    pub id: String,
    pub conversation_id: String,
    pub title: String,
    pub bot: String,
    pub bot_id: String,
    pub preview: String,
    pub inherits_model: bool,
    pub inherits_provider: bool,
    pub dynamic: bool,
    pub inherits_budget: bool,
}
#[derive(serde::Serialize, ts_rs::TS)]
pub struct ModelEffects {
    pub items: Vec<ModelEffect>,
}
pub async fn effects(pool: &SqlitePool, u: &str) -> Result<ModelEffects, sqlx::Error> {
    let items=sqlx::query_as("SELECT q.id,c.id conversation_id,c.title,b.name bot,b.id bot_id,substr(q.text,1,72) preview,
        (json_extract(b.settings_json,'$.model') IS NULL AND b.model IS NULL) inherits_model,
        (json_extract(b.settings_json,'$.model_provider') IS NULL) inherits_provider,
        (json_extract(b.settings_json,'$.daily_token_budget') IS NULL) inherits_budget,
        (q.model_choice IS NULL) dynamic
        FROM queue_items q JOIN conversations c ON c.id=q.conversation_id
        JOIN bots b ON b.id=c.bot_id AND b.user_id=c.user_id AND b.archived_at IS NULL
        WHERE c.user_id=? AND c.archived_at IS NULL AND q.position IS NOT NULL
        ORDER BY c.updated_at DESC,c.id,q.position").bind(u).fetch_all(pool).await?;
    Ok(ModelEffects { items })
}
