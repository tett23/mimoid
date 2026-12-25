use mimoid::frontend_ir::lower_frontend_core;
use mimoid::mcore::OptimizationStats;
use mimoid::mssa::{SsaInst, lower_to_ssa};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use mimoid_hs::program::compile_program_with_exports;
use mimoid_lang_common::cli::SourceText;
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
    let dir = std::env::temp_dir().join(format!("mimoid_hs_adr0129_{tag}_{}", std::process::id()));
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

#[test]
fn adr0129_i2_cyclic_closure_and_newtype_scc_emit_no_immortal() {
    let Some(target) = host_native_target() else {
        return;
    };

    let main_hs = hs_src(
        "Main.hs",
        r#"module Main (evalBoth) where

newtype P a = P (Int -> a)

unP :: P a -> Int -> a
unP (P f) = f

evalBoth :: Int -> (Int, Int)
evalBoth n =
  let evenFn k = if k <= 0 then 1 else oddFn (k - 1)
      oddFn k  = if k <= 0 then 0 else evenFn (k - 1)
      pEven = P (\k -> if k <= 0 then 10 else unP pOdd (k - 1))
      pOdd  = P (\k -> if k <= 0 then 20 else unP pEven (k - 1))
  in (evenFn n, unP pEven n)
"#,
    );

    let exports = vec!["evalBoth".to_owned()];
    let mods = compile_program_with_exports(&[main_hs], &exports).expect("compile haskell");
    let module = &mods[0];

    let core = lower_frontend_core(module).expect("lower frontend core");
    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(&core, true, &mut stats).expect("lower to ssa");
    let immortal_funcs: Vec<String> = ssa
        .funcs
        .iter()
        .filter(|f| {
            f.blocks
                .iter()
                .flat_map(|b| b.insts.iter())
                .any(|i| matches!(i, SsaInst::MakeImmortal { .. }))
        })
        .map(|f| f.name.clone())
        .collect();
    assert!(
        immortal_funcs.is_empty(),
        "expected zero MakeImmortal in MSSA IR, found in: {immortal_funcs:?}"
    );

    let out = compile_frontend_core(module, &native_opts(target)).expect("compile native");
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t __mimoid_heap_in_use(void);
extern void __mimoid_drop(int64_t);
extern int64_t evalBoth(int64_t);
int main(void) {
    for (int i = 0; i < 20; i++) {
        int64_t res = evalBoth(((int64_t)(i + 5) << 1) | 1);
        __mimoid_drop(res);
        int64_t u = __mimoid_heap_in_use();
        if (u != 0) {
            fprintf(stderr, "i2 leaked at iter %d: %lld\n", i, (long long)u);
            return 1;
        }
    }
    puts("ok");
    return 0;
}
"#;
    let stdout = run_native_c(&out.artifact, c_src, "i2");
    assert_eq!(stdout.trim(), "ok");
}

#[test]
fn adr0129_i4_public_ffi_entry_consumes_owned_bytes_arg() {
    let Some(target) = host_native_target() else {
        return;
    };

    let main_hs = hs_src(
        "Main.hs",
        r#"module Main (bytesSumEntry) where

import qualified Data.ByteString as BS
import Data.ByteString (ByteString)
import Data.ByteString.Unsafe (unsafeIndex)

bytesSumEntry :: ByteString -> Int
bytesSumEntry bs =
  let n = BS.length bs
  in if n == 0 then 0 else fromIntegral (unsafeIndex bs 0) + n
"#,
    );

    let exports = vec!["bytesSumEntry".to_owned()];
    let mods = compile_program_with_exports(&[main_hs], &exports).expect("compile haskell");
    let out = compile_frontend_core(&mods[0], &native_opts(target)).expect("compile native");

    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
#include <string.h>
extern void *__mimoid_alloc(int64_t size);
extern void __mimoid_drop(int64_t val);
extern int64_t __mimoid_heap_in_use(void);
extern int64_t bytesSumEntry(int64_t bs);

static int64_t alloc_bytes(const uint8_t *data, uint32_t len) {
    uint32_t aligned = (len + 7u) & ~7u;
    uint8_t *p = (uint8_t *)__mimoid_alloc((int64_t)(16u + aligned));
    uint32_t *hdr = (uint32_t *)p;
    hdr[0] = 1u;
    hdr[1] = 0x42415252u;
    hdr[2] = len;
    hdr[3] = 0u;
    if (len > 0) memcpy(p + 16, data, len);
    return (int64_t)(uintptr_t)p;
}

int main(void) {
    int64_t empty_bs = alloc_bytes(NULL, 0);
    int64_t r0 = bytesSumEntry(empty_bs);
    if (r0 != 1) { fprintf(stderr, "unexpected r0=%lld\n", (long long)r0); return 1; }
    if (__mimoid_heap_in_use() != 0) {
        fprintf(stderr, "i4 empty leaked: %lld\n", (long long)__mimoid_heap_in_use());
        return 2;
    }

    const uint8_t buf[5] = {42, 1, 2, 3, 4};
    int64_t nonempty_bs = alloc_bytes(buf, 5);
    int64_t r1 = bytesSumEntry(nonempty_bs);
    if (r1 != 95) { fprintf(stderr, "unexpected r1=%lld\n", (long long)r1); return 3; }
    if (__mimoid_heap_in_use() != 0) {
        fprintf(stderr, "i4 nonempty leaked: %lld\n", (long long)__mimoid_heap_in_use());
        return 4;
    }
    puts("ok");
    return 0;
}
"#;
    let stdout = run_native_c(&out.artifact, c_src, "i4");
    assert_eq!(stdout.trim(), "ok");
}

#[test]
fn adr0129_i6_a1_a2_repeated_e2e_parse_does_not_leak() {
    let Some(target) = host_native_target() else {
        return;
    };

    let main_hs = hs_src(
        "Main.hs",
        r#"module Main (parseLikeEntry) where

import qualified Data.ByteString as BS
import Data.ByteString (ByteString)
import Data.ByteString.Unsafe (unsafeIndex)

newtype P a = P (ByteString -> Int -> (Int, a))

unP :: P a -> ByteString -> Int -> (Int, a)
unP (P f) = f

parseLikeEntry :: ByteString -> (Int, Int)
parseLikeEntry bs =
  let len = BS.length bs
      pAtom = P (\s pos ->
        if pos >= len then (pos, 0)
        else if unsafeIndex s pos == 40 then unP pParen s (pos + 1)
        else (pos + 1, fromIntegral (unsafeIndex s pos)))
      pParen = P (\s pos ->
        let (p1, v1) = unP pAtom s pos
        in (p1, v1 + 1))
      (endPos, acc) = unP pAtom bs 0
  in (endPos, acc)
"#,
    );

    let exports = vec!["parseLikeEntry".to_owned()];
    let mods = compile_program_with_exports(&[main_hs], &exports).expect("compile haskell");
    let core = lower_frontend_core(&mods[0]).expect("lower frontend core");
    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(&core, true, &mut stats).expect("lower to ssa");
    let immortal_funcs: Vec<String> = ssa
        .funcs
        .iter()
        .filter(|f| {
            f.blocks
                .iter()
                .flat_map(|b| b.insts.iter())
                .any(|i| matches!(i, SsaInst::MakeImmortal { .. }))
        })
        .map(|f| f.name.clone())
        .collect();
    assert!(
        immortal_funcs.is_empty(),
        "i6 unexpected MakeImmortal in: {immortal_funcs:?}"
    );
    let out = compile_frontend_core(&mods[0], &native_opts(target)).expect("compile native");

    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
#include <string.h>
extern void *__mimoid_alloc(int64_t size);
extern void __mimoid_drop(int64_t val);
extern int64_t __mimoid_heap_in_use(void);
extern int64_t parseLikeEntry(int64_t bs);

int main(void) {
    const uint8_t sample[8] = {'(', '(', '(', 'a', ')', ')', ')', '\n'};
    for (int i = 0; i < 100; i++) {
        uint8_t *p = (uint8_t *)__mimoid_alloc(24);
        uint32_t *hdr = (uint32_t *)p;
        hdr[0] = 1u;
        hdr[1] = 0x42415252u;
        hdr[2] = 8u;
        hdr[3] = 0u;
        memcpy(p + 16, sample, 8);
        int64_t tup = parseLikeEntry((int64_t)(uintptr_t)p);
        __mimoid_drop(tup);
        int64_t u = __mimoid_heap_in_use();
        if (u != 0) {
            fprintf(stderr, "i6 leaked at iter %d: %lld\n", i, (long long)u);
            return 1;
        }
    }
    puts("ok");
    return 0;
}
"#;
    let stdout = run_native_c(&out.artifact, c_src, "i6");
    assert_eq!(stdout.trim(), "ok");
}
