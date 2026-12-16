# ADR-0020 (provisional number) - Metrics dashboard rendered natively inside Pyramid sites

Status: DRAFT R3 (Javi agreed the section 8 decisions on 2026-12-10; R1 review CHANGES REQUIRED, 14 findings, addressed in R2; R3 aligns sections 4.1 and 4.4 with what stages S1 to S2c built and measured; awaits re-check and CTO approval; nothing in it is authorized beyond the stages Javi has already granted in writing)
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

Pyramid (TanStack Start, Vite, nitro, React 19.2, Tailwind 4, one build per publisher site) hosts the public websites of OBP, punctum, OBC, NUPs and Thoth. OBP and punctum are the first two sites that should show their dashboard as a page of the site, under the site's own navbar and footer. Pyramid already has server routes and server-only environment (for example the account-request mailer and the CMS fetch), a CSP sent only as Report-Only (`vite.config.ts`) whose `connect-src` includes `'self'`, and its own Matomo integration.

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

Javi chose A4a with T2 on 2026-12-10. A4b stays the fallback if S2 finds the full dashboard cannot be hosted (section 4.4).

## 4. Decision (proposed)

### 4.1 Package boundary

`metrics-dashboard` becomes an npm workspace repository with three parts, all in one repo so the standalone app is the first consumer and proves each package before any site uses it:

1. `@thoth-pub/metrics-dashboard-core` (framework-free TypeScript, no React, no Next): the request and response contracts and zod schemas, mappers, the versioned in-process cache, and `createMetricsHandlers({ allowedPublisherIds, getCredential, fetch })`, which returns Web-standard `(Request) => Promise<Response>` handlers for dashboard, registry, filter-options, book-options and citations. The credential is reached only through the injected `getCredential`.
2. `@thoth-pub/metrics-dashboard-ui` (React 19, peer `^19.1`): the dashboard body (filters, tabs, charts, map, CSV and PDF export, coverage notice), the hooks, and the MUI theme factory. It is configured once per build, not through a React provider (Javi chose module config on 2026-12-10): `createDashboardConfig(dashboard, env)` is a pure function and the host's own `config` module calls it with its environment. The package uses relative imports only (it cannot use an `@/` alias, because Pyramid maps `@/` to its own `src/`) and asks its host for exactly three modules by specifier: `@thoth-pub/metrics-dashboard-host/config`, `.../dashboards` (the registry, `schema` and `chartPalette`) and `.../framework`. The framework module is the adapter that replaces every Next-only import: `Image`, `Link`, `dynamic`, `Script`, `usePathname`, `useRouter`, `useSearchParams`, and the two Next-only providers (`StylesCacheProvider` for the emotion cache, `QueryStreamProvider` for streamed query hydration). A boundary test (`tests/client/uiPackageBoundary.test.ts`) fails on any `@/` alias, any other host specifier, any `next/*`, `@mui/material-nextjs` or `react-query-next-experimental` import, any `process.env` other than `NODE_ENV`, and any import of the core `server` entry. The package exports `Dashboard` (the page body) and `DashboardProviders`. It does not call `next/font` (the host sets font CSS variables). Because UI modules capture configuration when they load, the host must load its config module before the UI entry; the guide published with S3 states this, and that `@/config` and `.../host/config` must never both be used for one module.
3. The existing Next app stays as a thin host: header, footer, fonts, Matomo, route files calling the core handlers, `server-only` guard.

`createMetricsHandlers` (built in S1, metrics-dashboard#174) takes: `allowedPublisherIds` (non-empty; an empty or missing list refuses everything); `metricsApi: { getConfig, fetch? }` for the credentialed routes (`getConfig` is called per request and returns the API URL and token validated together, or an error result, so a missing value fails closed; the optional `fetch` applies to the credentialed routes only); `publicApiUrl` for filter-options and book-options (the public GraphQL API, no credential); `features: { thothMode, citations, citationsFrom? }` (the build-time flags of the standalone app; `citationsFrom` is the first year a citations read may start from); and `cache?: 'versioned' | 'off'` (default `versioned`; `off` sends every read upstream, for tests or a host that caches elsewhere). It returns `dashboard`, `citations`, `citedWorks`, `registry`, `availability`, `filterOptions` and `bookOptions`. The registry route carries no allowlist (global platform and measure lists). Rule: no module-level mutable state in core. The version cache, in-flight map, version poll and filter-options state belong to the handler instance, keys are the validated request (dashboard) or API URL plus sorted allowlist (filter and book options), and a test shows two instances share nothing.

The UI package exports the page body only. The site's navbar, footer, fonts and Matomo stay with the host. The core package is exported through a separate `./server` entry; the UI package must not be able to import it (enforced by lint and by a test that builds the UI entry without server dependencies).

### 4.2 Hosting in Pyramid

Per site: a route `/metrics` (path to be confirmed with Javi, section 8) rendering the UI body inside the site layout, and a same-origin data route under `/api/metrics/*` created with TanStack Start server handlers that delegate to the core handlers. The site's allowlist is a dedicated server-side constant per site under `src/publishers/<site>/` (not `VITE_PUBLISHER_IDS`, which is the catalogue's scope, compiled into the client and would widen the token's reach whenever the catalogue changes). A test pins it to the standalone dashboard registry entry (OBP `85fd969a-a16c-480b-b641-cb9adf979c3b`, punctum `9c41b13c-cecc-4f6a-a151-be4682915ef5` as of this draft). It is passed to `createMetricsHandlers` at module load, never exported and never read from a request. Pyramid's CSP is Report-Only today, so S0 could not prove PDF export under enforcement; `connect-src 'self'` covers same-origin data and `style-src 'unsafe-inline'` covers emotion, and any move to an enforced CSP needs a retest.

Caching (S0 finding): Pyramid's nitro rule `"/**": { swr: 300, isr: 300 }` caches every route, 404s included. The page route `/metrics` and `/api/metrics/**` get their own rules (`swr: false, cache: false, isr: false`, `Cache-Control: no-store`, `X-Robots-Tag: noindex`), tested in S4. Data is fetched client-side from the no-store route; the page never server-renders data. Filter-options and book-options are also `no-store` on Pyramid (the standalone app's 6 h shared-cache header is not carried over, or its stale window is accepted in writing in S4). The `.server.ts` naming (`**/*.server.*`) is the credential guard S0 proved: S4 repeats the check that a client import fails the build and that the variable name is absent from the client output.

### 4.3 Token placement and isolation

Proposed, in order of preference:

- T1 (baseline, what A4a means): the read credential and `THOTH_METRICS_API_URL` live in each Pyramid project's server environment, read only inside the `./server` handler through a `*.server.ts` file (build-time import protection, proved in S0). Never a `VITE_` name. Never logged. Vercel scope: the production credential is set for the Production environment only. Preview deployments (built from any branch or PR) either get a separate credential for the test API (`api.test.thoth.pub`) or no credential with `METRICS_EMBED_ENABLED` unset; no production token in Preview or Development. Whether Pyramid previews sit behind deployment protection is recorded in S4.
- T2 (chosen): one ZITADEL service user per Pyramid project (for example `thoth-metrics-pyramid-obp`, `-punctum`), each with the same `METRICS_READ_SERVICE` role and its own secret. T2 gives revocation of one site's token without touching the others; it does not narrow what a leaked token can read (the OBP token still reads every entitled publisher), and attribution of upstream traffic by token is unverified (S4 checks whether Thoth logs the calling subject; otherwise the claim is dropped). Token type, lifetime, owner, rotation interval and revocation steps are written down before S4's operator step (identity administration follows ADR-0018); a token without expiry needs Javi's explicit acceptance. Creating the identities needs Javi's go.
- T3 (later, separate ADR, not a prerequisite): a Thoth API change so the credential, or the user token, can read only named publishers (the scoping's B4). It would remove the shared-token weakness for every host. It opens a protected read to a new principal class and needs CRITICAL-style review.

Blast radius to state plainly: the token can read `metricDashboard` and `metricCitations` data, and the measure, platform and data-version lookups, of any publisher whose package grants `METRICS_DASHBOARD` (SPHINX, PYRAMID), because Thoth checks packages but not callers' publishers. In a Pyramid project it lives in the same runtime as all server code and npm dependencies and next to the mailer and CMS secrets. It cannot read OASIS or OBELISK collected data (ADR-0017). Dashboards become public at launch, so the exposure is mostly pre-launch data and the integrity of the credential, not secrecy of the final numbers. A leak would still allow load on the API and reading data before a publisher's launch decision.

Isolation rules the package must enforce and test: allowlist checked before any upstream call and before cache lookup; cache keys include the allowlist; request body bounded (the dashboard route already caps at 16 KiB); strict schema; browser headers ignored; fixed-text log lines containing no submitted id; configuration read per request so a missing value fails closed; `no-store` responses unless the versioned cache says otherwise. The existing server tests (`tests/server/*`) move into the core package and run in its CI unchanged, plus a new test that a handler built for site A refuses site B's publisher id.

Threat: a public, unauthenticated POST that causes authenticated upstream reads is new; the standalone dashboards are behind Vercel SSO. Upstream allows 3 concurrent dashboard reads per API process and waits 1 s for a slot, so a flood on one site can starve every dashboard (`METRICS_BUSY`); free-form dates and filters let a client make every request a cache miss (the cache holds 40 entries); and Pyramid's catalogue calls reach `api.thoth.pub` from the same Vercel egress addresses, so a flood through `/api/metrics/*` could push an address over the per-address WAF limit (INFRA-EDGE-RATE-01) and turn catalogue rendering into 429s on all sites. Acceptance criteria of S4, before any switch-on: a per-client rate limit on `/api/metrics/*`; a bound on distinct cache keys per client (or a normalised key, for example dates snapped to a grain); a load test showing egress addresses stay under the WAF limit with margin and the catalogue is unaffected; a recorded decision on a dedicated egress address or a separate API host for metrics. A Vercel firewall rule is a provider write and needs its own authorization (Pyramid AGENTS.md).

### 4.4 Framework coupling

The spike (stage S0) must show, before any extraction merges: (a) [DONE in S0, PASS] one real chart, the filter form and URL state render and hydrate in a Pyramid page with MUI 7, emotion and MUI X, including server rendering with an emotion cache under TanStack Start; (b) MUI's CSS does not leak into the site and Tailwind does not break MUI (cascade layers or `StyledEngineProvider`, no global baseline reset); (c) the added JavaScript and CSS for `/metrics` only, with all of it in a lazy route chunk so no other page grows; (d) React 19.1 versus 19.2 peers; (e) PDF export (`html2pdf.js`) works under Pyramid's CSP. If (a) to (c) fail, the fallback is A4b or a rewrite of the body on Pyramid's own stack, and this ADR is revisited.

S0 result (2026-12-10, report in project files): (a) to (d) passed for a small sample (entry bundle +354 bytes, MUI chunk 155 kB gzip lazy, CSS in `@layer mui`, React 19.2 fine); (e) is vacuous while the CSP is Report-Only.

S2c result (2026-12-16, report `S2c-report-2026-12-16.md`, measured in a scratch Pyramid build of the punctum site, nothing merged there): the full dashboard hosts. The site's entry chunk grows by 1.9 kB gzip; about 600 kB gzip of extra code is lazy and loads only on the metrics route. Host element styles are identical with the dashboard mounted; its emotion rules touch no bare element; MUI rules sit in `@layer mui`, which is the last layer, so MUI beats Tailwind utilities as in the standalone app (a host that wants utilities to win declares its own layer order). PDF export produced a valid file with the CSP converted to enforcing (the one `eval` violation comes from the host's own entry bundle). The map is client-only and rendered correctly with no hydration mismatch. Not measured: the full dashboard with real data (date pickers and tooltips under data); S4 closes this on punctum behind `METRICS_EMBED_ENABLED`. The host must provide: `geoData.json` at a root-absolute URL (or the path becomes configurable) and the dashboard logo assets; the UI's CSS variables scoped on a wrapper (they come from the standalone `globals.css`) and the palette as an implicit host requirement; a Tailwind `@source` for the package once it sits in `node_modules`; font CSS variables; the dependency overrides the dashboard already carries (`react-simple-maps` d3 and react peer ranges); and a way to demote the dashboard's own `<h1>` so the page has one. These are S4 work and S3 documentation. A4b is not needed on this evidence.

Before S3 publishes anything, `dashboards/schema.ts`, `chartPalette` and `createDashboardConfig` move into the package: today the host-supplied registry reaches back into the UI by alias (`@/interfaces`, `@/utils`, `@/config/create`), which a published package cannot allow (reviewer finding on S2c-1, medium).

### 4.5 Versioning and release order

Semver, published to npm like `metrics-widget` (public registry, with provenance; Javi to confirm public versus a private registry, section 8). Pyramid pins an exact version (lockfile) and bumps in its own authorized PR, which checks the package's provenance, because the core package runs in Pyramid's server process with the credential in reach. S3 documents npm account controls (2FA, trusted publishing, no long-lived publish token). The scope is `@thoth-pub`, an npm organisation Javi created on 2026-12-16 (his earlier organisation `thothpub` is not used); the unscoped `metrics-widget` and `thoth-blocks` packages are to move onto the same scope in a separate change. The data contract with Thoth (`metricDashboard`, registry, filter options, citations) is versioned by the package: a Thoth API change that breaks it is a package major, released before the API deploy where needed. CI in `metrics-dashboard` builds two consumer fixtures on every release (a Next host and a TanStack Start host) and fails the release if either breaks; the metrics-widget consumer smoke test is the model.

Release order for any change: package release, standalone app adopts it (already the first consumer), Pyramid staging adopts it, then each site's production in turn (punctum before OBP). Pyramid `dev` carries unreleased OBP commits (project rule: release other changes by cherry-pick from `main`, never a plain `dev` to `main`). Pyramid's AGENTS.md describes `dev -> feature -> dev`; this ADR asks for an explicit, recorded exception for MET-EMBED-01 stages (branch from `main`, PR to `main`), to be confirmed in S4's issue.

## 5. Consequences

- Positive: the site's real navbar and footer; no extra hop or second origin; one implementation of the dashboard UI and data handling; the six non-Pyramid dashboards keep working and benefit from every fix.
- Negative: the highest maintenance of the options (framework-neutral handler, two consumer fixtures in CI, MUI inside a Tailwind and base-ui site); the token now exists in more than one deployment; every UI change is tested on two hosts.
- Risk: in-flight dashboard work (metrics-dashboard#119 quarter data, #124 per-dashboard deploy filter) touches the files being moved. Extraction PRs must be sequenced after or with them, and #124's path filters must still select only the affected dashboards after files move into `packages/`.

## 6. Protection and launch

Pyramid sites are public, so a deployed `/metrics` page is visible to anyone. Protection therefore becomes an explicit switch, not Vercel SSO:

- Each site gets a server-read gate `METRICS_EMBED_ENABLED` (default off). While off, the page route and every data route answer the site's normal 404, byte-identical, `no-store`, checked before the body or the credential is read, so the first deploys carry no public exposure and no navbar link. On Vercel an environment variable applies to new deployments only, so this gate is changed by a redeploy, not an instant kill switch; if an instant switch is wanted, S4 uses Edge Config (read per request) and says so. The page gate is server-side only (loader or server function), never a client check of a build-time value, and the routes are exempt from nitro's route cache (4.2) so neither a 404 nor a 200 outlives a change.
- Merge, deploy, switch-on and the navbar link are four separate gates; each needs Javi's typed go and names the site.
- Pyramid preview deployments run with the gate off (see 4.3). The page shows the same coverage notice and partial/unknown states as the standalone dashboard, is `noindex` by header and meta, and is not listed in the site's sitemap.
- Each gate has exit criteria (observation period, error rate, upstream load, no `METRICS_BUSY`) and a rollback step recorded in its issue; S5 starts only after punctum meets them.
- Switch-on for a site is allowed only after the rate limit, cache bounds and load test of 4.3, and Javi's decision that dashboards go public (his 2026-11-25 rule: when production ready) and a coverage check of that publisher's days (OBP website days read `UNKNOWN` while a history account is enabled, and OBP history coverage stays `UNKNOWN` until MET-HIST-01 H2).
- The standalone dashboards stay behind Vercel SSO until Javi lifts it; this ADR does not change that.
- The page is `noindex` until the switch is on and Javi asks for indexing.

## 7. Proposed stages (each its own issue, branch and PR; one writer per branch)

- S0 Spike: DONE 2026-12-10, result Go (scratch branch, no merge).
- Status 2026-12-16: S1 merged (PR 174), S2a (PR 179), S2b (PR 181) and S2c-1 (PR 195) merged into `dev`, nothing released or deployed; S2c measurements done (section 4.4). Next: S3, which needs Javi's go.
- (original S0 text) Spike (no merge): metrics-dashboard and thoth-pyramid scratch branches proving 4.4 (a) to (e) and the TanStack import protection for the credential. Output: a short report with bundle sizes. Gate: Javi decides go, A4b or stop.
- S1 `metrics-dashboard`: extract `core` and its server tests; the Next routes become thin callers; no behaviour change; #124 filters verified.
- S2 `metrics-dashboard`: extract `ui` with the URL-state, config and font adapters; standalone app consumes it; visual and test parity.
- S3 `metrics-dashboard`: publishing pipeline, provenance, two consumer fixtures, versioning policy in the README.
- S4 `thoth-pyramid`: punctum first, behind `METRICS_EMBED_ENABLED`: data route, `/metrics` page, per-site config, tests including cross-site refusal and flag-off 404. Operator step (Javi): create the per-site credential (T2) and set Vercel env. Preview only.
- S5 `thoth-pyramid`: OBP, same shape, after punctum is observed.
- S6 Launch per site: switch on, navbar link, rate rule, observation. Separate from S4 and S5.
- Optional later: T3 token model ADR; thoth-app consumer (B3) reuses the same packages.

Each stage issue carries an explicit write budget, path list, base SHA and action-authorization matrix (both repositories' AGENTS.md), and names Pyramid's dependency change (MUI, MUI X, emotion) as a separately authorized action. S1 acceptance: a table mapping every current `tests/server` file to its new home with every assertion kept (seven of the 13 import `@/config` or `next/*` and need rewriting, not moving), the per-dashboard registry-parity test stays in the host, plus the cross-site refusal and two-instance isolation tests, and the Vercel ignore step still selecting only affected dashboards. S1 also fixes: workspace layout and Next consumption (`transpilePackages` or built output), alias and tsconfig paths, Dockerfile and CI over workspaces, export maps. S2 acceptance includes the S0 open items. S6 is split: rate rule and load check first, then switch-on and link as separate gates.

Review: one reviewer on the project's default model per stage; escalation to a stronger review for S1 (credential handling), S3 (publication and supply chain), S4 and S6 because they place and expose a secret-bearing route.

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
