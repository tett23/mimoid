use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr, lower_frontend_core};
use mimoid::mcore::{CoreExpr, Purity, optimize_core_program};
use mimoid::mssa::{ConcurrencyMode, SsaInst, lower_to_ssa};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use mimoid_hs::program::{compile_program, compile_program_with_exports};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps};
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

fn compile_hs(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile_program")
}

fn host_native_target() -> Option<TargetTriple> {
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

fn native_opts(target: TargetTriple, concurrency: ConcurrencyMode) -> CompileOptions {
    let mut opts = CompileOptions {
        target,
        emit: EmitKind::Exe,
        optimize: true,
        ..CompileOptions::default()
    };
    opts.concurrency = concurrency;
    opts
}

fn run_native_exe_with_mode(
    mod_ir: &FrontendCoreModule,
    mode: ConcurrencyMode,
    expected_stdout: &str,
) {
    let Some(target) = host_native_target() else {
        return;
    };
    let out = compile_frontend_core(mod_ir, &native_opts(target, mode)).expect("compile native");
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!(
        "mimoid_hs_adr0146_{}_{}_{:?}",
        std::process::id(),
        seq,
        mode
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("mkdir");
    let exe = tmp.join("bin");
    fs::write(&exe, &out.artifact).expect("write exe");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&exe).expect("meta").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&exe, perms).expect("chmod");
    }
    let res = mimoid_lang_common::busy_exe::output(&mut Command::new(&exe));
    let _ = fs::remove_dir_all(&tmp);
    assert!(
        res.status.success(),
        "mode={mode:?} failed: status={:?} stderr={}",
        res.status,
        String::from_utf8_lossy(&res.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&res.stdout),
        expected_stdout,
        "mode={mode:?} unexpected stdout"
    );
}

fn has_hcon_frontend(e: &FrontendExpr) -> bool {
    match e {
        FrontendExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| b.name == "_hcon" || has_hcon_frontend(&b.value))
                || has_hcon_frontend(body)
        }
        FrontendExpr::Let {
            name, value, body, ..
        } => name == "_hcon" || has_hcon_frontend(value) || has_hcon_frontend(body),
        FrontendExpr::LetThunk {
            name, value, body, ..
        } => name == "_hcon" || has_hcon_frontend(value) || has_hcon_frontend(body),
        FrontendExpr::Force(x)
        | FrontendExpr::Throw(x)
        | FrontendExpr::Assume { body: x, .. }
        | FrontendExpr::RecordGet { record: x, .. } => has_hcon_frontend(x),
        FrontendExpr::Prim { args, .. }
        | FrontendExpr::MakeCon { fields: args, .. }
        | FrontendExpr::App { args, .. }
        | FrontendExpr::BuiltinCall { args, .. }
        | FrontendExpr::Closure { captures: args, .. }
        | FrontendExpr::Jump { args, .. }
        | FrontendExpr::Perform { args, .. } => args.iter().any(has_hcon_frontend),
        FrontendExpr::CallClosure { closure, args, .. } => {
            has_hcon_frontend(closure) || args.iter().any(has_hcon_frontend)
        }
        FrontendExpr::If {
            cond,
            then_br,
            else_br,
        } => has_hcon_frontend(cond) || has_hcon_frontend(then_br) || has_hcon_frontend(else_br),
        FrontendExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            has_hcon_frontend(scrutinee)
                || alts.iter().any(|a| has_hcon_frontend(&a.body))
                || default.as_deref().is_some_and(has_hcon_frontend)
        }
        FrontendExpr::Handle {
            body,
            ret,
            handlers,
            ..
        } => {
            has_hcon_frontend(body)
                || ret.as_ref().is_some_and(|(_, r)| has_hcon_frontend(r))
                || handlers.iter().any(|h| has_hcon_frontend(&h.body))
        }
        FrontendExpr::Join { cont, body, .. } => has_hcon_frontend(cont) || has_hcon_frontend(body),
        FrontendExpr::While { cond, body } => has_hcon_frontend(cond) || has_hcon_frontend(body),
        FrontendExpr::TryCatch { body, handler, .. } => {
            has_hcon_frontend(body) || has_hcon_frontend(handler)
        }
        FrontendExpr::RecordMake { fields } => fields.iter().any(|(_, v)| has_hcon_frontend(v)),
        FrontendExpr::RecordSet { record, value, .. } => {
            has_hcon_frontend(record) || has_hcon_frontend(value)
        }
        _ => false,
    }
}

fn has_hcon_core(e: &CoreExpr, syms: &mimoid::sym::SymTable) -> bool {
    match e {
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| syms.resolve(b.name) == "_hcon" || has_hcon_core(&b.value, syms))
                || has_hcon_core(body, syms)
        }
        CoreExpr::Let {
            name, value, body, ..
        } => {
            syms.resolve(*name) == "_hcon"
                || has_hcon_core(value, syms)
                || has_hcon_core(body, syms)
        }
        CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            syms.resolve(*name) == "_hcon"
                || has_hcon_core(value, syms)
                || has_hcon_core(body, syms)
        }
        CoreExpr::Force(x)
        | CoreExpr::Throw(x)
        | CoreExpr::Resume(x)
        | CoreExpr::Assume { body: x, .. }
        | CoreExpr::RecordGet { record: x, .. } => has_hcon_core(x, syms),
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. }
        | CoreExpr::Perform { args, .. } => args.iter().any(|a| has_hcon_core(a, syms)),
        CoreExpr::CallClosure { closure, args, .. } => {
            has_hcon_core(closure, syms) || args.iter().any(|a| has_hcon_core(a, syms))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            has_hcon_core(cond, syms)
                || has_hcon_core(then_br, syms)
                || has_hcon_core(else_br, syms)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            has_hcon_core(scrutinee, syms)
                || alts.iter().any(|a| has_hcon_core(&a.body, syms))
                || default.as_deref().is_some_and(|d| has_hcon_core(d, syms))
        }
        CoreExpr::Handle {
            body,
            ret,
            handlers,
            ..
        } => {
            has_hcon_core(body, syms)
                || ret.as_ref().is_some_and(|(_, r)| has_hcon_core(r, syms))
                || handlers.iter().any(|h| has_hcon_core(&h.body, syms))
        }
        CoreExpr::Join { cont, body, .. } => has_hcon_core(cont, syms) || has_hcon_core(body, syms),
        CoreExpr::While { cond, body } => has_hcon_core(cond, syms) || has_hcon_core(body, syms),
        CoreExpr::TryCatch { body, handler, .. } => {
            has_hcon_core(body, syms) || has_hcon_core(handler, syms)
        }
        CoreExpr::RecordMake { fields } => fields.iter().any(|(_, v)| has_hcon_core(v, syms)),
        CoreExpr::RecordSet { record, value, .. } => {
            has_hcon_core(record, syms) || has_hcon_core(value, syms)
        }
        _ => false,
    }
}

fn has_force_of_var(e: &CoreExpr) -> bool {
    match e {
        CoreExpr::Force(inner) => {
            matches!(inner.as_ref(), CoreExpr::Var(_)) || has_force_of_var(inner)
        }
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            has_force_of_var(value) || has_force_of_var(body)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| has_force_of_var(&b.value)) || has_force_of_var(body)
        }
        CoreExpr::MakeCon { fields, .. }
        | CoreExpr::Prim { args: fields, .. }
        | CoreExpr::App { args: fields, .. } => fields.iter().any(has_force_of_var),
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            has_force_of_var(scrutinee)
                || alts.iter().any(|a| has_force_of_var(&a.body))
                || default.as_deref().is_some_and(has_force_of_var)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => has_force_of_var(cond) || has_force_of_var(then_br) || has_force_of_var(else_br),
        _ => false,
    }
}

#[test]
fn adr0146_i5_haskell_con_emits_direct_makecon_without_hcon() {
    let src = r#"module Main where
data Rec = Rec { rx :: Int, ry :: Int }

mkJust :: Int -> Maybe Int
mkJust n = Just (n + 1)

mkRec :: Int -> Rec
mkRec n = Rec { rx = n, ry = n + 2 }

main :: IO ()
main = do
  let xs = [1, 2, 3] :: [Int]
  case mkJust 41 of
    Just v -> print (v + rx (mkRec 10) + sum xs)
    Nothing -> print 0
"#;
    let mods = compile_hs(src);
    for f in &mods[0].funcs {
        assert!(
            !has_hcon_frontend(&f.body),
            "frontend function '{}' must not contain _hcon wrapper",
            f.name
        );
    }
    let core = lower_frontend_core(&mods[0]).expect("lower_frontend_core");
    for f in &core.funcs {
        assert!(
            !has_hcon_core(&f.body, &core.syms),
            "core function '{}' must not contain _hcon wrapper",
            f.name
        );
    }
    let (core, _stats) = optimize_core_program(core, true);
    for f in &core.funcs {
        assert!(
            !has_hcon_core(&f.body, &core.syms),
            "optimized core function '{}' must not contain _hcon wrapper",
            f.name
        );
    }
    assert_e2e_wasm_and_native(&mods, "58\n");
}

#[test]
fn adr0146_i6_let_strict_preserves_purity_and_bang_semantics() {
    let pure_src = r#"{-# LANGUAGE BangPatterns, MagicHash #-}
module Main where
import GHC.Exts

data PairS = PairS !Int !Int

useBang :: Int -> Int -> Int
useBang a b =
  let !x = a + b
  in x + 1

useBangUnused :: Int -> Int -> Int
useBangUnused a b =
  let !x = a + b
  in 42

useDelayStrictWhnf :: Int -> PairS
useDelayStrictWhnf a =
  let !x = a + 1
  in PairS x x

main :: IO ()
main = do
  print (useBang 10 20)
  print (useBangUnused 1 2)
  case useDelayStrictWhnf 5 of
    PairS p q -> print (p + q)
"#;
    let mods = compile_hs(pure_src);
    let core = lower_frontend_core(&mods[0]).expect("lower_frontend_core");
    let (core, _stats) = optimize_core_program(core, true);

    for name in ["useBang", "useBangUnused", "useDelayStrictWhnf"] {
        let f = core
            .funcs
            .iter()
            .find(|f| f.name == name || f.name.ends_with(&format!("__{name}")))
            .unwrap_or_else(|| panic!("missing {name}"));
        assert_ne!(
            f.purity,
            Purity::MutOrHostEffect,
            "function '{}' purity must not be promoted to MutOrHostEffect by let_strict",
            f.name
        );
        if name == "useDelayStrictWhnf" {
            // Known WHNF `x` passed to strict constructor `PairS` must not emit redundant Force(Var).
            assert!(
                !has_force_of_var(&f.body) || {
                    // Wait: `a + 1` itself might force `a`; verify `PairS`'s fields are plain Vars.
                    fn pair_fields_are_plain_vars(
                        e: &CoreExpr,
                        syms: &mimoid::sym::SymTable,
                    ) -> bool {
                        match e {
                            CoreExpr::MakeCon {
                                ctor_name, fields, ..
                            } if syms.resolve(*ctor_name).ends_with("PairS") => {
                                fields.iter().all(|fld| matches!(fld, CoreExpr::Var(_)))
                            }
                            CoreExpr::Let { body, .. } | CoreExpr::LetThunk { body, .. } => {
                                pair_fields_are_plain_vars(body, syms)
                            }
                            _ => false,
                        }
                    }
                    pair_fields_are_plain_vars(&f.body, &core.syms)
                },
                "delay_strict on known WHNF variable must pass Var directly: {:?}",
                f.body
            );
        }
    }
    assert_e2e_wasm_and_native(&mods, "31\n42\n12\n");

    let trap_direct = r#"{-# LANGUAGE BangPatterns #-}
module Main where
main :: IO ()
main =
  let !x = error "boom" :: Int
  in print (42 :: Int)
"#;
    assert_e2e_wasm_and_native_traps(&compile_hs(trap_direct), "");

    let trap_via_var = r#"{-# LANGUAGE BangPatterns #-}
module Main where
forceUnused :: Int -> Int
forceUnused t =
  let !x = t
  in 42

main :: IO ()
main = print (forceUnused (error "boom"))
"#;
    assert_e2e_wasm_and_native_traps(&compile_hs(trap_via_var), "");

    let cyclic_thunk = r#"module Main where
main :: IO ()
main =
  let cyc = cyc + 1 :: Int
  in print cyc
"#;
    assert_e2e_wasm_and_native_traps(&compile_hs(cyclic_thunk), "");
}

#[test]
fn adr0146_i1_i2_i3_i4_i7_shared_unique_reuse_and_thunk_soundness() {
    let src = r#"module Main where

data Tree = Leaf | Node Tree Int Tree

mapInc :: [Int] -> [Int]
mapInc [] = []
mapInc (x:xs) = (x + 1) : mapInc xs

bumpLeft :: Tree -> Tree
bumpLeft (Node (Node ll lv lr) v r) = Node (Node ll (lv + 10) lr) v r
bumpLeft t = t

treeSum :: Tree -> Int
treeSum Leaf = 0
treeSum (Node l v r) = treeSum l + v + treeSum r

mkTree :: Int -> Tree
mkTree 0 = Leaf
mkTree n = Node (mkTree (n - 1)) n (mkTree (n - 1))

ping :: Int -> [Int] -> Int
ping 0 xs = sum xs
ping n xs = pong (n - 1) (n : xs)

pong :: Int -> [Int] -> Int
pong 0 xs = sum xs
pong n xs = ping (n - 1) (drop 1 xs)

-- Unused RC field replaced on reuse
dropHead :: [[Int]] -> [[Int]]
dropHead [] = []
dropHead (_:rest) = [99] : rest

-- Lazy record keeping unforced bottom field safe
data LazyRec = LazyRec { lrGood :: !Int, lrLazy :: Int, lrList :: [Int] }

main :: IO ()
main = do
  let shared = [1, 2, 3, 4] :: [Int]
  let mapped = mapInc shared
  print (sum shared)
  print (sum mapped)
  let t = mkTree 4
  let t2 = bumpLeft t
  print (treeSum t)
  print (treeSum t2)
  print (ping 20 [1, 2])
  let dh = dropHead [[1,2,3], [4,5]]
  print (sum (map sum dh))
  let rec = LazyRec { lrGood = 7, lrLazy = error "lazy", lrList = shared }
  print (lrGood rec + sum (lrList rec))
"#;
    let mods = compile_hs(src);
    let expected = "10\n14\n26\n36\n3\n108\n17\n";
    assert_e2e_wasm_and_native(&mods, expected);
    run_native_exe_with_mode(&mods[0], ConcurrencyMode::SingleThread, expected);
    run_native_exe_with_mode(&mods[0], ConcurrencyMode::MultiThread, expected);

    // Confirm field_from-derived reuse is active in SSA for recursive list/tree functions.
    let core = lower_frontend_core(&mods[0]).expect("lower_frontend_core");
    let (core, mut stats) = optimize_core_program(core, true);
    let ssa = lower_to_ssa(&core, true, &mut stats).expect("lower_to_ssa");
    let reuse_count: usize = ssa
        .funcs
        .iter()
        .flat_map(|f| f.blocks.iter())
        .flat_map(|b| b.insts.iter())
        .filter(|i| matches!(i, SsaInst::DropReuse { .. }))
        .count();
    assert!(
        reuse_count > 0 || stats.reuse_allocs > 0,
        "expected active DropReuse/AllocReuse for Haskell list/tree functions"
    );
}

#[test]
fn adr0146_i4_unique_unused_rc_field_no_leak() {
    let Some(target) = host_native_target() else {
        return;
    };
    let main_hs = SourceText::utf8(
        "Main.hs",
        r#"module Main (runLeakCheck) where

data Box = Box [Int] [Int]

replaceFirst :: Box -> Box
replaceFirst (Box _ ys) = Box [100] ys

buildAndReplace :: Int -> Int
buildAndReplace 0 = 0
buildAndReplace n =
  let b = Box [n, n + 1, n + 2] [n + 3, n + 4]
  in case replaceFirst b of
       Box a c -> sum a + sum c + buildAndReplace (n - 1)

runLeakCheck :: Int -> Int
runLeakCheck n = buildAndReplace n
"#,
    );
    let exports = vec!["runLeakCheck".to_owned()];
    let mods = compile_program_with_exports(&[main_hs], &exports).expect("compile haskell");
    let mut opts = CompileOptions::for_embedding();
    opts.target = target;
    opts.emit = EmitKind::StaticLib;
    opts.concurrency = ConcurrencyMode::SingleThread;
    let out = compile_frontend_core(&mods[0], &opts).expect("compile native lib");

    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t __mimoid_heap_in_use(void);
extern int64_t runLeakCheck(int64_t n);

int main(void) {
    int64_t n = 50;
    int64_t in_use[2];
    for (int i = 0; i < 2; i++) {
        int64_t raw = runLeakCheck((n << 1) | 1);
        int64_t r = raw >> 1;
        if (r != 7900) {
            fprintf(stderr, "unexpected r=%lld (raw=%lld)\n", (long long)r, (long long)raw);
            return 1;
        }
        in_use[i] = __mimoid_heap_in_use();
    }
    // The first call leaves the values at the top level that it evaluated (ADR 0220).
    if (in_use[1] != in_use[0]) {
        fprintf(stderr, "leaked bytes: %lld\n", (long long)(in_use[1] - in_use[0]));
        return 2;
    }
    puts("ok");
    return 0;
}
"#;
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!(
        "mimoid_hs_adr0146_leak_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("mkdir");
    let obj_path = tmp.join("libprog.a");
    let c_path = tmp.join("main.c");
    let exe_path = tmp.join("test_bin");
    fs::write(&obj_path, &out.artifact).expect("write obj");
    fs::write(&c_path, c_src).expect("write c");
    let cc = Command::new("cc")
        .args([
            c_path.to_str().unwrap(),
            obj_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
        ])
        .output()
        .expect("cc");
    assert!(
        cc.status.success(),
        "cc failed: {}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let run = Command::new(&exe_path).output().expect("run leak check");
    let _ = fs::remove_dir_all(&tmp);
    assert!(
        run.status.success(),
        "leak check failed: status={:?} stdout={} stderr={}",
        run.status,
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "ok");
}

#[test]
fn adr0146_i4_unused_raw_field_is_not_dropped_on_reuse() {
    // The second cell takes the memory of the first one, whose `Double` nothing reads. The
    // `Double` is stored as it is and is not an address.
    let mods = compile_hs(
        r#"{-# LANGUAGE BangPatterns #-}
module Main (main) where

data P = P {-# UNPACK #-} !Int {-# UNPACK #-} !Double [Int]

main :: IO ()
main = do
  let f !x ys = P (x `rem` 2) (fromIntegral x) ys
  case f 4611686018427387904 [1, 2] of
    P a _ _ -> case f 2 [3] of
      P _ d ys -> print a >> print d >> print (sum ys)
"#,
    );
    assert_e2e_wasm_and_native(&mods, "0\n2.0\n3\n");
}

/// The loop replaces `j` and reads `i` after it, and the call passes one delayed value as both.
const PASSED_TWICE: &str = r#"module Main where
import Data.Bits ((.&.))
import Data.IORef

data It = It !Int

rev :: Int -> Int -> It
rev off i = revA off (off + i)

revA :: Int -> Int -> It
revA a i = go i
  where
    go j
      | j .&. 7 /= a = go (j - 1)
      | otherwise = It (j - i - 1)

main :: IO ()
main = do
  r <- newIORef 3
  o <- readIORef r
  case rev o 9 of It n -> print n
"#;

#[test]
fn adr0146_i1_i2_value_passed_twice_outlives_the_loop() {
    assert_e2e_wasm_and_native(&compile_hs(PASSED_TWICE), "-2\n");
}

#[test]
fn adr0146_i1_i2_value_passed_twice_outlives_the_native_loop() {
    let mods = compile_hs(PASSED_TWICE);
    run_native_exe_with_mode(&mods[0], ConcurrencyMode::SingleThread, "-2\n");
}
