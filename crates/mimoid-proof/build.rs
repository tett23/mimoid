//! Lists the Lean files that come with mimoid, so that `src/library.rs` can embed them.

use std::fmt::Write;
use std::path::PathBuf;
use std::{env, fs};

fn main() {
    let here = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let formal = here.join("../../formal/mcore");
    // The small copy stands in until `formal/mcore` has the meaning of mCore.
    let root = if formal.join("modules.txt").is_file() {
        formal.canonicalize().unwrap()
    } else {
        here.join("tests/fixtures/mcore")
    };
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", formal.display());
    println!("cargo:rerun-if-changed={}", root.display());
    let modules = fs::read_to_string(root.join("modules.txt")).unwrap();
    let mut out = String::from("&[\n");
    for name in modules.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let path = root.join(format!("{}.lean", name.replace('.', "/")));
        println!("cargo:rerun-if-changed={}", path.display());
        writeln!(
            out,
            "({name:?}, include_str!({:?})),",
            path.to_str().unwrap()
        )
        .unwrap();
    }
    out.push(']');
    let to = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("library.rs");
    fs::write(to, out).unwrap();
}
