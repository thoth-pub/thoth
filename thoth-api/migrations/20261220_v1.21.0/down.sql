-- Restore the three citation foreign keys of thoth-pub/thoth#1177 without a delete
-- action (the v1.15.0 definitions).

SET LOCAL lock_timeout = '10s';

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
