//! Top-level pattern bindings whose pattern is a variable: the binding is a lazy value that holds
//! another one, and the value inside can be an immediate one.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;

fn check(program: &str, expected_stdout: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", program)]).expect("compile Haskell");
    assert_e2e_without_and_with_optimization(&mods, expected_stdout);
}

#[test]
fn pattern_bindings_of_a_character() {
    check(
        "module Main where
(a) = 'a'
~b = 'b'
c@d = 'c'
main :: IO ()
main = print a >> print b >> print c >> print d
",
        "'a'\n'b'\n'c'\n'c'\n",
    );
}

#[test]
fn pattern_bindings_of_other_immediate_values() {
    check(
        "module Main where
i, big :: Int
(i) = 5
~big = maxBound
n :: Integer
(n) = 7
t, f :: Bool
(t) = True
f@g = False
u :: ()
(u) = ()
main :: IO ()
main = do
  print (i, i + 1)
  print big
  print n
  print (t, f, g)
  print u
  putStrLn (if t && not g then \"yes\" else \"no\")
",
        "(5,6)\n9223372036854775807\n7\n(True,False,False)\n()\nyes\n",
    );
}

#[test]
fn pattern_bindings_of_heap_values() {
    check(
        "module Main where
s :: String
(s) = \"text\"
~l = [1 :: Int, 2]
d :: Double
(d) = 1.5
n :: Integer
(n) = 2 ^ (70 :: Int)
main :: IO ()
main = putStrLn s >> print l >> print d >> print n
",
        "text\n[1,2]\n1.5\n1180591620717411303424\n",
    );
}
