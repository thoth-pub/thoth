#!/usr/bin/env bash
# Scratch-only tests for ../merge.sql. Usage: DB=gbm_scratch ./run-tests.sh   (a disposable database with every
# Thoth migration applied; the fixture truncates Metrics tables). Run from any directory.
set -u
export PGOPTIONS="-c client_min_messages=warning"
cd "$(dirname "$0")"
DB=${DB:-gbm_scratch}
PSQL=(psql -X -q -v ON_ERROR_STOP=1 -d "$DB")
OUT=$(mktemp -d)/
pass=0; fail=0
ok()   { echo "PASS $1"; pass=$((pass+1)); }
bad()  { echo "FAIL $1"; fail=$((fail+1)); }
load() { "${PSQL[@]}" -f fixture-scratch-only.sql >/dev/null || { echo "fixture failed"; exit 2; }; }
merge() { "${PSQL[@]}" -v outdir="$OUT" "$@" -f ../merge.sql 2>&1; }
q() { "${PSQL[@]}" -Atc "$1"; }
state() { "${PSQL[@]}" -At -F= -f check-state.sql | tr '\n' ' '; }

# T0 the SQL hashes equal the Rust golden vectors (hash.rs tests, golden_identity / golden_content_hash_vector)
g=$("${PSQL[@]}" -At -F' ' <<'SQL'
\i ../hashfns.sql
SELECT pg_temp.identity_hash('11111111-1111-4111-8111-111111111111','22222222-2222-4222-8222-222222222222','33333333-3333-4333-8333-333333333333','44444444-4444-4444-8444-444444444444',DATE '2026-03-01',DATE '2026-04-01','GB','55555555-5555-4555-8555-555555555555'),
       pg_temp.content_hash('11111111-1111-4111-8111-111111111111','22222222-2222-4222-8222-222222222222','33333333-3333-4333-8333-333333333333','44444444-4444-4444-8444-444444444444',DATE '2026-03-01',DATE '2026-04-01','GB','55555555-5555-4555-8555-555555555555',42,'cloudfront-title-session/2');
SQL
)
[ "$g" = "d62b755cfa08b51f8302369799de141b35f888e67ada1eb33ba8ea52170129e4 3f55e93f3801b00db0447f558146e609441872322f98ff052f88f67a149bef44" ] && ok "T0 SQL hashes equal the Rust golden vectors" || { bad "T0 golden vectors"; echo "$g"; }

# T1 dry run: succeeds, changes nothing
load; before=$(q "select md5(string_agg(identity_hash,'' order by identity_hash)) from metric_record")
o=$(merge) && echo "$o" | grep -q "dry run: ROLLBACK" && [ "$before" = "$(q "select md5(string_agg(identity_hash,'' order by identity_hash)) from metric_record")" ] \
  && [ "$(q "select count(*) from metric_record where platform_id='aaaaaaaa-0000-4000-8000-000000000001'")" = 300 ] && ok "T1 dry run writes nothing" || { bad "T1 dry run"; echo "$o" | tail -5; }

# T2 commit needs the exact expect_records
load; o=$(merge -v commit=1) && bad "T2a commit without expect_records" || ok "T2a commit without expect_records refused"
o=$(merge -v commit=1 -v expect_records=299) && bad "T2b wrong expect_records" || ok "T2b wrong expect_records refused"
[ "$(q "select count(*) from metric_record where platform_id='aaaaaaaa-0000-4000-8000-000000000001'")" = 300 ] && ok "T2c refused commits left the data" || bad "T2c"

# T3 real run; independent state check
o=$(merge -v commit=1 -v expect_records=300) && s=$(state) || { bad "T3 commit"; echo "$o" | tail -8; }
echo "state: $s"
[ "$s" = "src_rows_left=0 bad_identity=0 bad_prov_identity=0 prov_content_not_a_revision_hash=0 google_books_records=500 bad_content_archive=0 " ] && ok "T3 commit moves everything, hashes verified independently" || bad "T3 state"
[ "$(q "select platform_id from metric_source_account where code='obp-google-books'")" = aaaaaaaa-0000-4000-8000-000000000002 ] && ok "T3b account re-pointed" || bad "T3b"
[ "$(q "select count(*) from metric_record where platform_id='aaaaaaaa-0000-4000-8000-000000000002' and measure_id=(select measure_id from metric_measure where code='sessions')")" = 100 ] && ok "T3c target's own rows untouched" || bad "T3c"
ls "$OUT" | grep -q moved-provenance && ok "T3d export files written" || bad "T3d"
# T3e second run refuses (already moved)
o=$(merge) && bad "T3e rerun after move" || ok "T3e rerun after the move refuses"

neg() { # name, SQL to break the fixture, expected message fragment
  load; q "$2" >/dev/null; o=$(merge -v commit=1 -v expect_records=300); rc=$?
  if [ $rc -ne 0 ] && echo "$o" | grep -q "$3" && [ "$(q "select count(*) from metric_record where platform_id='aaaaaaaa-0000-4000-8000-000000000001'")" = 300 ]; then ok "$1"; else bad "$1"; echo "$o" | tail -4; fi
}
neg "N1 month rollup clash on the target" "set session_replication_role=replica; insert into metric_rollup_work_month (work_id, platform_id, measure_id, month_start, value, requires_country_coverage, requires_institution_coverage, watermark) select work_id, 'aaaaaaaa-0000-4000-8000-000000000002', measure_id, month_start, 1, false, false, 1 from metric_rollup_work_month where platform_id='aaaaaaaa-0000-4000-8000-000000000001' limit 1" "clash"
neg "N2 stored content hash not reproducible" "update metric_record_revision set content_hash = 'x' where record_revision_id = (select rv.record_revision_id from metric_record_revision rv join metric_record r using (record_id) where r.platform_id='aaaaaaaa-0000-4000-8000-000000000001' limit 1)" "content_hash"
neg "N3 stored identity hash not reproducible" "update metric_record set identity_hash = 'x' where record_id = (select record_id from metric_record where platform_id='aaaaaaaa-0000-4000-8000-000000000001' limit 1)" "identity_hash"
neg "N4 import PROCESSING" "update metric_import set status='PROCESSING' where import_id='dddddddd-0000-4000-8000-000000000001'" "PROCESSING"
neg "N5 provenance with a foreign content hash" "update metric_record_provenance set content_hash='foreign' where record_provenance_id=(select p.record_provenance_id from metric_record_provenance p join metric_record r using (record_id) where r.platform_id='aaaaaaaa-0000-4000-8000-000000000001' limit 1)" "no revision hash"
neg "N6 target pair disabled" "update metric_platform_measure set enabled=false where platform_id='aaaaaaaa-0000-4000-8000-000000000002'" "no enabled"
neg "N7 second account on the source platform" "update metric_source_account set platform_id='aaaaaaaa-0000-4000-8000-000000000001' where code='google-books-pc-ulp'" "other source account"
neg "N8 operas mapping on the source platform" "insert into metric_operas_mapping (platform_id, measure_id, event_uri, measure_uri, uploader_uri, enabled) select 'aaaaaaaa-0000-4000-8000-000000000001', measure_id, 'x', 'x', 'x', true from metric_measure where code='views'" "operas_mapping"
neg "N9 live claim lease" "insert into metric_source_checkpoint (source_account_id, partition_key, lease_owner, lease_expires_at) values ('cccccccc-0000-4000-8000-000000000002','p','x', now() + interval '1 hour')" "claim lease"
echo "passed=$pass failed=$fail"
[ $fail -eq 0 ]
