//! ADR 0394: recursive directory creation for Koka `std/os/dir/ensure-dir-err`
//! within approved writable bounds (`rt_koka_ensure_dir`), leaving `rt_path_mkdir` unchanged.

use mimoid::{
    CompileOptions, EmitKind, RtHostEffects, TargetTriple, compile_frontend_core,
    link_frontend_modules,
};
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

fn unique_tmp(label: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mimoid_koka_adr0394_{label}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn build_koka_exe(dir: &Path, name: &str, source: &str) -> std::path::PathBuf {
    let kk = dir.join(format!("{name}.kk"));
    let exe = dir.join(name);
    fs::write(&kk, source).expect("write kk source");
    let out = Command::new(env!("CARGO_BIN_EXE_mimoid-koka"))
        .arg(&kk)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run mimoid-koka");
    assert!(
        out.status.success(),
        "mimoid-koka failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    exe
}

#[test]
fn adr0394_i1_i2_i3_i4_native_ensure_dir() {
    let root = unique_tmp("native");
    let approved = root.join("approved");
    let outside = root.join("outside");
    let sibling = root.join("approved2");
    fs::create_dir_all(&approved).expect("create approved");
    fs::create_dir_all(&outside).expect("create outside");

    // Existing directory with restricted mode 0o700 must remain 0o700 (I1).
    let existing = approved.join("existing");
    fs::create_dir(&existing).expect("create existing");
    fs::set_permissions(&existing, fs::Permissions::from_mode(0o700)).expect("chmod existing");

    // Regular file at target and as parent must fail without altering file (I3).
    let file_path = approved.join("file.txt");
    fs::write(&file_path, "keep").expect("write regular file");

    // Symlink inside approved pointing outside (I2).
    let link_out = approved.join("link_out");
    std::os::unix::fs::symlink(&outside, &link_out).expect("create escape symlink");

    // Symlink inside approved pointing to dangling outside target (I2).
    let dangling_out = approved.join("dangling_out");
    std::os::unix::fs::symlink(outside.join("dangling"), &dangling_out)
        .expect("create dangling symlink");

    let source = r#"import std/os/path
import std/os/dir

fun attempt(label : string, p : string) : <fsys,console> ()
  match try(fn() ensure-dir(p.path))
    Ok(_) -> println(label ++ ":ok")
    Error(_) -> println(label ++ ":err")

fun main()
  attempt("nested", "NESTED")
  attempt("again", "NESTED")
  attempt("existing", "EXISTING")
  attempt("dotdot", "DOTDOT")
  attempt("symlink", "SYMLINK")
  attempt("dangling", "DANGLING")
  attempt("sibling", "SIBLING")
  attempt("file", "FILE")
  attempt("under_file", "UNDER_FILE")
"#
    .replace("NESTED", &approved.join("a/b/c").display().to_string())
    .replace("EXISTING", &existing.display().to_string())
    .replace(
        "DOTDOT",
        &approved.join("../outside/via_dotdot").display().to_string(),
    )
    .replace("SYMLINK", &link_out.join("escaped").display().to_string())
    .replace(
        "DANGLING",
        &dangling_out.join("escaped2").display().to_string(),
    )
    .replace("SIBLING", &sibling.join("x").display().to_string())
    .replace("UNDER_FILE", &file_path.join("child").display().to_string())
    .replace("FILE", &file_path.display().to_string());

    let exe = build_koka_exe(&root, "ensure_dir_test", &source);
    let run = Command::new("sh")
        .arg("-c")
        .arg(format!("umask 0027 && exec \"{}\"", exe.display()))
        .env("MIMOID_KOKA_APPROVED_OUT", &approved)
        .output()
        .expect("run ensure_dir_test");
    assert!(
        run.status.success(),
        "run failed: status={:?}\nstdout={}\nstderr={}",
        run.status,
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    let expected = "\
nested:ok
again:ok
existing:ok
dotdot:err
symlink:err
dangling:err
sibling:err
file:err
under_file:err
";
    assert_eq!(stdout, expected);

    // I1 + I4: nested created with 0o755 & ~0o027 == 0o750; existing kept at 0o700.
    let nested_dir = approved.join("a/b/c");
    assert!(nested_dir.is_dir());
    let nested_mode = fs::metadata(&nested_dir)
        .expect("meta")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(
        nested_mode, 0o750,
        "expected mode 0o750, got {nested_mode:#o}"
    );
    let existing_mode = fs::metadata(&existing).expect("meta").permissions().mode() & 0o777;
    assert_eq!(
        existing_mode, 0o700,
        "existing dir mode altered: {existing_mode:#o}"
    );

    // I2: nothing created outside approved.
    assert!(!outside.join("via_dotdot").exists());
    assert!(!outside.join("escaped").exists());
    assert!(!outside.join("dangling").exists());
    assert!(!sibling.exists());

    // I3: regular file preserved unchanged.
    assert_eq!(fs::read_to_string(&file_path).expect("read file"), "keep");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adr0394_a1_wasm_returns_error_instead_of_trapping() {
    let source = r#"import std/os/path
import std/os/dir

fun main()
  match try(fn() ensure-dir("/tmp/mimoid_should_not_trap".path))
    Ok(_) -> println("ok")
    Error(_) -> println("err")
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("main.kk"), source)]).expect("compile");
    let linked = link_frontend_modules(&mods).expect("link");
    let out = compile_frontend_core(
        &linked,
        &CompileOptions {
            target: TargetTriple::Wasm32Wasip1,
            emit: EmitKind::Exe,
            rt_host_effects: RtHostEffects::Wasi,
            ..CompileOptions::default()
        },
    )
    .expect("compile wasm");
    let dir = unique_tmp("wasm");
    let wasm = dir.join("main.wasm");
    let runner = dir.join("run.mjs");
    fs::write(&wasm, &out.artifact).expect("write wasm");
    fs::write(
        &runner,
        "import fs from 'node:fs';\n\
         import { WASI } from 'node:wasi';\n\
         const wasi = new WASI({ version: 'preview1', returnOnExit: true });\n\
         const bytes = fs.readFileSync(process.argv[2]);\n\
         const { instance } = await WebAssembly.instantiate(bytes, wasi.getImportObject());\n\
         process.exitCode = wasi.start(instance);\n",
    )
    .expect("write runner");
    let run = Command::new("node")
        .arg(&runner)
        .arg(&wasm)
        .output()
        .expect("run node wasi");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        run.status.success(),
        "wasm failed: status={:?}\nstdout={}\nstderr={}",
        run.status,
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout), "err\n");
}
