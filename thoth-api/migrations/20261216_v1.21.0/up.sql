-- OAI-PMH eligibility (Publisher Services OAI-01, ADR-0004 amendment 1):
-- the distribution-platform inventory gains `OAI_PMH` and loses
-- `SCIENCE_OPEN`, `CAMBRIDGE_UNIVERSITY_LIBRARY` and `FIGSHARE`.
--
-- PostgreSQL cannot drop an enum label, so the type is rebuilt and the one
-- column that uses it (`publisher_distribution_platform.platform`) is
-- converted through text. The legacy job tables that also used the type were
-- dropped in v1.18.0.
--
-- Fails closed: if any publisher still has one of the three retired platforms
-- ENABLED, the migration raises and changes nothing. Disable them first with
-- `replacePublisherServiceConfiguration`, so the change is in the audit
-- history. Disabled assignment rows of the three platforms are deleted; the
-- audit history keeps their names in its JSON states.
--
-- Locks: ACCESS EXCLUSIVE on `publisher_distribution_platform` for the column
-- rewrite (a small table), bounded by `lock_timeout`; a timeout leaves nothing
-- changed.

SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '60s';

-- Taken before the check, so no assignment can be enabled between the check
-- and the delete below.
LOCK TABLE public.publisher_distribution_platform IN ACCESS EXCLUSIVE MODE;

DO $$
DECLARE
    enabled_rows integer;
BEGIN
    SELECT count(*) INTO enabled_rows
    FROM public.publisher_distribution_platform
    WHERE enabled
      AND platform::text IN ('SCIENCE_OPEN', 'CAMBRIDGE_UNIVERSITY_LIBRARY', 'FIGSHARE');
    IF enabled_rows > 0 THEN
        RAISE EXCEPTION
            'distribution platform retirement refused: % enabled assignment(s) of SCIENCE_OPEN, CAMBRIDGE_UNIVERSITY_LIBRARY or FIGSHARE remain; disable them first',
            enabled_rows;
    END IF;
END
$$;

DELETE FROM public.publisher_distribution_platform
WHERE platform::text IN ('SCIENCE_OPEN', 'CAMBRIDGE_UNIVERSITY_LIBRARY', 'FIGSHARE');

ALTER TYPE public.distribution_platform RENAME TO distribution_platform_retired;

CREATE TYPE public.distribution_platform AS ENUM (
    'INTERNET_ARCHIVE',
    'OAPEN',
    'DOAB',
    'CROSSREF',
    'ZENODO',
    'PROJECT_MUSE',
    'JSTOR',
    'EBSCO_HOST',
    'PROQUEST_EBOOK_CENTRAL',
    'GOOGLE_PLAY',
    'BKCI',
    'OCLC_KB',
    'EX_LIBRIS_KB',
    'JISC_NBK',
    'OAI_PMH'
);

ALTER TABLE public.publisher_distribution_platform
    ALTER COLUMN platform TYPE public.distribution_platform
    USING platform::text::public.distribution_platform;

DROP TYPE public.distribution_platform_retired;
