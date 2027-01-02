//! ADR 0484: the syntax trees of the standard library, made ahead of time.

#[path = "../../common/tests/adr0484/checks.rs"]
mod checks;

use checks::Text;
use mimoid_koka::library::{library_texts, library_trees};
use mimoid_koka::lower::parse_tree;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

fn texts() -> &'static [Text] {
    static TEXTS: OnceLock<Vec<Text>> = OnceLock::new();
    TEXTS.get_or_init(|| checks::parse_all(library_texts(), parse_tree))
}

#[test]
fn adr0484_i1_trees_match_the_sources() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("trees");
    checks::trees_match_the_sources(library_trees(), texts(), &dir);
}

#[test]
fn adr0484_i2_trees_decode_to_what_the_grammar_reads() {
    checks::trees_decode_to_what_the_grammar_reads(library_trees(), texts());
}

#[test]
fn adr0484_i3_other_files_are_not_used() {
    let grammar = include_str!("../grammar/Koka.hpeg");
    checks::other_files_are_not_used(grammar, library_trees(), texts(), parse_tree);
}

#[test]
fn adr0484_a2_trees_are_small() {
    checks::trees_are_small(library_trees(), texts());
}

#[test]
fn adr0484_i6_koka_leaves_no_files() {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0484_koka_{}", std::process::id()));
    let temporary = dir.join("tmp");
    fs::create_dir_all(&temporary).expect("create the directories");
    let source = dir.join("main.kk");
    fs::write(&source, "fun main()\n  println(\"hi\")\n").expect("write the program");
    let out = Command::new(env!("CARGO_BIN_EXE_mimoid-koka"))
        .arg(&source)
        .args(["--emit", "mcor", "-o"])
        .arg(dir.join("out"))
        .env("TMPDIR", &temporary)
        .output()
        .expect("run mimoid-koka");
    let left = fs::read_dir(&temporary).expect("the directory");
    let left: Vec<_> = left.map(|e| e.expect("a file").file_name()).collect();
    let _ = fs::remove_dir_all(&dir);
    assert!(out.status.success(), "{out:?}");
    assert!(left.is_empty(), "{left:?}");
}
