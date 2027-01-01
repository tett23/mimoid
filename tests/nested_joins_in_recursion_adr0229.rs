//! ADR 0229: joins nested in the continuation of another join, inside a function that calls
//! itself in a non-tail position.

#[path = "support/busy_exe.rs"]
mod busy_exe;

use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHandler, HandlerKind,
    InlineHint, IntKind, MCORE_IR_SCHEMA_VERSION, PrimOp,
};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

type E = FrontendExpr;

fn var(n: &str) -> E {
    E::Var(n.to_owned())
}
fn int(n: i64) -> E {
    E::IntLit(n)
}
fn prim(op: PrimOp, a: E, b: E) -> E {
    E::Prim {
        op,
        kind: IntKind::Unresolved,
        args: vec![a, b],
    }
}
fn add(a: E, b: E) -> E {
    prim(PrimOp::Add, a, b)
}
fn app(f: &str, args: Vec<E>) -> E {
    E::App {
        func: f.to_owned(),
        args,
        is_tail: false,
    }
}
fn if_(c: E, t: E, e: E) -> E {
    E::If {
        cond: Box::new(c),
        then_br: Box::new(t),
        else_br: Box::new(e),
    }
}
fn let_(n: &str, v: E, b: E) -> E {
    E::Let {
        name: n.to_owned(),
        purity: None,
        value: Box::new(v),
        body: Box::new(b),
    }
}
fn join(n: &str, params: &[&str], body: E, cont: E) -> E {
    E::Join {
        name: n.to_owned(),
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        body: Box::new(body),
        cont: Box::new(cont),
    }
}
fn jump(n: &str, args: Vec<E>) -> E {
    E::Jump {
        name: n.to_owned(),
        args,
    }
}
/// `n mod m == r`
fn rem(n: &str, m: i64, r: i64) -> E {
    prim(PrimOp::Eq, prim(PrimOp::Mod, var(n), int(m)), int(r))
}
/// `f (n - 1) k`
fn rec() -> E {
    app("f", vec![prim(PrimOp::Sub, var("n"), int(1)), var("k")])
}
fn func(name: &str, params: &[&str], body: FrontendExpr) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: name == "main" || name == "check",
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        param_types: vec![ValType::Scalar; params.len()],
        ret_type: ValType::Scalar,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        body,
    }
}

fn module(f_body: E, n: i64, k: i64) -> FrontendCoreModule {
    module_of(vec![
        func("f", &["n", "k"], f_body),
        func("main", &[], app("f", vec![int(n), int(k)])),
    ])
}

fn module_of(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs,
        origins: Vec::new(),
        cafs: Vec::new(),
    }
}

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0229_{}_{}_{}",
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

/// Compiles with and without the optimizer, for Wasm and this host, and compares the output.
fn assert_prints(m: &FrontendCoreModule, tag: &str, expected: i64) {
    for optimize in [true, false] {
        for target in [Some(TargetTriple::Wasm32Wasip1), host_native_target()]
            .into_iter()
            .flatten()
        {
            let opts = CompileOptions {
                target,
                optimize,
                emit: EmitKind::Exe,
                ..CompileOptions::default()
            };
            let what = format!("{tag} {target:?} optimize={optimize}");
            let out = compile_frontend_core(m, &opts).unwrap_or_else(|e| panic!("{what}: {e:?}"));
            let wasm = target == TargetTriple::Wasm32Wasip1;
            let path = temp_file(if wasm { "m.wasm" } else { "m" });
            fs::write(&path, &out.artifact).expect("write");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
            }
            let mut cmd = Command::new(&path);
            if wasm {
                let Some(wt) = find_tool("wasmtime") else {
                    continue;
                };
                cmd = Command::new(wt);
                cmd.arg("run").arg(&path);
            }
            let run = run_with_timeout(cmd);
            let _ = fs::remove_file(&path);
            assert!(
                run.status.success(),
                "{what}: {:?} {}",
                run.status,
                String::from_utf8_lossy(&run.stderr)
            );
            assert_eq!(
                String::from_utf8_lossy(&run.stdout).trim(),
                expected.to_string(),
                "{what}"
            );
        }
    }
}

/// `inner`'s body jumps to `outer`; `outer`'s body uses the parameter `k`.
fn two_levels() -> E {
    join(
        "outer",
        &[],
        add(var("k"), rec()),
        join(
            "inner",
            &[],
            if_(rem("n", 3, 0), jump("outer", vec![]), add(int(1), rec())),
            if_(
                prim(PrimOp::Eq, var("n"), int(0)),
                int(0),
                if_(rem("n", 2, 0), jump("inner", vec![]), jump("outer", vec![])),
            ),
        ),
    )
}
fn two_levels_ref(n: i64, k: i64) -> i64 {
    (1..=n)
        .map(|i| if i % 2 == 0 && i % 3 != 0 { 1 } else { k })
        .sum()
}

#[test]
fn adr0229_i1_i2_inner_join_body_jumps_to_outer_join() {
    for n in [0, 1, 2, 6, 7] {
        assert_prints(&module(two_levels(), n, 10), "two", two_levels_ref(n, 10));
    }
}

#[test]
fn adr0229_i1_i2_three_levels_with_parameters() {
    // a(x) = x + k + f; b(y) = if n mod 5 == 0 then a(y) else y + f;
    // c(z) = if n mod 3 == 0 then b(z) else a(z + 1)
    let body = join(
        "a",
        &["x"],
        add(add(var("x"), var("k")), rec()),
        join(
            "b",
            &["y"],
            if_(
                rem("n", 5, 0),
                jump("a", vec![var("y")]),
                add(var("y"), rec()),
            ),
            join(
                "c",
                &["z"],
                if_(
                    rem("n", 3, 0),
                    jump("b", vec![var("z")]),
                    jump("a", vec![add(var("z"), int(1))]),
                ),
                if_(
                    prim(PrimOp::Eq, var("n"), int(0)),
                    int(0),
                    if_(
                        rem("n", 2, 0),
                        jump("c", vec![var("n")]),
                        jump("b", vec![int(7)]),
                    ),
                ),
            ),
        ),
    );
    let one = |i: i64, k: i64| {
        let a = |x| x + k;
        let b = |y| if i % 5 == 0 { a(y) } else { y };
        let c = |z| if i % 3 == 0 { b(z) } else { a(z + 1) };
        if i % 2 == 0 { c(i) } else { b(7) }
    };
    for n in [1, 5, 30, 200_000] {
        assert_prints(
            &module(body.clone(), n, 100),
            "three",
            (1..=n).map(|i| one(i, 100)).sum(),
        );
    }
}

#[test]
fn adr0229_i3_deep_recursion_through_nested_joins() {
    let n = 1_000_000;
    assert_prints(&module(two_levels(), n, 10), "deep", two_levels_ref(n, 10));
}

#[test]
fn adr0229_i4_rebound_name_at_the_jump() {
    // outer's body reads the `x` bound outside it, not the one bound around the jump.
    let body = let_(
        "x",
        add(var("k"), int(1)),
        join(
            "outer",
            &[],
            add(var("x"), rec()),
            let_(
                "x",
                prim(PrimOp::Mul, var("n"), int(1000)),
                if_(
                    prim(PrimOp::Eq, var("x"), int(0)),
                    int(0),
                    jump("outer", vec![]),
                ),
            ),
        ),
    );
    for n in [3, 200_000] {
        assert_prints(&module(body.clone(), n, 10), "shadow", 11 * n);
    }
}

#[test]
fn adr0229_i4_inner_join_parameter_hides_a_captured_variable() {
    // The parameter `k` of `inner` hides the `k` that the body of `outer` reads.
    let body = join(
        "outer",
        &[],
        add(var("k"), rec()),
        join(
            "inner",
            &["k"],
            if_(
                prim(PrimOp::Lt, var("k"), int(0)),
                int(0),
                jump("outer", vec![]),
            ),
            jump("inner", vec![prim(PrimOp::Sub, var("n"), int(1))]),
        ),
    );
    for n in [3, 1_000] {
        assert_prints(&module(body.clone(), n, 10), "param", 10 * n);
    }
}

#[test]
fn adr0229_i5_inner_join_of_the_same_name() {
    // The jump reaches the inner join.
    let body = join(
        "j",
        &[],
        add(var("k"), rec()),
        join(
            "j",
            &[],
            add(int(1), rec()),
            if_(
                prim(PrimOp::Eq, var("n"), int(0)),
                int(0),
                jump("j", vec![]),
            ),
        ),
    );
    for n in [4, 200_000] {
        assert_prints(&module(body.clone(), n, 10), "same", n);
    }
}

#[test]
fn adr0229_i1_i2_i3_mutual_recursion() {
    // `f` calls `g` and `g` calls `f`; the jumps of both cross an inner join.
    let body = |callee: &str, step: i64| {
        let next = || app(callee, vec![prim(PrimOp::Sub, var("n"), int(1)), var("k")]);
        join(
            "outer",
            &[],
            add(var("k"), next()),
            join(
                "inner",
                &[],
                if_(
                    rem("n", 3, 0),
                    jump("outer", vec![]),
                    add(int(step), next()),
                ),
                if_(
                    prim(PrimOp::Eq, var("n"), int(0)),
                    int(0),
                    jump("inner", vec![]),
                ),
            ),
        )
    };
    for n in [1, 2, 3, 1_000_000] {
        // `f` gets the arguments with the parity of `n`.
        let expected = (1..=n)
            .map(|i| match (i % 3 == 0, i % 2 == n % 2) {
                (true, _) => 10,
                (false, true) => 1,
                (false, false) => 2,
            })
            .sum();
        let m = module_of(vec![
            func("f", &["n", "k"], body("g", 1)),
            func("g", &["n", "k"], body("f", 2)),
            func("main", &[], app("f", vec![int(n), int(10)])),
        ]);
        assert_prints(&m, "mutual", expected);
    }
}

#[test]
fn adr0229_i1_i2_i4_nested_joins_in_a_handled_body() {
    // a = ask; outer: n + a; inner: if n mod 3 == 0 then outer else 1, handled by
    // ask -> resume 10 + 100. `inner` binds `n` again before it jumps. The perform comes first,
    // so the handler lowering lifts the joins instead of building a bounce.
    let handled = let_(
        "a",
        E::Perform {
            eff: Some("Ask".to_owned()),
            op: "Ask".to_owned(),
            effect_key: None,
            args: Vec::new(),
        },
        join(
            "outer",
            &[],
            add(var("n"), var("a")),
            join(
                "inner",
                &[],
                if_(
                    rem("n", 3, 0),
                    let_(
                        "n",
                        prim(PrimOp::Mul, var("n"), int(1000)),
                        if_(
                            prim(PrimOp::Lt, var("n"), int(0)),
                            int(0),
                            jump("outer", vec![]),
                        ),
                    ),
                    int(1),
                ),
                if_(rem("n", 2, 0), jump("inner", vec![]), jump("outer", vec![])),
            ),
        ),
    );
    let body = E::Handle {
        body: Box::new(handled),
        handlers: vec![FrontendHandler {
            op: "Ask".to_owned(),
            effect_match: None,
            params: Vec::new(),
            kind: HandlerKind::GeneralCont,
            body: let_("r", E::Resume(Box::new(int(10))), add(var("r"), int(100))),
        }],
        ret: None,
    };
    for (n, expected) in [(1, 111), (2, 101), (6, 116)] {
        let m = module_of(vec![
            func("h", &["n"], body.clone()),
            func("main", &[], app("h", vec![int(n)])),
        ]);
        assert_prints(&m, "handler", expected);
    }
}

/// Rebinds the list `x` around the jump; `outer`'s body reads the list bound outside it.
fn rebound_list() -> E {
    let single = |e: E| E::MakeCon {
        tag: 1,
        ctor_name: "Cons".to_owned(),
        fields: vec![
            e,
            E::MakeCon {
                tag: 0,
                ctor_name: "Nil".to_owned(),
                fields: Vec::new(),
            },
        ],
    };
    let head = |scrut: E, h: &str, body: E| E::Case {
        scrutinee: Box::new(scrut),
        alts: vec![FrontendAlt {
            tag: 1,
            ctor_name: "Cons".to_owned(),
            bindings: vec![h.to_owned(), format!("{h}_tail")],
            body,
        }],
        default: Some(Box::new(int(-1))),
    };
    let_(
        "x",
        single(var("n")),
        join(
            "outer",
            &[],
            head(var("x"), "h", add(var("h"), rec())),
            join(
                "inner",
                &[],
                if_(rem("n", 3, 0), jump("outer", vec![]), add(int(1), rec())),
                let_(
                    "x",
                    single(prim(PrimOp::Mul, var("n"), int(1000))),
                    head(
                        var("x"),
                        "y",
                        if_(
                            prim(PrimOp::Eq, var("y"), int(0)),
                            int(0),
                            if_(rem("n", 2, 0), jump("inner", vec![]), jump("outer", vec![])),
                        ),
                    ),
                ),
            ),
        ),
    )
}

#[test]
fn adr0229_i4_i6_rebound_heap_value_is_released() {
    for n in [0, 1, 7, 1_000] {
        let expected: i64 = (1..=n)
            .map(|i| if i % 2 == 0 && i % 3 != 0 { 1 } else { i })
            .sum();
        assert_prints(&module(rebound_list(), n, 0), "list", expected);
        let m = module_of(vec![
            func("f", &["n", "k"], rebound_list()),
            func("check", &[], app("f", vec![int(n), int(0)])),
        ]);
        let Some(node) = find_tool("node") else {
            continue;
        };
        for optimize in [true, false] {
            let opts = CompileOptions {
                target: TargetTriple::Wasm32UnknownUnknown,
                emit: EmitKind::StaticLib,
                optimize,
                ..CompileOptions::for_embedding()
            };
            let out = compile_frontend_core(&m, &opts).expect("compile");
            let path = temp_file("heap.wasm");
            fs::write(&path, &out.wasm).expect("write");
            let js = "const e = new WebAssembly.Instance(new WebAssembly.Module(\
                      require('fs').readFileSync(process.argv[1]))).exports;\
                      const a = e.__mimoid_heap_in_use(); const r = e.check();\
                      console.log(`${r} ${e.__mimoid_heap_in_use() - a}`)";
            let mut cmd = Command::new(&node);
            cmd.arg("-e").arg(js).arg(&path);
            let run = run_with_timeout(cmd);
            let _ = fs::remove_file(&path);
            assert_eq!(
                String::from_utf8_lossy(&run.stdout).trim(),
                format!("{expected} 0"),
                "heap n={n} optimize={optimize} {}",
                String::from_utf8_lossy(&run.stderr)
            );
        }
    }
}
