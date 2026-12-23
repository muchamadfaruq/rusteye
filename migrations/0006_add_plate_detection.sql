ALTER TABLE cameras ADD COLUMN plate_detect_enabled INTEGER NOT NULL DEFAULT 0;
ALTER TABLE cameras ADD COLUMN plate_detect_interval_secs INTEGER NOT NULL DEFAULT 3;
ALTER TABLE cameras ADD COLUMN plate_detect_cooldown_secs INTEGER NOT NULL DEFAULT 20;
ALTER TABLE cameras ADD COLUMN plate_max_events INTEGER NOT NULL DEFAULT 200;

CREATE TABLE IF NOT EXISTS plate_events (
    id TEXT PRIMARY KEY,
    camera_id TEXT NOT NULL,
    camera_name TEXT NOT NULL,
    plate_number TEXT NOT NULL,
    confidence REAL NOT NULL,
    crop_filename TEXT NOT NULL,
    frame_filename TEXT NOT NULL,
    detected_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_plate_events_detected_at
    ON plate_events(detected_at DESC);

CREATE INDEX IF NOT EXISTS idx_plate_events_cam_detected
    ON plate_events(camera_id, detected_at DESC);

CREATE INDEX IF NOT EXISTS idx_plate_events_number
    ON plate_events(plate_number);
