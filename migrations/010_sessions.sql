CREATE TABLE IF NOT EXISTS sessions(
  id_hash TEXT PRIMARY KEY,
  csrf TEXT NOT NULL,
  expires INTEGER NOT NULL,
  created INTEGER NOT NULL,
  steam_id TEXT
);
CREATE INDEX IF NOT EXISTS sessions_expires ON sessions(expires);
