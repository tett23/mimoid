//! Writes the syntax trees of the standard library to `trees` (ADR 0484). Run it from
//! `languages/scala3` after a change to `lib`, to the grammar, or to the version of libpeghs:
//!
//!     cargo run --example gen_library_trees

use mimoid_lang_common::library_tree::write_files;
use mimoid_scala3::lower::parse_tree;
use mimoid_scala3::stdlib::{library_texts, library_trees};
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let files = library_trees()
        .format()
        .files(library_texts(), &mut parse_tree)?;
    write_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("trees"), &files)?;
    Ok(())
}
