#!/bin/sh
# Shared helpers for popular library sampling and execution (ADR 0133).

ALL_POPULAR_LANGS="haskell scala3 ocaml fsharp koka idris2"

validate_popular_lang() {
  case "$1" in
    haskell|scala3|ocaml|fsharp|koka|idris2) return 0 ;;
    *)
      echo "error: unknown language '$1' (expected one of: $ALL_POPULAR_LANGS)" >&2
      return 1
      ;;
  esac
}

random_seed_u32() {
  if [ -r /dev/urandom ] && command -v od >/dev/null 2>&1; then
    _rsu_val=$(od -An -tu4 -N4 /dev/urandom 2>/dev/null | tr -d ' \t\n')
    if [ -n "$_rsu_val" ]; then
      printf '%s\n' "$_rsu_val"
      return 0
    fi
  fi
  printf '%s%s\n' "$(date +%s)" "$$"
}

# Print selected "repo<TAB>commit" lines from manifest.
# Usage: select_popular_libs <manifest_path> <lang> <sample|full> [seed]
select_popular_libs() {
  _spl_manifest="$1"
  _spl_lang="$2"
  _spl_mode="$3"
  _spl_seed="${4-}"

  if [ ! -f "$_spl_manifest" ]; then
    echo "error: manifest not found: $_spl_manifest" >&2
    return 1
  fi

  if [ -z "$_spl_seed" ]; then
    _spl_seed=$(random_seed_u32)
  fi

  awk -F '\t' -v mode="$_spl_mode" -v seed_str="${_spl_seed}:${_spl_lang}" '
    function hash_str(s,   i, h, c, idx, chars) {
      chars = " !\"#$%&'\''()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~"
      h = 2166136261
      for (i = 1; i <= length(s); i++) {
        c = substr(s, i, 1)
        idx = index(chars, c)
        h = (h * 16777619 + idx) % 2147483647
      }
      if (h <= 0) h = 1
      return h
    }
    NR == 1 { next }
    NF >= 2 && $1 != "" {
      n++
      rows[n] = $1 "\t" $2
    }
    END {
      if (mode == "full") {
        for (i = 1; i <= n; i++) print rows[i]
      } else {
        limit = (n < 10) ? n : 10
        srand(hash_str(seed_str))
        for (i = n; i > 1; i--) {
          j = int(rand() * i) + 1
          tmp = rows[i]
          rows[i] = rows[j]
          rows[j] = tmp
        }
        for (i = 1; i <= limit; i++) print rows[i]
      }
    }
  ' "$_spl_manifest"
}

run_with_timeout() {
  _rwt_sec="$1"
  shift
  if command -v timeout >/dev/null 2>&1; then
    timeout "$_rwt_sec" "$@"
    return $?
  fi
  "$@" &
  _rwt_pid=$!
  (
    sleep "$_rwt_sec"
    kill -TERM "$_rwt_pid" 2>/dev/null || true
    sleep 1
    kill -KILL "$_rwt_pid" 2>/dev/null || true
  ) >/dev/null 2>&1 &
  _rwt_watcher=$!
  set +e
  wait "$_rwt_pid"
  _rwt_rc=$?
  set -e
  kill -TERM "$_rwt_watcher" 2>/dev/null || true
  wait "$_rwt_watcher" 2>/dev/null || true
  return "$_rwt_rc"
}
