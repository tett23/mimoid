// Included by the build scripts of the frontends, after `link.rs`.

/// The files `dir/**/*.cst`, by their path below `dir` without the extension: `Data/List` and
/// `Data/ByteString.ffi` (ADR 0197).
fn find_trees(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    for entry in std::fs::read_dir(dir).expect("the library trees") {
        let path = entry.expect("the library trees").path();
        let name = path.file_name().and_then(|n| n.to_str()).expect("UTF-8");
        if path.is_dir() {
            find_trees(&path, &format!("{prefix}{name}/"), out);
        } else if let Some(stem) = name.strip_suffix(".cst") {
            out.push((format!("{prefix}{stem}"), path));
        }
    }
}

/// Writes `library_trees.rs` to `OUT_DIR`: the names and the contents of the trees below `dir`
/// of the crate, in the order that `LibraryTrees` needs (ADR 0484).
fn embed_library_trees(dir: &str) {
    println!("cargo:rerun-if-changed={dir}");
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join(dir);
    let mut trees = Vec::new();
    find_trees(&dir, "", &mut trees);
    trees.sort();
    let rows: String = trees
        .iter()
        .map(|(name, path)| format!("    ({name:?}, include_bytes!({path:?})),\n"))
        .collect();
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("library_trees.rs");
    std::fs::write(out, format!("&[\n{rows}]\n")).expect("write library_trees.rs");
}
