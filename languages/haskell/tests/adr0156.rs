use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use mimoid_hs::program::{
    HaskellCompileOptions, compile_program_with_exports, compile_program_with_options,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::fs;
use std::process::Command;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn host_native_target() -> Option<TargetTriple> {
    Some(TargetTriple::Aarch64AppleDarwin)
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
fn host_native_target() -> Option<TargetTriple> {
    Some(TargetTriple::Aarch64UnknownLinuxGnu)
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn host_native_target() -> Option<TargetTriple> {
    Some(TargetTriple::X86_64UnknownLinuxGnu)
}

#[cfg(not(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_arch = "aarch64"),
    all(target_os = "linux", target_arch = "x86_64")
)))]
fn host_native_target() -> Option<TargetTriple> {
    None
}

fn hs_src(name: &str, code: &str) -> SourceText {
    SourceText::utf8(name, code)
}

fn native_opts(target: TargetTriple) -> CompileOptions {
    let mut opts = CompileOptions::for_embedding();
    opts.target = target;
    opts.emit = EmitKind::StaticLib;
    opts
}

fn run_native_c(lib_bytes: &[u8], c_src: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("mimoid_hs_adr0156_{tag}_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    let lib_path = dir.join("libprog.a");
    let c_path = dir.join("driver.c");
    let exe_path = dir.join("runner");
    fs::write(&lib_path, lib_bytes).expect("write lib");
    fs::write(&c_path, c_src).expect("write c");

    let cc_out = Command::new("cc")
        .arg("-O2")
        .arg("-pthread")
        .arg(&c_path)
        .arg(&lib_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("invoke cc");
    assert!(
        cc_out.status.success(),
        "cc failed ({tag}): {}",
        String::from_utf8_lossy(&cc_out.stderr)
    );
    let run_out = Command::new(&exe_path).output().expect("run native");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        run_out.status.success(),
        "native failed ({tag}): status={:?}, stdout={}, stderr={}",
        run_out.status.code(),
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
    String::from_utf8_lossy(&run_out.stdout).into_owned()
}

fn has_func(core: &FrontendCoreModule, name: &str) -> bool {
    core.funcs.iter().any(|f| f.name == name)
}

#[test]
fn adr0156_i1_exported_fn_symbols_are_qualified() {
    let src = hs_src(
        "Main.hs",
        r#"{-# LANGUAGE PatternSynonyms #-}
module Main (pubFn, patBind, Rec(..), Box(Box, BoxRec, boxField), main) where

data Rec = Rec { recField :: Int }

data Box = Box Int

pattern PairSyn :: a -> b -> (a, b)
pattern PairSyn x y = (x, y)

pattern BoxRec :: Int -> Box
pattern BoxRec { boxField } = Box boxField

pubFn :: Int -> Int
pubFn x = privFn x + 1

privFn :: Int -> Int
privFn x = x * 2

patBind :: Int
(patBind, _) = (42, 0)

main :: IO ()
main = print (pubFn patBind + recField (Rec 3) + boxField (BoxRec { boxField = 4 }) + fst (PairSyn 1 2))
"#,
    );
    let out = compile_program_with_options(&[src], &HaskellCompileOptions::default())
        .expect("compile_program_with_options should succeed");

    for raw in ["pubFn", "privFn", "patBind", "recField", "boxField", "main"] {
        let qualified = format!("Main__{raw}");
        assert!(
            has_func(&out.core, &qualified),
            "expected qualified func {qualified} in core.funcs"
        );
        assert!(
            !has_func(&out.core, raw),
            "unexpected unqualified func {raw} in core.funcs"
        );
    }

    assert!(
        has_func(&out.core, "Main__BoxRec"),
        "expected qualified pattern synonym builder Main__BoxRec in core.funcs"
    );
    assert!(
        !has_func(&out.core, "BoxRec"),
        "unexpected unqualified pattern synonym builder BoxRec in core.funcs"
    );

    for raw in ["pubFn", "patBind", "recField", "boxField"] {
        let sig = out
            .interface
            .exports
            .iter()
            .find(|e| e.name == raw)
            .unwrap_or_else(|| panic!("missing export {raw} in HaskellInterface"));
        assert_eq!(
            sig.core_symbol,
            format!("Main__{raw}"),
            "expected HaskellInterface core_symbol for {raw} to be qualified"
        );
    }
}

#[test]
fn adr0156_i2_a2_same_name_exports_do_not_collide() {
    let mod_a = hs_src(
        "ModA.hs",
        r#"{-# LANGUAGE PatternSynonyms #-}
module ModA (renderJson, parse, ItemA(ItemA, tag, Wrap)) where

data ItemA = ItemA { tag :: Int }

pattern Wrap :: Int -> ItemA
pattern Wrap n = ItemA n

renderJson :: Int -> String
renderJson n = "A:" ++ show (n + 10)

parse :: String -> Int
parse s = length s + 100
"#,
    );
    let mod_b = hs_src(
        "ModB.hs",
        r#"{-# LANGUAGE PatternSynonyms #-}
module ModB (renderJson, parse, ItemB(ItemB, tag, Wrap)) where

data ItemB = ItemB { tag :: String }

pattern Wrap :: String -> ItemB
pattern Wrap s = ItemB s

renderJson :: String -> String
renderJson s = "B:" ++ s

parse :: Int -> Int
parse n = n * 7 + 3
"#,
    );
    let main_hs = hs_src(
        "Main.hs",
        r#"{-# LANGUAGE PatternSynonyms #-}
module Main where

import qualified ModA as A
import qualified ModB as B

main :: IO ()
main = do
  putStrLn (A.renderJson 5)
  putStrLn (B.renderJson "hi")
  print (A.parse "abcd")
  print (B.parse 6)
  print (A.tag (A.Wrap 9))
  putStrLn (B.tag (B.Wrap "ok"))
"#,
    );
    let mods = compile_program_with_exports(&[main_hs, mod_a, mod_b], &[])
        .expect("compile multi-module program should succeed");
    let core = &mods[0];
    for expected in [
        "ModA__renderJson",
        "ModB__renderJson",
        "ModA__parse",
        "ModB__parse",
        "ModA__tag",
        "ModB__tag",
        "ModA__Wrap",
        "ModB__Wrap",
    ] {
        assert!(
            has_func(core, expected),
            "expected {expected} in core.funcs"
        );
    }
    for unexpected in ["renderJson", "parse", "tag", "Wrap"] {
        assert!(
            !has_func(core, unexpected),
            "unexpected unqualified {unexpected} in core.funcs"
        );
    }
    assert_e2e_wasm_and_native(&mods, "A:15\nB:hi\n104\n45\n9\nok\n");
}

#[test]
fn adr0156_i3_empty_exports_applies_signature_wrapper() {
    let Some(target) = host_native_target() else {
        return;
    };
    let mod_a = hs_src(
        "ModA.hs",
        r#"module ModA (lazyVal, pointFreeAdd) where

lazyVal :: Int -> Int
lazyVal x =
  let y = x * 3 + 7
   in y

pointFreeAdd :: Int -> Int -> Int
pointFreeAdd = (+)
"#,
    );
    let mod_b = hs_src(
        "ModB.hs",
        r#"module ModB (lazyVal) where

lazyVal :: Int -> Int
lazyVal x =
  let y = x * 5 + 11
   in y
"#,
    );
    let main_hs = hs_src(
        "Main.hs",
        r#"module Main (entry) where

import qualified ModA as A
import qualified ModB as B

entry :: Int -> Int
entry x = A.lazyVal x + B.lazyVal x
"#,
    );
    let mods = compile_program_with_exports(&[main_hs, mod_a, mod_b], &[])
        .expect("compile with empty exports");
    let core = &mods[0];
    let pf = core
        .funcs
        .iter()
        .find(|f| f.name == "ModA__pointFreeAdd")
        .expect("ModA__pointFreeAdd wrapper should exist");
    assert_eq!(
        pf.params.len(),
        2,
        "apply_exports should eta-expand ModA__pointFreeAdd to its signature arity"
    );

    let out = compile_frontend_core(core, &native_opts(target)).expect("compile native");
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
#define TAG_THUNK 0x54484e4bu
extern int64_t ModA__lazyVal(int64_t x);
extern int64_t ModB__lazyVal(int64_t x);
extern int64_t ModA__pointFreeAdd(int64_t x, int64_t y);

static int is_thunk(int64_t v) {
    if (v > 0xFFF && (v & 7) == 0) {
        return ((uint32_t *)(uintptr_t)v)[1] == TAG_THUNK;
    }
    return 0;
}

int main(void) {
    int64_t a = ModA__lazyVal((10LL << 1) | 1LL);
    int64_t b = ModB__lazyVal((10LL << 1) | 1LL);
    int64_t c = ModA__pointFreeAdd((3LL << 1) | 1LL, (4LL << 1) | 1LL);
    if (is_thunk(a) || is_thunk(b) || is_thunk(c)) {
        fprintf(stderr, "empty exports wrapper returned TAG_THUNK!\n");
        return 1;
    }
    printf("%lld,%lld,%lld\n", (long long)(a >> 1), (long long)(b >> 1), (long long)(c >> 1));
    return 0;
}
"#;
    let stdout = run_native_c(&out.artifact, c_src, "i3_empty_exports");
    assert_eq!(stdout.trim(), "37,61,7");
}

#[test]
fn adr0156_i4_i5_a3_explicit_exports_resolution() {
    let Some(target) = host_native_target() else {
        return;
    };
    let mod_a = hs_src(
        "ModA.hs",
        r#"module ModA (onlyA, dupName) where

onlyA :: Int -> Int
onlyA x = x + 100

dupName :: Int -> Int
dupName x = x + 1
"#,
    );
    let mod_b = hs_src(
        "ModB.hs",
        r#"module ModB (parse, dupName) where

parse :: Int -> Int
parse x = x * 10

dupName :: Int -> Int
dupName x = x + 2
"#,
    );
    let main_hs = hs_src(
        "Main.hs",
        r#"module Main (parse) where

import qualified ModA
import qualified ModB

parse :: Int -> Int
parse x = x + 50
"#,
    );

    // 1) Entry-module priority for `parse` and unique match for `onlyA`.
    let mods = compile_program_with_exports(
        &[main_hs.clone(), mod_a.clone(), mod_b.clone()],
        &["parse".to_owned(), "onlyA".to_owned()],
    )
    .expect("explicit exports for parse and onlyA should succeed");
    let core = &mods[0];
    let mut pub_names: Vec<&str> = core
        .funcs
        .iter()
        .filter(|f| f.is_pub)
        .map(|f| f.name.as_str())
        .collect();
    pub_names.sort();
    assert_eq!(pub_names, vec!["onlyA", "parse"]);

    for hidden in ["Main__parse", "ModB__parse", "ModA__onlyA"] {
        let f = core
            .funcs
            .iter()
            .find(|f| f.name == hidden)
            .unwrap_or_else(|| panic!("expected {hidden} to remain without renaming"));
        assert!(!f.is_pub, "expected {hidden} to have is_pub = false");
    }

    let out = compile_frontend_core(core, &native_opts(target)).expect("compile native");
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t parse(int64_t x);
extern int64_t onlyA(int64_t x);

int main(void) {
    int64_t p = parse((7LL << 1) | 1LL);
    int64_t a = onlyA((7LL << 1) | 1LL);
    printf("%lld,%lld\n", (long long)(p >> 1), (long long)(a >> 1));
    return 0;
}
"#;
    let stdout = run_native_c(&out.artifact, c_src, "i4_explicit");
    assert_eq!(stdout.trim(), "57,107");

    // 2) Ambiguous non-entry export must error with sorted candidate symbols.
    let amb_err = compile_program_with_exports(
        &[main_hs.clone(), mod_a.clone(), mod_b.clone()],
        &["dupName".to_owned()],
    )
    .expect_err("ambiguous export must fail");
    assert!(
        amb_err.contains("ambiguous exported symbol 'dupName'"),
        "unexpected ambiguous error: {amb_err}"
    );
    let pos_a = amb_err
        .find("ModA__dupName")
        .expect("error should list ModA__dupName");
    let pos_b = amb_err
        .find("ModB__dupName")
        .expect("error should list ModB__dupName");
    assert!(
        pos_a < pos_b,
        "candidate symbols must be listed in ascending order: {amb_err}"
    );

    // 3) Missing export must error.
    let missing_err =
        compile_program_with_exports(&[main_hs, mod_a, mod_b], &["missing".to_owned()])
            .expect_err("missing export must fail");
    assert!(
        missing_err.contains("exported symbol 'missing' not found"),
        "unexpected missing error: {missing_err}"
    );
}
