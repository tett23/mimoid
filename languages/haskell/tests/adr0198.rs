//! Root ADR 0198: a Haskell `ByteString` is a part of a byte string. The files in
//! `fixtures/adr0198` have the output of GHC 9.10.3 (text 2.1.3, bytestring 0.12.2.0).
#![cfg(feature = "peghs")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::{
    HaskellCompileOptions, compile_base_library_module_with_parser_and_options, compile_program,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_wasip1};
use mimoid_lang_common::peghs::PeghsGrammar;

fn fixture(name: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/adr0198");
    std::fs::read_to_string(dir.join(name)).unwrap()
}

fn source(text: &str) -> [SourceText; 1] {
    [SourceText::utf8("Main.hs", text)]
}

/// Checks the output on wasm32-unknown-unknown, natively, and on wasm32-wasip1 (A3).
fn same_everywhere(mods: &[FrontendCoreModule], expected: &str) {
    assert_e2e_wasm_and_native(mods, expected);
    assert_wasip1(mods, expected);
}

#[test]
fn adr0198_i3_slice_bounds() {
    let mods = compile_program(&source(&fixture("slices.hs"))).expect("compile Haskell");
    same_everywhere(&mods, &fixture("slices.txt"));
}

/// Runs a program with `foreign` declarations.
fn run_with_c(name: &str, text: &str) -> String {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("mimoid_adr0198_{}_{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (hs, exe) = (dir.join("Main.hs"), dir.join("main"));
    std::fs::write(&hs, text).unwrap();
    let built = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .arg(&hs)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let out = Command::new(&exe).output().unwrap();
    let _ = std::fs::remove_dir_all(dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn adr0198_i3_addresses_of_haskell_and_of_c() {
    assert_eq!(run_with_c("raw", &fixture("raw.hs")), fixture("raw.txt"));
}

/// A byte string of C memory has its own bytes. GHC would show the change.
#[test]
fn adr0198_i3_c_memory_is_copied() {
    let text = r#"
module Main where
import Data.ByteString ()
import Data.ByteString.Internal (ByteString (..))
import Data.Word (Word8)
import Foreign.C.Types (CSize (..))
import Foreign.ForeignPtr (newForeignPtr_)
import Foreign.Ptr (Ptr)
import Foreign.Storable (pokeByteOff)
foreign import ccall unsafe "stdlib.h malloc" c_malloc :: CSize -> IO (Ptr Word8)
main :: IO ()
main = do
  p <- c_malloc 2
  pokeByteOff p 0 (65 :: Word8)
  pokeByteOff p 1 (66 :: Word8)
  fp <- newForeignPtr_ p
  let b = BS fp 2
  b `seq` pokeByteOff p 0 (90 :: Word8)
  print b
"#;
    assert_eq!(run_with_c("copied", text), "\"AB\"\n");
}

fn peghs_cbor_parser(grammar_src: &str, source: &str) -> Result<Vec<u8>, String> {
    static GRAMMAR: OnceLock<PeghsGrammar> = OnceLock::new();
    let g = if let Some(g) = GRAMMAR.get() {
        g
    } else {
        let loaded = PeghsGrammar::load(grammar_src, None)?;
        let _ = GRAMMAR.set(loaded);
        GRAMMAR
            .get()
            .ok_or_else(|| "failed to cache PeghsGrammar".to_owned())?
    };
    let (rc, bytes) = g.parse_raw_cbor_cst_bytes(source.as_bytes())?;
    if rc != 0 {
        return Err(format!("libpeghs parse failed with rc={rc}"));
    }
    Ok(bytes)
}

#[test]
fn adr0198_i9_only_the_library_sees_the_parts() {
    for (import, name) in [
        ("Data.ByteString.Internal (Bytes)", "Bytes"),
        (
            "Data.ByteString.Internal (ByteString (BytesSlice))",
            "ByteString(BytesSlice)",
        ),
        ("Data.ByteString.Internal (toHostBytes)", "toHostBytes"),
        ("Data.Text.Array (bytesOfArray)", "bytesOfArray"),
    ] {
        let text = format!("module Main where\nimport {import}\nmain :: IO ()\nmain = return ()\n");
        let error = compile_program(&source(&text)).expect_err(import);
        assert!(
            error.contains(&format!("does not export '{name}'")),
            "{error}"
        );
    }
    let hidden = "module Main where\nimport Data.ByteString.Internal\nmain :: IO ()\n\
                  main = print (case empty of BytesSlice _ _ n -> n)\n";
    assert!(compile_program(&source(hidden)).is_err());

    let out = compile_base_library_module_with_parser_and_options(
        "Data.ByteString.Internal",
        &HaskellCompileOptions::default(),
        &peghs_cbor_parser,
    )
    .expect("compile the library module");
    assert!(
        out.interface
            .exports
            .iter()
            .all(|e| e.name != "toHostBytes")
    );
    let bytes = out
        .interface
        .data_types
        .iter()
        .find(|d| d.name == "ByteString")
        .unwrap();
    assert!(bytes.constructors.iter().all(|c| c.name != "BytesSlice"));
}
