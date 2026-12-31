WITH turn_actions(kind, id, turn_id, version, updated_at, expires_at) AS (
    SELECT CASE WHEN tool_name='ask_user' THEN 'question' ELSE 'approval' END,
           id, turn_id, NULL, created_at, expires_at
      FROM actionable_approvals WHERE user_id=?1 AND NOT ?3
    UNION ALL
    SELECT 'signoff', p.turn_id, p.turn_id, p.version, t.finished_at, NULL
      FROM pending_signoffs p JOIN turns t ON t.id=p.turn_id
      WHERE p.reviewer_id=?1 AND ?4
    UNION ALL
    SELECT m.kind, t.id, t.id, NULL, COALESCE(t.finished_at,t.created_at), NULL
      FROM manual_recoveries m JOIN turns t ON t.id=m.turn_id
      WHERE m.user_id=?1 AND NOT ?3 AND (m.kind='resume' OR
        (?5 AND m.turn_id NOT IN (SELECT value FROM json_each(?13))))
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
     WHERE c.user_id=?1 AND NOT ?3 AND q.pause_reason IN ('failed','interrupted','cancelled','attachment','unknown','permission')
       AND EXISTS(SELECT 1 FROM queue_items i WHERE i.conversation_id=c.id AND i.position IS NOT NULL)
    UNION ALL
    SELECT x.kind,x.id,COALESCE('chat:'||g.chat_id,x.team_id),x.item,x.version,x.title,x.updated_at,NULL
      FROM board_decisions x JOIN bot_teams g ON g.id=x.team_id AND g.user_id=x.user_id
     WHERE x.user_id=?1 AND ?6 AND (NOT ?3 OR x.kind='board_review')
    UNION ALL
    SELECT CASE i.state WHEN 'queued' THEN 'project_run' WHEN 'requested' THEN 'project_delivery' ELSE 'project_send' END,
           i.id,p.id,NULL,CAST(i.revision AS TEXT),p.title,i.updated_at,NULL
      FROM projects p JOIN project_items i ON i.project=p.id
      JOIN project_members o ON o.project=p.id AND o.user_id=p.owner AND o.status='active' AND o.role='owner'
      JOIN project_members m ON m.id=i.member AND m.project=p.id AND m.user_id=i.actor
         AND m.status='active' AND m.role IN ('executor','owner')
      JOIN users u ON u.id=m.user_id AND u.disabled_at IS NULL
      JOIN devices d ON d.id=i.device AND d.user_id=m.user_id AND d.revoked_at IS NULL
      JOIN bots b ON b.id=p.bot_id AND b.user_id=p.owner AND b.archived_at IS NULL
     WHERE p.owner=?1 AND NOT ?3 AND ?7
       AND (json_array_length(?8)=0 OR i.actor IN (SELECT value FROM json_each(?8)))
       AND ((i.kind='instruction' AND i.state='queued'
            AND NOT EXISTS(SELECT 1 FROM project_items x WHERE x.project=p.id AND x.state='running'))
         OR (i.kind='delivery' AND ?9 AND (i.state='requested'
            OR (i.state='confirmed' AND i.approval=o.id AND i.approval_device=?2))))
    UNION ALL
    SELECT CASE x.state WHEN 'review' THEN 'share_review' WHEN 'changes' THEN 'share_changes' ELSE 'share_take' END,
           x.id,p.id,NULL,CAST(x.revision AS TEXT),p.title,x.updated_at,NULL
      FROM project_exchanges x JOIN projects p ON p.id=x.project
      JOIN project_members s ON s.id=x.sender AND s.project=p.id AND s.status='active'
      JOIN project_members r ON r.id=x.recipient AND r.project=p.id AND r.status='active'
      JOIN users sender ON sender.id=s.user_id AND sender.disabled_at IS NULL
      JOIN users receiver ON receiver.id=r.user_id AND receiver.disabled_at IS NULL
      JOIN users o ON o.id=p.owner AND o.disabled_at IS NULL
      WHERE ?7 AND NOT ?3 AND s.role<>'observer' AND r.role<>'observer'
        AND ((r.user_id=?1 AND x.state IN ('review','offered')) OR (s.user_id=?1 AND x.state='changes'))
        AND (json_array_length(?8)=0 OR (s.user_id IN (SELECT value FROM json_each(?8))
          AND r.user_id IN (SELECT value FROM json_each(?8)) AND p.owner IN (SELECT value FROM json_each(?8))))
    UNION ALL
    SELECT (CASE WHEN json_extract(w.body,'$.chat') IS NULL THEN 'report_' ELSE 'document_' END)
           || CASE json_extract(w.body,'$.state') WHEN 'uncertain' THEN 'receipt' ELSE 'send' END,
           w.id,w.id,NULL,CAST(json_extract(w.body,'$.revision') AS TEXT),
           json_extract(w.body,'$.repo'),w.updated_at,NULL
      FROM weekly_records w WHERE w.user_id=?1 AND w.kind='draft' AND NOT ?3
       AND json_extract(w.body,'$.trial')=0
       AND (?14 OR json_extract(w.body,'$.digest') IS NULL)
       AND (json_extract(w.body,'$.state')='uncertain'
           OR ((CASE WHEN json_extract(w.body,'$.chat') IS NULL THEN ?10 ELSE ?14 AND ?15 END)
               AND json_extract(w.body,'$.state')='confirmed' AND json_extract(w.body,'$.confirmed_by')=?2))
)
SELECT d.*, count(*) OVER () AS total,
    CASE WHEN d.kind IN ('approval','question') THEN (
        SELECT a.tool_name FROM approvals a WHERE a.id=d.id AND a.turn_id=d.item
    ) END AS tool
FROM decisions d
ORDER BY updated_at DESC,kind='question' DESC,kind,container,id,item LIMIT ?11 OFFSET ?12
