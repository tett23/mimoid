#!/bin/sh
# Classify changed paths on stdin: print "true" if Rust build/tests are needed,
# "false" if changes are documentation-only (ADR 0005, tett23/golem ADR 0009 / 0021).
set -eu

BUILD_DOCS=""
if [ "${1-}" = "--list" ]; then
  if [ -n "$BUILD_DOCS" ]; then
    printf '%s\n' $BUILD_DOCS
  fi
  exit 0
fi

is_build_input() {
  for bd in $BUILD_DOCS; do
    [ "$1" = "$bd" ] && return 0
  done
  return 1
}

files=0
while IFS= read -r path || [ -n "$path" ]; do
  [ -z "$path" ] && continue
  files=$((files + 1))

  if is_build_input "$path"; then
    printf 'true\n'
    exit 0
  fi

  case "$path" in
    README | README.* | CONTRIBUTING | CONTRIBUTING.* | LICENSE | LICENSE.*) ;;
    docs/?*) ;;
    */*)
      printf 'true\n'
      exit 0
      ;;
    *.md) ;;
    *)
      printf 'true\n'
      exit 0
      ;;
  esac
done

if [ "$files" -gt 0 ]; then
  printf 'false\n'
else
  printf 'true\n'
fi
