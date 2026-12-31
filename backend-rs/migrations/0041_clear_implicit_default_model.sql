UPDATE settings
SET value = ''
WHERE (
        key = 'model_provider'
        AND value = 'mock'
        AND EXISTS (
            SELECT 1 FROM settings
            WHERE key = 'model' AND value = 'mock-1'
        )
    )
    OR (
        key = 'model'
        AND value = 'mock-1'
        AND EXISTS (
            SELECT 1 FROM settings
            WHERE key = 'model_provider' AND value = 'mock'
        )
    );
