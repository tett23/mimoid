//! ADR 0229: guards that fall through to the next clause, inside a function that calls itself in
//! a non-tail position.

use mimoid_hs::program::{HaskellCompileOptions, compile_program_with_options};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn assert_prints(src: &str, expected: &str) {
    let source = SourceText::utf8("Main.hs", src);
    let out = compile_program_with_options(&[source], &HaskellCompileOptions::default())
        .expect("the source should compile");
    assert_e2e_wasm_and_native(&[out.core], expected);
}

#[test]
fn adr0229_a2_two_guards_before_the_next_clause() {
    assert_prints(
        "data T = B !T | N
f :: Int -> T -> T
f k (B l) | k > 9 = N
          | otherwise = B (f k l)
f k N = B N
main = case f 1 (B N) of { B (B N) -> print 1; _ -> print 2 }
",
        "1\n",
    );
}

#[test]
fn adr0229_a2_two_guards_that_both_fail() {
    assert_prints(
        "data T = B !T | C !T | N
g :: Int -> T -> T
g k (B N) | k > 9 = N
          | k > 5 = B N
g k (B l) = B (g k l)
g k (C l) = C (g k l)
g k N = B N
size :: T -> Int
size (B l) = 1 + size l
size (C l) = 1 + size l
size N = 0
main = do
  print (size (g 1 (B (C N))))
  print (size (g 10 (B (C (B N)))))
",
        "3\n2\n",
    );
}
