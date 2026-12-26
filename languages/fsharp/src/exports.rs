//! The functions that `--export` makes public. The caller has strings in UTF-8, and the program
//! has strings of UTF-16 units (ADR 0321).

use crate::lower::{FRONTEND, LONE_SURROGATE};
use crate::typeck::{
    ARRAY, BIGINT, BOOL, CHAR, FLOAT, FLOAT32, LIST, OPTION, STRING, UNIT, is_integer, tuple_items,
    value_types,
};
use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr, FrontendFunc};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::ir::{app, make_module, rename_func_refs_map, var};
use mimoid_lang_common::names::{NameEnv, derived_symbol};
use mimoid_lang_common::types::Ty;
use mimoid_lang_common::utf16;
use std::collections::{BTreeMap, BTreeSet};

/// Make the functions `exports` of the program `mods` the only public ones, which take and give
/// strings in UTF-8. A function is an error when its type does not tell where its strings are.
pub fn export_functions(
    sources: &[SourceText],
    mods: &mut Vec<FrontendCoreModule>,
    exports: &[String],
) -> Result<(), String> {
    if exports.is_empty() {
        return Ok(());
    }
    let types = types_of_values(sources)?;
    let mut wrappers = Vec::new();
    let mut renames = BTreeMap::new();
    for sym in exports.iter().collect::<BTreeSet<_>>() {
        let f = mods
            .iter()
            .flat_map(|m| &m.funcs)
            .find(|f| f.name == *sym && f.is_pub)
            .ok_or_else(|| format!("--export {sym}: the program has no such function"))?;
        if sym == "mimoid_entry" {
            continue;
        }
        let ty = types.get(sym).cloned().unwrap_or(Ty::Undetermined);
        let inner = derived_symbol(sym, "exported");
        let body = wrapper(&inner, f, &ty).ok_or_else(|| {
            format!("--export {sym}: cannot change the strings of a function of the type `{ty}`")
        })?;
        wrappers.push(FrontendFunc { body, ..f.clone() });
        renames.insert(sym.clone(), inner);
    }
    for m in mods.iter_mut() {
        for f in &mut m.funcs {
            if let Some(inner) = renames.get(&f.name) {
                f.name.clone_from(inner);
            }
            f.is_pub &= f.name == "mimoid_entry";
            rename_func_refs_map(&mut f.body, &renames);
        }
        for caf in &mut m.cafs {
            if let Some(inner) = renames.get(&caf.func) {
                caf.func.clone_from(inner);
            }
        }
    }
    let ctors = Default::default();
    mods.push(make_module("fsharp", ctors, wrappers));
    utf16::add_functions(mods, "fsharp", LONE_SURROGATE);
    Ok(())
}

fn types_of_values(sources: &[SourceText]) -> Result<BTreeMap<String, Ty>, String> {
    let csts = sources
        .iter()
        .map(|src| (FRONTEND.parse)(src))
        .collect::<Result<Vec<_>, _>>()?;
    let interfaces = sources
        .iter()
        .zip(&csts)
        .enumerate()
        .map(|(i, (src, cst))| (FRONTEND.collect_interface)(src, cst, i))
        .collect::<Result<Vec<_>, _>>()?;
    let env = NameEnv::from_interfaces(&interfaces);
    Ok(value_types(sources, &csts, &env))
}

/// The call of `inner` with the parameters of `f`, which is of the type `ty`.
fn wrapper(inner: &str, f: &FrontendFunc, ty: &Ty) -> Option<FrontendExpr> {
    let mut args = Vec::new();
    let mut result = ty;
    for param in &f.params {
        let Ty::Pi { dom, cod, .. } = result else {
            return None;
        };
        args.push(changed(dom, var(param), utf16::FROM_UTF8)?);
        result = cod;
    }
    changed(result, app(inner, args), utf16::TO_UTF8)
}

/// The value `e` of the type `ty`, changed by `function` when it is a string. `None` when a string
/// may be inside it.
fn changed(ty: &Ty, e: FrontendExpr, function: &str) -> Option<FrontendExpr> {
    if *ty == Ty::con(STRING) {
        return Some(app(function, vec![e]));
    }
    has_no_string(ty).then_some(e)
}

fn has_no_string(ty: &Ty) -> bool {
    if let Some(items) = tuple_items(ty) {
        return items.into_iter().all(has_no_string);
    }
    let (_, args) = ty.spine();
    match ty.head_con() {
        Some(UNIT | BOOL | CHAR | FLOAT | FLOAT32 | BIGINT) => true,
        Some(LIST | ARRAY | OPTION) => args.into_iter().all(has_no_string),
        _ => is_integer(ty),
    }
}
