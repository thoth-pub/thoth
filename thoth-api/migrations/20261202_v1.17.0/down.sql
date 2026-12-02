-- EXPORT-FRESHNESS-01: reverse of up.sql. Removes the trigger and its function;
-- no data is touched.

SET LOCAL lock_timeout = '5s';

DROP TRIGGER IF EXISTS set_related_works_updated_at_with_relations ON work;
DROP FUNCTION IF EXISTS work_bump_related_works_updated_at_with_relations();
