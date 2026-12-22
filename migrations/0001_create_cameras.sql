CREATE TABLE IF NOT EXISTS cameras (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    group_name TEXT NOT NULL DEFAULT 'Umum',
    brand TEXT NOT NULL DEFAULT 'generic',
    main_stream_url TEXT NOT NULL,
    sub_stream_url TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_cameras_group_name ON cameras(group_name);
CREATE INDEX IF NOT EXISTS idx_cameras_enabled ON cameras(enabled);
