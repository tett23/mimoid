#!/bin/sh
# Select the tests of one haskell-e2e CI shard.
#   usage: e2e-shard.sh <shard> <count> < all tests, one `<target>::<test>` per line
#
# Each test goes to the shard with the least expected time so far, slowest test first. Every
# shard runs this script on the same list, so each test runs in exactly one shard.
#
# The table holds the tests that take 15 seconds or more, in seconds (mean of two ubuntu-latest
# runs and one macos-15 run on 2026-12-22; the slowest run for adr0182, which varies most).
# Other tests count as 6 seconds, their mean. A missing or old entry only makes the shards
# less even.
set -eu

shard=$1
count=$2

weights='
adr0182::adr0182_i1_i2_i3_native_run_stack 107
adr0139::adr0139_i2_text_utf8_boundaries_and_operations 52
adr0139::adr0139_i3_map_strict_reexports_and_new_functions 35
adr0143::adr0143_i1_i2_record_strict_field_forces_on_construction 27
adr0146::adr0146_i6_let_strict_preserves_purity_and_bang_semantics 26
e2e::adr0048_i5_existing_haskell_e2e_unchanged 26
adr0166::adr0166_i2_external_call_into_a_later_module_matches_haskell 25
adr0157::adr0157_i4_seq_preserves_eval_order_and_bottom 21
adr0182_lib::adr0182_i14_general_deep_code_in_library 21
e2e::adr0049_i2_user_module_imports_resolve 20
adr0143::adr0143_i1_i2_dotted_module_record_strict_field_forces 19
adr0135::adr0135_i1_natural_arithmetic_and_underflow_guard 18
adr0153::adr0153_i1_i2_prelude_traverse_no_cycle_or_clash 17
adr0153::adr0153_i4_map_functor_foldable_traversable_order 17
adr0153::adr0153_a2_peg_hs_patterns 15
adr0166::adr0166_i2_every_given_module_follows_the_dictionary_convention 15
'

{
  printf '%s' "$weights"
  printf '%s\n' '--'
  cat
} | awk '
  $0 == "--" { tests = 1; next }
  NF == 0 { next }
  !tests { weight[$1] = $2; next }
  { print (($1 in weight) ? weight[$1] : 6), $1 }
' | LC_ALL=C sort -k1,1nr -k2,2 | awk -v shard="$shard" -v count="$count" '
  {
    best = 0
    for (s = 1; s < count; s++) if (load[s] + 0 < load[best] + 0) best = s
    load[best] += $1
    if (best == shard) print $2
  }
' | LC_ALL=C sort
