WITH turn_actions(kind, id, turn_id, version, updated_at, expires_at) AS (
    SELECT CASE WHEN tool_name='ask_user' THEN 'question' ELSE 'approval' END,
           id, turn_id, NULL, created_at, expires_at
      FROM actionable_approvals WHERE user_id=?1 AND NOT ?2
    UNION ALL
    SELECT 'signoff', p.turn_id, p.turn_id, p.version, t.finished_at, NULL
      FROM pending_signoffs p JOIN turns t ON t.id=p.turn_id
      WHERE p.reviewer_id=?1 AND ?3
    UNION ALL
    SELECT m.kind, t.id, t.id, NULL, COALESCE(t.finished_at,t.created_at), NULL
      FROM manual_recoveries m JOIN turns t ON t.id=m.turn_id
      WHERE m.user_id=?1 AND NOT ?2 AND m.kind='resume'
),
decisions(kind,id,container,item,version,title,updated_at,expires_at) AS (
    SELECT a.kind, a.id, t.conversation_id, a.turn_id, a.version,
           CASE WHEN t.origin='interactive' THEN
               (SELECT substr(m.content,1,512) FROM messages m
                WHERE m.turn_id=t.id AND m.conversation_id=t.conversation_id
                  AND m.role='user' AND m.id NOT LIKE 'instruction-%' ORDER BY m.seq LIMIT 1)
           END, COALESCE(a.updated_at,t.created_at), a.expires_at
      FROM turn_actions a JOIN turns t ON t.id=a.turn_id AND t.user_id=?1
    UNION ALL
    SELECT 'queue', c.id,c.id,q.pause_reason,CAST(q.revision AS TEXT),c.title,q.updated_at,NULL
      FROM conversation_queues q JOIN conversations c ON c.id=q.conversation_id
     WHERE c.user_id=?1 AND NOT ?2 AND q.pause_reason IN ('failed','interrupted','cancelled','attachment','unknown','permission')
       AND EXISTS(SELECT 1 FROM queue_items i WHERE i.conversation_id=c.id AND i.position IS NOT NULL)
)
SELECT d.*, count(*) OVER () AS total,
    CASE WHEN d.kind IN ('approval','question') THEN (
        SELECT a.tool_name FROM approvals a WHERE a.id=d.id AND a.turn_id=d.item
    ) END AS tool
FROM decisions d
ORDER BY updated_at DESC,kind='question' DESC,kind,container,id,item LIMIT ?4 OFFSET ?5
