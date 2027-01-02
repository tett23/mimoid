#!/bin/sh
# Validate LIBPEGHS_DIR and export dynamic library search paths (ADR 0479 I3).
# Can be sourced (`. scripts/ci/libpeghs-env.sh`) or executed with `--print`.
set -eu

if [ -z "${LIBPEGHS_DIR:-}" ]; then
  echo "error: LIBPEGHS_DIR is not set" >&2
  exit 1
fi

if [ ! -d "$LIBPEGHS_DIR/lib/shared" ]; then
  echo "error: libpeghs shared directory missing: $LIBPEGHS_DIR/lib/shared" >&2
  exit 1
fi

LD_LIBRARY_PATH="$LIBPEGHS_DIR/lib/shared${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
DYLD_FALLBACK_LIBRARY_PATH="$LIBPEGHS_DIR/lib/shared:$HOME/lib:/usr/local/lib:/usr/lib"
export LD_LIBRARY_PATH DYLD_FALLBACK_LIBRARY_PATH

if [ "${1:-}" = "--print" ]; then
  printf 'LD_LIBRARY_PATH=%s\nDYLD_FALLBACK_LIBRARY_PATH=%s\n' \
    "$LD_LIBRARY_PATH" "$DYLD_FALLBACK_LIBRARY_PATH"
fi
