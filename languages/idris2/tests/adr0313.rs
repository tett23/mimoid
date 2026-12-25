//! ADR 0313: the string and character literals of Idris 2 have the characters that Idris 2 0.8.0
//! (Chez Scheme) prints.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

fn compile(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile")
}

#[test]
fn adr0313_i1_literals_match_the_compiler() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

%ambiguity_depth 12

codes : String -> List Int
codes s = map ord (unpack s)

main : IO ()
main = do
  printLn (map ord ['\DEL', '\b', '\o351', '\x1F600', '\'', '"', '\\'])
  printLn (codes "\a\b\f\n\r\t\v\\\"\'")
  printLn (codes "\NUL\SOH\SO\&H\SP\DEL")
  printLn (codes "a\&b", codes "\12", codes "\o17\&7", codes "\x41\&1")
  printLn (codes #"a\nb"#, codes #"a\#nb"#, codes ##"a"#b\##n"##)
  printLn (codes """
    one
      two
    """)
  printLn (codes """
    a\
    b
    """)
  printLn (codes "\xD800" == [0], codes "\x110000" == [0], ord '\xDFFF', ord '\x10FFFF')
"####,
        ),
        r####"[127, 8, 233, 128512, 39, 34, 92]
[7, 8, 12, 10, 13, 9, 11, 92, 34, 39]
[0, 1, 14, 72, 32, 127]
([97, 98], ([12], ([15, 55], [65, 49])))
([97, 92, 110, 98], ([97, 10, 98], [97, 34, 35, 98, 10]))
[111, 110, 101, 10, 32, 32, 116, 119, 111]
[97, 98]
(True, (True, (0, 1114111)))
"####,
    );
}

#[test]
fn adr0313_i4_unknown_escapes_lose_the_backslash() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

main : IO ()
main = do
  putStrLn "\q"
  putStrLn "[\y\%]"
  printLn (ord '\q')
"####,
        ),
        r####"q
[y%]
113
"####,
    );
}
