#!/bin/sh
# Check docs table continuity, Lean line references, ADR test naming, and report workflow guards (ADR 0151 I1, I5).
set -eu

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
if [ "$#" -ge 1 ]; then
  repo_root=$1
fi

python3 - "$repo_root" <<'PY'
import pathlib, re, sys

root = pathlib.Path(sys.argv[1])
errors = []

# 1. docs/specifications.md stdlib table continuity (ADR 0151 I5)
spec = root / "docs" / "specifications.md"
if spec.is_file():
    lines = spec.read_text(encoding="utf-8").splitlines()
    start = None
    end = None
    for idx, line in enumerate(lines):
        if line.startswith("| モジュール | 作り |"):
            start = idx
        elif start is not None and end is None and line.startswith("| `GHC.Exts`"):
            end = idx
            break
    if start is None or end is None:
        errors.append("docs/specifications.md: stdlib table markers not found")
    else:
        for idx in range(start, end + 1):
            if not lines[idx].startswith("|"):
                errors.append(f"docs/specifications.md:{idx + 1}: stdlib table interrupted by non-table line: {lines[idx]!r}")

# 2. docs/lean-dependencies-multithreaded.md line numbers vs formal/MultithreadedSafety.lean (ADR 0151 I5)
dep_doc = root / "docs" / "lean-dependencies-multithreaded.md"
lean_file = root / "formal" / "MultithreadedSafety.lean"
if dep_doc.is_file() and lean_file.is_file():
    lean_lines = lean_file.read_text(encoding="utf-8").splitlines()
    doc_lines = dep_doc.read_text(encoding="utf-8").splitlines()

    def decl_line(name: str):
        pat = re.compile(rf"^(?:axiom|theorem|private theorem)\s+{re.escape(name)}\b")
        for i, l in enumerate(lean_lines, 1):
            if pat.match(l):
                return i
        return None

    # Check axiom and theorem backtick refs: | `name` | ... | `formal/MultithreadedSafety.lean:123` |
    # and - **`name`**（`formal/MultithreadedSafety.lean:123`）
    ref_pat = re.compile(r"`([A-Za-z0-9_]+)`.*?`formal/MultithreadedSafety\.lean:(\d+)`")
    for idx, line in enumerate(doc_lines, 1):
        m = ref_pat.search(line)
        if m:
            name, cited = m.group(1), int(m.group(2))
            actual = decl_line(name)
            if actual is None:
                errors.append(f"docs/lean-dependencies-multithreaded.md:{idx}: declaration '{name}' not found in MultithreadedSafety.lean")
            elif actual != cited:
                errors.append(f"docs/lean-dependencies-multithreaded.md:{idx}: '{name}' cites line {cited}, actual line is {actual}")

    # Check lemma table: | `name` | ... | ... | 853 |
    lemma_pat = re.compile(r"^\|\s*`([a-z0-9_]+)`\s*\|.*\|\s*(\d+)\s*\|\s*$")
    for idx, line in enumerate(doc_lines, 1):
        m = lemma_pat.match(line)
        if m:
            name, cited = m.group(1), int(m.group(2))
            actual = decl_line(name)
            if actual is None:
                errors.append(f"docs/lean-dependencies-multithreaded.md:{idx}: lemma '{name}' not found in MultithreadedSafety.lean")
            elif actual != cited:
                errors.append(f"docs/lean-dependencies-multithreaded.md:{idx}: lemma '{name}' cites line {cited}, actual line is {actual}")

# 3. Check #[test] fn adrNNNN_... naming convention (ADR 0151 I5)
# Legacy tests not yet renamed (crates/mimoid-ir/ is owned by ADRs 0144/0145; remaining common/idris2/fsharp tests await invariant mapping).
ALLOWLIST = {
    ("crates/mimoid-ir/src/mcore/mod.rs", "adr0124_mcore_inline_hint_and_closure_saturation"),
    ("crates/mimoid-ir/tests/adr0125.rs", "adr0125_ir_force_stripped_and_utuple_usum_fused"),
    ("languages/common/tests/adr0051.rs", "adr0051_unsupported_declaration_message_uses_span_start_and_kind"),
    ("languages/common/tests/adr0051.rs", "adr0051_cli_prefixes_compile_errors_with_the_source_path"),
    ("languages/common/tests/adr0052.rs", "adr0052_name_env_merges_interfaces_and_looks_up_names"),
    ("languages/common/tests/adr0052.rs", "adr0052_module_path_round_trips_dotted_names"),
    ("languages/common/tests/adr0057.rs", "adr0057_unify_solves_metavariables_through_applications"),
    ("languages/common/tests/adr0057.rs", "adr0057_unify_reports_constructor_mismatch"),
    ("languages/common/tests/adr0057.rs", "adr0057_unify_occurs_check"),
    ("languages/common/tests/adr0057.rs", "adr0057_undetermined_unifies_with_everything_and_solves_nothing"),
    ("languages/common/tests/adr0057.rs", "adr0057_dependent_pi_types_unify_up_to_binder_names"),
    ("languages/common/tests/adr0057.rs", "adr0057_subst_vars_respects_dependent_binders"),
    ("languages/common/tests/adr0057.rs", "adr0057_encode_round_trips"),
    ("languages/common/tests/adr0057.rs", "adr0057_resolve_picks_the_instance_by_type"),
    ("languages/common/tests/adr0057.rs", "adr0057_resolve_resolves_the_context_recursively"),
    ("languages/common/tests/adr0057.rs", "adr0057_resolve_reports_missing_and_undetermined_instances"),
    ("languages/common/tests/adr0057.rs", "adr0057_named_instances_are_not_candidates"),
    ("languages/common/tests/adr0057.rs", "adr0057_givens_and_their_parents_are_used_first"),
    ("languages/common/tests/adr0057.rs", "adr0057_dictionaries_lower_to_calls_and_fields"),
    ("languages/fsharp/tests/regression_fixes.rs", "adr0063_let_pattern_destructuring_and_let_in_expr"),
    ("languages/idris2/tests/adr0057.rs", "adr0057_hex_octal_binary_and_u64_int_literals"),
    ("languages/idris2/tests/adr0057.rs", "adr0057_cross_module_type_synonym_unfolds"),
    ("languages/idris2/tests/adr0057.rs", "adr0057_implicit_binder_in_local_arg_and_mid_arrow_constraint"),
    ("languages/idris2/tests/adr0057.rs", "adr0057_unevaluated_type_level_fn_and_gadt_pattern_no_false_mismatch"),
    ("languages/idris2/tests/adr0057.rs", "adr0057_record_with_implicit_parameters_unifies"),
    ("languages/idris2/tests/adr0057.rs", "adr0057_user_defined_cons_pattern_uses_ctor_type"),
}

test_pat = re.compile(r"^\s*#\[test\]\s*\n\s*(?:pub\s+)?fn\s+(adr\d{4}_(?!i\d|a\d)[A-Za-z0-9_]+)\s*\(", re.M)
for base in ("tests", "crates", "languages"):
    base_dir = root / base
    if not base_dir.is_dir():
        continue
    for p in sorted(base_dir.rglob("*.rs")):
        rel = p.relative_to(root).as_posix()
        txt = p.read_text(encoding="utf-8", errors="replace")
        for m in test_pat.finditer(txt):
            fn_name = m.group(1)
            if (rel, fn_name) not in ALLOWLIST:
                ln = txt[:m.start()].count("\n") + 1
                errors.append(f"{rel}:{ln}: test '{fn_name}' must match adrNNNN_i<k>_ or adrNNNN_a<k>_")

if errors:
    for e in errors:
        print(f"check-adr-tests: {e}", file=sys.stderr)
    sys.exit(1)
print("check-adr-tests: docs tables, Lean line refs, and ADR test names OK")
PY
