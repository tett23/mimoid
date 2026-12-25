//! ADR 0312: the integers of Idris 2 have the width of their type or none, and `Num a =>`
//! computes with the implementation of the call. The expected texts are the output of Idris 2
//! 0.8.0 (Chez Scheme).

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_wasm_and_native_traps,
    assert_e2e_without_and_with_optimization,
};
use std::path::Path;

fn compile(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile")
}

#[test]
fn adr0312_i1_integers_wrap_at_their_width() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

import Data.Bits

%ambiguity_depth 12

i8 : Int8
i8 = 127

lo8 : Int8
lo8 = -128

main : IO ()
main = do
  printLn (i8 + 1, lo8 - 1, i8 * 2, negate lo8, div lo8 (-1), mod lo8 (-1))
  printLn (the Int16 32767 + 1, the Int16 (-32768) - 1, the Int16 300 * 300)
  printLn (the Int32 2147483647 + 1, the Int32 (-2147483648) - 1, the Int32 65536 * 65536)
  printLn (the Int64 9223372036854775807 + 1, the Int 9223372036854775807 + 1)
  printLn (the Int (-9223372036854775808) - 1, div (the Int (-9223372036854775808)) (-1))
  printLn (the Bits8 200 + 100, the Bits8 0 - 1, the Bits8 16 * 17)
  printLn (the Bits16 65535 + 1, the Bits16 0 - 1, the Bits32 4294967295 + 2, the Bits32 0 - 1)
  printLn (the Bits64 0 - 1, the Bits64 18446744073709551615 + 2)
  printLn (div (the Bits64 18446744073709551615) 10, mod (the Bits64 18446744073709551615) 10)
  printLn (the Bits64 18446744073709551615 > 1, compare (the Bits64 18446744073709551615) 1, max (the Bits64 18446744073709551615) 1)
  printLn (the Int8 300, the Bits8 300, the Bits8 (-1), the Int8 (-129), the Bits64 (-1))
  printLn (the Int8 (cast (the Int 200)), the Bits8 (cast (the Int (-1))), the Int (cast (the Bits8 200)))
  printLn (the Bits64 (cast (the Int (-1))), the Int (cast (the Bits64 18446744073709551615)))
  printLn (the Int32 (cast (the Integer 100000000000000000000)), the Bits64 (cast (the Integer 100000000000000000000)))
  printLn (the Integer (cast (the Bits64 18446744073709551615)), the Double (cast (the Bits64 18446744073709551615)))
  printLn (the Int (cast (the Double 1.0e23)), the Int8 (cast (the Double 300.7)), the Bits8 (cast (the Double (-1.5))))
  printLn (the Int (-7) `div` 2, the Int (-7) `mod` 2, the Int8 7 `div` (-2), the Int8 7 `mod` (-2))
  printLn (the String (cast (the Bits64 18446744073709551615)))
  printLn (the Bits64 (cast "18446744073709551615"), the Int8 (cast "300"), the Bits8 (cast "-1"))
  printLn (shiftL (the Bits8 255) 4, shiftR (the Bits8 255) 4, shiftR (the Bits64 18446744073709551615) 63)
  printLn (shiftL (the Int8 127) 1, shiftR (the Int8 (-128)) 3)
  printLn (the Bits8 200 .&. 72, the Bits8 200 .|. 72, xor (the Bits8 200) 72)
  printLn (abs lo8, abs (the Int (-5)))
"####,
        ),
        r####"(-128, (127, (-2, (-128, (-128, 0)))))
(-32768, (32767, 24464))
(-2147483648, (2147483647, 0))
(-9223372036854775808, -9223372036854775808)
(9223372036854775807, -9223372036854775808)
(44, (255, 16))
(0, (65535, (1, 4294967295)))
(18446744073709551615, 1)
(1844674407370955161, 5)
(True, (GT, 18446744073709551615))
(44, (44, (255, (127, 18446744073709551615))))
(-56, (255, 200))
(18446744073709551615, -1)
(1661992960, 7766279631452241920)
(18446744073709551615, 1.8446744073709552e19)
(200376420512301056, (44, 255))
(-4, (1, (-3, 1)))
"18446744073709551615"
(18446744073709551615, (44, 255))
(240, (15, 1))
(-2, -16)
(72, (200, 128))
(-128, 5)
"####,
    );
}

#[test]
fn adr0312_i2_integers_without_a_width_are_exact() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

import Data.Nat

%ambiguity_depth 12

fact : Integer -> Integer
fact 0 = 1
fact n = n * fact (n - 1)

pw : Integer -> Nat -> Integer
pw b Z = 1
pw b (S k) = b * pw b k

big : Integer -> String
big 9223372036854775808 = "2^63"
big (-9223372036854775808) = "-2^63"
big 100000000000000000000 = "10^20"
big _ = "other"

toN : Nat -> String
toN 0 = "zero"
toN 1 = "one"
toN (S (S k)) = "two and " ++ show k

main : IO ()
main = do
  printLn (the Integer 9223372036854775807 + 1)
  printLn (the Integer (-9223372036854775808) - 1)
  printLn (100000000000 * 100000000000)
  printLn (pw 2 100)
  printLn (fact 30)
  printLn (pw 10 100 + 1)
  printLn (div (pw 10 100) 7, mod (pw 10 100) 7)
  printLn (div (negate (pw 10 30)) 7, mod (negate (pw 10 30)) 7)
  printLn (div (pw 10 30) (-7), mod (pw 10 30) (-7), div (negate (pw 10 30)) (-7), mod (negate (pw 10 30)) (-7))
  printLn (map big [9223372036854775808, -9223372036854775808, pw 10 20, 5])
  printLn (map toN [0, 1, 2, 9223372036854775809])
  printLn (the Nat 9223372036854775807 + 1, S 18446744073709551615)
  printLn (minus 3 5, minus 5 3, the Nat (cast (the Integer (-5))), the Nat (cast (the Int (-5))))
  printLn (div (the Nat 17) 5, mod (the Nat 17) 5)
  printLn (the Integer (cast (the Double 1.0e23)), the Nat (cast (the Double (-2.5))), the Integer (cast (the Double (-2.5))))
  printLn (the Double (cast (pw 2 100)), the Double (cast (negate (pw 10 25))), the Double (cast (the Nat 7)))
  printLn (the Integer (cast "123456789012345678901234567890"), the Nat (cast "-7"), the Integer (cast "x"), the Integer (cast "1e25"))
  printLn (pw 2 64 == pw 2 64, pw 2 64 < pw 2 65, compare (pw 2 65) (pw 2 64), max 3 (pw 2 70))
  printLn (abs (negate (pw 2 70)), negate 5, - (pw 2 63))
  printLn (Prelude.String.length "hello" + 1, Prelude.List.length [1, 2, 3] * 100000000000000000000)
  printLn (0xffffffffffffffffffff, 0b101, 0o17, 1_000_000)
  printLn (show (the Integer (-5)), Just (the Integer (-5)), Just (the Nat 3))
"####,
        ),
        r####"9223372036854775808
-9223372036854775809
10000000000000000000000
1267650600228229401496703205376
265252859812191058636308480000000
10000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001
(1428571428571428571428571428571428571428571428571428571428571428571428571428571428571428571428571428, 4)
(-142857142857142857142857142858, 6)
(-142857142857142857142857142857, (1, (142857142857142857142857142858, 6)))
["2^63", "-2^63", "10^20", "other"]
["zero", "one", "two and 0", "two and 9223372036854775807"]
(9223372036854775808, 18446744073709551616)
(0, (2, (0, 0)))
(3, 2)
(99999999999999991611392, (0, -2))
(1.2676506002282294e30, (-1e25, 7.0))
(123456789012345678901234567890, (0, (0, 10000000000000000905969664)))
(True, (True, (GT, 1180591620717411303424)))
(1180591620717411303424, (-5, -9223372036854775808))
(6, 300000000000000000000)
(1208925819614629174706175, (5, (15, 1000000)))
("-5", (Just (-5), Just 3))
"####,
    );
}

fn failing(body: &str) -> Vec<FrontendCoreModule> {
    compile(&format!(
        "module Main\n\nimport Data.Nat\nimport Data.String\n\ninf : Double\ninf = 1.0 / 0.0\n\nmain : IO ()\nmain = do\n  \
         putStrLn \"start\"\n  printLn ({body})\n  putStrLn \"end\"\n"
    ))
}

#[test]
fn adr0312_i3_division_by_zero_stops_the_program() {
    for body in [
        "div (the Int 7) 0",
        "mod (the Integer 7) 0",
        "div (the Integer 7) 0",
        "mod (the Bits8 7) 0",
        "div (the Nat 7) 0",
    ] {
        assert_e2e_stops_after(&failing(body), "start\n");
    }
}

/// The texts are those that Chez Scheme writes. Idris 2 compiles without the check of `string-ref`,
/// so its own programs read past the string; ADR 0312 stops them as the checked `string-ref` does.
#[test]
fn adr0312_i3_an_index_or_a_number_outside_the_range_is_an_exception() {
    for (body, message) in [
        (
            r####"strIndex "abc" 5"####,
            r####"Exception in string-ref: 5 is not a valid index for "abc""####,
        ),
        (
            r####"strIndex "abc" (-1)"####,
            r####"Exception in string-ref: -1 is not a valid index for "abc""####,
        ),
        (
            r####"the Int (cast inf)"####,
            r####"Exception in inexact->exact: no exact representation for +inf.0"####,
        ),
        (
            r####"the Integer (cast (inf - inf))"####,
            r####"Exception in inexact->exact: no exact representation for +nan.0"####,
        ),
        (
            r####"the Nat (cast (negate inf))"####,
            r####"Exception in inexact->exact: no exact representation for -inf.0"####,
        ),
    ] {
        assert_e2e_wasm_and_native_traps(&failing(body), &format!("start\n{message}\n"));
    }
}

#[test]
fn adr0312_i4_strings_that_are_no_numbers_are_zero() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

%ambiguity_depth 12

main : IO ()
main = do
  printLn (the Integer (cast "12345678901234567890123"), the Integer (cast "-7"), the Integer (cast "+5"))
  printLn (the Integer (cast "x"), the Integer (cast ""), the Integer (cast "1 "), the Integer (cast "0x10"))
  printLn (the Int (cast "9223372036854775808"), the Int8 (cast "200"), the Bits64 (cast "-1"))
  printLn (the Nat (cast "-3"), the Nat (cast "3.9"), the Integer (cast "-3.9"), the Integer (cast "7/2"))
  printLn (the Double (cast "1.5e3"), the Double (cast "abc"), the Double (cast "1/3"))
"####,
        ),
        r####"(12345678901234567890123, (-7, 5))
(0, (0, (0, 0)))
(-9223372036854775808, (-56, 18446744073709551615))
(0, (3, (-3, 3)))
(1500.0, (0.0, 0.3333333333333333))
"####,
    );
}

#[test]
fn adr0312_i5_num_is_the_implementation_of_the_call() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

import Data.Fin

%ambiguity_depth 12

data V = MkV Int Int

Num V where
  (MkV a b) + (MkV c d) = MkV (a + c) (b + d)
  (MkV a b) * (MkV c d) = MkV (a * c) (b * d)
  fromInteger n = MkV (fromInteger n) (cast n)

Neg V where
  negate (MkV a b) = MkV (negate a) (negate b)
  (MkV a b) - (MkV c d) = MkV (a - c) (b - d)

record F where
  constructor MkF
  val : Double

Num F where
  x + y = MkF (x.val + y.val)
  x * y = MkF (x.val * y.val)
  fromInteger n = MkF (cast n)

Fractional F where
  x / y = MkF (x.val / y.val)

showV : V -> String
showV (MkV a b) = "V" ++ show a ++ "," ++ show b

twice : Num a => a -> a
twice x = x + x

sq : Num a => a -> a
sq x = x * x + 1

avg : Fractional a => a -> a -> a
avg x y = (x + y) / 2

half : (Eq a, Integral a, Neg a) => a -> a
half n = if mod' n == n - n then div n 2 else -1
  where
    mod' : a -> a
    mod' m = mod m 2

dist : (Abs a, Neg a) => a -> a -> a
dist x y = abs (x - y)

total' : Num a => List a -> a
total' = foldl (+) 0

fin : Fin 5 -> String
fin 0 = "zero"
fin (FS 2) = "three"
fin (FS k) = "other"

main : IO ()
main = do
  printLn (twice 4, twice (the Int 4), twice (the Double 1.5), twice (the Bits8 200), twice (the Nat 3))
  printLn (sq (the Double 1.5), sq 100000000000)
  putStrLn (showV (MkV 1 2 + 5))
  putStrLn (showV (twice (MkV 1 2)) ++ showV (sq (MkV 1 2)))
  putStrLn (showV (MkV 1 2 - 5) ++ showV (- (MkV 1 2)) ++ showV (-3))
  printLn (avg (the Double 1) 2)
  printLn ((avg (MkF 1.0) 2).val, (recip (MkF 4.0)).val)
  printLn (half (the Int 10), half (the Integer 7), half (the Int8 (-128)))
  printLn (dist (the Int 3) 5, dist (the Double 3) 5.5)
  printLn (total' [1, 2, 3], total' [the Double 1.5, 2])
  printLn (recip (the Double 4), 1 / the Double 4)
  printLn (map fin [0, 3, 4])
  printLn (map negate [1, 2], map (subtract' 1) [1, 2], foldl (*) 1 [the Int8 100, 2])
 where
  subtract' : Integer -> Integer -> Integer
  subtract' a b = b - a
"####,
        ),
        r####"(8, (8, (3.0, (144, 6))))
(3.25, 10000000000000000000001)
V6,7
V2,4V2,5
V-4,-3V-1,-2V-3,-3
1.5
(1.5, 0.25)
(5, (-1, -64))
(2, 2.5)
(6, 3.5)
(0.25, 0.25)
["zero", "three", "other"]
([-1, -2], ([0, 1], -56))
"####,
    );
}

#[test]
fn adr0312_i5_numbers_without_an_implementation_are_errors() {
    for (decls, body, message) in [
        (
            "f : a -> a\nf x = x + x\n",
            "printLn (f 1)",
            "4:9: `+` is not supported for the type variable `a`",
        ),
        (
            "f : a -> a\nf x = 1\n",
            "printLn (f 1)",
            "4:7: no implementation of `Num` for `a`",
        ),
        (
            "data D = MkD\n\nd : D\nd = 3\n",
            "printLn 1",
            "6:5: no implementation of `Num` for `Main.D`",
        ),
        (
            "n : Nat\nn = 5 - 3\n",
            "printLn n",
            "4:7: `-` is not supported for `Nat`",
        ),
        (
            "n : Nat\nn = 5 `div` 3\n",
            "printLn n",
            "`div` is not supported for `Nat`",
        ),
        (
            "n : Int\nn = 5 / 3\n",
            "printLn n",
            "4:7: `/` is not supported for `Int`",
        ),
    ] {
        let src = format!("module Main\n\n{decls}\nmain : IO ()\nmain = {body}\n");
        let error = compile_program(&FRONTEND, &[(Path::new("Main.idr"), &src)])
            .err()
            .unwrap_or_else(|| panic!("compiled: {src}"));
        assert!(error.contains(message), "want `{message}`, got `{error}`");
    }
}
