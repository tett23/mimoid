use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::{BASE_LIBRARY, compile_program};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

fn compile_hs(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile_program")
}

#[test]
fn adr0135_i1_bytestring_char8_and_text_read_and_filepath() {
    let src = r#"
module Main where

import qualified Data.ByteString.Char8 as BC
import Data.Char (isSpace)
import Text.Read (readMaybe)
import System.FilePath ((</>), joinPath, splitDirectories, takeDirectory, takeExtension, takeFileName)

main :: IO ()
main = do
  let emptyLines = BC.lines (BC.pack "")
  let allSpace = BC.all isSpace (BC.pack "  \t")
  let bs = BC.pack "a:1\nb:2"
  let (k, v) = BC.break (== ':') (head (BC.lines bs))
  let rOk = readMaybe "42" :: Maybe Int
  let rFail = readMaybe "abc" :: Maybe Int
  let rTrail = readMaybe "42x" :: Maybe Int
  let p1 = takeDirectory "a"
  let p2 = "a" </> "b"
  let p3 = joinPath (splitDirectories "/usr/local/bin")
  let p4 = takeFileName "dir/file.hs"
  let p5 = takeExtension "dir/file.hs"
  print (length emptyLines)
  print allSpace
  putStrLn (BC.unpack k ++ "|" ++ BC.unpack v)
  print rOk
  print rFail
  print rTrail
  putStrLn p1
  putStrLn p2
  putStrLn p3
  putStrLn p4
  putStrLn p5
"#;
    let mods = compile_hs(src);
    assert_e2e_wasm_and_native(
        &mods,
        "0\nTrue\na|:1\nJust 42\nNothing\nNothing\n.\na/b\n/usr/local/bin\nfile.hs\n.hs\n",
    );
}

#[test]
fn adr0135_i1_sequence_graph_map_and_arrays() {
    let src = r#"
module Main where

import qualified Data.Sequence as Seq
import Data.Foldable (toList)
import Data.Graph (SCC (..), flattenSCCs, stronglyConnComp)
import qualified Data.Map as M
import Data.Array (Array, bounds, elems, listArray, (!))
import qualified Data.Array as A
import Data.Array.Byte (ByteArray, byteArrayFromList, indexByteArray, sizeofByteArray)

describeSCC :: SCC Int -> String
describeSCC (AcyclicSCC v) = "A:" ++ show v
describeSCC (CyclicSCC vs) = "C:" ++ show (length vs)

main :: IO ()
main = do
  let s0 = Seq.empty :: Seq.Seq Int
  let s1 = Seq.fromList [10, 20, 30]
  print (Seq.length s0)
  print (Seq.lookup 0 s0)
  print (Seq.length s1)
  print (Seq.lookup 1 s1)
  print (Seq.lookup 5 s1)
  print (toList (0 Seq.<| (s1 Seq.|> 40)))

  let emptyScc = stronglyConnComp ([] :: [(Int, Int, [Int])])
  let graphScc = stronglyConnComp
        [ (1, 1, [2])
        , (2, 2, [1, 3])
        , (3, 3, [])
        ]
  print (length emptyScc)
  print (map describeSCC graphScc)
  print (flattenSCCs graphScc)

  let m = M.fromList [("a", 1), ("b", 2)]
  let m2 = M.map (+ 10) m
  print (m2 M.! "a")
  print (M.member "b" m2)
  print (M.notMember "z" m2)

  let a0 = listArray (1, 0) [] :: Array Int Int
  let a1 = listArray (0, 0) [99] :: Array Int Int
  print (bounds a0)
  print (elems a0)
  print (bounds a1)
  print (a1 A.! 0)

  let ba0 = byteArrayFromList []
  let ba1 = byteArrayFromList [65, 66]
  print (sizeofByteArray ba0)
  print (sizeofByteArray ba1)
  print (indexByteArray ba1 0)
  print (indexByteArray ba1 1)
"#;
    let mods = compile_hs(src);
    assert_e2e_wasm_and_native(
        &mods,
        "0\nNothing\n3\nJust 20\nNothing\n[0,10,20,30,40]\n0\n[\"A:3\",\"C:2\"]\n[3,1,2]\n11\nTrue\nTrue\n(1,0)\n[]\n(0,0)\n99\n0\n2\n65\n66\n",
    );
}

#[test]
fn adr0135_i1_natural_arithmetic_and_underflow_guard() {
    let ok_src = r#"
module Main where

import Numeric.Natural (Natural)

main :: IO ()
main = do
  let a = 0 :: Natural
  let b = 6 :: Natural
  let c = 7 :: Natural
  print (a + b * c)
  print (b - b)
  print (succ a)
  print (pred b)
"#;
    let mods = compile_hs(ok_src);
    assert_e2e_wasm_and_native(&mods, "42\n0\n1\n5\n");

    let underflow_sub_src = r#"
module Main where

import Numeric.Natural (Natural)

main :: IO ()
main = print ((0 :: Natural) - 1)
"#;
    let trap_mods = compile_hs(underflow_sub_src);
    assert_e2e_wasm_and_native_traps(&trap_mods, "");

    let underflow_lit_src = r#"
module Main where

import Numeric.Natural (Natural)

main :: IO ()
main = print ((-1) :: Natural)
"#;
    let lit_trap_mods = compile_hs(underflow_lit_src);
    assert_e2e_wasm_and_native_traps(&lit_trap_mods, "");
}

#[test]
fn adr0135_i1_text_io_and_system_io_handle() {
    let src = r#"
module Main where

import qualified Data.Text as T
import qualified Data.Text.IO as TIO
import System.IO (Handle, hPutStr, hPutStrLn, stderr, stdout)

writeBoth :: Handle -> Handle -> IO ()
writeBoth out err = do
  hPutStr out "out:"
  TIO.hPutStrLn out (T.pack "ok")
  TIO.hPutStrLn err (T.pack "err:ok")

main :: IO ()
main = do
  writeBoth stdout stderr
  TIO.putStrLn (T.pack "done")
"#;
    let mods = compile_hs(src);
    // The third line goes to the standard error output (ADR 0196).
    assert_e2e_wasm_and_native(&mods, "out:ok\ndone\n");
}

#[test]
fn adr0135_i2_low_level_cbor_direct_and_os_fs_modules_rejected() {
    // ADR 0132 superseded the Cbor.Direct module exclusion, and ADR 0137 superseded the
    // System.Directory / System.IO.Error exclusion; unregistered modules remain rejected.
    let base_mods: BTreeSet<&str> = BASE_LIBRARY.iter().map(|(name, _)| *name).collect();
    for mod_name in ["System.Directory", "System.IO.Error"] {
        assert!(
            base_mods.contains(mod_name),
            "expected {mod_name} to be registered after ADR 0137"
        );
    }
    let src = "module Main where\nimport System.Directory.NonExistent\nmain :: IO ()\nmain = putStrLn \"no\"\n";
    let err = compile_program(&[SourceText::utf8("Main.hs", src)])
        .expect_err("unregistered module must be rejected");
    let msg = format!("{err:?}");
    assert!(
        msg.contains("unknown module"),
        "expected 'unknown module' for System.Directory.NonExistent, got: {msg}"
    );
}

fn collect_hs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_hs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("hs") {
            out.push(path);
        }
    }
}

fn extract_import_module(line: &str) -> Option<String> {
    let rest = line.strip_prefix("import ")?.trim_start();
    let rest = rest.strip_prefix("qualified ").unwrap_or(rest).trim_start();
    let mod_name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
        .collect();
    if mod_name.is_empty() {
        None
    } else {
        Some(mod_name)
    }
}

#[test]
fn adr0135_a2_peg_hs_non_direct_imports_resolved() {
    let base_mods: BTreeSet<&str> = BASE_LIBRARY.iter().map(|(name, _)| *name).collect();
    let peg_hs_root = Path::new("/Users/tett23/repositories/src/github.com/tett23/peg-hs/packages");

    let mut external_imports = BTreeSet::new();
    if peg_hs_root.is_dir() {
        for pkg in ["peg-runtime", "peg-grammar", "peg-codegen", "peg-lsp"] {
            for sub in ["src", "app"] {
                let mut files = Vec::new();
                collect_hs_files(&peg_hs_root.join(pkg).join(sub), &mut files);
                for file in files {
                    if file.ends_with("Cbor/Direct.hs") {
                        continue;
                    }
                    let text = fs::read_to_string(&file).expect("read peg-hs source");
                    for line in text.lines() {
                        if let Some(m) = extract_import_module(line)
                            && !m.starts_with("Peg.")
                        {
                            external_imports.insert(m);
                        }
                    }
                }
            }
        }
        assert!(
            !external_imports.is_empty(),
            "expected non-empty peg-hs external imports"
        );
    } else {
        // Fallback snapshot when sibling peg-hs checkout is absent (e.g. CI).
        for m in [
            "Control.Exception",
            "Control.Monad",
            "Control.Monad.ST",
            "Data.Array.Unboxed",
            "Data.Bits",
            "Data.ByteString",
            "Data.ByteString.Builder",
            "Data.ByteString.Char8",
            "Data.ByteString.Lazy",
            "Data.Char",
            "Data.Either",
            "Data.Graph",
            "Data.IntSet",
            "Data.List",
            "Data.Map",
            "Data.Map.Strict",
            "Data.Maybe",
            "Data.Ord",
            "Data.STRef",
            "Data.Sequence",
            "Data.Set",
            "Data.Text",
            "Data.Text.Array",
            "Data.Text.Encoding",
            "Data.Text.IO",
            "Data.Text.Internal",
            "Data.Text.Lazy",
            "Data.Text.Lazy.Builder",
            "Data.Text.Unsafe",
            "Data.Word",
            "GHC.Exts",
            "GHC.ST",
            "Numeric",
            "Numeric.Natural",
            "Prelude",
            "System.Directory",
            "System.FilePath",
            "System.IO",
            "System.IO.Error",
            "Text.Read",
            "Unsafe.Coerce",
        ] {
            external_imports.insert(m.to_string());
        }
    }

    let missing: Vec<String> = external_imports
        .into_iter()
        .filter(|m| !base_mods.contains(m.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "peg-hs non-Cbor.Direct imports missing from BASE_LIBRARY: {missing:?}"
    );
}
