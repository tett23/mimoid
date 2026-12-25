//! ADR 0321: the length, the indices and the parts of a string count its characters (code points),
//! as in Idris 2.
//!
//! The expected outputs are those of Idris 2 0.8.0 (Chez Scheme).

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_without_and_with_optimization, outputs_wasm_and_native,
};
use std::path::Path;

fn compile(src: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)])
}

fn assert_prints(src: &str, expected: &str) {
    assert_e2e_without_and_with_optimization(&compile(src).expect("compile"), expected);
}

#[test]
fn adr0321_i1_idris_counts_code_points() {
    assert_prints(
        r####"module Main
import Data.String

%ambiguity_depth 12

s : String
s = "aé😀b"

partial
main : IO ()
main = do
  printLn (length s)
  printLn (ord (strIndex "aé" 1))
  putStrLn (reverse "éb")
  printLn (prim__strLength s)
  putStrLn (substr 2 1 s)
  putStrLn (strSubstr 2 1 s)
  putStrLn (Data.String.toUpper s)
  putStrLn (toUpper s)
  putStrLn (toUpper "ß")
  putStrLn (toLower "ÀÉ")
  printLn (Prelude.toUpper 'a', Prelude.toUpper 'é', Prelude.toLower 'Z')
  printLn (ord (chr 55357), ord (chr 1114112), ord (chr (-1)), ord (chr 57344), ord (chr 1114111))
  printLn (the Char (cast (the Int 55296)), the Char (cast (the Int 233)))
  printLn (if "😀" < "｡" then 1 else 0)
  printLn (length [1, 2, 3], reverse [1, 2, 3])
  printLn [substr 0 2 s, substr 1 10 s, substr 9 1 s, substr 2 0 s]
  printLn [strSubstr 0 2 s, strSubstr 1 10 s, strSubstr 9 1 s, strSubstr (-1) 2 s, strSubstr 1 (-1) s, strSubstr (-1) 5 s]
  printLn (strTail s, strCons '日' s, Data.String.singleton 'é')
  printLn (pack ['a', 'é', '😀'], fastPack ['日', '本'], fastUnpack s, unpack s, pack [], fastUnpack "")
  printLn (map Prelude.toUpper (unpack "aé"), pack (map Prelude.toUpper (unpack "aéz")))
  printLn (reverse (unpack s))
  printLn (length "", reverse "", length "日本語", reverse "日本語")
"####,
        r####"4
233
bé
4
😀
😀
Aé😀B
Aé😀B
ß
ÀÉ
('A', ('\233', 'z'))
(0, (0, (0, (57344, 1114111))))
('\NUL', '\233')
0
(3, [3, 2, 1])
["a\233", "\233\128512b", "", ""]
["a\233", "\233\128512b", "", "a\233", "", "a\233\128512b"]
("\233\128512b", ("\26085a\233\128512b", "\233"))
("a\233\128512", ("\26085\26412", (['a', '\233', '\128512', 'b'], (['a', '\233', '\128512', 'b'], ("", [])))))
(['A', '\233'], "A\233Z")
['b', '\128512', '\233', 'a']
(0, ("", (3, "\35486\26412\26085")))
"####,
    );
    assert_prints(
        r####"module Main

import Data.String

%ambiguity_depth 12

rev : List a -> List a
rev xs = reverse xs

revs : List String -> List String
revs xs = map reverse xs

palin : String -> Bool
palin s = s == reverse s

shout : String -> String
shout s = pack (map Prelude.toUpper (unpack s))

mid : String -> String
mid s = let n = length s in substr (minus n 2) 1 s

partial
main : IO ()
main = do
  printLn (rev [1, 2, 3], rev ["é", "b"], rev (the (List Int) []))
  printLn (revs ["éb", "日本"])
  printLn (palin "é日é", palin "é日")
  putStrLn (shout "aéz日")
  printLn (Prelude.String.length "é" == 1, Prelude.String.length "é" + 1)
  printLn (mid "aé日b")
  printLn (map Prelude.String.length ["é", "", "ab"])
  printLn (map ord ['é', '日'], map chr [233, 55357])
  printLn (map (strIndex' "aé") [0, 1])
  printLn (map (strCons 'é') ["", "日"])
  printLn (reverse (reverse "a😀é"), reverse [reverse "ab"])
  printLn (Data.String.toUpper "az{}@[`éÿ", Data.String.toLower "AZ@[`É")
  where
    partial
    strIndex' : String -> Int -> Char
    strIndex' s i = strIndex s i
"####,
        r####"([3, 2, 1], (["b", "\233"], []))
["b\233", "\26412\26085"]
(True, False)
AéZ日
(True, 2)
"\26085"
[1, 0, 2]
([233, 26085], ['\233', '\NUL'])
['a', '\233']
["\233", "\233\26085"]
("a\128512\233", ["ba"])
("AZ{}@[`\233\255", "az@[`\201")
"####,
    );
}

/// The texts are those that Chez Scheme writes when it checks the range (ADR 0312).
#[test]
fn adr0321_i1_a_place_outside_the_string_is_an_exception() {
    for (call, text) in [
        (
            "strIndex \"aé\" 2",
            r#"Exception in string-ref: 2 is not a valid index for "a\233""#,
        ),
        (
            "strHead \"\"",
            r#"Exception in string-ref: 0 is not a valid index for """#,
        ),
        (
            "strTail \"\"",
            r#"Exception in substring: 1 and 0 are not valid start/end indices for """#,
        ),
    ] {
        let src = format!("module Main\nmain : IO ()\nmain = printLn ({call})\n");
        for out in outputs_wasm_and_native(&compile(&src).expect("compile")) {
            let shown = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
            assert!(shown.contains(text), "{call}: {out:?}");
            assert!(!out.status.success(), "{call}: {out:?}");
        }
    }
}

#[test]
fn adr0321_i1_a_function_without_the_type_is_an_error() {
    for (call, message) in [
        ("toUpper 3", "`toUpper` is not supported for `Integer`"),
        (
            "\\x => reverse x",
            "cannot determine the type for `reverse`",
        ),
    ] {
        let src = format!("module Main\nmain : IO ()\nmain = let f = {call} in pure ()\n");
        let error = compile(&src).expect_err(call);
        assert!(error.contains(message), "{call}: {error}");
    }
}

#[test]
fn adr0321_i4_idris_orders_code_points() {
    assert_prints(
        r####"module Main

s : String
s = "aé😀b"

main : IO ()
main = do
  printLn (if "😀" < "｡" then 1 else 0)
  printLn ("b" < "a", "é" < "z", "" < "a", "日" > "é", "😀" <= "😀")
  printLn (max "｡" "😀" == "😀")
"####,
        "0\n(False, (False, (True, (True, True))))\nTrue\n",
    );
}

#[test]
fn adr0321_i6_idris_changes_only_ascii_case() {
    assert_prints(
        r####"module Main

import Data.String

main : IO ()
main = do
  putStrLn (toUpper "aé😀b")
  putStrLn (toUpper "ß")
  putStrLn (toLower "ÀÉ")
  putStrLn (toUpper "az{}@[`éÿ")
  putStrLn (Data.String.toLower "AZ@[`É")
"####,
        "Aé😀B\nß\nÀÉ\nAZ{}@[`éÿ\naz@[`É\n",
    );
}
