-- Schema-only reversal for disposable databases and the test harness, which
-- revert through every migration. NOT an application rollback: it deletes
-- every `OAI_PMH` assignment row, and it does not restore the assignment rows
-- of the three retired platforms that `up.sql` deleted.

SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '60s';

DELETE FROM public.publisher_distribution_platform
WHERE platform::text = 'OAI_PMH';

ALTER TYPE public.distribution_platform RENAME TO distribution_platform_current;

CREATE TYPE public.distribution_platform AS ENUM (
    'INTERNET_ARCHIVE',
    'OAPEN',
    'DOAB',
    'SCIENCE_OPEN',
    'CAMBRIDGE_UNIVERSITY_LIBRARY',
    'CROSSREF',
    'FIGSHARE',
    'ZENODO',
    'PROJECT_MUSE',
    'JSTOR',
    'EBSCO_HOST',
    'PROQUEST_EBOOK_CENTRAL',
    'GOOGLE_PLAY',
    'BKCI',
    'OCLC_KB',
    'EX_LIBRIS_KB',
    'JISC_NBK'
);

ALTER TABLE public.publisher_distribution_platform
    ALTER COLUMN platform TYPE public.distribution_platform
    USING platform::text::public.distribution_platform;

DROP TYPE public.distribution_platform_current;
