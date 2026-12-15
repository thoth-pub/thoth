# ADR-0021 - Public widget citations read

Status: PROPOSED
Date: 2026-12-15
Decision owner: CTO
Programmes affected: Thoth Metrics (CITATIONS-01, WIDGET)
Repositories affected: `thoth`, `metrics-widget`; `infrastructure` at activation (server switch)
Proposes to supersede in part: `ADR-0014`, only as it applies to citations: the Decision paragraph and section 4.1 (one read, measures only), section 4.2 (meaning of `METRICS_WIDGET`, extended), section 4.5 first and third bullets (measures only; listed state only), section 4.6 (one widget read per request; never truncates), and invariants 4 and 6, each as set out in section 4
Superseded by: None

Decision: Thoth may serve one more bounded, read-only, work-level public read, `metricWidgetCitations`, to anonymous callers, for works whose publisher's package grants `METRICS_WIDGET`. It returns citation links to the work (third-party text), pages them by cursor, shares the uniform refusal of `ADR-0014`, and is off by default behind its own server switch.

Authority condition: this ADR becomes repository-authoritative only when this exact approved version has received independent exact-head review and is reachable from `develop`. It decides architecture only. It authorizes no implementation, schema change, migration, deployment, release or activation.

---

## 1. Context and decision drivers

`ADR-0014` (repository-authoritative) decides that Thoth serves "one bounded, read-only, work-level Metrics read, `metricWidget`" to anonymous callers. Section 4.1 says it serves only measures the registry marks public; section 4.5 limits the state it serves to listed coverage facts; section 4.6 bounds it per process, per statement and per request, with one widget read per HTTP request, and it never truncates (invariants 4 and 6).

The 3.0 widget is to show a book's citations. `metricCitations` needs the `METRICS_READ_SERVICE` role and the dashboard capability, so a browser without a login cannot call it. `metricWidget` has one root field, two process-wide slots and no paging, so a list of citing works cannot be added to it. The CTO chose on 2026-12-15 (thoth-pub/thoth#1158): a Citations tab with a total, citing works by year and a list that loads 20 at a time, newest first, no CSV, following the existing chapter selector.

Drivers: the widget can never hold a credential; one authorization point in Thoth; the widget read must stay available when citations are busy; third-party text must not reach a page unbounded; the first widget switch-on must not publish citations.

A second public operation, citation links that are not measures, one extra published timestamp, and paging each fall outside `ADR-0014`, whose clauses name them. `docs/engineering/decisions/README.md` requires a superseding ADR for that.

## 2. Options considered

- A. A new public query `metricWidgetCitations` (chosen).
- B. A `citations` field on `metricWidget`: it cannot page, breaks the one-root-field rule and the 10 s deadline, so it would serve a count only.
- C. A server route holding a service token: it fails for the reason `ADR-0014` rejects its option A. The route is itself an anonymous endpoint, and it adds a deployed service and a long-lived secret, with its own bounds to enforce, for no change in who can read.

## 3. Decision

1. Thoth serves `metricWidgetCitations` to anonymous callers through the public GraphQL API, for works whose publisher holds `METRICS_WIDGET`. No role, no credential. This ADR extends the meaning of `METRICS_WIDGET` in `ADR-0014` section 4.2 to this read, and extends the carve-out from `ADR-0001` sections 4.4 and 4.5 that `ADR-0014` makes for widget metrics to it. `package-capability-matrix.md` row `METRICS_WIDGET` is amended on approval to say "bounded, public, work-level widget metrics and citations".
2. Scope: one work named by DOI and, optionally, listed child works of the same work and publisher. Omitted child works mean the work only (unlike `metricWidget`). A listed work that is not such a child, including a child of another publisher, is refused with the one non-child input error, which discloses entitlement as `ADR-0014` section 4.3 already accepts.
3. Data served: a summary (link count, year histogram, oldest completed refresh time `lastRefreshedAt`) on the first page only, then a keyset-paged list of citing works, newest first, at most 50 per page. Per link: title, DOI, type, year, date, venue, at most five author names with the author total, an `https:` URL or none, the cited work's DOI and title, and a list key. Not served: source name or ids, first-seen time, reported counts, matched, unconfirmed or not-found state. Authors beyond five are truncated and the total is kept; this is the only truncation, and it is disclosed by the total.
4. All citing text is plain text from a third party. Thoth returns it bounded as stored, never as markup, and never logs it; consumers must render it as text and open only `https:` links.
5. Disclosure and refusals follow `ADR-0014` section 4.3: one uniform unavailable refusal for switch off, unknown work and a publisher without `METRICS_WIDGET`. A work with no links is a normal empty result.
6. Cost: one process-wide slot for this read, separate from `metricWidget`'s two, taken without waiting; the widget's per-statement timeout and 10 s deadline; at most 500 child works, and a scope over that bound is refused, never cut. `metricWidget` and `metricWidgetCitations` share one per-request claim, in both orders, so a request holds one widget-family field; a request refused because this switch is `OFF` consumes no claim. A busy slot answers the widget's busy error, never the uniform refusal. A page never silently truncates: it says whether more exist.
7. Harvest bound: paging lets a client read all of a work's links at 50 per request. That is accepted, and bounded by the activation gate of `ADR-0014` section 4.6: the edge rate limit on the API hosts (about 12,500 requests per 5 minutes per address at today's production setting, so at most about 625,000 links per address per 5 minutes) and a named CTO waiver of the shared response cache, as D3 of WIDGET-PROD-01 did for `metricWidget`. Neither is waived by this ADR.
8. Server switch `THOTH_METRIC_WIDGET_CITATIONS`, default `OFF`. The read is served only when `THOTH_METRIC_WIDGET` and this switch are `ON`. `THOTH_METRIC_CITATIONS_SERVING` (dashboard) does not apply. Activation is a separate grant per environment and needs a recorded audit per entitled publisher (link counts only, no citing text recorded, no refusals), because `ADR-0014` section 4.5's audit covers measures only.
9. Counts are never summed across sources; if more than one citing source holds data the read fails closed with the uniform refusal and an error-level log with a distinct reason.
10. Work status: like `metricWidget`, any work status is served. This is the CTO's open point P1 on #1158: a later status rule would change both reads.

## 4. What changes in `ADR-0014`

- Decision paragraph and section 4.1 ("one ... read", "serves only measures"): a second public read exists, and it serves citation links, which are not measures. Nothing else is served beyond what `metricWidget` serves.
- Section 4.2: `METRICS_WIDGET` also covers this read (decision 1).
- Section 4.5 first bullet and invariant 4 ("only registry-public ... measures"): they continue to govern `metricWidget`. This read serves third-party citing-work metadata, listed in decision 3 and nothing else. No institution data.
- Section 4.5 third bullet ("the only import or configuration state served"): this read also serves `lastRefreshedAt`. Nothing else about import or configuration state.
- Section 4.6 and invariant 6 ("one widget read per HTTP request", "never truncates"): decisions 3 and 6 apply to this read: cursor paging, the author truncation with total kept, one shared per-request claim and a separate slot.
- Every other clause stands, including invariants 1, 2, 3, 5, 7 and 9, the uniform refusal and the activation rules.

## 5. Invariants

1. No credential in the widget; one enforcement point in Thoth.
2. No package or capability value to an anonymous caller.
3. Third-party text is returned bounded, plain and never logged.
4. The read is off by default; activation is its own grant.
5. Dashboard reads and their authorization are unchanged.
6. A busy citations read never makes `metricWidget` busy.

## 6. Implementation impact

This ADR's own change, documentation only (stage T0 of `WIDGET-CITATIONS-01`, PR #1159): this file, its `decision-register.md` row, `docs/metrics/contract-register.md` section 4.5, and, after approval, the `ADR-0014` header line "Superseded in part by" with a register note (as `ADR-0014` did for `ADR-0001`), the `package-capability-matrix.md` row and a `docs/metrics/decisions.md` entry for the new switch.

Implementation (stage T1, thoth-pub/thoth#1158 spec R2), the widget tab (W1, `metrics-widget`) and the switch (I1, `infrastructure`) are separately specified, reviewed and authorized.

## 7. Migration, rollout and rollback

No migration. Rollout: documentation only now; the read ships off. Rollback: switch off and restart; reversing the decision needs a further superseding ADR.

## 8. Validation

Spec review R1 (CHANGES REQUIRED) and R2 (APPROVED) on #1158. This ADR's independent exact-head review is pending.

## 9. Approval

Pending. The CTO approved the spec and this ADR stage on #1158 on 2026-12-15; approval of this exact text is a separate step.
