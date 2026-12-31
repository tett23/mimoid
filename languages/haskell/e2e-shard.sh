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
# ubuntu-latest and macos-15 times in the CI run of main on 2026-12-23 (139ffab), and of the
# ubuntu-latest time in the CI run of 034aff3 on 2026-12-25. The rows of adr0186, adr0188, adr0197,
# adr0198, adr0199, adr0200, adr0202, adr0204, adr0205, adr0210, adr0212, adr0214, adr0221_solver,
# adr0237, adr0267, adr0270, adr0283, adr0297 and main_type have the later time only. A test that
# no run timed keeps its older time, and adr0182_i1 keeps its slowest one, since it varies most.
# Rows that took longer on ubuntu-latest in the CI run of 576c545 on 2026-12-25 have that time.
# The rows of adr0272, adr0196 (but i4), adr0201 and adr0300 are estimates from macOS, and the three adr0188_i6 rows share the time that they took as one test.
# Rows that took longer in the CI run of 2fa9327 on 2026-12-25 have that time. The rows of
# adr0197_i10 are that time, divided when the test was.
# The rows of adr0199 (but i2_i3) and adr0198_i9_frontend are estimates from a run of whole files.
# The adr0186_i4 weight comes from the macOS CI run of 9cac53c5 (16.78 seconds).
# The CI run of fb775e0 on 2026-12-26 measured adr0301_i1_i4 at 55.43 seconds and
# adr0173_i8 at 8.54 seconds on macOS. The latter retains a conservative 55-second weight.
# The CI run of e8e7168 on 2026-12-26 measured adr0203_i1_matches_base at 85.82 seconds
# and adr0219_i4_long_lists at 93.64 seconds on macOS. Their weights include room for
# variation between runners.
# Other tests count as 6 seconds, their mean. A missing or old entry only makes the shards less
# even.
# The macOS runs of shard 21 on 2026-12-30 measured these tests at up to 34.05, 19.96, 63.27,
# and 73.61 seconds. Use their rounded weights when splitting a shard into two lanes, while
# retaining the existing shard assignment across the 28 macOS and 32 Ubuntu jobs.
set -eu

weights='
adr0206::adr0206_i1_matches_vector 18
adr0203::adr0203_i3_error_messages 18
adr0193::adr0193_i1_earlier_limit_error_is_kept 21
adr0194::adr0194_i1_multithread_mode_allows_concurrent_calls 22
adr0197_read::adr0197_i7_read_matches_ghc 30
adr0288::adr0288_i1_views_in_bindings_use_outer_names 33
adr0194::adr0194_i3_nested_call_from_host_callback 35
adr0202::adr0202_i4_matches_time_and_fixed 89
adr0202::adr0202_i4_names_have_the_types_of_ghc 40
adr0207::adr0207_i3_get_matches_binary 30
adr0207::adr0207_i4_put_matches_binary 30
adr0207::adr0207_a2_names_have_the_types_of_ghc 30
adr0207::adr0207_i5_instances_round_trip 30
adr0212::adr0212_i2_directory_operations_match_ghc 25
adr0182::adr0182_i1_i2_i3_native_run_stack 124
adr0197::adr0197_i10_trees_match_the_sources 55
adr0197::adr0197_i10_trees_decode_to_what_the_grammar_reads 100
adr0184::adr0184_i8_unsupported_declarations_are_errors 100
adr0223::adr0223_a1_other_programs_match_ghc_1 92
adr0223::adr0223_a1_other_programs_match_ghc_2 72
adr0166::adr0166_i2_external_call_into_a_later_module_matches_haskell 71
adr0189::adr0189_i1_flag_api_and_pragma_agree 70
adr0197::adr0197_i6_every_character 66
adr0173::adr0173_i8_types_are_distinct 55
adr0223::adr0223_a1_lazy_programs_match_ghc_1 65
adr0188::adr0188_i6_literals_above_the_range_are_errors 64
adr0188::adr0188_i6_literals_below_the_range_are_errors 62
adr0301::adr0301_i4_no_frame_is_left 62
adr0189::adr0189_i7_unsupported_syntax_is_an_error 61
adr0226::adr0226_i3_invalid_export_lists_are_errors 60
adr0180::adr0180_i3_class_names_resolve_in_scope 59
adr0188::adr0188_i6_literals_with_a_huge_exponent_are_errors 58
adr0223::adr0223_a1_lazy_programs_match_ghc_2 56
adr0199::adr0199_a1_programs_match_ghc_1 60
adr0199::adr0199_a1_programs_match_ghc_2 60
adr0199::adr0199_a1_programs_match_ghc_3 60
adr0199::adr0199_a1_programs_match_ghc_4 60
adr0199::adr0199_i3_modules_match_ghc 60
adr0199::adr0199_a2_types_match_ghc 50
adr0219::adr0219_i4_long_list_of_calls 55
adr0219::adr0219_i4_long_lists 107
adr0223::adr0223_a4_infix_programs_match_ghc_1 49
adr0183::adr0183_i1_nested_bang_patterns 48
adr0203::adr0203_i1_matches_base 95
adr0139::adr0139_i2_text_utf8_boundaries_and_operations 44
adr0180::adr0180_i4_builtin_syntax_ignores_user_classes 39
adr0193::adr0193_i1_i2_i3_exception_does_not_leak_into_next_call 124
adr0221::adr0221_i1_programs_match_ghc 39
adr0223::adr0223_a4_infix_programs_match_ghc_2 39
adr0198::adr0198_a2_names_have_the_types_of_ghc 60
adr0300::adr0300_i1_annotations_bring_type_variables_into_scope 38
adr0214::adr0214_i1_values_match_ghc 36
adr0230::adr0230_i1_order_of_synonyms_has_no_meaning 35
adr0267::adr0267_i3_exported_values_match_ghc 35
adr0198::adr0198_i9_frontend_sees_one_representation 65
adr0210::adr0210_i1_fundep_programs_match_ghc 33
adr0219::adr0219_i4_elements_are_delayed 33
adr0257::adr0257_i2_a_tree_of_the_other_text_is_not_used 43
adr0270::adr0270_i1_i2_synonyms_match_ghc 33
adr0139::adr0139_i3_map_strict_reexports_and_new_functions 32
adr0183::adr0183_a2_cases 32
main_type::programs_with_main_match_ghc 32
adr0201::adr0201_i3_matches_transformers 31
adr0283::adr0283_i1_used_bodies_give_the_same_core 31
adr0175::adr0175_i4_literals_beyond_the_range_are_rejected 30
adr0183::adr0183_i10_numeric_literals 30
adr0186::adr0186_i4_records_shows_and_monads_are_unchanged 17
adr0257::adr0257_i4_second_trees_exist_only_where_the_texts_differ 42
adr0301::adr0301_i1_i2_deep_programs_match_ghc 30
adr0189::adr0189_i9_cpp_defines 29
adr0183::adr0183_i4_cpp_follows_the_target 28
adr0175::adr0175_i8_overflow_stops_only_when_used 27
adr0184::adr0184_a1_shared_library 26
adr0178::adr0178_i1_i2_drop_unreachable_base_library_functions 24
adr0179::adr0179_i1_i2_i4_exports_and_declared_constructors 24
adr0181::adr0181_i1_functions_return_the_nearest_double 24
adr0196::adr0196_i4_output_before_a_failure_is_kept 24
adr0166::adr0166_i2_every_given_module_follows_the_dictionary_convention 23
adr0180::adr0180_i1_same_named_classes_are_distinct 23
adr0196::adr0196_a4_programs_of_peg_hs 23
adr0198::adr0198_a1_programs_4 23
adr0198::adr0198_i10_chunk_sizes 23
adr0223::adr0223_i3_lazy_pattern_is_a_let 23
adr0272::adr0272_i1_names_are_defined_once 23
adr0181::adr0181_i5_real_float_and_enum_match_ghc 22
adr0181::adr0181_i9_short_and_long_paths_agree 22
adr0275::adr0275_i1_updates_change_types 22
adr0181::adr0181_i2_special_arguments_terminate 21
adr0198::adr0198_i6_every_character 21
adr0203::adr0203_i1_table_matches_base 21
adr0230::adr0230_i4_output_is_unchanged 21
adr0193::adr0193_i4_nested_exception_reaches_outer_call 63
adr0198::adr0198_i5_lazy_chunks 20
adr0220::adr0220_i5_cycles_stop 20
adr0221_constraints::adr0221_i1_class_arguments_are_counted 20
adr0301::adr0301_i1_i4_local_cells_and_cycles 20
adr0301::adr0301_i3_host_mode_is_unchanged 56
adr0143::adr0143_i1_i2_dotted_module_record_strict_field_forces 19
adr0173::adr0173_i1_operations_match_ghc 19
adr0180::adr0180_i2_unimported_module_changes_nothing 19
adr0181::adr0181_i6_read_inverts_show 19
adr0194::adr0194_i1_concurrent_calls_abort_with_message 36
adr0194::adr0194_i2_i4_sequential_calls_from_many_threads 30
adr0230::adr0230_i2_cycles_are_errors 19
adr0131::adr0131_i1_public_ffi_forces_non_pointfree_return_thunk 18
adr0146::adr0146_i6_let_strict_preserves_purity_and_bang_semantics 18
adr0166::adr0166_i2_external_call_with_dictionary_matches_haskell 18
adr0196::adr0196_i11_unused_host_effects_are_absent 18
adr0204::adr0204_i7_exts_operations 18
adr0210::adr0210_i1_default_signature_programs_match_ghc 18
adr0221_places::adr0221_a1_errors_name_the_place 18
adr0226::adr0226_i6_unqualified_and_module_exports_are_unchanged 18
adr0253::adr0253_a2_package_forms 18
adr0301::adr0301_i1_metering_matches_host 35
adr0135::adr0135_i1_natural_arithmetic_and_underflow_guard 17
adr0143::adr0143_i1_i2_record_strict_field_forces_on_construction 17
adr0180::adr0180_i5_instance_symbols_are_unique 17
adr0181::adr0181_i7_fixed_digits_match_ghc 17
adr0183::adr0183_a2_record_synonym_update 17
adr0183::adr0183_i11_equality_constraints 17
adr0189::adr0189_i8_defaults_are_unchanged 17
adr0198::adr0198_a1_programs_3 17
adr0205::adr0205_i1_matches_base 17
adr0205::adr0205_i1_unboxed_and_mutable_arrays_match_array 17
adr0223::adr0223_i6_infix_constructors 17
adr0226::adr0226_i2_subordinate_names_belong_to_the_type 17
adr0301::adr0301_i1_i4_calls_from_the_host 55
adr0301::adr0301_i5_no_new_imports 34
e2e::adr0048_i5_existing_haskell_e2e_unchanged 17
adr0137::adr0137_i2_host_effects_emitted_only_when_used 16
adr0184::adr0184_a1_api_and_ffi_directory 16
adr0198::adr0198_a1_programs_1 16
adr0198::adr0198_a1_programs_2 16
adr0198::adr0198_i7_decoders 16
adr0213::adr0213_i4_primitive_strings_reject_wide_characters 16
adr0223::adr0223_i4_tilde_tokens 16
adr0226::adr0226_i5_own_module_name_qualifies_own_definitions 16
adr0270::adr0270_i4_definition_order_does_not_matter 16
adr0288::adr0288_i2_views_without_parentheses 16
adr0181::adr0181_i4_casts_keep_the_bits 15
adr0184::adr0184_i11_pointer_cells_are_shared_with_c 15
adr0184::adr0184_i7_output_without_ffi_is_unchanged 15
adr0196::adr0196_i11_an_executable_without_c_names_what_it_lacks 15
adr0207::adr0207_i1_do_without_monad 15
adr0283::adr0283_i2_every_library_body_compiles 27
'

lane_weights='
adr0198::adr0198_a1_programs_3 35
adr0198::adr0198_i4_chunk_boundaries 21
adr0199::adr0199_a1_programs_match_ghc_2 65
adr0219::adr0219_i4_long_list_of_calls 74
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
  if [ "$count" -eq 2 ]; then printf '%s' "$lane_weights"; fi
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
