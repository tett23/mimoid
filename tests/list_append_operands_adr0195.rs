//! ADR 0195: the list append runtime keeps the cells its result points to alive across the
//! borrowed `Drop` of its operands, and the x86_64 `__mimoid_append` frame holds every slot it
//! stores.

#[path = "support/busy_exe.rs"]
mod busy_exe;

use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, InlineHint, IntKind,
    MCORE_IR_SCHEMA_VERSION, PrimOp,
};
use mimoid::mcore::Purity;
use mimoid::mssa::{SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid::native::NativeOsKind;
use mimoid::native::x86_64::emit_x86_64_program;
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// mcore-ir builders
// ---------------------------------------------------------------------------

fn var(n: &str) -> FrontendExpr {
    FrontendExpr::Var(n.to_owned())
}

fn int(n: i64) -> FrontendExpr {
    FrontendExpr::IntLit(n)
}

fn prim(op: PrimOp, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Prim {
        op,
        kind: IntKind::Unresolved,
        args,
    }
}

fn app(f: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::App {
        func: f.to_owned(),
        args,
        is_tail: false,
    }
}

fn nil() -> FrontendExpr {
    FrontendExpr::MakeCon {
        tag: 0,
        ctor_name: "Nil".to_owned(),
        fields: Vec::new(),
    }
}

fn cons(h: FrontendExpr, t: FrontendExpr) -> FrontendExpr {
    FrontendExpr::MakeCon {
        tag: 1,
        ctor_name: "Cons".to_owned(),
        fields: vec![h, t],
    }
}

fn list(xs: &[i64]) -> FrontendExpr {
    xs.iter().rev().fold(nil(), |acc, &x| cons(int(x), acc))
}

/// `case scrut of [] -> on_nil; (h : t) -> on_cons`.
fn case_list(
    scrut: FrontendExpr,
    on_nil: FrontendExpr,
    h: &str,
    t: &str,
    on_cons: FrontendExpr,
) -> FrontendExpr {
    FrontendExpr::Case {
        scrutinee: Box::new(scrut),
        alts: vec![
            FrontendAlt {
                tag: 0,
                ctor_name: "Nil".to_owned(),
                bindings: Vec::new(),
                body: on_nil,
            },
            FrontendAlt {
                tag: 1,
                ctor_name: "Cons".to_owned(),
                bindings: vec![h.to_owned(), t.to_owned()],
                body: on_cons,
            },
        ],
        default: None,
    }
}

fn func(
    name: &str,
    is_pub: bool,
    params: &[&str],
    ty: ValType,
    body: FrontendExpr,
) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        param_types: vec![ty; params.len()],
        ret_type: ty,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        body,
    }
}

fn never_inline(mut f: FrontendFunc) -> FrontendFunc {
    f.inline_hint = InlineHint::Never;
    f
}

fn module(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs,
        origins: Vec::new(),
        cafs: Vec::new(),
    }
}

/// `single`, `cs`, `enc`, and `range` from the ADR's context section.
fn list_helpers() -> Vec<FrontendFunc> {
    let u = ValType::Unknown;
    vec![
        func("single", false, &["x"], u, cons(var("x"), nil())),
        func(
            "cs",
            false,
            &["xs"],
            u,
            case_list(
                var("xs"),
                nil(),
                "x",
                "r",
                prim(
                    PrimOp::Append,
                    vec![app("single", vec![var("x")]), app("cs", vec![var("r")])],
                ),
            ),
        ),
        func(
            "enc",
            false,
            &["xs"],
            u,
            case_list(
                var("xs"),
                int(0),
                "x",
                "r",
                prim(
                    PrimOp::Add,
                    vec![
                        prim(PrimOp::Add, vec![var("x"), int(1)]),
                        prim(PrimOp::Mul, vec![int(37), app("enc", vec![var("r")])]),
                    ],
                ),
            ),
        ),
        func(
            "range",
            false,
            &["i", "n"],
            u,
            FrontendExpr::If {
                cond: Box::new(prim(PrimOp::Gt, vec![var("i"), var("n")])),
                then_br: Box::new(nil()),
                else_br: Box::new(cons(
                    var("i"),
                    app(
                        "range",
                        vec![prim(PrimOp::Add, vec![var("i"), int(1)]), var("n")],
                    ),
                )),
            },
        ),
    ]
}

/// `strs a b = [chr a, chr b]`: a fresh list of fresh heap strings.
fn strs_func() -> FrontendFunc {
    never_inline(func(
        "strs",
        false,
        &["a", "b"],
        ValType::Unknown,
        cons(
            prim(PrimOp::CharToStr, vec![var("a")]),
            cons(prim(PrimOp::CharToStr, vec![var("b")]), nil()),
        ),
    ))
}

fn str_eq(a: FrontendExpr, b: &str) -> FrontendExpr {
    prim(PrimOp::StrEq, vec![a, FrontendExpr::StrLit(b.to_owned())])
}

fn if_then(cond: FrontendExpr, then_br: FrontendExpr, else_br: FrontendExpr) -> FrontendExpr {
    FrontendExpr::If {
        cond: Box::new(cond),
        then_br: Box::new(then_br),
        else_br: Box::new(else_br),
    }
}

/// `strs 97 98 ++ ["c"]`, then check that the result reads `["a", "b", "c"]`.
/// `strs`'s result is dropped right after the append. Returns 1 on success, 0 otherwise.
fn heap_heads_body() -> FrontendExpr {
    let r = prim(
        PrimOp::Append,
        vec![
            app("strs", vec![int(97), int(98)]),
            cons(prim(PrimOp::CharToStr, vec![int(99)]), nil()),
        ],
    );
    FrontendExpr::Let {
        name: "r".to_owned(),
        value: Box::new(r),
        purity: None,
        body: Box::new(case_list(
            var("r"),
            int(0),
            "h0",
            "t0",
            case_list(
                var("t0"),
                int(0),
                "h1",
                "t1",
                case_list(
                    var("t1"),
                    int(0),
                    "h2",
                    "t2",
                    if_then(
                        str_eq(var("h0"), "a"),
                        if_then(
                            str_eq(var("h1"), "b"),
                            if_then(str_eq(var("h2"), "c"), int(1), int(0)),
                            int(0),
                        ),
                        int(0),
                    ),
                ),
            ),
        )),
    }
}

/// `"ab" ++ "cd"` through a non-inlined function; returns 1 if it equals `"abcd"` and has 4 bytes.
fn string_append_funcs() -> Vec<FrontendFunc> {
    vec![
        never_inline(func(
            "cat",
            false,
            &["a", "b"],
            ValType::Unknown,
            prim(PrimOp::Append, vec![var("a"), var("b")]),
        )),
        func(
            "main",
            true,
            &[],
            ValType::Scalar,
            FrontendExpr::Let {
                name: "s".to_owned(),
                value: Box::new(app(
                    "cat",
                    vec![
                        FrontendExpr::StrLit("ab".to_owned()),
                        FrontendExpr::StrLit("cd".to_owned()),
                    ],
                )),
                purity: None,
                body: Box::new(if_then(
                    prim(
                        PrimOp::Eq,
                        vec![prim(PrimOp::StrLen, vec![var("s")]), int(4)],
                    ),
                    if_then(str_eq(var("s"), "abcd"), int(1), int(0)),
                    int(0),
                )),
            },
        ),
    ]
}

fn enc_expected(xs: &[i64]) -> i64 {
    xs.iter()
        .rev()
        .fold(0i64, |acc, &x| (x + 1).wrapping_add(acc.wrapping_mul(37)))
}

fn range_vec(n: i64) -> Vec<i64> {
    (1..=n).collect()
}

/// The `enc (cs [...])` inputs of the ADR's boundary table.
const CS_INPUTS: [i64; 6] = [0, 1, 2, 3, 63, 64];

fn cs_input(n: i64) -> Vec<i64> {
    if n == 3 { vec![1, 2, 4] } else { range_vec(n) }
}

// ---------------------------------------------------------------------------
// Running
// ---------------------------------------------------------------------------

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0195_{}_{}_{}",
        std::process::id(),
        seq,
        name
    ))
}

fn find_tool(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|c| c.is_file())
}

fn run_with_timeout(mut cmd: Command) -> Output {
    let mut child = busy_exe::spawn(cmd.stdout(Stdio::piped()).stderr(Stdio::piped()));
    let start = Instant::now();
    loop {
        if child.try_wait().expect("poll child").is_some() {
            return child.wait_with_output().expect("collect output");
        }
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            panic!("did not finish within 60 seconds");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The native target whose executables run on this host, if any.
fn host_native_target() -> Option<TargetTriple> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64AppleDarwin)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64UnknownLinuxGnu)
    } else {
        None
    }
}

const EXE_TARGETS: [TargetTriple; 3] = [
    TargetTriple::Wasm32Wasip1,
    TargetTriple::Aarch64AppleDarwin,
    TargetTriple::X86_64UnknownLinuxGnu,
];

/// Compiles `m` for `target` and returns the printed result of `main` when the host can run it.
fn run_exe(m: &FrontendCoreModule, target: TargetTriple, tag: &str) -> Option<String> {
    let opts = CompileOptions {
        target,
        emit: EmitKind::Exe,
        ..CompileOptions::default()
    };
    let out = compile_frontend_core(m, &opts).unwrap_or_else(|e| panic!("{tag} {target:?}: {e:?}"));
    let run = if target == TargetTriple::Wasm32Wasip1 {
        let wt = find_tool("wasmtime")?;
        let path = temp_file(&format!("{tag}.wasm"));
        fs::write(&path, &out.artifact).expect("write wasm");
        let mut cmd = Command::new(wt);
        cmd.arg("run").arg(&path);
        let run = run_with_timeout(cmd);
        let _ = fs::remove_file(&path);
        run
    } else {
        if host_native_target() != Some(target) {
            return None;
        }
        let path = temp_file(tag);
        fs::write(&path, &out.artifact).expect("write exe");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        let run = run_with_timeout(Command::new(&path));
        let _ = fs::remove_file(&path);
        run
    };
    assert!(
        run.status.success(),
        "{tag} {target:?}: status={:?} stderr={}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    Some(String::from_utf8_lossy(&run.stdout).trim().to_owned())
}

fn assert_exe_prints(m: &FrontendCoreModule, tag: &str, expected: &str) {
    for target in EXE_TARGETS {
        if let Some(got) = run_exe(m, target, tag) {
            assert_eq!(got, expected, "{tag} {target:?}");
        }
    }
}

fn main_module(body: FrontendExpr, extra: Vec<FrontendFunc>) -> FrontendCoreModule {
    let mut funcs = list_helpers();
    funcs.extend(extra);
    funcs.push(func("main", true, &[], ValType::Scalar, body));
    module(funcs)
}

/// One library export per check, each taking no argument and returning a scalar; the host
/// compares `__mimoid_heap_in_use` before and after each call and checks the returned value.
struct HeapCase {
    export: String,
    expected: i64,
}

fn heap_library_module(
    cases: &[(String, FrontendExpr)],
    extra: Vec<FrontendFunc>,
) -> FrontendCoreModule {
    let mut funcs = list_helpers();
    funcs.extend(extra);
    funcs.extend(
        cases
            .iter()
            .map(|(name, body)| func(name, true, &[], ValType::Scalar, body.clone())),
    );
    module(funcs)
}

fn check_heap_wasm(m: &FrontendCoreModule, cases: &[HeapCase], tag: &str) {
    let Some(node) = find_tool("node") else {
        return;
    };
    let opts = CompileOptions {
        target: TargetTriple::Wasm32UnknownUnknown,
        emit: EmitKind::StaticLib,
        ..CompileOptions::for_embedding()
    };
    let out = compile_frontend_core(m, &opts).unwrap_or_else(|e| panic!("{tag} wasm: {e:?}"));
    let wasm_path = temp_file(&format!("{tag}.wasm"));
    let js_path = temp_file(&format!("{tag}.mjs"));
    fs::write(&wasm_path, &out.wasm).expect("write wasm");
    let checks: String = cases
        .iter()
        .map(|c| {
            format!(
                "{{ const h0 = inst.exports.__mimoid_heap_in_use(); const r = inst.exports.{0}(); \
                 const h1 = inst.exports.__mimoid_heap_in_use(); \
                 if (r !== {1}n) throw new Error('{0}: got ' + r); \
                 if (h1 !== h0) throw new Error('{0}: heap ' + h0 + ' -> ' + h1); }}\n",
                c.export, c.expected
            )
        })
        .collect();
    let js = format!(
        "import fs from 'node:fs';\n\
         const {{ instance: inst }} = await WebAssembly.instantiate(fs.readFileSync({wasm_path:?}), {{}});\n\
         {checks}"
    );
    fs::write(&js_path, js).expect("write js");
    let run = run_with_timeout({
        let mut c = Command::new(node);
        c.arg(&js_path);
        c
    });
    let _ = fs::remove_file(&wasm_path);
    let _ = fs::remove_file(&js_path);
    assert!(
        run.status.success(),
        "{tag} wasm: status={:?} stderr={}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
}

fn check_heap_native(m: &FrontendCoreModule, cases: &[HeapCase], tag: &str) {
    let (Some(target), Some(cc)) = (host_native_target(), find_tool("cc")) else {
        return;
    };
    let opts = CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        ..CompileOptions::for_embedding()
    };
    let out = compile_frontend_core(m, &opts).unwrap_or_else(|e| panic!("{tag} {target:?}: {e:?}"));
    let a_path = temp_file(&format!("lib{tag}.a"));
    let c_path = temp_file(&format!("{tag}.c"));
    let exe_path = temp_file(tag);
    fs::write(&a_path, &out.artifact).expect("write archive");
    let decls: String = cases
        .iter()
        .map(|c| format!("extern int64_t {}(void);\n", c.export))
        .collect();
    let checks: String = cases
        .iter()
        .enumerate()
        .map(|(i, c)| {
            format!(
                "  {{ int64_t h0 = __mimoid_heap_in_use(); int64_t r = {0}(); \
                 int64_t h1 = __mimoid_heap_in_use(); \
                 if (r != {1}LL) {{ fprintf(stderr, \"{0}: got %lld\\n\", (long long)r); return {2}; }} \
                 if (h1 != h0) {{ fprintf(stderr, \"{0}: heap %lld -> %lld\\n\", (long long)h0, (long long)h1); return {3}; }} }}\n",
                c.export,
                c.expected,
                10 + 2 * i,
                11 + 2 * i
            )
        })
        .collect();
    let c_src = format!(
        "#include <stdint.h>\n#include <stdio.h>\n\
         extern int64_t __mimoid_heap_in_use(void);\n{decls}\
         int main(void) {{\n{checks}  return 0;\n}}\n"
    );
    fs::write(&c_path, c_src).expect("write c");
    let cst = Command::new(cc)
        .arg(&c_path)
        .arg(&a_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("cc");
    assert!(
        cst.status.success(),
        "{tag}: cc failed: {}",
        String::from_utf8_lossy(&cst.stderr)
    );
    let run = run_with_timeout(Command::new(&exe_path));
    for p in [&a_path, &c_path, &exe_path] {
        let _ = fs::remove_file(p);
    }
    assert!(
        run.status.success(),
        "{tag} {target:?}: status={:?} stderr={}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn adr0195_i1_append_matches_expected_enc() {
    let rows: [(&[i64], &[i64]); 4] = [(&[], &[]), (&[], &[2]), (&[1], &[]), (&[1], &[2])];
    for (xs, ys) in rows {
        let expected = enc_expected(&[xs, ys].concat());
        let body = app("enc", vec![prim(PrimOp::Append, vec![list(xs), list(ys)])]);
        let tag = format!("i1_lit_{}_{}", xs.len(), ys.len());
        assert_exe_prints(&main_module(body, Vec::new()), &tag, &expected.to_string());
    }
    for n in CS_INPUTS {
        let xs = cs_input(n);
        let expected = enc_expected(&xs);
        let body = app("enc", vec![app("cs", vec![list(&xs)])]);
        assert_exe_prints(
            &main_module(body, Vec::new()),
            &format!("i1_cs_{n}"),
            &expected.to_string(),
        );
    }
    assert_eq!(enc_expected(&[1, 2, 4]), 6958);
    assert_eq!(enc_expected(&[1, 2]), 113);
}

#[test]
fn adr0195_i1_i3_append_of_dropped_call_result() {
    let (cases, bodies): (Vec<HeapCase>, Vec<(String, FrontendExpr)>) = CS_INPUTS
        .iter()
        .map(|&n| {
            let xs = cs_input(n);
            let export = format!("run_cs_{n}");
            let src = if n == 3 {
                list(&xs)
            } else {
                app("range", vec![int(1), int(n)])
            };
            (
                HeapCase {
                    export: export.clone(),
                    expected: enc_expected(&xs),
                },
                (export, app("enc", vec![app("cs", vec![src])])),
            )
        })
        .unzip();
    let m = heap_library_module(&bodies, Vec::new());
    check_heap_wasm(&m, &cases, "i1_i3_cs");
    check_heap_native(&m, &cases, "i1_i3_cs");
}

#[test]
fn adr0195_i2_i3_heap_heads_survive_lhs_drop() {
    assert_exe_prints(
        &main_module(heap_heads_body(), vec![strs_func()]),
        "i2_strs",
        "1",
    );
    let cases = [HeapCase {
        export: "run_strs".to_owned(),
        expected: 1,
    }];
    let m = heap_library_module(
        &[("run_strs".to_owned(), heap_heads_body())],
        vec![strs_func()],
    );
    check_heap_wasm(&m, &cases, "i2_i3_strs");
    check_heap_native(&m, &cases, "i2_i3_strs");
}

#[test]
fn adr0195_i4_string_append_unchanged() {
    assert_exe_prints(&module(string_append_funcs()), "i4_str", "1");
}

/// Returns the displacements of every `[rbp + disp32]` operand in `code` (the emitter always uses
/// the `mod = 10` form with a REX prefix for 64-bit moves and `movsxd`).
fn rbp_disps(code: &[u8]) -> Vec<i32> {
    code.windows(7)
        .filter(|w| {
            (w[0] & 0xF0) == 0x40
                && matches!(w[1], 0x89 | 0x8B | 0x63 | 0x8D)
                && (w[2] & 0xC7) == 0x85
        })
        .map(|w| i32::from_le_bytes([w[3], w[4], w[5], w[6]]))
        .collect()
}

fn minimal_ssa_program() -> SsaProgram {
    SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "zero_fn".to_owned(),
            is_pub: true,
            params: Vec::new(),
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![SsaBlock {
                id: 0,
                params: Vec::new(),
                insts: vec![SsaInst::ConstInt { dst: 0, val: 42 }],
                term: SsaTerm::Return { val: 0 },
            }],
            num_vregs: 1,
            vreg_types: vec![ValType::Scalar],
            ret_type: ValType::Scalar,
            purity: Purity::TotalPure,
        }],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    }
}

#[test]
fn adr0195_a1_x86_64_append_frame() {
    // Only a program that appends gets `__mimoid_append`.
    let mut program = minimal_ssa_program();
    let main = &mut program.funcs[0];
    main.blocks[0].insts.push(SsaInst::BinOp {
        dst: 1,
        op: PrimOp::Append,
        kind: IntKind::Unresolved,
        lhs: 0,
        rhs: 0,
    });
    main.num_vregs = 2;
    main.vreg_types.push(ValType::HeapPtr);
    let obj = emit_x86_64_program(&program, NativeOsKind::LinuxGnu, false).expect("emit x86_64");
    let start = obj
        .symbols
        .iter()
        .find(|s| s.name == "__mimoid_append")
        .expect("__mimoid_append symbol")
        .offset;
    let end = obj
        .symbols
        .iter()
        .filter(|s| s.offset > start)
        .map(|s| s.offset)
        .min()
        .unwrap_or(obj.text.len());
    let code = &obj.text[start..end];
    // `push rbp; mov rbp, rsp; sub rsp, imm32`.
    let sub = code
        .windows(7)
        .position(|w| w[..3] == [0x48, 0x81, 0xEC])
        .expect("sub rsp, imm32 in __mimoid_append");
    let frame = i32::from_le_bytes([code[sub + 3], code[sub + 4], code[sub + 5], code[sub + 6]]);
    assert_eq!(frame % 16, 0, "frame {frame} keeps rsp 16-byte aligned");
    let deepest = rbp_disps(code).into_iter().min().expect("rbp slots");
    assert!(
        -deepest <= frame,
        "__mimoid_append stores at rbp{deepest} but its frame is {frame} bytes"
    );

    let body = app(
        "enc",
        vec![prim(PrimOp::Append, vec![list(&[1]), list(&[2])])],
    );
    if let Some(got) = run_exe(
        &main_module(body, Vec::new()),
        TargetTriple::X86_64UnknownLinuxGnu,
        "a1_x86_64",
    ) {
        assert_eq!(got, "113");
    }
}
