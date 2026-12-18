# Engineering Decision Register

Status: ACTIVE
Owner: CTO
Last updated: 2026-12-15

| ADR | Decision | Status | Programmes | Approval blocker |
|---|---|---|---|---|
| `ADR-0001` | Publisher package capability model | APPROVED | Publisher Services, Thoth Metrics, OAI-PMH | Satisfied - CTO approved the final package matrix, OASIS/OBELISK collection distinction and upgrade/downgrade/export semantics on 2026-07-28; independently reviewed PR [#772](https://github.com/thoth-pub/thoth/pull/772) merged into `develop` on 2026-07-29 as `b2c91ff25b95ab0e10a477ff21dbd4702f5db8d4`. Partly superseded by `ADR-0014` (2026-11-10): section 4.4 and section 4.5 as they apply to widget metrics, and the `METRICS_WIDGET` row of `package-capability-matrix.md`. `ADR-0017` (approved 2026-12-02, repository authority pending) supersedes in part its `OASIS` collection rules |
| `ADR-0002` | Distribution and metrics platform domain boundaries | APPROVED | Publisher Services, Thoth Metrics | Satisfied - CTO approved strict type separation and no initial cross-domain mapping on 2026-07-27 through PR [#769](https://github.com/thoth-pub/thoth/pull/769) |
| `ADR-0003` | Repository-authoritative Diesel schema contract | APPROVED AND REPOSITORY-AUTHORITATIVE | Shared Repository Controls, Publisher Services, Thoth Metrics | Satisfied - CTO selected Architecture A on 2026-08-05; recorded and implemented with its directly related cleanup by `THOTH-DB-CTRL-02` through PR [#778](https://github.com/thoth-pub/thoth/pull/778), which merged into `develop` as `37b802776ae6853affe19d90156f3c1e0654ebe3`, making `ADR-0003` repository-authoritative |
| `ADR-0004` | Distribution platform inventory | APPROVED AND REPOSITORY-AUTHORITATIVE | Publisher Services | Satisfied - the ADR-0004 and final `DistributionPlatform` inventory content at exact head `44e6f821535fbee56c830dd6eda237fc6d06fbfd` was independently reviewed under review `4881233664` (`APPROVED`) and explicitly approved by Javi, CTO, under review `4881279067` on 2026-08-07, together with the complete [evidence matrix](../../publisher-services/adr-01-evidence-matrix.md) and the approved [final inventory](../../publisher-services/platform-inventory.md). The approval-state head `82874c2bfb0c211198252e4f4a0b669d31e14836` received final independent exact-head review `4881832108` (`APPROVED`) and CTO merge authorization `4881847699`, and ADR-01 implementation PR [#783](https://github.com/thoth-pub/thoth/pull/783) merged into `develop` as `299b0eff3b9ac10cc0a3a7024ab311ddb135b7eb` on 2026-08-07T10:02:34Z, making `ADR-0004` repository-authoritative. `BE-02`'s ADR-01 dependency is satisfied; `BE-02` remains blocked and unauthorized pending its own approved bounded specification and explicit implementation authorization |
| `ADR-0005` | [Terminal merge evidence and non-recursive closeout](ADR-0005-terminal-merge-evidence.md) | APPROVED | Shared Engineering Control; all programmes using the AI-led delivery controls | Satisfied - CTO-approved Shared Engineering Control decision under [issue #786](https://github.com/thoth-pub/thoth/issues/786), 2026-08-07. Repository-authoritative when the exact approved ADR content is reachable from `develop`; the policy is not effective from an unmerged branch. Live independent-review, merge-authorization, CI and merge evidence is the GitHub pull-request record. Governs lifecycle evidence only: the GitHub review, authorization, CI and merge record is terminal task evidence; approval-state-only commits are prohibited when their sole purpose is copying GitHub review or approval metadata into repository files; no post-merge PR is required merely to record that a PR merged. Every substantive control is retained - exact-head review, no implementer self-approval, guarded merge, HIGH-risk and explicitly gated CTO merge authorization, separate production activation, and bounded PRs for material post-merge corrections. Documentation and control only; no runtime, schema, migration, API, workflow, settings or production effect |
| `ADR-0006` | [Request-scoped GraphQL batching and set-based child loading](ADR-0006-request-scoped-graphql-batching.md) | SUPERSEDED | Shared Thoth GraphQL / Backend Architecture; Publisher Services and Distribution Configuration; any programme resolving `thoth-api` GraphQL child fields | Superseded by `ADR-0007` (CTO approval 2026-08-11); the A2 look-ahead/store architecture and its batching-specific mutation-guard coupling are no longer the current batching direction, while the section 4.12.6 duplicate-mutation-execution finding remains a live, separately controlled concern. Historical approval record - the CTO explicitly approved the exact `ADR-0006` architecture merged through PR [#789](https://github.com/thoth-pub/thoth/pull/789) on 2026-08-08. Under the ADR authority rule, this decision is repository-authoritative when this approval-state content is reachable from `develop`; a branch carrying `APPROVED` is not authoritative before it merges. The approval covers the final F2 response-key-scoping architecture and the central mutation guard. It does **not** authorize [`THOTH-GQL-BATCH-01`](../ai-delivery/tasks/THOTH-GQL-BATCH-01.md) implementation, which remains `DRAFT` and `NOT AUTHORIZED`, nor either production activation. The ADR carries a **central mutation request guard** rejecting duplicate executable top-level mutation response keys, without which its mutation-isolation invariant does not hold on pinned Juniper. That guard changes the set of accepted GraphQL requests, so it was escalated for the CTO's own decision rather than treated as a consequence of the previously recorded direction; the 2026-08-08 approval covers it explicitly. It carries an explicit `OFF`/`OBSERVE`/`ENFORCE` lifecycle: the foundation would merge with the guard `OFF` and the loader store unavailable, so merge changes no production behaviour and adds no request-path overhead. **Both** `OFF -> OBSERVE` and `OBSERVE -> ENFORCE` require their own explicit CTO production activation approval, distinct from merge authorization and from each other, because in `OBSERVE`/`ENFORCE` the eligibility gate parses and selects an operation for **every** GraphQL request. Production activation is currently BLOCKED pending runtime-operations evidence (open control gap CG-13) and verified monitoring signals and activation thresholds |
| `ADR-0007` | [Conventional request-scoped GraphQL DataLoader and async resolver execution](ADR-0007-conventional-request-scoped-graphql-dataloader.md) | APPROVED | Shared Thoth GraphQL / Backend Architecture; Publisher Services and Distribution Configuration; Thoth Metrics; any programme resolving `thoth-api` GraphQL child fields | Satisfied - the CTO explicitly approved the exact `ADR-0007` architecture on 2026-08-11, following the independently reviewed `THOTH-GQL-DATALOADER-SPIKE-02` outcome (`APPROVED - B0 FEASIBLE`). `ADR-0007` supersedes `ADR-0006`: the shared batching architecture is the conventional request-scoped **non-cached DataLoader** on the pinned Juniper 0.16.x **async** execution path, with the binding loader-first adoption rule, `try_load`-only access, total batch functions, set-based SQL and the approved blocking Diesel boundary. Under the ADR authority rule, the decision is repository-authoritative only when the exact approved content is independently reviewed and reachable from `develop`; a branch carrying `APPROVED` is not authoritative before it merges. Architecture approval is **not** implementation authorization: no B0 foundation, BE-02 or Metrics implementation is authorized by the approval, and **no production activation of any kind is authorized**. The pinned-Juniper duplicate-top-level-mutation-execution finding is retained as a **separate** GraphQL execution concern whose eventual protection mechanism is dispositioned separately; the mutation guard is neither activated nor removed by this decision |
| `ADR-0008` | [Machine roles and durable job primitives](ADR-0008-machine-roles-and-durable-job-primitives.md) | APPROVED | Shared Engineering Control / Shared Backend Architecture; Publisher Services; Thoth Metrics; future affected programmes | CTO decision approved 2026-08-14. Machine/service authorization in `thoth` uses dedicated, **least-privilege, domain-specific** project roles; no generic `SERVICE`/`MACHINE`/`WORKER`/`SERVICE_ACCOUNT` catch-all role is established, an unscoped machine role is permitted only for a genuinely global workload, every machine role requires an explicit policy guard, an explicit authorization matrix and least privilege, and `SUPERUSER` authority does not automatically imply machine-role authority. That `SUPERUSER`/machine-role boundary is the whole of what `ADR-0008` decides about how roles relate: it states no general role-composition, role-aggregation or role-inheritance rule, leaving whether one machine role may imply or compose with another to the owning approved authorization matrix or to a later explicit architecture decision. Those requirements are the whole of the approved cross-programme machine-role rule: enumerated permitted-operation lists, enumerated forbidden-operation lists and separate provisioning/credential controls are **not** approved `ADR-0008` architecture, and apply only where existing repository, deployment or identity-provider controls or an adopting task's own approved specification independently require them; `ADR-0008` decides no provisioning mechanism, credential store, rotation policy or identity-provider arrangement. `DISSEMINATION_WORKER` is approved as a **Publisher-Services-specific** machine role for the BE-04/DIS-02 durable distribution workflow; its operation-level authorization matrix remains owned by the BE-04 specification, which still requires its own independent review and approval. Exactly seven durable-job and concurrency conventions are approved — PostgreSQL durability, explicit state machines, database uniqueness, leases, claim tokens, deterministic idempotency and `FOR UPDATE SKIP LOCKED` where justified — as shared **conventions**, creating neither a shared generic job framework nor a reusable cross-programme job API: an approved convention is not a mandatory mechanism, and `SKIP LOCKED` in particular must still be justified by the adopting task. Other concurrency or retry mechanisms remain governed by existing repository controls and the adopting task's own approved specification; they are not approved here as additional cross-programme conventions. BE-04's `distribution_job`, `distribution_job_target` and `distribution_job_attempt` tables, Rust domain types and lifecycle APIs remain **programme-local** and must not be reused by Metrics or another programme by analogy; a future reusable generic job or queue abstraction requires its own explicit cross-programme ADR before implementation. Approved Decision 5 is that this ruling must be recorded in a shared repository ADR before `BE-04` implementation is authorized; separately, and as an existing repository-process control rather than approved decision content, repository authority requires independent exact-head review and merge of the exact approved content into `develop`, and a branch carrying `APPROVED` is not authoritative before it merges. **No implementation authorization follows automatically**: this decision authorizes no runtime, `policy.rs`, machine-role-creation, identity-provider, provisioning, migration, `schema.rs`, GraphQL, worker-deployment, job-creation, deployment or production action. It must be repository-authoritative before `BE-04` implementation may be authorized, and that is a necessary and not a sufficient condition; `BE-04` implementation and Thoth Metrics `WP5` implementation both remain unauthorized, and `WP5` remains `CRITICAL` and `BLOCKED` under WP4 and its own approved bounded slice specifications. Partly superseded by `ADR-0012`, only where this decision denies a reusable cross-programme job framework/API: the final shared-framework prohibition in section 3.3, section 3.4's programme-local-only ownership rule, section 5.1 item 6, section 5.2 item 6 and rejected alternative D. Section 3.5 is satisfied by `ADR-0012`, not superseded; section 3.3's approved convention list, its `approved primitive != mandatory mechanism` rule, and all machine-role, least-privilege and `SUPERUSER` separation rules remain binding |
| `ADR-0009` | [Programme-integration branch namespace](ADR-0009-programme-integration-branch-namespace.md) | APPROVED | Shared Engineering Control; Thoth Metrics; any programme adopting the shared programme-integration workflow | CTO decision approved 2026-08-26 under [issue #837](https://github.com/thoth-pub/thoth/issues/837) (comment `5426997804`), following independent review round 1 `CHANGES REQUIRED` (`5426849829`) and the fresh amended review `APPROVED` (`5426855358`). Programme integration branches remain `feature/<programme>`; `PROGRAMME_INTEGRATION` slice branches are **siblings** spelled `feature/<programme>--<slice>`; `--` is the reserved programme/slice separator and may not appear inside a governed identifier; governed programme, area, slice and task identifiers are non-empty single Git path segments; `STANDARD` task branches remain `feature/<area>/<task>`; and a symmetric fail-closed live namespace preflight is required before any governed ref is created. The descendant form `feature/<programme>/<slice>` is rejected because Git cannot hold a ref and a ref namespace at the same path, which is the exact HTTP 422 failure that blocked #836; the single-hyphen form `feature/<programme>-<slice>` is rejected because `-` is not reserved and recreates the live `metrics` / `metrics-control` collision class. Existing branches are not renamed, deleted or moved, and historical lifecycle evidence is not rewritten. Documentation and control only: no runtime, schema, migration, API, auth, workflow, settings or production effect. Under the repository's existing process controls the decision is repository-authoritative only when this `APPROVED` content receives independent exact-head review and is reachable from `develop`; a branch carrying `APPROVED` is **not** authoritative before it merges. Decision approval is not merge authorization and is not implementation authorization for any consumer: `MET-WP1-01` [#836](https://github.com/thoth-pub/thoth/issues/836) remains HOLD and does not resume from this approval or from merge alone — it requires its own task-specific amendment to `feature/metrics--wp1-registry-foundation`, fresh HOLD-sensitive verification, fresh required review and fresh bounded implementation authorization |
| `ADR-0010` | [Staff Operations Console and canonical publisher-service operations](ADR-0010-staff-operations-console.md) | APPROVED | Staff Operations Console; Publisher Services and Distribution Configuration; OAI-PMH; Thoth Metrics; shared backend/authorization architecture | Satisfied - Javi, CTO approved the exact written decision on 2026-08-28, and the independently reviewed decision was merged into `develop` through PR [#847](https://github.com/thoth-pub/thoth/pull/847) under programme issue [#846](https://github.com/thoth-pub/thoth/issues/846). Implementation remains separately gated: the decision authorizes no implementation, migration, provider/runtime action, external write, replay, deployment, release or production activation, and every adopting task still requires its own specification, independent review and explicit authorization. Partly superseded by `ADR-0012`, only where invariant 15 and section 7.2 assume `distribution_job*` remains the long-term Publisher Services execution source, and where section 4.4's sentence "ADR-0008 therefore remains fully binding." says ADR-0008 remains fully binding without `ADR-0012`'s later shared-framework exception. Section 4.4's rule that `ServiceOperation` is not itself a queue/framework/executor API, and the rest of this decision, remain binding. |
| `ADR-0011` | [Preserve established repository release branch names](ADR-0011-preserve-established-release-branch-names.md) | APPROVED | Shared Engineering Control; Thoth Metrics; Publisher Services and Distribution Configuration; any programme using the shared branch-topology controls | CTO decision approved 2026-09-09 under [issue #897](https://github.com/thoth-pub/thoth/issues/897) (comment `5604021690`), following Specification Amendment 1 (`5603738964`) and independent specification review `APPROVED` (`5603985920`); bounded implementation authorization is comment `5604141046`. Shared doctrine standardizes the **role** of the release branch, written `<release-branch>`, not whether it is spelled `main` or `master`. The conceptual flows become `feature/<area>/<task> -> <development-branch> -> <release-branch>` and `feature/<programme>--<slice> -> feature/<programme> -> <development-branch> -> <release-branch>`. Each repository's `<release-branch>` is its own verified established release/default branch: a repository established on `main` remains on `main`, one established on `master` remains on `master`, and neither name may be created, renamed, moved or substituted merely because another repository uses it. `thoth`'s own `develop -> master` flow is unchanged. Changing an established release branch requires a separately scoped repository-local decision justified by something other than naming consistency; development-branch normalization remains independent; and protections, CI, release automation, deployment and publication configuration bind to the verified repository release branch rather than a globally assumed spelling. Removing a rename from a `BR-` readiness task does **not** lower that task's risk, which must be reassessed from its remaining CI, provider, deployment, publishing and external-write effects. `ADR-0009` is unchanged in substance and historical lifecycle evidence is not rewritten. Documentation and control only: no runtime, schema, migration, API, auth, workflow, settings, provider or production effect, and no branch is created, deleted, renamed or moved. Under the repository's existing process controls the decision is repository-authoritative only when this `APPROVED` content receives independent exact-head review and is reachable from `develop`; a branch carrying `APPROVED` is **not** authoritative before it merges. Decision approval is not merge authorization and is not implementation authorization for any consumer: `BR-SPHINX-01` is the immediate consumer and must be re-specified against the authoritative policy, with its own review and authorization |
| `ADR-0012` | [Shared asynchronous event and job execution architecture](ADR-0012-shared-asynchronous-event-and-job-execution.md) | APPROVED (Amendment 14) | Shared Backend Architecture; Publisher Services and Distribution Configuration; Thoth Hosting; future asynchronous-work consumers | Satisfied - Javi, CTO approved the exact A14 + Revision-1 architecture content on **2026-10-29** under issue [#958](https://github.com/thoth-pub/thoth/issues/958), and the approved, independently reviewed Amendment 14 decision first reached `develop` through PR [#1006](https://github.com/thoth-pub/thoth/pull/1006), so ADR-0012 is repository-authoritative under the ADR authority rule. The CTO classified Amendment 14 a MATERIAL pre-authority correction, approved the exact original + Revision-1 specification only, and made independent findings F-01–F-08 mandatory acceptance; F-04 explicitly covers **all routed jobs**, not just coalescing kinds. Coalescing admission closes at committed first claim/start **or** an independently lawful terminal-before-first-claim transition or approved durable kind-policy closure, under one database-atomic attachment/claim/terminal/policy order. New undispositioned routes use only distinct legitimate executable successors; already attached immutable route dispositions require authorized truthful per-effect terminal accounting, separately authorized job-level replay/replacement and per-kind/per-route-revision count/oldest-age attention. Invariants 1–47 and all active A13 cases remain binding, with reconciled 8/42/46, new 48 and A14-T01–T34 future tests. ADR-0012 partly supersedes `ADR-0008` and `ADR-0010`, only to the exact boundaries in its header. The prior Amendment-13 ADR blob `69f9ec9017ffe39d865bbe3ae67522c6917dc857` was CTO-approved on **2026-10-20**; that and all earlier approval/review records are **historical exact-version evidence**. Because an approved ADR-0012 is repository-authoritative, a later material change needs a new superseding ADR. No runtime, migration, provider/IAM, downstream source, deployment, image publication, release or production activation is authorized, and every adopting task needs its own specification, independent review and explicit authorization. Partly superseded by `ADR-0015` (2026-11-13): the release composition of section 4.1 and section 8 item 1 (two releases, and the consumer contracts); section 4.3's precondition and section 9's Phase A to Phase B rule, which are extended to the release that carries the consumer's contract; section 9's rollout order and migration test matrix and section 11's single approval gate, which are partitioned; section 10's route-epoch rollback rules, which bind from Release R; and, narrowed by Property P and its rules, section 3.2's withdrawal-first order and first-observer provenance, invariant 43's withdrawal-first sentence, section 11's withdrawal-first race and detection items, `A13-T15`'s detector clause, `A13-T17`'s withdrawal-first race, `A13-T03`'s serializable schedule, and section 3.2's serializable and predicate-conflict mechanism options for routing-protocol members and event-emitting transactions. |
| `ADR-0013` | [Programme-integration reliance on approved decisions](ADR-0013-programme-integration-decision-reliance.md) | APPROVED | Shared Engineering Control; THOTH-ASYNC-01 as first intended opt-in consumer; future explicitly adopting programmes | CTO-approved decision dated 2026-09-30. Repository authority remains unchanged: an ADR is repository-authoritative only under its normal authority condition, including reachability from `develop`. ADR-0013 defines a narrower, opt-in programme-integration reliance state for one exact `APPROVED` and independently reviewed ADR version only after that exact version is merged into an explicitly designated `feature/<programme>` integration branch. The mechanism is available only when ADR-0013 itself is `APPROVED`, independently reviewed and repository-authoritative, and the programme has explicitly opted in; existing programmes do not adopt it implicitly or retroactively; every relying task still needs its own specification, exact base, explicit authorization and independent review; cross-repository consumers require pinned preview/dependency evidence; and no migration execution, provider/IAM/runtime action, deployment, release or production activation is authorized by programme-local reliance. |
| `ADR-0014` | [Public, capability-gated widget metrics](ADR-0014-public-widget-metrics.md) | APPROVED | Thoth Metrics; Publisher Services (package capabilities) | Satisfied - Javi, CTO approved the exact ADR on 2026-11-10 under [issue #1008](https://github.com/thoth-pub/thoth/issues/1008). Thoth may serve the bounded, read-only, work-level `metricWidget` read to anonymous callers through the public GraphQL API for works whose publisher holds `METRICS_WIDGET`; a served response discloses that capability, and so that the package is `SPHINX` or `PYRAMID`, by design, and the unavailable refusal is uniform. Supersedes `ADR-0001` section 4.4 and section 4.5 for widget metrics only, and owns the `METRICS_WIDGET` row of `package-capability-matrix.md`; every other rule of `ADR-0001` is unchanged and dashboard reads stay protected. Under the ADR authority rule the decision is repository-authoritative only when this approved content is independently reviewed at the exact head and reachable from `develop`. Documentation only: it authorizes no implementation, schema change, migration, deployment, release or activation; `MET-WP4-WIDGET-01` ([issue #1007](https://github.com/thoth-pub/thoth/issues/1007)) is separately specified, reviewed and authorized, and ships inactive behind a server switch whose activation needs its own grant per environment |
| `ADR-0015` | [ADR-0012 release composition and withdrawal classification](ADR-0015-adr-0012-release-composition-and-withdrawal-classification.md) | APPROVED | Shared Backend Architecture (THOTH-ASYNC-01); Publisher Services and Distribution Configuration; Thoth Hosting; future asynchronous-work consumers | Satisfied - Javi, CTO approved the exact ADR content on 2026-11-13 under [issue #1026](https://github.com/thoth-pub/thoth/issues/1026), through the PR-first staged sequence (Route B). It delivers the shared engine of `ADR-0012` in two releases: Release N, the job engine, and Release R, events, logical routes and coalescing, which must be deployed before the first route is registered or the first coalescing kind activates. It binds Release R to Property P, a new strand-safety requirement: a revision withdrawal or route retirement decides strand safety only after every committed event that could be an in-epoch contract mismatch for the route has been classified. It records that the staff `ACCEPT_REGRESSION` resolution of the Release N engine is an "explicitly authorized historical replay/rollback operation" under `ADR-0012` section 3.3. It supersedes `ADR-0012` in part, only to the boundaries in its header; every other `ADR-0012` clause stays in force. Under the ADR authority rule the decision is repository-authoritative only when this approved version is independently reviewed at the exact head and reachable from `develop`. Documentation only: it authorizes no implementation, schema change, migration, release, deployment or activation |
| `ADR-0016` | [Retire the unused BE-04 job surface by removing its consumers](ADR-0016-retire-unused-be-04-job-consumers.md) | APPROVED | Shared Backend Architecture (THOTH-ASYNC-01); Publisher Services and Distribution Configuration | Satisfied - Javi, CTO approved the exact content at `430a907` on 2026-11-27 under [#957](https://github.com/thoth-pub/thoth/issues/957), after independent review (round 1 `CHANGES REQUIRED`, fixed) and a light re-check; content on `develop` via PR #1086. Removes the two released BE-04 consumers instead of migrating them; supersedes in part `ADR-0012` sections 4.2, 4.3 and Phase B. Documentation only: no runtime, schema, migration or production effect. |
| `ADR-0017` | [Metrics collection is independent of package](ADR-0017-metrics-collection-independent-of-package.md) | APPROVED | Thoth Metrics (collection, Sphinx); Publisher Services (package capabilities) | Javi, CTO approved the exact content on 2026-12-02 under [PR #1104](https://github.com/thoth-pub/thoth/pull/1104); repository authority pending independent exact-head review and merge into `develop`. Decides that `OASIS` holds `METRICS_COLLECT` (no other capability), so Thoth may collect and privately retain usage for every publisher whatever its package; serving, import and export stay gated by their own capabilities, a downgrade to `OASIS` keeps private collection, and no source account is created or enabled by the capability. Supersedes in part `ADR-0001`'s `OASIS` collection rules and the matching text of `package-capability-matrix.md`, from repository authority. Documentation only: it authorizes no implementation, source-account creation, driver run, deployment, release or activation; the one-line mapping change in `thoth-api` is a separate HIGH-risk stage |
| `ADR-0018` | [Thoth-managed identity administration](ADR-0018-thoth-managed-identity-administration.md) | APPROVED (Amendment 2) | Staff Operations Console; Shared Backend Architecture (authorization and the shared job engine); Publisher Services (package capabilities) | Javi, CTO approved the exact content on 2026-12-03 under [PR #1112](https://github.com/thoth-pub/thoth/pull/1112); amendment 1 (check results, invited-account exception, no domain changes) approved 2026-12-10, see section 11; amendment 2 (the service account's key does not expire) approved 2026-12-16, see section 12; repository authority pending independent exact-head review and merge into `develop`. Decides that publisher identity administration is a backend-owned Thoth capability: thoth-app calls GraphQL operations, and only Thoth's backend (the GraphQL API and the identity jobs of its worker) calls ZITADEL's management APIs, with a dedicated service account, its own audit record and one package-to-role matrix that is kept in sync and enforced at authorization; ZITADEL stays the only store of users and grants. Documentation only; authorizes no implementation, ZITADEL write, credential, infrastructure change or deployment. |
| `ADR-0021` | [Public widget citations read](ADR-0021-public-widget-citations.md) | PROPOSED | Thoth Metrics (CITATIONS-01, WIDGET) | Awaiting CTO approval of the exact text and independent exact-head review. Adds a second bounded public read, `metricWidgetCitations`, for works whose publisher holds `METRICS_WIDGET`, with third-party text, cursor paging, its own slot and an `OFF` switch. Proposes to supersede in part `ADR-0014` (Decision paragraph, sections 4.1, 4.2, 4.5, 4.6 and invariants 4 and 6) for citations only. Documentation only: it authorizes no implementation, schema change, migration, deployment, release or activation; stage T1 of [#1158](https://github.com/thoth-pub/thoth/issues/1158) is separate. |

## Merge and implementation rules

These ADRs may be committed as part of the engineering-control foundation while `PROPOSED`.

By default, no implementation task may rely on an ADR until:

1. the CTO explicitly approves the relevant decision;
2. the ADR status is changed to `APPROVED`;
3. the approval date and approver are recorded;
4. the changed ADR receives independent review;
5. the approved version is merged into `develop`.

A controlled exception exists only when ADR-0013 itself is `APPROVED`,
independently reviewed and repository-authoritative, and a programme has
explicitly opted into its programme-integration reliance mechanism. Under that
exception, a separately authorized task inside the designated
`feature/<programme>` integration line may rely on one exact `APPROVED`,
independently reviewed ADR version after that exact version is merged into the
designated programme integration branch. Programme-integration reliance does
not make that ADR repository-authoritative, does not bind unrelated programmes
or normal `develop` work, and authorizes no production or provider action.

Until ADR-0013 is `APPROVED`, independently reviewed and
repository-authoritative, the exception is unavailable and the default
five-step rule above is unchanged.

## Approval sequence

The ADR-0001 approval-and-merge gate is satisfied. The independently reviewed
approval PR [#772](https://github.com/thoth-pub/thoth/pull/772) merged into
`develop` on 2026-07-29 as
`b2c91ff25b95ab0e10a477ff21dbd4702f5db8d4`.

The following work no longer waits on ADR-0001 approval or merge, but remains
subject to its own approved bounded specification, dependencies, review,
migration, rollout and activation controls:

- Publisher Services `BE-01`;
- metrics entitlement implementation;
- protected metrics serving;
- OAI package-gating implementation.

Approve `ADR-0002` before:

- Publisher Services `BE-02`;
- Thoth Metrics platform-registry implementation;
- any shared platform abstraction or mapping.

`ADR-0004` records the approved `DistributionPlatform` inventory produced by
ADR-01.

The decision and final inventory content were independently reviewed at exact
head `44e6f821535fbee56c830dd6eda237fc6d06fbfd` under review `4881233664`
(`APPROVED`) and explicitly approved by Javi, CTO, under review `4881279067`
on 2026-08-07. The approved inventory in
[`platform-inventory.md`](../../publisher-services/platform-inventory.md) is
exactly that reviewed content.

The bounded approval-state recording was carried by PR
[#783](https://github.com/thoth-pub/thoth/pull/783) at head
`82874c2bfb0c211198252e4f4a0b669d31e14836`, which received final independent
exact-head review `4881832108` (`APPROVED`) and CTO merge authorization
`4881847699`. The approved decision became repository-authoritative when PR
#783 merged into `develop` as `299b0eff3b9ac10cc0a3a7024ab311ddb135b7eb` on
2026-08-07T10:02:34Z. Post-merge control closeout is recorded by
[`ADR-01-CLOSEOUT-01`](../ai-delivery/tasks/ADR-01-CLOSEOUT-01.md).

Publisher Services `BE-02` may still not implement or finalize
`DistributionPlatform` from this decision. The ADR-01 dependency is
satisfied, but `BE-02` remains blocked and unauthorized: it requires its own
approved bounded specification and explicit implementation authorization from
the then-current exact `develop` head.

`ADR-0003` selects Architecture A: `thoth-api/src/schema.rs` is the
repository-authoritative, manually maintained Diesel schema contract, and the
Diesel CLI and root `diesel.toml` are retired from the supported workflow. The
CTO selected it on 2026-08-05 and authorized recording it with its directly
related cleanup in one PR. `THOTH-DB-CTRL-02` delivered the decision through PR
[#778](https://github.com/thoth-pub/thoth/pull/778), which merged into
`develop` as `37b802776ae6853affe19d90156f3c1e0654ebe3`; `ADR-0003` is
repository-authoritative.
`ADR-0003` supersedes the `THOTH-DB-CTRL-01` structural-synchronizer approach,
whose implementation PR
[#777](https://github.com/thoth-pub/thoth/pull/777) was closed unmerged.

`ADR-0005` adopts the terminal merge evidence rule for task lifecycle evidence
across programmes. The GitHub review, authorization, CI and merge record is
terminal evidence that a task merged, so no commit or pull request is created
solely to restate it, and approval-state-only commits are prohibited when their
sole purpose is copying that metadata into repository files. Committed control
documents state durable decisions and an authority condition rather than
transient pull-request status. The decision governs lifecycle evidence only: it
changes neither what must be reviewed nor who may approve, merge, deploy or
activate.

The CTO approved the decision under
[issue #786](https://github.com/thoth-pub/thoth/issues/786) on 2026-08-07. It is
delivered by [`CTRL-MERGE-01`](../ai-delivery/tasks/CTRL-MERGE-01.md).

The decision is repository-authoritative when the exact approved ADR content is
reachable from `develop`; it is not effective from an unmerged branch. Live
independent-review, merge-authorization, CI and merge evidence is the GitHub
pull-request record. It applies to tasks starting after the approved content
reaches `develop`; historical records are preserved as written and are not
rewritten to conform.

`ADR-0007` (CTO-approved 2026-08-11) supersedes `ADR-0006` and its
guard-coupled adoption ordering below. The current shared batching architecture
is the conventional request-scoped non-cached DataLoader on the pinned Juniper
async execution path; batching availability no longer depends on mutation-guard
mode or the `ENFORCE` activation chain, and `THOTH-GQL-BATCH-01` is no longer
the current implementation path. The `ADR-0006` narrative and dependency
sequence below are preserved as the historical record of the superseded
decision. The duplicate-mutation-execution finding and the mutation guard's
runtime disposition remain live, separately controlled concerns under
`ADR-0007` sections 4.13, 7.4 and 9.3.

`ADR-0006` proposes a shared Thoth GraphQL architecture: a request-scoped,
look-ahead-driven set-based prefetch mechanism on the GraphQL `Context`, so that
a child field on a list of parents can be resolved with a bounded number of
database statements instead of one per parent. It exists because
`thoth-api/AGENTS.md` section 6 requires new lists to avoid N+1 access and use
set-based SQL or batched loaders, while the repository provides no mechanism with
which a new field can comply. `BE-02` surfaced the gap and escalated it; the
concern is shared, not Publisher Services-specific.

The CTO selected request-scoped batching / set-based loading in principle, and
subsequently selected **uniform top-level-response-key scoping** as the
architecture direction for the mutation-payload boundary. Loader state is
therefore owned by one GraphQL request but partitioned by the current top-level
GraphQL response key, giving the store identity
`(top-level response key, loader identity, normalized load shape, parent key)`
uniformly for queries and mutation payloads. No loader entry crosses top-level
response-key scopes, so correctness does not depend on the executor serializing
top-level mutation fields, and no mutation resolver retrofit is required. The
scope is derived through one isolated pinned-Juniper compatibility shim, which
carries a revalidation obligation on any Juniper upgrade. The accepted cost is
that reuse no longer spans two top-level query response keys.

The CTO explicitly approved the exact ADR content merged through PR
[#789](https://github.com/thoth-pub/thoth/pull/789) on 2026-08-08, so the
architecture decision itself is made; that approval covers the final F2
architecture and the central mutation guard. The remaining gate is durable and
unchanged in kind: the approved state must receive independent exact-head review
and merge into `develop` before the decision becomes repository-authoritative.
The decision is repository-authoritative when it is `APPROVED` **and** the exact
approved content is reachable from `develop`; it is not effective from an
unmerged branch. Architecture approval is not implementation authorization and
is not production activation.

`ADR-0006` is delivered as a runtime foundation by
[`THOTH-GQL-BATCH-01`](../ai-delivery/tasks/THOTH-GQL-BATCH-01.md), which is
itself `DRAFT` and unauthorized. The dependency order is:

```text
ADR-0006 independently reviewed, CTO-approved and repository-authoritative
  -> THOTH-GQL-BATCH-01 implementation separately authorized
  -> THOTH-GQL-BATCH-01 implemented, independently reviewed,
     CTO merge-authorized and merged
       (merged state: guard mode OFF, loader store unavailable,
        production request acceptance unchanged. Merging deploys
        nothing: the deployed production release predates this work
        and is PRE-GUARD, with no guard mode at all -- established
        by repository release-code evidence and scoped deployment
        metadata together, not by either alone)
  -> runtime-operations evidence for mode control verified
     (control gap CG-13, or a bounded successor, satisfied for this feature).
      This gate is NOT satisfied by documenting the mechanism. The bounded
      successors, none of which closes CG-13, are:
        THOTH-GQL-OPS-01  control record, provisional runbook and the
                          prerequisite specifications; terminates at
                          disposition C - BLOCKED, gate NOT SATISFIED.
                          Its delivered control record and PROVISIONAL
                          runbook live in docs/engineering/repository-map/
        THOTH-GQL-OPS-02  mode-control path, so the value can be consumed
                          at all. MERGED (PR #797): the production-applicable
                          `init` command now registers the guard argument, so
                          OFF/OBSERVE/ENFORCE are consumed, an absent value
                          yields OFF and an invalid value fails startup.
                          Capability gap 1 is CLOSED in-repository. The mode
                          is now settable; it is not set, and nothing is
                          activated
        THOTH-GQL-OPS-03  mechanism proving the effective mode of every
                          serving instance. Capability gap 2 remains OPEN:
                          configured intent is still not proof of
                          process-effective mode, and no surface, log or
                          signal reports the mode a serving process actually
                          computed
        THOTH-GQL-OPS-04  fresh bounded verification and closure; the
                          earliest point at which this gate may be
                          satisfied, and only on evidence
      THOTH-GQL-OPS-03 and THOTH-GQL-OPS-04 are specified, DRAFT and
      implementation NOT AUTHORIZED, and neither of their reserved
      IMPLEMENTATION branches exists --
        feature/shared-architecture/graphql-guard-mode-fleet-verification
        feature/shared-architecture/graphql-runtime-ops-closure
      A THOTH-GQL-OPS-03-SPEC documentation branch does exist while its
      specification pull request is open; a specification branch is NOT an
      implementation branch and constitutes no implementation authorization.
      Specifying a task is not delivering it, and a specification for a
      verifier is not a verified fleet.
      THOTH-GQL-OPS-02 merging closed one capability gap and closed no gate:
      CG-13 remains OPEN, the runtime-operations gate remains NOT SATISFIED,
      the mode-transition runbook remains PROVISIONAL, and both activations
      remain unauthorized
  -> service-health signals and activation thresholds verified
  -> preview/staging acceptance of the exact implementation candidate,
     including performance evidence and a rehearsed, timed rollback
  -> explicit CTO production activation approval for OFF -> OBSERVE
  -> explicit OBSERVE compatibility window completed
  -> compatibility AND operational evidence reviewed, with zero unresolved
     legitimate-client blockers and no service-health regression
  -> separate explicit CTO production activation approval for OBSERVE -> ENFORCE
  -> ENFORCE activated and required observation/acceptance evidence completed
  -> BE-02 specification amended on PR #788 to adopt the now-active mechanism
  -> fresh independent exact-head review of the BE-02 specification
  -> explicit CTO approval of the BE-02 specification
  -> fresh exact-develop verification
  -> separate CTO BE-02 implementation authorization
```

These are distinct gates and must not be conflated. In particular, **CTO merge
authorization is not production activation authorization**: the foundation merges
with the guard in `OFF`, and the transitions `OFF -> OBSERVE` and
`OBSERVE -> ENFORCE` **each** require their own explicit CTO production
activation approval. `OBSERVE` is itself HIGH-risk production behaviour — it
parses and selects an operation for every GraphQL request — so approving it does
not approve `ENFORCE`, and approving `ENFORCE` does not retroactively approve
`OBSERVE`.

Production activation is currently **BLOCKED**, independently of ADR approval or
merge readiness. Control gap **CG-13 — "Thoth runtime operations unmapped"**
leaves the mechanism for changing, propagating, verifying and rolling back the
mode value unestablished, and this repository holds no authoritative GraphQL
latency or error-rate baseline from which activation thresholds could be derived.
Neither blocks merging an inert `OFF` foundation; both block `OBSERVE`.

`BE-02` is a dependent of `THOTH-GQL-BATCH-01`, not a dependency of it, and is
not unblocked either by `ADR-0006` being drafted or by its being approved. Under
the conservative ordering the specification currently selects, `BE-02`
implementation authorization additionally waits for the batching foundation's
`ENFORCE` gate: the store is structurally unavailable outside `ENFORCE`, so an
adopting field would otherwise take its direct fallback while claiming N+1
compliance.
Existing child resolvers are not automatically migrated by
`THOTH-GQL-BATCH-01`; legacy remediation is evidence-led follow-up work under
`ADR-0006` section 10.

`ADR-0006` distinguishes two properties that must not be conflated. A
loader-backed field is **correct** on every path, because a direct per-parent
fallback always exists. It is **N+1 compliant** only where every material
list/fan-out path capable of producing N child queries is covered by a set-based
prefetch and that coverage is measured. The existence of a fallback is never, by
itself, compliance evidence. Each adopting task therefore owes an exact-base
fan-out path inventory, coverage of every material path or an explicit
escalation, and per-path statement-count evidence. For
`Publisher.distributionPlatforms` that inventory belongs to the `BE-02` adoption
task, not to `THOTH-GQL-BATCH-01`.

`ADR-0007` adopts the conventional request-scoped, non-cached DataLoader
architecture on the current pinned Juniper 0.16.x stack and makes async GraphQL
execution the supported model for loader-backed resolvers and general GraphQL
test execution. It retires `ADR-0006`'s look-ahead-prefetch/store architecture
and its batching-specific coupling to mutation-guard mode. The decision rests on
the two independently reviewed disposable B0 spikes
(`THOTH-GQL-DATALOADER-SPIKE-01`/`-02`, final review `APPROVED - B0 FEASIBLE`),
whose portable evidence bundle was transferred for inspection: bounded
set-based batch chunking at the configured maximum batch size, the loader-first
adoption rule replacing any universal sublinearity claim, `try_load`-only
access with total batch functions, GraphQL-visible error equivalence for both
existing direct-path error conventions, request-local loader lifecycle, genuine
non-caching with read-after-write freshness, byte-identical production SDL, and
a bounded async test-harness migration.

The CTO approved the exact `ADR-0007` content on 2026-08-11. The decision is
repository-authoritative when it is `APPROVED` **and** the exact approved
content is reachable from `develop`; it is not effective from an unmerged
branch. Live independent-review, merge-authorization, CI and merge evidence is
the GitHub pull-request record. Architecture approval is not implementation
authorization and is not production activation: the bounded B0 foundation task,
`BE-02` adoption and Metrics adoption each require their own approved
specification and explicit authorization from the then-current exact `develop`
head, and no mutation-guard mode transition (`OFF -> OBSERVE` or
`OBSERVE -> ENFORCE`) is authorized, required or removed by this decision. The
pinned-Juniper duplicate-top-level-mutation-execution defect remains a separate
production-safety concern with its own future disposition; PR #799 / OPS-03
remain frozen and are neither a prerequisite for nor unblocked by `ADR-0007`.

`ADR-0008` settles the cross-programme machine-role and durable-job questions
that Publisher Services and Thoth Metrics reached independently: the BE-04
durable distribution-job design needs a non-human caller, and Metrics `WP5 -
Service auth and entitlements` lists a "role decision" as its first blocking
dependency, over the same crate, the same `policy.rs`, the same `Role` enum and
the same ZITADEL project. At the ADR's verification base, repository policy
defines no role as a dedicated machine/service role, so whichever programme
landed first would have set the precedent for the other by delivery order rather
than by decision.

The CTO approved five decisions on 2026-08-14. Machine authorization is
domain-specific and least-privilege, with no generic catch-all machine role;
`DISSEMINATION_WORKER` is Publisher-Services-specific and settles nothing for
Metrics; the seven listed durable-job conventions are conventions rather than a
framework; BE-04's job tables, domain types and lifecycle APIs stay
programme-local, and a future generic cross-programme job or queue abstraction
needs its own ADR; and the ruling must be recorded in a shared repository ADR
before `BE-04` implementation is authorized.

Separately from those five decisions, and under the repository's existing process
controls, the record is repository-authoritative when it is `APPROVED` **and** the
exact approved content is independently reviewed and reachable from `develop`; it
is not effective from an unmerged branch. Live independent-review,
merge-authorization, CI and merge evidence is the GitHub pull-request record.
Architecture approval is not implementation authorization: `ADR-0008` must be
repository-authoritative before `BE-04` implementation may be authorized, which
is a necessary and not a sufficient condition, and the `BE-04` specification
candidate is not approved by `ADR-0008`. `BE-04` implementation, Thoth Metrics
`WP5` implementation, machine-role creation, role provisioning,
identity-provider change, worker deployment, durable job creation and every
production action all remain unauthorized.

`ADR-0009` corrects the shared programme-integration branch namespace. Merged
doctrine prescribed the slice branch as a descendant of the integration branch,
`feature/<programme>/<slice>`, which cannot be created while
`feature/<programme>` exists: Git stores a branch at `refs/heads/<name>`, and one
path cannot be both a ref and a ref namespace. That is the exact HTTP 422
`Reference update failed` that blocked `MET-WP1-01`
[#836](https://github.com/thoth-pub/thoth/issues/836). The approved grammar makes
the slice a sibling, `feature/<programme>--<slice>`, with `--` reserved as the
programme/slice separator, keeps `STANDARD` task branches at
`feature/<area>/<task>`, and requires a symmetric fail-closed live namespace
preflight before any governed ref is created.

The CTO approved the decision under
[issue #837](https://github.com/thoth-pub/thoth/issues/837) on 2026-08-26. It is
delivered by `CTRL-BRANCH-NAMESPACE-01`. The decision is repository-authoritative
when the exact approved content is independently reviewed at its exact head and
reachable from `develop`; it is not effective from an unmerged branch. Live
independent-review, merge-authorization, CI and merge evidence is the GitHub
pull-request record.

`ADR-0009` standardizes the repository ref spelling of programme slices. It does
**not** amend the substantive Thoth Metrics architecture: each affected
repository still owns its own `feature/metrics` integration branch, focused
children are still created from it and merged back into it, and they still do
not target `develop` directly. It creates no branch. `feature/metrics` is not
renamed, deleted or moved, existing valid branches are untouched, and historical
lifecycle evidence is preserved as written rather than rewritten to the new
spelling. #836 remains HOLD and does not resume from this approval or from merge
alone.

`ADR-0011` separates the release branch's **role** from its spelling. The shared
target policy previously standardized every managed repository on
`develop -> master`, which classified every repository legitimately established
on `main` as requiring release-branch normalization. That normalization would
have created `master`, switched GitHub defaults, re-pointed protections, CI
filters, Vercel production routing and package publication in eight
repositories, several of them at HIGH risk, purely to standardize a name.

The approved decision writes the role as `<release-branch>`, resolves it from
each repository's own verified live state, and preserves what is already
established: `main` stays `main` in `thoth-app`, `thoth-dissemination`,
`thoth-sphinx`, `metrics-dashboard`, `metrics-widget`, `cc-license`,
`thoth-pyramid` and `thoth-strapi`; `master` stays `master` in `thoth`, the
standalone `thoth-client` and `baboon`. Neither name may be created, renamed,
moved or substituted merely because another repository uses it, and changing an
established release branch requires a separately scoped repository-local
decision justified by something other than naming consistency.

The CTO approved the decision under
[issue #897](https://github.com/thoth-pub/thoth/issues/897) on 2026-09-09. It is
delivered by `CTRL-BRANCH-RELEASE-01`. The decision is repository-authoritative
when the exact approved content is independently reviewed at its exact head and
reachable from `develop`; it is not effective from an unmerged branch. Live
independent-review, merge-authorization, CI and merge evidence is the GitHub
pull-request record.

`ADR-0011` removes release-branch renaming from `BR-APP-01`, `BR-DIS-01`,
`BR-SPHINX-01`, `BR-DASH-01`, `BR-WIDGET-01` and `BR-LIC-01`. It does **not**
close those tasks, and it does not lower their risk: development-branch
normalization, branch protection, CI, provider routing, publication readiness
and external-write review remain exactly as they were, and each task's risk must
be reassessed from those remaining effects. It creates, deletes, renames and
moves no branch, changes no repository setting, and amends neither `ADR-0009`'s
programme/slice namespace grammar nor `thoth`'s own `develop -> master` release
flow. `BR-SPHINX-01` is the immediate consumer; it must be re-specified against
the authoritative policy and does not resume from this approval or from merge
alone.
