-- independent after-state check (no pg_temp hash code shared with merge.sql beyond hashfns.sql)
\i ../hashfns.sql
SELECT 'src_rows_left' AS k, (SELECT count(*) FROM metric_record WHERE platform_id = 'aaaaaaaa-0000-4000-8000-000000000001')
     + (SELECT count(*) FROM metric_rollup_work_day WHERE platform_id = 'aaaaaaaa-0000-4000-8000-000000000001')
     + (SELECT count(*) FROM metric_rollup_work_month WHERE platform_id = 'aaaaaaaa-0000-4000-8000-000000000001')
     + (SELECT count(*) FROM metric_coverage WHERE platform_id = 'aaaaaaaa-0000-4000-8000-000000000001')
     + (SELECT count(*) FROM metric_coverage_run WHERE platform_id = 'aaaaaaaa-0000-4000-8000-000000000001')
     + (SELECT count(*) FROM metric_source_account WHERE platform_id = 'aaaaaaaa-0000-4000-8000-000000000001') AS v;
SELECT 'bad_identity' AS k, count(*) AS v FROM metric_record r
 WHERE r.identity_hash <> pg_temp.identity_hash(r.platform_id, r.measure_id, r.work_id, r.publication_id, r.period_start, r.period_end, r.country_code, r.institution_id);
SELECT 'bad_prov_identity' AS k, count(*) AS v FROM metric_record_provenance p JOIN metric_record r USING (record_id) WHERE p.identity_hash <> r.identity_hash;
SELECT 'prov_content_not_a_revision_hash' AS k, count(*) AS v FROM metric_record_provenance p
 WHERE NOT EXISTS (SELECT 1 FROM metric_record_revision rv WHERE rv.record_id = p.record_id AND rv.content_hash = p.content_hash);
SELECT 'google_books_records' AS k, count(*) AS v FROM metric_record WHERE platform_id = 'aaaaaaaa-0000-4000-8000-000000000002';
SELECT 'bad_content_archive' AS k, count(*) AS v FROM metric_record_revision rv JOIN metric_record r USING (record_id)
 WHERE r.winning_source_account_id = 'cccccccc-0000-4000-8000-000000000001'
   AND rv.content_hash <> pg_temp.content_hash(r.platform_id, r.measure_id, r.work_id, r.publication_id, r.period_start, r.period_end, r.country_code, r.institution_id, rv.value, 'operas-legacy:https://metrics.operas-eu.org/google-books/views/v1');
