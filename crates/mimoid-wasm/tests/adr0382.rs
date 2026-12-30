//! ADR 0382: read-only Haskell file opening under the unique WASI `.` preopen.

#[path = "../../mimoid-ir/tests/support/adr0170_cases.rs"]
mod cases;

use cases::{entry, func, int, let_, lower, module, prim, var};
use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{FrontendExpr as E, FrontendHostEffect, FrontendValType};
use mimoid_ir::mcore::{PrimOp, Purity};
use mimoid_ir::options::DEFAULT_HOST_IMPORT_MODULE;
use mimoid_ir::{AbiManifest, CompileOptions, RtHostEffects, TargetTriple};
use mimoid_wasm::wasm::emit_wasm_with_options;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const RC_NOT_FOUND: i64 = -1;
const RC_PERMISSION: i64 = -2;
const RC_UNSUPPORTED: i64 = -3;
const RC_WRONG_TYPE: i64 = -7;
const RC_CLOSED: i64 = -9;
const RC_WRONG_WAY: i64 = -10;

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

fn host_effect(op: &str, params: &[FrontendValType]) -> FrontendHostEffect {
    FrontendHostEffect {
        eff: None,
        op: op.to_owned(),
        params: params.to_vec(),
        ret: FrontendValType::Scalar,
        purity: Purity::MutOrHostEffect,
        import_module: Some(DEFAULT_HOST_IMPORT_MODULE.to_owned()),
        import_name: Some(op.to_owned()),
        metered: false,
    }
}

fn host_call(op: &str, args: Vec<E>) -> E {
    E::HostCall {
        eff: None,
        op: op.to_owned(),
        args,
    }
}

fn str_lit(s: &str) -> E {
    E::StrLit(s.to_owned())
}

fn bytes_with(bytes: &[u8]) -> E {
    let init = prim(PrimOp::BytesNew, vec![int(bytes.len() as i64)]);
    let body = bytes
        .iter()
        .enumerate()
        .rev()
        .fold(var("b"), |acc, (i, &byte)| {
            let_(
                "_s",
                prim(
                    PrimOp::BytesSet,
                    vec![var("b"), int(i as i64), int(i64::from(byte))],
                ),
                acc,
            )
        });
    let_("b", init, body)
}

fn print_i64(expr: E) -> E {
    let_(
        "_p",
        host_call("rt_putstr", vec![prim(PrimOp::IntToStr, vec![expr])]),
        host_call("rt_putstr", vec![str_lit("\n")]),
    )
}

fn print_bytes(buf: E, len: E) -> E {
    let_(
        "_w",
        host_call("rt_hput_bytes", vec![int(1), buf, len]),
        host_call("rt_putstr", vec![str_lit("\n")]),
    )
}

fn full_handle_effects() -> Vec<FrontendHostEffect> {
    const P: FrontendValType = FrontendValType::HeapPtr;
    const I: FrontendValType = FrontendValType::Scalar;
    vec![
        host_effect("rt_putstr", &[P]),
        host_effect("rt_hopen", &[P, I]),
        host_effect("rt_hget_some_into", &[I, P, I]),
        host_effect("rt_hput_bytes", &[I, P, I]),
        host_effect("rt_hclose", &[I]),
        host_effect("rt_hcheck", &[I, I]),
        host_effect("rt_hwait", &[I, I]),
        host_effect("rt_handle_encoding", &[I]),
        host_effect("rt_handle_set_encoding", &[I, I]),
    ]
}

fn compile_with_effects(
    effects: Vec<FrontendHostEffect>,
    funcs: Vec<mimoid_ir::frontend_ir::FrontendFunc>,
) -> Vec<u8> {
    let mut m = module(funcs);
    m.host_effects = effects;
    let opts = CompileOptions {
        target: TargetTriple::Wasm32Wasip1,
        rt_host_effects: RtHostEffects::Wasi,
        optimize: false,
        ..CompileOptions::default()
    };
    let ssa = lower(&m, &opts);
    let abi = AbiManifest::from_ssa(&ssa);
    emit_wasm_with_options(&ssa, &opts, &abi).expect("emit wasm")
}

fn read_u32_leb(bytes: &[u8], pos: &mut usize) -> u32 {
    let mut result = 0u32;
    let mut shift = 0u32;
    loop {
        let b = bytes[*pos];
        *pos += 1;
        result |= u32::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            return result;
        }
        shift += 7;
    }
}

fn wasm_imports(bytes: &[u8]) -> Vec<(String, String)> {
    assert_eq!(&bytes[..8], b"\0asm\x01\0\0\0");
    let mut pos = 8;
    let mut out = Vec::new();
    while pos < bytes.len() {
        let id = bytes[pos];
        pos += 1;
        let size = read_u32_leb(bytes, &mut pos) as usize;
        let end = pos + size;
        if id == 2 {
            let count = read_u32_leb(bytes, &mut pos);
            for _ in 0..count {
                let mlen = read_u32_leb(bytes, &mut pos) as usize;
                let module = std::str::from_utf8(&bytes[pos..pos + mlen])
                    .unwrap()
                    .to_owned();
                pos += mlen;
                let nlen = read_u32_leb(bytes, &mut pos) as usize;
                let name = std::str::from_utf8(&bytes[pos..pos + nlen])
                    .unwrap()
                    .to_owned();
                pos += nlen;
                let kind = bytes[pos];
                pos += 1;
                if kind == 0 {
                    let _ = read_u32_leb(bytes, &mut pos);
                } else {
                    panic!("unexpected import kind {kind}");
                }
                out.push((module, name));
            }
            break;
        }
        pos = end;
    }
    out
}

fn find_tool(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|c| c.is_file())
}

fn run_with_timeout(mut cmd: Command, what: &str) -> Output {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {what}: {e:?}"));
    let start = Instant::now();
    loop {
        if child.try_wait().expect("poll child").is_some() {
            return child.wait_with_output().expect("collect output");
        }
        if start.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let out = child.wait_with_output().expect("collect output");
            panic!(
                "{what} timed out\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "mimoid_wasm_adr0382_{tag}_{}_{}",
            std::process::id(),
            seq
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn find_wasmtime() -> Option<PathBuf> {
    find_tool("wasmtime").or_else(|| find_tool("wasmtime.exe"))
}

/// Runs a wasm32-wasip1 executable with `wasmtime`; `None` when `wasmtime` is absent.
fn run_wasi(
    wasm: &[u8],
    dir: &Path,
    args: &[&str],
    stdin_data: Option<&[u8]>,
    tag: &str,
) -> Option<Output> {
    let wt = find_wasmtime()?;
    let wasm_path = dir.join("prog.wasm");
    fs::write(&wasm_path, wasm).expect("write wasm");
    let mut cmd = Command::new(wt);
    cmd.arg("run");
    for a in args {
        cmd.arg(a);
    }
    cmd.arg(&wasm_path);
    if stdin_data.is_some() {
        cmd.stdin(Stdio::piped());
    }
    if let Some(data) = stdin_data {
        let mut child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| panic!("spawn {tag}: {e:?}"));
        use std::io::Write;
        child.stdin.take().unwrap().write_all(data).unwrap();
        let start = Instant::now();
        loop {
            if child.try_wait().expect("poll child").is_some() {
                return Some(child.wait_with_output().expect("collect output"));
            }
            if start.elapsed() > Duration::from_secs(10) {
                let _ = child.kill();
                panic!("{tag} timed out");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    } else {
        Some(run_with_timeout(cmd, tag))
    }
}

fn stdout_str(out: &Output) -> String {
    assert_eq!(
        out.status.code(),
        Some(0),
        "unexpected exit: {:?}\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout.clone())
        .expect("utf8 stdout")
        .strip_suffix("0\n")
        .expect("wasm entry prints return value 0")
        .to_owned()
}

/// Helper: builds a program that opens `path` with `mode`.
/// On success prints `OK:<handle>:<bytes>` (if `read_bytes`), else prints `ERR:<code>`.
fn open_and_read_program(path: E, mode: i64) -> Vec<u8> {
    let body = let_(
        "h",
        host_call("rt_hopen", vec![path, int(mode)]),
        cases::if_(
            prim(PrimOp::Lt, vec![var("h"), int(0)]),
            let_(
                "_p",
                host_call("rt_putstr", vec![str_lit("ERR:")]),
                let_("_p2", print_i64(var("h")), int(0)),
            ),
            let_(
                "buf",
                prim(PrimOp::BytesNew, vec![int(64)]),
                let_(
                    "n",
                    host_call("rt_hget_some_into", vec![var("h"), var("buf"), int(64)]),
                    let_(
                        "_p1",
                        host_call("rt_putstr", vec![str_lit("OK:")]),
                        let_(
                            "_p2",
                            host_call("rt_putstr", vec![prim(PrimOp::IntToStr, vec![var("h")])]),
                            let_(
                                "_p3",
                                host_call("rt_putstr", vec![str_lit(":")]),
                                let_(
                                    "_p4",
                                    print_bytes(var("buf"), var("n")),
                                    let_("_c", host_call("rt_hclose", vec![var("h")]), int(0)),
                                ),
                            ),
                        ),
                    ),
                ),
            ),
        ),
    );
    compile_with_effects(full_handle_effects(), vec![entry(body)])
}

#[test]
fn adr0382_i1_a1_a2_reads_only_in_preopened_directory() {
    let tmp = TempDir::new("i1");
    let root = tmp.path().join("root");
    let other = tmp.path().join("other");
    let outside = tmp.path().join("outside.txt");
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::create_dir_all(&other).unwrap();
    fs::write(&outside, "SECRET").unwrap();
    fs::write(root.join("utf8.txt"), "あいう").unwrap();
    fs::write(root.join("sub/nested.txt"), "nested-ok").unwrap();
    fs::write(root.join("..dotfile"), "dots-ok").unwrap();
    fs::write(root.join("a..b.txt"), "mid-dots-ok").unwrap();
    fs::write(other.join("utf8.txt"), "wrong-dir").unwrap();
    #[cfg(unix)]
    {
        symlink(&outside, root.join("link_out.txt")).unwrap();
        symlink(root.join("utf8.txt"), root.join("link_in.txt")).unwrap();
    }

    let dir_arg = format!("{}::.", root.display());
    let other_arg = format!("{}::other", other.display());
    let dup_arg = format!("{}::.", other.display());

    // Valid UTF-8 file, nested file, and filenames containing `..` as substring.
    for (rel, expected) in [
        ("utf8.txt", "OK:3:あいう\n"),
        ("sub/nested.txt", "OK:3:nested-ok\n"),
        ("..dotfile", "OK:3:dots-ok\n"),
        ("a..b.txt", "OK:3:mid-dots-ok\n"),
    ] {
        let wasm = open_and_read_program(str_lit(rel), 0);
        let imports = wasm_imports(&wasm);
        let names: Vec<&str> = imports
            .iter()
            .filter(|(m, _)| m == "wasi_snapshot_preview1")
            .map(|(_, n)| n.as_str())
            .collect();
        for required in [
            "fd_prestat_get",
            "fd_prestat_dir_name",
            "path_open",
            "fd_close",
            "fd_filestat_get",
        ] {
            assert!(
                names.contains(&required),
                "missing WASI import {required} with rt_hopen: {names:?}"
            );
        }
        let Some(out) = run_wasi(&wasm, tmp.path(), &["--dir", &dir_arg], None, rel) else {
            return;
        };
        assert_eq!(stdout_str(&out), expected, "path={rel}");
    }

    // No preopen fails.
    let wasm = open_and_read_program(str_lit("utf8.txt"), 0);
    let Some(out) = run_wasi(&wasm, tmp.path(), &[], None, "no_preopen") else {
        return;
    };
    assert_eq!(stdout_str(&out), format!("ERR:{RC_PERMISSION}\n"));

    // Only non-`.` preopen fails.
    let Some(out) = run_wasi(
        &wasm,
        tmp.path(),
        &["--dir", &other_arg],
        None,
        "other_preopen",
    ) else {
        return;
    };
    assert_eq!(stdout_str(&out), format!("ERR:{RC_PERMISSION}\n"));

    // Duplicate `.` preopen fails (not unique).
    let Some(out) = run_wasi(
        &wasm,
        tmp.path(),
        &["--dir", &dir_arg, "--dir", &dup_arg],
        None,
        "dup_preopen",
    ) else {
        return;
    };
    assert_eq!(stdout_str(&out), format!("ERR:{RC_PERMISSION}\n"));

    // Missing file returns ENOENT -> RC_NOT_FOUND (-1).
    let wasm_missing = open_and_read_program(str_lit("missing.txt"), 0);
    let Some(out) = run_wasi(
        &wasm_missing,
        tmp.path(),
        &["--dir", &dir_arg],
        None,
        "missing",
    ) else {
        return;
    };
    assert_eq!(stdout_str(&out), format!("ERR:{RC_NOT_FOUND}\n"));

    // Directory returns RC_WRONG_TYPE (-7).
    let wasm_dir = open_and_read_program(str_lit("sub"), 0);
    let Some(out) = run_wasi(&wasm_dir, tmp.path(), &["--dir", &dir_arg], None, "dir") else {
        return;
    };
    assert_eq!(stdout_str(&out), format!("ERR:{RC_WRONG_TYPE}\n"));

    // Absolute path and parent traversal components are rejected.
    for bad in [
        outside.to_str().unwrap(),
        "/etc/passwd",
        "../outside.txt",
        "sub/../../outside.txt",
        "sub/../utf8.txt",
        "..",
        "sub/..",
    ] {
        let wasm_bad = open_and_read_program(str_lit(bad), 0);
        let Some(out) = run_wasi(&wasm_bad, tmp.path(), &["--dir", &dir_arg], None, bad) else {
            return;
        };
        assert_eq!(
            stdout_str(&out),
            format!("ERR:{RC_PERMISSION}\n"),
            "bad={bad}"
        );
    }

    // Empty path and embedded NUL fail with RC_NOT_FOUND (-1).
    for (tag, bytes) in [("empty", &b""[..]), ("nul", &b"a\0b"[..])] {
        let wasm_bad = open_and_read_program(bytes_with(bytes), 0);
        let Some(out) = run_wasi(&wasm_bad, tmp.path(), &["--dir", &dir_arg], None, tag) else {
            return;
        };
        assert_eq!(
            stdout_str(&out),
            format!("ERR:{RC_NOT_FOUND}\n"),
            "tag={tag}"
        );
    }

    // Symlink final components (both outside and inside preopen) are not followed.
    #[cfg(unix)]
    for sym in ["link_out.txt", "link_in.txt"] {
        let wasm_sym = open_and_read_program(str_lit(sym), 0);
        let Some(out) = run_wasi(&wasm_sym, tmp.path(), &["--dir", &dir_arg], None, sym) else {
            return;
        };
        assert_eq!(
            stdout_str(&out),
            format!("ERR:{RC_PERMISSION}\n"),
            "sym={sym}"
        );
    }

    // Write/Append/ReadWrite and invalid modes are rejected.
    for mode in [1, 2, 3, -1, 4] {
        let wasm_mode = open_and_read_program(str_lit("utf8.txt"), mode);
        let Some(out) = run_wasi(&wasm_mode, tmp.path(), &["--dir", &dir_arg], None, "mode") else {
            return;
        };
        assert_eq!(
            stdout_str(&out),
            format!("ERR:{RC_UNSUPPORTED}\n"),
            "mode={mode}"
        );
    }

    // Check read-only handle properties: encoding, hcheck, write rejection.
    let body = let_(
        "h",
        host_call("rt_hopen", vec![str_lit("utf8.txt"), int(0)]),
        let_(
            "chk_r",
            host_call("rt_hcheck", vec![var("h"), int(0)]),
            let_(
                "chk_w",
                host_call("rt_hcheck", vec![var("h"), int(1)]),
                let_(
                    "chk_e",
                    host_call("rt_hcheck", vec![var("h"), int(2)]),
                    let_(
                        "enc0",
                        host_call("rt_handle_encoding", vec![var("h")]),
                        let_(
                            "senc",
                            host_call("rt_handle_set_encoding", vec![var("h"), int(2)]),
                            let_(
                                "enc1",
                                host_call("rt_handle_encoding", vec![var("h")]),
                                let_(
                                    "w",
                                    host_call(
                                        "rt_hput_bytes",
                                        vec![var("h"), str_lit("x"), int(1)],
                                    ),
                                    let_(
                                        "in_enc",
                                        host_call("rt_handle_encoding", vec![int(0)]),
                                        let_(
                                            "_c",
                                            host_call("rt_hclose", vec![var("h")]),
                                            let_(
                                                "_o0",
                                                print_i64(var("chk_r")),
                                                let_(
                                                    "_o1",
                                                    print_i64(var("chk_w")),
                                                    let_(
                                                        "_o2",
                                                        print_i64(var("chk_e")),
                                                        let_(
                                                            "_o3",
                                                            print_i64(var("enc0")),
                                                            let_(
                                                                "_o4",
                                                                print_i64(var("senc")),
                                                                let_(
                                                                    "_o5",
                                                                    print_i64(var("enc1")),
                                                                    let_(
                                                                        "_o6",
                                                                        print_i64(var("w")),
                                                                        let_(
                                                                            "_o7",
                                                                            print_i64(var(
                                                                                "in_enc",
                                                                            )),
                                                                            int(0),
                                                                        ),
                                                                    ),
                                                                ),
                                                            ),
                                                        ),
                                                    ),
                                                ),
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    ),
                ),
            ),
        ),
    );
    let wasm_props = compile_with_effects(full_handle_effects(), vec![entry(body)]);
    let Some(out) = run_wasi(&wasm_props, tmp.path(), &["--dir", &dir_arg], None, "props") else {
        return;
    };
    assert_eq!(
        stdout_str(&out),
        format!("0\n{RC_WRONG_WAY}\n0\n0\n0\n2\n{RC_WRONG_WAY}\n0\n")
    );
}

#[test]
fn adr0382_i2_a2_closed_handle_does_not_alias() {
    let tmp = TempDir::new("i2");
    let root = tmp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("first.txt"), "FIRST").unwrap();
    fs::write(root.join("second.txt"), "SECOND").unwrap();
    let dir_arg = format!("{}::.", root.display());

    // Open first.txt -> h1, close h1, open second.txt -> h2.
    // Verify h2 != h1, operations on h1 return RC_CLOSED (and hClose is idempotent),
    // truncated handle (h2 + 2^32) returns RC_CLOSED, and h2 reads SECOND.
    let bindings = [
        (
            "h1",
            host_call("rt_hopen", vec![str_lit("first.txt"), int(0)]),
        ),
        ("c1", host_call("rt_hclose", vec![var("h1")])),
        ("c1_again", host_call("rt_hclose", vec![var("h1")])),
        (
            "h2",
            host_call("rt_hopen", vec![str_lit("second.txt"), int(0)]),
        ),
        ("buf", prim(PrimOp::BytesNew, vec![int(16)])),
        (
            "r_old",
            host_call("rt_hget_some_into", vec![var("h1"), var("buf"), int(16)]),
        ),
        ("chk_old", host_call("rt_hcheck", vec![var("h1"), int(0)])),
        ("enc_old", host_call("rt_handle_encoding", vec![var("h1")])),
        (
            "senc_old",
            host_call("rt_handle_set_encoding", vec![var("h1"), int(1)]),
        ),
        (
            "put_old",
            host_call("rt_hput_bytes", vec![var("h1"), str_lit("z"), int(1)]),
        ),
        ("wait_old", host_call("rt_hwait", vec![var("h1"), int(10)])),
        ("wait_new", host_call("rt_hwait", vec![var("h2"), int(10)])),
        (
            "r_trunc",
            host_call(
                "rt_hget_some_into",
                vec![
                    prim(PrimOp::Add, vec![var("h2"), int(1_i64 << 32)]),
                    var("buf"),
                    int(16),
                ],
            ),
        ),
        (
            "r_new",
            host_call("rt_hget_some_into", vec![var("h2"), var("buf"), int(16)]),
        ),
        ("_c2", host_call("rt_hclose", vec![var("h2")])),
        ("_p0", print_i64(var("h1"))),
        ("_p1", print_i64(var("h2"))),
        ("_p2", print_i64(var("c1"))),
        ("_p3", print_i64(var("c1_again"))),
        ("_p4", print_i64(var("r_old"))),
        ("_p5", print_i64(var("chk_old"))),
        ("_p6", print_i64(var("enc_old"))),
        ("_p7", print_i64(var("senc_old"))),
        ("_p8", print_i64(var("put_old"))),
        ("_p8b", print_i64(var("wait_old"))),
        ("_p8c", print_i64(var("wait_new"))),
        ("_p9", print_i64(var("r_trunc"))),
    ];
    let body = bindings
        .into_iter()
        .rev()
        .fold(print_bytes(var("buf"), var("r_new")), |acc, (k, v)| {
            let_(k, v, acc)
        });
    let wasm = compile_with_effects(full_handle_effects(), vec![entry(body)]);
    let Some(out) = run_wasi(&wasm, tmp.path(), &["--dir", &dir_arg], None, "alias") else {
        return;
    };
    assert_eq!(
        stdout_str(&out),
        format!(
            "3\n4\n0\n0\n{RC_CLOSED}\n{RC_CLOSED}\n{RC_CLOSED}\n{RC_CLOSED}\n{RC_CLOSED}\n{RC_CLOSED}\n{RC_UNSUPPORTED}\n{RC_CLOSED}\nSECOND\n"
        )
    );

    // Open > 16 files sequentially to exercise handle table growth (16 -> 32) and non-reuse.
    let loop_fn = func(
        "grow",
        &[("i", ValType::Scalar), ("prev", ValType::Scalar)],
        ValType::Scalar,
        cases::if_(
            prim(PrimOp::Eq, vec![var("i"), int(25)]),
            var("prev"),
            let_(
                "h",
                host_call("rt_hopen", vec![str_lit("first.txt"), int(0)]),
                let_(
                    "_c",
                    host_call("rt_hclose", vec![var("h")]),
                    let_(
                        "ok",
                        cases::if_(
                            prim(PrimOp::Gt, vec![var("h"), var("prev")]),
                            var("h"),
                            int(-999),
                        ),
                        E::App {
                            func: "grow".to_owned(),
                            args: vec![prim(PrimOp::Add, vec![var("i"), int(1)]), var("ok")],
                            is_tail: true,
                        },
                    ),
                ),
            ),
        ),
    );
    let wasm_grow = compile_with_effects(
        full_handle_effects(),
        vec![
            loop_fn,
            entry(print_i64(E::App {
                func: "grow".to_owned(),
                args: vec![int(0), int(2)],
                is_tail: false,
            })),
        ],
    );
    let Some(out) = run_wasi(&wasm_grow, tmp.path(), &["--dir", &dir_arg], None, "grow") else {
        return;
    };
    assert_eq!(stdout_str(&out), "27\n");

    // Also verify stdin buffered read (rt_hwait) does not leak into a file handle.
    let body_stdin_iso = let_(
        "w",
        host_call("rt_hwait", vec![int(0), int(100)]),
        let_(
            "h",
            host_call("rt_hopen", vec![str_lit("second.txt"), int(0)]),
            let_(
                "buf",
                prim(PrimOp::BytesNew, vec![int(16)]),
                let_(
                    "n",
                    host_call("rt_hget_some_into", vec![var("h"), var("buf"), int(16)]),
                    let_(
                        "_p0",
                        print_i64(var("w")),
                        let_(
                            "_p1",
                            print_bytes(var("buf"), var("n")),
                            let_("_c", host_call("rt_hclose", vec![var("h")]), int(0)),
                        ),
                    ),
                ),
            ),
        ),
    );
    let wasm_iso = compile_with_effects(full_handle_effects(), vec![entry(body_stdin_iso)]);
    let Some(out) = run_wasi(
        &wasm_iso,
        tmp.path(),
        &["--dir", &dir_arg],
        Some(b"STDIN_DATA"),
        "stdin_iso",
    ) else {
        return;
    };
    assert_eq!(stdout_str(&out), "1\nSECOND\n");
}

#[test]
fn adr0382_i3_a3_standard_handles_without_preopen() {
    const P: FrontendValType = FrontendValType::HeapPtr;
    const I: FrontendValType = FrontendValType::Scalar;
    let effects = vec![
        host_effect("rt_putstr", &[P]),
        host_effect("rt_hget_some_into", &[I, P, I]),
        host_effect("rt_hput_bytes", &[I, P, I]),
        host_effect("rt_hclose", &[I]),
    ];
    let body = let_(
        "buf",
        prim(PrimOp::BytesNew, vec![int(16)]),
        let_(
            "n",
            host_call("rt_hget_some_into", vec![int(0), var("buf"), int(16)]),
            let_(
                "_w",
                host_call("rt_hput_bytes", vec![int(1), var("buf"), var("n")]),
                let_("_p", host_call("rt_putstr", vec![str_lit("!")]), int(0)),
            ),
        ),
    );
    let wasm = compile_with_effects(effects, vec![entry(body)]);
    let imports = wasm_imports(&wasm);
    let names: Vec<&str> = imports
        .iter()
        .filter(|(m, _)| m == "wasi_snapshot_preview1")
        .map(|(_, n)| n.as_str())
        .collect();
    for forbidden in [
        "fd_prestat_get",
        "fd_prestat_dir_name",
        "path_open",
        "fd_close",
        "fd_filestat_get",
    ] {
        assert!(
            !names.contains(&forbidden),
            "unexpected WASI import {forbidden} without rt_hopen: {names:?}"
        );
    }

    let tmp = TempDir::new("i3");
    let Some(out) = run_wasi(&wasm, tmp.path(), &[], Some(b"hello"), "stdio") else {
        return;
    };
    assert_eq!(stdout_str(&out), "hello!");
}
