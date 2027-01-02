//! ADR 0484: the syntax trees of the standard library, made ahead of time.

#[path = "../../common/tests/adr0484/checks.rs"]
mod checks;

use checks::Text;
use mimoid_fsharp::library::{library_texts, library_trees};
use mimoid_fsharp::lower::parse;
use std::path::Path;
use std::sync::OnceLock;

fn texts() -> &'static [Text] {
    static TEXTS: OnceLock<Vec<Text>> = OnceLock::new();
    TEXTS.get_or_init(|| checks::parse_all(library_texts(), parse))
}

#[test]
fn adr0484_i1_trees_match_the_sources() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("trees");
    checks::trees_match_the_sources(library_trees(), texts(), &dir);
}

#[test]
fn adr0484_i2_trees_decode_to_what_the_grammar_reads() {
    checks::trees_decode_to_what_the_grammar_reads(library_trees(), texts());
}

#[test]
fn adr0484_i3_other_files_are_not_used() {
    let grammar = include_str!("../grammar/FSharp.hpeg");
    checks::other_files_are_not_used(grammar, library_trees(), texts(), parse);
}

#[test]
fn adr0484_a2_trees_are_small() {
    checks::trees_are_small(library_trees(), texts());
}
