//! ADR 0237: a loop that goes through a closure uses no stack.

use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use mimoid_hs::program::{HaskellCompileOptions, compile_program_with_options};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::run_wasm_on_main_thread;

/// Programs that go round a loop a million times, with the output of GHC 9.10.3.
const LOOPS: [(&str, &str, &str); 7] = [
    (
        "maybe",
        r#"module Main where
prev :: Int -> Maybe Int
prev n = if n == 0 then Nothing else Just (n - 1)
count :: Int -> Int -> Int
count acc n = acc `seq` maybe acc (\m -> count (acc + 1) m) (prev n)
main :: IO ()
main = print (count 0 1000000)
"#,
        "1000000\n",
    ),
    (
        "either",
        r#"module Main where
prev :: Int -> Either Int Int
prev n = if n == 0 then Left 0 else Right (n - 1)
count :: Int -> Int -> Int
count acc n = acc `seq` either (\_ -> acc) (\m -> count (acc + 1) m) (prev n)
main :: IO ()
main = print (count 0 1000000)
"#,
        "1000000\n",
    ),
    (
        "do in Either",
        r#"module Main where
prev :: Int -> Either Int Int
prev n = if n < 0 then Left 0 else Right (n - 1)
go :: Int -> Int -> Either Int Int
go acc n = if n == 0 then Right acc else do
  m <- prev n
  go (acc + 1) m
main :: IO ()
main = print (either id id (go 0 1000000))
"#,
        "1000000\n",
    ),
    (
        "mapM_",
        r#"module Main where
main :: IO ()
main = mapM_ (\i -> if i == 1000000 then print i else return ()) [1 .. 1000000 :: Int]
"#,
        "1000000\n",
    ),
    (
        "a state monad",
        r#"module Main where
newtype S a = S (Int -> (a, Int))
run :: S a -> Int -> (a, Int)
run (S f) = f
bind :: S a -> (a -> S b) -> S b
bind (S f) k = S (\s -> case f s of (a, s2) -> run (k a) s2)
tick :: S ()
tick = S (\s -> let t = s + 1 in t `seq` ((), t))
loop :: Int -> S ()
loop n = if n == 0 then S (\s -> ((), s)) else bind tick (\_ -> loop (n - 1))
main :: IO ()
main = print (snd (run (loop 1000000) 0))
"#,
        "1000000\n",
    ),
    (
        "IO",
        r#"module Main where
loop :: Int -> Int -> IO Int
loop acc n = acc `seq` if n == 0 then return acc else do { x <- return (acc + 1); loop x (n - 1) }
main :: IO ()
main = loop 0 1000000 >>= print
"#,
        "1000000\n",
    ),
    (
        "a parser that looks at the result",
        r#"module Main where
data R a = Ok a Int | Fail
newtype P a = P (Int -> R a)
run :: P a -> Int -> R a
run (P f) = f
item :: P Int
item = P (\s -> if s < 1000000 then Ok 1 (s + 1) else Fail)
manyT :: Int -> P Int
manyT acc = acc `seq` P (\s -> case run item s of { Ok x t -> run (manyT (acc + x)) t; Fail -> Ok acc s })
main :: IO ()
main = case run (manyT 0) 0 of { Ok a _ -> print a; Fail -> putStrLn "fail" }
"#,
        "1000000\n",
    ),
];

/// Runs on the default stack of Node.js.
#[test]
fn adr0237_i1_loops_do_not_use_stack() {
    for (name, src, expected) in LOOPS {
        let out = compile_program_with_options(
            &[SourceText::utf8("Main.hs", src)],
            &HaskellCompileOptions::default(),
        )
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let opts = CompileOptions {
            target: TargetTriple::Wasm32UnknownUnknown,
            emit: EmitKind::StaticLib,
            ..CompileOptions::default()
        };
        let wasm = compile_frontend_core(&out.core, &opts).expect("compile to wasm");
        let run = run_wasm_on_main_thread(&wasm.artifact, &[]);
        assert!(
            run.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&run.stdout), expected, "{name}");
    }
}
