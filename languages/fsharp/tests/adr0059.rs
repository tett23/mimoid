//! ADR 0059: non-UTF-8 sources in the F# frontend.

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::{SourceEncoding, SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::process::Command;

const DASH_COMMENT_FS: &[u8] =
    b"module Dash\n// a \x97 b\n[<EntryPoint>]\nlet main _ =\n    printfn \"%d\" 7\n    0\n";

#[test]
fn adr0059_i5_comment_with_byte_0x97_compiles() {
    let src = SourceText::from_bytes("Dash.fs", DASH_COMMENT_FS.to_vec());
    assert_eq!(src.encoding, SourceEncoding::Latin1);
    let mods = compile_program(&FRONTEND, &[src]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "7\n");
}

#[test]
fn adr0059_i5_cli_warns_once_for_a_latin1_source() {
    let dir = std::env::temp_dir().join(format!("mimoid_fsharp_adr0059_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let src = dir.join("Dash.fs");
    std::fs::write(&src, DASH_COMMENT_FS).expect("write");
    let exe = dir.join("dash");
    let out = Command::new(env!("CARGO_BIN_EXE_mimoid-fsharp"))
        .arg(&src)
        .arg("--dump-cst")
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run mimoid-fsharp");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr: {stderr}");
    let warning = format!("{}: warning: decoded as Latin-1", src.display());
    assert_eq!(stderr.matches(&warning).count(), 1, "stderr: {stderr}");
    let run = Command::new(&exe).output().expect("run exe");
    assert_eq!(String::from_utf8_lossy(&run.stdout), "7\n");
    let _ = std::fs::remove_dir_all(&dir);
}
