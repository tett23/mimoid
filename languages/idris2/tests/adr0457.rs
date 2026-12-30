//! Tests for root ADR 0457: normalize Idris 2 heterogeneous list expected types.

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

const QUANTIFIERS: &str = r#"module Data.List.Quantifiers

namespace All
  public export
  data All : (0 p : a -> Type) -> List a -> Type where
    Nil  : All p Nil
    (::) : {0 xs : List a} -> p x -> All p xs -> All p (x :: xs)

  public export
  HList : List Type -> Type
  HList = All id
"#;

#[test]
fn root_adr0457_i1_i3_alias_identity_and_scope() {
    // 1. Point-free alias with residual argument order and qualified/aliased imports.
    let mod_a = r#"module ModA

public export
data Pair2 : Type -> Type -> Type where
  MkPair2 : a -> b -> Pair2 a b

public export
Partial : Type -> Type -> Type
Partial = Pair2

public export
FlipFirst : Type -> Type -> Type
FlipFirst b a = Pair2 a b
"#;
    let mod_b = r#"module ModB

public export
Partial : Type -> Type -> Type
Partial a b = Either b a
"#;
    let main_src = r#"module Main

import ModA as A
import ModB as B
import Prelude as P

id : Type -> Type
id _ = String

userIdCheck : id Bool
userIdCheck = "hello"

preludeIdCheck : P.id Bool
preludeIdCheck = True

qualIdCheck : Prelude.id Nat
qualIdCheck = 7

partialA : A.Partial Bool Nat
partialA = MkPair2 True 5

partialB : B.Partial Bool Nat
partialB = Left 9

flipOrder : A.FlipFirst Nat Bool
flipOrder = MkPair2 False 3

showPair : Pair2 Bool Nat -> String
showPair (MkPair2 b n) = show b ++ ":" ++ show n

showEither : Either Nat Bool -> String
showEither (Left n) = show n
showEither (Right b) = show b

main : IO ()
main = do
  putStrLn userIdCheck
  printLn preludeIdCheck
  printLn qualIdCheck
  putStrLn (showPair partialA)
  putStrLn (showEither partialB)
  putStrLn (showPair flipOrder)
"#;
    let mods = compile_program(
        &FRONTEND,
        &[
            (Path::new("Main.idr"), main_src),
            (Path::new("ModA.idr"), mod_a),
            (Path::new("ModB.idr"), mod_b),
        ],
    )
    .expect("compile");
    assert_e2e_wasm_and_native(&mods, "hello\nTrue\n7\nTrue:5\n9\nFalse:3\n");

    // 2. Shadowed user `id` MUST NOT reduce as `Prelude.id`.
    let shadowed_err = compile_program(
        &FRONTEND,
        &[(
            Path::new("Main.idr"),
            r#"module Main

id : Type -> Type
id _ = String

bad : id Bool
bad = True

main : IO ()
main = putStrLn bad
"#,
        )],
    )
    .expect_err("user id must not reduce via Prelude.id");
    assert!(
        shadowed_err.contains("type mismatch"),
        "unexpected error: {shadowed_err}"
    );

    // 3. `Prelude.id` mismatch keeps exact element type diagnostic.
    let prelude_err = compile_program(
        &FRONTEND,
        &[(
            Path::new("Main.idr"),
            r#"module Main

bad : Prelude.id Bool
bad = "nope"

main : IO ()
main = printLn bad
"#,
        )],
    )
    .expect_err("Prelude.id Bool must reject String");
    assert!(
        prelude_err.contains("type mismatch"),
        "unexpected error: {prelude_err}"
    );

    // 4. Residual argument order must distinguish `Pair2 Bool Nat` from `Pair2 Nat Bool`.
    let order_err = compile_program(
        &FRONTEND,
        &[
            (
                Path::new("Main.idr"),
                r#"module Main

import ModA as A

badOrder : A.Partial Bool Nat
badOrder = MkPair2 5 True

main : IO ()
main = pure ()
"#,
            ),
            (Path::new("ModA.idr"), mod_a),
        ],
    )
    .expect_err("swapped residual argument order must fail");
    assert!(
        order_err.contains("type mismatch"),
        "unexpected error: {order_err}"
    );

    // 5. Same-named user `id` with non-alias function body must not reduce as `Prelude.id`.
    let fn_id_err = compile_program(
        &FRONTEND,
        &[(
            Path::new("Main.idr"),
            r#"module Main

id : Type -> Type
id Bool = Nat
id x = x

bad : id Bool
bad = True

main : IO ()
main = printLn bad
"#,
        )],
    )
    .expect_err("user multi-clause id must not reduce as Prelude.id");
    assert!(
        fn_id_err.contains("type mismatch"),
        "unexpected error: {fn_id_err}"
    );
}

#[test]
fn root_adr0457_i2_i4_bounded_erased_type_list() {
    // 1. Empty and 2-element closed qty-0 `List Type` constants compile, run, and emit no list value.
    let ok_src = r#"module Main

import Data.List.Quantifiers

0 Empty : List Type
Empty = []

0 Types : List Type
Types = [Bool, List Nat]

emptyList : HList Empty
emptyList = []

items : HList Types
items = [True, [1, 2]]

count : HList Types -> Nat
count (flag :: values :: []) = if flag then length values else 0

main : IO ()
main = printLn (count items)
"#;
    let mods = compile_program(
        &FRONTEND,
        &[
            (Path::new("Main.idr"), ok_src),
            (Path::new("Data/List/Quantifiers.idr"), QUANTIFIERS),
        ],
    )
    .expect("compile");
    assert_e2e_wasm_and_native(&mods, "2\n");

    // Verify no runtime list constructor value was generated for qty-0 `Empty` or `Types`.
    for m in &mods {
        for f in &m.funcs {
            if f.name.ends_with(".Types") || f.name.ends_with(".Empty") {
                let ir = format!("{:?}", f.body);
                assert!(
                    !ir.contains("\"Cons\"") && !ir.contains("\"Nil\""),
                    "qty-0 type list constant `{}` emitted runtime list value: {ir}",
                    f.name
                );
            }
        }
    }

    // 2. Non-zero `Types : List Type` must NOT expand.
    let nonzero_err = compile_program(
        &FRONTEND,
        &[
            (Path::new("Data/List/Quantifiers.idr"), QUANTIFIERS),
            (
                Path::new("Main.idr"),
                r#"module Main

import Data.List.Quantifiers

Types : List Type
Types = [Bool, List Nat]

items : HList Types
items = [True, [1, 2]]

main : IO ()
main = pure ()
"#,
            ),
        ],
    )
    .expect_err("non-zero List Type constant must not expand");
    assert!(
        nonzero_err.contains("type mismatch"),
        "unexpected error: {nonzero_err}"
    );

    // 3. Undetermined hole in qty-0 `List Type` must NOT expand.
    let hole_err = compile_program(
        &FRONTEND,
        &[
            (Path::new("Data/List/Quantifiers.idr"), QUANTIFIERS),
            (
                Path::new("Main.idr"),
                r#"module Main

import Data.List.Quantifiers

0 HoleTypes : List Type
HoleTypes = [Bool, _]

items : HList HoleTypes
items = [True, [1, 2]]

main : IO ()
main = pure ()
"#,
            ),
        ],
    )
    .expect_err("hole in List Type constant must not expand");
    assert!(
        hole_err.contains("type mismatch"),
        "unexpected error: {hole_err}"
    );

    // 4. Open constant with free variable must NOT expand.
    let open_err = compile_program(
        &FRONTEND,
        &[
            (Path::new("Data/List/Quantifiers.idr"), QUANTIFIERS),
            (
                Path::new("Main.idr"),
                r#"module Main

import Data.List.Quantifiers

0 OpenTypes : List Type
OpenTypes = [Bool, x]

items : HList OpenTypes
items = [True, [1, 2]]

main : IO ()
main = pure ()
"#,
            ),
        ],
    )
    .expect_err("open List Type constant must not expand");
    assert!(
        open_err.contains("type mismatch"),
        "unexpected error: {open_err}"
    );

    // 5. Non-type element must NOT expand.
    let nontype_err = compile_program(
        &FRONTEND,
        &[
            (Path::new("Data/List/Quantifiers.idr"), QUANTIFIERS),
            (
                Path::new("Main.idr"),
                r#"module Main

import Data.List.Quantifiers

0 BadTypes : List Type
BadTypes = [1]

items : HList BadTypes
items = [True]

main : IO ()
main = pure ()
"#,
            ),
        ],
    )
    .expect_err("non-type element in List Type constant must not expand");
    assert!(
        nontype_err.contains("no implementation of `Num` for `Type`")
            || nontype_err.contains("type mismatch"),
        "unexpected error: {nontype_err}"
    );

    // 6. Cyclic aliases stop in finite time and diagnose mismatch.
    let cycle_err = compile_program(
        &FRONTEND,
        &[(
            Path::new("Main.idr"),
            r#"module Main

A : Type
A = B

B : Type
B = A

x : A
x = True

main : IO ()
main = pure ()
"#,
        )],
    )
    .expect_err("cyclic alias must stop and report mismatch");
    assert!(
        cycle_err.contains("type mismatch"),
        "unexpected error: {cycle_err}"
    );

    // 7. Budget-exhausting alias chain stops in finite time and diagnoses mismatch.
    let mut chain = String::from("module Main\n\n");
    for i in 0..80 {
        let next = if i == 79 {
            "Bool".to_owned()
        } else {
            format!("Chain{}", i + 1)
        };
        chain.push_str(&format!("Chain{i} : Type\nChain{i} = {next}\n\n"));
    }
    chain.push_str("x : Chain0\nx = True\n\nmain : IO ()\nmain = pure ()\n");
    let budget_err = compile_program(&FRONTEND, &[(Path::new("Main.idr"), &chain)])
        .expect_err("alias chain exceeding budget must stop and report mismatch");
    assert!(
        budget_err.contains("type mismatch"),
        "unexpected error: {budget_err}"
    );
}

#[test]
fn root_adr0457_a1_heterogeneous_list_reference() {
    // 1. Reduced official `HList Types` control + standard homogeneous list.
    let ok_src = r#"module Main

import Data.List.Quantifiers

0 Types : List Type
Types = [Bool, List Nat]

hitems : HList Types
hitems = [True, [1, 2]]

homog : List Nat
homog = [10, 20, 30]

describe : HList Types -> Nat
describe (flag :: values :: []) = if flag then length values else 0

main : IO ()
main = do
  printLn (describe hitems)
  printLn (length homog)
"#;
    let mods = compile_program(
        &FRONTEND,
        &[
            (Path::new("Main.idr"), ok_src),
            (Path::new("Data/List/Quantifiers.idr"), QUANTIFIERS),
        ],
    )
    .expect("compile");
    assert_e2e_wasm_and_native(&mods, "2\n3\n");

    // 2. Wrong tail element type is rejected at the offending element position.
    let bad_tail_src = r#"module Main

import Data.List.Quantifiers

0 Types : List Type
Types = [Bool, List Nat]

hitems : HList Types
hitems = [True, "wrong"]

main : IO ()
main = pure ()
"#;
    let err = compile_program(
        &FRONTEND,
        &[
            (Path::new("Main.idr"), bad_tail_src),
            (Path::new("Data/List/Quantifiers.idr"), QUANTIFIERS),
        ],
    )
    .expect_err("wrong tail element type must fail");
    assert!(
        err.contains("9:17:")
            && (err.contains("no implementation of `FromString` for `List Nat`")
                || err.contains("type mismatch")),
        "unexpected diagnostic: {err}"
    );

    // 2b. Non-overloaded wrong tail element type reports a type mismatch at `9:17`.
    let bad_bool_tail_src = r#"module Main

import Data.List.Quantifiers

0 Types : List Type
Types = [Bool, List Nat]

hitems : HList Types
hitems = [True, False]

main : IO ()
main = pure ()
"#;
    let bool_tail_err = compile_program(
        &FRONTEND,
        &[
            (Path::new("Main.idr"), bad_bool_tail_src),
            (Path::new("Data/List/Quantifiers.idr"), QUANTIFIERS),
        ],
    )
    .expect_err("wrong Bool tail element type must fail");
    assert!(
        bool_tail_err.contains("9:17:") && bool_tail_err.contains("type mismatch"),
        "unexpected diagnostic: {bool_tail_err}"
    );

    // 3. Wrong inner element type inside tail `List Nat` is rejected at that element.
    let bad_inner_src = r#"module Main

import Data.List.Quantifiers

0 Types : List Type
Types = [Bool, List Nat]

hitems : HList Types
hitems = [True, [1, "bad"]]

main : IO ()
main = pure ()
"#;
    let inner_err = compile_program(
        &FRONTEND,
        &[
            (Path::new("Main.idr"), bad_inner_src),
            (Path::new("Data/List/Quantifiers.idr"), QUANTIFIERS),
        ],
    )
    .expect_err("wrong inner list element type must fail");
    assert!(
        inner_err.contains("9:21:")
            && (inner_err.contains("no implementation of `FromString` for `Nat`")
                || inner_err.contains("type mismatch")),
        "unexpected diagnostic: {inner_err}"
    );
}

/// Requires an approved Linux guest running the fixed 112-file `idris2-array` `Main.idr`
/// (commit `81a943b09186a06b5c0fad984fa94465e5da8686`) with pinned stdlib hashes and `-n 1000`
/// to compare exit status and all 8 groups / 125 properties against the reference compiler.
#[test]
#[ignore = "requires approved Linux guest with fixed 112-file idris2-array Main.idr and pinned stdlib"]
fn root_adr0457_a2_fixed_array_main() {}
