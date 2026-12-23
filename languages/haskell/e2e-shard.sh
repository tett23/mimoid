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
# ubuntu-latest and macos-15 means over CI runs 51151482518, 51158821174, 51172182619 and
# 51172940614 of 2026-12-22 (adr0173: the last one only; adr0182_i1: the slowest run, since it
# varies most; adr0174: estimated from its CPU time against adr0152_i1 and adr0169_i1 on one
# machine). The rows of adr0175 are estimates: CPU times on macOS, divided by the ratio of three
# adr0135 and adr0173 tests to this table. The rows of adr0193 and adr0213 are from the macos-15
# job of CI run 51273890015. The rows of adr0183 and adr0221 are estimates from the numbers of
# their programs. Other tests count as 7 seconds, their mean. A missing
# or old entry only makes the shards less even.
set -eu

weights='
adr0182::adr0182_i1_i2_i3_native_run_stack 124
adr0180::adr0180_i3_class_names_resolve_in_scope 80
adr0139::adr0139_i2_text_utf8_boundaries_and_operations 62
adr0139::adr0139_i3_map_strict_reexports_and_new_functions 56
adr0180::adr0180_i4_builtin_syntax_ignores_user_classes 49
adr0189::adr0189_i7_unsupported_syntax_is_an_error 45
adr0183::adr0183_i1_nested_bang_patterns 45
adr0173::adr0173_i8_types_are_distinct 45
adr0175::adr0175_i8_overflow_stops_only_when_used 45
adr0175::adr0175_i1_long_generated_values_match_ghc 45
adr0183::adr0183_a2_cases 40
adr0146::adr0146_i6_let_strict_preserves_purity_and_bang_semantics 39
adr0189::adr0189_i9_cpp_defines 38
adr0166::adr0166_i2_external_call_into_a_later_module_matches_haskell 38
adr0187::adr0187_i1_local_tail_recursion_uses_constant_stack 36
adr0187::adr0187_i2_local_functions_match_closures 35
adr0173::adr0173_i1_word8_and_int8_checksums_match_ghc_for_all_pairs 33
adr0180::adr0180_i1_same_named_classes_are_distinct 30
adr0193::adr0193_i1_i2_i3_exception_does_not_leak_into_next_call 30
adr0180::adr0180_i5_instance_symbols_are_unique 29
e2e::adr0048_i5_existing_haskell_e2e_unchanged 29
adr0182_lib::adr0182_i14_general_deep_code_in_library 28
adr0180::adr0180_i2_unimported_module_changes_nothing 28
adr0135::adr0135_i1_natural_arithmetic_and_underflow_guard 28
adr0143::adr0143_i1_i2_record_strict_field_forces_on_construction 27
adr0175::adr0175_i1_generated_values_match_ghc 27
adr0221::adr0221_i1_programs_match_ghc 26
adr0173::adr0173_i11_int_programs_are_unchanged 25
adr0183::adr0183_i10_numeric_literals 25
adr0189::adr0189_i1_flag_api_and_pragma_agree 24
adr0173::adr0173_i1_operations_match_ghc 23
adr0153::adr0153_i1_i2_prelude_traverse_no_cycle_or_clash 22
e2e::adr0060_i1_i2_haskell_module_reexport_runs 22
adr0143::adr0143_i1_i2_dotted_module_record_strict_field_forces 21
adr0157::adr0157_i4_seq_preserves_eval_order_and_bottom 21
adr0183::adr0183_i3_strict_data 20
adr0166::adr0166_i2_every_given_module_follows_the_dictionary_convention 20
adr0152::adr0152_i1_i2_i3_tuple_eq_ord_4_to_15 19
adr0153::adr0153_i5_map_maybe_empty_drop_all_partial 19
adr0173::adr0173_i7_enum_errors_and_ix_match_ghc 18
adr0173::adr0173_i5_literals_and_patterns_wrap 17
adr0175::adr0175_a3_valid_hex_of_peg_hs 17
adr0153::adr0153_i4_map_functor_foldable_traversable_order 16
adr0126::adr0126_i3_builder_cbor_primitives 16
adr0157::adr0157_i3_i4_a2_a3_strict_text_and_seq_loops 16
adr0146::adr0146_i1_i2_i3_i4_i7_shared_unique_reuse_and_thunk_soundness 16
adr0153::adr0153_i7_text_map_empty_and_multibyte 16
adr0173::adr0173_i2_double_conversions_round_once_and_wrap 16
adr0169::adr0169_i1_float_operations_round_once 16
adr0174::adr0174_i1_haskell_lazy_fields_match_literal_patterns 16
e2e::adr0049_i3_overloaded_strings_and_coerce 15
adr0152::adr0152_i1_i2_i3_a2_labels_5tuple_set 15
e2e::adr0049_i3_lazy_text_builder_and_uarray 15
adr0213::adr0213_i4_primitive_strings_reject_wide_characters 16
adr0175::adr0175_i9_natural_never_goes_negative 15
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
  { print (($2 in weight) ? weight[$2] : 7) * ($1 + 1), $2 }
' | LC_ALL=C sort -k1,1nr -k2,2 | awk -v shard="$shard" -v count="$count" '
  {
    best = 0
    for (s = 1; s < count; s++) if (load[s] + 0 < load[best] + 0) best = s
    load[best] += $1
    if (best == shard) print $2
  }
' | LC_ALL=C sort
