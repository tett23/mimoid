//! ADR 0307: the expressions, patterns and operators without a lowering are errors, the names of
//! the standard library without an implementation stop the program where it runs them, and the
//! forms of section 3 give the values of Idris 2 0.8.0.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_stops_after, assert_e2e_wasm_and_native};
use std::path::Path;

fn compile(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile")
}

/// `decls` and a `main` whose `do` has the lines `body`.
fn program(decls: &str, body: &[&str]) -> String {
    format!(
        "module Main\n\n{decls}\nmain : IO ()\nmain = do\n  {}\n",
        body.join("\n  ")
    )
}

fn assert_prints(decls: &str, body: &[&str], expected: &str) {
    assert_e2e_wasm_and_native(&compile(&program(decls, body)), expected);
}

fn error_of(files: &[(&Path, &str)]) -> String {
    match compile_program(&FRONTEND, files) {
        Ok(_) => panic!("compiled: {}", files[0].1),
        Err(e) => e,
    }
}

#[test]
fn adr0307_i1_an_unused_function_is_checked() {
    let src = program(
        "unused : Int -> List Int\nunused n = ?later\n",
        &["printLn 1"],
    );
    assert_eq!(
        error_of(&[(Path::new("Main.idr"), &src)]),
        "Main.idr:4:12: unsupported expression `Atom`"
    );
}

#[test]
fn adr0307_i1_the_standard_namespaces_are_checked() {
    let main = program("import Data.Lib\n", &["printLn one"]);
    let lib = "module Data.Lib\n\nexport\none : Int\none = 1\n\nunused : Int -> List Int\nunused n = ?later\n";
    assert_eq!(
        error_of(&[
            (Path::new("Main.idr"), &main),
            (Path::new("Data/Lib.idr"), lib)
        ]),
        "Data/Lib.idr:8:12: unsupported expression `Atom`"
    );
}

#[test]
fn adr0307_i1_the_other_forms_are_errors() {
    let src = program("f : (Int, Int) -> Int\nf p = ?hole\n", &["printLn 1"]);
    let e = error_of(&[(Path::new("Main.idr"), &src)]);
    assert_eq!(e, "Main.idr:4:7: unsupported expression `Atom`");
}

#[test]
fn adr0307_i3_a_name_without_an_implementation_stops_where_it_runs() {
    assert_e2e_stops_after(
        &compile(&program(
            "",
            &["putStrLn \"start\"", "printLn (the Int (sum [1, 2, 3]))"],
        )),
        "start\nMain: 7:21: unresolved name `sum`\n",
    );
}

#[test]
fn adr0307_i3_an_operator_without_an_implementation_stops_where_it_runs() {
    let decls = "f : Maybe Int -> Maybe Int\nf m = m <|> Just 2\n";
    assert_prints(decls, &["printLn 1"], "1\n");
    assert_e2e_stops_after(
        &compile(&program(decls, &["printLn (f Nothing)"])),
        "Main: 4:9: unresolved name `<|>`\n",
    );
}

#[test]
fn adr0307_i3_a_name_that_is_only_passed_does_not_stop() {
    let decls =
        "pick : Bool -> (List Int -> Int) -> Int\npick True f = f [1, 2]\npick False f = 7\n";
    assert_prints(decls, &["printLn (pick False sum)"], "7\n");
    assert_e2e_stops_after(
        &compile(&program(decls, &["printLn (pick True sum)"])),
        "Main: 9:22: unresolved name `sum`\n",
    );
}

#[test]
fn adr0307_i4_a_float_literal_matches_only_its_value() {
    assert_prints(
        "f : Double -> Int\nf 1.5 = 1\nf 2 = 2\nf (-2.5) = 3\nf (-4) = 4\nf _ = 0\n",
        &[
            "printLn (f 9.5)",
            "printLn (f 1.5)",
            "printLn (f 2.0)",
            "printLn (f (-2.5))",
            "printLn (f (-4.0))",
            "printLn (f 2.5)",
        ],
        "0\n1\n2\n3\n4\n0\n",
    );
}

#[test]
fn adr0307_i4_the_remainder_is_not_negative() {
    assert_prints(
        "",
        &[
            "printLn (the Int (-7) `div` 2)",
            "printLn (the Int 7 `div` (-2))",
            "printLn (the Int (-7) `mod` 2)",
            "printLn (the Int 7 `mod` (-2))",
        ],
        "-4\n-3\n1\n1\n",
    );
}

#[test]
fn adr0307_i4_the_names_that_return_an_argument_take_any_number() {
    assert_prints(
        "add : Int -> Int -> Int\nadd x y = x + y\n\n\
         ap : (Int -> Int) -> Int -> Int\nap f x = f x\n\n\
         join2 : Maybe (Maybe Int) -> Maybe Int\njoin2 x = x >>= id\n",
        &[
            "printLn (id add 1 2)",
            "printLn (map (const 1) [the Int 5, 6])",
            "printLn (const add 0 3 4)",
            "printLn (ap id 3)",
            "printLn (join2 (Just (Just 8)))",
        ],
        "3\n[1, 1]\n7\n3\nJust 8\n",
    );
}

#[test]
fn adr0307_i4_a_snoc_list_is_its_constructors() {
    assert_prints(
        "data Snoc a = Lin | (:<) (Snoc a) a\n\n\
         total2 : Snoc Int -> Int\ntotal2 [<] = 0\ntotal2 [< x, y] = x * 10 + y\ntotal2 (xs :< x) = x\n",
        &[
            "printLn (total2 [<])",
            "printLn (total2 [< 1, 2])",
            "printLn (total2 [< 1, 2, 3])",
            "printLn (total2 (Lin :< 4 :< 5))",
        ],
        "0\n12\n3\n45\n",
    );
}

#[test]
fn adr0307_i4_infix_names_and_sections_call_the_function() {
    assert_prints(
        "infixl 6 |+|\n\n(|+|) : Int -> Int -> Int\nx |+| y = x * 10 + y\n\n\
         ap : (Int -> Int) -> Int -> Int\nap f x = f x\n\n\
         two : (Int -> Int -> Int) -> Int\ntwo f = f 7 2\n",
        &[
            "printLn (the Int 1 |+| 2)",
            "printLn (ap (3 -) 1)",
            "printLn (two (-))",
            "printLn (two (|+|))",
        ],
        "12\n2\n5\n72\n",
    );
}

#[test]
fn adr0307_i5_units_and_wildcards_are_unchanged() {
    assert_prints(
        "f : () -> Int -> Int\nf () _ = 3\n\nnothing : IO ()\nnothing = pure ()\n",
        &["nothing", "printLn (f () 1)"],
        "3\n",
    );
}

/// The names without a value at run time. Idris 2 passes the implicit arguments of another quantity
/// than 0; here they have no value yet, and `()` would be a wrong one.
#[test]
fn adr0307_i1_a_name_without_a_value_is_an_error() {
    let vect =
        "data V : Nat -> Type where\n  N : V Z\n  C : {n : Nat} -> Integer -> V n -> V (S n)\n";
    for (decls, body, error) in [
        (
            "f : {s : String} -> IO ()\nf = putStrLn s\n",
            "f {s = \"a\"}",
            "4:14: cannot determine the value of `s`",
        ),
        (
            "f : {n : Nat} -> Nat\nf = n + 1\n",
            "printLn (f {n = 4})",
            "4:5: cannot determine the value of `n`",
        ),
        (
            "f : {default 5 n : Nat} -> Nat -> Nat\nf m = n + m\n",
            "printLn (f 1)",
            "4:7: cannot determine the value of `n`",
        ),
        (
            "f : {auto p : Integer} -> Integer -> Integer\nf m = p + m\n",
            "printLn (f {p = 3} 1)",
            "4:7: cannot determine the value of `p`",
        ),
        (
            "f : {n : Nat} -> Nat\nf {n = Z} = 100\nf {n = S k} = 200\n",
            "printLn (f {n = 4})",
            "4:8: cannot determine the value of `n`",
        ),
        (
            "partial\nf : {n : Nat} -> Nat\nf {n = Z} = 100\n",
            "printLn (f {n = 4})",
            "5:8: cannot determine the value of `n`",
        ),
        (
            "f : (0 n : Nat) -> Nat\nf n = n\n",
            "printLn (f 4)",
            "4:7: cannot determine the value of `n`",
        ),
        (
            "f : Nat -> Nat\nf k = let 0 m = k + 1 in m\n",
            "printLn (f 4)",
            "4:26: cannot determine the value of `m`",
        ),
        (
            "data B : Type where\n  MkB : (0 n : Nat) -> Nat -> B\n\nf : B -> Nat\nf (MkB n _) = n\n",
            "printLn (f (MkB 4 5))",
            "7:15: cannot determine the value of `n`",
        ),
        (
            &format!("{vect}\nf : V k -> Nat\nf N = 0\nf (C {{n}} _ _) = n\n"),
            "printLn (f (C 1 N))",
            "9:17: cannot determine the value of `n`",
        ),
        (
            &format!("{vect}\nf : V k -> Nat\nf _ = k\n"),
            "printLn (f N)",
            "8:7: cannot determine the value of `k`",
        ),
        (
            "size : Nat\nsize = 9\n\nf : List size -> Nat\nf _ = size\n",
            "printLn (f [])",
            "7:7: cannot determine the value of `size`",
        ),
        (
            "interface I (f : Nat -> Type) where\n  sz : {n : Nat} -> f n -> Nat\n\ndata P : Nat -> Type where\n  MkP : P n\n\nI P where\n  sz {n} _ = n\n",
            "printLn (sz {n = 3} MkP)",
            "10:14: cannot determine the value of `n`",
        ),
        (
            "record R where\n  constructor MkR\n  {auto k : Integer}\n  x : Integer\n\nf : (k : Integer) -> R\nf k = MkR 5\n",
            "printLn (f 3).k",
            "9:7: cannot determine the value of `k`",
        ),
        (
            "f : Nat -> Nat\nf x = g {n = x}\n  where\n    g : {n : Nat} -> Nat\n    g = n\n",
            "printLn (f 3)",
            "7:9: cannot determine the value of `n`",
        ),
    ] {
        let src = program(decls, &[body]);
        assert_eq!(
            error_of(&[(Path::new("Main.idr"), &src)]),
            format!("Main.idr:{error}"),
            "{src}"
        );
    }
}

#[test]
fn adr0307_i4_a_place_that_needs_no_value_takes_a_name_without_one() {
    assert_e2e_wasm_and_native(
        &compile(
            r#"module Main

data Sub : (a : Type) -> (p : a -> Type) -> Type where
  Ele : (x : a) -> (0 prf : p x) -> Sub a p

data Pos : Nat -> Type where
  IsPos : Pos (S n)

pred1 : (x : Nat) -> (0 prf : Pos x) -> Nat
pred1 (S k) _ = k

use : Sub Nat Pos -> Nat
use (Ele x prf) = pred1 x prf

keep : (0 n : Nat) -> Nat -> Nat
keep n k = go n k
  where
    go : (0 m : Nat) -> Nat -> Nat
    go m Z = 0
    go m (S j) = S (go m j)

again : (0 e : x = y) -> y = x
again e = irrelevantEq (rev e)
  where
    rev : forall p, q . (0 _ : p = q) -> q = p
    rev Refl = Refl

data Vt : Nat -> Type where
  Nl : Vt Z
  Cn : Nat -> Vt n -> Vt (S n)

hd : {n : Nat} -> Vt (S n) -> Nat
hd {n = Z} (Cn x Nl) = x
hd {n = S k} (Cn x (Cn y _)) = x + y

total1 : {n : Nat} -> Vt n -> Nat
total1 {n = Z} Nl = 0
total1 {n = S _} (Cn x r) = x + total1 r

0 sizeOf : {n : Nat} -> Vt n -> Nat
sizeOf _ = n

lt : (0 n : Nat) -> Nat
lt n = let 0 m = S n
           f : Nat -> Nat
           f k = keep m k
       in f $ 4

wth : (0 n : Nat) -> Nat -> Nat
wth n k with (k + 1)
  wth n k | Z = 0
  wth n k | S j = keep n j

main : IO ()
main = do
  printLn (use (Ele 5 IsPos))
  printLn (keep 9 3)
  case again (Refl {x = 3}) of
    Refl => putStrLn "refl"
  printLn (hd (Cn 1 Nl))
  printLn (hd (Cn 1 (Cn 2 Nl)))
  printLn (total1 (Cn 1 (Cn 2 Nl)))
  printLn (lt 1)
  printLn (wth 1 6)
  printLn $ keep 3 $ 2
"#,
        ),
        "4\n3\nrefl\n1\n3\n3\n4\n6\n2\n",
    );
    assert_e2e_wasm_and_native(
        &compile(
            r#"module Main
import Data.Vect

app : Vect n a -> Vect m a -> Vect (n + m) a
app [] ys = ys
app (x :: xs) ys = x :: app xs ys

parameters (0 k : Nat) (j : Nat)
  addj : Nat -> Nat
  addj x = x + j
  twice : Nat -> Nat
  twice x = addj (addj x)

interface Box (f : Type -> Type) where
  unbox : {0 a : Type} -> f a -> a
  tag : (0 a : Type) -> (x : f a) -> String

record Id a where
  constructor MkId
  val : a

Box Id where
  unbox (MkId x) = x
  tag a x = "id"

poly : {a : Type} -> List a -> Nat
poly {a} xs = go xs
  where
    go : List a -> Nat
    go [] = 0
    go (_ :: ys) = S (go ys)

same : {n : Nat} -> (n = 3) -> String
same prf = "three"

proof1 : {auto prf : x = y} -> (x = y)
proof1 = prf

data Ty = I | B
data Ex : Ty -> Type where
  Num : Nat -> Ex I
  Boo : Bool -> Ex B
  Iff : {t : Ty} -> Ex B -> Ex t -> Ex t -> Ex t

size : Ex t -> Nat
size (Num _) = 1
size (Boo _) = 1
size (Iff c a b) = size c + size a + size b

main : IO ()
main = do
  printLn (twice 0 3 4)
  printLn (the Integer (unbox (MkId 5)))
  putStrLn (tag Integer (MkId 5))
  printLn (poly [1, 2, 3])
  putStrLn (same {n = 3} Refl)
  case proof1 {x = 3} {y = 3} of
    Refl => putStrLn "ok"
  printLn (size (Iff (Boo True) (Num 1) (Num 2)))
  let 0 z = 5
  printLn (the Nat 7)
"#,
        ),
        "10\n5\nid\n3\nthree\nok\n3\n7\n",
    );
}

/// A name of the type that only has arguments there is not an implicit argument.
#[test]
fn adr0307_i4_a_function_in_a_type_is_the_function() {
    assert_prints(
        "size : List Integer -> Nat\nsize _ = 9\n\ndata V : Nat -> Type where\n  MkV : (n : Nat) -> V n\n\nf : (xs : List Integer) -> V (size xs) -> Nat\nf xs _ = size xs\n",
        &["printLn (f [1] (MkV 9))"],
        "9\n",
    );
}

#[test]
fn adr0307_i1_erased_local_function_parameters_stay_local() {
    assert_prints(
        "f : Int -> Int\nf x = let 0 ignore x = the Int x in x\n\ng : Int -> IO ()\ng x = do\n  let 0 ignore x = the Int x\n  printLn x\n",
        &["printLn (f 12)", "g 34"],
        "12\n34\n",
    );
}
