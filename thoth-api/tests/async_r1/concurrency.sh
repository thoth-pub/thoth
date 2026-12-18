#!/usr/bin/env bash
# R1 concurrency tests (spec Part 2, tag C) on PostgreSQL 17 with distinct sessions.
set -u
: "${PGURL:?set PGURL}"
MIG="$(cd "$(dirname "$0")/../../migrations/20261215_release_r_events" && pwd)"
Q() { psql "$PGURL" -X -q -At -v ON_ERROR_STOP=1 "$@"; }
fail=0
ok()  { echo "PASS $1"; }
bad() { echo "FAIL $1 -- $2"; fail=1; }
eq()  { [ "$2" = "$3" ] && ok "$1" || bad "$1" "expected [$3] got [$2]"; }
now() { date +%s.%N; }
lt()  { [ "$(echo "$1 < $2" | bc)" = 1 ]; }
ge()  { [ "$(echo "$1 >= $2" | bc)" = 1 ]; }

Q -c "drop schema public cascade; create schema public; create extension if not exists \"uuid-ossp\" schema public" >/dev/null
Q -c "create type work_type as enum ('monograph','textbook');
create table work(work_id uuid primary key default public.uuid_generate_v4(), work_type work_type not null default 'monograph',
  imprint_id uuid not null default public.uuid_generate_v4(), doi text, updated_at_with_relations timestamptz);
create table async_job(async_job_id uuid primary key default public.uuid_generate_v4());"
Q -1 -f "$MIG/up.sql" >/dev/null
Q -c "select async_event_emission_switch(array['WORK_CHANGED','WORK_DELETED'], true,'t','a','start')" >/dev/null
Q -c "select async_event_emission_arm(array['WORK_CHANGED','WORK_DELETED'],'t','a','arm')" >/dev/null
DB="$(psql "$PGURL" -X -At -c 'select current_database()')"
deadlocks0=$(Q -c "select deadlocks from pg_stat_database where datname='$DB'")

# C1 shared key does not serialize writers
t0=$(now)
( Q -c "begin; insert into work(doi) values ('w1'); select pg_sleep(1.5); commit" >/dev/null ) &
( Q -c "begin; insert into work(doi) values ('w2'); select pg_sleep(1.5); commit" >/dev/null ) &
wait; el=$(echo "$(now) - $t0" | bc)
lt "$el" 2.6 && ok "m_emit_shared_key_does_not_serialize_writers (${el}s)" || bad m_emit_shared_key_does_not_serialize_writers "took $el"

# C2 stop is a clean cut: the stop waits for a writer that holds the shared key
n_before=$(Q -c "select count(*) from async_event")
( Q -c "begin; insert into work(doi) values ('holder'); select pg_sleep(1.5); commit" >/dev/null ) &
sleep 0.4
t0=$(now)
r=$(Q -c "select async_event_emission_switch(array['WORK_CHANGED'], false,'t','a','stop')")
el=$(echo "$(now) - $t0" | bc); wait
eq m_switch_stop_applied "$(echo "$r" | jq -r .outcome)" APPLIED
ge "$el" 0.8 && ok "m_switch_stop_waits_for_key_holder (${el}s)" || bad m_switch_stop_waits_for_key_holder "waited only $el"
eq m_stop_includes_holder_event "$(( $(Q -c 'select count(*) from async_event') - n_before ))" 1
Q -c "insert into work(doi) values ('after-stop')"
eq m_no_event_commits_after_the_stop "$(( $(Q -c 'select count(*) from async_event') - n_before ))" 1

# C3 a writer that read "enabled" and reaches the key after a stop inserts no event
Q -c "select async_event_emission_switch(array['WORK_CHANGED'], true,'t','a','start')" >/dev/null
n_before=$(Q -c "select count(*) from async_event")
( Q -c "begin; select pg_advisory_xact_lock(1095981393, hashtext('WORK_CHANGED')); select pg_sleep(1.5); set local thoth.x='y'; update async_event_kind set emission_enabled=false where event_kind='WORK_CHANGED'; commit" >/dev/null ) &
sleep 0.4
Q -c "insert into work(doi) values ('raced')"; wait
eq m_event_insert_skipped_when_disabled_after_grant "$(( $(Q -c 'select count(*) from async_event') - n_before ))" 0
Q -c "select async_event_emission_switch(array['WORK_CHANGED'], true,'t','a','start')" >/dev/null
Q -c "select async_event_emission_arm(array['WORK_CHANGED'],'t','a','arm')" >/dev/null

# C4 savepoint rollback retakes the key
n_before=$(Q -c "select count(*) from async_event")
Q -c "begin; savepoint s; insert into work(doi) values ('sp1'); rollback to s; insert into work(doi) values ('sp2'); commit" >/dev/null
eq r8_23_savepoint_rollback_retakes_key "$(( $(Q -c 'select count(*) from async_event') - n_before ))" 1

# C5 arm holds the keys against a stop
( Q -c "begin; select async_event_emission_arm(array['WORK_CHANGED'],'t','a','arm') is not null; select pg_sleep(0.6); commit" >/dev/null ) &
sleep 0.25
t0=$(now); Q -c "select async_event_emission_switch(array['WORK_CHANGED'], false,'t','a','stop')" >/dev/null
el=$(echo "$(now) - $t0" | bc); wait
ge "$el" 0.3 && ok "m_arm_holds_keys_against_stop (${el}s)" || bad m_arm_holds_keys_against_stop "stop did not wait: $el"
Q -c "select async_event_emission_switch(array['WORK_CHANGED'], true,'t','a','start')" >/dev/null
Q -c "select async_event_emission_arm(array['WORK_CHANGED'],'t','a','arm')" >/dev/null

# C6 key holder with a stalled client is ended by the idle timer; a queued writer proceeds
( { printf "begin;\nselect async_event_emission_arm(array['WORK_CHANGED'],'t','a','arm') is not null;\n"; sleep 4; printf "select 1;\n"; } | psql "$PGURL" -X -q -At > /tmp/stall.out 2>&1 ) &
sleep 0.4
t0=$(now); Q -c "insert into work(doi) values ('queued')"; el=$(echo "$(now) - $t0" | bc)
lt "$el" 2.5 && ok "m_stalled_key_holder_ended_within_bound: queued writer proceeded in ${el}s" || bad m_stalled_key_holder_ended_within_bound "queued writer waited $el"
wait
grep -qiE 'idle-in-transaction|terminating connection|timeout' /tmp/stall.out && ok "m_stalled_client_session_was_ended" || bad m_stalled_client_session_was_ended "$(cat /tmp/stall.out)"
eq m_control_timeouts_never_zero_in_function "$(psql "$PGURL" -X -q -At -c "begin; select async_event_emission_arm(array['WORK_CHANGED'],'t','a','arm') is not null; select current_setting('statement_timeout')||current_setting('tcp_user_timeout')||current_setting('transaction_timeout'); rollback" | tail -1)" "1s10005s"
eq m_transaction_timeout_zero_before_the_member_set "$(Q -c "show transaction_timeout")" 0

# C7 break-glass: disable the work trigger
Q -c "alter table work disable trigger async_work_emit"
eq m_emitter_installed_false_while_disabled "$(Q -c "select async_event_emitter_installed('WORK_CHANGED')")" f
n_before=$(Q -c "select count(*) from async_event"); Q -c "insert into work(doi) values ('bg')"
eq m_break_glass_trigger_off_emits_nothing "$(( $(Q -c 'select count(*) from async_event') - n_before ))" 0
Q -c "alter table work enable trigger async_work_emit"
eq m_emitter_installed_true_after_enable "$(Q -c "select async_event_emitter_installed('WORK_CHANGED')")" t

deadlocks1=$(Q -c "select deadlocks from pg_stat_database where datname='$DB'")
eq pg_stat_database_deadlocks_unchanged "$deadlocks1" "$deadlocks0"
[ $fail = 0 ] && echo "ALL R1 CONCURRENCY TESTS PASSED" || { echo "SOME R1 CONCURRENCY TESTS FAILED"; exit 1; }
