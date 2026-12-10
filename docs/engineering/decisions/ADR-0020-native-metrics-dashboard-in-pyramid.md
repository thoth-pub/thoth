# ADR-0020 (provisional number) - Metrics dashboard rendered natively inside Pyramid sites

Status: DRAFT (section 8 decisions agreed by Javi 2026-12-10; ADR itself not yet reviewed or approved; nothing in it is authorized)
Date: 2026-12-10
Decision owner: CTO
Decision input: Javi, CTO, 2026-12-10: chose option A4 of the 2026-11-25 scoping (native embed, with the site's own navbar and footer) over a link, a rewrite or an iframe.
Programmes affected: Thoth Metrics (dashboards); Publisher Services (Pyramid sites)
Repositories affected: `metrics-dashboard` (extraction into packages), `thoth-pyramid` (host route, data route, per-site config), `infrastructure` or Vercel settings (per-site secret, only as a documented operator step). `thoth-app` is not affected by this ADR. `thoth` (API) is unaffected unless section 4.3 option T3 is chosen later.
Supersedes: None
Related: ADR-0014 (public widget metrics), ADR-0017 (collection independent of package), `EMBED-SCOPING-2026-11-25.md` section 3 (A4) and section 9 (decisions).

Authority condition: this draft decides nothing until Javi approves an exact reviewed version. It authorizes no implementation, branch, package publication, secret creation, deployment or activation. Each stage in section 7 needs its own authorization.

---

## 1. Context

Each publisher dashboard is a Next 16 app deployed as its own Vercel project from `metrics-dashboard`, with its brand in `dashboards/<id>.ts`. Data reaches the browser only through the app's route handlers under `app/api/metrics/`, which hold a shared, server-only read token (ZITADEL user `thoth-metrics-dashboards-read`, role `METRICS_READ_SERVICE`) and call the Thoth `metricDashboard` query. The token is not publisher-scoped: the dashboard's own publisher allowlist, applied before any upstream call, is the only isolation between publishers. Thoth additionally checks each requested publisher's package, so a publisher on OASIS or OBELISK cannot be read even with the token.

Pyramid (TanStack Start, Vite, nitro, React 19.2, Tailwind 4, one build per publisher site) hosts the public websites of OBP, punctum, OBC, NUPs and Thoth. OBP and punctum are the first two sites that should show their dashboard as a page of the site, under the site's own navbar and footer. Pyramid already has server routes and server-only environment (for example the account-request mailer and the CMS fetch), an enforced-style CSP whose `connect-src` includes `'self'`, and its own Matomo integration.

Javi decided on 2026-11-25 that dashboards become public once production ready, and on 2026-11-17 that they stay behind Vercel SSO until there is more data. A Pyramid page is public by construction, so Vercel protection does not apply to it (section 6).

## 2. Decision drivers

- The page must look and navigate as part of the site (the reason A4 was chosen over A2 and A3).
- One implementation of the dashboard, not a fork per host: a fix must reach the standalone dashboards and the Pyramid sites.
- The shared read token must not grow in reach more than necessary, and a leak at one site must be containable.
- Publisher isolation must not depend on a client-controlled value.
- Six other publishers have dashboards but no Pyramid site, so the standalone Next app stays in service.
- Pyramid's rule: dependencies are changed only in authorized tasks; `dev` holds unreleased OBP work, so Pyramid changes are released by cherry-pick from `main`.
- The metrics-widget precedent: a published npm package consumed by Pyramid at a pinned range.

## 3. Options considered (summary; A1 to A3 are in the scoping)

- A4a, chosen by Javi: shared package of dashboard UI and hooks, with a framework-neutral data handler hosted by Pyramid. Token lives in each Pyramid project's server environment.
- A4b, an alternative this ADR asks Javi to rule out explicitly: shared UI package, but the data route stays on the existing dashboard project (a per-publisher BFF) and Pyramid calls it server to server or cross-origin. The token never leaves the dashboard projects. Cost: a runtime dependency of each site's metrics page on a second deployment, CORS or a server hop, and two places to operate. It is the smaller security change and the larger operational one.
- A2, A3: already rejected by Javi's choice.

This ADR proceeds on A4a and records A4b as the fallback if the token review of section 4.3 fails.

## 4. Decision (proposed)

### 4.1 Package boundary

`metrics-dashboard` becomes an npm workspace repository with three parts, all in one repo so the standalone app is the first consumer and proves each package before any site uses it:

1. `@thoth-pub/metrics-dashboard-core` (framework-free TypeScript, no React, no Next): the request and response contracts and zod schemas, mappers, the versioned in-process cache, and `createMetricsHandlers({ allowedPublisherIds, getCredential, fetch })`, which returns Web-standard `(Request) => Promise<Response>` handlers for dashboard, registry, filter-options, book-options and citations. The credential is reached only through the injected `getCredential`.
2. `@thoth-pub/metrics-dashboard-ui` (React 19, peer `^19.1`): the dashboard body (filters, tabs, charts, map, CSV and PDF export, coverage notice), the hooks, and the MUI theme factory. It takes its configuration through a provider (`DashboardConfig`: publisher ids, brand tokens, labels) and talks to the host through two small adapters: a URL-state adapter (`getSearchParams`, `setSearchParams`, replacing `next/navigation`) and a `dataBasePath` for the same-origin data route. It imports nothing from `next/*`, does not call `next/font` (the host sets font CSS variables), and has no module-level singleton configuration (today `config` is read from `NEXT_PUBLIC_DASHBOARD` at build time; that must become a prop).
3. The existing Next app stays as a thin host: header, footer, fonts, Matomo, route files calling the core handlers, `server-only` guard.

The UI package exports the page body only. The site's navbar, footer, fonts and Matomo stay with the host. The core package is exported through a separate `./server` entry; the UI package must not be able to import it (enforced by lint and by a test that builds the UI entry without server dependencies).

### 4.2 Hosting in Pyramid

Per site: a route `/metrics` (path to be confirmed with Javi, section 8) rendering the UI body inside the site layout, and a same-origin data route under `/api/metrics/*` created with TanStack Start server handlers that delegate to the core handlers. The site's allowlist comes from the site's own code or build config (Pyramid already has `VITE_PUBLISHER_IDS`), is passed to `createMetricsHandlers` at module load, is never exported and never read from a request. Pyramid CSP needs no change for same-origin data (`connect-src 'self'`); inline styles from emotion are allowed by the current `style-src 'unsafe-inline'` and a nonce policy would need a follow-up if it is tightened later.

### 4.3 Token placement and isolation

Proposed, in order of preference:

- T1 (baseline, what A4a means): the read credential and `THOTH_METRICS_API_URL` live in each Pyramid project's server environment, read only inside the `./server` handler through a file that TanStack Start's import protection keeps out of the client bundle (to be proved in the spike). Never a `VITE_` name. Never logged.
- T2 (recommended addition): one ZITADEL service user per Pyramid project (for example `thoth-metrics-pyramid-obp`, `-punctum`), each with the same `METRICS_READ_SERVICE` role and its own secret. A leak at one site is revoked alone, and each site's upstream traffic is attributable. This costs identity administration per site (ADR-0018 territory) and a documented rotation step; it needs Javi's go because it creates identities.
- T3 (later, separate ADR, not a prerequisite): a Thoth API change so the credential, or the user token, can read only named publishers (the scoping's B4). It would remove the shared-token weakness for every host. It opens a protected read to a new principal class and needs CRITICAL-style review.

Blast radius to state plainly: the token can read the `metricDashboard` data of any publisher whose package grants `METRICS_DASHBOARD` (SPHINX, PYRAMID), because Thoth checks packages but not callers' publishers. It cannot read OASIS or OBELISK collected data (ADR-0017). Dashboards become public at launch, so the exposure is mostly pre-launch data and the integrity of the credential, not secrecy of the final numbers. A leak would still allow load on the API and reading data before a publisher's launch decision.

Isolation rules the package must enforce and test: allowlist checked before any upstream call and before cache lookup; cache keys include the allowlist; request body bounded (the dashboard route already caps at 16 KiB); strict schema; browser headers ignored; fixed-text log lines containing no submitted id; configuration read per request so a missing value fails closed; `no-store` responses unless the versioned cache says otherwise. The existing server tests (`tests/server/*`) move into the core package and run in its CI unchanged, plus a new test that a handler built for site A refuses site B's publisher id.

A public page that triggers authenticated upstream reads is an abuse surface that the standalone dashboards already have. Add: a per-site rate rule on `/api/metrics/*` (Vercel firewall), the versioned cache, and a check that Vercel egress addresses stay under the api.thoth.pub per-address WAF limit (INFRA-EDGE-RATE-01) under realistic load.

### 4.4 Framework coupling

The spike (stage S0) must show, before any extraction merges: (a) one real chart, the filter form and URL state render and hydrate in a Pyramid page with MUI 7, emotion and MUI X, including server rendering with an emotion cache under TanStack Start; (b) MUI's CSS does not leak into the site and Tailwind does not break MUI (cascade layers or `StyledEngineProvider`, no global baseline reset); (c) the added JavaScript and CSS for `/metrics` only, with all of it in a lazy route chunk so no other page grows; (d) React 19.1 versus 19.2 peers; (e) PDF export (`html2pdf.js`) works under Pyramid's CSP. If (a) to (c) fail, the fallback is A4b or a rewrite of the body on Pyramid's own stack, and this ADR is revisited.

### 4.5 Versioning and release order

Semver, published to npm like `metrics-widget` (public registry, with provenance; Javi to confirm public versus a private registry, section 8). Pyramid pins `~x.y.0` and bumps in its own authorized PR. The data contract with Thoth (`metricDashboard`, registry, filter options, citations) is versioned by the package: a Thoth API change that breaks it is a package major, released before the API deploy where needed. CI in `metrics-dashboard` builds two consumer fixtures on every release (a Next host and a TanStack Start host) and fails the release if either breaks; the metrics-widget consumer smoke test is the model.

Release order for any change: package release, standalone app adopts it (already the first consumer), Pyramid staging adopts it, then each site's production in turn (punctum before OBP). Pyramid `dev` carries unreleased OBP commits, so each Pyramid stage is a branch from `main` and, if reviewed on `dev`, released by cherry-pick; a plain `dev` to `main` release is not used.

## 5. Consequences

- Positive: the site's real navbar and footer; no extra hop or second origin; one implementation of the dashboard UI and data handling; the six non-Pyramid dashboards keep working and benefit from every fix.
- Negative: the highest maintenance of the options (framework-neutral handler, two consumer fixtures in CI, MUI inside a Tailwind and base-ui site); the token now exists in more than one deployment; every UI change is tested on two hosts.
- Risk: in-flight dashboard work (metrics-dashboard#119 quarter data, #124 per-dashboard deploy filter) touches the files being moved. Extraction PRs must be sequenced after or with them, and #124's path filters must still select only the affected dashboards after files move into `packages/`.

## 6. Protection and launch

Pyramid sites are public, so a deployed `/metrics` page is visible to anyone. Protection therefore becomes an explicit switch, not Vercel SSO:

- Each site gets a server-read switch `METRICS_EMBED_ENABLED` (default off). While off, the page route and every data route answer 404, so the first deploys carry no public exposure and no navbar link. The switch is read at request time, so turning it on or off needs no rebuild. It is the same pattern as the thoth-app `IS_METRICS_PAGE_ENABLED` switch.
- Merge, deploy, switch-on and the navbar link are four separate gates; each needs Javi's typed go and names the site.
- Switch-on for a site is allowed only after Javi's decision that dashboards go public (his 2026-11-25 rule: when production ready) and a coverage check of that publisher's days (OBP website days read `UNKNOWN` while a history account is enabled, and OBP history coverage stays `UNKNOWN` until MET-HIST-01 H2).
- The standalone dashboards stay behind Vercel SSO until Javi lifts it; this ADR does not change that.
- The page is `noindex` until the switch is on and Javi asks for indexing.

## 7. Proposed stages (each its own issue, branch and PR; one writer per branch)

- S0 Spike (no merge): metrics-dashboard and thoth-pyramid scratch branches proving 4.4 (a) to (e) and the TanStack import protection for the credential. Output: a short report with bundle sizes. Gate: Javi decides go, A4b or stop.
- S1 `metrics-dashboard`: extract `core` and its server tests; the Next routes become thin callers; no behaviour change; #124 filters verified.
- S2 `metrics-dashboard`: extract `ui` with the URL-state, config and font adapters; standalone app consumes it; visual and test parity.
- S3 `metrics-dashboard`: publishing pipeline, provenance, two consumer fixtures, versioning policy in the README.
- S4 `thoth-pyramid`: punctum first, behind `METRICS_EMBED_ENABLED`: data route, `/metrics` page, per-site config, tests including cross-site refusal and flag-off 404. Operator step (Javi): create the per-site credential (T2) and set Vercel env. Preview only.
- S5 `thoth-pyramid`: OBP, same shape, after punctum is observed.
- S6 Launch per site: switch on, navbar link, rate rule, observation. Separate from S4 and S5.
- Optional later: T3 token model ADR; thoth-app consumer (B3) reuses the same packages.

Review: one reviewer on the project's default model per stage; escalation to a stronger review for S1 (credential handling), S4 and S6 because they place and expose a secret-bearing route.

## 8. Decisions needed from Javi

1. DECIDED 2026-12-10 by Javi (decision card): A4a with T2, one service user per site. A4b stays the fallback if the S0 spike fails.
2. Package host: workspace packages inside `metrics-dashboard` (recommended) or a new repository.
3. npm: public registry like `metrics-widget` (recommended; the packages contain no secret) or private.
4. Route path: `/metrics` on each site (recommended).
5. Approve S0 as the first and only stage until its report is read.
6. Confirm that `METRICS_EMBED_ENABLED` (off by default) is the protection model for Pyramid pages.
7. Keep the standalone dashboards in service after the Pyramid pages launch (recommended: yes, six publishers have no Pyramid site).

Javi, 2026-12-10 15:46Z: "agreed" to the recommended defaults of items 2 to 7 above. Item 5 approves S0 as the first stage in principle only; the S0 authorization (branches, spike work) still needs its own go.

## 9. Not decided here

Dashboard URL redirects from the standalone domains to the sites, the thoth-app embed (B3), the widget, the locked-state mockup, and any change to the Thoth API.
