-- SCRATCH ONLY synthetic fixture for merge.sql (truncates Metrics tables; never run on a real database).
-- FK triggers are off for the load (random uuids stand in for works).
\set ON_ERROR_STOP on
SET session_replication_role = replica;
\i ../hashfns.sql
BEGIN;
TRUNCATE public.metric_record_provenance, public.metric_record_revision, public.metric_record, public.metric_coverage,
         public.metric_coverage_run, public.metric_rollup_work_day, public.metric_rollup_work_month,
         public.metric_identifier_quarantine, public.metric_platform_measure, public.metric_source_account,
         public.metric_source, public.metric_platform, public.metric_import, public.metric_rollup_delta,
         public.metric_native_month, public.metric_rollup_work_country_month, public.metric_operas_mapping,
         public.metric_rollup_month_rebuild_run, public.metric_source_checkpoint CASCADE;
DELETE FROM public.metric_measure WHERE code IN ('views', 'sessions');
INSERT INTO public.metric_measure (code, display_name, category, unit, allow_negative, public_visibility, additive_across_time, additive_across_works,
       definition, methodology_version, enabled)
SELECT c, c, category, unit, allow_negative, public_visibility, additive_across_time, additive_across_works, c, NULL, true
FROM public.metric_measure, (VALUES ('views'), ('sessions')) v(c) WHERE code = 'title_sessions';

INSERT INTO public.metric_platform (platform_id, code, display_name, ownership_class, enabled) VALUES
 ('aaaaaaaa-0000-4000-8000-000000000001','google_books','Google Books','EXTERNAL',true),
 ('aaaaaaaa-0000-4000-8000-000000000002','google-books','Google Books','EXTERNAL',true),
 ('aaaaaaaa-0000-4000-8000-000000000003','oapen','OAPEN','EXTERNAL',true);
INSERT INTO public.metric_source (source_id, code, acquisition_type, driver_key, enabled) VALUES
 ('bbbbbbbb-0000-4000-8000-000000000001','google-books','OPERAS',NULL,true),
 ('bbbbbbbb-0000-4000-8000-000000000002','google-books-partner-center','DRIVER','google-books',true),
 ('bbbbbbbb-0000-4000-8000-000000000003','oapen','OPERAS',NULL,true);
INSERT INTO public.metric_source_account (source_account_id, source_id, platform_id, external_key, code, enabled) VALUES
 ('cccccccc-0000-4000-8000-000000000001','bbbbbbbb-0000-4000-8000-000000000001','aaaaaaaa-0000-4000-8000-000000000001','obp','obp-google-books',true),
 ('cccccccc-0000-4000-8000-000000000002','bbbbbbbb-0000-4000-8000-000000000002','aaaaaaaa-0000-4000-8000-000000000002','ulp','google-books-pc-ulp',true),
 ('cccccccc-0000-4000-8000-000000000003','bbbbbbbb-0000-4000-8000-000000000003','aaaaaaaa-0000-4000-8000-000000000003','oapen','oapen',true);
INSERT INTO public.metric_platform_measure (platform_id, measure_id, supported_grains, supports_country, supports_institution, supports_publication, direct_collection, enabled)
SELECT p.platform_id, m.measure_id, ARRAY['DAY']::public.metric_reporting_grain[], false, false, false, true, true
FROM public.metric_platform p, public.metric_measure m
WHERE (p.code = 'google_books' AND m.code = 'views') OR (p.code = 'google-books' AND m.code IN ('views', 'sessions'));
INSERT INTO public.metric_import (import_id, source_account_id, format_code, format_version, status, normalizer_version, created_by)
VALUES ('dddddddd-0000-4000-8000-000000000001','cccccccc-0000-4000-8000-000000000001','archive','1','COMPLETED','archive/1','test'),
       ('dddddddd-0000-4000-8000-000000000002','cccccccc-0000-4000-8000-000000000002','pc','1','COMPLETED','pc/1','test');

-- 300 archive views records on google_books (2020 days), 100 views + 100 sessions on google-books (2026 days)
CREATE TEMP TABLE g AS
SELECT p.platform_id, m.measure_id, m.code AS mcode, gs AS n, gen_random_uuid() AS work_id,
       CASE WHEN p.code = 'google_books' THEN DATE '2020-01-01' + gs ELSE DATE '2026-10-01' + (gs % 30) END AS d,
       (gs * 7 % 100)::bigint AS val,
       CASE WHEN p.code = 'google_books' THEN 'operas-legacy:https://metrics.operas-eu.org/google-books/views/v1' ELSE 'pc/1' END AS meth,
       CASE WHEN p.code = 'google_books' THEN 'cccccccc-0000-4000-8000-000000000001'::uuid ELSE 'cccccccc-0000-4000-8000-000000000002'::uuid END AS acct,
       CASE WHEN p.code = 'google_books' THEN 'dddddddd-0000-4000-8000-000000000001'::uuid ELSE 'dddddddd-0000-4000-8000-000000000002'::uuid END AS imp
FROM public.metric_platform p
JOIN public.metric_measure m ON (p.code = 'google_books' AND m.code = 'views') OR (p.code = 'google-books' AND m.code IN ('views','sessions'))
JOIN LATERAL generate_series(1, CASE WHEN p.code = 'google_books' THEN 300 ELSE 100 END) gs ON true;
INSERT INTO public.metric_record (record_id, identity_hash, work_id, platform_id, measure_id, period_start, period_end, reporting_grain, winning_source_account_id)
SELECT gen_random_uuid(), pg_temp.identity_hash(g.platform_id, g.measure_id, g.work_id, NULL, g.d, g.d + 1, NULL, NULL),
       g.work_id, g.platform_id, g.measure_id, g.d, g.d + 1, 'DAY', g.acct FROM g;
-- revision 1 for everybody; every third archive record has a second revision (superseded first one)
INSERT INTO public.metric_record_revision (record_id, revision_number, import_id, value, content_hash, status)
SELECT r.record_id, 1, g.imp, g.val + 1,
       pg_temp.content_hash(r.platform_id, r.measure_id, r.work_id, NULL, r.period_start, r.period_end, NULL, NULL, g.val + 1, g.meth),
       CASE WHEN g.n % 3 = 0 AND g.mcode = 'views' AND g.platform_id = 'aaaaaaaa-0000-4000-8000-000000000001' THEN 'SUPERSEDED' ELSE 'CURRENT' END::public.metric_record_revision_status
FROM public.metric_record r JOIN g ON g.work_id = r.work_id AND g.platform_id = r.platform_id AND g.measure_id = r.measure_id;
INSERT INTO public.metric_record_revision (record_id, revision_number, import_id, value, content_hash, status)
SELECT r.record_id, 2, g.imp, g.val,
       pg_temp.content_hash(r.platform_id, r.measure_id, r.work_id, NULL, r.period_start, r.period_end, NULL, NULL, g.val, g.meth), 'CURRENT'
FROM public.metric_record r JOIN g ON g.work_id = r.work_id AND g.platform_id = r.platform_id AND g.measure_id = r.measure_id
WHERE g.n % 3 = 0 AND g.mcode = 'views' AND g.platform_id = 'aaaaaaaa-0000-4000-8000-000000000001';
UPDATE public.metric_record r SET current_revision_id = (SELECT rv.record_revision_id FROM public.metric_record_revision rv
   WHERE rv.record_id = r.record_id AND rv.status = 'CURRENT' ORDER BY rv.revision_number DESC LIMIT 1);
-- provenance: one WINNER row per revision (hashes equal the revision's), plus one DUPLICATE of the current value
INSERT INTO public.metric_record_provenance (record_id, import_id, identity_hash, content_hash, classification)
SELECT r.record_id, rv.import_id, r.identity_hash, rv.content_hash, 'WINNER'
FROM public.metric_record_revision rv JOIN public.metric_record r USING (record_id);
INSERT INTO public.metric_record_provenance (record_id, import_id, identity_hash, content_hash, classification)
SELECT r.record_id, rv.import_id, r.identity_hash, rv.content_hash, 'DUPLICATE'
FROM public.metric_record r JOIN public.metric_record_revision rv ON rv.record_revision_id = r.current_revision_id;
-- coverage, run, rollups on both platforms
INSERT INTO public.metric_coverage (source_account_id, import_id, platform_id, measure_id, period_start, period_end, coverage_status, country_coverage, institution_coverage)
SELECT g.acct, g.imp, g.platform_id, g.measure_id, g.d, g.d + 1, 'COMPLETE', false, false FROM g WHERE g.n <= 20;
INSERT INTO public.metric_coverage_run (source_account_id, platform_id, publisher_id, measure_id, run_start, run_end, coverage_status, import_status, country_coverage, institution_coverage)
SELECT DISTINCT g.acct, g.platform_id, 'eeeeeeee-0000-4000-8000-000000000001'::uuid, g.measure_id, DATE '2020-01-01', DATE '2021-01-01', 'COMPLETE'::public.metric_coverage_status, 'COMPLETED'::public.metric_import_status, false, false FROM g;
INSERT INTO public.metric_rollup_work_day (work_id, platform_id, measure_id, day, value, watermark)
SELECT r.work_id, r.platform_id, r.measure_id, r.period_start, 5, 1 FROM public.metric_record r;
INSERT INTO public.metric_rollup_work_month (work_id, platform_id, measure_id, month_start, value, requires_country_coverage, requires_institution_coverage, watermark)
SELECT r.work_id, r.platform_id, r.measure_id, date_trunc('month', r.period_start)::date, 5, false, false, 1 FROM public.metric_record r;
COMMIT;
SELECT count(*) AS records FROM public.metric_record;
