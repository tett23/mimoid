//! ADR 0211, stage 1: `Control.DeepSeq` from deepseq 1.5.0.0.

use mimoid::{TargetTriple, link_frontend_modules};
use mimoid_hs::program::{check_program, compile_program};
use mimoid_lang_common::cli::{SourceText, compile_to_host_native_exe};
use mimoid_lang_common::harness::{
    assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps, assert_wasip1, fnv1a64,
};

/// `rnf`, its liftings and the functions evaluate the same parts in the same order as GHC
/// 9.10.3 with deepseq 1.5.0.0 does. `order.txt` is the output of GHC.
#[test]
fn adr0211_i3_deepseq_order() {
    let src = include_str!("fixtures/adr0211/Order.hs");
    let expected = include_str!("fixtures/adr0211/order.txt");
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
    assert_wasip1(&mods, expected);
}

fn run_native(src: &str) -> std::process::Output {
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile");
    let program = link_frontend_modules(&mods).expect("link");
    let target = if cfg!(target_os = "macos") {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(target_arch = "aarch64") {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else {
        TargetTriple::X86_64UnknownLinuxGnu
    };
    let exe = std::env::temp_dir().join(format!(
        "mimoid_adr0211_{}_{}",
        std::process::id(),
        fnv1a64(src)
    ));
    compile_to_host_native_exe(&program, target, true, &exe).expect("compile native");
    let out = std::process::Command::new(&exe)
        .output()
        .expect("run native");
    let _ = std::fs::remove_file(&exe);
    out
}

/// `seq` stops at the head, where `rnf` finds the first of the two errors.
#[test]
fn adr0211_i3_rnf_finds_the_first_error() {
    let src = r#"module Main where
import Control.DeepSeq
import Control.Exception
main :: IO ()
main = do
  print ([1, error "zero"] `seq` ())
  r <- try (evaluate (rnf (error "one" :: Int, error "two" :: Int)))
  case r of
    Left (ErrorCall m) -> putStrLn m
    Right () -> putStrLn "evaluated"
"#;
    let out = run_native(src);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "()\none\n", "{out:?}");
}

/// `show` evaluates its argument, also for the types whose text does not depend on the value.
/// The output is that of GHC 9.10.3.
#[test]
fn adr0211_i3_show_evaluates_its_argument() {
    let src = r#"module Main where
import Control.DeepSeq
import Control.Exception
import Data.Void (Void)

attempt :: String -> IO ()
attempt s = do
  r <- try (evaluate (length s))
  case r of
    Left (ErrorCall m) -> putStrLn m
    Right n -> print n

main :: IO ()
main = do
  attempt (show (rnf (error "one" :: Int, error "two" :: Int)))
  attempt (show (error "unit" :: ()))
  attempt (show [(), error "element"])
  attempt (show (error "void" :: Void))
  attempt (show (error "exception" :: SomeException))
  attempt (show (error "async" :: SomeAsyncException))
  attempt (show ((), [()]))
  print (rnf (error "last" :: Int))
"#;
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile");
    assert_e2e_wasm_and_native_traps(&mods, "one\nunit\nelement\nvoid\nexception\nasync\n9\n");
}

/// The instances of the C types come with `Foreign.C.Types`, those of `FunPtr` with the library
/// of the programs that use C (ADR 0184).
#[test]
fn adr0211_i2_deepseq_c_types() {
    let src = r#"module Main where
import Control.DeepSeq
import Foreign.C.Types
import Foreign.Ptr
main :: IO ()
main = do
  print (rnf (CInt 1, CSize 2, CDouble 3.5) `seq` rnf (nullFunPtr :: FunPtr (IO ())) `seq` 'a')
  print (force [CChar 4, 5])
"#;
    let out = run_native(src);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "'a'\n[4,5]\n",
        "{out:?}"
    );
}

/// The list instance is a `foldr`, which needs a stack as deep as the list is long (ADR 0182).
#[test]
fn adr0211_i3_rnf_of_a_long_list() {
    let src = "module Main where\nimport Control.DeepSeq\nmain :: IO ()\n\
               main = print (length $!! [1 .. 1000000 :: Int])\n";
    let out = run_native(src);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1000000\n", "{out:?}");
}

fn compile_error(src: &str) -> String {
    match compile_program(&[SourceText::utf8("Main.hs", src)]) {
        Ok(_) => panic!("compiled:\n{src}"),
        Err(e) => e.to_string(),
    }
}

/// Without `Generic`, `rnf` has no default, so an instance that does not define it is an error
/// instead of a failure at run time. The pragma for it is only read in the base library.
#[test]
fn adr0211_i2_deepseq_generic_empty_instance_is_an_error() {
    for (instance, shown) in [
        ("instance NFData T", "NFData T"),
        ("instance NFData T where", "NFData T"),
        ("instance NFData a => NFData (U a)", "NFData (U a)"),
    ] {
        let e = compile_error(&format!(
            "module Main where\nimport Control.DeepSeq\ndata T = T Int\ndata U a = U a\n\
             {instance}\nmain :: IO ()\nmain = return ()\n"
        ));
        assert!(e.contains(shown), "{instance}: {e}");
        assert!(
            e.contains("does not define 'rnf', which has no default definition"),
            "{instance}: {e}"
        );
    }
    let user = "module Main where\nclass C a where\n  m :: a -> Int\n  \
                {-# MIMOID_REQUIRED m #-}\ninstance C Int\nmain :: IO ()\nmain = return ()\n";
    compile_program(&[SourceText::utf8("Main.hs", user)]).expect("the pragma of a user is skipped");
}

/// The modules a program loads whose names start with `Control.DeepSeq` or `Data.Map`.
fn loaded(imports: &str, value: &str) -> String {
    let src = format!("module Main where\n{imports}\nmain :: IO ()\nmain = print ({value})\n");
    let mods = check_program(&[SourceText::utf8("Main.hs", &src)]).expect("check");
    let mut names: Vec<String> = mods
        .into_iter()
        .map(|(n, _)| n)
        .filter(|n| n.starts_with("Control.DeepSeq") || n.starts_with("Data.Map"))
        .collect();
    names.sort();
    names.join(" ")
}

/// The instance of `Map` is in a module of its own, which is loaded only with both the type and
/// the class.
#[test]
fn adr0211_i4_loaded_modules() {
    let map = "import qualified Data.Map as M";
    let size = "M.size (M.fromList [(1 :: Int, 'a')])";
    assert_eq!(loaded("", "1"), "");
    assert_eq!(
        loaded(map, size),
        "Data.Map Data.Map.Internal Data.Map.Internal.Debug Data.Map.Lazy"
    );
    // `Control.DeepSeq` does not load the containers. `ByteArray` loads `Data.ByteString`.
    assert_eq!(
        loaded("import Control.DeepSeq", "rnf 'a'"),
        "Control.DeepSeq Control.DeepSeq.ByteString Control.DeepSeq.Internal \
         Control.DeepSeq.LazyByteString"
    );
    // `Data.Map.Internal` loads `Data.Set.Internal`, and `Data.Complex` through
    // `Data.Functor.Classes`.
    assert_eq!(
        loaded(
            &format!("{map}\nimport Control.DeepSeq"),
            "rnf (M.fromList [(1 :: Int, 'a')])"
        ),
        "Control.DeepSeq Control.DeepSeq.ByteString Control.DeepSeq.Complex \
         Control.DeepSeq.Internal Control.DeepSeq.LazyByteString Control.DeepSeq.Map \
         Control.DeepSeq.Set Data.Map Data.Map.Internal Data.Map.Internal.Debug Data.Map.Lazy"
    );
}
