-- THOTH-ASYNC-01 Release R, slice R1 (events and emission), spec thoth#1141 R0-MECH R6.1 sections 4 and 5.
-- Renamed at R5 to sort after develop's last migration.
SET LOCAL lock_timeout = '5s';

CREATE TYPE async_pair_classification AS ENUM ('ELIGIBLE','MISMATCH','OUTSIDE');
CREATE TYPE async_disposition_kind AS ENUM ('MATERIALIZED','NON_MATERIALIZED');
CREATE TYPE async_disposition_basis AS ENUM ('ORDINARY','ENROLLMENT_OUTSIDE','ENROLLMENT_MISMATCH','STAFF_TERMINAL');
CREATE TYPE async_anomaly_state AS ENUM ('OPEN','ENROLLED','RECONCILED_DIVERGED');
CREATE TYPE async_detector_run_kind AS ENUM ('ASYNC','CONTROL');
CREATE TYPE async_route_command_kind AS ENUM ('REGISTER_ROUTE','CREATE_REVISION','OPEN_EPOCH','CLOSE_EPOCH',
  'TRANSITION_EPOCH','WITHDRAW_REVISION','RETIRE_ROUTE','ENROLL','DIVERGE','TERMINAL_DISPOSITION',
  'SWITCH_EMISSION','ARM_EMISSION','SET_EMISSION_VERSIONS','RECORD_EMISSION_GAP','CLOSE_EMISSION_GAP',
  'COVER_EMISSION_GAP','REEMIT_WORK_EVENTS','CLOSE_COALESCING');
CREATE TYPE async_route_consequence AS ENUM ('EFFECT_PROVEN','SUPERSEDED','LAWFUL_FAILURE','ACCEPTED_DIVERGENCE','PENDING_REPLACEMENT');

-- 4.2 ---------------------------------------------------------------------
CREATE TABLE async_event_kind (
    event_kind text PRIMARY KEY CHECK (event_kind ~ '^[A-Z][A-Z0-9_]{2,63}$'),
    emission_versions smallint[] NOT NULL CHECK (cardinality(emission_versions) >= 1),
    versions_locked boolean NOT NULL,
    emission_enabled boolean NOT NULL DEFAULT false,
    emission_floor_xid xid8,
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp()
);

CREATE TABLE async_routing_state (
    singleton boolean PRIMARY KEY CHECK (singleton),
    routing_generation bigint NOT NULL DEFAULT 0
);

-- The seed function inserts only the rows that are missing, so the migration, the AFTER TRUNCATE
-- triggers and the test reset all call the one definition of the seeds.
CREATE FUNCTION async_routing_seed() RETURNS void LANGUAGE sql VOLATILE AS $$
    INSERT INTO async_event_kind (event_kind, emission_versions, versions_locked)
    VALUES ('WORK_CHANGED', '{1}', true), ('WORK_DELETED', '{1}', true)
    ON CONFLICT DO NOTHING;
    INSERT INTO async_routing_state (singleton, routing_generation) VALUES (true, 0)
    ON CONFLICT DO NOTHING;
$$;

-- 4.3 ---------------------------------------------------------------------
CREATE TABLE async_event (
    event_id uuid PRIMARY KEY DEFAULT public.uuid_generate_v4(),
    event_kind text NOT NULL,
    payload_version smallint NOT NULL CHECK (payload_version >= 1),
    payload jsonb NOT NULL CHECK (jsonb_typeof(payload) = 'object' AND octet_length(payload::text) <= 1024),
    routing_generation bigint NOT NULL,
    emitted_xact xid8 NOT NULL,
    created_at timestamptz NOT NULL
);
CREATE INDEX async_event_kind_generation_idx ON async_event (event_kind, routing_generation, event_id);

CREATE TABLE async_event_inbox (
    event_id uuid PRIMARY KEY REFERENCES async_event (event_id),
    event_kind text NOT NULL,
    routing_generation bigint NOT NULL,
    created_at timestamptz NOT NULL
);
CREATE INDEX async_event_inbox_kind_generation_idx ON async_event_inbox (event_kind, routing_generation, event_id);

-- 4.7 command and gap tables (route and revision references get their foreign keys in R2) -----
CREATE TABLE async_route_command (
    command_id uuid PRIMARY KEY DEFAULT public.uuid_generate_v4(),
    request_id uuid NOT NULL UNIQUE,
    command_kind async_route_command_kind NOT NULL,
    route_key text,
    event_id uuid,
    revision_id uuid,
    actor text NOT NULL,
    authority text NOT NULL,
    reason text NOT NULL CHECK (btrim(reason) <> '' AND char_length(reason) <= 2000),
    input jsonb NOT NULL DEFAULT '{}'::jsonb,
    input_digest text NOT NULL,
    outcome text CHECK (outcome IN ('APPLIED','REFUSED')),
    outcome_code text,
    retryable boolean,
    result jsonb,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    decided_at timestamptz,
    CHECK ((outcome IS NULL) = (decided_at IS NULL))
);

CREATE TABLE async_emission_gap (
    gap_id uuid PRIMARY KEY DEFAULT public.uuid_generate_v4(),
    event_kind text NOT NULL REFERENCES async_event_kind (event_kind),
    cause text NOT NULL CHECK (cause IN ('SWITCH_STOP','TRIGGER_DISABLED','REPLICA_ROLE','TRUNCATE','RESTORE','OTHER')),
    from_at timestamptz NOT NULL,
    close_xid xid8,
    to_at timestamptz,
    authority text NOT NULL,
    reason text NOT NULL,
    command_id uuid REFERENCES async_route_command (command_id),
    covered_at timestamptz,
    cover_scope text CHECK (cover_scope IN ('REEMIT_ALL','REEMIT_SET','EXTERNAL_ONLY')),
    cover_external_ref text,
    cover_routes jsonb,
    cover_command uuid REFERENCES async_route_command (command_id),
    CHECK ((covered_at IS NULL) = (cover_scope IS NULL))
);

-- Guards -------------------------------------------------------------------
CREATE FUNCTION async_require_read_committed() RETURNS void LANGUAGE plpgsql VOLATILE AS $$
BEGIN
    IF current_setting('transaction_isolation') <> 'read committed' THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_ISOLATION: this transaction must run READ COMMITTED' USING ERRCODE = '25000';
    END IF;
END $$;

CREATE FUNCTION async_truncate_guard() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
DECLARE protected boolean;
BEGIN
    PERFORM async_require_read_committed();
    SELECT EXISTS (SELECT 1 FROM async_event) INTO protected;
    IF NOT protected AND to_regclass('public.async_route') IS NOT NULL THEN
        EXECUTE 'SELECT EXISTS (SELECT 1 FROM async_route)' INTO protected;
    END IF;
    IF protected THEN
        RAISE EXCEPTION 'ASYNC_TRUNCATE_REFUSED: % holds data that routing depends on', TG_TABLE_NAME USING ERRCODE = '55000';
    END IF;
    RETURN NULL;
END $$;

CREATE FUNCTION async_seed_after_truncate() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
BEGIN PERFORM async_routing_seed(); RETURN NULL; END $$;

CREATE TRIGGER async_event_truncate_guard BEFORE TRUNCATE ON async_event
    FOR EACH STATEMENT EXECUTE FUNCTION async_truncate_guard();
CREATE TRIGGER async_event_inbox_truncate_guard BEFORE TRUNCATE ON async_event_inbox
    FOR EACH STATEMENT EXECUTE FUNCTION async_truncate_guard();
CREATE TRIGGER async_route_command_truncate_guard BEFORE TRUNCATE ON async_route_command
    FOR EACH STATEMENT EXECUTE FUNCTION async_truncate_guard();
CREATE TRIGGER async_emission_gap_truncate_guard BEFORE TRUNCATE ON async_emission_gap
    FOR EACH STATEMENT EXECUTE FUNCTION async_truncate_guard();
CREATE TRIGGER async_event_kind_truncate_guard BEFORE TRUNCATE ON async_event_kind
    FOR EACH STATEMENT EXECUTE FUNCTION async_truncate_guard();
CREATE TRIGGER async_routing_state_truncate_guard BEFORE TRUNCATE ON async_routing_state
    FOR EACH STATEMENT EXECUTE FUNCTION async_truncate_guard();
CREATE TRIGGER async_event_kind_seed AFTER TRUNCATE ON async_event_kind
    FOR EACH STATEMENT EXECUTE FUNCTION async_seed_after_truncate();
CREATE TRIGGER async_routing_state_seed AFTER TRUNCATE ON async_routing_state
    FOR EACH STATEMENT EXECUTE FUNCTION async_seed_after_truncate();

SELECT async_routing_seed();

-- Kind and routing-state row rules (inserts of seed rows are admitted) -------
CREATE FUNCTION async_event_kind_row_guard() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'ASYNC_EVENT_KIND_DELETE_REFUSED' USING ERRCODE = '55000';
    END IF;
    IF NEW.emission_versions IS DISTINCT FROM OLD.emission_versions
       AND current_setting('thoth.async_emission_versions_fn', true) IS DISTINCT FROM 'on' THEN
        RAISE EXCEPTION 'ASYNC_EMISSION_VERSIONS_FUNCTION_ONLY' USING ERRCODE = '55000';
    END IF;
    IF NEW.event_kind <> OLD.event_kind OR NEW.versions_locked IS DISTINCT FROM OLD.versions_locked THEN
        RAISE EXCEPTION 'ASYNC_EVENT_KIND_IMMUTABLE' USING ERRCODE = '55000';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER async_event_kind_row_guard BEFORE UPDATE OR DELETE ON async_event_kind
    FOR EACH ROW EXECUTE FUNCTION async_event_kind_row_guard();

CREATE FUNCTION async_routing_state_row_guard() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'ASYNC_ROUTING_STATE_DELETE_REFUSED' USING ERRCODE = '55000';
    END IF;
    IF NEW.routing_generation < OLD.routing_generation
       OR current_setting('thoth.async_generation_control', true) IS DISTINCT FROM 'on' THEN
        RAISE EXCEPTION 'ASYNC_ROUTING_GENERATION_CONTROL_ONLY' USING ERRCODE = '55000';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER async_routing_state_row_guard BEFORE UPDATE OR DELETE ON async_routing_state
    FOR EACH ROW EXECUTE FUNCTION async_routing_state_row_guard();

-- Events: immutable, inbox delete only by the detector statement ---------------
CREATE FUNCTION async_event_immutable() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
BEGIN RAISE EXCEPTION 'ASYNC_EVENT_IMMUTABLE' USING ERRCODE = '55000'; END $$;
CREATE TRIGGER async_event_immutable BEFORE UPDATE OR DELETE ON async_event
    FOR EACH ROW EXECUTE FUNCTION async_event_immutable();

CREATE FUNCTION async_event_inbox_delete_guard() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
BEGIN
    IF current_setting('thoth.async_inbox_delete', true) IS DISTINCT FROM 'on' THEN
        RAISE EXCEPTION 'ASYNC_INBOX_DELETE_REFUSED' USING ERRCODE = '55000';
    END IF;
    RETURN OLD;
END $$;
CREATE TRIGGER async_event_inbox_delete_guard BEFORE DELETE ON async_event_inbox
    FOR EACH ROW EXECUTE FUNCTION async_event_inbox_delete_guard();
CREATE FUNCTION async_event_inbox_update_guard() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
BEGIN RAISE EXCEPTION 'ASYNC_INBOX_UPDATE_REFUSED' USING ERRCODE = '55000'; END $$;
CREATE TRIGGER async_event_inbox_update_guard BEFORE UPDATE ON async_event_inbox
    FOR EACH ROW EXECUTE FUNCTION async_event_inbox_update_guard();

-- Command rows: append-only apart from the single write of the outcome group --------
CREATE FUNCTION async_route_command_guard() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'ASYNC_COMMAND_DELETE_REFUSED' USING ERRCODE = '55000';
    END IF;
    IF OLD.outcome IS NOT NULL
       OR (to_jsonb(NEW) - 'outcome' - 'outcome_code' - 'retryable' - 'result' - 'decided_at')
          IS DISTINCT FROM
          (to_jsonb(OLD) - 'outcome' - 'outcome_code' - 'retryable' - 'result' - 'decided_at') THEN
        RAISE EXCEPTION 'ASYNC_COMMAND_APPEND_ONLY' USING ERRCODE = '55000';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER async_route_command_guard BEFORE UPDATE OR DELETE ON async_route_command
    FOR EACH ROW EXECUTE FUNCTION async_route_command_guard();

-- 5.2 event triggers -----------------------------------------------------------------
CREATE FUNCTION async_event_before_insert() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
DECLARE enabled boolean; gen bigint;
BEGIN
    PERFORM async_require_read_committed();
    PERFORM pg_advisory_xact_lock_shared(1095981393, hashtext(NEW.event_kind));
    SELECT k.emission_enabled INTO enabled FROM async_event_kind k WHERE k.event_kind = NEW.event_kind;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'ASYNC_EVENT_KIND_UNKNOWN: %', NEW.event_kind USING ERRCODE = '23503';
    END IF;
    SELECT s.routing_generation INTO gen FROM async_routing_state s WHERE s.singleton;
    IF NOT enabled THEN
        RETURN NULL;
    END IF;
    NEW.routing_generation := gen;
    NEW.emitted_xact := pg_current_xact_id();
    NEW.created_at := clock_timestamp();
    RETURN NEW;
END $$;
CREATE TRIGGER async_event_before_insert BEFORE INSERT ON async_event
    FOR EACH ROW EXECUTE FUNCTION async_event_before_insert();

CREATE FUNCTION async_event_after_insert() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
BEGIN
    INSERT INTO async_event_inbox (event_id, event_kind, routing_generation, created_at)
    VALUES (NEW.event_id, NEW.event_kind, NEW.routing_generation, NEW.created_at);
    RETURN NULL;
END $$;
CREATE TRIGGER async_event_after_insert AFTER INSERT ON async_event
    FOR EACH ROW EXECUTE FUNCTION async_event_after_insert();

-- Emitter-installed check (5.4) ---------------------------------------------------------
CREATE FUNCTION async_event_emitter_installed(kind text) RETURNS boolean LANGUAGE plpgsql VOLATILE AS $$
DECLARE event_half boolean; work_half boolean;
BEGIN
    SELECT count(*) = 7 INTO event_half FROM pg_trigger
     WHERE NOT tgisinternal AND tgenabled = 'O' AND (
        (tgrelid = 'async_event'::regclass AND tgname IN
            ('async_event_before_insert','async_event_after_insert','async_event_immutable','async_event_truncate_guard'))
     OR (tgrelid = 'async_event_inbox'::regclass AND tgname IN
            ('async_event_inbox_delete_guard','async_event_inbox_update_guard','async_event_inbox_truncate_guard')));
    IF kind NOT IN ('WORK_CHANGED','WORK_DELETED') THEN
        RETURN event_half;
    END IF;
    SELECT count(*) = 2 INTO work_half FROM pg_trigger
     WHERE NOT tgisinternal AND tgenabled = 'O' AND tgrelid = 'work'::regclass
       AND tgname IN ('async_work_emit','async_work_truncate_guard');
    RETURN event_half AND work_half;
END $$;

-- 5.2 work trigger ------------------------------------------------------------------------
CREATE FUNCTION async_work_emit() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
DECLARE kind text; enabled boolean; pl jsonb;
BEGIN
    PERFORM async_require_read_committed();
    kind := CASE WHEN TG_OP = 'DELETE' THEN 'WORK_DELETED' ELSE 'WORK_CHANGED' END;
    SELECT k.emission_enabled INTO enabled FROM async_event_kind k WHERE k.event_kind = kind;
    IF NOT FOUND OR NOT enabled THEN
        RETURN NULL;
    END IF;
    IF TG_OP = 'DELETE' THEN
        pl := jsonb_build_object('work_id', OLD.work_id, 'imprint_id', OLD.imprint_id,
                                 'doi', OLD.doi, 'work_type', OLD.work_type);
    ELSE
        pl := jsonb_build_object('work_id', NEW.work_id, 'imprint_id', NEW.imprint_id);
        IF TG_OP = 'UPDATE' THEN
            IF NEW.imprint_id IS DISTINCT FROM OLD.imprint_id THEN
                pl := pl || jsonb_build_object('previous_imprint_id', OLD.imprint_id);
            END IF;
            IF NEW.doi IS DISTINCT FROM OLD.doi THEN
                pl := pl || jsonb_build_object('previous_doi', OLD.doi);
            END IF;
        END IF;
    END IF;
    INSERT INTO async_event (event_kind, payload_version, payload) VALUES (kind, 1, pl);
    RETURN NULL;
END $$;

CREATE FUNCTION async_work_truncate_guard() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
DECLARE xid xid8; any_enabled boolean;
BEGIN
    PERFORM async_require_read_committed();
    -- a statement of its own, so the transaction id is assigned before the flags are read
    SELECT pg_current_xact_id() INTO xid;
    SELECT bool_or(emission_enabled) INTO any_enabled FROM async_event_kind
     WHERE event_kind IN ('WORK_CHANGED','WORK_DELETED');
    IF COALESCE(any_enabled, false) THEN
        RAISE EXCEPTION 'ASYNC_TRUNCATE_WORK_REFUSED: emission is enabled' USING ERRCODE = '55000';
    END IF;
    RETURN NULL;
END $$;

-- 5.4 control functions ----------------------------------------------------------------
-- Hook replaced by R2: true when an open epoch of any route consumes the kind. R1 has no routes.
CREATE FUNCTION async_open_epoch_consumes(kind text) RETURNS boolean LANGUAGE sql STABLE AS $$ SELECT false $$;

-- The first-lock rule (6.2): the keys must be the first locks of the transaction.
CREATE FUNCTION async_require_first_lock() RETURNS void LANGUAGE plpgsql VOLATILE AS $$
DECLARE other integer;
BEGIN
    PERFORM async_require_read_committed();
    IF pg_current_xact_id_if_assigned() IS NOT NULL THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_FIRST_WRITER: a transaction id is already assigned' USING ERRCODE = '25000';
    END IF;
    SELECT count(*) INTO other FROM pg_locks l
     WHERE l.pid = pg_backend_pid() AND l.granted AND l.locktype <> 'virtualxid'
       AND NOT (l.locktype = 'relation' AND l.mode = 'AccessShareLock'
                AND l.relation IN (SELECT c.oid FROM pg_catalog.pg_class c WHERE c.relnamespace = 'pg_catalog'::regnamespace));
    IF other > 0 THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_FIRST_WRITER: this backend already holds locks' USING ERRCODE = '25000';
    END IF;
END $$;

CREATE FUNCTION async_control_timeouts() RETURNS void LANGUAGE plpgsql VOLATILE AS $$
DECLARE has_tx boolean; has_tcp boolean;
BEGIN
    -- transaction_timeout exists from PostgreSQL 17 (production runs 17); the guard lets the schema load
    -- on an older development server and is never taken in production.
    SELECT bool_or(name = 'transaction_timeout'), bool_or(name = 'tcp_user_timeout') INTO has_tx, has_tcp FROM pg_settings;
    -- 6.5: a member reads transaction_timeout before its own SET LOCAL and refuses a non-zero value.
    IF COALESCE(has_tx, false) AND current_setting('transaction_timeout') NOT IN ('0', '0ms', '0s') THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_TIMEOUT_PRESET: transaction_timeout is already set' USING ERRCODE = '25000';
    END IF;
    PERFORM set_config('lock_timeout', '2s', true);
    PERFORM set_config('statement_timeout', '1s', true);
    PERFORM set_config('idle_in_transaction_session_timeout', '1s', true);
    IF COALESCE(has_tx, false) THEN PERFORM set_config('transaction_timeout', '5s', true); END IF;
    IF COALESCE(has_tcp, false) THEN PERFORM set_config('tcp_user_timeout', '1s', true); END IF;
END $$;

-- Takes the exclusive keys of the kinds in ascending order: the first waits, the rest are tried.
CREATE FUNCTION async_take_kind_keys(kinds text[]) RETURNS void LANGUAGE plpgsql VOLATILE AS $$
DECLARE k text; first boolean := true;
BEGIN
    FOR k IN SELECT DISTINCT x FROM unnest(kinds) x ORDER BY x LOOP
        IF first THEN
            PERFORM pg_advisory_xact_lock(1095981393, hashtext(k));
            first := false;
        ELSIF NOT pg_try_advisory_xact_lock(1095981393, hashtext(k)) THEN
            RAISE EXCEPTION 'ASYNC_ROUTE_KEY_BUSY' USING ERRCODE = '55P03';
        END IF;
    END LOOP;
END $$;

-- Locks (tried) or creates the member's command row. Returns the command id, or NULL with a stored
-- outcome in `stored` / NULL with in_progress = true.
CREATE FUNCTION async_command_begin(p_kind async_route_command_kind, p_command_id uuid, p_actor text,
                                    p_authority text, p_reason text, p_input jsonb,
                                    OUT cmd uuid, OUT stored jsonb, OUT in_progress boolean)
LANGUAGE plpgsql VOLATILE AS $$
DECLARE r async_route_command%ROWTYPE;
BEGIN
    in_progress := false;
    IF p_command_id IS NULL THEN
        INSERT INTO async_route_command (request_id, command_kind, actor, authority, reason, input, input_digest)
        VALUES (public.uuid_generate_v4(), p_kind, p_actor, p_authority, p_reason, p_input, md5(p_input::text))
        RETURNING command_id INTO cmd;
        RETURN;
    END IF;
    SELECT * INTO r FROM async_route_command c WHERE c.command_id = p_command_id FOR UPDATE SKIP LOCKED;
    IF NOT FOUND THEN
        in_progress := true;
        RETURN;
    END IF;
    IF r.command_kind <> p_kind THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_REQUEST_CONFLICT: the command row is of kind %', r.command_kind USING ERRCODE = '22023';
    END IF;
    IF r.outcome IS NOT NULL THEN
        stored := jsonb_build_object('outcome', r.outcome, 'code', r.outcome_code, 'retryable', r.retryable,
                                     'result', r.result);
        RETURN;
    END IF;
    cmd := r.command_id;
END $$;

CREATE FUNCTION async_command_finish(p_cmd uuid, p_outcome text, p_code text, p_retryable boolean, p_result jsonb)
RETURNS jsonb LANGUAGE plpgsql VOLATILE AS $$
BEGIN
    UPDATE async_route_command SET outcome = p_outcome, outcome_code = p_code, retryable = p_retryable,
           result = COALESCE(p_result, '{}'::jsonb), decided_at = clock_timestamp()
     WHERE command_id = p_cmd;
    RETURN jsonb_build_object('outcome', p_outcome, 'code', p_code, 'retryable', p_retryable,
                              'result', COALESCE(p_result, '{}'::jsonb));
END $$;

CREATE FUNCTION async_event_emission_switch(kinds text[], enabled boolean, actor text, authority text, reason text,
                                            gap_authority text DEFAULT NULL, command_id uuid DEFAULT NULL)
RETURNS jsonb LANGUAGE plpgsql VOLATILE AS $$
DECLARE b record; k text; known integer;
BEGIN
    PERFORM async_require_first_lock();
    PERFORM async_control_timeouts();
    PERFORM async_take_kind_keys(kinds);
    SELECT * INTO b FROM async_command_begin('SWITCH_EMISSION', command_id, actor, authority, reason,
        jsonb_build_object('kinds', to_jsonb(kinds), 'enabled', enabled, 'gap_authority', gap_authority));
    IF b.stored IS NOT NULL THEN RETURN b.stored; END IF;
    IF b.in_progress THEN
        RETURN jsonb_build_object('outcome','REFUSED','code','ASYNC_ROUTE_REQUEST_IN_PROGRESS','retryable',true);
    END IF;
    SELECT count(*) INTO known FROM async_event_kind WHERE event_kind = ANY (kinds);
    IF known <> (SELECT count(DISTINCT x) FROM unnest(kinds) x) THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_KIND_UNKNOWN', false, NULL);
    END IF;
    IF NOT enabled THEN
        FOREACH k IN ARRAY (SELECT array_agg(DISTINCT x ORDER BY x) FROM unnest(kinds) x) LOOP
            IF async_open_epoch_consumes(k) THEN
                IF gap_authority IS NULL THEN
                    RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_EPOCH_OPEN', false, NULL);
                END IF;
                INSERT INTO async_emission_gap (event_kind, cause, from_at, authority, reason, command_id)
                VALUES (k, 'SWITCH_STOP', clock_timestamp(), gap_authority, reason, b.cmd);
            END IF;
        END LOOP;
    END IF;
    UPDATE async_event_kind SET emission_enabled = enabled, updated_at = clock_timestamp(),
           emission_floor_xid = CASE WHEN emission_enabled IS DISTINCT FROM enabled THEN NULL ELSE emission_floor_xid END
     WHERE event_kind = ANY (kinds);
    RETURN async_command_finish(b.cmd, 'APPLIED', 'OK', false, jsonb_build_object('kinds', to_jsonb(kinds), 'enabled', enabled));
END $$;

CREATE FUNCTION async_event_emission_arm(kinds text[], actor text, authority text, reason text,
                                         command_id uuid DEFAULT NULL)
RETURNS jsonb LANGUAGE plpgsql VOLATILE AS $$
DECLARE b record; not_enabled integer;
BEGIN
    PERFORM async_require_first_lock();
    PERFORM async_control_timeouts();
    PERFORM async_take_kind_keys(kinds);
    SELECT * INTO b FROM async_command_begin('ARM_EMISSION', command_id, actor, authority, reason,
        jsonb_build_object('kinds', to_jsonb(kinds)));
    IF b.stored IS NOT NULL THEN RETURN b.stored; END IF;
    IF b.in_progress THEN
        RETURN jsonb_build_object('outcome','REFUSED','code','ASYNC_ROUTE_REQUEST_IN_PROGRESS','retryable',true);
    END IF;
    SELECT count(*) INTO not_enabled FROM async_event_kind WHERE event_kind = ANY (kinds) AND NOT emission_enabled;
    IF not_enabled > 0 OR (SELECT count(*) FROM async_event_kind WHERE event_kind = ANY (kinds))
                         <> (SELECT count(DISTINCT x) FROM unnest(kinds) x) THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_DISABLED', false, NULL);
    END IF;
    UPDATE async_event_kind SET emission_floor_xid = pg_current_xact_id(), updated_at = clock_timestamp()
     WHERE event_kind = ANY (kinds) AND emission_floor_xid IS NULL;
    RETURN async_command_finish(b.cmd, 'APPLIED', 'OK', false, jsonb_build_object('kinds', to_jsonb(kinds)));
END $$;

CREATE FUNCTION async_event_set_emission_versions(kind text, versions smallint[], actor text, authority text,
                                                  reason text, command_id uuid DEFAULT NULL)
RETURNS jsonb LANGUAGE plpgsql VOLATILE AS $$
DECLARE b record; locked boolean; sorted smallint[];
BEGIN
    PERFORM async_require_first_lock();
    PERFORM async_control_timeouts();
    PERFORM async_take_kind_keys(ARRAY[kind]);
    SELECT * INTO b FROM async_command_begin('SET_EMISSION_VERSIONS', command_id, actor, authority, reason,
        jsonb_build_object('kind', kind, 'versions', to_jsonb(versions)));
    IF b.stored IS NOT NULL THEN RETURN b.stored; END IF;
    IF b.in_progress THEN
        RETURN jsonb_build_object('outcome','REFUSED','code','ASYNC_ROUTE_REQUEST_IN_PROGRESS','retryable',true);
    END IF;
    SELECT versions_locked INTO locked FROM async_event_kind WHERE event_kind = kind;
    IF NOT FOUND THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_KIND_UNKNOWN', false, NULL);
    END IF;
    IF locked THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_VERSIONS_LOCKED', false, NULL);
    END IF;
    SELECT array_agg(DISTINCT x ORDER BY x) INTO sorted FROM unnest(versions) x;
    IF sorted IS NULL OR sorted[1] < 1 THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_VERSIONS_INVALID', false, NULL);
    END IF;
    -- Open-epoch and materializer coverage checks (EMISSION_VERSION_UNCOVERED) arrive with routes in R2.
    PERFORM set_config('thoth.async_emission_versions_fn', 'on', true);
    UPDATE async_event_kind SET emission_versions = sorted, updated_at = clock_timestamp() WHERE event_kind = kind;
    PERFORM set_config('thoth.async_emission_versions_fn', 'off', true);
    RETURN async_command_finish(b.cmd, 'APPLIED', 'OK', false, jsonb_build_object('kind', kind, 'versions', to_jsonb(sorted)));
END $$;

-- Gaps: record (staff) and close. Cover arrives with R3, when routes can be covered.
CREATE FUNCTION async_event_record_emission_gap(kinds text[], cause text, from_at timestamptz, actor text,
                                                authority text, reason text, command_id uuid DEFAULT NULL)
RETURNS jsonb LANGUAGE plpgsql VOLATILE AS $$
DECLARE b record; k text;
BEGIN
    PERFORM async_require_read_committed();
    SELECT * INTO b FROM async_command_begin('RECORD_EMISSION_GAP', command_id, actor, authority, reason,
        jsonb_build_object('kinds', to_jsonb(kinds), 'cause', cause, 'from_at', from_at));
    IF b.stored IS NOT NULL THEN RETURN b.stored; END IF;
    IF b.in_progress THEN
        RETURN jsonb_build_object('outcome','REFUSED','code','ASYNC_ROUTE_REQUEST_IN_PROGRESS','retryable',true);
    END IF;
    IF cause NOT IN ('SWITCH_STOP','TRIGGER_DISABLED','REPLICA_ROLE','TRUNCATE','RESTORE','OTHER')
       OR (SELECT count(*) FROM async_event_kind WHERE event_kind = ANY (kinds)) <> (SELECT count(DISTINCT x) FROM unnest(kinds) x) THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_GAP_INVALID', false, NULL);
    END IF;
    FOR k IN SELECT DISTINCT x FROM unnest(kinds) x ORDER BY x LOOP
        INSERT INTO async_emission_gap (event_kind, cause, from_at, authority, reason, command_id)
        VALUES (k, cause, from_at, authority, reason, b.cmd);
    END LOOP;
    RETURN async_command_finish(b.cmd, 'APPLIED', 'OK', false, jsonb_build_object('kinds', to_jsonb(kinds)));
END $$;

-- Re-emission for gap coverage: an ordinary emitting transaction, not a member (5.4).
CREATE FUNCTION async_event_reemit_work(work_ids uuid[]) RETURNS jsonb LANGUAGE plpgsql VOLATILE AS $$
DECLARE read_n integer; inserted_n integer; missing uuid[];
BEGIN
    PERFORM async_require_read_committed();
    IF cardinality(work_ids) > 1000 THEN
        RAISE EXCEPTION 'EMISSION_REEMIT_TOO_MANY: at most 1000 ids per call' USING ERRCODE = '54000';
    END IF;
    WITH wanted AS (
        SELECT w.work_id, w.imprint_id FROM work w WHERE w.work_id = ANY (work_ids)
    ), ins AS (
        INSERT INTO async_event (event_kind, payload_version, payload)
        SELECT 'WORK_CHANGED', 1, jsonb_build_object('work_id', work_id, 'imprint_id', imprint_id, 'reemitted', true)
          FROM wanted
        RETURNING 1
    )
    SELECT (SELECT count(*) FROM wanted), (SELECT count(*) FROM ins) INTO read_n, inserted_n;
    IF inserted_n < read_n THEN
        RAISE EXCEPTION 'EMISSION_DISABLED: % of % works were not emitted', read_n - inserted_n, read_n USING ERRCODE = '55000';
    END IF;
    SELECT COALESCE(array_agg(i), '{}') INTO missing
      FROM unnest(work_ids) i WHERE NOT EXISTS (SELECT 1 FROM work w WHERE w.work_id = i);
    RETURN jsonb_build_object('emitted', inserted_n, 'missing', to_jsonb(missing));
END $$;

-- Gap rows: the close and coverage groups are write-once; nothing else changes (5.4).
CREATE FUNCTION async_emission_gap_guard() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'ASYNC_EMISSION_GAP_DELETE_REFUSED' USING ERRCODE = '55000';
    END IF;
    IF (to_jsonb(NEW) - 'close_xid' - 'to_at' - 'covered_at' - 'cover_scope' - 'cover_external_ref' - 'cover_routes' - 'cover_command')
       IS DISTINCT FROM
       (to_jsonb(OLD) - 'close_xid' - 'to_at' - 'covered_at' - 'cover_scope' - 'cover_external_ref' - 'cover_routes' - 'cover_command')
       OR (OLD.close_xid IS NOT NULL AND NEW.close_xid IS DISTINCT FROM OLD.close_xid)
       OR (OLD.to_at IS NOT NULL AND NEW.to_at IS DISTINCT FROM OLD.to_at)
       OR (OLD.covered_at IS NOT NULL AND NEW.covered_at IS DISTINCT FROM OLD.covered_at)
       OR (OLD.covered_at IS NOT NULL AND (NEW.cover_scope, NEW.cover_external_ref, NEW.cover_routes, NEW.cover_command)
           IS DISTINCT FROM (OLD.cover_scope, OLD.cover_external_ref, OLD.cover_routes, OLD.cover_command)) THEN
        RAISE EXCEPTION 'ASYNC_EMISSION_GAP_WRITE_ONCE' USING ERRCODE = '55000';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER async_emission_gap_guard BEFORE UPDATE OR DELETE ON async_emission_gap
    FOR EACH ROW EXECUTE FUNCTION async_emission_gap_guard();

-- CLOSE_EMISSION_GAP (staff, 5.4). Takes no routing key and writes only close_xid and to_at.
-- Refused unless the kind is enabled, its emitter installed and the floor settled (the opening's
-- reads). SWITCH_STOP and TRIGGER_DISABLED gaps end exactly. For the other causes the first call
-- stores close_xid and answers EMISSION_GAP_DRAINING (committed); a later call sets to_at only once
-- every transaction that held an id at the first call has ended, and only with the authority's
-- assertion that every administrative session of the gap has ended.
CREATE FUNCTION async_event_close_emission_gap(p_gap_id uuid, actor text, authority text, reason text,
                                               assertion boolean DEFAULT false, command_id uuid DEFAULT NULL)
RETURNS jsonb LANGUAGE plpgsql VOLATILE AS $$
DECLARE b record; g async_emission_gap%ROWTYPE; k async_event_kind%ROWTYPE;
BEGIN
    PERFORM async_require_read_committed();
    SELECT * INTO b FROM async_command_begin('CLOSE_EMISSION_GAP', command_id, actor, authority, reason,
        jsonb_build_object('gap_id', p_gap_id, 'assertion', assertion));
    IF b.stored IS NOT NULL THEN RETURN b.stored; END IF;
    IF b.in_progress THEN
        RETURN jsonb_build_object('outcome','REFUSED','code','ASYNC_ROUTE_REQUEST_IN_PROGRESS','retryable',true);
    END IF;
    SELECT * INTO g FROM async_emission_gap x WHERE x.gap_id = p_gap_id FOR UPDATE;
    IF NOT FOUND THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_GAP_UNKNOWN', false, NULL);
    END IF;
    IF g.to_at IS NOT NULL THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_GAP_ALREADY_CLOSED', false, NULL);
    END IF;
    SELECT * INTO k FROM async_event_kind WHERE event_kind = g.event_kind;
    IF NOT k.emission_enabled THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_DISABLED', false, NULL);
    END IF;
    IF NOT async_event_emitter_installed(g.event_kind) THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_TRIGGER_DISABLED', false, NULL);
    END IF;
    IF k.emission_floor_xid IS NULL OR pg_snapshot_xmin(pg_current_snapshot()) < k.emission_floor_xid THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_FLOOR_NOT_SETTLED', true, NULL);
    END IF;
    IF g.cause IN ('SWITCH_STOP', 'TRIGGER_DISABLED') THEN
        UPDATE async_emission_gap SET to_at = clock_timestamp() WHERE gap_id = p_gap_id;
        RETURN async_command_finish(b.cmd, 'APPLIED', 'OK', false, jsonb_build_object('gap_id', p_gap_id));
    END IF;
    IF g.close_xid IS NULL THEN
        UPDATE async_emission_gap SET close_xid = pg_current_xact_id() WHERE gap_id = p_gap_id;
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_GAP_DRAINING', true, NULL);
    END IF;
    IF pg_snapshot_xmin(pg_current_snapshot()) <= g.close_xid THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_GAP_DRAINING', true, NULL);
    END IF;
    IF NOT assertion THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_GAP_ASSERTION_REQUIRED', false, NULL);
    END IF;
    UPDATE async_emission_gap SET to_at = clock_timestamp() WHERE gap_id = p_gap_id;
    RETURN async_command_finish(b.cmd, 'APPLIED', 'OK', false, jsonb_build_object('gap_id', p_gap_id));
END $$;

-- ======================================================================================
-- Slice R2 (routes, detector, controls, Property P): spec sections 4.4 to 4.7, 6, 7 and 8.
-- ======================================================================================

-- 4.4 routes ---------------------------------------------------------------------------
CREATE TABLE async_route (
    route_key text PRIMARY KEY CHECK (route_key ~ '^[a-z][a-z0-9_.-]{2,63}$'),
    owning_domain text NOT NULL CHECK (btrim(owning_domain) <> ''),
    consumer_identity text NOT NULL CHECK (btrim(consumer_identity) <> ''),
    retired_at timestamptz,
    created_by text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);

CREATE TABLE async_route_revision (
    revision_id uuid PRIMARY KEY DEFAULT public.uuid_generate_v4(),
    route_key text NOT NULL REFERENCES async_route (route_key),
    consumed_event_kind text NOT NULL REFERENCES async_event_kind (event_kind),
    accepted_versions smallint[] NOT NULL CHECK (cardinality(accepted_versions) >= 1),
    job_kind text NOT NULL CHECK (btrim(job_kind) <> ''),
    materializer_contract_version integer NOT NULL,
    owning_domain text NOT NULL,
    compat_policy_id text,
    compat_policy_version integer,
    withdrawn_at timestamptz,
    withdrawn_by_command uuid REFERENCES async_route_command (command_id),
    created_by text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK ((compat_policy_id IS NULL) = (compat_policy_version IS NULL)),
    CHECK ((withdrawn_at IS NULL) = (withdrawn_by_command IS NULL)),
    UNIQUE NULLS NOT DISTINCT (route_key, consumed_event_kind, accepted_versions, job_kind,
                               materializer_contract_version, owning_domain, compat_policy_id, compat_policy_version)
);
CREATE INDEX async_route_revision_route_idx ON async_route_revision (route_key);

CREATE TABLE async_route_epoch (
    epoch_id uuid PRIMARY KEY DEFAULT public.uuid_generate_v4(),
    route_key text NOT NULL REFERENCES async_route (route_key),
    revision_id uuid NOT NULL REFERENCES async_route_revision (revision_id),
    consumed_event_kind text NOT NULL,
    epoch_no integer NOT NULL CHECK (epoch_no >= 1),
    activation_generation bigint NOT NULL,
    deactivation_generation bigint,
    opened_by_command uuid NOT NULL REFERENCES async_route_command (command_id),
    closed_by_command uuid REFERENCES async_route_command (command_id),
    evidence jsonb NOT NULL,
    opened_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    closed_at timestamptz,
    UNIQUE (route_key, epoch_no),
    CHECK (deactivation_generation IS NULL OR deactivation_generation >= activation_generation),
    CHECK ((deactivation_generation IS NULL) = (closed_at IS NULL)),
    CHECK ((deactivation_generation IS NULL) = (closed_by_command IS NULL))
);
CREATE UNIQUE INDEX async_route_epoch_one_open_idx ON async_route_epoch (route_key) WHERE deactivation_generation IS NULL;
CREATE INDEX async_route_epoch_kind_generation_idx ON async_route_epoch (consumed_event_kind, activation_generation);

CREATE TABLE async_route_control_intent (
    route_key text PRIMARY KEY REFERENCES async_route (route_key),
    until timestamptz NOT NULL
);

-- 4.7 runs and polls --------------------------------------------------------------------
CREATE TABLE async_detector_run (
    run_id uuid PRIMARY KEY DEFAULT public.uuid_generate_v4(),
    run_kind async_detector_run_kind NOT NULL,
    control_command uuid REFERENCES async_route_command (command_id),
    worker_name text NOT NULL,
    started_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK ((run_kind = 'CONTROL') = (control_command IS NOT NULL))
);

CREATE TABLE async_materializer_poll (
    worker_name text NOT NULL,
    job_kind text NOT NULL,
    event_kind text NOT NULL,
    event_versions smallint[] NOT NULL,
    supported_contract_versions integer[] NOT NULL,
    compat_policy_ids text[] NOT NULL DEFAULT '{}',
    last_poll_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (worker_name, job_kind)
);

-- 4.5 the pair row: gate, marker and disposition -------------------------------------------
CREATE TABLE async_route_pair (
    event_id uuid NOT NULL REFERENCES async_event (event_id),
    route_key text NOT NULL REFERENCES async_route (route_key),
    classification async_pair_classification,
    epoch_id uuid REFERENCES async_route_epoch (epoch_id),
    revision_id uuid REFERENCES async_route_revision (revision_id),
    classified_at timestamptz,
    detector_run_id uuid REFERENCES async_detector_run (run_id),
    disposition_kind async_disposition_kind,
    disposition_basis async_disposition_basis,
    dispositioned_at timestamptz,
    disposition_command uuid REFERENCES async_route_command (command_id),
    -- no foreign key: the previous image's test reset reverts migrations that drop async_job; R3 decides the constraint
    job_id uuid,
    selected_revision_id uuid REFERENCES async_route_revision (revision_id),
    member_input jsonb CHECK (member_input IS NULL OR (jsonb_typeof(member_input) = 'object' AND octet_length(member_input::text) <= 4096)),
    covering_ref text,
    accepted_divergence boolean,
    owed_reason text,
    owed_reason_at timestamptz,
    PRIMARY KEY (event_id, route_key),
    CHECK ((classified_at IS NULL) = (detector_run_id IS NULL)),
    CHECK (classified_at IS NULL OR classification IN ('ELIGIBLE', 'MISMATCH')),
    CHECK ((disposition_kind IS NULL) = (disposition_basis IS NULL)
           AND (disposition_kind IS NULL) = (dispositioned_at IS NULL)),
    CHECK ((job_id IS NOT NULL) = (disposition_kind = 'MATERIALIZED')),
    CHECK (classification IS NULL OR (classification = 'OUTSIDE') = (epoch_id IS NULL)),
    CHECK ((epoch_id IS NULL) = (revision_id IS NULL))
);
CREATE INDEX async_route_pair_backlog_idx ON async_route_pair (route_key, revision_id, classified_at)
    WHERE classification = 'ELIGIBLE' AND disposition_kind IS NULL;
CREATE INDEX async_route_pair_job_idx ON async_route_pair (job_id) WHERE job_id IS NOT NULL;

CREATE TABLE async_route_anomaly (
    event_id uuid NOT NULL,
    route_key text NOT NULL,
    epoch_id uuid NOT NULL REFERENCES async_route_epoch (epoch_id),
    expected_revision_id uuid NOT NULL REFERENCES async_route_revision (revision_id),
    actual_event_kind text NOT NULL,
    actual_payload_version smallint NOT NULL,
    state async_anomaly_state NOT NULL,
    born_terminal boolean NOT NULL DEFAULT false,
    detector_run_id uuid REFERENCES async_detector_run (run_id),
    enrollment_command uuid REFERENCES async_route_command (command_id),
    opened_at timestamptz,
    resolved_at timestamptz,
    resolved_by_command uuid REFERENCES async_route_command (command_id),
    resolution jsonb,
    PRIMARY KEY (event_id, route_key),
    FOREIGN KEY (event_id, route_key) REFERENCES async_route_pair (event_id, route_key),
    CHECK ((detector_run_id IS NULL) <> (enrollment_command IS NULL)),
    CHECK ((opened_at IS NOT NULL) = (state = 'OPEN' OR (state <> 'OPEN' AND NOT born_terminal))),
    CHECK ((state = 'OPEN') = (resolved_at IS NULL)),
    CHECK ((resolved_at IS NULL) = (resolution IS NULL))
);
CREATE INDEX async_route_anomaly_open_idx ON async_route_anomaly (route_key, epoch_id) WHERE state = 'OPEN';

ALTER TABLE async_route_command
    ADD CONSTRAINT async_route_command_route_fk FOREIGN KEY (route_key) REFERENCES async_route (route_key),
    ADD CONSTRAINT async_route_command_revision_fk FOREIGN KEY (revision_id) REFERENCES async_route_revision (revision_id),
    ADD CONSTRAINT async_route_command_event_fk FOREIGN KEY (event_id) REFERENCES async_event (event_id);

-- TRUNCATE guards of every table of this slice (4) ------------------------------------------
CREATE TRIGGER async_route_truncate_guard BEFORE TRUNCATE ON async_route
    FOR EACH STATEMENT EXECUTE FUNCTION async_truncate_guard();
CREATE TRIGGER async_route_revision_truncate_guard BEFORE TRUNCATE ON async_route_revision
    FOR EACH STATEMENT EXECUTE FUNCTION async_truncate_guard();
CREATE TRIGGER async_route_epoch_truncate_guard BEFORE TRUNCATE ON async_route_epoch
    FOR EACH STATEMENT EXECUTE FUNCTION async_truncate_guard();
CREATE TRIGGER async_route_control_intent_truncate_guard BEFORE TRUNCATE ON async_route_control_intent
    FOR EACH STATEMENT EXECUTE FUNCTION async_truncate_guard();
CREATE TRIGGER async_detector_run_truncate_guard BEFORE TRUNCATE ON async_detector_run
    FOR EACH STATEMENT EXECUTE FUNCTION async_truncate_guard();
CREATE TRIGGER async_materializer_poll_truncate_guard BEFORE TRUNCATE ON async_materializer_poll
    FOR EACH STATEMENT EXECUTE FUNCTION async_truncate_guard();
CREATE TRIGGER async_route_pair_truncate_guard BEFORE TRUNCATE ON async_route_pair
    FOR EACH STATEMENT EXECUTE FUNCTION async_truncate_guard();
CREATE TRIGGER async_route_anomaly_truncate_guard BEFORE TRUNCATE ON async_route_anomaly
    FOR EACH STATEMENT EXECUTE FUNCTION async_truncate_guard();

-- Row rules --------------------------------------------------------------------------------
CREATE FUNCTION async_route_row_guard() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_DELETE_REFUSED' USING ERRCODE = '55000';
    END IF;
    IF (to_jsonb(NEW) - 'retired_at') IS DISTINCT FROM (to_jsonb(OLD) - 'retired_at')
       OR (OLD.retired_at IS NOT NULL AND NEW.retired_at IS DISTINCT FROM OLD.retired_at) THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_IMMUTABLE: only retired_at may be set, once' USING ERRCODE = '55000';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER async_route_row_guard BEFORE UPDATE OR DELETE ON async_route
    FOR EACH ROW EXECUTE FUNCTION async_route_row_guard();

CREATE FUNCTION async_route_revision_row_guard() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
DECLARE r async_route%ROWTYPE; prev smallint; v smallint;
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_REVISION_DELETE_REFUSED' USING ERRCODE = '55000';
    END IF;
    IF TG_OP = 'INSERT' THEN
        SELECT * INTO r FROM async_route WHERE route_key = NEW.route_key;
        IF NEW.owning_domain IS DISTINCT FROM r.owning_domain THEN
            RAISE EXCEPTION 'ASYNC_ROUTE_REVISION_DOMAIN: the revision domain must equal the route domain' USING ERRCODE = '23514';
        END IF;
        FOREACH v IN ARRAY NEW.accepted_versions LOOP
            IF v < 1 OR (prev IS NOT NULL AND v <= prev) THEN
                RAISE EXCEPTION 'ASYNC_ROUTE_REVISION_VERSIONS: accepted_versions must be strictly ascending and at least 1' USING ERRCODE = '23514';
            END IF;
            prev := v;
        END LOOP;
        IF NEW.withdrawn_at IS NOT NULL THEN
            RAISE EXCEPTION 'ASYNC_ROUTE_REVISION_WITHDRAWN_ON_INSERT' USING ERRCODE = '23514';
        END IF;
        RETURN NEW;
    END IF;
    IF (to_jsonb(NEW) - 'withdrawn_at' - 'withdrawn_by_command') IS DISTINCT FROM (to_jsonb(OLD) - 'withdrawn_at' - 'withdrawn_by_command')
       OR (OLD.withdrawn_at IS NOT NULL
           AND (NEW.withdrawn_at, NEW.withdrawn_by_command) IS DISTINCT FROM (OLD.withdrawn_at, OLD.withdrawn_by_command)) THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_REVISION_IMMUTABLE: the signature never changes and a withdrawal is write-once' USING ERRCODE = '55000';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER async_route_revision_row_guard BEFORE INSERT OR UPDATE OR DELETE ON async_route_revision
    FOR EACH ROW EXECUTE FUNCTION async_route_revision_row_guard();

CREATE FUNCTION async_route_epoch_row_guard() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
DECLARE r async_route%ROWTYPE; v async_route_revision%ROWTYPE; greatest_end bigint;
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_EPOCH_DELETE_REFUSED' USING ERRCODE = '55000';
    END IF;
    IF TG_OP = 'INSERT' THEN
        SELECT * INTO r FROM async_route WHERE route_key = NEW.route_key;
        IF r.retired_at IS NOT NULL THEN
            RAISE EXCEPTION 'ROUTE_RETIRED: no epoch opens on a retired route' USING ERRCODE = '55000';
        END IF;
        SELECT * INTO v FROM async_route_revision WHERE revision_id = NEW.revision_id;
        IF v.route_key <> NEW.route_key OR v.consumed_event_kind <> NEW.consumed_event_kind THEN
            RAISE EXCEPTION 'ASYNC_ROUTE_EPOCH_REVISION: the revision must belong to the route and consume the epoch kind' USING ERRCODE = '23514';
        END IF;
        SELECT max(deactivation_generation) INTO greatest_end FROM async_route_epoch WHERE route_key = NEW.route_key;
        IF greatest_end IS NOT NULL AND NEW.activation_generation < greatest_end THEN
            RAISE EXCEPTION 'ASYNC_ROUTE_EPOCH_OVERLAP: activation below an earlier epoch end' USING ERRCODE = '23514';
        END IF;
        IF NEW.deactivation_generation IS NOT NULL THEN
            RAISE EXCEPTION 'ASYNC_ROUTE_EPOCH_OPEN_ONLY: an epoch is inserted open' USING ERRCODE = '23514';
        END IF;
        RETURN NEW;
    END IF;
    IF (to_jsonb(NEW) - 'deactivation_generation' - 'closed_by_command' - 'closed_at')
       IS DISTINCT FROM (to_jsonb(OLD) - 'deactivation_generation' - 'closed_by_command' - 'closed_at')
       OR (OLD.deactivation_generation IS NOT NULL
           AND (NEW.deactivation_generation, NEW.closed_by_command, NEW.closed_at)
               IS DISTINCT FROM (OLD.deactivation_generation, OLD.closed_by_command, OLD.closed_at)) THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_EPOCH_IMMUTABLE: an epoch is closed once and never changes' USING ERRCODE = '55000';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER async_route_epoch_row_guard BEFORE INSERT OR UPDATE OR DELETE ON async_route_epoch
    FOR EACH ROW EXECUTE FUNCTION async_route_epoch_row_guard();

CREATE FUNCTION async_detector_run_guard() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
BEGIN RAISE EXCEPTION 'ASYNC_DETECTOR_RUN_APPEND_ONLY' USING ERRCODE = '55000'; END $$;
CREATE TRIGGER async_detector_run_guard BEFORE UPDATE OR DELETE ON async_detector_run
    FOR EACH ROW EXECUTE FUNCTION async_detector_run_guard();

-- 7 classification: one STABLE function over immutable facts ---------------------------------------
-- No row: the event's kind is unrelated to the epoch that contains it (class 4). One row with a NULL
-- epoch: OUTSIDE (class 3). Otherwise ELIGIBLE or MISMATCH with the epoch and its revision.
CREATE FUNCTION async_route_classify(p_event uuid, p_route text)
RETURNS TABLE (classification async_pair_classification, epoch_id uuid, revision_id uuid)
LANGUAGE plpgsql STABLE AS $$
DECLARE ev record; e async_route_epoch%ROWTYPE; v async_route_revision%ROWTYPE;
BEGIN
    SELECT x.event_kind, x.payload_version, x.routing_generation INTO ev FROM async_event x WHERE x.event_id = p_event;
    IF NOT FOUND THEN RETURN; END IF;
    SELECT * INTO e FROM async_route_epoch x
     WHERE x.route_key = p_route AND x.activation_generation <= ev.routing_generation
       AND (x.deactivation_generation IS NULL OR ev.routing_generation < x.deactivation_generation);
    IF NOT FOUND THEN
        classification := 'OUTSIDE'; epoch_id := NULL; revision_id := NULL;
        RETURN NEXT;
        RETURN;
    END IF;
    SELECT * INTO v FROM async_route_revision x WHERE x.revision_id = e.revision_id;
    IF v.consumed_event_kind <> ev.event_kind THEN
        RETURN;
    END IF;
    classification := CASE WHEN ev.payload_version = ANY (v.accepted_versions) THEN 'ELIGIBLE' ELSE 'MISMATCH' END;
    epoch_id := e.epoch_id; revision_id := e.revision_id;
    RETURN NEXT;
END $$;

-- Pair row rules (the groups are written independently, each once; the admission table is R3's) ---------
CREATE FUNCTION async_route_pair_row_guard() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
DECLARE c record; bad boolean;
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_PAIR_DELETE_REFUSED' USING ERRCODE = '55000';
    END IF;
    IF TG_OP = 'UPDATE' THEN
        IF NEW.event_id <> OLD.event_id OR NEW.route_key <> OLD.route_key THEN
            RAISE EXCEPTION 'ASYNC_ROUTE_PAIR_KEY_IMMUTABLE' USING ERRCODE = '55000';
        END IF;
        bad := (OLD.classification IS NOT NULL AND NEW.classification IS DISTINCT FROM OLD.classification)
            OR (OLD.epoch_id IS NOT NULL AND (NEW.epoch_id, NEW.revision_id) IS DISTINCT FROM (OLD.epoch_id, OLD.revision_id))
            OR (OLD.classified_at IS NOT NULL AND (NEW.classified_at, NEW.detector_run_id) IS DISTINCT FROM (OLD.classified_at, OLD.detector_run_id))
            OR (OLD.disposition_kind IS NOT NULL
                AND (NEW.disposition_kind, NEW.disposition_basis, NEW.dispositioned_at, NEW.disposition_command,
                     NEW.job_id, NEW.selected_revision_id, NEW.member_input, NEW.covering_ref, NEW.accepted_divergence)
                    IS DISTINCT FROM
                    (OLD.disposition_kind, OLD.disposition_basis, OLD.dispositioned_at, OLD.disposition_command,
                     OLD.job_id, OLD.selected_revision_id, OLD.member_input, OLD.covering_ref, OLD.accepted_divergence));
        IF bad THEN
            RAISE EXCEPTION 'ASYNC_ROUTE_PAIR_WRITE_ONCE: a written group never changes' USING ERRCODE = '55000';
        END IF;
    END IF;
    IF NEW.classification IS NOT NULL THEN
        SELECT * INTO c FROM async_route_classify(NEW.event_id, NEW.route_key);
        IF NOT FOUND OR c.classification IS DISTINCT FROM NEW.classification
           OR c.epoch_id IS DISTINCT FROM NEW.epoch_id OR c.revision_id IS DISTINCT FROM NEW.revision_id THEN
            RAISE EXCEPTION 'ROUTE_STATE_CONTRADICTORY: the stored classification differs from the derived one' USING ERRCODE = '55000';
        END IF;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER async_route_pair_row_guard BEFORE INSERT OR UPDATE OR DELETE ON async_route_pair
    FOR EACH ROW EXECUTE FUNCTION async_route_pair_row_guard();

CREATE FUNCTION async_route_anomaly_row_guard() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_ANOMALY_DELETE_REFUSED' USING ERRCODE = '55000';
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NOT ((NEW.state = 'OPEN' AND NEW.detector_run_id IS NOT NULL AND NOT NEW.born_terminal)
                OR (NEW.state = 'ENROLLED' AND NEW.born_terminal AND NEW.enrollment_command IS NOT NULL)) THEN
            RAISE EXCEPTION 'ASYNC_ROUTE_ANOMALY_INSERT: an anomaly is born OPEN by a detector run or ENROLLED by an enrollment' USING ERRCODE = '23514';
        END IF;
        RETURN NEW;
    END IF;
    IF (to_jsonb(NEW) - 'state' - 'resolved_at' - 'resolved_by_command' - 'resolution')
       IS DISTINCT FROM (to_jsonb(OLD) - 'state' - 'resolved_at' - 'resolved_by_command' - 'resolution')
       OR NOT (OLD.state = 'OPEN' AND NEW.state IN ('ENROLLED', 'RECONCILED_DIVERGED')) THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_ANOMALY_TRANSITION: only OPEN to ENROLLED or RECONCILED_DIVERGED, once' USING ERRCODE = '55000';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER async_route_anomaly_row_guard BEFORE INSERT OR UPDATE OR DELETE ON async_route_anomaly
    FOR EACH ROW EXECUTE FUNCTION async_route_anomaly_row_guard();

-- Enrolled anomaly and the enrollment-mismatch disposition imply each other, at commit.
CREATE FUNCTION async_route_anomaly_enrolled_check() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
DECLARE p async_route_pair%ROWTYPE; a async_route_anomaly%ROWTYPE;
BEGIN
    IF TG_TABLE_NAME = 'async_route_anomaly' THEN
        SELECT * INTO a FROM async_route_anomaly WHERE event_id = NEW.event_id AND route_key = NEW.route_key;
        SELECT * INTO p FROM async_route_pair WHERE event_id = NEW.event_id AND route_key = NEW.route_key;
    ELSE
        SELECT * INTO p FROM async_route_pair WHERE event_id = NEW.event_id AND route_key = NEW.route_key;
        SELECT * INTO a FROM async_route_anomaly WHERE event_id = NEW.event_id AND route_key = NEW.route_key;
    END IF;
    IF FOUND AND ((a.state = 'ENROLLED') <> (p.disposition_basis = 'ENROLLMENT_MISMATCH')) AND a.event_id IS NOT NULL THEN
        RAISE EXCEPTION 'ROUTE_STATE_CONTRADICTORY: an ENROLLED anomaly and its ENROLLMENT_MISMATCH disposition imply each other' USING ERRCODE = '55000';
    END IF;
    RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER async_route_anomaly_enrolled_check AFTER INSERT OR UPDATE ON async_route_anomaly
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION async_route_anomaly_enrolled_check();

-- 7.1 the inbox row is deleted only once every pair that needs classifying has its marker ------------
CREATE FUNCTION async_route_event_unmarked(p_event uuid) RETURNS integer LANGUAGE sql STABLE AS $$
    SELECT count(*)::integer
      FROM async_event_inbox i
      JOIN async_route_epoch e ON e.consumed_event_kind = i.event_kind
       AND e.activation_generation <= i.routing_generation
       AND (e.deactivation_generation IS NULL OR i.routing_generation < e.deactivation_generation)
     WHERE i.event_id = p_event
       AND NOT EXISTS (SELECT 1 FROM async_route_pair p
                        WHERE p.event_id = i.event_id AND p.route_key = e.route_key AND p.classified_at IS NOT NULL)
$$;

CREATE OR REPLACE FUNCTION async_event_inbox_delete_guard() RETURNS trigger LANGUAGE plpgsql VOLATILE AS $$
BEGIN
    IF current_setting('thoth.async_inbox_delete', true) IS DISTINCT FROM 'on'
       OR async_route_event_unmarked(OLD.event_id) > 0 THEN
        RAISE EXCEPTION 'ASYNC_INBOX_DELETE_REFUSED' USING ERRCODE = '55000';
    END IF;
    RETURN OLD;
END $$;

-- Hooks of R1 replaced -----------------------------------------------------------------------------
CREATE OR REPLACE FUNCTION async_open_epoch_consumes(kind text) RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (SELECT 1 FROM async_route_epoch e WHERE e.consumed_event_kind = kind AND e.deactivation_generation IS NULL)
$$;

-- The event-table half of the installed check (withdrawal and retirement need only this half).
CREATE FUNCTION async_route_event_tables_installed() RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT count(*) = 7 FROM pg_trigger
     WHERE NOT tgisinternal AND tgenabled = 'O' AND (
        (tgrelid = 'async_event'::regclass AND tgname IN
            ('async_event_before_insert','async_event_after_insert','async_event_immutable','async_event_truncate_guard'))
     OR (tgrelid = 'async_event_inbox'::regclass AND tgname IN
            ('async_event_inbox_delete_guard','async_event_inbox_update_guard','async_event_inbox_truncate_guard')))
$$;

-- 9.3 materializer availability (mutable) against a revision's meaning (immutable) ---------------------
CREATE FUNCTION async_materializer_available(p_revision uuid, p_version smallint) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM async_route_revision r
          JOIN async_materializer_poll p ON p.job_kind = r.job_kind AND p.event_kind = r.consumed_event_kind
         WHERE r.revision_id = p_revision
           AND p.last_poll_at > clock_timestamp() - interval '120 seconds'
           AND p_version = ANY (p.event_versions)
           AND r.materializer_contract_version = ANY (p.supported_contract_versions)
           AND (r.compat_policy_id IS NULL OR r.compat_policy_id = ANY (p.compat_policy_ids)))
$$;

-- 8.4 a revision can resolve an anomaly when it consumes its kind and accepts its version ----------------
CREATE FUNCTION async_route_revision_can_resolve(p_revision uuid, p_kind text, p_version smallint) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (SELECT 1 FROM async_route_revision r
                    WHERE r.revision_id = p_revision AND r.consumed_event_kind = p_kind
                      AND p_version = ANY (r.accepted_versions))
$$;

-- 8.3 K(route): consumed kinds of the epochs' revisions, plus the revision being opened or withdrawn ---
CREATE FUNCTION async_route_kinds(p_route text, p_extra uuid DEFAULT NULL) RETURNS text[] LANGUAGE sql STABLE AS $$
    SELECT COALESCE(array_agg(DISTINCT k ORDER BY k), '{}'::text[]) FROM (
        SELECT e.consumed_event_kind AS k FROM async_route_epoch e WHERE e.route_key = p_route
        UNION
        SELECT v.consumed_event_kind FROM async_route_revision v WHERE v.revision_id = p_extra) s
$$;

-- 6.5 timeouts of a member. transaction_timeout exists from PostgreSQL 17 (production runs 17); the
-- guard lets the schema load on an older development server and is never taken in production. ----------
CREATE FUNCTION async_route_member_timeouts(p_transaction_timeout text) RETURNS void LANGUAGE plpgsql VOLATILE AS $$
DECLARE has_tx boolean; has_tcp boolean;
BEGIN
    SELECT bool_or(name = 'transaction_timeout'), bool_or(name = 'tcp_user_timeout') INTO has_tx, has_tcp FROM pg_settings;
    IF COALESCE(has_tx, false) AND current_setting('transaction_timeout') NOT IN ('0', '0ms', '0s') THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_TIMEOUT_PRESET: transaction_timeout is already set' USING ERRCODE = '25000';
    END IF;
    PERFORM set_config('lock_timeout', '2s', true);
    PERFORM set_config('idle_in_transaction_session_timeout', '250ms', true);
    IF COALESCE(has_tcp, false) THEN PERFORM set_config('tcp_user_timeout', '1s', true); END IF;
    IF COALESCE(has_tx, false) THEN PERFORM set_config('transaction_timeout', p_transaction_timeout, true); END IF;
END $$;

-- 6.2 the common start of a control: first-lock rule, timeouts, keys of K(route), boundary, re-read,
-- command row. The caller computed p_expected before its transaction.
CREATE FUNCTION async_route_control_prepare(p_kind async_route_command_kind, p_route text, p_expected text[],
                                            p_extra uuid, p_command_id uuid,
                                            OUT cmd uuid, OUT stored jsonb, OUT in_progress boolean)
LANGUAGE plpgsql VOLATILE AS $$
DECLARE now_kinds text[]; b record;
BEGIN
    IF p_command_id IS NULL THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_COMMAND_REQUIRED: a control runs on a committed command row' USING ERRCODE = '22023';
    END IF;
    PERFORM async_require_first_lock();
    PERFORM async_route_member_timeouts('7500ms');
    PERFORM async_take_kind_keys(p_expected);
    IF cardinality(p_expected) = 0 THEN
        PERFORM 1 FROM async_route WHERE route_key = p_route FOR NO KEY UPDATE;
    ELSE
        PERFORM 1 FROM async_route WHERE route_key = p_route FOR NO KEY UPDATE SKIP LOCKED;
    END IF;
    IF NOT FOUND THEN
        IF EXISTS (SELECT 1 FROM async_route WHERE route_key = p_route) THEN
            RAISE EXCEPTION 'ASYNC_ROUTE_KEY_BUSY: the route boundary is held' USING ERRCODE = '55P03';
        END IF;
        RAISE EXCEPTION 'ROUTE_UNKNOWN: %', p_route USING ERRCODE = '23503';
    END IF;
    now_kinds := async_route_kinds(p_route, p_extra);
    IF now_kinds IS DISTINCT FROM (SELECT COALESCE(array_agg(DISTINCT x ORDER BY x), '{}'::text[]) FROM unnest(p_expected) x) THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_KEYS_CHANGED: K(route) changed after the keys were taken' USING ERRCODE = '55P03';
    END IF;
    SELECT * INTO b FROM async_command_begin(p_kind, p_command_id, NULL, NULL, NULL, NULL);
    cmd := b.cmd; stored := b.stored; in_progress := b.in_progress;
END $$;

-- The generation row: tried, as the last lock of a control that moves a boundary (4.2, 8.2).
CREATE FUNCTION async_route_next_generation() RETURNS bigint LANGUAGE plpgsql VOLATILE AS $$
DECLARE g bigint;
BEGIN
    SELECT routing_generation INTO g FROM async_routing_state WHERE singleton FOR NO KEY UPDATE SKIP LOCKED;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_KEY_BUSY: the generation row is held' USING ERRCODE = '55P03';
    END IF;
    PERFORM set_config('thoth.async_generation_control', 'on', true);
    UPDATE async_routing_state SET routing_generation = routing_generation + 1 WHERE singleton RETURNING routing_generation INTO g;
    PERFORM set_config('thoth.async_generation_control', 'off', true);
    RETURN g;
END $$;

CREATE FUNCTION async_route_busy_answer() RETURNS jsonb LANGUAGE sql IMMUTABLE AS $$
    SELECT jsonb_build_object('outcome', 'REFUSED', 'code', 'ASYNC_ROUTE_REQUEST_IN_PROGRESS', 'retryable', true)
$$;

-- 8.1 registration and revisions (no key: not members) --------------------------------------------------
CREATE FUNCTION async_route_register(p_route text, p_domain text, p_consumer text, p_actor text, p_command_id uuid)
RETURNS jsonb LANGUAGE plpgsql VOLATILE AS $$
DECLARE b record; r async_route%ROWTYPE;
BEGIN
    PERFORM async_require_read_committed();
    SELECT * INTO b FROM async_command_begin('REGISTER_ROUTE', p_command_id, NULL, NULL, NULL, NULL);
    IF b.stored IS NOT NULL THEN RETURN b.stored; END IF;
    IF b.in_progress THEN RETURN async_route_busy_answer(); END IF;
    INSERT INTO async_route (route_key, owning_domain, consumer_identity, created_by)
    VALUES (p_route, p_domain, p_consumer, p_actor) ON CONFLICT DO NOTHING;
    SELECT * INTO r FROM async_route WHERE route_key = p_route;
    IF r.owning_domain <> p_domain OR r.consumer_identity <> p_consumer THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'ROUTE_EXISTS', false, NULL);
    END IF;
    RETURN async_command_finish(b.cmd, 'APPLIED', 'OK', false, jsonb_build_object('route_key', p_route));
END $$;

CREATE FUNCTION async_route_create_revision(p_route text, p_kind text, p_versions smallint[], p_job_kind text,
                                            p_contract integer, p_policy_id text, p_policy_version integer,
                                            p_actor text, p_command_id uuid)
RETURNS jsonb LANGUAGE plpgsql VOLATILE AS $$
DECLARE b record; r async_route%ROWTYPE; sorted smallint[]; rid uuid;
BEGIN
    PERFORM async_require_read_committed();
    SELECT * INTO b FROM async_command_begin('CREATE_REVISION', p_command_id, NULL, NULL, NULL, NULL);
    IF b.stored IS NOT NULL THEN RETURN b.stored; END IF;
    IF b.in_progress THEN RETURN async_route_busy_answer(); END IF;
    SELECT * INTO r FROM async_route WHERE route_key = p_route;
    IF NOT FOUND THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'ROUTE_UNKNOWN', false, NULL);
    END IF;
    IF NOT EXISTS (SELECT 1 FROM async_event_kind WHERE event_kind = p_kind) THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_KIND_UNKNOWN', false, NULL);
    END IF;
    SELECT array_agg(DISTINCT x ORDER BY x) INTO sorted FROM unnest(p_versions) x;
    IF sorted IS NULL OR sorted[1] < 1 THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'REVISION_VERSIONS_INVALID', false, NULL);
    END IF;
    INSERT INTO async_route_revision (route_key, consumed_event_kind, accepted_versions, job_kind,
                                      materializer_contract_version, owning_domain, compat_policy_id,
                                      compat_policy_version, created_by)
    VALUES (p_route, p_kind, sorted, p_job_kind, p_contract, r.owning_domain, p_policy_id, p_policy_version, p_actor)
    ON CONFLICT DO NOTHING;
    SELECT v.revision_id INTO rid FROM async_route_revision v
     WHERE v.route_key = p_route AND v.consumed_event_kind = p_kind AND v.accepted_versions = sorted
       AND v.job_kind = p_job_kind AND v.materializer_contract_version = p_contract
       AND v.owning_domain = r.owning_domain
       AND v.compat_policy_id IS NOT DISTINCT FROM p_policy_id
       AND v.compat_policy_version IS NOT DISTINCT FROM p_policy_version;
    RETURN async_command_finish(b.cmd, 'APPLIED', 'OK', false, jsonb_build_object('revision_id', rid));
END $$;

-- 8.2 the gates of an opening, read after the locks. Returns NULL, or the refusal code and whether it
-- is retryable. ---------------------------------------------------------------------------------------
CREATE FUNCTION async_route_opening_gate(p_revision uuid, OUT code text, OUT retryable boolean, OUT evidence jsonb)
LANGUAGE plpgsql VOLATILE AS $$
DECLARE v async_route_revision%ROWTYPE; k async_event_kind%ROWTYPE; ver smallint;
BEGIN
    retryable := false;
    SELECT * INTO v FROM async_route_revision WHERE revision_id = p_revision;
    SELECT * INTO k FROM async_event_kind WHERE event_kind = v.consumed_event_kind;
    IF NOT k.emission_enabled THEN code := 'EMISSION_DISABLED'; RETURN; END IF;
    IF NOT async_event_emitter_installed(k.event_kind) THEN code := 'EMISSION_TRIGGER_DISABLED'; RETURN; END IF;
    IF k.emission_floor_xid IS NULL OR pg_snapshot_xmin(pg_current_snapshot()) < k.emission_floor_xid THEN
        code := 'EMISSION_FLOOR_NOT_SETTLED'; retryable := true; RETURN;
    END IF;
    IF NOT (k.emission_versions <@ v.accepted_versions) THEN code := 'EMISSION_VERSION_UNCOVERED'; RETURN; END IF;
    FOREACH ver IN ARRAY k.emission_versions LOOP
        IF NOT async_materializer_available(p_revision, ver) THEN
            code := 'MATERIALIZER_UNAVAILABLE'; retryable := true; RETURN;
        END IF;
    END LOOP;
    evidence := jsonb_build_object('emission_floor_xid', k.emission_floor_xid::text,
                                   'emission_versions', to_jsonb(k.emission_versions),
                                   'accepted_versions', to_jsonb(v.accepted_versions));
END $$;

-- Open, close and transition (8.2). p_op is OPEN, CLOSE or TRANSITION.
CREATE FUNCTION async_route_move_boundary(p_op text, p_route text, p_revision uuid, p_expected text[],
                                          p_deployment_ref text, p_command_id uuid)
RETURNS jsonb LANGUAGE plpgsql VOLATILE AS $$
DECLARE b record; r async_route%ROWTYPE; v async_route_revision%ROWTYPE; open_e async_route_epoch%ROWTYPE;
        g record; gen bigint; no integer; kind async_route_command_kind;
BEGIN
    kind := CASE p_op WHEN 'OPEN' THEN 'OPEN_EPOCH' WHEN 'CLOSE' THEN 'CLOSE_EPOCH' ELSE 'TRANSITION_EPOCH' END;
    SELECT * INTO b FROM async_route_control_prepare(kind, p_route, p_expected, p_revision, p_command_id);
    IF b.stored IS NOT NULL THEN RETURN b.stored; END IF;
    IF b.in_progress THEN RETURN async_route_busy_answer(); END IF;
    SELECT * INTO r FROM async_route WHERE route_key = p_route;
    SELECT * INTO open_e FROM async_route_epoch e WHERE e.route_key = p_route AND e.deactivation_generation IS NULL;
    IF p_op IN ('OPEN', 'TRANSITION') AND r.retired_at IS NOT NULL THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'ROUTE_RETIRED', false, NULL);
    END IF;
    IF p_op = 'OPEN' AND open_e.epoch_id IS NOT NULL THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'ROUTE_EPOCH_OPEN', false, NULL);
    END IF;
    IF p_op IN ('CLOSE', 'TRANSITION') AND open_e.epoch_id IS NULL THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'ROUTE_NO_OPEN_EPOCH', false, NULL);
    END IF;
    IF p_op IN ('OPEN', 'TRANSITION') THEN
        SELECT * INTO v FROM async_route_revision WHERE revision_id = p_revision;
        IF NOT FOUND OR v.route_key <> p_route THEN
            RETURN async_command_finish(b.cmd, 'REFUSED', 'REVISION_NOT_OF_ROUTE', false, NULL);
        END IF;
        IF v.withdrawn_at IS NOT NULL THEN
            RETURN async_command_finish(b.cmd, 'REFUSED', 'REVISION_WITHDRAWN', false, NULL);
        END IF;
        SELECT * INTO g FROM async_route_opening_gate(p_revision);
        IF g.code IS NOT NULL THEN
            RETURN async_command_finish(b.cmd, 'REFUSED', g.code, g.retryable, NULL);
        END IF;
    END IF;
    gen := async_route_next_generation();
    IF p_op IN ('CLOSE', 'TRANSITION') THEN
        UPDATE async_route_epoch SET deactivation_generation = gen, closed_by_command = b.cmd, closed_at = clock_timestamp()
         WHERE epoch_id = open_e.epoch_id;
    END IF;
    IF p_op IN ('OPEN', 'TRANSITION') THEN
        SELECT COALESCE(max(epoch_no), 0) + 1 INTO no FROM async_route_epoch WHERE route_key = p_route;
        INSERT INTO async_route_epoch (route_key, revision_id, consumed_event_kind, epoch_no, activation_generation,
                                       opened_by_command, evidence)
        VALUES (p_route, p_revision, v.consumed_event_kind, no, gen, b.cmd,
                g.evidence || jsonb_build_object('deployment_ref', p_deployment_ref));
    END IF;
    RETURN async_command_finish(b.cmd, 'APPLIED', 'OK', false, jsonb_build_object('generation', gen));
END $$;

-- 7.1 the pair step shared by the detector and the controls (no timeouts of its own) ----------------------
CREATE FUNCTION async_route_detect_pair(p_event uuid, p_route text, p_run uuid) RETURNS text
LANGUAGE plpgsql VOLATILE AS $$
DECLARE c record; ins integer; pr async_route_pair%ROWTYPE; ev async_event%ROWTYPE;
BEGIN
    SELECT * INTO c FROM async_route_classify(p_event, p_route);
    IF NOT FOUND THEN RETURN 'UNRELATED'; END IF;
    IF c.classification = 'OUTSIDE' THEN RETURN 'OUTSIDE'; END IF;
    INSERT INTO async_route_pair (event_id, route_key) VALUES (p_event, p_route) ON CONFLICT DO NOTHING;
    GET DIAGNOSTICS ins = ROW_COUNT;
    IF ins = 0 THEN
        SELECT * INTO pr FROM async_route_pair WHERE event_id = p_event AND route_key = p_route FOR NO KEY UPDATE;
        IF pr.classified_at IS NOT NULL THEN RETURN 'MARKED'; END IF;
    END IF;
    UPDATE async_route_pair
       SET classification = c.classification, epoch_id = c.epoch_id, revision_id = c.revision_id,
           classified_at = clock_timestamp(), detector_run_id = p_run
     WHERE event_id = p_event AND route_key = p_route;
    IF c.classification = 'MISMATCH' THEN
        SELECT * INTO ev FROM async_event WHERE event_id = p_event;
        INSERT INTO async_route_anomaly (event_id, route_key, epoch_id, expected_revision_id, actual_event_kind,
                                         actual_payload_version, state, born_terminal, detector_run_id, opened_at)
        VALUES (p_event, p_route, c.epoch_id, c.revision_id, ev.event_kind, ev.payload_version, 'OPEN', false, p_run,
                clock_timestamp())
        ON CONFLICT DO NOTHING;
    END IF;
    RETURN c.classification::text;
END $$;

-- The detector's pair transaction (6.2: gate, marker, anomaly) and its inbox delete.
CREATE FUNCTION async_detector_pair(p_event uuid, p_route text, p_run uuid) RETURNS text
LANGUAGE plpgsql VOLATILE AS $$
BEGIN
    PERFORM async_require_read_committed();
    PERFORM async_route_member_timeouts('4500ms');
    RETURN async_route_detect_pair(p_event, p_route, p_run);
END $$;

CREATE FUNCTION async_detector_delete_inbox(p_event uuid) RETURNS boolean LANGUAGE plpgsql VOLATILE AS $$
DECLARE n integer;
BEGIN
    PERFORM async_require_read_committed();
    PERFORM async_route_member_timeouts('4500ms');
    PERFORM set_config('thoth.async_inbox_delete', 'on', true);
    DELETE FROM async_event_inbox i WHERE i.event_id = p_event AND async_route_event_unmarked(i.event_id) = 0;
    GET DIAGNOSTICS n = ROW_COUNT;
    PERFORM set_config('thoth.async_inbox_delete', 'off', true);
    RETURN n > 0;
END $$;

-- 7.2 backlog of a route: inbox rows in an epoch range of the route and kind, with no marker ----------------
CREATE FUNCTION async_route_backlog(p_route text, p_limit integer)
RETURNS TABLE (event_id uuid, event_kind text) LANGUAGE sql STABLE AS $$
    SELECT i.event_id, i.event_kind
      FROM async_route_epoch e
      JOIN async_event_inbox i ON i.event_kind = e.consumed_event_kind
       AND i.routing_generation >= e.activation_generation
       AND (e.deactivation_generation IS NULL OR i.routing_generation < e.deactivation_generation)
     WHERE e.route_key = p_route
       AND NOT EXISTS (SELECT 1 FROM async_route_pair p
                        WHERE p.event_id = i.event_id AND p.route_key = p_route AND p.classified_at IS NOT NULL)
     ORDER BY i.event_id
     LIMIT p_limit
$$;

-- The classify step of a withdrawal or retirement: count (bound 2,000), then batches of 200 under
-- savepoints, deadline-checked. Returns NULL when everything was classified, else the refusal code.
CREATE FUNCTION async_route_classify_backlog(p_route text, p_cmd uuid, p_deadline timestamptz, OUT code text,
                                             OUT classified integer)
LANGUAGE plpgsql VOLATILE AS $$
DECLARE run uuid; n integer; rec record; batch uuid[]; kinds text[]; i integer; done boolean := false;
BEGIN
    classified := 0;
    SELECT count(*) INTO n FROM async_route_backlog(p_route, 2001);
    IF n > 2000 THEN code := 'ROUTE_CLASSIFICATION_BACKLOG'; RETURN; END IF;
    INSERT INTO async_detector_run (run_kind, control_command, worker_name) VALUES ('CONTROL', p_cmd, 'control')
    RETURNING run_id INTO run;
    WHILE NOT done LOOP
        IF clock_timestamp() > p_deadline - interval '250 milliseconds' THEN
            code := 'ROUTE_DEADLINE'; RETURN;
        END IF;
        SELECT array_agg(b.event_id), array_agg(b.event_kind) INTO batch, kinds FROM async_route_backlog(p_route, 200) b;
        IF batch IS NULL THEN done := true; EXIT; END IF;
        BEGIN
            FOR i IN 1 .. cardinality(batch) LOOP
                PERFORM async_route_detect_pair(batch[i], p_route, run);
            END LOOP;
            classified := classified + cardinality(batch);
        EXCEPTION WHEN lock_not_available OR query_canceled THEN
            code := 'ROUTE_DEADLINE'; RETURN;
        END;
    END LOOP;
END $$;

-- 8.4 withdrawal ----------------------------------------------------------------------------------------
CREATE FUNCTION async_route_withdraw_revision(p_route text, p_revision uuid, p_expected text[], p_plan jsonb,
                                              p_command_id uuid)
RETURNS jsonb LANGUAGE plpgsql VOLATILE AS $$
DECLARE b record; v async_route_revision%ROWTYPE; deadline timestamptz := clock_timestamp() + interval '5 seconds';
        cl record; a record; plan_entries jsonb := '[]'::jsonb; uncovered integer := 0; entry jsonb; strand jsonb := '[]'::jsonb;
BEGIN
    SELECT * INTO b FROM async_route_control_prepare('WITHDRAW_REVISION', p_route, p_expected, p_revision, p_command_id);
    IF b.stored IS NOT NULL THEN RETURN b.stored; END IF;
    IF b.in_progress THEN RETURN async_route_busy_answer(); END IF;
    SELECT * INTO v FROM async_route_revision WHERE revision_id = p_revision;
    IF NOT FOUND OR v.route_key <> p_route THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'REVISION_NOT_OF_ROUTE', false, NULL);
    END IF;
    IF v.withdrawn_at IS NOT NULL THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'REVISION_WITHDRAWN', false, NULL);
    END IF;
    IF NOT async_route_event_tables_installed() THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_TRIGGER_DISABLED', false, NULL);
    END IF;
    SELECT * INTO cl FROM async_route_classify_backlog(p_route, b.cmd, deadline);
    IF cl.code IS NOT NULL THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', cl.code, true, jsonb_build_object('classified', cl.classified));
    END IF;
    -- strand-safety scan: immutable facts only (materializer availability is never read)
    FOR a IN SELECT an.event_id, an.actual_event_kind, an.actual_payload_version FROM async_route_anomaly an
              WHERE an.route_key = p_route AND an.state = 'OPEN'
                AND async_route_revision_can_resolve(p_revision, an.actual_event_kind, an.actual_payload_version)
              ORDER BY an.event_id LOOP
        IF EXISTS (SELECT 1 FROM async_route_revision o
                    WHERE o.route_key = p_route AND o.revision_id <> p_revision AND o.withdrawn_at IS NULL
                      AND async_route_revision_can_resolve(o.revision_id, a.actual_event_kind, a.actual_payload_version)) THEN
            CONTINUE;
        END IF;
        SELECT e INTO entry FROM jsonb_array_elements(COALESCE(p_plan, '[]'::jsonb)) e
         WHERE e->>'event_id' = a.event_id::text
           AND e->>'type' IN ('RECONCILIATION', 'DIVERGENCE', 'MIGRATION')
           AND btrim(COALESCE(e->>'authority', '')) <> '' AND btrim(COALESCE(e->>'reason', '')) <> ''
         LIMIT 1;
        IF entry IS NULL THEN
            uncovered := uncovered + 1;
            IF uncovered <= 20 THEN strand := strand || to_jsonb(a.event_id::text); END IF;
        ELSE
            plan_entries := plan_entries || jsonb_build_array(entry);
        END IF;
    END LOOP;
    IF uncovered > 0 THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'REVISION_WITHDRAWAL_WOULD_STRAND', false,
                                    jsonb_build_object('stranded', uncovered, 'sample', strand));
    END IF;
    UPDATE async_route_revision SET withdrawn_at = clock_timestamp(), withdrawn_by_command = b.cmd WHERE revision_id = p_revision;
    RETURN async_command_finish(b.cmd, 'APPLIED', 'OK', false,
                                jsonb_build_object('classified', cl.classified, 'plan', plan_entries));
END $$;

-- 8.5 retirement ------------------------------------------------------------------------------------------
CREATE FUNCTION async_route_retire(p_route text, p_expected text[], p_command_id uuid) RETURNS jsonb
LANGUAGE plpgsql VOLATILE AS $$
DECLARE b record; r async_route%ROWTYPE; open_e async_route_epoch%ROWTYPE; cl record; gen bigint;
        deadline timestamptz := clock_timestamp() + interval '5 seconds';
BEGIN
    SELECT * INTO b FROM async_route_control_prepare('RETIRE_ROUTE', p_route, p_expected, NULL, p_command_id);
    IF b.stored IS NOT NULL THEN RETURN b.stored; END IF;
    IF b.in_progress THEN RETURN async_route_busy_answer(); END IF;
    SELECT * INTO r FROM async_route WHERE route_key = p_route;
    IF r.retired_at IS NOT NULL THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'ROUTE_RETIRED', false, NULL);
    END IF;
    IF NOT async_route_event_tables_installed() THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_TRIGGER_DISABLED', false, NULL);
    END IF;
    SELECT * INTO cl FROM async_route_classify_backlog(p_route, b.cmd, deadline);
    IF cl.code IS NOT NULL THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', cl.code, true, jsonb_build_object('classified', cl.classified));
    END IF;
    SELECT * INTO open_e FROM async_route_epoch e WHERE e.route_key = p_route AND e.deactivation_generation IS NULL;
    IF open_e.epoch_id IS NOT NULL THEN
        BEGIN
            gen := async_route_next_generation();
        EXCEPTION WHEN lock_not_available THEN
            RETURN async_command_finish(b.cmd, 'REFUSED', 'ROUTE_BUSY', true, jsonb_build_object('classified', cl.classified));
        END;
        UPDATE async_route_epoch SET deactivation_generation = gen, closed_by_command = b.cmd, closed_at = clock_timestamp()
         WHERE epoch_id = open_e.epoch_id;
    END IF;
    UPDATE async_route SET retired_at = clock_timestamp() WHERE route_key = p_route;
    RETURN async_command_finish(b.cmd, 'APPLIED', 'OK', false, jsonb_build_object('classified', cl.classified, 'generation', gen));
END $$;

-- 5.5 the producer set may change only within every open epoch's accepted set (R1's function, completed) ----
CREATE OR REPLACE FUNCTION async_event_set_emission_versions(kind text, versions smallint[], actor text, authority text,
                                                  reason text, command_id uuid DEFAULT NULL)
RETURNS jsonb LANGUAGE plpgsql VOLATILE AS $$
DECLARE b record; locked boolean; sorted smallint[]; old smallint[]; r record; ver smallint;
BEGIN
    PERFORM async_require_first_lock();
    PERFORM async_control_timeouts();
    PERFORM async_take_kind_keys(ARRAY[kind]);
    SELECT * INTO b FROM async_command_begin('SET_EMISSION_VERSIONS', command_id, actor, authority, reason,
        jsonb_build_object('kind', kind, 'versions', to_jsonb(versions)));
    IF b.stored IS NOT NULL THEN RETURN b.stored; END IF;
    IF b.in_progress THEN
        RETURN jsonb_build_object('outcome','REFUSED','code','ASYNC_ROUTE_REQUEST_IN_PROGRESS','retryable',true);
    END IF;
    SELECT versions_locked, emission_versions INTO locked, old FROM async_event_kind WHERE event_kind = kind;
    IF NOT FOUND THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_KIND_UNKNOWN', false, NULL);
    END IF;
    IF locked THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_VERSIONS_LOCKED', false, NULL);
    END IF;
    SELECT array_agg(DISTINCT x ORDER BY x) INTO sorted FROM unnest(versions) x;
    IF sorted IS NULL OR sorted[1] < 1 THEN
        RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_VERSIONS_INVALID', false, NULL);
    END IF;
    FOR r IN SELECT e.epoch_id, e.revision_id, v.accepted_versions FROM async_route_epoch e
               JOIN async_route_revision v ON v.revision_id = e.revision_id
              WHERE e.consumed_event_kind = kind AND e.deactivation_generation IS NULL ORDER BY e.route_key LOOP
        IF NOT (sorted <@ r.accepted_versions) THEN
            RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_VERSION_UNCOVERED', false, NULL);
        END IF;
        FOREACH ver IN ARRAY sorted LOOP
            IF NOT (ver = ANY (old)) AND NOT async_materializer_available(r.revision_id, ver) THEN
                RETURN async_command_finish(b.cmd, 'REFUSED', 'EMISSION_VERSION_UNCOVERED', false, NULL);
            END IF;
        END LOOP;
    END LOOP;
    PERFORM set_config('thoth.async_emission_versions_fn', 'on', true);
    UPDATE async_event_kind SET emission_versions = sorted, updated_at = clock_timestamp() WHERE event_kind = kind;
    PERFORM set_config('thoth.async_emission_versions_fn', 'off', true);
    RETURN async_command_finish(b.cmd, 'APPLIED', 'OK', false, jsonb_build_object('kind', kind, 'versions', to_jsonb(sorted)));
END $$;

-- The work triggers are the last statements (5.6): one SHARE ROW EXCLUSIVE lock on work, held briefly.
CREATE TRIGGER async_work_truncate_guard BEFORE TRUNCATE ON work
    FOR EACH STATEMENT EXECUTE FUNCTION async_work_truncate_guard();
CREATE TRIGGER async_work_emit AFTER INSERT OR UPDATE OR DELETE ON work
    FOR EACH ROW EXECUTE FUNCTION async_work_emit();
