#!/usr/bin/env bash
# R1 database tests (spec R0-MECH R6.1 Part 2, slice R1) against a minimal `work` table and the
# R1 migration. Needs PostgreSQL 17 (transaction_timeout). Usage: PGURL=... functions.sh
set -u
: "${PGURL:?set PGURL}"
MIG="$(cd "$(dirname "$0")/../../migrations/20261215_release_r_events" && pwd)"
Q() { psql "$PGURL" -X -q -At -v ON_ERROR_STOP=1 "$@"; }
fail=0
ok()  { echo "PASS $1"; }
bad() { echo "FAIL $1 -- $2"; fail=1; }
eq()  { [ "$2" = "$3" ] && ok "$1" || bad "$1" "expected [$3] got [$2]"; }
err() { # name, expected-substring, sql
  out=$(psql "$PGURL" -X -q -At -c "$3" 2>&1); echo "$out" | grep -q "$2" && ok "$1" || bad "$1" "no '$2' in: $out"; }

Q -c "drop schema public cascade; create schema public; create extension if not exists \"uuid-ossp\" schema public" >/dev/null
Q -c "create type work_type as enum ('monograph','textbook');
create table work(work_id uuid primary key default public.uuid_generate_v4(), work_type work_type not null default 'monograph',
  imprint_id uuid not null default public.uuid_generate_v4(), doi text, updated_at_with_relations timestamptz);
create table title(title_id serial primary key, work_id uuid references work on delete cascade);
create table async_job(async_job_id uuid primary key default public.uuid_generate_v4());"
Q -1 -f "$MIG/up.sql" >/dev/null

# emission off: inert
Q -c "insert into work(doi) values ('10.1/a')"
eq m_emit_disabled_inserts_nothing "$(Q -c 'select count(*) from async_event')" 0

# switch on (own autocommit statement)
r=$(Q -c "select async_event_emission_switch(array['WORK_CHANGED','WORK_DELETED'], true, 'test','sa','start')")
eq m_switch_start_applied "$(echo "$r" | jq -r .outcome)" APPLIED
r=$(Q -c "select async_event_emission_arm(array['WORK_CHANGED','WORK_DELETED'], 'test','sa','arm')")
eq m_arm_applied "$(echo "$r" | jq -r .outcome)" APPLIED
eq m_arm_sets_floor "$(Q -c "select count(*) from async_event_kind where emission_floor_xid is not null")" 2

Q -c "insert into work(doi) values ('10.1/b')"
Q -c "update work set doi='10.1/c' where doi='10.1/b'"
Q -c "insert into title(work_id) select work_id from work where doi='10.1/c'"
Q -c "delete from work where doi='10.1/c'"
eq m_emit_on_insert_update_delete "$(Q -c "select string_agg(event_kind||(payload ? 'previous_doi')::text, ',' order by created_at) from async_event")" "WORK_CHANGEDfalse,WORK_CHANGEDtrue,WORK_DELETEDfalse"
eq m_emit_work_deleted_once_children_cascade_silently "$(Q -c "select count(*) from async_event where event_kind='WORK_DELETED'")" 1
eq m_emit_event_and_inbox_row "$(Q -c "select (select count(*) from async_event)=(select count(*) from async_event_inbox)")" t
Q -c "begin; insert into work(doi) values ('rb'); rollback" >/dev/null
eq m_emit_rollback_leaves_neither "$(Q -c "select count(*) from async_event where payload ? 'work_id'" )" "$(Q -c "select count(*) from async_event_inbox")"
eq m_emit_before_insert_overrides_supplied_values "$(Q -c "
  with i as (insert into async_event(event_kind,payload_version,payload,routing_generation,emitted_xact,created_at)
             values ('WORK_CHANGED',1,'{}',99,'1'::xid8,'2000-01-01') returning routing_generation, created_at)
  select routing_generation=0 and created_at>'2020-01-01' from i")" t

# isolation fail-closed, emission on and off
err m_work_writer_repeatable_read_fails_on "ASYNC_ROUTE_ISOLATION" "begin isolation level repeatable read; insert into work(doi) values('x'); rollback"
err m_work_writer_serializable_fails_on "ASYNC_ROUTE_ISOLATION" "begin isolation level serializable; insert into work(doi) values('x'); rollback"

# truncate guards
err m_truncate_work_refused_while_enabled "ASYNC_TRUNCATE_WORK_REFUSED" "truncate work cascade"
err m_truncate_event_refused_with_events "ASYNC_TRUNCATE_REFUSED" "truncate async_event cascade"
err m_truncate_raises_outside_read_committed "ASYNC_ROUTE_ISOLATION" "begin isolation level repeatable read; truncate async_route_command, async_emission_gap cascade; rollback" 
err m_event_immutable "ASYNC_EVENT_IMMUTABLE" "update async_event set payload_version=2"
err m_inbox_delete_refused "ASYNC_INBOX_DELETE_REFUSED" "delete from async_event_inbox"
err m_kind_delete_refused "ASYNC_EVENT_KIND_DELETE_REFUSED" "delete from async_event_kind"
err m_routing_generation_control_only "ASYNC_ROUTING_GENERATION_CONTROL_ONLY" "update async_routing_state set routing_generation=5"
err m_versions_changed_only_through_function "ASYNC_EMISSION_VERSIONS_FUNCTION_ONLY" "update async_event_kind set emission_versions='{1,2}' where event_kind='WORK_CHANGED'"
r=$(Q -c "select async_event_set_emission_versions('WORK_CHANGED', array[1,2]::smallint[], 't','a','r')")
eq m_emission_versions_locked_for_work_kinds "$(echo "$r" | jq -r .code)" EMISSION_VERSIONS_LOCKED

# first-lock rule
err m_emission_functions_refused_after_a_write "ASYNC_ROUTE_FIRST_WRITER" "begin; insert into work(doi) values('w'); select async_event_emission_arm(array['WORK_CHANGED'],'t','a','r'); rollback"
err m_emission_function_refused_when_caller_holds_a_lock "ASYNC_ROUTE_FIRST_WRITER" "begin; lock table title in access share mode; select async_event_emission_arm(array['WORK_CHANGED'],'t','a','r'); rollback"
err m_emission_function_refused_when_caller_holds_advisory_lock "ASYNC_ROUTE_FIRST_WRITER" "begin; select pg_advisory_xact_lock(7); select async_event_emission_arm(array['WORK_CHANGED'],'t','a','r'); rollback"

# command idempotency and outcome write-once
cid=$(Q -c "insert into async_route_command(request_id, command_kind, actor, authority, reason, input_digest) values (public.uuid_generate_v4(),'ARM_EMISSION','t','a','r','d') returning command_id")
r=$(Q -c "select async_event_emission_arm(array['WORK_CHANGED'],'t','a','r','$cid')"); eq m_command_row_outcome_written "$(echo "$r" | jq -r .outcome)" APPLIED
r2=$(Q -c "select async_event_emission_arm(array['WORK_CHANGED'],'t','a','r','$cid')"); eq m_command_stored_outcome_returned "$r2" "$r"
err m_command_outcome_write_once "ASYNC_COMMAND_APPEND_ONLY" "update async_route_command set outcome='REFUSED' where command_id='$cid'"

# a command row of another kind is refused (F11); a preset transaction_timeout is refused (F3)
cid2=$(Q -c "insert into async_route_command(request_id, command_kind, actor, authority, reason, input_digest) values (public.uuid_generate_v4(),'SWITCH_EMISSION','t','a','r','d') returning command_id")
err m_command_kind_must_match "ASYNC_ROUTE_REQUEST_CONFLICT" "select async_event_emission_arm(array['WORK_CHANGED'],'t','a','r','$cid2')"
err m_preset_transaction_timeout_refused "ASYNC_ROUTE_TIMEOUT_PRESET" "begin; set local transaction_timeout='9s'; select async_event_emission_arm(array['WORK_CHANGED'],'t','a','r'); rollback"

# timeouts hold after the call (set inside the function, not restored)
eq m_control_timeouts_outlive_the_call "$(psql "$PGURL" -X -q -At -c "begin; select async_event_emission_arm(array['WORK_CHANGED'],'t','a','r') is not null; select current_setting('idle_in_transaction_session_timeout')||current_setting('transaction_timeout'); rollback" | tail -1)" "1s5s"

# stop is a clean cut; stop refuses nothing without epochs; start clears the floor
r=$(Q -c "select async_event_emission_switch(array['WORK_CHANGED'], false, 't','a','stop')"); eq m_switch_stop_applied "$(echo "$r" | jq -r .outcome)" APPLIED
n0=$(Q -c "select count(*) from async_event"); Q -c "insert into work(doi) values ('after-stop')"
eq m_stop_emits_nothing_for_the_kind "$(Q -c "select count(*) from async_event")" "$n0"
r=$(Q -c "select async_event_emission_switch(array['WORK_CHANGED'], true, 't','a','start')")
eq m_start_clears_floor "$(Q -c "select emission_floor_xid is null from async_event_kind where event_kind='WORK_CHANGED'")" t
r=$(Q -c "select async_event_emission_arm(array['WORK_DELETED','NOPE'],'t','a','r')"); eq m_arm_unknown_kind_refused "$(echo "$r" | jq -r .code)" EMISSION_DISABLED

# gap record and re-emit
r=$(Q -c "select async_event_record_emission_gap(array['WORK_CHANGED'],'REPLICA_ROLE', now(),'t','a','replica write')")
eq m_gap_recorded "$(Q -c "select count(*) from async_emission_gap where covered_at is null")" 1
w=$(Q -c "select work_id from work limit 1")
r=$(Q -c "select async_event_reemit_work(array['$w'::uuid, public.uuid_generate_v4()])")
eq m_reemit_emits_one_marks_missing "$(echo "$r" | jq -c '[.emitted, (.missing|length)]')" "[1,1]"
eq m_reemit_payload_flag "$(Q -c "select count(*) from async_event where (payload->>'reemitted')='true'")" 1
Q -c "select async_event_emission_switch(array['WORK_CHANGED'], false, 't','a','stop')" >/dev/null
err m_reemit_refused_when_disabled "EMISSION_DISABLED" "select async_event_reemit_work(array['$w'::uuid])"
Q -c "select async_event_emission_switch(array['WORK_CHANGED'], true, 't','a','start')" >/dev/null

# CLOSE_EMISSION_GAP
gid=$(Q -c "select gap_id from async_emission_gap limit 1")
r=$(Q -c "select async_event_close_emission_gap('$gid','t','a','close')"); eq m_gap_close_refused_before_floor_settled "$(echo "$r" | jq -r .code)" EMISSION_FLOOR_NOT_SETTLED
Q -c "select async_event_emission_arm(array['WORK_CHANGED'],'t','a','arm')" >/dev/null
r=$(Q -c "select async_event_close_emission_gap('$gid','t','a','close')"); eq m_gap_close_draining_first "$(echo "$r" | jq -r .code)" EMISSION_GAP_DRAINING
r=$(Q -c "select async_event_close_emission_gap('$gid','t','a','close')"); eq m_gap_close_needs_assertion "$(echo "$r" | jq -r .code)" EMISSION_GAP_ASSERTION_REQUIRED
r=$(Q -c "select async_event_close_emission_gap('$gid','t','a','close', true)"); eq m_gap_close_applied "$(echo "$r" | jq -r .outcome)" APPLIED
eq m_gap_to_at_set_close_xid_kept "$(Q -c "select to_at is not null and close_xid is not null from async_emission_gap where gap_id='$gid'")" t
r=$(Q -c "select async_event_close_emission_gap('$gid','t','a','close', true)"); eq m_gap_close_twice_refused "$(echo "$r" | jq -r .code)" EMISSION_GAP_ALREADY_CLOSED
Q -c "select async_event_record_emission_gap(array['WORK_CHANGED'],'TRIGGER_DISABLED', now(),'t','a','trg off')" >/dev/null
gid2=$(Q -c "select gap_id from async_emission_gap where cause='TRIGGER_DISABLED'")
r=$(Q -c "select async_event_close_emission_gap('$gid2','t','a','close')"); eq m_gap_close_trigger_disabled_exact "$(echo "$r" | jq -r .outcome)" APPLIED
err m_gap_to_at_write_once "ASYNC_EMISSION_GAP_WRITE_ONCE" "update async_emission_gap set to_at = now() where gap_id='$gid'"

# replica-role reset leaves seeds; plain truncate of seeds re-seeds when no data
Q -c "begin; set local session_replication_role = replica; truncate async_event, async_event_inbox, async_event_kind, async_routing_state, async_route_command, async_emission_gap restart identity cascade; select async_routing_seed(); commit"
eq m_new_image_reset_passes_after_an_emitting_test "$(Q -c "select count(*) from async_event_kind")|$(Q -c "select routing_generation from async_routing_state")" "2|0"
eq m_previous_release_reset_passes_and_leaves_seeds "$(psql "$PGURL" -X -q -At -c "update async_event_kind set emission_enabled=false; truncate work, async_event_kind, async_routing_state, async_event_inbox, async_event, async_route_command, async_emission_gap cascade; select count(*) from async_event_kind" | tail -1)" 2

# down refuses while events exist, passes otherwise; round trip
Q -c "update async_event_kind set emission_enabled=true; insert into work(doi) values ('z')"
err m_down_refused_with_events "ASYNC_DOWN_REFUSED" "$(cat "$MIG/down.sql" | tr '\n' ' ')"
Q -c "update async_event_kind set emission_enabled=false"
psql "$PGURL" -X -q -At -c "set session_replication_role=replica; truncate async_event_inbox, async_event cascade" >/dev/null 2>&1
psql "$PGURL" -X -q -v ON_ERROR_STOP=1 -1 -f "$MIG/down.sql" >/dev/null 2>&1 && ok m_down_passes_without_events || bad m_down_passes_without_events "down failed"
Q -1 -f "$MIG/up.sql" >/dev/null && ok m_roundtrip_up_down_up || bad m_roundtrip "up failed"

[ $fail = 0 ] && echo "ALL R1 DB TESTS PASSED" || { echo "SOME R1 DB TESTS FAILED"; exit 1; }
