-- Keep webhook subscriptions; clear registrations for retired native clients.
UPDATE devices
SET push_token = NULL, push_provider = NULL
WHERE push_provider IS NULL OR lower(push_provider) != 'webhook';
