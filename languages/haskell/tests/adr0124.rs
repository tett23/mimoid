use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr, InlineHint, lower_frontend_core};
use mimoid::mcore::{CoreExpr, CoreProgram, OptimizationStats, optimize_core_program};
use mimoid_hs::lower::compile_source;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;
use std::time::Instant;

fn hs_src(name: &str, code: &str) -> SourceText {
    SourceText::utf8(name, code)
}

fn count_frontend_let_thunks(e: &FrontendExpr) -> usize {
    match e {
        FrontendExpr::LetThunk { value, body, .. } => {
            1 + count_frontend_let_thunks(value) + count_frontend_let_thunks(body)
        }
        FrontendExpr::Let { value, body, .. } => {
            count_frontend_let_thunks(value) + count_frontend_let_thunks(body)
        }
        FrontendExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .map(|b| count_frontend_let_thunks(&b.value))
                .sum::<usize>()
                + count_frontend_let_thunks(body)
        }
        FrontendExpr::Force(x)
        | FrontendExpr::Throw(x)
        | FrontendExpr::Assume { body: x, .. }
        | FrontendExpr::RecordGet { record: x, .. } => count_frontend_let_thunks(x),
        FrontendExpr::Prim { args, .. }
        | FrontendExpr::MakeCon { fields: args, .. }
        | FrontendExpr::App { args, .. }
        | FrontendExpr::BuiltinCall { args, .. }
        | FrontendExpr::Closure { captures: args, .. } => {
            args.iter().map(count_frontend_let_thunks).sum()
        }
        FrontendExpr::CallClosure { closure, args, .. } => {
            count_frontend_let_thunks(closure)
                + args.iter().map(count_frontend_let_thunks).sum::<usize>()
        }
        FrontendExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            count_frontend_let_thunks(cond)
                + count_frontend_let_thunks(then_br)
                + count_frontend_let_thunks(else_br)
        }
        FrontendExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            count_frontend_let_thunks(scrutinee)
                + alts
                    .iter()
                    .map(|a| count_frontend_let_thunks(&a.body))
                    .sum::<usize>()
                + default.as_deref().map_or(0, count_frontend_let_thunks)
        }
        FrontendExpr::HostCall { args, .. } | FrontendExpr::Perform { args, .. } => {
            args.iter().map(count_frontend_let_thunks).sum()
        }
        FrontendExpr::Handle {
            body,
            ret,
            handlers,
            ..
        } => {
            count_frontend_let_thunks(body)
                + ret
                    .as_ref()
                    .map_or(0, |(_, r)| count_frontend_let_thunks(r))
                + handlers
                    .iter()
                    .map(|h| count_frontend_let_thunks(&h.body))
                    .sum::<usize>()
        }
        FrontendExpr::Join { cont, body, .. } => {
            count_frontend_let_thunks(cont) + count_frontend_let_thunks(body)
        }
        FrontendExpr::Jump { args, .. } => args.iter().map(count_frontend_let_thunks).sum(),
        FrontendExpr::While { cond, body } => {
            count_frontend_let_thunks(cond) + count_frontend_let_thunks(body)
        }
        FrontendExpr::TryCatch { body, handler, .. } => {
            count_frontend_let_thunks(body) + count_frontend_let_thunks(handler)
        }
        FrontendExpr::RecordMake { fields } => fields
            .iter()
            .map(|(_, v)| count_frontend_let_thunks(v))
            .sum(),
        FrontendExpr::RecordSet { record, value, .. } => {
            count_frontend_let_thunks(record) + count_frontend_let_thunks(value)
        }
        _ => 0,
    }
}

fn count_core_nodes(e: &CoreExpr) -> usize {
    match e {
        CoreExpr::Force(x)
        | CoreExpr::Throw(x)
        | CoreExpr::Assume { body: x, .. }
        | CoreExpr::RecordGet { record: x, .. } => 1 + count_core_nodes(x),
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            1 + count_core_nodes(value) + count_core_nodes(body)
        }
        CoreExpr::LetRec { bindings, body } => {
            1 + bindings
                .iter()
                .map(|b| count_core_nodes(&b.value))
                .sum::<usize>()
                + count_core_nodes(body)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => 1 + args.iter().map(count_core_nodes).sum::<usize>(),
        CoreExpr::CallClosure { closure, args, .. } => {
            1 + count_core_nodes(closure) + args.iter().map(count_core_nodes).sum::<usize>()
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => 1 + count_core_nodes(cond) + count_core_nodes(then_br) + count_core_nodes(else_br),
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            1 + count_core_nodes(scrutinee)
                + alts
                    .iter()
                    .map(|a| count_core_nodes(&a.body))
                    .sum::<usize>()
                + default.as_deref().map_or(0, count_core_nodes)
        }
        CoreExpr::Join { cont, body, .. } => 1 + count_core_nodes(cont) + count_core_nodes(body),
        CoreExpr::While { cond, body } => 1 + count_core_nodes(cond) + count_core_nodes(body),
        CoreExpr::TryCatch { body, handler, .. } => {
            1 + count_core_nodes(body) + count_core_nodes(handler)
        }
        CoreExpr::Handle {
            body,
            ret,
            handlers,
            ..
        } => {
            1 + count_core_nodes(body)
                + ret.as_ref().map_or(0, |(_, r)| count_core_nodes(r))
                + handlers
                    .iter()
                    .map(|h| count_core_nodes(&h.body))
                    .sum::<usize>()
        }
        CoreExpr::RecordMake { fields } => {
            1 + fields
                .iter()
                .map(|(_, v)| count_core_nodes(v))
                .sum::<usize>()
        }
        CoreExpr::RecordSet { record, value, .. } => {
            1 + count_core_nodes(record) + count_core_nodes(value)
        }
        _ => 1,
    }
}

fn core_expr_calls_func(e: &CoreExpr, syms: &mimoid::sym::SymTable, target_suffix: &str) -> bool {
    match e {
        CoreExpr::App { func, args, .. } => {
            syms.resolve(*func).ends_with(target_suffix)
                || args
                    .iter()
                    .any(|a| core_expr_calls_func(a, syms, target_suffix))
        }
        CoreExpr::Force(x)
        | CoreExpr::Throw(x)
        | CoreExpr::Assume { body: x, .. }
        | CoreExpr::RecordGet { record: x, .. } => core_expr_calls_func(x, syms, target_suffix),
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            core_expr_calls_func(value, syms, target_suffix)
                || core_expr_calls_func(body, syms, target_suffix)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| core_expr_calls_func(&b.value, syms, target_suffix))
                || core_expr_calls_func(body, syms, target_suffix)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| core_expr_calls_func(a, syms, target_suffix)),
        CoreExpr::CallClosure { closure, args, .. } => {
            core_expr_calls_func(closure, syms, target_suffix)
                || args
                    .iter()
                    .any(|a| core_expr_calls_func(a, syms, target_suffix))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            core_expr_calls_func(cond, syms, target_suffix)
                || core_expr_calls_func(then_br, syms, target_suffix)
                || core_expr_calls_func(else_br, syms, target_suffix)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            core_expr_calls_func(scrutinee, syms, target_suffix)
                || alts
                    .iter()
                    .any(|a| core_expr_calls_func(&a.body, syms, target_suffix))
                || default
                    .as_deref()
                    .is_some_and(|d| core_expr_calls_func(d, syms, target_suffix))
        }
        CoreExpr::Join { cont, body, .. } => {
            core_expr_calls_func(cont, syms, target_suffix)
                || core_expr_calls_func(body, syms, target_suffix)
        }
        CoreExpr::While { cond, body } => {
            core_expr_calls_func(cond, syms, target_suffix)
                || core_expr_calls_func(body, syms, target_suffix)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            core_expr_calls_func(body, syms, target_suffix)
                || core_expr_calls_func(handler, syms, target_suffix)
        }
        CoreExpr::Handle {
            body,
            ret,
            handlers,
            ..
        } => {
            core_expr_calls_func(body, syms, target_suffix)
                || ret
                    .as_ref()
                    .is_some_and(|(_, r)| core_expr_calls_func(r, syms, target_suffix))
                || handlers
                    .iter()
                    .any(|h| core_expr_calls_func(&h.body, syms, target_suffix))
        }
        CoreExpr::RecordMake { fields } => fields
            .iter()
            .any(|(_, v)| core_expr_calls_func(v, syms, target_suffix)),
        CoreExpr::RecordSet { record, value, .. } => {
            core_expr_calls_func(record, syms, target_suffix)
                || core_expr_calls_func(value, syms, target_suffix)
        }
        _ => false,
    }
}

fn compile_and_optimize(src: &str) -> (FrontendCoreModule, CoreProgram, OptimizationStats) {
    let modules = compile_program(&[hs_src("Main.hs", src)]).expect("compile_program");
    let fmod = modules.into_iter().next().expect("main module");
    let core = lower_frontend_core(&fmod).expect("lower_frontend_core");
    let (opt_core, stats) = optimize_core_program(core, true);
    (fmod, opt_core, stats)
}

#[test]
fn adr0124_i1_inline_pragma_expands_beyond_32_nodes() {
    let src = r#"{-# LANGUAGE MagicHash #-}
module Main where

import GHC.Exts

{-# INLINE addChain #-}
addChain :: Int# -> Int#
addChain x =
  let a = x +# 1#
      b = a +# 2#
      c = b +# 3#
      d = c +# 4#
      e = d +# 5#
      f = e +# 6#
      g = f +# 7#
      h = g +# 8#
   in a +# b +# c +# d +# e +# f +# g +# h

callSite :: Int -> Int
callSite (I# n) = I# (addChain n)

callViaInline :: Int -> Int
callViaInline (I# n) = I# (inline addChain n)

main :: IO ()
main = print (callSite 1 + callViaInline 2)
"#;
    let (fmod, opt_core, stats) = compile_and_optimize(src);
    let raw_core = lower_frontend_core(&fmod).expect("lower_frontend_core");
    let raw_fn = raw_core
        .funcs
        .iter()
        .find(|f| f.name.ends_with("addChain"))
        .expect("addChain in raw_core");
    assert_eq!(raw_fn.inline_hint, InlineHint::Always);
    let node_count = count_core_nodes(&raw_fn.body);
    assert!(
        node_count > 32 && node_count <= 256,
        "expected addChain node count in (32, 256], got {node_count}"
    );
    assert!(stats.inlined_calls > 0, "expected inlined_calls > 0");
    for f in &opt_core.funcs {
        assert!(
            !core_expr_calls_func(&f.body, &opt_core.syms, "addChain"),
            "addChain should be inlined out of {}",
            f.name
        );
    }
    assert_e2e_wasm_and_native(&[fmod], "264\n");
}

#[test]
fn adr0124_i2_noinline_pragma_prevents_inlining() {
    let src = r#"module Main where

{-# NOINLINE idSmall #-}
idSmall :: Int -> Int
idSmall x = x

useNoInline :: Int -> Int
useNoInline n = idSmall n + 1

main :: IO ()
main = print (useNoInline 41)
"#;
    let (fmod, opt_core, _stats) = compile_and_optimize(src);
    let f_noinline = opt_core
        .funcs
        .iter()
        .find(|f| f.name.ends_with("idSmall"))
        .expect("idSmall in opt_core");
    assert_eq!(f_noinline.inline_hint, InlineHint::Never);
    let caller = opt_core
        .funcs
        .iter()
        .find(|f| f.name.ends_with("useNoInline"))
        .expect("useNoInline in opt_core");
    assert!(
        core_expr_calls_func(&caller.body, &opt_core.syms, "idSmall"),
        "NOINLINE function idSmall must remain an App call in useNoInline"
    );
    assert_e2e_wasm_and_native(&[fmod], "42\n");
}

#[test]
fn adr0124_i3_unboxed_and_primop_avoid_let_thunk() {
    let src = r#"{-# LANGUAGE BangPatterns #-}
{-# LANGUAGE MagicHash #-}
module Main where

import GHC.Exts

data StrictPair = StrictPair !Int !Int

consume2 :: Int# -> Word# -> Int
consume2 a b = I# a + I# (word2Int# b)

useUnboxed :: Int# -> Word# -> Int
useUnboxed x w = consume2 (x +# 1#) (and# w 0xff##)

useLetUnboxed :: Int# -> Int
useLetUnboxed x =
  let y = x +# 2#
   in I# y

strictArg :: Int -> Int
strictArg !a = a + 1

callBang :: Int -> Int
callBang n = strictArg (n + 10)

mkStrictPair :: Int -> Int
mkStrictPair n =
  case StrictPair (n + 1) (n + 2) of
    StrictPair a b -> a + b

main :: IO ()
main = print (useUnboxed 3# 0x105## + useLetUnboxed 4# + callBang 5 + mkStrictPair 10)
"#;
    let fmod = compile_source(Path::new("Main.hs"), src, false).expect("compile_source");
    for suffix in ["useUnboxed", "useLetUnboxed", "callBang", "mkStrictPair"] {
        let f = fmod
            .funcs
            .iter()
            .find(|f| f.name.ends_with(suffix))
            .unwrap_or_else(|| panic!("missing function {suffix}"));
        let thunks = count_frontend_let_thunks(&f.body);
        assert_eq!(
            thunks, 0,
            "expected 0 LetThunk nodes in {suffix}, found {thunks}: {:?}",
            f.body
        );
    }
    assert_e2e_wasm_and_native(&[fmod], "54\n");
}

#[test]
fn adr0124_i4_lazy_error_and_infinite_list_preserved() {
    let src = r#"module Main where

main :: IO ()
main = print (const 42 (error "boom" :: Int) + sum (take 5 [1..]))
"#;
    let fmod = compile_source(Path::new("Main.hs"), src, false).expect("compile_source");
    assert_e2e_wasm_and_native(&[fmod], "57\n");
}

#[test]
fn adr0124_a2_emet_parser_benchmark() {
    let src = r#"{-# LANGUAGE BangPatterns #-}
{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
module Main where

import GHC.Exts
import GHC.ST (ST (..))

runSTLocal :: (forall s. ST s Int) -> Int
runSTLocal (ST f) = case f realWorld# of (# _, r #) -> r

{-# INLINE evalStep# #-}
evalStep# :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Int# #)
evalStep# ba i s =
  case readWord32Array# ba i s of
    (# s1, w32 #) ->
      let w = word32ToWord# w32
          lo = word2Int# (and# w 0xff##)
          hi = word2Int# (and# (uncheckedShiftL# w 1#) 0xff##)
       in (# s1, lo +# hi #)

loopSum# :: MutableByteArray# s -> Int# -> Int# -> Int# -> State# s -> (# State# s, Int# #)
loopSum# ba i n !acc s
  | i <# n =
      case evalStep# ba i s of
        (# s1, v #) -> loopSum# ba (i +# 1#) n (acc +# v) s1
  | otherwise = (# s, acc #)
  where
    (<#) :: Int# -> Int# -> Bool
    a <# b = case a -# b of
      0# -> False
      _ -> True

main :: IO ()
main = do
  let res = runSTLocal $ ST $ \s0 ->
        case newByteArray# 4096# s0 of
          (# s1, ba #) ->
            case writeWord32Array# ba 0# (wordToWord32# 0x00000015##) s1 of
              s2 ->
                case evalStep# ba 0# s2 of
                  (# s3, v #) -> (# s3, I# v #)
  print res
"#;
    let t0 = Instant::now();
    let (fmod, opt_core, stats) = compile_and_optimize(src);
    let elapsed_ms = t0.elapsed().as_millis();
    assert!(
        stats.inlined_calls > 0,
        "expected evalStep# and GHC.Exts prims to inline, got 0"
    );
    let main_fn = opt_core
        .funcs
        .iter()
        .find(|f| f.name == "Main__main" || f.name == "main")
        .expect("main in opt_core");
    assert!(
        !core_expr_calls_func(&main_fn.body, &opt_core.syms, "evalStep_hash"),
        "evalStep# should be inlined in opt_core"
    );
    assert!(
        elapsed_ms < 30_000,
        "compile+opt took too long: {elapsed_ms}ms"
    );
    assert_e2e_wasm_and_native(&[fmod], "63\n");
}
