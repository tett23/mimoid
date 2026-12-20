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
    let dir = std::env::temp_dir().join(format!("mimoid_hs_adr0131_{tag}_{}", std::process::id()));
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
fn adr0131_i1_public_ffi_forces_non_pointfree_return_thunk() {
    let Some(target) = host_native_target() else {
        return;
    };

    let main_hs = hs_src(
        "Main.hs",
        r#"module Main (lazyNonPointfree, lazyWithEmptyExports) where

import qualified Data.ByteString as BS
import Data.ByteString (ByteString)

lazyNonPointfree :: ByteString -> ByteString
lazyNonPointfree bs =
  let doubled = BS.pack (BS.unpack bs ++ BS.unpack bs)
   in doubled

lazyWithEmptyExports :: Int -> Int
lazyWithEmptyExports x =
  let y = x * 3 + 7
   in y
"#,
    );

    // 1) Explicit exports (orig_arity >= type_arity)
    let mods = compile_program_with_exports(
        std::slice::from_ref(&main_hs),
        &["lazyNonPointfree".to_owned()],
    )
    .expect("compile haskell");
    let out = compile_frontend_core(&mods[0], &native_opts(target)).expect("compile native");
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#define TAG_THUNK 0x54484e4bu
#define TAG_BYTEARRAY 0x42415252u
extern void *__mimoid_alloc(int64_t size);
extern void __mimoid_drop(int64_t val);
extern int64_t lazyNonPointfree(int64_t bs);

int main(void) {
    uint8_t *p = (uint8_t *)__mimoid_alloc(24);
    uint32_t *hdr = (uint32_t *)p;
    hdr[0] = 1u;
    hdr[1] = TAG_BYTEARRAY;
    hdr[2] = 3u;
    hdr[3] = 0u;
    memcpy(p + 16, "abc", 3);
    int64_t res = lazyNonPointfree((int64_t)(uintptr_t)p);
    if (res <= 0xFFF || (res & 7) != 0) {
        fprintf(stderr, "unexpected non-ptr res=0x%llx\n", (unsigned long long)res);
        return 1;
    }
    uint32_t tag = ((uint32_t *)(uintptr_t)res)[1];
    if (tag == TAG_THUNK) {
        fprintf(stderr, "returned TAG_THUNK!\n");
        return 2;
    }
    if (tag != TAG_BYTEARRAY) {
        fprintf(stderr, "unexpected tag=0x%08x\n", tag);
        return 3;
    }
    __mimoid_drop(res);
    puts("ok");
    return 0;
}
"#;
    let stdout = run_native_c(&out.artifact, c_src, "i1_explicit");
    assert_eq!(stdout.trim(), "ok");

    // 2) Empty exports path (exports.is_empty())
    let mods_empty =
        compile_program_with_exports(&[main_hs], &[]).expect("compile haskell empty exports");
    let out_empty =
        compile_frontend_core(&mods_empty[0], &native_opts(target)).expect("compile native empty");
    let c_src_empty = r#"
#include <stdint.h>
#include <stdio.h>
#define TAG_THUNK 0x54484e4bu
extern int64_t Main__lazyWithEmptyExports(int64_t x);

int main(void) {
    int64_t res = Main__lazyWithEmptyExports((10LL << 1) | 1LL);
    if (res > 0xFFF && (res & 7) == 0) {
        uint32_t tag = ((uint32_t *)(uintptr_t)res)[1];
        if (tag == TAG_THUNK) {
            fprintf(stderr, "empty exports returned TAG_THUNK!\n");
            return 1;
        }
    }
    puts("ok");
    return 0;
}
"#;
    let stdout_empty = run_native_c(&out_empty.artifact, c_src_empty, "i1_empty");
    assert_eq!(stdout_empty.trim(), "ok");
}

#[test]
fn adr0131_i2_public_ffi_forces_tuple_return_elements() {
    let Some(target) = host_native_target() else {
        return;
    };

    let main_hs = hs_src(
        "Main.hs",
        r#"module Main (pairEntry) where

import qualified Data.ByteString as BS
import Data.ByteString (ByteString)

pairEntry :: ByteString -> (Int, ByteString)
pairEntry bs =
  let code = BS.length bs + 1
      out = BS.pack (BS.unpack bs ++ BS.unpack bs)
   in (code, out)
"#,
    );

    let mods = compile_program_with_exports(&[main_hs], &["pairEntry".to_owned()])
        .expect("compile haskell");
    let out = compile_frontend_core(&mods[0], &native_opts(target)).expect("compile native");
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#define TAG_THUNK 0x54484e4bu
#define TAG_BYTEARRAY 0x42415252u
extern void *__mimoid_alloc(int64_t size);
extern void __mimoid_drop(int64_t val);
extern int64_t pairEntry(int64_t bs);

static int is_thunk(int64_t v) {
    if (v <= 0xFFF || (v & 7) != 0) return 0;
    return ((uint32_t *)(uintptr_t)v)[1] == TAG_THUNK;
}

int main(void) {
    uint8_t *p = (uint8_t *)__mimoid_alloc(24);
    uint32_t *hdr = (uint32_t *)p;
    hdr[0] = 1u;
    hdr[1] = TAG_BYTEARRAY;
    hdr[2] = 4u;
    hdr[3] = 0u;
    memcpy(p + 16, "test", 4);
    int64_t tup = pairEntry((int64_t)(uintptr_t)p);
    if (is_thunk(tup)) {
        fprintf(stderr, "tuple itself is TAG_THUNK\n");
        return 1;
    }
    int64_t *fields = (int64_t *)(uintptr_t)tup;
    int64_t code = fields[2];
    int64_t bs = fields[3];
    if (is_thunk(code)) {
        fprintf(stderr, "tuple element 0 is TAG_THUNK\n");
        return 2;
    }
    if (is_thunk(bs)) {
        fprintf(stderr, "tuple element 1 is TAG_THUNK\n");
        return 3;
    }
    if (((uint32_t *)(uintptr_t)bs)[1] != TAG_BYTEARRAY) {
        fprintf(stderr, "tuple element 1 is not TAG_BYTEARRAY\n");
        return 4;
    }
    __mimoid_drop(tup);
    puts("ok");
    return 0;
}
"#;
    let stdout = run_native_c(&out.artifact, c_src, "i2");
    assert_eq!(stdout.trim(), "ok");
}

#[test]
fn adr0131_i3_repeated_parse_reclaims_heap_within_constant_bound() {
    let Some(target) = host_native_target() else {
        return;
    };

    let main_hs = hs_src(
        "Main.hs",
        r#"module Main (parseLikeEntry) where

import qualified Data.ByteString as BS
import Data.ByteString (ByteString)

newtype P a = P { unP :: ByteString -> Int -> (Int, a) }

manyMemoLike :: P Int -> P Int
manyMemoLike p = suffix
  where
    suffix = P $ \bs i ->
      if i >= BS.length bs then (i, 0)
      else unP step bs i
    step = P $ \bs j ->
      let (k, x) = unP p bs j
       in if k > j
            then let (e, xs) = unP suffix bs k
                  in (e, x + xs)
            else (j, 0)

parseLikeEntry :: ByteString -> (Int, ByteString)
parseLikeEntry bs =
  let item = P $ \b idx ->
        if idx < BS.length b && take 1 (drop idx (BS.unpack b)) /= [0]
          then (idx + 1, 1)
          else (idx, 0)
      (endPos, cnt) = unP (manyMemoLike item) bs 0
      code = if endPos == BS.length bs then 0 else 1
      out = if code == 0 then BS.pack (BS.unpack bs ++ BS.unpack bs) else BS.pack [69, 82, 82]
   in (code + cnt - cnt, out)
"#,
    );

    let mods = compile_program_with_exports(&[main_hs], &["parseLikeEntry".to_owned()])
        .expect("compile haskell");
    let out = compile_frontend_core(&mods[0], &native_opts(target)).expect("compile native");
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#define TAG_THUNK 0x54484e4bu
#define TAG_BYTEARRAY 0x42415252u
extern void *__mimoid_alloc(int64_t size);
extern void __mimoid_drop(int64_t val);
extern int64_t __mimoid_heap_in_use(void);
extern int64_t parseLikeEntry(int64_t bs);

static int64_t make_bs(const uint8_t *data, uint32_t len) {
    uint32_t aligned = (len + 7u) & ~7u;
    uint8_t *p = (uint8_t *)__mimoid_alloc((int64_t)(16u + aligned));
    uint32_t *hdr = (uint32_t *)p;
    hdr[0] = 1u;
    hdr[1] = TAG_BYTEARRAY;
    hdr[2] = len;
    hdr[3] = 0u;
    if (len > 0) memcpy(p + 16, data, len);
    return (int64_t)(uintptr_t)p;
}

int main(void) {
    const uint8_t empty[1] = {0};
    const uint8_t ok_data[16] = "abcdefghijklmnop";
    const uint8_t err_data[8] = {'a', 'b', 0, 'c', 'd', 'e', 'f', 'g'};

    int64_t baseline = -1;
    for (int iter = 0; iter < 20; iter++) {
        int64_t inputs[3] = {
            make_bs(empty, 0),
            make_bs(ok_data, 16),
            make_bs(err_data, 8)
        };
        for (int k = 0; k < 3; k++) {
            int64_t res = parseLikeEntry(inputs[k]);
            if (res <= 0xFFF || (res & 7) != 0 || ((uint32_t *)(uintptr_t)res)[1] == TAG_THUNK) {
                fprintf(stderr, "returned thunk at iter=%d k=%d\n", iter, k);
                return 1;
            }
            __mimoid_drop(res);
        }
        int64_t in_use = __mimoid_heap_in_use();
        if (baseline < 0) baseline = in_use;
        if (in_use >= 65536 || in_use > baseline) {
            fprintf(stderr, "heap leak at iter=%d: in_use=%lld\n", iter, (long long)in_use);
            return 2;
        }
    }
    puts("ok");
    return 0;
}
"#;
    let stdout = run_native_c(&out.artifact, c_src, "i3");
    assert_eq!(stdout.trim(), "ok");
}
