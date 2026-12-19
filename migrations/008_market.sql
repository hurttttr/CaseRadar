-- Prices are integer CNY fen after conversion. Original Steam bids are minor units.
CREATE TABLE IF NOT EXISTS market_samples(
 item INTEGER NOT NULL REFERENCES items(id), at INTEGER NOT NULL,
 steam_at INTEGER NOT NULL, run INTEGER NOT NULL,
 currency TEXT NOT NULL, original INTEGER, fx_micros INTEGER,
 bid INTEGER, net INTEGER, buff INTEGER, uu INTEGER, c5 INTEGER,
 platform TEXT, cost INTEGER, ratio TEXT, expires INTEGER,
 PRIMARY KEY(item,at)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS market_time ON market_samples(at);
CREATE TABLE IF NOT EXISTS market_volume(
 item INTEGER PRIMARY KEY REFERENCES items(id), at INTEGER NOT NULL, sold INTEGER NOT NULL
);
