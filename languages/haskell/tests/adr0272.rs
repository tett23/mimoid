//! Root ADR 0272: a name has one definition in its scope, and the equations of a function are
//! together. GHC 9.10.3 rejects each rejected program and prints each output.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::{BASE_LIBRARY, compile_program};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

const DUPLICATE: &str = "is defined twice";
const PATTERNS: &str = "the patterns bind";
const ARITY: &str = "have different numbers of arguments";
const SIGNATURES: &str = "has two type signatures";

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&[SourceText::utf8("Main.hs", source)])
}

fn assert_output(source: &str, expected: &str) {
    let mods = compile(source).unwrap_or_else(|e| panic!("{e} for\n{source}"));
    assert_e2e_wasm_and_native(&mods, expected);
}

fn assert_rejected(cases: &[(&str, &str)]) {
    for (decls, expected) in cases {
        let source = format!("{{-# LANGUAGE PatternSynonyms #-}}\nmain = return ()\n{decls}\n");
        let err = compile(&source).err().unwrap_or_default();
        assert!(
            err.contains(expected),
            "expected {expected:?}, got {err:?} for\n{decls}"
        );
    }
}

#[test]
fn adr0272_i1_names_are_defined_once() {
    assert_rejected(&[
        // The values of a module.
        ("f = 1\nf = 2", "4:1: 'f' is defined twice"),
        ("f = 1\ng = 2\nf = 3", "5:1: 'f' is defined twice"),
        ("f = 1\nf x = 2", DUPLICATE),
        ("(a, b) = (1, 2)\na = 3", DUPLICATE),
        ("class A a where { m :: a -> Int }\nm = 1", DUPLICATE),
        ("data R = R { f :: Int }\nf = 1", DUPLICATE),
        (
            "class A a where { m :: a }\nclass B a where { m :: a }",
            DUPLICATE,
        ),
        (
            "data A = A { f :: Int }\ndata B = B { f :: Int }",
            DUPLICATE,
        ),
        ("data P = P { f :: Int, f :: Int }", DUPLICATE),
        ("pattern P {f, f} = (f, f)", DUPLICATE),
        ("pattern P {fld} = Just fld\nfld = 1", DUPLICATE),
        // Constructors.
        ("data A = X | Y\ndata B = X | Z", "'X' is defined twice"),
        ("pattern P = 1\npattern P = 2", "'P' is defined twice"),
        ("data A = X | Y\npattern X = Y", "'X' is defined twice"),
        // Types.
        ("data A = X\ntype A = Int", "4:6: type 'A' is defined twice"),
        ("data A = X\nclass A a", "type 'A' is defined twice"),
        ("newtype A = X Int\ndata A = Y", "type 'A' is defined twice"),
        ("type A = Int\ntype A = Bool", "type 'A' is defined twice"),
        // Type parameters.
        ("data A a a = X", "'a' is defined twice"),
        ("newtype N a a = N a", "'a' is defined twice"),
        ("type T a a = a", "'a' is defined twice"),
        ("class C a a where { m :: a }", "'a' is defined twice"),
        // `let` and `where`.
        ("x = let { a = 1; a = 2 } in a", "'a' is defined twice"),
        (
            "x = let { (a, b) = (1, 2); a = 3 } in a",
            "'a' is defined twice",
        ),
        (
            "x = a where { a = 1; b = 2; a = 3 }",
            "'a' is defined twice",
        ),
        ("x = do { let { a = 1; a = 2 }; return a }", DUPLICATE),
        // One set of patterns.
        ("f x x = x", "the patterns bind 'x' twice"),
        ("f = \\x x -> x", PATTERNS),
        ("f y = case y of { (x, x) -> x }", PATTERNS),
        ("f y = do { (x, x) <- y; return x }", PATTERNS),
        ("f y = [x | (x, x) <- y]", PATTERNS),
        ("(a, a) = (1, 2)", PATTERNS),
        ("f y = let { (a, a) = y } in a", PATTERNS),
        ("pattern P x x = (x, x)", PATTERNS),
        ("pattern P x <- (x, x)", PATTERNS),
        ("pattern P x = (x, x)", PATTERNS),
        ("pattern P {x} <- (x, x)", PATTERNS),
        ("pattern P x <- (x, x) where P x = (x, x)", PATTERNS),
        ("f x@(x : _) = x", ""),
        // Type signatures.
        (
            "f :: Int\nf :: Int\nf = 1",
            "4:1: 'f' has two type signatures",
        ),
        ("f, f :: Int\nf = 1", SIGNATURES),
        ("x = let { a :: Int; a :: Int; a = 1 } in a", SIGNATURES),
        (
            "pattern P :: Int\npattern P :: Int\npattern P = 1",
            SIGNATURES,
        ),
    ]);
    assert!(compile("f x@(x : _) = x\nmain = return ()\n").is_err());
}

#[test]
fn adr0272_i2_equations_are_contiguous() {
    assert_rejected(&[
        ("f 0 = 1\ng n = n\nf n = 2", "5:1: 'f' is defined twice"),
        ("f 0 = 1\nf :: Int -> Int\nf n = n", DUPLICATE),
        ("f 0 = 1\ninfixl 5 `f`\nf n = n", DUPLICATE),
        ("f 0 = 1\ndata A = A\nf n = n", DUPLICATE),
        (
            "data C = X | Y\ninstance Enum C where { toEnum 0 = X; fromEnum _ = 0; toEnum _ = Y }",
            "'toEnum' is defined twice",
        ),
        (
            "data C = X | Y\ninstance Show C where { show X = \"x\"; showsPrec _ _ = id; show Y = \"y\" }",
            "'show' is defined twice",
        ),
        (
            "class C a where { m :: a -> Int -> Int; k :: a -> Int; m _ 0 = 1; k _ = 5; m _ _ = 2 }",
            "'m' is defined twice",
        ),
        ("x = let { f 0 = 1; g = 2; f _ = 3 } in f 1", DUPLICATE),
        ("x = f 1 where { f 0 = 1; g = 2; f _ = 3 }", DUPLICATE),
        (
            "f 0 = \\y -> y\nf x y = x + y",
            "4:1: the equations of 'f' have different numbers of arguments",
        ),
        (
            "class C a where { m :: a -> Int -> Int }\ninstance C Bool where { m True = \\y -> y; m False y = 2 }",
            ARITY,
        ),
        ("f x = 1\nf = 2", ARITY),
    ]);
    // A pragma that is not read does not end a definition.
    assert_output(
        "f :: Int -> Int\nf 0 = 1\n{-# INLINE f #-}\nf n = n * 2\nmain = print (f 0, f 4)\n",
        "(1,8)\n",
    );
}

#[test]
fn adr0272_i3_valid_programs_still_compile() {
    assert_output(
        r#"{-# LANGUAGE ScopedTypeVariables #-}
data T = A { f :: Int, g :: Int } | B { f :: Int }
data U = U Int
h 0 y = y
x `h` y = x * y
k x = let { x = 5 } in x + 1
w _ _ = 7
pick :: forall a. (a, a) -> (a, a)
pick p = let { (x :: a, _) = p; (_, y :: a) = p } in (y, x)
main = do
  print (h 0 3, h 2 4)
  print (k 1)
  print (f (A 1 2) + f (B 3))
  print (w 1 2)
  case U 4 of U n -> print n
  print (pick (1, 2))
"#,
        "(3,8)\n6\n4\n7\n4\n(2,1)\n",
    );
}

#[test]
fn adr0272_i3_the_base_library_has_no_duplicates() {
    let imports: String = BASE_LIBRARY
        .iter()
        .map(|(m, _)| format!("import {m} ()\n"))
        .collect();
    compile(&format!(
        "{imports}import Prelude\nmain :: IO ()\nmain = return ()\n"
    ))
    .expect("the base library");
}

#[test]
fn adr0272_i5_instances_choose_replace() {
    assert_output(
        r#"
data B a = B String a
instance Functor B where
  fmap f (B s a) = B (s ++ "fmap") (f a)
  x <$ B s _ = B (s ++ "own") x
main = case 'x' <$ B "" (1 :: Int) of B s c -> putStrLn (s ++ [c])
"#,
        "ownx\n",
    );
}

#[test]
fn adr0272_i1_types_may_share_fields_with_the_extension() {
    let with = |decls: &str| {
        format!(
            "{{-# LANGUAGE DuplicateRecordFields #-}}\nmain :: IO ()\nmain = print 1\n{decls}\n"
        )
    };
    assert_output(
        &with("data A = A { x :: Int }\ndata B = B { x :: Int }"),
        "1\n",
    );
    for decls in [
        "data A = A { x :: Int }\nx = 1",
        "x = 1\ndata A = A { x :: Int }",
        "data A = A { x :: Int, x :: Int }",
        "data A = A { x :: Int }\nclass C a where { x :: a }",
    ] {
        let err = compile(&with(decls)).err().unwrap_or_default();
        assert!(err.contains(DUPLICATE), "got {err:?} for\n{decls}");
    }
}
