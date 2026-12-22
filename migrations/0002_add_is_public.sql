ALTER TABLE cameras ADD COLUMN is_public INTEGER NOT NULL DEFAULT 0;

CREATE INDEX IF NOT EXISTS idx_cameras_public ON cameras(is_public, enabled);
