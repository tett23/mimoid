//! Writes the syntax trees of the standard library to `trees` (ADR 0484). Run it from
//! `languages/koka` after a change to the grammar, to the version of libpeghs, or to the commit in
//! `scripts/fetch-lang-libs.sh`, which fetches the library first:
//!
//!     cargo run --example gen_library_trees

use mimoid_koka::library::{library_texts, library_trees};
use mimoid_koka::lower::parse_tree;
use mimoid_lang_common::library_tree::write_files;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let files = library_trees()
        .format()
        .files(library_texts(), &mut parse_tree)?;
    write_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("trees"), &files)?;
    Ok(())
}
