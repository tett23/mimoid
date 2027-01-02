//! ADR 0486: F# conditional compilation directives and `-d` / `--define` flags.

use mimoid_fsharp::lower::{FRONTEND, compile_program_with_options};
use mimoid_fsharp::preproc::{FSharpCompileOptions, preprocess_source};
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "mimoid_fsharp_adr0486_{prefix}_{}_{}",
            std::process::id(),
            id
        ));
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn write(&self, name: &str, contents: &str) -> PathBuf {
        let p = self.path.join(name);
        std::fs::write(&p, contents).expect("write temp file");
        p
    }

    fn path(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

const F24_IFDEF2: &str = r#"module M
#if FOO
let f () = 1
#else
let f () = 2
#endif
[<EntryPoint>]
let main _ =
    printfn "%d" (f ())
    0
"#;

#[test]
fn adr0486_i1_i2_ifdef_default_symbols_and_f24() {
    let mods = compile_program(&FRONTEND, &[(Path::new("f24_ifdef2.fs"), F24_IFDEF2)])
        .expect("f24_ifdef2 compiles without flags");
    assert_e2e_wasm_and_native(&mods, "2\n");

    let mut opts = FSharpCompileOptions::default();
    opts.defines.insert("FOO".to_owned());
    let mods_foo =
        compile_program_with_options(&[SourceText::utf8("f24_ifdef2.fs", F24_IFDEF2)], &opts)
            .expect("f24_ifdef2 compiles with FOO");
    assert_e2e_wasm_and_native(&mods_foo, "1\n");

    let default_syms_src = r#"module DefaultSyms
#if COMPILED
let a = 1
#else
let a = 0
#endif

#if !DEBUG && !TRACE && !NET && !NETCOREAPP && !INTERACTIVE && !FSHARP && !true && !false
let b = 1
#else
let b = 0
#endif

[<EntryPoint>]
let main _ =
    printfn "%d %d" a b
    0
"#;
    let mods_def = compile_program(
        &FRONTEND,
        &[(Path::new("DefaultSyms.fs"), default_syms_src)],
    )
    .expect("default symbols compile");
    assert_e2e_wasm_and_native(&mods_def, "1 1\n");
}

#[test]
fn adr0486_i1_i3_cli_define_flags_and_boolean_ops() {
    let tmp = TempDir::new("cli_flags");
    let src = tmp.write("f24_ifdef2.fs", F24_IFDEF2);

    let exe_none = tmp.path("out_none");
    let build_none = Command::new(env!("CARGO_BIN_EXE_mimoid-fsharp"))
        .args([src.to_str().unwrap(), "-o", exe_none.to_str().unwrap()])
        .output()
        .expect("run mimoid-fsharp without flags");
    assert!(
        build_none.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&build_none.stderr)
    );
    let run_none = Command::new(&exe_none).output().expect("run exe_none");
    assert_eq!(String::from_utf8_lossy(&run_none.stdout), "2\n");

    let flag_variants: &[&[&str]] = &[
        &["-d:FOO"],
        &["--define:FOO"],
        &["-d", "FOO"],
        &["--define", "FOO"],
    ];
    for (idx, flags) in flag_variants.iter().enumerate() {
        let exe = tmp.path(&format!("out_{idx}"));
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_mimoid-fsharp"));
        cmd.args(*flags)
            .args([src.to_str().unwrap(), "-o", exe.to_str().unwrap()]);
        let out = cmd.output().expect("run mimoid-fsharp with define");
        assert!(
            out.status.success(),
            "flags {flags:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let run = Command::new(&exe).output().expect("run defined exe");
        assert_eq!(
            String::from_utf8_lossy(&run.stdout),
            "1\n",
            "flags {flags:?}"
        );
    }

    let ops_src = r#"module Ops
#if A || B && C
let prec = 1
#else
let prec = 0
#endif

#if (A || B) && C
let parens = 1
#else
let parens = 0
#endif

#if !A
let branch = 10
#elif A
let branch = 20
#else
let branch = 30
#endif

#if A && D
let multi = 1
#else
let multi = 0
#endif

[<EntryPoint>]
let main _ =
    printfn "%d %d %d %d" prec parens branch multi
    0
"#;
    let ops_path = tmp.write("Ops.fs", ops_src);
    let exe_ops = tmp.path("out_ops");
    let out_ops = Command::new(env!("CARGO_BIN_EXE_mimoid-fsharp"))
        .args([
            "-d:A",
            "--define",
            "D",
            ops_path.to_str().unwrap(),
            "-o",
            exe_ops.to_str().unwrap(),
        ])
        .output()
        .expect("run mimoid-fsharp ops");
    assert!(
        out_ops.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_ops.stderr)
    );
    let run_ops = Command::new(&exe_ops).output().expect("run ops exe");
    assert_eq!(String::from_utf8_lossy(&run_ops.stdout), "1 0 20 1\n");

    let mut ops_opts = FSharpCompileOptions::default();
    ops_opts.defines.insert("A".to_owned());
    let ops_mods = compile_program_with_options(&[SourceText::utf8("Ops.fs", ops_src)], &ops_opts)
        .expect("ops program compiles for native and wasm");
    assert_e2e_wasm_and_native(&ops_mods, "1 0 20 0\n");
}

#[test]
fn adr0486_i4_nested_comments_strings_and_line_numbers() {
    let src = r#"module Lexical
let s1 = "line1
#if NOT_A_DIRECTIVE
line3"
let s2 = @"verb1
#else
verb3"
let s3 = """triple1
#endif
triple3"""
let c1 = '"'
let c2 = '\''
(*
#if IN_COMMENT
*)
(* outer (* nested
#elif ALSO_COMMENT
*) still in comment *)
// #if IN_LINE_COMMENT

#if OUTER // outer comment
  #if INNER // inner comment
  let v = 42
  #else // inner else
  let v = 0
  #endif // inner endif
#else // outer else
  #if INVALID_EXPR &&
  let v = -1
  #endif
#endif // outer endif

[<EntryPoint>]
let main _ =
    printfn "%d" v
    0
"#;

    let mut defines = BTreeSet::new();
    defines.insert("OUTER".to_owned());
    defines.insert("INNER".to_owned());
    let out = preprocess_source(src, &defines).expect("preprocess succeeds");
    assert_eq!(
        src.lines().count(),
        out.lines().count(),
        "line count preserved"
    );

    let opts = FSharpCompileOptions { defines };
    let mods = compile_program_with_options(&[SourceText::utf8("Lexical.fs", src)], &opts)
        .expect("lexical program compiles");
    assert_e2e_wasm_and_native(&mods, "42\n");

    // CRLF line endings and line numbers on downstream errors must be preserved.
    let err_src = "module LineCheck\r\n#if UNDEFINED\r\nlet skipped = 1\r\nlet skipped2 = 2\r\n#else\r\nlet kept = 1\r\n#endif\r\ntype W = class inherit Missing end\r\n";
    let pre = preprocess_source(err_src, &BTreeSet::new()).expect("preprocess crlf");
    assert_eq!(pre.matches("\r\n").count(), err_src.matches("\r\n").count());
    let err = compile_program(&FRONTEND, &[(Path::new("LineCheck.fs"), err_src)])
        .expect_err("LineCheck should fail on line 8");
    assert!(
        err.contains("LineCheck.fs:8:"),
        "expected error at line 8, got: {err}"
    );
}

#[test]
fn adr0486_i5_malformed_directives_and_bad_flags() {
    let defines = BTreeSet::new();
    let bad_sources = [
        ("unclosed_if", "module M\n#if FOO\nlet x = 1\n"),
        ("orphan_endif", "module M\n#endif\n"),
        ("orphan_else", "module M\n#else\n"),
        ("orphan_elif", "module M\n#elif FOO\n"),
        (
            "elif_after_else",
            "module M\n#if FOO\n#else\n#elif BAR\n#endif\n",
        ),
        (
            "else_after_else",
            "module M\n#if FOO\n#else\n#else\n#endif\n",
        ),
        (
            "elif_after_else_in_inactive",
            "module M\n#if OFF\n#if INNER\n#else\n#elif BAD\n#endif\n#endif\n",
        ),
        ("empty_if", "module M\n#if\n#endif\n"),
        ("trailing_and", "module M\n#if A &&\n#endif\n"),
        ("unclosed_paren", "module M\n#if (A\n#endif\n"),
        ("extra_paren", "module M\n#if A)\n#endif\n"),
        ("trailing_token", "module M\n#if A B\n#endif\n"),
        ("else_trailing", "module M\n#if A\n#else extra\n#endif\n"),
        ("endif_trailing", "module M\n#if A\n#endif extra\n"),
        (
            "elif_bad_on_taken",
            "module M\n#if COMPILED\n#elif\n#endif\n",
        ),
    ];
    for (name, src) in bad_sources {
        let err = preprocess_source(src, &defines)
            .expect_err(&format!("{name} must be rejected by preprocessor"));
        assert!(
            err.contains(':'),
            "{name} error should carry line:col: {err}"
        );
    }

    let tmp = TempDir::new("bad_flags");
    let src = tmp.write("f24_ifdef2.fs", F24_IFDEF2);
    let exe = tmp.path("out");

    let bad_cli_cases: &[&[&str]] = &[
        &["-d:"],
        &["--define:"],
        &["-d:A;B"],
        &["-d:A,B"],
        &["-d:1FOO"],
        &["-d", "A;B"],
        &["--define", "A B"],
    ];
    for flags in bad_cli_cases {
        let out = Command::new(env!("CARGO_BIN_EXE_mimoid-fsharp"))
            .args(*flags)
            .args([src.to_str().unwrap(), "-o", exe.to_str().unwrap()])
            .output()
            .expect("run mimoid-fsharp with bad flag");
        assert!(
            !out.status.success(),
            "flags {flags:?} unexpectedly succeeded"
        );
    }

    let missing_d = Command::new(env!("CARGO_BIN_EXE_mimoid-fsharp"))
        .args([src.to_str().unwrap(), "-d"])
        .output()
        .expect("run mimoid-fsharp with trailing -d");
    assert!(!missing_d.status.success());

    let missing_define = Command::new(env!("CARGO_BIN_EXE_mimoid-fsharp"))
        .args([src.to_str().unwrap(), "--define"])
        .output()
        .expect("run mimoid-fsharp with trailing --define");
    assert!(!missing_define.status.success());
}

#[test]
fn adr0486_a2_cli_help_and_dump_cst() {
    let help = Command::new(env!("CARGO_BIN_EXE_mimoid-fsharp"))
        .arg("--help")
        .output()
        .expect("run --help");
    assert!(help.status.success());
    let stderr = String::from_utf8_lossy(&help.stderr);
    assert!(
        stderr.contains("-d:<symbol>, --define:<symbol>")
            && stderr.contains("also accepts -d <symbol> and --define <symbol>"),
        "help missing -d/--define: {stderr}"
    );

    let tmp = TempDir::new("dump_cst");
    let src = tmp.write(
        "Dump.fs",
        "module Dump\n#if FOO\nlet x = 111\n#else\nlet x = 222\n#endif\n",
    );

    let cst_default = Command::new(env!("CARGO_BIN_EXE_mimoid-fsharp"))
        .args(["--dump-cst", src.to_str().unwrap()])
        .output()
        .expect("run --dump-cst default");
    assert!(
        cst_default.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&cst_default.stderr)
    );
    let out_default = String::from_utf8_lossy(&cst_default.stdout);
    assert!(out_default.contains("RULE(LetDecl) [5:1-"), "{out_default}");
    assert!(
        !out_default.contains("RULE(LetDecl) [3:1-"),
        "{out_default}"
    );

    let cst_foo = Command::new(env!("CARGO_BIN_EXE_mimoid-fsharp"))
        .args(["-d:FOO", "--dump-cst", src.to_str().unwrap()])
        .output()
        .expect("run --dump-cst -d:FOO");
    assert!(
        cst_foo.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&cst_foo.stderr)
    );
    let out_foo = String::from_utf8_lossy(&cst_foo.stdout);
    assert!(out_foo.contains("RULE(LetDecl) [3:1-"), "{out_foo}");
    assert!(!out_foo.contains("RULE(LetDecl) [5:1-"), "{out_foo}");
}
