#!/usr/bin/env bash
# Read-only preflight for Release R R1 (see preflight.sql). Not for production without the CTO's go.
set -eu
: "${PGURL:?set PGURL to the read-only route}"
exec psql "$PGURL" -X -v ON_ERROR_STOP=1 -f "$(dirname "$0")/preflight.sql"
