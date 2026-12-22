//! ADR 0181: `FloatToBits` and `BitsToFloat` keep the bits, and `Float64` arithmetic rounds once per
//! operation, in the written order, on every target.

#[path = "../crates/mimoid-ir/tests/support/adr0170_cases.rs"]
mod cases;

#[path = "support/busy_exe.rs"]
mod busy_exe;

use cases::{app, entry, func, int, module, prim, var};
use mimoid::builtins::ValType;
use mimoid::frontend_ir::{FrontendExpr as E, FrontendFunc, PrimOp, parse_frontend_core_binary};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

fn find_tool(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|c| c.is_file())
}

/// The targets that this machine can run.
fn targets() -> Vec<TargetTriple> {
    let native = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64AppleDarwin)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64UnknownLinuxGnu)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64UnknownLinuxGnu)
    } else {
        None
    };
    let wasm = find_tool("wasmtime").map(|_| TargetTriple::Wasm32Wasip1);
    native.into_iter().chain(wasm).collect()
}

fn run(funcs: Vec<FrontendFunc>, target: TargetTriple, optimize: bool) -> i64 {
    let opts = CompileOptions {
        target,
        emit: EmitKind::Exe,
        optimize,
        ..CompileOptions::default()
    };
    let bytes = compile_frontend_core(&module(funcs), &opts)
        .expect("compile")
        .artifact;
    let path = std::env::temp_dir().join(format!(
        "mimoid_adr0181_{}_{}",
        std::process::id(),
        TEST_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&path, bytes).expect("write program");
    let mut cmd = if target == TargetTriple::Wasm32Wasip1 {
        let mut cmd = Command::new(find_tool("wasmtime").expect("wasmtime"));
        cmd.arg("run").arg(&path);
        cmd
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        Command::new(&path)
    };
    let out = busy_exe::output(&mut cmd);
    let _ = fs::remove_file(&path);
    assert!(
        out.status.success(),
        "{target:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    text.trim()
        .parse()
        .unwrap_or_else(|_| panic!("{target:?}: {text:?}"))
}

/// Runs a program that adds up `1 << i` for each check `i` that holds, and expects all of them.
fn check_all(what: &str, funcs: &[FrontendFunc], checks: &[E]) {
    assert!(checks.len() < 63);
    let sum = checks.iter().enumerate().fold(int(0), |acc, (i, check)| {
        let bit = cases::if_(check.clone(), int(1 << i), int(0));
        prim(PrimOp::BitOr, vec![acc, bit])
    });
    let mut all = funcs.to_vec();
    all.push(entry(sum));
    for target in targets() {
        for optimize in [false, true] {
            let got = run(all.clone(), target, optimize);
            let bad: Vec<usize> = (0..checks.len()).filter(|i| got >> i & 1 == 0).collect();
            assert!(
                bad.is_empty(),
                "{what}: checks {bad:?} fail on {target:?}, optimize = {optimize}"
            );
        }
    }
}

fn eq(x: E, y: E) -> E {
    prim(PrimOp::Eq, vec![x, y])
}

fn to_bits(x: E) -> E {
    prim(PrimOp::FloatToBits, vec![x])
}

fn of_bits(x: E) -> E {
    prim(PrimOp::BitsToFloat, vec![x])
}

const F: ValType = ValType::Float64;
const I: ValType = ValType::Scalar;

#[test]
fn adr0181_i4_bit_casts_agree_on_every_target() {
    let values = [
        0.0,
        -0.0,
        1.0,
        -1.5,
        f64::from_bits(1),
        -f64::MIN_POSITIVE,
        f64::MAX,
        f64::INFINITY,
        f64::NEG_INFINITY,
        9_007_199_254_740_993.0,
        0.1,
    ];
    let funcs = [
        func("bits", &[("x", F)], I, to_bits(var("x"))),
        func("float", &[("n", I)], F, of_bits(var("n"))),
        // The float goes through a reference cell, where every value has the uniform form.
        func(
            "cell",
            &[("n", I)],
            I,
            to_bits(prim(
                PrimOp::RefGet,
                vec![prim(PrimOp::RefNew, vec![of_bits(var("n"))])],
            )),
        ),
        // The results are used as numbers of their own kinds.
        func(
            "next",
            &[("x", F)],
            F,
            of_bits(prim(PrimOp::Add, vec![to_bits(var("x")), int(1)])),
        ),
        func(
            "negated",
            &[("n", I)],
            I,
            to_bits(prim(PrimOp::FNeg, vec![of_bits(var("n"))])),
        ),
    ];
    for x in values {
        let bits = x.to_bits() as i64;
        check_all(
            &format!("{x:e}"),
            &funcs,
            &[
                eq(to_bits(E::FloatLit(x)), int(bits)),
                eq(app("bits", vec![E::FloatLit(x)]), int(bits)),
                eq(to_bits(of_bits(int(bits))), int(bits)),
                eq(app("bits", vec![app("float", vec![int(bits)])]), int(bits)),
                eq(app("cell", vec![int(bits)]), int(bits)),
                eq(app("negated", vec![int(bits)]), int((-x).to_bits() as i64)),
                prim(PrimOp::FEq, vec![of_bits(int(bits)), E::FloatLit(x)]),
                prim(
                    PrimOp::FEq,
                    vec![app("float", vec![int(bits)]), E::FloatLit(x)],
                ),
            ],
        );
    }
    check_all(
        "the next value",
        &funcs,
        &[prim(
            PrimOp::FEq,
            vec![
                app("next", vec![E::FloatLit(1.0)]),
                E::FloatLit(1.0f64.next_up()),
            ],
        )],
    );
}

#[test]
fn adr0181_i4_bit_casts_survive_the_binary_form() {
    let program = module(vec![entry(to_bits(of_bits(int(1))))]);
    let bytes = program.to_binary_bytes();
    assert_eq!(parse_frontend_core_binary(&bytes), Ok(program));
}

#[test]
fn adr0181_i3_each_operation_rounds_in_the_written_order() {
    let f = |op, x, y| prim(op, vec![x, y]);
    let mul_sub = |x, y, z| f(PrimOp::FSub, f(PrimOp::FMul, x, y), z);
    let add_sub = |x: E, y| f(PrimOp::FSub, f(PrimOp::FAdd, x.clone(), y), x);
    let mul_div = |x, y: E| f(PrimOp::FDiv, f(PrimOp::FMul, x, y.clone()), y);
    let lit = E::FloatLit;
    let funcs = [
        func(
            "mulSub",
            &[("x", F), ("y", F), ("z", F)],
            F,
            mul_sub(var("x"), var("y"), var("z")),
        ),
        func(
            "addSub",
            &[("x", F), ("y", F)],
            F,
            add_sub(var("x"), var("y")),
        ),
        func(
            "mulDiv",
            &[("x", F), ("y", F)],
            F,
            mul_div(var("x"), var("y")),
        ),
    ];
    // A fused multiply-subtract gives -1 here.
    let (x, y, z) = (134_217_729.0, 134_217_727.0, 18_014_398_509_481_984.0);
    let same = |got: E, want: f64| eq(to_bits(got), int(want.to_bits() as i64));
    check_all(
        "arithmetic",
        &funcs,
        &[
            same(mul_sub(lit(x), lit(y), lit(z)), 0.0),
            same(app("mulSub", vec![lit(x), lit(y), lit(z)]), 0.0),
            same(add_sub(lit(1e16), lit(1.0)), 0.0),
            same(app("addSub", vec![lit(1e16), lit(1.0)]), 0.0),
            same(mul_div(lit(f64::MAX), lit(2.0)), f64::INFINITY),
            same(app("mulDiv", vec![lit(f64::MAX), lit(2.0)]), f64::INFINITY),
            same(f(PrimOp::FAdd, lit(-0.0), lit(0.0)), 0.0),
            same(app("addSub", vec![lit(-0.0), lit(-0.0)]), 0.0),
        ],
    );
}
