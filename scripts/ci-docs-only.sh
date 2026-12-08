#!/bin/sh
# ADR 0001: classify whether every changed path on stdin is documentation-only.
# Outputs "true" when at least one path is given and every path is
# documentation (and not listed as a build/test input), "false" otherwise.
set -eu

# Paths under docs/ that are inputs to builds or tests must trigger Rust CI.
is_build_input() {
  case "$1" in
    *) return 1 ;;
  esac
}

files=0
while IFS= read -r path || [ -n "$path" ]; do
  [ -z "$path" ] && continue
  files=$((files + 1))

  if is_build_input "$path"; then
    printf 'false\n'
    exit 0
  fi

  case "$path" in
    README | README.* | CONTRIBUTING | CONTRIBUTING.* | LICENSE | LICENSE.*) ;;
    docs/?*) ;;
    *)
      printf 'false\n'
      exit 0
      ;;
  esac
done

if [ "$files" -gt 0 ]; then
  printf 'true\n'
else
  printf 'false\n'
fi
