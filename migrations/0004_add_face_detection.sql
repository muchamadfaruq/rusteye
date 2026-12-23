ALTER TABLE cameras ADD COLUMN face_detect_enabled INTEGER NOT NULL DEFAULT 0;
ALTER TABLE cameras ADD COLUMN face_detect_interval_secs INTEGER NOT NULL DEFAULT 3;
ALTER TABLE cameras ADD COLUMN face_detect_cooldown_secs INTEGER NOT NULL DEFAULT 15;
ALTER TABLE cameras ADD COLUMN face_max_events INTEGER NOT NULL DEFAULT 200;

CREATE TABLE IF NOT EXISTS face_events (
    id TEXT PRIMARY KEY NOT NULL,
    camera_id TEXT NOT NULL,
    camera_name TEXT NOT NULL,
    face_count INTEGER NOT NULL DEFAULT 1,
    confidence REAL NOT NULL DEFAULT 0.0,
    crop_filename TEXT NOT NULL,
    frame_filename TEXT NOT NULL,
    detected_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_face_events_camera_time ON face_events(camera_id, detected_at DESC);
CREATE INDEX IF NOT EXISTS idx_face_events_time ON face_events(detected_at DESC);
