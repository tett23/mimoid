#!/bin/sh
# Verify Lean 4 proofs under formal/ (zero sorry/admit/sorryAx in code) and optionally run TLC (ADR 0151 I3).
set -eu

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
formal_dir="$repo_root/formal"
run_tla=0

while [ "$#" -gt 0 ]; do
  case "$1" in
    --dir)
      [ "$#" -ge 2 ] || { echo "usage: $0 [--dir DIR] [--tla]" >&2; exit 2; }
      formal_dir=$2
      shift 2
      ;;
    --tla)
      run_tla=1
      shift
      ;;
    *)
      echo "usage: $0 [--dir DIR] [--tla]" >&2
      exit 2
      ;;
  esac
done

[ -d "$formal_dir" ] || { echo "check-formal: directory not found: $formal_dir" >&2; exit 1; }

lean_files=$(find "$formal_dir" -maxdepth 1 -type f -name '*.lean' | LC_ALL=C sort)
[ -n "$lean_files" ] || { echo "check-formal: no .lean files found in $formal_dir" >&2; exit 1; }

python3 - "$formal_dir" <<'PY'
import pathlib, re, sys

formal_dir = pathlib.Path(sys.argv[1])
forbidden = re.compile(r'\b(sorry|admit|sorryAx)\b')

def strip_lean_comments(text: str) -> str:
    out = []
    i = 0
    n = len(text)
    block_depth = 0
    in_str = False
    while i < n:
        ch = text[i]
        nxt = text[i + 1] if i + 1 < n else ''
        if in_str:
            if ch == '\\' and i + 1 < n:
                i += 2
                continue
            if ch == '"':
                in_str = False
            elif ch == '\n':
                out.append('\n')
            i += 1
            continue
        if block_depth > 0:
            if ch == '/' and nxt == '-':
                block_depth += 1
                i += 2
                continue
            if ch == '-' and nxt == '/':
                block_depth -= 1
                i += 2
                continue
            if ch == '\n':
                out.append('\n')
            i += 1
            continue
        if ch == '-' and nxt == '-':
            while i < n and text[i] != '\n':
                i += 1
            continue
        if ch == '/' and nxt == '-':
            block_depth = 1
            i += 2
            continue
        if ch == '"':
            in_str = True
            i += 1
            continue
        out.append(ch)
        i += 1
    return ''.join(out)

errors = []
for p in sorted(formal_dir.glob('*.lean')):
    stripped = strip_lean_comments(p.read_text(encoding='utf-8'))
    for lineno, line in enumerate(stripped.splitlines(), 1):
        m = forbidden.search(line)
        if m:
            errors.append(f"{p}:{lineno}: forbidden token '{m.group(1)}'")

if errors:
    for e in errors:
        print(f"check-formal: {e}", file=sys.stderr)
    sys.exit(1)
print(f"check-formal: zero sorry/admit/sorryAx in {len(list(formal_dir.glob('*.lean')))} .lean file(s)")
PY

for f in $lean_files; do
  echo "check-formal: lean $f"
  lean "$f"
done

if [ "$run_tla" -eq 1 ]; then
  jar="${TLA2TOOLS_JAR:-}"
  if [ -z "$jar" ] || [ ! -f "$jar" ]; then
    echo "check-formal: --tla requires TLA2TOOLS_JAR pointing to tla2tools.jar" >&2
    exit 1
  fi
  (
    cd "$formal_dir"
    # check-threads-model.sh checks HaskellThreads (ADR 0475).
    java -jar "$jar" -cleanup -workers 1 -config MultithreadedRcAndThunk.cfg MultithreadedRcAndThunk.tla
  )
fi
