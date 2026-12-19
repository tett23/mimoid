#!/bin/sh
# Automated tests for root ADR 0151 invariants I1, I3 (negative sorry gate), and I5.
set -eu

repo_root=$(CDPATH='' cd -- "$(dirname "$0")/.." && pwd)

# adr0151_i1_workflow_report_guards_and_permissions
ruby -ryaml - "$repo_root" <<'RB'
root = ARGV[0]
%w[budget-report.yml report-ci-failure.yml].each do |wf|
  path = File.join(root, '.github', 'workflows', wf)
  abort "FAIL adr0151_i1: missing #{wf}" unless File.exist?(path)
  data = YAML.safe_load(File.read(path), aliases: true)
  perms = data['permissions'] || {}
  allowed = { 'contents' => 'read', 'issues' => 'write', 'actions' => 'read' }
  abort "FAIL adr0151_i1: unexpected top-level permissions in #{wf}: #{perms.inspect}" unless perms == allowed
  text = File.read(path)
  abort "FAIL adr0151_i1: #{wf} missing cancelled guard" unless text.include?("conclusion != 'cancelled'")
  abort "FAIL adr0151_i1: #{wf} missing default_branch guard" unless text.include?('default_branch')
  abort "FAIL adr0151_i1: #{wf} must not run cargo build/test" if text =~ /\bcargo\s+(build|test|check)\b/
end
# Also check all workflow YAML files parse cleanly.
Dir.glob(File.join(root, '.github', 'workflows', '*.yml')).sort.each do |path|
  YAML.safe_load(File.read(path), aliases: true)
end
puts 'PASS adr0151_i1_workflow_report_guards_and_permissions'
RB

# adr0151_i3_formal_lean_and_tla_check_gate (negative sorry check without waiting on full Lean re-run)
tmp=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-test-adr0151.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bad-formal"
cat > "$tmp/bad-formal/Bad.lean" <<'LEAN'
theorem dummy : True := by
  sorry
LEAN
if sh "$repo_root/scripts/ci/check-formal.sh" --dir "$tmp/bad-formal" >/dev/null 2>&1; then
  echo "FAIL adr0151_i3_formal_lean_and_tla_check_gate: expected failure on sorry" >&2
  exit 1
fi
echo "PASS adr0151_i3_formal_lean_and_tla_check_gate"

# adr0151_i5_docs_tables_lean_lines_and_test_names
sh "$repo_root/scripts/ci/check-adr-tests.sh" "$repo_root"

# Negative test: broken table in docs/specifications.md must fail check-adr-tests.sh
mkdir -p "$tmp/bad-repo/docs"
cat > "$tmp/bad-repo/docs/specifications.md" <<'MD'
| モジュール | 作り |
| --- | --- |
| `Data.Text.Lazy` | foo |

interrupted prose

| `GHC.Exts` | bar |
MD
if sh "$repo_root/scripts/ci/check-adr-tests.sh" "$tmp/bad-repo" >/dev/null 2>&1; then
  echo "FAIL adr0151_i5_docs_tables_lean_lines_and_test_names: expected failure on broken table" >&2
  exit 1
fi
echo "PASS adr0151_i5_docs_tables_lean_lines_and_test_names"
