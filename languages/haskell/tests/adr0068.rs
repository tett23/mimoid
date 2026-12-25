//! ADR 0068: CPP in pragmas and in included files. The expected output is that of GHC 9.10.3
//! with `-O0`.

use std::path::Path;

use mimoid_hs::cpp::preprocess;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

const PRAGMAS: &str = include_str!("fixtures/adr0068/Pragmas.hs");

#[test]
fn adr0068_i1_directives_in_pragmas_and_comments_of_headers() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/adr0068/Pragmas.hs");
    let out = preprocess(PRAGMAS, Some(&path)).expect("CPP should succeed");
    assert!(out.contains("{-# INLINE [1] f #-}"), "{out}");
    assert!(
        !out.contains("quoted") && !out.contains("lines */"),
        "{out}"
    );
    let source = SourceText::utf8(path.to_str().expect("a UTF-8 path"), PRAGMAS);
    let mods = compile_program(&[source]).expect("the program should compile");
    assert_e2e_wasm_and_native(&mods, "(6,4)\n");
}

/// The included text can have line breaks that move the lines after it, but nothing else does.
#[test]
fn adr0068_i1_pragmas_keep_the_lines() {
    let src = "{-# LANGUAGE CPP #-}\n{-# RULES\n#if 0\n\"a\" f = g\n#else\n  #-}\n#endif\nx = 1\n";
    let out = preprocess(src, None).expect("CPP should succeed");
    assert_eq!(out.lines().count(), src.lines().count());
    assert_eq!(out.lines().nth(5), Some("  #-}"));
    assert_eq!(out.lines().nth(7), Some("x = 1"));
}

/// The directives of a comment do not count (`docs/adr/0068`), also next to pragmas.
#[test]
fn adr0068_i1_comments_that_look_like_pragmas() {
    for comment in [
        "{- {-# INLINE f #-}\n#if\n-}\n",
        "{-#### f\n#endif\n####-}\n",
        "{-# INLINE f {-\n#else\n-} #-}\n",
    ] {
        let src = format!("{{-# LANGUAGE CPP #-}}\n{comment}x = 1\n");
        assert_eq!(preprocess(&src, None).as_ref(), Ok(&src));
    }
}

const INSTANCES: &str = "\
module Main where
import Data.Kind (Type)
data T k a = T a
class C a where { c :: a -> String }
instance forall k a. (Show a) => C (T k a) where { c (T x) = show (same x) where { same :: a -> a; same y = y } }
instance {-# OVERLAPPING #-} forall (k :: Type). C (T k Bool) where { c _ = \"Bool\" }
instance forall a unused. C a => C [a] where { c = concatMap c }
main = putStrLn (c [T 1 :: T () Int, T 2]) >> putStrLn (c (T True :: T () Bool))
";

fn compile(src: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(&[SourceText::utf8("Main.hs", src)])
}

#[test]
fn adr0221_i1_instance_forall() {
    let mods = compile(INSTANCES).expect("the program should compile");
    assert_e2e_wasm_and_native(&mods, "12\nBool\n");
    for (forall, message) in [
        ("forall k.", "type variable 'a' is not in scope"),
        (
            "forall k a k.",
            "conflicting definitions for the type variable 'k'",
        ),
    ] {
        let e = compile(&INSTANCES.replace("forall k a.", forall)).expect_err("an error");
        assert!(e.contains(message), "{e}");
    }
}
