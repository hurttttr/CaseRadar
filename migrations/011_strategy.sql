-- Strategy depth cache and in-app alert read markers.
CREATE TABLE IF NOT EXISTS market_depth(
  item INTEGER NOT NULL REFERENCES items(id),
  platform TEXT NOT NULL,
  at INTEGER NOT NULL,
  sell_count INTEGER,
  bid_count INTEGER,
  PRIMARY KEY(item, platform)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS alert_reads(
  alert INTEGER PRIMARY KEY REFERENCES alerts(id) ON DELETE CASCADE,
  at INTEGER NOT NULL
);
