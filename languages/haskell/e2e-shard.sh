#!/bin/sh
# Select the tests of one haskell-e2e CI shard, or of one of its lanes.
#   usage: e2e-shard.sh <shard> <count> < all tests, one `<target>::<test>` per line
#          e2e-shard.sh alone|paired|darwin < tests
#
# A shard runs its tests in two lanes at a time (e2e-run.sh), except the ones in `alone`. Those
# use several CPUs, much memory or a time limit, and run with nothing beside them. `alone` and
# `paired` print the tests of each kind. `darwin` selects the Darwin-native and ABI representative
# subset run in <= 2 macos-15 shards on PR CI (ADR 0480); `ubuntu-latest` runs all 32 shards and
# nightly.yml runs all tests on macos-15.
#
# Each test goes to the shard with the least expected time so far, slowest test first. A test
# that runs alone holds both lanes, so it counts twice. Every shard runs this script on the same
# list, so each test runs in exactly one shard.
#
# The table holds the tests that take 8 seconds or more, in seconds: the longest of their times on
# ubuntu-latest and macos-15 in the CI runs 53179401799 (c51f3b3b) and 53156740534 (95e549f0) of
# 2027-01-01. The rows of adr0250_turns are the ubuntu-latest times of run 53202051040.
# Other tests count as 3 seconds, their mean. A missing or old entry only makes the shards less
# even. To measure anew, take the time of each `test ... ok` line in the logs of the jobs, less
# that of the line before it in the same lane.
set -eu

weights='
adr0197::adr0197_i10_trees_decode_to_what_the_grammar_reads 133
adr0202::adr0202_i4_matches_time_and_fixed 88
adr0193::adr0193_i1_i2_i3_exception_does_not_leak_into_next_call 86
adr0219::adr0219_i4_long_lists 78
adr0197::adr0197_i10_trees_match_the_sources 68
adr0198::adr0198_i9_frontend_sees_one_representation 67
adr0257::adr0257_i2_a_tree_of_the_other_text_is_not_used 61
adr0197::adr0197_i6_every_character 57
adr0203::adr0203_i1_matches_base 56
adr0257::adr0257_i4_second_trees_exist_only_where_the_texts_differ 56
adr0199::adr0199_i3_modules_match_ghc 55
adr0198::adr0198_a2_names_have_the_types_of_ghc 54
adr0219::adr0219_i4_long_list_of_calls 53
adr0199::adr0199_a1_programs_match_ghc_1 51
adr0300::adr0300_i1_annotations_bring_type_variables_into_scope 51
adr0301::adr0301_i1_i4_calls_from_the_host 51
adr0166::adr0166_i2_external_call_into_a_later_module_matches_haskell 45
adr0199::adr0199_a1_programs_match_ghc_2 45
adr0270::adr0270_i1_i2_synonyms_match_ghc 45
adr0199::adr0199_a1_programs_match_ghc_3 43
adr0199::adr0199_a1_programs_match_ghc_4 43
adr0210::adr0210_i1_fundep_programs_match_ghc 43
adr0267::adr0267_i3_exported_values_match_ghc 43
adr0283::adr0283_i2_every_library_body_compiles 43
adr0189::adr0189_i1_flag_api_and_pragma_agree 42
adr0197_read::adr0197_i7_read_matches_ghc 42
adr0301::adr0301_i1_metering_matches_host 42
adr0301::adr0301_i3_host_mode_is_unchanged 42
adr0188::adr0188_i6_literals_below_the_range_are_errors 41
adr0199::adr0199_a2_types_match_ghc 41
adr0188::adr0188_i6_literals_above_the_range_are_errors 40
adr0193::adr0193_i4_nested_exception_reaches_outer_call 40
adr0194::adr0194_i3_nested_call_from_host_callback 40
adr0194::adr0194_i2_i4_sequential_calls_from_many_threads 39
adr0301::adr0301_i5_no_new_imports 39
adr0188::adr0188_i6_literals_with_a_huge_exponent_are_errors 37
adr0194::adr0194_i1_concurrent_calls_abort_with_message 36
adr0219::adr0219_i4_elements_are_delayed 36
adr0221::adr0221_i9_generic 35
adr0214::adr0214_i1_values_match_ghc 34
adr0223::adr0223_a1_other_programs_match_ghc_1 33
adr0288::adr0288_i1_views_in_bindings_use_outer_names 33
adr0223::adr0223_a1_other_programs_match_ghc_2 32
adr0205::adr0205_i1_unboxed_and_mutable_arrays_match_array 30
adr0301::adr0301_i4_no_frame_is_left 30
adr0253::adr0253_a2_package_forms 29
adr0207::adr0207_i5_instances_round_trip 28
adr0175::adr0175_i4_literals_beyond_the_range_are_rejected 27
adr0301::adr0301_i1_i4_heap_limit_and_reset 27
adr0221_places::adr0221_a1_errors_name_the_place 26
adr0194::adr0194_i1_multithread_mode_allows_concurrent_calls 25
adr0198::adr0198_i10_chunk_sizes 25
adr0275::adr0275_i1_updates_change_types 25
adr0283::adr0283_i1_used_bodies_give_the_same_core 25
adr0179::adr0179_i1_i2_i4_exports_and_declared_constructors 24
adr0250_turns::adr0250_a4_threads_work_when_every_safepoint_yields 24
adr0198::adr0198_a1_programs_2 23
adr0301::adr0301_i1_i2_deep_programs_match_ghc 23
adr0139::adr0139_i3_map_strict_reexports_and_new_functions 22
adr0184::adr0184_a1_shared_library 22
adr0193::adr0193_i1_earlier_limit_error_is_kept 22
adr0198::adr0198_a1_programs_3 22
adr0204::adr0204_i7_exts_operations 22
adr0221::adr0221_i7_derived_contexts 22
adr0272::adr0272_i1_names_are_defined_once 22
adr0199::adr0199_i2_i3_matches_containers 21
adr0210::adr0210_i1_default_signature_programs_match_ghc 21
adr0183::adr0183_a2_overloaded_lists 20
adr0196::adr0197_i11_standard_input_matches_ghc 20
adr0201::adr0201_i3_matches_transformers 20
adr0200::adr0200_a1_programs_match_ghc 19
adr0183::adr0183_i11_equality_constraints 18
adr0198::adr0198_a1_programs_4 18
adr0203::adr0203_i1_table_matches_base 18
adr0206::adr0206_i1_matches_vector 18
adr0221::adr0221_i8_newtype_deriving 18
adr0223::adr0223_a1_lazy_programs_match_ghc_1 18
adr0270::adr0270_i4_definition_order_does_not_matter 18
adr0131::adr0131_i1_public_ffi_forces_non_pointfree_return_thunk 17
adr0197::adr0197_i2_library_fixities_match_ghc 17
adr0198::adr0198_a1_programs_1 17
adr0198::adr0198_i6_every_character 17
adr0204::adr0204_i8_calculator_with_and_without_ghc_tables 17
adr0223::adr0223_a1_lazy_programs_match_ghc_2 17
adr0166::adr0166_i2_external_call_with_dictionary_matches_haskell 16
adr0198::adr0198_i5_lazy_chunks 16
adr0203::adr0203_i3_error_messages 16
adr0210::adr0210_i2_instance_order_does_not_matter 16
adr0198::adr0198_i3_strict_functions 15
adr0198::adr0198_i4_chunk_boundaries 15
adr0205::adr0205_i1_matches_base 15
adr0205::adr0205_i5_element_types_round_trip 15
adr0221::adr0221_i1_programs_match_ghc 15
adr0221::adr0221_i7_standalone_deriving 15
adr0250_turns::adr0250_i10_exceptions_leave_nothing_undone 15
adr0257::adr0257_a2_reading_the_trees_is_faster_than_parsing 15
adr0272::adr0272_i3_the_base_library_has_no_duplicates 15
adr0280::adr0280_i1_nested_nan_matches_ghc 15
adr0283::adr0283_i1_all_instances_are_kept_on_request 15
adr0288::adr0288_i2_views_without_parentheses 15
adr0166::adr0166_i2_every_given_module_follows_the_dictionary_convention 14
adr0180::adr0180_i3_class_names_resolve_in_scope 14
adr0184::adr0184_i8_unsupported_declarations_are_errors 14
adr0186::adr0186_i4_records_shows_and_monads_are_unchanged 14
adr0202::adr0202_i5_the_clock_is_not_public 14
adr0211::adr0211_i4_loaded_modules 14
adr0290::adr0290_i1_every_stage_names_the_file 14
adr0301::adr0301_i1_i4_local_cells_and_cycles 14
adr0153::adr0153_i4_map_functor_foldable_traversable_order 13
adr0182_lib::adr0182_i14_general_deep_code_in_library 13
adr0189::adr0189_i7_unsupported_syntax_is_an_error 13
adr0214::adr0214_i3_listed_instances_compile 13
adr0223::adr0223_a4_infix_programs_match_ghc_2 13
adr0139::adr0139_i2_text_utf8_boundaries_and_operations 12
adr0183::adr0183_a2_type_level_literals 12
adr0183::adr0183_i1_nested_bang_patterns 12
adr0183::adr0183_i5_derived_functor_foldable_traversable 12
adr0190::adr0190_i8_uncaught_exceptions_set_the_exit_code 12
adr0201::adr0201_i7_specialized_versions_agree 12
adr0202::adr0202_i3_derived_ix 12
adr0204::adr0204_i3_macro_arguments_match_ghc 12
adr0216::adr0216_i9_i10_programs_without_threads_have_no_lock 12
adr0240::adr0240_i1_i2_library_without_main_keeps_every_instance 12
adr0250_turns::adr0250_i8_library_updates_are_not_split 12
adr0283::adr0283_i1_programs_run 12
adr0183::adr0183_i7_quantified_arguments_and_fields 11
adr0198::adr0198_i7_decoders 11
adr0199::adr0199_i7_operator_pattern_synonyms 11
adr0211::adr0211_i3_deepseq_order 11
adr0223::adr0223_a4_infix_programs_match_ghc_1 11
adr0258::adr0258_i5_negative_and_huge_lengths 11
adr0270::adr0270_i5_exported_synonyms_work_at_two_types 11
e2e::adr0048_i5_existing_haskell_e2e_unchanged 11
adr0153::adr0153_i6_map_strict_bang_operator 10
adr0173::adr0173_i1_word8_and_int8_checksums_match_ghc_for_all_pairs 10
adr0173::adr0173_i8_types_are_distinct 10
adr0183::adr0183_a2_cases 10
adr0186::adr0186_i1_a_newtype_has_one_constructor_with_one_field 10
adr0189::adr0189_i9_cpp_defines 10
adr0198::adr0198_i9_only_the_library_sees_the_parts 10
adr0204::adr0204_i1_newlines_inside_braces 10
adr0205::adr0205_i1_arrays_can_be_read 10
adr0207::adr0207_i6_missing_methods_are_errors 10
adr0217::adr0217_i2_functions_are_close_to_ghc 10
adr0217::adr0217_i4_show_and_read 10
adr0236::adr0236_i1_unknown_import_names_are_errors 10
adr0240::adr0240_i1_i3_program_lists_only_defined_instances 10
adr0291::adr0291_i2_number_and_order_do_not_depend_on_optimization 10
adr0135::adr0135_i1_sequence_graph_map_and_arrays 9
adr0156::adr0156_i3_empty_exports_applies_signature_wrapper 9
adr0173::adr0173_i1_operations_match_ghc 9
adr0173::adr0173_i3_values_stay_normalized 9
adr0175::adr0175_i1_generated_values_match_ghc 9
adr0180::adr0180_i4_builtin_syntax_ignores_user_classes 9
adr0183::adr0183_i6_type_application_order 9
adr0197_read::adr0197_a4_only_programs_that_read_load_the_parsers 9
adr0202::adr0202_i1_exponent_without_point 9
adr0203::adr0203_i1_text_arguments 9
adr0203::adr0203_i2_printf_in_do 9
adr0207::adr0207_i1_do_without_monad 9
adr0210::adr0210_i1_errors_name_the_place 9
adr0226::adr0226_i3_invalid_export_lists_are_errors 9
adr0272::adr0272_i2_equations_are_contiguous 9
adr0300::adr0300_i3_variables_stand_for_any_type 9
adr0126::adr0126_i3_builder_cbor_primitives 8
adr0139::adr0139_i4_set_char_list_and_bytestring_pure 8
adr0153::adr0153_i5_map_maybe_empty_drop_all_partial 8
adr0184::adr0184_i7_output_without_ffi_is_unchanged 8
adr0188::adr0188_i7_show_read_enum_and_read_float 8
adr0197_read::adr0197_i7_read_show_round_trip 8
adr0199::adr0199_i1_lazy_and_strict_values 8
adr0202::adr0202_i4_pattern_builder_with_fewer_arguments 8
adr0207::adr0207_i4_put_matches_binary 8
adr0219::adr0219_i1_long_strings 8
adr0237::adr0237_i1_loops_do_not_use_stack 8
adr0253::adr0253_i1_round_trip_through_any 8
adr0253::adr0253_i2_newtypes_and_phantoms 8
'

# Prefixes of `<target>::<test>`.
alone='
adr0124::adr0124_a2_emet_parser_benchmark
adr0182::
adr0182_lib::
'

# Prefixes of `<target>::<test>` for Darwin-native and ABI representative CI shards (ADR 0480).
darwin_native='
adr0131::
adr0146::
adr0184::
adr0194::
adr0196::adr0196_i9_arguments_round_trip_to_paths
adr0214_clock::
adr0216::
adr0340_foreign_c::
adr0353_storable::
e2e::adr0048_i5_existing_haskell_e2e_unchanged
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

filter_darwin() {
  awk -v pat="$(printf '%s' "$darwin_native" | tr '\n' ' ')" '
    BEGIN { n = split(pat, prefix) }
    NF {
      for (i = 1; i <= n; i++) {
        if (index($1, prefix[i]) == 1) {
          print $1
          found++
          break
        }
      }
    }
    END { if (found + 0 == 0) exit 1 }
  ' | LC_ALL=C sort
}

case "${1:-}" in
  alone) mark_alone | sed -n 's/^1 //p'; exit ;;
  paired) mark_alone | sed -n 's/^0 //p'; exit ;;
  darwin) filter_darwin; exit ;;
esac

if [ "$#" -ne 2 ]; then
  echo "usage: e2e-shard.sh <shard> <count> | alone | paired | darwin" >&2
  exit 2
fi

shard=$1
count=$2
case "$count" in
  ''|*[!0-9]*) echo "error: invalid shard count '$count'" >&2; exit 2 ;;
esac
case "$shard" in
  ''|*[!0-9]*) echo "error: invalid shard '$shard'" >&2; exit 2 ;;
esac
if [ "$count" -lt 1 ] || [ "$shard" -ge "$count" ]; then
  echo "error: shard $shard out of range 0..$((count - 1))" >&2
  exit 2
fi

input_tests=$(cat)
if [ -z "$(printf '%s' "$input_tests" | tr -d ' \t\r\n')" ]; then
  echo "error: empty test set for e2e-shard.sh" >&2
  exit 1
fi

{
  printf '%s' "$weights"
  printf '%s\n' '--'
  printf '%s\n' "$input_tests" | mark_alone
} | awk '
  $0 == "--" { tests = 1; next }
  NF == 0 { next }
  !tests { weight[$1] = $2; next }
  { print (($2 in weight) ? weight[$2] : 3) * ($1 + 1), $2 }
' | LC_ALL=C sort -k1,1nr -k2,2 | awk -v shard="$shard" -v count="$count" '
  {
    best = 0
    for (s = 1; s < count; s++) if (load[s] + 0 < load[best] + 0) best = s
    load[best] += $1
    if (best == shard) print $2
  }
' | LC_ALL=C sort
