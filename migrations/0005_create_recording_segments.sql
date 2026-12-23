CREATE TABLE IF NOT EXISTS recording_segments (
    id TEXT PRIMARY KEY,
    camera_id TEXT NOT NULL,
    filename TEXT NOT NULL,
    start_time TEXT NOT NULL,
    end_time TEXT NOT NULL,
    duration_secs REAL NOT NULL DEFAULT 0,
    size_bytes INTEGER NOT NULL,
    is_pinned INTEGER NOT NULL DEFAULT 0,
    thumbnail_path TEXT,
    created_at TEXT NOT NULL,
    UNIQUE(camera_id, filename)
);

CREATE INDEX IF NOT EXISTS idx_recording_segments_cam_start
    ON recording_segments(camera_id, start_time DESC);
