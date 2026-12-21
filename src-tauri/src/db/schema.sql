-- Generated from migrations by npm run db:generate. Do not edit by hand.

CREATE TABLE meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE bookmark_groups (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  position INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE INDEX bookmark_groups_by_position ON bookmark_groups(position);

CREATE TABLE default_apps (
  type_key TEXT PRIMARY KEY,
  app_id TEXT NOT NULL,
  app_name TEXT NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE tags (
  path TEXT PRIMARY KEY,
  color TEXT NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE recents (
  path TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  visited_at INTEGER NOT NULL
);

CREATE INDEX recents_by_visit ON recents(visited_at);

CREATE TABLE secret_cleanup (
  secret_ref TEXT PRIMARY KEY,
  queued_at INTEGER NOT NULL
);

CREATE TABLE "journal" (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL CHECK (kind IN ('job', 'log')),
  operation TEXT NOT NULL,
  label TEXT NOT NULL,
  detail TEXT NOT NULL DEFAULT '',
  path TEXT,
  status TEXT NOT NULL CHECK (
    status IN (
      'queued', 'running', 'pausing', 'paused', 'cancelling',
      'completed', 'failed', 'cancelled', 'interrupted'
    )
  ),
  request TEXT,
  as_root INTEGER NOT NULL DEFAULT 0,
  cursor TEXT,
  progress TEXT NOT NULL DEFAULT 'null',
  error TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  finished_at INTEGER,
  dismissed_at INTEGER
);

CREATE INDEX journal_by_status ON journal(status, updated_at DESC);

CREATE INDEX journal_by_finish ON journal(finished_at DESC, updated_at DESC);

CREATE TABLE journal_items (
  job_id TEXT NOT NULL REFERENCES journal(id) ON DELETE CASCADE,
  position INTEGER NOT NULL,
  source TEXT NOT NULL,
  target TEXT,
  options TEXT,
  phase TEXT NOT NULL DEFAULT 'pending' CHECK (
    phase IN ('pending', 'placing', 'done', 'failed', 'skipped')
  ),
  stage_ino INTEGER,
  snapshot TEXT,
  error TEXT,
  PRIMARY KEY (job_id, position)
) WITHOUT ROWID;

CREATE TABLE bookmarks (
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

CREATE INDEX bookmarks_by_position ON bookmarks(position);

CREATE INDEX bookmarks_by_group ON bookmarks(group_id, position);
