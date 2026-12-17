# V-NATIVE, faster form

`vnative_counts_v2.sql` returns the twelve V-NATIVE counts (all must be 0) and
`vnative_keys_v2.sql` lists the rows behind them, as the register describes
(`docs/metrics/contract-register.md`, V-NATIVE). Both run in a `READ ONLY`
transaction with a 600 s `statement_timeout` and end in `ROLLBACK`.

They differ from the register's text only in the per-cell total: it comes from
one pre-aggregated `mask_sum` join instead of a correlated subquery, and
`enable_nestloop` is off so the planner uses hash joins.

Run with `PGOPTIONS='-c default_transaction_read_only=on' psql -f <file>`.
Measured at 326 s with all counts 0 on a restore of the 2026-11-30 production
snapshot (one instance class below production).
