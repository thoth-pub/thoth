\set ON_ERROR_STOP on
BEGIN READ ONLY;
SET LOCAL statement_timeout = '600s';
-- Hash joins only: the planner's row estimates for the CTEs are far too low and pick nested loops over unindexed CTE scans.
SET LOCAL enable_nestloop = off;
\echo === V-NATIVE counts (v2: QUARTER-aware, hash joins) ===
WITH record AS (
  SELECT r.work_id, r.platform_id, r.measure_id, r.period_start, r.period_end,
    r.reporting_grain::text AS grain, r.country_code, r.institution_id, p.value,
    CASE r.reporting_grain WHEN 'QUARTER' THEN 3 ELSE 1 END AS span,
    CASE WHEN r.publication_id IS NULL THEN 0 ELSE 4 END
      + CASE WHEN r.country_code IS NULL THEN 0 ELSE 2 END
      + CASE WHEN r.institution_id IS NULL THEN 0 ELSE 1 END AS mask,
    CASE
      WHEN p.status = 'RETRACTED' AND NOT EXISTS (SELECT 1 FROM metric_record_revision c
        WHERE c.record_id = r.record_id AND c.status = 'CURRENT') THEN 'WITHDRAWN'
      WHEN p.status = 'CURRENT' AND r.reporting_grain = 'REPORTING_PERIOD' THEN 'ACTIVE'
      WHEN p.status = 'CURRENT' AND r.reporting_grain IN ('MONTH', 'QUARTER')
        AND r.period_start = date_trunc('month', r.period_start::timestamp)::date
        AND (r.reporting_grain = 'MONTH' OR EXTRACT(MONTH FROM r.period_start) IN (1, 4, 7, 10))
        AND r.period_end = (r.period_start::timestamp
          + CASE r.reporting_grain WHEN 'QUARTER' THEN interval '3 months'
            ELSE interval '1 month' END)::date
        THEN 'SERVED'
      ELSE 'INCONSISTENT'
    END AS class
  FROM metric_record r
  LEFT JOIN metric_record_revision p
    ON p.record_id = r.record_id AND p.record_revision_id = r.current_revision_id
  WHERE r.reporting_grain <> 'DAY'),
clash AS (
  SELECT DISTINCT a.work_id, a.platform_id, a.measure_id, a.period_start
  FROM record a JOIN record b
    ON (b.work_id, b.platform_id, b.measure_id) = (a.work_id, a.platform_id, a.measure_id)
    AND ((b.period_start = a.period_start AND b.span <> a.span)
      OR (b.period_start <> a.period_start AND b.period_start < a.period_end
        AND b.period_end > a.period_start))
  WHERE a.class = 'SERVED' AND b.class = 'SERVED'),
served AS (
  SELECT * FROM record s WHERE s.class = 'SERVED' AND NOT EXISTS (
    SELECT 1 FROM clash c
    WHERE (c.work_id, c.platform_id, c.measure_id, c.period_start)
      = (s.work_id, s.platform_id, s.measure_id, s.period_start))),
cell AS (
  SELECT work_id, platform_id, measure_id, period_start AS month_start,
    min(span) AS span_months,
    array_agg(DISTINCT mask) AS masks, bool_or(value <> 0) AS live
  FROM served GROUP BY work_id, platform_id, measure_id, period_start),
choice AS (
  SELECT cell.*,
    CASE WHEN 0 = ANY (masks) THEN 0 WHEN cardinality(masks) = 1 THEN masks[1] END AS total_mask,
    ARRAY(SELECT m FROM unnest(masks) AS m WHERE m & 2 = 2 AND NOT EXISTS (
      SELECT 1 FROM unnest(masks) AS n WHERE n & 2 = 2 AND n <> m AND n & m = n)) AS country_minima,
    ARRAY(SELECT m FROM unnest(masks) AS m WHERE m & 1 = 1 AND NOT EXISTS (
      SELECT 1 FROM unnest(masks) AS n WHERE n & 1 = 1 AND n <> m AND n & m = n)) AS institution_minima
  FROM cell),
mask_sum AS (
  SELECT work_id, platform_id, measure_id, period_start, mask, sum(value) AS value
  FROM served GROUP BY work_id, platform_id, measure_id, period_start, mask),
expected_month AS (
  SELECT c.work_id, c.platform_id, c.measure_id, c.month_start,
    t.value::bigint AS value,
    c.span_months, c.live,
    COALESCE(c.total_mask & 2 = 2, FALSE) AS requires_country_coverage,
    COALESCE(c.total_mask & 1 = 1, FALSE) AS requires_institution_coverage,
    cardinality(c.country_minima) > 1 AS country_ambiguous,
    cardinality(c.institution_minima) > 1 AS institution_ambiguous
  FROM choice c LEFT JOIN mask_sum t
    ON (t.work_id, t.platform_id, t.measure_id, t.period_start, t.mask)
      = (c.work_id, c.platform_id, c.measure_id, c.month_start, c.total_mask)),
expected_country AS (
  SELECT s.work_id, s.platform_id, s.measure_id, s.period_start AS month_start, s.country_code,
    sum(s.value)::bigint AS value, bool_or(s.mask & 1 = 1) AS requires_institution_coverage,
    min(s.span) AS span_months
  FROM served s JOIN choice c
    ON (c.work_id, c.platform_id, c.measure_id, c.month_start)
      = (s.work_id, s.platform_id, s.measure_id, s.period_start)
  WHERE cardinality(c.country_minima) = 1 AND s.mask = c.country_minima[1]
  GROUP BY s.work_id, s.platform_id, s.measure_id, s.period_start, s.country_code),
expected_institution AS (
  SELECT s.work_id, s.platform_id, s.measure_id, s.period_start AS month_start, s.institution_id,
    sum(s.value)::bigint AS value, bool_or(s.mask & 2 = 2) AS requires_country_coverage,
    min(s.span) AS span_months
  FROM served s JOIN choice c
    ON (c.work_id, c.platform_id, c.measure_id, c.month_start)
      = (s.work_id, s.platform_id, s.measure_id, s.period_start)
  WHERE cardinality(c.institution_minima) = 1 AND s.mask = c.institution_minima[1]
  GROUP BY s.work_id, s.platform_id, s.measure_id, s.period_start, s.institution_id),
expected_refusal AS (
  SELECT work_id, platform_id, measure_id, period_start, period_end,
    bool_or(class <> 'ACTIVE') AS inconsistent
  FROM record r WHERE class IN ('ACTIVE', 'INCONSISTENT')
    OR (class = 'SERVED' AND EXISTS (
      SELECT 1 FROM clash c
      WHERE (c.work_id, c.platform_id, c.measure_id, c.period_start)
        = (r.work_id, r.platform_id, r.measure_id, r.period_start)))
  GROUP BY work_id, platform_id, measure_id, period_start, period_end),
diff AS (
  SELECT 'metric_native_month' AS relation,
    CASE WHEN a.work_id IS NULL THEN 'missing' WHEN e.work_id IS NULL THEN 'unexpected'
      ELSE 'differing' END AS kind,
    COALESCE(e.work_id, a.work_id) AS work_id, COALESCE(e.platform_id, a.platform_id) AS platform_id,
    COALESCE(e.measure_id, a.measure_id) AS measure_id,
    COALESCE(e.month_start, a.month_start) AS period_start, NULL::text AS detail
  FROM expected_month e FULL JOIN metric_native_month a
    ON (a.work_id, a.platform_id, a.measure_id, a.month_start)
      = (e.work_id, e.platform_id, e.measure_id, e.month_start)
  WHERE a.work_id IS NULL OR e.work_id IS NULL
    OR (e.value, e.span_months, e.live, e.requires_country_coverage,
        e.requires_institution_coverage, e.country_ambiguous, e.institution_ambiguous)
      IS DISTINCT FROM (a.value, a.span_months, a.live, a.requires_country_coverage,
        a.requires_institution_coverage, a.country_ambiguous, a.institution_ambiguous)
  UNION ALL
  SELECT 'metric_native_country_month',
    CASE WHEN a.work_id IS NULL THEN 'missing' WHEN e.work_id IS NULL THEN 'unexpected'
      ELSE 'differing' END,
    COALESCE(e.work_id, a.work_id), COALESCE(e.platform_id, a.platform_id),
    COALESCE(e.measure_id, a.measure_id), COALESCE(e.month_start, a.month_start),
    COALESCE(e.country_code::text, a.country_code::text)
  FROM expected_country e FULL JOIN metric_native_country_month a
    ON (a.work_id, a.platform_id, a.measure_id, a.month_start, a.country_code::text)
      = (e.work_id, e.platform_id, e.measure_id, e.month_start, e.country_code::text)
  WHERE a.work_id IS NULL OR e.work_id IS NULL
    OR (e.value, e.span_months, e.requires_institution_coverage)
      IS DISTINCT FROM (a.value, a.span_months, a.requires_institution_coverage)
  UNION ALL
  SELECT 'metric_native_institution_month',
    CASE WHEN a.work_id IS NULL THEN 'missing' WHEN e.work_id IS NULL THEN 'unexpected'
      ELSE 'differing' END,
    COALESCE(e.work_id, a.work_id), COALESCE(e.platform_id, a.platform_id),
    COALESCE(e.measure_id, a.measure_id), COALESCE(e.month_start, a.month_start),
    COALESCE(e.institution_id, a.institution_id)::text
  FROM expected_institution e FULL JOIN metric_native_institution_month a
    ON (a.work_id, a.platform_id, a.measure_id, a.month_start, a.institution_id)
      = (e.work_id, e.platform_id, e.measure_id, e.month_start, e.institution_id)
  WHERE a.work_id IS NULL OR e.work_id IS NULL
    OR (e.value, e.span_months, e.requires_country_coverage)
      IS DISTINCT FROM (a.value, a.span_months, a.requires_country_coverage)
  UNION ALL
  SELECT 'metric_native_refusal',
    CASE WHEN a.work_id IS NULL THEN 'missing' WHEN e.work_id IS NULL THEN 'unexpected'
      ELSE 'differing' END,
    COALESCE(e.work_id, a.work_id), COALESCE(e.platform_id, a.platform_id),
    COALESCE(e.measure_id, a.measure_id), COALESCE(e.period_start, a.period_start),
    COALESCE(e.period_end, a.period_end)::text
  FROM expected_refusal e FULL JOIN metric_native_refusal a
    ON (a.work_id, a.platform_id, a.measure_id, a.period_start, a.period_end)
      = (e.work_id, e.platform_id, e.measure_id, e.period_start, e.period_end)
  WHERE a.work_id IS NULL OR e.work_id IS NULL OR e.inconsistent IS DISTINCT FROM a.inconsistent)
SELECT
  count(*) FILTER (WHERE relation = 'metric_native_month' AND kind = 'missing') AS month_missing,
  count(*) FILTER (WHERE relation = 'metric_native_month' AND kind = 'unexpected') AS month_unexpected,
  count(*) FILTER (WHERE relation = 'metric_native_month' AND kind = 'differing') AS month_differing,
  count(*) FILTER (WHERE relation = 'metric_native_country_month' AND kind = 'missing') AS country_missing,
  count(*) FILTER (WHERE relation = 'metric_native_country_month' AND kind = 'unexpected') AS country_unexpected,
  count(*) FILTER (WHERE relation = 'metric_native_country_month' AND kind = 'differing') AS country_differing,
  count(*) FILTER (WHERE relation = 'metric_native_institution_month' AND kind = 'missing') AS institution_missing,
  count(*) FILTER (WHERE relation = 'metric_native_institution_month' AND kind = 'unexpected') AS institution_unexpected,
  count(*) FILTER (WHERE relation = 'metric_native_institution_month' AND kind = 'differing') AS institution_differing,
  count(*) FILTER (WHERE relation = 'metric_native_refusal' AND kind = 'missing') AS refusal_missing,
  count(*) FILTER (WHERE relation = 'metric_native_refusal' AND kind = 'unexpected') AS refusal_unexpected,
  count(*) FILTER (WHERE relation = 'metric_native_refusal' AND kind = 'differing') AS refusal_differing
FROM diff;
ROLLBACK;
