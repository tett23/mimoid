//! The minus sign before a value binds tighter than the operators after it, as in Idris 2 0.8.0
//! (Chez Scheme), whose output the expected text is.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

fn compile(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile")
}

#[test]
fn a_minus_sign_takes_one_value() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

export infixr 10 ^^
export infixl 3 |>>

(^^) : Integer -> Integer -> Integer
a ^^ b = a * 100 + b

(|>>) : Integer -> (Integer -> r) -> r
x |>> f = f x

neg : Integer -> Integer
neg x = -x

f : Integer -> Integer
f (-3) = 100
f x = -x + 1

data E = V Integer | N E | P E E

Num E where
  (+) = P
  a * b = P a (P b b)
  fromInteger = V

Neg E where
  negate = N
  a - b = P a (N b)

Show E where
  show (V n) = show n
  show (N e) = "neg(" ++ show e ++ ")"
  show (P a b) = "(" ++ show a ++ "+" ++ show b ++ ")"

main : IO ()
main = do
  let x = the Integer 7
  let y = the Integer 3
  printLn (-7 + 3)
  printLn (-7 + 3, -7 `mod` 2)
  printLn (-x + y)
  printLn (-x + y, -x - y, -x * y, x - -y + 1, x * -y + 1)
  printLn (- (x + y))
  printLn (-x `div` 2, (-x `mod` 2), -x == -7, -x < y && True)
  printLn (-neg x + y)
  printLn (map (\z => -z + 1) [1, 2, 3])
  printLn (the Double (-2.5 + 1.0), the Double (-2.5 * 2.0))
  printLn (f (-3), f 5, f (-5 + 2))
  printLn (- - x + y)
  let z = -x + y
  printLn z
  printLn $ -x + y
  let e = the E 1
  printLn (-e + e, -(e + e), -e * e)
  printLn (if -x + 8 == 1 then "yes" else "no")
  printLn [-x + 1, 2]
  -x + 10 |>> printLn
"####,
        ),
        r####"-4
(-4, 1)
-4
(-4, (-10, (-21, (11, -20))))
-10
(-4, (1, (True, True)))
10
[0, -1, -2]
(-1.5, -5.0)
(100, (-4, 100))
10
-4
-4
((neg(1)+1), (neg((1+1)), (neg(1)+(1+1))))
"yes"
[-6, 2]
3
"####,
    );
}
