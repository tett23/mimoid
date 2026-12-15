//! ADR 0060: helpers for recording the CSTs of existing test sources.

use mimoid_lang_common::harness::{fnv1a64, raw_string_literals};

#[test]
fn adr0060_i3_raw_string_literals_are_found_in_order() {
    let text = "const A: &str = r#\"one \"q\" \"#;\nlet b = r##\"two \"# x\"##; r\"no\" r#x";
    assert_eq!(raw_string_literals(text), vec!["one \"q\" ", "two \"# x"]);
}

#[test]
fn adr0060_i3_fnv1a64_matches_the_reference_values() {
    assert_eq!(fnv1a64(""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a64("a"), 0xaf63_dc4c_8601_ec8c);
}
