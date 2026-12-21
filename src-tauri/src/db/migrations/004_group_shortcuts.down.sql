ALTER TABLE bookmarks RENAME TO old_bookmarks;
CREATE TABLE IF NOT EXISTS bookmarks (
  id TEXT PRIMARY KEY,
  group_id TEXT NOT NULL DEFAULT 'favorites',
  name TEXT NOT NULL,
  path TEXT NOT NULL UNIQUE,
  icon TEXT NOT NULL DEFAULT 'folder',
  color TEXT,
  position INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
ALTER TABLE bookmarks ADD COLUMN is_file INTEGER NOT NULL DEFAULT 0 CHECK (is_file IN (0, 1));

INSERT INTO bookmarks SELECT * FROM old_bookmarks
WHERE id IN (
  SELECT id FROM (
    SELECT b.id, row_number() OVER (
      PARTITION BY b.path
      ORDER BY (b.group_id = 'favorites') DESC, g.position,
               g.name COLLATE NOCASE, b.group_id, b.id
    ) AS choice
    FROM old_bookmarks b LEFT JOIN bookmark_groups g ON g.id = b.group_id
  ) WHERE choice = 1
);
DROP TABLE old_bookmarks;
CREATE INDEX IF NOT EXISTS bookmarks_by_position ON bookmarks(position);
CREATE INDEX IF NOT EXISTS bookmarks_by_group ON bookmarks(group_id, position);
