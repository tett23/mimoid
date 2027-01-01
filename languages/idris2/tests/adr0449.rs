//! Tests for root ADR 0449: resolve Idris 2 parent dictionary value contexts with `%hint`.

use mimoid::frontend_ir::{FrontendAlt, FrontendCoreModule};
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::ir::{app, call_closure, case_expr, int, make_con, var};
use std::path::Path;

fn find_func<'a>(
    mods: &'a [FrontendCoreModule],
    suffix: &str,
) -> &'a mimoid::frontend_ir::FrontendFunc {
    mods.iter()
        .flat_map(|m| &m.funcs)
        .find(|f| f.name.ends_with(suffix))
        .unwrap_or_else(|| {
            let names: Vec<_> = mods
                .iter()
                .flat_map(|m| m.funcs.iter().map(|f| f.name.as_str()))
                .collect();
            panic!("function ending with `{suffix}` not found in {names:?}")
        })
}

/// Builds a tiny wrapper `main` that calls `child_impl(MkChild n)`, extracts parent dict field 0,
/// extracts `parentVal` method field 0 from the parent dict, and prints `parentVal MkTarget`.
fn assert_parent_via_hint_prints(mods: Vec<FrontendCoreModule>, inputs: &[(i64, &str)]) {
    let child_sym = find_func(&mods, "uimpl1").name.clone();
    let emit_sym = find_func(&mods, "emit").name.clone();
    let child_ctor = mods
        .iter()
        .flat_map(|m| &m.ctors)
        .find(|c| c.name.contains("dictChild"))
        .expect("Child dict ctor")
        .clone();
    let parent_ctor = mods
        .iter()
        .flat_map(|m| &m.ctors)
        .find(|c| c.name.contains("dictParent"))
        .expect("Parent dict ctor")
        .clone();
    let mk_child = mods
        .iter()
        .flat_map(|m| &m.ctors)
        .find(|c| c.name.ends_with("MkChild"))
        .expect("MkChild ctor")
        .clone();
    let mk_target = mods
        .iter()
        .flat_map(|m| &m.ctors)
        .find(|c| c.name.ends_with("MkTarget"))
        .expect("MkTarget ctor")
        .clone();

    for (n, expected) in inputs {
        let mut test_mods = mods.clone();
        let entry_mod = test_mods
            .iter_mut()
            .find(|m| m.funcs.iter().any(|f| f.name == "Main__main"))
            .expect("entry module");
        let child_dict = app(
            child_sym.clone(),
            vec![make_con(mk_child.tag, mk_child.name.clone(), vec![int(*n)])],
        );
        let parent_dict = case_expr(
            child_dict,
            vec![FrontendAlt {
                tag: child_ctor.tag,
                ctor_name: child_ctor.name.clone(),
                bindings: vec!["_p".to_owned(), "_cv".to_owned()],
                body: var("_p"),
            }],
            None,
        );
        let parent_method = case_expr(
            parent_dict,
            vec![FrontendAlt {
                tag: parent_ctor.tag,
                ctor_name: parent_ctor.name.clone(),
                bindings: vec!["_pm".to_owned()],
                body: call_closure(
                    var("_pm"),
                    vec![make_con(mk_target.tag, mk_target.name.clone(), vec![])],
                ),
            }],
            None,
        );
        let main_fn = entry_mod
            .funcs
            .iter_mut()
            .find(|f| f.name == "Main__main")
            .expect("main fn");
        main_fn.body = app(emit_sym.clone(), vec![parent_method]);
        assert_e2e_wasm_and_native(&test_mods, expected);
    }
}

#[test]
fn root_adr0449_i1_i2_direct_value_and_single_hint() {
    // 1. Official minimal control with single `%hint convert : ChildWitness -> ParentWitness`.
    let hint_src = r#"module Main

data Target = MkTarget
data ParentWitness = MkParent Int
data ChildWitness = MkChild Int

%hint
convert : ChildWitness -> ParentWitness
convert (MkChild n) = MkParent (n + 1)

interface Parent a where
  parentVal : a -> Int

interface Parent a => Child a where
  childVal : a -> Int

implementation (w : ParentWitness) => Parent Target where
  parentVal MkTarget = case w of MkParent n => n

implementation (w : ChildWitness) => Child Target where
  childVal MkTarget = case w of MkChild n => n

emit : Int -> IO ()
emit n = printLn n

main : IO ()
main = emit 0
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), hint_src)]).expect("compile");
    let child_fn = find_func(&mods, "uimpl1");
    assert_eq!(
        child_fn.params.len(),
        1,
        "Child impl must take 1 value context param"
    );
    let ir = format!("{:?}", child_fn.body);
    assert!(
        ir.contains("convert") && ir.contains("uimpl0"),
        "expected Child impl to call convert and pass result to Parent impl, got: {ir}"
    );
    // Changing the input witness value changes the parent method's runtime output (ADR 0449 A2).
    assert_parent_via_hint_prints(mods, &[(7, "8\n"), (12, "13\n")]);

    // 2. Direct value match takes priority over `%hint` (even with two matching `%hint`s, I2).
    let direct_src = r#"module Main

data Target = MkTarget
data ParentWitness = MkParent Int

%hint
hintA : ParentWitness -> ParentWitness
hintA (MkParent n) = MkParent (n + 100)

%hint
hintB : ParentWitness -> ParentWitness
hintB (MkParent n) = MkParent (n + 200)

interface Parent a where
  parentVal : a -> Int

interface Parent a => Child a where
  childVal : a -> Int

implementation (w : ParentWitness) => Parent Target where
  parentVal MkTarget = case w of MkParent n => n

implementation (w : ParentWitness) => Child Target where
  childVal MkTarget = case w of MkParent n => n

main : IO ()
main = pure ()
"#;
    let direct_mods =
        compile_program(&FRONTEND, &[(Path::new("Main.idr"), direct_src)]).expect("compile");
    let direct_child = find_func(&direct_mods, "uimpl1");
    let direct_ir = format!("{:?}", direct_child.body);
    assert!(
        !direct_ir.contains("hintA") && !direct_ir.contains("hintB"),
        "direct value context must NOT invoke %hint, got: {direct_ir}"
    );
    assert!(
        direct_ir.contains("uimpl0"),
        "expected direct Parent impl call, got: {direct_ir}"
    );

    // 3. Cross-module exported `%hint` and parent/child implementations.
    let lib_src = r#"module Lib

public export
data Target = MkTarget

public export
data ParentWitness = MkParent Int

public export
data ChildWitness = MkChild Int

public export
%hint
convert : ChildWitness -> ParentWitness
convert (MkChild n) = MkParent (n + 1)

public export
interface Parent a where
  parentVal : a -> Int

public export
interface Parent a => Child a where
  childVal : a -> Int

public export
implementation (w : ParentWitness) => Parent Target where
  parentVal MkTarget = case w of MkParent n => n
"#;
    let main_src = r#"module Main

import Lib

export
implementation (w : ChildWitness) => Child Target where
  childVal MkTarget = case w of MkChild n => n

emit : Int -> IO ()
emit n = printLn n

main : IO ()
main = emit 0
"#;
    let xmod = compile_program(
        &FRONTEND,
        &[
            (Path::new("Main.idr"), main_src),
            (Path::new("Lib.idr"), lib_src),
        ],
    )
    .expect("cross-module compile");
    let xchild = find_func(&xmod, "Main__0_u_uimpl0");
    let xir = format!("{:?}", xchild.body);
    assert!(
        xir.contains("Lib__convert") && xir.contains("Lib__0_u_uimpl0"),
        "expected cross-module Lib__convert call to Lib__0_u_uimpl0, got: {xir}"
    );

    // 4. Regression: parent without value context compiles and runs identically.
    let plain_src = r#"module Main

data Target = MkTarget

interface Parent a where
  parentVal : a -> Int

interface Parent a => Child a where
  childVal : a -> Int

implementation Parent Target where
  parentVal MkTarget = 42

implementation Child Target where
  childVal MkTarget = parentVal MkTarget

main : IO ()
main = printLn (childVal MkTarget)
"#;
    let plain_mods =
        compile_program(&FRONTEND, &[(Path::new("Main.idr"), plain_src)]).expect("compile");
    assert_e2e_wasm_and_native(&plain_mods, "42\n");
}

#[test]
fn root_adr0449_i3_i4_hint_filtering_and_errors() {
    // 1. Missing `%hint` fails at child impl site (I4).
    let missing = r#"module Main

data Target = MkTarget
data ParentWitness = MkParent Int
data ChildWitness = MkChild Int

convert : ChildWitness -> ParentWitness
convert (MkChild n) = MkParent (n + 1)

interface Parent a where
  parentVal : a -> Int

interface Parent a => Child a where
  childVal : a -> Int

implementation (w : ParentWitness) => Parent Target where
  parentVal MkTarget = case w of MkParent n => n

implementation (w : ChildWitness) => Child Target where
  childVal MkTarget = case w of MkChild n => n

emit : Int -> IO ()
emit n = printLn n

main : IO ()
main = emit 0
"#;
    let err = compile_program(&FRONTEND, &[(Path::new("Main.idr"), missing)])
        .expect_err("missing %hint must fail");
    assert!(
        err.contains("19:1:") && err.contains("cannot determine value context"),
        "unexpected error: {err}"
    );

    // 2. Multiple matching `%hint`s fail as ambiguous without guessing order.
    let ambig = r#"module Main

data Target = MkTarget
data ParentWitness = MkParent Int
data ChildWitness = MkChild Int

%hint
convertA : ChildWitness -> ParentWitness
convertA (MkChild n) = MkParent (n + 1)

%hint
convertB : ChildWitness -> ParentWitness
convertB (MkChild n) = MkParent (n + 2)

interface Parent a where
  parentVal : a -> Int

interface Parent a => Child a where
  childVal : a -> Int

implementation (w : ParentWitness) => Parent Target where
  parentVal MkTarget = case w of MkParent n => n

implementation (w : ChildWitness) => Child Target where
  childVal MkTarget = case w of MkChild n => n

emit : Int -> IO ()
emit n = printLn n

main : IO ()
main = emit 0
"#;
    let ambig_err = compile_program(&FRONTEND, &[(Path::new("Main.idr"), ambig)])
        .expect_err("multiple matching %hint candidates must fail");
    assert!(
        ambig_err.contains("24:1:") && ambig_err.contains("ambiguous `%hint`"),
        "unexpected error: {ambig_err}"
    );

    // 3. Invisible `private %hint` in another module is NOT selected (I3).
    let priv_lib = r#"module Lib

public export
data Target = MkTarget

public export
data ParentWitness = MkParent Int

public export
data ChildWitness = MkChild Int

private
%hint
hiddenConvert : ChildWitness -> ParentWitness
hiddenConvert (MkChild n) = MkParent (n + 1)

public export
interface Parent a where
  parentVal : a -> Int

public export
interface Parent a => Child a where
  childVal : a -> Int

public export
implementation (w : ParentWitness) => Parent Target where
  parentVal MkTarget = case w of MkParent n => n
"#;
    let priv_main = r#"module Main

import Lib

implementation (w : ChildWitness) => Child Target where
  childVal MkTarget = case w of MkChild n => n

emit : Int -> IO ()
emit n = printLn n

main : IO ()
main = emit 0
"#;
    let priv_err = compile_program(
        &FRONTEND,
        &[
            (Path::new("Main.idr"), priv_main),
            (Path::new("Lib.idr"), priv_lib),
        ],
    )
    .expect_err("private %hint must not be visible across modules");
    assert!(
        priv_err.contains("cannot determine value context"),
        "unexpected error: {priv_err}"
    );

    // 4. Hints with wrong result type, wrong arg type, 2 runtime args, or qty 0 are excluded.
    let bad_hints = r#"module Main

data Target = MkTarget
data ParentWitness = MkParent Int
data ChildWitness = MkChild Int
data Other = MkOther

%hint
wrongResult : ChildWitness -> Other
wrongResult _ = MkOther

%hint
wrongArg : Other -> ParentWitness
wrongArg _ = MkParent 0

%hint
twoArgs : ChildWitness -> Int -> ParentWitness
twoArgs (MkChild n) k = MkParent (n + k)

%hint
0 erasedHint : ChildWitness -> ParentWitness
erasedHint (MkChild n) = MkParent n

interface Parent a where
  parentVal : a -> Int

interface Parent a => Child a where
  childVal : a -> Int

implementation (w : ParentWitness) => Parent Target where
  parentVal MkTarget = case w of MkParent n => n

implementation (w : ChildWitness) => Child Target where
  childVal MkTarget = case w of MkChild n => n

emit : Int -> IO ()
emit n = printLn n

main : IO ()
main = emit 0
"#;
    let bad_err = compile_program(&FRONTEND, &[(Path::new("Main.idr"), bad_hints)])
        .expect_err("invalid %hint candidates must not be selected");
    assert!(
        bad_err.contains("cannot determine value context"),
        "unexpected error: {bad_err}"
    );
}
