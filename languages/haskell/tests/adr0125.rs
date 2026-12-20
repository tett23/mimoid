use mimoid::frontend_ir::{FrontendCoreModule, lower_frontend_core};
use mimoid::mcore::{CoreExpr, CoreProgram, optimize_core_program};
use mimoid_hs::lower::compile_source;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn hs_src(name: &str, code: &str) -> SourceText {
    SourceText::utf8(name, code)
}

fn compile_and_optimize_single(src: &str) -> (FrontendCoreModule, CoreProgram) {
    let fmod = compile_source(Path::new("Main.hs"), src, false).expect("compile_source");
    let core = lower_frontend_core(&fmod).expect("lower_frontend_core");
    let (opt_core, _) = optimize_core_program(core, true);
    (fmod, opt_core)
}

fn count_makecon_prefix(e: &CoreExpr, syms: &mimoid::sym::SymTable, prefix: &str) -> usize {
    match e {
        CoreExpr::MakeCon {
            ctor_name, fields, ..
        } => {
            usize::from(syms.resolve(*ctor_name).starts_with(prefix))
                + fields
                    .iter()
                    .map(|f| count_makecon_prefix(f, syms, prefix))
                    .sum::<usize>()
        }
        CoreExpr::Force(x)
        | CoreExpr::Throw(x)
        | CoreExpr::Assume { body: x, .. }
        | CoreExpr::RecordGet { record: x, .. }
        | CoreExpr::Resume(x) => count_makecon_prefix(x, syms, prefix),
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            count_makecon_prefix(value, syms, prefix) + count_makecon_prefix(body, syms, prefix)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .map(|b| count_makecon_prefix(&b.value, syms, prefix))
                .sum::<usize>()
                + count_makecon_prefix(body, syms, prefix)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .map(|a| count_makecon_prefix(a, syms, prefix))
            .sum::<usize>(),
        CoreExpr::CallClosure { closure, args, .. } => {
            count_makecon_prefix(closure, syms, prefix)
                + args
                    .iter()
                    .map(|a| count_makecon_prefix(a, syms, prefix))
                    .sum::<usize>()
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            count_makecon_prefix(cond, syms, prefix)
                + count_makecon_prefix(then_br, syms, prefix)
                + count_makecon_prefix(else_br, syms, prefix)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            count_makecon_prefix(scrutinee, syms, prefix)
                + alts
                    .iter()
                    .map(|a| count_makecon_prefix(&a.body, syms, prefix))
                    .sum::<usize>()
                + default
                    .as_deref()
                    .map_or(0, |d| count_makecon_prefix(d, syms, prefix))
        }
        CoreExpr::Join { cont, body, .. } => {
            count_makecon_prefix(cont, syms, prefix) + count_makecon_prefix(body, syms, prefix)
        }
        CoreExpr::While { cond, body } => {
            count_makecon_prefix(cond, syms, prefix) + count_makecon_prefix(body, syms, prefix)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            count_makecon_prefix(body, syms, prefix) + count_makecon_prefix(handler, syms, prefix)
        }
        CoreExpr::Handle {
            body,
            ret,
            handlers,
            ..
        } => {
            count_makecon_prefix(body, syms, prefix)
                + ret
                    .as_ref()
                    .map_or(0, |(_, r)| count_makecon_prefix(r, syms, prefix))
                + handlers
                    .iter()
                    .map(|h| count_makecon_prefix(&h.body, syms, prefix))
                    .sum::<usize>()
        }
        CoreExpr::RecordMake { fields } => fields
            .iter()
            .map(|(_, v)| count_makecon_prefix(v, syms, prefix))
            .sum(),
        CoreExpr::RecordSet { record, value, .. } => {
            count_makecon_prefix(record, syms, prefix) + count_makecon_prefix(value, syms, prefix)
        }
        _ => 0,
    }
}

#[test]
fn adr0125_i1_state_token_utuple2_eliminated() {
    let src = r#"{-# LANGUAGE MagicHash #-}
{-# LANGUAGE RankNTypes #-}
{-# LANGUAGE UnboxedTuples #-}
module Main where

import GHC.Exts
import GHC.ST (ST (..), runST)

workST :: Int# -> ST s Int
workST x = ST $ \s0 ->
  case newArray# 2# 0 s0 of
    (# s1, arr #) ->
      case writeArray# arr 0# (I# x) s1 of
        s2 ->
          case readArray# arr 0# s2 of
            (# s3, v #) -> (# s3, v + 1 #)

main :: IO ()
main = print (runST (workST 41#))
"#;
    let (_fmod, opt_core) = compile_and_optimize_single(src);
    let utuple2_count: usize = opt_core
        .funcs
        .iter()
        .filter(|f| f.name.starts_with("Main__") || f.name == "main")
        .map(|f| count_makecon_prefix(&f.body, &opt_core.syms, "_UTuple2"))
        .sum();
    assert_eq!(
        utuple2_count, 0,
        "expected 0 _UTuple2 MakeCon nodes after State# elimination"
    );

    let full = compile_program(&[hs_src("Main.hs", src)]).expect("compile_program");
    assert_e2e_wasm_and_native(&full, "42\n");
}

#[test]
fn adr0125_i2_st_effect_ordering_preserved() {
    let src = r#"{-# LANGUAGE MagicHash #-}
{-# LANGUAGE RankNTypes #-}
{-# LANGUAGE UnboxedTuples #-}
module Main where

import GHC.Exts
import GHC.ST (ST (..), runST)

readW32 :: MutableByteArray# s -> Int# -> ST s Int
readW32 ba idx = ST $ \s0 ->
  case readWord32Array# ba idx s0 of
    (# s1, w #) -> (# s1, I# (word2Int# (word32ToWord# w)) #)

writeW32 :: MutableByteArray# s -> Int# -> Int# -> ST s ()
writeW32 ba idx val = ST $ \s0 ->
  case writeWord32Array# ba idx (wordToWord32# (int2Word# val)) s0 of
    s1 -> (# s1, () #)

seqTest :: Int
seqTest = runST $ do
  ba <- ST $ \s0 -> newByteArray# 8# s0
  writeW32 ba 0# 10#
  a <- readW32 ba 0#
  writeW32 ba 0# 25#
  b <- readW32 ba 0#
  writeW32 ba 1# (case a + b of I# s -> s)
  c <- readW32 ba 1#
  pure (a * 10000 + b * 100 + c)

main :: IO ()
main = print seqTest
"#;
    let full = compile_program(&[hs_src("Main.hs", src)]).expect("compile_program");
    // a = 10, b = 25, c = 35 => 10 * 10000 + 25 * 100 + 35 = 102535
    assert_e2e_wasm_and_native(&full, "102535\n");
}

#[test]
fn adr0125_i3_unboxed_tuple_and_sum_fusion() {
    let src = r#"{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedSums #-}
{-# LANGUAGE UnboxedTuples #-}
module Main where

import GHC.Exts

pairAdd :: Int# -> Int# -> Int#
pairAdd x y =
  case (# x, y #) of
    (# a, b #) -> a +# b

sum2Test :: Int# -> Int#
sum2Test x =
  case (# x | #) of
    (# v | #) -> v
    (# | () #) -> 0#

mkSum3 :: Int# -> (# Int# | (# #) | (# Int#, Word#, Int #) #)
mkSum3 0# = (# 7# | | #)
mkSum3 1# = (# | (# #) | #)
mkSum3 n = (# | | (# n, 10##, 5 #) #)

useSum3 :: Int# -> Int
useSum3 n =
  case mkSum3 n of
    (# a | | #) -> I# a
    (# | (# #) | #) -> 100
    (# | | (# a, b, c #) #) -> I# a + I# (word2Int# b) + c

main :: IO ()
main =
  let p = I# (pairAdd 1# 2#)
      s2 = I# (sum2Test 9#)
      s3 = useSum3 0# + useSum3 1# + useSum3 2#
   in print (p + s2 + s3)
"#;
    let (_fmod, opt_core) = compile_and_optimize_single(src);
    for fn_name in ["Main__pairAdd", "Main__sum2Test", "Main__useSum3"] {
        if let Some(f) = opt_core.funcs.iter().find(|f| f.name == fn_name) {
            let ut = count_makecon_prefix(&f.body, &opt_core.syms, "_UTuple");
            let us = count_makecon_prefix(&f.body, &opt_core.syms, "_USum");
            assert_eq!(
                ut + us,
                0,
                "expected 0 _UTuple/_USum MakeCon in {fn_name}, got ut={ut} us={us}: {:?}",
                f.body
            );
        }
    }

    let full = compile_program(&[hs_src("Main.hs", src)]).expect("compile_program");
    // pairAdd: 3, sum2Test: 9, useSum3 0#: 7, useSum3 1#: 100, useSum3 2#: 2+10+5=17 => 3+9+7+100+17 = 136
    assert_e2e_wasm_and_native(&full, "136\n");
}

#[test]
fn adr0125_i4_empty_unboxed_tuple_zero_alloc() {
    let src = r#"{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
module Main where

mkEmpty :: Int -> (# #)
mkEmpty _ = (# #)

useEmpty :: Int -> Int
useEmpty n =
  case mkEmpty n of
    (# #) ->
      case (# #) of
        (# #) -> 42

main :: IO ()
main = print (useEmpty 1)
"#;
    let (_fmod, opt_core) = compile_and_optimize_single(src);
    let ut0_count: usize = opt_core
        .funcs
        .iter()
        .filter(|f| f.name.starts_with("Main__") || f.name == "main")
        .map(|f| count_makecon_prefix(&f.body, &opt_core.syms, "_UTuple0"))
        .sum();
    assert_eq!(ut0_count, 0, "expected 0 _UTuple0 MakeCon nodes for (# #)");

    let full = compile_program(&[hs_src("Main.hs", src)]).expect("compile_program");
    assert_e2e_wasm_and_native(&full, "42\n");
}
