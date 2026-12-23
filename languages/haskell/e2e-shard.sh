#!/bin/sh
# Select the tests of one haskell-e2e CI shard, or of one of its lanes.
#   usage: e2e-shard.sh <shard> <count> < all tests, one `<target>::<test>` per line
#          e2e-shard.sh alone|paired < tests
#
# A shard runs its tests in two lanes at a time (e2e-run.sh), except the ones in `alone`. Those
# use several CPUs, much memory or a time limit, and run with nothing beside them. `alone` and
# `paired` print the tests of each kind.
#
# Each test goes to the shard with the least expected time so far, slowest test first. A test
# that runs alone holds both lanes, so it counts twice. Every shard runs this script on the same
# list, so each test runs in exactly one shard.
#
# The table holds the tests that take 15 seconds or more, in seconds: the larger of the
# ubuntu-latest and macos-15 times in the CI run of pull request 181 on 2026-12-23 (adr0182_i1:
# the slowest run of 2026-12-22, since it varies most; adr0196: its time on one macOS
# machine). The rows of adr0223, adr0226 and adr0230 are estimates from their times on macOS.
# Other tests count as 6 seconds, their mean. A missing or old entry only makes the shards
# less even.
set -eu

weights='
adr0182::adr0182_i1_i2_i3_native_run_stack 124
adr0184::adr0184_i8_unsupported_declarations_are_errors 85
adr0180::adr0180_i3_class_names_resolve_in_scope 69
adr0166::adr0166_i2_external_call_into_a_later_module_matches_haskell 60
adr0189::adr0189_i7_unsupported_syntax_is_an_error 60
adr0223::adr0223_a1_lazy_programs_match_ghc_1 60
adr0223::adr0223_a1_lazy_programs_match_ghc_2 60
adr0223::adr0223_a1_other_programs_match_ghc_1 50
adr0223::adr0223_a1_other_programs_match_ghc_2 50
adr0223::adr0223_a4_infix_programs_match_ghc_1 35
adr0223::adr0223_a4_infix_programs_match_ghc_2 35
adr0226::adr0226_i3_invalid_export_lists_are_errors 35
adr0230::adr0230_i1_order_of_synonyms_has_no_meaning 30
adr0189::adr0189_i1_flag_api_and_pragma_agree 59
adr0173::adr0173_i8_types_are_distinct 58
adr0183::adr0183_i1_nested_bang_patterns 50
adr0139::adr0139_i2_text_utf8_boundaries_and_operations 45
adr0175::adr0175_i1_generated_values_match_ghc 44
adr0175::adr0175_i1_long_generated_values_match_ghc 41
adr0187::adr0187_i1_local_tail_recursion_uses_constant_stack 41
adr0183::adr0183_a2_cases 33
adr0189::adr0189_i9_cpp_defines 33
adr0221::adr0221_i1_programs_match_ghc 33
adr0166::adr0166_i2_every_given_module_follows_the_dictionary_convention 29
adr0180::adr0180_i4_builtin_syntax_ignores_user_classes 29
adr0183::adr0183_i4_cpp_follows_the_target 29
adr0139::adr0139_i3_map_strict_reexports_and_new_functions 28
adr0183::adr0183_i10_numeric_literals 25
adr0193::adr0193_i1_i2_i3_exception_does_not_leak_into_next_call 25
adr0173::adr0173_i1_word8_and_int8_checksums_match_ghc_for_all_pairs 23
adr0175::adr0175_i8_overflow_stops_only_when_used 23
adr0182_lib::adr0182_i14_general_deep_code_in_library 23
adr0184::adr0184_a1_shared_library 23
adr0220::adr0220_i5_cycles_stop 23
adr0166::adr0166_i2_external_call_with_dictionary_matches_haskell 22
adr0178::adr0178_i1_i2_drop_unreachable_base_library_functions 21
e2e::adr0048_i5_existing_haskell_e2e_unchanged 20
adr0131::adr0131_i1_public_ffi_forces_non_pointfree_return_thunk 19
adr0135::adr0135_i1_natural_arithmetic_and_underflow_guard 19
adr0180::adr0180_i1_same_named_classes_are_distinct 19
adr0213::adr0213_i4_primitive_strings_reject_wide_characters 19
adr0173::adr0173_i1_operations_match_ghc 18
adr0189::adr0189_i8_defaults_are_unchanged 18
adr0143::adr0143_i1_i2_record_strict_field_forces_on_construction 17
adr0193::adr0193_i4_nested_exception_reaches_outer_call 17
adr0184::adr0184_a1_api_and_ffi_directory 16
adr0146::adr0146_i6_let_strict_preserves_purity_and_bang_semantics 15
adr0180::adr0180_i2_unimported_module_changes_nothing 15
adr0180::adr0180_i5_instance_symbols_are_unique 15
adr0183::adr0183_a2_record_synonym_update 15
adr0184::adr0184_i7_output_without_ffi_is_unchanged 15
adr0184::adr0184_i9_raw_addresses_round_trip 15
adr0196::adr0196_i4_output_before_a_failure_is_kept 15
'

# Prefixes of `<target>::<test>`.
alone='
adr0124::adr0124_a2_emet_parser_benchmark
adr0182::
adr0182_lib::
'

mark_alone() {
  awk -v alone="$(printf '%s' "$alone" | tr '\n' ' ')" '
    BEGIN { n = split(alone, prefix) }
    NF {
      a = 0
      for (i = 1; i <= n; i++) if (index($1, prefix[i]) == 1) a = 1
      print a, $1
    }
  '
}

case "$1" in
  alone) mark_alone | sed -n 's/^1 //p'; exit ;;
  paired) mark_alone | sed -n 's/^0 //p'; exit ;;
esac

shard=$1
count=$2

{
  printf '%s' "$weights"
  printf '%s\n' '--'
  mark_alone
} | awk '
  $0 == "--" { tests = 1; next }
  NF == 0 { next }
  !tests { weight[$1] = $2; next }
  { print (($2 in weight) ? weight[$2] : 6) * ($1 + 1), $2 }
' | LC_ALL=C sort -k1,1nr -k2,2 | awk -v shard="$shard" -v count="$count" '
  {
    best = 0
    for (s = 1; s < count; s++) if (load[s] + 0 < load[best] + 0) best = s
    load[best] += $1
    if (best == shard) print $2
  }
' | LC_ALL=C sort
