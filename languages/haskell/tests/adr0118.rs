use mimoid::frontend_ir::{
    CycleMode, FrontendAlt, FrontendExpr, FrontendFunc, FrontendValType, IntKind, PrimOp,
    force_thunk_boundary, wrap_strict_to_lazy_call, wrap_thunk_boundary,
};
use mimoid_hs::program::{
    HaskellCompileOptions, HaskellExternalSymbol, HaskellSubsetPolicy, compile_program_with_options,
};
use mimoid_hs::types::{Scheme, fun, funs, list, tcon};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::ir::{make_mimoid_entry, rt_putstr, rt_putstr_host_effect};

fn hs_src(name: &str, code: &str) -> SourceText {
    SourceText::utf8(name, code)
}

#[test]
fn adr0118_i1_interface_exports_polymorphic_schemes() {
    let src = hs_src(
        "PolyMod.hs",
        r#"module PolyMod (idPoly, Box(..), unbox) where

data Box a = Box a

idPoly :: a -> a
idPoly x = x

unbox :: Box a -> a
unbox (Box x) = x
"#,
    );
    let opts = HaskellCompileOptions {
        policy: HaskellSubsetPolicy::StrictHaskell2010,
        external_symbols: Vec::new(),
        ..HaskellCompileOptions::default()
    };
    let out = compile_program_with_options(&[src], &opts).expect("StrictHaskell2010 should pass");
    assert_eq!(out.interface.module_name, "PolyMod");

    let id_sig = out
        .interface
        .exports
        .iter()
        .find(|e| e.name == "idPoly")
        .expect("idPoly should be exported");
    assert_eq!(id_sig.arity, 1);
    assert_eq!(id_sig.scheme.ngen, 1);
    assert_eq!(
        id_sig.scheme.ty,
        fun(mimoid_hs::types::Ty::Gen(0), mimoid_hs::types::Ty::Gen(0))
    );

    let box_ty = out
        .interface
        .data_types
        .iter()
        .find(|d| d.name == "Box")
        .expect("Box ADT should be exported");
    assert_eq!(box_ty.arity, 1);
    assert_eq!(box_ty.constructors.len(), 1);
    assert_eq!(box_ty.constructors[0].name, "Box");

    assert!(!out.core.funcs.is_empty());
}

#[test]
fn adr0118_i2_strict_haskell2010_rejects_extensions() {
    let rank_n = hs_src(
        "RankN.hs",
        r#"{-# LANGUAGE RankNTypes #-}
module RankN (f) where
f :: a -> a
f x = x
"#,
    );
    let opts = HaskellCompileOptions {
        policy: HaskellSubsetPolicy::StrictHaskell2010,
        external_symbols: Vec::new(),
        ..HaskellCompileOptions::default()
    };
    let err = compile_program_with_options(&[rank_n], &opts)
        .expect_err("RankNTypes pragma must be rejected in StrictHaskell2010");
    assert!(
        err.contains("StrictHaskell2010"),
        "unexpected error message: {err}"
    );

    let ffi = hs_src(
        "Ffi.hs",
        r#"module Ffi where
foreign import ccall "c_sin" c_sin :: Double -> Double
"#,
    );
    let err_ffi = compile_program_with_options(&[ffi], &opts)
        .expect_err("foreign import ccall must be rejected in StrictHaskell2010");
    assert!(
        err_ffi.contains("StrictHaskell2010"),
        "unexpected error message: {err_ffi}"
    );
}

#[test]
fn adr0118_i3_external_symbol_injection_for_mutual_recursion() {
    let src = hs_src(
        "HsCaller.hs",
        r#"module HsCaller (hsDoubleAdd) where
import EmetHost (emetAdd)

hsDoubleAdd :: Int -> Int -> Int
hsDoubleAdd x y = emetAdd x y + emetAdd x y
"#,
    );
    let opts = HaskellCompileOptions {
        policy: HaskellSubsetPolicy::StrictHaskell2010,
        external_symbols: vec![HaskellExternalSymbol {
            module_name: "EmetHost".to_owned(),
            name: "emetAdd".to_owned(),
            core_symbol: "emet_add".to_owned(),
            scheme: Scheme::mono(funs(vec![tcon("Int"), tcon("Int")], tcon("Int"))),
        }],
        ..HaskellCompileOptions::default()
    };
    let out = compile_program_with_options(&[src], &opts)
        .expect("external symbol injection should allow compiling call to EmetHost.emetAdd");
    assert!(
        out.interface
            .exports
            .iter()
            .any(|e| e.name == "hsDoubleAdd"),
        "hsDoubleAdd should be in exports"
    );
    let has_call = out
        .core
        .funcs
        .iter()
        .any(|f| format!("{:?}", f.body).contains("emet_add"));
    assert!(has_call, "lowered core should reference emet_add");
}

#[test]
fn adr0118_i4_transparent_thunk_boundary_terminates() {
    let src = hs_src(
        "LazyList.hs",
        r#"module LazyList (takeRepeatOne) where

takeRepeatOne :: Int -> [Int]
takeRepeatOne n = take n (repeat 1)
"#,
    );
    let opts = HaskellCompileOptions {
        policy: HaskellSubsetPolicy::StrictHaskell2010,
        external_symbols: Vec::new(),
        ..HaskellCompileOptions::default()
    };
    let mut out = compile_program_with_options(&[src], &opts)
        .expect("LazyList should compile under StrictHaskell2010");

    let export = out
        .interface
        .exports
        .iter()
        .find(|e| e.name == "takeRepeatOne")
        .expect("takeRepeatOne should be exported")
        .clone();
    assert_eq!(
        export.scheme,
        Scheme::mono(fun(tcon("Prelude.Int"), list(tcon("Prelude.Int"))))
    );

    // Build a strict consumer `sumList(xs)` that forces each cons cell and element at the boundary.
    let nil_tag = out
        .core
        .ctors
        .iter()
        .find(|c| c.name == "Nil")
        .expect("Nil ctor")
        .tag;
    let cons_tag = out
        .core
        .ctors
        .iter()
        .find(|c| c.name == "Cons")
        .expect("Cons ctor")
        .tag;

    let sum_list_fn = FrontendFunc {
        name: "strict_sum_list".to_owned(),
        is_pub: false,
        params: vec!["xs".to_owned()],
        param_types: vec![FrontendValType::Unknown],
        ret_type: FrontendValType::SmallInt,
        constraints: Vec::new(),
        erased_params: Default::default(),
        unique_params: Default::default(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body: FrontendExpr::Case {
            scrutinee: Box::new(force_thunk_boundary(FrontendExpr::Var("xs".to_owned()))),
            alts: vec![
                FrontendAlt {
                    tag: nil_tag,
                    ctor_name: "Nil".to_owned(),
                    bindings: Vec::new(),
                    body: FrontendExpr::IntLit(0),
                },
                FrontendAlt {
                    tag: cons_tag,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["h".to_owned(), "t".to_owned()],
                    body: FrontendExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![
                            force_thunk_boundary(FrontendExpr::Var("h".to_owned())),
                            FrontendExpr::App {
                                func: "strict_sum_list".to_owned(),
                                args: vec![FrontendExpr::Var("t".to_owned())],
                                is_tail: false,
                            },
                        ],
                    },
                },
            ],
            default: None,
        },
    };

    // Build `main` that calls `takeRepeatOne(5)` across the strict->lazy thunk boundary,
    // forces and sums the finite prefix `[1, 1, 1, 1, 1]` -> `5`, and prints it.
    let call_expr = wrap_strict_to_lazy_call(
        &export.core_symbol,
        vec![wrap_thunk_boundary(
            "arg_n",
            CycleMode::Blackhole,
            FrontendExpr::IntLit(5),
        )],
        CycleMode::Blackhole,
        true,
        "thunk_arg",
    );
    let sum_expr = FrontendExpr::App {
        func: "strict_sum_list".to_owned(),
        args: vec![call_expr],
        is_tail: false,
    };
    let line_expr = FrontendExpr::Prim {
        op: PrimOp::Append,
        kind: IntKind::Unresolved,
        args: vec![
            FrontendExpr::Prim {
                op: PrimOp::IntToStr,
                kind: IntKind::Unresolved,
                args: vec![sum_expr],
            },
            FrontendExpr::StrLit("\n".to_owned()),
        ],
    };
    let main_fn = FrontendFunc {
        name: "_strict_main".to_owned(),
        is_pub: false,
        params: Vec::new(),
        param_types: Vec::new(),
        ret_type: FrontendValType::Scalar,
        constraints: Vec::new(),
        erased_params: Default::default(),
        unique_params: Default::default(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body: FrontendExpr::Let {
            name: "_printed".to_owned(),
            value: Box::new(rt_putstr(line_expr)),
            body: Box::new(FrontendExpr::UnitLit),
            purity: None,
        },
    };

    out.core.funcs.push(sum_list_fn);
    out.core.funcs.push(main_fn);
    out.core.host_effects.push(rt_putstr_host_effect());
    out.core.funcs.push(make_mimoid_entry("_strict_main"));

    assert_e2e_wasm_and_native(&[out.core], "5\n");
}
