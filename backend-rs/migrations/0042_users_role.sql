ALTER TABLE users ADD COLUMN role TEXT NOT NULL DEFAULT 'user';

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
