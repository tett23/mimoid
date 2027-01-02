//! Writes the syntax trees of the standard library to `trees` (ADR 0484). Run it from
//! `languages/fsharp` after a change to `lib`, to the grammar, or to the version of libpeghs:
//!
//!     cargo run --example gen_library_trees

use mimoid_fsharp::library::{library_texts, library_trees};
use mimoid_fsharp::lower::parse;
use mimoid_lang_common::library_tree::write_files;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let files = library_trees()
        .format()
        .files(library_texts(), &mut parse)?;
    write_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("trees"), &files)?;
    Ok(())
}
