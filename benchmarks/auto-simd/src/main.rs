//! Writes the loops that `run.sh` times as object files for the host: `simd.o`, `scalar.o`, and
//! `names` with the entry points `mimoid_<name>(n, reps)`, and `unvectorized` with those whose loop
//! stays scalar.

use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr as E, FrontendFunc, FrontendValType as T,
    MCORE_IR_SCHEMA_VERSION, PrimOp as P,
};
use mimoid::{
    CompileOptions, EmitKind, HostDispatchMode, MeteringMode, ResourceLimits, TargetTriple,
    TrapMode, compile_frontend_core,
};
use std::collections::BTreeSet;
fn v(s: &str) -> E {
    E::Var(s.into())
}
fn i(n: i64) -> E {
    E::IntLit(n)
}
fn p(op: P, a: Vec<E>) -> E {
    E::Prim { op, args: a }
}
fn let_(n: &str, val: E, b: E) -> E {
    E::Let {
        name: n.into(),
        value: Box::new(val),
        body: Box::new(b),
        purity: None,
    }
}
fn if_(c: E, t: E, e: E) -> E {
    E::If {
        cond: Box::new(c),
        then_br: Box::new(t),
        else_br: Box::new(e),
    }
}
fn app(f: &str, a: Vec<E>, t: bool) -> E {
    E::App {
        func: f.into(),
        args: a,
        is_tail: t,
    }
}
fn func(name: &str, is_pub: bool, ps: Vec<(&str, T)>, ret: T, body: E) -> FrontendFunc {
    FrontendFunc {
        name: name.into(),
        is_pub,
        params: ps.iter().map(|x| x.0.into()).collect(),
        param_types: ps.iter().map(|x| x.1).collect(),
        ret_type: ret,
        constraints: vec![],
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: vec![],
        inline_hint: Default::default(),
        body,
    }
}
fn add(a: E, b: E) -> E {
    p(P::Add, vec![a, b])
}
struct B {
    fs: Vec<FrontendFunc>,
}
impl B {
    /// An upward loop over `d`, `a`, and `b`, which are arrays or byte strings.
    fn mem(&mut self, name: &str, bytes: bool, store: Option<E>, red: Option<E>) {
        let get = if bytes { P::BytesGet } else { P::ArrayGet };
        let set = if bytes { P::BytesSet } else { P::ArraySet };
        let (new, el) = if bytes {
            (P::BytesNew, T::Bytes)
        } else {
            (P::ArrayNew, T::HeapPtr)
        };
        let f = format!("f_{name}");
        let next = app(
            &f,
            vec![
                v("d"),
                v("a"),
                v("b"),
                add(v("i"), i(1)),
                v("n"),
                v("k"),
                red.clone().unwrap_or(v("acc")),
            ],
            true,
        );
        let body = match store {
            Some(s) => let_("_u", p(set, vec![v("d"), v("i"), s]), next),
            None => next,
        };
        let body = let_(
            "x",
            p(get, vec![v("a"), v("i")]),
            let_("y", p(get, vec![v("b"), v("i")]), body),
        );
        let ps = vec![
            ("d", el),
            ("a", el),
            ("b", el),
            ("i", T::Scalar),
            ("n", T::Scalar),
            ("k", T::Scalar),
            ("acc", T::Scalar),
        ];
        self.fs.push(func(
            &f,
            false,
            ps,
            T::Scalar,
            if_(p(P::Lt, vec![v("i"), v("n")]), body, v("acc")),
        ));
        let ini = if bytes { "init_b" } else { "init_a" };
        let mk = |n: &str, c: i64, b: E| {
            let_(
                n,
                if bytes {
                    p(new, vec![v("n")])
                } else {
                    p(new, vec![v("n"), i(5)])
                },
                let_(
                    &format!("_{n}"),
                    app(ini, vec![v(n), i(0), v("n"), i(c)], false),
                    b,
                ),
            )
        };
        self.rep(
            name,
            vec![("d", el), ("a", el), ("b", el)],
            |r| {
                app(
                    &f,
                    vec![v("d"), v("a"), v("b"), i(0), v("n"), i(9), r],
                    false,
                )
            },
            |b| mk("d", 1, mk("a", 3, mk("b", 5, b))),
        );
    }
    fn rep(
        &mut self,
        name: &str,
        caps: Vec<(&str, T)>,
        call: impl Fn(E) -> E,
        wrap: impl Fn(E) -> E,
    ) {
        let r = format!("r_{name}");
        let mut ps = caps.clone();
        ps.extend([("n", T::Scalar), ("reps", T::Scalar), ("acc", T::Scalar)]);
        let mut args: Vec<E> = caps.iter().map(|c| v(c.0)).collect();
        let mut init = args.clone();
        args.extend([
            v("n"),
            p(P::Sub, vec![v("reps"), i(1)]),
            add(p(P::Mul, vec![v("acc"), i(31)]), v("s")),
        ]);
        init.extend([v("n"), v("reps"), i(0)]);
        self.fs.push(func(
            &r,
            false,
            ps,
            T::Scalar,
            if_(
                p(P::Gt, vec![v("reps"), i(0)]),
                let_("s", call(v("reps")), app(&r, args, true)),
                v("acc"),
            ),
        ));
        self.fs.push(func(
            &format!("b_{name}"),
            true,
            vec![("n", T::Scalar), ("reps", T::Scalar)],
            T::Scalar,
            wrap(app(&r, init, false)),
        ));
    }
    fn int(&mut self, name: &str, pubu: bool, up: bool, red: E) {
        let f = format!("f_{name}");
        let t = if pubu { T::Unknown } else { T::Scalar };
        if up {
            self.fs.push(func(
                &f,
                pubu,
                vec![("n", t), ("m", t), ("acc", t)],
                t,
                if_(
                    p(P::Lt, vec![v("n"), v("m")]),
                    app(&f, vec![add(v("n"), i(1)), v("m"), red], true),
                    v("acc"),
                ),
            ));
            self.rep(
                name,
                vec![],
                |r| app(&f, vec![i(0), v("n"), r], false),
                |b| b,
            );
        } else {
            self.fs.push(func(
                &f,
                pubu,
                vec![("n", t), ("acc", t)],
                t,
                if_(
                    p(P::Eq, vec![v("n"), i(0)]),
                    v("acc"),
                    app(&f, vec![p(P::Sub, vec![v("n"), i(1)]), red], true),
                ),
            ));
            self.rep(name, vec![], |r| app(&f, vec![v("n"), r], false), |b| b);
        }
    }
}
fn module() -> FrontendCoreModule {
    let mut b = B { fs: vec![] };
    for (n, set, el) in [
        ("init_a", P::ArraySet, T::HeapPtr),
        ("init_b", P::BytesSet, T::Bytes),
    ] {
        let val = p(
            P::BitAnd,
            vec![add(p(P::Mul, vec![v("i"), v("c")]), i(1)), i(127)],
        );
        b.fs.push(func(
            n,
            false,
            vec![
                ("t", el),
                ("i", T::Scalar),
                ("n", T::Scalar),
                ("c", T::Scalar),
            ],
            T::Scalar,
            if_(
                p(P::Lt, vec![v("i"), v("n")]),
                let_(
                    "_u",
                    p(set, vec![v("t"), v("i"), val]),
                    app(n, vec![v("t"), add(v("i"), i(1)), v("n"), v("c")], true),
                ),
                i(0),
            ),
        ));
    }
    let x = || v("x");
    let k = || v("k");
    let acc = || v("acc");
    let n = || v("n");
    let bin = |op, a, c| p(op, vec![a, c]);
    b.mem("a_sum", false, None, Some(add(acc(), x())));
    b.mem("a_xor", false, None, Some(bin(P::BitXor, acc(), x())));
    b.mem("a_map_add", false, Some(add(x(), k())), None);
    b.mem("a_map_xor", false, Some(bin(P::BitXor, x(), k())), None);
    b.mem("a_copy", false, Some(x()), None);
    b.mem(
        "a_map2",
        false,
        Some(add(bin(P::BitXor, x(), k()), v("y"))),
        None,
    );
    b.mem("b_xor", true, None, Some(bin(P::BitXor, acc(), x())));
    b.mem("b_or", true, None, Some(bin(P::BitOr, acc(), x())));
    b.mem("b_and", true, None, Some(bin(P::BitAnd, acc(), x())));
    b.mem("b_sum", true, None, Some(add(acc(), x())));
    b.mem("b_map_add", true, Some(add(x(), k())), None);
    b.mem("b_map_xor", true, Some(bin(P::BitXor, x(), k())), None);
    b.int("i_sum", false, false, add(acc(), n()));
    b.int("i_sum_up", false, true, add(acc(), n()));
    b.int("i_const", false, false, add(acc(), i(3)));
    b.int("i_xor", false, false, bin(P::BitXor, acc(), n()));
    b.int("i_sq", false, false, add(acc(), bin(P::Mul, n(), n())));
    b.int("i_sq_pub", true, false, add(acc(), bin(P::Mul, n(), n())));
    b.int("i_sq_up", false, true, add(acc(), bin(P::Mul, n(), n())));
    b.int("i_const_pub", true, false, add(acc(), i(3)));
    b.int("i_sum_pub", true, false, add(acc(), n()));
    // The workload of docs/benchmarks/2026-12-17-adr0098-auto-simd.md.
    b.fs.push(func(
        "map_add",
        false,
        vec![
            ("dst", T::HeapPtr),
            ("src", T::HeapPtr),
            ("i", T::Scalar),
            ("n", T::Scalar),
            ("k", T::Scalar),
        ],
        T::Scalar,
        if_(
            p(P::Lt, vec![v("i"), v("n")]),
            let_(
                "v",
                p(P::ArrayGet, vec![v("src"), v("i")]),
                let_(
                    "_u",
                    p(P::ArraySet, vec![v("dst"), v("i"), add(v("v"), v("k"))]),
                    app(
                        "map_add",
                        vec![v("dst"), v("src"), add(v("i"), i(1)), v("n"), v("k")],
                        true,
                    ),
                ),
            ),
            i(0),
        ),
    ));
    b.fs.push(func(
        "sum_array",
        false,
        vec![
            ("arr", T::HeapPtr),
            ("i", T::Scalar),
            ("n", T::Scalar),
            ("acc", T::Scalar),
        ],
        T::Scalar,
        if_(
            p(P::Lt, vec![v("i"), v("n")]),
            let_(
                "v",
                p(P::ArrayGet, vec![v("arr"), v("i")]),
                app(
                    "sum_array",
                    vec![v("arr"), add(v("i"), i(1)), v("n"), add(v("acc"), v("v"))],
                    true,
                ),
            ),
            v("acc"),
        ),
    ));
    b.rep(
        "a_rec",
        vec![("dst", T::HeapPtr), ("src", T::HeapPtr)],
        |_| {
            let_(
                "_m",
                app(
                    "map_add",
                    vec![v("dst"), v("src"), i(0), v("n"), i(3)],
                    false,
                ),
                app("sum_array", vec![v("dst"), i(0), v("n"), i(0)], false),
            )
        },
        |e| {
            let_(
                "src",
                p(P::ArrayNew, vec![v("n"), i(5)]),
                let_("dst", p(P::ArrayNew, vec![v("n"), i(0)]), e),
            )
        },
    );
    FrontendCoreModule {
        origins: vec![],
        cafs: vec![],
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: vec![],
        builtins: vec![],
        host_effects: vec![],
        funcs: b.fs,
    }
}
/// The x86_64 Linux ELF object also runs elsewhere through a loader, hence the override.
fn target() -> TargetTriple {
    match std::env::var("AUTO_SIMD_TARGET").as_deref() {
        Ok("x86_64-unknown-linux-gnu") => TargetTriple::X86_64UnknownLinuxGnu,
        Ok(other) => panic!("unsupported AUTO_SIMD_TARGET {other}"),
        Err(_) if cfg!(all(target_os = "linux", target_arch = "x86_64")) => {
            TargetTriple::X86_64UnknownLinuxGnu
        }
        Err(_) if cfg!(all(target_os = "macos", target_arch = "aarch64")) => {
            TargetTriple::Aarch64AppleDarwin
        }
        Err(_) => panic!("unsupported host"),
    }
}

fn main() {
    let out = std::env::args()
        .nth(1)
        .expect("usage: auto-simd-bench <output directory>");
    std::fs::create_dir_all(&out).expect("create the output directory");
    let m = module();
    let target = target();
    let mut vectorized = String::new();
    for (tag, enable_simd) in [("simd", true), ("scalar", false)] {
        let options = CompileOptions {
            target,
            emit: EmitKind::Obj,
            symbol_prefix: Some("mimoid_".into()),
            host_dispatch: if target == TargetTriple::Aarch64AppleDarwin {
                HostDispatchMode::DirectExtern
            } else {
                HostDispatchMode::default()
            },
            enable_simd,
            limits: ResourceLimits {
                metering: MeteringMode::Disabled,
                trap_mode: TrapMode::StructuredError,
                ..Default::default()
            },
            ..CompileOptions::default()
        };
        let result = compile_frontend_core(&m, &options).expect("compile");
        std::fs::write(format!("{out}/{tag}.o"), &result.artifact).expect("write the object");
        // For wasm.mjs.
        for (target, suffix) in [
            (TargetTriple::Wasm32UnknownUnknown, ""),
            (TargetTriple::Wasm32Wasip1, "-wasip1"),
        ] {
            let options = CompileOptions {
                target,
                symbol_prefix: None,
                host_dispatch: HostDispatchMode::default(),
                limits: ResourceLimits {
                    metering: MeteringMode::Disabled,
                    trap_mode: TrapMode::WasmTrap,
                    ..Default::default()
                },
                ..options.clone()
            };
            let module = compile_frontend_core(&m, &options).expect("compile to WebAssembly");
            std::fs::write(format!("{out}/{tag}{suffix}.wasm"), &module.wasm)
                .expect("write the module");
        }
        if enable_simd {
            vectorized = result.mssa_ir.clone();
            let scalar: String = names(&m)
                .filter(|name| !uses_simd(&result.mssa_ir, name))
                .map(|name| format!("{name}\n"))
                .collect();
            std::fs::write(format!("{out}/unvectorized"), scalar).expect("write the names");
        } else {
            // A loop that stays scalar must not change, so its time need not be compared.
            for name in names(&m).filter(|name| !uses_simd(&vectorized, name)) {
                let name = name.replacen("b_", "f_", 1);
                assert_eq!(
                    function(&vectorized, &name),
                    function(&result.mssa_ir, &name),
                    "{name} differs from its scalar build"
                );
            }
        }
    }
    let list: String = names(&m).map(|name| format!("{name}\n")).collect();
    std::fs::write(format!("{out}/names"), list).expect("write the names");
}

fn names(m: &FrontendCoreModule) -> impl Iterator<Item = &str> {
    m.funcs
        .iter()
        .filter(|f| f.name.starts_with("b_") && f.is_pub)
        .map(|f| f.name.as_str())
}

/// Whether every loop that `b_<name>` repeats has vector instructions.
fn uses_simd(mssa: &str, name: &str) -> bool {
    let loops = match name {
        "b_a_rec" => vec!["map_add".to_owned(), "sum_array".to_owned()],
        _ => vec![name.replacen("b_", "f_", 1)],
    };
    // Loops on typed integers only have their vector loop in a function of its own.
    loops.iter().all(|f| {
        function(mssa, f).contains("Simd")
            || function(mssa, &format!("__mimoid_simd_{f}")).contains("Simd")
    })
}

/// The text of the function `name` in `mssa`, or nothing when it has none.
fn function<'a>(mssa: &'a str, name: &str) -> &'a str {
    let start = format!("ssa fn {name}(");
    let func = mssa.split_once(&start).map_or("", |(_, rest)| rest);
    func.split_once("\n}").map_or(func, |(body, _)| body)
}
