//! Tests for root ADR 0440: structured evidence verification for expression-position `%runElab`.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::elab_evidence::{
    ElabContext, ElabEvidenceEntry, ElabEvidenceManifest, ElabSpan, ElabTerm, LocalBindingExpect,
    encode_term, sha256_hex,
};
use mimoid_idris2::lower::{collect_interface, compile_source_with_evidence, parse};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::names::NameEnv;
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::path::Path;

const REF_VERSION: &str = "0.8.0-95c980fc5";
const REF_BIN_HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DEPS_HASH: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const APPROVAL: &str = "seatbelt-stage-approved";

fn find_run_elab_expr(node: &CstNode) -> Option<&CstNode> {
    if node.kind == "Expr"
        && node.child_rule("Expr").is_some()
        && node.child_rule("Let").is_none()
        && node.child_rule("Rewrite").is_none()
        && node.child_rule("OpExpr").is_none()
        && node.collect_text().trim_start().starts_with("%runElab")
    {
        return Some(node);
    }
    for ch in &node.children {
        if let Some(hit) = find_run_elab_expr(ch) {
            return Some(hit);
        }
    }
    None
}

fn build_context(
    source_file: &str,
    src: &str,
    term: ElabTerm,
    ty: Ty,
    local_bindings: Vec<LocalBindingExpect>,
    global_refs: Vec<String>,
) -> ElabContext {
    let cst = parse(src).expect("parse");
    let expr = find_run_elab_expr(&cst).expect("%runElab expr");
    let orig_slice = &src[expr.span.start.offset..expr.span.end.offset];
    let input_sha256 = sha256_hex(src.as_bytes());
    let entry = ElabEvidenceEntry {
        source_file: source_file.to_owned(),
        input_sha256: input_sha256.clone(),
        deps_sha256: DEPS_HASH.to_owned(),
        span: ElabSpan::from_node(expr),
        orig_expr_sha256: sha256_hex(orig_slice.as_bytes()),
        term_sha256: sha256_hex(encode_term(&term).as_bytes()),
        ty_sha256: sha256_hex(ty.encode().as_bytes()),
        ty,
        local_bindings,
        global_refs,
        term,
    };
    ElabContext {
        manifest: ElabEvidenceManifest {
            ref_version: REF_VERSION.to_owned(),
            ref_binary_sha256: REF_BIN_HASH.to_owned(),
            stage_approval: APPROVAL.to_owned(),
            entries: vec![entry],
        },
        expected_ref_version: REF_VERSION.to_owned(),
        expected_ref_binary_sha256: REF_BIN_HASH.to_owned(),
        source_file: source_file.to_owned(),
        source_bytes: src.to_owned(),
        input_sha256,
        deps_sha256: DEPS_HASH.to_owned(),
    }
}

fn compile_with_ctx(
    source_file: &str,
    src: &str,
    ctx: Option<ElabContext>,
    extra: &[(&str, &str)],
) -> Result<Vec<FrontendCoreModule>, String> {
    let main_path = Path::new(source_file);
    let main_cst = parse(src)?;
    let mut ifaces = vec![collect_interface(main_path, &main_cst, 0)?];
    let mut extra_parsed = Vec::new();
    for (i, (p, s)) in extra.iter().enumerate() {
        let path = Path::new(p);
        let cst = parse(s)?;
        ifaces.push(collect_interface(path, &cst, i + 1)?);
        extra_parsed.push((path, cst, i + 1));
    }
    let env = NameEnv::from_interfaces(&ifaces);
    let mut mods = vec![compile_source_with_evidence(
        main_path, &main_cst, 0, true, &env, ctx,
    )?];
    for (path, cst, idx) in extra_parsed {
        mods.push(compile_source_with_evidence(
            path, &cst, idx, false, &env, None,
        )?);
    }
    Ok(mods)
}

#[test]
fn root_adr0440_i1_i2_a1_imports_a_checked_runelab_expression() {
    // 1. Minimal `%runElab pure 7` as `Nat` (also through a type alias from ADR 0457).
    let src = r#"module Main

MyNat : Type
MyNat = Nat

answer : MyNat
answer = %runElab pure 7

main : IO ()
main = printLn answer
"#;
    let ctx = build_context(
        "Main.idr",
        src,
        ElabTerm::Nat(7),
        Ty::con("Main.MyNat"),
        vec![],
        vec![],
    );
    let mods = compile_with_ctx("Main.idr", src, Some(ctx), &[]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "7\n");

    // 2. Shadowed local binding: evidence must match the exact inner binder offset.
    let shadow_src = r#"module Main

pick : Int -> Int
pick x =
  let x = 10 in
  %runElab pure x

main : IO ()
main = printLn (pick 99)
"#;
    let inner_x_offset = shadow_src.find("let x = 10").unwrap() + 4;
    let shadow_ctx = build_context(
        "Main.idr",
        shadow_src,
        ElabTerm::Local {
            name: "x".to_owned(),
            binding_id: inner_x_offset,
        },
        Ty::con("Int"),
        vec![LocalBindingExpect {
            name: "x".to_owned(),
            binding_id: inner_x_offset,
            erased: false,
        }],
        vec![],
    );
    let shadow_mods =
        compile_with_ctx("Main.idr", shadow_src, Some(shadow_ctx), &[]).expect("compile");
    assert_e2e_wasm_and_native(&shadow_mods, "10\n");

    // 3. Global reference + local argument + `let` subset term.
    let app_src = r#"module Main

addOne : Int -> Int
addOne n = n + 1

compute : Int -> Int
compute x = %runElab pure (addOne x)

main : IO ()
main = printLn (compute 41)
"#;
    let x_offset = app_src.find("compute x =").unwrap() + 8;
    let app_term = ElabTerm::Let {
        name: "tmp".to_owned(),
        binding_id: 1000,
        erased: false,
        value: Box::new(ElabTerm::Local {
            name: "x".to_owned(),
            binding_id: x_offset,
        }),
        body: Box::new(ElabTerm::App {
            func: Box::new(ElabTerm::Global("Main.addOne".to_owned())),
            args: vec![ElabTerm::Local {
                name: "tmp".to_owned(),
                binding_id: 1000,
            }],
        }),
    };
    let app_ctx = build_context(
        "Main.idr",
        app_src,
        app_term,
        Ty::con("Int"),
        vec![LocalBindingExpect {
            name: "x".to_owned(),
            binding_id: x_offset,
            erased: false,
        }],
        vec!["Main.addOne".to_owned()],
    );
    let app_mods = compile_with_ctx("Main.idr", app_src, Some(app_ctx), &[]).expect("compile");
    assert_e2e_wasm_and_native(&app_mods, "42\n");
}

#[test]
fn root_adr0440_i3_a2_rejects_unbound_or_mismatched_evidence() {
    let base_src = r#"module Main

answer : Nat
answer = %runElab pure 7

main : IO ()
main = printLn answer
"#;
    let base_ctx = || {
        build_context(
            "Main.idr",
            base_src,
            ElabTerm::Nat(7),
            Ty::con("Nat"),
            vec![],
            vec![],
        )
    };

    // 1. Missing evidence preserves existing unsupported expression diagnostic.
    let err = compile_with_ctx("Main.idr", base_src, None, &[]).expect_err("missing evidence");
    assert!(
        err.contains("4:10:") && err.contains("unsupported expression"),
        "unexpected error: {err}"
    );

    // 2. Wrong reference version.
    let mut c = base_ctx();
    c.manifest.ref_version = "0.8.0-wrong".to_owned();
    assert!(
        compile_with_ctx("Main.idr", base_src, Some(c), &[])
            .unwrap_err()
            .contains("reference version mismatch")
    );

    // 3. Wrong binary hash.
    let mut c = base_ctx();
    c.manifest.ref_binary_sha256 = "0".repeat(64);
    assert!(
        compile_with_ctx("Main.idr", base_src, Some(c), &[])
            .unwrap_err()
            .contains("reference binary hash mismatch")
    );

    // 4. Missing stage approval.
    let mut c = base_ctx();
    c.manifest.stage_approval.clear();
    assert!(
        compile_with_ctx("Main.idr", base_src, Some(c), &[])
            .unwrap_err()
            .contains("missing stage approval")
    );

    // 5. Wrong input hash / deps hash / orig expr hash / term hash / type hash.
    let mut c = base_ctx();
    c.manifest.entries[0].input_sha256 = "0".repeat(64);
    assert!(
        compile_with_ctx("Main.idr", base_src, Some(c), &[])
            .unwrap_err()
            .contains("input hash mismatch")
    );

    let mut c = base_ctx();
    c.manifest.entries[0].deps_sha256 = "0".repeat(64);
    assert!(
        compile_with_ctx("Main.idr", base_src, Some(c), &[])
            .unwrap_err()
            .contains("dependency hash mismatch")
    );

    let mut c = base_ctx();
    c.manifest.entries[0].orig_expr_sha256 = "0".repeat(64);
    assert!(
        compile_with_ctx("Main.idr", base_src, Some(c), &[])
            .unwrap_err()
            .contains("original expression hash mismatch")
    );

    let mut c = base_ctx();
    c.manifest.entries[0].term_sha256 = "0".repeat(64);
    assert!(
        compile_with_ctx("Main.idr", base_src, Some(c), &[])
            .unwrap_err()
            .contains("term hash mismatch")
    );

    let mut c = base_ctx();
    c.manifest.entries[0].ty_sha256 = "0".repeat(64);
    assert!(
        compile_with_ctx("Main.idr", base_src, Some(c), &[])
            .unwrap_err()
            .contains("type hash mismatch")
    );

    // 6. Span mismatch.
    let mut c = base_ctx();
    c.manifest.entries[0].span.start_col += 1;
    assert!(
        compile_with_ctx("Main.idr", base_src, Some(c), &[])
            .unwrap_err()
            .contains("missing `%runElab` evidence")
    );

    // 7. Duplicate entries for same occurrence.
    let mut c = base_ctx();
    let dup = c.manifest.entries[0].clone();
    c.manifest.entries.push(dup);
    assert!(
        compile_with_ctx("Main.idr", base_src, Some(c), &[])
            .unwrap_err()
            .contains("duplicate `%runElab` evidence")
    );

    // 8. Extra unused evidence entry.
    let mut c = base_ctx();
    let mut extra = c.manifest.entries[0].clone();
    extra.span.start_line = 99;
    c.manifest.entries.push(extra);
    assert!(
        compile_with_ctx("Main.idr", base_src, Some(c), &[])
            .unwrap_err()
            .contains("unused `%runElab` evidence")
    );

    // 9. Expected type mismatch (evidence claims Bool where Nat is expected).
    let c = build_context(
        "Main.idr",
        base_src,
        ElabTerm::Bool(true),
        Ty::con("Bool"),
        vec![],
        vec![],
    );
    assert!(
        compile_with_ctx("Main.idr", base_src, Some(c), &[])
            .unwrap_err()
            .contains("type mismatch")
    );

    // 10. Nested `%runElab` forbidden inside evidence term.
    let c = build_context(
        "Main.idr",
        base_src,
        ElabTerm::Global("Main.runElab".to_owned()),
        Ty::con("Nat"),
        vec![],
        vec!["Main.runElab".to_owned()],
    );
    assert!(
        compile_with_ctx("Main.idr", base_src, Some(c), &[])
            .unwrap_err()
            .contains("nested `%runElab` is forbidden")
    );

    // 11. Shadowed outer binding ID rejected.
    let shadow_src = r#"module Main

pick : Int -> Int
pick x =
  let x = 10 in
  %runElab pure x

main : IO ()
main = printLn (pick 99)
"#;
    let outer_x_offset = shadow_src.find("pick x =").unwrap() + 5;
    let c = build_context(
        "Main.idr",
        shadow_src,
        ElabTerm::Local {
            name: "x".to_owned(),
            binding_id: outer_x_offset,
        },
        Ty::con("Int"),
        vec![LocalBindingExpect {
            name: "x".to_owned(),
            binding_id: outer_x_offset,
            erased: false,
        }],
        vec![],
    );
    assert!(
        compile_with_ctx("Main.idr", shadow_src, Some(c), &[])
            .unwrap_err()
            .contains("binding mismatch")
    );

    // 12. Unbound local variable rejected.
    let c = build_context(
        "Main.idr",
        base_src,
        ElabTerm::Local {
            name: "ghost".to_owned(),
            binding_id: 1,
        },
        Ty::con("Nat"),
        vec![LocalBindingExpect {
            name: "ghost".to_owned(),
            binding_id: 1,
            erased: false,
        }],
        vec![],
    );
    assert!(
        compile_with_ctx("Main.idr", base_src, Some(c), &[])
            .unwrap_err()
            .contains("unbound local")
    );

    // 13. Private cross-module global reference rejected.
    let lib_src = r#"module Lib

private
secret : Nat
secret = 7
"#;
    let main_lib = r#"module Main

import Lib

answer : Nat
answer = %runElab pure secret

main : IO ()
main = printLn answer
"#;
    let c = build_context(
        "Main.idr",
        main_lib,
        ElabTerm::Global("Lib.secret".to_owned()),
        Ty::con("Nat"),
        vec![],
        vec!["Lib.secret".to_owned()],
    );
    assert!(
        compile_with_ctx("Main.idr", main_lib, Some(c), &[("Lib.idr", lib_src)])
            .unwrap_err()
            .contains("unavailable global")
    );
}

/// Requires an isolated pinned official Idris 2 (`0.8.0-95c980fc5`) elaboration stage to emit
/// structured evidence for the 8 pinned Reflection inputs (`Language/Reflection/Derive.idr:553:11`).
#[test]
#[ignore = "requires live pinned Idris 2 elaborator stage for Reflection Derive.idr:553:11"]
fn root_adr0440_a3_replays_the_pinned_reflection_inputs() {}
