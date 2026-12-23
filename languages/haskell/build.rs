include!("../common/link.rs");

/// The files `lib/**/*.cst`, by their path below `lib` without the extension: `Data/List` and
/// `Data/ByteString.ffi` (ADR 0197).
fn base_trees(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    for entry in std::fs::read_dir(dir).expect("the base library") {
        let path = entry.expect("the base library").path();
        let name = path.file_name().and_then(|n| n.to_str()).expect("UTF-8");
        if path.is_dir() {
            base_trees(&path, &format!("{prefix}{name}/"), out);
        } else if let Some(stem) = name.strip_suffix(".cst") {
            out.push((format!("{prefix}{stem}"), path));
        }
    }
}

fn main() {
    if env::var_os("CARGO_FEATURE_PEGHS").is_some() {
        emit_libpeghs_link_flags();
    }
    println!("cargo:rustc-env=LIBPEGHS_COMMIT={LIBPEGHS_COMMIT}");
    println!("cargo:rerun-if-changed=lib");
    let lib = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("lib");
    let mut trees = Vec::new();
    base_trees(&lib, "", &mut trees);
    trees.sort();
    let rows: String = trees
        .iter()
        .map(|(name, path)| format!("    ({name:?}, include_bytes!({path:?})),\n"))
        .collect();
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("base_trees.rs");
    std::fs::write(out, format!("&[\n{rows}]\n")).expect("write base_trees.rs");
}
