use mimoid::frontend_ir::lower_frontend_core;
use mimoid::mcore::{CoreExpr, CoreProgram};
use mimoid_hs::lower::compile_source;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn hs_src(name: &str, code: &str) -> SourceText {
    SourceText::utf8(name, code)
}

fn compile_unoptimized_core(src: &str) -> CoreProgram {
    let fmod = compile_source(Path::new("Main.hs"), src, false).expect("compile_source");
    lower_frontend_core(&fmod).expect("lower_frontend_core")
}

fn is_unlifted_con_core(e: &CoreExpr, syms: &mimoid::sym::SymTable) -> bool {
    match e {
        CoreExpr::MakeCon { ctor_name, .. } => {
            syms.resolve(*ctor_name).starts_with("_UTuple")
                || syms.resolve(*ctor_name).starts_with("_USum")
        }
        CoreExpr::Let { body, .. }
        | CoreExpr::LetThunk { body, .. }
        | CoreExpr::LetRec { body, .. } => is_unlifted_con_core(body, syms),
        CoreExpr::Force(inner) => is_unlifted_con_core(inner, syms),
        _ => false,
    }
}

fn has_thunk_wrapping_unlifted_con(e: &CoreExpr, syms: &mimoid::sym::SymTable) -> bool {
    match e {
        CoreExpr::LetThunk { value, body, .. } => {
            is_unlifted_con_core(value, syms)
                || has_thunk_wrapping_unlifted_con(value, syms)
                || has_thunk_wrapping_unlifted_con(body, syms)
        }
        CoreExpr::Let { value, body, .. } => {
            has_thunk_wrapping_unlifted_con(value, syms)
                || has_thunk_wrapping_unlifted_con(body, syms)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| has_thunk_wrapping_unlifted_con(&b.value, syms))
                || has_thunk_wrapping_unlifted_con(body, syms)
        }
        CoreExpr::Force(x)
        | CoreExpr::Throw(x)
        | CoreExpr::Assume { body: x, .. }
        | CoreExpr::RecordGet { record: x, .. }
        | CoreExpr::Resume(x) => has_thunk_wrapping_unlifted_con(x, syms),
        CoreExpr::MakeCon { fields, .. }
        | CoreExpr::Prim { args: fields, .. }
        | CoreExpr::App { args: fields, .. }
        | CoreExpr::BuiltinCall { args: fields, .. }
        | CoreExpr::Closure {
            captures: fields, ..
        }
        | CoreExpr::HostCall { args: fields, .. }
        | CoreExpr::Perform { args: fields, .. }
        | CoreExpr::Jump { args: fields, .. } => fields
            .iter()
            .any(|x| has_thunk_wrapping_unlifted_con(x, syms)),
        CoreExpr::CallClosure { closure, args, .. } => {
            has_thunk_wrapping_unlifted_con(closure, syms)
                || args
                    .iter()
                    .any(|x| has_thunk_wrapping_unlifted_con(x, syms))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            has_thunk_wrapping_unlifted_con(cond, syms)
                || has_thunk_wrapping_unlifted_con(then_br, syms)
                || has_thunk_wrapping_unlifted_con(else_br, syms)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            has_thunk_wrapping_unlifted_con(scrutinee, syms)
                || alts
                    .iter()
                    .any(|a| has_thunk_wrapping_unlifted_con(&a.body, syms))
                || default
                    .as_deref()
                    .is_some_and(|x| has_thunk_wrapping_unlifted_con(x, syms))
        }
        CoreExpr::Join { cont, body, .. } => {
            has_thunk_wrapping_unlifted_con(cont, syms)
                || has_thunk_wrapping_unlifted_con(body, syms)
        }
        CoreExpr::While { cond, body } => {
            has_thunk_wrapping_unlifted_con(cond, syms)
                || has_thunk_wrapping_unlifted_con(body, syms)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            has_thunk_wrapping_unlifted_con(body, syms)
                || has_thunk_wrapping_unlifted_con(handler, syms)
        }
        CoreExpr::Handle {
            body,
            ret,
            handlers,
            ..
        } => {
            has_thunk_wrapping_unlifted_con(body, syms)
                || ret
                    .as_ref()
                    .is_some_and(|(_, r)| has_thunk_wrapping_unlifted_con(r, syms))
                || handlers
                    .iter()
                    .any(|h| has_thunk_wrapping_unlifted_con(&h.body, syms))
        }
        CoreExpr::RecordMake { fields } => fields
            .iter()
            .any(|(_, v)| has_thunk_wrapping_unlifted_con(v, syms)),
        CoreExpr::RecordSet { record, value, .. } => {
            has_thunk_wrapping_unlifted_con(record, syms)
                || has_thunk_wrapping_unlifted_con(value, syms)
        }
        _ => false,
    }
}

#[test]
fn adr0130_i1_force_unboxed_tuple_and_sum_scrutinee_via_noinline_and_closure() {
    let src = r#"{-# LANGUAGE UnboxedSums #-}
{-# LANGUAGE UnboxedTuples #-}
module Main where

newtype P a = P (Int -> (# (# Int, a #) | () | () #))

instance Functor P where
  fmap f (P g) = P $ \n ->
    case g n of
      (# (# n', a #) | | #) -> (# (# n', f a #) | | #)
      (# | () | #) -> (# | () | #)
      (# | | () #) -> (# | () | #)

{-# NOINLINE runP #-}
runP :: P a -> Int -> (# (# Int, a #) | () | () #)
runP (P g) n = g n

pBase :: P Int
pBase = P $ \n -> (# (# n, 10 #) | | #)

{-# NOINLINE mkEmpty #-}
mkEmpty :: Int -> (# #)
mkEmpty _ = (# #)

{-# NOINLINE checkEmpty #-}
checkEmpty :: (# #) -> Int
checkEmpty (# #) = 7

{-# NOINLINE applySum2 #-}
applySum2 :: (Int -> (# Int | () #)) -> Int -> Int
applySum2 f x =
  case f x of
    (# v | #) -> v
    (# | () #) -> 0

main :: IO ()
main = do
  let r1 = case runP (fmap (+ 6) pBase) 1 of
        (# (# _, x #) | | #) -> x
        _ -> 0
  let r2 = checkEmpty (mkEmpty 0)
  let r3 = applySum2 (\n -> if n > 0 then (# 16 | #) else (# | () #)) 1
  print r1
  print r2
  print r3
"#;
    let full = compile_program(&[hs_src("Main.hs", src)]).expect("compile_program");
    assert_e2e_wasm_and_native(&full, "16\n7\n16\n");
}

#[test]
fn adr0130_i2_build_unboxed_con_avoids_thunk_for_unlifted_nested_con() {
    let src = r#"{-# LANGUAGE UnboxedSums #-}
{-# LANGUAGE UnboxedTuples #-}
module Main where

mkNested :: Int -> Int -> (# (# Int, Int #) | () | () #)
mkNested a b = (# (# a + 1, b #) | | #)

main :: IO ()
main =
  case mkNested 10 20 of
    (# (# x, y #) | | #) -> print (x + y)
    _ -> print (0 :: Int)
"#;
    let core = compile_unoptimized_core(src);
    let mk_nested = core
        .funcs
        .iter()
        .find(|f| f.name == "mkNested" || f.name.ends_with("__mkNested"))
        .unwrap_or_else(|| {
            let names: Vec<&str> = core.funcs.iter().map(|f| f.name.as_str()).collect();
            panic!("mkNested not found in CoreProgram: {names:?}");
        });
    assert!(
        !has_thunk_wrapping_unlifted_con(&mk_nested.body, &core.syms),
        "expected no LetThunk wrapping _UTuple/_USum in Main__mkNested: {:?}",
        mk_nested.body
    );
}

#[test]
fn adr0130_i3_unboxed_tuple_preserves_laziness_of_lifted_fields() {
    let src = r#"{-# LANGUAGE UnboxedSums #-}
{-# LANGUAGE UnboxedTuples #-}
module Main where

{-# NOINLINE mkLazyPair #-}
mkLazyPair :: Int -> (# Int, Int #)
mkLazyPair x = (# undefined, x #)

{-# NOINLINE mkLazyNested #-}
mkLazyNested :: Int -> (# (# Int, Int #) | () | () #)
mkLazyNested x = (# (# undefined, x #) | | #)

main :: IO ()
main = do
  let a = case mkLazyPair 42 of
        (# _, y #) -> y
  let b = case mkLazyNested 42 of
        (# (# _, y #) | | #) -> y
        _ -> 0
  print a
  print b
"#;
    let full = compile_program(&[hs_src("Main.hs", src)]).expect("compile_program");
    assert_e2e_wasm_and_native(&full, "42\n42\n");
}
