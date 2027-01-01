//! ADR 0178: drop base library functions that the program does not reach.

use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use mimoid_hs::program::{compile_program, compile_program_with_exports};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::collections::{BTreeMap, BTreeSet};

const SAMPLE: &str = "main :: IO ()\nmain = print (foldr (+) 0 (replicate 20000 (1 :: Int)))\n";
const RETURN_UNIT: &str = "main :: IO ()\nmain = return ()\n";
const PUT_STR_LN: &str = "main :: IO ()\nmain = putStrLn \"x\"\n";

fn compile_main(src: &str) -> FrontendCoreModule {
    let mut mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile");
    assert_eq!(mods.len(), 1);
    mods.pop().unwrap()
}

/// Function names referenced by `App`, `Closure`, and `Var` in `expr`.
fn expr_refs(expr: &FrontendExpr, out: &mut BTreeSet<String>) {
    use FrontendExpr as E;
    match expr {
        E::App { func, args, .. } => {
            out.insert(func.clone());
            args.iter().for_each(|a| expr_refs(a, out));
        }
        E::Closure { func, captures } => {
            out.insert(func.clone());
            captures.iter().for_each(|c| expr_refs(c, out));
        }
        E::Var(name) => {
            out.insert(name.clone());
        }
        E::Let { value, body, .. } | E::LetThunk { value, body, .. } => {
            expr_refs(value, out);
            expr_refs(body, out);
        }
        E::LetRec { bindings, body } => {
            bindings.iter().for_each(|b| expr_refs(&b.value, out));
            expr_refs(body, out);
        }
        E::Force(e) | E::Resume(e) | E::Throw(e) | E::Assume { body: e, .. } => expr_refs(e, out),
        E::Join { body, cont, .. } => {
            expr_refs(body, out);
            expr_refs(cont, out);
        }
        E::Jump { args, .. }
        | E::Prim { args, .. }
        | E::BuiltinCall { args, .. }
        | E::HostCall { args, .. }
        | E::Perform { args, .. } => args.iter().for_each(|a| expr_refs(a, out)),
        E::MakeCon { fields, .. } => fields.iter().for_each(|f| expr_refs(f, out)),
        E::Case {
            scrutinee,
            alts,
            default,
        } => {
            expr_refs(scrutinee, out);
            alts.iter().for_each(|a| expr_refs(&a.body, out));
            if let Some(d) = default {
                expr_refs(d, out);
            }
        }
        E::If {
            cond,
            then_br,
            else_br,
        } => {
            expr_refs(cond, out);
            expr_refs(then_br, out);
            expr_refs(else_br, out);
        }
        E::CallClosure { closure, args, .. } => {
            expr_refs(closure, out);
            args.iter().for_each(|a| expr_refs(a, out));
        }
        E::Handle {
            body,
            handlers,
            ret,
        } => {
            expr_refs(body, out);
            handlers.iter().for_each(|h| expr_refs(&h.body, out));
            if let Some((_, r)) = ret {
                expr_refs(r, out);
            }
        }
        E::While { cond, body } => {
            expr_refs(cond, out);
            expr_refs(body, out);
        }
        E::TryCatch { body, handler, .. } => {
            expr_refs(body, out);
            expr_refs(handler, out);
        }
        E::RecordMake { fields } => fields.iter().for_each(|(_, v)| expr_refs(v, out)),
        E::RecordGet { record, .. } => expr_refs(record, out),
        E::RecordSet { record, value, .. } => {
            expr_refs(record, out);
            expr_refs(value, out);
        }
        E::IntLit(_)
        | E::BoolLit(_)
        | E::StrLit(_)
        | E::HostOpaqueLit { .. }
        | E::BigIntLit { .. }
        | E::FloatLit(_)
        | E::UnitLit
        | E::MakeEffectWitness { .. }
        | E::Erased => {}
    }
}

fn names(core: &FrontendCoreModule) -> BTreeSet<String> {
    core.funcs.iter().map(|f| f.name.clone()).collect()
}

/// Whether `name` belongs to a module of the base library. User modules in these tests are
/// `Main` and `M`; the runtime helpers start with `_hs_`.
fn is_base_library_name(name: &str) -> bool {
    !(name.starts_with("Main__")
        || name.starts_with("M__")
        || name.starts_with('_')
        || name == "mimoid_entry"
        || name == "main"
        || !name.contains("__"))
}

/// Functions reachable from `mimoid_entry`, the public functions (with exports), and every
/// function outside the base library, following `App`, `Closure`, and `Var` references.
fn reachable(core: &FrontendCoreModule, has_exports: bool) -> BTreeSet<String> {
    let by_name: BTreeMap<&str, &FrontendExpr> = core
        .funcs
        .iter()
        .map(|f| (f.name.as_str(), &f.body))
        .collect();
    let mut stack: Vec<String> = core
        .funcs
        .iter()
        .filter(|f| {
            f.name == "mimoid_entry" || (has_exports && f.is_pub) || !is_base_library_name(&f.name)
        })
        .map(|f| f.name.clone())
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(name) = stack.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        if let Some(body) = by_name.get(name.as_str()) {
            let mut refs = BTreeSet::new();
            expr_refs(body, &mut refs);
            stack.extend(refs.into_iter().filter(|r| !seen.contains(r)));
        }
    }
    seen
}

fn assert_only_reachable_base_library_functions(core: &FrontendCoreModule, has_exports: bool) {
    let reached = reachable(core, has_exports);
    let unreachable: Vec<&str> = core
        .funcs
        .iter()
        .map(|f| f.name.as_str())
        .filter(|n| is_base_library_name(n) && !reached.contains(*n))
        .collect();
    assert!(
        unreachable.is_empty(),
        "unreachable base library functions remain: {} (e.g. {:?})",
        unreachable.len(),
        &unreachable[..unreachable.len().min(5)]
    );
}

/// `(caller, callee)` pairs whose `App` or `Closure` target names no function of the output.
fn dangling_refs(core: &FrontendCoreModule) -> Vec<(String, String)> {
    let defined = names(core);
    let mut out = Vec::new();
    for f in &core.funcs {
        walk(&f.body, &mut |e| match e {
            FrontendExpr::App { func, .. } | FrontendExpr::Closure { func, .. }
                if !defined.contains(func) =>
            {
                out.push((f.name.clone(), func.clone()));
            }
            _ => {}
        });
    }
    out
}

/// Visits every subexpression of `expr`.
fn walk(expr: &FrontendExpr, f: &mut dyn FnMut(&FrontendExpr)) {
    use FrontendExpr as E;
    f(expr);
    let mut go = |e: &FrontendExpr| walk(e, f);
    match expr {
        E::App { args, .. }
        | E::Jump { args, .. }
        | E::Prim { args, .. }
        | E::BuiltinCall { args, .. }
        | E::HostCall { args, .. }
        | E::Perform { args, .. } => args.iter().for_each(go),
        E::Closure { captures, .. } => captures.iter().for_each(go),
        E::Let { value, body, .. } | E::LetThunk { value, body, .. } => {
            go(value);
            go(body);
        }
        E::LetRec { bindings, body } => {
            bindings.iter().for_each(|b| go(&b.value));
            go(body);
        }
        E::Force(e) | E::Resume(e) | E::Throw(e) | E::Assume { body: e, .. } => go(e),
        E::Join { body, cont, .. } => {
            go(body);
            go(cont);
        }
        E::MakeCon { fields, .. } => fields.iter().for_each(go),
        E::Case {
            scrutinee,
            alts,
            default,
        } => {
            go(scrutinee);
            alts.iter().for_each(|a| go(&a.body));
            if let Some(d) = default {
                go(d);
            }
        }
        E::If {
            cond,
            then_br,
            else_br,
        } => {
            go(cond);
            go(then_br);
            go(else_br);
        }
        E::CallClosure { closure, args, .. } => {
            go(closure);
            args.iter().for_each(go);
        }
        E::Handle {
            body,
            handlers,
            ret,
        } => {
            go(body);
            handlers.iter().for_each(|h| go(&h.body));
            if let Some((_, r)) = ret {
                go(r);
            }
        }
        E::While { cond, body } => {
            go(cond);
            go(body);
        }
        E::TryCatch { body, handler, .. } => {
            go(body);
            go(handler);
        }
        E::RecordMake { fields } => fields.iter().for_each(|(_, v)| go(v)),
        E::RecordGet { record, .. } => go(record),
        E::RecordSet { record, value, .. } => {
            go(record);
            go(value);
        }
        E::Var(_)
        | E::IntLit(_)
        | E::BoolLit(_)
        | E::StrLit(_)
        | E::HostOpaqueLit { .. }
        | E::BigIntLit { .. }
        | E::FloatLit(_)
        | E::UnitLit
        | E::MakeEffectWitness { .. }
        | E::Erased => {}
    }
}

fn lower(core: &FrontendCoreModule, target: TargetTriple, optimize: bool) -> Vec<u8> {
    let core = core.clone();
    std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || {
            compile_frontend_core(
                &core,
                &CompileOptions {
                    optimize,
                    target,
                    emit: EmitKind::StaticLib,
                    ..CompileOptions::default()
                },
            )
            .unwrap_or_else(|e| panic!("lower to {target:?} (optimize: {optimize}): {e:?}"))
            .artifact
        })
        .expect("spawn")
        .join()
        .unwrap()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn adr0178_i1_i2_drop_unreachable_base_library_functions() {
    for src in [SAMPLE, RETURN_UNIT, PUT_STR_LN] {
        let core = compile_main(src);
        assert_only_reachable_base_library_functions(&core, false);
        assert!(names(&core).contains("mimoid_entry"));
        assert!(names(&core).contains("Main__main"), "{src}");
    }

    let sample = names(&compile_main(SAMPLE));
    assert!(!sample.contains("Prelude__filter"));

    let put = names(&compile_main(PUT_STR_LN));
    assert!(put.contains("GHC__Internal__IO__putStrLn"));
    assert!(!put.contains("Prelude__filter"));

    let lib = "module M where\n\ntwice :: Int -> Int\ntwice x = x + x\n";
    let mut mods =
        compile_program_with_exports(&[SourceText::utf8("M.hs", lib)], &["M__twice".to_owned()])
            .expect("compile library with exports");
    let core = mods.pop().unwrap();
    assert_only_reachable_base_library_functions(&core, true);
    let lib_names = names(&core);
    assert!(lib_names.contains("M__twice"));
    assert!(!lib_names.contains("Prelude__filter"));
}

#[test]
fn adr0178_i2_keep_base_library_function_passed_as_value() {
    let src = "main :: IO ()\nmain = print (foldr (+) 0 (map id [1, 2 :: Int]))\n";
    let core = compile_main(src);
    assert!(names(&core).contains("Prelude__id"));
    assert_e2e_wasm_and_native(&[core], "3\n");
}

#[test]
fn adr0178_i3_library_without_entry_keeps_all_functions() {
    let lib = "module M where\n\ntwice :: Int -> Int\ntwice x = x + x\n";
    let mut mods = compile_program(&[SourceText::utf8("M.hs", lib)]).expect("compile library");
    let core = mods.pop().unwrap();
    let all = names(&core);
    assert!(!all.contains("mimoid_entry"));
    for kept in [
        "M__twice",
        "Prelude__filter",
        "Prelude__id",
        "GHC__Internal__IO__putStrLn",
    ] {
        assert!(all.contains(kept), "{kept} was dropped");
    }
}

#[test]
fn adr0178_i4_keep_unreachable_user_and_runtime_functions() {
    let src = "main :: IO ()\nmain = print (1 :: Int)\n\nunused :: [Int] -> [Int]\nunused = filter even\n";
    let all = names(&compile_main(src));
    assert!(all.contains("Main__unused"));
    assert!(all.contains("Prelude__filter"));
    let runtime: Vec<&String> = all.iter().filter(|n| n.starts_with("_hs_")).collect();
    assert!(!runtime.is_empty());
    assert!(all.contains("_hs_list_to_str"));
}

#[test]
fn adr0178_i5_a4_no_dangling_refs_and_lowers_without_optimize() {
    for src in [SAMPLE, RETURN_UNIT, PUT_STR_LN] {
        let core = compile_main(src);
        let dangling = dangling_refs(&core);
        assert!(
            dangling.is_empty(),
            "{} dangling references (e.g. {:?})",
            dangling.len(),
            &dangling[..dangling.len().min(5)]
        );
        lower(&core, TargetTriple::Wasm32UnknownUnknown, false);
        lower(&core, TargetTriple::Aarch64AppleDarwin, false);
    }
}

#[test]
fn adr0318_i2_a1_sample_wasm_has_no_unused_function() {
    let wasm = lower(
        &compile_main(SAMPLE),
        TargetTriple::Wasm32UnknownUnknown,
        true,
    );
    assert!(!contains(&wasm, b"Prelude__filter"));
}
