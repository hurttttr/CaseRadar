-- Synthetic history only. 30 Shanghai signal days, 24 observed and 6 missing.
INSERT INTO items(market_hash_name,category) VALUES('Kilowatt Case','case');
INSERT INTO review_start VALUES(1,1767225600);
WITH RECURSIVE days(d) AS (VALUES(0) UNION ALL SELECT d+1 FROM days WHERE d<29)
INSERT INTO alerts(item,at,snapshot)
 SELECT 1,1767225600+86400*d,
 json_object('best',json_object('platform','BUFF','cost',108,'net',160,'at',1767225590+86400*d,
 'ratio','6.75','fee',0,'ask',108,'bid',184),'target',6800,'steamAt',1767225580+86400*d,'version',1,'source','steamdt')
 FROM days;
INSERT INTO quotes(item_id,platform,source,source_at,fetched_at,currency,net_bid_fen)
 SELECT 1,'STEAM','steamdt',at+604860,at+604920,'CNY',CASE WHEN id<=12 THEN 160 ELSE 144 END FROM alerts WHERE id<=24;
-- A better later price must not replace the first observation.
INSERT INTO quotes(item_id,platform,source,source_at,fetched_at,currency,net_bid_fen)
 SELECT 1,'STEAM','steamdt',at+605400,at+605405,'CNY',180 FROM alerts WHERE id<=24;
-- An old price fetched again inside the window is not an observation.
INSERT INTO quotes(item_id,platform,source,source_at,fetched_at,currency,net_bid_fen)
 SELECT 1,'STEAM','steamdt',at+604799,at+604920,'CNY',190 FROM alerts WHERE id>24;
INSERT INTO alerts(item,at,snapshot) SELECT item,at+43200,snapshot FROM alerts WHERE id=1;
