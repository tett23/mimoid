//! Compare inferred Scala 3 numeric conversions with Scala 3.5.0.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

#[test]
fn root_adr0346_i1_i2_a1_int_constants_follow_the_other_values() {
    let source = include_str!("adr0346/constants.scala");
    let modules =
        compile_program(&FRONTEND, &[(Path::new("Main.scala"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, include_str!("adr0346/constants.out"));
}
