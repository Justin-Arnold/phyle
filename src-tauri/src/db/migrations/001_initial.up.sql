CREATE TABLE IF NOT EXISTS meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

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

CREATE TABLE IF NOT EXISTS bookmark_groups (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  position INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS bookmarks_by_position ON bookmarks(position);
CREATE INDEX IF NOT EXISTS bookmarks_by_group ON bookmarks(group_id, position);
CREATE INDEX IF NOT EXISTS bookmark_groups_by_position ON bookmark_groups(position);

CREATE TABLE IF NOT EXISTS default_apps (
  type_key TEXT PRIMARY KEY,
  app_id TEXT NOT NULL,
  app_name TEXT NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS tags (
  path TEXT PRIMARY KEY,
  color TEXT NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS recents (
  path TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  visited_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS recents_by_visit ON recents(visited_at);

CREATE TABLE IF NOT EXISTS journal (
  id TEXT PRIMARY KEY,
  operation TEXT NOT NULL,
  label TEXT NOT NULL,
  detail TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL CHECK (
    status IN (
      'queued', 'pending', 'running', 'pausing', 'paused', 'cancelling',
      'completed', 'failed', 'cancelled', 'interrupted'
    )
  ),
  payload TEXT NOT NULL DEFAULT 'null',
  progress TEXT NOT NULL DEFAULT 'null',
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  finished_at INTEGER
);

CREATE INDEX IF NOT EXISTS journal_by_status ON journal(status, updated_at DESC);
CREATE INDEX IF NOT EXISTS journal_by_finish ON journal(finished_at DESC, updated_at DESC);

CREATE TABLE IF NOT EXISTS secret_cleanup (
  secret_ref TEXT PRIMARY KEY,
  queued_at INTEGER NOT NULL
);
