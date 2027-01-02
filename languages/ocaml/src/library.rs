//! The texts of the embedded library and their syntax trees (ADR 0484).

use crate::lower::OCAML_GRAMMAR;
use mimoid_lang_common::library_tree::LibraryTrees;
use std::sync::OnceLock;

pub use crate::stdlib::library_texts;

/// The files below `trees`, which `cargo run --example gen_library_trees` writes.
pub fn library_trees() -> &'static LibraryTrees {
    static TREES: OnceLock<LibraryTrees> = OnceLock::new();
    TREES.get_or_init(|| {
        LibraryTrees::new(
            OCAML_GRAMMAR,
            include!(concat!(env!("OUT_DIR"), "/library_trees.rs")),
        )
    })
}
