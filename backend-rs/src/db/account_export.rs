use serde_json::{Value, json};
use sqlx::{SqlitePool, types::Json};

type LegacyMemory = (String, String, String, String, String);
type MemoryWithMetadata = (String, String, String, String, String, Json<Value>);
pub struct AccountExport {
    pub memories: Vec<LegacyMemory>,
    pub activity: Value,
}

pub async fn for_user(pool: &SqlitePool, user: &str) -> sqlx::Result<AccountExport> {
    let mut tx = pool.begin().await?;
    let rows: Vec<MemoryWithMetadata> = sqlx::query_as(
        "SELECT m.bot_id,m.content,m.source,m.created_at,m.updated_at,
            json_object('id',m.id,'revision',m.revision,'pending',json(CASE WHEN m.pending THEN 'true' ELSE 'false' END),
                'confirmed_at',m.confirmed_at,'valid_from',m.valid_from,'expires_at',m.expires_at,
                'last_used_at',m.last_used_at,'source_conversation_id',m.source_conversation_id,
                'grants',(SELECT json_group_array(json_object('bot_id',g.bot_id,'team_id',nullif(g.team_id,'')))
                    FROM memory_grants g JOIN bots b ON b.id=g.bot_id AND b.user_id=m.user_id
                    WHERE g.memory_id=m.id AND (g.team_id='' OR EXISTS(
                        SELECT 1 FROM bot_teams t WHERE t.id=g.team_id AND t.user_id=m.user_id))),
                'changes',(SELECT json_group_array(json_object('revision',h.revision,'source',h.source,
                    'conversation_id',h.conversation_id,'changed_at',h.changed_at) ORDER BY h.revision)
                    FROM memory_changes h WHERE h.memory_id=m.id))
         FROM memories m WHERE m.user_id=? ORDER BY m.created_at,m.id",
    )
    .bind(user)
    .fetch_all(&mut *tx)
    .await?;
    let (memories, metadata): (Vec<_>, Vec<_>) = rows
        .into_iter()
        .map(|(bot, text, source, created, updated, Json(meta))| {
            ((bot, text, source, created, updated), meta)
        })
        .unzip();
    let mut activity = json!({"memory_metadata": metadata});
    for &(name, query) in SECTIONS {
        let rows: Vec<Json<Value>> = sqlx::query_scalar(query)
            .bind(user)
            .fetch_all(&mut *tx)
            .await?;
        activity[name] = Value::Array(rows.into_iter().map(|row| row.0).collect());
    }
    tx.commit().await?;
    Ok(AccountExport { memories, activity })
}

const SECTIONS: &[(&str, &str)] = &[
    ("memory_controls",
     "SELECT json_object('revision',revision,'inject',json(CASE WHEN inject THEN 'true' ELSE 'false' END))
      FROM memory_controls WHERE user_id=?"),
    ("skill_versions",
     "SELECT json_object('id',s.id,'bot_id',s.bot_id,'pinned',s.pinned,
          'enabled',json(CASE WHEN s.enabled THEN 'true' ELSE 'false' END),
          'version',r.version,'title',json_extract(r.document,'$.title'),
          'tools',json_extract(r.document,'$.tools'),'digest',json_extract(r.document,'$.digest'),
          'tested_at',r.tested_at,'changed_at',s.changed_at)
      FROM skill_installations s JOIN skill_releases r ON r.skill_id=s.id
      WHERE s.user_id=? ORDER BY s.id,r.version"),
    ("skill_runs",
     "SELECT json_object('skill_id',s.id,'version',r.version,'turn_id',r.turn_id,
         'name',r.name,'digest',r.digest,'used_at',r.used_at)
      FROM skill_runs r JOIN skill_installations s ON s.id=r.skill_id
      WHERE s.user_id=? ORDER BY r.used_at,r.id"),
    ("worktrees",
     "SELECT json_object('conversation_id',conversation_id,'source_turn',source_turn,
         'branch',branch,'base',base,'created_at',created_at)
      FROM dev_worktrees WHERE user_id=? ORDER BY created_at,id"),
    ("dev_sessions",
     "SELECT json_object('turn_id',turn_id,'kind',kind,'revision',revision,'status',status,
         'exit_code',exit_code,'created_at',created_at,'expires_at',expires_at)
      FROM dev_sessions WHERE user_id=? ORDER BY created_at,id"),
    ("browser_logins",
     "SELECT json_object('conversation_id',conversation_id,'expires_at',expires_at)
      FROM browser_logins WHERE user_id=? ORDER BY conversation_id"),
    ("web_subscriptions",
     "SELECT json_object('device_id',device_id,'quiet_from',quiet_from,'quiet_to',quiet_to,
         'timezone',timezone,'last_status',last_status,'last_attempt',last_attempt)
      FROM web_subscriptions WHERE user_id=? ORDER BY device_id"),
    ("model_usage",
     "SELECT json_object('day',day,'settled_micros',SUM(CASE WHEN settled THEN amount_micros ELSE 0 END),
          'reserved_micros',SUM(CASE WHEN settled THEN 0 ELSE amount_micros END))
      FROM model_charges WHERE user_id=? GROUP BY day ORDER BY day"),
];
