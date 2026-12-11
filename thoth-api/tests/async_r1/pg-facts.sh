#!/usr/bin/env bash
# THOTH-ASYNC-01-RELEASE-R R1: m_postgres_facts_confirmed (spec R0-MECH R6.1, section 14).
# Confirms, on a real server, the PostgreSQL facts that sections 5.2, 5.4 and 6.5 rest on.
# Usage: PGURL=postgres://user:pw@host:5432/db thoth-api/tests/async_r1/pg-facts.sh
# Exit 0 only when every fact holds. Any difference is a HOLD for the spec.
set -u
: "${PGURL:?set PGURL}"
P() { psql "$PGURL" -X -q -v ON_ERROR_STOP=1 -At "$@"; }
fail=0
ok()  { echo "PASS $1"; }
bad() { echo "FAIL $1 -- $2"; fail=1; }
S=factsr1
P -c "select 'server_version=' || current_setting('server_version') || ' deadlock_timeout=' || current_setting('deadlock_timeout') || ' wal_level=' || current_setting('wal_level')"
P -c "drop schema if exists $S cascade; create schema $S;" 

# F1: a delete of a parent with an ON DELETE CASCADE child whose trigger bumps the parent.
# F1a records the firing order (spec 5.3 says the cascade's child triggers fire BEFORE async_work_emit).
# F1b checks the consequence the spec relies on: exactly one event for the delete, none from the late bump.
P <<SQL
set search_path=$S;
create table log(n serial, who text);
create table work(id int primary key, v int default 0);
create table title(id int primary key, w int references work on delete cascade);
create function lg() returns trigger language plpgsql as \$\$ begin insert into log(who) values (tg_op||' '||tg_table_name||':'||tg_name); return null; end \$\$;
create function bump() returns trigger language plpgsql as \$\$ begin insert into log(who) values ('child '||tg_name); update work set v=v+1 where id=old.w; return null; end \$\$;
create trigger work_bump_child after delete on title for each row execute function bump();
create trigger async_work_emit after insert or update or delete on work for each row execute function lg();
insert into work values (1); insert into title values (1,1);
truncate log;
delete from work where id=1;
SQL
order=$(P -c "select string_agg(who, ' | ' order by n) from $S.log")
if [ "$order" = "DELETE work:async_work_emit | child work_bump_child" ]; then ok "F1a observed order (CTO-accepted wording fix to 5.3): the work emit trigger fires first, the cascade children bump afterwards and match no row"; else echo "DIFF F1a unexpected order: $order"; fail=1; fi
ev=$(P -c "select count(*) from $S.log where who like '%async_work_emit'")
[ "$ev" = 1 ] && ok "F1b exactly one emit-trigger firing for the delete, none from the late bump" || bad F1b "emit firings=$ev ($order)"

# F2: each plpgsql statement takes a fresh snapshot under READ COMMITTED.
P <<SQL
set search_path=$S;
create table flag(k int primary key, v boolean); insert into flag values (1,true);
create function two_reads() returns text language plpgsql volatile as \$\$
declare a boolean; b boolean;
begin select v into a from flag where k=1; perform pg_sleep(1.5); select v into b from flag where k=1; return a::text||','||b::text; end \$\$;
SQL
( sleep 0.5; P -c "update $S.flag set v=false where k=1" ) &
r=$(P -c "set search_path=$S; select two_reads()" | tail -1); wait
[ "$r" = "true,false" ] && ok "F2 second statement in a volatile function sees a commit made during the call" || bad F2 "got $r"

# F3: ON CONFLICT DO NOTHING waits for the uncommitted inserter, then skips.
P -c "create table $S.u(k int primary key)"
( P -c "begin; insert into $S.u values (1); select pg_sleep(2); commit" >/dev/null ) &
sleep 0.5
t0=$(date +%s.%N); n=$(P -c "insert into $S.u values (1) on conflict do nothing returning k" | wc -l); t1=$(date +%s.%N); wait
el=$(echo "$t1 - $t0" | bc)
{ [ "$n" = 0 ] && [ "$(echo "$el > 1.0" | bc)" = 1 ]; } && ok "F3 ON CONFLICT waited ${el}s and inserted nothing" || bad F3 "rows=$n waited=$el"

# F4: SET LOCAL transaction_timeout in a transaction under way ends the session; does not outlive it.
base=$(P -c "show transaction_timeout")
[ "$base" = 0 ] && ok "F4a transaction_timeout default is 0" || bad F4a "got $base"
t0=$(date +%s.%N)
out=$( { printf "begin;\nselect 1;\nset local transaction_timeout='1s';\nselect pg_sleep(0.1);\n"; sleep 3; printf "select 2;\n"; } | psql "$PGURL" -X -q -At 2>&1 )
t1=$(date +%s.%N)
echo "$out" | grep -qi 'transaction timeout\|terminating connection' && ok "F4b SET LOCAL transaction_timeout ended an idle-in-transaction session ($(echo "$t1 - $t0" | bc)s total, client kept sending for 3s)" || bad F4b "no termination seen: $out"
after=$(P -c "begin; set local transaction_timeout='1s'; commit; show transaction_timeout")
[ "$after" = 0 ] && ok "F4c value reverts after the transaction" || bad F4c "got $after"
# window: ends between 1s and ~1.5s after SET LOCAL
t0=$(date +%s.%N)
psql "$PGURL" -X -q -At <<'SQL' >/dev/null 2>&1
begin; set local transaction_timeout='1s'; select pg_sleep(5);
SQL
t1=$(date +%s.%N); el=$(echo "$t1 - $t0" | bc)
{ [ "$(echo "$el >= 0.9" | bc)" = 1 ] && [ "$(echo "$el < 2.5" | bc)" = 1 ]; } && ok "F4d running statement cut at ${el}s" || bad F4d "elapsed $el"

# F5: SET LOCAL tcp_user_timeout is accepted mid-transaction, readable, reverts. (Socket-level cut needs a packet filter: not exercised here.)
v=$(P -c "begin; select 1; set local tcp_user_timeout='1s'; show tcp_user_timeout" | tail -1)
a=$(P -c "begin; set local tcp_user_timeout='1s'; commit; show tcp_user_timeout")
{ { [ "$v" = 1s ] || [ "$v" = 1000 ]; } && [ "$a" = 0 ]; } && ok "F5 SET LOCAL tcp_user_timeout accepted in-transaction, reverts at commit" || bad F5 "in=$v after=$a"

# F6: idle_in_transaction_session_timeout via SET LOCAL ends the session.
t0=$(date +%s.%N)
out=$( { printf "begin;\nset local idle_in_transaction_session_timeout='500ms';\nselect 1;\n"; sleep 2; printf "select 2;\n"; } | psql "$PGURL" -X -q -At 2>&1 )
echo "$out" | grep -qi 'idle-in-transaction\|terminating connection' && ok "F6 SET LOCAL idle_in_transaction_session_timeout ended the session" || bad F6 "$out"

P -c "drop schema $S cascade" >/dev/null
[ $fail = 0 ] && echo "ALL FACTS CONFIRMED" || { echo "HOLD: at least one fact differs"; exit 1; }
