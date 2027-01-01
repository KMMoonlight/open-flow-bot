UPDATE bots AS b
SET name = '默认助手'
WHERE b.name = 'Default'
  AND NOT EXISTS (
      SELECT 1 FROM bots AS earlier
      WHERE earlier.user_id = b.user_id
        AND earlier.created_at < b.created_at
        AND (earlier.archived_at IS NULL OR earlier.archived_at > b.created_at)
  )
  AND b.id NOT IN (
      SELECT target FROM audit_log
      WHERE target IS NOT NULL AND (
          action = 'bot.created'
          OR (action = 'bot.updated' AND
              CASE WHEN json_valid(detail_json) THEN json_extract(detail_json, '$.name') END IS NOT 'Default')
      )
  );
