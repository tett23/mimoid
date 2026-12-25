//! Values, literals, operators and casts print what Idris 2 0.8.0 prints, and what mimoid
//! cannot decide or does not implement is an error instead of another value. The expected texts
//! are the output of Idris 2 0.8.0 (Chez Scheme).

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_stops_after, assert_e2e_wasm_and_native};
use std::path::Path;

fn assert_prints(src: &str, expected: &str) {
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

fn assert_error(src: &str, expected: &str) {
    let err = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)])
        .err()
        .unwrap_or_else(|| panic!("compiled: {src}"));
    assert!(err.contains(expected), "want `{expected}`, got `{err}`");
}

#[test]
fn naturals_are_integers_from_zero_on() {
    assert_prints(
        r####"module Main

plus2 : Nat -> Nat -> Nat
plus2 Z m = m
plus2 (S k) m = S (plus2 k m)

len : List a -> Nat
len [] = 0
len (_ :: xs) = S (len xs)

toI : Nat -> Integer
toI Z = 0
toI (S k) = 1 + toI k

main : IO ()
main = do
  printLn (S Z)
  printLn (S 2)
  printLn (the Nat 3)
  printLn (plus2 2 3)
  printLn (plus2 (S Z) (S (S Z)))
  printLn (len [1, 2, 3])
  printLn (toI 4)
  printLn (toI (S (S Z)))
  printLn (S Z == 1)
  printLn (compare (S Z) 2)
  printLn (the Nat 3 + S Z)
  printLn (S Z < 2)
  printLn (case the Nat 5 of { Z => "z"; S k => show k })
  printLn (case the Nat 0 of { Z => "z"; S k => show k })
  printLn (the Integer (cast (S (S Z))))
  printLn (the Nat (cast (the Int 3)))
  printLn (the Nat (cast (the Int (-3))))
  printLn (Just (S Z))
  printLn (length [1, 2])
  printLn (S (S Z) * 3)
  printLn (case the Nat 2 of { 2 => "two"; _ => "other" })
"####,
        r####"1
3
3
5
3
3
4
2
True
LT
4
True
"4"
"z"
2
3
0
Just 1
2
6
"two"
"####,
    );
}

#[test]
fn parts_of_pairs_and_unapplied_prints_follow_the_type() {
    assert_prints(
        r####"module Main

vsnd : (a, b) -> b
vsnd p = snd p

main : IO ()
main = do
  let t = (1, the Double 4.5)
  let u = (1, "x", True)
  printLn (fst t)
  printLn (snd t)
  printLn (snd u)
  printLn (fst (snd u))
  printLn (snd (snd u))
  printLn (snd t + 1.0)
  printLn (vsnd t)
  printLn (map fst [(1, 'a'), (2, 'b')])
  printLn (map snd [(1, 'a'), (2, 'b')])
  printLn ((fst t, snd t))
  putStrLn ""
  let p = printLn
  p 3
  let pq = the (Double -> IO ()) printLn
  pq 2.5
  printLn 1
  printLn 2
  printLn (map show [1, 2])
  printLn (const 1 "x")
"####,
        r####"1
4.5
("x", True)
"x"
True
5.5
4.5
[1, 2]
['a', 'b']
(1, 4.5)

3
2.5
1
2
["1", "2"]
1
"####,
    );
}

#[test]
fn escapes_read_as_in_idris() {
    assert_prints(
        r####"module Main

cs : Char -> String
cs '\DEL' = "del"
cs '\x41' = "A"
cs '\n' = "nl"
cs _ = "other"

main : IO ()
main = do
  printLn "\1\&2"
  printLn "\SO\&H\200\&1"
  printLn "\0\1\7\8\9\11\12\13\14\31\32\127\128\159\160\255\256\x3042"
  printLn "\o101\x41\65"
  printLn '\DEL'
  printLn '\x3042'
  printLn '\65'
  printLn '\o101'
  printLn '\SOH'
  printLn '\SO'
  printLn '\a'
  printLn "\NUL\SOH\STX\ETX\EOT\ENQ\ACK\a\b\t\n\v\f\r\SO\SI\DLE\DC1\DC2\DC3\DC4\NAK\SYN\ETB\CAN\EM\SUB\ESC\FS\GS\RS\US\SP\DEL"
  putStrLn "\x3042\&1"
  putStrLn (cs '\DEL' ++ cs 'A' ++ cs '\n' ++ cs 'b')
  putStrLn #"raw\n"#
  putStrLn "q\"q\\q\'"
  printLn (the Int (cast '\x3042'))
"####,
        r####""\SOH2"
"\SO\&H\200\&1"
"\NUL\SOH\a\b\t\v\f\r\SO\US \DEL\128\159\160\255\256\12354"
"AAA"
'\DEL'
'\12354'
'A'
'A'
'\SOH'
'\SO'
'\a'
"\NUL\SOH\STX\ETX\EOT\ENQ\ACK\a\b\t\n\v\f\r\SO\SI\DLE\DC1\DC2\DC3\DC4\NAK\SYN\ETB\CAN\EM\SUB\ESC\FS\GS\RS\US \DEL"
あ1
delAnlother
raw\n
q"q\q'
12354
"####,
    );
}

#[test]
fn casts_from_strings_read_scheme_numbers() {
    assert_prints(
        r####"module Main

main : IO ()
main = do
  putStrLn ("42 Integer " ++ show (the Integer (cast "42")))
  putStrLn ("42 Int " ++ show (the Int (cast "42")))
  putStrLn ("42 Double " ++ show (the Double (cast "42")))
  putStrLn ("42 Nat " ++ show (the Nat (cast "42")))
  putStrLn ("-7 Integer " ++ show (the Integer (cast "-7")))
  putStrLn ("-7 Int " ++ show (the Int (cast "-7")))
  putStrLn ("-7 Double " ++ show (the Double (cast "-7")))
  putStrLn ("-7 Nat " ++ show (the Nat (cast "-7")))
  putStrLn ("+5 Integer " ++ show (the Integer (cast "+5")))
  putStrLn ("+5 Int " ++ show (the Int (cast "+5")))
  putStrLn ("+5 Double " ++ show (the Double (cast "+5")))
  putStrLn ("+5 Nat " ++ show (the Nat (cast "+5")))
  putStrLn (" 12 Integer " ++ show (the Integer (cast " 12")))
  putStrLn (" 12 Int " ++ show (the Int (cast " 12")))
  putStrLn (" 12 Double " ++ show (the Double (cast " 12")))
  putStrLn (" 12 Nat " ++ show (the Nat (cast " 12")))
  putStrLn ("12  Integer " ++ show (the Integer (cast "12 ")))
  putStrLn ("12  Int " ++ show (the Int (cast "12 ")))
  putStrLn ("12  Double " ++ show (the Double (cast "12 ")))
  putStrLn ("12  Nat " ++ show (the Nat (cast "12 ")))
  putStrLn ("12abc Integer " ++ show (the Integer (cast "12abc")))
  putStrLn ("12abc Int " ++ show (the Int (cast "12abc")))
  putStrLn ("12abc Double " ++ show (the Double (cast "12abc")))
  putStrLn ("12abc Nat " ++ show (the Nat (cast "12abc")))
  putStrLn ("abc Integer " ++ show (the Integer (cast "abc")))
  putStrLn ("abc Int " ++ show (the Int (cast "abc")))
  putStrLn ("abc Double " ++ show (the Double (cast "abc")))
  putStrLn ("abc Nat " ++ show (the Nat (cast "abc")))
  putStrLn (" Integer " ++ show (the Integer (cast "")))
  putStrLn (" Int " ++ show (the Int (cast "")))
  putStrLn (" Double " ++ show (the Double (cast "")))
  putStrLn (" Nat " ++ show (the Nat (cast "")))
  putStrLn ("- Integer " ++ show (the Integer (cast "-")))
  putStrLn ("- Int " ++ show (the Int (cast "-")))
  putStrLn ("- Double " ++ show (the Double (cast "-")))
  putStrLn ("- Nat " ++ show (the Nat (cast "-")))
  putStrLn ("0x1F Integer " ++ show (the Integer (cast "0x1F")))
  putStrLn ("0x1F Int " ++ show (the Int (cast "0x1F")))
  putStrLn ("0x1F Double " ++ show (the Double (cast "0x1F")))
  putStrLn ("0x1F Nat " ++ show (the Nat (cast "0x1F")))
  putStrLn ("3.99 Integer " ++ show (the Integer (cast "3.99")))
  putStrLn ("3.99 Int " ++ show (the Int (cast "3.99")))
  putStrLn ("3.99 Double " ++ show (the Double (cast "3.99")))
  putStrLn ("3.99 Nat " ++ show (the Nat (cast "3.99")))
  putStrLn ("-3.99 Integer " ++ show (the Integer (cast "-3.99")))
  putStrLn ("-3.99 Int " ++ show (the Int (cast "-3.99")))
  putStrLn ("-3.99 Double " ++ show (the Double (cast "-3.99")))
  putStrLn ("-3.99 Nat " ++ show (the Nat (cast "-3.99")))
  putStrLn ("1e3 Integer " ++ show (the Integer (cast "1e3")))
  putStrLn ("1e3 Int " ++ show (the Int (cast "1e3")))
  putStrLn ("1e3 Double " ++ show (the Double (cast "1e3")))
  putStrLn ("1e3 Nat " ++ show (the Nat (cast "1e3")))
  putStrLn ("1.5e2 Integer " ++ show (the Integer (cast "1.5e2")))
  putStrLn ("1.5e2 Int " ++ show (the Int (cast "1.5e2")))
  putStrLn ("1.5e2 Double " ++ show (the Double (cast "1.5e2")))
  putStrLn ("1.5e2 Nat " ++ show (the Nat (cast "1.5e2")))
  putStrLn ("1_000 Integer " ++ show (the Integer (cast "1_000")))
  putStrLn ("1_000 Int " ++ show (the Int (cast "1_000")))
  putStrLn ("1_000 Double " ++ show (the Double (cast "1_000")))
  putStrLn ("1_000 Nat " ++ show (the Nat (cast "1_000")))
  putStrLn ("007 Integer " ++ show (the Integer (cast "007")))
  putStrLn ("007 Int " ++ show (the Int (cast "007")))
  putStrLn ("007 Double " ++ show (the Double (cast "007")))
  putStrLn ("007 Nat " ++ show (the Nat (cast "007")))
  putStrLn ("9007199254740993 Integer " ++ show (the Integer (cast "9007199254740993")))
  putStrLn ("9007199254740993 Int " ++ show (the Int (cast "9007199254740993")))
  putStrLn ("9007199254740993 Double " ++ show (the Double (cast "9007199254740993")))
  putStrLn ("9007199254740993 Nat " ++ show (the Nat (cast "9007199254740993")))
  putStrLn ("123456789012345678 Integer " ++ show (the Integer (cast "123456789012345678")))
  putStrLn ("123456789012345678 Int " ++ show (the Int (cast "123456789012345678")))
  putStrLn ("123456789012345678 Double " ++ show (the Double (cast "123456789012345678")))
  putStrLn ("123456789012345678 Nat " ++ show (the Nat (cast "123456789012345678")))
  putStrLn ("1.5 Integer " ++ show (the Integer (cast "1.5")))
  putStrLn ("1.5 Int " ++ show (the Int (cast "1.5")))
  putStrLn ("1.5 Double " ++ show (the Double (cast "1.5")))
  putStrLn ("1.5 Nat " ++ show (the Nat (cast "1.5")))
  putStrLn ("-2.5e-3 Integer " ++ show (the Integer (cast "-2.5e-3")))
  putStrLn ("-2.5e-3 Int " ++ show (the Int (cast "-2.5e-3")))
  putStrLn ("-2.5e-3 Double " ++ show (the Double (cast "-2.5e-3")))
  putStrLn ("-2.5e-3 Nat " ++ show (the Nat (cast "-2.5e-3")))
  putStrLn (".5 Integer " ++ show (the Integer (cast ".5")))
  putStrLn (".5 Int " ++ show (the Int (cast ".5")))
  putStrLn (".5 Double " ++ show (the Double (cast ".5")))
  putStrLn (".5 Nat " ++ show (the Nat (cast ".5")))
  putStrLn ("5. Integer " ++ show (the Integer (cast "5.")))
  putStrLn ("5. Int " ++ show (the Int (cast "5.")))
  putStrLn ("5. Double " ++ show (the Double (cast "5.")))
  putStrLn ("5. Nat " ++ show (the Nat (cast "5.")))
  putStrLn ("1e400 Double " ++ show (the Double (cast "1e400")))
  putStrLn ("nan Integer " ++ show (the Integer (cast "nan")))
  putStrLn ("nan Int " ++ show (the Int (cast "nan")))
  putStrLn ("nan Double " ++ show (the Double (cast "nan")))
  putStrLn ("nan Nat " ++ show (the Nat (cast "nan")))
  putStrLn ("inf Integer " ++ show (the Integer (cast "inf")))
  putStrLn ("inf Int " ++ show (the Int (cast "inf")))
  putStrLn ("inf Double " ++ show (the Double (cast "inf")))
  putStrLn ("inf Nat " ++ show (the Nat (cast "inf")))
  putStrLn ("+inf.0 Double " ++ show (the Double (cast "+inf.0")))
  putStrLn ("-inf.0 Double " ++ show (the Double (cast "-inf.0")))
  putStrLn ("+nan.0 Double " ++ show (the Double (cast "+nan.0")))
  putStrLn ("NaN Integer " ++ show (the Integer (cast "NaN")))
  putStrLn ("NaN Int " ++ show (the Int (cast "NaN")))
  putStrLn ("NaN Double " ++ show (the Double (cast "NaN")))
  putStrLn ("NaN Nat " ++ show (the Nat (cast "NaN")))
  putStrLn ("1e Integer " ++ show (the Integer (cast "1e")))
  putStrLn ("1e Int " ++ show (the Int (cast "1e")))
  putStrLn ("1e Double " ++ show (the Double (cast "1e")))
  putStrLn ("1e Nat " ++ show (the Nat (cast "1e")))
  putStrLn ("--3 Integer " ++ show (the Integer (cast "--3")))
  putStrLn ("--3 Int " ++ show (the Int (cast "--3")))
  putStrLn ("--3 Double " ++ show (the Double (cast "--3")))
  putStrLn ("--3 Nat " ++ show (the Nat (cast "--3")))
  putStrLn ("1/2 Integer " ++ show (the Integer (cast "1/2")))
  putStrLn ("1/2 Int " ++ show (the Int (cast "1/2")))
  putStrLn ("1/2 Double " ++ show (the Double (cast "1/2")))
  putStrLn ("1/2 Nat " ++ show (the Nat (cast "1/2")))
  putStrLn ("#xff Integer " ++ show (the Integer (cast "#xff")))
  putStrLn ("#xff Int " ++ show (the Int (cast "#xff")))
  putStrLn ("#xff Double " ++ show (the Double (cast "#xff")))
  putStrLn ("#xff Nat " ++ show (the Nat (cast "#xff")))
  putStrLn ("1.0e23 Double " ++ show (the Double (cast "1.0e23")))
  putStrLn ("0.1 Integer " ++ show (the Integer (cast "0.1")))
  putStrLn ("0.1 Int " ++ show (the Int (cast "0.1")))
  putStrLn ("0.1 Double " ++ show (the Double (cast "0.1")))
  putStrLn ("0.1 Nat " ++ show (the Nat (cast "0.1")))
  putStrLn ("1 2 Integer " ++ show (the Integer (cast "1 2")))
  putStrLn ("1 2 Int " ++ show (the Int (cast "1 2")))
  putStrLn ("1 2 Double " ++ show (the Double (cast "1 2")))
  putStrLn ("1 2 Nat " ++ show (the Nat (cast "1 2")))
  putStrLn ("é Integer " ++ show (the Integer (cast "é")))
  putStrLn ("é Int " ++ show (the Int (cast "é")))
  putStrLn ("é Double " ++ show (the Double (cast "é")))
  putStrLn ("é Nat " ++ show (the Nat (cast "é")))
  putStrLn ("1E3 Integer " ++ show (the Integer (cast "1E3")))
  putStrLn ("1E3 Int " ++ show (the Int (cast "1E3")))
  putStrLn ("1E3 Double " ++ show (the Double (cast "1E3")))
  putStrLn ("1E3 Nat " ++ show (the Nat (cast "1E3")))
  putStrLn ("1d2 Integer " ++ show (the Integer (cast "1d2")))
  putStrLn ("1d2 Int " ++ show (the Int (cast "1d2")))
  putStrLn ("1d2 Double " ++ show (the Double (cast "1d2")))
  putStrLn ("1d2 Nat " ++ show (the Nat (cast "1d2")))
  putStrLn ("4.9e-324 Integer " ++ show (the Integer (cast "4.9e-324")))
  putStrLn ("4.9e-324 Int " ++ show (the Int (cast "4.9e-324")))
  putStrLn ("4.9e-324 Double " ++ show (the Double (cast "4.9e-324")))
  putStrLn ("4.9e-324 Nat " ++ show (the Nat (cast "4.9e-324")))
  putStrLn ("2.2250738585072011e-308 Integer " ++ show (the Integer (cast "2.2250738585072011e-308")))
  putStrLn ("2.2250738585072011e-308 Int " ++ show (the Int (cast "2.2250738585072011e-308")))
  putStrLn ("2.2250738585072011e-308 Double " ++ show (the Double (cast "2.2250738585072011e-308")))
  putStrLn ("2.2250738585072011e-308 Nat " ++ show (the Nat (cast "2.2250738585072011e-308")))
  putStrLn ("123456789012345678901234567890 Int " ++ show (the Int (cast "123456789012345678901234567890")))
  putStrLn ("123456789012345678901234567890 Double " ++ show (the Double (cast "123456789012345678901234567890")))
  putStrLn ("0.30000000000000004 Integer " ++ show (the Integer (cast "0.30000000000000004")))
  putStrLn ("0.30000000000000004 Int " ++ show (the Int (cast "0.30000000000000004")))
  putStrLn ("0.30000000000000004 Double " ++ show (the Double (cast "0.30000000000000004")))
  putStrLn ("0.30000000000000004 Nat " ++ show (the Nat (cast "0.30000000000000004")))
  putStrLn ("1e-400 Integer " ++ show (the Integer (cast "1e-400")))
  putStrLn ("1e-400 Int " ++ show (the Int (cast "1e-400")))
  putStrLn ("1e-400 Double " ++ show (the Double (cast "1e-400")))
  putStrLn ("1e-400 Nat " ++ show (the Nat (cast "1e-400")))
  putStrLn ("-0 Integer " ++ show (the Integer (cast "-0")))
  putStrLn ("-0 Int " ++ show (the Int (cast "-0")))
  putStrLn ("-0 Double " ++ show (the Double (cast "-0")))
  putStrLn ("-0 Nat " ++ show (the Nat (cast "-0")))
  putStrLn ("9223372036854775807 Int " ++ show (the Int (cast "9223372036854775807")))
  putStrLn ("9223372036854775807 Double " ++ show (the Double (cast "9223372036854775807")))
  putStrLn ("9223372036854775808 Int " ++ show (the Int (cast "9223372036854775808")))
  putStrLn ("9223372036854775808 Double " ++ show (the Double (cast "9223372036854775808")))
  putStrLn ("-9223372036854775809 Int " ++ show (the Int (cast "-9223372036854775809")))
  putStrLn ("-9223372036854775809 Double " ++ show (the Double (cast "-9223372036854775809")))
"####,
        r####"42 Integer 42
42 Int 42
42 Double 42.0
42 Nat 42
-7 Integer -7
-7 Int -7
-7 Double -7.0
-7 Nat 0
+5 Integer 5
+5 Int 5
+5 Double 5.0
+5 Nat 5
 12 Integer 0
 12 Int 0
 12 Double 0.0
 12 Nat 0
12  Integer 0
12  Int 0
12  Double 0.0
12  Nat 0
12abc Integer 0
12abc Int 0
12abc Double 0.0
12abc Nat 0
abc Integer 0
abc Int 0
abc Double 0.0
abc Nat 0
 Integer 0
 Int 0
 Double 0.0
 Nat 0
- Integer 0
- Int 0
- Double 0.0
- Nat 0
0x1F Integer 0
0x1F Int 0
0x1F Double 0.0
0x1F Nat 0
3.99 Integer 3
3.99 Int 3
3.99 Double 3.99
3.99 Nat 3
-3.99 Integer -3
-3.99 Int -3
-3.99 Double -3.99
-3.99 Nat 0
1e3 Integer 1000
1e3 Int 1000
1e3 Double 1000.0
1e3 Nat 1000
1.5e2 Integer 150
1.5e2 Int 150
1.5e2 Double 150.0
1.5e2 Nat 150
1_000 Integer 0
1_000 Int 0
1_000 Double 0.0
1_000 Nat 0
007 Integer 7
007 Int 7
007 Double 7.0
007 Nat 7
9007199254740993 Integer 9007199254740993
9007199254740993 Int 9007199254740993
9007199254740993 Double 9.007199254740992e15
9007199254740993 Nat 9007199254740993
123456789012345678 Integer 123456789012345678
123456789012345678 Int 123456789012345678
123456789012345678 Double 1.2345678901234568e17
123456789012345678 Nat 123456789012345678
1.5 Integer 1
1.5 Int 1
1.5 Double 1.5
1.5 Nat 1
-2.5e-3 Integer 0
-2.5e-3 Int 0
-2.5e-3 Double -0.0025
-2.5e-3 Nat 0
.5 Integer 0
.5 Int 0
.5 Double 0.5
.5 Nat 0
5. Integer 5
5. Int 5
5. Double 5.0
5. Nat 5
1e400 Double +inf.0
nan Integer 0
nan Int 0
nan Double 0.0
nan Nat 0
inf Integer 0
inf Int 0
inf Double 0.0
inf Nat 0
+inf.0 Double +inf.0
-inf.0 Double -inf.0
+nan.0 Double +nan.0
NaN Integer 0
NaN Int 0
NaN Double 0.0
NaN Nat 0
1e Integer 0
1e Int 0
1e Double 0.0
1e Nat 0
--3 Integer 0
--3 Int 0
--3 Double 0.0
--3 Nat 0
1/2 Integer 0
1/2 Int 0
1/2 Double 0.5
1/2 Nat 0
#xff Integer 0
#xff Int 0
#xff Double 0.0
#xff Nat 0
1.0e23 Double 1e23
0.1 Integer 0
0.1 Int 0
0.1 Double 0.1
0.1 Nat 0
1 2 Integer 0
1 2 Int 0
1 2 Double 0.0
1 2 Nat 0
é Integer 0
é Int 0
é Double 0.0
é Nat 0
1E3 Integer 1000
1E3 Int 1000
1E3 Double 1000.0
1E3 Nat 1000
1d2 Integer 100
1d2 Int 100
1d2 Double 100.0
1d2 Nat 100
4.9e-324 Integer 0
4.9e-324 Int 0
4.9e-324 Double 5e-324|1
4.9e-324 Nat 0
2.2250738585072011e-308 Integer 0
2.2250738585072011e-308 Int 0
2.2250738585072011e-308 Double 2.225073858507201e-308|52
2.2250738585072011e-308 Nat 0
123456789012345678901234567890 Int -4362896299872285998
123456789012345678901234567890 Double 1.2345678901234568e29
0.30000000000000004 Integer 0
0.30000000000000004 Int 0
0.30000000000000004 Double 0.30000000000000004
0.30000000000000004 Nat 0
1e-400 Integer 0
1e-400 Int 0
1e-400 Double 0.0
1e-400 Nat 0
-0 Integer 0
-0 Int 0
-0 Double 0.0
-0 Nat 0
9223372036854775807 Int 9223372036854775807
9223372036854775807 Double 9.223372036854776e18
9223372036854775808 Int -9223372036854775808
9223372036854775808 Double 9.223372036854776e18
-9223372036854775809 Int 9223372036854775807
-9223372036854775809 Double -9.223372036854776e18
"####,
    );
}

#[test]
fn tuples_nest_and_string_literals_interpolate() {
    assert_prints(
        r####"module Main

name : String
name = "w"

f : (Int, Int, Int) -> Int
f (a, b, c) = a + b * c

g : (Int, Int, Int) -> Int
g (a, rest) = a + fst rest + snd rest

fin : List Nat -> Nat
fin [] = Z
fin (Z :: xs) = fin xs
fin (S (S k) :: xs) = k
fin (n :: _) = n

main : IO ()
main = do
  putStrLn #"raw\n"q\#n!"#
  putStrLn "hi \{name}! \{show 3}"
  putStrLn "\{name}"
  putStrLn """
    a
      b "q" \n c
    \{name} end
    """
  putStrLn #"r \{name} \#{name}"#
  printLn (f (1, 2, 3))
  printLn (f (1, (2, 3)))
  printLn (g (1, 2, 3))
  printLn (fst (MkPair 1 2))
  printLn (case (1, 2, 3) of (x, y) => snd y)
  printLn ((1, 2, 3) == (1, 2, 3))
  printLn (fin [0, 5])
  printLn (fin [1, 5])
  printLn (map S [1, 2])
  printLn (map cast (the (List Int) [1, 2]) == the (List Double) [1.0, 2.0])
  printLn (the (List String) (map cast [1, 2]))
  printLn (cast {to = String} 'x')
  printLn (cast {to = Double} "1.5")
  printLn (cast {to = Int} "12")
  printLn (the Int (cast 'A'))
  printLn (the Char (cast 66))
"####,
        r####"raw\n"q
!
hi w! 3
w
a
  b "q" 
 c
w end
r \{name} w
7
7
6
1
3
True
3
1
[2, 3]
True
["1", "2"]
"x"
1.5
12
65
'B'
"####,
    );
}

#[test]
fn comparisons_follow_the_structure() {
    assert_prints(
        r####"module Main

data T = A (Int, Double) | B (List Nat)

Eq T where
  A x == A y = x == y
  B x == B y = x == y
  _ == _ = False

same : Eq a => a -> a -> Bool
same x y = x == y

main : IO ()
main = do
  printLn ((1, the Double 2.5) == (1, 2.5))
  printLn ((1, 2, 3) == (1, 2, 4))
  printLn ((1, "b") < (1, "a"))
  printLn (compare (1, 2) (1, 3))
  printLn (compare [1, 2] [1])
  printLn ([1, 2] < [1, 3])
  printLn (Just 1 > Nothing)
  printLn (max (Just 1) (Just 2))
  printLn (the (Either Int String) (Left 3) == Left 3)
  printLn (compare (the (Either Int String) (Left 3)) (Right "a"))
  printLn (() == ())
  printLn (compare () ())
  printLn (A (1, 0.0) == A (1, -0.0))
  printLn (B [1, 2] == B [1, 2])
  printLn (same (1, "a") (1, "a"))
  printLn (same [(1, 'a')] [(1, 'b')])
  printLn (max 1 2)
  printLn (min "a" "b")
  printLn (max (the Double 1.5) 2.5)
"####,
        r####"True
False
False
LT
GT
True
True
Just 2
True
LT
True
EQ
True
True
True
False
2
"a"
2.5
"####,
    );
}

#[test]
fn shown_fields_and_locals_follow_the_type() {
    assert_prints(
        r####"module Main

data U = MkU | V Nat
data Lst a = Nl | Cn a (Lst a)

Show U where
  show MkU = "MkU"
  show (V n) = "V " ++ show n

dbl : Int -> Int
dbl x = x * 2

main : IO ()
main = do
  printLn [MkU, V 3, V (S Z)]
  let q = snd (1, the Double 2.5)
  printLn (q * 2)
  let p = printLn
  p 3
  let pq = the (Double -> IO ()) printLn
  pq 2.5
  let u = (1, "x", True)
  printLn (snd u)
  printLn (fst (snd u))
  printLn (map fst [(1, 'a'), (2, 'b')])
  printLn (map snd [(1, 'a'), (2, 'b')])
"####,
        r####"[MkU, V 3, V 1]
5.0
3
2.5
("x", True)
"x"
[1, 2]
['a', 'b']
"####,
    );
}

#[test]
fn operators_follow_the_type_of_the_operands() {
    assert_prints(
        r####"module Main

dbl : Int -> Int
dbl x = x * 2

inc : Int -> Int
inc x = x + 1

infixl 5 |+|
(|+|) : Int -> Int -> Int
a |+| b = a * 10 + b

main : IO ()
main = do
  printLn (the Int 7 `div` 2)
  printLn (div (the Int 7) 2)
  printLn (the Int (-7) `mod` 2)
  printLn (the Int (-7) `mod` (-2))
  printLn ((dbl . inc) 3)
  printLn (map (dbl . inc) [1, 2])
  printLn (length [1, 2])
  printLn (the Int (-7) `div` 2)
  printLn (the Int (-7) `div` (-2))
  printLn (the Int 7 `div` (-2))
  printLn (the Int 7 `mod` (-2))
  printLn (div 7 2, mod (the Integer (-8)) 2)
  printLn (foldl (+) 0 (the (List Double) [1.5, 2]))
  printLn (map (\x => x * 2) (the (List Double) [1.5, 2]))
  printLn (abs (the Double (-1.5)))
  printLn (negate (snd (1, the Double 1.5)))
  printLn (compare 1 2)
"####,
        r####"3
3
1
1
8
[4, 6]
2
-4
4
-3
1
(3, 0)
3.5
[3.0, 4.0]
1.5
-1.5
LT
"####,
    );
}

#[test]
fn length_follows_the_type_of_its_operand() {
    assert_prints(
        r####"module Main

Ints : Type
Ints = List Int

count : List a -> Nat
count xs = length xs

size : String -> Nat
size s = length s

main : IO ()
main = do
  printLn (length (the (List Int) []))
  printLn (length [1])
  printLn (length [1, 2, 3])
  printLn (length ["ab", "c", "", "d"])
  printLn (length "")
  printLn (length "a")
  printLn (length "hello")
  printLn (length (the Ints [4, 5, 6]))
  printLn (count [True])
  printLn (size "abcd")
  printLn (length $ unpack "xyz")
  printLn (map length [[1], [], [1, 2, 3]])
  printLn (map length ["", "abc"])
  printLn (length [1] + length "abc")
"####,
        "0\n1\n3\n4\n0\n1\n5\n3\n1\n4\n3\n[1, 0, 3]\n[0, 3]\n4\n",
    );
}

#[test]
fn what_has_no_lowering_for_its_type_is_an_error() {
    for (decls, body, expected) in [
        (
            "twice : Num a => a -> a\ntwice x = x + x\n",
            "printLn (twice (the Double 1.5))",
            "4:13: `+` is not supported for the type variable `a`",
        ),
        (
            "",
            "printLn ([1, 2] ++ [3])",
            "`++` is not supported for `List Int`",
        ),
        ("", "printLn (reverse [1, 2])", "unresolved name `reverse`"),
        (
            "",
            "printLn (length (Just 1))",
            "5:17: `length` is not supported for `Maybe Int`",
        ),
        (
            "f : a -> Nat\nf x = length x\n",
            "printLn (f 1)",
            "4:7: `length` is not supported for the type variable `a`",
        ),
        ("", "printLn (sum [1, 2])", "unresolved name `sum`"),
        (
            "",
            "printLn (the Int 1 `foo` 2)",
            "5:27: unresolved name `foo`",
        ),
        (
            "",
            "putStrLn \"\\{the Int 3}\"",
            "`interpolate` is not supported for `Int`",
        ),
        (
            "f : a -> String\nf x = \"\\{x}\"\n",
            "putStrLn (f 1)",
            "`interpolate` is not supported for the type variable `a`",
        ),
        (
            "f : Double -> Int\nf 1.5 = 1\nf _ = 0\n",
            "printLn (f 1.5)",
            "this constant is not supported in a pattern",
        ),
        (
            "data D = MkD\n",
            "printLn (the Int (cast MkD))",
            "`cast` from `Main.D` to `Int` is not supported",
        ),
    ] {
        let src = format!("module Main\n\n{decls}\nmain : IO ()\nmain = {body}\n");
        assert_error(&src, expected);
    }
}

#[test]
fn division_by_zero_stops_the_program() {
    let src = "module Main\n\nmain : IO ()\nmain = printLn (the Int 7 `div` 0)\n";
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile");
    assert_e2e_stops_after(&mods, "");
}

#[test]
fn a_module_of_the_standard_namespaces_stops_where_the_type_is_not_known() {
    let lib = "module Data.Lib\n\nexport\ntwice : Num a => a -> a\ntwice x = x + x\n\nexport\none : Int\none = 1\n";
    let main = |e: &str| {
        format!(
            "module Main\n\nimport Data.Lib\n\nmain : IO ()\nmain = do\n  printLn one\n  printLn ({e})\n"
        )
    };
    let compile = |src: &str| {
        compile_program(
            &FRONTEND,
            &[
                (Path::new("Main.idr"), src),
                (Path::new("Data/Lib.idr"), lib),
            ],
        )
        .expect("compile")
    };
    assert_e2e_wasm_and_native(&compile(&main("one + 1")), "1\n2\n");
    assert_e2e_stops_after(
        &compile(&main("twice (the Int 4)")),
        "1\nData.Lib: 5:13: `+` is not supported for the type variable `a`\n",
    );
}
