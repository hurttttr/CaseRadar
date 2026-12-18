-- Run on a snapshot. Default 15-minute cadence, two enabled validation items.
WITH anchor AS (SELECT MIN(started) AS t0 FROM poll_runs WHERE manual=0),
windows(hours) AS (VALUES(24),(48)),
stats AS (
 SELECT hours,t0,COUNT(r.id) AS attempts,
 SUM(CASE WHEN result='采集成功' THEN 1 ELSE 0 END) AS successes,
 COALESCE(SUM(fresh),0) AS paired,COALESCE(SUM(priced),0) AS priced,
 MAX(peak) AS peak_bytes
 FROM windows CROSS JOIN anchor
 LEFT JOIN poll_runs r ON r.started>=t0 AND r.started<t0+3600*hours AND manual=0
 LEFT JOIN poll_health h ON r.id=h.run
 GROUP BY hours,t0
)
SELECT hours,datetime(t0,'unixepoch','+8 hours') AS first_shanghai,
 unixepoch()>=t0+3600*hours AS window_complete,
 hours*4 AS scheduled,attempts,successes,
 ROUND(100.0*successes/NULLIF(attempts,0),2) AS success_pct,
 paired,priced,ROUND(100.0*paired/(hours*8),2) AS quote_coverage_pct,
 ROUND(100.0*priced/NULLIF(paired,0),2) AS fee_coverage_pct,
 ROUND(peak_bytes/1048576.0,2) AS peak_mib FROM stats;
