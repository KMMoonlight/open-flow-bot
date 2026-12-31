WITH RECURSIVE
chats AS NOT MATERIALIZED (
  SELECT c.id,c.title,c.updated_at,b.name,c.bot_id
  FROM conversations c JOIN bots b ON b.user_id=c.user_id AND b.id=c.bot_id
  WHERE c.user_id=?1 AND c.archived_at IS NULL
),
replies AS NOT MATERIALIZED (
  SELECT m.id,m.seq,m.turn_id,m.conversation_id,
         CASE WHEN m.role='user' THEN substr(m.content,1,min(
             coalesce(nullif(instr(m.content,char(10)||char(10)||'Attached files:'||char(10)||'- '),0)-1,length(m.content)),
             coalesce(nullif(instr(m.content,char(10)||char(10)||'<context-references nonce="'),0)-1,length(m.content))
         )) ELSE m.content END AS content,m.created_at,m.role,
         c.title,c.name,t.status
  FROM messages m JOIN chats c ON c.id=m.conversation_id
  JOIN turns t ON t.id=m.turn_id AND t.user_id=?1 AND t.conversation_id=c.id
  WHERE m.draft_content IS NULL AND m.role IN ('user','assistant')
    AND (m.role='user' OR coalesce(m.tool_calls_json,'[]') IN ('[]','null',''))
),
hits(ref,kind,title,body,source,created_at,conversation,turn,seq,project,bot,file) AS (
  SELECT 'chat:'||id,'chat',title,'',name,updated_at,id,NULL,NULL,NULL,NULL,NULL
    FROM chats WHERE ?4 IN ('','chat','saved')
  UNION ALL
  SELECT 'bot:'||id,'bot',CASE WHEN name='Default' THEN '默认助手' ELSE name END,description,'助手',updated_at,NULL,NULL,NULL,NULL,id,NULL
    FROM bots WHERE user_id=?1 AND archived_at IS NULL AND ?4 IN ('','bot','saved')
  UNION ALL
  SELECT 'msg:'||m.id,CASE m.role WHEN 'user' THEN 'task' ELSE 'result' END,m.title,m.content,
         m.name,m.created_at,m.conversation_id,m.turn_id,m.seq,NULL,NULL,NULL
    FROM replies m WHERE m.content<>'' AND
    ((m.role='user' AND ?4 IN ('','task','saved')) OR
     (m.role='assistant' AND ?4 IN ('','result','saved') AND m.status IN ('completed','failed','cancelled')))
  UNION ALL
  SELECT 'out:'||rp.turn_id||':'||rp.path,'result',rp.path,c.title,c.name,
         r.finished_at,t.conversation_id,t.id,NULL,NULL,NULL,NULL
    FROM review_paths rp JOIN turn_reviews r ON r.turn_id=rp.turn_id
    JOIN turns t ON t.id=rp.turn_id AND t.user_id=?1 JOIN chats c ON c.id=t.conversation_id
    WHERE ?7 AND ?4 IN ('','result','saved') AND rp.chat_output=1 AND r.finished_at IS NOT NULL
    AND t.status IN ('completed','failed','cancelled')
    AND EXISTS(SELECT 1 FROM json_each(CASE WHEN json_valid(r.finish_json) THEN r.finish_json END,'$.changes') ch
       WHERE ch.type='object' AND json_extract(ch.value,'$.kind') IN ('added','modified')
         AND json_extract(ch.value,'$.path')=rp.path)
  UNION ALL
  SELECT 'in:'||f.id,'file',f.name,'','我的资料',f.created_at,
     (SELECT m.conversation_id FROM message_attachments a JOIN replies m ON m.seq=a.message_seq
       WHERE a.file_id=f.id AND m.role='user' ORDER BY m.seq DESC LIMIT 1),NULL,NULL,NULL,NULL,f.id
    FROM files f WHERE f.user_id=?1 AND ?4 IN ('','file','saved')
    AND (NOT EXISTS(SELECT 1 FROM message_attachments a WHERE a.file_id=f.id)
      OR EXISTS(SELECT 1 FROM message_attachments a JOIN replies m ON m.seq=a.message_seq
        WHERE a.file_id=f.id AND m.role='user'))
  UNION ALL
  SELECT 'att:'||m.id||':'||f.id,'result',f.name,m.title,m.name,m.created_at,m.conversation_id,m.turn_id,m.seq,NULL,NULL,f.id
    FROM files f JOIN message_attachments a ON a.file_id=f.id JOIN replies m ON m.seq=a.message_seq
    WHERE f.user_id=?1 AND m.role='assistant' AND ?4 IN ('','result','saved')
  UNION ALL
  SELECT 'proj:'||i.id,'project',i.title,i.text,p.title,i.updated_at,NULL,NULL,i.seq,p.id,NULL,NULL
    FROM project_items i JOIN projects p ON p.id=i.project
    JOIN users o ON o.id=p.owner AND o.disabled_at IS NULL
    JOIN project_members pm ON pm.user_id=?1 AND pm.project=p.id AND pm.status='active'
    JOIN json_each(?6) grant ON grant.value=pm.id
    WHERE ?4 IN ('','project','saved','result') AND i.kind IN ('message','result','excerpt','file','instruction')
      AND i.state IN ('published','completed') AND (?4<>'result' OR i.kind IN ('result','excerpt','file'))
),
matched AS (
  SELECT h.*,s.created_at AS saved,
      instr(lower(h.title),lower(?2)) pos, instr(lower(h.body),lower(?2)) bodypos
    FROM hits h LEFT JOIN saved_results s ON s.user_id=?1 AND s.ref=h.ref
    WHERE (?3='' OR h.project=?3) AND (?5='' OR h.created_at>=?5)
      AND ((?4<>'saved' AND NOT ?11) OR s.ref IS NOT NULL) AND (?8='' OR h.ref=?8)
),
page AS MATERIALIZED (
  SELECT * FROM matched WHERE pos>0 OR bodypos>0
  ORDER BY CASE WHEN ?2='' THEN 0 WHEN lower(title)=lower(?2) THEN 4
      WHEN pos=1 THEN 3 WHEN pos>0 THEN 2 ELSE 1 END DESC,
      saved DESC,created_at DESC,ref LIMIT ?9 OFFSET ?10
),
versions(ref,turn,conversation,depth) AS (
  SELECT ref,turn,conversation,0 FROM page WHERE ?7 AND turn IS NOT NULL AND kind='result'
  UNION ALL
  SELECT v.ref,t.id,t.conversation_id,v.depth+1
    FROM versions v JOIN turn_reviews r ON r.turn_id=v.turn AND r.decision='changes_requested'
    JOIN turns t ON t.id=r.revision_id AND t.user_id=?1 AND t.status='completed'
    JOIN chats c ON c.id=t.conversation_id WHERE v.depth<32
)
SELECT p.ref,p.kind,substr(p.title,1,256) title,substr(p.source,1,120) source,p.created_at,
  CASE WHEN bodypos>46 THEN '…' ELSE '' END||substr(body,max(1,bodypos-45),145) snippet,
  p.turn,p.conversation,p.seq,p.project,p.bot,p.file,saved IS NOT NULL AS pinned,
  (SELECT conversation FROM versions v WHERE v.ref=p.ref AND depth>0 ORDER BY depth DESC LIMIT 1) latest_chat,
  (SELECT turn FROM versions v WHERE v.ref=p.ref AND depth>0 ORDER BY depth DESC LIMIT 1) latest_turn
FROM page p
