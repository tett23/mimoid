use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{CompileOptions, compile_frontend_core, link_frontend_modules};
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn compile_hs(src: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&[SourceText::utf8("Main.hs", src)])
}

fn run_single_case(name: &str, src: &str, expected: &str) {
    let mods = compile_hs(src).unwrap_or_else(|e| panic!("compile {name}: {e}"));
    let linked = link_frontend_modules(&mods).expect("link");
    let opts = CompileOptions {
        emit_ir_dumps: true,
        ..CompileOptions::default()
    };
    let out = compile_frontend_core(&linked, &opts).expect("compile ssa");
    assert!(
        out.mssa_ir.contains("ThunkYield"),
        "{name}: expected at least one split thunk (ThunkYield) in mSSA"
    );
    assert_e2e_wasm_and_native(&mods, expected);
}

const STRICT_LEN_SRC: &str = r#"module Main where
strictLen :: Int -> [a] -> Int
strictLen acc [] = acc
strictLen acc (x:xs) = x `seq` strictLen (acc + 1) xs
main :: IO ()
main = print (strictLen 0 (map (+1) (replicate 20000 (1 :: Int))))
"#;

#[test]
fn adr0160_i1_a2_unforced_acc_strictlen_20000() {
    run_single_case("strictLen", STRICT_LEN_SRC, "20000\n");
}
