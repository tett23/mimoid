//! ADR 0108: Idris 2 `ImplDecl` lowering extensions (`using` clause, unregistered
//! interfaces, tuple/unregistered context constraints, and `impl_index` preservation).

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::{FRONTEND, collect_interface, compile_source, parse};
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::names::NameEnv;
use std::path::Path;

fn compile_all(inputs: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let inputs: Vec<(&Path, &str)> = inputs.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &inputs)
}

fn compile_one(path: &str, src: &str, is_entry: bool) -> Result<FrontendCoreModule, String> {
    let path = Path::new(path);
    let cst = parse(src)?;
    let env = NameEnv::from_interfaces(&[collect_interface(path, &cst, 0)?]);
    compile_source(path, &cst, 0, is_entry, &env)
}

fn assert_prints(src: &str, expected: &str) {
    let mods = compile_all(&[("Main.idr", src)]).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0108_i1_using_clause_selects_named_super_instance() {
    let src = r#"module Main

interface Semi a where
  op : a -> a -> a

interface Semi a => Mon a where
  empty : a

implementation Semi Int where
  op x y = x + y

implementation [MulSemi] Semi Int where
  op x y = x * y

implementation Mon Int using MulSemi where
  empty = 1

combine : Mon a => a -> a -> a
combine x y = op x (op y empty)

main : IO ()
main = putStrLn (show (combine (the Int 3) 4))
"#;
    assert_prints(src, "12\n");
}

#[test]
fn adr0108_i2_unregistered_interface_impl_is_skipped_in_strict_mode() {
    let src = r#"module Main

data D = A | B

implementation Unknown D where
  foo x = x
"#;
    compile_one("Main.idr", src, false).expect("unregistered interface impl should be skipped");
}

#[test]
fn adr0108_i3_tuple_and_unregistered_context_constraints_do_not_fail_impl_decl() {
    let tuple_src = r#"module Main

interface A a where
  fa : a -> Int

interface B a where
  fb : a -> Int

interface W a where
  fw : a -> Int

data Box a = MkBox a

implementation A Int where
  fa x = x

implementation B Int where
  fb x = x * 2

implementation (A a, B a) => W (Box a) where
  fw (MkBox x) = fa x + fb x

main : IO ()
main = putStrLn (show (fw (MkBox (the Int 5))))
"#;
    assert_prints(tuple_src, "15\n");

    let unknown_ctx_src = r#"module Main

data Box a = MkBox a

interface MyEq a where
  meq : a -> a -> Bool

implementation UnknownC a => MyEq (Box a) where
  meq (MkBox _) (MkBox _) = True

main : IO ()
main = putStrLn (if meq (MkBox 1) (MkBox 2) then "ok" else "ng")
"#;
    assert_prints(unknown_ctx_src, "ok\n");
}

#[test]
fn adr0108_i4_skipped_impl_preserves_impl_index_for_following_impls() {
    let src = r#"module Main

data D = A | B

interface MyShow a where
  myshow : a -> String

implementation Unknown D where
  foo x = x

implementation MyShow D where
  myshow A = "A"
  myshow B = "B"

main : IO ()
main = putStrLn (myshow A)
"#;
    assert_prints(src, "A\n");
}
