use super::models::{SideAnswer, TurnRow};
use sqlx::{SqliteConnection, SqlitePool};

const COLUMNS: &str = "id,turn_id,client_msg_id,question,answer,through_seq,through_at,
    provider,model,status,input_tokens,output_tokens,cost_usd,estimated,created_at,
    (SELECT status FROM turn_instructions i WHERE i.turn_id=side_questions.turn_id
     AND i.client_msg_id='side-'||side_questions.id) AS instruction_status";

pub async fn answers(
    db: &mut SqliteConnection,
    user: &str,
    turn: &str,
) -> Result<Vec<SideAnswer>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM side_questions
        WHERE turn_id=? AND user_id=? ORDER BY rowid LIMIT 20"
    ))
    .bind(turn)
    .bind(user)
    .fetch_all(db)
    .await
}

pub async fn for_export(db: &SqlitePool, user: &str) -> Result<Vec<SideAnswer>, sqlx::Error> {
    sqlx::query_as(&format!("SELECT {COLUMNS} FROM side_questions WHERE user_id=? AND
        EXISTS(SELECT 1 FROM turns t WHERE t.id=side_questions.turn_id AND t.user_id=side_questions.user_id)
        ORDER BY rowid")).bind(user).fetch_all(db).await
}

pub async fn frontier(
    db: &mut SqliteConnection,
    t: &TurnRow,
    through: i64,
) -> Result<Option<(i64, String, i64)>, sqlx::Error> {
    sqlx::query_as("SELECT seq,created_at,(SELECT COUNT(*) FROM messages r WHERE r.turn_id=m.turn_id
         AND r.conversation_id=m.conversation_id AND r.draft_content IS NULL AND r.seq<=m.seq AND r.role='tool')
         FROM messages m WHERE turn_id=? AND conversation_id=? AND draft_content IS NULL AND seq<=?
         ORDER BY seq DESC LIMIT 1")
         .bind(&t.id).bind(&t.conversation_id).bind(through).fetch_optional(db).await
}

pub async fn context(
    db: &mut SqliteConnection,
    t: &TurnRow,
    through: i64,
) -> Result<Vec<(String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT role,substr(content,1,1800) FROM messages
        WHERE turn_id=? AND conversation_id=? AND draft_content IS NULL AND seq<=?
        AND role IN ('user','assistant') AND length(content)>0 ORDER BY seq DESC LIMIT 12",
    )
    .bind(&t.id)
    .bind(&t.conversation_id)
    .bind(through)
    .fetch_all(db)
    .await
}

pub async fn returned_tools(
    db: &mut SqliteConnection,
    t: &TurnRow,
    through: i64,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "WITH replies AS MATERIALIZED (
            SELECT seq,turn_id,conversation_id,tool_call_id FROM messages
            WHERE turn_id=? AND conversation_id=? AND draft_content IS NULL
              AND seq<=? AND role='tool' AND tool_call_id IS NOT NULL
            ORDER BY seq DESC LIMIT 12
        )
        SELECT coalesce((
            SELECT substr(json_extract(c.value,'$.name'),1,128)
            FROM messages m, json_each(CASE WHEN json_valid(m.tool_calls_json)
                THEN m.tool_calls_json ELSE '[]' END) c
            WHERE m.turn_id=r.turn_id AND m.conversation_id=r.conversation_id
              AND m.draft_content IS NULL AND m.role='assistant' AND m.seq<r.seq
              AND c.type='object' AND json_extract(c.value,'$.id')=r.tool_call_id
            ORDER BY m.seq DESC LIMIT 1
        ),'other') FROM replies r ORDER BY r.seq",
    )
    .bind(&t.id)
    .bind(&t.conversation_id)
    .bind(through)
    .fetch_all(db)
    .await
}

pub async fn claim(
    db: &mut SqliteConnection,
    user: &str,
    item: &SideAnswer,
) -> Result<bool, sqlx::Error> {
    let n=sqlx::query("INSERT INTO side_questions
        (id,turn_id,user_id,client_msg_id,question,through_seq,through_at,provider,model,status,created_at)
        VALUES(?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT DO NOTHING")
        .bind(&item.id).bind(&item.turn_id).bind(user).bind(&item.client_msg_id)
        .bind(&item.question).bind(item.through_seq).bind(&item.through_at)
        .bind(&item.provider).bind(&item.model).bind(&item.status).bind(&item.created_at).execute(db).await?;
    Ok(n.rows_affected() == 1)
}

pub async fn finish(db: &SqlitePool, item: &SideAnswer) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE side_questions SET status=?,answer=?,input_tokens=?,output_tokens=?,cost_usd=?,estimated=?
        WHERE id=? AND turn_id=? AND status='running'")
        .bind(&item.status).bind(&item.answer).bind(item.input_tokens).bind(item.output_tokens)
        .bind(item.cost_usd).bind(item.estimated).bind(&item.id).bind(&item.turn_id).execute(db).await?;
    Ok(())
}

pub async fn recover(db: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE side_questions SET status='interrupted' WHERE status='running'")
        .execute(db)
        .await?;
    Ok(())
}
