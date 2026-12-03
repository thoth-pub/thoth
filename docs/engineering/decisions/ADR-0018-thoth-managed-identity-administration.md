# ADR-0018 - Thoth-managed identity administration

Status: PROPOSED
Date: 2026-12-03
Approved by: None
Approval date: None
Decision owner: CTO
Decision input: Javi, CTO, 2026-12-03 (recorded on issue [#1111](https://github.com/thoth-pub/thoth/issues/1111) and in the scope document it links): staff should manage publisher user accounts from thoth-app with a much simpler workflow, the ZITADEL structure stays as it is, and publishers should later manage their own users. His answers of the same day to the scope's open questions are recorded in section 4 where they decide something.
Programmes affected: Staff Operations Console; shared backend/authorization; Publisher Services (package capabilities)
Repositories affected: `thoth` (documentation now; the identity module, GraphQL operations, one migration and tests in later stages); `thoth-app` (Admin pages in later stages; no new credential and no authorization policy); `infrastructure` (one new secret and configuration for the GraphQL API task in a later stage)
Supersedes: None
Superseded by: None

Decision: Identity administration for publishers is a backend-owned Thoth capability. thoth-app calls GraphQL operations of Thoth's API; Thoth's API authorizes the caller, applies Thoth's rules and calls ZITADEL's management APIs with a dedicated service account that only the API holds. thoth-app never calls a ZITADEL management API and holds no ZITADEL management credential. ZITADEL stays the only store of users and role grants, and its structure does not change. Thoth records every identity change it makes in its own audit record, and keeps publisher role grants in step with one package-to-role matrix.

Authority condition: this ADR becomes repository-authoritative only when this exact version is `APPROVED`, has received independent exact-head review and is reachable from `develop`. It decides architecture only. It authorizes no implementation, schema change, migration execution, ZITADEL write, credential creation, infrastructure change, deployment or activation.

Live review, authorization and merge evidence: GitHub pull-request history of this file and issue #1111.

---

## 1. Context

Thoth authenticates with ZITADEL. The observed state, checked against the code on `develop` on 2026-12-03 unless marked otherwise:

- A publisher is linked to one ZITADEL organisation by `publisher.zitadel_id` (unique when set). Only a superuser may change it (`thoth-api/src/model/publisher/policy.rs`).
- Authorization reads project roles from the introspected token. A publisher-scoped role (`PUBLISHER_USER`, `PUBLISHER_ADMIN`, `WORK_LIFECYCLE`, `CDN_WRITE`) counts only for the organisation it was granted in, which Thoth matches to the publisher's `zitadel_id`. `SUPERUSER` and the machine roles of `ADR-0008` are unscoped (`thoth-api/src/policy.rs`).
- Thoth's API reaches ZITADEL only for token introspection, with the API application's key (`thoth-api-server/src/lib.rs`). It holds no credential that can change anything in ZITADEL. A ZITADEL management client exists only in the one-time CLI command `thoth zitadel setup` (`src/bin/commands/zitadel.rs`), which does not declare `WORK_LIFECYCLE` or `CDN_WRITE`.
- thoth-app signs users in through ZITADEL (OIDC), hands the session's access token to the browser, and the browser calls Thoth's GraphQL API. The scope that would let that token reach ZITADEL's management API is disabled (`thoth-app`: `src/shared/lib/auth/scopes.ts`). `/admin` is gated on `me.isSuperuser`.
- `ADR-0010` makes Thoth's API the authorization boundary for staff commands: they are backend-owned, audited and fail closed (section 4.7), and thoth-app must not hold a second authorization policy.
- Operational facts not verifiable from this repository, from the CTO and project records: one ZITADEL Cloud instance serves test and production; the organisation that owns Thoth holds two projects, one per environment; staff follow a written procedure.

That procedure is manual and spans two systems. For a new publisher with one user, staff create the publisher in thoth-app; create a ZITADEL organisation and set its email domain; copy the organisation ID into `publisher.zitadel_id`; grant the project to the organisation with the four publisher roles; create the user under a username rule; grant the user the right roles (with `CDN_WRITE` only for publishers on `OBELISK` or above, per the procedure); and write to the user. Giving an existing person a second publisher is a grant in that publisher's organisation, never a second account.

The problems are: rules held in staff memory, an ID copied by hand, easy duplicates, and no cross-publisher view. The ZITADEL console works one organisation at a time, and a person's home organisation differs from the publishers they can reach, so neither "who can access publisher X" nor "who can access several publishers" has a screen.

## 2. Decision drivers

- One authorization boundary. Who may manage whose access must be decided where every other Thoth permission is decided.
- A credential able to create organisations and users is the most powerful one in the system and must have the smallest exposure.
- An identity change must be attributable to the person who asked for it and to the publisher it concerned.
- ZITADEL can say who may manage users of an organisation. It cannot limit which role keys are granted, tie a role to a package, or forbid `SUPERUSER`.
- Setting up a publisher writes to two systems. It must survive an interruption without leaving a half-built publisher.
- Publisher self-management must be an extension of the same design, not a second one.
- The ZITADEL structure is not to change.

## 3. Options considered

### Option A - thoth-app calls ZITADEL directly with the staff member's own token

Staff would hold ZITADEL manager roles and a browser token valid for ZITADEL's management API. ZITADEL's own log would name the person. Rejected: it puts instance-level manager power in browser sessions, cannot apply Thoth's role rules or package rules, records nothing about the Thoth publisher, runs the two-system setup from a browser, and cannot extend to publishers without giving them manager roles in ZITADEL.

### Option B - thoth-app's server calls ZITADEL with a service credential

The Next.js server would hold the credential and decide who may use it. Rejected: that decision is a second authorization policy in thoth-app, which `ADR-0010` forbids; the credential would sit in a browser-facing application's environment; and audit and rules would live outside Thoth.

### Option C - Thoth's API calls ZITADEL with a service account (chosen)

thoth-app calls GraphQL operations. Thoth authorizes with its existing guards, applies its rules, calls ZITADEL and records the change.

### Option D - Thoth's API calls ZITADEL as the staff member (token exchange)

Thoth would exchange the caller's token so that ZITADEL's log names the person. Rejected: ZITADEL's token-exchange guide states that impersonated tokens cannot currently be used for the ZITADEL API (read 2026-12-03).

### Option E - A separate identity-administration service

Rejected for now: it adds a deployable and a second authorization implementation for a small surface. Section 4.2 keeps the module boundary that would let it be separated later.

## 4. Decision

### 4.1 Boundary

1. Every identity-administration operation is a GraphQL operation of Thoth's API.
2. thoth-app, and any other client, uses those operations only. No client other than Thoth's API calls a ZITADEL management API for publisher identity.
3. Sign-in and token introspection are unchanged.

### 4.2 The identity module

Thoth's API gains one module that owns every ZITADEL management call, behind an interface with a test double. No other code in Thoth calls ZITADEL's management APIs. The module is configured per deployment with the ZITADEL URL, its credential and the one project ID that deployment manages.

### 4.3 Service account

1. A dedicated ZITADEL machine user per environment, used for nothing else. Existing administrative machine users are not reused.
2. It authenticates with a key that expires and has a recorded rotation date, not a non-expiring token.
3. The credential is a secret of the GraphQL API task alone.
4. Creating organisations needs an instance-level manager role, and the instance is shared by test and production. The CTO accepted on 2026-12-03 that Thoth's API holds an instance-wide role. The role set is the smallest that the pre-implementation check of section 9 shows to be sufficient, and it is recorded on the stage issue.
5. The project-ID pin of section 4.2 limits what Thoth asks for. It is not a limit on the credential, so the test credential is protected as carefully as the production one.

### 4.4 System of record

1. ZITADEL is the only store of users, organisations and role grants. Thoth adds no user table and caches no identity data durably.
2. Thoth builds its directory by reading the role grants of its project and joining each organisation to a publisher through `zitadel_id`.
3. `publisher.zitadel_id` remains the only link between a publisher and its organisation.

### 4.5 Operations and authorization

Phase 1 operations require `SUPERUSER` (`require_superuser`), checked before any ZITADEL call:

- set up identity for a publisher: create the organisation, set its domain, grant the project with the publisher roles, store `zitadel_id`;
- invite a person to a publisher: reuse the account when the email already has one, otherwise create it in the publisher's organisation and send ZITADEL's invitation; then grant roles;
- change a person's role for a publisher; remove a person from a publisher;
- resend an invitation; deactivate or reactivate an account;
- delete an account; change an account's email; send a password reset; reset an account's second factors (included in phase 1 by the CTO on 2026-12-03);
- read the directory, one person, one publisher's access and its setup status.

Rules that hold for every caller:

1. Clients name a role preset, never a role key or a project ID. `USER` is `PUBLISHER_USER` and `WORK_LIFECYCLE`; `ADMIN` adds `PUBLISHER_ADMIN`. Package-dependent roles come from section 4.7.
2. `SUPERUSER` and the machine roles of `ADR-0008` are never granted, changed or removed through these operations.
3. Account-level operations (deactivate, delete, change email, password reset, second-factor reset) refuse to act on an account that holds `SUPERUSER` or a machine role, and delete also refuses the caller's own account.
4. Thoth never sets, receives or relays a password. A password reset asks ZITADEL to send its own message.
5. A second-factor reset and an account deletion require a staff reason, which is recorded.
6. ZITADEL's own invitation message is the only message sent to a new user (CTO, 2026-12-03). Thoth sends no email.

### 4.6 Audit

1. Thoth records every identity operation it performs: the acting user's ID, the action, the target user ID, the publisher, the roles before and after, the ZITADEL resource IDs, the outcome, the reason where one is required, and the time.
2. The record holds identifiers, not names or email addresses.
3. A record is written for a refused or failed operation as well as a successful one.
4. ZITADEL's event log keeps recording the same changes under the service account. The two are reconcilable by resource ID.

### 4.7 Package-to-role matrix

The CTO decided on 2026-12-03 that packages and the roles they allow are held in one matrix and kept in sync.

1. One code-derived matrix in Thoth states which publisher-scoped ZITADEL roles each package allows. It is separate from the capability codes of `ADR-0001`: a capability is a Thoth API entitlement, a role is a ZITADEL grant, and this ADR does not change `package-capability-matrix.md`.
2. Initial content: `PUBLISHER_USER`, `PUBLISHER_ADMIN` and `WORK_LIFECYCLE` on every package; `CDN_WRITE` on `OBELISK`, `SPHINX` and `PYRAMID`. The `CDN_WRITE` row restates the staff procedure and is for the CTO to confirm at content approval.
3. Every grant made under section 4.5 is computed from a preset and this matrix.
4. When a publisher's package changes, Thoth removes from its users the roles the new package does not allow and adds the ones it newly allows. The package change itself never waits for ZITADEL: if ZITADEL cannot be reached, the role sync is recorded as pending and retried until done.
5. A reconcile compares every publisher's project grant and user grants with the matrix, on a schedule and on demand, corrects differences and records each correction under section 4.6. It also covers a change to the matrix itself and edits made by hand in ZITADEL.
6. The reconcile never removes `SUPERUSER`, a machine role, or a grant outside the deployment's pinned project.

### 4.8 Consistency and failure

1. Each multi-step operation is written so that repeating it completes it: every step first checks whether its result exists. Setting up a publisher stores `zitadel_id` as soon as the organisation exists.
2. If ZITADEL cannot be reached, an operation fails with a clear error and changes nothing in Thoth, except as section 4.7 item 4 provides.
3. Thoth does not repair drift outside the reconcile of section 4.7.

### 4.9 Activation switch

The capability has a deployment switch with the modes `off`, `read` and `write`. A deployment without a configured credential behaves as `off`. Production starts at `off`.

### 4.10 Phase 2: publisher self-management

Decided in outline here so that phase 1 is built to extend to it; it is started only by a separate CTO go.

1. A user with `PUBLISHER_ADMIN` for a publisher may, for that publisher only: invite a person, change a person between `USER` and `ADMIN`, remove a person, and resend an invitation. The guard is `require_publisher_admin_for`.
2. A publisher admin may invite an address outside the publisher's email domain (CTO, 2026-12-03).
3. A publisher admin can never perform an account-level operation, set up a publisher, or see a person's other publishers. They see name, email, role and invitation state of people with access to their own publisher.
4. A publisher admin cannot remove or demote the last `ADMIN` of the publisher, or themselves.
5. An invitation returns the same result whether or not the address already had an account.
6. Invitations are rate limited per publisher.

### 4.11 API tokens: direction only

The CTO's direction of 2026-12-03, recorded so later work does not contradict it; it is not to be built under this ADR. A publisher admin creates a permanent API token for themselves and can revoke it; availability may depend on the package. A token is a ZITADEL service account in the publisher's organisation that carries at most its owner's roles for that publisher, is shown once, is never stored or logged by Thoth, and is revoked when its owner loses access. Building it needs its own specification and CTO go.

## 5. Consequences

Positive:

- Staff do routine identity work in thoth-app, with the rules applied by code.
- One directory answers who can access a publisher and who can access several.
- Every change is attributable to a person and a publisher.
- Publisher self-management is one more guard on the same operations.
- Role grants follow packages instead of drifting from them.

Negative:

- Thoth's API holds a credential with instance-wide power in ZITADEL, on an instance shared by test and production (accepted, section 4.3).
- Thoth's API gains an outbound dependency for these operations and a scheduled reconcile.
- ZITADEL's own log attributes changes to a service account; attribution to a person exists only in Thoth's record.
- Changes made by hand in ZITADEL can now be reverted by the reconcile, so staff must make publisher role changes through Thoth once `write` is on.

## 6. Invariants created by this decision

1. No client other than Thoth's API calls a ZITADEL management API for publisher identity.
2. The ZITADEL management credential exists only in the GraphQL API task's secret.
3. Every identity operation is authorized by Thoth's policy layer before any ZITADEL call, and denied means nothing was sent.
4. No operation of this capability grants, changes or removes `SUPERUSER` or a machine role.
5. Role keys and project IDs are never client input.
6. Every identity operation, successful or not, is in Thoth's audit record.
7. ZITADEL remains the only store of users and grants; Thoth stores no names, emails, passwords or tokens for this capability.
8. A deployment acts only on the project it is pinned to.
9. A publisher-scoped caller can never act on another publisher or on an account as a whole.

## 7. Implementation impact

This ADR's own change, documentation only: this file and its `decision-register.md` row.

Follow-on stages, each separately specified, reviewed and authorized:

- a pre-implementation check against the test project (section 9);
- `thoth`: the identity module and read operations with the switch; then the audit migration, the write operations, the matrix and the reconcile. HIGH risk (auth/security, migration, external writes): escalated review and CTO merge approval;
- `infrastructure`: the secret, the project ID and the switch for the GraphQL API task. HIGH risk (provider configuration);
- `thoth-app`: Admin directory, person and publisher access pages, then the action forms and audit view;
- `thoth zitadel setup`: declare `WORK_LIFECYCLE` and `CDN_WRITE`, closing the gap its comment records;
- the staff procedure, rewritten when production moves to `write`;
- phase 2 and API tokens, only on their own CTO go.

Compatibility: the new GraphQL operations are additive. thoth-app must tolerate an API where the switch is `off` or `read`. No existing operation, token or sign-in flow changes.

## 8. Migration, rollout and rollback

Migration: one additive table for the audit record, plus what the pending role sync of section 4.7 needs. No existing table changes and no data is backfilled. Existing ZITADEL organisations, users and grants are adopted as they are; the first reconcile reports its differences before it is allowed to correct them.

Rollout: `read` on test, then production; `write` on test with throwaway publishers on the test project; `write` on production with the rewritten staff procedure. The reconcile runs report-only before it corrects.

Rollback: set the switch to `read` or `off`. Staff return to the ZITADEL console. Nothing Thoth created in ZITADEL needs undoing, because it is the same structure staff create by hand. The audit table stays. Rolling back this decision requires a superseding ADR.

## 9. Validation

- Section 1's code facts were read from the files named there on 2026-12-03. The operational facts are from the CTO and project records and are for the independent review to weigh as such.
- ZITADEL's documentation was read on 2026-12-03 for organisation creation, invitation codes, role assignment (the v2 authorization service, which replaces the deprecated v1 user-grant calls), administrator roles and token exchange.
- Not yet verified, and required before the first implementation stage: the smallest role set for the service account; whether one listing call spans all organisations or one call per organisation is needed; the calls for organisation domains, project grants, email change, password reset and second-factor removal; how a username follows an email change; and invitation delivery. This check writes throwaway objects to the test project and needs its own CTO go.
- This ADR's independent exact-head review on its pull request.

## 10. Approval

Not approved. This version is the candidate for the CTO's content approval on its pull request. The CTO's answers of 2026-12-03 cited above are decision input, not approval of this text.
