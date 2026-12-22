//! ADR 0169: `Float` is a binary32 type of its own. The expected output is that of GHC 9.14.1.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{CompileOptions, TargetTriple, compile_frontend_core, link_frontend_modules};
use mimoid_hs::program::{HaskellCompileOptions, compile_program, compile_program_with_options};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::fs;
use std::process::Command;

/// Runs a `wasm32-wasip1` module, which prints through `golem_host.rt_putstr`.
const RUN_WASIP1: &str = r#"
import fs from 'node:fs';
const module = new WebAssembly.Module(fs.readFileSync(process.argv[2]));
const imports = {};
for (const { module: from, name } of WebAssembly.Module.imports(module)) {
  (imports[from] ??= {})[name] = () => { throw new Error(`${from}.${name}`); };
}
let memory;
imports.golem_host.rt_putstr = (ptr) => {
  const at = Number(ptr & 0xffffffffn);
  if (at) {
    const len = new DataView(memory.buffer).getUint32(at + 8, true);
    process.stdout.write(new Uint8Array(memory.buffer, at + 16, len).slice());
  }
  return 0n;
};
const { exports } = new WebAssembly.Instance(module, imports);
memory = exports.memory;
exports.mimoid_entry();
"#;

fn wasip1_output(mods: &[FrontendCoreModule]) -> String {
    let linked = link_frontend_modules(mods).expect("link");
    let options = CompileOptions {
        optimize: true,
        target: TargetTriple::Wasm32Wasip1,
        ..CompileOptions::default()
    };
    let out = compile_frontend_core(&linked, &options).expect("compile to wasm32-wasip1");
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("test").replace("::", "_");
    let dir = std::env::temp_dir().join(format!("mimoid_{name}_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("temp dir");
    fs::write(dir.join("main.wasm"), &out.artifact).expect("write wasm");
    fs::write(dir.join("run.mjs"), RUN_WASIP1).expect("write run.mjs");
    let run = Command::new("node")
        .arg(dir.join("run.mjs"))
        .arg(dir.join("main.wasm"))
        .output()
        .expect("run node");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        run.status.success(),
        "wasm32-wasip1: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    String::from_utf8(run.stdout).expect("utf8")
}

fn assert_output(src: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
    assert_eq!(wasip1_output(&mods), expected, "wasm32-wasip1");
}

#[test]
fn adr0169_i1_float_operations_round_once() {
    assert_output(
        r#"module Main where

d :: Float -> Double
d = realToFrac

pow2 :: Int -> Float
pow2 k = if k == 0 then 1 else if k > 0 then 2 * pow2 (k - 1) else 0.5 * pow2 (k + 1)

next :: Int -> Int
next s = (s * 1103515245 + 12345) `mod` 2147483648

-- A binary32 value with a full significand and an exponent in -40 .. 39.
mk :: Int -> Float
mk s = fromIntegral (s `div` 128 - 8388608) * pow2 (next s `div` 1024 `mod` 80 - 40)

hash :: Int -> String -> Int
hash h [] = h
hash h (c:cs) = h `seq` hash ((h * 131 + fromEnum c) `mod` 1000000007) cs

ops :: Float -> Float -> [Float]
ops a b = [a + b, a - b, a * b, a / b, sqrt (abs a), negate a, fromIntegral (0 :: Int) - b]

run :: Int -> Int -> Int -> Int
run n s h =
  if n == 0 then h else h `seq`
   (
    let s1 = next s
        s2 = next s1
    in run (n - 1) s2 (foldl (\x r -> hash x (show (d r))) h (ops (mk s1) (mk s2))))

viaInt :: Int -> Float
viaInt = fromIntegral

poly :: Fractional a => a -> a
poly x = x + 0.1

f :: Float -> Int
f 0.1 = 1
f 16777217 = 2
f (-2.5) = 3
f 1.000000059604644776257986737988403547205962240695953369140625 = 4
f _ = 0

viaCase :: Float -> Int
viaCase x = case x of
  0.3 -> 1
  -7 -> 2
  _ -> 0

main :: IO ()
main = do
  print (d (16777216 + 1))
  print [d (0.1 + 0.2), d (0.1 * 0.1), d (1 / 3), d (sqrt 2), d (1 - 0.9)]
  print (viaInt 9007199791611905 == 9007200328482816, d (viaInt 9007199791611905))
  print (map (d . viaInt) [16777217, 16777219, -16777217, -16777219, 33554434, 33554438])
  print (map (d . viaInt) [-9007199791611905, 9007199791611904, 9007199254740993, 4611686293305294848])
  print (map (d . viaInt) [4611686293305294849, -4611686293305294849, 9223372036854775807, -9223372036854775807 - 1])
  print (map (d . viaInt) [9223371761976868864, 9223371761976868863, 9223371761976868865, -9223371761976868864])
  print [d 9007199791611905, d 16777217, d (-16777219), d 9223371761976868863]
  print [d 0.1, d (-0.1), d 3.4028235e38, d 1.0e-45, d 1.17549435e-38, d 123456.789]
  print (d 1.000000059604644776257986737988403547205962240695953369140625)
  print (1.000000059604644776257986737988403547205962240695953369140625 == (1 + pow2 (-23) :: Float))
  print [d (pow2 (-100) * pow2 (-49)), d (pow2 (-100) * pow2 (-50)), d (3 * pow2 (-149) / 2), d (5 * pow2 (-149) / 2)]
  print [1 / 0 :: Float, -1 / 0 :: Float, 0 / 0 :: Float, 3.0e38 * 10 :: Float]
  print (d (poly 0.2))
  print (map f [0.1, 16777216, -2.5, 1 + pow2 (-23), 1, 0.2], map viaCase [0.3, -7, 7])
  print (abs (-1.5) :: Float, signum (-1.5) :: Float, signum 3 :: Float)
  print (compare (0.1 :: Float) 0.2, max 1 (2 :: Float))
  print (run 300 1 7)
"#,
        r#"1.6777216e7
[0.30000001192092896,1.0000000707805157e-2,0.3333333432674408,1.4142135381698608,0.10000002384185791]
(True,9.007200328482816e15)
[1.6777216e7,1.677722e7,-1.6777216e7,-1.677722e7,3.3554432e7,3.355444e7]
[-9.007200328482816e15,9.007199254740992e15,9.007199254740992e15,4.611686018427388e18]
[4.611686568183202e18,-4.611686568183202e18,9.223372036854776e18,-9.223372036854776e18]
[9.223372036854776e18,9.223371487098962e18,9.223372036854776e18,-9.223372036854776e18]
[9.007200328482816e15,1.6777216e7,-1.677722e7,9.223371487098962e18]
[0.10000000149011612,-0.10000000149011612,3.4028234663852886e38,1.401298464324817e-45,1.1754943508222875e-38,123456.7890625]
1.0000001192092896
True
[1.401298464324817e-45,0.0,2.802596928649634e-45,2.802596928649634e-45]
[Infinity,-Infinity,NaN,Infinity]
0.30000001192092896
([1,2,3,4,0,0],[1,2,0])
(1.5,-1.0,1.0)
(LT,2.0)
71139222
"#,
    );
}

#[test]
fn adr0169_i2_show_matches_ghc() {
    assert_output(
        r#"module Main where

pow2 :: Int -> Float
pow2 k = if k == 0 then 1 else if k > 0 then 2 * pow2 (k - 1) else 0.5 * pow2 (k + 1)

next :: Int -> Int
next s = (s * 1103515245 + 12345) `mod` 2147483648

mk :: Int -> Float
mk s = fromIntegral (s `div` 128) * pow2 (next s `div` 1024 `mod` 250 - 149)

hash :: Int -> String -> Int
hash h [] = h
hash h (c:cs) = h `seq` hash ((h * 131 + fromEnum c) `mod` 1000000007) cs

run :: Int -> Int -> Int -> Int
run n s h = if n == 0 then h else h `seq` run (n - 1) (next s) (hash h (show (mk s)))

main :: IO ()
main = do
  print [0.1 :: Float, 0.2 + 0.1 :: Float, 16777216 + 1 :: Float, 1 / 3 :: Float, 2 / 3 :: Float]
  print [0, 1, 1.5, 100, 9999999, 1.0e7, 12345678, 0.1, 9.999999e-2, 1.0e-2, 123456.789 :: Float]
  print [1.0e-45, 1.1754942e-38, 1.17549435e-38, 3.4028235e38, 1.0e23, 8.5899346e9, 3.3554432e7 :: Float]
  print (map pow2 [-149, -140, -127, -126, -125, -24, -1, 0, 1, 23, 24, 25, 63, 64, 100, 127])
  print (map (\k -> pow2 k * 1.9999999) [-126, -10, 0, 23, 24, 100])
  print [1 / 0 :: Float, -1 / 0 :: Float, 0 / 0 :: Float, -0.0 :: Float]
  print (Just (-2.5 :: Float), [Just (2.5 :: Float)], (-1.0e-2) :: Float)
  putStrLn (showsPrec 7 (-1 :: Float) "" ++ showsPrec 6 (-1 :: Float) "")
  print (run 400 1 7)
  print (read "2.5" :: Float, read "-0.1" :: Float, read "12" :: Float)
"#,
        r#"[0.1,0.3,1.6777216e7,0.33333334,0.6666667]
[0.0,1.0,1.5,100.0,9999999.0,1.0e7,1.2345678e7,0.1,9.999999e-2,1.0e-2,123456.79]
[1.0e-45,1.1754942e-38,1.1754944e-38,3.4028235e38,1.0e23,8.589935e9,3.3554432e7]
[1.0e-45,7.17e-43,5.877472e-39,1.1754944e-38,2.3509887e-38,5.9604645e-8,0.5,1.0,2.0,8388608.0,1.6777216e7,3.3554432e7,9.223372e18,1.8446744e19,1.2676506e30,1.7014118e38]
[2.3509886e-38,1.9531249e-3,1.9999999,1.6777215e7,3.355443e7,2.535301e30]
[Infinity,-Infinity,NaN,-0.0]
(Just (-2.5),[Just 2.5],-1.0e-2)
(-1.0)-1.0
259710775
(2.5,-0.1,12.0)
"#,
    );
}

#[test]
fn adr0169_i3_real_to_frac() {
    assert_output(
        r#"module Main where

toD :: Float -> Double
toD = realToFrac

toF :: Double -> Float
toF = realToFrac

main :: IO ()
main = do
  print (realToFrac (0.1 :: Float) :: Double)
  print (map toD [0, 1, 0.3, 3.4028235e38, 1.0e-45, 1.1754942e-38, -2.7182817])
  print (map (toD . toF) [0.1, 1.0000000596046448, 1.0000000596046450, 1.0000001788139343, 16777217, 1.0e-45, 7.0e-46, 3.4028235e38])
  print (map (\x -> toF (toD x) == x) [0.1, 0.7, 1.0e-45, 3.4028235e38, 16777215])
  print (realToFrac (3 :: Int) :: Float, realToFrac (0.1 :: Float) :: Float)
  print (toRational (0.5 :: Float) == 0.5, fromRational 0.1 == (0.1 :: Float))
"#,
        r#"0.10000000149011612
[0.0,1.0,0.30000001192092896,3.4028234663852886e38,1.401298464324817e-45,1.1754942106924411e-38,-2.7182817459106445]
[0.10000000149011612,1.0,1.0000001192092896,1.000000238418579,1.6777216e7,1.401298464324817e-45,0.0,3.4028234663852886e38]
[True,True,True,True,True]
(3.0,0.1)
(True,True)
"#,
    );
}

/// The exported names of a module, with their types.
fn exports(src: &str) -> Vec<(String, String)> {
    compile_program_with_options(
        &[SourceText::utf8("M.hs", src)],
        &HaskellCompileOptions::default(),
    )
    .expect("compile")
    .interface
    .exports
    .iter()
    .map(|e| (e.name.clone(), format!("{:?}", e.scheme)))
    .collect()
}

#[test]
fn adr0169_i4_interface_distinguishes_float_and_double() {
    assert_output(
        r#"module Main where

class C a where
  name :: a -> String

instance C Float where
  name x = "Float " ++ show x

instance C Double where
  name x = "Double " ++ show x

main :: IO ()
main = do
  putStrLn (name (0.1 + 0.2 :: Float))
  putStrLn (name (0.1 + 0.2 :: Double))
  putStrLn (name (realToFrac (0.1 :: Float) :: Double))
"#,
        r#"Float 0.3
Double 0.30000000000000004
Double 0.10000000149011612
"#,
    );

    let sigs = exports(
        "module M (f, g, h) where\ntype F = Float\nf :: Float -> Double\nf = realToFrac\ng :: Double -> Float\ng = realToFrac\nh :: F\nh = 1\n",
    );
    let order = |name: &str| {
        let ty = &sigs.iter().find(|(n, _)| n == name).expect("export").1;
        (ty.find("Prelude.Float"), ty.find("Prelude.Double"))
    };
    assert!(
        matches!(order("f"), (Some(a), Some(r)) if a < r),
        "{sigs:?}"
    );
    assert!(
        matches!(order("g"), (Some(r), Some(a)) if a < r),
        "{sigs:?}"
    );
    assert!(matches!(order("h"), (Some(_), None)), "{sigs:?}");

    let mixed = "module Main where\nadd :: Float -> Double -> Double\nadd x y = x + y\nmain :: IO ()\nmain = print (add 1 2)\n";
    compile_program(&[SourceText::utf8("Main.hs", mixed)]).expect_err("a Float is not a Double");
}

#[test]
fn adr0169_i5_programs_without_float_are_unchanged() {
    assert_output(
        r#"module Main where

half :: Fractional a => a -> a
half x = x * 0.5

g :: Double -> Int
g 0.1 = 1
g 2 = 2
g _ = 0

main :: IO ()
main = do
  print (0.1 + 0.2 :: Double, 1 / 3 :: Double, half 3.0 :: Double)
  print (0.1 + 0.2, sqrt 2.0, 2.0 ** 3.0)
  print [5.0e-324, 1.7976931348623157e308, 2.2250738585072014e-308, 1.0e7, 9999999.0, 0.1, 1.0e-2 :: Double]
  print (map g [0.1, 2, 3])
  print [round 2.5 :: Int, round (3.5 :: Double) :: Int, round (7 / 2) :: Int, round (-0.5 :: Double) :: Int]
  print [isNaN (0 / 0 :: Double), isInfinite (1 / 0 :: Double), isNegativeZero (-0.0 :: Double), isNaN 1.0]
  print (fromIntegral (9007199254740993 :: Int) :: Double, realToFrac (3 :: Int) :: Double)
  print (read "2.5" :: Double, truncateTwice 3.75)
  where truncateTwice x = round (x * 2 :: Double) :: Int
"#,
        r#"(0.30000000000000004,0.3333333333333333,1.5)
(0.30000000000000004,1.4142135623730951,8.0)
[5.0e-324,1.7976931348623157e308,2.2250738585072014e-308,1.0e7,9999999.0,0.1,1.0e-2]
[1,2,0]
[2,4,4,0]
[True,True,True,False]
(9.007199254740992e15,3.0)
(2.5,8)
"#,
    );
}

#[test]
fn adr0169_i6_round_half_to_even() {
    assert_output(
        r#"module Main where

rf :: Float -> Int
rf = round

rd :: Double -> Int
rd = round

main :: IO ()
main = do
  print (round (2.5 :: Double) :: Int, round (2.5 :: Float) :: Int)
  print (round (3.5 :: Float) :: Int, round (-2.5 :: Float) :: Int)
  print (map rf [0, 0.5, 1.5, -0.5, -1.5, -3.5, 0.49999997, 0.50000006, 2.4999998, 2.5000002, 8388607.5, 8388606.5])
  print (map rf [16777216, -16777216, 9.223371e18, -9.223372e18, 1.0e-45, 1.0e10])
  print (map rd [0, 0.5, 1.5, -0.5, -1.5, -3.5, 0.49999999999999994, 0.5000000000000001, 4503599627370495.5, 4503599627370494.5])
  print (map rd [9007199254740992, 9.223372036854775e18, -9.223372036854775e18, 5.0e-324])
"#,
        r#"(2,2)
(4,-2)
[0,0,2,0,-2,-4,0,1,2,3,8388608,8388606]
[16777216,-16777216,9223370937343148032,-9223372036854775808,0,10000000000]
[0,0,2,0,-2,-4,0,1,4503599627370496,4503599627370494]
[9007199254740992,9223372036854774784,-9223372036854774784,0]
"#,
    );
}

#[test]
fn adr0169_i7_classify_float_and_double() {
    assert_output(
        r#"module Main where

classify :: RealFloat a => a -> (Bool, Bool, Bool)
classify x = (isNaN x, isInfinite x, isNegativeZero x)

twice :: RealFloat a => a -> a
twice x = if isNaN x || x < 0 then 0 else sqrt x + realToFrac x

main :: IO ()
main = do
  print (map classify [0 / 0, 1 / 0, -1 / 0, -0.0, 0.0, 1.0, -1.0 :: Float])
  print (map classify [3.4028235e38, -3.4028235e38, 1.0e-45, -1.0e-45, 1.1754942e-38 :: Float])
  print (map classify [0 / 0, 1 / 0, -1 / 0, -0.0, 0.0, 1.0, -1.0 :: Double])
  print (map classify [1.7976931348623157e308, -1.7976931348623157e308, 5.0e-324, -5.0e-324, 2.225073858507201e-308 :: Double])
  print (isNaN (sqrt (-1) :: Float), isInfinite (3.0e38 * 10 :: Float), isNegativeZero (-1.0e-45 / 2 :: Float))
  print (twice (4 :: Float), twice (4 :: Double))
"#,
        r#"[(True,False,False),(False,True,False),(False,True,False),(False,False,True),(False,False,False),(False,False,False),(False,False,False)]
[(False,False,False),(False,False,False),(False,False,False),(False,False,False),(False,False,False)]
[(True,False,False),(False,True,False),(False,True,False),(False,False,True),(False,False,False),(False,False,False),(False,False,False)]
[(False,False,False),(False,False,False),(False,False,False),(False,False,False),(False,False,False)]
(True,True,True)
(6.0,6.0)
"#,
    );
}
