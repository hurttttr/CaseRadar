CREATE TABLE IF NOT EXISTS simulations(
 signal INTEGER PRIMARY KEY REFERENCES alerts(id),
 resolved INTEGER NOT NULL, net INTEGER CHECK(net>0), source_at INTEGER, fetched_at INTEGER,
 bid INTEGER, fee_checked INTEGER
);
CREATE TABLE IF NOT EXISTS signal_reviews(
 signal INTEGER PRIMARY KEY REFERENCES alerts(id), checked INTEGER NOT NULL,
 result TEXT NOT NULL, qty INTEGER, total INTEGER, version INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS lot_signals(
 lot INTEGER PRIMARY KEY REFERENCES lots(id), signal INTEGER NOT NULL REFERENCES alerts(id)
);
CREATE TABLE IF NOT EXISTS review_start(id INTEGER PRIMARY KEY CHECK(id=1),at INTEGER NOT NULL);
INSERT OR IGNORE INTO review_start SELECT 1,min(started) FROM poll_runs WHERE manual=0 HAVING count(*)>0;
CREATE TRIGGER IF NOT EXISTS first_observation AFTER INSERT ON poll_runs WHEN NEW.manual=0
BEGIN
 INSERT OR IGNORE INTO review_start VALUES(1,NEW.started);
END;
CREATE TABLE IF NOT EXISTS watch_events(
 item INTEGER NOT NULL REFERENCES items(id),at INTEGER NOT NULL,enabled INTEGER NOT NULL,
 PRIMARY KEY(item,at)
);
CREATE TABLE IF NOT EXISTS coverage_slots(
 item INTEGER NOT NULL,platform TEXT NOT NULL,at INTEGER NOT NULL,
 paired INTEGER NOT NULL,priced INTEGER NOT NULL,hit INTEGER NOT NULL,reason TEXT NOT NULL,
 PRIMARY KEY(item,platform,at)
);
CREATE INDEX IF NOT EXISTS review_time ON alerts(at);
CREATE INDEX IF NOT EXISTS due_prices ON quotes(item_id,fetched_at) WHERE platform='STEAM' AND source='steamdt';
CREATE TABLE IF NOT EXISTS review_cadence(at INTEGER PRIMARY KEY,seconds INTEGER NOT NULL CHECK(seconds>=60));
