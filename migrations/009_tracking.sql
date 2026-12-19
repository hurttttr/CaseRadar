-- Run once in a transaction with FK enforcement temporarily disabled.
CREATE TABLE items_v9(
 id INTEGER PRIMARY KEY,
 market_hash_name TEXT NOT NULL UNIQUE,
 category TEXT NOT NULL CHECK(category IN ('case','capsule','package','terminal','skin'))
);
INSERT INTO items_v9 SELECT id,market_hash_name,category FROM items;
DROP TABLE items;
ALTER TABLE items_v9 RENAME TO items;

-- CSV-only items stay local until explicitly enrolled.
CREATE TABLE tracking(
 item INTEGER PRIMARY KEY REFERENCES items(id),
 mode TEXT NOT NULL CHECK(mode IN ('fast','daily')),
 adaptive INTEGER NOT NULL DEFAULT 0,
 added INTEGER NOT NULL DEFAULT 0,
 due INTEGER NOT NULL DEFAULT 0,
 bid_at INTEGER NOT NULL DEFAULT 0,
 last_run INTEGER REFERENCES poll_runs(id) ON DELETE SET NULL
);
CREATE TABLE tracking_events(
 item INTEGER NOT NULL REFERENCES items(id),
 at INTEGER NOT NULL, mode TEXT NOT NULL,
 PRIMARY KEY(item,at)
) WITHOUT ROWID;
CREATE TABLE poll_members(
 run INTEGER NOT NULL REFERENCES poll_runs(id) ON DELETE CASCADE,
 item INTEGER NOT NULL REFERENCES items(id),
 PRIMARY KEY(run,item)
) WITHOUT ROWID;
CREATE TABLE market_days(
 item INTEGER NOT NULL REFERENCES items(id),
 day INTEGER NOT NULL, at INTEGER NOT NULL,
 sold INTEGER, median_usd INTEGER,
 PRIMARY KEY(item,day)
) WITHOUT ROWID;
INSERT INTO market_days SELECT item,(at+28800)/86400,at,sold,NULL FROM market_volume;
