-- THOTH-ASYNC-01 Release R, R1 read-only production preflight (spec R0-MECH R6.1 sections 2 and 13).
-- Built, NOT run on production by the R1 thread. Run only with the CTO's go, through the read-only
-- database route, as: psql -X -v ON_ERROR_STOP=1 -f preflight.sql
-- It writes nothing and reads no row content: counts, sizes and settings only.
BEGIN READ ONLY;
\echo '== server and settings that the spec assumes =='
SELECT 'server_version' AS name, current_setting('server_version') AS value, '17.10 expected' AS expected
UNION ALL SELECT 'deadlock_timeout', current_setting('deadlock_timeout'), '1s assumed'
UNION ALL SELECT 'max_prepared_transactions', current_setting('max_prepared_transactions'), '0 required'
UNION ALL SELECT 'wal_level', current_setting('wal_level'), 'replica or logical, or minimal (then the TRUNCATE guard order matters, 5.3)'
UNION ALL SELECT 'transaction_timeout', current_setting('transaction_timeout'), '0 required'
UNION ALL SELECT 'default_transaction_isolation', current_setting('default_transaction_isolation'), 'read committed required (C7)'
UNION ALL SELECT 'session_replication_role', current_setting('session_replication_role'), 'origin'
UNION ALL SELECT 'idle_in_transaction_session_timeout', current_setting('idle_in_transaction_session_timeout'), ''
UNION ALL SELECT 'statement_timeout', current_setting('statement_timeout'), ''
UNION ALL SELECT 'tcp_user_timeout', current_setting('tcp_user_timeout'), ''
UNION ALL SELECT 'tcp_keepalives_idle', current_setting('tcp_keepalives_idle'), ''
UNION ALL SELECT 'tcp_keepalives_interval', current_setting('tcp_keepalives_interval'), ''
UNION ALL SELECT 'tcp_keepalives_count', current_setting('tcp_keepalives_count'), '';

\echo '== per-database and per-role overrides of the settings above (must show no isolation, replication-role or timeout override that breaks the spec) =='
SELECT coalesce(d.datname, '(all databases)') AS database, coalesce(r.rolname, '(all roles)') AS role, s.setconfig
  FROM pg_db_role_setting s
  LEFT JOIN pg_database d ON d.oid = s.setdatabase
  LEFT JOIN pg_roles r ON r.oid = s.setrole
 ORDER BY 1, 2;

\echo '== prepared transactions now (must be none) =='
SELECT count(*) AS prepared_transactions FROM pg_prepared_xacts;

\echo '== volumes: work rows, sizes, and cumulative row-write counters since the last stats reset =='
SELECT reltuples::bigint AS work_rows_estimate FROM pg_class WHERE oid = 'public.work'::regclass;
SELECT count(*) AS work_rows_exact FROM public.work;
SELECT relname, pg_total_relation_size(relid) AS total_bytes, n_tup_ins, n_tup_upd, n_tup_del, n_tup_hot_upd
  FROM pg_stat_user_tables
 WHERE relname IN ('work','title','abstract','contribution','publication','price','location','subject','language',
                   'funding','issue','reference','work_relation','imprint','publisher','async_job')
 ORDER BY relname;
SELECT stats_reset FROM pg_stat_database WHERE datname = current_database();
\echo 'The 30-day figure is the difference of two readings of the counters above taken 30 days apart: a single read cannot give it. Record this reading with its time so the difference can be taken at G6b.'

\echo '== largest single transaction: only if pg_stat_statements is installed =='
SELECT CASE WHEN EXISTS (SELECT 1 FROM pg_extension WHERE extname = 'pg_stat_statements')
            THEN 'pg_stat_statements present: read max rows per statement for UPDATE/DELETE on work with the CTO'
            ELSE 'pg_stat_statements absent: the largest single transaction cannot be read from the catalog; measure it on staging with a publisher-level edit and a ROR sync (spec 13)' END AS note;

\echo '== writers of work in other roles that might not run READ COMMITTED: long-lived sessions now =='
SELECT usename, application_name, state, count(*) AS sessions, min(xact_start) AS oldest_xact_start
  FROM pg_stat_activity WHERE datname = current_database() AND backend_type = 'client backend'
 GROUP BY usename, application_name, state ORDER BY 1, 2, 3;
ROLLBACK;
