//! ADR 0308: a value that no rule matches raises `MatchFailureException`.
//!
//! The expected lines are the output of `dotnet fsi` of the .NET SDK 8.0.428.

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_ends_with;
use std::path::Path;

#[test]
fn adr0308_i1_i6_values_that_no_rule_matches_raise() {
    let source = include_str!("adr0308_matches.fs");
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_ends_with(
        &mods,
        include_str!("adr0308_matches.txt"),
        "Unhandled exception. Microsoft.FSharp.Core.MatchFailureException: \
         The match cases were incomplete\n",
        134,
    );
}
