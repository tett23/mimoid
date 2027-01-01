//! ADR 0471 I8: the operations on `int` are marked as exact ones, those on the other integer types
//! as 64-bit ones, and the compiler makes the operations that the marks say.

use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr, IntKind, PrimOp};
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_lang_common::ir::visit_mut;
use std::path::Path;

const SRC: &str = "import std/num/int64
import std/num/int32

fun exactint(x: int, y: int): int
  if x < y then ~(x * y) else x + y - 1

fun wrapint64(x: int64, y: int64): int64
  if x < y then x * y else x + y

fun wrapint32(x: int32, y: int32): int32
  x + y

fun wrapchar(c: char): bool
  c >= 'x'

fun main()
  val big = \"9223372036854775807\".parse-int.default(0)
  println(exactint(big, 2).show ++ \" \" ++ exactint(2, big).show)
  println(wrapint64(big.int64, 2.int64).show ++ \" \" ++ wrapint64(2.int64, big.int64).show)
  println(wrapint32(2147483647.int32, 1.int32).show)
  println(wrapchar('y').show)
";

fn compile() -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("main.kk"), SRC)]).expect("compile")
}

/// The integer operations of the functions whose names contain `name`.
fn operations(mods: &[FrontendCoreModule], name: &str) -> Vec<(PrimOp, IntKind)> {
    let mut found = Vec::new();
    for f in mods.iter().flat_map(|m| &m.funcs) {
        if f.name.contains(name) {
            visit_mut(&mut f.body.clone(), &mut |e| {
                if let FrontendExpr::Prim { op, kind, .. } = e
                    && op.has_int_kind()
                {
                    found.push((*op, *kind));
                }
            });
        }
    }
    found
}

#[test]
fn adr0471_i8_koka_marks_integer_operations() {
    let mods = compile();
    // An operator on two integers calls the function of the library for it, and one on two
    // characters is an operation of its own.
    for (name, kind) in [
        ("std__core__int__0_x28z_lt_x29z", IntKind::Exact),
        ("std__core__int__0_x28z_st_x29z", IntKind::Exact),
        ("std__core__int__0_x28z_tl_x29z", IntKind::Exact),
        ("std__core__int__0int_mnadd", IntKind::Exact),
        ("std__core__int__0int_mnsub", IntKind::Exact),
        ("std__num__int64__0_x28z_lt_x29z", IntKind::Wrap64),
        ("std__num__int64__0_x28z_st_x29z", IntKind::Wrap64),
        ("std__num__int64__0_x28z_pl_x29z", IntKind::Wrap64),
        ("std__num__int32__0_x28z_pl_x29z", IntKind::Wrap64),
        ("wrapchar", IntKind::Wrap64),
    ] {
        let found = operations(&mods, name);
        assert!(!found.is_empty(), "{name}: no integer operation");
        assert!(found.iter().all(|(_, k)| *k == kind), "{name}: {found:?}");
    }
}

#[test]
fn adr0471_i8_koka_marks_agree_with_the_compiler() {
    assert_e2e_without_and_with_optimization(
        &compile(),
        "9223372036854775808 -18446744073709551614\n\
         -9223372036854775807 -2\n\
         -2147483648\n\
         True\n",
    );
}
