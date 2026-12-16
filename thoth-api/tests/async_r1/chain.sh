#!/usr/bin/env bash
# R1 upgrade-chain tests (Part 2: x_pa_*). Applies every migration in order with psql, so the R1
# migration is checked (a) as an upgrade of a populated database at the previous release's schema,
# (b) as the last step of a full empty-database chain, and (c) round-tripped through down.sql.
# Needs PostgreSQL 17 and a superuser. Usage: PGURL=postgres://.../postgres chain.sh
set -u
: "${PGURL:?set PGURL (a superuser URL for a maintenance database)}"
ROOT="$(cd "$(dirname "$0")/../../migrations" && pwd)"
R1=20261215_release_r_events
fail=0
ok()  { echo "PASS $1"; }
bad() { echo "FAIL $1 -- $2"; fail=1; }
eq()  { [ "$2" = "$3" ] && ok "$1" || bad "$1" "expected [$3] got [$2]"; }
fresh() { psql "$PGURL" -X -q -c "drop database if exists $1" -c "create database $1" >/dev/null; echo "${PGURL%/*}/$1"; }
apply() { # url, dirs...
  local url=$1; shift
  for d in "$@"; do
    psql "$url" -X -q -v ON_ERROR_STOP=1 -1 -f "$ROOT/$d/up.sql" >/dev/null 2>/tmp/chain.err || { echo "migration $d: $(head -3 /tmp/chain.err)"; return 1; }
  done
}
OLD=$(ls "$ROOT" | grep -v "^$R1$")
ALL=$(ls "$ROOT")
[ "$(echo "$ALL" | tail -1)" = "$R1" ] || bad x_pa_r1_is_last_migration "$(echo "$ALL" | tail -1)"

# x_pa_full_empty_database_chain (this covers the pre-v1.7 start too: the chain begins at v1.0.0)
url=$(fresh chain_empty)
apply "$url" $ALL && ok x_pa_full_empty_database_chain || bad x_pa_full_empty_database_chain "$(cat /tmp/chain.err | head -3)"
eq x_pa_empty_chain_emission_off "$(psql "$url" -X -At -c "select count(*) from async_event_kind where emission_enabled")" 0

# x_pa_upgrade_from_pre_v1_7_chain: a populated database at the oldest schema, upgraded through
# every later migration including R1
PRE=$(echo "$OLD" | awk '$0 < "20260805"')
url=$(fresh chain_pre17)
apply "$url" $PRE || bad x_pa_pre_v1_7_chain_applies "$(head -3 /tmp/chain.err)"
Q() { psql "$url" -X -q -At -v ON_ERROR_STOP=1 "$@"; }
pid=$(Q -c "insert into publisher(publisher_name) values ('P') returning publisher_id")
iid=$(Q -c "insert into imprint(publisher_id, imprint_name) values ('$pid','I') returning imprint_id")
Q -c "insert into work(work_type, work_status, imprint_id, edition) values ('monograph','forthcoming','$iid',1)" >/dev/null
REST=$(echo "$ALL" | awk '$0 >= "20260805"')
apply "$url" $REST && ok x_pa_upgrade_from_pre_v1_7_chain || bad x_pa_upgrade_from_pre_v1_7_chain "$(head -3 /tmp/chain.err)"
eq x_pa_pre_v1_7_keeps_the_work "$(Q -c 'select count(*) from work')" 1

# x_pa_upgrade_from_v1_18_schema: populated database at the previous schema, then R1
url=$(fresh chain_upgrade)
apply "$url" $OLD || bad x_pa_old_chain_applies "$(head -3 /tmp/chain.err)"
Q() { psql "$url" -X -q -At -v ON_ERROR_STOP=1 "$@"; }
pid=$(Q -c "insert into publisher(publisher_name) values ('P') returning publisher_id")
iid=$(Q -c "insert into imprint(publisher_id, imprint_name) values ('$pid','I') returning imprint_id")
for n in 1 2 3; do
  Q -c "insert into work(work_type, work_status, imprint_id, edition) values ('monograph','forthcoming','$iid',1)" >/dev/null
done
before=$(Q -c "select count(*) from work"); eq x_pa_seed_has_rows "$before" 3
apply "$url" "$R1" && ok x_pa_upgrade_from_v1_18_schema || bad x_pa_upgrade_from_v1_18_schema "$(head -3 /tmp/chain.err)"
eq x_pa_upgrade_keeps_rows "$(Q -c 'select count(*) from work')" "$before"
eq x_pa_upgrade_emits_nothing_for_existing_rows "$(Q -c 'select count(*) from async_event')" 0
Q -c "update work set work_status='cancelled' where work_id=(select work_id from work order by work_id limit 1)" >/dev/null
eq x_pa_old_writer_with_emission_off_emits_nothing "$(Q -c 'select count(*) from async_event')" 0
eq x_pa_old_writer_write_succeeds "$(Q -c "select count(*) from work where work_status='cancelled'")" 1

# x_pa_rolling_mixed_api_and_worker_versions: a writer that knows nothing of R1 (plain SQL, no
# isolation statement) works with the new schema in both states; the full previous suite runs in
# async_r1_previous_image.yml.
r=$(Q -c "select async_event_emission_switch(array['WORK_CHANGED','WORK_DELETED'], true, 'chain','sa','start')")
eq x_pa_switch_applies "$(echo "$r" | jq -r .outcome)" APPLIED
r=$(Q -c "select async_event_emission_arm(array['WORK_CHANGED','WORK_DELETED'], 'chain','sa','arm')")
eq x_pa_arm_applies "$(echo "$r" | jq -r .outcome)" APPLIED
Q -c "update work set work_status='postponed-indefinitely' where work_id=(select work_id from work order by work_id desc limit 1)" >/dev/null
eq x_pa_unaware_writer_emits_one_event "$(Q -c "select count(*) from async_event where event_kind='WORK_CHANGED'")" 1

# down.sql refuses while events exist, and round-trips when there are none
out=$(psql "$url" -X -q -At -1 -f "$ROOT/$R1/down.sql" 2>&1); echo "$out" | grep -qi "event" && ok x_pa_down_refuses_with_events || bad x_pa_down_refuses_with_events "$out"
url=$(fresh chain_down)
apply "$url" $ALL
psql "$url" -X -q -v ON_ERROR_STOP=1 -1 -f "$ROOT/$R1/down.sql" >/dev/null 2>/tmp/chain.err && ok x_pa_down_with_no_events || bad x_pa_down_with_no_events "$(head -3 /tmp/chain.err)"
apply "$url" "$R1" && ok x_pa_up_again_after_down || bad x_pa_up_again_after_down "$(head -3 /tmp/chain.err)"
exit $fail
