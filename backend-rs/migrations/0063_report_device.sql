CREATE TRIGGER report_revoke_device AFTER UPDATE OF revoked_at,token_hash ON devices
WHEN (OLD.revoked_at IS NULL AND NEW.revoked_at IS NOT NULL) OR NEW.token_hash<>OLD.token_hash
BEGIN
    UPDATE weekly_records SET
        body=json_set(body, '$.state','draft', '$.revision',json_extract(body,'$.revision')+1,
            '$.approved_version',NULL, '$.confirmed_by',NULL, '$.confirmed_at',NULL,
            '$.delivery_key',NULL, '$.detail','设备授权已更新，请重新确认'),
        updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
    WHERE user_id=OLD.user_id AND kind='draft' AND json_extract(body,'$.state')='confirmed'
        AND json_extract(body,'$.confirmed_by')=OLD.id;
END;

UPDATE weekly_records SET
    body=json_set(body, '$.state','draft', '$.revision',json_extract(body,'$.revision')+1,
        '$.approved_version',NULL, '$.confirmed_by',NULL, '$.confirmed_at',NULL,
        '$.delivery_key',NULL, '$.detail','请确认本版周报和接收群'),
    updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
WHERE kind='draft' AND json_extract(body,'$.state')='confirmed';
