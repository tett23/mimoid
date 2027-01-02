//! ADR 0084: Idris 2 implicit/auto/erased records, forward declarations,
//! infix/projection clause definitions, and user-defined postfix projections.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile_all(inputs: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let inputs: Vec<(&Path, &str)> = inputs.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &inputs)
}

fn assert_prints(src: &str, expected: &str) {
    let mods = compile_all(&[("Main.idr", src)]).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0084_i1_forward_record_declaration_compiles_with_body() {
    assert_prints(
        "module Main\n\nexport\nrecord Box a\n\nexport\nrecord Box a where\n  constructor MkBox\n  val : a\n\nmain : IO ()\nmain = printLn (MkBox 42).val\n",
        "42\n",
    );
}

#[test]
fn adr0084_i2_erased_fields_are_dropped_from_runtime_constructor() {
    let src = "module Main\n\ndata EqP : a -> a -> Type where\n  ERefl : EqP x x\n\nrecord Ix where\n  constructor MkIx\n  {0 tag : Int}\n  val : Int\n  {auto 0 prf : EqP val val}\n\nbump : Ix -> Ix\nbump (MkIx v) = MkIx (v + 1)\n\nmain : IO ()\nmain = do\n  let x = MkIx 41\n  let y = { val := 42 } x\n  printLn (bump x).val\n  printLn y.val\n";
    let mods = compile_all(&[("Main.idr", src)]).expect("compile program");
    let ctor = mods[0]
        .ctors
        .iter()
        .find(|c| c.name.contains("MkIx"))
        .expect("MkIx constructor");
    assert_eq!(ctor.arity, 1);
    assert_e2e_wasm_and_native(&mods, "42\n42\n");
}

#[test]
fn adr0084_i3_auto_field_resolves_interface_dictionary_and_explicit_dict() {
    assert_prints(
        "module Main\n\ninterface Sh a where\n  sh : a -> String\n\nSh Integer where\n  sh x = show x\n\n[rev] Sh Integer where\n  sh x = \"r:\" ++ show x\n\nrecord Box k where\n  constructor MkB\n  {auto shInst : Sh k}\n  val : k\n\nrender : Box k -> String\nrender (MkB @{d} v) = sh @{d} v\n\nrenderDefault : Box k -> String\nrenderDefault (MkB v) = sh v\n\nmain : IO ()\nmain = do\n  let b1 = MkB 7\n  let b2 = MkB @{rev} 9\n  putStrLn (render b1)\n  putStrLn (renderDefault b1)\n  putStrLn (render b2)\n",
        "7\n7\nr:9\n",
    );
}

#[test]
fn adr0084_i4_named_constructor_arguments_reorder_fields() {
    assert_prints(
        "module Main\n\nrecord P where\n  constructor MkP\n  {meta : Int}\n  x, y : Int\n\nmain : IO ()\nmain = do\n  let p = MkP { y = 2, x = 40, meta = 0 }\n  printLn (p.x + p.y)\n  let q = MkP { y = 10, x = 32, meta = 7 }\n  printLn (q.x + q.y)\n",
        "42\n42\n",
    );
    let err_src = "module Main\n\nrecord P where\n  constructor MkP\n  {meta : Int}\n  x, y : Int\n\nmain : IO ()\nmain = do\n  let q = MkP { y = 10, x = 32 }\n  printLn (q.x + q.y)\n";
    let err = compile_all(&[("Main.idr", err_src)]).expect_err("omitted undetermined implicit");
    assert!(
        err.contains("cannot determine the value of `meta`"),
        "{err}"
    );
}

#[test]
fn adr0084_i5_infix_and_curried_infix_clause_definitions() {
    assert_prints(
        "module Main\n\ninfixl 5 `comb`\n\n(++) : List Int -> List Int -> List Int\n[] ++ ys = ys\n(x :: xs) ++ ys = x :: (xs ++ ys)\n\ncomb : Int -> Int -> Int -> Int\n(a `comb` b) c = a + b + c\n\nsumList : List Int -> Int\nsumList [] = 0\nsumList (x :: xs) = x + sumList xs\n\nmain : IO ()\nmain = do\n  printLn (sumList ([10, 20] ++ [12]))\n  printLn ((10 `comb` 20) 12)\n",
        "42\n42\n",
    );
}

#[test]
fn adr0084_i6_postfix_projection_clause_and_overloaded_postfix_fn() {
    assert_prints(
        "module Main\n\nrecord A where\n  constructor MkA\n  aVal : Int\n\nrecord B where\n  constructor MkB\n  bVal : Int\n\nnamespace NS1\n  export\n  (.tag) : A -> Int\n  r.tag = r.aVal + 1\n\nnamespace NS2\n  export\n  (.tag) : B -> Int\n  _.tag = 20\n\n(.twice) : Int -> Int\nn.twice = n + n\n\nmain : IO ()\nmain = do\n  let a = MkA 21\n  let b = MkB 0\n  printLn (a.tag + b.tag)\n  printLn (21.twice)\n",
        "42\n42\n",
    );
}

#[test]
fn adr0084_i7_infix_user_constructors_and_as_patterns() {
    assert_prints(
        "module Main\n\ndata PairOp = Empty | (.-) Int Int\n\ndata ConsOp = CNil | (::) Int ConsOp\n\nsumPair : PairOp -> Int\nsumPair Empty = 0\nsumPair p@(a .- b) = a + b\n\nsumCons : ConsOp -> Int\nsumCons CNil = 0\nsumCons (x :: xs) = x + sumCons xs\n\nmain : IO ()\nmain = do\n  printLn (sumPair (20 .- 22))\n  printLn (sumCons (40 :: (2 :: CNil)))\n",
        "42\n42\n",
    );
}
