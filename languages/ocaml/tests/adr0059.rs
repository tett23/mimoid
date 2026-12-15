//! ADR 0059: deep syntax trees and non-UTF-8 sources in the OCaml frontend.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_bytes};
use mimoid_lang_common::peghs::PeghsGrammar;
use mimoid_ocaml::lower::FRONTEND;
use std::path::Path;
use std::process::Command;

const OCAML_GRAMMAR: &str = include_str!("../grammar/OCaml.hpeg");

/// The deepest bracket nesting of a JSON text (strings skipped).
fn json_depth(json: &str) -> usize {
    let (mut depth, mut max, mut in_str, mut esc) = (0usize, 0usize, false, false);
    for b in json.bytes() {
        if in_str {
            match (esc, b) {
                (true, _) => esc = false,
                (false, b'\\') => esc = true,
                (false, b'"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'[' | b'{' => {
                depth += 1;
                max = max.max(depth);
            }
            b']' | b'}' => depth -= 1,
            _ => {}
        }
    }
    max
}

fn sequence_source(n: usize) -> String {
    let mut src = String::from("let () =\n");
    for _ in 0..n {
        src.push_str("  print_int 1;\n");
    }
    src.push_str("  print_newline ()\n");
    src
}

#[test]
fn adr0059_i1_cst_json_deeper_than_600_levels_compiles() {
    let src = sequence_source(300);
    // libpeghs recurses on the calling thread's stack, as the CLI's compile thread does.
    let bytes = src.clone().into_bytes();
    let (rc, json) = std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || {
            let grammar = PeghsGrammar::load(OCAML_GRAMMAR, None).expect("load grammar");
            grammar.parse_raw_json_bytes(&bytes).expect("parse")
        })
        .expect("spawn")
        .join()
        .expect("parse thread");
    assert_eq!(rc, 0);
    assert!(json_depth(&json) > 600, "depth {}", json_depth(&json));
    let mods = compile_program(&FRONTEND, &[("main.ml", src.as_str())]).expect("compile");
    assert_e2e_wasm_and_native(&mods, &format!("{}\n", "1".repeat(300)));
}

#[test]
fn adr0059_i3_ten_thousand_sequenced_expressions_compile_and_run() {
    let src = sequence_source(10_000);
    let mods = compile_program(&FRONTEND, &[("main.ml", src.as_str())]).expect("compile");
    assert_e2e_wasm_and_native(&mods, &format!("{}\n", "1".repeat(10_000)));
}

#[test]
fn adr0059_i4_utf8_string_literal_keeps_its_utf8_bytes() {
    let mods = compile_program(&FRONTEND, &[("main.ml", "let () = print_string \"é\"\n")])
        .expect("compile");
    assert_e2e_wasm_and_native_bytes(&mods, &[0xC3, 0xA9]);
}

#[test]
fn adr0059_i6_latin1_char_and_string_literals_are_their_bytes() {
    let src = SourceText::from_bytes(
        "main.ml",
        b"let () = print_char '\xe9'; print_string \"\xe0-\\233\"; print_char 'a'\n".to_vec(),
    );
    let mods = compile_program(&FRONTEND, &[src]).expect("compile");
    assert_e2e_wasm_and_native_bytes(&mods, &[0xE9, 0xE0, b'-', 0xE9, b'a']);
}

#[test]
fn adr0059_i5_cli_warns_once_and_compiles_latin1_source() {
    let dir = std::env::temp_dir().join(format!("mimoid_ocaml_adr0059_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let src = dir.join("main.ml");
    std::fs::write(&src, b"let () = print_char '\xe9'\n").expect("write");
    let exe = dir.join("main");
    let out = Command::new(env!("CARGO_BIN_EXE_mimoid-ocaml"))
        .arg(&src)
        .arg("--dump-cst")
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run mimoid-ocaml");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr: {stderr}");
    let warning = format!("{}: warning: decoded as Latin-1", src.display());
    assert_eq!(stderr.matches(&warning).count(), 1, "stderr: {stderr}");
    let run = Command::new(&exe).output().expect("run exe");
    assert_eq!(run.stdout, vec![0xE9]);
    let _ = std::fs::remove_dir_all(Path::new(&dir));
}
