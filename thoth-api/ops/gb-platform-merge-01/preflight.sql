-- GB-PLATFORM-MERGE-01 read-only preflight: counts only, no work, publisher or person is selected.
-- psql -v ON_ERROR_STOP=1 -f preflight.sql   (run it with a read-only session: PGOPTIONS='-c default_transaction_read_only=on')
\echo '== rows per table on each platform'
SELECT t.tbl, p.code AS platform, t.n FROM (
 SELECT 'metric_record' tbl, platform_id, count(*) n FROM public.metric_record GROUP BY 2
 UNION ALL SELECT 'metric_coverage', platform_id, count(*) FROM public.metric_coverage GROUP BY 2
 UNION ALL SELECT 'metric_coverage_run', platform_id, count(*) FROM public.metric_coverage_run GROUP BY 2
 UNION ALL SELECT 'metric_rollup_work_day', platform_id, count(*) FROM public.metric_rollup_work_day GROUP BY 2
 UNION ALL SELECT 'metric_rollup_work_month', platform_id, count(*) FROM public.metric_rollup_work_month GROUP BY 2
 UNION ALL SELECT 'metric_platform_measure', platform_id, count(*) FROM public.metric_platform_measure GROUP BY 2
 UNION ALL SELECT 'metric_source_account', platform_id, count(*) FROM public.metric_source_account GROUP BY 2
) t JOIN public.metric_platform p USING (platform_id)
WHERE p.code IN ('google_books', 'google-books') ORDER BY 1, 2;
\echo '== provenance rows of the source platform records'
SELECT count(*) AS provenance_rows FROM public.metric_record_provenance p
 JOIN public.metric_record r USING (record_id) JOIN public.metric_platform pl USING (platform_id) WHERE pl.code = 'google_books';
\echo '== month key clashes (must be 0): source rollup months that also exist on the target'
SELECT count(*) AS work_month_clashes FROM public.metric_rollup_work_month a
 JOIN public.metric_rollup_work_month b ON b.platform_id = (SELECT platform_id FROM public.metric_platform WHERE code = 'google-books')
  AND a.work_id = b.work_id AND a.publication_id IS NOT DISTINCT FROM b.publication_id AND a.measure_id = b.measure_id AND a.month_start = b.month_start
 WHERE a.platform_id = (SELECT platform_id FROM public.metric_platform WHERE code = 'google_books');
\echo '== imports and claims of both platforms'
SELECT i.status, count(*) FROM public.metric_import i
 WHERE i.source_account_id IN (SELECT source_account_id FROM public.metric_source_account a JOIN public.metric_platform p USING (platform_id) WHERE p.code IN ('google_books', 'google-books'))
 GROUP BY 1 ORDER BY 1;
SELECT count(*) AS held_leases FROM public.metric_source_checkpoint c
 WHERE c.lease_expires_at > now() AND c.source_account_id IN (SELECT source_account_id FROM public.metric_source_account a JOIN public.metric_platform p USING (platform_id) WHERE p.code IN ('google_books', 'google-books'));
\echo '== rollup state'
SELECT next_sequence, applied_through_sequence, watermark_at, now() AS db_now FROM public.metric_rollup_work_day_state WHERE state_id = 1;
