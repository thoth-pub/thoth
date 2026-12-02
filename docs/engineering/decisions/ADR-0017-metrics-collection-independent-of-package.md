# ADR-0017 - Metrics collection is independent of package

Status: PROPOSED
Date: 2026-12-02
Decision owner: CTO
Decision input: Javi, CTO, 2026-12-02 (recorded in the Sphinx collection thread): collect usage metrics for every publisher and platform where data exists, and approve letting `OASIS` publishers in.
Programmes affected: Thoth Metrics (collection, Sphinx); Publisher Services (package capabilities)
Repositories affected: `thoth` (documentation now; one mapping line, its tests and one GraphQL description in a separate stage); `thoth-sphinx` (no code change; operational provisioning only); `thoth-app` and `metrics-dashboard` (no change expected; the follow-on stage records that `effectiveCapabilities` for `OASIS` changes from empty to `METRICS_COLLECT` and that neither consumer treats `METRICS_COLLECT` as a serving or subscription signal)
Supersedes in part: `ADR-0001` section 4.2 (the `OASIS` row of the package mapping) and its statements that `OASIS` has no `METRICS_COLLECT` capability, and the `METRICS_COLLECT` row and `OASIS` rules of its normative appendix `package-capability-matrix.md` (section 3 `OASIS` row, the `OASIS` paragraph of section 4, the last bullet of section 7, the first checkbox of section 9, and the matching test bullet of section 8)
Superseded by: None

Decision: Thoth-managed collection of usage metrics does not depend on the publisher's package. All four packages, `OASIS` included, hold `METRICS_COLLECT`. Collected data stays private: serving, import and export remain gated by `METRICS_DASHBOARD`, `METRICS_WIDGET`, `METRICS_IMPORT` and `METRICS_OPERAS_EXPORT`, which `OASIS` and `OBELISK` do not hold. A publisher that upgrades finds its history already there. Collection still needs an explicit, enabled source account per publisher and platform, so no collection starts because of this decision. Every other rule of `ADR-0001` is unchanged.

Authority condition: this ADR becomes repository-authoritative only when this exact approved version has received independent exact-head review and is reachable from `develop`. It decides architecture only. It authorizes no implementation, schema change, migration, source-account creation, driver run, deployment, release or activation. The mapping change is a separate, separately authorized stage (section 7).

---

## 1. Context

`ADR-0001` (approved 2026-07-28, repository-authoritative) maps packages to six capabilities. `METRICS_COLLECT` means "Thoth-managed drivers may collect and retain canonical metrics when a source account and platform/measure configuration are enabled". The mapping gives it to `OBELISK`, `SPHINX` and `PYRAMID` and withholds it from `OASIS`. The matrix gave the reason as operational: Thoth distributed no `OASIS` files, so it had no managed `OASIS` usage source. It said this was current context, not a package rule.

That context has changed. Sphinx now collects from platforms (publisher websites through CloudFront logs, JSTOR, Project MUSE, Google Books, Internet Archive and others) where a publisher's titles are available whatever its package. The code enforces the old mapping:

- The package-to-capability mapping is code-derived (`thoth-api/src/model/publisher/mod.rs`, `OASIS_CAPABILITIES` is empty) and not stored.
- `METRICS_COLLECT` is checked when a source account is claimed (the metric ingestion lifecycle), at ingest and at citation write, with a recheck at the final boundary, as `ADR-0001` and matrix section 7 require. A publisher on `OASIS` is refused at each of them.
- Sphinx has no package gate of its own (a finding of the Sphinx collection thread; it is not verifiable from this repository). It claims through Thoth and logs `nothing-claimed` when Thoth offers nothing.
- `OBELISK` already collects privately. Reading what was collected needs `METRICS_DASHBOARD` (`metricDashboard`, `metricCitations`) or `METRICS_WIDGET` (`metricWidget`), which `OBELISK` lacks.
- So `OASIS` is the only package excluded. This also keeps out `OASIS` publishers whose titles sit on a platform that Thoth already collects (for example publishers with Google Books accounts).

Collection is cheap to do now and impossible to do later: a platform's own history is often available only for a limited period, and Thoth has no way to recover usage a source has stopped reporting. If a publisher upgrades after the data has gone, the upgrade shows an empty history.

## 2. Decision drivers

- Usage history cannot be recovered after the fact, so collecting early is the only way to make an upgrade valuable on day one.
- The decision to show data to a publisher is a separate and stronger decision than the decision to hold it, and the capabilities already separate the two.
- One authorization point: capability checks stay centralized in Thoth (`ADR-0001` invariant 1). A parallel allow-list in Sphinx or in operations would create a second one.
- Capability codes are stable API identifiers (matrix section 2). A change that adds a code or changes its meaning has a larger blast radius than one mapping line.
- Nothing may start collecting by accident: a capability must never create a source account or activate a schedule (matrix section 5).
- A downgrade must not destroy history (`ADR-0001`); an `OASIS` publisher's history must be handled the same way.
- Collected data about a publisher's titles that the publisher cannot yet read is a data-handling matter (section 4.5), not only a technical one.

## 3. Options considered

### Option A - Keep the mapping; collect only for `OBELISK`, `SPHINX` and `PYRAMID`

No change. `OASIS` publishers have no history on upgrade, however long their titles have been on a collected platform. Rejected: it defeats the purpose and keeps data out for a reason (no managed source) that no longer holds.

### Option B - Give `OASIS` `METRICS_COLLECT` (chosen)

One mapping line and its tests, no migration, no new code path. The only API-visible change is that `effectiveCapabilities` for an `OASIS` publisher reports `METRICS_COLLECT`, which it already does for `OBELISK`, and the description of the `OASIS` package value stops saying it has no capabilities. The same checks and the same final-boundary rechecks apply. Serving stays gated by the other capabilities.

- After this, all four packages hold `METRICS_COLLECT`, so the capability no longer separates packages. It stays as the single code-level switch that a later decision could withhold again from a package, and as the check that fails closed if a mapping is ever changed. Section 5 records this.

### Option C - Remove the `METRICS_COLLECT` check from collection

Collection no longer asks the package. Rejected: it removes the one enforced point, it contradicts `ADR-0001` invariant 1 and matrix section 5 ("it must check `METRICS_COLLECT` on the current package"), and a later wish to withhold collection from a package would need the check back.

### Option D - A new capability for retention (for example a retain-only code) held by every package

Rejected: capability codes are stable API identifiers, so a new one changes the GraphQL enum and every consumer and test of it, to get the same effect as Option B. It would also leave `METRICS_COLLECT` meaning something nobody could withhold.

### Option E - A per-publisher override flag

Rejected: a second authorization point, stored data to keep in step with the package, and a hidden path around the package model.

## 4. Decision

### 4.1 Meaning of `METRICS_COLLECT`

The meaning in `package-capability-matrix.md` section 2 is unchanged: Thoth-managed drivers may collect and retain canonical metrics when a source account and platform/measure configuration are enabled. It grants no right to read, import or export. This ADR changes who holds it, not what it means.

### 4.2 Mapping

`OASIS` holds `METRICS_COLLECT` and no other capability. The matrix section 3 row for `OASIS` becomes:

| Package | OAI_PMH | METRICS_COLLECT | METRICS_IMPORT | METRICS_DASHBOARD | METRICS_WIDGET | METRICS_OPERAS_EXPORT |
|---|---:|---:|---:|---:|---:|---:|
| OASIS | No | Yes | No | No | No | No |

The `OBELISK`, `SPHINX` and `PYRAMID` rows are unchanged. `OASIS` remains the non-null default.

### 4.3 Collected data is private

For a publisher without the serving capability, collected metrics are retained and never served: no dashboard, widget, citation read, export claim or CSV. The reads' existing capability checks are not changed. A publisher on `OASIS` sees none of its collected data, and a served response never reveals whether any exists. A package upgrade makes the retained canonical history readable as matrix section 6 already says: nothing is rewritten, and an upgrade to `SPHINX` or `PYRAMID` enables dashboard and widget access to it. Historical OPERAS export still needs its separate backfill.

### 4.4 Collection still needs explicit provisioning

The capability is permission, not instruction. Under matrix section 5, a capability never creates a source account, activates a schedule, enables a platform or bypasses work-level checks. For `OASIS` publishers this means:

- no source account exists or is enabled until a superuser provisions it for that publisher and platform;
- the CTO's go is required per platform, after a read-only census of which publishers have data on it (publisher by platform);
- a publisher is collected only where its titles are present on the platform and the usage is reported to Thoth under that platform's own terms;
- an `OASIS` publisher's accounts are enabled in the same way as any other, with the same drivers, quarantine and coverage rules (a day without data is not zero).

### 4.5 Conditions on collecting for a publisher that cannot yet read it

The CTO decides, before the first `OASIS` account is enabled on a platform, and records on the owning issue:

1. the terms and notice under which a publisher's usage is collected before it subscribes to serving, including what the publisher is told;
2. database capacity for the added history (the production database was raised to 40 GiB on 2026-12-01);
3. which dashboards list publishers, so that an `OASIS` publisher with collected data does not appear in a publisher list or filter it cannot read. This ADR requires that a publisher without a serving capability is never listed to others as having data. It does not decide each dashboard's list.

These are conditions on enabling an account and on deploying the mapping change (section 4.7). They do not block merge of this ADR.

### 4.7 Existing accounts: the mapping change is gated

Every existing publisher defaults to `OASIS`, and source accounts may already be enabled for some of them (for example on a shared platform source) and be refused today only by the package check. Deploying the mapping would make every such account claimable at once. So the follow-on stage must not be deployed until a read-only check (enabled source accounts joined to their publisher's package, counts and codes only) lists every enabled account of an `OASIS` publisher and each one either is disabled first or has the CTO's recorded go under section 4.4 and the section 4.5 records. The check's result is recorded on the owning issue before deployment.

### 4.6 Downgrade

The last bullet of matrix section 7 changes. Any package `-> OASIS` denies the five capabilities `OASIS` does not hold. It retains `METRICS_COLLECT`, so validly configured collection continues, as it does for `OBELISK`. Every downgrade still retains canonical history and leaves distribution assignments unchanged, and in-flight work still rechecks the relevant capability at its final boundary. Collection that must stop for a publisher (for example if the publisher leaves) stops by disabling its source accounts, which is an explicit operational step, not a package change.

## 5. Consequences

Positive:

- A publisher that upgrades finds its history, and platform data is no longer lost for a package reason.
- No new code path, API or migration: the same checks apply.
- Serving and export stay gated exactly as before.

Negative:

- Thoth holds usage for publishers that cannot read it; section 4.5 puts the terms for that on the CTO before any account is enabled.
- Database growth and collection load increase with each enabled account.
- `METRICS_COLLECT` no longer distinguishes packages. It remains the code point to withhold collection again.
- A collection failure for an `OASIS` publisher must not block that publisher's distribution, metadata or other services; the non-blocking rule of matrix section 4 now applies to it too.

Risks:

- Accounts enabled for the wrong publisher on a shared source. Sphinx claims the next enabled account of a whole source, not a planned one, so an `OASIS` account needs an operational check of the source's enabled accounts before each run.
- A publisher or platform enabled before its terms are settled; mitigated by section 4.4's per-platform go and section 4.5.

## 6. Invariants created by this decision

1. Every package holds `METRICS_COLLECT`; collection is checked against the current package's capabilities and not against package names.
2. A publisher whose package lacks a serving capability never has its collected data served, listed or exported, and `METRICS_COLLECT` is never read as a serving or subscription signal.
3. A capability never creates a source account, enables a platform or activates a schedule.
4. No source account of an `OASIS` publisher is claimable on a platform until the CTO's per-platform go and the section 4.5 records exist; the mapping change is not deployed before section 4.7's check.
5. A downgrade, to any package, retains canonical history; a downgrade never stops collection by itself.
6. Collection for any publisher is non-blocking for unrelated operations, and missing data is never zero.
7. Matrix section 5's final-boundary recheck of `METRICS_COLLECT` is unchanged in the code. With every package granting it, a package change can no longer make it fail; it still fails closed for a mapping change, and the recheck's tests move to a test-only mapping or capability stub that withholds it (section 7).

## 7. Implementation impact

This ADR's own change, documentation only:

- this file and its `decision-register.md` row; `ADR-0001`'s register row notes the partial supersession;
- `package-capability-matrix.md`: the normative owner line, section 3 (the `OASIS` row), the `OASIS` paragraph of section 4, the last bullet of section 7, the matching test bullet of section 8, and the first checkbox of section 9, with `ADR-0017` named as normative owner and approver of that row and of those rules, and `ADR-0001` remaining owner of the rest; `ADR-0001`'s approval does not cover that text;
- `ADR-0001`'s supersession header (a `Superseded in part by` entry naming this ADR) is a CTO-recorded factual clarification of `ADR-0001`'s prior approved blob, as with `ADR-0014`; it is not part of this PR.

Follow-on, separately specified, reviewed and authorized (HIGH risk; waits until this ADR is repository-authoritative):

- `thoth-api/src/model/publisher/mod.rs`: `OASIS_CAPABILITIES` takes `MetricsCollect`;
- tests of every package/capability pair, of the downgrade to `OASIS` (collection permitted, the other five denied) and of the final-boundary recheck;
- the tests that use `OASIS` as the "no `METRICS_COLLECT`" fixture, which move to a test-only mapping or another stub (`publisher/tests.rs`, `service_configuration_tests.rs`, the metric ingestion lifecycle tests, `metric_ingestion/tests.rs`, `metric_citation/write_tests.rs`), and the `OASIS` package value's GraphQL description ("Default package, with no publisher-service capabilities");
- the stale duplicate text: `docs/metrics/decisions.md` section 2, `docs/publisher-services/decisions.md`, and the `ADR-0001` lines that state the old rule (superseded in part by this ADR once approved: sections 4.2, 4.3, 5 and 7, the decision list and the test list), plus `docs/engineering/repository-map/contracts.md` and `control-gaps.md` if they repeat it;
- the changelog entry;
- section 4.7's pre-deploy check, before deployment.

Operations (not repository work): the read-only census, per-platform provisioning and enabling, owned by the Sphinx collection thread and governed by section 4.4.

## 8. Migration, rollout and rollback

Migration: none. The mapping is code-derived and no schema or data changes. Existing `OASIS` publishers gain the capability on deploy of the follow-on stage, and nothing is collected for them until accounts are enabled; because some accounts may already be enabled, the stage is not deployed before section 4.7's check.

Rollout: this ADR is documentation only and has no runtime effect. The follow-on stage rolls out as a normal release. Each platform's collection starts only by section 4.4's go.

Rollback of the decision requires a further superseding ADR. Rolling back the mapping change in code withholds collection from `OASIS` again, at the next claim and at the final-boundary recheck; it deletes nothing, and data already collected stays (`ADR-0001`). It does not stop a claim already in flight before that recheck, which fails closed at it.

## 9. Validation

- The mapping facts in section 1 were checked against `thoth-api/src/model/publisher/mod.rs`, the matrix and `ADR-0001`. The enforcement points (claim, ingest, citation write, final-boundary recheck) and Sphinx's lack of a package gate come from the Sphinx collection thread's findings and are for the independent review to confirm against the code.
- This ADR's independent exact-head review on its pull request.
- The follow-on stage's tests (section 7) are its own validation.

## 10. Approval

Status: PROPOSED. Approval is pending from Javi, CTO, the decision owner. Javi has approved collecting `OASIS` publishers and a read-only census (2026-12-02); this approves neither the exact text nor the mapping change. On approval, one bounded approval-state commit records `APPROVED`, the approver and the approval date in the ADR, and makes the matrix header, the section 9 checkbox and the register wording truthful. Repository authority follows only from independent exact-head review and merge into `develop`; the mapping stage may rely on this ADR only after that.
