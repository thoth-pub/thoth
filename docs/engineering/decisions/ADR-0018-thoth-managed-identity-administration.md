# ADR-0018 - Thoth-managed identity administration

Status: APPROVED
Date: 2026-12-03
Approved by: Javi, CTO
Approval date: 2026-12-03
Amendment 1: 2026-12-10, approved by Javi, CTO (section 11); the text approved on 2026-12-03 is blob a7453e3e4f52bc333ae775a1e99d82f6c14bedad of this file
Amendment 2: 2026-12-16, approved by Javi, CTO (section 12)
Decision owner: CTO
Decision input: Javi, CTO, 2026-12-03 (his request, his answers to the scope's open questions and his answers on the five points of section 10 are quoted in comments on issue [#1111](https://github.com/thoth-pub/thoth/issues/1111)): staff should manage publisher user accounts from thoth-app with a much simpler workflow, the ZITADEL structure stays as it is, and publishers should later manage their own users. His answers of the same day to the scope's open questions are recorded in section 4 where they decide something.
Programmes affected: Staff Operations Console; Shared Backend Architecture (authorization and the shared job engine); Publisher Services (package capabilities)
Repositories affected: `thoth` (documentation now; the identity module, GraphQL operations, identity jobs, one migration and tests in later stages); `thoth-app` (Admin pages in later stages; no new credential and no authorization policy); `infrastructure` (new secrets and configuration for the GraphQL API task and the worker task in a later stage)
Supersedes: None
Supersedes in part: `ADR-0001` section 4.2, only in that the package mapping implementation gains a second output beside capability codes: the publisher-scoped roles a package allows (section 4.7). No capability code and no row of `package-capability-matrix.md` changes.
Superseded by: None

Decision: Identity administration for publishers is a backend-owned Thoth capability. thoth-app calls GraphQL operations of Thoth's API; Thoth's API authorizes the caller and applies Thoth's rules, and only Thoth's backend (the GraphQL API and the identity jobs of its worker) calls ZITADEL's management APIs, with a dedicated service account that nothing else holds. thoth-app never calls a ZITADEL management API and holds no ZITADEL management credential. ZITADEL stays the only store of users and role grants, and its structure does not change. Thoth records every identity change it makes in its own audit record, keeps publisher role grants in step with one package-to-role matrix, and counts a publisher-scoped role only while the publisher's package allows it.

Authority condition: this ADR becomes repository-authoritative only when this exact approved version has received independent exact-head review and is reachable from `develop`. It decides architecture only. It authorizes no implementation, schema change, migration execution, ZITADEL write, credential creation, infrastructure change, deployment or activation.

Live review, authorization and merge evidence: GitHub pull-request history of this file and issue #1111.

---

## 1. Context

Thoth authenticates with ZITADEL. The observed state, checked against the code on `develop` on 2026-12-03 unless marked otherwise:

- A publisher is linked to one ZITADEL organisation by `publisher.zitadel_id` (unique when set). Only a superuser may change it (`thoth-api/src/model/publisher/policy.rs`).
- Authorization reads project roles from the introspected token. A publisher-scoped role (`PUBLISHER_USER`, `PUBLISHER_ADMIN`, `WORK_LIFECYCLE`, `CDN_WRITE`) counts only for the organisation it was granted in, which Thoth matches to the publisher's `zitadel_id`. `SUPERUSER` and the machine roles of `ADR-0008` are unscoped (`thoth-api/src/policy.rs`).
- Thoth's API reaches ZITADEL only for token introspection, with the API application's key (`thoth-api-server/src/lib.rs`). It holds no credential that can change anything in ZITADEL. A ZITADEL management client exists only in the one-time CLI command `thoth zitadel setup` (`src/bin/commands/zitadel.rs`), which does not declare `WORK_LIFECYCLE` or `CDN_WRITE`. A publisher's package is changed only by a superuser.
- thoth-app signs users in through ZITADEL (OIDC), hands the session's access token to the browser, and the browser calls Thoth's GraphQL API. The scope that would let that token reach ZITADEL's management API is disabled (`thoth-app`: `src/shared/lib/auth/scopes.ts`). `/admin` is gated on `me.isSuperuser`.
- `ADR-0010` makes Thoth's API the authorization boundary for staff commands: they are backend-owned, audited and fail closed (section 4.7), and thoth-app must not hold a second authorization policy.
- Operational facts not verifiable from this repository, from the CTO and project records: one ZITADEL Cloud instance serves test and production; the organisation that owns Thoth holds two projects, one per environment; staff follow a written procedure.

That procedure is manual and spans two systems. For a new publisher with one user, staff create the publisher in thoth-app; create a ZITADEL organisation and set its email domain; copy the organisation ID into `publisher.zitadel_id`; grant the project to the organisation with the four publisher roles; create the user under a username rule; grant the user the right roles (with `CDN_WRITE` only for publishers on `OBELISK` or above, per the procedure); and write to the user. Giving an existing person a second publisher is a grant in that publisher's organisation, never a second account.

The problems are: rules held in staff memory, an ID copied by hand, easy duplicates, and no cross-publisher view. The ZITADEL console works one organisation at a time, and a person's home organisation differs from the publishers they can reach, so neither "who can access publisher X" nor "who can access several publishers" has a screen.

## 2. Decision drivers

- One authorization boundary. Who may manage whose access must be decided where every other Thoth permission is decided.
- A credential able to create organisations and users is the most powerful one in the system and must have the smallest exposure.
- An identity change must be attributable to the person who asked for it and to the publisher it concerned.
- ZITADEL can say who may manage users of an organisation, and an organisation's project grant caps the role keys that can be granted in it. It cannot tie a role to a package, apply Thoth's presets, or protect the last admin of a publisher.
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
2. thoth-app, and any other client, uses those operations only. Nothing other than Thoth's backend (the GraphQL API and the identity jobs of its worker) calls a ZITADEL management API for publisher identity.
3. Sign-in and token introspection are unchanged.

### 4.2 The identity module

Thoth's API gains one module that owns every ZITADEL management call, behind an interface with a test double. No other code in Thoth's API or worker calls ZITADEL's management APIs. The one exception is the bootstrap CLI command `thoth zitadel setup`, which is not part of this capability; it grants `SUPERUSER` to every user it lists, so it must not be run against the shared instance again. The module is configured per deployment with the ZITADEL URL, its credential and the one project ID that deployment manages.

### 4.3 Service account

1. A dedicated ZITADEL machine user per environment, used for nothing else. Existing administrative machine users are not reused.
2. It authenticates with a JSON key (not a personal access token) that does not expire (amendment 2, section 12). The key is rotated by hand when it may have leaked or when someone who could read it leaves, never on a schedule.
3. The credential is a secret of the GraphQL API task and of the worker task that runs the identity jobs of section 4.8, and of nothing else. That worker is the default trusted pool of `ADR-0012`, never a pool that handles untrusted content; `ADR-0012` does not isolate credentials between handlers of one process, and that sharing is accepted here.
4. Creating organisations needs an instance-level manager role, and the instance is shared by test and production. The CTO accepted on 2026-12-03 that Thoth's API holds an instance-wide role, and that the worker task holds the same credential (section 10). The role set is the smallest that the pre-implementation check of section 9 shows to be sufficient, and it is recorded on the stage issue. The check of 2026-12-10 (issue #1136) found `IAM_OWNER_VIEWER` plus `IAM_ORG_MANAGER` sufficient for every call it made; `IAM_USER_MANAGER` and `IAM_OWNER` were not needed. Minimality is not proven, because removing one role at a time was not tested, so "smallest" stays a requirement of the stage that creates the production credential and the recorded role set is the one the check showed sufficient (section 11).
5. The project-ID pin of section 4.2 limits which role grants Thoth makes. It is not a limit on the credential, and it does not limit operations on organisations or on accounts as a whole. Section 4.5 rules 3, 4 and 5 are the limits for those, and the test credential is protected as carefully as the production one.

### 4.4 System of record

1. ZITADEL is the only store of users, organisations and role grants. Thoth adds no user table and caches no identity data durably.
2. Thoth builds its directory by reading the role grants of its project and joining each organisation to a publisher through `zitadel_id`.
3. `publisher.zitadel_id` remains the only link between a publisher and its organisation.

### 4.5 Operations and authorization

Phase 1 operations require `SUPERUSER` (`require_superuser`), checked before any ZITADEL call:

- set up identity for a publisher: create the organisation (its domain is never set by Thoth, rule 9a), grant the project with the roles the publisher's package allows, store `zitadel_id`;
- invite a person to a publisher: reuse an existing account only as rule 6 allows (not offered until an acceptance signal is shown; an address held by an account not shown accepted is refused and reported), otherwise create it in the publisher's organisation and have ZITADEL send its invitation; then grant roles. A staff invitation grants at once, as the manual procedure does;
- change a person's preset for a publisher; remove a person from a publisher;
- resend an invitation to an account that has not been activated;
- account-level operations (included in phase 1 by the CTO on 2026-12-03): deactivate or reactivate an account, delete an account, change an account's email, send a password reset, reset an account's second factors;
- read the directory, one person, one publisher's access and its setup status.

Rules that hold for every caller:

1. Clients name a role preset, never a role key or a project ID. The base roles of `USER` are `PUBLISHER_USER` and `WORK_LIFECYCLE`; `ADMIN` adds `PUBLISHER_ADMIN`. A grant made from a preset holds its base roles plus the package-dependent roles that section 4.7 allows for the publisher.
2. The managed roles are `PUBLISHER_USER`, `PUBLISHER_ADMIN`, `WORK_LIFECYCLE` and `CDN_WRITE`. These operations, the role sync and the reconcile grant, change and remove only those four role keys, in the pinned project. Every other role key, `SUPERUSER` and every present or future unscoped role included, is never touched.
3. A protected account is one that, in either environment's project, holds any role key other than the four managed roles (so `SUPERUSER` and every machine role, present or future), or that holds any ZITADEL manager role, or that is a machine user. No account-level operation acts on a protected account, and delete also refuses the caller's own account.
4. Account-level operations are enabled by a deployment setting of their own. Every deployment acts at account level only on an account that holds a grant in its pinned project or whose home organisation is linked to one of its publishers. A deployment that is not production acts only where the home organisation is linked to one of its publishers and the account holds no grant outside its pinned project. If the service account cannot read what rules 3 and 4 need (grants of the other project, manager roles), account-level operations stay off on that deployment.
5. An organisation is created only by publisher setup, for a publisher that has none. The organisation that owns Thoth's projects is never a target of any operation, sync or reconcile, whatever a `zitadel_id` says.
6. An existing account is reused only when exactly one human account holds the address as a verified email. More than one match is refused and reported. A machine user is never matched. ZITADEL does not keep email addresses unique, not within an organisation and not across organisations (check of 2026-12-10), so duplicates occur and this refusal is a normal outcome that the operation reports, never an error to retry. Thoth creates an account only when no human account holds the address, whatever its verification state. Reuse needs a human account whose holder has completed its invitation, so an address typed wrongly cannot collect grants before its holder accepts. The check of 2026-12-10 found no readable signal for that: an account created with the address marked verified read back as active and verified before any acceptance. Until a signal (for example that a password or another sign-in method is set, or a first sign-in) is shown by a test that accepts an invitation, reuse of an existing account is not offered, and an address held by exactly one human account that is not shown to be accepted is refused and reported to staff, who can resend the invitation. The duplicate report goes to staff only; a publisher admin in phase 2 sees only that the address cannot be invited (section 4.10 item 5). The directory keys on the account's ID, never on its address, and two concurrent invitations of one address can still create duplicates, which the reconcile reports.
7. Thoth never sets, receives, returns or logs a password, or an invitation, verification or reset code or link. ZITADEL delivers each to the account's own address. Thoth never marks an email address as verified: a changed address is left for its holder to verify through ZITADEL. One exception, decided by the CTO on 2026-12-10: when Thoth creates an account that it invites in the same operation, it creates the account with the address marked verified and sends the invitation, because ZITADEL otherwise sends a second, verification mail and the invitation already has the holder prove control of the address. The check of 2026-12-10 saw exactly one mail on this path. The exception covers account creation for an invitation only: Thoth never sets the verified flag on an email change, on a reused account or at any other time. Until an acceptance signal is shown (rule 6), an invited account is not treated as a verified holder.
8. Every write operation requires a short staff reason, which is recorded (`ADR-0010` section 4.7; kept on every write by the CTO, 2026-12-03). The reason must not contain a name or an email address.
9. Account-level operations are rate limited per caller and in total.
9a. (An invariant of this ADR, enforced by Thoth's software, not by the credential: the service account can do it.) Thoth never adds, changes or verifies an organisation domain. A domain added through ZITADEL's management API counts as validated at once, with no DNS or HTTP proof (check of 2026-12-10), so the service account could claim any domain; the domain of an organisation is set only by staff in ZITADEL's console.
10. ZITADEL's own messages are the only messages sent to a user, for now (CTO, 2026-12-03). Thoth sends no email under this ADR.

### 4.6 Audit

1. Thoth keeps an append-only record of every identity write it attempts for an authenticated caller: the actor, the action, the target user ID, the publisher, the roles before and after, the ZITADEL resource IDs, the reason, the outcome and the times. Refusals of authenticated callers are recorded; anonymous requests are only counted. Reads are not recorded.
2. The intent is committed before the first ZITADEL call and the outcome after it. An operation whose intent cannot be recorded does not start.
3. The outcome is one of succeeded, refused, failed or indeterminate, and a record that has no outcome reads as indeterminate. Indeterminate means ZITADEL may or may not have applied the change (for example a timeout); it is never reported as success or as failure, and it is settled by repeating the operation (section 4.8) or by the reconcile.
4. For a change made by the role sync or the reconcile, the actor is a named system actor, and the record carries the ID of the package change or reconcile run that caused it.
5. The record holds identifiers, not names or email addresses. Where no user ID can identify the target (an invitation to an address with no account, the two addresses of an email change, a deleted account), it holds a keyed hash of the address, so that a known address can be matched to a record that does not disclose it. The hash key is a secret of its own.
6. The record is the identity domain's own record under `ADR-0010` section 4.9. It follows the semantics of the common operational envelope of `ADR-0010` section 4.4 (actor, trigger, subject, status, idempotency, attempts) and reaches Admin through that envelope once it exists; it is not a second staff-facing operational model.
7. ZITADEL's event log keeps recording the same changes under the service account. The two are reconcilable by resource ID.

### 4.7 Package-to-role matrix

The CTO decided on 2026-12-03 that packages and the roles they allow are held in one matrix and kept in sync, and that a downgrade removes the roles the new package does not allow.

1. One code-owned matrix states which managed roles each package allows. It lives inside the package mapping implementation of `ADR-0001` section 4.2, as a second output beside capability codes, so feature code still never compares package names. It changes no capability code and no row of `package-capability-matrix.md`.
2. Initial content: the base roles `PUBLISHER_USER`, `PUBLISHER_ADMIN` and `WORK_LIFECYCLE` on every package; `CDN_WRITE` on `OBELISK`, `SPHINX` and `PYRAMID`. Every package allows every base role. A managed role that some package does not allow is a package-dependent role; today that is `CDN_WRITE` alone. A change to the matrix is a change to this decision that the CTO approves, and its implementation tests every package and role pair. The `CDN_WRITE` row restates the staff procedure, and the CTO confirmed it on 2026-12-03.
3. Enforcement is in Thoth, at authorization time: a publisher-scoped role counts only if the matrix allows it for the publisher's current package. A downgrade therefore takes effect with the package change and fails closed, whatever ZITADEL holds. The same rule applies to the permissions that `me` reports; superusers are unaffected. The rule has a setting of its own and is turned on in its own stage, after a report of the existing grants it would stop counting and before that environment moves to `write`.
4. The target for one person at one publisher is a function of the preset and the package: the preset's base roles plus the package-dependent roles the matrix allows. Thoth stores no preset. A person's preset is read from their grant: it is the preset whose base roles equal the grant's base roles exactly. A grant that matches no preset has no target, and neither has any grant of a machine user.
5. Of the managed roles, the organisation's project grant holds exactly those the publisher's package allows.
6. Role sync. When a publisher's package changes, Thoth brings the organisation's project grant and each person's grant to the new target: it removes the roles the new package does not allow, and adds the newly allowed package-dependent roles to people who have a preset. From a grant with no target it only removes roles the package does not allow, and never adds. A grant made by hand in ZITADEL with a preset's base roles has that preset, so the sync adds package-dependent roles to it as to any other. The package change itself never waits for ZITADEL. The role sync is the direct effect of that staff command, not a reconciliation repair.
7. Reconcile. A reconcile compares every publisher's project grant and user grants with their targets, on a schedule and on demand, and reports the differences, including grants with no target, organisations linked to no publisher or to more than one, and edits made by hand in ZITADEL. As `ADR-0010` section 4.12 and its invariants 22 and 23 require, it only reports. This ADR is the architecture decision for letting it correct identity grants; correction is turned on per environment only by its own CTO activation decision, with its own setting, a dry-run comparison first and the stop conditions of item 8.
8. A correcting reconcile: never reads an incomplete or failed listing as "no grants"; stops and reports when one run would change more than a fixed number of grants; corrects only grants in an organisation linked to exactly one publisher of the deployment; does not touch an operation that is in flight; never adds a base role to anyone; and adds a package-dependent role only to a human account whose grant has a target. It may restore a role the package allows to an organisation's project grant, which gives no person a role.

### 4.8 Consistency, failure and where the work runs

1. Each multi-step operation is written so that repeating it completes it: every step first checks whether its result exists. Setting up a publisher stores `zitadel_id` as soon as the organisation exists.
2. If ZITADEL cannot be reached, an operation fails with a clear error and changes no publisher or grant state in Thoth beyond what item 1 and section 4.6 state.
3. The role sync and the reconcile are jobs of the shared engine of `ADR-0012`, run by its default executor, which calls the identity module in process and not through the GraphQL API. They add no second retry or scheduling mechanism. A role sync that cannot reach ZITADEL is retried by the engine; until it completes, section 4.7 item 3 already denies the removed roles.
4. Thoth does not repair drift outside the role sync and the reconcile of section 4.7.

### 4.9 Activation settings

1. The capability has a deployment switch with the modes `off`, `read` and `write`. A deployment without a configured credential behaves as `off`. Production starts at `off`.
2. `read` allows the directory reads and the reporting reconcile. `write` also allows the write operations and the role sync.
3. Account-level operations (section 4.5 rule 4) and reconcile correction (section 4.7 item 7) each have a setting of their own, off by default, that takes effect only in `write`.
4. The authorization rule of section 4.7 item 3 has a setting of its own that does not depend on the switch. The switch is `write` only while that rule is on, because the role sync relies on it to fail closed.
5. Setting the switch back to `read` or `off` stops the write operations, the role sync and any correction, and leaves the authorization rule as it is. Turning the rule off is a separate step, taken only after the switch is back at `read` or `off`: it makes every grant ZITADEL holds count again.

### 4.10 Phase 2: publisher self-management

Decided in outline here so that phase 1 is built to extend to it; it is started only by a separate CTO go on its own specification.

1. A user with both `PUBLISHER_ADMIN` and `PUBLISHER_USER` for a publisher may, for that publisher only: invite a person, change a person between `USER` and `ADMIN`, remove a person, and resend an invitation to an account that has not been activated.
2. A publisher admin may invite an address outside the publisher's email domain (CTO, 2026-12-03).
3. A publisher admin can never perform an account-level operation, set up a publisher, or see a person's other publishers. Creating an account by invitation and resending that invitation are the only effects on an account that a publisher admin can cause.
4. A publisher admin cannot remove or demote the last `ADMIN` of the publisher, or themselves. Any admin may otherwise make, demote or remove another admin of the same publisher.
5. A publisher admin must not be able to learn from an invitation whether an address already had an account, or its holder's name. The response is the same in both cases, and until the invited person has accepted, the admin sees only the address they typed and a pending state. After that they see name, email, role and state of the people with access to their own publisher. The mechanism, and anything Thoth must store for it (an exception to invariant 7 included), is for the phase 2 specification.
6. Invitations are rate limited per publisher.

### 4.11 API tokens: direction only

The CTO's direction of 2026-12-03, recorded so later work does not contradict it; it is not to be built under this ADR. A publisher admin creates a permanent API token for themselves and can revoke it; availability may depend on the package. The shape proposed for it, not yet a CTO decision: a token is a ZITADEL service account in the publisher's organisation that carries at most its owner's roles for that publisher, is shown once, is never stored or logged by Thoth, and is revoked when its owner loses access. Building it needs its own specification and CTO go, which must also settle where the owner link is kept and how the role sync covers token accounts.

## 5. Consequences

Positive:

- Staff do routine identity work in thoth-app, with the rules applied by code.
- One directory answers who can access a publisher and who can access several.
- Every change is attributable to a person and a publisher.
- Publisher self-management is one more guard on the same operations.
- Role grants follow packages instead of drifting from them, and a downgrade is effective at once.

Negative:

- Thoth's backend holds a credential with instance-wide power in ZITADEL, on an instance shared by test and production (accepted, section 4.3), in two tasks, one of them the shared trusted worker pool.
- A superuser's access token is held by the browser, as today, and now also carries account-level power over publisher accounts: deactivation, deletion, email change and resets. It is bounded by section 4.5 rules 3, 4, 7, 8 and 9 and by the audit record. Thoth never returns a password or a code, but a residual path remains: a superuser, or someone holding a superuser's token, can change an unprotected account's email to an address they control, verify it there and then ask for a reset, and so take the account over. The audit record shows it; nothing prevents it. A requirement to authenticate again for these operations is not part of this decision; the CTO accepted this residual on 2026-12-03.
- Thoth gains an outbound dependency for these operations, and two kinds of identity job.
- ZITADEL's own log attributes changes to a service account; attribution to a person exists only in Thoth's record.
- A role granted by hand in ZITADEL that the package does not allow stops counting, and can later be removed by a correcting reconcile, so staff must make publisher role changes through Thoth once `write` is on.
- Every staff write needs a typed reason.
- Deleting an account leaves the user ID in Thoth's history tables pointing at nothing; deactivation is the normal way to end access.

## 6. Invariants created by this decision

1. Nothing other than Thoth's backend (the GraphQL API and the identity jobs of its worker) calls a ZITADEL management API for publisher identity; the bootstrap command of section 4.2 is not part of this capability.
2. The ZITADEL management credential exists only in the secrets of the GraphQL API task and of the worker task that runs identity jobs.
3. Every identity operation a caller requests is authorized by Thoth's policy layer before any ZITADEL call, and denied means nothing was sent.
4. This capability grants, changes and removes only the four managed roles. It never touches `SUPERUSER`, any unscoped role, or any other role key.
5. Role keys and project IDs are never client input.
6. No identity write reaches ZITADEL before its intent is in Thoth's append-only audit record, and a record without an outcome reads as indeterminate.
7. ZITADEL remains the only store of users and grants. Thoth stores no names, email addresses, passwords, codes or tokens for this capability.
8. A deployment grants, changes and removes roles only in the project it is pinned to. Account-level operations never act on a protected account, or on an account that neither holds a grant in the deployment's project nor is homed in an organisation of one of its publishers, and a deployment that is not production never acts at account level on an account that holds a grant outside its own project.
9. Wherever the authorization rule of section 4.7 item 3 is on, and so wherever the switch is `write`, a publisher-scoped role counts only while the publisher's package allows it.
10. Nothing but a staff or publisher-admin operation adds a base role to a person's grant. A package-dependent role is added only to a human account whose grant has a preset (section 4.7 item 4).
11. A publisher-scoped caller can never act on another publisher, and can affect an account only by inviting it and resending that invitation.

## 7. Implementation impact

This ADR's own change, documentation only: this file, its `decision-register.md` row and a changelog line.

Follow-on stages, each separately specified, reviewed and authorized:

- a pre-implementation check against the test project (section 9);
- `thoth`: the identity module and read operations with the switch; then the matrix with its authorization rule, as a stage of its own; then the audit migration, the write operations, the role sync and the reporting reconcile. HIGH risk (auth/security, migration, external writes): escalated review and CTO merge approval;
- `infrastructure`: the credential and the hash key as secrets, the project ID and the settings for the GraphQL API task and the worker task (no expiry alarm: the key does not expire, section 12). HIGH risk (provider configuration);
- `thoth-app`: Admin directory, person and publisher access pages, then the action forms and audit view;
- `thoth zitadel setup`: declare `WORK_LIFECYCLE` and `CDN_WRITE`, closing the gap its comment records;
- the staff procedure, rewritten when production moves to `write`;
- account-level operations, reconcile correction, phase 2 and API tokens, each only on its own CTO go.

Compatibility: the new GraphQL operations are additive. thoth-app must tolerate an API where the switch is `off` or `read`. No existing operation, token or sign-in flow changes. The authorization rule of section 4.7 item 3 changes what an existing grant is worth for a publisher whose package does not allow the role, which is why it has a setting, a stage and a report of its own.

## 8. Migration, rollout and rollback

Migration: one additive table for the audit record. The identity jobs use the engine of `ADR-0012` and add no table of their own. No existing table changes and no data is backfilled. Existing ZITADEL organisations, users and grants are adopted as they are.

Rollout, per environment: `read` with the reporting reconcile; the report of grants the authorization rule would stop counting, then that rule on; then `write`. Test goes first at each step: `write` on test with throwaway publishers on the test project; `write` on production with the rewritten staff procedure. Account-level operations and reconcile correction follow by their own decisions (section 4.9). Throwaway organisations and users made on the shared instance are listed on the stage issue and removed by hand afterwards.

Rollback: set the switch to `read` or `off`. Staff return to the ZITADEL console. The authorization rule stays on unless it is turned off by its own setting (section 4.9 item 5). Nothing Thoth created in ZITADEL for a real publisher needs undoing, because it is the same structure staff create by hand. The audit table stays. Rolling back this decision requires a superseding ADR.

## 9. Validation

- Section 1's code facts were read from the files named there on 2026-12-03. The operational facts are from the CTO and project records and are for the independent review to weigh as such.
- ZITADEL's documentation was read on 2026-12-03 for organisation creation, invitation codes, role assignment (the v2 authorization service, which replaces the deprecated v1 user-grant calls), administrator roles and token exchange.
- The check of 2026-12-10 (issue #1136, results in section 11) answered most of the items of the next bullet. Items it did not settle are listed in section 11 and remain required where they are named there.
- Not yet verified, and required before the first implementation stage (state before the check of 2026-12-10; its write step has been run and approved, see section 11): the smallest role set for the service account; whether the service account can read grants of the other environment's project and manager roles (section 4.5 rules 3 and 4 depend on it); whether one listing call spans all organisations or one call per organisation is needed; whether email addresses are unique on the instance and how a verified email is told from an unverified one; the calls for organisation domains, project grants, email change, password reset and second-factor removal, and that each can be made without a code being returned to the caller; what setting an organisation's domain does to existing accounts of other organisations; that an organisation's project grant caps the roles grantable in it, and what removing a role from it does to user grants that hold it; whether a changed email address stays unverified until its holder verifies it; whether ZITADEL tells the old address about an email change; how a username follows an email change; invitation delivery; and, from the CTO or the database, whether the test database holds production `zitadel_id` values and whether any other project or application uses the instance. That check wrote throwaway objects to the test project on the CTO's go of 2026-12-10.
- This ADR's independent exact-head review on its pull request.

## 10. Approval

Approved by Javi, CTO, on 2026-12-03, on pull request thoth-pub/thoth#1112. The approval covers this exact decision content. With it the CTO decided, in his answers of the same day quoted on issue #1111, the five points this ADR proposed without an earlier answer: the role sync, and later a correcting reconcile, add `CDN_WRITE` to every human account whose grant has a preset's base roles, however that grant was made (section 4.7 items 4, 6 and 8); the credential is held by the worker task as well as the API (section 4.3 item 3); every staff write needs a reason (section 4.5 rule 8); account-level operations need no repeated authentication, and the residual takeover path of section 5 is accepted; and in phase 2 any publisher admin may make or remove another admin, except the last one (section 4.10 item 4). Repository authority follows only from independent exact-head review and merge into `develop`. Every follow-on stage of section 7 still needs its own specification, review and authorization.

## 11. Amendment 1 (2026-12-10): results of the pre-implementation check

Approved by Javi, CTO, on 2026-12-10 ("yes, amend the ADR", on the three decisions below; quoted on issue #1136 at https://github.com/thoth-pub/thoth/issues/1136#issuecomment-7599331484). This amendment changes section 4.3 item 4, the first operation of section 4.5, rules 6 and 7 of section 4.5 and adds rule 9a, adds the pointer in section 9, the header line `Amendment 1` and the register row, and records the check's results. Nothing else in this ADR changes. The CTO approves the exact final text at merge, as section 10 requires. Like the rest of this ADR it authorizes no implementation, credential, infrastructure change or deployment.

The check ran on 2026-12-10 against the test project of the shared instance, as the dedicated test service account `thoth-identity-service-test`, on throwaway objects that were deleted afterwards. Afterwards the organisation count (138) and the project grant counts (12 for the test project, 129 for the production project) were back at their starting values and no user name with the check's prefix remained; the user count of the organisation that owns Thoth's projects was not re-read. Evidence and scripts are on issue #1136.

Decisions (CTO, 2026-12-10): (1) the invited-account exception to section 4.5 rule 7; (2) duplicate addresses are a defined, reported outcome (rule 6); (3) Thoth never sets an organisation domain (rule 9a).

Results:
- Roles: the service account is an instance member with `IAM_OWNER_VIEWER` and `IAM_ORG_MANAGER`. The existing administrative machine user `robot` was refused the instance member and organisation list reads (HTTP 403), so it holds no instance role that grants them, so the roles were granted in ZITADEL's console.
- Calls (names and paths as the check's scripts used them, in issue #1136): the v2 services answer through Connect paths (`/zitadel.user.v2.UserService/` for `CreateUser`, `ListUsers`, `CreateInviteCode`, `SetEmail`, `PasswordReset`, `DeactivateUser`, `ReactivateUser`, `DeleteUser`; `/zitadel.authorization.v2.AuthorizationService/` for `CreateAuthorization` and `ListAuthorizations`), with the header `Connect-Protocol-Version: 1`. Organisations and project grants use the management API (`/management/v1/orgs`, `/management/v1/projects/{id}/grants`). The instance holds 138 organisations and the check read only the organisation that owns Thoth's projects and the throwaway ones. One `ListUsers` and one `ListAuthorizations` call span all organisations and filter by user, project and organisation.
- Role caps: a role outside the organisation's project grant is refused (failed precondition); removing a role from the project grant removes it from the user grants that held it.
- Mail: `CreateUser` without a verification choice sends a verification mail by default; creating with the address marked verified and then `CreateInviteCode` with `sendCode` sends exactly one mail. No response of any call carried a code or link. The CTO read the invitation page, which asks the holder to verify the e-mail with the code and set a password. Accepting the invitation was not completed, so its effect on the address's verification flag, the other sign-in routes of a pre-verified account before acceptance (login by verified address, identity-provider linking) and the invitation code's expiry were not tested.
- Login names are the username plus the organisation's own suffix, also when the username is an address. A domain added to one organisation did not change a user of another organisation.
- Account actions deactivate, reactivate, email change (login name unchanged), password reset by link and delete worked with no code returned. Second-factor removal returned not found with no factor enrolled.
- The service account can read the authorizations of the production project and of `robot` and the list of instance members. Organisation-level and project-level manager roles were not shown readable, so account-level operations stay off until rules 3 and 4 of section 4.5 are shown evaluable, as rule 4 already says. A machine user is told from a human by its `machine` field.

Not settled by the check, still required before the stage that depends on it: removing roles one at a time to prove the minimal set; second-factor removal with a factor enrolled; whether a changed address stays unverified and whether the old address is told; the invitation's effect after acceptance, a signal that an invitation was accepted (rule 6) and its expiry (see Mail above); whether the test database holds production `zitadel_id` values (CTO or database); and whether any other project or application uses the instance beyond the three projects of Thoth's organisation (ZITADEL, Thoth, Thoth Test).

## 12. Amendment 2 (2026-12-16): the service account's key does not expire

Approved by Javi, CTO, on 2026-12-16 (decision card "Should the identity service keys expire, or never expire?", answer "No expiry", then "yes, no reminder and no expiry", quoted on infrastructure issue #128). This amendment changes section 4.3 item 2 and the `infrastructure` line of section 7, and adds the header line `Amendment 2` and the register text. Nothing else in this ADR changes, and like the rest of it the amendment authorizes no credential, infrastructure change or deployment.

Decision: the JSON key of each environment's service account is issued without an expiry date. No expiry alarm or reminder is built. The first draft of section 4.3 item 2 asked for an expiring key so that a leaked key would not stay valid for ever; the CTO accepted the cost of that choice against the cost of a missed rotation stopping identity administration.

What replaces expiry as the control:

1. The key exists only in the secret of the environment's GraphQL API task (and the worker task when it exists), as section 4.3 item 3 says. It is never printed, logged, put on a command line or stored in a repository.
2. Every use of the service account is in ZITADEL's own event log under that machine user (section 4.6 item 7), so use of a leaked key can be found and reconciled with Thoth's audit record.
3. The key is rotated by hand, at once, when it may have leaked (including a secret, backup or log that may have shown it) and when a person who could read the secret leaves. Rotation is: issue a new key, store it in the secret, confirm identity reads work, then delete the old key in ZITADEL.
4. Deleting the key, or the machine user, is the emergency stop and is always available to the CTO in ZITADEL's console; setting the switch of section 4.9 to `off` stops Thoth's use at once.
5. The service account keeps the smallest role set that section 4.3 item 4 requires, and nothing else holds its key.

Consequences: a missed rotation can no longer stop identity administration, but a leaked key stays valid until someone deletes it, so item 3 depends on people noticing. The test key issued on 2026-12-16 (an expiring one, infrastructure #128) is replaced by a key without expiry before the switch is turned to `read` on test.
