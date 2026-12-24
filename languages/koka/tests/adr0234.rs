//! ADR 0234: the executables of `mimoid-koka` report runtime failures.

use std::fs;
use std::process::Command;

#[test]
fn adr0234_i1_koka_executable() {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0234_koka_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    let (source, exe) = (dir.join("main.kk"), dir.join("prog"));
    fs::write(
        &source,
        "import std/num/int\n\nfun main()\n  println(\"a\")\n  println((2).pow(18446744073709551616))\n",
    )
    .expect("write source");
    let compiler = Command::new(env!("CARGO_BIN_EXE_mimoid-koka"))
        .arg(&source)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run mimoid-koka");
    assert!(
        compiler.status.success(),
        "{}",
        String::from_utf8_lossy(&compiler.stderr)
    );
    let out = Command::new(&exe).output().expect("run the program");
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(out.status.code(), Some(70), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "a\n");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "mimoid: runtime error 6: numeric overflow\n"
    );
}
