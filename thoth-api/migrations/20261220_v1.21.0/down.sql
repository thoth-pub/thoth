-- Restore the eleven foreign keys of thoth-pub/thoth#1177 without a delete
-- action (the v1.15.0 / v1.9.0 definitions).

SET LOCAL lock_timeout = '10s';

ALTER TABLE public.metric_record
    DROP CONSTRAINT metric_record_work_id_fkey,
    ADD CONSTRAINT metric_record_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) NOT VALID;
ALTER TABLE public.metric_record VALIDATE CONSTRAINT metric_record_work_id_fkey;

ALTER TABLE public.metric_rollup_work_day
    DROP CONSTRAINT metric_rollup_work_day_work_id_fkey,
    ADD CONSTRAINT metric_rollup_work_day_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) NOT VALID;
ALTER TABLE public.metric_rollup_work_day VALIDATE CONSTRAINT metric_rollup_work_day_work_id_fkey;

ALTER TABLE public.metric_rollup_work_month
    DROP CONSTRAINT metric_rollup_work_month_work_id_fkey,
    ADD CONSTRAINT metric_rollup_work_month_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) NOT VALID;
ALTER TABLE public.metric_rollup_work_month VALIDATE CONSTRAINT metric_rollup_work_month_work_id_fkey;

ALTER TABLE public.metric_rollup_work_country_month
    DROP CONSTRAINT metric_rollup_work_country_month_work_id_fkey,
    ADD CONSTRAINT metric_rollup_work_country_month_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) NOT VALID;
ALTER TABLE public.metric_rollup_work_country_month VALIDATE CONSTRAINT metric_rollup_work_country_month_work_id_fkey;

ALTER TABLE public.metric_rollup_work_institution_month
    DROP CONSTRAINT metric_rollup_work_institution_month_work_id_fkey,
    ADD CONSTRAINT metric_rollup_work_institution_month_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) NOT VALID;
ALTER TABLE public.metric_rollup_work_institution_month VALIDATE CONSTRAINT metric_rollup_work_institution_month_work_id_fkey;

ALTER TABLE public.metric_rollup_work_month_ambiguity
    DROP CONSTRAINT metric_rollup_work_month_ambiguity_work_id_fkey,
    ADD CONSTRAINT metric_rollup_work_month_ambiguity_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) NOT VALID;
ALTER TABLE public.metric_rollup_work_month_ambiguity VALIDATE CONSTRAINT metric_rollup_work_month_ambiguity_work_id_fkey;

ALTER TABLE public.metric_rollup_work_country_year
    DROP CONSTRAINT metric_rollup_work_country_year_work_id_fkey,
    ADD CONSTRAINT metric_rollup_work_country_year_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) NOT VALID;
ALTER TABLE public.metric_rollup_work_country_year VALIDATE CONSTRAINT metric_rollup_work_country_year_work_id_fkey;

ALTER TABLE public.metric_rollup_work_institution_year
    DROP CONSTRAINT metric_rollup_work_institution_year_work_id_fkey,
    ADD CONSTRAINT metric_rollup_work_institution_year_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) NOT VALID;
ALTER TABLE public.metric_rollup_work_institution_year VALIDATE CONSTRAINT metric_rollup_work_institution_year_work_id_fkey;

ALTER TABLE public.metric_citation_work_state
    DROP CONSTRAINT metric_citation_work_state_cited_work_id_fkey,
    ADD CONSTRAINT metric_citation_work_state_cited_work_id_fkey
        FOREIGN KEY (cited_work_id) REFERENCES public.work(work_id) NOT VALID;
ALTER TABLE public.metric_citation_work_state VALIDATE CONSTRAINT metric_citation_work_state_cited_work_id_fkey;

ALTER TABLE public.metric_citation_link
    DROP CONSTRAINT metric_citation_link_cited_work_id_fkey,
    ADD CONSTRAINT metric_citation_link_cited_work_id_fkey
        FOREIGN KEY (cited_work_id) REFERENCES public.work(work_id) NOT VALID;
ALTER TABLE public.metric_citation_link VALIDATE CONSTRAINT metric_citation_link_cited_work_id_fkey;

ALTER TABLE public.metric_citation_refresh_seen
    DROP CONSTRAINT metric_citation_refresh_seen_work_id_fkey,
    ADD CONSTRAINT metric_citation_refresh_seen_work_id_fkey
        FOREIGN KEY (work_id) REFERENCES public.work(work_id) NOT VALID;
ALTER TABLE public.metric_citation_refresh_seen VALIDATE CONSTRAINT metric_citation_refresh_seen_work_id_fkey;
