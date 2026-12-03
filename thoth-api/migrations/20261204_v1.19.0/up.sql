-- thoth-pub/thoth#1118 (THOTH-ASYNC-01-CONTRACT-01, async programme B4): drop
-- the legacy BE-04 distribution-job storage. Provisional date: the final date
-- and release suffix are set just before merge, and the directory is never
-- renamed after it (spec section 8.1).
--
-- Dropped (all in `public`, all created by `20260814_v1.7.0`): the tables
-- `distribution_job_attempt`, `distribution_job_target` and `distribution_job`,
-- child first, with everything they own (their nine indexes, their CHECK and
-- foreign-key constraints, the referential-integrity triggers those foreign
-- keys keep on `publisher` and `work`, the `set_updated_at` trigger, their row
-- types and TOAST tables); then the enum types
-- `distribution_job_cancellation_reason`, `distribution_job_attempt_result`,
-- `distribution_job_status` and `distribution_job_kind`. Every drop is
-- `RESTRICT`, never `CASCADE`, and there is no `IF EXISTS` anywhere.
--
-- Kept: `distribution_platform` and every Publisher Services table, `publisher`,
-- `work` and every other table (no column, constraint, index, trigger or row
-- changes; they only lose the two inbound cascade foreign keys),
-- `diesel_manage_updated_at`, `diesel_set_updated_at`, and every `async_job*`
-- relation and type. No API reads or writes the dropped tables since v1.17.0.
--
-- Locks: removing the two foreign keys takes `ACCESS EXCLUSIVE` on
-- `publisher` and `work` whatever the file does, so step 2 takes both first,
-- explicitly, before any statement that reads data: no snapshot predates them,
-- no job row can be inserted while they are held, and a publisher or work
-- delete cascading into the legacy tables finishes before the migration goes
-- on. Each wait is bounded by `lock_timeout` (5 s, below the house 10 s on
-- purpose, because both hottest tables are locked). Step 4 then locks the
-- three legacy tables `NOWAIT`, so the migration never waits on them while it
-- holds `publisher` and `work`. Requests that read `publisher` or `work` can
-- wait up to about 10 s per attempt, and one that already holds a lock on
-- `work` and then needs `publisher` can be cancelled as a deadlock victim.
-- After step 4 the work is catalogue-only and takes milliseconds.
--
-- Fail closed: step 3 raises if any of the seven objects is missing or not as
-- expected, step 5 raises if any table holds a row (counts only, never row
-- content), and `RESTRICT` aborts on any catalogued dependent. No one deletes
-- rows to get past step 5 without the CTO's decision.
--
-- Retry: the file runs in one transaction and diesel records the version only
-- on success, so any failure leaves nothing changed and `thoth init` exits
-- non-zero before serving. A lock timeout or deadlock is retried after
-- checking what held the lock. When two tasks run `init` together, the second
-- waits on the first one's locks and then fails step 3 with the version
-- already recorded; it restarts, finds the version and serves.
--
-- Deployment order: only after v1.17.0 or later is the oldest binary running
-- anywhere (from v1.17.0 no binary touches these tables). The previous release
-- keeps serving during and after the migration, and its `init` finds the
-- database ahead of its embedded migrations, which is not an error. Down:
-- schema-only, see down.sql.

-- step 1: bounded waits.
SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '60s';

-- step 2: parent locks, first, before any statement that reads data.
LOCK TABLE public.publisher, public.work IN ACCESS EXCLUSIVE MODE;

-- step 3: existence check, under the parent locks.
DO $$
DECLARE
    wanted text;
    problems text[] := ARRAY[]::text[];
BEGIN
    FOREACH wanted IN ARRAY ARRAY[
        'distribution_job',
        'distribution_job_target',
        'distribution_job_attempt'
    ] LOOP
        IF NOT EXISTS (
            SELECT 1
            FROM pg_catalog.pg_class c
            WHERE c.relnamespace = 'public'::regnamespace
              AND c.relname = wanted
              AND c.relkind = 'r'
        ) THEN
            problems := problems || format('table public.%s', wanted);
        END IF;
    END LOOP;

    FOREACH wanted IN ARRAY ARRAY[
        'distribution_job_cancellation_reason',
        'distribution_job_attempt_result',
        'distribution_job_status',
        'distribution_job_kind'
    ] LOOP
        IF NOT EXISTS (
            SELECT 1
            FROM pg_catalog.pg_type t
            WHERE t.typnamespace = 'public'::regnamespace
              AND t.typname = wanted
              AND t.typtype = 'e'
        ) THEN
            problems := problems || format('enum public.%s', wanted);
        END IF;
    END LOOP;

    IF cardinality(problems) > 0 THEN
        RAISE EXCEPTION
            'THOTH-ASYNC-01-CONTRACT-01: legacy job objects missing or not as expected: %',
            array_to_string(problems, ', ');
    END IF;
END
$$;

-- step 4: legacy locks, without waiting.
LOCK TABLE public.distribution_job,
           public.distribution_job_target,
           public.distribution_job_attempt
    IN ACCESS EXCLUSIVE MODE NOWAIT;

-- step 5: zero-row assertion under all five locks.
DO $$
DECLARE
    jobs bigint;
    targets bigint;
    attempts bigint;
    found text[] := ARRAY[]::text[];
BEGIN
    SELECT count(*) INTO jobs FROM public.distribution_job;
    SELECT count(*) INTO targets FROM public.distribution_job_target;
    SELECT count(*) INTO attempts FROM public.distribution_job_attempt;
    IF jobs > 0 THEN
        found := found || format('public.distribution_job=%s', jobs);
    END IF;
    IF targets > 0 THEN
        found := found || format('public.distribution_job_target=%s', targets);
    END IF;
    IF attempts > 0 THEN
        found := found || format('public.distribution_job_attempt=%s', attempts);
    END IF;
    IF cardinality(found) > 0 THEN
        RAISE EXCEPTION
            'THOTH-ASYNC-01-CONTRACT-01: legacy job tables are not empty: %',
            array_to_string(found, ', ');
    END IF;
END
$$;

-- step 6: drop, child first, then the enums.
DROP TABLE public.distribution_job_attempt RESTRICT;
DROP TABLE public.distribution_job_target RESTRICT;
DROP TABLE public.distribution_job RESTRICT;

DROP TYPE public.distribution_job_cancellation_reason RESTRICT;
DROP TYPE public.distribution_job_attempt_result RESTRICT;
DROP TYPE public.distribution_job_status RESTRICT;
DROP TYPE public.distribution_job_kind RESTRICT;
