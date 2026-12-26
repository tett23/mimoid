//! Programs whose expected outputs are those of Koka 3.2.9.

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;
use std::process::Command;

fn assert_prints(source: &str, expected: &str) {
    let mods = compile_program(&FRONTEND, &[(Path::new("main.kk"), source)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

/// The arguments without a name are computed first, then the named ones as they are written, and
/// then the default values (ADR 0076).
#[test]
fn arguments_are_computed_in_the_order_of_koka() {
    assert_prints(
        include_str!("koka_programs/order.kk"),
        include_str!("koka_programs/order.out"),
    );
}

/// `kk_string_last_index_of1` (ADR 0058).
#[test]
fn find_last_finds_the_last_place() {
    assert_prints(
        include_str!("koka_programs/find-last.kk"),
        include_str!("koka_programs/find-last.out"),
    );
}

/// The functions of `std/os/path` that do not ask the system (ADR 0058).
#[test]
fn paths_are_taken_apart_and_combined() {
    assert_prints(
        include_str!("koka_programs/path.kk"),
        include_str!("koka_programs/path.out"),
    );
}

/// `kk_os_home_dir` and `kk_os_temp_dir` read the environment (ADR 0058).
#[test]
fn home_and_temporary_directories_come_from_the_environment() {
    let source = include_str!("koka_programs/directories.kk");
    let dir = std::env::temp_dir().join(format!("mimoid_koka_directories_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("make the directory");
    let exe = dir.join("directories");
    let file = dir.join("directories.kk");
    std::fs::write(&file, source).expect("write the source");
    let built = Command::new(env!("CARGO_BIN_EXE_mimoid-koka"))
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run mimoid-koka");
    assert!(built.status.success(), "{built:?}");
    let long = format!("/{}", "x".repeat(5000));
    // The variables, and what Koka 3.2.9 prints.
    let cases: [(&[(&str, &str)], String); 6] = [
        (&[], ".\n/tmp/\n".to_owned()),
        (
            &[("HOME", "/h/あ"), ("TMPDIR", "/t")],
            "/h/あ\n/t/\n".to_owned(),
        ),
        (
            &[("TMPDIR", "/a"), ("TMP", "/b"), ("TEMP", "/c")],
            ".\n/a/\n".to_owned(),
        ),
        (&[("TMP", "/b"), ("TEMP", "/c")], ".\n/b/\n".to_owned()),
        (&[("TEMP", "/c/../d/")], ".\n/c/../d\n".to_owned()),
        (&[("HOME", ""), ("TMPDIR", &long)], format!(".\n{long}/\n")),
    ];
    for (vars, want) in cases {
        let out = Command::new(&exe)
            .env_clear()
            .envs(vars.iter().copied())
            .output()
            .expect("run the program");
        assert_eq!(String::from_utf8_lossy(&out.stdout), want, "{vars:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
