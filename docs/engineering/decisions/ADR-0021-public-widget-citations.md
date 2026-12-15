# ADR-0021 - Public widget citations read

Status: PROPOSED
Date: 2026-12-15
Decision owner: CTO
Programmes affected: Thoth Metrics (CITATIONS-01, WIDGET)
Repositories affected: `thoth`, `metrics-widget`; `infrastructure` at activation (server switch)
Supersedes in part: `ADR-0014` section 1 (one read), section 4.1, section 4.5 and section 4.6 (the "never truncates" sentence), only as they apply to citations, as set out in section 4
Superseded by: None

Decision: Thoth may serve one more bounded, read-only, work-level public read, `metricWidgetCitations`, to anonymous callers, for works whose publisher's package grants `METRICS_WIDGET`. It returns citation links to the work (third-party text), pages them, shares the uniform refusal of `ADR-0014`, and is off by default behind its own server switch.

Authority condition: this ADR becomes repository-authoritative only when this exact approved version has received independent exact-head review and is reachable from `develop`. It decides architecture only. It authorizes no implementation, deployment, release or activation.

---

## 1. Context

`ADR-0014` (repository-authoritative) decides that Thoth serves "one bounded, read-only, work-level Metrics read, `metricWidget`" to anonymous callers, with measures the registry marks public, a uniform refusal, no free text beyond labels, and a bounded read that never truncates.

The 3.0 widget is to show a book's citations. `metricCitations` needs the `METRICS_READ_SERVICE` role and the dashboard capability, so a browser without a login cannot call it. `metricWidget` has one root field, two process-wide slots and no paging, so a list of citing works cannot be added to it. The CTO chose on 2026-12-15 (design page, thoth-pub/thoth#1158): a Citations tab with a total, citing works by year and a list that loads 20 at a time, newest first, no CSV, following the existing chapter selector.

A second public operation, a new class of data (third-party free text), and paging each fall outside `ADR-0014`. `docs/engineering/decisions/README.md` requires a superseding ADR for that.

## 2. Options considered

- A. A new public query `metricWidgetCitations` (chosen).
- B. A `citations` field on `metricWidget`: no paging, breaks the one-root-field rule and the 10 s deadline, so it serves a count only.
- C. A server route holding a service token: the rejected shape of `ADR-0014` option A.

## 3. Decision

1. Thoth serves `metricWidgetCitations` to anonymous callers through the public GraphQL API, for works whose publisher holds `METRICS_WIDGET` (`ADR-0014` section 4.2 is unchanged and covers it). No role, no credential.
2. Scope: one work named by DOI and, optionally, listed child works of the same work and publisher. Omitted child works mean the work only (unlike `metricWidget`).
3. Data served: summary (link count, year histogram, oldest refresh time) on the first page, then a keyset-paged list of citing works, newest first, at most 50 per page. Per link: title, DOI, type, year, date, venue, at most five author names with the author total, an `https:` URL or none, the cited work's DOI and title, a list key. Not served: source name or ids, first-seen time, reported counts, matched, unconfirmed or not-found state.
4. All citing text is plain text from a third party. Thoth returns it bounded as stored, never as markup; consumers must render it as text and open only `https:` links.
5. Disclosure and refusals follow `ADR-0014` section 4.3: one uniform unavailable refusal for switch off, unknown work and a publisher without `METRICS_WIDGET`. A work with no links is a normal empty result.
6. Cost: separate from `metricWidget`'s two slots, one process-wide slot for this read, taken without waiting; the widget's per-statement timeout and 10 s deadline; one root field per request; aggregates only on the first page; at most 500 child works. A busy slot answers the widget's busy error, never the uniform refusal. Paging is a harvest path at 50 links per request. It is bounded by the activation gate of `ADR-0014` section 4.6 (edge rate limit), not by this read.
7. Server switch `THOTH_METRIC_WIDGET_CITATIONS`, default `OFF`. The read is served only when `THOTH_METRIC_WIDGET` and this switch are `ON`. `THOTH_METRIC_CITATIONS_SERVING` (dashboard) does not apply. Activation is a separate grant per environment.
8. Counts are never summed across sources; if more than one citing source holds data the read fails closed with the uniform refusal and an error-level log.
9. Work status: like `metricWidget`, any work status is served. A later status rule is a change to both reads.

## 4. What changes in `ADR-0014`

Section 1 and 4.1: a second public read exists. Section 4.5: a served field may be third-party free text (citing work metadata) in this read only; no other free text, no institution data. Section 4.6: this read pages by cursor and so does not return everything at once; it still never silently truncates (the page says whether more exist). Every other clause stands, including the uniform refusal and the activation rules.

## 5. Invariants

1. No credential in the widget; one enforcement point in Thoth.
2. No package or capability value to an anonymous caller.
3. Third-party text is returned bounded, plain and never logged.
4. The read is off by default; activation is its own grant.
5. Dashboard reads and their authorization are unchanged.

## 6. Implementation impact

None in this ADR. The read is stage T1 of `WIDGET-CITATIONS-01` (thoth-pub/thoth#1158, spec R2, review APPROVED), the widget tab is stage W1 in `metrics-widget`, the switch is I1. Contract text: `docs/metrics/contract-register.md` section 4.5.

## 7. Migration, rollout and rollback

No migration. Rollout: documentation only now; the read ships off. Rollback: switch off and restart; reversing the decision needs a further superseding ADR.

## 8. Validation

Spec review R1 (CHANGES REQUIRED, findings on ADR need, status, children, cost) and R2 (APPROVED) on #1158. This ADR's own independent exact-head review is pending.

## 9. Approval

Pending. The CTO approved the spec and this addendum stage on #1158 on 2026-12-15; approval of this exact text is a separate step.
