//! Programs shared by the ADR 0191 tests of the native and wasm crates.

use crate::cases::*;
use mimoid_ir::builtins::{BuiltinKind, ValType};
use mimoid_ir::frontend_ir::{
    FrontendBuiltin, FrontendCoreModule, FrontendExpr as E, FrontendFunc,
};
use mimoid_ir::mcore::PrimOp;

pub const INVALID_CHAR: &str = "__invalid_char";
pub const MESSAGE: &str = "mimoid: runtime error 13: character is not a Unicode scalar value\n";

/// Numbers just outside the Unicode scalar values.
pub const INVALID: [i64; 4] = [0xD800, 0xDFFF, 0x11_0000, -1];

const S: ValType = ValType::Scalar;

/// Declares `__invalid_char` in a module of the ADR 0170 cases.
pub fn declare(mut m: FrontendCoreModule) -> FrontendCoreModule {
    m.builtins.push(FrontendBuiltin {
        name: INVALID_CHAR.to_owned(),
        arity: 0,
        kind: BuiltinKind::Stub,
    });
    m
}

/// `check n` returns `n`, or reaches `__invalid_char` when `n` is not a Unicode scalar value.
fn check() -> FrontendFunc {
    let n = || var("n");
    let stop = || fail(INVALID_CHAR);
    func(
        "check",
        &[("n", S)],
        S,
        if_(
            prim(PrimOp::Lt, vec![n(), int(0)]),
            stop(),
            if_(
                prim(PrimOp::Gt, vec![n(), int(0x10_FFFF)]),
                stop(),
                if_(
                    prim(PrimOp::Lt, vec![n(), int(0xD800)]),
                    n(),
                    if_(prim(PrimOp::Le, vec![n(), int(0xDFFF)]), stop(), n()),
                ),
            ),
        ),
    )
}

/// `main = check <n>`.
pub fn check_program(n: i64) -> Vec<FrontendFunc> {
    vec![check(), entry(app("check", vec![int(n)]))]
}

/// Programs that do not run `__invalid_char`.
pub fn untaken_cases() -> Vec<ValueCase> {
    let mut out: Vec<ValueCase> = [0, 0xD7FF, 0xE000, 0x10_FFFF]
        .into_iter()
        .map(|n| ValueCase {
            name: format!("check_{n:x}"),
            funcs: check_program(n),
            value: n,
        })
        .collect();
    // `h` forces `t` only when `c` is not zero.
    out.push(ValueCase {
        name: "lazy".to_owned(),
        funcs: vec![
            check(),
            func(
                "h",
                &[("c", S), ("t", ValType::Unknown)],
                S,
                if_(
                    prim(PrimOp::Eq, vec![var("c"), int(0)]),
                    int(7),
                    E::Force(Box::new(var("t"))),
                ),
            ),
            func(
                "g",
                &[("c", S), ("n", S)],
                S,
                lazy(
                    "t",
                    app("check", vec![var("n")]),
                    app("h", vec![var("c"), var("t")]),
                ),
            ),
            entry(app("g", vec![int(0), int(0xD800)])),
        ],
        value: 7,
    });
    out
}

/// `try check 0xD800 catch _ -> 9`, with the value of `check` used.
pub fn caught_program() -> Vec<FrontendFunc> {
    vec![
        check(),
        func(
            "f",
            &[("n", S)],
            S,
            E::TryCatch {
                body: Box::new(prim(
                    PrimOp::Add,
                    vec![app("check", vec![var("n")]), int(1)],
                )),
                catch_var: "e".to_owned(),
                handler: Box::new(int(9)),
            },
        ),
        entry(app("f", vec![int(0xD800)])),
    ]
}

fn stops(name: String, funcs: Vec<FrontendFunc>) -> FailCase {
    FailCase {
        name,
        funcs,
        code: 13,
        message: MESSAGE,
    }
}

pub fn invalid_cases() -> Vec<FailCase> {
    INVALID
        .into_iter()
        .map(|n| stops(format!("check_{n:x}"), check_program(n)))
        .collect()
}

pub fn caught_cases() -> Vec<FailCase> {
    vec![stops("caught".to_owned(), caught_program())]
}
