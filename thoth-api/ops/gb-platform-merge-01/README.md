# GB-PLATFORM-MERGE-01 (thoth#1120)

One-shot, reviewed SQL that moves the archive Google Books history (platform `google_books`, account
`obp-google-books`, measure `views`, DAY grain) onto the driver platform `google-books`, in one transaction.
Risk HIGH (production data rewrite, no retraction in Thoth). Nothing here runs from CI or on deploy; a production run
needs a snapshot first, a quiet database and the CTO's typed go on the exact script bytes.

| File | Purpose |
| --- | --- |
| `preflight.sql` | read-only counts: rows per platform, month key clashes, imports, leases, rollup state |
| `merge.sql` | the move; dry run by default (ends in ROLLBACK) |
| `hashfns.sql` | Thoth's identity and content hashes in SQL (mirrors `metric_ingestion/hash.rs`) |
| `test/` | scratch-database fixture, independent state check, `run-tests.sh` (19 cases) |

## What `merge.sql` does

Locks both platform rows, the platforms' source accounts and the rollup state row, then checks: both platforms and the
`views` measure exist; the source platform holds only this account's DAY `views` records; the target has an enabled
`views` pair with DAY (and country, institution and publication support where the data uses them); the table list equals
every table with a `platform_id` column; no import is PROCESSING and no lease or rollup claim is live; no OPERAS mapping
or publisher approval sits on the source platform; no derived row (rollup day/month/country/institution/year, native
projections) would clash on the target.

It then proves the SQL hashes against the stored data (every record's identity hash, every revision's content hash with
methodology `operas-legacy:https://metrics.operas-eu.org/google-books/views/v1`, every provenance row's hashes) and stops
on any mismatch. The move rewrites `platform_id` and the hashes of records, revisions and provenance, `platform_id` of every other
table and of the account. Post-conditions: no row left on the source platform, hashes equal what Thoth computes, counts
and sums equal, the same rollup rows with the same values, every record's current value unchanged. It exports the old and
new hashes to CSV before it commits.

Not touched: `metric_import_batch.request_hash` (hashes the platform code as submitted), the registry, import rows.
The `google_books` platform row and its `views` pair stay; disabling the pair is a separate API step after the run.

Replay safety: the archive driver refuses a claim whose platform differs from the bundle's (`google_books`), so a replay
of the archive bundle after the move fails closed; the account's imports are COMPLETED and its checkpoint is final.

## Run

```text
PGOPTIONS='-c default_transaction_read_only=on' psql -f preflight.sql
psql -v outdir=/run/record/ -f merge.sql | tee dry.log                         # dry run, ROLLBACK
psql -v outdir=/run/record/ -v commit=1 -v expect_records=<n> -f merge.sql      # real run, n from the dry run
```

Then `VACUUM (ANALYZE)` the touched tables and run the rollup worker until it reports exhausted. Rollback is a snapshot
restore. Run in tmux under `tee`; no import, drain or rollup may run meanwhile.

## Tests

```text
DB=<disposable database with every migration applied> test/run-tests.sh
```

The fixture truncates Metrics tables; never point it at a real database. The runner covers the Rust golden vectors, the
dry run, the `expect_records` guard, a full commit checked by an independent query, a second run refusing, and nine
fail-closed cases (target clash, wrong stored hash, PROCESSING import, foreign provenance hash, disabled target pair,
second account, OPERAS mapping, live lease).
