-- thoth-pub/thoth#1177: deleting a work no longer fails because metrics or
-- citation rows point at it (release v1.21.0).
--
-- The eleven foreign keys from the metric and citation tables to
-- `public.work(work_id)` were created without a delete action, so `deleteWork`
-- on a work with usage or citation data failed with a database error. They
-- become `ON DELETE CASCADE`: deleting a work deletes its metric records,
-- rollups and citation rows with it. Nothing else changes (same constraint
-- names, columns and targets; no data is touched by the migration itself).
--
-- Each constraint is replaced in one statement with `NOT VALID` (a brief lock,
-- no table scan) and then validated (`SHARE UPDATE EXCLUSIVE`, which allows
-- reads and writes). `lock_timeout` bounds every wait; a bound that fires
-- fails the migration closed.

SET LOCAL lock_timeout = '10s';

ALTER TABLE public.metric_record
    DROP CONSTRAINT metric_record_work_id_fkey,
    ADD CONSTRAINT metric_record_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) ON DELETE CASCADE NOT VALID;
ALTER TABLE public.metric_record VALIDATE CONSTRAINT metric_record_work_id_fkey;

ALTER TABLE public.metric_rollup_work_day
    DROP CONSTRAINT metric_rollup_work_day_work_id_fkey,
    ADD CONSTRAINT metric_rollup_work_day_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) ON DELETE CASCADE NOT VALID;
ALTER TABLE public.metric_rollup_work_day VALIDATE CONSTRAINT metric_rollup_work_day_work_id_fkey;

ALTER TABLE public.metric_rollup_work_month
    DROP CONSTRAINT metric_rollup_work_month_work_id_fkey,
    ADD CONSTRAINT metric_rollup_work_month_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) ON DELETE CASCADE NOT VALID;
ALTER TABLE public.metric_rollup_work_month VALIDATE CONSTRAINT metric_rollup_work_month_work_id_fkey;

ALTER TABLE public.metric_rollup_work_country_month
    DROP CONSTRAINT metric_rollup_work_country_month_work_id_fkey,
    ADD CONSTRAINT metric_rollup_work_country_month_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) ON DELETE CASCADE NOT VALID;
ALTER TABLE public.metric_rollup_work_country_month VALIDATE CONSTRAINT metric_rollup_work_country_month_work_id_fkey;

ALTER TABLE public.metric_rollup_work_institution_month
    DROP CONSTRAINT metric_rollup_work_institution_month_work_id_fkey,
    ADD CONSTRAINT metric_rollup_work_institution_month_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) ON DELETE CASCADE NOT VALID;
ALTER TABLE public.metric_rollup_work_institution_month VALIDATE CONSTRAINT metric_rollup_work_institution_month_work_id_fkey;

ALTER TABLE public.metric_rollup_work_month_ambiguity
    DROP CONSTRAINT metric_rollup_work_month_ambiguity_work_id_fkey,
    ADD CONSTRAINT metric_rollup_work_month_ambiguity_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) ON DELETE CASCADE NOT VALID;
ALTER TABLE public.metric_rollup_work_month_ambiguity VALIDATE CONSTRAINT metric_rollup_work_month_ambiguity_work_id_fkey;

ALTER TABLE public.metric_rollup_work_country_year
    DROP CONSTRAINT metric_rollup_work_country_year_work_id_fkey,
    ADD CONSTRAINT metric_rollup_work_country_year_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) ON DELETE CASCADE NOT VALID;
ALTER TABLE public.metric_rollup_work_country_year VALIDATE CONSTRAINT metric_rollup_work_country_year_work_id_fkey;

ALTER TABLE public.metric_rollup_work_institution_year
    DROP CONSTRAINT metric_rollup_work_institution_year_work_id_fkey,
    ADD CONSTRAINT metric_rollup_work_institution_year_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) ON DELETE CASCADE NOT VALID;
ALTER TABLE public.metric_rollup_work_institution_year VALIDATE CONSTRAINT metric_rollup_work_institution_year_work_id_fkey;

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
