//! ADR 0057: type checking of Idris 2 programs, `record`s and `interface`s by type.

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

fn assert_error(src: &str, want: &str) {
    let err = compile_all(&[("Main.idr", src)]).expect_err("must not compile");
    assert!(err.contains(want), "want `{want}`, got: {err}");
}

const SH: &str = "interface Sh a where\n  sh : a -> String\n\nSh Integer where\n  sh = show\n\n";

const SH_LIST: &str =
    "Sh a => Sh (List a) where\n  sh [] = \"\"\n  sh (x :: xs) = sh x ++ sh xs\n\n";

const AB: &str = "record A where\n  constructor MkA\n  name : String\n\nrecord B where\n  constructor MkB\n  name : String\n  size : Int\n\n";

#[test]
fn adr0057_i1_body_type_against_the_declaration_is_a_mismatch() {
    assert_error(
        "module Main\n\nf : Int -> Int\nf x = \"a\"\n\nmain : IO ()\nmain = putStrLn (show (f 1))\n",
        "4:7: type mismatch",
    );
}

#[test]
fn adr0057_i1_argument_type_against_the_declaration_is_a_mismatch() {
    assert_error(
        "module Main\n\nf : Int -> Int\nf x = x\n\nmain : IO ()\nmain = putStrLn (show (f \"a\"))\n",
        "type mismatch",
    );
}

#[test]
fn adr0057_i2_record_is_a_single_constructor_value() {
    assert_prints(
        "module Main\n\nrecord P where\n  constructor MkP\n  x, y : Int\n\nsumP : P -> Int\nsumP (MkP a b) = a + b\n\nmain : IO ()\nmain = do\n  putStrLn (show (MkP 1 2).y)\n  putStrLn (show (sumP (MkP 3 4)))\n",
        "2\n7\n",
    );
}

#[test]
fn adr0057_i2_record_without_constructor_clause_gets_a_hidden_constructor() {
    let src = "module Main\n\nrecord Q where\n  qa : Int\n  qb, qc : String\n\nbump : Q -> Q\nbump q = { qa := qa q + 1 } q\n\nmain : IO ()\nmain = putStrLn \"ok\"\n";
    let mods = compile_all(&[("Main.idr", src)]).expect("compile program");
    let ctor = mods[0]
        .ctors
        .iter()
        .find(|c| c.name.ends_with("mkQ"))
        .expect("hidden constructor");
    assert_eq!(ctor.arity, 3);
    assert_e2e_wasm_and_native(&mods, "ok\n");
}

#[test]
fn adr0057_i3_same_named_fields_are_selected_by_type() {
    assert_prints(
        &format!(
            "module Main\n\n{AB}main : IO ()\nmain = do\n  putStrLn (name (MkA \"x\") ++ name (MkB \"y\" 3))\n  let b = MkB \"z\" 4\n  putStrLn (b.name ++ show b.size)\n  putStrLn (B.name b)\n"
        ),
        "xy\nz4\nz\n",
    );
}

#[test]
fn adr0057_i3_projection_section_is_selected_by_type() {
    assert_prints(
        &format!(
            "module Main\n\n{AB}names : List B -> List String\nnames bs = map (.name) bs\n\njoin : List String -> String\njoin [] = \"\"\njoin (s :: ss) = s ++ join ss\n\nmain : IO ()\nmain = putStrLn (join (names [MkB \"p\" 1, MkB \"q\" 2]))\n"
        ),
        "pq\n",
    );
}

#[test]
fn adr0057_i4_update_replaces_only_the_named_fields() {
    assert_prints(
        "module Main\n\nrecord P where\n  constructor MkP\n  x, y : Int\n\nmain : IO ()\nmain = do\n  let p = MkP 1 2\n  let q = { x := 5 } p\n  let r = { y $= (+ 10), x := 7 } p\n  putStrLn (show p.x ++ \" \" ++ show q.x ++ \" \" ++ show q.y)\n  putStrLn (show r.x ++ \" \" ++ show r.y)\n",
        "1 5 2\n7 12\n",
    );
}

#[test]
fn adr0057_i5_result_only_method_uses_the_inferred_instance() {
    assert_prints(
        "module Main\n\ninterface Mon a where\n  neutral : a\n\nMon Int where\n  neutral = 0\n\nMon String where\n  neutral = \"e\"\n\nmain : IO ()\nmain = do\n  putStrLn (show (the Int neutral))\n  putStrLn (the String neutral)\n",
        "0\ne\n",
    );
}

#[test]
fn adr0057_i5_method_selected_by_the_declared_result_type() {
    assert_prints(
        "module Main\n\ninterface Mon a where\n  neutral : a\n\nMon Int where\n  neutral = 41\n\nMon String where\n  neutral = \"s\"\n\nn : Int\nn = neutral + 1\n\ns : String\ns = neutral\n\nmain : IO ()\nmain = putStrLn (show n ++ s)\n",
        "42s\n",
    );
}

#[test]
fn adr0057_i6_constrained_implementation_resolves_its_context() {
    assert_prints(
        &format!("module Main\n\n{SH}{SH_LIST}main : IO ()\nmain = putStrLn (sh [1, 2])\n"),
        "12\n",
    );
}

#[test]
fn adr0057_i6_constrained_function_receives_the_dictionary() {
    assert_prints(
        &format!(
            "module Main\n\n{SH}{SH_LIST}twice : Sh a => a -> String\ntwice x = sh x ++ sh x\n\nmain : IO ()\nmain = putStrLn (twice [3, 4])\n"
        ),
        "3434\n",
    );
}

#[test]
fn adr0057_i6_default_method_and_parent_interface() {
    assert_prints(
        &format!(
            "module Main\n\n{SH}interface Sh a => Desc a where\n  desc : a -> String\n  desc x = \"<\" ++ sh x ++ \">\"\n  tag : a -> String\n\nDesc Integer where\n  tag _ = \"int\"\n\nboth : Desc a => a -> String\nboth x = desc x ++ tag x ++ sh x\n\nmain : IO ()\nmain = putStrLn (both 5)\n"
        ),
        "<5>int5\n",
    );
}

#[test]
fn adr0057_i7_missing_implementation_is_an_error() {
    assert_error(
        &format!("module Main\n\n{SH}main : IO ()\nmain = putStrLn (sh \"a\")\n"),
        "no implementation of `Sh` for `String`",
    );
}

#[test]
fn adr0057_i7_undetermined_type_of_a_projection_is_an_error() {
    assert_error(
        &format!(
            "module Main\n\n{AB}Pick : Bool -> Type\nPick True = A\nPick False = B\n\nmk : (b : Bool) -> Pick b\nmk True = MkA \"x\"\nmk False = MkB \"y\" 1\n\nnameOf : Bool -> String\nnameOf b = name (mk b)\n\nmain : IO ()\nmain = putStrLn (nameOf True)\n"
        ),
        "cannot determine the type for `name`",
    );
}

#[test]
fn adr0057_i8_named_implementation_is_used_only_when_named() {
    assert_prints(
        &format!(
            "module Main\n\n{SH}[rev] Sh Integer where\n  sh x = \"r\"\n\ng : Sh a => a -> String\ng x = sh x\n\nmain : IO ()\nmain = do\n  putStrLn (g @{{rev}} 1)\n  putStrLn (g 1)\n"
        ),
        "r\n1\n",
    );
}

#[test]
fn adr0057_i10_implementation_of_another_module_is_a_candidate() {
    let lib = "module Lib\n\npublic export\ninterface Sh a where\n  sh : a -> String\n\npublic export\nSh Integer where\n  sh x = show (x + 0)\n\npublic export\nrecord P where\n  constructor MkP\n  px : Int\n\nexport\ndescribe : Sh a => a -> String\ndescribe x = \"=\" ++ sh x\n";
    let main = "module Main\n\nimport Lib\n\nmain : IO ()\nmain = do\n  putStrLn (sh 1)\n  putStrLn (describe 2)\n  putStrLn (show (MkP 3).px)\n";
    let mods = compile_all(&[("Main.idr", main), ("Lib.idr", lib)]).expect("compile program");
    assert_e2e_wasm_and_native(&mods, "1\n=2\n3\n");
}

const ERASED: &str = "module Main\n\nidi : {a : Type} -> a -> a\nidi x = x\n\nidf : (a : Type) -> a -> a\nidf _ x = x\n\nvlen : (0 n : Nat) -> Int -> Int\nvlen n k = k + 1\n\nmain : IO ()\nmain = do\n  printLn (idi 4)\n  printLn (idf Int 5)\n  printLn (vlen 3 41)\n  printLn (idf Nat 6)\n  printLn (foldl (+) 0 (map (vlen 0) [1, 2]))\n";

#[test]
fn adr0057_a2_type_and_erased_arguments_are_not_passed() {
    let mods = compile_all(&[("Main.idr", ERASED)]).expect("compile program");
    let params = |n: &str| {
        mods[0]
            .funcs
            .iter()
            .find(|f| f.name == n)
            .map(|f| f.params.len())
            .expect("function")
    };
    assert_eq!(params("Main__idi"), 1);
    assert_eq!(params("Main__idf"), 1);
    assert_eq!(params("Main__vlen"), 1);
}

#[test]
fn adr0057_a2_type_and_erased_arguments_print_the_value() {
    assert_prints(ERASED, "4\n5\n42\n6\n5\n");
}

#[test]
fn adr0057_hex_octal_binary_and_u64_int_literals() {
    assert_prints(
        "module Main\n\nmax64 : Int\nmax64 = 0xffff_ffff_ffff_ffff\n\nmain : IO ()\nmain = do\n  printLn 0x0\n  printLn 0x2a\n  printLn 0o52\n  printLn 0b101010\n  printLn (max64 + 1)\n",
        "0\n42\n42\n42\n0\n",
    );
}

#[test]
fn adr0057_cross_module_type_synonym_unfolds() {
    let lib = "module Lib\n\npublic export\nPairList : Type -> Type\nPairList a = List (Int, a)\n";
    let main = "module Main\n\nimport Lib\n\nmk : a -> PairList a\nmk x = [(42, x)]\n\nmain : IO ()\nmain = case mk \"ok\" of\n  [] => putStrLn \"empty\"\n  (n, s) :: _ => putStrLn (show n ++ s)\n";
    let mods = compile_all(&[("Main.idr", main), ("Lib.idr", lib)]).expect("compile program");
    assert_e2e_wasm_and_native(&mods, "42ok\n");
}

#[test]
fn adr0057_implicit_binder_in_local_arg_and_mid_arrow_constraint() {
    assert_prints(
        &format!(
            "module Main\n\n{SH}data EqBox : a -> a -> Type where\n  EqRefl : EqBox x x\n\nuseLocal : ({{0 x : Int}} -> EqBox x x) -> Int -> Int\nuseLocal pf n = case pf of EqRefl => n\n\nmidImplicit : Int -> {{0 m : Nat}} -> Int -> Int\nmidImplicit x y = x + y\n\nmidConstraint : Int -> Sh a => a -> String\nmidConstraint k x = show k ++ sh x\n\nmidErasedConstraint : Int -> (0 p : EqBox 1 1) => Int\nmidErasedConstraint x = x + 1\n\nmain : IO ()\nmain = do\n  putStrLn (show (useLocal EqRefl 10))\n  putStrLn (show (midImplicit 20 22))\n  putStrLn (midConstraint 7 5)\n  putStrLn (show (midErasedConstraint 41 @{{EqRefl}}))\n"
        ),
        "10\n42\n75\n42\n",
    );
}

#[test]
fn adr0057_unevaluated_type_level_fn_and_gadt_pattern_no_false_mismatch() {
    assert_prints(
        "module Main\n\ndata Nat = Z | S Nat\n\ndata EqP : a -> a -> Type where\n  ERefl : EqP x x\n\ncoe : (f : a -> Type) -> EqP i j -> f i -> f j\ncoe f ERefl x = x\n\ndata Box : Nat -> Type where\n  MkBox : Int -> Box n\n\ndoubleN : Nat -> Nat\ndoubleN Z = Z\ndoubleN (S k) = S (S (doubleN k))\n\nboxApp : (n : Nat) -> Box (doubleN n) -> Int\nboxApp Z (MkBox v) = v\nboxApp (S k) (MkBox v) = v\n\nmain : IO ()\nmain = do\n  let b : Box (doubleN Z) = MkBox 42\n  printLn (boxApp Z b)\n  printLn (the Int (coe (\\_ => Int) ERefl (the Int 42)))\n",
        "42\n42\n",
    );
}

#[test]
fn adr0057_record_with_implicit_parameters_unifies() {
    assert_prints(
        "module Main\n\nrecord Box {0 a : Type} (x : a) where\n  constructor MkBox\n  val : Int\n\ngetVal : Box 1 -> Int\ngetVal (MkBox v) = v\n\nmk : Int -> Box 1\nmk n = MkBox n\n\nmain : IO ()\nmain = printLn (getVal (mk 42))\n",
        "42\n",
    );
}

#[test]
fn adr0057_user_defined_cons_pattern_uses_ctor_type() {
    assert_prints(
        "module Main\n\ndata MySeq : Type -> Type where\n  MyNil : MySeq a\n  (::) : a -> MySeq a -> MySeq a\n\nheadOr : a -> MySeq a -> a\nheadOr d MyNil = d\nheadOr d (x :: xs) = x\n\nmain : IO ()\nmain = printLn (headOr 0 (42 :: MyNil))\n",
        "42\n",
    );
}
