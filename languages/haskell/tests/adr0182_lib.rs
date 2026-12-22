//! ADR 0182 I14: deep general code in a Haskell library runs from a C host, because the
//! exported functions switch to the reserved stack. The match failure part of I12 is checked
//! here too, since only the Haskell frontend makes a match failure return like `error`.
//!
//! `Int` crosses the boundary tagged as `(n << 1) | 1`. `Double` and `Float` cross it as
//! pointers to boxed cells (`TAG_BOXED_F64` with the binary64 bits in the first field), which
//! the exported functions force and unbox; nothing goes in the floating-point registers.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, ConcurrencyMode, DEFAULT_RUN_STACK_BYTES, EmitKind, TargetTriple,
    compile_frontend_core, link_frontend_modules,
};
use mimoid_hs::program::compile_program_with_exports;
use mimoid_lang_common::cli::SourceText;
use std::fs;
use std::process::Command;

const LIB: &str = r#"module Lib (polyChk, polyEChk, chkSt, chkFoldl, chkAcc, chkEq, many12, mulD, mulF, partialDeep) where

newtype St s a = St (s -> (a, s))

runSt :: St s a -> s -> (a, s)
runSt (St f) = f

instance Functor (St s) where
  fmap f (St g) = St (\s -> let (a, s') = g s in (f a, s'))

instance Applicative (St s) where
  pure a = St (\s -> (a, s))
  St f <*> St g = St (\s -> let (h, s1) = f s
                                (a, s2) = g s1
                             in (h a, s2))

instance Monad (St s) where
  St g >>= k = St (\s -> let (a, s1) = g s in runSt (k a) s1)

modifySt :: (s -> s) -> St s ()
modifySt f = St (\s -> ((), f s))

stSum :: Int -> Int
stSum n = snd (runSt (mapM_ (\i -> modifySt (+ i)) [1 .. n]) 0)

lazyFoldl :: Int -> Int
lazyFoldl n = foldl (+) 0 [1 .. n]

lazyAcc :: Int -> Int
lazyAcc n = go 0 1
  where
    go acc i = if i > n then acc else go (acc + i) (i + 1)

data T = Leaf | Node T Int deriving (Show, Eq)

mkT :: Int -> T
mkT k = if k == 0 then Leaf else Node (mkT (k - 1)) k

poly :: Int -> Int
poly n = if n == 0 then 1 else (poly (n - 1) * 7 + n) `mod` 1000003

polyE :: Int -> Int
polyE n = if n == 0 then 1 else (polyO (n - 1) * 5 + n) `mod` 1000003

polyO :: Int -> Int
polyO n = if n == 0 then 2 else (polyE (n - 1) * 3 + n) `mod` 1000003

tri :: Int -> Int
tri n = div (n * (n + 1)) 2

polyChk :: Int -> Int -> Int
polyChk n e = if poly n == e then n else 0 - 1

polyEChk :: Int -> Int -> Int
polyEChk n e = if polyE n == e then n else 0 - 1

chkSt :: Int -> Int
chkSt n = if stSum n == tri n then n else 0 - 1

chkFoldl :: Int -> Int
chkFoldl n = if lazyFoldl n == tri n then n else 0 - 1

chkAcc :: Int -> Int
chkAcc n = if lazyAcc n == tri n then n else 0 - 1

chkEq :: Int -> Int
chkEq n = if mkT n == mkT n then n else 0 - 1

many12 :: Int -> Int -> Int -> Int -> Int -> Int -> Int -> Int -> Int -> Int -> Int -> Int -> Int
many12 a b c d e f g h i j k l = if poly l >= 0 then a + 2*b + 3*c + 4*d + 5*e + 6*f + 7*g + 8*h + 9*i + 10*j + 11*k + 12*l else 0 - 1

mulD :: Double -> Double -> Int -> Double
mulD x y n = if poly n >= 0 then x * y + 0.5 else 0

mulF :: Float -> Float -> Int -> Float
mulF x y n = if poly n >= 0 then x * y + 0.5 else 0

partialDeep :: Int -> Int
partialDeep n = pick (poly n < 0)
  where
    pick True = n
"#;

const HOST_C: &str = r#"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#ifdef __APPLE__
#include <mach/mach.h>
#endif

#define TAG(n) ((((int64_t)(n)) << 1) | 1)
#define UNTAG(v) (((int64_t)(v)) >> 1)
#define TAG_BOXED_F64 0x42463634u

typedef struct { int32_t rc; uint32_t tag, len, mask; uint64_t bits; } Box;

extern int64_t Lib__polyChk(int64_t, int64_t);
extern int64_t Lib__polyEChk(int64_t, int64_t);
extern int64_t Lib__chkSt(int64_t);
extern int64_t Lib__chkFoldl(int64_t);
extern int64_t Lib__chkAcc(int64_t);
extern int64_t Lib__chkEq(int64_t);
extern int64_t Lib__many12(int64_t, int64_t, int64_t, int64_t, int64_t, int64_t, int64_t, int64_t,
                           int64_t, int64_t, int64_t, int64_t);
extern Box *Lib__mulD(Box *, Box *, int64_t);
extern Box *Lib__mulF(Box *, Box *, int64_t);
extern int64_t Lib__partialDeep(int64_t);
extern int64_t __mimoid_release_run_stack(void);

static int64_t vsize(void) {
#ifdef __APPLE__
    mach_task_basic_info_data_t info;
    mach_msg_type_number_t count = MACH_TASK_BASIC_INFO_COUNT;
    task_info(mach_task_self(), MACH_TASK_BASIC_INFO, (task_info_t)&info, &count);
    return (int64_t)info.virtual_size;
#else
    unsigned long pages = 0;
    FILE *f = fopen("/proc/self/statm", "r");
    if (!f || fscanf(f, "%lu", &pages) != 1) exit(3);
    fclose(f);
    return (int64_t)pages * (int64_t)sysconf(_SC_PAGESIZE);
#endif
}

static int64_t poly(int64_t n) {
    int64_t v = 1;
    for (int64_t i = 1; i <= n; i++) v = (v * 7 + i) % 1000003;
    return v;
}

static int64_t polyE(int64_t n) {
    int64_t e = 1, o = 2;
    for (int64_t i = 1; i <= n; i++) {
        int64_t ne = (o * 5 + i) % 1000003, no = (e * 3 + i) % 1000003;
        e = ne;
        o = no;
    }
    return e;
}

static int bad = 0;

static void check(const char *what, int64_t got, int64_t want) {
    if (got != want) {
        printf("%s: got %lld, want %lld\n", what, (long long)got, (long long)want);
        bad = 1;
    }
}

/* An immortal boxed double, as the exported functions take it. */
static Box box(double d) {
    Box b = {INT32_MAX, TAG_BOXED_F64, 1, 0, 0};
    memcpy(&b.bits, &d, 8);
    return b;
}

static void check_box(const char *what, const Box *b, double want) {
    double got;
    if (!b || b->tag != TAG_BOXED_F64) {
        printf("%s: not a boxed double (tag 0x%x)\n", what, b ? b->tag : 0);
        bad = 1;
        return;
    }
    memcpy(&got, &b->bits, 8);
    if (got != want) {
        printf("%s: got %.17g, want %.17g\n", what, got, want);
        bad = 1;
    }
}

int main(void) {
    const int64_t n = DEPTH;
    check("polyChk", UNTAG(Lib__polyChk(TAG(n), TAG(poly(n)))), n);
    check("polyEChk", UNTAG(Lib__polyEChk(TAG(n), TAG(polyE(n)))), n);
    check("chkSt", UNTAG(Lib__chkSt(TAG(n))), n);
    check("chkFoldl", UNTAG(Lib__chkFoldl(TAG(n))), n);
    check("chkAcc", UNTAG(Lib__chkAcc(TAG(n))), n);
    check("chkEq", UNTAG(Lib__chkEq(TAG(n))), n);
    check("many12", UNTAG(Lib__many12(TAG(1), TAG(2), TAG(3), TAG(4), TAG(5), TAG(6), TAG(7),
                                      TAG(8), TAG(9), TAG(10), TAG(11), TAG(n))),
          506 + 12 * n);
    Box x = box(1.5), y = box(-4.25);
    check_box("mulD", Lib__mulD(&x, &y, TAG(n)), 1.5 * -4.25 + 0.5);
    check_box("mulF", Lib__mulF(&x, &y, TAG(n)), 1.5 * -4.25 + 0.5);
    /* I12: a match failure returns like `error`, and the release then unmaps the stack. The
       library is left with its error, so this goes last. */
    (void)Lib__partialDeep(TAG(n));
    int64_t before = vsize();
    __mimoid_release_run_stack();
    int64_t drop = before - vsize();
    if (drop < RUN_STACK - ((int64_t)4 << 20)) {
        printf("release after a match failure dropped %lld\n", (long long)drop);
        bad = 1;
    }
    if (!bad) printf("ok\n");
    return bad;
}
"#;

const DEPTH: u64 = 300_000;

fn host_target() -> Option<TargetTriple> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64AppleDarwin)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64UnknownLinuxGnu)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64UnknownLinuxGnu)
    } else {
        None
    }
}

fn library() -> FrontendCoreModule {
    let mods = compile_program_with_exports(&[SourceText::utf8("Lib.hs", LIB)], &[])
        .expect("compile Haskell library");
    if mods.len() == 1 {
        mods.into_iter().next().expect("one module")
    } else {
        link_frontend_modules(&mods).expect("link")
    }
}

#[test]
fn adr0182_i14_general_deep_code_in_library() {
    let Some(target) = host_target() else {
        return;
    };
    let lib = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(512 * 1024 * 1024)
            .spawn_scoped(scope, || {
                let module = library();
                let opts = CompileOptions {
                    target,
                    emit: EmitKind::StaticLib,
                    concurrency: ConcurrencyMode::SingleThread,
                    ..CompileOptions::default()
                };
                compile_frontend_core(&module, &opts)
                    .expect("compile library")
                    .artifact
            })
            .expect("spawn")
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    });
    let dir = std::env::temp_dir().join(format!("mimoid_adr0182_lib_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    let lib_path = dir.join("liblib.a");
    let c_path = dir.join("host.c");
    let exe_path = dir.join("host");
    fs::write(&lib_path, &lib).expect("write library");
    fs::write(&c_path, HOST_C).expect("write host");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_owned());
    let out = Command::new(&cc)
        .arg("-O2")
        .arg(format!("-DDEPTH={DEPTH}LL"))
        .arg(format!("-DRUN_STACK={DEFAULT_RUN_STACK_BYTES}LL"))
        .arg(&c_path)
        .arg(&lib_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("spawn C compiler");
    assert!(
        out.status.success(),
        "C compile failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let run = Command::new(&exe_path).output().expect("run host");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        run.status.success() && String::from_utf8_lossy(&run.stdout).trim() == "ok",
        "status={:?}\nstdout={}\nstderr={}",
        run.status,
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
}
