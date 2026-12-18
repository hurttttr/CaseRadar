CREATE TABLE IF NOT EXISTS channels(
 id TEXT PRIMARY KEY, fp TEXT NOT NULL,kind TEXT NOT NULL, mask TEXT NOT NULL, shared INTEGER NOT NULL,
 allowed INTEGER NOT NULL, verified INTEGER DEFAULT 0,active INTEGER DEFAULT 0, state TEXT DEFAULT '待测试',
 tested INTEGER DEFAULT 0,last_ok INTEGER DEFAULT 0,events TEXT DEFAULT '[]',priority INTEGER DEFAULT 50,
 quiet_start INTEGER DEFAULT 23,quiet_end INTEGER DEFAULT 8
);
CREATE TABLE IF NOT EXISTS notify_events(
 id TEXT PRIMARY KEY,kind TEXT NOT NULL,at INTEGER NOT NULL,title TEXT NOT NULL,body TEXT NOT NULL,
 ref INTEGER, expires INTEGER NOT NULL, policy TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS notify_recent ON notify_events(at);
CREATE TABLE IF NOT EXISTS deliveries(
 event TEXT REFERENCES notify_events(id),channel TEXT,fp TEXT,rank INTEGER,state TEXT,attempts INTEGER DEFAULT 0,
 next INTEGER,updated INTEGER,receipt TEXT DEFAULT '',PRIMARY KEY(event,channel)
);
CREATE INDEX IF NOT EXISTS pending_deliveries ON deliveries(state,next);
CREATE TABLE IF NOT EXISTS service_state(key TEXT PRIMARY KEY,value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS trend_points(
 item INTEGER,platform TEXT,at INTEGER,cost INTEGER,net INTEGER,PRIMARY KEY(item,platform,at)
);
CREATE INDEX IF NOT EXISTS point_time ON trend_points(at);
CREATE TABLE IF NOT EXISTS daily_stats(
 day INTEGER,item INTEGER,platform TEXT,values_json TEXT NOT NULL,PRIMARY KEY(day,item,platform)
);
CREATE TABLE IF NOT EXISTS monthly_stats(
 month TEXT,item INTEGER,platform TEXT,values_json TEXT NOT NULL,PRIMARY KEY(month,item,platform)
);
CREATE TABLE IF NOT EXISTS changed_days(day INTEGER PRIMARY KEY);
CREATE TRIGGER IF NOT EXISTS dirty_coverage AFTER INSERT ON coverage_slots BEGIN
 INSERT OR IGNORE INTO changed_days VALUES(((NEW.at+28800)/86400)*86400-28800);
END;
CREATE TABLE IF NOT EXISTS ledger_changes(
 id INTEGER PRIMARY KEY,lot INTEGER,at INTEGER,previous INTEGER,updated INTEGER,reason TEXT
);
INSERT OR IGNORE INTO service_state VALUES('policy','fallback');
INSERT OR IGNORE INTO service_state VALUES('incident','ok');

CREATE TABLE IF NOT EXISTS notify_members(alert INTEGER PRIMARY KEY,event TEXT REFERENCES notify_events(id),line TEXT NOT NULL);
