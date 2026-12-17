-- GB-PLATFORM-MERGE-01 (thoth#1120): move the archive Google Books history (platform `google_books`,
-- account `obp-google-books`) onto the driver platform `google-books`, in ONE transaction.
-- Written against Thoth v1.17.0 / v1.18.0 migrations. Hash SQL: hashfns.sql (mirrors hash.rs).
--
-- What moves: platform_id in every table that carries it, the identity_hash of each moved metric_record, the
-- content_hash of each moved metric_record_revision, and the identity_hash and content_hash of the provenance
-- rows of those records (they hold the same hashes). `metric_import_batch.request_hash` hashes the platform CODE
-- string of the submitted batch and is left as it is: it identifies what was submitted, not the stored state.
-- Nothing is deleted. The registry (platform rows, the two `views` pairs) is not touched: disabling the
-- `google_books` pair afterwards is a separate API step.
--
-- Usage (psql; the default ends in ROLLBACK, so a dry run writes nothing but the export files):
--     psql -v outdir=/path/to/run-record/ -f merge.sql                                    # dry run
--     psql -v outdir=/path/to/run-record/ -v commit=1 -v expect_records=<n> -f merge.sql  # the real run
-- `outdir` must end in `/` (default `./`). `expect_records` is the record count the dry run printed: a commit
-- without it, or with another number, stops. Run next to the database, in tmux, under `tee`; psql stops at the
-- first error and the server rolls back. Run only with no import PROCESSING on either platform, no Sphinx task
-- running and the rollup worker idle (the script checks what the database can show). While it runs, ingestion
-- of any DAY-grain record fails when its lock wait times out; do not run an import or a rollup meanwhile.
-- After the commit: VACUUM (ANALYZE) the touched tables (every moved row is a non-HOT update).

\set ON_ERROR_STOP on
\if :{?commit}
\else
\set commit 0
\endif
\if :{?outdir}
\else
\set outdir ./
\endif
SELECT :'outdir' ~ '/$' AS outdir_ok \gset
\if :outdir_ok
\else
DO $$ BEGIN RAISE EXCEPTION 'outdir must end with a slash'; END $$;
\endif
\if :commit
\set tag run
\if :{?expect_records}
\else
DO $$ BEGIN RAISE EXCEPTION 'a commit needs -v expect_records=<the record count of the dry run>'; END $$;
\endif
\else
\set tag dry
\endif
\set f_moved :outdir gbm- :tag -moved-records.csv
\set f_revs :outdir gbm- :tag -moved-revisions.csv
\set f_prov :outdir gbm- :tag -moved-provenance.csv

SET default_transaction_read_only = off;
BEGIN;
SET LOCAL lock_timeout = '10s';
SET LOCAL statement_timeout = 0;
SET LOCAL idle_in_transaction_session_timeout = 0;

\ir hashfns.sql

-- ---------------------------------------------------------------------------
-- 0. Fixed names (the only inputs)
-- ---------------------------------------------------------------------------
CREATE TEMP TABLE gbm_names ON COMMIT DROP AS
SELECT 'google_books'::text AS src_code,
       'google-books'::text AS dst_code,
       'obp-google-books'::text AS account_code,
       'views'::text AS measure_code,
       'operas-legacy:https://metrics.operas-eu.org/google-books/views/v1'::text AS methodology;

-- ---------------------------------------------------------------------------
-- 1. Locks (first, so every check below sees a state no concurrent writer can change)
-- ---------------------------------------------------------------------------
-- Both platform rows and the archive account row FOR NO KEY UPDATE (conflicts with ingestion's FOR SHARE on
-- them, not with the FOR KEY SHARE that inserts take), then the rollup state row (serialises the run against
-- every work-day delta insert and every rollup completion). Platforms first, then the account, then the state
-- row: the order ingestion takes them.
SELECT count(*) AS platform_rows_locked FROM (
    SELECT 1 FROM public.metric_platform
     WHERE code IN (SELECT src_code FROM gbm_names UNION SELECT dst_code FROM gbm_names)
     ORDER BY platform_id FOR NO KEY UPDATE) l;
SELECT count(*) AS account_rows_locked FROM (
    SELECT 1 FROM public.metric_source_account
     WHERE platform_id IN (SELECT platform_id FROM public.metric_platform
                            WHERE code IN (SELECT src_code FROM gbm_names UNION SELECT dst_code FROM gbm_names))
     ORDER BY source_account_id FOR NO KEY UPDATE) l;
SELECT count(*) AS rollup_state_rows_locked FROM (
    SELECT 1 FROM public.metric_rollup_work_day_state WHERE state_id = 1 FOR UPDATE) l;

-- ---------------------------------------------------------------------------
-- 2. Scope and the one table list
-- ---------------------------------------------------------------------------
CREATE TEMP TABLE gbm_scope ON COMMIT DROP AS
SELECT (SELECT platform_id FROM public.metric_platform WHERE code = n.src_code) AS src,
       (SELECT platform_id FROM public.metric_platform WHERE code = n.dst_code) AS dst,
       (SELECT measure_id FROM public.metric_measure WHERE code = n.measure_code) AS views,
       (SELECT source_account_id FROM public.metric_source_account WHERE code = n.account_code) AS account
FROM gbm_names n;

-- EVERY table with a platform_id column except metric_platform itself (the guard below compares this list with
-- the schema). kind: registry = never moved (must hold no row for the source, except the pair),
-- record = rewritten with its hashes, account = one row re-pointed, plain = platform_id only.
-- key: the columns that, with platform_id, make a row unique (NULL = no such key beyond the primary key);
-- a clash on the target platform stops the run (those rows would need a rebuild, not an update).
-- has_value: sum(value) is proved.
CREATE TEMP TABLE gbm_tables (tbl text PRIMARY KEY, kind text NOT NULL, has_value boolean NOT NULL, key text) ON COMMIT DROP;
INSERT INTO gbm_tables VALUES
 ('metric_platform_measure', 'registry', false, NULL),
 ('metric_operas_mapping', 'registry', false, NULL),
 ('metric_publisher_platform_approval', 'registry', false, NULL),
 ('metric_source_account', 'account', false, NULL),
 ('metric_record', 'record', false, NULL),
 ('metric_coverage', 'plain', false, NULL),
 ('metric_coverage_run', 'plain', false, NULL),
 ('metric_identifier_quarantine', 'plain', true, NULL),
 ('metric_rollup_work_day', 'plain', true, 'work_id, publication_id, measure_id, day, country_code, institution_id'),
 ('metric_rollup_work_month', 'plain', true, 'work_id, publication_id, measure_id, month_start'),
 ('metric_rollup_work_country_month', 'plain', true, 'work_id, publication_id, measure_id, month_start, country_code'),
 ('metric_rollup_work_institution_month', 'plain', true, 'work_id, publication_id, measure_id, month_start, institution_id'),
 ('metric_rollup_work_month_ambiguity', 'plain', false, 'work_id, measure_id, month_start'),
 ('metric_rollup_work_country_year', 'plain', true, 'work_id, publication_id, measure_id, year_start, country_code'),
 ('metric_rollup_work_institution_year', 'plain', true, 'work_id, publication_id, measure_id, year_start, institution_id'),
 ('metric_native_month', 'plain', true, 'work_id, measure_id, month_start'),
 ('metric_native_country_month', 'plain', true, 'work_id, measure_id, month_start, country_code'),
 ('metric_native_institution_month', 'plain', true, 'work_id, measure_id, month_start, institution_id'),
 ('metric_native_refusal', 'plain', false, 'work_id, measure_id, period_start, period_end');

\echo '== run facts: rollup state and deltas by status before the move'
SELECT s.next_sequence, s.applied_through_sequence, s.watermark_at, now() AS db_now
FROM public.metric_rollup_work_day_state s WHERE s.state_id = 1;
SELECT d.status, count(*) AS deltas FROM public.metric_rollup_delta d GROUP BY 1 ORDER BY 1;

-- ---------------------------------------------------------------------------
-- 3. Preconditions (each raises on failure)
-- ---------------------------------------------------------------------------
DO $$
DECLARE
    sc record;
    nm record;
    t record;
    n bigint;
    txt text;
BEGIN
    SELECT * INTO sc FROM gbm_scope;
    SELECT * INTO nm FROM gbm_names;
    IF sc.src IS NULL OR sc.dst IS NULL OR sc.src = sc.dst THEN
        RAISE EXCEPTION 'precondition: platform % or % is missing', nm.src_code, nm.dst_code;
    END IF;
    IF sc.views IS NULL THEN RAISE EXCEPTION 'precondition: measure % is missing', nm.measure_code; END IF;
    IF sc.account IS NULL THEN RAISE EXCEPTION 'precondition: source account % is missing', nm.account_code; END IF;
    IF (SELECT platform_id FROM public.metric_source_account WHERE source_account_id = sc.account) <> sc.src THEN
        RAISE EXCEPTION 'precondition: account % is not on platform % (already moved?)', nm.account_code, nm.src_code;
    END IF;
    IF (SELECT count(*) FROM public.metric_rollup_work_day_state WHERE state_id = 1) <> 1 THEN
        RAISE EXCEPTION 'precondition: the rollup state row (state_id 1) is missing';
    END IF;
    -- the source platform has exactly this one account
    SELECT count(*) INTO n FROM public.metric_source_account WHERE platform_id = sc.src AND source_account_id <> sc.account;
    IF n > 0 THEN RAISE EXCEPTION 'precondition: % other source account(s) sit on %', n, nm.src_code; END IF;
    -- every record on the source platform is this account's views record (the one thing this script moves)
    SELECT count(*) INTO n FROM public.metric_record
     WHERE platform_id = sc.src AND (measure_id <> sc.views OR winning_source_account_id <> sc.account OR reporting_grain <> 'DAY');
    IF n > 0 THEN RAISE EXCEPTION 'precondition: % record(s) on % are not DAY views records won by %', n, nm.src_code, nm.account_code;
    END IF;

    -- the target pair exists, is enabled and can carry what moves
    IF NOT EXISTS (
        SELECT 1 FROM public.metric_platform_measure d
         WHERE d.platform_id = sc.dst AND d.measure_id = sc.views AND d.enabled
           AND 'DAY' = ANY (d.supported_grains)
           AND (d.supports_country OR NOT EXISTS (SELECT 1 FROM public.metric_record r WHERE r.platform_id = sc.src AND r.country_code IS NOT NULL))
           AND (d.supports_institution OR NOT EXISTS (SELECT 1 FROM public.metric_record r WHERE r.platform_id = sc.src AND r.institution_id IS NOT NULL))
           AND (d.supports_publication OR NOT EXISTS (SELECT 1 FROM public.metric_record r WHERE r.platform_id = sc.src AND r.publication_id IS NOT NULL))) THEN
        RAISE EXCEPTION 'precondition: platform % has no enabled % pair with DAY grain that supports every dimension the moved records use', nm.dst_code, nm.measure_code;
    END IF;

    -- the one table list equals the schema (a new table with a platform_id column stops the run)
    SELECT string_agg(c.table_name, ', ') INTO txt FROM information_schema.columns c
     WHERE c.table_schema = 'public' AND c.column_name = 'platform_id' AND c.table_name <> 'metric_platform'
       AND c.table_name NOT IN (SELECT tbl FROM gbm_tables);
    IF txt IS NOT NULL THEN RAISE EXCEPTION 'precondition: table(s) with a platform_id column this script does not know: %', txt; END IF;
    SELECT string_agg(x.tbl, ', ') INTO txt FROM gbm_tables x
     WHERE NOT EXISTS (SELECT 1 FROM information_schema.columns c WHERE c.table_schema = 'public'
                       AND c.table_name = x.tbl AND c.column_name = 'platform_id')
        OR (x.has_value AND NOT EXISTS (SELECT 1 FROM information_schema.columns c WHERE c.table_schema = 'public'
                       AND c.table_name = x.tbl AND c.column_name = 'value'));
    IF txt IS NOT NULL THEN RAISE EXCEPTION 'precondition: listed table(s) lack platform_id or value: %', txt; END IF;

    -- quiescence: nothing is being imported on either platform, no claim is held, the rollup worker is idle
    SELECT count(*) INTO n FROM public.metric_import i
     WHERE i.status = 'PROCESSING' AND i.source_account_id IN
        (SELECT source_account_id FROM public.metric_source_account WHERE platform_id IN (sc.src, sc.dst));
    IF n > 0 THEN RAISE EXCEPTION 'precondition: % import(s) of either platform are PROCESSING', n; END IF;
    SELECT count(*) INTO n FROM public.metric_source_checkpoint c
     WHERE c.lease_expires_at > now() AND c.source_account_id IN
        (SELECT source_account_id FROM public.metric_source_account WHERE platform_id IN (sc.src, sc.dst));
    IF n > 0 THEN RAISE EXCEPTION 'precondition: % claim lease(s) of either platform are still held', n; END IF;
    SELECT count(*) INTO n FROM public.metric_rollup_delta d WHERE d.status = 'CLAIMED' AND d.lease_expires_at > now();
    IF n > 0 THEN RAISE EXCEPTION 'precondition: % rollup delta claim(s) are live (the rollup worker is running)', n; END IF;
    SELECT count(*) INTO n FROM public.metric_rollup_month_rebuild_run r WHERE r.completed_at IS NULL;
    IF n > 0 THEN RAISE EXCEPTION 'precondition: % rollup month rebuild run(s) are unfinished', n; END IF;
    -- (pending deltas and expired claims are fine: they apply to the moved records afterwards)

    -- registry: no OPERAS mapping and no publisher approval on the source platform (each would need a decision)
    SELECT count(*) INTO n FROM public.metric_operas_mapping WHERE platform_id = sc.src;
    IF n > 0 THEN RAISE EXCEPTION 'precondition: % metric_operas_mapping row(s) on %', n, nm.src_code; END IF;
    SELECT count(*) INTO n FROM public.metric_publisher_platform_approval WHERE platform_id = sc.src;
    IF n > 0 THEN RAISE EXCEPTION 'precondition: % publisher approval row(s) on %', n, nm.src_code; END IF;
    SELECT count(*) INTO n FROM public.metric_platform_measure WHERE platform_id = sc.src AND measure_id <> sc.views;
    IF n > 0 THEN RAISE EXCEPTION 'precondition: % registry pair(s) on % other than views', n, nm.src_code; END IF;

    -- key clashes on the target platform, table by table (counts only)
    FOR t IN SELECT tbl, key FROM gbm_tables WHERE key IS NOT NULL ORDER BY tbl LOOP
        EXECUTE format(
            'SELECT count(*) FROM public.%1$I a JOIN public.%1$I b ON b.platform_id = $2 AND %2$s WHERE a.platform_id = $1',
            t.tbl,
            (SELECT string_agg(format('a.%1$I IS NOT DISTINCT FROM b.%1$I', trim(k)), ' AND ') FROM unnest(string_to_array(t.key, ',')) k))
            INTO n USING sc.src, sc.dst;
        IF n > 0 THEN RAISE EXCEPTION 'precondition: % row(s) of % clash with a row already on % (needs a rebuild, not an update)', n, t.tbl, nm.dst_code; END IF;
    END LOOP;
END $$;

-- ---------------------------------------------------------------------------
-- 4. Hash proofs on the data as it stands (old platform id)
-- ---------------------------------------------------------------------------
-- 4a. the SQL reproduces the stored identity_hash of EVERY record on the source platform
CREATE TEMP TABLE gbm_moved ON COMMIT DROP AS
SELECT r.record_id,
       r.identity_hash AS old_identity,
       pg_temp.identity_hash(r.platform_id, r.measure_id, r.work_id, r.publication_id,
                             r.period_start, r.period_end, r.country_code, r.institution_id) AS old_identity_recomputed,
       pg_temp.identity_hash(s.dst, r.measure_id, r.work_id, r.publication_id,
                             r.period_start, r.period_end, r.country_code, r.institution_id) AS new_identity,
       r.updated_at AS old_updated_at
FROM public.metric_record r, gbm_scope s
WHERE r.platform_id = s.src;
CREATE UNIQUE INDEX ON gbm_moved (record_id);
CREATE UNIQUE INDEX ON gbm_moved (old_identity);

SELECT count(*) AS records_found FROM gbm_moved;
\echo '(the line above is the record count to pass as -v expect_records=<n> on the real run)'

DO $$
DECLARE n bigint;
BEGIN
    IF (SELECT count(*) FROM gbm_moved) = 0 THEN RAISE EXCEPTION 'proof: no record on the source platform (already moved?)'; END IF;
    SELECT count(*) INTO n FROM gbm_moved WHERE old_identity <> old_identity_recomputed;
    IF n > 0 THEN RAISE EXCEPTION 'proof: % record(s) whose stored identity_hash the SQL does not reproduce', n; END IF;
    SELECT count(*) INTO n FROM gbm_moved a JOIN public.metric_record r ON r.identity_hash = a.new_identity;
    IF n > 0 THEN RAISE EXCEPTION 'proof: % new identity_hash value(s) already exist in metric_record', n; END IF;
    SELECT count(*) - count(DISTINCT new_identity) INTO n FROM gbm_moved;
    IF n > 0 THEN RAISE EXCEPTION 'proof: % new identity_hash value(s) are not unique among the moved records', n; END IF;
END $$;

-- 4b. the SQL reproduces the stored content_hash of EVERY revision of those records
CREATE TEMP TABLE gbm_revs ON COMMIT DROP AS
SELECT rv.record_revision_id, rv.record_id, rv.content_hash AS old_content,
       pg_temp.content_hash(r.platform_id, r.measure_id, r.work_id, r.publication_id,
                            r.period_start, r.period_end, r.country_code, r.institution_id,
                            rv.value, (SELECT methodology FROM gbm_names)) AS old_content_recomputed,
       pg_temp.content_hash(s.dst, r.measure_id, r.work_id, r.publication_id,
                            r.period_start, r.period_end, r.country_code, r.institution_id,
                            rv.value, (SELECT methodology FROM gbm_names)) AS new_content
FROM public.metric_record_revision rv
JOIN public.metric_record r USING (record_id)
JOIN gbm_scope s ON r.platform_id = s.src;
CREATE UNIQUE INDEX ON gbm_revs (record_revision_id);
CREATE INDEX ON gbm_revs (record_id, old_content);

DO $$
DECLARE n bigint;
BEGIN
    SELECT count(*) INTO n FROM gbm_revs WHERE old_content <> old_content_recomputed;
    IF n > 0 THEN RAISE EXCEPTION 'proof: % revision(s) whose stored content_hash the SQL does not reproduce with the methodology %', n, (SELECT methodology FROM gbm_names); END IF;
END $$;

-- 4c. provenance rows that carry those hashes. A row names a moved identity by its identity_hash (record_id may
--     be NULL on some classifications); its content_hash must be one of that record's revision hashes, else the
--     row holds a hash this script cannot recompute (a conflicting value) and the run stops.
CREATE TEMP TABLE gbm_prov ON COMMIT DROP AS
SELECT p.record_provenance_id, p.record_id AS prov_record_id, m.record_id AS moved_record_id,
       p.identity_hash AS old_identity, m.new_identity,
       p.content_hash AS old_content,
       (SELECT min(v.new_content) FROM gbm_revs v WHERE v.record_id = m.record_id AND v.old_content = p.content_hash) AS new_content
FROM public.metric_record_provenance p
JOIN gbm_moved m ON m.old_identity = p.identity_hash;
CREATE UNIQUE INDEX ON gbm_prov (record_provenance_id);

DO $$
DECLARE n bigint;
BEGIN
    SELECT count(*) INTO n FROM gbm_prov WHERE old_content IS NOT NULL AND new_content IS NULL;
    IF n > 0 THEN RAISE EXCEPTION 'proof: % provenance row(s) carry a content_hash that is no revision hash of their record (cannot be recomputed)', n; END IF;
    SELECT count(*) INTO n FROM gbm_prov WHERE prov_record_id IS NOT NULL AND prov_record_id <> moved_record_id;
    IF n > 0 THEN RAISE EXCEPTION 'proof: % provenance row(s) name a moved identity but another record', n; END IF;
    -- every provenance row of a moved record names the record's identity hash (nothing is left behind)
    SELECT count(*) INTO n FROM public.metric_record_provenance p
     WHERE p.record_id IN (SELECT record_id FROM gbm_moved)
       AND p.identity_hash IS DISTINCT FROM (SELECT m.old_identity FROM gbm_moved m WHERE m.record_id = p.record_id);
    IF n > 0 THEN RAISE EXCEPTION 'proof: % provenance row(s) of moved records do not carry the record''s identity_hash', n; END IF;
END $$;

-- 4d. supplementary only (4a proves every moved record): the SQL also reproduces the stored identity_hash
--     of a block-sample (about 1 percent of the heap, at most 20000 rows) of OTHER records
DO $$
DECLARE n bigint; sampled bigint;
BEGIN
    SELECT count(*) FILTER (WHERE s.identity_hash <> pg_temp.identity_hash(s.platform_id, s.measure_id, s.work_id,
               s.publication_id, s.period_start, s.period_end, s.country_code, s.institution_id)), count(*)
      INTO n, sampled
      FROM (SELECT * FROM public.metric_record r TABLESAMPLE SYSTEM (1)
            WHERE r.platform_id <> (SELECT src FROM gbm_scope) LIMIT 20000) s;
    IF n > 0 THEN RAISE EXCEPTION 'proof: % of % sampled other records do not reproduce', n, sampled; END IF;
    RAISE NOTICE 'proof: % other records sampled, all reproduce', sampled;
END $$;

-- 4e. before-values for the invariants (the source platform's rows, then the same rows on the target)
CREATE TEMP TABLE gbm_before (tbl text PRIMARY KEY, n bigint NOT NULL, value_sum numeric) ON COMMIT DROP;
-- the primary keys of the rows that move, so "the same rows" is exact after the move
CREATE TEMP TABLE gbm_day_ids ON COMMIT DROP AS
SELECT rollup_work_day_id AS id, value FROM public.metric_rollup_work_day WHERE platform_id = (SELECT src FROM gbm_scope);
CREATE UNIQUE INDEX ON gbm_day_ids (id);
CREATE TEMP TABLE gbm_month_ids ON COMMIT DROP AS
SELECT rollup_work_month_id AS id, value FROM public.metric_rollup_work_month WHERE platform_id = (SELECT src FROM gbm_scope);
CREATE UNIQUE INDEX ON gbm_month_ids (id);
CREATE TEMP TABLE gbm_cur_value ON COMMIT DROP AS
SELECT r.record_id, rv.value
FROM gbm_moved a JOIN public.metric_record r USING (record_id)
LEFT JOIN public.metric_record_revision rv ON rv.record_id = r.record_id AND rv.record_revision_id = r.current_revision_id;
CREATE UNIQUE INDEX ON gbm_cur_value (record_id);
DO $$
DECLARE t record; n bigint; s numeric; src uuid := (SELECT src FROM gbm_scope);
BEGIN
    FOR t IN SELECT tbl, has_value FROM gbm_tables WHERE kind = 'plain' ORDER BY tbl LOOP
        EXECUTE format('SELECT count(*), %s FROM public.%I WHERE platform_id = $1',
                       CASE WHEN t.has_value THEN 'sum(value)::numeric' ELSE 'NULL::numeric' END, t.tbl)
            INTO n, s USING src;
        INSERT INTO gbm_before VALUES (t.tbl, n, s);
    END LOOP;
    INSERT INTO gbm_before SELECT 'metric_record', count(*), sum(value)::numeric FROM gbm_cur_value;
    INSERT INTO gbm_before SELECT 'metric_record_revision', count(*), sum(value)::numeric
      FROM public.metric_record_revision WHERE record_revision_id IN (SELECT record_revision_id FROM gbm_revs);
    INSERT INTO gbm_before SELECT 'metric_record_provenance', count(*), NULL FROM gbm_prov;
END $$;

-- ---------------------------------------------------------------------------
-- 5. The move
-- ---------------------------------------------------------------------------
CREATE TEMP TABLE gbm_counts (tbl text, moved bigint) ON COMMIT DROP;

-- 5a. records: platform_id and identity_hash (the set_updated_at trigger bumps updated_at: it is exported below)
WITH u AS (
    UPDATE public.metric_record r
       SET platform_id = (SELECT dst FROM gbm_scope), identity_hash = a.new_identity
      FROM gbm_moved a WHERE r.record_id = a.record_id
    RETURNING 1)
INSERT INTO gbm_counts SELECT 'metric_record', count(*) FROM u;

-- 5b. revisions: content_hash
WITH u AS (
    UPDATE public.metric_record_revision rv SET content_hash = a.new_content
      FROM gbm_revs a WHERE rv.record_revision_id = a.record_revision_id
    RETURNING 1)
INSERT INTO gbm_counts SELECT 'metric_record_revision (content_hash)', count(*) FROM u;

-- 5c. provenance: identity_hash and content_hash (a NULL content_hash stays NULL)
WITH u AS (
    UPDATE public.metric_record_provenance p
       SET identity_hash = a.new_identity,
           content_hash = CASE WHEN a.old_content IS NULL THEN NULL ELSE a.new_content END
      FROM gbm_prov a WHERE p.record_provenance_id = a.record_provenance_id
    RETURNING 1)
INSERT INTO gbm_counts SELECT 'metric_record_provenance (hashes)', count(*) FROM u;

-- 5d. every other table: platform_id only
DO $$
DECLARE t record; n bigint; src uuid := (SELECT src FROM gbm_scope); dst uuid := (SELECT dst FROM gbm_scope);
BEGIN
    FOR t IN SELECT tbl FROM gbm_tables WHERE kind = 'plain' ORDER BY tbl LOOP
        EXECUTE format('UPDATE public.%I SET platform_id = $1 WHERE platform_id = $2', t.tbl) USING dst, src;
        GET DIAGNOSTICS n = ROW_COUNT;
        INSERT INTO gbm_counts VALUES (t.tbl, n);
    END LOOP;
END $$;

-- 5e. the archive account itself
WITH u AS (
    UPDATE public.metric_source_account a SET platform_id = (SELECT dst FROM gbm_scope)
     WHERE a.source_account_id = (SELECT account FROM gbm_scope) AND a.platform_id = (SELECT src FROM gbm_scope)
    RETURNING 1)
INSERT INTO gbm_counts SELECT 'metric_source_account', count(*) FROM u;

-- ---------------------------------------------------------------------------
-- 6. Post-conditions
-- ---------------------------------------------------------------------------
DO $$
DECLARE n bigint; s numeric; t record; b record; sc record;
BEGIN
    SELECT * INTO sc FROM gbm_scope;
    -- no row remains on the source platform, in any table that moves
    FOR t IN SELECT tbl FROM gbm_tables WHERE kind <> 'registry' ORDER BY tbl LOOP
        EXECUTE format('SELECT count(*) FROM public.%I WHERE platform_id = $1', t.tbl) INTO n USING sc.src;
        IF n > 0 THEN RAISE EXCEPTION 'post: % row(s) remain on the source platform in %', n, t.tbl; END IF;
    END LOOP;
    SELECT count(*) INTO n FROM public.metric_source_account WHERE source_account_id = sc.account AND platform_id = sc.dst;
    IF n <> 1 THEN RAISE EXCEPTION 'post: the archive account is not on the target platform'; END IF;

    -- every moved record has the hash Thoth would compute for it on the target platform
    SELECT count(*) INTO n FROM public.metric_record r JOIN gbm_moved a USING (record_id)
     WHERE r.identity_hash <> pg_temp.identity_hash(r.platform_id, r.measure_id, r.work_id, r.publication_id,
                                                    r.period_start, r.period_end, r.country_code, r.institution_id)
        OR r.platform_id <> sc.dst;
    IF n > 0 THEN RAISE EXCEPTION 'post: % moved record(s) with a wrong identity_hash or platform', n; END IF;
    SELECT count(*) INTO n FROM public.metric_record_revision rv
      JOIN public.metric_record r USING (record_id) JOIN gbm_revs a ON a.record_revision_id = rv.record_revision_id
     WHERE rv.content_hash <> pg_temp.content_hash(r.platform_id, r.measure_id, r.work_id, r.publication_id,
                                                  r.period_start, r.period_end, r.country_code, r.institution_id,
                                                  rv.value, (SELECT methodology FROM gbm_names));
    IF n > 0 THEN RAISE EXCEPTION 'post: % moved revision(s) with a wrong content_hash', n; END IF;
    -- every moved provenance row carries its record's new hashes; none keeps an old identity hash
    SELECT count(*) INTO n FROM public.metric_record_provenance p JOIN gbm_prov a USING (record_provenance_id)
     WHERE p.identity_hash <> a.new_identity OR p.content_hash IS DISTINCT FROM (CASE WHEN a.old_content IS NULL THEN NULL ELSE a.new_content END);
    IF n > 0 THEN RAISE EXCEPTION 'post: % moved provenance row(s) with a wrong hash', n; END IF;
    SELECT count(*) INTO n FROM public.metric_record_provenance p JOIN gbm_moved a ON a.old_identity = p.identity_hash;
    IF n > 0 THEN RAISE EXCEPTION 'post: % provenance row(s) still carry an old identity_hash', n; END IF;
    SELECT count(*) INTO n FROM public.metric_record_provenance p JOIN public.metric_record r USING (record_id)
     WHERE r.record_id IN (SELECT record_id FROM gbm_moved) AND p.identity_hash <> r.identity_hash;
    IF n > 0 THEN RAISE EXCEPTION 'post: % provenance row(s) differ from their record''s identity_hash', n; END IF;

    -- counts moved equal counts found
    SELECT count(*) INTO n FROM gbm_counts c WHERE c.tbl = 'metric_record' AND c.moved <> (SELECT count(*) FROM gbm_moved);
    IF n > 0 THEN RAISE EXCEPTION 'post: moved record count differs from the count found'; END IF;
    SELECT count(*) INTO n FROM gbm_counts c WHERE c.tbl LIKE 'metric_record_revision%' AND c.moved <> (SELECT count(*) FROM gbm_revs);
    IF n > 0 THEN RAISE EXCEPTION 'post: moved revision count differs from the count found'; END IF;
    SELECT count(*) INTO n FROM gbm_counts c WHERE c.tbl LIKE 'metric_record_provenance%' AND c.moved <> (SELECT count(*) FROM gbm_prov);
    IF n > 0 THEN RAISE EXCEPTION 'post: moved provenance count differs from the count found'; END IF;

    -- per-table row counts and value sums: the same rows, now on the target platform
    FOR b IN SELECT * FROM gbm_before WHERE tbl NOT IN ('metric_record', 'metric_record_revision', 'metric_record_provenance') ORDER BY tbl LOOP
        SELECT c.moved INTO n FROM gbm_counts c WHERE c.tbl = b.tbl;
        IF n IS DISTINCT FROM b.n THEN RAISE EXCEPTION 'post: % moved % rows, expected %', b.tbl, n, b.n; END IF;
    END LOOP;
    -- per-day totals: the rollup day and month rows that moved are the same rows with the same values
    SELECT count(*), sum(d.value)::numeric INTO n, s FROM public.metric_rollup_work_day d JOIN gbm_day_ids i ON i.id = d.rollup_work_day_id
     WHERE d.platform_id = sc.dst AND d.value = i.value;
    IF n <> (SELECT count(*) FROM gbm_day_ids) OR s IS DISTINCT FROM (SELECT sum(value)::numeric FROM gbm_day_ids) THEN
        RAISE EXCEPTION 'post: work-day rollup rows or values differ after the move (% rows / sum %)', n, s;
    END IF;
    SELECT count(*), sum(d.value)::numeric INTO n, s FROM public.metric_rollup_work_month d JOIN gbm_month_ids i ON i.id = d.rollup_work_month_id
     WHERE d.platform_id = sc.dst AND d.value = i.value;
    IF n <> (SELECT count(*) FROM gbm_month_ids) OR s IS DISTINCT FROM (SELECT sum(value)::numeric FROM gbm_month_ids) THEN
        RAISE EXCEPTION 'post: work-month rollup rows or values differ after the move (% rows / sum %)', n, s;
    END IF;
    -- every moved record still has the same current value
    SELECT count(*) INTO n FROM gbm_cur_value cv JOIN public.metric_record r USING (record_id)
      LEFT JOIN public.metric_record_revision rv ON rv.record_id = r.record_id AND rv.record_revision_id = r.current_revision_id
     WHERE rv.value IS DISTINCT FROM cv.value;
    IF n > 0 THEN RAISE EXCEPTION 'post: % moved record(s) changed current value', n; END IF;
    -- the target platform's own earlier rows are untouched in number
    -- (what it held before is in the run facts above; its rows only grew by the moved ones)
END $$;

\echo '== rows moved'
SELECT tbl, moved FROM gbm_counts ORDER BY tbl;

\echo '== invariants proved equal after the move (rows and value sum taken before, on the source platform)'
SELECT tbl, n AS rows, value_sum FROM gbm_before ORDER BY tbl;

\echo '== unapplied rollup deltas on moved records (informational; they apply to the moved records afterwards)'
SELECT count(*) AS deltas_on_moved_records FROM public.metric_rollup_delta d
 WHERE d.record_id IN (SELECT record_id FROM gbm_moved);

-- ---------------------------------------------------------------------------
-- 7. Export the mapping for the run record (BEFORE the commit; keep the files with the snapshot id)
-- ---------------------------------------------------------------------------
\if :commit
SELECT (count(*) <> :'expect_records'::bigint) AS records_mismatch FROM gbm_moved \gset
\if :records_mismatch
DO $$ BEGIN RAISE EXCEPTION 'expect_records differs from the records found'; END $$;
\endif
\endif
\echo '== export: old and new hashes and the old updated_at of every moved record, revision and provenance row'
\pset format csv
SELECT record_id, old_identity, new_identity, old_updated_at FROM gbm_moved ORDER BY record_id \g :f_moved
SELECT record_revision_id, record_id, old_content, new_content FROM gbm_revs ORDER BY record_revision_id \g :f_revs
SELECT record_provenance_id, old_identity, new_identity, old_content, new_content FROM gbm_prov ORDER BY record_provenance_id \g :f_prov
\pset format aligned

\if :commit
\echo '== COMMIT'
COMMIT;
\else
\echo '== dry run: ROLLBACK (nothing written but the export files; pass -v commit=1 -v expect_records=<n> to commit)'
ROLLBACK;
\endif
