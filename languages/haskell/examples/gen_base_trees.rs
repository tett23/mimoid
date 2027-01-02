//! Writes the syntax trees of the base library next to its sources (ADR 0197). Run it from
//! `languages/haskell` after a change to `lib`, to the grammar, or to the version of libpeghs:
//!
//!     cargo run --example gen_base_trees

use mimoid_hs::base_tree::library_files;
use mimoid_lang_common::library_tree::write_files;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lib = Path::new(env!("CARGO_MANIFEST_DIR")).join("lib");
    write_files(&lib, &library_files()?)?;
    Ok(())
}
