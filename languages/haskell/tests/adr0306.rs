//! ADR 0306: `Data.Semigroup` does not export `NonEmpty`. GHC 9.10.3 rejects and accepts the
//! same programs.

use mimoid_hs::lower::HASKELL_GRAMMAR;
use mimoid_hs::program::{
    HaskellCompileOptions, compile_base_library_module_with_parser_and_options, compile_program,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::peghs::PeghsGrammar;

fn error(source: &str) -> String {
    compile_program(&[SourceText::utf8("Main.hs", source)]).expect_err("GHC rejects it, too")
}

#[test]
fn adr0306_i1_semigroup_does_not_bring_nonempty_into_scope() {
    let import = error(
        "module Main (main) where\nimport Data.Semigroup (NonEmpty (..))\nmain :: IO ()\nmain = return ()\n",
    );
    assert!(import.contains("does not export 'NonEmpty'"), "{import}");
    let qualified = error(
        "module Main (main) where\nimport qualified Data.Semigroup as S\nmain :: IO ()\n\
         main = case (1 :: Int) S.:| [] of _ -> return ()\n",
    );
    assert!(qualified.contains("'S.:|'"), "{qualified}");

    let own = "module M where\ndata NonEmpty = Int :| Int\n";
    let user = "module Main (main) where\nimport Data.Semigroup\nimport M\nf :: NonEmpty -> Int\n\
                f (a :| b) = a + b\nmain :: IO ()\nmain = print (f (1 :| 2))\n";
    let mods = compile_program(&[
        SourceText::utf8("Main.hs", user),
        SourceText::utf8("M.hs", own),
    ])
    .expect("`NonEmpty` of the user is not ambiguous");
    assert_e2e_wasm_and_native(&mods, "3\n");

    // The type of `Data.List.NonEmpty` is the one of `sconcat`.
    let both = "module Main (main) where\nimport Data.Semigroup\n\
                import Data.List.NonEmpty (NonEmpty (..))\nmain :: IO ()\n\
                main = print (sconcat (\"a\" :| [\"b\"]))\n";
    let mods = compile_program(&[SourceText::utf8("Main.hs", both)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "\"ab\"\n");
}

#[test]
fn adr0306_i2_semigroup_interface_has_no_nonempty() {
    let grammar = PeghsGrammar::load(HASKELL_GRAMMAR, None).expect("the grammar");
    let parser =
        move |_: &str, text: &str| match grammar.parse_raw_cbor_cst_bytes(text.as_bytes())? {
            (0, cbor) => Ok(cbor),
            (rc, _) => Err(format!("rc={rc}")),
        };
    for (module, visible) in [("Data.Semigroup", false), ("Data.List.NonEmpty", true)] {
        let out = compile_base_library_module_with_parser_and_options(
            module,
            &HaskellCompileOptions::default(),
            &parser,
        )
        .unwrap_or_else(|e| panic!("{module}: {e}"));
        let types: Vec<&str> = out.interface.data_types.iter().map(|d| &*d.name).collect();
        assert_eq!(types.contains(&"NonEmpty"), visible, "{module}: {types:?}");
    }
}
