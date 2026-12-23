//! Programs shared by the ADR 0259 tests of the IR, native, and wasm crates.

use crate::cases::*;
use mimoid_ir::builtins::{BuiltinKind, UNSUPPORTED_BUILTIN, ValType};
use mimoid_ir::frontend_ir::{
    FrontendBuiltin, FrontendCoreModule, FrontendExpr as E, FrontendFunc,
};
use mimoid_ir::mcore::PrimOp;

const MESSAGE: &str = "mimoid: runtime error 14: unsupported operation\n";

const S: ValType = ValType::Scalar;

/// Declares `__unsupported` in a module of the ADR 0170 cases.
pub fn declare(mut m: FrontendCoreModule) -> FrontendCoreModule {
    m.builtins.push(FrontendBuiltin {
        name: UNSUPPORTED_BUILTIN.to_owned(),
        arity: 0,
        kind: BuiltinKind::Stub,
    });
    m
}

/// `positive n` returns `n`, or reaches `__unsupported` when `n` is not positive.
fn positive() -> FrontendFunc {
    func(
        "positive",
        &[("n", S)],
        S,
        if_(
            prim(PrimOp::Gt, vec![var("n"), int(0)]),
            var("n"),
            fail(UNSUPPORTED_BUILTIN),
        ),
    )
}

/// `main = positive 0`.
pub fn stop_program() -> Vec<FrontendFunc> {
    vec![positive(), entry(app("positive", vec![int(0)]))]
}

/// `main = let x = __unsupported () in 7`.
pub fn unused_program() -> Vec<FrontendFunc> {
    vec![entry(let_("x", fail(UNSUPPORTED_BUILTIN), int(7)))]
}

fn stops(name: &str, funcs: Vec<FrontendFunc>) -> FailCase {
    FailCase {
        name: name.to_owned(),
        funcs,
        code: 14,
        message: MESSAGE,
    }
}

pub fn stop_cases() -> Vec<FailCase> {
    vec![stops("positive", stop_program())]
}

/// Programs that do not use the value of `__unsupported`.
pub fn unused_cases() -> Vec<FailCase> {
    let call = vec![
        positive(),
        entry(let_("x", app("positive", vec![int(0)]), int(7))),
    ];
    vec![
        stops("unused_builtin", unused_program()),
        stops("unused_call", call),
    ]
}

/// `try __unsupported () catch _ -> 9` around a call, with its value used and unused.
pub fn caught_cases() -> Vec<FailCase> {
    let caught = |body: E| {
        vec![
            positive(),
            func(
                "f",
                &[("n", S)],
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
    let call = || app("positive", vec![var("n")]);
    vec![
        stops("caught", caught(prim(PrimOp::Add, vec![call(), int(1)]))),
        stops("caught_unused", caught(let_("x", call(), int(7)))),
        stops("caught_builtin", caught(fail(UNSUPPORTED_BUILTIN))),
    ]
}

/// Programs that do not run `__unsupported`.
pub fn untaken_cases() -> Vec<ValueCase> {
    let lazy_unused = lazy("t", app("positive", vec![int(0)]), int(7));
    vec![
        ValueCase {
            name: "untaken".to_owned(),
            funcs: vec![positive(), entry(app("positive", vec![int(5)]))],
            value: 5,
        },
        ValueCase {
            name: "lazy".to_owned(),
            funcs: vec![positive(), entry(lazy_unused)],
            value: 7,
        },
    ]
}
