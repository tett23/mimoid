//! `print`, `show` and the operators follow the types of the checker (ADR 0057) for a value
//! whose expression does not show that it is a `Double`, a `Bool` or a `String`. The expected
//! texts are the output of Idris 2 0.8.0 (Chez Scheme).

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(src: &str, expected: &str) {
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn doubles_print_as_in_chez_scheme() {
    assert_prints(
        r##"module Main

main : IO ()
main = do
  printLn (the Double 1.0e-9)
  printLn (the Double 1.0e-4)
  printLn (the Double 1.0e-3)
  printLn (the Double 1.0e0)
  printLn (the Double 1.0e9)
  printLn (the Double 1.0e10)
  printLn (the Double 1.5e-7)
  printLn (the Double 1.5e-2)
  printLn (the Double 1.23456e2)
  printLn (the Double 1.23456e9)
  printLn (the Double 1.23456e10)
  printLn (the Double 1.2345678901234567e0)
  printLn (the Double 1.2345678901234567e8)
  printLn (the Double 1.0e23)
  printLn (the Double 1.0e-310)
  printLn (the Double 2.2250738585072014e-308)
  printLn (the Double 2.225073858507201e-308)
  printLn (the Double 1.5e-323)
  printLn (the Double 9007199254740993.0)
  printLn (the Double (-2.5))
  printLn (the Double 1.7976931348623157e308)
  printLn (the Double 0.0 / 0.0)
  printLn (the Double 1.0 / 0.0)
  printLn (the Double (-1.0) / 0.0)
  printLn (the Double 0.0 * (-1.0))
  printLn (the Double 0.1 + 0.2)
"##,
        r##"1e-9
1e-4
0.001
1.0
1000000000.0
1e10
1.5e-7
0.015
123.456
1234560000.0
1.23456e10
1.2345678901234567
123456789.01234567
1e23
1e-310|45
2.2250738585072014e-308
2.225073858507201e-308|52
1.5e-323|2
9.007199254740992e15
-2.5
1.7976931348623157e308
+nan.0
+inf.0
-inf.0
-0.0
0.30000000000000004
"##,
    );
}

#[test]
fn values_print_by_their_show() {
    assert_prints(
        r##"module Main

pr : Show a => a -> IO ()
pr x = printLn x

main : IO ()
main = do
  printLn (the Double 4.5 > 1.0)
  printLn 'c'
  printLn '\''
  printLn "a\"b\\c\n\tz"
  printLn "é"
  printLn (Just (-1))
  printLn (Just (Just (the Double 2.5)))
  printLn (the (Maybe Int) Nothing)
  printLn [Just 1, Nothing]
  printLn (the (List Int) [])
  printLn (1, the Double 2.5, "x")
  printLn ((1, 2), 3)
  printLn (Just ())
  printLn (the (Either Int String) (Left (-1)))
  printLn (the Int (-3))
  printLn (the Nat 3)
  printLn (compare 1 2)
  pr (the Double 4.5)
  pr (Just "s")
  print (the Double 1.5)
  putStrLn (show "q" ++ show 'c' ++ show True ++ show ())
"##,
        r##"True
'c'
'\''
"a\"b\\c\n\tz"
"\233"
Just (-1)
Just (Just 2.5)
Nothing
[Just 1, Nothing]
[]
(1, (2.5, "x"))
((1, 2), 3)
Just ()
Left (-1)
-3
3
LT
4.5
Just "s"
1.5"q"'c'True()
"##,
    );
}

#[test]
fn untyped_positions_keep_the_float_operations() {
    assert_prints(
        r##"module Main

data Shape = Circle Double | Sq Int

record R where
  constructor MkR
  name : String
  w : Double

area : Shape -> Double
area (Circle r) = r * r
area (Sq n) = cast n

swp : (a, b) -> (b, a)
swp (x, y) = (y, x)

half : Double -> Double
half x = x / 2

tot : List Double -> Double
tot [] = 0
tot (x :: xs) = x + tot xs

pick : (Double, Int) -> Double
pick (x, n) = if n > 0 then x * x else 0 - x

main : IO ()
main = do
  printLn (area (Circle 2.5) > 6.0)
  printLn (area (Circle 2.5))
  printLn (area (Sq 2))
  printLn (swp (1, the Double 4.5))
  let r = MkR "n" 4.5
  printLn (name r)
  printLn (w r * 2.0)
  printLn (-(w r))
  printLn (let v = w r in v * v)
  printLn (half 9)
  printLn (tot [1.5, 2, 3])
  printLn (pick (1.5, 1))
  printLn (pick (1.5, 0))
  printLn (map (* 2.0) (the (List Double) [1.5, 2.5]))
  printLn (map (\x => x > 2.0) (the (List Double) [1.5, 2.5]))
  case the (List Double) [1.5, 0.25] of
    [] => putStrLn "none"
    (y :: _) => printLn (y + 1.0)
  printLn (the Int (cast (w r)))
  printLn (the String (cast 5))
"##,
        r##"True
6.25
2.0
(4.5, 1)
"n"
9.0
-4.5
20.25
4.5
6.5
2.25
-1.5
[3.0, 5.0]
[False, True]
2.5
4
"5"
"##,
    );
}
