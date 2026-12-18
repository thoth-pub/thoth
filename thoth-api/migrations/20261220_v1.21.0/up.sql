-- thoth-pub/thoth#1177: a work with citation rows can be deleted (release v1.21.0).
--
-- The three foreign keys from the citation tables to `public.work(work_id)`
-- (`metric_citation_work_state`, `metric_citation_link` and
-- `metric_citation_refresh_seen`) were created without a delete action, so
-- `deleteWork` on a work with citation rows failed with a database error. They
-- become `ON DELETE CASCADE`: deleting a work deletes its citation rows, which
-- are derived from OpenAlex and can be fetched again. Same constraint names,
-- columns and targets; the migration touches no data. The usage-record tables
-- (`metric_record` and what hangs off it) are NOT changed: they are canonical
-- history with their own restricting keys.
--
-- Each constraint is replaced in one statement with `NOT VALID` (a brief lock,
-- no table scan) and then validated (`SHARE UPDATE EXCLUSIVE`, which allows
-- reads and writes). `lock_timeout` bounds every wait; a bound that fires
-- fails the migration closed.

SET LOCAL lock_timeout = '10s';

ALTER TABLE public.metric_citation_work_state
    DROP CONSTRAINT metric_citation_work_state_cited_work_id_fkey,
    ADD CONSTRAINT metric_citation_work_state_cited_work_id_fkey
        FOREIGN KEY (cited_work_id) REFERENCES public.work(work_id) ON DELETE CASCADE NOT VALID;
ALTER TABLE public.metric_citation_work_state VALIDATE CONSTRAINT metric_citation_work_state_cited_work_id_fkey;

ALTER TABLE public.metric_citation_link
    DROP CONSTRAINT metric_citation_link_cited_work_id_fkey,
    ADD CONSTRAINT metric_citation_link_cited_work_id_fkey
        FOREIGN KEY (cited_work_id) REFERENCES public.work(work_id) ON DELETE CASCADE NOT VALID;
ALTER TABLE public.metric_citation_link VALIDATE CONSTRAINT metric_citation_link_cited_work_id_fkey;

ALTER TABLE public.metric_citation_refresh_seen
    DROP CONSTRAINT metric_citation_refresh_seen_work_id_fkey,
    ADD CONSTRAINT metric_citation_refresh_seen_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) ON DELETE CASCADE NOT VALID;
ALTER TABLE public.metric_citation_refresh_seen VALIDATE CONSTRAINT metric_citation_refresh_seen_work_id_fkey;
