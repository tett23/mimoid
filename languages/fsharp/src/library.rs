//! The texts of the embedded library and their syntax trees (ADR 0484).

use crate::lower::{FSHARP_GRAMMAR, fsharp_core_chunk_sources};
use mimoid_lang_common::library_tree::LibraryTrees;
use std::sync::OnceLock;

/// The types of the library functions whose source does not give the type that F# gives:
/// the sequences, maps and sets, which are lists here, and the functions over primitives.
pub(crate) const SIGNATURES: &str = include_str!("../lib/FSharpCore.types.fsi");

/// The name of the tree of [`SIGNATURES`].
pub(crate) const SIGNATURES_NAME: &str = "FSharpCore.types";

/// The files below `trees`, which `cargo run --example gen_library_trees` writes.
pub fn library_trees() -> &'static LibraryTrees {
    static TREES: OnceLock<LibraryTrees> = OnceLock::new();
    TREES.get_or_init(|| {
        LibraryTrees::new(
            FSHARP_GRAMMAR,
            include!(concat!(env!("OUT_DIR"), "/library_trees.rs")),
        )
    })
}

/// The texts that have a tree, by the name of the tree: the modules of `FSharpCore.fs`, and
/// the declarations of the types.
pub fn library_texts() -> impl Iterator<Item = (&'static str, &'static str)> {
    fsharp_core_chunk_sources()
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .chain([(SIGNATURES_NAME, SIGNATURES)])
}
