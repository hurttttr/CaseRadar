"""Disposable M5 database. Run only against a new file, without production secrets."""
import argparse, sqlite3, time, pathlib, argon2, secrets
parser = argparse.ArgumentParser()
parser.add_argument("path")
args = parser.parse_args()
path = pathlib.Path(args.path)
path.touch(exist_ok=False)
db = sqlite3.connect(path)
for p in sorted(pathlib.Path("migrations").glob("*.sql")):
    db.executescript(p.read_text(encoding="utf8"))
db.executescript(pathlib.Path("tests/fixtures/review.sql").read_text(encoding="utf8"))
password = secrets.token_urlsafe()
db.execute("INSERT INTO admin VALUES(1,?)", (argon2.PasswordHasher(memory_cost=16384).hash(password),))
db.executescript("""
DELETE FROM quotes;
INSERT INTO simulations SELECT id,at+605000,CASE WHEN id<=24 THEN 160 END,at+604860,at+604920,NULL,NULL FROM alerts;
CREATE TEMP TABLE slots(n INTEGER,t INTEGER);
WITH RECURSIVE ticks(n) AS (VALUES(0) UNION ALL SELECT n+1 FROM ticks WHERE n<8639)
INSERT INTO slots SELECT n,unixepoch()-900*n FROM ticks;
WITH RECURSIVE ids(i) AS (VALUES(2) UNION ALL SELECT i+1 FROM ids WHERE i<30)
INSERT INTO items SELECT i,printf('Sample %02d',i),CASE i%2 WHEN 0 THEN 'case' ELSE 'capsule' END FROM ids;
WITH feeds(p,s) AS (VALUES('STEAM','csv'),('BUFF','csv'),('UU','csv'),('BUFF','shadow'))
INSERT INTO quotes SELECT id,p,s,t,t,'CNY',
 CASE p WHEN 'STEAM' THEN 195 ELSE 100+id+(n/12+length(p)*3)%20 END,
 CASE WHEN p='STEAM' THEN 184 END,0,CASE WHEN p='STEAM' THEN 160 END
 FROM items CROSS JOIN slots CROSS JOIN feeds;
INSERT INTO trend_points SELECT item_id,platform,source_at,ask_fen,160 FROM quotes
 WHERE item_id<4 AND source='csv' AND platform!='STEAM' AND source_at>unixepoch()-29*86400;
INSERT INTO coverage_slots SELECT item,platform,at,1,1,cost<=112,'' FROM trend_points;
INSERT INTO lots SELECT id,id,'BUFF',2,210+id,unixepoch()-86400*(10+id*2),NULL FROM items;
INSERT INTO sales SELECT id,id,2,'paid',300+id,received+604800,received+640000,1 FROM lots;
""")
assert db.execute("SELECT count(*) FROM quotes").fetchone()[0] == 1036800
db.commit()
db.close()
print(password)
