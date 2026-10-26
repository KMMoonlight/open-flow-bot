-- Instance-wide configuration and provider credentials are admin-only.
-- Existing installations promote the oldest user (the original owner) so the
-- console keeps working; additional users stay regular users until an operator
-- promotes them with `admin user role`.
ALTER TABLE users ADD COLUMN role TEXT NOT NULL DEFAULT 'user';

-- Promote the original owner: the account that paired a device first. Older
-- databases also contain the migration-seeded `default` user, which may never
-- have been used, so prefer an account with a device before falling back to the
-- oldest account.
UPDATE users
SET role = 'admin'
WHERE id = COALESCE(
    (
        SELECT u.id
        FROM users u
        JOIN devices d ON d.user_id = u.id
        GROUP BY u.id
        ORDER BY MIN(d.created_at) ASC, MIN(u.created_at) ASC
        LIMIT 1
    ),
    (
        SELECT id
        FROM users
        ORDER BY created_at ASC, id ASC
        LIMIT 1
    )
);
