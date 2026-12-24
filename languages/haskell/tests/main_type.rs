//! `main` of the module `Main` has a type `IO t` (Haskell 2010, chapter 7).

mod ghc_programs;

use mimoid_hs::program::{HaskellCompileOptions, compile_program_with_options};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::run_wasm_and_native;

#[test]
fn programs_with_main_match_ghc() {
    ghc_programs::check(include_str!("main_type/programs.txt"), "");
}

/// GHC 9.10.3 accepts all of these, and they write nothing.
#[test]
fn main_without_a_signature_can_do_nothing() {
    for source in [
        "main = pure ()\n",
        "main = return ()\n",
        "main = return 3\n",
        "module Main (main) where\nmain = pure ()\n",
        "module Main where\nmain = pure ()\n",
        "module Main (module Main) where\nmain = pure ()\n",
        "main = go where go = pure ()\n",
        "main = let go = return () in go\n",
        "main = go\ngo = pure ()\n",
        "(main, x) = (pure (), 1)\n",
        "{-# LANGUAGE NoMonomorphismRestriction #-}\nmain = pure ()\nother :: Maybe ()\nother = main\n",
    ] {
        let out = compile_program_with_options(
            &[SourceText::utf8("A.hs", source)],
            &HaskellCompileOptions::default(),
        )
        .unwrap_or_else(|e| panic!("{source}: {e}"));
        let (wasm, native) = run_wasm_and_native(&[out.core], false);
        assert_eq!((wasm, native), (Vec::new(), Vec::new()), "{source}");
    }
}
