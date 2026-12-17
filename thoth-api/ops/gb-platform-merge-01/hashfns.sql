-- GB-PLATFORM-MERGE-01: Thoth's durable hashes in SQL.
-- Mirrors thoth-api/src/model/metric_ingestion/hash.rs (identity and content hash, v1 domains):
--   string  = u64 big-endian byte length + UTF-8 bytes     date = i64 big-endian days from 1970-01-01
--   uuid    = 16 raw bytes                                  optional = 0x00, or 0x01 + value
--   identity_hash = hex(sha256( 'thoth-metric-record-identity/v1' 0x00
--                     platform_id, measure_id, work_id, opt publication_id, period_start, period_end,
--                     opt country_code (string), opt institution_id ))
--   content_hash  = hex(sha256( 'thoth-metric-record-content/v1' 0x00, the same eight fields,
--                     value (i64 big-endian), methodology_version (string) ))
-- Functions live in pg_temp: they exist only for the session that runs the script.

CREATE FUNCTION pg_temp.enc_str(s text) RETURNS bytea LANGUAGE sql IMMUTABLE AS
$$ SELECT int8send(octet_length(convert_to(s, 'UTF8'))::bigint) || convert_to(s, 'UTF8') $$;

CREATE FUNCTION pg_temp.enc_opt_str(s text) RETURNS bytea LANGUAGE sql IMMUTABLE AS
$$ SELECT CASE WHEN s IS NULL THEN '\x00'::bytea ELSE '\x01'::bytea || pg_temp.enc_str(s) END $$;

CREATE FUNCTION pg_temp.enc_uuid(u uuid) RETURNS bytea LANGUAGE sql IMMUTABLE AS
$$ SELECT decode(replace(u::text, '-', ''), 'hex') $$;

CREATE FUNCTION pg_temp.enc_opt_uuid(u uuid) RETURNS bytea LANGUAGE sql IMMUTABLE AS
$$ SELECT CASE WHEN u IS NULL THEN '\x00'::bytea ELSE '\x01'::bytea || pg_temp.enc_uuid(u) END $$;

CREATE FUNCTION pg_temp.enc_date(d date) RETURNS bytea LANGUAGE sql IMMUTABLE AS
$$ SELECT int8send((d - DATE '1970-01-01')::bigint) $$;

CREATE FUNCTION pg_temp.enc_identity(
    platform_id uuid, measure_id uuid, work_id uuid, publication_id uuid,
    period_start date, period_end date, country_code text, institution_id uuid
) RETURNS bytea LANGUAGE sql IMMUTABLE AS
$$ SELECT pg_temp.enc_uuid(platform_id) || pg_temp.enc_uuid(measure_id) || pg_temp.enc_uuid(work_id)
       || pg_temp.enc_opt_uuid(publication_id) || pg_temp.enc_date(period_start) || pg_temp.enc_date(period_end)
       || pg_temp.enc_opt_str(country_code) || pg_temp.enc_opt_uuid(institution_id) $$;

CREATE FUNCTION pg_temp.identity_hash(
    platform_id uuid, measure_id uuid, work_id uuid, publication_id uuid,
    period_start date, period_end date, country_code text, institution_id uuid
) RETURNS text LANGUAGE sql IMMUTABLE AS
$$ SELECT encode(sha256(
       convert_to('thoth-metric-record-identity/v1', 'UTF8') || '\x00'::bytea
       || pg_temp.enc_identity(platform_id, measure_id, work_id, publication_id,
                               period_start, period_end, country_code, institution_id)), 'hex') $$;

CREATE FUNCTION pg_temp.content_hash(
    platform_id uuid, measure_id uuid, work_id uuid, publication_id uuid,
    period_start date, period_end date, country_code text, institution_id uuid,
    value bigint, methodology_version text
) RETURNS text LANGUAGE sql IMMUTABLE AS
$$ SELECT encode(sha256(
       convert_to('thoth-metric-record-content/v1', 'UTF8') || '\x00'::bytea
       || pg_temp.enc_identity(platform_id, measure_id, work_id, publication_id,
                               period_start, period_end, country_code, institution_id)
       || int8send(value) || pg_temp.enc_str(methodology_version)), 'hex') $$;
