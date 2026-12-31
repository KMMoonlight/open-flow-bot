use super::models::{MessageAttachmentRow, MessageRow};
use crate::services::branches::{BranchDraft, BranchFile, BranchPreview};
use sqlx::{SqliteConnection, SqlitePool};

pub async fn files(
    db: &mut SqliteConnection,
    cid: &str,
    seq: i64,
    user: &str,
) -> Result<Vec<MessageAttachmentRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT ma.message_seq,f.id AS file_id,f.name,f.mime,f.size,f.sha256
        FROM messages m JOIN message_attachments ma ON ma.message_seq=m.seq
        JOIN files f ON f.id=ma.file_id AND f.user_id=? WHERE m.conversation_id=?
        AND m.seq<=? AND m.draft_content IS NULL ORDER BY m.seq,ma.position",
    )
    .bind(user)
    .bind(cid)
    .bind(seq)
    .fetch_all(db)
    .await
}

pub async fn copy(
    db: &mut SqliteConnection,
    user: &str,
    cid: &str,
    rows: &[MessageRow],
) -> Result<(), sqlx::Error> {
    for row in rows {
        let mut copy_id = uuid::Uuid::new_v4().simple().to_string();
        if row.id.starts_with("instruction-") {
            copy_id.insert_str(0, "instruction-");
        }
        let seq = super::messages::insert(
            &mut *db,
            super::messages::NewMessage {
                id: &copy_id,
                conversation_id: cid,
                turn_id: None,
                role: &row.role,
                content: &row.content,
                tool_calls_json: row.tool_calls_json.as_deref(),
                tool_call_id: row.tool_call_id.as_deref(),
                reasoning_json: row.reasoning_json.as_deref(),
                created_at: &row.created_at,
            },
        )
        .await?;
        super::messages::copy_attachments(db, row.seq, seq, user).await?;
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
pub struct Prior {
    pub id: String,
    pub title: String,
    pub bot_id: String,
    pub created_at: String,
    pub message_count: i64,
    pub message_seq: i64,
    pub version: String,
    pub source_id: Option<String>,
}
pub async fn receipt(
    db: &mut SqliteConnection,
    user: &str,
    request: &str,
) -> Result<Option<Prior>, sqlx::Error> {
    sqlx::query_as("SELECT c.id,c.title,c.bot_id,c.created_at,f.message_count,f.message_seq,f.version,f.source_id
        FROM conversation_forks f JOIN conversations c ON c.id=f.conversation_id AND c.user_id=f.user_id
        WHERE f.user_id=? AND f.request_id=?").bind(user).bind(request).fetch_optional(db).await
}

pub async fn save(
    db: &mut SqliteConnection,
    cid: &str,
    user: &str,
    request: &str,
    preview: &BranchPreview,
) -> Result<(), sqlx::Error> {
    let files: Vec<_> = preview
        .files
        .iter()
        .filter(|f| f.message_seq == preview.message_seq)
        .collect();
    sqlx::query("INSERT INTO conversation_forks(conversation_id,source_id,user_id,request_id,
        version,message_seq,message_count,draft,attachments_json,created_at) VALUES(?,?,?,?,?,?,?,?,?,?)")
      .bind(cid).bind(&preview.conversation_id).bind(user).bind(request)
      .bind(&preview.version).bind(preview.message_seq).bind(preview.message_count)
      .bind(&preview.prompt).bind(sqlx::types::Json(files)).bind(super::now_iso()).execute(db).await?;
    Ok(())
}

pub async fn draft(
    db: &SqlitePool,
    user: &str,
    cid: &str,
) -> Result<Option<BranchDraft>, sqlx::Error> {
    let row=sqlx::query_as::<_,(Option<String>,Option<String>,sqlx::types::Json<Vec<BranchFile>>)>(
        "SELECT (SELECT c.id FROM conversations c WHERE c.id=f.source_id AND c.user_id=f.user_id),
        f.draft,f.attachments_json FROM conversation_forks f WHERE f.conversation_id=? AND f.user_id=?")
        .bind(cid).bind(user).fetch_optional(db).await?;
    Ok(row.map(|(source_id, text, files)| BranchDraft {
        source_id,
        text,
        files: files.0,
    }))
}

pub async fn export(db: &SqlitePool, user: &str) -> Result<Vec<serde_json::Value>, sqlx::Error> {
    let values: Vec<String> = sqlx::query_scalar(
        "SELECT json_object('conversation_id',conversation_id,
        'source_id',source_id,'message_seq',message_seq,'message_count',message_count,
        'draft',draft,'files',json(attachments_json),'created_at',created_at)
        FROM conversation_forks WHERE user_id=? ORDER BY rowid",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    values
        .into_iter()
        .map(|v| serde_json::from_str(&v).map_err(|e| sqlx::Error::Decode(Box::new(e))))
        .collect()
}
