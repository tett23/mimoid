//! Programs shared by the ADR 0170 tests of the IR, native, and wasm crates.
#![allow(dead_code)]

use mimoid_ir::builtins::{BuiltinKind, ValType};
use mimoid_ir::frontend_ir::{
    FrontendBuiltin, FrontendCoreModule, FrontendCtor, FrontendExpr as E, FrontendFunc, InlineHint,
    MCORE_IR_SCHEMA_VERSION_V2, lower_frontend_core,
};
use mimoid_ir::mcore::{
    CycleMode, IntKind, OptimizationStats, PrimOp, optimize_core_program_profiled,
};
use mimoid_ir::mssa::{
    LowerToSsaOptions, SsaProgram, analyze_local_allocs, lower_to_ssa_with_options,
    lower_trampolines,
};
use mimoid_ir::{CompileOptions, MeteringMode, ResourceLimits, TrapMode};
use std::collections::BTreeSet;

pub const OVERFLOW: &str = "mimoid: runtime error 6: numeric overflow\n";
pub const FAILURES: [(&str, i64, &str); 4] = [
    ("__numeric_overflow", 6, OVERFLOW),
    (
        "__division_by_zero",
        10,
        "mimoid: runtime error 10: division by zero\n",
    ),
    (
        "__integer_out_of_range",
        11,
        "mimoid: runtime error 11: integer out of 64-bit range\n",
    ),
    (
        "__fixed_width_overflow",
        12,
        "mimoid: runtime error 12: fixed-width integer overflow\n",
    ),
];

/// A program and the value its entry returns.
pub struct ValueCase {
    pub name: String,
    pub funcs: Vec<FrontendFunc>,
    pub value: i64,
}

/// A program that stops, and the message it writes.
pub struct FailCase {
    pub name: String,
    pub funcs: Vec<FrontendFunc>,
    pub code: i64,
    pub message: &'static str,
}

pub fn var(n: &str) -> E {
    E::Var(n.to_owned())
}

pub fn int(n: i64) -> E {
    E::IntLit(n)
}

pub fn prim(op: PrimOp, args: Vec<E>) -> E {
    E::Prim {
        op,
        kind: IntKind::Unresolved,
        args,
    }
}

pub fn app(f: &str, args: Vec<E>) -> E {
    E::App {
        func: f.to_owned(),
        args,
        is_tail: false,
    }
}

pub fn if_(cond: E, then_br: E, else_br: E) -> E {
    E::If {
        cond: Box::new(cond),
        then_br: Box::new(then_br),
        else_br: Box::new(else_br),
    }
}

pub fn let_(name: &str, value: E, body: E) -> E {
    E::Let {
        name: name.to_owned(),
        value: Box::new(value),
        body: Box::new(body),
        purity: None,
    }
}

pub fn lazy(name: &str, value: E, body: E) -> E {
    E::LetThunk {
        name: name.to_owned(),
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(value),
        body: Box::new(body),
    }
}

pub fn fail(name: &str) -> E {
    E::BuiltinCall {
        name: name.to_owned(),
        args: Vec::new(),
    }
}

/// `2^bits`, or its negation.
pub fn pow2(neg: bool, bits: usize) -> E {
    let mut words = vec![0u64; bits / 64 + 1];
    words[bits / 64] = 1 << (bits % 64);
    E::BigIntLit { neg, words }
}

/// `2^4096 - 1`, or its negation: the largest exact integer before root ADR 0185.
pub fn max_exact(neg: bool) -> E {
    E::BigIntLit {
        neg,
        words: vec![u64::MAX; 64],
    }
}

pub fn func(name: &str, params: &[(&str, ValType)], ret: ValType, body: E) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: name == "main" || name == "lib_entry",
        params: params.iter().map(|p| p.0.to_owned()).collect(),
        param_types: params.iter().map(|p| p.1).collect(),
        ret_type: ret,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::Never,
        body,
    }
}

pub fn entry(body: E) -> FrontendFunc {
    func("main", &[], ValType::Scalar, body)
}

const EXACT_BUILTINS: [(&str, usize); 8] = [
    ("__exact_quot", 2),
    ("__exact_rem", 2),
    ("__exact_shl", 2),
    ("__exact_shr", 2),
    ("__exact_pow", 2),
    ("__exact_bit_length", 1),
    ("__exact_to_decimal", 1),
    ("__exact_from_decimal", 1),
];

pub fn module(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: vec![FrontendCtor {
            name: "Box".to_owned(),
            tag: 0,
            arity: 1,
            field_names: vec!["value".to_owned()],
            field_types: vec![ValType::SmallInt],
        }],
        builtins: FAILURES
            .iter()
            .map(|f| (f.0, 0))
            .chain(EXACT_BUILTINS)
            .map(|(name, arity)| FrontendBuiltin {
                name: name.to_owned(),
                arity,
                kind: BuiltinKind::Stub,
            })
            .collect(),
        host_effects: Vec::new(),
        funcs,
        origins: Vec::new(),
        cafs: Vec::new(),
    }
}

/// `module` with its entry renamed to `lib_entry`, for libraries.
pub fn library(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    module(
        funcs
            .into_iter()
            .map(|f| {
                if f.name == "main" {
                    FrontendFunc {
                        name: "lib_entry".to_owned(),
                        ..f
                    }
                } else {
                    f
                }
            })
            .collect(),
    )
}

const S: ValType = ValType::Scalar;
const X: ValType = ValType::SmallInt;
const U: ValType = ValType::Unknown;

fn exact_op(op: PrimOp) -> FrontendFunc {
    func(
        "op",
        &[("x", X), ("y", X)],
        X,
        prim(op, vec![var("x"), var("y")]),
    )
}

/// `x op y` computed at run time.
pub fn exact(op: PrimOp, x: E, y: E) -> Vec<FrontendFunc> {
    vec![
        exact_op(op),
        entry(prim(
            PrimOp::Gt,
            vec![app("op", vec![x, y]), pow2(false, 1)],
        )),
    ]
}

/// `2^n`, computed at run time.
fn shifted_one(n: i64) -> E {
    E::BuiltinCall {
        name: "__exact_shl".to_owned(),
        args: vec![prim(PrimOp::ExactFromSmall, vec![int(1)]), int(n)],
    }
}

/// A program that stops because the result has more than `2^32` bits (root ADR 0185).
pub fn too_large() -> Vec<FrontendFunc> {
    vec![entry(prim(
        PrimOp::Gt,
        vec![shifted_one(1 << 32), pow2(false, 1)],
    ))]
}

pub fn overflow_cases() -> Vec<FailCase> {
    let taken_branch = vec![
        func(
            "f",
            &[("c", S), ("k", X)],
            S,
            prim(
                PrimOp::Eq,
                vec![
                    if_(
                        prim(PrimOp::Eq, vec![var("c"), int(0)]),
                        var("k"),
                        shifted_one(1 << 40),
                    ),
                    var("k"),
                ],
            ),
        ),
        entry(app("f", vec![int(1), pow2(false, 4000)])),
    ];
    let cases = vec![("shl", too_large()), ("taken_branch", taken_branch)];
    cases
        .into_iter()
        .map(|(name, funcs)| FailCase {
            name: name.to_owned(),
            funcs,
            code: 6,
            message: OVERFLOW,
        })
        .collect()
}

/// `f c = if c == 0 then 7 else <fail>` and `main = f <c>`.
pub fn guarded_failure(name: &str, c: i64) -> Vec<FrontendFunc> {
    vec![
        func(
            "f",
            &[("c", S)],
            S,
            if_(prim(PrimOp::Eq, vec![var("c"), int(0)]), int(7), fail(name)),
        ),
        entry(app("f", vec![int(c)])),
    ]
}

pub fn builtin_cases() -> Vec<FailCase> {
    FAILURES
        .iter()
        .map(|&(name, code, message)| FailCase {
            name: name.to_owned(),
            funcs: guarded_failure(name, 1),
            code,
            message,
        })
        .collect()
}

/// `f c k = let r = (if c == 0 then k else k * k) in r == k`, called with `c` and `2^4000`.
fn untaken_square(c: i64, k_ty: ValType) -> Vec<FrontendFunc> {
    vec![
        func(
            "f",
            &[("c", S), ("k", k_ty)],
            S,
            let_(
                "r",
                if_(
                    prim(PrimOp::Eq, vec![var("c"), int(0)]),
                    var("k"),
                    prim(PrimOp::Mul, vec![var("k"), var("k")]),
                ),
                prim(PrimOp::Eq, vec![var("r"), var("k")]),
            ),
        ),
        entry(app("f", vec![int(c), pow2(false, 4000)])),
    ]
}

/// A loop that adds `k * k` while `i < n`.
pub fn square_loop(k_ty: ValType) -> FrontendFunc {
    func(
        "lp",
        &[("i", S), ("n", S), ("k", k_ty), ("acc", k_ty)],
        k_ty,
        if_(
            prim(PrimOp::Lt, vec![var("i"), var("n")]),
            E::App {
                func: "lp".to_owned(),
                args: vec![
                    prim(PrimOp::Add, vec![var("i"), int(1)]),
                    var("n"),
                    var("k"),
                    prim(
                        PrimOp::Add,
                        vec![var("acc"), prim(PrimOp::Mul, vec![var("k"), var("k")])],
                    ),
                ],
                is_tail: true,
            },
            var("acc"),
        ),
    )
}

/// `h` forces `t` only when `c` is not zero; the caller builds `t = lazy (k * k)`.
pub fn lazy_square() -> Vec<FrontendFunc> {
    vec![
        func(
            "h",
            &[("c", S), ("t", U)],
            S,
            if_(
                prim(PrimOp::Eq, vec![var("c"), int(0)]),
                int(7),
                let_("v", E::Force(Box::new(var("t"))), int(8)),
            ),
        ),
        func(
            "g",
            &[("c", S), ("k", X)],
            S,
            lazy(
                "t",
                prim(PrimOp::Mul, vec![var("k"), var("k")]),
                app("h", vec![var("c"), var("t")]),
            ),
        ),
        entry(app("g", vec![int(0), pow2(false, 4000)])),
    ]
}

/// The untaken branch squares a field of `Box`.
fn field_square() -> Vec<FrontendFunc> {
    vec![
        func(
            "f",
            &[("c", S), ("b", ValType::HeapPtr)],
            X,
            E::Case {
                scrutinee: Box::new(var("b")),
                alts: vec![mimoid_ir::frontend_ir::FrontendAlt {
                    tag: 0,
                    ctor_name: "Box".to_owned(),
                    bindings: vec!["k".to_owned()],
                    body: if_(
                        prim(PrimOp::Eq, vec![var("c"), int(0)]),
                        var("k"),
                        prim(PrimOp::Mul, vec![var("k"), var("k")]),
                    ),
                }],
                default: None,
            },
        ),
        entry(prim(
            PrimOp::Eq,
            vec![
                app(
                    "f",
                    vec![
                        int(0),
                        E::MakeCon {
                            tag: 0,
                            ctor_name: "Box".to_owned(),
                            fields: vec![pow2(false, 4000)],
                        },
                    ],
                ),
                pow2(false, 4000),
            ],
        )),
    ]
}

pub fn untaken_cases() -> Vec<ValueCase> {
    let zero_loop = vec![
        square_loop(X),
        entry(prim(
            PrimOp::Eq,
            vec![
                app(
                    "lp",
                    vec![int(0), int(0), pow2(false, 4000), pow2(false, 70)],
                ),
                pow2(false, 70),
            ],
        )),
    ];
    let mut cases = vec![
        ("branch", untaken_square(0, X), 1),
        ("branch_unknown_type", untaken_square(0, U), 1),
        ("loop", zero_loop, 1),
        ("thunk", lazy_square(), 7),
        ("field", field_square(), 1),
    ];
    cases.extend(FAILURES.iter().map(|f| (f.0, guarded_failure(f.0, 0), 7)));
    cases
        .into_iter()
        .map(|(name, funcs, value)| ValueCase {
            name: name.to_owned(),
            funcs,
            value,
        })
        .collect()
}

pub fn limit_cases() -> Vec<ValueCase> {
    let small = |n: i64| prim(PrimOp::ExactFromSmall, vec![int(n)]);
    let equal = |op, x, y, r| {
        vec![
            exact_op(op),
            entry(prim(PrimOp::Eq, vec![app("op", vec![x, y]), r])),
        ]
    };
    // The last three stopped before root ADR 0185.
    vec![
        (
            "max_plus_0",
            equal(PrimOp::Add, max_exact(false), small(0), max_exact(false)),
        ),
        (
            "max_plus_1",
            equal(PrimOp::Add, max_exact(false), small(1), pow2(false, 4096)),
        ),
        (
            "min_minus_1",
            equal(PrimOp::Sub, max_exact(true), small(1), pow2(true, 4096)),
        ),
        (
            "mul_4096",
            equal(
                PrimOp::Mul,
                pow2(false, 2048),
                pow2(false, 2048),
                pow2(false, 4096),
            ),
        ),
        (
            "mul_4094",
            equal(
                PrimOp::Mul,
                pow2(false, 2047),
                pow2(false, 2047),
                pow2(false, 4094),
            ),
        ),
    ]
    .into_iter()
    .map(|(name, funcs)| ValueCase {
        name: name.to_owned(),
        funcs,
        value: 1,
    })
    .collect()
}

/// Every row of the raw-operation tables, once with constant and once with run-time operands.
pub fn raw_cases() -> Vec<ValueCase> {
    use PrimOp::{AShr, Div, LShr, Mod, Shl, UDiv, UMod};
    let min = i64::MIN;
    let rows = [
        (Div, 7, 0, 0),
        (Mod, 7, 0, 7),
        (Div, min, -1, min),
        (Mod, min, -1, 0),
        (Div, 7, -1, -7),
        (Mod, 7, -1, 0),
        (Div, -7, 2, -3),
        (Mod, -7, 2, -1),
        (UDiv, 7, 0, 0),
        (UMod, 7, 0, 0),
        (UDiv, -1, 2, i64::MAX),
        (Shl, 1, 64, 1),
        (Shl, 1, -1, min),
        (AShr, -8, 65, -4),
        (LShr, -1, 63, 1),
    ];
    let mut out = Vec::new();
    for (i, (op, x, y, value)) in rows.into_iter().enumerate() {
        let run_time = func(
            "op",
            &[("x", S), ("y", S)],
            S,
            prim(op, vec![var("x"), var("y")]),
        );
        let const_rhs = func("op", &[("x", S)], S, prim(op, vec![var("x"), int(y)]));
        for (kind, funcs) in [
            ("const", vec![entry(prim(op, vec![int(x), int(y)]))]),
            (
                "run_time",
                vec![run_time, entry(app("op", vec![int(x), int(y)]))],
            ),
            ("const_rhs", vec![const_rhs, entry(app("op", vec![int(x)]))]),
        ] {
            out.push(ValueCase {
                name: format!("{op:?}_{i}_{kind}"),
                funcs,
                value,
            });
        }
    }
    for (name, x, value) in [
        ("big", 1e30, i64::MAX),
        ("small", -1e30, min),
        ("nan", f64::NAN, 0),
        ("two_63", 9_223_372_036_854_775_808.0, i64::MAX),
        ("minus_two_63", -9_223_372_036_854_775_808.0, min),
        ("fraction", -2.75, -2),
    ] {
        let run_time = func(
            "op",
            &[("x", ValType::Float64)],
            S,
            prim(PrimOp::FloatToInt, vec![var("x")]),
        );
        for (kind, funcs) in [
            (
                "const",
                vec![entry(prim(PrimOp::FloatToInt, vec![E::FloatLit(x)]))],
            ),
            (
                "run_time",
                vec![run_time, entry(app("op", vec![E::FloatLit(x)]))],
            ),
        ] {
            out.push(ValueCase {
                name: format!("float_to_int_{name}_{kind}"),
                funcs,
                value,
            });
        }
    }
    out
}

/// A checked division whose value is not used, inside `TryCatch`.
pub fn throw_cases() -> Vec<ValueCase> {
    let checked = || {
        if_(
            prim(PrimOp::Eq, vec![var("d"), int(0)]),
            E::Throw(Box::new(int(1))),
            prim(PrimOp::Div, vec![int(7), var("d")]),
        )
    };
    let program = |body: E| {
        vec![
            func(
                "f",
                &[("d", S)],
                S,
                E::TryCatch {
                    body: Box::new(body),
                    catch_var: "e".to_owned(),
                    handler: Box::new(int(9)),
                },
            ),
            entry(app("f", vec![int(0)])),
        ]
    };
    vec![
        ValueCase {
            name: "strict".to_owned(),
            funcs: program(let_("q", checked(), int(5))),
            value: 9,
        },
        ValueCase {
            name: "lazy".to_owned(),
            funcs: program(lazy("q", checked(), int(5))),
            value: 5,
        },
    ]
}

pub fn structured_aggregated() -> ResourceLimits {
    ResourceLimits {
        trap_mode: TrapMode::StructuredError,
        metering: MeteringMode::Aggregated,
        ..ResourceLimits::default()
    }
}

/// Lowers `module` with the passes the compiler driver runs.
pub fn lower(module: &FrontendCoreModule, opts: &CompileOptions) -> SsaProgram {
    let core = lower_frontend_core(module).expect("lower frontend core");
    let effective_opt = opts.optimize && opts.limits.metering != MeteringMode::Exact;
    let (core, mut stats): (_, OptimizationStats) =
        optimize_core_program_profiled(core, effective_opt, None);
    let mut ssa = lower_to_ssa_with_options(
        &core,
        effective_opt,
        &mut stats,
        None,
        LowerToSsaOptions {
            worklist_dce: opts.limits.metering == MeteringMode::Disabled,
            simd_width: None,
            count_cycles: opts.reclaims_cycles(),
            continues_after_failure: opts.continues_after_failure(),
            safepoints: opts.safepoints,
        },
    )
    .expect("lower to SSA");
    lower_trampolines(
        &mut ssa,
        opts.target,
        opts.tail_call_mode,
        opts.limits.metering != MeteringMode::Disabled,
        &mut stats,
    );
    if effective_opt {
        analyze_local_allocs(&mut ssa, &mut stats);
    }
    ssa
}
