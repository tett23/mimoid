//! Writes the syntax trees of the base library next to its sources (ADR 0197). Run it from
//! `languages/haskell` after a change to `lib`, to the grammar, or to the version of libpeghs:
//!
//!     cargo run --example gen_base_trees

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::{fs, io};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lib = Path::new(env!("CARGO_MANIFEST_DIR")).join("lib");
    let mut written = BTreeSet::new();
    for (name, content) in mimoid_hs::base_tree::library_files()? {
        let path = lib.join(name);
        if fs::read(&path).ok().as_ref() != Some(&content) {
            fs::write(&path, content)?;
        }
        written.insert(path);
    }
    remove_others(&lib, &written)?;
    Ok(())
}

/// Removes the trees of modules that no longer exist.
fn remove_others(dir: &Path, written: &BTreeSet<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            remove_others(&path, written)?;
        } else if path.extension().is_some_and(|e| e == "cst") && !written.contains(&path) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}
