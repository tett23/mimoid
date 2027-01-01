//! Root ADR 0473: an unused request of a thunk that may stop still stops the program.

#[path = "support/busy_exe.rs"]
mod busy_exe;
#[path = "../crates/mimoid-ir/tests/support/adr0170_cases.rs"]
mod cases;

use cases::{app, entry, fail, func, if_, int, lazy, let_, module, prim, var};
use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr as E, FrontendFunc, InlineHint,
    lower_frontend_core,
};
use mimoid::mcore::optimize_core_program;
use mimoid::{CompileOptions, EmitKind, PrimOp, TargetTriple, compile_frontend_core};
use std::fs;
use std::process::Command;

const S: ValType = ValType::Scalar;
const DIVISION_BY_ZERO: &str = "mimoid: runtime error 10: division by zero\n";

fn host_target() -> Option<TargetTriple> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64AppleDarwin)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64UnknownLinuxGnu)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64UnknownLinuxGnu)
    } else {
        None
    }
}

fn gt(a: E, b: i64) -> E {
    prim(PrimOp::Gt, vec![a, int(b)])
}

fn n() -> E {
    E::Force(Box::new(var("n")))
}

fn inlined(f: FrontendFunc) -> FrontendFunc {
    FrontendFunc {
        inline_hint: InlineHint::None,
        ..f
    }
}

/// `main = f 1` and `f x = body` with the lazy binding `n = div 1 0`.
fn program(body: E) -> FrontendCoreModule {
    let div = func(
        "div",
        &[("a", S), ("b", S)],
        S,
        if_(
            prim(PrimOp::Eq, vec![var("b"), int(0)]),
            fail("__division_by_zero"),
            prim(PrimOp::Div, vec![var("a"), var("b")]),
        ),
    );
    let first = E::Case {
        scrutinee: Box::new(var("p")),
        alts: vec![FrontendAlt {
            tag: 0,
            ctor_name: "Pair".to_owned(),
            bindings: vec!["a".to_owned(), "b".to_owned()],
            body: var("a"),
        }],
        default: None,
    };
    let mut m = module(vec![
        div,
        inlined(func("k", &[("a", S), ("b", S)], S, var("a"))),
        inlined(func("k3", &[("a", S), ("b", S), ("c", S)], S, var("a"))),
        inlined(func("fst", &[("p", ValType::HeapPtr)], S, first)),
        func(
            "f",
            &[("x", S)],
            S,
            lazy("n", app("div", vec![int(1), int(0)]), body),
        ),
        entry(app("f", vec![int(1)])),
    ]);
    m.ctors.push(FrontendCtor {
        name: "Pair".to_owned(),
        tag: 0,
        arity: 2,
        field_names: vec!["a".to_owned(), "b".to_owned()],
        field_types: vec![S, S],
    });
    m
}

/// The exit code and the output of `m` built for `target`.
fn run(m: &FrontendCoreModule, target: TargetTriple, optimize: bool, name: &str) -> String {
    let opts = CompileOptions {
        target,
        emit: EmitKind::Exe,
        optimize,
        ..CompileOptions::default()
    };
    let exe = compile_frontend_core(m, &opts)
        .unwrap_or_else(|e| panic!("{name} {target:?}: {e:?}"))
        .artifact;
    let dir = std::env::temp_dir().join(format!("mimoid_adr0473_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join(format!("{name}_{target:?}_{optimize}"));
    fs::write(&path, exe).expect("write the program");
    let mut command = if target == TargetTriple::Wasm32Wasip1 {
        let mut wasmtime = Command::new("wasmtime");
        wasmtime.arg("run").arg(&path);
        wasmtime
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        Command::new(&path)
    };
    let out = busy_exe::output(&mut command);
    let _ = fs::remove_file(&path);
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn adr0473_i1_an_unused_request_still_stops() {
    let wasmtime = Command::new("wasmtime").arg("--version").output().is_ok();
    let targets = host_target()
        .into_iter()
        .chain(wasmtime.then_some(TargetTriple::Wasm32Wasip1));
    let used = |cond| if_(cond, n(), int(0));
    let pair = E::MakeCon {
        tag: 0,
        ctor_name: "Pair".to_owned(),
        fields: vec![int(7), used(gt(var("x"), 0))],
    };
    let forms = [
        ("branch", app("k", vec![int(7), used(gt(var("x"), 0))])),
        ("constant", app("k", vec![int(7), used(gt(int(1), 0))])),
        (
            "two",
            app(
                "k3",
                vec![
                    if_(gt(var("x"), 5), n(), int(7)),
                    used(gt(var("x"), 0)),
                    var("x"),
                ],
            ),
        ),
        ("field", app("fst", vec![pair])),
        ("direct", app("k", vec![int(7), n()])),
    ];
    for target in targets {
        for (name, body) in &forms {
            for optimize in [true, false] {
                let out = run(&program(body.clone()), target, optimize, name);
                assert!(
                    out.contains(DIVISION_BY_ZERO),
                    "{name} {target:?} optimize={optimize}: {out}"
                );
            }
        }
    }
}

#[test]
fn adr0473_i2_i3_values_and_unrequested_thunks_are_dropped() {
    let value = E::Force(Box::new(E::IntLit(3)));
    for (name, body) in [
        ("value", let_("u", value, int(1))),
        ("thunk", lazy("u", fail("__division_by_zero"), int(1))),
    ] {
        let core = lower_frontend_core(&module(vec![entry(body)])).expect("lower");
        let (core, _) = optimize_core_program(core, true);
        let main = core.funcs.iter().find(|f| f.name == "main").expect("main");
        assert_eq!(format!("{:?}", main.body), "IntLit(1)", "{name}");
    }
}
