//! ADR 0284: an executable needs an entry point.

use std::fs;
use std::process::Command;

#[test]
fn adr0284_i2_missing_entry_is_reported() {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0284_idris2_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    let source = dir.join("Lib.idr");
    fs::write(
        &source,
        "module Lib\n\nexport\nf : Int -> Int\nf x = x + 1\n",
    )
    .expect("write source");
    let out = Command::new(env!("CARGO_BIN_EXE_mimoid-idris2"))
        .arg(&source)
        .arg("-o")
        .arg(dir.join("prog"))
        .output()
        .expect("run mimoid-idris2");
    let _ = fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{out:?}");
    assert!(
        stderr.contains("no entry point: the first source file has no main function"),
        "{stderr}"
    );
    assert!(!stderr.contains("shim.c"), "{stderr}");
}
