//! ADR 0471 I8: the integer kind that a frontend gives an operation is the kind of the operation
//! that the compiler makes, and it changes no output.

use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr as E, FrontendFunc, FrontendValType as T, IntKind,
    MCORE_BIN_FLAG_INT_KINDS_V2, MCORE_IR_SCHEMA_VERSION, MCORE_IR_SCHEMA_VERSION_V2, PrimOp,
    parse_frontend_core_binary,
};
use mimoid::mcore::InlineHint;
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use std::collections::BTreeSet;

use IntKind::{Exact, Unresolved, Wrap64};

const BINARY: [PrimOp; 9] = [
    PrimOp::Add,
    PrimOp::Sub,
    PrimOp::Mul,
    PrimOp::Eq,
    PrimOp::Ne,
    PrimOp::Lt,
    PrimOp::Le,
    PrimOp::Gt,
    PrimOp::Ge,
];

fn prim(op: PrimOp, kind: IntKind, args: Vec<E>) -> E {
    E::Prim { op, kind, args }
}

fn var(name: &str) -> E {
    E::Var(name.to_owned())
}

fn big(n: u64) -> E {
    E::BigIntLit {
        neg: false,
        words: vec![n],
    }
}

fn let_(name: &str, value: E, body: E) -> E {
    E::Let {
        name: name.to_owned(),
        value: Box::new(value),
        body: Box::new(body),
        purity: None,
    }
}

fn func(name: &str, params: &[(&str, T)], ret_type: T, body: E) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: true,
        params: params.iter().map(|(p, _)| (*p).to_owned()).collect(),
        param_types: params.iter().map(|(_, ty)| *ty).collect(),
        ret_type,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::default(),
        body,
    }
}

fn module(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs,
    }
}

const OUTPUTS: [(TargetTriple, EmitKind); 2] = [
    (TargetTriple::Wasm32UnknownUnknown, EmitKind::StaticLib),
    (TargetTriple::Aarch64AppleDarwin, EmitKind::StaticLib),
];

fn compile(
    funcs: &[FrontendFunc],
    (target, emit): (TargetTriple, EmitKind),
    optimize: bool,
) -> Result<Vec<u8>, String> {
    let opts = CompileOptions {
        target,
        emit,
        optimize,
        ..CompileOptions::default()
    };
    compile_frontend_core(&module(funcs.to_vec()), &opts)
        .map(|out| out.artifact)
        .map_err(|e| e.to_string())
}

/// Every way to build: each output, without and with optimization.
fn builds() -> impl Iterator<Item = ((TargetTriple, EmitKind), bool)> {
    OUTPUTS
        .into_iter()
        .flat_map(|output| [false, true].map(|optimize| (output, optimize)))
}

fn result_type(op: PrimOp, number: T) -> T {
    if matches!(op, PrimOp::Add | PrimOp::Sub | PrimOp::Mul | PrimOp::Neg) {
        number
    } else {
        T::Scalar
    }
}

/// Each integer operation on two parameters of type `ty`, and on a helper that can be inlined.
fn every_op(ty: T, kind: IntKind) -> Vec<FrontendFunc> {
    let on = |op: PrimOp, args: Vec<E>, name: String| {
        func(
            &name,
            &[("x", ty), ("y", ty)],
            result_type(op, ty),
            prim(op, kind, args),
        )
    };
    BINARY
        .into_iter()
        .map(|op| on(op, vec![var("x"), var("y")], format!("f_{op:?}")))
        .chain([on(PrimOp::Neg, vec![var("x")], "f_Neg".to_owned())])
        .collect()
}

/// Operands whose kind only the type of `x + 0` tells, as the frontends write them.
fn exact_by_literal(op: PrimOp, mark: IntKind, kind: IntKind) -> FrontendFunc {
    let x = prim(PrimOp::Add, mark, vec![var("x"), big(0)]);
    let args = if op == PrimOp::Neg {
        vec![x]
    } else {
        vec![x, var("y")]
    };
    func(
        "f",
        &[("x", T::Unknown), ("y", T::Unknown)],
        result_type(op, T::SmallInt),
        prim(op, kind, args),
    )
}

#[test]
fn adr0471_i8_right_kinds_compile_to_the_same_output() {
    let unmarked = |f: &[FrontendFunc], build: ((TargetTriple, EmitKind), bool)| {
        compile(f, build.0, build.1).expect("unmarked")
    };
    for build in builds() {
        for (ty, kind) in [(T::Scalar, Wrap64), (T::SmallInt, Exact)] {
            assert_eq!(
                compile(&every_op(ty, kind), build.0, build.1).expect("marked"),
                unmarked(&every_op(ty, Unresolved), build),
                "{build:?} {kind:?}"
            );
        }
        for op in BINARY.into_iter().chain([PrimOp::Neg]) {
            assert_eq!(
                compile(&[exact_by_literal(op, Exact, Exact)], build.0, build.1).expect("marked"),
                unmarked(&[exact_by_literal(op, Unresolved, Unresolved)], build),
                "{build:?} {op:?}"
            );
        }
    }
}

fn assert_stops(funcs: &[FrontendFunc], build: ((TargetTriple, EmitKind), bool), what: &str) {
    let err = compile(funcs, build.0, build.1).expect_err(what);
    assert!(
        err.contains("is marked") && err.contains("but the compiler chose"),
        "{what}: {err}"
    );
}

#[test]
fn adr0471_i8_wrong_kinds_stop_the_build() {
    for build in builds() {
        for (ty, kind) in [(T::Scalar, Exact), (T::SmallInt, Wrap64)] {
            for f in every_op(ty, kind) {
                let what = format!("{build:?} {} {kind:?}", f.name);
                assert_stops(&[f], build, &what);
            }
        }
        for op in BINARY.into_iter().chain([PrimOp::Neg]) {
            let what = format!("{build:?} {op:?}");
            assert_stops(&[exact_by_literal(op, Exact, Wrap64)], build, &what);
            assert_stops(&[exact_by_literal(op, Wrap64, Exact)], build, &what);
        }
    }
}

/// The optimizer folds operations on known integers, which must not hide a wrong kind.
#[test]
fn adr0471_i8_folding_hides_no_wrong_kind() {
    let call = |args: Vec<E>| E::App {
        func: "helper".to_owned(),
        args,
        is_tail: false,
    };
    let two = || vec![E::IntLit(2), E::IntLit(3)];
    for build in builds() {
        for op in BINARY {
            let body = prim(op, Exact, two());
            let literal = func("f", &[], T::Scalar, body);
            assert_stops(&[literal], build, &format!("{build:?} {op:?} on literals"));

            let helper = FrontendFunc {
                is_pub: false,
                inline_hint: InlineHint::Always,
                ..func(
                    "helper",
                    &[("x", T::Scalar), ("y", T::Scalar)],
                    T::Scalar,
                    prim(op, Exact, vec![var("x"), var("y")]),
                )
            };
            let main = func("f", &[], T::Scalar, call(two()));
            assert_stops(
                &[main, helper],
                build,
                &format!("{build:?} {op:?} in a helper"),
            );
        }
        let chain = prim(
            PrimOp::Add,
            Exact,
            vec![
                prim(PrimOp::Add, Unresolved, vec![var("x"), E::IntLit(1)]),
                E::IntLit(2),
            ],
        );
        assert_stops(
            &[func("f", &[("x", T::Scalar)], T::Scalar, chain)],
            build,
            "a chain of additions",
        );
    }
}

/// Two equal operations become one whether or not the kind of each is known, and the kind that is
/// known is still checked.
#[test]
fn adr0471_i8_shared_operations_keep_the_known_kind() {
    let twice = |ty: T, first: IntKind, second: IntKind| {
        let add = |kind| prim(PrimOp::Mul, kind, vec![var("x"), var("y")]);
        let sum = prim(PrimOp::BitXor, Unresolved, vec![var("a"), var("b")]);
        let body = let_("a", add(first), let_("b", add(second), sum));
        vec![func("f", &[("x", ty), ("y", ty)], T::Scalar, body)]
    };
    for build in builds() {
        let plain = compile(&twice(T::Scalar, Unresolved, Unresolved), build.0, build.1);
        let plain = plain.expect("unmarked");
        for (first, second) in [(Wrap64, Unresolved), (Unresolved, Wrap64), (Wrap64, Wrap64)] {
            let marked = compile(&twice(T::Scalar, first, second), build.0, build.1);
            assert_eq!(marked.expect("marked"), plain, "{first:?} {second:?}");
        }
        for (first, second) in [
            (Exact, Unresolved),
            (Unresolved, Exact),
            (Wrap64, Exact),
            (Exact, Wrap64),
        ] {
            let what = format!("{build:?} {first:?} {second:?}");
            assert_stops(&twice(T::Scalar, first, second), build, &what);
        }
    }
}

/// A module whose integer operations have `kind`.
fn plain_module(kind: IntKind) -> FrontendCoreModule {
    let body = prim(
        PrimOp::BitAnd,
        Unresolved,
        vec![
            prim(PrimOp::Add, kind, vec![var("x"), E::IntLit(1)]),
            prim(PrimOp::Neg, kind, vec![var("x")]),
        ],
    );
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION,
        ..module(vec![func("f", &[("x", T::Scalar)], T::Scalar, body)])
    }
}

/// The bytes that mimoid wrote for `plain_module` before it had integer kinds.
const PLAIN_BYTES: &str =
    "4d434f5202000800020166017800000001000101010100000000000b0e020b0002000101020b05010001";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn adr0471_i8_modules_without_kinds_keep_their_bytes() {
    assert_eq!(
        hex(&plain_module(Unresolved).to_binary_bytes()),
        PLAIN_BYTES
    );
}

#[test]
fn adr0471_i8_binary_round_trip_keeps_the_kinds() {
    for kind in [Wrap64, Exact] {
        let marked = FrontendCoreModule {
            schema_version: MCORE_IR_SCHEMA_VERSION_V2,
            ..plain_module(kind)
        };
        let bytes = marked.to_binary_bytes();
        let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
        let plain = plain_module(Unresolved).to_binary_bytes();
        assert_eq!(
            flags,
            u16::from_le_bytes([plain[6], plain[7]]) | MCORE_BIN_FLAG_INT_KINDS_V2
        );
        let read = parse_frontend_core_binary(&bytes).expect("read");
        assert_eq!(read, marked);
        assert_ne!(read.funcs[0].body, plain_module(Unresolved).funcs[0].body);
        assert_eq!(read.to_binary_bytes(), bytes);
    }
    // Only the two operations that have a kind take one more byte.
    let size = |kind| plain_module(kind).to_binary_bytes().len();
    assert_eq!(size(Wrap64), size(Unresolved) + 2);
}

#[test]
fn adr0471_i8_bad_kinds_are_rejected() {
    let bytes = plain_module(Wrap64).to_binary_bytes();
    let other = plain_module(Exact).to_binary_bytes();
    let at = (0..bytes.len())
        .find(|&i| bytes[i] != other[i])
        .expect("the kinds differ");
    let mut bad = bytes;
    bad[at] = 3;
    let err = parse_frontend_core_binary(&bad).expect_err("an unknown kind");
    assert!(err.contains("integer kind"), "{err}");

    let misplaced = module(vec![func(
        "f",
        &[("x", T::Scalar)],
        T::Scalar,
        prim(PrimOp::BitNot, Wrap64, vec![var("x")]),
    )]);
    let err = misplaced.validate().expect_err("no integer kind");
    assert!(err.contains("integer kind"), "{err}");
}

/// The dumps show a kind only when it is known.
#[test]
fn adr0471_i8_dumps_show_only_known_kinds() {
    let dumps = |kind: IntKind| {
        let opts = CompileOptions {
            emit: EmitKind::StaticLib,
            emit_ir_dumps: true,
            ..CompileOptions::default()
        };
        let out = compile_frontend_core(&module(every_op(T::Scalar, kind)), &opts);
        let out = out.expect("compile");
        [out.mcore_ir, out.mssa_ir]
    };
    for (marked, plain) in dumps(Wrap64).into_iter().zip(dumps(Unresolved)) {
        assert!(!plain.contains("kind: "), "{plain}");
        assert_eq!(marked.matches("kind: Wrap64, ").count(), BINARY.len() + 1);
        assert_eq!(marked.replace("kind: Wrap64, ", ""), plain);
    }
}
