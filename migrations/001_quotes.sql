PRAGMA journal_mode=WAL;
PRAGMA foreign_keys=ON;
PRAGMA cache_size=-4096;
PRAGMA mmap_size=0;
PRAGMA temp_store=FILE;
CREATE TABLE IF NOT EXISTS items(
 id INTEGER PRIMARY KEY,
 market_hash_name TEXT NOT NULL UNIQUE,
 category TEXT NOT NULL CHECK(category IN ('case','capsule'))
);
CREATE TABLE IF NOT EXISTS quotes(
 item_id INTEGER NOT NULL REFERENCES items(id),
 platform TEXT NOT NULL CHECK(platform IN ('STEAM','BUFF','UU')),
 source TEXT NOT NULL,
 source_at INTEGER NOT NULL,
 fetched_at INTEGER NOT NULL,
 currency TEXT NOT NULL CHECK(currency='CNY'),
 ask_fen INTEGER CHECK(ask_fen>0),
 bid_fen INTEGER CHECK(bid_fen>0),
 buy_fee_fen INTEGER CHECK(buy_fee_fen>=0),
 net_bid_fen INTEGER CHECK(net_bid_fen>0 AND net_bid_fen<=bid_fen),
 PRIMARY KEY(item_id,platform,source,source_at)
);
CREATE INDEX IF NOT EXISTS quotes_history ON quotes(item_id,source_at);
