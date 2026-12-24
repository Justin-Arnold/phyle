CREATE TABLE journal_v2 (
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

INSERT INTO journal_v2 (
  id, kind, operation, label, detail, path, status, progress,
  created_at, updated_at, finished_at
)
SELECT
  id,
  CASE WHEN json_extract(payload, '$.kind') = 'log' THEN 'log' ELSE 'job' END,
  operation,
  label,
  detail,
  CASE WHEN json_type(payload, '$.path') = 'text' THEN json_extract(payload, '$.path') END,
  CASE status WHEN 'pending' THEN 'interrupted' ELSE status END,
  progress,
  created_at,
  updated_at,
  CASE status WHEN 'pending' THEN MAX(created_at, updated_at) ELSE finished_at END
FROM journal
WHERE json_valid(payload);

DROP TABLE journal;
ALTER TABLE journal_v2 RENAME TO journal;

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
