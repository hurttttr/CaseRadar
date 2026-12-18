-- Independent manual observations. Preserve the compared fields beyond poll retention.
CREATE TABLE IF NOT EXISTS price_checks(
 id INTEGER PRIMARY KEY,
 item INTEGER NOT NULL REFERENCES items(id),
 platform TEXT NOT NULL CHECK(platform IN ('BUFF','UU')),
 checked INTEGER NOT NULL,
 buy_at INTEGER NOT NULL, steam_at INTEGER NOT NULL,
 run INTEGER NOT NULL, sampled INTEGER NOT NULL,
 buy_match INTEGER NOT NULL,steam_match INTEGER NOT NULL,
 snapshot TEXT NOT NULL,
 UNIQUE(item,platform,buy_at,steam_at)
);
CREATE INDEX IF NOT EXISTS checks_recent ON price_checks(checked);
