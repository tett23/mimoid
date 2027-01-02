//! ADR 0336: Pass Idris 2 implicit arguments at run time (`I1`-`I7`, `A1`-`A3`).
//!
//! Expected outputs are verified against Idris 2 0.8.0.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile")
}

fn compile_err(src: &str) -> String {
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect_err("expected compile error")
}

#[test]
fn adr0336_i1_i4_i5_a1_runtime_implicits_native_and_wasm() {
    let src = r#"module Main

data MyVect : Nat -> Type -> Type where
  Nil : MyVect Z a
  (::) : a -> MyVect n a -> MyVect (S n) a

size : {n : Nat} -> MyVect n a -> Nat
size _ = n

rep : {n : Nat} -> MyVect n Int -> Int
rep {n = 0} [] = 0
rep {n = S k} (x :: xs) = x + cast k + rep xs

mutual
  evenLen : {n : Nat} -> MyVect n Int -> Nat
  evenLen [] = n
  evenLen {n = S k} (_ :: xs) = oddLen xs

  oddLen : {n : Nat} -> MyVect n Int -> Nat
  oddLen [] = 0
  oddLen {n = S k} (_ :: xs) = evenLen xs

f : {default 5 n : Integer} -> Integer -> Integer
f x = n * 10 + x

d : {default 0 a : Integer} -> {default (a + 1) b : Integer} -> Integer
d = b

data Box : Nat -> Type where
  MkB : {n : Nat} -> Box n

val : Box m -> Nat
val (MkB {n}) = n

interface Sz c where
  sz : {n : Nat} -> c n -> Nat

Sz Box where
  sz {n} _ = n

hd : {xs : List Int} -> (0 q : xs = xs) -> Int
hd {xs = []} _ = 0
hd {xs = (y :: ys)} _ = y + hd {xs = ys} Refl

keep : (xs : List Int) -> (0 q : xs = xs) -> Int
keep (_ :: _) q = hd q
keep [] _ = 0

applySize : ({n : Nat} -> MyVect n Int -> Nat) -> MyVect 2 Int -> Nat
applySize g v = g v

main : IO ()
main = do
  printLn (size (the (MyVect Z Int) []))
  printLn (size (1 :: Nil))
  printLn (size (1 :: 2 :: 3 :: Nil))
  printLn (rep (10 :: 20 :: 30 :: Nil))
  printLn (evenLen (10 :: 20 :: Nil))
  printLn (f 1)
  printLn (f {n = 7} 1)
  printLn (d {a = 3})
  printLn (val (MkB {n = 4}))
  printLn (sz (the (Box 6) MkB))
  printLn (keep [1, 2, 3] Refl)
  printLn (applySize size (10 :: 20 :: Nil))
"#;
    assert_e2e_wasm_and_native(&compile(src), "0\n1\n3\n63\n0\n51\n71\n4\n4\n6\n6\n2\n");
}

#[test]
fn adr0336_i2_i3_undetermined_erased_and_record_implicits() {
    // Reading an undetermined implicit is a compile error with position (I2).
    let read_undetermined = r#"module Main

data Tag : Nat -> Type where
  MkTag : Tag n

f : {n : Nat} -> Tag n -> Nat
f _ = n

main : IO ()
main = printLn (f MkTag)
"#;
    let err = compile_err(read_undetermined);
    assert!(
        err.contains("cannot determine the value of `n`") && err.contains("10:17:"),
        "{err}"
    );

    // An unread implicit passes even when undetermined at the call site (I3).
    let unread = r#"module Main

data Tag : Nat -> Type where
  MkTag : Tag n

g : {n : Nat} -> Tag n -> Int -> Int
g _ x = x

main : IO ()
main = printLn (g MkTag 42)
"#;
    assert_e2e_wasm_and_native(&compile(unread), "42\n");

    // Multiplicity-0 only source for a read implicit fails with position (I2).
    let zero_only = r#"module Main

data Tag : Nat -> Type where
  MkTag : Tag n

take : {n : Nat} -> Tag n -> Nat
take _ = n

fromZero : (0 k : Nat) -> Tag k -> Nat
fromZero k t = take t
"#;
    let err_zero = compile_err(zero_only);
    assert!(
        err_zero.contains("cannot determine the value of") && err_zero.contains("10:16:"),
        "{err_zero}"
    );

    // Undetermined `_` in an erased (0) argument position succeeds (I3).
    let erased_hole = r#"module Main

data EqNat : Nat -> Nat -> Type where
  Same : EqNat n n

useErased : (0 prf : EqNat n n) -> Int -> Int
useErased _ x = x

main : IO ()
main = printLn (useErased _ 99)
"#;
    assert_e2e_wasm_and_native(&compile(erased_hole), "99\n");

    // Record implicit field resolved from another field's type (Stage 3).
    let rec_resolved = r#"module Main

data Box : Nat -> Type where
  MkBox : Box n

record R where
  constructor MkR
  {n : Nat}
  box : Box n
  x : Int

main : IO ()
main = do
  let r : R = MkR (the (Box 7) MkBox) 10
  printLn (r.n + cast r.x)
"#;
    assert_e2e_wasm_and_native(&compile(rec_resolved), "17\n");

    // Omitted record implicit field that cannot be determined fails (I2, Stage 3).
    let rec_undetermined = r#"module Main

record P where
  constructor MkP
  {meta : Int}
  x : Int
  y : Int

main : IO ()
main = do
  let p = MkP { y = 10, x = 32 }
  printLn p.x
"#;
    let err_rec = compile_err(rec_undetermined);
    assert!(
        err_rec.contains("cannot determine the value of `meta`"),
        "{err_rec}"
    );
}

#[test]
fn adr0336_i2_i6_a1_auto_implicits_constraints_and_depth_limit() {
    // 1 candidate in scope (Stage 5, I6/A1).
    let one_candidate = r#"module Main

data NonEmptyFlag : Nat -> Type where
  IsPos : NonEmptyFlag (S k)

pick : {auto k : Integer} -> Integer
pick = k

useFlag : NonEmptyFlag n => Int -> Int
useFlag x = x + 1

main : IO ()
main = do
  printLn (let ans : Integer = 42 in pick)
  printLn (useFlag @{IsPos {k = 2}} 10)
"#;
    assert_e2e_wasm_and_native(&compile(one_candidate), "42\n11\n");

    // 0 candidates in scope -> error (I2).
    let zero_candidates = r#"module Main

pick : {auto k : Integer} -> Integer
pick = k

main : IO ()
main = printLn pick
"#;
    let err0 = compile_err(zero_candidates);
    assert!(err0.contains("cannot determine the value of `k`"), "{err0}");

    // 2 candidates in scope -> error (I6).
    let two_candidates = r#"module Main

pick : {auto k : Integer} -> Integer
pick = k

main : IO ()
main = do
  let a : Integer = 1
  let b : Integer = 2
  printLn pick
"#;
    let err2 = compile_err(two_candidates);
    assert!(err2.contains("cannot determine the value of `k`"), "{err2}");

    // Proof search stops cleanly beyond depth 50 when `p` is read (Stage 5).
    let depth_limit = r#"module Main

data Peano : Nat -> Type where
  PZ : Peano Z
  PS : Peano n -> Peano (S n)

needDepth : {auto p : Peano 60} -> Int
needDepth {p = PZ} = 0
needDepth {p = PS _} = 1

main : IO ()
main = printLn needDepth
"#;
    let err_depth = compile_err(depth_limit);
    assert!(
        err_depth.contains("cannot determine the value of"),
        "{err_depth}"
    );
}

#[test]
fn adr0336_i7_shadowed_solved_value_uses_outer_binding_or_rejects() {
    let outer_shadow = r#"module Main

data Wrap : Int -> Type where
  MkW : Wrap k

readK : {k : Int} -> Wrap k -> Int
readK _ = k

outer : Int -> Int
outer k =
  let w : Wrap k = MkW
      res : Int = let k : Int = 99 in readK w
  in res

main : IO ()
main = printLn (outer 10)
"#;
    match compile_program(&FRONTEND, &[(Path::new("Main.idr"), outer_shadow)]) {
        Ok(mods) => assert_e2e_wasm_and_native(&mods, "10\n"),
        Err(err) => assert!(
            err.contains("cannot determine the value of") && err.contains(':'),
            "{err}"
        ),
    }
}

#[test]
fn adr0336_a2_a3_external_target_patterns_and_roster_reduced() {
    // Pattern from idris2-elab-util :: Language/Reflection/Refined/Util.idr:27:35 ({f : a -> Bool}).
    let refined_util_pattern = r#"module Main

data MySo : Bool -> Type where
  MyOh : MySo True

maybeSo : (b : Bool) -> Maybe (MySo b)
maybeSo True = Just MyOh
maybeSo False = Nothing

refineSo : {f : a -> Bool} -> (make : (v : a) -> (0 prf : MySo (f v)) -> b) -> (val : a) -> Maybe b
refineSo make val = case maybeSo (f val) of
  Just oh => Just (make val oh)
  Nothing => Nothing

mkEven : (v : Int) -> (0 prf : MySo (v == 2)) -> Int
mkEven v _ = v + 10

main : IO ()
main = do
  printLn (the (Maybe Int) (refineSo {f = \x => x == 2} mkEven (the Int 2)))
  printLn (the (Maybe Int) (refineSo {f = \x => x == 2} mkEven (the Int 3)))
"#;
    assert_e2e_wasm_and_native(&compile(refined_util_pattern), "Just 12\nNothing\n");

    // Pattern from idris2-tls :: Utils/ConstantTable.idr:15:12 (length _ = n).
    let const_table_pattern = r#"module Main

data ConstTbl : Nat -> Type -> Type where
  MkTbl : ConstTbl (S n) e

tblLen : {n : Nat} -> ConstTbl n e -> Nat
tblLen _ = n

main : IO ()
main = printLn (tblLen (the (ConstTbl 3 Int) MkTbl))
"#;
    assert_e2e_wasm_and_native(&compile(const_table_pattern), "3\n");

    // A2/A3: roster must stay reduced from 34 (<= 26 after Stages 1-5).
    let roster = include_str!("unsupported-std-files.txt");
    let count = roster.lines().filter(|l| !l.trim().is_empty()).count();
    assert!(count <= 26, "expected roster <= 26 files, got {count}");
}
