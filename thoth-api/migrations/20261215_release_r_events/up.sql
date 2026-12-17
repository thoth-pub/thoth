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
BEGIN
    -- 6.5: a member reads transaction_timeout before its own SET LOCAL and refuses a non-zero value.
    IF current_setting('transaction_timeout') NOT IN ('0', '0ms', '0s') THEN
        RAISE EXCEPTION 'ASYNC_ROUTE_TIMEOUT_PRESET: transaction_timeout is already set' USING ERRCODE = '25000';
    END IF;
    PERFORM set_config('lock_timeout', '2s', true);
    PERFORM set_config('statement_timeout', '1s', true);
    PERFORM set_config('idle_in_transaction_session_timeout', '1s', true);
    PERFORM set_config('transaction_timeout', '5s', true);
    PERFORM set_config('tcp_user_timeout', '1s', true);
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

-- The work triggers are the last statements (5.6): one SHARE ROW EXCLUSIVE lock on work, held briefly.
CREATE TRIGGER async_work_truncate_guard BEFORE TRUNCATE ON work
    FOR EACH STATEMENT EXECUTE FUNCTION async_work_truncate_guard();
CREATE TRIGGER async_work_emit AFTER INSERT OR UPDATE OR DELETE ON work
    FOR EACH ROW EXECUTE FUNCTION async_work_emit();
