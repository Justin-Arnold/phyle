ALTER TABLE bookmarks RENAME TO old_bookmarks;
CREATE TABLE IF NOT EXISTS bookmarks (
  id TEXT PRIMARY KEY,
  group_id TEXT NOT NULL DEFAULT 'favorites',
  name TEXT NOT NULL,
  path TEXT NOT NULL,
  icon TEXT NOT NULL DEFAULT 'folder',
  color TEXT,
  position INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  is_file INTEGER NOT NULL DEFAULT 0 CHECK (is_file IN (0, 1)),
  UNIQUE (group_id, path)
);

INSERT INTO bookmarks SELECT * FROM old_bookmarks;
DROP TABLE old_bookmarks;
CREATE INDEX IF NOT EXISTS bookmarks_by_position ON bookmarks(position);
CREATE INDEX IF NOT EXISTS bookmarks_by_group ON bookmarks(group_id, position);
